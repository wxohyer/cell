//! Retained private-debugger presentation. The Host owns all runtime leases.
pub use crate::debugger_inspection::{DebugInspectionModel, DebugValueRow};
use crate::debugger_inspection::{bounded_text, grouped_value_nodes, valid_selection};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Button, DeclarativeUi, Label, Select, SelectOption, Theme, TreeNode, TreeView, UiAction,
    UiActionKind, UiActionValue, WidgetRef,
};
thread_local! {static TEMPLATE:ParsedTemplate=ParsedTemplate::parse("blueprint","runtime-debugger",2,include_str!("../ui/debugger.eui.xml"),"").expect("debugger template");}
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
    SelectFrame(usize),
    SelectCausal(usize),
    SelectCaller,
    SelectWatchPin(usize),
    AddWatch,
    SelectWatch(usize),
    RemoveWatch,
    ToggleTrace,
    ClearTrace,
    SelectTrace(usize),
    SelectHistory(usize),
    InspectLive,
    RevealSource,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    pub inspection: DebugInspectionModel,
}
pub struct DebuggerView {
    template: TemplateInstance,
    presented: std::cell::RefCell<Option<DebuggerModel>>,
}
impl DebuggerView {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = TEMPLATE.with(|p| {
            p.instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("debugger build")
        });
        let root = template.take_root();
        (
            root,
            Self {
                template,
                presented: Default::default(),
            },
        )
    }
    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn intent(&self, action: &UiAction) -> Option<DebuggerIntent> {
        let intent = self.decode_intent(action);
        let local_selection_changed = action.kind == UiActionKind::SelectionChanged
            && [
                "debug-target",
                "debug-breakpoint-list",
                "debug-frame",
                "debug-watch-pin",
                "debug-watch-list",
                "debug-trace-list",
                "debug-history-list",
                "debug-causal-list",
            ]
            .into_iter()
            .any(|id| self.template.id(id) == Some(action.source));
        if intent.is_some() || local_selection_changed {
            // A selection may already have changed locally. Even a rejected
            // Host intent must restore the current authorized projection.
            self.presented.borrow_mut().take();
        }
        intent
    }

    fn decode_intent(&self, action: &UiAction) -> Option<DebuggerIntent> {
        for (id, intent) in [
            (
                "debug-frame",
                DebuggerIntent::SelectFrame as fn(usize) -> DebuggerIntent,
            ),
            ("debug-watch-pin", DebuggerIntent::SelectWatchPin),
            ("debug-watch-list", DebuggerIntent::SelectWatch),
            ("debug-trace-list", DebuggerIntent::SelectTrace),
            ("debug-history-list", DebuggerIntent::SelectHistory),
            ("debug-causal-list", DebuggerIntent::SelectCausal),
        ] {
            if Some(action.source) == self.template.id(id) {
                return if action.kind == UiActionKind::SelectionChanged {
                    match &action.value {
                        UiActionValue::Selection {
                            key: Some(eui::UiSelectionKey::Text(key)),
                            ..
                        } => key.parse::<usize>().ok().map(intent),
                        _ => None,
                    }
                } else {
                    None
                };
            }
        }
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
            && let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key)),
                ..
            } = &action.value
        {
            return key.parse().ok().map(DebuggerIntent::Select);
        }
        if action.kind != UiActionKind::Activated {
            return None;
        }
        [
            ("debug-watch-add", DebuggerIntent::AddWatch),
            ("debug-watch-remove", DebuggerIntent::RemoveWatch),
            ("debug-trace-toggle", DebuggerIntent::ToggleTrace),
            ("debug-trace-clear", DebuggerIntent::ClearTrace),
            ("debug-inspect-live", DebuggerIntent::InspectLive),
            ("debug-select-caller", DebuggerIntent::SelectCaller),
            ("debug-reveal-source", DebuggerIntent::RevealSource),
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
        if self.presented.borrow().as_ref() == Some(model) {
            return;
        }
        // This cache is presentation only. Runtime authorization and source
        // retirement remain the Host's responsibility before calling sync.
        *self.presented.borrow_mut() = Some(model.clone());
        self.sync_inspection(ui, &model.inspection);
        let scene = ui.runtime_mut().scene_mut();
        for (id, text) in [
            ("debug-run", &model.run),
            ("debug-status", &model.status),
            ("debug-breakpoint-summary", &model.breakpoints.summary),
        ] {
            scene.with_widget_mut_preserving_structure(self.template.id(id).unwrap(), |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(bounded_text(text, 240, 3).0);
            });
        }
        scene.with_widget_mut(self.template.id("debug-target").unwrap(), |w| {
            let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
            let options: Vec<SelectOption> = model
                .targets
                .iter()
                .enumerate()
                .map(|(i, s)| SelectOption::new(i.to_string(), bounded_text(s, 64, 1).0))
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
                .map(|(index, text)| {
                    SelectOption::new(index.to_string(), bounded_text(text, 64, 1).0)
                })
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

    fn sync_inspection(&self, ui: &mut DeclarativeUi, model: &DebugInspectionModel) {
        let scene = ui.runtime_mut().scene_mut();
        let frame = valid_selection(model.selected_frame, model.frames.len());
        let pin = valid_selection(model.selected_pin, model.pin_choices.len());
        let watch = valid_selection(model.selected_watch, model.watches.len());
        let trace = valid_selection(model.selected_trace, model.trace.len());
        let history = valid_selection(model.selected_history, model.history.len());
        let causal = valid_selection(model.selected_causal, model.causal.len());
        let mut truncated = model.truncated;
        for (id, items, selected, enabled) in [
            ("debug-frame", &model.frames, frame, model.can_inspect),
            (
                "debug-causal-list",
                &model.causal,
                causal,
                model.can_inspect,
            ),
            ("debug-watch-pin", &model.pin_choices, pin, model.can_watch),
            ("debug-watch-list", &model.watches, watch, model.can_inspect),
            ("debug-trace-list", &model.trace, trace, model.can_inspect),
            (
                "debug-history-list",
                &model.history,
                history,
                !model.history.is_empty(),
            ),
        ] {
            let options: Vec<SelectOption> = items
                .iter()
                .enumerate()
                .map(|(index, text)| {
                    let (text, clipped) = bounded_text(text, 64, 1);
                    truncated |= clipped;
                    SelectOption::new(index.to_string(), text)
                })
                .collect();
            scene.with_widget_mut(self.template.id(id).unwrap(), |widget| {
                let select = widget.as_any_mut().downcast_mut::<Select>().unwrap();
                if select.options() != options.as_slice() {
                    select.set_option_items(options);
                }
                select.set_selected(selected);
                select.set_enabled(enabled && !items.is_empty());
            });
        }
        let (frame_values, frame_clipped) = if frame.is_some() {
            grouped_value_nodes(&model.frame_values)
        } else {
            (
                vec![TreeNode::new("选择调用帧以查看参数与局部值。").with_key("empty")],
                false,
            )
        };
        let (instance_values, instance_clipped) = grouped_value_nodes(&model.instance_values);
        truncated |= frame_clipped || instance_clipped;
        for (id, roots) in [
            ("debug-frame-values", frame_values),
            ("debug-instance-values", instance_values),
        ] {
            scene.with_widget_mut(self.template.id(id).unwrap(), |widget| {
                sync_value_tree(
                    widget.as_any_mut().downcast_mut::<TreeView>().unwrap(),
                    roots,
                );
            });
        }
        let mut labels = Vec::new();
        for (id, text, empty) in [
            (
                "debug-watch-detail",
                if watch.is_some() {
                    model.watch_detail.as_str()
                } else {
                    ""
                },
                "选择监视项以查看值与状态。",
            ),
            (
                "debug-trace-detail",
                if trace.is_some() {
                    model.trace_detail.as_str()
                } else {
                    ""
                },
                "选择轨迹记录以查看位置与阶段。",
            ),
            ("debug-fault-detail", model.fault.as_str(), "无故障现场。"),
            (
                "debug-causal-detail",
                model.causal_detail.as_str(),
                "没有已捕获的公开调用来源。",
            ),
            (
                "debug-wait-detail",
                model.wait_detail.as_str(),
                "当前调用没有已安装的异步等待。",
            ),
        ] {
            let (text, clipped) = bounded_text(if text.is_empty() { empty } else { text }, 720, 12);
            truncated |= clipped;
            labels.push((id, text));
        }
        let (mut status, clipped) = bounded_text(&model.status, 160, 3);
        truncated |= clipped;
        if truncated {
            if !status.is_empty() {
                status.push('\n');
            }
            status.push_str("部分数据或文字已截断；显示范围有上限。");
        }
        if status.is_empty() {
            status = "选择实时调用或保留现场。值只读，文本由宿主脱敏。".into();
        }
        labels.push(("debug-inspection-status", status));
        for (id, text) in labels {
            scene.with_widget_mut_preserving_structure(self.template.id(id).unwrap(), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text);
            });
        }
        for (id, enabled) in [
            ("debug-watch-add", model.can_watch && pin.is_some()),
            ("debug-watch-remove", model.can_watch && watch.is_some()),
            ("debug-trace-toggle", model.can_record),
            (
                "debug-trace-clear",
                model.can_record && !model.trace.is_empty(),
            ),
            ("debug-inspect-live", model.can_inspect),
            (
                "debug-select-caller",
                model.can_select_caller && causal.is_some(),
            ),
            ("debug-reveal-source", model.can_inspect),
        ] {
            scene.with_widget_mut(self.template.id(id).unwrap(), |widget| {
                let button = widget.as_any_mut().downcast_mut::<Button>().unwrap();
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_enabled(enabled);
                if id == "debug-trace-toggle" {
                    button.set_label(if model.trace_enabled {
                        "停止记录"
                    } else {
                        "开始记录"
                    });
                }
            });
        }
    }
}
/// These keys and IDs identify view rows only. Keep local expansion/selection
/// during Host value refresh, and avoid replacing identical retained roots.
fn sync_value_tree(tree: &mut TreeView, mut roots: Vec<TreeNode>) {
    fn retain_state(next: &mut [TreeNode], previous: &[TreeNode]) -> bool {
        let mut changed = next.len() != previous.len();
        for (index, node) in next.iter_mut().enumerate() {
            if let Some(old) = previous.iter().find(|old| old.key == node.key) {
                node.id = old.id;
                node.expanded = old.expanded;
                changed |= previous.get(index).map(|old| old.key.as_str())
                    != Some(node.key.as_str())
                    || node.label != old.label
                    || node.secondary != old.secondary
                    || node.badge != old.badge;
                changed |= retain_state(&mut node.children, &old.children);
            } else {
                changed = true;
            }
        }
        changed
    }
    if retain_state(&mut roots, tree.roots()) {
        tree.set_roots(roots);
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
        Some(Bytes(_)) => "[字节数据已隐藏]".into(),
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

    #[test]
    fn bytes_debug_projection_never_reads_or_formats_payload() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let run = SystemIdGenerator.generate();
        let owner = blueprint::OwnerHandle {
            run,
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = blueprint::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let value = blueprint::Value::Bytes(issuer.input(owner, b"secret bytes body").unwrap());
        assert_eq!(redacted_value(Some(&value)), "[字节数据已隐藏]");
        assert!(!redacted_value(Some(&value)).contains("secret"));
        assert_eq!(issuer.stats().pins, 0);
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

#[cfg(test)]
mod inspection_tests {
    use super::*;

    #[test]
    fn inspection_controls_route_and_reject_every_retired_source() {
        let (_, old) = DebuggerView::new(&Theme::default());
        let (_, new) = DebuggerView::new(&Theme::default());
        for (name, expected) in [
            ("debug-watch-add", DebuggerIntent::AddWatch),
            ("debug-watch-remove", DebuggerIntent::RemoveWatch),
            ("debug-trace-toggle", DebuggerIntent::ToggleTrace),
            ("debug-trace-clear", DebuggerIntent::ClearTrace),
            ("debug-inspect-live", DebuggerIntent::InspectLive),
            ("debug-reveal-source", DebuggerIntent::RevealSource),
        ] {
            let action = UiAction::new(old.template.id(name).unwrap(), UiActionKind::Activated);
            assert_eq!(old.intent(&action), Some(expected));
            assert_eq!(new.intent(&action), None);
        }
        for (name, expected) in [
            ("debug-frame", DebuggerIntent::SelectFrame(2)),
            ("debug-watch-pin", DebuggerIntent::SelectWatchPin(2)),
            ("debug-watch-list", DebuggerIntent::SelectWatch(2)),
            ("debug-trace-list", DebuggerIntent::SelectTrace(2)),
            ("debug-history-list", DebuggerIntent::SelectHistory(2)),
        ] {
            let source = old.template.id(name).unwrap();
            let mut action = UiAction::new(source, UiActionKind::SelectionChanged);
            action.value = UiActionValue::Selection {
                index: 9,
                key: Some(eui::UiSelectionKey::Text("2".into())),
            };
            assert_eq!(old.intent(&action), Some(expected));
            assert_eq!(new.intent(&action), None);
            assert_eq!(
                old.intent(&UiAction::new(source, UiActionKind::Activated)),
                None
            );
            for key in [
                None,
                Some(""),
                Some("-1"),
                Some("not-an-index"),
                Some("999999999999999999999999999999"),
            ] {
                action.value = UiActionValue::Selection {
                    index: 0,
                    key: key.map(|key| eui::UiSelectionKey::Text(key.into())),
                };
                assert_eq!(old.intent(&action), None);
                assert_eq!(new.intent(&action), None);
            }
        }
    }

    fn fixture() -> (DeclarativeUi, DebuggerView) {
        let mut ui = DeclarativeUi::new_with_theme(
            "<VBox id=\"host\"/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            std::collections::BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let (root, view) = DebuggerView::new(&ui.theme());
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::VBox>()
                    .unwrap()
                    .add_child(root);
            })
            .unwrap();
        (ui, view)
    }

    #[test]
    fn unchanged_projection_reuses_mesh_but_changes_and_rejected_intents_refresh() {
        let (mut ui, view) = fixture();
        let mut model = DebuggerModel {
            run: "run".into(),
            targets: vec!["first".into(), "second".into()],
            selected: Some(0),
            ..Default::default()
        };
        let size = math::Vec2::new(360., 900.);
        view.sync(&mut ui, &model);
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
        }
        for _ in 0..8 {
            view.sync(&mut ui, &model);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
            assert!(!frame.mesh_changed);
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(frame.timings.base_mesh_reused);
        }
        model.status = "paused at a different node".into();
        view.sync(&mut ui, &model);
        assert_eq!(label(&ui, &view, "debug-status"), model.status);
        assert!(
            ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default())
                .mesh_changed
        );

        // EUI changes the local selection before the Host rejects the intent.
        let source = view.template.id("debug-target").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(source, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_selected(Some(1));
            });
        let action = UiAction::new(source, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("1".into())),
            },
        );
        assert_eq!(view.intent(&action), Some(DebuggerIntent::Select(1)));
        view.sync(&mut ui, &model);
        assert_eq!(
            ui.runtime().scene().with_widget(source, |widget| {
                widget.as_any().downcast_ref::<Select>().unwrap().selected()
            }),
            Some(Some(0))
        );
    }

    fn label(ui: &DeclarativeUi, view: &DebuggerView, name: &str) -> String {
        ui.runtime()
            .scene()
            .with_widget(view.template.id(name).unwrap(), |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }

    #[test]
    fn empty_and_dead_selection_disable_watch_changes_and_hide_stale_details() {
        let (mut ui, view) = fixture();
        let mut inspection = DebugInspectionModel {
            frames: vec!["frame".into()],
            selected_frame: Some(5),
            pin_choices: vec!["pin".into()],
            selected_pin: Some(5),
            watches: vec!["watch".into()],
            selected_watch: Some(5),
            trace: vec!["step".into()],
            selected_trace: Some(5),
            history: vec!["fault".into()],
            selected_history: Some(5),
            watch_detail: "stale watch".into(),
            trace_detail: "stale trace".into(),
            can_inspect: true,
            can_watch: true,
            can_record: true,
            ..Default::default()
        };
        view.sync_inspection(&mut ui, &inspection);
        for name in [
            "debug-frame",
            "debug-watch-pin",
            "debug-watch-list",
            "debug-trace-list",
            "debug-history-list",
        ] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget.as_any().downcast_ref::<Select>().unwrap().selected()
                    }),
                Some(None)
            );
        }
        for name in ["debug-watch-add", "debug-watch-remove"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(false)
            );
        }
        assert!(!label(&ui, &view, "debug-watch-detail").contains("stale"));
        assert!(!label(&ui, &view, "debug-trace-detail").contains("stale"));
        inspection.selected_pin = Some(0);
        inspection.selected_watch = Some(0);
        view.sync_inspection(&mut ui, &inspection);
        for name in ["debug-watch-add", "debug-watch-remove"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(true)
            );
        }
        view.sync_inspection(&mut ui, &DebugInspectionModel::default());
        assert!(!label(&ui, &view, "debug-watch-detail").contains("stale"));
    }

    #[test]
    fn inspection_values_are_read_only_host_projection_with_visible_truncation() {
        let (mut ui, view) = fixture();
        let inspection = DebugInspectionModel {
            frames: vec!["Main".into()],
            selected_frame: Some(0),
            frame_values: vec![DebugValueRow {
                group: "parameters".into(),
                name: "count".into(),
                type_name: "Int".into(),
                value: "7".into(),
                state: "ready".into(),
            }],
            instance_values: vec![DebugValueRow {
                group: "instance".into(),
                name: "message".into(),
                type_name: "Text".into(),
                value: "[redacted]".into(),
                state: "retained".into(),
            }],
            fault: "Host fault scene\n".repeat(100),
            can_inspect: true,
            trace_enabled: true,
            can_record: true,
            ..Default::default()
        };
        let before = inspection.clone();
        view.sync_inspection(&mut ui, &inspection);
        assert_eq!(inspection, before);
        for (name, expected_type, expected_value, expected_state) in [
            ("debug-frame-values", "Int", "值: 7", "ready"),
            (
                "debug-instance-values",
                "Text",
                "值: [redacted]",
                "retained",
            ),
        ] {
            ui.runtime()
                .scene()
                .with_widget(view.template.id(name).unwrap(), |widget| {
                    let tree = widget.as_any().downcast_ref::<TreeView>().unwrap();
                    let row = &tree.roots()[0].children[0];
                    assert_eq!(row.secondary.as_deref(), Some(expected_type));
                    assert_eq!(row.badge.as_deref(), Some(expected_state));
                    assert_eq!(row.children[1].label, expected_value);
                })
                .unwrap();
        }
        assert!(label(&ui, &view, "debug-inspection-status").contains("截断"));
        assert!(label(&ui, &view, "debug-fault-detail").chars().count() <= 723);
        for name in [
            "debug-frame-values",
            "debug-instance-values",
            "debug-watch-detail",
            "debug-trace-detail",
            "debug-fault-detail",
        ] {
            let source = view.template.id(name).unwrap();
            assert_eq!(
                view.intent(&UiAction::new(source, UiActionKind::Activated)),
                None
            );
            assert_eq!(
                view.intent(&UiAction::new(source, UiActionKind::ValueChanged)),
                None
            );
        }
        assert_eq!(
            ui.runtime().scene().with_widget(
                view.template.id("debug-trace-toggle").unwrap(),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Button>()
                        .unwrap()
                        .label()
                        .to_owned()
                }
            ),
            Some("停止记录".into())
        );
        let frame_values = view.template.id("debug-frame-values").unwrap();
        let row_id = ui
            .runtime()
            .scene()
            .with_widget(frame_values, |widget| {
                widget.as_any().downcast_ref::<TreeView>().unwrap().roots()[0].children[0].id
            })
            .unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(frame_values, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TreeView>()
                    .unwrap()
                    .roots_mut()[0]
                    .expanded = false;
            })
            .unwrap();
        let mut refreshed = inspection.clone();
        refreshed.frame_values[0].value = "8".into();
        view.sync_inspection(&mut ui, &refreshed);
        ui.runtime()
            .scene()
            .with_widget(frame_values, |widget| {
                let tree = widget.as_any().downcast_ref::<TreeView>().unwrap();
                assert!(!tree.roots()[0].expanded);
                assert_eq!(tree.roots()[0].children[0].id, row_id);
                assert_eq!(tree.roots()[0].children[0].children[1].label, "值: 8");
            })
            .unwrap();
    }

    #[test]
    fn retained_history_and_trace_controls_do_not_require_a_live_paused_frame() {
        let (mut ui, view) = fixture();
        let inspection = DebugInspectionModel {
            history: vec!["Completed / retained".into()],
            selected_history: Some(0),
            trace: vec!["last checkpoint".into()],
            selected_trace: Some(0),
            trace_detail: "retained trace".into(),
            fault: "retained fault".into(),
            can_inspect: true,
            can_record: true,
            can_watch: false,
            ..Default::default()
        };
        view.sync_inspection(&mut ui, &inspection);
        for name in ["debug-history-list", "debug-trace-list"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Select>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(true)
            );
        }
        for (name, enabled) in [
            ("debug-trace-toggle", true),
            ("debug-trace-clear", true),
            ("debug-watch-add", false),
            ("debug-watch-remove", false),
        ] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(enabled)
            );
        }
        assert_eq!(label(&ui, &view, "debug-trace-detail"), "retained trace");
        assert_eq!(label(&ui, &view, "debug-fault-detail"), "retained fault");
    }
}
