use super::protocol::*;
pub(super) use super::transport::Incoming;
use super::transport::{AutomationTransport, REQUEST_QUEUE_CAPACITY, TransportAdmission};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) struct Server {
    instance: Instance,
    incoming: Receiver<Incoming>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    registry: PathBuf,
    admission: Arc<TransportAdmission>,
    active: Arc<AtomicUsize>,
}
fn uid() -> u32 {
    unsafe { libc::geteuid() }
}
fn private_dir() -> Result<PathBuf, BridgeError> {
    // Explicit per-task registries keep controllable endpoints with QA artifacts.
    // The unset default remains interoperable with already running GUI instances.
    let dir = std::env::var_os("CELL_EDITOR_AUTOMATION_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp").join(format!("cell-editor-baseline-1-{}", uid())));
    if !dir.is_absolute() {
        return Err(BridgeError::new(
            "invalid_request",
            "automation registry must be an absolute path",
        ));
    }
    private_dir_at(dir)
}
fn private_dir_at(dir: PathBuf) -> Result<PathBuf, BridgeError> {
    // Publish the directory with its final private mode: concurrent starters must
    // never observe a default-mode directory between mkdir and chmod.
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let meta = fs::symlink_metadata(&dir)?;
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || meta.uid() != uid()
        || meta.mode() & 0o077 != 0
    {
        return Err(BridgeError::new(
            "permission_denied",
            "instance directory must be a same-user private directory",
        ));
    }
    Ok(dir)
}
fn same_user(stream: &UnixStream) -> bool {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd"
    ))]
    {
        let mut peer = 0;
        let mut group = 0;
        unsafe { libc::getpeereid(stream.as_raw_fd(), &mut peer, &mut group) == 0 && peer == uid() }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut credentials as *mut _ as *mut libc::c_void,
                &mut len,
            ) == 0
                && credentials.uid == uid()
        }
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "linux",
        target_os = "android"
    )))]
    {
        false
    }
}
pub(super) fn read_line<R: BufRead>(
    reader: &mut R,
    limit: usize,
) -> Result<Option<Vec<u8>>, BridgeError> {
    read_line_checked(reader, limit, || Ok(()), false)
}
/// Keep one framing/budget implementation for clients and controlled ingress.
/// Only ingress retries read slices, and its check enforces an absolute deadline.
fn read_line_checked<R: BufRead>(
    reader: &mut R,
    limit: usize,
    mut check: impl FnMut() -> Result<(), BridgeError>,
    retry_read_slices: bool,
) -> Result<Option<Vec<u8>>, BridgeError> {
    let mut bytes = Vec::new();
    loop {
        check()?;
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error)
                if retry_read_slices
                    && matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        // Check after every read as well: even a newline arriving after the
        // deadline or pause must not be decoded and admitted.
        check()?;
        if available.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Err(BridgeError::new(
                    "invalid_request",
                    "unterminated JSON line",
                ))
            };
        }
        let length = available
            .iter()
            .position(|&b| b == b'\n')
            .map(|i| i + 1)
            .unwrap_or(available.len());
        if bytes.len() + length > limit {
            return Err(BridgeError::new(
                "budget_exceeded",
                "JSON message too large",
            ));
        }
        let ends = available[length - 1] == b'\n';
        bytes.extend_from_slice(&available[..length]);
        reader.consume(length);
        if ends {
            return Ok(Some(bytes));
        }
    }
}
const INGRESS_FRAME_BUDGET: Duration = Duration::from_secs(5);
const INGRESS_READ_SLICE: Duration = Duration::from_millis(100);

