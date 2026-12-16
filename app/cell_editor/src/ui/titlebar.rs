//! The window owns presentation; document views and existing services own behavior.
use super::*;
use crate::titlebar_toolbar::{
    ActionPresentation, PrimaryAction, TitlebarToolbar, ToolbarCommand, ToolbarGroup, ToolbarModel,
    ToolbarOwner, ToolbarUpdate, ZoomPresentation,
};
use blueprint_editor_frontend::debugger::DebuggerIntent;
use eui::Widget;
use ui_editor_frontend::author_view::{UiAuthorMode, UiAuthorSurface, UiAuthorToolbarAction};

impl CellEditor {
    fn editor_titlebar_model(&self) -> Option<ToolbarModel> {
        let overlay_blocked = self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .any(|owner| owner != self.ids.ui_test_layer);
        // Visibility can change earlier in this same action batch, before overlays are rebuilt.
        let modal_blocked = [
            self.declarative.output().id("shared-event-modal").unwrap(),
            self.ids.project_modal,
            self.ids.effect_binding_modal,
            self.ids.project_settings_modal,
        ]
        .into_iter()
        .any(|id| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Modal>()
                        .is_some_and(eui::Modal::is_visible)
                })
                .unwrap_or(false)
        });
        let blocked = overlay_blocked || modal_blocked;
        let action = |action, label: &str, icon, enabled, selected| ActionPresentation {
            action,
            label: label.into(),
            icon,
            enabled: enabled
                && !blocked
                && (!self.ui_behavior_test_active()
                    || matches!(
                        action,
                        PrimaryAction::UiTestStop
                            | PrimaryAction::ApplicationStop
                            | PrimaryAction::ApplicationPause
                            | PrimaryAction::ApplicationResume
                            | PrimaryAction::UiDesign
                            | PrimaryAction::UiLogic
                    )),
            selected,
            icon_only: false,
            overlays: None,
            visible: true,
            group: ToolbarGroup::Runtime,
        };
        let runtime_button = |kind, label: &str, icon, enabled| {
            let mut item = action(kind, label, icon, enabled, false);
            item.icon_only = true;
            item
        };
        let ui_test_author = self.ui_behavior_test_asset().is_some()
            && self
                .editor_documents
                .titlebar_document_with_auxiliary(&self.declarative, None)
                .is_some();
        if let Some(preparing) = self
            .application_run_ui
            .preparing
            .as_ref()
            .filter(|_| !ui_test_author)
        {
            return Some(ToolbarModel {
                owner: ToolbarOwner::ApplicationPreparing {
                    project: preparing.project,
                    sequence: preparing.sequence,
                },
                zoom: None,
                name: if self.application_run_ui.scene_preview.is_some() {
                    "场景预览 · 准备中"
                } else if preparing.graph.is_some() {
                    "图试跑 · 准备中"
                } else {
                    "项目运行 · 准备中"
                }
                .into(),
                description: "正在读取并冻结正式运行目标".into(),
                icon: "cell/actions/play",
                status: self.application_run_ui.status.clone(),
                actions: vec![runtime_button(
                    PrimaryAction::ApplicationStop,
                    "终止准备",
                    "cell/actions/stop",
                    true,
                )],
            });
        }
        let run_view_active = self.application_run_ui.view.is_some_and(|id| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.visibility().is_visible())
                .unwrap_or(false)
        });
        if run_view_active && !ui_test_author {
            let shared = self.application_run_ui.shared.borrow();
            let live = shared.as_ref()?;
            let input = live.host.frozen_input();
            let source = input.frozen.assets.get(&input.frozen.root)?;
            let name = source
                .path
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or(source.path.as_str());
            let state = live.run.observe().state;
            let graph_trial = self.application_run_ui.graph_trial_canvas.is_some();
            let paused = state == cell_runtime::RunState::Paused;
            let debug_lease = live.run.session().debug_selection();
            let can_step = self.titlebar_debugger_control_enabled(DebuggerIntent::Over);
            let mut pause = runtime_button(
                PrimaryAction::ApplicationPause,
                "暂停运行",
                "cell/actions/pause",
                state == cell_runtime::RunState::Running,
            );
            let mut resume = runtime_button(
                PrimaryAction::ApplicationResume,
                "继续运行",
                "cell/actions/play",
                paused
                    && (debug_lease.is_none()
                        || self.titlebar_debugger_control_enabled(DebuggerIntent::Continue)),
            );
            // The two commands keep separate widget identities so a delayed Pause
            // activation cannot be interpreted as Continue after the state changes.
            pause.visible = !paused;
            resume.visible = paused;
            let mut actions = vec![
                runtime_button(
                    PrimaryAction::ApplicationStop,
                    "终止运行",
                    "cell/actions/stop",
                    true,
                ),
                pause,
                resume,
                runtime_button(
                    PrimaryAction::GraphTrialStepInto,
                    "步入",
                    "cell/navigation/chevron-down",
                    can_step,
                ),
                runtime_button(
                    PrimaryAction::GraphTrialStepOver,
                    "步过",
                    "cell/actions/step-over",
                    can_step,
                ),
                runtime_button(
                    PrimaryAction::GraphTrialStepOut,
                    "步出",
                    "cell/navigation/up",
                    can_step,
                ),
            ];
            let has_effect_run = self
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .is_some_and(|live| live.effect_presentation.is_some());
            if has_effect_run {
                actions.push(action(
                    PrimaryAction::EffectStepFrame,
                    "推进 1 帧",
                    "cell/navigation/forward",
                    paused,
                    false,
                ));
            }
            if graph_trial {
                actions.push(runtime_button(
                    PrimaryAction::GraphTrialReset,
                    "重置",
                    "cell/actions/reset",
                    self.restartable_graph_trial().is_some(),
                ));
                if self
                    .application_run_ui
                    .graph_trial_canvas
                    .as_ref()
                    .is_some_and(|canvas| canvas.alternate_view.is_some())
                {
                    // The same run owns both views. Like pause/resume, keep
                    // distinct command identities even in a single visual slot.
                    let canvas_visible = self.application_run_ui.graph_trial_canvas_visible();
                    let mut show_runtime = runtime_button(
                        PrimaryAction::GraphTrialShowRuntime,
                        "显示运行画面",
                        "cell/editor/preview",
                        canvas_visible,
                    );
                    let mut show_canvas = runtime_button(
                        PrimaryAction::GraphTrialShowCanvas,
                        "显示调试画布",
                        "cell/resources/blueprint-scene",
                        !canvas_visible,
                    );
                    show_runtime.icon_only = !has_effect_run;
                    show_canvas.icon_only = !has_effect_run;
                    show_runtime.visible = canvas_visible;
                    show_canvas.visible = !canvas_visible;
                    actions.extend([show_runtime, show_canvas]);
                }
            }
            return Some(ToolbarModel {
                owner: ToolbarOwner::ApplicationRun {
                    project: input.frozen.project,
                    asset: input.frozen.root.asset,
                    sequence: self.application_run_ui.next_sequence,
                },
                zoom: None,
                name: format!(
                    "{} · {name}",
                    if self.application_run_ui.scene_preview.is_some() {
                        "场景预览"
                    } else if self.ui_behavior_test_asset().is_some() {
                        "界面测试"
                    } else if input.trial_graph.is_some() {
                        "图试跑"
                    } else {
                        "项目运行"
                    }
                ),
                description: format!(
                    "冻结运行目标 · {} · {}",
                    source.path.as_str(),
                    input.frozen.root.asset
                ),
                icon: "cell/actions/play",
                status: self.application_run_ui.status.clone(),
                actions,
            });
        }
        let (project, asset, kind, root, group, name) = self
            .editor_documents
            .titlebar_document_with_auxiliary(&self.declarative, None)?;
        if self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return None;
        }
        let visible = self.editor_area_visible();
        let (icon, mut status, mut actions) = match kind {
            EditorKind::Blueprint => {
                let ready = visible
                    && self.project_controller.blueprint_snapshot().is_some()
                    && !self.project_controller.has_pending_operation();
                let writable = ready && self.project_controller.can_modify_project();
                let item = |kind, label: &str, icon, enabled, group| {
                    let mut a = action(kind, label, icon, enabled, false);
                    a.icon_only = true;
                    a.group = group;
                    a
                };
                (
                    "cell/resources/blueprint-scene",
                    if self.current_graph_trial().is_some() {
                        self.application_run_ui.status.clone()
                    } else {
                        "当前图".into()
                    },
                    vec![
                        item(
                            PrimaryAction::BlueprintSave,
                            "保存蓝图",
                            "cell/actions/save",
                            writable
                                && self
                                    .project_controller
                                    .blueprint_snapshot()
                                    .is_some_and(|s| s.dirty),
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::BlueprintUndo,
                            "撤销",
                            "cell/actions/undo",
                            writable && self.project_controller.can_undo(),
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::BlueprintRedo,
                            "重做",
                            "cell/actions/redo",
                            writable && self.project_controller.can_redo(),
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::BlueprintZoomOut,
                            "缩小",
                            "cell/navigation/zoom-out",
                            visible,
                            ToolbarGroup::View,
                        ),
                        item(
                            PrimaryAction::BlueprintZoomIn,
                            "放大",
                            "cell/navigation/zoom-in",
                            visible,
                            ToolbarGroup::View,
                        ),
                        item(
                            PrimaryAction::BlueprintFit,
                            "适应视图",
                            "cell/navigation/fit-view",
                            visible,
                            ToolbarGroup::View,
                        ),
                        item(
                            PrimaryAction::BlueprintMaximize,
                            "蓝图全屏 / 恢复",
                            "cell/navigation/fullscreen",
                            visible,
                            ToolbarGroup::View,
                        ),
                    ],
                )
            }
            EditorKind::Ui => {
                let views = self.editor_documents.active_ui_views()?;
                let mode = views.mode();
                let logic = views.surface() == UiAuthorSurface::Logic;
                let toolbar = views.toolbar_state();
                let item = |kind, label: &str, icon, enabled, group| {
                    let mut a = action(kind, label, icon, enabled, false);
                    a.icon_only = kind != PrimaryAction::UiCanvasSize;
                    a.group = group;
                    a
                };
                let mut actions = vec![
                    action(
                        PrimaryAction::UiDesign,
                        if logic { "布局" } else { "设计" },
                        "cell/editor/design",
                        visible,
                        !logic && mode == UiAuthorMode::Design,
                    ),
                    action(
                        PrimaryAction::UiPreview,
                        "布局预览",
                        "cell/editor/preview",
                        visible && !self.ui_behavior_test_active(),
                        mode == UiAuthorMode::Preview,
                    ),
                    action(
                        PrimaryAction::UiLogic,
                        "逻辑",
                        "cell/resources/blueprint-scene",
                        visible,
                        logic,
                    ),
                    action(
                        PrimaryAction::UiTest,
                        "测试当前界面",
                        "cell/actions/play",
                        self.explicit_run_command_enabled(CellEditorCommand::TestCurrentUi)
                            == Some(true),
                        false,
                    ),
                    action(
                        PrimaryAction::UiTestStop,
                        "停止测试",
                        "cell/actions/stop",
                        self.ui_behavior_test_active(),
                        false,
                    ),
                    item(
                        PrimaryAction::UiSave,
                        "保存界面",
                        "cell/actions/save",
                        visible && toolbar.save_enabled,
                        ToolbarGroup::History,
                    ),
                    item(
                        PrimaryAction::UiUndo,
                        "撤销",
                        "cell/actions/undo",
                        visible
                            && self.project_controller.can_modify_project()
                            && self.project_controller.can_undo(),
                        ToolbarGroup::History,
                    ),
                    item(
                        PrimaryAction::UiRedo,
                        "重做",
                        "cell/actions/redo",
                        visible
                            && self.project_controller.can_modify_project()
                            && self.project_controller.can_redo(),
                        ToolbarGroup::History,
                    ),
                    item(
                        PrimaryAction::UiZoomOut,
                        "缩小",
                        "cell/navigation/zoom-out",
                        visible,
                        ToolbarGroup::View,
                    ),
                    item(
                        PrimaryAction::UiZoomIn,
                        "放大",
                        "cell/navigation/zoom-in",
                        visible,
                        ToolbarGroup::View,
                    ),
                    item(
                        PrimaryAction::UiFit,
                        "适应画幅",
                        "cell/navigation/fit-view",
                        visible,
                        ToolbarGroup::View,
                    ),
                    item(
                        PrimaryAction::UiCanvasSize,
                        &toolbar.canvas_size_label,
                        "cell/editor/desktop",
                        visible,
                        ToolbarGroup::Canvas,
                    ),
                ];
                if !logic {
                    let mut bounds = action(
                        PrimaryAction::UiLayoutBounds,
                        "显示布局边界",
                        "cell/widgets/frame",
                        visible && mode == UiAuthorMode::Design,
                        mode == UiAuthorMode::Design && toolbar.show_layout_bounds,
                    );
                    bounds.icon_only = true;
                    bounds.group = ToolbarGroup::Canvas;
                    actions.push(bounds);
                }
                if logic {
                    actions.retain(|action| {
                        !matches!(
                            action.action,
                            PrimaryAction::UiPreview | PrimaryAction::UiCanvasSize
                        )
                    });
                    // UI 逻辑视图补齐蓝图全屏 / 恢复按钮，与纯蓝图及场景/预制体逻辑视图对齐
                    actions.push(item(
                        PrimaryAction::BlueprintMaximize,
                        "蓝图全屏 / 恢复",
                        "cell/navigation/fullscreen",
                        visible,
                        ToolbarGroup::View,
                    ));
                }
                (
                    "cell/resources/ui-scene",
                    if logic {
                        "逻辑".into()
                    } else {
                        String::new()
                    },
                    actions,
                )
            }
            EditorKind::Scene | EditorKind::Prefab => {
                use crate::spatial_author_document::SceneAuthorSurface;
                let icon = if kind == EditorKind::Prefab {
                    "cell/resources/prefab"
                } else {
                    "cell/resources/scene-3d"
                };
                let logic = self.editor_documents.spatial_author_surface()
                    == Some(SceneAuthorSurface::Logic);
                let writable = visible
                    && self.project_controller.can_modify_project()
                    && !self.project_controller.has_pending_operation();
                let mut actions = vec![
                    action(
                        PrimaryAction::SpatialLayout,
                        if kind == EditorKind::Scene {
                            "场景"
                        } else {
                            "预览"
                        },
                        icon,
                        visible,
                        !logic,
                    ),
                    action(
                        PrimaryAction::SpatialLogic,
                        "逻辑",
                        "cell/resources/blueprint-scene",
                        visible,
                        logic,
                    ),
                ];
                if logic {
                    actions.push(action(
                        PrimaryAction::SpatialEnsure,
                        "就绪逻辑",
                        "cell/actions/play",
                        writable,
                        false,
                    ));
                    for (id, label, icon, enabled, group) in [
                        (
                            PrimaryAction::BlueprintSave,
                            "保存所属资源",
                            "cell/actions/save",
                            writable
                                && self
                                    .project_controller
                                    .blueprint_snapshot()
                                    .is_some_and(|s| s.dirty),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintUndo,
                            "撤销",
                            "cell/actions/undo",
                            writable && self.project_controller.can_undo(),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintRedo,
                            "重做",
                            "cell/actions/redo",
                            writable && self.project_controller.can_redo(),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintZoomOut,
                            "缩小",
                            "cell/navigation/zoom-out",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintZoomIn,
                            "放大",
                            "cell/navigation/zoom-in",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintFit,
                            "适应视图",
                            "cell/navigation/fit-view",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintMaximize,
                            "蓝图全屏 / 恢复",
                            "cell/navigation/fullscreen",
                            visible,
                            ToolbarGroup::View,
                        ),
                    ] {
                        let mut item = action(id, label, icon, enabled, false);
                        item.icon_only = true;
                        item.group = group;
                        actions.push(item);
                    }
                } else if kind == EditorKind::Scene {
                    actions.extend([
                        action(
                            PrimaryAction::SceneRun,
                            "场景预演",
                            "cell/actions/play",
                            visible
                                && self.preview_error.is_none()
                                && !self.project_controller.has_pending_author_operation()
                                && self.project_controller.scene_snapshot().is_some_and(|s| {
                                    s.project == project && s.scene_asset == asset
                                }),
                            false,
                        ),
                        action(
                            PrimaryAction::ScenePause,
                            "暂停",
                            "cell/actions/pause",
                            false,
                            false,
                        ),
                        action(
                            PrimaryAction::SceneStop,
                            "终止",
                            "cell/actions/stop",
                            false,
                            false,
                        ),
                    ]);
                }
                (
                    icon,
                    if logic {
                        self.project_controller.blueprint_status()
                    } else {
                        String::new()
                    },
                    actions,
                )
            }
            EditorKind::Effect => {
                use crate::spatial_author_document::SceneAuthorSurface;
                let icon = "cell/resources/mesh-box";
                let logic = self.editor_documents.spatial_author_surface()
                    == Some(SceneAuthorSurface::Logic);
                let writable = visible
                    && self.project_controller.can_modify_project()
                    && !self.project_controller.has_pending_operation();
                let mut actions = vec![
                    action(PrimaryAction::SpatialLayout, "效果", icon, visible, !logic),
                    action(
                        PrimaryAction::SpatialLogic,
                        if logic && self.project_controller.blueprint_edit_context().is_none() {
                            if self.project_controller.blueprint_author_admission_pending() {
                                "打开中…"
                            } else if writable {
                                "重试蓝图"
                            } else {
                                "蓝图"
                            }
                        } else {
                            "蓝图"
                        },
                        "cell/resources/blueprint-scene",
                        visible,
                        logic,
                    ),
                ];
                if logic {
                    actions.push(action(
                        PrimaryAction::SpatialEnsure,
                        "就绪逻辑",
                        "cell/actions/play",
                        writable && self.project_controller.blueprint_edit_context().is_some(),
                        false,
                    ));
                    for (id, label, icon, enabled, group) in [
                        (
                            PrimaryAction::BlueprintSave,
                            "保存所属资源",
                            "cell/actions/save",
                            writable
                                && self
                                    .project_controller
                                    .blueprint_snapshot()
                                    .is_some_and(|s| s.dirty),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintUndo,
                            "撤销",
                            "cell/actions/undo",
                            writable && self.project_controller.can_undo(),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintRedo,
                            "重做",
                            "cell/actions/redo",
                            writable && self.project_controller.can_redo(),
                            ToolbarGroup::History,
                        ),
                        (
                            PrimaryAction::BlueprintZoomOut,
                            "缩小",
                            "cell/navigation/zoom-out",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintZoomIn,
                            "放大",
                            "cell/navigation/zoom-in",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintFit,
                            "适应视图",
                            "cell/navigation/fit-view",
                            visible,
                            ToolbarGroup::View,
                        ),
                        (
                            PrimaryAction::BlueprintMaximize,
                            "蓝图全屏 / 恢复",
                            "cell/navigation/fullscreen",
                            visible,
                            ToolbarGroup::View,
                        ),
                    ] {
                        let mut item = action(id, label, icon, enabled, false);
                        item.icon_only = true;
                        item.group = group;
                        actions.push(item);
                    }
                    (icon, self.project_controller.blueprint_status(), actions)
                } else if let Some(effect) = self
                    .editor_documents
                    .active_effect()
                    .filter(|e| e.is_particle_mode())
                {
                    let tb = effect.particle_toolbar_state();
                    let (can_apply, can_undo, can_redo, can_cancel, diff_summary) =
                        self.particle_workbench.titlebar_inspector_state();
                    let item = |kind, label: &str, icon, enabled, selected, icon_only, group| {
                        let mut a = action(kind, label, icon, enabled, selected);
                        a.icon_only = icon_only;
                        a.group = group;
                        a
                    };
                    let mut status = effect.particle_status_summary();
                    if let Some(diff) = diff_summary
                        && diff != "无变更"
                    {
                        status = format!("{status} · {diff}");
                    }
                    actions.extend([
                        item(
                            PrimaryAction::ParticlePlayPause,
                            if tb.playing { "暂停" } else { "播放" },
                            if tb.playing {
                                "cell/actions/pause"
                            } else {
                                "cell/actions/play"
                            },
                            visible && tb.ready,
                            tb.playing,
                            false,
                            ToolbarGroup::Runtime,
                        ),
                        item(
                            PrimaryAction::ParticleStop,
                            "停止重置",
                            "cell/actions/stop",
                            visible && tb.ready,
                            false,
                            true,
                            ToolbarGroup::Runtime,
                        ),
                        item(
                            PrimaryAction::ParticlePrevFrame,
                            "前一帧",
                            "cell/navigation/back",
                            visible && tb.ready,
                            false,
                            true,
                            ToolbarGroup::Runtime,
                        ),
                        item(
                            PrimaryAction::ParticleNextFrame,
                            "后一帧",
                            "cell/actions/step-over",
                            visible && tb.ready,
                            false,
                            true,
                            ToolbarGroup::Runtime,
                        ),
                        item(
                            PrimaryAction::ParticleLoop,
                            "循环播放",
                            "cell/navigation/refresh",
                            visible && tb.ready,
                            tb.looping,
                            true,
                            ToolbarGroup::Runtime,
                        ),
                        item(
                            PrimaryAction::ParticleApply,
                            "应用参数",
                            "cell/actions/save",
                            visible && can_apply,
                            false,
                            false,
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::ParticleUndo,
                            "撤销草稿",
                            "cell/actions/undo",
                            visible && can_undo,
                            false,
                            true,
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::ParticleRedo,
                            "重做草稿",
                            "cell/actions/redo",
                            visible && can_redo,
                            false,
                            true,
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::ParticleCancelDraft,
                            "取消草稿",
                            "cell/actions/close",
                            visible && can_cancel,
                            false,
                            true,
                            ToolbarGroup::History,
                        ),
                        item(
                            PrimaryAction::ParticleGuides,
                            "显示视图叠加层",
                            "",
                            visible,
                            tb.guides,
                            true,
                            ToolbarGroup::View,
                        ),
                        {
                            let mut options = item(
                                PrimaryAction::ParticleOptions,
                                "视图叠加层选项",
                                "cell/navigation/chevron-down",
                                visible,
                                false,
                                true,
                                ToolbarGroup::View,
                            );
                            let v = &self.particle_workbench.visibility;
                            options.overlays = Some([
                                tb.ground,
                                tb.floor,
                                tb.shadows,
                                tb.axes,
                                !v.hide_emitters,
                                !v.hide_colliders,
                                !v.hide_curves,
                                !v.hide_forces,
                                !v.hide_anchors,
                                tb.white_background,
                            ]);
                            options
                        },
                        item(
                            PrimaryAction::ParticleFitView,
                            "重置视角",
                            "cell/navigation/fit-view",
                            visible,
                            false,
                            true,
                            ToolbarGroup::View,
                        ),
                    ]);
                    (icon, status, actions)
                } else {
                    (icon, String::new(), actions)
                }
            }
            _ => return None,
        };
        let graph_name =
            self.project_controller
                .blueprint_snapshot()
                .map(|snapshot| match snapshot.graph {
                    blueprint_editor::GraphTarget::Definition { graph, .. } => snapshot
                        .author_definition
                        .as_ref()
                        .and_then(|definition| {
                            definition.graphs.iter().find(|record| record.id == graph)
                        })
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| "未加载".into()),
                });
        if self.author_surface_is_blueprint() {
            status = if self.current_graph_trial().is_some() {
                self.application_run_ui.status.clone()
            } else {
                graph_name
                    .as_ref()
                    .map_or("尚未创建逻辑".into(), |name| format!("图：{name}"))
            };
        }
        if self.author_surface_is_blueprint() {
            let runtime = [
                runtime_button(
                    PrimaryAction::BlueprintRun,
                    "试跑当前图",
                    "cell/actions/play",
                    self.explicit_run_command_enabled(CellEditorCommand::TryCurrentGraph)
                        == Some(true),
                ),
                runtime_button(
                    PrimaryAction::BlueprintDebug,
                    "调试当前图",
                    "cell/status/bug",
                    visible && self.titlebar_debugger_control_enabled(DebuggerIntent::StartGraph),
                ),
                runtime_button(
                    PrimaryAction::BlueprintStop,
                    "停止试跑",
                    "cell/actions/stop",
                    visible && self.current_graph_trial().is_some(),
                ),
            ];
            let index = if kind == EditorKind::Blueprint {
                0
            } else {
                actions.len()
            };
            actions.splice(index..index, runtime);
        }
        if kind == EditorKind::Ui && self.ui_behavior_test_asset().is_some() {
            status = self.application_run_ui.status.clone();
        }
        Some(ToolbarModel {
            zoom: match kind {
                EditorKind::Ui => Some(ZoomPresentation {
                    factor: if self.ui_author_surface() == Some(UiAuthorSurface::Logic) {
                        self.blueprint_views.zoom_factor()
                    } else {
                        self.editor_documents.active_ui_views()?.zoom_factor()
                    },
                    enabled: visible && !blocked,
                }),
                EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                    if self.author_surface_is_blueprint() =>
                {
                    Some(ZoomPresentation {
                        factor: self.blueprint_views.zoom_factor(),
                        enabled: visible && !blocked,
                    })
                }
                EditorKind::Blueprint => Some(ZoomPresentation {
                    factor: self.blueprint_views.zoom_factor(),
                    enabled: visible && !blocked,
                }),
                _ => None,
            },
            owner: ToolbarOwner::Document {
                graph_trial: self.current_graph_trial().map(|(_, sequence)| sequence),
                ui_test: self
                    .ui_behavior_test_active()
                    .then_some(self.application_run_ui.next_sequence),
                graph: self
                    .author_surface_is_blueprint()
                    .then(|| self.project_controller.blueprint_graph_target())
                    .flatten(),
                ui_surface: self.ui_author_surface(),
                spatial_surface: self.editor_documents.spatial_author_surface(),
                project,
                asset,
                kind,
                root,
                group,
            },
            description: if self.author_surface_is_blueprint() {
                format!(
                    "{name} · {}",
                    graph_name.as_deref().unwrap_or("尚未创建逻辑")
                )
            } else {
                format!("{kind:?} · {name} · {asset}")
            },
            name,
            icon,
            status,
            actions,
        })
    }

    // Keep the popup on the effect clock even when paused, scrubbing or replaying slowly.
    fn sync_effect_cue(&mut self) -> bool {
        const KEY: &str = "effect-preview-cue";
        let label = self
            .editor_documents
            .active_effect()
            .filter(|_| !self.application_run_ui.running() && self.editor_area_visible())
            .and_then(|effect| effect.active_cue_label());
        if self.effect_cue_label.as_deref() == label {
            return false;
        }
        self.effect_cue_label = label.map(str::to_owned);
        if let Some(text) = self.effect_cue_label.clone() {
            self.show_project_message(KEY, text, eui::MessageKind::Info, true);
        } else {
            self.with_project_messages(|messages| {
                messages.destroy(Some(KEY));
            });
        }
        true
    }

    pub(super) fn sync_editor_titlebar(&mut self) -> bool {
        let cue_changed = self.sync_effect_cue();
        let controls = self
            .application_run_ui
            .graph_trial_canvas
            .is_some()
            .then(|| [self.run_output_visible(), self.runtime_debugger_visible()]);
        let controls_changed = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                workbench.exclusive_layout_controls() != controls
            })
            .unwrap_or(false);
        if controls_changed {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.workbench, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<Workbench>()
                        .unwrap()
                        .set_exclusive_layout_controls(controls);
                });
        }
        let controls_changed = controls_changed || cue_changed;
        if let Some(document) = self.editor_documents.active_model_mut() {
            let owner = document.image();
            if self.model_titlebar_owner == Some(owner) {
                return controls_changed;
            }
            let mut modes = document.mount_workbench_mode_switch();
            self.declarative.theme().apply_to_subtree(&mut modes);
            self.model_titlebar_owner = Some(owner);
            self.editor_titlebar = None;
            self.with_workbench_mut(|w| {
                w.set_title_action(None);
                w.set_command_center(Some(Box::new(modes)));
            });
            return true;
        }
        let leaving_model = self.model_titlebar_owner.take().is_some();
        let model = self.editor_titlebar_model();
        if let (Some(model), Some((id, owner))) = (&model, &self.editor_titlebar)
            && &model.owner == owner
        {
            let update = self
                .declarative
                .runtime()
                .scene()
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<TitlebarToolbar>()
                        .unwrap()
                        .update_for(model)
                });
            match update {
                Some(ToolbarUpdate::Unchanged) => return controls_changed,
                Some(ToolbarUpdate::Refresh) => {
                    let changed = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(*id, |w| {
                            let toolbar = w.as_any_mut().downcast_mut::<TitlebarToolbar>().unwrap();
                            toolbar.sync(model.clone())
                        })
                        .unwrap_or(false);
                    return controls_changed || changed;
                }
                Some(ToolbarUpdate::Remount) | None => {}
            }
        }
        if model.is_none() && self.editor_titlebar.is_none() && !leaving_model {
            return controls_changed;
        }
        if let Some(model) = model {
            let owner = model.owner.clone();
            let mut toolbar = TitlebarToolbar::new(model);
            toolbar.apply_theme(&self.declarative.theme());
            let id = toolbar.id();
            self.with_workbench_mut(|w| {
                w.set_title_action(None);
                w.set_command_center(Some(Box::new(toolbar)));
            });
            self.editor_titlebar = Some((id, owner));
        } else {
            self.editor_titlebar = None;
            self.with_workbench_mut(|w| {
                w.set_title_action(None);
                w.set_command_center(None);
            });
        }
        true
    }

    pub(super) fn handle_graph_trial_layout_control(&mut self, action: &eui::UiAction) -> bool {
        if action.source != self.ids.workbench || action.kind != UiActionKind::ViewChanged {
            return false;
        }
        let UiActionValue::Text(key) = &action.value else {
            return false;
        };
        let result = match key.as_str() {
            "exclusive-panel" if self.application_run_ui.graph_trial_canvas.is_some() => {
                self.toggle_output_console();
                Ok(())
            }
            "exclusive-secondary-side-bar"
                if self.application_run_ui.graph_trial_canvas.is_some() =>
            {
                self.toggle_graph_trial_debugger()
            }
            _ => return false,
        };
        if let Err(error) = result {
            self.show_application_prompt(error);
        }
        self.sync_editor_titlebar();
        true
    }

    pub(super) fn handle_editor_titlebar_action(&mut self, action: &eui::UiAction) -> bool {
        let Some((id, _)) = &self.editor_titlebar else {
            return false;
        };
        let mapped = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(*id, |w| {
                let toolbar = w.as_any_mut().downcast_mut::<TitlebarToolbar>().unwrap();
                (
                    toolbar.contains_action(action.source),
                    toolbar.action(action),
                )
            });
        let Some((true, command)) = mapped else {
            return false;
        };
        let Some((command, owner)) = command else {
            return true;
        };
        // Revalidate against live ownership and gates, including same-frame document switches.
        let Some(current) = self.editor_titlebar_model() else {
            return false;
        };
        if current.owner != owner {
            return false;
        }
        if let ToolbarCommand::SetZoom(factor) = command {
            if !current.zoom.is_some_and(|zoom| zoom.enabled) {
                return true;
            }
            match self
                .project_controller
                .active_document()
                .map(|(_, kind)| kind)
            {
                Some(EditorKind::Ui)
                    if self.ui_author_surface() != Some(UiAuthorSurface::Logic) =>
                {
                    if let Some(views) = self.editor_documents.active_ui_views() {
                        views.set_zoom_factor(factor);
                        views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    }
                }
                Some(
                    EditorKind::Blueprint
                    | EditorKind::Ui
                    | EditorKind::Scene
                    | EditorKind::Prefab
                    | EditorKind::Effect,
                ) => {
                    self.blueprint_views.set_zoom_factor(factor);
                    self.blueprint_views
                        .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                _ => {}
            }
            self.sync_editor_titlebar();
            return true;
        }
        if let ToolbarCommand::ToggleOverlay(option) = command {
            if current
                .actions
                .iter()
                .any(|a| a.action == PrimaryAction::ParticleOptions && a.visible && a.enabled)
            {
                self.toggle_particle_overlay(option);
                self.sync_editor_titlebar();
            }
            return true;
        }
        if let ToolbarCommand::SetCanvasSize(mode) = command {
            if !current
                .actions
                .iter()
                .any(|a| a.action == PrimaryAction::UiCanvasSize && a.enabled)
            {
                return true;
            }
            if let Some(views) = self.editor_documents.active_ui_views() {
                views.set_canvas_size_mode(mode);
                views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
            }
            self.sync_editor_titlebar();
            return true;
        }
        let ToolbarCommand::Primary(command) = command else {
            return true;
        };
        if !current
            .actions
            .iter()
            .any(|a| a.action == command && a.visible && a.enabled)
        {
            return true;
        }
        let result = match command {
            PrimaryAction::UiTest => self.test_current_ui(),
            PrimaryAction::UiTestStop => {
                self.stop_application_run();
                Ok(())
            }
            PrimaryAction::ApplicationPause => {
                if self.titlebar_debugger_control_enabled(DebuggerIntent::Pause) {
                    self.execute_titlebar_debugger_intent(DebuggerIntent::Pause)
                } else {
                    self.pause_application_run()
                }
            }
            PrimaryAction::ApplicationResume => self.continue_from_titlebar(),
            PrimaryAction::ApplicationStop => {
                self.stop_application_run();
                Ok(())
            }
            PrimaryAction::GraphTrialStepOver => {
                self.execute_titlebar_debugger_intent(DebuggerIntent::Over)
            }
            PrimaryAction::GraphTrialStepInto => {
                self.execute_titlebar_debugger_intent(DebuggerIntent::Into)
            }
            PrimaryAction::GraphTrialStepOut => {
                self.execute_titlebar_debugger_intent(DebuggerIntent::Out)
            }
            PrimaryAction::EffectStepFrame => self.step_effect_frame().map(|_| ()),
            PrimaryAction::GraphTrialReset => self.reset_graph_trial(),
            PrimaryAction::GraphTrialShowCanvas => self.set_graph_trial_canvas_visible(true),
            PrimaryAction::GraphTrialShowRuntime => self.set_graph_trial_canvas_visible(false),

            PrimaryAction::SpatialLayout => self.set_spatial_author_surface(
                crate::spatial_author_document::SceneAuthorSurface::Layout,
            ),
            PrimaryAction::SpatialLogic => self.set_spatial_author_surface(
                crate::spatial_author_document::SceneAuthorSurface::Logic,
            ),
            PrimaryAction::SpatialEnsure => {
                if let Some(views) = self.editor_documents.active_blueprint_views() {
                    self.inspector_host
                        .blueprint
                        .cancel_focused_draft(&mut self.declarative, &views);
                    views.cancel_input_drafts(self.declarative.runtime_mut().scene_mut());
                }
                self.scene_ui.cancel_author_drafts(&mut self.declarative);
                let outcome = self.project_controller.ensure_spatial_ready_handler();
                self.apply_project_outcome(outcome);
                Ok(())
            }
            PrimaryAction::BlueprintRun => {
                self.handle_blueprint_command("blueprint-run");
                Ok(())
            }
            PrimaryAction::BlueprintDebug => {
                self.execute_titlebar_debugger_intent(DebuggerIntent::StartGraph)
            }
            PrimaryAction::BlueprintStop => {
                self.handle_blueprint_command("blueprint-stop");
                Ok(())
            }
            PrimaryAction::BlueprintSave => {
                self.handle_blueprint_command("blueprint-save");
                Ok(())
            }
            PrimaryAction::BlueprintUndo => {
                self.handle_blueprint_command("blueprint-undo");
                Ok(())
            }
            PrimaryAction::BlueprintRedo => {
                self.handle_blueprint_command("blueprint-redo");
                Ok(())
            }
            PrimaryAction::BlueprintMaximize => {
                self.toggle_blueprint_maximize();
                Ok(())
            }
            PrimaryAction::BlueprintFit => {
                self.handle_blueprint_command("blueprint-fit");
                Ok(())
            }
            PrimaryAction::BlueprintZoomOut | PrimaryAction::BlueprintZoomIn => {
                self.blueprint_views
                    .zoom_by(if command == PrimaryAction::BlueprintZoomIn {
                        1.2
                    } else {
                        1. / 1.2
                    });
                self.blueprint_views
                    .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                Ok(())
            }
            PrimaryAction::UiUndo | PrimaryAction::UiRedo => {
                self.execute_command_id(if command == PrimaryAction::UiUndo {
                    "edit.undo"
                } else {
                    "edit.redo"
                });
                Ok(())
            }
            PrimaryAction::UiFit => {
                if self.ui_author_surface() == Some(UiAuthorSurface::Logic) {
                    self.blueprint_views
                        .fit_canvas(self.declarative.runtime_mut().scene_mut());
                    self.blueprint_views
                        .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                } else if let Some(views) = self.editor_documents.active_ui_views() {
                    views.fit_canvas();
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                Ok(())
            }
            PrimaryAction::UiLogic => self.set_ui_author_surface(UiAuthorSurface::Logic),
            PrimaryAction::UiDesign if self.ui_author_surface() == Some(UiAuthorSurface::Logic) => {
                self.set_ui_author_surface(UiAuthorSurface::Layout)
            }
            PrimaryAction::UiPreview
                if self
                    .editor_documents
                    .active_ui_views()
                    .is_some_and(|views| views.mode() != UiAuthorMode::Preview)
                    && self.author_start_gate()
                        != super::application_run::AuthorStartGate::Ready =>
            {
                Err(match self.author_start_gate() {
                    super::application_run::AuthorStartGate::DraftActive => {
                        "请先按 Enter 确认或按 Esc 取消当前编辑，再启动预览".into()
                    }
                    super::application_run::AuthorStartGate::Pending => {
                        "请等待作者操作的确切回执，再启动预览".into()
                    }
                    super::application_run::AuthorStartGate::Ready => unreachable!(),
                })
            }
            PrimaryAction::UiDesign | PrimaryAction::UiPreview => {
                if command == PrimaryAction::UiPreview {
                    return match self.preview_current_resource() {
                        Ok(()) => true,
                        Err(error) => {
                            self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
                            true
                        }
                    };
                }
                if let Some(views) = self.editor_documents.active_ui_views() {
                    views.activate_titlebar_mode(if command == PrimaryAction::UiDesign {
                        UiAuthorMode::Design
                    } else {
                        UiAuthorMode::Preview
                    });
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                Ok(())
            }
            PrimaryAction::UiZoomOut | PrimaryAction::UiZoomIn
                if self.ui_author_surface() == Some(UiAuthorSurface::Logic) =>
            {
                self.blueprint_views
                    .zoom_by(if command == PrimaryAction::UiZoomIn {
                        1.2
                    } else {
                        1. / 1.2
                    });
                self.blueprint_views
                    .invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                Ok(())
            }
            PrimaryAction::UiLayoutBounds => {
                if let Some(views) = self.editor_documents.active_ui_views() {
                    views.toggle_layout_bounds();
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                }
                Ok(())
            }
            PrimaryAction::UiSave
            | PrimaryAction::UiZoomOut
            | PrimaryAction::UiZoomIn
            | PrimaryAction::UiCanvasSize => {
                if let Some(views) = self.editor_documents.active_ui_views() {
                    views.activate_titlebar_action(match command {
                        PrimaryAction::UiSave => UiAuthorToolbarAction::Save,
                        PrimaryAction::UiZoomOut => UiAuthorToolbarAction::ZoomOut,
                        PrimaryAction::UiZoomIn => UiAuthorToolbarAction::ZoomIn,
                        PrimaryAction::UiCanvasSize => UiAuthorToolbarAction::CycleCanvasSize,
                        _ => unreachable!(),
                    });
                    views.invalidate_changed_views(self.declarative.runtime_mut().scene_mut());
                    if command == PrimaryAction::UiSave {
                        // Establish the ProjectSession request before another action
                        // in this frame can switch or close this document.
                        self.process_author_actions();
                    }
                }
                Ok(())
            }
            PrimaryAction::SceneRun => self.preview_current_resource(),
            PrimaryAction::ScenePause => self.pause_application_run(),
            PrimaryAction::SceneStop => {
                self.stop_application_run();
                Ok(())
            }
            PrimaryAction::ParticlePlayPause
            | PrimaryAction::ParticleStop
            | PrimaryAction::ParticlePrevFrame
            | PrimaryAction::ParticleNextFrame
            | PrimaryAction::ParticleLoop
            | PrimaryAction::ParticleApply
            | PrimaryAction::ParticleUndo
            | PrimaryAction::ParticleRedo
            | PrimaryAction::ParticleCancelDraft
            | PrimaryAction::ParticleGuides
            | PrimaryAction::ParticleOptions
            | PrimaryAction::ParticleFitView => self.handle_particle_titlebar_action(command),
        };
        if let Err(error) = result {
            if matches!(
                command,
                PrimaryAction::UiTest
                    | PrimaryAction::BlueprintDebug
                    | PrimaryAction::ApplicationPause
                    | PrimaryAction::ApplicationResume
                    | PrimaryAction::GraphTrialStepOver
                    | PrimaryAction::GraphTrialStepInto
                    | PrimaryAction::GraphTrialStepOut
                    | PrimaryAction::EffectStepFrame
                    | PrimaryAction::GraphTrialReset
                    | PrimaryAction::SceneRun
                    | PrimaryAction::ScenePause
            ) {
                self.show_application_prompt(error);
            } else if matches!(
                current.owner,
                ToolbarOwner::ApplicationRun { .. }
                    | ToolbarOwner::ApplicationPreparing { .. }
                    | ToolbarOwner::Document {
                        kind: EditorKind::Ui
                            | EditorKind::Scene
                            | EditorKind::Prefab
                            | EditorKind::Effect,
                        ..
                    }
            ) {
                self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = error);
            } else {
                self.set_scene_preview_error(Some(error))
            }
        }
        self.sync_editor_titlebar();
        true
    }
}

#[test]
fn titlebar_replaces_a_partial_toolbar_after_document_load() {
    use super::blueprint_tests::fixture;
    let (_temp, mut app, _) = fixture();
    let mut partial = app.editor_titlebar_model().unwrap();
    assert!(partial.actions.len() > 2);
    partial.actions.truncate(2);
    let owner = partial.owner.clone();
    let toolbar = TitlebarToolbar::new(partial);
    let old = toolbar.id();
    app.with_workbench_mut(|w| w.set_command_center(Some(Box::new(toolbar))));
    app.editor_titlebar = Some((old, owner.clone()));
    assert!(app.sync_editor_titlebar());
    let (current, current_owner) = app.editor_titlebar.clone().unwrap();
    assert_ne!(current, old);
    assert_eq!(current_owner, owner);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(old, |_| ())
            .is_none()
    );
    app.sync_editor_titlebar();
    assert_eq!(app.editor_titlebar.unwrap().0, current);
}
