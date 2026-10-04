//! Application-owned execution of an authorized Blueprint author snapshot.
//! The host synchronizes the target before ticking and presents emitted messages.
use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus, ScreenMessage};
use blueprint_editor::{BlueprintEditor, CompiledBlueprint};
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use std::time::Duration;

/// Includes both project and document revisions, so Undo and project changes invalidate a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintRunTarget {
    pub project: ProjectId,
    pub asset: AssetId,
    pub graph: blueprint_editor::GraphTarget,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
}

struct RunningBlueprint {
    compiled: CompiledBlueprint,
    context: ExecutionContext,
    execution: FlowExecution,
    /// Avoid repeated graph validation and run-budget consumption while merely waiting.
    delay_remaining: Duration,
    scheduled_delay: Duration,
}

#[derive(Default)]
pub struct BlueprintRunState {
    target: Option<BlueprintRunTarget>,
    running: Option<RunningBlueprint>,
    status: String,
    error: Option<String>,
    screen_messages: Vec<ScreenMessage>,
    console_messages: Vec<String>,
}

impl BlueprintRunState {
    /// Call only with the current authorized author snapshot, never a rendered Widget model.
    /// Starting again cancels the previous run, including a pending Delay.
    pub fn start(
        &mut self,
        target: BlueprintRunTarget,
        document: &BlueprintEditor,
    ) -> Result<(), String> {
        self.cancel_execution();
        self.screen_messages.clear();
        self.console_messages.clear();
        self.target = Some(target);
        self.error = None;
        // Match the author-read limits, before compiling externally supplied documents.
        if document.nodes.len() > 4096 || document.connections.len() > 16384 {
            return self.fail("Blueprint 超出执行图预算".into());
        }
        let compiled = match document.compile_runtime_graph() {
            Ok(compiled) => compiled,
            Err(error) => return self.fail(format!("编译失败 · {error:?}")),
        };
        let execution = FlowExecution::new(&compiled.entry);
        self.running = Some(RunningBlueprint {
            compiled,
            context: ExecutionContext::default(),
            execution,
            delay_remaining: Duration::ZERO,
            scheduled_delay: Duration::ZERO,
        });
        self.status = "蓝图执行中".into();
        self.tick(0.0);
        self.error.clone().map_or(Ok(()), Err)
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    #[allow(dead_code)]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Synchronize before tick. None means closed, unauthorized, or unavailable document.
    /// Switching tabs also cancels: output must never appear on a different document.
    /// Returns true when the host must clear already-presented screen messages.
    pub fn synchronize_target(&mut self, current: Option<BlueprintRunTarget>) -> bool {
        if self.target.is_none() || self.target == current {
            return false;
        }
        self.cancel_execution();
        self.target = None;
        self.screen_messages.clear();
        self.console_messages.clear();
        self.error = None;
        self.status = "蓝图目标或版本已变化，执行已取消".into();
        true
    }

    pub fn stop(&mut self) {
        self.cancel_execution();
        self.screen_messages.clear();
        self.console_messages.clear();
        self.error = None;
        self.status = "蓝图执行已终止".into();
    }

    fn cancel_execution(&mut self) {
        if let Some(running) = self.running.take() {
            running.context.budget.cancel();
        }
    }

    fn fail(&mut self, error: String) -> Result<(), String> {
        self.cancel_execution();
        self.status = error.clone();
        self.error = Some(error.clone());
        Err(error)
    }

    /// Nonblocking on Desktop and Web. Invalid host deltas are ignored without panicking.
    /// Runtime evaluation retains blueprint's shared step, depth, and memory budgets.
    pub fn tick(&mut self, delta_seconds: f64) {
        let Ok(elapsed) = Duration::try_from_secs_f64(delta_seconds) else {
            return;
        };
        let Some(running) = self.running.as_mut() else {
            return;
        };
        if elapsed < running.delay_remaining {
            running.delay_remaining -= elapsed;
            self.status = format!(
                "延迟中 · 剩余 {:.2} s",
                running.delay_remaining.as_secs_f64()
            );
            return;
        }
        // The executor still owns its original delay. Give it the full elapsed wait once.
        let result = Executor::new(&running.compiled.graph).advance_flow(
            &mut running.execution,
            &mut running.context,
            running.scheduled_delay,
        );
        // These are runtime-filtered outputs: do not reconstruct PrintString from properties.
        // Retain the runtime's list bound even if the host has not drained a previous tick.
        for message in std::mem::take(&mut running.context.screen_messages) {
            if let Some(existing) = message.key.as_ref().and_then(|key| {
                self.screen_messages
                    .iter_mut()
                    .find(|existing| existing.key.as_ref() == Some(key))
            }) {
                *existing = message;
            } else if self.screen_messages.len() < 4096 {
                self.screen_messages.push(message);
            }
        }
        self.console_messages.extend(
            std::mem::take(&mut running.context.console_messages)
                .into_iter()
                .take(4096_usize.saturating_sub(self.console_messages.len())),
        );
        match result {
            Ok(FlowStatus::Delayed(remaining)) => {
                running.delay_remaining = remaining;
                running.scheduled_delay = remaining;
                self.status = format!("延迟中 · 剩余 {:.2} s", remaining.as_secs_f64());
            }
            Ok(FlowStatus::Complete(value)) => {
                self.status = format!("执行完成 · result = {}", value.to_string_lossy());
                self.running = None;
            }
            Err(error) => {
                let _ = self.fail(format!("执行失败 · {error}"));
            }
        }
    }

    /// Host passes text, color, duration and key directly to its Message presentation.
    pub fn take_screen_messages(&mut self) -> Vec<ScreenMessage> {
        std::mem::take(&mut self.screen_messages)
    }

    /// Only outputs whose runtime print_to_log input evaluated to true appear here.
    pub fn take_console_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.console_messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::{NodeProperty, NodeTemplate, PrintStringColor, PrintStringProperty};
    use cell_id::IdGeneratorExt;
    use math::Vec2;

    fn target() -> BlueprintRunTarget {
        BlueprintRunTarget {
            graph: crate::test_support::current_graph(&BlueprintEditor::new()),
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: ProjectRevision::new(7),
            document_revision: 3,
        }
    }

    fn print_graph(delay: Option<f64>, properties: &[PrintStringProperty]) -> BlueprintEditor {
        let mut document = BlueprintEditor::new();
        let mut previous = document.add_node(NodeTemplate::BeginPlay, Vec2::ZERO);
        let mut output = 0;
        if let Some(seconds) = delay {
            let id = document.add_node(NodeTemplate::Delay, Vec2::ZERO);
            document.node_mut(id).unwrap().property = NodeProperty::Duration(seconds);
            document.connect(previous, output, id, 0).unwrap();
            previous = id;
            output = 2;
        }
        for property in properties {
            let id = document.add_node(NodeTemplate::PrintString, Vec2::ZERO);
            document.node_mut(id).unwrap().property = NodeProperty::PrintString(property.clone());
            document.connect(previous, output, id, 0).unwrap();
            previous = id;
            output = 7;
        }
        document
    }

    fn message(text: &str) -> PrintStringProperty {
        PrintStringProperty {
            text: text.into(),
            print_to_log: false,
            ..Default::default()
        }
    }

    #[test]
    fn executes_supplied_author_graph_and_preserves_screen_metadata() {
        let property = PrintStringProperty {
            color: PrintStringColor::Red,
            duration: 3.5,
            key: "author-key".into(),
            ..message("current author graph")
        };
        let document = print_graph(None, &[property]);
        let mut run = BlueprintRunState::default();
        run.start(target(), &document).unwrap();
        assert!(!run.is_running());
        assert!(run.status().contains("current author graph"));
        let messages = run.take_screen_messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text, "current author graph");
        assert_eq!(messages[0].duration, Duration::from_millis(3500));
        assert_eq!(messages[0].color, PrintStringColor::Red.rgba());
        assert_eq!(messages[0].key.as_deref(), Some("author-key"));
        assert!(run.take_console_messages().is_empty());
        assert!(run.take_screen_messages().is_empty());
    }

