//! Window control for an independent application run. Runtime hosts receive only frozen input.
use crate::{
    application_run::ApplicationRun, run_compile::PreparedRunInput, runtime_ui_host::RuntimeUiHost,
};
use blueprint::OwnerHandle;
use cell_project::task_host::ProjectTaskHost;
use eui::UiFrame;
use math::Rect;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

pub(crate) struct LiveApplicationUi {
    pub run: ApplicationRun,
    pub host: RuntimeUiHost,
    pub bounds: Rect,
    pub regions: BTreeMap<OwnerHandle, Rect>,
    pub focused: Option<OwnerHandle>,
    pub platform: UiFrame,
    pub surface_visible: bool,
    pub window_focused: bool,
    pub flush_input: bool,
    pub authorized: bool,
}
pub(crate) type SharedApplicationRun = Rc<RefCell<Option<LiveApplicationUi>>>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthorStartGate {
    Ready,
    DraftActive,
    Pending,
}
pub(crate) struct PreparingRun {
    pub sequence: u64,
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub token: cell_storage::CancellationToken,
}
pub(crate) struct ApplicationRunUi {
    pub shared: SharedApplicationRun,
    pub tasks: ProjectTaskHost<(u64, Result<Arc<PreparedRunInput>, String>)>,
    pub preparing: Option<PreparingRun>,
    pub next_sequence: u64,
    pub view: Option<eui::WidgetId>,
    pub status: String,
    pub gate: AuthorStartGate,
    pub bound_session_generation: Option<u64>,
}
impl Default for ApplicationRunUi {
    fn default() -> Self {
        Self {
            shared: Rc::new(RefCell::new(None)),
            tasks: Default::default(),
            preparing: None,
            next_sequence: 0,
            view: None,
            status: String::new(),
            gate: AuthorStartGate::Ready,
            bound_session_generation: None,
        }
    }
}
impl Drop for ApplicationRunUi {
    fn drop(&mut self) {
        if let Some(preparing) = self.preparing.take() {
            preparing.token.cancel();
        }
        if let Some(mut live) = self.shared.borrow_mut().take() {
            live.run.stop(&mut live.host);
        }
    }
}
impl ApplicationRunUi {
    pub fn needs_frame(&self) -> bool {
        self.tasks.is_pending()
            || self.shared.borrow().as_ref().is_some_and(|live| {
                live.run.observe().state == cell_runtime::RunState::Running
                    && (live.run.observe().tasks > 0
                        || live.run.observe().queued_events > 0
                        || live.host.pending_len() > 0
                        || live.platform.animations_active)
            })
    }
    pub fn running(&self) -> bool {
        self.preparing.is_some()
            || self.shared.borrow().as_ref().is_some_and(|live| {
                matches!(
                    live.run.observe().state,
                    cell_runtime::RunState::Running | cell_runtime::RunState::Paused
                )
            })
    }
}
