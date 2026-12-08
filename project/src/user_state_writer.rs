//! Ordered, coalescing persistence for project-scoped user interface state.

use std::{collections::BTreeMap, time::Duration};

use db::ProjectId;

use crate::{
    ProjectEditSessionId, ProjectSessionHandle, ProjectStoreError, ProjectStoreErrorCode,
    ProjectStoreProviderHandle,
};

/// Stable identity for one independently ordered user-state stream.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProjectUserStateKey {
    pub project_id: ProjectId,
    pub state_key: String,
    session: Option<ProjectEditSessionId>,
}

impl ProjectUserStateKey {
    pub fn new(project_id: ProjectId, state_key: impl Into<String>) -> Self {
        Self {
            project_id,
            state_key: state_key.into(),
            session: None,
        }
    }
}

#[derive(Clone)]
enum WriteTarget {
    User(ProjectStoreProviderHandle),
    DocumentProject(ProjectSessionHandle),
}

impl WriteTarget {
    async fn write(
        self,
        key: &ProjectUserStateKey,
        bytes: Vec<u8>,
    ) -> Result<(), ProjectStoreError> {
        match self {
            Self::User(provider) => {
                provider
                    .write_user_state(key.project_id, &key.state_key, bytes)
                    .await
            }
            Self::DocumentProject(session) => session
                .document_session()
                .expect("document project preference writer requires a bound session")
                .write_project_preference(&key.state_key, bytes)
                .await
                .map_err(|error| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        "write project preference",
                        error,
                    )
                }),
        }
    }
}

fn document_target(
    session: ProjectSessionHandle,
    key: &str,
) -> Result<(WriteTarget, ProjectUserStateKey), ProjectStoreError> {
    let document = session
        .document_session()
        .ok_or(ProjectStoreError::Unsupported {
            operation: "write project preference",
        })?;
    let mut identity = ProjectUserStateKey::new(session.manifest().project_id, key);
    identity.session = Some(document.edit_session_id());
    Ok((WriteTarget::DocumentProject(session), identity))
}

/// Observable completion for one persisted generation.
#[derive(Debug)]
pub struct ProjectUserStateWriteCompletion {
    pub key: ProjectUserStateKey,
    pub generation: u64,
    pub result: Result<(), ProjectStoreError>,
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use std::{
        collections::VecDeque,
        sync::{Arc, Condvar, Mutex, MutexGuard},
        time::Instant,
    };

    use super::*;

    #[derive(Clone)]
    struct PendingWrite {
        generation: u64,
        target: WriteTarget,
        bytes: Vec<u8>,
        queued_at: Instant,
        force: bool,
    }

    #[derive(Default)]
    struct KeyState {
        latest: Option<PendingWrite>,
        failed: Option<PendingWrite>,
        worker_running: bool,
    }

    #[derive(Default)]
    struct WriterState {
        next_generation: u64,
        keys: BTreeMap<ProjectUserStateKey, KeyState>,
        completions: VecDeque<ProjectUserStateWriteCompletion>,
    }

    #[derive(Default)]
    struct Shared {
        state: Mutex<WriterState>,
        idle: Condvar,
    }

    /// Native user-state writer. One worker is active per `(project, key)` and
    /// absorbs newer generations while an older write is in flight.
    pub struct ProjectUserStateWriter {
        shared: Arc<Shared>,
        debounce: Duration,
    }

    impl ProjectUserStateWriter {
        pub fn new(debounce: Duration) -> Self {
            Self {
                shared: Arc::new(Shared::default()),
                debounce,
            }
        }

        pub fn queue(
            &self,
            provider: ProjectStoreProviderHandle,
            key: ProjectUserStateKey,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            self.queue_target(WriteTarget::User(provider), key, bytes)
        }

        pub fn queue_project_preference(
            &self,
            session: ProjectSessionHandle,
            key: &str,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            let (target, identity) = document_target(session, key)?;
            self.queue_target(target, identity, bytes)
        }