fn read_ingress(
    stream: UnixStream,
    admission: &TransportAdmission,
    stop: &AtomicBool,
    generation: usize,
    budget: Duration,
    slice: Duration,
) -> Result<Option<Vec<u8>>, BridgeError> {
    stream.set_read_timeout(Some(slice.min(budget)))?;
    let timeout_control = stream.try_clone()?;
    let started = Instant::now();
    read_line_checked(
        &mut BufReader::new(stream),
        MAX_MESSAGE_BYTES,
        || {
            if stop.load(Ordering::Acquire) {
                return Err(BridgeError::new(
                    "instance_changed",
                    "host stopped before request admission",
                ));
            }
            if !admission.accepts_ingress_generation(generation) {
                return Err(BridgeError::new(
                    "busy",
                    "host is closing; request was not admitted",
                ));
            }
            let elapsed = started.elapsed();
            if elapsed >= budget {
                return Err(BridgeError::new(
                    "transport",
                    "request frame deadline elapsed; request was not admitted",
                ));
            }
            // The final read slice cannot extend the absolute frame deadline.
            let remaining = budget - elapsed;
            if remaining < slice {
                timeout_control.set_read_timeout(Some(remaining))?;
            }
            Ok(())
        },
        true,
    )
}
fn serve(
    mut stream: UnixStream,
    queue: SyncSender<Incoming>,
    wake: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
    startup: &str,
    admission: &TransportAdmission,
    ingress_generation: usize,
) {
    let mut response_started = false;
    let result: Result<(), BridgeError> = (|| {
        // Darwin accepted sockets can inherit listener nonblocking mode.
        stream.set_nonblocking(false)?;
        if !same_user(&stream) {
            return Err(BridgeError::new(
                "permission_denied",
                "peer identity rejected",
            ));
        }
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let bytes = read_ingress(
            stream.try_clone()?,
            admission,
            &stop,
            ingress_generation,
            INGRESS_FRAME_BUDGET,
            INGRESS_READ_SLICE,
        )?
        .ok_or_else(|| BridgeError::new("invalid_request", "empty request"))?;
        let envelope = super::editor_ui_protocol::decode_envelope(&bytes)?;
        envelope.validate()?;
        if envelope.instance != startup {
            return Err(BridgeError::new(
                "instance_changed",
                "request belongs to another host startup",
            ));
        }
        let request_id = envelope.request_id.clone();
        let (response, rx) = mpsc::sync_channel(1);
        let reply = match admission.enqueue_ingress(
            &queue,
            Incoming { envelope, response },
            ingress_generation,
        ) {
            Ok(()) => {
                wake();
                let started = Instant::now();
                loop {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(v) => break v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break Err(BridgeError::new("instance_changed", "host stopped"));
                        }
                        Err(_) if stop.load(Ordering::Acquire) => {
                            break Err(BridgeError::new("instance_changed", "host stopped"));
                        }
                        Err(_) if started.elapsed() >= Duration::from_secs(30) => {
                            break Err(BridgeError::new("transport", "host response timed out; query the original operation before retrying").with_operation(request_id.clone()));
                        }
                        Err(_) => {}
                    }
                }
            }
            Err(error) => Err(error),
        };
        let response = ResponseEnvelope::new(Some(request_id.clone()), reply);
        let mut bytes = encode_bounded(&response, MAX_RESULT_BYTES).unwrap_or_else(|_| {
            serde_json::to_vec(&ResponseEnvelope::new(
                Some(request_id.clone()),
                Err(BridgeError::new(
                    "result_too_large",
                    "complete result exceeds transport budget; query author state and do not replay",
                )
                .with_operation(request_id)),
            ))
            .unwrap_or_else(|_| b"{\"error\":{\"code\":\"result_too_large\"}}".to_vec())
        });
        bytes.push(b'\n');
        response_started = true;
        stream.write_all(&bytes)?;
        Ok(())
    })();
    if let Err(error) = result {
        // A partial response must end with disconnect, never a second JSON document.
        if response_started {
            return;
        }
        if let Ok(mut bytes) = serde_json::to_vec(&ResponseEnvelope::new(None, Err(error))) {
            bytes.push(b'\n');
            let _ = stream.write_all(&bytes);
        }
    }
}
impl Server {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, BridgeError> {
        Self::start_bound(wake, None)
    }
    pub fn start_headless(
        wake: Arc<dyn Fn() + Send + Sync>,
        project: db::ProjectId,
        writable: bool,
    ) -> Result<Self, BridgeError> {
        Self::start_bound(wake, Some((project, writable)))
    }
    fn start_bound(
        wake: Arc<dyn Fn() + Send + Sync>,
        binding: Option<(db::ProjectId, bool)>,
    ) -> Result<Self, BridgeError> {
        let dir = private_dir()?;
        let id = uuid::Uuid::new_v4().to_string();
        let socket = dir.join(format!("{id}.sock"));
        let registry = dir.join(format!("{id}.json"));
        let listener = UnixListener::bind(&socket)?;
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let instance = Instance {
            schema_id: INSTANCE_SCHEMA_ID.into(),
            protocol: PROTOCOL_VERSION,
            instance: id,
            pid: std::process::id(),
            started_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            executable: std::env::current_exe()?.display().to_string(),
            build: {
                let metadata = fs::metadata(std::env::current_exe()?)?;
                format!(
                    "cell_editor {}:{}:{}",
                    env!("CARGO_PKG_VERSION"),
                    metadata.len(),
                    metadata
                        .modified()?
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                )
            },
            socket: socket.display().to_string(),
            host_kind: if binding.is_some() {
                HostKind::HeadlessSession
            } else {
                HostKind::Gui
            },
            project: binding.map(|(project, _)| project),
            writable: binding.map(|(_, writable)| writable),
        };
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&registry)?;
        let registry_bytes = serde_json::to_vec(&instance)
            .map_err(|e| BridgeError::new("internal", format!("failed to encode instance registry: {e}")))?;
        file.write_all(&registry_bytes)?;
        let (tx, incoming) = mpsc::sync_channel(REQUEST_QUEUE_CAPACITY);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let startup = instance.instance.clone();
        let admission = Arc::new(TransportAdmission::new());
        let active = Arc::new(AtomicUsize::new(0));
        let worker_admission = admission.clone();
        let worker_active = active.clone();
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                // Accept and count under the same barrier used by enqueue/close.
                // Pausing waits for every accepted stream to enter the drain count.
                let accepting = worker_admission
                    .accepting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if !*accepting {
                    drop(accepting);
                    thread::sleep(Duration::from_millis(10));
                    continue;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        if worker_active.load(Ordering::Acquire) >= 8 {
                            continue;
                        }
                        worker_active.fetch_add(1, Ordering::AcqRel);
                        let ingress_generation = worker_admission.ingress_generation();
                        drop(accepting);
                        let (tx, wake, stop, active) = (
                            tx.clone(),
                            wake.clone(),
                            worker_stop.clone(),
                            worker_active.clone(),
                        );
                        let startup = startup.clone();
                        let admission = worker_admission.clone();
                        thread::spawn(move || {
                            serve(
                                stream,
                                tx,
                                wake.clone(),
                                stop,
                                &startup,
                                &admission,
                                ingress_generation,
                            );
                            // Response bytes (or determinate disconnect) are delivered
                            // before Host may observe the transport as fully drained.
                            active.fetch_sub(1, Ordering::AcqRel);
                            wake();
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        drop(accepting);
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            instance,
            incoming,
            stop,
            worker: Some(worker),
            registry,
            admission,
            active,
        })
    }
}
impl AutomationTransport for Server {
    fn instance(&self) -> &Instance {
        &self.instance
    }

