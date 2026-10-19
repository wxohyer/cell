//! A request delivery boundary into the existing Automation operation engine.
//!
//! A transport factory is part of the trusted Host composition root. Before admitting
//! requests it must authenticate its caller (Unix uses OS peer credentials) and keep
//! the startup identity stable for its lifetime. Envelope fields never authenticate a
//! Principal or grant project authority: the engine and Host authorization still do so.
//! The transport owns delivery only; it cannot access Widgets, sessions, plans or receipts.
use super::protocol::*;
use std::sync::mpsc::{SyncSender, TryRecvError};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
    mpsc::{self, Receiver, TrySendError},
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const REQUEST_QUEUE_CAPACITY: usize = 32;

/// One admitted envelope and its sole response destination. Only the operation engine
/// can consume these fields; dropping the response receiver never cancels an operation.
pub struct Incoming {
    pub(crate) envelope: Envelope,
    pub(crate) response: SyncSender<Reply>,
}

/// Trusted Host adapter; implementors must preserve authentication, bounded admission
/// and a stable `instance()` binding. Use `InProcessTransport` as a bounded ingress for
/// an adapter composed inside the Host. A remote adapter must authenticate before enqueue.
/// `try_recv` runs only at the Host safe point and must never block.
pub trait AutomationTransport: Send {
    fn instance(&self) -> &Instance;
    fn try_recv(&mut self) -> Result<Incoming, TryRecvError>;
    /// A close barrier: after pausing returns, no later enqueue may be admitted.
    /// Previously admitted delivery remains readable and must be drained by Host.
    fn set_accepting_requests(&mut self, accepting: bool);
    /// Includes admitted ingress and any transport response delivery still active.
    fn has_pending_requests(&self) -> bool;
}

/// Serializes admission with Host close, shared by in-process and Unix ingress.
#[cfg(not(target_arch = "wasm32"))]
pub(super) struct TransportAdmission {
    pub accepting: Mutex<bool>,
    queued: AtomicUsize,
    pause_generation: AtomicUsize,
}
#[cfg(not(target_arch = "wasm32"))]
impl TransportAdmission {
    pub fn new() -> Self {
        Self {
            accepting: Mutex::new(true),
            queued: AtomicUsize::new(0),
            pause_generation: AtomicUsize::new(0),
        }
    }
    pub fn enqueue(
        &self,
        queue: &SyncSender<Incoming>,
        incoming: Incoming,
    ) -> Result<(), BridgeError> {
        self.enqueue_at_generation(queue, incoming, None)
    }
    pub fn enqueue_ingress(
        &self,
        queue: &SyncSender<Incoming>,
        incoming: Incoming,
        generation: usize,
    ) -> Result<(), BridgeError> {
        self.enqueue_at_generation(queue, incoming, Some(generation))
    }
    fn enqueue_at_generation(
        &self,
        queue: &SyncSender<Incoming>,
        incoming: Incoming,
        generation: Option<usize>,
    ) -> Result<(), BridgeError> {
        let accepting = self.accepting.lock().unwrap();
        if !*accepting
            || generation.is_some_and(|generation| generation != self.ingress_generation())
        {
            return Err(BridgeError::new(
                "busy",
                "host is closing; request was not admitted",
            ));
        }
        // Increment before publishing: the Host may consume immediately on another thread.
        self.queued.fetch_add(1, Ordering::AcqRel);
        if let Err(error) = queue.try_send(incoming) {
            self.queued.fetch_sub(1, Ordering::AcqRel);
            return Err(match error {
                TrySendError::Full(_) => BridgeError::new("busy", "host request queue is full"),
                TrySendError::Disconnected(_) => {
                    BridgeError::new("instance_changed", "host stopped")
                }
            });
        }
        Ok(())
    }
    pub fn set_accepting(&self, accepting: bool) {
        let mut state = self.accepting.lock().unwrap();
        if !accepting {
            self.pause_generation.fetch_add(1, Ordering::AcqRel);
        }
        *state = accepting;
    }
    pub fn ingress_generation(&self) -> usize {
        self.pause_generation.load(Ordering::Acquire)
    }
    /// A paused reader stays cancelled even if a refused close resumes admission.
    pub fn accepts_ingress_generation(&self, generation: usize) -> bool {
        *self.accepting.lock().unwrap() && self.ingress_generation() == generation
    }
    pub fn received(&self) {
        self.queued.fetch_sub(1, Ordering::AcqRel);
    }
    pub fn has_pending(&self) -> bool {
        self.queued.load(Ordering::Acquire) != 0
    }
}

