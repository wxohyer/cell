//! Continue the user's selected Open only after the original session confirms Save All.
use super::*;
use crate::project_controller::ProjectOpenFeedback;
use eui::{Modal, UiAction};

pub(super) enum ProjectSwitch {
    Confirm {
        target: ProjectSelection,
        generation: u64,
    },
    Saving {
        target: ProjectSelection,
        generation: u64,
    },
    Ready {
        target: ProjectSelection,
        generation: u64,
        allow_recovery_wait: bool,
        saved: bool,
    },
    Opening {
        saved: bool,
    },
}

impl CellEditor {
    pub(super) fn project_switch_pending(&self) -> bool {
        self.project_switch.is_some()
    }

    pub(super) fn observe_project_switch(&mut self, outcome: &mut ProjectControllerOutcome) {
        let generation = self.project_controller.application_session_generation();
        match outcome.project_open.take() {
            Some(ProjectOpenFeedback::NeedsSave(target)) => {
                self.project_switch = Some(ProjectSwitch::Confirm { target, generation });
                self.set_project_switch_dialog(true, false);
            }
            Some(ProjectOpenFeedback::WaitingForRecovery(target)) => {
                let saved = matches!(
                    self.project_switch,
                    Some(ProjectSwitch::Opening { saved: true })
                );
                self.project_switch = Some(ProjectSwitch::Ready {
                    target,
                    generation,
                    allow_recovery_wait: false,
                    saved,
                });
            }
            Some(ProjectOpenFeedback::Finished) => {
                let switch = self.project_switch.take();
                self.set_project_switch_dialog(false, false);
                if outcome.error_code.is_some() {
                    let prefix = if matches!(switch, Some(ProjectSwitch::Opening { saved: true })) {
                        "原项目已保存，但无法打开所选项目"
                    } else {
                        "无法打开所选项目"
                    };
                    outcome.status = format!("{prefix}：{}", outcome.status);
                    self.show_project_switch_message(&outcome.status, eui::MessageKind::Error);
                }
            }
            None => {}
        }

        if outcome.project_save_completed
            && let Some(ProjectSwitch::Saving {
                target,
                generation: expected,
            }) = self
                .project_switch
                .take_if(|pending| matches!(pending, ProjectSwitch::Saving { .. }))
        {
            self.set_project_switch_dialog(false, false);
            if expected != generation {
                outcome.status = "原项目会话已变化，已取消打开所选项目".into();
            } else if outcome.error_code.is_some() {
                outcome.status =
                    format!("原项目保存未成功确认，仍保留当前项目：{}", outcome.status);
                self.show_project_switch_message(&outcome.status, eui::MessageKind::Error);
            } else {
                self.project_switch = Some(ProjectSwitch::Ready {
                    target,
                    generation,
                    allow_recovery_wait: true,
                    saved: true,
                });
                outcome.status = "原项目已保存，正在准备打开所选项目…".into();
                self.show_project_switch_message("原项目已保存", eui::MessageKind::Success);
            }
        }
    }

    pub(super) fn resume_project_switch(&mut self) -> bool {
        if self.project_controller.project_open_recovery_pending()
            || self.project_controller.has_pending_operation()
            || self.project_controller.has_pending_publication()
        {
            return false;
        }
        match self.project_switch.take() {
            Some(ProjectSwitch::Ready {
                target,
                generation,
                allow_recovery_wait,
                saved,
            }) => {
                if generation != self.project_controller.application_session_generation() {
                    self.set_status_left("原项目会话已变化，已取消打开所选项目".into());
                } else {
                    self.project_switch = Some(ProjectSwitch::Opening { saved });
                    let outcome = self
                        .project_controller
                        .open_selected_project(target, allow_recovery_wait);
                    self.apply_project_outcome(outcome);
                }
                self.sync_command_states();
                true
            }
            Some(ProjectSwitch::Saving { .. }) => {
                // The task host can fail before producing a command receipt.
                self.set_project_switch_dialog(false, false);
                let message = "未收到原项目的保存成功确认，已取消切换";
                self.set_status_left(message.into());
                self.show_project_switch_message(message, eui::MessageKind::Error);
                self.sync_command_states();
                true
            }
            Some(ProjectSwitch::Opening { .. }) => {
                // Covers a dispatch that could not start or a failed task host.
                self.sync_command_states();
                true
            }
            pending => {
                self.project_switch = pending;
                false
            }
        }
    }

