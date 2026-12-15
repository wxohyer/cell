//! Window control for an independent application run. Runtime hosts receive only frozen input.
use crate::{
    application_run::ApplicationRun, application_runtime_host::ApplicationRuntimeHost,
    run_compile::PreparedRunInput,
};
use blueprint::OwnerHandle;
use cell_project::task_host::ProjectTaskHost;
use eui::UiFrame;
use math::Rect;
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) struct LiveApplicationUi {
    pub output_window: crate::run_observation::RunOutputWindow,
    pub run: ApplicationRun,
    pub host: ApplicationRuntimeHost,
    pub scene_presentation: crate::runtime_scene_surface::RuntimeScenePresentation,
    pub scene_presentation_owner: Option<OwnerHandle>,
    pub effect_presentation: Option<crate::runtime_effect_surface::RuntimeEffectPresentation>,
    pub effect_presentation_error: Option<String>,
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

pub(crate) struct GraphTrialCanvas {
    pub effect_targets: Option<
        std::sync::Arc<
            std::collections::BTreeMap<
                blueprint_editor::BindingId,
                cell_3d::effects::EffectBehaviorTarget,
            >,
        >,
    >,
    pub views: blueprint_editor_frontend::blueprint_surface::BlueprintViews,
    pub source: blueprint::DefinitionSourceKey,
    pub graph: blueprint_editor::GraphId,
    /// In visual trials, keep the inactive body while the workbench owns the visible one.
    pub alternate_view: Option<eui::WidgetRef>,
    pub last_trace: Option<cell_runtime::DebugHistoryLease>,
    pub input_focus_generation: Option<u64>,
    pub pointer_click: crate::application_run_surface::TrialPointerClick,
    pub auxiliary: Vec<GraphTrialAuxiliary>,
}

pub(crate) struct GraphTrialAuxiliary {
    pub region: eui_components::WorkbenchRegion,
    pub host: eui::WidgetId,
    pub visible: bool,
    pub active_key: Option<String>,
    pub tool_expansion: Vec<(&'static str, String, bool)>,
}

/// Return the unseen suffix of a bounded runtime diagnostic window and any evicted count.
/// Runtime's cumulative total distinguishes repeated identical failures after the ring is full.
pub(crate) fn consume_diagnostic_window(total: u64, len: usize, cursor: &mut u64) -> (u64, usize) {
    let first = total.saturating_sub(len as u64);
    let missed = first.saturating_sub(*cursor);
    let start = (*cursor).max(first).min(total).saturating_sub(first) as usize;
    *cursor = total;
    (missed, start)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunPurpose {
    Project,
    ScenePreview(db::AssetId),
    EventOnce(crate::blueprint_actions::BlueprintEditContext),
    GraphTrial(crate::blueprint_actions::BlueprintEditContext),
    UiTest(db::AssetId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthorStartGate {
    Ready,
    DraftActive,
    Pending,
}
pub(crate) struct PreparingRun {
    pub debug_on_start: bool,
    pub sequence: u64,
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub token: cell_storage::CancellationToken,
    pub graph: Option<crate::blueprint_actions::BlueprintEditContext>,
}
pub(crate) struct DeferredRunInput {
    pub sequence: u64,
    pub input: Arc<PreparedRunInput>,
    pub retries: u8,
    pub retry_at: web_time::Instant,
}
pub(crate) struct ApplicationRunUi {
    pub library_advance: crate::library_diagnostics::LibraryAdvanceDriver,
    #[cfg(test)]
    pub test_run_limits: Option<cell_runtime::RunLimits>,
    runtime_progress: Arc<AtomicBool>,
    pub runtime_progress_waker: Option<eui_winit::HostWaker>,
    pub shared: SharedApplicationRun,
    pub tasks: ProjectTaskHost<(u64, Result<Arc<PreparedRunInput>, String>)>,
    pub preparing: Option<PreparingRun>,
    pub next_sequence: u64,
    pub view: Option<eui::WidgetId>,
    pub graph_trial_canvas: Option<GraphTrialCanvas>,
    pub scene_preview: Option<db::AssetId>,
    pub scene_camera_seed: Option<cell_player::scene::camera::EditorViewSnapshot>,
    pub purpose: RunPurpose,
    pub ui_test_window: Option<eui::WidgetId>,
    pub event_once_started: Option<web_time::Instant>,
    pub event_once_paused: Option<web_time::Instant>,
    pub event_once_steps: u64,
    pub diagnostic_cursor: u64,
    /// A diagnostic run opens its existing Console at most once.
    pub diagnostic_output_run: Option<blueprint::RunId>,
    pub diagnostic_display_stamp: Option<(blueprint::RunId, u64, u64, bool)>,
    pub authorization_retry: crate::application_run_authorization_retry::AuthorizationRetry,
    pub waiting_scene_presentation: bool,
    pub previous_focus: Option<eui::WidgetId>,
    pub previous_focus_action: Option<(db::AssetId, crate::titlebar_toolbar::PrimaryAction)>,
    pub status: String,
    /// The bounded local diagnostic currently published to Workbench chrome.
    pub visible_diagnostic: Option<String>,
    pub gate: AuthorStartGate,
    pub bound_session_generation: Option<u64>,
    pub retired_images: Vec<cell_graphics::paint_image::ExternalImageId>,
    pub scene_tasks: ProjectTaskHost<(
        blueprint::RunId,
        u64,
        Result<crate::frozen_scene_input::PreparedSceneRuntimeInput, String>,
    )>,
    pub scene_read_queue: VecDeque<(
        blueprint::RunId,
        crate::runtime_scene_host::ScenePreparationRequest,
    )>,
    pub scene_read_active: Option<(blueprint::RunId, u64)>,
    pub automation_start_outcome: Option<(u64, Result<(), String>)>,
    pub deferred_start_input: Option<DeferredRunInput>,
}
impl Default for ApplicationRunUi {
    fn default() -> Self {
        Self {
            library_advance: Default::default(),
            #[cfg(test)]
            test_run_limits: None,
            runtime_progress: Arc::new(AtomicBool::new(false)),
            runtime_progress_waker: None,
            shared: Rc::new(RefCell::new(None)),
            tasks: Default::default(),
            preparing: None,
            next_sequence: 0,
            view: None,
            graph_trial_canvas: None,
            scene_preview: None,
            scene_camera_seed: None,
            purpose: RunPurpose::Project,
            ui_test_window: None,
            event_once_started: None,
            event_once_paused: None,
            event_once_steps: 0,
            diagnostic_cursor: 0,
            diagnostic_output_run: None,
            diagnostic_display_stamp: None,
            authorization_retry: Default::default(),
            waiting_scene_presentation: false,
            previous_focus: None,
            previous_focus_action: None,
            status: String::new(),
            visible_diagnostic: None,
            gate: AuthorStartGate::Ready,
            bound_session_generation: None,
            retired_images: Vec::new(),
            scene_tasks: Default::default(),
            scene_read_queue: VecDeque::new(),
            scene_read_active: None,
            automation_start_outcome: None,
            deferred_start_input: None,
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
    pub(crate) fn graph_trial_canvas_visible(&self) -> bool {
        self.graph_trial_canvas.as_ref().is_some_and(|canvas| {
            self.view.is_some() && canvas.views.debug_canvas_widget() == self.view
        })
    }

    pub(crate) fn bind_runtime_progress_waker(
        &mut self,
        wake: eui_winit::HostWaker,
    ) -> eui_winit::HostWaker {
        let flag = self.runtime_progress.clone();
        let notify = wake.clone();
        let runtime: eui_winit::HostWaker = Arc::new(move || {
            if !flag.swap(true, Ordering::AcqRel) {
                notify();
            }
        });
        self.runtime_progress_waker = Some(runtime.clone());
        if self.runtime_progress.load(Ordering::Acquire) {
            wake();
        }
        runtime
    }
    pub(crate) fn request_runtime_progress(&self) {
        if let Some(wake) = &self.runtime_progress_waker {
            wake();
        } else {
            self.runtime_progress.store(true, Ordering::Release);
        }
    }
    pub(crate) fn take_runtime_progress(&self) -> bool {
        self.runtime_progress.swap(false, Ordering::AcqRel)
    }
    pub fn needs_frame(&self) -> bool {
        self.tasks.is_pending()
            || self.event_once_started.is_some()
            || self.deferred_start_input.is_some()
            || self.scene_tasks.is_pending()
            || !self.scene_read_queue.is_empty()
            || self.shared.borrow().as_ref().is_some_and(|live| {
                matches!(
                    live.run.observe().state,
                    cell_runtime::RunState::Running | cell_runtime::RunState::Paused
                ) && live.host.pending_external_library_tasks() > 0
                    || live.run.observe().state == cell_runtime::RunState::Running
                        && (live.run.observe().tasks > 0
                            || live.run.observe().queued_events > 0
                            || live.host.pending_len() > 0
                            || live.host.scene_host.animations_active()
                            || live.platform.animations_active)
                    || (live.authorized
                        && live.surface_visible
                        && live.host.scene_host.active_scene().is_some()
                        && live.scene_presentation.needs_frame())
                    || (live.authorized
                        && live.surface_visible
                        && live.effect_presentation.as_ref().is_some_and(|view| {
                            !view.failed()
                                && (view.needs_redraw()
                                    || (live.run.observe().state
                                        == cell_runtime::RunState::Running
                                        && live
                                            .host
                                            .effect_host
                                            .playback_state(live.run.root_owner())
                                            .is_some_and(|state| state.playing && !state.paused)))
                        }))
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

#[cfg(test)]
mod diagnostic_cursor_tests {
    use super::consume_diagnostic_window;

    #[test]
    fn new_identical_errors_remain_consumable_when_window_stays_full() {
        let mut cursor = 0;
        assert_eq!(consume_diagnostic_window(2, 2, &mut cursor), (0, 0));
        assert_eq!(consume_diagnostic_window(3, 2, &mut cursor), (0, 1));
        assert_eq!(consume_diagnostic_window(4, 2, &mut cursor), (0, 1));
        assert_eq!(consume_diagnostic_window(4, 2, &mut cursor), (0, 2));
    }

    #[test]
    fn delayed_reader_reports_the_actual_evicted_gap_once() {
        let mut cursor = 2;
        assert_eq!(consume_diagnostic_window(9, 2, &mut cursor), (5, 0));
        assert_eq!(cursor, 9);
        assert_eq!(consume_diagnostic_window(9, 2, &mut cursor), (0, 2));
        assert_eq!(consume_diagnostic_window(10, 2, &mut cursor), (0, 1));
    }
}
