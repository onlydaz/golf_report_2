use super::*;
use crate::plc::{PlcConfig, spawn_plc_actor};
use crate::recipe::encode::tests::saved_recipe;
use std::{future::Future, pin::Pin, sync::{Arc, Mutex as StdMutex}, time::Duration};
use tokio::{net::TcpListener, task::JoinHandle, time::timeout};
use tokio::sync::watch;
use tokio_modbus::{
    ExceptionCode, Request, Response,
    server::{Service, tcp::{Server, accept_tcp_connection}},
};

// Only FC01 M401 and FC16 Recipe are accepted; handshake access fails immediately.
#[derive(Default)]
struct Machine {
    running: bool,
    fail_read: bool,
    start_after_chunk: Option<usize>,
    fail_chunk: Option<usize>,
    coil_reads: usize,
    writes: Vec<(u16, Vec<u16>)>,
}
#[derive(Clone)]
struct Fake(Arc<StdMutex<Machine>>);
impl Service for Fake {
    type Request = Request<'static>;
    type Response = Response;
    type Exception = ExceptionCode;
    type Future = Pin<Box<dyn Future<Output = Result<Response, ExceptionCode>> + Send>>;

    fn call(&self, request: Self::Request) -> Self::Future {
        let state = self.0.clone();
        Box::pin(async move {
            let mut machine = state.lock().unwrap();
            match request {
                Request::ReadCoils(401, 1) => {
                    machine.coil_reads += 1;
                    if machine.fail_read { return Err(ExceptionCode::ServerDeviceFailure); }
                    Ok(Response::ReadCoils(vec![machine.running]))
                }
                Request::WriteMultipleRegisters(address, words) => {
                    if !(20020..=20291).contains(&address) || words.len() > 100 {
                        return Err(ExceptionCode::IllegalDataAddress);
                    }
                    machine.writes.push((address, words.to_vec()));
                    let count = machine.writes.len();
                    if machine.fail_chunk == Some(count) {
                        return Err(ExceptionCode::ServerDeviceFailure);
                    }
                    if machine.start_after_chunk == Some(count) { machine.running = true; }
                    Ok(Response::WriteMultipleRegisters(address, words.len() as u16))
                }
                _ => Err(ExceptionCode::IllegalFunction),
            }
        })
    }
}

struct Harness {
    plc: PlcHandle,
    machine: Arc<StdMutex<Machine>>,
    server: JoinHandle<()>,
}
impl Drop for Harness {
    fn drop(&mut self) {
        self.server.abort();
    }
}
async fn harness(machine: Machine) -> Harness {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let machine = Arc::new(StdMutex::new(machine));
    let svc = Fake(machine.clone());
    let server = tokio::spawn(async move {
        let server = Server::new(listener);
        let new_service = move |_| Ok(Some(svc.clone()));
        let connected = move |stream, addr| {
            let factory = new_service.clone();
            async move { accept_tcp_connection(stream, addr, factory) }
        };
        server.serve(&connected, |_| {}).await.unwrap();
    });
    let plc = spawn_plc_actor(PlcConfig {
        addr,
        request_timeout: Duration::from_millis(150),
        connect_timeout: Duration::from_millis(200),
        reconnect_min: Duration::from_millis(20),
        reconnect_max: Duration::from_millis(50),
        ..PlcConfig::default()
    });
    connected(&plc).await;
    Harness {
        plc,
        machine,
        server,
    }
}
async fn connected(plc: &PlcHandle) {
    let mut status = plc.subscribe_status();
    timeout(
        Duration::from_secs(2),
        status.wait_for(|s| *s == PlcStatus::Connected),
    )
    .await
    .unwrap()
    .unwrap();
}
fn transfer() -> RecipeTransfer {
    // 100 is the limit of this fake server, not a claimed AS200 device limit.
    RecipeTransfer::new(TransferConfig { max_write_words: Some(100) })
}

async fn apply(transfer: &RecipeTransfer, h: &Harness) -> Result<(), TransferError> {
    let words = transfer.prepare(&saved_recipe())?;
    let mut connection = h.plc.subscribe_status();
    connection.borrow_and_update();
    transfer.apply(&h.plc, &words, &connection).await
}