    fn try_recv(&mut self) -> Result<Incoming, mpsc::TryRecvError> {
        let incoming = self.incoming.try_recv()?;
        self.admission.received();
        Ok(incoming)
    }
    fn set_accepting_requests(&mut self, accepting: bool) {
        self.admission.set_accepting(accepting);
    }
    fn has_pending_requests(&self) -> bool {
        self.admission.has_pending() || self.active.load(Ordering::Acquire) != 0
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.instance.socket);
        let _ = fs::remove_file(&self.registry);
    }
}
fn verify_private_file(path: &Path, socket: bool) -> Result<(), BridgeError> {
    let parent = private_dir()?;
    if path.parent() != Some(parent.as_path()) {
        return Err(BridgeError::new(
            "permission_denied",
            "endpoint outside instance directory",
        ));
    }
    let meta = fs::symlink_metadata(path)?;
    use std::os::unix::fs::FileTypeExt;
    if meta.uid() != uid()
        || meta.mode() & 0o077 != 0
        || meta.file_type().is_symlink()
        || (socket && !meta.file_type().is_socket())
        || (!socket && !meta.is_file())
    {
        return Err(BridgeError::new(
            "permission_denied",
            "invalid endpoint identity or permissions",
        ));
    }
    Ok(())
}
fn registered_instances() -> Result<Vec<Instance>, BridgeError> {
    let mut result = Vec::new();
    for file in fs::read_dir(private_dir()?)?.take(256) {
        let path = file?.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        if let Err(error) = verify_private_file(&path, false) {
            // Hosts may retire while discovery enumerates their registry entries.
            if error.code == "transport" {
                continue;
            }
            return Err(error);
        }
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if metadata.len() > 16384 {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        if bytes.len() > 16384 {
            continue;
        }
        let Ok(instance) = serde_json::from_slice::<Instance>(&bytes) else {
            continue;
        };
        if instance.validate().is_err()
            || path.file_stem().and_then(|v| v.to_str()) != Some(instance.instance.as_str())
            || verify_private_file(Path::new(&instance.socket), true).is_err()
        {
            continue;
        }
        if unsafe { libc::kill(instance.pid as libc::pid_t, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM)
        {
            continue;
        }
        result.push(instance);
    }
    result.sort_by_key(|i| i.started_unix_ms);
    Ok(result)
}
/// Legacy GUI discovery stays GUI-only, including explicit `--instance` selection.
pub fn instances() -> Result<Vec<Instance>, BridgeError> {
    Ok(registered_instances()?
        .into_iter()
        .filter(|i| i.host_kind == HostKind::Gui)
        .collect())
}
pub fn sessions() -> Result<Vec<Instance>, BridgeError> {
    Ok(registered_instances()?
        .into_iter()
        .filter(|i| i.host_kind == HostKind::HeadlessSession)
        .collect())
}
pub fn select_session(id: &str) -> Result<Instance, BridgeError> {
    select_session_with_attach(id, |instance| request(instance, Request::Attach).map(drop))
}

fn select_session_with_attach(
    id: &str,
    attach: impl FnOnce(&Instance) -> Result<(), BridgeError>,
) -> Result<Instance, BridgeError> {
    uuid::Uuid::parse_str(id).map_err(|_| {
        BridgeError::new(
            "invalid_request",
            "session selector must be an exact startup UUID",
        )
    })?;
    let instance = sessions()?
        .into_iter()
        .find(|instance| instance.instance == id)
        .ok_or_else(|| {
            BridgeError::new(
                "instance_changed",
                "selected headless session startup is unavailable",
            )
        })?;
    // Registry/PID liveness alone cannot prove the listening host's startup.
    attach(&instance).map_err(|error| {
        if error.code == "transport" {
            BridgeError::new(
                "instance_changed",
                "selected headless session endpoint is unavailable",
            )
        } else {
            error
        }
    })?;
    Ok(instance)
}

/// Per-invocation connection to one verified startup. Every request still
/// opens an authenticated socket and the Host checks the grant on delivery.
#[derive(Default)]
pub struct NativeClient {
    attachment: Option<VerifiedAttachment>,
}

struct VerifiedAttachment {
    instance: Instance,
    grant: String,
    checked_capabilities: Option<serde_json::Value>,
}

impl NativeClient {
    pub fn select_session(&mut self, id: &str) -> Result<Instance, BridgeError> {
        select_session_with_attach(id, |instance| self.attachment(instance).map(drop))
    }

    pub fn checked_capabilities(
        &mut self,
        instance: &Instance,
    ) -> Result<Option<serde_json::Value>, BridgeError> {
        Ok(self.attachment(instance)?.checked_capabilities.clone())
    }

    pub fn request(&mut self, instance: &Instance, request: Request) -> Reply {
        if matches!(request, Request::Attach) {
            return self::request(instance, request);
        }
        with_receipt_operation(request, |request| {
            let grant = self.attachment(instance)?.grant.clone();
            // A stale grant or unknown write outcome ends this request. The
            // invocation never obtains a new grant to replay the request.
            exchange(instance, Some(grant), request)
        })
    }

    pub fn wait_operation(
        &mut self,
        instance: &Instance,
        operation: &str,
        timeout_ms: u64,
    ) -> Reply {
        super::mcp::wait_operation_with_request(operation, timeout_ms, || {
            self.request(
                instance,
                Request::Operation {
                    operation: operation.into(),
                },
            )
        })
    }

    fn attachment(&mut self, instance: &Instance) -> Result<&VerifiedAttachment, BridgeError> {
        if self.attachment.is_none() {
            let reply = exchange(instance, None, Request::Attach)?;
            validate_attached_instance(instance, &reply)?;
            let grant = attach_grant(&reply)?;
            let checked_capabilities = reply
                .get("capabilities")
                .filter(|value| value.is_object())
                .map(|value| {
                    serde_json::json!({
                        "strict_author_context": value["strict_author_context"],
                        "checked_request_method": value["checked_request_method"],
                        "optional_checked_runtime": value["optional_checked_runtime"],
                    })
                });
            self.attachment = Some(VerifiedAttachment {
                instance: instance.clone(),
                grant,
                checked_capabilities,
            });
        }
        let attached = self.attachment.as_ref().expect("attached");
        if &attached.instance != instance {
            return Err(BridgeError::new(
                "instance_changed",
                "client invocation is bound to another editor startup",
            ));
        }
        Ok(attached)
    }
}

fn exchange(instance: &Instance, grant: Option<String>, request: Request) -> Reply {
    instance.validate()?;
    verify_private_file(Path::new(&instance.socket), true)?;
    let mut stream = UnixStream::connect(&instance.socket)?;
    if !same_user(&stream) {
        return Err(BridgeError::new(
            "permission_denied",
            "server peer rejected",
        ));
    }
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let envelope = Envelope {
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        request_id: uuid::Uuid::new_v4().to_string(),
        instance: instance.instance.clone(),
        grant,
        request,
    };
    let request_id = envelope.request_id.clone();
    let mut bytes = serde_json::to_vec(&envelope)
        .map_err(|e| BridgeError::new("invalid_request", format!("failed to encode request: {e}")))?;
    if bytes.len() + 1 > MAX_MESSAGE_BYTES {
        return Err(BridgeError::new(
            "budget_exceeded",
            "request exceeds budget",
        ));
    }
    bytes.push(b'\n');
    stream
        .write_all(&bytes)
        .map_err(|e| BridgeError::from(e).with_operation(request_id.clone()))?;
    let response = read_line(&mut BufReader::new(stream), MAX_RESULT_BYTES)
        .map_err(|e| e.with_operation(request_id.clone()))?
        .ok_or_else(|| {
            BridgeError::new(
                "transport",
                "server disconnected; query operation before any retry",
            )
            .with_operation(request_id.clone())
        })?;
    let response: ResponseEnvelope = serde_json::from_slice(&response).map_err(|e| {
        BridgeError::new("transport", e.to_string()).with_operation(request_id.clone())
    })?;
    response
        .validate(&request_id)
        .map_err(|e| e.with_operation(request_id))?;
    response.reply
}
pub fn request(instance: &Instance, request: Request) -> Reply {
    request_with_exchange(request, |grant, request| {
        let attaching = matches!(request, Request::Attach);
        let reply = exchange(instance, grant, request)?;
        if attaching && instance.host_kind == HostKind::HeadlessSession {
            validate_attached_instance(instance, &reply)?;
        }
        Ok(reply)
    })
}
fn validate_attached_instance(
    expected: &Instance,
    attached: &serde_json::Value,
) -> Result<(), BridgeError> {
    let actual: Instance =
        serde_json::from_value(attached.get("instance").cloned().unwrap_or_default())
            .map_err(|_| BridgeError::new("instance_changed", "attach omitted its host binding"))?;
    actual.validate()?;
    if &actual != expected {
        return Err(BridgeError::new(
            "instance_changed",
            "attach binding differs from selected startup",
        ));
    }
    Ok(())
}
fn request_with_exchange(
    request: Request,
    mut exchange: impl FnMut(Option<String>, Request) -> Reply,
) -> Reply {
    with_receipt_operation(request, |request| {
        if matches!(request, Request::Attach) {
            return exchange(None, request);
        }
        let attached = exchange(None, Request::Attach)?;
        exchange(Some(attach_grant(&attached)?), request)
    })
}

fn attach_grant(attached: &serde_json::Value) -> Result<String, BridgeError> {
    attached
        .get("grant")
        .and_then(|value| value.as_str())
        .map(str::to_owned)
        .ok_or_else(|| BridgeError::new("transport", "attach did not return a grant"))
}

fn with_receipt_operation(request: Request, send: impl FnOnce(Request) -> Reply) -> Reply {
    // Receipt RPCs have a reader envelope of their own. Its ID must never replace
    // the already known operation whose result the caller is recovering.
    let receipt_operation = match &request {
        Request::Operation { operation } | Request::OperationAck { operation } => {
            Some(operation.clone())
        }
        _ => None,
    };
    send(request).map_err(|error| match receipt_operation {
        Some(operation) => error.with_operation(operation),
        None => error,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn invocation_attaches_once_and_preserves_original_receipt_on_revocation() {
        let server = Server::start(Arc::new(|| {})).unwrap();
        let instance = server.instance.clone();
        let operation = uuid::Uuid::new_v4().to_string();
        let expected_operation = operation.clone();
        let client = thread::spawn(move || {
            let mut client = NativeClient::default();
            let capabilities = client.checked_capabilities(&instance).unwrap().unwrap();
            assert_eq!(
                capabilities,
                json!({
                    "strict_author_context":true,
                    "checked_request_method":"checked",
                    "optional_checked_runtime":["run.start"],
                })
            );
            let context = AuthorContext {
                host_startup: instance.instance.clone(),
                session_generation: 1,
                project: project(),
                published_revision: cell_project::ProjectRevision::INITIAL,
                author_cursor: None,
            };
            let reply = client
                .request(
                    &instance,
                    Request::Checked {
                        expected_context: context,
                        request: Box::new(Request::SaveAll {
                            expected_revision: cell_project::ProjectRevision::INITIAL,
                        }),
                    },
                )
                .unwrap();
            assert_eq!(reply["operation"], expected_operation);

            let error = client
                .wait_operation(&instance, &expected_operation, 1000)
                .unwrap_err();
            assert_eq!(error.code, "authentication_required");
            assert_eq!(
                error.operation.as_deref(),
                Some(expected_operation.as_str())
            );

            let mut foreign = instance.clone();
            foreign.build = "foreign build".into();
            assert_eq!(
                client.request(&foreign, Request::State).unwrap_err().code,
                "instance_changed",
            );
        });
        let receive = || {
            server
                .incoming
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
        };
        let attached = receive();
        assert!(matches!(attached.envelope.request, Request::Attach));
        assert!(attached.envelope.grant.is_none());
        attached
            .response
            .send(Ok(json!({
                "instance":server.instance,
                "grant":"original-grant",
                "capabilities":{
                    "strict_author_context":true,
                    "checked_request_method":"checked",
                    "optional_checked_runtime":["run.start"],
                    "effective_authoring":{"commands":[]},
                },
            })))
            .unwrap();
        let submitted = receive();
        assert_eq!(submitted.envelope.grant.as_deref(), Some("original-grant"));
        assert!(matches!(
            submitted.envelope.request,
            Request::Checked { .. }
        ));
        let pending = json!({"operation":operation,"receipt":{"state":"pending"}});
        submitted.response.send(Ok(pending.clone())).unwrap();
        for reply in [
            Ok(pending),
            Err(BridgeError::new(
                "authentication_required",
                "rotation invalidated the original grant",
            )),
        ] {
            let polled = receive();
            assert_eq!(polled.envelope.grant.as_deref(), Some("original-grant"));
            assert!(
                matches!(polled.envelope.request, Request::Operation { operation: id } if id == operation)
            );
            polled.response.send(reply).unwrap();
        }
        client.join().unwrap();
        assert!(server.incoming.try_recv().is_err());
    }

    #[test]
    fn ingress_absolute_deadline_rejects_continuing_partial_progress_and_late_newline() {
        use std::cell::Cell;
        use std::rc::Rc;
        struct Progress {
            bytes: &'static [u8],
            now: Rc<Cell<Duration>>,
            step: Duration,
        }
        impl std::io::Read for Progress {
            fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
                self.now.set(self.now.get() + self.step);
                if output.is_empty() || self.bytes.is_empty() {
                    return Ok(0);
                }
                output[0] = self.bytes[0];
                self.bytes = &self.bytes[1..];
                Ok(1)
            }
        }
        for bytes in [&b"{       }\n"[..], &b"{}\n"[..]] {
            let now = Rc::new(Cell::new(Duration::ZERO));
            let mut reader = BufReader::with_capacity(
                1,
                Progress {
                    bytes,
                    now: now.clone(),
                    step: Duration::from_millis(4),
                },
            );
            let result = read_line_checked(
                &mut reader,
                MAX_MESSAGE_BYTES,
                || {
                    if now.get() >= Duration::from_millis(10) {
                        Err(BridgeError::new("transport", "frame deadline"))
                    } else {
                        Ok(())
                    }
                },
                true,
            );
            assert_eq!(result.unwrap_err().code, "transport");
            assert_eq!(now.get(), Duration::from_millis(12));
        }
    }
    #[test]
    fn real_socket_trickle_cannot_extend_absolute_frame_budget() {
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let admission = Arc::new(TransportAdmission::new());
        let (done, result) = mpsc::sync_channel(1);
        let worker = thread::spawn(move || {
            let started = Instant::now();
            let frame = read_ingress(
                reader,
                &admission,
                &AtomicBool::new(false),
                0,
                Duration::from_millis(80),
                Duration::from_millis(10),
            );
            done.send((started.elapsed(), frame)).unwrap();
        });
        writer.set_nonblocking(true).unwrap();
        let started = Instant::now();
        let (elapsed, frame) = loop {
            if let Ok(result) = result.try_recv() {
                break result;
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "trickle reader did not expire"
            );
            let _ = writer.write_all(b" ");
            thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(frame.unwrap_err().code, "transport");
        assert!(elapsed >= Duration::from_millis(80));
        assert!(elapsed < Duration::from_secs(2));
        worker.join().unwrap();
    }
    #[test]
    fn paused_partial_socket_frame_gets_busy_without_newline_and_does_not_enqueue() {
        let mut server = Server::start(Arc::new(|| {})).unwrap();
        let mut stream = UnixStream::connect(&server.instance.socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream.write_all(b"{\"schema_id\":").unwrap();
        until(|| server.active.load(Ordering::Acquire) == 1);
        let paused = Instant::now();
        server.set_accepting_requests(false);
        // Resume immediately: a refused close must not resurrect the old reader.
        server.set_accepting_requests(true);
        let response: ResponseEnvelope = serde_json::from_slice(
            &read_line(&mut BufReader::new(stream), MAX_RESULT_BYTES)
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(response.reply.unwrap_err().code, "busy");
        assert!(paused.elapsed() < Duration::from_secs(2));
        assert!(matches!(server.try_recv(), Err(mpsc::TryRecvError::Empty)));
        until(|| !server.has_pending_requests());
    }
    fn until(mut condition: impl FnMut() -> bool) {
        let started = Instant::now();
        while !condition() {
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "transport condition timed out"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
    #[test]
    fn close_barrier_drains_accepted_readers_and_socket_replies_before_retirement() {
        let mut server = Server::start(Arc::new(|| {})).unwrap();
        let mut stream = UnixStream::connect(&server.instance.socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream.write_all(b"{").unwrap();
        until(|| server.active.load(Ordering::Acquire) == 1);
        server.set_accepting_requests(false);
        let reply: ResponseEnvelope = serde_json::from_slice(
            &read_line(&mut BufReader::new(stream), MAX_RESULT_BYTES)
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        reply.validate("unadmitted-reader").unwrap();
        assert_eq!(reply.reply.unwrap_err().code, "busy");
        assert!(matches!(server.try_recv(), Err(mpsc::TryRecvError::Empty)));
        until(|| !server.has_pending_requests());

        server.set_accepting_requests(true);
        let instance = server.instance.clone();
        let client = thread::spawn(move || request(&instance, Request::Attach));
        let mut incoming = None;
        until(|| {
            incoming = server.try_recv().ok();
            incoming.is_some()
        });
        server.set_accepting_requests(false);
        // The queue is empty after consumption, but response delivery is still live.
        assert!(server.has_pending_requests());
        let payload = "r".repeat(2 * 1024 * 1024);
        incoming
            .unwrap()
            .response
            .send(Ok(serde_json::json!({"payload":payload})))
            .unwrap();
        assert_eq!(
            client.join().unwrap().unwrap()["payload"]
                .as_str()
                .unwrap()
                .len(),
            payload.len()
        );
        until(|| !server.has_pending_requests());
    }
    fn project() -> db::ProjectId {
        cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator)
    }
    #[test]
    fn headless_registry_is_private_bound_and_excluded_from_gui_discovery() {
        let server = Server::start_headless(Arc::new(|| {}), project(), true).unwrap();
        let instance = server.instance.clone();
        assert_eq!(instance.host_kind, HostKind::HeadlessSession);
        assert_eq!(instance.writable, Some(true));
        assert!(instance.project.is_some());
        assert_eq!(
            fs::metadata(&instance.socket).unwrap().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&server.registry).unwrap().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(server.registry.parent().unwrap())
                .unwrap()
                .mode()
                & 0o777,
            0o700
        );
        assert!(
            instances()
                .unwrap()
                .iter()
                .all(|i| i.instance != instance.instance)
        );
        assert!(sessions().unwrap().iter().any(|i| i == &instance));
        let gui = Server::start(Arc::new(|| {})).unwrap();
        assert_eq!(
            select_session(&gui.instance.instance).unwrap_err().code,
            "instance_changed"
        );
        assert_eq!(
            select_session("partial-id").unwrap_err().code,
            "invalid_request"
        );
        let selected = instance.instance.clone();
        let client = thread::spawn(move || select_session(&selected));
        let incoming = server
            .incoming
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(matches!(incoming.envelope.request, Request::Attach));
        assert!(incoming.envelope.grant.is_none());
        incoming
            .response
            .send(Ok(
                serde_json::json!({"instance":instance,"grant":"existing-host-grant"}),
            ))
            .unwrap();
        assert_eq!(client.join().unwrap().unwrap(), instance);
        let socket = instance.socket.clone();
        let registry = server.registry.clone();
        drop(server);
        assert!(!Path::new(&socket).exists());
        assert!(!registry.exists());
        assert_eq!(
            select_session(&instance.instance).unwrap_err().code,
            "instance_changed"
        );
    }
    #[test]
    fn stale_startup_is_rejected_before_host_admission_and_same_uid_peer_is_required() {
        let server = Server::start(Arc::new(|| {})).unwrap();
        let mut stale = server.instance.clone();
        stale.instance = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            request(&stale, Request::Attach).unwrap_err().code,
            "instance_changed"
        );
        assert!(matches!(
            server.incoming.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        let (one, two) = UnixStream::pair().unwrap();
        assert!(same_user(&one));
        assert!(same_user(&two));
    }
    #[test]
    fn stale_socket_with_live_pid_is_not_a_selected_session() {
        let mut server = Server::start_headless(Arc::new(|| {}), project(), true).unwrap();
        server.stop.store(true, Ordering::Release);
        server.worker.take().unwrap().join().unwrap();
        // The PID and registry are still live; only the listener has retired.
        assert!(sessions().unwrap().iter().any(|i| i == &server.instance));
        assert_eq!(
            select_session(&server.instance.instance).unwrap_err().code,
            "instance_changed"
        );
    }
    #[test]
    fn headless_attach_cannot_rebind_selected_startup_project_or_access() {
        let server = Server::start_headless(Arc::new(|| {}), project(), true).unwrap();
        let expected = &server.instance;
        validate_attached_instance(expected, &serde_json::json!({"instance":expected})).unwrap();
        for field in ["instance", "project", "writable", "host_kind"] {
            let mut value = serde_json::to_value(expected).unwrap();
            value[field] = match field {
                "instance" => serde_json::json!(uuid::Uuid::new_v4().to_string()),
                "project" => serde_json::json!(project()),
                "writable" => serde_json::json!(false),
                _ => serde_json::json!("gui"),
            };
            assert!(
                validate_attached_instance(expected, &serde_json::json!({"instance":value}))
                    .is_err()
            );
        }
        assert!(
            validate_attached_instance(expected, &serde_json::json!({"grant":"no binding"}))
                .is_err()
        );
    }
    #[test]
    fn concurrent_registry_creation_always_observes_private_permissions() {
        let temp = tempfile::tempdir().unwrap();
        for round in 0..16 {
            let dir = temp.path().join(format!("registry-{round}"));
            let barrier = Arc::new(std::sync::Barrier::new(16));
            thread::scope(|scope| {
                let workers: Vec<_> = (0..16)
                    .map(|_| {
                        let dir = dir.clone();
                        let barrier = barrier.clone();
                        scope.spawn(move || {
                            barrier.wait();
                            let created = private_dir_at(dir.clone()).unwrap();
                            assert_eq!(created, dir);
                            assert_eq!(fs::symlink_metadata(created).unwrap().mode() & 0o077, 0);
                        })
                    })
                    .collect();
                for worker in workers {
                    worker.join().unwrap();
                }
            });
        }
    }
    #[test]
    fn registry_creation_rejects_existing_public_directory_and_symlink() {
        let temp = tempfile::tempdir().unwrap();
        let public = temp.path().join("public");
        fs::create_dir(&public).unwrap();
        fs::set_permissions(&public, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            private_dir_at(public.clone()).unwrap_err().code,
            "permission_denied"
        );
        assert_eq!(fs::symlink_metadata(&public).unwrap().mode() & 0o777, 0o755);
        let link = temp.path().join("link");
        std::os::unix::fs::symlink(temp.path(), &link).unwrap();
        assert_eq!(private_dir_at(link).unwrap_err().code, "permission_denied");
    }
    #[test]
    fn receipt_attach_and_read_errors_keep_original_id_without_replaying_writes() {
        let operation = uuid::Uuid::new_v4().to_string();
        let reader = uuid::Uuid::new_v4().to_string();
        assert_ne!(operation, reader);
        for ack in [false, true] {
            for fail_attach in [false, true] {
                let mut calls = 0;
                let target = if ack {
                    Request::OperationAck {
                        operation: operation.clone(),
                    }
                } else {
                    Request::Operation {
                        operation: operation.clone(),
                    }
                };
                let error = request_with_exchange(target, |grant, request| {
                    calls += 1;
                    match request {
                        Request::Attach => {
                            assert!(grant.is_none());
                            if fail_attach {
                                Err(BridgeError::new("transport", "injected attach fault")
                                    .with_operation(reader.clone()))
                            } else {
                                Ok(serde_json::json!({"grant":"test"}))
                            }
                        }
                        Request::Operation { operation: target }
                        | Request::OperationAck { operation: target } => {
                            assert_eq!(target, operation);
                            assert_eq!(grant.as_deref(), Some("test"));
                            Err(BridgeError::new("transport", "injected read EAGAIN")
                                .with_operation(reader.clone()))
                        }
                        _ => panic!("receipt recovery attempted an author mutation"),
                    }
                })
                .unwrap_err();
                assert_eq!(calls, if fail_attach { 1 } else { 2 });
                assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
            }
        }
        let error = request_with_exchange(Request::Attach, |_, _| {
            Err(BridgeError::new("transport", "attach fault").with_operation(reader.clone()))
        })
        .unwrap_err();
        assert_eq!(error.operation.as_deref(), Some(reader.as_str()));
        assert_ne!(error.operation.as_deref(), Some(operation.as_str()));
    }
    #[test]
    fn receipt_unix_eof_during_attach_or_read_keeps_original_operation() {
        for ack in [false, true] {
            for fail_attach in [false, true] {
                let socket = private_dir()
                    .unwrap()
                    .join(format!("receipt-{}.sock", uuid::Uuid::new_v4()));
                let listener = UnixListener::bind(&socket).unwrap();
                fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).unwrap();
                let operation = uuid::Uuid::new_v4().to_string();
                let original = operation.clone();
                let worker = thread::spawn(move || {
                    let mut reader_ids = Vec::new();
                    let (stream, _) = listener.accept().unwrap();
                    let mut stream = BufReader::new(stream);
                    let envelope: Envelope = serde_json::from_slice(
                        &read_line(&mut stream, MAX_MESSAGE_BYTES).unwrap().unwrap(),
                    )
                    .unwrap();
                    assert!(matches!(envelope.request, Request::Attach));
                    reader_ids.push(envelope.request_id.clone());
                    if fail_attach {
                        return reader_ids;
                    }
                    stream
                        .get_mut()
                        .write_all(&{
                            let mut bytes = serde_json::to_vec(&ResponseEnvelope::new(
                                Some(envelope.request_id),
                                Ok(serde_json::json!({"grant":"test"})),
                            ))
                            .unwrap();
                            bytes.push(b'\n');
                            bytes
                        })
                        .unwrap();
                    drop(stream);
                    let (stream, _) = listener.accept().unwrap();
                    let envelope: Envelope = serde_json::from_slice(
                        &read_line(&mut BufReader::new(stream), MAX_MESSAGE_BYTES)
                            .unwrap()
                            .unwrap(),
                    )
                    .unwrap();
                    match envelope.request {
                        Request::Operation { operation } if !ack => assert_eq!(operation, original),
                        Request::OperationAck { operation } if ack => {
                            assert_eq!(operation, original)
                        }
                        _ => panic!("receipt read replayed a mutation"),
                    }
                    reader_ids.push(envelope.request_id.clone());
                    reader_ids
                });
                let instance = Instance {
                    schema_id: INSTANCE_SCHEMA_ID.into(),
                    protocol: PROTOCOL_VERSION,
                    instance: uuid::Uuid::new_v4().to_string(),
                    pid: std::process::id(),
                    started_unix_ms: 0,
                    executable: String::new(),
                    build: String::new(),
                    socket: socket.display().to_string(),
                    host_kind: HostKind::Gui,
                    project: None,
                    writable: None,
                };
                let target = if ack {
                    Request::OperationAck {
                        operation: operation.clone(),
                    }
                } else {
                    Request::Operation {
                        operation: operation.clone(),
                    }
                };
                let error = request(&instance, target).unwrap_err();
                let reader_ids = worker.join().unwrap();
                fs::remove_file(&socket).unwrap();
                assert_eq!(error.code, "transport");
                assert_eq!(error.operation.as_deref(), Some(operation.as_str()));
                assert_eq!(reader_ids.len(), if fail_attach { 1 } else { 2 });
                assert!(reader_ids.iter().all(|reader| reader != &operation));
            }
        }
    }
    #[test]
    fn bounded_lines_reject_unterminated_and_oversized() {
        assert!(read_line(&mut &b"{}"[..], 10).is_err());
        assert!(read_line(&mut &b"1234\n"[..], 4).is_err());
        assert_eq!(read_line(&mut &b"{}\n"[..], 3).unwrap().unwrap(), b"{}\n");
    }
    #[test]
    fn unix_transport_uses_host_queue_and_cleans_registration() {
        let server = Server::start(Arc::new(|| {})).unwrap();
        let instance = server.instance.clone();
        let socket = instance.socket.clone();
        let client = thread::spawn(move || request(&instance, Request::Attach));
        let incoming = server
            .incoming
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(matches!(incoming.envelope.request, Request::Attach));
        incoming
            .response
            .send(Ok(serde_json::json!({"grant":"host-test"})))
            .unwrap();
        assert_eq!(client.join().unwrap().unwrap()["grant"], "host-test");
        drop(server);
        assert!(!Path::new(&socket).exists());
    }
}

#[cfg(test)]
mod large_message_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn real_unix_exchange_roundtrips_large_fragmented_unicode_and_nested_json() {
        let server = Server::start(Arc::new(|| {})).unwrap();
        let instance = server.instance.clone();
        let name = "表单👩‍💻\n嵌套\"合法转义\\".repeat(6000);
        let parent = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator);
        let expected_name = name.clone();
        let client = thread::spawn(move || {
            request(
                &instance,
                Request::Prepare {
                    command: cell_project::ProjectCommand::CreateFolder {
                        parent: cell_project::ProjectEntryRef::Project { id: parent },
                        name,
                    },
                    label: "Unicode IPC".into(),
                    expected_revision: cell_project::ProjectRevision::INITIAL,
                },
            )
        });
        let attached = server
            .incoming
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(matches!(attached.envelope.request, Request::Attach));
        attached
            .response
            .send(Ok(json!({"grant":"test-grant"})))
            .unwrap();
        let incoming = server
            .incoming
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(
            matches!(incoming.envelope.request,Request::Prepare{command:cell_project::ProjectCommand::CreateFolder{name,..},..} if name==expected_name)
        );
        let mut payload = json!({"text":expected_name,"nodes":[{"bounds":[0.25,12345.75,64.0,1024.0],"escaped":"\r\n\t"}]});
        for _ in 0..8 {
            payload = json!({"nested":[payload]});
        }
        assert!(serde_json::to_vec(&payload).unwrap().len() > 32768);
        incoming.response.send(Ok(payload.clone())).unwrap();
        assert_eq!(client.join().unwrap().unwrap(), payload);
    }
}
