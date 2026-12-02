//! Local operational logs. Producers never wait for disk; readers stream file snapshots.
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek, Write},
    path::PathBuf,
    sync::{Mutex, OnceLock, atomic::{AtomicBool, AtomicU64, Ordering}, mpsc},
    time::{Duration, Instant},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use crate::{auth::{Auth, Role}, db::DbPool};

const MAX_BYTES: u64 = 10_000_000;
const FILE_COUNT: usize = 10;
const MAX_LINE: usize = 16_384;
const REPEAT_WINDOW: Duration = Duration::from_secs(30);
static FILES: OnceLock<Files> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static CURRENT_RECORD: Mutex<Option<Context>> = Mutex::new(None);

struct Files {
    dir: Option<PathBuf>,
    tx: mpsc::SyncSender<Message>,
    gate: Mutex<()>, // Only opening snapshots and short writes/rotation/clear, never scans.
    failed: AtomicBool,
    dropped: AtomicU64,
    reads: tokio::sync::Semaphore,
}
enum Message {
    Entry(Entry),
    Clear(String, tokio::sync::oneshot::Sender<Result<(), String>>),
    Flush(tokio::sync::oneshot::Sender<()>),
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlarmContext {
    pub address: u16,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub station: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m_address: Option<u16>,
    /// Historical WORD entries only. New Alarm events use coil_state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coil_state: Option<bool>,
    pub first_observed_at: Option<DateTime<Utc>>,
    pub observation_gap: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alarm: Option<AlarmContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_seq: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stick_no: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sku: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_session: Option<String>,
}
impl Context {
    pub fn record(r: &crate::plc::record::StickRecord, sku: &str, session: &str) -> Self {
        Self { record_seq: Some(r.record_seq), stick_no: Some(r.stick_no),
            sku: Some(sku.to_owned()), production_session: Some(session.to_owned()), ..Default::default() }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    id: String,
    at: DateTime<Utc>,
    level: String,
    group: String,
    event: String,
    message: String,
    actor: String,
    context: Context,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}
impl Entry {
    /// Only pass application-owned messages and allowlisted technical fields, never raw errors.
    pub fn new(level: &str, group: &str, event: &str, message: &str) -> Self {
        let at = Utc::now();
        Self { id: format!("{}-{}-{}", at.timestamp_micros(), std::process::id(), NEXT_ID.fetch_add(1, Ordering::Relaxed)),
            at, level: level.into(), group: group.into(), event: event.into(), message: message.into(),
            actor: "Hệ thống".into(), context: Context::default(), detail: None }
    }
    pub fn actor(mut self, actor: impl Into<String>) -> Self { self.actor = actor.into(); self }
    pub fn context(mut self, mut context: Context) -> Self {
        context.sku = context.sku.filter(|s| s.len() <= 20 && s.is_ascii() && !s.chars().any(char::is_control));
        context.production_session = context.production_session.map(|s| s.chars().take(128).collect());
        self.context = context; self
    }
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into().chars().take(2000).collect()); self
    }
    pub fn send(self) {
        if let Some(files) = FILES.get() {
            if files.tx.try_send(Message::Entry(self)).is_err() {
                files.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

pub fn db_detail(error: &sqlx::Error) -> String {
    match error {
        sqlx::Error::Database(e) => format!("SQLSTATE={}", e.code().unwrap_or_default()),
        sqlx::Error::Io(e) => format!("I/O={:?}", e.kind()),
        sqlx::Error::PoolTimedOut => "pool_timeout".into(),
        sqlx::Error::PoolClosed => "pool_closed".into(),
        sqlx::Error::Migrate(_) => "migration_failed".into(),
        _ => "database_error".into(),
    }
}

/// Best-effort correlation only; never waits or affects collection state.
pub fn remember_record(context: Context) {
    if let Ok(mut current) = CURRENT_RECORD.try_lock() { *current = Some(context); }
}
pub fn collection_error(stage: &str, error: &crate::plc::PlcError, record: Option<(i32, i32)>) {
    // The connection transition already explains recurring control reads while offline.
    // Keep record reads, ACK failures, Modbus exceptions and ActorStopped intact.
    if stage == "control_read_failed" && matches!(error,
        crate::plc::PlcError::NotConnected | crate::plc::PlcError::Disconnected(_)) {
        return;
    }
    let context = collection_context(record);
    let code = match error { crate::plc::PlcError::Exception { code, .. } => Some(*code), _ => None };
    Entry::new("ERROR", "Thu thập", stage, match stage {
        "control_read_failed" => "Không đọc được vùng điều khiển PLC",
        "record_read_failed" => "Không đọc hoặc giải mã được bản ghi PLC",
        _ => "Không xác nhận được ACK dữ liệu PLC",
    }).context(context).detail(format!("stage={stage}; kind={}; exception={code:?}", error.kind())).send();
}
pub fn collection_context(record: Option<(i32, i32)>) -> Context {
    record.map(|(seq, stick)| {
        CURRENT_RECORD.try_lock().ok().and_then(|current| current.as_ref()
            .filter(|c| c.record_seq == Some(seq) && c.stick_no == Some(stick)).cloned())
            .unwrap_or(Context { record_seq: Some(seq), stick_no: Some(stick), ..Context::default() })
    }).unwrap_or_default()
}

pub fn start(dir: Option<PathBuf>) {
    let (tx, rx) = mpsc::sync_channel(1024);
    if FILES.set(Files { failed: AtomicBool::new(dir.is_none()), dir, tx, gate: Mutex::new(()),
        dropped: AtomicU64::new(0), reads: tokio::sync::Semaphore::new(1) }).is_err() { return; }
    if std::thread::Builder::new().name("operational-log".into()).spawn(move || writer(rx)).is_err() {
        if let Some(files) = FILES.get() { files.failed.store(true, Ordering::Relaxed); }
    }
}

fn files() -> Result<&'static Files, String> { FILES.get().ok_or_else(|| "Nhật ký chưa sẵn sàng.".into()) }
fn path(files: &Files, index: usize) -> io::Result<PathBuf> {
    Ok(files.dir.as_ref().ok_or_else(|| io::Error::other("log directory unavailable"))?
        .join(format!("operations-{index}.jsonl")))
}
fn write_entry(files: &Files, entry: &Entry) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(entry)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_LINE { return Err(io::Error::other("log entry too large")); }
    let _guard = files.gate.lock().map_err(|_| io::Error::other("log lock"))?;
    let current = path(files, 0)?;
    fs::create_dir_all(current.parent().ok_or_else(|| io::Error::other("log parent"))?)?;
    if fs::metadata(&current).map(|m| m.len()).unwrap_or(0) + bytes.len() as u64 + 1 > MAX_BYTES {
        let oldest = path(files, FILE_COUNT - 1)?;
        match fs::remove_file(oldest) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
        for index in (0..FILE_COUNT - 1).rev() {
            let old = path(files, index)?;
            if old.exists() { fs::rename(old, path(files, index + 1)?)?; }
        }
    }
    // Open per entry: clear/rotation never contend with a long-lived writer handle.
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(current)?;
    if file.metadata()?.len() > 0 {
        file.seek(io::SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last[0] != b'\n' { file.write_all(b"\n")?; }
    }
    file.write_all(&bytes)
}
fn persist(files: &Files, entry: &Entry) {
    files.failed.store(write_entry(files, entry).is_err(), Ordering::Relaxed);
}
fn writer(rx: mpsc::Receiver<Message>) {
    let Some(files) = FILES.get() else { return; };
    let mut repeats: HashMap<String, (Entry, Instant, u64)> = HashMap::new();
    let mut reported_drops = 0;
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(Message::Entry(entry)) => {
                let mut suppressed = false;
                if entry.event == "plc_connect_failed" {
                    // Count every failed attempt, including the first, regardless of reason.
                    // Reserve a separate key so timeout/error alternation cannot split totals.
                    let (_, _, count) = repeats.entry("plc_connect_failed".into())
                        .or_insert_with(|| (entry.clone(), Instant::now(), 0));
                    *count += 1;
                    suppressed = true;
                } else if !matches!(entry.event.as_str(), "plc_connected" | "plc_disconnected")
                    && (entry.level != "INFO" || entry.group == "PLC") {
                    let key = format!("{}:{}:{}:{}:{}", entry.event, entry.actor,
                        entry.detail.as_deref().unwrap_or_default(), entry.message,
                        serde_json::to_string(&entry.context).unwrap_or_default());
                    if let Some((_, _, count)) = repeats.get_mut(&key) { *count += 1; suppressed = true; }
                    else if repeats.len() < 128 { repeats.insert(key, (entry.clone(), Instant::now(), 0)); }
                }
                if !suppressed { persist(files, &entry); }
            }
            Ok(Message::Clear(actor, done)) => {
                let result = (|| -> io::Result<()> {
                    let _guard = files.gate.lock().map_err(|_| io::Error::other("log lock"))?;
                    for index in 0..FILE_COUNT {
                        match fs::remove_file(path(files, index)?) {
                            Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e),
                        }
                    }
                    Ok(())
                })();
                repeats.clear();
                files.failed.store(result.is_err(), Ordering::Relaxed);
                let result = result.map_err(|_| "Không xóa được toàn bộ nhật ký; hãy kiểm tra quyền thư mục.".to_owned());
                if result.is_ok() {
                    persist(files, &Entry::new("INFO", "Ứng dụng", "logs_cleared", "Đã xóa nhật ký hệ thống").actor(actor));
                }
                let _ = done.send(result);
            }
            Ok(Message::Flush(done)) => {
                flush_repeats(files, &mut repeats, true);
                let _ = done.send(());
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {},
        }
        flush_repeats(files, &mut repeats, false);
        let dropped = files.dropped.load(Ordering::Relaxed);
        if dropped > reported_drops {
            persist(files, &Entry::new("WARN", "Ứng dụng", "logs_dropped", "Một số nhật ký đã bị bỏ qua do hàng đợi đầy")
                .detail(format!("count={}", dropped - reported_drops)));
            reported_drops = dropped;
        }
    }
}
fn flush_repeats(files: &Files, repeats: &mut HashMap<String, (Entry, Instant, u64)>, all: bool) {
    repeats.retain(|_, (entry, since, count)| {
        if !all && since.elapsed() < REPEAT_WINDOW { return true; }
        if *count > 0 {
            let message = if entry.event == "plc_connect_failed" {
                format!("Thử kết nối PLC thất bại {} lần trong {} giây", count, since.elapsed().as_secs())
            } else {
                format!("{} · lặp thêm {} lần", entry.message, count)
            };
            let mut summary = Entry::new(&entry.level, &entry.group, &entry.event,
                &message);
            summary.actor = entry.actor.clone(); summary.context = entry.context.clone(); summary.detail = entry.detail.clone();
            if entry.event == "plc_connect_failed" {
                summary.detail = Some(format!("failed_attempts={count}; first_failure={}", entry.detail.as_deref().unwrap_or_default()));
            }
            persist(files, &summary);
        }
        false
    });
}
pub async fn flush() {
    if let Some(files) = FILES.get() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        if files.tx.try_send(Message::Flush(tx)).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(1), rx).await;
        }
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    level: Option<String>,
    group: Option<String>,
    groups: Option<Vec<String>>,
    search: Option<String>,
    events: Option<Vec<String>>,
}
impl Filter {
    fn validate(&mut self) -> Result<(), String> {
        if self.from.zip(self.to).is_some_and(|(from, to)| from >= to) {
            return Err("Khoảng thời gian không hợp lệ.".into());
        }
        if self.search.as_ref().is_some_and(|s| s.len() > 512) { return Err("Nội dung tìm kiếm quá dài.".into()); }
        if self.events.as_ref().is_some_and(|events| events.len() > 16 || events.iter().any(|event| event.len() > 100)) {
            return Err("Bộ lọc sự kiện không hợp lệ.".into());
        }
        self.search = self.search.as_ref().map(|s| s.trim().to_lowercase());
        Ok(())
    }
    fn matches(&self, entry: &Entry) -> bool {
        self.from.is_none_or(|v| entry.at >= v) && self.to.is_none_or(|v| entry.at < v)
            && self.level.as_ref().is_none_or(|v| *v == entry.level)
            && self.group.as_ref().is_none_or(|v| *v == entry.group)
            && self.groups.as_ref().is_none_or(|groups| groups.contains(&entry.group))
            && self.events.as_ref().is_none_or(|events| events.contains(&entry.event))
            && self.search.as_ref().is_none_or(|v| {
                format!("{} {} {} {} {}", entry.message, entry.context.sku.as_deref().unwrap_or_default(),
                    entry.context.record_seq.map(|n| n.to_string()).unwrap_or_default(),
                    entry.context.stick_no.map(|n| n.to_string()).unwrap_or_default(),
                    entry.context.alarm.as_ref().map(|a| format!("{} {} {} State {}",
                        a.m_address.map(|m| format!("M{m}")).unwrap_or_else(|| format!("{} {}", if a.coil_state.is_some() { "Coil" } else { "D" }, a.address)),
                        a.name, a.station.map(|s| match s { 2 => "Trạm BUTT", 3 => "Trạm TIP", 5 => "Trạm tay gắp", _ => "" }).unwrap_or_default(),
                        a.state.map(|s| s.to_string()).unwrap_or_default())).unwrap_or_default()).to_lowercase().contains(v)
            })
    }
}
// Keep handles and byte lengths, not file contents. Rotation/clear may proceed after opening.
fn snapshot(files: &Files) -> Result<Vec<(File, u64)>, String> {
    let _guard = files.gate.lock().map_err(|_| "Không mở được nhật ký.".to_owned())?;
    let mut result = Vec::new();
    for index in (0..FILE_COUNT).rev() {
        match File::open(path(files, index).map_err(|_| "Không xác định được thư mục log.".to_owned())?) {
            Ok(file) => {
                let len = file.metadata().map_err(|_| "Không đọc được nhật ký.".to_owned())?.len();
                result.push((file, len));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {},
            Err(_) => return Err("Không mở được file nhật ký.".into()),
        }
    }
    Ok(result)
}
fn scan(snapshot: &mut [(File, u64)], mut visit: impl FnMut(Entry) -> io::Result<()>) -> Result<(), String> {
    let result = (|| -> io::Result<()> {
        for (file, len) in snapshot {
            file.rewind()?;
            let mut reader = BufReader::new(file.take(*len));
            let mut line = Vec::with_capacity(1024);
            loop {
                line.clear();
                let mut oversized = false;
                let mut complete = false;
                loop {
                    let chunk = reader.fill_buf()?;
                    if chunk.is_empty() { break; }
                    let end = chunk.iter().position(|b| *b == b'\n');
                    let used = end.map_or(chunk.len(), |i| i + 1);
                    if line.len() + used <= MAX_LINE && !oversized { line.extend_from_slice(&chunk[..used]); }
                    else { oversized = true; }
                    reader.consume(used);
                    if end.is_some() { complete = true; break; }
                }
                if !complete { break; } // Ignore a partial last line, including snapshots during writes.
                if !oversized {
                    if let Ok(entry) = serde_json::from_slice::<Entry>(&line) { visit(entry)?; }
                }
            }
        }
        Ok(())
    })();
    result.map_err(|_| "Không đọc hoặc xuất được file nhật ký.".into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page { items: Vec<Entry>, total: usize, write_failed: bool, dropped: u64 }

#[tauri::command]
pub async fn logs_list(auth: State<'_, Auth>, db: State<'_, DbPool>, mut filter: Filter, page: usize) -> Result<Page, String> {
    let _access = auth.require(&db, Role::Operator).await?;
    filter.validate()?;
    let files = files()?;
    // Queue competing readers instead of failing when another view is reading/exporting.
    let read = files.reads.acquire().await.map_err(|_| "Không đọc được nhật ký.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || -> Result<Page, String> {
        let _read = read; // Keep the permit until the scan ends, even if the caller is cancelled.
        let mut snapshot = snapshot(files)?;
        let mut total = 0usize;
        scan(&mut snapshot, |e| { if filter.matches(&e) { total += 1; } Ok(()) })?;
        let end = total.saturating_sub(page.saturating_sub(1).saturating_mul(50));
        let start = end.saturating_sub(50);
        let mut index = 0;
        let mut items = Vec::with_capacity(50);
        scan(&mut snapshot, |mut e| {
            if filter.matches(&e) {
                if index >= start && index < end { e.detail = None; items.push(e); }
                index += 1;
            }
            Ok(())
        })?;
        items.reverse();
        Ok(Page { items, total, write_failed: files.failed.load(Ordering::Relaxed), dropped: files.dropped.load(Ordering::Relaxed) })
    }).await.map_err(|_| "Không đọc được nhật ký.".to_owned())?
}

#[tauri::command]
pub async fn logs_detail(auth: State<'_, Auth>, db: State<'_, DbPool>, id: String) -> Result<Entry, String> {
    let _access = auth.require(&db, Role::Leader).await?;
    let files = files()?;
    let read = files.reads.acquire().await.map_err(|_| "Không đọc được nhật ký.".to_owned())?;
    let entry = tauri::async_runtime::spawn_blocking(move || {
        let _read = read;
        let mut found = None;
        scan(&mut snapshot(files)?, |e| { if e.id == id { found = Some(e); } Ok(()) })?;
        found.ok_or_else(|| "Nhật ký không còn được lưu.".to_owned())
    }).await.map_err(|_| "Không đọc được chi tiết nhật ký.".to_owned())??;
    drop(_access);
    let _recheck = auth.require(&db, Role::Leader).await?;
    Ok(entry)
}

#[tauri::command]
pub async fn logs_export(app: tauri::AppHandle, auth: State<'_, Auth>, db: State<'_, DbPool>, mut filter: Filter) -> Result<Option<usize>, String> {
    { let _access = auth.require(&db, Role::Leader).await?; }
    filter.validate()?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_file_name("golf-report-logs.jsonl").add_filter("Nhật ký", &["jsonl"])
        .save_file(move |path| { let _ = tx.send(path); });
    let Some(destination) = rx.await.map_err(|_| "Không mở được hộp thoại lưu.".to_owned())? else { return Ok(None); };
    let destination = destination.into_path().map_err(|_| "Đường dẫn lưu không hợp lệ.".to_owned())?;
    let _access = auth.require(&db, Role::Leader).await?;
    let actor = _access.log_actor();
    let files = files()?;
    let read = files.reads.acquire().await.map_err(|_| "Không đọc được nhật ký.".to_owned())?;
    let count = tauri::async_runtime::spawn_blocking(move || -> Result<usize, String> {
        let _read = read;
        // Prevent overwriting the source logs (including aliases/symlinks to their directory).
        let parent = destination.parent().and_then(|p| p.canonicalize().ok()).ok_or_else(|| "Thư mục xuất không hợp lệ.".to_owned())?;
        let log_dir = files.dir.as_ref().and_then(|p| p.canonicalize().ok());
        if log_dir.as_ref() == Some(&parent) { return Err("Hãy xuất ra ngoài thư mục nhật ký ứng dụng.".into()); }
        let mut snapshot = snapshot(files)?;
        if let Ok(target) = destination.canonicalize() {
            if log_dir.as_ref().is_some_and(|dir| target.starts_with(dir)) { return Err("Không được ghi đè nhật ký ứng dụng.".into()); }
        }
        let mut output = io::BufWriter::new(File::create(destination).map_err(|_| "Không tạo được file xuất.".to_owned())?);
        let mut count = 0;
        scan(&mut snapshot, |e| {
            if filter.matches(&e) { serde_json::to_writer(&mut output, &e)?; output.write_all(b"\n")?; count += 1; }
            Ok(())
        })?;
        output.flush().map_err(|_| "Không hoàn tất được file xuất.".to_owned())?;
        Ok(count)
    }).await.map_err(|_| "Không xuất được nhật ký.".to_owned())??;
    Entry::new("INFO", "Ứng dụng", "logs_exported", "Đã xuất nhật ký theo bộ lọc").actor(actor).send();
    Ok(Some(count))
}

#[tauri::command]
pub async fn logs_clear(auth: State<'_, Auth>, db: State<'_, DbPool>) -> Result<(), String> {
    let _access = auth.require(&db, Role::Admin).await?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    files()?.tx.try_send(Message::Clear(_access.log_actor(), tx)).map_err(|_| "Hàng đợi nhật ký đang bận.".to_owned())?;
    rx.await.map_err(|_| "Không xóa được nhật ký.".to_owned())?
}

#[tauri::command]
pub async fn logs_open_folder(auth: State<'_, Auth>, db: State<'_, DbPool>) -> Result<(), String> {
    let _access = auth.require(&db, Role::Admin).await?;
    let dir = files()?.dir.clone().ok_or_else(|| "Không xác định được thư mục log.".to_owned())?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        #[cfg(target_os = "windows")]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut c = std::process::Command::new("explorer.exe");
            c.creation_flags(0x08000000); c
        };
        #[cfg(target_os = "linux")]
        let mut command = std::process::Command::new("xdg-open");
        #[cfg(target_os = "macos")]
        let mut command = std::process::Command::new("open");
        command.arg(dir).spawn().map_err(|_| "Không mở được thư mục log.".to_owned())?;
        Ok(())
    }).await.map_err(|_| "Không mở được thư mục log.".to_owned())?
}

