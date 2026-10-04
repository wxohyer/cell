use super::protocol::*;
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
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub(super) struct Incoming {
    pub envelope: Envelope,
    pub response: SyncSender<Reply>,
}
pub(super) struct Server {
    pub instance: Instance,
    pub incoming: Receiver<Incoming>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
    registry: PathBuf,
}
fn uid() -> u32 {
    unsafe { libc::geteuid() }
}
fn private_dir() -> Result<PathBuf, BridgeError> {
    let dir = PathBuf::from("/tmp").join(format!("cell-editor-baseline-1-{}", uid()));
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
    let mut bytes = Vec::new();
    loop {
        let available = reader.fill_buf()?;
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
fn serve(
    mut stream: UnixStream,
    queue: SyncSender<Incoming>,
    wake: Arc<dyn Fn() + Send + Sync>,
    stop: Arc<AtomicBool>,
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
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let bytes = read_line(&mut BufReader::new(stream.try_clone()?), MAX_MESSAGE_BYTES)?
            .ok_or_else(|| BridgeError::new("invalid_request", "empty request"))?;
        let envelope: Envelope = serde_json::from_slice(&bytes).map_err(|_| {
            BridgeError::new(
                "invalid_request",
                "request envelope does not match the declared protocol schema",
            )
        })?;
        envelope.validate()?;
        let request_id = envelope.request_id.clone();
        let (response, rx) = mpsc::sync_channel(1);
        let reply = match queue.try_send(Incoming { envelope, response }) {
            Ok(()) => {
                wake();
                loop {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(v) => break v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            break Err(BridgeError::new("instance_changed", "host stopped"));
                        }
                        Err(_) if stop.load(Ordering::Acquire) => {
                            break Err(BridgeError::new("instance_changed", "host stopped"));
                        }
                        Err(_) => {}
                    }
                }
            }
            Err(_) => Err(BridgeError::new("busy", "host request queue is full")),
        };
        let response = ResponseEnvelope::new(Some(request_id.clone()), reply);
        let mut bytes=encode_bounded(&response,MAX_RESULT_BYTES).unwrap_or_else(|_| {
            serde_json::to_vec(&ResponseEnvelope::new(Some(request_id.clone()),Err(BridgeError::new("result_too_large","complete result exceeds transport budget; query author state and do not replay").with_operation(request_id)))).unwrap()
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
        let mut bytes = serde_json::to_vec(&ResponseEnvelope::new(None, Err(error))).unwrap();
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
    }
}
impl Server {
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, BridgeError> {
        let dir = private_dir()?;
        let id = uuid::Uuid::new_v4().to_string();
        let socket = dir.join(format!("{id}.sock"));
        let registry = dir.join(format!("{id}.json"));
        let listener = UnixListener::bind(&socket)?;
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let instance = Instance {
            format_generation: db::CELL_FORMAT_GENERATION.into(),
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
        };
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&registry)?;
        file.write_all(&serde_json::to_vec(&instance).unwrap())?;
        let (tx, incoming) = mpsc::sync_channel(32);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker = thread::spawn(move || {
            let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active.load(Ordering::Acquire) >= 8 {
                            continue;
                        }
                        active.fetch_add(1, Ordering::AcqRel);
                        let (tx, wake, stop, active) = (
                            tx.clone(),
                            wake.clone(),
                            worker_stop.clone(),
                            active.clone(),
                        );
                        thread::spawn(move || {
                            serve(stream, tx, wake, stop);
                            active.fetch_sub(1, Ordering::AcqRel);
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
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
        })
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
pub fn instances() -> Result<Vec<Instance>, BridgeError> {
    let mut result = Vec::new();
    for file in fs::read_dir(private_dir()?)?.take(256) {
        let path = file?.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        verify_private_file(&path, false)?;
        if fs::metadata(&path)?.len() > 16384 {
            continue;
        }
        let bytes = fs::read(&path)?;
        if bytes.len() > 16384 {
            continue;
        }
        let Ok(instance) = serde_json::from_slice::<Instance>(&bytes) else {
            continue;
        };
        if instance.validate().is_err()
            || verify_private_file(Path::new(&instance.socket), true).is_err()
        {
            continue;
        }
        if unsafe { libc::kill(instance.pid as libc::pid_t, 0) } != 0 {
            continue;
        }
        result.push(instance);
    }
    result.sort_by_key(|i| i.started_unix_ms);
    Ok(result)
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
        format_generation: db::CELL_FORMAT_GENERATION.into(),
        schema_id: REQUEST_SCHEMA_ID.into(),
        version: PROTOCOL_VERSION,
        request_id: uuid::Uuid::new_v4().to_string(),
        instance: instance.instance.clone(),
        grant,
        request,
    };
    let request_id = envelope.request_id.clone();
    let mut bytes = serde_json::to_vec(&envelope).unwrap();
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
    request_with_exchange(request, |grant, request| exchange(instance, grant, request))
}
fn request_with_exchange(
    request: Request,
    mut exchange: impl FnMut(Option<String>, Request) -> Reply,
) -> Reply {
    // Receipt RPCs have a reader envelope of their own. Its ID must never replace
    // the already known operation whose result the caller is recovering.
    let receipt_operation = match &request {
        Request::Operation { operation } | Request::OperationAck { operation } => {
            Some(operation.clone())
        }
        _ => None,
    };
    let result = (|| {
        if matches!(request, Request::Attach) {
            return exchange(None, request);
        }
        let attached = exchange(None, Request::Attach)?;
        let grant = attached
            .get("grant")
            .and_then(|v| v.as_str())
            .ok_or_else(|| BridgeError::new("transport", "attach did not return a grant"))?
            .to_owned();
        exchange(Some(grant), request)
    })();
    result.map_err(|error| match receipt_operation {
        Some(operation) => error.with_operation(operation),
        None => error,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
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
                    format_generation: db::CELL_FORMAT_GENERATION.into(),
                    schema_id: INSTANCE_SCHEMA_ID.into(),
                    protocol: PROTOCOL_VERSION,
                    instance: uuid::Uuid::new_v4().to_string(),
                    pid: std::process::id(),
                    started_unix_ms: 0,
                    executable: String::new(),
                    build: String::new(),
                    socket: socket.display().to_string(),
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
        let parent = cell_id::IdGeneratorExt::generate(&mut cell_id::SystemIdGenerator::default());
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
