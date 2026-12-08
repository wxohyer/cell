//! 编辑器应用运行门面：聚合运行诊断辅助并拆分启动门控、生命周期准备、运行时推进与调试辅助子模块。

//! Device-independent control intents for the frozen application run.
use super::*;
pub(super) use crate::application_run_control::AuthorStartGate;
use crate::application_run_control::{LiveApplicationUi, PreparingRun};

use cell_runtime::RunState;
use eui::{UiAction, Widget};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod message_tests {
    use super::super::application_run_tests::project_notice;
    use super::*;

    #[test]
    fn application_control_runtime_diagnostic_uses_one_message_until_retired() {
        let mut app = CellEditor::new();
        let text = "运行诊断：界面资源路径缺失".to_string();
        app.publish_application_run_diagnostic(Some(text.clone()));
        let (id, kind, message) = project_notice(&app, "run-diagnostic").unwrap();
        assert_eq!(kind, eui::MessageKind::Error);
        assert_eq!(message, text);
        app.publish_application_run_diagnostic(Some(text.clone()));
        assert_eq!(
            project_notice(&app, "run-diagnostic"),
            Some((id, eui::MessageKind::Error, text))
        );
        app.stop_application_run();
        assert!(project_notice(&app, "run-diagnostic").is_none());
    }

    #[test]
    fn application_control_runtime_start_failure_is_a_message_error() {
        let mut app = CellEditor::new();
        app.publish_application_start_failure(1, "缺少事件参数".into());
        let (_, kind, message) = project_notice(&app, "run-prompt").unwrap();
        assert_eq!(kind, eui::MessageKind::Error);
        assert_eq!(message, "项目运行准备失败：缺少事件参数");
    }
}

fn append_run_diagnostics(
    output: &mut crate::run_output::RunOutputPanel,
    observation: &cell_runtime::RunObservation,
    cursor: &mut u64,
) {
    let (missed, start) = crate::application_run_control::consume_diagnostic_window(
        observation.diagnostics_total,
        observation.diagnostics.len(),
        cursor,
    );
    if missed > 0 {
        output.push_error(
            Some(observation.run),
            &format!("有 {missed} 条较早诊断已移出运行窗口，未能保留其正文。"),
        );
    }
    for diagnostic in observation.diagnostics.iter().skip(start) {
        output.push_error(Some(observation.run), &diagnostic.message);
    }
}

fn retain_application_failure(
    output: &mut crate::run_output::RunOutputPanel,
    visible: &mut Option<String>,
    run: Option<::blueprint::RunId>,
    context: &str,
    error: impl std::fmt::Display,
) {
    let message =
        super::automation_runtime::bounded_start_diagnostic(&format!("{context}：{error}"));
    output.push_error(run, &message);
    // The first failure can stop the run; subsequent cleanup must not hide that cause.
    if visible.is_none() {
        *visible = Some(message);
    }
}

pub(super) fn retain_scene_render_failure(
    output: &mut crate::run_output::RunOutputPanel,
    visible: &mut Option<String>,
    status: &mut String,
    live: &mut LiveApplicationUi,
    error: impl std::fmt::Display,
) {
    if visible.is_none() {
        retain_application_failure(
            output,
            visible,
            Some(live.run.observe().run),
            "运行场景绘制失败",
            error,
        );
    }
    *status = visible.clone().unwrap();
    live.host.scene_host.cancel_camera_navigation();
    live.scene_presentation.suspend_render();
    let _ = live.run.pause();
}


#[path = "application_run/debug_and_helpers.rs"]
mod debug_and_helpers;
#[path = "application_run/lifecycle_and_prep.rs"]
mod lifecycle_and_prep;
#[path = "application_run/runtime_advance.rs"]
mod runtime_advance;
#[path = "application_run/start_and_gate.rs"]
mod start_and_gate;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "sync_debug_budget_tests.rs"]
mod sync_debug_budget_tests;
