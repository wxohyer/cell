//! Separate runtime Screen presentation from structured Console collection.
use super::*;
use crate::application_run_control::RunPurpose;

fn event_once_active_elapsed(
    started: &mut web_time::Instant,
    pause_started: &mut Option<web_time::Instant>,
    now: web_time::Instant,
    paused: bool,
) -> std::time::Duration {
    if paused {
        let pause = *pause_started.get_or_insert(now);
        return pause.saturating_duration_since(*started);
    }
    if let Some(pause) = pause_started.take() {
        *started += now.saturating_duration_since(pause);
    }
    now.saturating_duration_since(*started)
}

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
        {
            let mut shared = self.application_run_ui.shared.borrow_mut();
            if let Some(live) = shared.as_mut()
                && live.run.observe().run == run
            {
                for message in &valid {
                    live.output_window.push(&message.message);
                }
            }
        }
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
        let Some(mut started) = self.application_run_ui.event_once_started else {
            self.application_run_ui.event_once_paused = None;
            return;
        };
        let paused = self
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .is_some_and(|live| live.run.observe().state == cell_runtime::RunState::Paused);
        let elapsed = event_once_active_elapsed(
            &mut started,
            &mut self.application_run_ui.event_once_paused,
            web_time::Instant::now(),
            paused,
        );
        self.application_run_ui.event_once_started = Some(started);
        let expired = !paused && elapsed >= std::time::Duration::from_secs(10);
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
        if (expired || exhausted)
            && let Some(error) = &error
        {
            self.run_output.push_error(run, error);
        }
        self.stop_application_run();
        if let Some(message) = &error {
            self.show_project_message("run-prompt", message, eui::MessageKind::Error, false);
        }
        self.application_run_ui.status = error
            .clone()
            .unwrap_or_else(|| "单次事件已完成 · 临时实例已清理".into());
        self.run_output.set_status(&self.application_run_ui.status);
        let status = self.application_run_ui.status.clone();
        self.with_workbench_mut(|workbench| workbench.chrome_mut().status_left = status);
    }
}

#[cfg(test)]
mod breakpoint_budget_tests {
    use super::event_once_active_elapsed;
    use std::time::Duration;

    #[test]
    fn breakpoint_pause_does_not_consume_or_reset_event_execution_budget() {
        let origin = web_time::Instant::now();
        let mut started = origin;
        let mut paused = None;
        let seconds = Duration::from_secs;
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(4), false),
            seconds(4)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(4), true),
            seconds(4)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(64), true),
            seconds(4)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(64), false),
            seconds(4)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(67), true),
            seconds(7)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(167), false),
            seconds(7)
        );
        assert_eq!(
            event_once_active_elapsed(&mut started, &mut paused, origin + seconds(170), false),
            seconds(10)
        );
        assert!(paused.is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn event_once_budget_error_is_published_as_a_message() {
        let mut app = super::CellEditor::new();
        app.application_run_ui.event_once_started = Some(web_time::Instant::now());
        app.application_run_ui.event_once_steps = 1_000_000;
        app.finish_event_once_if_ready();
        assert!(app.application_run_ui.event_once_started.is_none());
        let (_, kind, text) =
            super::super::application_run_tests::project_notice(&app, "run-prompt").unwrap();
        assert_eq!(kind, eui::MessageKind::Error);
        assert_eq!(text, "单次事件超过 1000000 步总执行预算，临时实例已清理");
    }
}
