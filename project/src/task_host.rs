//! Platform scheduling for project futures.

use std::{
    fmt,
    future::Future,
    marker::PhantomData,
    sync::{Arc, Mutex},
};

#[cfg(not(target_arch = "wasm32"))]
use std::{
    any::Any,
    collections::VecDeque,
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

pub enum ProjectTaskDispatch {
    Pending,
    Busy,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, Eq, PartialEq)]
pub enum ProjectTaskHostError {
    SpawnFailed(String),
    Panicked(String),
}

impl fmt::Display for ProjectTaskHostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SpawnFailed(message) => write!(formatter, "project task spawn failed: {message}"),
            Self::Panicked(message) => write!(formatter, "project task panicked: {message}"),
        }
    }
}

impl std::error::Error for ProjectTaskHostError {}

#[cfg(not(target_arch = "wasm32"))]
pub type NativeProjectTask = Box<dyn FnOnce() + Send + 'static>;

#[cfg(not(target_arch = "wasm32"))]
pub type NativeProjectTaskSpawner =
    Arc<dyn Fn(&str, NativeProjectTask) -> std::io::Result<()> + Send + Sync + 'static>;

/// UI-neutral notification that a queued result is ready to consume.
/// The callback may request a frame or poll; it is never called with a host lock held.
pub type ProjectTaskCompletionWaker = Arc<dyn Fn() + Send + Sync + 'static>;

type CompletionWakerSlot = Arc<Mutex<Option<ProjectTaskCompletionWaker>>>;

fn notify_completion(slot: &CompletionWakerSlot) {
    let callback = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(callback) = callback {
        // Notification failure must not discard an already published result or
        // terminate the native worker that owns future session tasks.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback()));
    }
}

/// One asynchronous scheduling API for native and browser project work.
///
/// The factory is moved first and creates its possibly non-`Send` future inside the owning
/// executor. Native uses a background thread; Web uses `spawn_local`. Both publish completion
/// through the same queue and clear the pending gate only when the controller consumes the event.
pub struct ProjectTaskHost<E> {
    #[cfg(not(target_arch = "wasm32"))]
    events: Arc<Mutex<VecDeque<Result<E, ProjectTaskHostError>>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    spawner: NativeProjectTaskSpawner,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Mutex<Option<std::sync::mpsc::Sender<NativeProjectTask>>>,
    #[cfg(target_arch = "wasm32")]
    events: Rc<RefCell<VecDeque<Result<E, ProjectTaskHostError>>>>,
    #[cfg(target_arch = "wasm32")]
    pending: Rc<Cell<bool>>,
    completion_waker: CompletionWakerSlot,
    marker: PhantomData<E>,
}