#[tokio::test]
async fn writes_all_272_words_in_three_chunks_on_every_explicit_request() {
    let h = harness(Machine::default()).await;
    let transfer = transfer();
    let expected = encode::encode(&saved_recipe()).unwrap();
    for attempt in 1..=2 {
        apply(&transfer, &h).await.unwrap();
        let machine = h.machine.lock().unwrap();
        assert_eq!(machine.coil_reads, 3 * attempt);
        assert_eq!(machine.writes.len(), 3 * attempt);
        let chunks = &machine.writes[(attempt - 1) * 3..attempt * 3];
        assert_eq!(chunks.iter().map(|(a, w)| (*a, w.len())).collect::<Vec<_>>(),
            vec![(20020, 100), (20120, 100), (20220, 72)]);
        assert_eq!(chunks.iter().flat_map(|(_, w)| w.iter().copied()).collect::<Vec<_>>(),
            expected.to_vec());
    }
}

#[tokio::test]
async fn running_machine_or_failed_fc01_never_writes() {
    for machine in [
        Machine { running: true, ..Default::default() },
        Machine { fail_read: true, ..Default::default() },
    ] {
        let h = harness(machine).await;
        let error = apply(&transfer(), &h).await.unwrap_err();
        assert_eq!(error.kind, Outcome::Failed);
        assert!(h.machine.lock().unwrap().writes.is_empty());
    }
}

#[tokio::test]
async fn running_after_first_chunk_stops_without_sending_the_next_chunk() {
    let h = harness(Machine { start_after_chunk: Some(1), ..Default::default() }).await;
    let error = apply(&transfer(), &h).await.unwrap_err();
    assert_eq!(error.kind, Outcome::Unknown);
    assert_eq!(error.message, "Máy đang chạy. Vui lòng dừng máy trước khi thực hiện.");
    assert_eq!(h.machine.lock().unwrap().writes.len(), 1);
}

#[tokio::test]
async fn failed_second_chunk_is_unknown_and_is_not_retried() {
    let h = harness(Machine { fail_chunk: Some(2), ..Default::default() }).await;
    let error = apply(&transfer(), &h).await.unwrap_err();
    assert_eq!(error.kind, Outcome::Unknown);
    assert_eq!(error.failure.write_range.as_deref(), Some("D20120–D20219"));
    assert_eq!(h.machine.lock().unwrap().writes.len(), 2);
}

#[test]
fn old_commissioning_fields_are_ignored_but_write_limits_are_required() {
    let config: TransferConfig = toml::from_str(
        "commissioned = false\nconfirmation_reference = ''\nmax_write_words = 100"
    ).unwrap();
    assert_eq!(config.chunk_words().unwrap(), 100);
    for limit in [None, Some(0), Some(124)] {
        assert!(RecipeTransfer::new(TransferConfig { max_write_words: limit })
            .prepare(&saved_recipe()).is_err());
    }
}

#[test]
fn invalid_or_unsupported_saved_recipe_is_rejected_before_any_write() {
    let transfer = transfer();
    let mut recipe = saved_recipe();
    recipe.summary.configured = false;
    assert!(transfer.prepare(&recipe).is_err());
    recipe = saved_recipe();
    recipe.stations.butt.enabled = None;
    assert!(transfer.prepare(&recipe).is_err());
    recipe = saved_recipe();
    recipe.stations.butt.num_points = Some(5);
    assert!(transfer.prepare(&recipe).is_ok());
}

#[test]
fn confirmation_requires_the_same_connected_plc() {
    let (status, connection) = watch::channel(PlcStatus::Connected);
    assert!(check_connection(&connection).is_ok());
    status.send_replace(PlcStatus::Disconnected { reason: "lost".into() });
    status.send_replace(PlcStatus::Connected);
    // Even a reconnect that finishes before the check invalidates this operation.
    assert!(check_connection(&connection).is_err());
}

#[test]
fn missing_connection_is_never_confirmation_evidence() {
    let (status, connection) = watch::channel(PlcStatus::Connected);
    drop(status);
    assert!(check_connection(&connection).is_err());
}