        fn queue_target(
            &self,
            target: WriteTarget,
            key: ProjectUserStateKey,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            let generation = {
                let mut state = lock_state(&self.shared);
                state.next_generation = state.next_generation.checked_add(1).ok_or_else(|| {
                    writer_error("queue user state", "user-state generation overflow")
                })?;
                let generation = state.next_generation;
                let entry = state.keys.entry(key.clone()).or_default();
                entry.latest = Some(PendingWrite {
                    generation,
                    target,
                    bytes,
                    queued_at: Instant::now(),
                    force: false,
                });
                entry.failed = None;
                if entry.worker_running {
                    return Ok(generation);
                }
                entry.worker_running = true;
                generation
            };

            let shared = Arc::clone(&self.shared);
            let worker_key = key.clone();
            let debounce = self.debounce;
            if let Err(error) = std::thread::Builder::new()
                .name("cell-user-state-writer".into())
                .spawn(move || run_worker(shared, worker_key, debounce))
            {
                let failure = writer_error("spawn user-state writer", error);
                let mut state = lock_state(&self.shared);
                if let Some(entry) = state.keys.get_mut(&key) {
                    entry.worker_running = false;
                    entry.failed = entry
                        .latest
                        .take()
                        .filter(|pending| matches!(pending.target, WriteTarget::User(_)));
                }
                self.shared.idle.notify_all();
                return Err(failure);
            }
            Ok(generation)
        }

        pub fn poll_completed(&self) -> Option<ProjectUserStateWriteCompletion> {
            lock_state(&self.shared).completions.pop_front()
        }

        /// Bypasses the debounce delay for every generation not yet started.
        pub fn request_flush(&self) {
            let mut state = lock_state(&self.shared);
            for entry in state.keys.values_mut() {
                if let Some(latest) = entry.latest.as_mut() {
                    latest.force = true;
                }
            }
            self.shared.idle.notify_all();
        }

        pub fn is_idle(&self) -> bool {
            let state = lock_state(&self.shared);
            state
                .keys
                .values()
                .all(|entry| !entry.worker_running && entry.latest.is_none())
        }

        /// Forces queued generations to start and waits for active writers for
        /// at most `timeout`. A failed write is complete (and observable), so it
        /// does not make shutdown wait forever.
        pub fn flush_blocking(&self, timeout: Duration) -> bool {
            self.request_flush();
            let deadline = Instant::now() + timeout;
            let mut state = lock_state(&self.shared);
            loop {
                if state
                    .keys
                    .values()
                    .all(|entry| !entry.worker_running && entry.latest.is_none())
                {
                    return true;
                }
                let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = self.shared.idle.wait_timeout(state, remaining);
                let (next, timeout_result) = match waited {
                    Ok(value) => value,
                    Err(poisoned) => poisoned.into_inner(),
                };
                state = next;
                if timeout_result.timed_out() {
                    return state
                        .keys
                        .values()
                        .all(|entry| !entry.worker_running && entry.latest.is_none());
                }
            }
        }
    }

    impl Default for ProjectUserStateWriter {
        fn default() -> Self {
            Self::new(Duration::from_millis(150))
        }
    }

    impl Drop for ProjectUserStateWriter {
        fn drop(&mut self) {
            if !self.flush_blocking(Duration::from_secs(2)) {
                eprintln!("user-state shutdown flush timed out; queued writes are still running");
            }
        }
    }

