//! Separate runtime Screen presentation from structured Console collection.
use super::*;
use crate::application_run_control::RunPurpose;

impl CellEditor {
    pub(super) fn dispatch_application_messages(
        &mut self,
        run: ::blueprint::RunId,
        messages: Vec<crate::application_runtime_host::RuntimeOutput>,
    ) {
        let valid = messages
            .into_iter()
            .filter(|message| message.scope.run == run)
            .collect::<Vec<_>>();
        self.run_output.push_messages(&valid);
        for message in valid
            .into_iter()
            .filter(|message| message.channel == ::blueprint::RuntimeMessageChannel::Screen)
        {
            if self.ui_behavior_test_asset().is_some() {
                self.declarative.runtime_mut().scene_mut().with_widget_mut(
                    self.ids.ui_test_layer,
                    |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<crate::ui_test_layer::UiTestLayer>()
                            .unwrap()
                            .push_screen(&message);
                    },
                );
                continue;
            }
            let slot = if matches!(self.application_run_ui.purpose, RunPurpose::EventOnce(_)) {
                "single-event-messages"
            } else {
                "blueprint-messages"
            };
            if let Some(id) = self.declarative.output().id(slot) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<crate::blueprint_messages::BlueprintMessages>()
                            .unwrap()
                            .message
                            .open(crate::ui_test_layer::screen_config(&message));
                    });
            }
        }
    }

    pub(super) fn finish_event_once_if_ready(&mut self) {
        let Some(started) = self.application_run_ui.event_once_started else {
            return;
        };
        let expired = started.elapsed() >= std::time::Duration::from_secs(10);
        let exhausted = self.application_run_ui.event_once_steps >= 1_000_000;
        let terminal = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .is_some_and(|live| {
                let status = live.run.observe();
                matches!(
                    status.state,
                    cell_runtime::RunState::Stopped
                        | cell_runtime::RunState::Completed
                        | cell_runtime::RunState::Faulted
                ) || (status.state == cell_runtime::RunState::Running
                    && status.tasks == 0
                    && status.queued_events == 0
                    && status.service_waits == 0
                    && live.host.pending_len() == 0
                    && !self.application_run_ui.scene_tasks.is_pending()
                    && self.application_run_ui.scene_read_queue.is_empty()
                    && self.application_run_ui.scene_read_active.is_none())
            });
        if !(expired || exhausted || terminal) {
            return;
        }
        let diagnostic = self.application_run_ui.visible_diagnostic.clone();
        let run = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .map(|live| live.run.observe().run);
        let error = if expired {
            Some("单次事件超过 10 秒执行预算，临时实例已清理".to_owned())
        } else if exhausted {
            Some("单次事件超过 1000000 步总执行预算，临时实例已清理".to_owned())
        } else {
            diagnostic
        };
        if expired || exhausted {
            if let Some(error) = &error {
                self.run_output.push_error(run, error);
            }
        }
        self.stop_application_run();
        self.application_run_ui.status = error
            .clone()
            .unwrap_or_else(|| "单次事件已完成 · 临时实例已清理".into());
        self.run_output.set_status(&self.application_run_ui.status);
        let status = self.application_run_ui.status.clone();
        self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
    }
}
