//! Personal breakpoint persistence. This owns no author document or runtime policy.
//! Loads are retired by session identity; all writes use the controller's existing writer.

use super::*;
use crate::debug_breakpoints::{
    BreakpointChange, BreakpointConfiguration, BreakpointRecord, BreakpointTarget, USER_STATE_KEY,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BreakpointPersistencePhase {
    Closed,
    Loading,
    Ready,
    Dirty,
    Saving,
    Error,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BreakpointPersistenceStatus {
    pub project: Option<ProjectId>,
    pub session_generation: u64,
    pub phase: BreakpointPersistencePhase,
    pub generation: Option<u64>,
    pub saved_generation: Option<u64>,
    /// The actual shared writer token, never the model's generation.
    pub writer_generation: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LoadIdentity {
    project: ProjectId,
    session_generation: u64,
    serial: u64,
}

struct LoadedConfiguration {
    identity: LoadIdentity,
    result: Result<Option<Vec<u8>>, String>,
}

struct BoundConfiguration {
    identity: LoadIdentity,
    configuration: Option<BreakpointConfiguration>,
    saved_generation: Option<u64>,
    /// (actual writer generation, configuration generation captured by that write).
    queued: Option<(u64, u64)>,
    error: Option<String>,
}

pub(super) struct BreakpointControllerState {
    current: Option<BoundConfiguration>,
    serial: u64,
    loads: ProjectTaskHost<LoadedConfiguration>,
    active_load: Option<LoadIdentity>,
}

impl Default for BreakpointControllerState {
    fn default() -> Self {
        Self {
            current: None,
            serial: 0,
            loads: ProjectTaskHost::new(),
            active_load: None,
        }
    }
}

impl ProjectController {
    /// Register this alongside the other lanes in set_host_completion_waker.
    /// ProjectTaskHost wakes after publishing the receipt, without needing a UI frame.
    pub(crate) fn set_breakpoint_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.authoring.debug_breakpoints
            .loads
            .set_completion_waker(Some(wake));
    }

    /// A run-preparation gate, not an author-command admission gate. A load error
    /// ends the wait and remains available through configuration/status queries.
    pub(crate) fn breakpoint_load_pending(&self) -> bool {
        self.authoring.debug_breakpoints
            .current
            .as_ref()
            .is_some_and(|current| current.configuration.is_none() && current.error.is_none())
    }

    pub(crate) fn breakpoint_configuration(&self) -> Result<&BreakpointConfiguration, String> {
        let current = self
            .authoring.debug_breakpoints
            .current
            .as_ref()
            .ok_or("no open breakpoint project")?;
        if self.current_project_id() != Some(current.identity.project)
            || self.session_binding_generation != current.identity.session_generation
        {
            return Err("breakpoint project session has changed".into());
        }
        current.configuration.as_ref().ok_or_else(|| {
            current
                .error
                .clone()
                .unwrap_or_else(|| "breakpoint configuration is loading".into())
        })
    }

    pub(crate) fn breakpoint_persistence_status(&self) -> BreakpointPersistenceStatus {
        let Some(current) = &self.authoring.debug_breakpoints.current else {
            return BreakpointPersistenceStatus {
                project: None,
                session_generation: self.session_binding_generation,
                phase: BreakpointPersistencePhase::Closed,
                generation: None,
                saved_generation: None,
                writer_generation: None,
                error: None,
            };
        };
        let generation = current
            .configuration
            .as_ref()
            .map(BreakpointConfiguration::generation);
        let phase = if current.error.is_some() {
            BreakpointPersistencePhase::Error
        } else if generation.is_none() {
            BreakpointPersistencePhase::Loading
        } else if current.queued.is_some() {
            BreakpointPersistencePhase::Saving
        } else if generation != current.saved_generation {
            BreakpointPersistencePhase::Dirty
        } else {
            BreakpointPersistencePhase::Ready
        };
        BreakpointPersistenceStatus {
            project: Some(current.identity.project),
            session_generation: current.identity.session_generation,
            phase,
            generation,
            saved_generation: current.saved_generation,
            writer_generation: current.queued.map(|(writer, _)| writer),
            error: current.error.clone(),
        }
    }

    pub(crate) fn set_breakpoint(
        &mut self,
        expected_generation: u64,
        record: BreakpointRecord,
    ) -> Result<BreakpointChange, String> {
        self.change_breakpoints(|configuration| configuration.set(expected_generation, record))
    }

    pub(crate) fn remove_breakpoint(
        &mut self,
        expected_generation: u64,
        target: BreakpointTarget,
    ) -> Result<BreakpointChange, String> {
        self.change_breakpoints(|configuration| configuration.remove(expected_generation, target))
    }

    pub(crate) fn clear_breakpoints(
        &mut self,
        project: ProjectId,
        expected_generation: u64,
    ) -> Result<BreakpointChange, String> {
        self.change_breakpoints(|configuration| configuration.clear(project, expected_generation))
    }

    fn change_breakpoints(
        &mut self,
        change: impl FnOnce(
            &mut BreakpointConfiguration,
        )
            -> Result<BreakpointChange, crate::debug_breakpoints::BreakpointError>,
    ) -> Result<BreakpointChange, String> {
        // Unknown/failed reads never become an implicitly empty writable model.
        self.breakpoint_configuration()?;
        let current = self
            .authoring.debug_breakpoints
            .current
            .as_mut()
            .expect("checked binding");
        let change = change(current.configuration.as_mut().expect("checked load"))
            .map_err(|error| error.to_string())?;
        if change.changed {
            self.queue_breakpoint_configuration();
        }
        // This acknowledges the in-memory change. Only the persistence status
        // acknowledges storage; a queue/write error does not undo accepted edits.
        Ok(change)
    }

    /// Explicit retry after a reported write failure. It cannot bypass a failed load.
    pub(crate) fn retry_breakpoint_persistence(&mut self) -> Result<(), String> {
        self.breakpoint_configuration()?;
        let current = self
            .authoring.debug_breakpoints
            .current
            .as_ref()
            .expect("checked binding");
        if current.queued.is_none()
            && current.saved_generation != current.configuration.as_ref().map(|c| c.generation())
        {
            self.queue_breakpoint_configuration();
        }
        Ok(())
    }

    fn queue_breakpoint_configuration(&mut self) {
        let current = self
            .authoring.debug_breakpoints
            .current
            .as_mut()
            .expect("loaded binding");
        let configuration = current
            .configuration
            .as_ref()
            .expect("loaded configuration");
        let result = (|| {
            let saved = configuration
                .save(current.identity.project)
                .map_err(|e| e.to_string())?;
            let provider = self
                .provider
                .clone()
                .ok_or("project user-state provider unavailable")?;
            self.browser_state.browser_state_writer
                .queue(
                    provider,
                    ProjectUserStateKey::new(saved.project, USER_STATE_KEY),
                    saved.bytes,
                )
                .map(|writer| (writer, saved.generation))
                .map_err(|error| error.to_string())
        })();
        match result {
            Ok(queued) => {
                current.queued = Some(queued);
                current.error = None;
                self.browser_state.browser_state_poll_pending = true;
            }
            Err(error) => {
                current.queued = None;
                current.error = Some(error.clone());
                self.breakpoint_warning(format!(
                    "breakpoint configuration was not queued: {error}"
                ));
            }
        }
    }

    pub(super) fn bind_breakpoint_session(&mut self) {
        let Some(session) = self.session.as_ref() else {
            self.authoring.debug_breakpoints.current = None;
            return;
        };
        let next = self.authoring.debug_breakpoints.serial.checked_add(1);
        if let Some(serial) = next {
            self.authoring.debug_breakpoints.serial = serial;
        }
        self.authoring.debug_breakpoints.current = Some(BoundConfiguration {
            identity: LoadIdentity {
                project: session.manifest().project_id,
                session_generation: self.session_binding_generation,
                serial: self.authoring.debug_breakpoints.serial,
            },
            configuration: None,
            saved_generation: None,
            queued: None,
            error: next
                .is_none()
                .then(|| "breakpoint load serial exhausted".into()),
        });
        // The existing lifecycle flush also covers breakpoint writes. Wait for
        // it in poll before reading, including same-project close/reopen.
        self.browser_state.browser_state_writer.request_flush();
    }

    pub(super) fn breakpoint_background_pending(&self) -> bool {
        self.authoring.debug_breakpoints.loads.is_pending() || self.breakpoint_load_pending()
    }

    pub(super) fn poll_breakpoint_configuration(&mut self) -> bool {
        let mut changed = false;
        if let Some(result) = self.authoring.debug_breakpoints.loads.poll() {
            let identity = self.authoring.debug_breakpoints.active_load.take();
            match result {
                Ok(loaded) => changed |= self.apply_breakpoint_load(loaded),
                Err(error) => {
                    if let Some(identity) = identity {
                        changed |= self.apply_breakpoint_load(LoadedConfiguration {
                            identity,
                            result: Err(error.to_string()),
                        });
                    }
                }
            }
        }
        if self.authoring.debug_breakpoints.loads.is_pending() || !self.browser_state.browser_state_writer.is_idle() {
            return changed;
        }
        let Some(current) = &self.authoring.debug_breakpoints.current else {
            return changed;
        };
        if current.configuration.is_some() || current.error.is_some() {
            return changed;
        }
        let identity = current.identity;
        let Some(provider) = self.provider.clone() else {
            return self.apply_breakpoint_load(LoadedConfiguration {
                identity,
                result: Err("project user-state provider unavailable".into()),
            }) || changed;
        };
        match self.authoring.debug_breakpoints.loads.dispatch(move || async move {
            LoadedConfiguration {
                identity,
                result: provider
                    .read_user_state(identity.project, USER_STATE_KEY)
                    .await
                    .map_err(|error| error.to_string()),
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => self.authoring.debug_breakpoints.active_load = Some(identity),
            Ok(ProjectTaskDispatch::Busy) => {}
            Err(error) => {
                changed |= self.apply_breakpoint_load(LoadedConfiguration {
                    identity,
                    result: Err(error.to_string()),
                });
            }
        }
        changed
    }

    fn apply_breakpoint_load(&mut self, loaded: LoadedConfiguration) -> bool {
        let Some(current) = self.authoring.debug_breakpoints.current.as_mut() else {
            return false;
        };
        if current.identity != loaded.identity
            || current.configuration.is_some()
            || current.error.is_some()
        {
            return false;
        }
        let result = loaded.result.and_then(|bytes| {
            let mut configuration = BreakpointConfiguration::new(loaded.identity.project);
            if let Some(bytes) = bytes {
                configuration
                    .restore(loaded.identity.project, 0, &bytes)
                    .map_err(|error| error.to_string())?;
            }
            Ok(configuration)
        });
        match result {
            Ok(configuration) => {
                current.saved_generation = Some(configuration.generation());
                current.configuration = Some(configuration);
            }
            Err(error) => {
                current.error = Some(error.clone());
                self.breakpoint_warning(format!(
                    "breakpoint configuration could not be loaded: {error}"
                ));
            }
        }
        true
    }

    pub(super) fn consume_breakpoint_write_completion(
        &mut self,
        completion: &cell_project::ProjectUserStateWriteCompletion,
    ) -> bool {
        if completion.key.state_key != USER_STATE_KEY {
            return false;
        }
        if let Some(current) = &mut self.authoring.debug_breakpoints.current
            && current.identity.project == completion.key.project_id
            && let Some((writer, configuration)) = current.queued
            && writer == completion.generation
        {
            current.queued = None;
            match &completion.result {
                Ok(()) => {
                    current.saved_generation = Some(configuration);
                    current.error = None;
                }
                Err(error) => current.error = Some(error.to_string()),
            }
        }
        // Retired errors remain visible without changing the new session's status.
        if let Err(error) = &completion.result {
            self.breakpoint_warning(format!(
                "breakpoint save failed for project {} (writer generation {}): {error}",
                completion.key.project_id, completion.generation,
            ));
        }
        true
    }

    fn breakpoint_warning(&mut self, message: String) {
        self.browser_state.browser_state_warnings.push_back(controller_error(
            ProjectControllerErrorCode::Internal,
            message,
        ));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "debug_breakpoints_tests.rs"]
mod tests;
