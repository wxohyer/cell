//! The window owns presentation; document views and existing services own behavior.
use super::*;
use crate::scene_execution::{SceneExecutionControl, SceneExecutionState};
use crate::titlebar_toolbar::{
    ActionPresentation, PrimaryAction, TitlebarToolbar, ToolbarModel, ToolbarOwner,
};
use eui::Widget;
use ui_editor_frontend::author_view::UiAuthorMode;

impl CellEditor {
    fn editor_titlebar_model(&self) -> Option<ToolbarModel> {
        let overlay_blocked = self
            .declarative
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some();
        // Visibility can change earlier in this same action batch, before overlays are rebuilt.
        let modal_blocked = !self.scene_run.active()
            && [self.ids.project_modal, self.ids.effect_binding_modal]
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
            enabled: enabled && !blocked,
            selected,
        };
        if self.scene_run.active() {
            let (project, asset, run, name) = self.scene_run.titlebar_source.as_ref()?;
            let state = self.scene_run.session.state();
            let paused = state == SceneExecutionState::Paused;
            return Some(ToolbarModel {
                owner: ToolbarOwner::SceneRun {
                    project: *project,
                    asset: *asset,
                    run: *run,
                },
                name: name.clone(),
                description: format!("场景运行 · {} · {}", name, asset),
                icon: "cell/resources/scene-3d",
                status: match state {
                    SceneExecutionState::Preparing => "准备中",
                    SceneExecutionState::Running => "运行中",
                    SceneExecutionState::Paused => "已暂停",
                    SceneExecutionState::Failed => "运行失败",
                    SceneExecutionState::Stopped => "已终止",
                }
                .into(),
                actions: vec![
                    action(
                        PrimaryAction::SceneRun,
                        if paused { "继续" } else { "运行" },
                        "cell/actions/play",
                        matches!(
                            state,
                            SceneExecutionState::Paused
                                | SceneExecutionState::Failed
                                | SceneExecutionState::Stopped
                        ),
                        false,
                    ),
                    action(
                        PrimaryAction::ScenePause,
                        "暂停",
                        "cell/actions/pause",
                        state == SceneExecutionState::Running,
                        false,
                    ),
                    action(
                        PrimaryAction::SceneStop,
                        "终止",
                        "cell/actions/stop",
                        true,
                        false,
                    ),
                ],
            });
        }
        let (project, asset, kind, root, group, name) = self
            .editor_documents
            .active_titlebar_document(&self.declarative)?;
        if self.project_controller.current_project_id() != Some(project)
            || self.project_controller.active_document() != Some((asset, kind))
        {
            return None;
        }
        let visible = self.editor_area_visible();
        let (icon, status, actions) = match kind {
            EditorKind::Blueprint => (
                "cell/resources/blueprint-scene",
                self.blueprint_run.status().to_owned(),
                vec![
                    action(
                        PrimaryAction::BlueprintRun,
                        "执行",
                        "cell/actions/play",
                        visible
                            && self.project_controller.blueprint_snapshot().is_some()
                            && !self.project_controller.has_pending_operation()
                            && !self.blueprint_run.is_running(),
                        false,
                    ),
                    action(
                        PrimaryAction::BlueprintStop,
                        "终止",
                        "cell/actions/stop",
                        visible && self.blueprint_run.is_running(),
                        false,
                    ),
                ],
            ),
            EditorKind::Ui => {
                let mode = self.editor_documents.active_ui_views()?.mode();
                (
                    "cell/resources/ui-scene",
                    String::new(),
                    vec![
                        action(
                            PrimaryAction::UiDesign,
                            "设计",
                            "cell/actions/edit",
                            visible,
                            mode == UiAuthorMode::Design,
                        ),
                        action(
                            PrimaryAction::UiPreview,
                            "预览",
                            "cell/actions/play",
                            visible,
                            mode == UiAuthorMode::Preview,
                        ),
                    ],
                )
            }
            EditorKind::Scene => (
                "cell/resources/scene-3d",
                String::new(),
                vec![
                    action(
                        PrimaryAction::SceneRun,
                        "运行",
                        "cell/actions/play",
                        visible
                            && self.preview_error.is_none()
                            && !self.project_controller.has_pending_author_operation()
                            && self
                                .project_controller
                                .scene_snapshot()
                                .is_some_and(|s| s.project == project && s.scene_asset == asset),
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
                ],
            ),
            _ => return None,
        };
        Some(ToolbarModel {
            owner: ToolbarOwner::Document {
                project,
                asset,
                kind,
                root,
                group,
            },
            description: format!("{kind:?} · {name} · {asset}"),
            name,
            icon,
            status,
            actions,
        })
    }

    pub(super) fn sync_editor_titlebar(&mut self) -> bool {
        let model = self.editor_titlebar_model();
        if let (Some(model), Some((id, owner))) = (&model, &self.editor_titlebar) {
            if &model.owner == owner {
                let changed = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(*id, |w| {
                        let toolbar = w.as_any_mut().downcast_mut::<TitlebarToolbar>().unwrap();
                        toolbar.sync(model.clone())
                    })
                    .unwrap_or(false);
                return changed;
            }
        }
        if model.is_none() && self.editor_titlebar.is_none() {
            return false;
        }
        self.scene_run.buttons = None;
        if let Some(model) = model {
            let owner = model.owner.clone();
            let mut toolbar = TitlebarToolbar::new(model);
            toolbar.apply_theme(&self.declarative.theme());
            let id = toolbar.id();
            if let (Some(run), Some(pause), Some(stop)) = (
                toolbar.action_id(PrimaryAction::SceneRun),
                toolbar.action_id(PrimaryAction::ScenePause),
                toolbar.action_id(PrimaryAction::SceneStop),
            ) {
                self.scene_run.buttons = Some([run, pause, stop]);
            }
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
            return true;
        };
        if current.owner != owner
            || !current
                .actions
                .iter()
                .any(|a| a.action == command && a.enabled)
        {
            return true;
        }
        let result = match command {
            PrimaryAction::BlueprintRun => {
                self.handle_blueprint_command("blueprint-run");
                Ok(())
            }
            PrimaryAction::BlueprintStop => {
                self.handle_blueprint_command("blueprint-stop");
                Ok(())
            }
            PrimaryAction::UiDesign | PrimaryAction::UiPreview => {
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
            PrimaryAction::SceneRun => self.start_scene_run(),
            PrimaryAction::ScenePause => self
                .scene_run
                .session
                .control(SceneExecutionControl::Pause)
                .map(|_| ()),
            PrimaryAction::SceneStop => {
                self.stop_scene_run();
                Ok(())
            }
        };
        if let Err(error) = result {
            if self.scene_run.active() {
                self.set_scene_run_message(error)
            } else {
                self.set_scene_preview_error(Some(error))
            }
        }
        self.sync_editor_titlebar();
        true
    }
}