    pub(super) fn handle_project_switch_action(&mut self, action: &UiAction) -> bool {
        let id = |name| self.declarative.output().id(name);
        let dismiss = action.source == self.ids.project_switch_modal
            && action.kind == UiActionKind::Dismissed;
        let save = id("project-switch-save") == Some(action.source)
            && action.kind == UiActionKind::Activated;
        let cancel = id("project-switch-cancel") == Some(action.source)
            && action.kind == UiActionKind::Activated;
        if !save && !cancel && !dismiss {
            return false;
        }
        if !matches!(self.project_switch, Some(ProjectSwitch::Confirm { .. })) {
            return true;
        }
        if save
            && (self.project_controller.has_pending_operation()
                || self.project_controller.has_pending_publication())
        {
            self.set_status_left("当前项目还有操作正在完成，请稍候再保存".into());
            return true;
        }
        let Some(ProjectSwitch::Confirm { target, generation }) = self.project_switch.take() else {
            return true;
        };
        if !save || generation != self.project_controller.application_session_generation() {
            self.set_project_switch_dialog(false, false);
            self.set_status_left("已取消打开项目".into());
            self.sync_command_states();
            return true;
        }
        self.project_switch = Some(ProjectSwitch::Saving { target, generation });
        self.set_project_switch_dialog(true, true);
        let mut outcome = self.project_controller.save_project();
        if outcome.error_code.is_some() {
            outcome.project_save_completed = true;
        }
        self.apply_project_outcome(outcome);
        true
    }

