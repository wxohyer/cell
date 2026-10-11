//! Retained private-debugger presentation. The Host owns all runtime leases.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Button, DeclarativeUi, Label, Select, SelectOption, Theme, UiAction, UiActionKind,
    UiActionValue, WidgetRef,
};
thread_local! {static TEMPLATE:ParsedTemplate=ParsedTemplate::parse("blueprint","runtime-debugger",1,include_str!("../ui/debugger.eui.xml"),"").expect("debugger template");}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebuggerIntent {
    StartProject,
    StartGraph,
    Refresh,
    Select(usize),
    Pause,
    Continue,
    Into,
    Over,
    Out,
    ToggleBreakpoint,
    SelectBreakpoint(usize),
    ToggleSelectedBreakpoint,
    RemoveSelectedBreakpoint,
    ClearBreakpoints,
    PreviousBreakpoints,
    NextBreakpoints,
    RetryBreakpointPersistence,
}
#[derive(Default)]
pub struct BreakpointListModel {
    pub summary: String,
    pub records: Vec<String>,
    pub selected: Option<usize>,
    pub available: bool,
    pub has_records: bool,
    pub previous: bool,
    pub next: bool,
    pub can_retry: bool,
}
pub struct DebuggerModel {
    pub run: String,
    pub targets: Vec<String>,
    pub selected: Option<usize>,
    pub status: String,
    pub stack: String,
    pub variables: String,
    pub can_control: bool,
    pub paused: bool,
    pub can_continue: bool,
    pub breakpoints: BreakpointListModel,
    pub can_toggle_cursor_breakpoint: bool,
}
pub struct DebuggerView {
    template: TemplateInstance,
}
impl DebuggerView {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = TEMPLATE.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("debugger build")
        });
        let root = template.take_root();
        (root, Self { template })
    }
    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn intent(&self, action: &UiAction) -> Option<DebuggerIntent> {
        if Some(action.source) == self.template.id("debug-breakpoint-list")
            && action.kind == UiActionKind::SelectionChanged
        {
            if let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key)),
                ..
            } = &action.value
            {
                return key.parse().ok().map(DebuggerIntent::SelectBreakpoint);
            }
            // Clearing a widget selection is never a request to clear configuration.
            return None;
        }
        if Some(action.source) == self.template.id("debug-target")
            && action.kind == UiActionKind::SelectionChanged
        {
            if let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key)),
                ..
            } = &action.value
            {
                return key.parse().ok().map(DebuggerIntent::Select);
            }
        }
        if action.kind != UiActionKind::Activated {
            return None;
        }
        [
            ("debug-start-project", DebuggerIntent::StartProject),
            ("debug-start-graph", DebuggerIntent::StartGraph),
            ("debug-refresh", DebuggerIntent::Refresh),
            ("debug-pause", DebuggerIntent::Pause),
            ("debug-continue", DebuggerIntent::Continue),
            ("debug-into", DebuggerIntent::Into),
            ("debug-over", DebuggerIntent::Over),
            ("debug-out", DebuggerIntent::Out),
            ("debug-breakpoint", DebuggerIntent::ToggleBreakpoint),
            (
                "debug-breakpoint-toggle",
                DebuggerIntent::ToggleSelectedBreakpoint,
            ),
            (
                "debug-breakpoint-remove",
                DebuggerIntent::RemoveSelectedBreakpoint,
            ),
            ("debug-breakpoint-clear", DebuggerIntent::ClearBreakpoints),
            (
                "debug-breakpoint-previous",
                DebuggerIntent::PreviousBreakpoints,
            ),
            ("debug-breakpoint-next", DebuggerIntent::NextBreakpoints),
            (
                "debug-breakpoint-retry",
                DebuggerIntent::RetryBreakpointPersistence,
            ),
        ]
        .into_iter()
        .find(|(id, _)| self.template.id(id) == Some(action.source))
        .map(|(_, intent)| intent)
    }
    pub fn sync(&self, ui: &mut DeclarativeUi, model: &DebuggerModel) {
        let scene = ui.runtime_mut().scene_mut();
        for (id, text) in [
            ("debug-run", &model.run),
            ("debug-status", &model.status),
            ("debug-stack", &model.stack),
            ("debug-values", &model.variables),
            ("debug-breakpoint-summary", &model.breakpoints.summary),
        ] {
            scene.with_widget_mut_preserving_structure(self.template.id(id).unwrap(), |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text);
            });
        }
        scene.with_widget_mut(self.template.id("debug-target").unwrap(), |w| {
            let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
            let options: Vec<SelectOption> = model
                .targets
                .iter()
                .enumerate()
                .map(|(i, s)| SelectOption::new(i.to_string(), s))
                .collect();
            if select.options() != options.as_slice() {
                select.set_option_items(options);
            }
            select.set_selected(model.selected);
        });
        scene.with_widget_mut(self.template.id("debug-breakpoint-list").unwrap(), |w| {
            let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
            let options: Vec<SelectOption> = model
                .breakpoints
                .records
                .iter()
                .enumerate()
                .map(|(index, text)| SelectOption::new(index.to_string(), text))
                .collect();
            if select.options() != options.as_slice() {
                select.set_option_items(options);
            }
            select.set_selected(model.breakpoints.selected);
        });
        for (id, enabled) in [
            (
                "debug-breakpoint-toggle",
                model.breakpoints.available && model.breakpoints.selected.is_some(),
            ),
            (
                "debug-breakpoint-remove",
                model.breakpoints.available && model.breakpoints.selected.is_some(),
            ),
            (
                "debug-breakpoint-clear",
                model.breakpoints.available && model.breakpoints.has_records,
            ),
            (
                "debug-breakpoint-previous",
                model.breakpoints.available && model.breakpoints.previous,
            ),
            (
                "debug-breakpoint-next",
                model.breakpoints.available && model.breakpoints.next,
            ),
            (
                "debug-breakpoint-retry",
                model.breakpoints.available && model.breakpoints.can_retry,
            ),
        ] {
            scene.with_widget_mut(self.template.id(id).unwrap(), |w| {
                let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_enabled(enabled);
            });
        }
        for id in [
            "debug-start-project",
            "debug-start-graph",
            "debug-refresh",
            "debug-pause",
            "debug-continue",
            "debug-into",
            "debug-over",
            "debug-out",
            "debug-breakpoint",
        ] {
            scene.with_widget_mut(self.template.id(id).unwrap(), |w| {
                let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_enabled(
                    matches!(
                        id,
                        "debug-refresh" | "debug-start-project" | "debug-start-graph"
                    ) || id == "debug-breakpoint" && model.can_toggle_cursor_breakpoint
                        || id != "debug-breakpoint"
                            && model.can_control
                            && model.selected.is_some()
                            && (id == "debug-pause"
                                || id == "debug-continue" && model.can_continue
                                || model.paused),
                );
            });
        }
    }
}
/// Text, nominal values and arbitrary object payloads never leak through Debug formatting.
pub fn redacted_value(value: Option<&blueprint::Value>) -> String {
    use blueprint::Value::*;
    match value {
        Some(Int(v)) => v.to_string(),
        Some(Float(v)) => v.to_string(),
        Some(Bool(v)) => v.to_string(),
        Some(None) => "空".into(),
        Some(Color(v)) => format!("RGBA {v:?}"),
        Some(Vector(v)) => format!("向量 {v:?}"),
        Some(Str(_) | Text(_) | Name(_) | Object(_)) => "[文本已隐藏]".into(),
        Some(Array(_)) => "[数组]".into(),
        Some(Struct(_)) => "[结构体]".into(),
        Some(Enum(_)) => "[枚举]".into(),
        Some(Handle(_)) => "[运行句柄]".into(),
        Some(Resource(_)) => "[冻结资源]".into(),
        Option::None => "[未提供]".into(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_strings_are_redacted() {
        for value in [
            blueprint::Value::Str("secret".into()),
            blueprint::Value::Text("secret".into()),
            blueprint::Value::Object("secret".into()),
        ] {
            assert_eq!(redacted_value(Some(&value)), "[文本已隐藏]");
        }
    }
}

#[cfg(test)]
mod retained_tests {
    use super::*;
    #[test]
    fn rebuilding_for_a_new_lease_rejects_previous_button_and_selection_ids() {
        let (_, old) = DebuggerView::new(&Theme::default());
        let (_, new) = DebuggerView::new(&Theme::default());
        for name in [
            "debug-pause",
            "debug-continue",
            "debug-into",
            "debug-over",
            "debug-out",
            "debug-breakpoint",
            "debug-breakpoint-toggle",
            "debug-breakpoint-remove",
            "debug-breakpoint-clear",
            "debug-breakpoint-previous",
            "debug-breakpoint-next",
            "debug-breakpoint-retry",
        ] {
            let action = UiAction::new(old.template.id(name).unwrap(), UiActionKind::Activated);
            assert!(old.intent(&action).is_some());
            assert_eq!(new.intent(&action), None);
        }
        let mut action = UiAction::new(
            old.template.id("debug-target").unwrap(),
            UiActionKind::SelectionChanged,
        );
        action.value = UiActionValue::Selection {
            index: 0,
            key: Some(eui::UiSelectionKey::Text("0".into())),
        };
        assert_eq!(old.intent(&action), Some(DebuggerIntent::Select(0)));
        assert_eq!(new.intent(&action), None);
        action.source = old.template.id("debug-breakpoint-list").unwrap();
        assert_eq!(
            old.intent(&action),
            Some(DebuggerIntent::SelectBreakpoint(0))
        );
        assert_eq!(new.intent(&action), None);
        action.value = UiActionValue::Selection {
            index: 0,
            key: None,
        };
        assert_eq!(old.intent(&action), None);
    }
}
