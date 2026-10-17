//! The retained mode selector confirms through the real typed author intent.
use super::tests::{control, fixture_for};
use super::*;
use blueprint_editor::function_library_contract::*;
use blueprint_editor::{
    BlueprintDefinition, BlueprintEditKind, BlueprintEditor, GraphData, GraphDefinition,
    GraphTarget, LibraryCatalogEntry, LibraryErrorMode, NodeId, NodeTemplate,
};
use cell_id::{IdGenerator, SystemIdGenerator};
use cell_semantics::SemanticValue;
use math::Vec2;
use std::sync::Arc;

struct Fixture {
    views: BlueprintViews,
    ui: DeclarativeUi,
    rows: BlueprintInspectorRows,
    definition: BlueprintDefinition,
    node: NodeId,
    context: BlueprintEditContext,
}

impl Fixture {
    fn new(kind: CallableKind, declares_error: bool) -> Self {
        Self::new_with_sync(kind, declares_error, false)
    }
    fn sync() -> Self {
        Self::new_with_sync(CallableKind::Function, true, true)
    }
    fn new_with_sync(kind: CallableKind, declares_error: bool, sync: bool) -> Self {
        let (views, ui, rows, _, _, context) = fixture_for(NodeTemplate::Boolean);
        let GraphTarget::Definition { definition, graph } = context.graph;
        let mut definition = BlueprintDefinition::new(definition);
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "main".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let mut library = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.inspector-errors".into(),
            namespace: SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: "业务错误测试库".into(),
            description: String::new(),
            types: vec![],
            functions: vec![CallableSpec {
                host_context: None,
                id: "sample".into(),
                version: "1.0.0".into(),
                name: "可失败计算".into(),
                category: "测试".into(),
                description: String::new(),
                effect: CallableEffect::Compute,
                call_kind: kind,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                inputs: vec![],
                parameters: vec![],
                outputs: vec![CallablePortSpec {
                    key: "result".into(),
                    name: "结果".into(),
                    value_type: ScalarType::String,
                    default: None,
                    constraints: ScalarConstraints::None,
                }],
                capabilities: vec![],
                errors: if declares_error {
                    vec![CallableErrorSpec {
                        code: "test.inspector-errors.range".into(),
                        name: "范围错误".into(),
                        description: "超出范围".into(),
                        retryable: false,
                    }]
                } else {
                    vec![]
                },
            }],
        };
        if sync {
            library.functions[0].inputs = vec![CallablePortSpec {
                key: "input".into(),
                name: "输入".into(),
                value_type: ScalarType::Number,
                default: Some(blueprint_editor::AuthorValue::Number(1.0)),
                constraints: ScalarConstraints::None,
            }];
            library.functions[0].outputs[0].value_type = ScalarType::Number;
        }
        let library = Arc::new(library);
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "sample".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: if sync {
                ImplementationRef::Wasm {
                    package_digest: format!("sha256:{}", "b".repeat(64)),
                    module_digest: format!("sha256:{}", "c".repeat(64)),
                    abi_version: 1,
                    profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
                    entry_key: 0,
                }
            } else {
                ImplementationRef::Builtin {
                    implementation_release: "test-v1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                }
            },
        };
        let node = blueprint_editor::function_library::create_call(
            &mut definition,
            graph,
            LibraryCatalogEntry {
                library,
                reference,
                package_source: None,
            },
            [10., 10.],
        )
        .unwrap();
        let mut f = Self {
            views,
            ui,
            rows,
            definition,
            node,
            context,
        };
        f.refresh(false, false);
        f
    }

    fn eligible() -> Self {
        Self::new(CallableKind::Task, true)
    }

    fn graph(&self) -> blueprint_editor::GraphId {
        let GraphTarget::Definition { graph, .. } = self.context.graph;
        graph
    }

    fn refresh(&mut self, readonly: bool, busy: bool) {
        let graph = Arc::new(
            BlueprintEditor::from_graph_data(self.definition.graph(self.graph()).unwrap()).unwrap(),
        );
        self.views
            .set_edit_context(Some(self.context), readonly, busy);
        self.views
            .sync_author_snapshot(graph, self.context, Some(self.node), String::new());
        self.views
            .set_author_metadata(Some(
                crate::inspector_metadata::BlueprintInspectorMetadata::new(
                    self.context,
                    Arc::new(self.definition.clone()),
                    vec![],
                )
                .unwrap(),
            ))
            .unwrap();
        self.views.set_selections(&[self.node], Some(self.node));
        self.rows.sync(&mut self.ui, &self.views).unwrap();
        self.ui
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(400., 600.), Default::default());
    }

    fn id(&mut self, name: &str) -> WidgetId {
        control(&mut self.rows, &Field::LibraryErrorMode.key(), name)
    }

    fn action(&mut self, id: WidgetId, kind: UiActionKind, value: UiActionValue) -> bool {
        self.rows.handle_action(
            &UiAction::new(id, kind).with_value(value),
            &self.views,
            &mut self.ui,
        )
    }

    fn choose(&mut self, mode: &str) {
        let snapshot = self.views.inspector_snapshot().unwrap();
        let key = snapshot
            .choices
            .iter()
            .find(|(f, _)| *f == Field::LibraryErrorMode)
            .unwrap()
            .1
            .iter()
            .find(|c| c.value == SemanticValue::Text(mode.into()))
            .unwrap()
            .key
            .clone();
        let id = self.id("blueprint-row-choice");
        self.action(
            id,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(key)),
            },
        );
    }

    fn activate(&mut self, name: &str) {
        let id = self.id(name);
        self.action(id, UiActionKind::Activated, UiActionValue::None);
    }

    fn notice(&mut self) -> String {
        let id = self.id("blueprint-error-mode-state");
        self.ui
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn mode_row_only_appears_for_declared_error_compute_tasks() {
    let f = Fixture::eligible();
    assert!(
        f.views
            .inspector_snapshot()
            .unwrap()
            .fields
            .iter()
            .any(|s| s.field == Field::LibraryErrorMode)
    );
    let mut readonly = Fixture::eligible();
    readonly.refresh(true, false);
    readonly.choose("capture_business");
    assert!(readonly.rows.error_mode_draft.is_none());
    assert!(readonly.views.take_edit_actions().is_empty());
    for f in [
        Fixture::new(CallableKind::Function, true),
        Fixture::new(CallableKind::Task, false),
    ] {
        assert!(
            !f.views
                .inspector_snapshot()
                .unwrap()
                .fields
                .iter()
                .any(|s| s.field == Field::LibraryErrorMode)
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn repeated_mode_selection_is_local_and_cancel_or_original_choice_makes_zero_commands() {
    let mut f = Fixture::eligible();
    let before = f.definition.clone();
    let select = f.id("blueprint-row-choice");
    for _ in 0..50 {
        f.choose("capture_business");
    }
    let title = control(&mut f.rows, &Field::Title.key(), "blueprint-row-text");
    assert!(
        f.ui.runtime()
            .scene()
            .with_widget(title, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .is_read_only())
            .unwrap(),
        "another field cannot start an unleased buffer while the mode Draft is active"
    );
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert!(f.views.take_edit_actions().is_empty());
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    assert_eq!(f.id("blueprint-row-choice"), select);
    assert_eq!(f.definition, before);
    f.activate("blueprint-error-mode-cancel");
    assert!(
        !f.ui
            .runtime()
            .scene()
            .with_widget(title, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .is_read_only())
            .unwrap()
    );
    assert!(!f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    f.choose("capture_business");
    f.choose("propagate");
    f.activate("blueprint-error-mode-confirm");
    assert!(f.views.take_edit_actions().is_empty());
    assert!(!f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert_eq!(f.definition, before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn explicit_confirm_queues_one_typed_intent_and_waits_for_author_handoff() {
    let mut f = Fixture::eligible();
    let before = f.definition.clone();
    f.choose("capture_business");
    f.activate("blueprint-error-mode-confirm");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, f.context);
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetLibraryErrorMode {
            node: f.node,
            mode: LibraryErrorMode::CaptureBusiness
        }
    );
    assert_eq!(
        f.definition, before,
        "the frontend does not mutate its author projection"
    );
    for _ in 0..4 {
        f.activate("blueprint-error-mode-confirm");
    }
    assert!(f.views.take_edit_actions().is_empty());
    assert!(!f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    f.views.move_submission_result(&actions[0], true);
    let graph = f.graph();
    blueprint_editor::function_library::set_error_mode(
        &mut f.definition,
        graph,
        f.node,
        LibraryErrorMode::CaptureBusiness,
    )
    .unwrap();
    f.context.document_revision += 1;
    f.refresh(false, false);
    assert!(f.rows.error_mode_draft.is_none());
    assert!(f.views.inspector_snapshot().unwrap().pending.is_none());
    assert!(f.views.take_edit_actions().is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn busy_and_revision_changes_retain_original_mode_draft_without_retargeting() {
    let mut cancelling = Fixture::eligible();
    let original = cancelling.definition.clone();
    cancelling.choose("capture_business");
    cancelling.views.set_edit_context(None, false, true);
    cancelling
        .rows
        .sync(&mut cancelling.ui, &cancelling.views)
        .unwrap();
    cancelling.activate("blueprint-error-mode-cancel");
    assert!(
        !cancelling
            .rows
            .has_unconfirmed_draft(cancelling.ui.runtime().scene()),
        "local cancellation must remain available during a temporarily missing command context"
    );
    assert!(cancelling.views.take_edit_actions().is_empty());
    assert_eq!(cancelling.definition, original);

    let mut f = Fixture::eligible();
    f.choose("capture_business");
    f.views.set_edit_context(None, false, true);
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    f.refresh(false, true);
    f.activate("blueprint-error-mode-confirm");
    assert!(f.views.take_edit_actions().is_empty());
    f.context.document_revision += 1;
    f.refresh(false, false);
    for _ in 0..3 {
        f.activate("blueprint-error-mode-confirm");
    }
    assert!(f.views.take_edit_actions().is_empty());
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert!(f.notice().contains("基线"));
    f.activate("blueprint-error-mode-cancel");
    f.choose("capture_business");
    f.activate("blueprint-error-mode-confirm");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, f.context);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn wired_error_output_refuses_propagation_with_the_formal_error_and_preserves_the_graph() {
    let mut f = Fixture::eligible();
    let graph_id = f.graph();
    blueprint_editor::function_library::set_error_mode(
        &mut f.definition,
        graph_id,
        f.node,
        LibraryErrorMode::CaptureBusiness,
    )
    .unwrap();
    let data = f.definition.graph(graph_id).unwrap();
    let call = data.nodes.iter().find(|n| n.id == f.node).unwrap();
    let error = blueprint_editor::library_error_port_id("code").unwrap();
    let index = call
        .dynamic_pins
        .iter()
        .position(|p| p.port == Some(error))
        .unwrap();
    let source_pin = call.pins[index];
    let mut editor = BlueprintEditor::from_graph_data(data).unwrap();
    let sink = editor.add_node(NodeTemplate::PrintString, Vec2::new(500., 100.));
    let mut data = editor.to_graph_data().unwrap();
    let target_pin = data.nodes.iter().find(|n| n.id == sink).unwrap().pins[1];
    data.connections.push(blueprint_editor::ConnectionData {
        from_node: f.node,
        from_pin: source_pin,
        to_node: sink,
        to_pin: target_pin,
    });
    f.definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == graph_id)
        .unwrap()
        .data = data;
    f.refresh(false, false);
    let before = f.definition.clone();
    let expected = blueprint_editor::function_library::set_error_mode(
        &mut before.clone(),
        graph_id,
        f.node,
        LibraryErrorMode::Propagate,
    )
    .unwrap_err()
    .to_string();
    f.choose("propagate");
    f.activate("blueprint-error-mode-confirm");
    assert_eq!(f.notice(), expected);
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    f.activate("blueprint-error-mode-cancel");
    assert_eq!(f.definition, before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_after_dispatch_preserves_the_original_pending_receipt() {
    let mut f = Fixture::eligible();
    f.choose("capture_business");
    f.activate("blueprint-error-mode-confirm");
    let action = f.views.take_edit_actions().remove(0);
    f.activate("blueprint-error-mode-cancel");
    assert!(f.rows.error_mode_draft.is_none());
    assert!(f.views.inspector_snapshot().unwrap().pending.is_some());
    assert!(f.views.take_edit_actions().is_empty());
    f.views.move_submission_result(&action, false);
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    assert!(f.views.inspector_snapshot().unwrap().pending.is_none());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn escape_mode_cancel_restores_the_same_selected_row_without_author_refresh() {
    let mut f = Fixture::eligible();
    let before = f.definition.clone();
    let select = f.id("blueprint-row-choice");
    let confirm = f.id("blueprint-error-mode-confirm");
    let cancel = f.id("blueprint-error-mode-cancel");
    let title = control(&mut f.rows, &Field::Title.key(), "blueprint-row-text");
    let original =
        f.ui.runtime()
            .scene()
            .with_widget(select, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .unwrap()
                    .to_owned()
            })
            .unwrap();
    f.choose("capture_business");
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert_ne!(
        f.ui.runtime()
            .scene()
            .with_widget(select, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .unwrap()
                    .to_owned()
            })
            .unwrap(),
        original
    );
    for id in [confirm, cancel] {
        assert!(
            f.ui.runtime()
                .scene()
                .with_widget(id, |widget| widget.is_enabled())
                .unwrap()
        );
    }
    // This is the public cancellation entry called by App's Escape route.
    // Do not refresh the author snapshot, change selection, or manually sync.
    assert!(f.rows.cancel_focused_draft(&mut f.ui, &f.views));
    assert!(!f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert_eq!(f.definition, before);
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.id("blueprint-row-choice"), select);
    assert_eq!(f.id("blueprint-error-mode-confirm"), confirm);
    assert_eq!(f.id("blueprint-error-mode-cancel"), cancel);
    assert_eq!(
        f.ui.runtime()
            .scene()
            .with_widget(select, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .unwrap()
                    .to_owned()
            })
            .unwrap(),
        original,
        "Escape must restore the visible author mode in the retained row"
    );
    for id in [confirm, cancel] {
        assert!(
            !f.ui
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.is_enabled())
                .unwrap(),
            "cleared Draft must disable its actions without reselection"
        );
    }
    assert!(
        !f.ui
            .runtime()
            .scene()
            .with_widget(title, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .is_read_only()
            })
            .unwrap(),
        "other fields must unlock with the cleared Draft"
    );
    assert!(f.notice().contains("仅捕获已声明业务错误"));
    assert!(!f.rows.cancel_focused_draft(&mut f.ui, &f.views));
    assert!(f.views.take_edit_actions().is_empty());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn mode_controls_accept_semantics_keyboard_and_pointer_activation_exactly_once() {
    fn deliver(f: &mut Fixture, frame: eui::UiFrame) {
        for action in frame.actions {
            f.rows.handle_action(&action, &f.views, &mut f.ui);
        }
    }
    fn activate(f: &mut Fixture, id: WidgetId, route: u8) {
        let size = Vec2::new(400., 600.);
        let _ = f.ui.runtime_mut().update(size);
        let frame = match route {
            0 => {
                f.ui.runtime_mut()
                    .perform_semantics_action(eui::SemanticsActionRequest {
                        target: id,
                        action: eui::SemanticsAction::Activate,
                    });
                f.ui.runtime_mut().update(size)
            }
            1 => {
                f.ui.runtime_mut().focus_widget(id);
                let frame = f.ui.runtime_mut().update(size);
                deliver(f, frame);
                let mut input = input::UiInputCollector::default();
                input.key_input(input::UiInputKey::Enter, true, false);
                f.ui.runtime_mut()
                    .update_with_input(size, &input.next_frame_with_delta(None, 0.))
            }
            2 => {
                let bounds =
                    f.ui.runtime()
                        .scene()
                        .with_widget(id, |widget| widget.bounds())
                        .unwrap();
                let mut input = input::UiInputCollector::default();
                input.pointer_moved((bounds.min + bounds.max) * 0.5);
                input.primary_pressed();
                let down =
                    f.ui.runtime_mut()
                        .update_with_input(size, &input.next_frame_with_delta(None, 0.));
                assert!(
                    down.actions
                        .iter()
                        .any(|a| a.source == id && a.kind == UiActionKind::Pressed)
                );
                deliver(f, down);
                assert!(
                    f.views.take_edit_actions().is_empty(),
                    "pointer-down is not activation"
                );
                assert!(
                    f.rows.has_unconfirmed_draft(f.ui.runtime().scene()),
                    "pointer-down must not cancel the Draft"
                );
                input.primary_released();
                f.ui.runtime_mut()
                    .update_with_input(size, &input.next_frame_with_delta(None, 0.))
            }
            _ => unreachable!(),
        };
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == id && a.kind == UiActionKind::Activated)
                .count(),
            1,
            "actual EUI activation route {route}"
        );
        deliver(f, frame);
    }
    for route in 0..3 {
        let mut f = Fixture::eligible();
        let before = f.definition.clone();
        f.choose("capture_business");
        let cancel = f.id("blueprint-error-mode-cancel");
        activate(&mut f, cancel, route);
        assert!(
            !f.rows.has_unconfirmed_draft(f.ui.runtime().scene()),
            "cancel route {route}"
        );
        assert!(f.views.take_edit_actions().is_empty());
        assert_eq!(f.definition, before);
        f.choose("capture_business");
        let confirm = f.id("blueprint-error-mode-confirm");
        activate(&mut f, confirm, route);
        let actions = f.views.take_edit_actions();
        assert_eq!(actions.len(), 1, "confirm route {route} dispatches once");
        assert_eq!(actions[0].context, f.context);
        assert!(
            matches!(&actions[0].kind, BlueprintEditKind::SetLibraryErrorMode { node, mode: LibraryErrorMode::CaptureBusiness } if *node == f.node)
        );
        f.ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: confirm,
                action: eui::SemanticsAction::Activate,
            });
        let frame = f.ui.runtime_mut().update(Vec2::new(400., 600.));
        deliver(&mut f, frame);
        assert!(
            f.views.take_edit_actions().is_empty(),
            "pending confirmation cannot submit again"
        );
        assert_eq!(f.definition, before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bounded_semantics_guard_allows_own_mode_draft_and_blocks_foreign_or_submitted() {
    let mut f = Fixture::eligible();
    let select = f.id("blueprint-row-choice");
    assert!(!f.rows.semantics_target_blocked_by_draft(
        f.ui.runtime().scene(),
        Some(select),
        eui::SemanticsLimits::default()
    ));
    f.choose("capture_business");
    for name in [
        "blueprint-row-choice",
        "blueprint-error-mode-confirm",
        "blueprint-error-mode-cancel",
    ] {
        let target = f.id(name);
        assert!(!f.rows.semantics_target_blocked_by_draft(
            f.ui.runtime().scene(),
            Some(target),
            eui::SemanticsLimits::default()
        ));
    }
    assert!(f.rows.semantics_target_blocked_by_draft(
        f.ui.runtime().scene(),
        None,
        eui::SemanticsLimits::default()
    ));
    assert!(f.rows.semantics_target_blocked_by_draft(
        f.ui.runtime().scene(),
        Some(WidgetId::new_v4()),
        eui::SemanticsLimits::default()
    ));
    f.activate("blueprint-error-mode-confirm");
    assert!(f.rows.semantics_target_blocked_by_draft(
        f.ui.runtime().scene(),
        Some(select),
        eui::SemanticsLimits::default()
    ));
    assert_eq!(
        f.views.take_edit_actions().len(),
        1,
        "readonly guard must not consume a queued author intent"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn bounded_semantics_guard_obeys_the_callers_node_budget() {
    let mut f = Fixture::eligible();
    let target = f.id("blueprint-row-choice");
    let mut limits = eui::SemanticsLimits::default();
    limits.nodes = 0;
    assert!(
        f.rows
            .semantics_target_blocked_by_draft(f.ui.runtime().scene(), Some(target), limits)
    );
    assert!(
        f.rows
            .semantics_target_blocked_by_draft(f.ui.runtime().scene(), None, limits)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn m6d_sync_inspector_mode_draft_cancel_is_zero_and_confirm_is_one_original_intent() {
    let mut f = Fixture::sync();
    let before = f.definition.clone();
    f.choose("capture_business");
    assert!(f.rows.error_mode_draft.is_some());
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    f.activate("blueprint-error-mode-cancel");
    assert!(f.rows.error_mode_draft.is_none());
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    f.choose("capture_business");
    f.activate("blueprint-error-mode-confirm");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, f.context);
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetLibraryErrorMode {
            node: f.node,
            mode: LibraryErrorMode::CaptureBusiness,
        }
    );
    assert_eq!(f.definition, before);
    f.activate("blueprint-error-mode-confirm");
    assert!(f.views.take_edit_actions().is_empty());
    f.views.move_submission_result(&actions[0], true);
    let graph = f.graph();
    blueprint_editor::function_library::set_error_mode(
        &mut f.definition,
        graph,
        f.node,
        LibraryErrorMode::CaptureBusiness,
    )
    .unwrap();
    f.context.document_revision += 1;
    f.refresh(false, false);
    assert!(f.rows.error_mode_draft.is_none());
    assert!(f.views.take_edit_actions().is_empty());
    let node = f
        .definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == f.node)
        .unwrap();
    assert!(
        node.dynamic_pins
            .iter()
            .any(|pin| pin.id.as_ref() == "then")
    );
    assert!(
        node.dynamic_pins
            .iter()
            .any(|pin| pin.id.as_ref() == "failed")
    );
}