/// Host-owned, bounded in-process ingress, useful for a windowless Host or tests.
/// Possession of its client is a trusted in-process channel, not OS authentication.
/// Do not expose the client to an unauthenticated remote caller. It never issues a
/// grant or chooses a Principal; requests still enter the original engine unchanged.
/// This concrete channel is native-only: Web session handles are not `Send` and
/// need their own future Host adapter rather than inheriting this thread boundary.
#[cfg(not(target_arch = "wasm32"))]
pub struct InProcessTransport {
    instance: Instance,
    incoming: Receiver<Incoming>,
    admission: Arc<TransportAdmission>,
}

#[derive(Clone)]
#[cfg(not(target_arch = "wasm32"))]
pub struct InProcessClient {
    queue: SyncSender<Incoming>,
    wake: Arc<dyn Fn() + Send + Sync>,
    admission: Arc<TransportAdmission>,
}

/// Single-consumer delivery. A disconnected response means that the caller must
/// reconcile the original operation ID, and must not replay an author command.
#[cfg(not(target_arch = "wasm32"))]
pub struct PendingResponse {
    request_id: String,
    response: Receiver<Reply>,
}

#[cfg(not(target_arch = "wasm32"))]
impl InProcessTransport {
    /// Allocate a fresh startup identity for this Host-owned channel. No registry or
    /// socket is published; this factory adds no Windows/Web IPC or engine support.
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> (Self, InProcessClient) {
        let id = uuid::Uuid::new_v4().to_string();
        let instance = Instance {
            schema_id: INSTANCE_SCHEMA_ID.into(),
            protocol: PROTOCOL_VERSION,
            instance: id.clone(),
            pid: std::process::id(),
            started_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            executable: std::env::current_exe()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            build: format!("cell_editor {} in-process", env!("CARGO_PKG_VERSION")),
            socket: format!("in-process://{id}"),
            host_kind: HostKind::Gui,
            project: None,
            writable: None,
        };
        let (queue, incoming) = mpsc::sync_channel(REQUEST_QUEUE_CAPACITY);
        let admission = Arc::new(TransportAdmission::new());
        (
            Self {
                instance,
                incoming,
                admission: admission.clone(),
            },
            InProcessClient {
                queue,
                wake,
                admission,
            },
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl AutomationTransport for InProcessTransport {
    fn instance(&self) -> &Instance {
        &self.instance
    }

    fn try_recv(&mut self) -> Result<Incoming, TryRecvError> {
        let incoming = self.incoming.try_recv()?;
        self.admission.received();
        Ok(incoming)
    }
    fn set_accepting_requests(&mut self, accepting: bool) {
        self.admission.set_accepting(accepting);
    }
    fn has_pending_requests(&self) -> bool {
        self.admission.has_pending()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl InProcessClient {
    /// Admit at most one bounded envelope. Startup/grant checks remain the engine's
    /// responsibility, so a caller cannot gain authority by supplying their fields.
    pub fn enqueue(&self, envelope: Envelope) -> Result<PendingResponse, BridgeError> {
        envelope.validate()?;
        // Apply the same encoded-message and structural budgets as Unix ingress.
        let bytes = encode_bounded(&envelope, MAX_MESSAGE_BYTES - 1)?;
        let envelope = super::editor_ui_protocol::decode_envelope(&bytes)?;
        let request_id = envelope.request_id.clone();
        let (response, receiver) = mpsc::sync_channel(1);
        self.admission
            .enqueue(&self.queue, Incoming { envelope, response })?;
        (self.wake)();
        Ok(PendingResponse {
            request_id,
            response: receiver,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl PendingResponse {
    pub fn request_id(&self) -> &str {
        &self.request_id
    }

    pub fn try_recv(&self) -> Result<Reply, TryRecvError> {
        let reply = self.response.try_recv()?;
        let envelope = ResponseEnvelope::new(Some(self.request_id.clone()), reply);
        if encode_bounded(&envelope, MAX_RESULT_BYTES).is_err() {
            return Ok(Err(BridgeError::new(
                "result_too_large",
                "complete result exceeds transport budget; query author state and do not replay",
            )
            .with_operation(self.request_id.clone())));
        }
        Ok(envelope.reply)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn envelope(instance: &Instance) -> Envelope {
        Envelope {
            schema_id: REQUEST_SCHEMA_ID.into(),
            version: PROTOCOL_VERSION,
            request_id: uuid::Uuid::new_v4().to_string(),
            instance: instance.instance.clone(),
            grant: None,
            request: Request::Attach,
        }
    }
    #[test]
    fn resumed_admission_cannot_admit_a_frame_from_before_pause() {
        let (transport, _) = InProcessTransport::new(Arc::new(|| {}));
        let admission = &transport.admission;
        let generation = admission.ingress_generation();
        admission.set_accepting(false);
        admission.set_accepting(true);
        assert!(!admission.accepts_ingress_generation(generation));
        let (queue, receiver) = mpsc::sync_channel(1);
        let (response, _) = mpsc::sync_channel(1);
        assert_eq!(
            admission
                .enqueue_ingress(
                    &queue,
                    Incoming {
                        envelope: envelope(transport.instance()),
                        response
                    },
                    generation
                )
                .unwrap_err()
                .code,
            "busy"
        );
        assert!(!admission.has_pending());
        assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn close_barrier_preserves_full_queue_and_refusal_can_resume_admission() {
        let (mut transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let mut admitted = Vec::new();
        for _ in 0..REQUEST_QUEUE_CAPACITY {
            admitted.push(client.enqueue(envelope(transport.instance())).unwrap());
        }
        transport.set_accepting_requests(false);
        assert!(transport.has_pending_requests());
        assert_eq!(
            client
                .enqueue(envelope(transport.instance()))
                .err()
                .unwrap()
                .code,
            "busy"
        );
        for (index, pending) in admitted.into_iter().enumerate() {
            let incoming = transport.try_recv().unwrap();
            assert_eq!(incoming.envelope.request_id, pending.request_id());
            incoming.response.send(Ok(json!(index))).unwrap();
            assert_eq!(pending.try_recv().unwrap().unwrap(), json!(index));
            assert_eq!(
                transport.has_pending_requests(),
                index + 1 < REQUEST_QUEUE_CAPACITY
            );
        }
        assert!(!transport.has_pending_requests());
        transport.set_accepting_requests(true);
        let pending = client.enqueue(envelope(transport.instance())).unwrap();
        assert!(transport.has_pending_requests());
        transport
            .try_recv()
            .unwrap()
            .response
            .send(Ok(json!("resumed")))
            .unwrap();
        assert_eq!(pending.try_recv().unwrap().unwrap(), json!("resumed"));
        assert!(!transport.has_pending_requests());
    }

    #[test]
    fn startup_identity_is_fresh_and_delivery_grants_no_authority() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let observed = wakes.clone();
        let (mut transport, client) = InProcessTransport::new(Arc::new(move || {
            observed.fetch_add(1, Ordering::Relaxed);
        }));
        let (other, _) = InProcessTransport::new(Arc::new(|| {}));
        transport.instance().validate().unwrap();
        assert_ne!(transport.instance().instance, other.instance().instance);
        uuid::Uuid::parse_str(&transport.instance().instance).unwrap();
        assert_eq!(transport.instance().pid, std::process::id());
        let input = envelope(transport.instance());
        let id = input.request_id.clone();
        let response = client.enqueue(input).unwrap();
        assert_eq!(response.request_id(), id);
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        let incoming = transport.try_recv().unwrap();
        assert_eq!(incoming.envelope.request_id, id);
        assert!(incoming.envelope.grant.is_none());
        assert!(matches!(incoming.envelope.request, Request::Attach));
        incoming
            .response
            .send(Ok(json!({"delivered":true})))
            .unwrap();
        assert_eq!(
            response.try_recv().unwrap().unwrap(),
            json!({"delivered":true})
        );
        assert!(matches!(response.try_recv(), Err(TryRecvError::Empty)));
        drop(incoming);
        assert!(matches!(
            response.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn full_queue_rejects_before_wake_and_preserves_admitted_requests() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let observed = wakes.clone();
        let (mut transport, client) = InProcessTransport::new(Arc::new(move || {
            observed.fetch_add(1, Ordering::Relaxed);
        }));
        let mut responses = Vec::new();
        for _ in 0..REQUEST_QUEUE_CAPACITY {
            responses.push(client.enqueue(envelope(transport.instance())).unwrap());
        }
        assert_eq!(
            client
                .enqueue(envelope(transport.instance()))
                .err()
                .unwrap()
                .code,
            "busy"
        );
        assert_eq!(wakes.load(Ordering::Relaxed), REQUEST_QUEUE_CAPACITY);
        for response in responses {
            let incoming = transport.try_recv().unwrap();
            assert_eq!(incoming.envelope.request_id, response.request_id());
            incoming.response.send(Ok(json!("ok"))).unwrap();
            assert_eq!(response.try_recv().unwrap().unwrap(), json!("ok"));
        }
        assert!(matches!(transport.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn disconnected_delivery_does_not_remove_admitted_request() {
        let (mut transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let input = envelope(transport.instance());
        let id = input.request_id.clone();
        let pending = client.enqueue(input).unwrap();
        drop(pending);
        drop(client);
        let incoming = transport.try_recv().unwrap();
        assert_eq!(incoming.envelope.request_id, id);
        assert!(incoming.response.send(Ok(json!("accepted"))).is_err());
        assert!(matches!(
            transport.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn stopping_host_disconnects_pending_without_replaying() {
        let (transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let input = envelope(transport.instance());
        let pending = client.enqueue(input.clone()).unwrap();
        drop(transport);
        assert!(matches!(
            pending.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
        assert_eq!(
            client.enqueue(input).err().unwrap().code,
            "instance_changed"
        );
    }

    #[test]
    fn oversized_request_is_rejected_before_admission() {
        let (mut transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let mut input = envelope(transport.instance());
        input.grant = Some("x".repeat(MAX_MESSAGE_BYTES));
        assert_eq!(client.enqueue(input).err().unwrap().code, "budget_exceeded");
        assert!(matches!(transport.try_recv(), Err(TryRecvError::Empty)));
    }

    #[test]
    fn oversized_response_retains_original_operation_for_reconciliation() {
        let (mut transport, client) = InProcessTransport::new(Arc::new(|| {}));
        let pending = client.enqueue(envelope(transport.instance())).unwrap();
        transport
            .try_recv()
            .unwrap()
            .response
            .send(Ok(json!("x".repeat(MAX_RESULT_BYTES))))
            .unwrap();
        let error = pending.try_recv().unwrap().unwrap_err();
        assert_eq!(error.code, "result_too_large");
        assert_eq!(error.operation.as_deref(), Some(pending.request_id()));
    }
}