#[tauri::command]
pub async fn logs_frontend_event(auth: State<'_, Auth>, db: State<'_, DbPool>, event: String, operation: String, sku: Option<String>, source_sku: Option<String>) -> Result<(), String> {
    // No arbitrary messages/errors/actors from JS; in particular no passwords, URLs or stacks.
    let (minimum, level, group, message) = match event.as_str() {
        "recipe_copied" => (Role::Leader, "INFO", "Recipe", "Đã sao chép công thức vào bản nháp; chưa lưu hoặc nạp PLC"),
        "recipe_copy_failed" => (Role::Leader, "ERROR", "Recipe", "Không sao chép được công thức vào bản nháp"),
        "excel_failed" => (Role::Operator, "ERROR", "Frontend", "Tạo hoặc xuất Excel thất bại"),
        "pdf_failed" => (Role::Operator, "ERROR", "Frontend", "Xuất PDF báo cáo thất bại"),
        "load_failed" => (Role::Operator, "ERROR", "Frontend", "Không tải được dữ liệu trên giao diện"),
        "events_failed" => (Role::Operator, "WARN", "Frontend", "Không đăng ký được cập nhật trực tiếp"),
        _ => return Err("Loại nhật ký không hợp lệ.".into()),
    };
    let _access = auth.require(&db, minimum).await?;
    let operation = match operation.as_str() {
        "report" | "history" | "measurement" | "recipe" | "catalog" | "production" | "plc" | "database" | "app_info" | "auth" | "events" | "alarm" => operation,
        _ => return Err("Thao tác nhật ký không hợp lệ.".into()),
    };
    let safe_sku = |value: Option<String>| value.filter(|s| s.len() <= 20 && s.is_ascii() && !s.chars().any(char::is_control));
    let actor = if minimum == Role::Operator { auth.hold_session().await.log_actor() } else { _access.log_actor() };
    Entry::new(level, group, &format!("frontend_{event}"), message).actor(actor)
        .context(Context { sku: safe_sku(sku), ..Context::default() })
        .detail(format!("operation={operation}; source_sku={}", safe_sku(source_sku).unwrap_or_default())).send();
    Ok(())
}