    #[test]
    fn screen_and_log_flags_and_key_replacement_follow_runtime() {
        let mut first = message("first");
        first.key = "same-key".into();
        let mut second = first.clone();
        second.text = "replacement".into();
        let mut log = message("log-only");
        log.print_to_log = true;
        log.print_to_screen = false;
        let mut run = BlueprintRunState::default();
        run.start(target(), &print_graph(None, &[first, second, log]))
            .unwrap();
        assert_eq!(run.take_screen_messages()[0].text, "replacement");
        assert_eq!(run.take_console_messages(), ["log-only"]);
    }

    #[test]
    fn delay_waits_without_consuming_execution_steps_each_frame() {
        let mut run = BlueprintRunState::default();
        run.start(target(), &print_graph(Some(2.0), &[message("after delay")]))
            .unwrap();
        assert!(run.is_running());
        assert!(run.take_screen_messages().is_empty());
        // More idle frames than the runtime's entire step budget must not exhaust it.
        for _ in 0..100_001 {
            run.tick(0.0);
        }
        run.tick(1.5);
        assert!(run.is_running());
        assert!(run.take_screen_messages().is_empty());
        run.tick(0.5);
        assert!(!run.is_running());
        assert_eq!(run.take_screen_messages()[0].text, "after delay");
    }