impl<E: 'static> ProjectTaskHost<E> {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let spawner: NativeProjectTaskSpawner = Arc::new(|name, task| {
            std::thread::Builder::new()
                .name(name.into())
                .spawn(task)
                .map(|_| ())
        });
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            events: Arc::new(Mutex::new(VecDeque::new())),
            #[cfg(not(target_arch = "wasm32"))]
            pending: Arc::new(AtomicBool::new(false)),
            #[cfg(not(target_arch = "wasm32"))]
            spawner,
            #[cfg(not(target_arch = "wasm32"))]
            worker: Mutex::new(None),
            #[cfg(target_arch = "wasm32")]
            events: Rc::new(RefCell::new(VecDeque::new())),
            #[cfg(target_arch = "wasm32")]
            pending: Rc::new(Cell::new(false)),
            completion_waker: Arc::new(Mutex::new(None)),
            marker: PhantomData,
        }
    }

    /// Replaces or removes the completion notification without changing the
    /// executor or pending gate. In-flight work observes the callback installed
    /// when its completion notification runs. No notification is emitted for an empty
    /// queue, a Busy dispatch, or an immediate spawn failure.
    pub fn set_completion_waker(&self, waker: Option<ProjectTaskCompletionWaker>) {
        let previous = {
            let mut slot = self
                .completion_waker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *slot, waker)
        };
        // Captured callback resources may have re-entrant destructors as well.
        drop(previous);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_spawner(spawner: NativeProjectTaskSpawner) -> Self {
        Self {
            events: Arc::new(Mutex::new(VecDeque::new())),
            pending: Arc::new(AtomicBool::new(false)),
            spawner,
            worker: Mutex::new(None),
            completion_waker: Arc::new(Mutex::new(None)),
            marker: PhantomData,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PendingGuard {
    pending: Arc<AtomicBool>,
    release_on_drop: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl PendingGuard {
    fn new(pending: Arc<AtomicBool>) -> Self {
        Self {
            pending,
            release_on_drop: true,
        }
    }

    fn retain_until_poll(&mut self) {
        self.release_on_drop = false;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for PendingGuard {
    fn drop(&mut self) {
        if self.release_on_drop {
            self.pending.store(false, Ordering::Release);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<E: Send + 'static> ProjectTaskHost<E> {
    pub fn dispatch<Factory, F>(
        &self,
        factory: Factory,
    ) -> Result<ProjectTaskDispatch, ProjectTaskHostError>
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: Future<Output = E> + 'static,
    {
        if self.pending.swap(true, Ordering::AcqRel) {
            return Ok(ProjectTaskDispatch::Busy);
        }
        let events = Arc::clone(&self.events);
        let pending = Arc::clone(&self.pending);
        let completion_waker = Arc::clone(&self.completion_waker);
        let task: NativeProjectTask = Box::new(move || {
            let mut pending = PendingGuard::new(pending);
            let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(factory())
            }))
            .map_err(|payload| ProjectTaskHostError::Panicked(panic_message(payload)));
            {
                let mut queue = events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                queue.push_back(event);
                pending.retain_until_poll();
            }
            notify_completion(&completion_waker);
        });
        if let Err(error) = self.send_to_worker(task) {
            self.pending.store(false, Ordering::Release);
            return Err(ProjectTaskHostError::SpawnFailed(error.to_string()));
        }
        Ok(ProjectTaskDispatch::Pending)
    }

    fn send_to_worker(&self, task: NativeProjectTask) -> std::io::Result<()> {
        let mut worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if worker.is_none() {
            let (sender, receiver) = std::sync::mpsc::channel::<NativeProjectTask>();
            (self.spawner)(
                "cell-project-worker",
                Box::new(move || {
                    while let Ok(task) = receiver.recv() {
                        task();
                    }
                }),
            )?;
            *worker = Some(sender);
        }
        if worker
            .as_ref()
            .expect("worker initialized")
            .send(task)
            .is_err()
        {
            *worker = None;
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "project worker stopped",
            ));
        }
        Ok(())
    }

    pub fn poll(&self) -> Option<Result<E, ProjectTaskHostError>> {
        let event = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()?;
        self.pending.store(false, Ordering::Release);
        Some(event)
    }

    pub fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(target_arch = "wasm32")]
impl<E: 'static> ProjectTaskHost<E> {
    pub fn dispatch<Factory, F>(
        &self,
        factory: Factory,
    ) -> Result<ProjectTaskDispatch, ProjectTaskHostError>
    where
        Factory: FnOnce() -> F + 'static,
        F: Future<Output = E> + 'static,
    {
        if self.pending.replace(true) {
            return Ok(ProjectTaskDispatch::Busy);
        }
        let events = Rc::clone(&self.events);
        let completion_waker = Arc::clone(&self.completion_waker);
        wasm_bindgen_futures::spawn_local(async move {
            let event = factory().await;
            events.borrow_mut().push_back(Ok(event));
            notify_completion(&completion_waker);
        });
        Ok(ProjectTaskDispatch::Pending)
    }

    pub fn poll(&self) -> Option<Result<E, ProjectTaskHostError>> {
        let event = self.events.borrow_mut().pop_front()?;
        self.pending.set(false);
        Some(event)
    }

    pub fn is_pending(&self) -> bool {
        self.pending.get()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic payload".into()
    }
}

impl<E: 'static> Default for ProjectTaskHost<E> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn native_host_runs_in_background_and_delivers_through_poll() {
        let host = ProjectTaskHost::new();
        assert!(matches!(
            host.dispatch(|| async { 42 }),
            Ok(ProjectTaskDispatch::Pending)
        ));
        assert!(host.is_pending());
        assert!(matches!(
            host.dispatch(|| async { 7 }),
            Ok(ProjectTaskDispatch::Busy)
        ));
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline, "project task did not complete");
            std::thread::yield_now();
        };
        assert_eq!(event.unwrap(), 42);
        assert!(!host.is_pending());
    }

    #[test]
    fn successive_tasks_reuse_the_same_worker() {
        let host = ProjectTaskHost::new();
        let mut threads = Vec::new();
        for _ in 0..3 {
            assert!(matches!(
                host.dispatch(|| async { std::thread::current().id() }),
                Ok(ProjectTaskDispatch::Pending)
            ));
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(event) = host.poll() {
                    threads.push(event.unwrap());
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
        assert!(threads.iter().all(|id| *id == threads[0]));
    }

    #[test]
    fn panicking_task_emits_failure_and_releases_pending_gate() {
        let host = ProjectTaskHost::<u32>::new();
        assert!(matches!(
            host.dispatch(|| async { panic!("injected project task panic") }),
            Ok(ProjectTaskDispatch::Pending)
        ));
        assert!(host.is_pending());

        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline, "project task did not complete");
            std::thread::yield_now();
        };
        assert!(matches!(
            event,
            Err(ProjectTaskHostError::Panicked(message))
                if message == "injected project task panic"
        ));
        assert!(!host.is_pending());
        assert!(matches!(
            host.dispatch(|| async { 7 }),
            Ok(ProjectTaskDispatch::Pending)
        ));
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline, "project task did not complete");
            std::thread::yield_now();
        };
        assert_eq!(event.unwrap(), 7);
        assert!(!host.is_pending());
    }

    #[test]
    fn spawn_failure_returns_error_and_releases_pending_gate() {
        let spawner: NativeProjectTaskSpawner =
            Arc::new(|_, _| Err(std::io::Error::other("injected spawn failure")));
        let host = ProjectTaskHost::<u32>::with_spawner(spawner);

        assert!(matches!(
            host.dispatch(|| async { 42 }),
            Err(ProjectTaskHostError::SpawnFailed(message))
                if message == "injected spawn failure"
        ));
        assert!(!host.is_pending());
    }

    #[test]
    fn poisoned_event_queue_is_recovered() {
        let host = ProjectTaskHost::new();
        let events = Arc::clone(&host.events);
        assert!(
            std::thread::spawn(move || {
                let _guard = events.lock().unwrap();
                panic!("poison project event queue");
            })
            .join()
            .is_err()
        );

        assert!(matches!(
            host.dispatch(|| async { 42 }),
            Ok(ProjectTaskDispatch::Pending)
        ));
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline, "project task did not complete");
            std::thread::yield_now();
        };
        assert_eq!(event.unwrap(), 42);
        assert!(!host.is_pending());
    }
    #[test]
    fn completion_callback_can_poll_and_remove_itself_without_host_locks() {
        let host = Arc::new(ProjectTaskHost::<u32>::new());
        let weak = Arc::downgrade(&host);
        let (sender, receiver) = std::sync::mpsc::channel();
        host.set_completion_waker(Some(Arc::new(move || {
            let host = weak.upgrade().unwrap();
            assert!(
                host.events.try_lock().is_ok(),
                "callback retained event lock"
            );
            assert!(
                host.completion_waker.try_lock().is_ok(),
                "callback retained waker lock"
            );
            let event = host
                .poll()
                .expect("result is published before notification");
            host.set_completion_waker(None);
            sender.send(event).unwrap();
        })));
        host.dispatch(|| async { 42 }).unwrap();
        assert_eq!(
            receiver
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap(),
            42
        );
        assert!(!host.is_pending());
        assert!(host.poll().is_none());
    }

    #[test]
    fn callback_installation_and_removal_apply_to_in_flight_work() {
        let host = ProjectTaskHost::<u32>::new();
        let (gate_sender, gate_receiver) = std::sync::mpsc::channel();
        host.dispatch(move || async move {
            gate_receiver.recv().unwrap();
            7
        })
        .unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        host.set_completion_waker(Some(Arc::new(move || {
            sender.send(()).unwrap();
        })));
        gate_sender.send(()).unwrap();
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            host.is_pending(),
            "notification cannot consume the pending gate"
        );
        assert_eq!(host.poll().unwrap().unwrap(), 7);

        let notifications = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&notifications);
        host.set_completion_waker(Some(Arc::new(move || {
            count.fetch_add(1, Ordering::AcqRel);
        })));
        let (gate_sender, gate_receiver) = std::sync::mpsc::channel();
        host.dispatch(move || async move {
            gate_receiver.recv().unwrap();
            9
        })
        .unwrap();
        host.set_completion_waker(None);
        gate_sender.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert_eq!(event.unwrap(), 9);
        assert_eq!(notifications.load(Ordering::Acquire), 0);
    }

    #[test]
    fn task_panic_publishes_a_wakeable_failure() {
        let host = ProjectTaskHost::<u32>::new();
        let (sender, receiver) = std::sync::mpsc::channel();
        host.set_completion_waker(Some(Arc::new(move || {
            sender.send(()).unwrap();
        })));
        host.dispatch(|| async { panic!("task panic wakes controller") })
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(host.is_pending());
        assert!(
            matches!(host.poll(), Some(Err(ProjectTaskHostError::Panicked(message))) if message == "task panic wakes controller")
        );
        assert!(!host.is_pending());
    }

    #[test]
    fn callback_panic_keeps_published_result_and_worker_reusable() {
        let host = ProjectTaskHost::<std::thread::ThreadId>::new();
        let fail_once = Arc::new(AtomicBool::new(true));
        let (sender, receiver) = std::sync::mpsc::channel();
        host.set_completion_waker(Some(Arc::new(move || {
            sender.send(()).unwrap();
            if fail_once.swap(false, Ordering::AcqRel) {
                panic!("notification failure");
            }
        })));
        let mut threads = Vec::new();
        for _ in 0..2 {
            host.dispatch(|| async { std::thread::current().id() })
                .unwrap();
            receiver.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(host.is_pending());
            threads.push(host.poll().unwrap().unwrap());
        }
        assert_eq!(threads[0], threads[1]);
    }

    #[test]
    fn empty_busy_and_spawn_failed_hosts_do_not_emit_spurious_notifications() {
        let notifications = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&notifications);
        let host = ProjectTaskHost::<u32>::with_spawner(Arc::new(|_, _| {
            Err(std::io::Error::other("spawn failure"))
        }));
        host.set_completion_waker(Some(Arc::new(move || {
            count.fetch_add(1, Ordering::AcqRel);
        })));
        assert!(host.poll().is_none());
        assert!(matches!(
            host.dispatch(|| async { 1 }),
            Err(ProjectTaskHostError::SpawnFailed(_))
        ));
        assert!(!host.is_pending());
        assert_eq!(notifications.load(Ordering::Acquire), 0);

        let host = ProjectTaskHost::<u32>::new();
        let (gate_sender, gate_receiver) = std::sync::mpsc::channel();
        let (sender, receiver) = std::sync::mpsc::channel();
        host.set_completion_waker(Some(Arc::new(move || {
            sender.send(()).unwrap();
        })));
        host.dispatch(move || async move {
            gate_receiver.recv().unwrap();
            2
        })
        .unwrap();
        assert!(matches!(
            host.dispatch(|| async { 3 }),
            Ok(ProjectTaskDispatch::Busy)
        ));
        assert!(receiver.try_recv().is_err());
        gate_sender.send(()).unwrap();
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(host.poll().unwrap().unwrap(), 2);
        assert!(receiver.try_recv().is_err());
    }
    #[test]
    fn replacing_waker_drops_callback_resources_after_unlocking() {
        struct Probe(
            std::sync::Weak<ProjectTaskHost<u32>>,
            std::sync::mpsc::Sender<()>,
        );
        impl Drop for Probe {
            fn drop(&mut self) {
                let host = self.0.upgrade().unwrap();
                assert!(
                    host.completion_waker.try_lock().is_ok(),
                    "captured resource dropped under host lock"
                );
                self.1.send(()).unwrap();
            }
        }
        let host = Arc::new(ProjectTaskHost::<u32>::new());
        let (sender, receiver) = std::sync::mpsc::channel();
        let probe = Probe(Arc::downgrade(&host), sender);
        host.set_completion_waker(Some(Arc::new(move || {
            let _keep_capture = &probe;
        })));
        host.set_completion_waker(None);
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
    }
}

/// Yield one bounded maintenance continuation. Never retries a Command/write.
/// Browser scheduling stays in this narrow Host, not reference-format logic.
pub(crate) async fn yield_maintenance_turn() -> Result<(), crate::ProjectCommandError> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::thread::yield_now();
        Ok(())
    }
    #[cfg(target_arch = "wasm32")]
    {
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            if let Some(window) = web_sys::window() {
                if let Err(error) =
                    window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
                {
                    let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &error);
                }
            } else {
                let _ = reject.call1(
                    &wasm_bindgen::JsValue::UNDEFINED,
                    &wasm_bindgen::JsValue::from_str(
                        "maintenance requires a browser Window macrotask",
                    ),
                );
            }
        });
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|_| {
                crate::ProjectCommandError::new(
                    crate::ProjectErrorCode::Unsupported,
                    "maintenance host turn unavailable",
                )
            })?;
        Ok(())
    }
}
