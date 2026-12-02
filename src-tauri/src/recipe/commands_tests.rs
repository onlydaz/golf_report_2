use super::*;
use tokio::sync::watch;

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