    fn set_project_switch_dialog(&mut self, visible: bool, saving: bool) {
        let save = self.declarative.output().id("project-switch-save").unwrap();
        let cancel = self
            .declarative
            .output()
            .id("project-switch-cancel")
            .unwrap();
        let scene = self.declarative.runtime_mut().scene_mut();
        scene.with_widget_mut(self.ids.project_switch_modal, |widget| {
            let modal = widget.as_any_mut().downcast_mut::<Modal>().unwrap();
            modal.set_dismiss_on_escape(!saving);
            modal.set_visible(visible);
        });
        scene.with_widget_mut_preserving_structure(save, |widget| {
            let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
            button.set_label(if saving {
                "正在保存…"
            } else {
                "保存并打开"
            });
            button.set_enabled(!saving);
        });
        scene.with_widget_mut_preserving_structure(cancel, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Button>()
                .unwrap()
                .set_enabled(!saving);
        });
    }

    fn show_project_switch_message(&mut self, content: &str, kind: eui::MessageKind) {
        self.show_project_message("project-switch", content, kind, false);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
    use eui_winit::PlatformKind;
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn select(path: &Path) -> ProjectSelection {
        ProjectSelection::NativePath(path.to_str().unwrap().into())
    }

    fn settle(app: &mut CellEditor, initial: ProjectControllerOutcome) {
        app.apply_project_outcome(initial);
        drain(app);
    }

    fn drain(app: &mut CellEditor) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                app.apply_project_outcome(outcome);
            }
            app.resume_project_switch();
            if !app.project_controller.needs_background_poll()
                && !matches!(
                    app.project_switch,
                    Some(
                        ProjectSwitch::Ready { .. }
                            | ProjectSwitch::Opening { .. }
                            | ProjectSwitch::Saving { .. }
                    )
                )
            {
                return;
            }
            assert!(Instant::now() < deadline, "project switch did not settle");
            std::thread::yield_now();
        }
    }

    fn click(app: &mut CellEditor, button: &str) {
        let button = app.declarative.output().id(button).unwrap();
        assert!(app.handle_project_switch_action(&UiAction::new(button, UiActionKind::Activated)));
        drain(app);
    }

    fn fixture(
        target_exists: bool,
    ) -> (
        tempfile::TempDir,
        CellEditor,
        db::ProjectId,
        Option<db::ProjectId>,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let target = select(&temp.path().join("Target.cell"));
        let picker = FixedProjectPicker::new([ProjectSelectionResult::Selected(target.clone())]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::MacOs),
            Box::new(picker),
        );
        app.project_controller
            .set_product_user_state_provider_for_test(temp.path().join("state"));
        drain(&mut app);
        let target = if target_exists {
            let created = app.project_controller.create_project(target);
            settle(&mut app, created);
            app.project_controller.current_project_id()
        } else {
            None
        };
        let created = app
            .project_controller
            .create_project(select(&temp.path().join("Original.cell")));
        settle(&mut app, created);
        let original = app.project_controller.current_project_id().unwrap();
        assert_ne!(Some(original), target);
        let edited = app
            .project_controller
            .create_asset(None, crate::project_controller::ProjectAssetTemplate::Ui);
        settle(&mut app, edited);
        assert!(unsaved(&app));
        (temp, app, original, target)
    }

    fn unsaved(app: &CellEditor) -> bool {
        app.project_controller
            .application_run_source()
            .unwrap()
            .0
            .has_unsaved_author_changes()
            .unwrap()
    }

    fn last_notice(app: &CellEditor) -> (eui::MessageKind, String) {
        let id = app
            .declarative
            .output()
            .id("project-import-messages")
            .unwrap();
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                let host = widget
                    .as_any()
                    .downcast_ref::<crate::blueprint_messages::BlueprintMessages>()
                    .unwrap();
                let item = host.message.items().back().unwrap();
                (item.kind(), item.content().into())
            })
            .unwrap()
    }

    #[test]
    fn save_and_open_project_reuses_picker_target_and_publishes_the_original() {
        let (temp, mut app, original, target) = fixture(true);
        assert!(app.execute_command_id("file.open-project"));
        drain(&mut app);
        assert!(matches!(
            app.project_switch,
            Some(ProjectSwitch::Confirm { .. })
        ));
        assert_eq!(app.project_controller.current_project_id(), Some(original));
        click(&mut app, "project-switch-save");
        assert_eq!(app.project_controller.current_project_id(), target);
        assert!(app.project_switch.is_none());
        assert_eq!(
            last_notice(&app),
            (eui::MessageKind::Success, "原项目已保存".into())
        );

        let reopened = app
            .project_controller
            .open_project(select(&temp.path().join("Original.cell")));
        settle(&mut app, reopened);
        assert_eq!(app.project_controller.current_project_id(), Some(original));
        assert!(!unsaved(&app));
    }

    #[test]
    fn save_and_open_project_reports_failed_target_separately_from_save() {
        let (_temp, mut app, original, _) = fixture(false);
        assert!(app.execute_command_id("file.open-project"));
        drain(&mut app);
        assert!(matches!(
            app.project_switch,
            Some(ProjectSwitch::Confirm { .. })
        ));
        click(&mut app, "project-switch-save");
        assert!(app.project_switch.is_none());
        assert_eq!(app.project_controller.current_project_id(), Some(original));
        assert!(!unsaved(&app));
        let (kind, message) = last_notice(&app);
        assert_eq!(kind, eui::MessageKind::Error);
        assert!(
            message.contains("原项目已保存，但无法打开所选项目"),
            "{message}"
        );
    }

    #[test]
    fn save_and_open_project_keeps_original_session_when_save_fails() {
        let (temp, mut app, original, _) = fixture(true);
        assert!(app.execute_command_id("file.open-project"));
        drain(&mut app);
        assert!(matches!(
            app.project_switch,
            Some(ProjectSwitch::Confirm { .. })
        ));
        // Remove only our fixture's storage while its author session is still open.
        let original_path = temp.path().join("Original.cell");
        let offline = temp.path().join("Original-offline.cell");
        std::fs::rename(&original_path, &offline).unwrap();
        click(&mut app, "project-switch-save");
        std::fs::rename(offline, original_path).unwrap();

        assert!(app.project_switch.is_none());
        assert_eq!(app.project_controller.current_project_id(), Some(original));
        assert!(unsaved(&app));
        let (kind, message) = last_notice(&app);
        assert_eq!(kind, eui::MessageKind::Error);
        assert!(message.starts_with("原项目保存未成功确认"), "{message}");
    }

    #[test]
    fn cancelling_project_switch_keeps_original_edits_unsaved() {
        let (_temp, mut app, original, _) = fixture(true);
        assert!(app.execute_command_id("file.open-project"));
        drain(&mut app);
        assert!(matches!(
            app.project_switch,
            Some(ProjectSwitch::Confirm { .. })
        ));
        click(&mut app, "project-switch-cancel");
        assert_eq!(app.project_controller.current_project_id(), Some(original));
        assert!(app.project_switch.is_none());
        assert!(unsaved(&app));
    }
}