    #[test]
    fn stop_discards_delayed_continuation_and_restart_uses_new_graph() {
        let mut run = BlueprintRunState::default();
        let key = target();
        run.start(key, &print_graph(Some(1.0), &[message("old")]))
            .unwrap();
        run.stop();
        run.tick(5.0);
        assert!(!run.is_running());
        assert!(run.take_screen_messages().is_empty());
        run.start(key, &print_graph(None, &[message("new")]))
            .unwrap();
        assert_eq!(run.take_screen_messages()[0].text, "new");
    }

    #[test]
    fn switching_definition_graph_under_same_asset_cancels_waiting_run() {
        let mut a = target();
        a.graph = blueprint_editor::GraphTarget::Definition {
            definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
            graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
        };
        let b = BlueprintRunTarget {
            graph: blueprint_editor::GraphTarget::Definition {
                definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
                graph: blueprint_editor::GraphId::from_bytes([11; 16]).unwrap(),
            },
            ..a
        };
        let mut run = BlueprintRunState::default();
        run.start(a, &print_graph(Some(1.), &[message("stale")]))
            .unwrap();
        assert!(run.synchronize_target(Some(b)));
        run.tick(5.);
        assert!(!run.is_running());
        assert!(run.take_screen_messages().is_empty());
    }

    #[test]
    fn identity_revision_and_close_invalidate_pending_execution() {
        let key = target();
        for current in [
            None,
            Some(BlueprintRunTarget {
                project: target().project,
                ..key
            }),
            Some(BlueprintRunTarget {
                asset: target().asset,
                ..key
            }),
            Some(BlueprintRunTarget {
                project_revision: ProjectRevision::new(8),
                ..key
            }),
            Some(BlueprintRunTarget {
                document_revision: 4,
                ..key
            }),
            Some(BlueprintRunTarget {
                graph: blueprint_editor::GraphTarget::Definition {
                    definition: blueprint_editor::DefinitionId::from_bytes([9; 16]).unwrap(),
                    graph: blueprint_editor::GraphId::from_bytes([10; 16]).unwrap(),
                },
                ..key
            }),
        ] {
            let mut run = BlueprintRunState::default();
            run.start(key, &print_graph(Some(1.0), &[message("stale")]))
                .unwrap();
            assert!(!run.synchronize_target(Some(key)));
            assert!(run.synchronize_target(current));
            run.tick(5.0);
            assert!(!run.is_running());
            assert!(run.take_screen_messages().is_empty());
        }
    }

    #[test]
    fn invalid_graph_cancels_previous_run_and_reports_compile_failure() {
        let mut run = BlueprintRunState::default();
        run.start(target(), &print_graph(Some(1.0), &[message("old")]))
            .unwrap();
        assert!(run.start(target(), &BlueprintEditor::new()).is_err());
        assert!(!run.is_running());
        assert!(run.error().unwrap().contains("编译失败"));
        run.tick(5.0);
        assert!(run.take_screen_messages().is_empty());
    }

    #[test]
    fn invalid_host_delta_is_ignored_and_duration_failure_is_reported() {
        let mut run = BlueprintRunState::default();
        run.start(target(), &print_graph(Some(1.0), &[message("valid")]))
            .unwrap();
        for delta in [f64::NAN, f64::INFINITY, f64::MAX, -1.0] {
            run.tick(delta);
            assert!(run.is_running());
        }
        run.tick(1.0);
        assert_eq!(run.take_screen_messages()[0].text, "valid");
        assert!(
            run.start(
                target(),
                &print_graph(Some(f64::MAX), &[message("invalid")])
            )
            .is_err()
        );
        assert!(!run.is_running());
        assert!(run.error().is_some());
    }
}
