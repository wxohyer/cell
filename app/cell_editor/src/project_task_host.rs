//! Platform scheduling for project futures.

use std::{future::Future, marker::PhantomData};

#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[allow(dead_code)]
pub(crate) enum ProjectTaskDispatch<E> {
    Ready(E),
    Pending,
    Busy,
}

/// One asynchronous scheduling API for native and browser project work.
///
/// The factory is moved first and creates its possibly non-`Send` future inside the owning
/// executor. Native uses a background thread; Web uses `spawn_local`. Both publish completion
/// through the same queue and clear the pending gate only when the controller consumes the event.
pub(crate) struct ProjectTaskHost<E> {
    #[cfg(not(target_arch = "wasm32"))]
    events: Arc<Mutex<VecDeque<E>>>,
    #[cfg(not(target_arch = "wasm32"))]
    pending: Arc<AtomicBool>,
    #[cfg(target_arch = "wasm32")]
    events: Rc<RefCell<VecDeque<E>>>,
    #[cfg(target_arch = "wasm32")]
    pending: Rc<Cell<bool>>,
    marker: PhantomData<E>,
}

impl<E: 'static> ProjectTaskHost<E> {
    pub(crate) fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            events: Arc::new(Mutex::new(VecDeque::new())),
            #[cfg(not(target_arch = "wasm32"))]
            pending: Arc::new(AtomicBool::new(false)),
            #[cfg(target_arch = "wasm32")]
            events: Rc::new(RefCell::new(VecDeque::new())),
            #[cfg(target_arch = "wasm32")]
            pending: Rc::new(Cell::new(false)),
            marker: PhantomData,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<E: Send + 'static> ProjectTaskHost<E> {
    pub(crate) fn dispatch<Factory, F>(&self, factory: Factory) -> ProjectTaskDispatch<E>
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: Future<Output = E> + 'static,
    {
        if self.pending.swap(true, Ordering::AcqRel) {
            return ProjectTaskDispatch::Busy;
        }
        let events = Arc::clone(&self.events);
        let pending = Arc::clone(&self.pending);
        std::thread::Builder::new()
            .name("cell-project-task".into())
            .spawn(move || {
                let event = pollster::block_on(factory());
                match events.lock() {
                    Ok(mut events) => events.push_back(event),
                    Err(_) => pending.store(false, Ordering::Release),
                }
            })
            .expect("project task thread creation must succeed");
        ProjectTaskDispatch::Pending
    }

    pub(crate) fn dispatch_detached<Factory, F>(&self, factory: Factory)
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: Future<Output = ()> + 'static,
    {
        std::thread::Builder::new()
            .name("cell-project-detached".into())
            .spawn(move || pollster::block_on(factory()))
            .expect("detached project task thread creation must succeed");
    }

    pub(crate) fn poll(&self) -> Option<E> {
        let event = self.events.lock().ok()?.pop_front()?;
        self.pending.store(false, Ordering::Release);
        Some(event)
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

#[cfg(target_arch = "wasm32")]
impl<E: 'static> ProjectTaskHost<E> {
    pub(crate) fn dispatch<Factory, F>(&self, factory: Factory) -> ProjectTaskDispatch<E>
    where
        Factory: FnOnce() -> F + 'static,
        F: Future<Output = E> + 'static,
    {
        if self.pending.replace(true) {
            return ProjectTaskDispatch::Busy;
        }
        let events = Rc::clone(&self.events);
        wasm_bindgen_futures::spawn_local(async move {
            let event = factory().await;
            events.borrow_mut().push_back(event);
        });
        ProjectTaskDispatch::Pending
    }

    pub(crate) fn dispatch_detached<Factory, F>(&self, factory: Factory)
    where
        Factory: FnOnce() -> F + 'static,
        F: Future<Output = ()> + 'static,
    {
        wasm_bindgen_futures::spawn_local(async move { factory().await });
    }

    pub(crate) fn poll(&self) -> Option<E> {
        let event = self.events.borrow_mut().pop_front()?;
        self.pending.set(false);
        Some(event)
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.get()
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
            ProjectTaskDispatch::Pending
        ));
        assert!(host.is_pending());
        assert!(matches!(
            host.dispatch(|| async { 7 }),
            ProjectTaskDispatch::Busy
        ));
        let deadline = Instant::now() + Duration::from_secs(2);
        let event = loop {
            if let Some(event) = host.poll() {
                break event;
            }
            assert!(Instant::now() < deadline, "project task did not complete");
            std::thread::yield_now();
        };
        assert_eq!(event, 42);
        assert!(!host.is_pending());
    }
}