    fn run_worker(shared: Arc<Shared>, key: ProjectUserStateKey, debounce: Duration) {
        loop {
            let pending = {
                let mut state = lock_state(&shared);
                loop {
                    let Some(entry) = state.keys.get_mut(&key) else {
                        shared.idle.notify_all();
                        return;
                    };
                    let Some(latest) = entry.latest.as_ref() else {
                        entry.worker_running = false;
                        shared.idle.notify_all();
                        return;
                    };
                    let ready_at = latest.queued_at + debounce;
                    if !latest.force
                        && let Some(remaining) = ready_at.checked_duration_since(Instant::now())
                    {
                        let waited = shared.idle.wait_timeout(state, remaining);
                        state = match waited {
                            Ok((next, _)) => next,
                            Err(poisoned) => poisoned.into_inner().0,
                        };
                        continue;
                    }
                    break entry
                        .latest
                        .take()
                        .expect("pending user-state write was checked");
                }
            };

            // A failed project preference must not hold the original writer lease.
            let retry = matches!(pending.target, WriteTarget::User(_)).then(|| pending.clone());
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                pollster::block_on(pending.target.write(&key, pending.bytes))
            }))
            .unwrap_or_else(|_| Err(writer_error("write user state", "provider panicked")));
            let failed = result.is_err();
            if let Err(error) = &result {
                eprintln!(
                    "user-state write failed: project={} key={} generation={} error={error}",
                    key.project_id, key.state_key, pending.generation
                );
            }
            let mut state = lock_state(&shared);
            state
                .completions
                .push_back(ProjectUserStateWriteCompletion {
                    key: key.clone(),
                    generation: pending.generation,
                    result,
                });
            let entry = state.keys.entry(key.clone()).or_default();
            entry.failed = if failed { retry } else { None };
            if entry.latest.is_none() {
                entry.worker_running = false;
                shared.idle.notify_all();
                return;
            }
        }
    }

    fn lock_state(shared: &Shared) -> MutexGuard<'_, WriterState> {
        shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn writer_error(operation: &'static str, error: impl std::fmt::Display) -> ProjectStoreError {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::Internal, operation, error)
    }

    #[cfg(test)]
    mod tests {
        use std::sync::{Condvar, Mutex};

        use cell_id::{IdGeneratorExt, SequenceIdGenerator};

        use crate::{
            ProjectAccessMode, ProjectCreateRequest, ProjectLocator, ProjectSessionHandle,
            ProjectStoreCapabilities, ProjectStoreFuture, ProjectStoreProvider,
        };

        use super::*;

        #[derive(Default)]
        struct ProbeState {
            writes: Vec<(ProjectId, String, Vec<u8>)>,
            first_started: bool,
            release_first: bool,
            fail_next: bool,
            panic_next: bool,
        }

        #[derive(Default)]
        struct ProbeProvider {
            state: Arc<(Mutex<ProbeState>, Condvar)>,
        }

        impl ProbeProvider {
            fn wait_for_first(&self) {
                let (lock, ready) = &*self.state;
                let mut state = lock.lock().unwrap();
                while !state.first_started {
                    state = ready.wait(state).unwrap();
                }
            }

            fn release_first(&self) {
                let (lock, ready) = &*self.state;
                lock.lock().unwrap().release_first = true;
                ready.notify_all();
            }
        }

        impl ProjectStoreProvider for ProbeProvider {
            fn capabilities(&self) -> ProjectStoreCapabilities {
                ProjectStoreCapabilities::default()
            }

            fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<crate::ProjectStoreRecord>> {
                Box::pin(async { Ok(Vec::new()) })
            }

            fn create_project(
                &self,
                _request: ProjectCreateRequest,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async {
                    Err(ProjectStoreError::Unsupported {
                        operation: "create",
                    })
                })
            }

            fn open_project(
                &self,
                _locator: ProjectLocator,
                _access_mode: ProjectAccessMode,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async { Err(ProjectStoreError::Unsupported { operation: "open" }) })
            }

            fn read_user_state(
                &self,
                _project: ProjectId,
                _key: &str,
            ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
                Box::pin(async { Ok(None) })
            }

            fn write_user_state(
                &self,
                project: ProjectId,
                key: &str,
                bytes: Vec<u8>,
            ) -> ProjectStoreFuture<'_, ()> {
                let key = key.to_owned();
                Box::pin(async move {
                    let (lock, ready) = &*self.state;
                    let mut state = lock.lock().unwrap();
                    if state.panic_next {
                        state.panic_next = false;
                        drop(state);
                        panic!("injected provider panic");
                    }
                    if !state.first_started {
                        state.first_started = true;
                        ready.notify_all();
                        while !state.release_first {
                            state = ready.wait(state).unwrap();
                        }
                    }
                    if state.fail_next {
                        state.fail_next = false;
                        return Err(writer_error("probe write", "injected failure"));
                    }
                    state.writes.push((project, key, bytes));
                    Ok(())
                })
            }
        }

        fn project() -> ProjectId {
            let mut ids = SequenceIdGenerator::default();
            ids.generate()
        }

        #[test]
        fn panicking_provider_is_observable_and_writer_can_be_reused() {
            let provider = Arc::new(ProbeProvider::default());
            {
                let mut state = provider.state.0.lock().unwrap();
                state.panic_next = true;
                state.first_started = true;
                state.release_first = true;
            }
            let writer = ProjectUserStateWriter::new(Duration::ZERO);
            let key = ProjectUserStateKey::new(project(), "browser");
            writer
                .queue(provider.clone(), key.clone(), b"old".to_vec())
                .unwrap();
            assert!(writer.flush_blocking(Duration::from_secs(2)));
            assert!(writer.poll_completed().unwrap().result.is_err());
            writer.queue(provider, key, b"new".to_vec()).unwrap();
            assert!(writer.flush_blocking(Duration::from_secs(2)));
            assert!(writer.poll_completed().unwrap().result.is_ok());
        }

        #[test]
        fn user_state_last_write_wins_and_updates_are_coalesced() {
            let provider = Arc::new(ProbeProvider::default());
            let handle: ProjectStoreProviderHandle = provider.clone();
            let writer = ProjectUserStateWriter::new(Duration::ZERO);
            let key = ProjectUserStateKey::new(project(), "browser");
            writer
                .queue(handle.clone(), key.clone(), b"one".to_vec())
                .unwrap();
            provider.wait_for_first();
            writer
                .queue(handle.clone(), key.clone(), b"two".to_vec())
                .unwrap();
            writer.queue(handle, key, b"three".to_vec()).unwrap();
            provider.release_first();
            assert!(writer.flush_blocking(Duration::from_secs(2)));

            let writes = provider.state.0.lock().unwrap().writes.clone();
            assert_eq!(writes.len(), 2);
            assert_eq!(writes[0].2, b"one");
            assert_eq!(writes[1].2, b"three");
        }

        #[test]
        fn user_state_write_failure_is_observable_and_does_not_stick_busy() {
            let provider = Arc::new(ProbeProvider::default());
            {
                let mut state = provider.state.0.lock().unwrap();
                state.first_started = true;
                state.release_first = true;
                state.fail_next = true;
            }
            let writer = ProjectUserStateWriter::new(Duration::ZERO);
            let handle: ProjectStoreProviderHandle = provider;
            writer
                .queue(
                    handle.clone(),
                    ProjectUserStateKey::new(project(), "browser"),
                    b"one".to_vec(),
                )
                .unwrap();
            assert!(writer.flush_blocking(Duration::from_secs(2)));
            assert!(writer.poll_completed().unwrap().result.is_err());
            assert!(writer.is_idle());

            writer
                .queue(
                    handle,
                    ProjectUserStateKey::new(project(), "browser"),
                    b"two".to_vec(),
                )
                .unwrap();
            assert!(writer.flush_blocking(Duration::from_secs(2)));
            assert!(writer.poll_completed().unwrap().result.is_ok());
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use std::{cell::RefCell, collections::VecDeque, rc::Rc};

    use wasm_bindgen::JsCast;

    use super::*;

    #[derive(Clone)]
    struct PendingWrite {
        generation: u64,
        target: WriteTarget,
        bytes: Vec<u8>,
        force: bool,
    }

    #[derive(Default)]
    struct KeyState {
        latest: Option<PendingWrite>,
        worker_running: bool,
    }

    #[derive(Default)]
    struct WriterState {
        next_generation: u64,
        keys: BTreeMap<ProjectUserStateKey, KeyState>,
        completions: VecDeque<ProjectUserStateWriteCompletion>,
    }

    pub struct ProjectUserStateWriter {
        state: Rc<RefCell<WriterState>>,
        debounce: Duration,
    }

    impl ProjectUserStateWriter {
        pub fn new(debounce: Duration) -> Self {
            Self {
                state: Rc::new(RefCell::new(WriterState::default())),
                debounce,
            }
        }

        pub fn queue(
            &self,
            provider: ProjectStoreProviderHandle,
            key: ProjectUserStateKey,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            self.queue_target(WriteTarget::User(provider), key, bytes)
        }

        pub fn queue_project_preference(
            &self,
            session: ProjectSessionHandle,
            key: &str,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            let (target, identity) = document_target(session, key)?;
            self.queue_target(target, identity, bytes)
        }

        fn queue_target(
            &self,
            target: WriteTarget,
            key: ProjectUserStateKey,
            bytes: Vec<u8>,
        ) -> Result<u64, ProjectStoreError> {
            let (generation, start_worker) = {
                let mut state = self.state.borrow_mut();
                state.next_generation = state.next_generation.checked_add(1).ok_or_else(|| {
                    ProjectStoreError::provider_with_code(
                        crate::ProjectStoreErrorCode::Internal,
                        "queue user state",
                        "user-state generation overflow",
                    )
                })?;
                let generation = state.next_generation;
                let entry = state.keys.entry(key.clone()).or_default();
                let force = matches!(target, WriteTarget::DocumentProject(_));
                entry.latest = Some(PendingWrite {
                    generation,
                    target,
                    bytes,
                    force,
                });
                let start = !entry.worker_running;
                entry.worker_running = true;
                (generation, start)
            };
            if start_worker {
                let state = Rc::clone(&self.state);
                let debounce = self.debounce;
                wasm_bindgen_futures::spawn_local(async move {
                    run_worker(state, key, debounce).await;
                });
            }
            Ok(generation)
        }

        pub fn poll_completed(&self) -> Option<ProjectUserStateWriteCompletion> {
            self.state.borrow_mut().completions.pop_front()
        }

        pub fn request_flush(&self) {
            for entry in self.state.borrow_mut().keys.values_mut() {
                if let Some(latest) = entry.latest.as_mut() {
                    latest.force = true;
                }
            }
        }

        pub fn is_idle(&self) -> bool {
            self.state
                .borrow()
                .keys
                .values()
                .all(|entry| !entry.worker_running && entry.latest.is_none())
        }

        /// Drain queued writes before changing projects while the page is alive.
        pub fn flush(
            &self,
            timeout: Duration,
        ) -> impl std::future::Future<Output = bool> + 'static {
            self.request_flush();
            let state = Rc::clone(&self.state);
            async move {
                let deadline = js_sys::Date::now() + timeout.as_millis() as f64;
                loop {
                    if state
                        .borrow()
                        .keys
                        .values()
                        .all(|entry| !entry.worker_running && entry.latest.is_none())
                    {
                        return true;
                    }
                    if js_sys::Date::now() >= deadline {
                        return false;
                    }
                    wait(Duration::from_millis(5)).await;
                }
            }
        }
    }

    impl Default for ProjectUserStateWriter {
        fn default() -> Self {
            Self::new(Duration::from_millis(150))
        }
    }

    async fn run_worker(
        state: Rc<RefCell<WriterState>>,
        key: ProjectUserStateKey,
        debounce: Duration,
    ) {
        loop {
            let force = state
                .borrow()
                .keys
                .get(&key)
                .and_then(|entry| entry.latest.as_ref())
                .is_none_or(|pending| pending.force);
            if !force && !debounce.is_zero() {
                wait(debounce).await;
            }
            let Some(pending) = state
                .borrow_mut()
                .keys
                .get_mut(&key)
                .and_then(|entry| entry.latest.take())
            else {
                if let Some(entry) = state.borrow_mut().keys.get_mut(&key) {
                    entry.worker_running = false;
                }
                return;
            };
            let result = pending.target.write(&key, pending.bytes).await;
            let mut writer = state.borrow_mut();
            writer
                .completions
                .push_back(ProjectUserStateWriteCompletion {
                    key: key.clone(),
                    generation: pending.generation,
                    result,
                });
            let entry = writer.keys.entry(key.clone()).or_default();
            if entry.latest.is_none() {
                entry.worker_running = false;
                return;
            }
        }
    }

    async fn wait(duration: Duration) {
        let milliseconds = i32::try_from(duration.as_millis()).unwrap_or(i32::MAX);
        let promise = js_sys::Promise::new(&mut |resolve, _reject| {
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    resolve.unchecked_ref(),
                    milliseconds,
                );
            } else {
                let _ = resolve.call0(&wasm_bindgen::JsValue::UNDEFINED);
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}

pub use platform::ProjectUserStateWriter;
