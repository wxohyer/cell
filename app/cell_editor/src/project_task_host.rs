//! Platform scheduling for project futures.

use std::{fmt, future::Future, marker::PhantomData};

#[cfg(not(target_arch = "wasm32"))]
use std::{
    any::Any,
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

pub(crate) enum ProjectTaskDispatch {
    Pending,
    Busy,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ProjectTaskHostError {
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
pub(crate) type NativeProjectTask = Box<dyn FnOnce() + Send + 'static>;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) type NativeProjectTaskSpawner =
    Arc<dyn Fn(&str, NativeProjectTask) -> std::io::Result<()> + Send + Sync + 'static>;

/// One asynchronous scheduling API for native and browser project work.
///
/// The factory is moved first and creates its possibly non-`Send` future inside the owning
/// executor. Native uses a background thread; Web uses `spawn_local`. Both publish completion
/// through the same queue and clear the pending gate only when the controller consumes the event.
pub(crate) struct ProjectTaskHost<E> {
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
    marker: PhantomData<E>,
}

impl<E: 'static> ProjectTaskHost<E> {
    pub(crate) fn new() -> Self {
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
            marker: PhantomData,
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn with_spawner(spawner: NativeProjectTaskSpawner) -> Self {
        Self {
            events: Arc::new(Mutex::new(VecDeque::new())),
            pending: Arc::new(AtomicBool::new(false)),
            spawner,
            worker: Mutex::new(None),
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
    pub(crate) fn dispatch<Factory, F>(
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
        let task: NativeProjectTask = Box::new(move || {
            let mut pending = PendingGuard::new(pending);
            let event = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(factory())
            }))
            .map_err(|payload| ProjectTaskHostError::Panicked(panic_message(payload)));
            let mut queue = events
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            queue.push_back(event);
            pending.retain_until_poll();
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

    pub(crate) fn poll(&self) -> Option<Result<E, ProjectTaskHostError>> {
        let event = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()?;
        self.pending.store(false, Ordering::Release);
        Some(event)
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(target_arch = "wasm32")]
impl<E: 'static> ProjectTaskHost<E> {
    pub(crate) fn dispatch<Factory, F>(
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
        wasm_bindgen_futures::spawn_local(async move {
            let event = factory().await;
            events.borrow_mut().push_back(Ok(event));
        });
        Ok(ProjectTaskDispatch::Pending)
    }

    pub(crate) fn poll(&self) -> Option<Result<E, ProjectTaskHostError>> {
        let event = self.events.borrow_mut().pop_front()?;
        self.pending.set(false);
        Some(event)
    }

    pub(crate) fn is_pending(&self) -> bool {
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
}
