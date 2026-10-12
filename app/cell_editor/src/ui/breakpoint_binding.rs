//! Bind configuration generations to frozen runs without reading author documents.
use super::*;
use crate::debug_breakpoints::binding::{FrozenBreakpointBindings, bind_configuration};

#[derive(Default)]
pub(super) struct BindingState {
    attempted: Option<(::blueprint::RunId, u64, u64)>,
    pub(super) bindings: Option<FrozenBreakpointBindings>,
    pub(super) error: Option<String>,
}

impl BindingState {
    pub(super) fn installed(
        &mut self,
        run: ::blueprint::RunId,
        session_generation: u64,
        bindings: FrozenBreakpointBindings,
    ) {
        self.attempted = Some((run, session_generation, bindings.generation));
        self.bindings = Some(bindings);
        self.error = None;
    }
}

impl CellEditor {
    /// Host wakes and visible frames use the same path. Unchanged generations
    /// do no catalog scan, policy installation, document IO or VM execution.
    pub(super) fn poll_runtime_breakpoint_binding(&mut self) -> bool {
        let generation = self.project_controller.application_session_generation();
        let mut shared = self.application_run_ui.shared.borrow_mut();
        let Some(live) = shared.as_mut() else {
            let changed = self.breakpoint_binding.attempted.is_some();
            self.breakpoint_binding = Default::default();
            return changed;
        };
        if !live.authorized || self.application_run_ui.bound_session_generation != Some(generation)
        {
            return false;
        }
        let Ok(configuration) = self.project_controller.breakpoint_configuration() else {
            return false;
        };
        if configuration.project() != live.run.frozen_input().project {
            return false;
        }
        let key = (
            live.run.observe().run,
            generation,
            configuration.generation(),
        );
        if self.breakpoint_binding.attempted == Some(key) {
            return false;
        }
        self.breakpoint_binding.attempted = Some(key);
        let result =
            bind_configuration(configuration, live.run.prepared_input()).and_then(|bindings| {
                live.run
                    .session_mut()
                    .set_debug_source_policies(bindings.policies.clone())
                    .map_err(|error| error.to_string())?;
                Ok(bindings)
            });
        drop(shared);
        match result {
            Ok(bindings) => self
                .breakpoint_binding
                .installed(key.0, generation, bindings),
            Err(error) => {
                self.breakpoint_binding.error = Some(error.clone());
                self.with_workbench_mut(|workbench| {
                    workbench.chrome_mut().status_left = format!("断点运行绑定失败：{error}");
                });
            }
        }
        true
    }
}
