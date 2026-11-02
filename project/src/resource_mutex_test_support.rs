//! Default-off Native QA lock handshake; no resource read/write API.
use crate::{ProjectSessionErrorCode, ProjectSessionPortError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct State {
    entered: bool,
    released: bool,
    timed_out: bool,
}
struct Shared {
    project: db::ProjectId,
    state: Mutex<State>,
    changed: Condvar,
}
pub struct ProjectResourceMutexTestBarrier {
    shared: Arc<Shared>,
}
#[derive(Clone)]
pub struct ProjectResourceMutexTestToken {
    shared: Arc<Shared>,
}
fn failure(message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::Cancelled,
        "resource mutex test barrier",
        message,
    )
}
impl ProjectResourceMutexTestBarrier {
    pub fn new(project: db::ProjectId) -> Self {
        Self {
            shared: Arc::new(Shared {
                project,
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
            }),
        }
    }
    pub fn token(&self) -> ProjectResourceMutexTestToken {
        ProjectResourceMutexTestToken {
            shared: self.shared.clone(),
        }
    }
    pub fn wait_entered(&self, timeout: Duration) -> Result<(), ProjectSessionPortError> {
        let state = self
            .shared
            .state
            .lock()
            .map_err(|_| failure("poisoned handshake"))?;
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, timeout.min(Duration::from_secs(5)), |s| {
                !s.entered && !s.released
            })
            .map_err(|_| failure("poisoned handshake"))?;
        if state.entered && !state.released {
            Ok(())
        } else {
            Err(failure("guard did not enter or already released"))
        }
    }
    pub fn observation(&self) -> (bool, bool, bool) {
        let state = self.shared.state.lock().expect("test barrier state");
        (state.entered, state.released, state.timed_out)
    }
    pub fn release(&self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.released = true;
            self.shared.changed.notify_all();
        }
    }
}
impl Drop for ProjectResourceMutexTestBarrier {
    fn drop(&mut self) {
        self.release();
    }
}
impl ProjectResourceMutexTestToken {
    /// Read-only handshake observation for the original read scheduler.
    pub fn wait_entered(&self, timeout: Duration) -> Result<(), ProjectSessionPortError> {
        let state = self
            .shared
            .state
            .lock()
            .map_err(|_| failure("poisoned handshake"))?;
        let (state, _) = self
            .shared
            .changed
            .wait_timeout_while(state, timeout.min(Duration::from_secs(5)), |s| {
                !s.entered && !s.released
            })
            .map_err(|_| failure("poisoned handshake"))?;
        if state.entered && !state.released {
            Ok(())
        } else {
            Err(failure("guard did not enter or already released"))
        }
    }
    pub(crate) fn project(&self) -> db::ProjectId {
        self.shared.project
    }
    pub(crate) fn hold_entered(&self) -> Result<(), ProjectSessionPortError> {
        let mut state = self
            .shared
            .state
            .lock()
            .map_err(|_| failure("poisoned handshake"))?;
        if state.released {
            return Err(failure("barrier was retired"));
        }
        state.entered = true;
        self.shared.changed.notify_all();
        let (mut state, timeout) = self
            .shared
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |s| !s.released)
            .map_err(|_| failure("poisoned handshake"))?;
        if timeout.timed_out() && !state.released {
            state.timed_out = true;
            state.released = true;
            self.shared.changed.notify_all();
            return Err(failure("guard released after five-second deadline"));
        }
        Ok(())
    }
}
