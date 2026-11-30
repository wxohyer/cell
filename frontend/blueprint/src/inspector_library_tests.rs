//! 保留式 EUI 控件必须让库输入编辑沿用同一作者队列。
use super::tests::{control, fixture_for};
use super::*;
use blueprint_editor::function_library_contract::*;
use blueprint_editor::{
    BlueprintDefinition, BlueprintEditKind, BlueprintEditor, GraphData, GraphDefinition,
    GraphTarget, LibraryCatalogEntry, NodeId, NodeProperty, NodeTemplate,
};
use cell_id::{IdGenerator, SystemIdGenerator};
use cell_semantics::SemanticValue;
use math::Vec2;
use std::sync::Arc;

/// 标量库字段属性测试夹具，提供真实保留控件及输入/参数的作者字段身份。
struct Fixture {
    views: BlueprintViews,
    ui: DeclarativeUi,
    rows: BlueprintNodeInspector,
    definition: BlueprintDefinition,
    node: NodeId,
    context: BlueprintEditContext,
    number: Field,
    boolean: Field,
    parameter: Field,
}

impl Fixture {
    fn new() -> Self {
        let (views, ui, rows, _, _, context) = fixture_for(NodeTemplate::Boolean);
        let GraphTarget::Definition { definition, graph } = context.graph;
        let mut definition = BlueprintDefinition::new(definition);
        definition.graphs.push(GraphDefinition {
            id: graph,
            name: "main".into(),
            locals: vec![],
            data: GraphData::default(),
        });
        let library = Arc::new(LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "org.cell.inspector-test".into(),
            namespace: SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: "测试函数库".into(),
            description: String::new(),
            types: Vec::new(),
            functions: vec![CallableSpec {
                host_context: None,
                id: "sample".into(),
                version: "1.0.0".into(),
                name: "计算".into(),
                category: "测试".into(),
                description: String::new(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Function,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                inputs: vec![
                    CallablePortSpec {
                        key: "amount".into(),
                        name: "数值".into(),
                        value_type: ScalarType::Number,
                        default: Some(blueprint_editor::AuthorValue::Number(0.5)),
                        constraints: ScalarConstraints::Number {
                            min: Some(0.0),
                            max: Some(1.0),
                        },
                    },
                    CallablePortSpec {
                        key: "condition".into(),
                        name: "条件".into(),
                        value_type: ScalarType::Boolean,
                        default: None,
                        constraints: ScalarConstraints::None,
                    },
                ],
                parameters: vec![CallableParameterSpec {
                    key: "caption".into(),
                    name: "说明".into(),
                    value_type: ScalarType::String,
                    default: Some(blueprint_editor::AuthorValue::String("初始".into())),
                    constraints: ScalarConstraints::String { max_bytes: 16 },
                }],
                outputs: vec![],
                capabilities: vec![],
                errors: vec![],
            }],
        });
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "sample".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test-v1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let number = Field::LibraryInput(
            derive_port_id(
                library.namespace,
                "sample",
                CallablePortRole::Input,
                "amount",
            )
            .unwrap(),
        );
        let boolean = Field::LibraryInput(
            derive_port_id(
                library.namespace,
                "sample",
                CallablePortRole::Input,
                "condition",
            )
            .unwrap(),
        );
        let parameter = Field::LibraryParameter(
            derive_parameter_id(library.namespace, "sample", "caption").unwrap(),
        );
        let node = blueprint_editor::function_library::create_call(
            &mut definition,
            graph,
            LibraryCatalogEntry {
                library,
                reference,
                package_source: None,
            },
            [10.0, 10.0],
        )
        .unwrap();
        let mut fixture = Self {
            views,
            ui,
            rows,
            definition,
            node,
            context,
            number,
            boolean,
            parameter,
        };
        fixture.refresh(false);
        fixture
    }

    fn refresh(&mut self, read_only: bool) {
        let GraphTarget::Definition { graph, .. } = self.context.graph;
        let projection = Arc::new(
            BlueprintEditor::from_graph_data(self.definition.graph(graph).unwrap()).unwrap(),
        );
        self.views
            .set_edit_context(Some(self.context), read_only, false);
        self.views
            .sync_author_snapshot(projection, self.context, Some(self.node), String::new());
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
            .update(Vec2::new(400.0, 600.0), Default::default());
    }

    fn set_number_override(&mut self) -> WidgetId {
        let Field::LibraryInput(port) = self.number else {
            unreachable!()
        };
        let NodeProperty::LibraryCall(property) =
            &mut self.definition.graphs[0].data.nodes[0].property
        else {
            unreachable!()
        };
        property
            .input_overrides
            .insert(port, blueprint_editor::AuthorValue::Number(0.9));
        self.refresh(false);
        control(&mut self.rows, &self.number.key(), "blueprint-row-reset")
    }

    fn text(&mut self, field: Field) -> WidgetId {
        control(&mut self.rows, &field.key(), "blueprint-row-text")
    }

    fn action(&mut self, id: WidgetId, kind: UiActionKind, value: UiActionValue) {
        self.rows.handle_action(
            &UiAction::new(id, kind).with_value(value),
            &self.views,
            &mut self.ui,
        );
    }

    fn edit(&mut self, id: WidgetId, value: &str) {
        self.ui.runtime_mut().scene_mut().request_focus(id);
        self.ui
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(400.0, 600.0), Default::default());
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text(value);
            });
        self.action(
            id,
            UiActionKind::ValueChanged,
            UiActionValue::Text(value.into()),
        );
    }

    fn submit(&mut self, id: WidgetId, value: &str) {
        self.action(
            id,
            UiActionKind::Submitted,
            UiActionValue::Text(value.into()),
        );
    }

    fn author(&self) -> &blueprint_editor::NodeData {
        let GraphTarget::Definition { graph, .. } = self.context.graph;
        self.definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.id == self.node)
            .unwrap()
    }
}

#[test]
fn library_text_draft_validates_then_emits_one_exact_field_intent() {
    let mut f = Fixture::new();
    let original = f.author().clone();
    let input = f.text(f.number);
    for _ in 0..100 {
        f.edit(input, "0.75");
    }
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert!(f.views.take_edit_actions().is_empty());
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    assert_eq!(
        f.text(f.number),
        input,
        "ordinary sync must retain the actual TextInput"
    );
    f.submit(input, "1.5");
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.author(), &original);
    f.submit(input, "0.75");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let Field::LibraryInput(port) = f.number else {
        unreachable!()
    };
    assert_eq!(actions[0].context, f.context);
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                port.to_string(),
                SemanticValue::Number(0.75)
            ),
        }
    );
    f.submit(input, "0.8");
    assert!(
        f.views.take_edit_actions().is_empty(),
        "pending receipt cannot be overtaken"
    );
    assert_eq!(
        f.author(),
        &original,
        "Inspector never mutates the projected author node or Pins"
    );
}

#[test]
fn missing_boolean_is_not_synthesized_and_parameter_text_uses_a_distinct_field_identity() {
    let mut f = Fixture::new();
    let snapshot = f.views.inspector_snapshot().unwrap();
    let boolean = snapshot
        .fields
        .iter()
        .find(|spec| spec.field == f.boolean)
        .unwrap();
    assert_eq!(boolean.value, "");
    assert_eq!(boolean.editor, FieldEditorKind::Text);
    let input = f.text(f.boolean);
    f.submit(input, "");
    assert!(f.views.take_edit_actions().is_empty());
    f.submit(input, "false");
    let actions = f.views.take_edit_actions();
    let Field::LibraryInput(port) = f.boolean else {
        unreachable!()
    };
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                port.to_string(),
                SemanticValue::Bool(false)
            )
        }
    );

    let mut f = Fixture::new();
    let input = f.text(f.parameter);
    f.edit(input, "说明");
    f.submit(input, "说明");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let Field::LibraryParameter(field) = f.parameter else {
        unreachable!()
    };
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_parameter".into(),
            value: blueprint_editor::function_library::override_value(
                field.to_string(),
                SemanticValue::Text("说明".into())
            )
        }
    );
}

#[test]
fn rejected_library_draft_never_rebases_on_a_second_submit_and_cancel_retires_it() {
    let mut f = Fixture::new();
    let input = f.text(f.number);
    f.edit(input, "0.75");
    f.context.document_revision += 1;
    f.context.project_revision = cell_project::ProjectRevision::new(2);
    f.refresh(false);
    assert_eq!(f.text(f.number), input);
    for _ in 0..2 {
        f.submit(input, "0.75");
        assert!(
            f.views.take_edit_actions().is_empty(),
            "retry must preserve the original draft revision"
        );
    }
    assert!(f.rows.cancel_focused_draft(&mut f.ui, &f.views));
    assert!(!f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    f.edit(input, "0.8");
    f.submit(input, "0.8");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, f.context);
}

#[test]
fn real_missing_boolean_text_input_commits_false_only_on_enter() {
    let mut f = Fixture::new();
    let input = f.text(f.boolean);
    f.ui.runtime_mut().scene_mut().request_focus(input);
    f.ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400.0, 600.0), Default::default());
    let frame = f.ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(400.0, 600.0),
        Default::default(),
        eui::UiEventKind::Text(eui::UiTextEvent {
            text: "false".into(),
        }),
    );
    for action in &frame.actions {
        f.rows.handle_action(action, &f.views, &mut f.ui);
    }
    assert!(f.views.take_edit_actions().is_empty());
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    let frame = f.ui.runtime_mut().scene_mut().update_with_event(
        Vec2::new(400.0, 600.0),
        Default::default(),
        eui::UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Enter,
            repeat_count: 1,
            modifiers: Default::default(),
        }),
    );
    for action in &frame.actions {
        f.rows.handle_action(action, &f.views, &mut f.ui);
    }
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let Field::LibraryInput(port) = f.boolean else {
        unreachable!()
    };
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                port.to_string(),
                SemanticValue::Bool(false)
            )
        }
    );
    let NodeProperty::LibraryCall(property) = &f.author().property else {
        unreachable!()
    };
    assert!(property.input_overrides.is_empty());
}

#[test]
fn real_reset_button_removes_only_the_override_and_readonly_rejects_delayed_input() {
    let mut f = Fixture::new();
    let Field::LibraryInput(port) = f.number else {
        unreachable!()
    };
    let reset = f.set_number_override();
    let label = control(&mut f.rows, &f.number.key(), "blueprint-row-label");
    let input = f.text(f.number);
    let label_rect =
        f.ui.runtime()
            .scene()
            .with_widget(label, |widget| widget.bounds())
            .unwrap();
    let input_rect =
        f.ui.runtime()
            .scene()
            .with_widget(input, |widget| widget.bounds())
            .unwrap();
    assert!(
        label_rect.max.y <= input_rect.min.y,
        "constraints must not overlap the editable value"
    );
    let rect =
        f.ui.runtime()
            .scene()
            .with_widget(reset, |widget| widget.bounds())
            .unwrap();
    let point = (rect.min + rect.max) * 0.5;
    // A pointer press must neither commit the focused text through blur nor reset its override.
    f.edit(input, "0.8");
    let outside = Vec2::new(rect.min.x - 4., point.y);
    for (position, down, edge) in [
        (point, true, UiActionKind::Pressed),
        (outside, false, UiActionKind::Released),
        (point, true, UiActionKind::Pressed),
        (point, false, UiActionKind::Activated),
    ] {
        let frame = f.ui.runtime_mut().scene_mut().update(
            Vec2::new(400.0, 600.0),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: down,
                    released: !down,
                }),
                pointer_pressed: down,
                ..Default::default()
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|a| a.source == reset && a.kind == edge)
        );
        for action in &frame.actions {
            f.rows.handle_action(action, &f.views, &mut f.ui);
        }
        if edge != UiActionKind::Activated {
            assert!(f.views.take_edit_actions().is_empty());
            assert_eq!(f.ui.runtime().scene().focused_widget(), Some(input));
            assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
        }
    }
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                port.to_string(),
                SemanticValue::Null
            )
        }
    );
    let NodeProperty::LibraryCall(property) = &f.author().property else {
        unreachable!()
    };
    assert_eq!(
        property.input_overrides.get(&port),
        Some(&blueprint_editor::AuthorValue::Number(0.9))
    );
    f.refresh(true);
    f.action(reset, UiActionKind::Activated, UiActionValue::None);
    let input = f.text(f.number);
    f.submit(input, "0.7");
    assert!(f.views.take_edit_actions().is_empty());
}

#[test]
fn space_release_and_assistive_activation_reset_the_same_scalar_override_once() {
    for assistive in [false, true] {
        let mut f = Fixture::new();
        let reset = f.set_number_override();
        let size = Vec2::new(400., 600.);
        assert!(
            f.ui.runtime()
                .scene()
                .navigation_focus_order()
                .contains(&reset)
        );
        let activated = if assistive {
            f.ui.runtime_mut()
                .perform_semantics_action(eui::SemanticsActionRequest {
                    target: reset,
                    action: eui::SemanticsAction::Activate,
                });
            f.ui.runtime_mut().update(size)
        } else {
            f.ui.runtime_mut().focus_widget(reset);
            f.ui.runtime_mut().update(size);
            let mut input = input::UiInputCollector::default();
            input.key_input(input::UiInputKey::Space, true, false);
            let down =
                f.ui.runtime_mut()
                    .update_with_input(size, &input.next_frame_with_delta(None, 0.));
            assert!(
                down.actions
                    .iter()
                    .any(|a| a.source == reset && a.kind == UiActionKind::Pressed)
            );
            for action in &down.actions {
                f.rows.handle_action(action, &f.views, &mut f.ui);
            }
            assert!(f.views.take_edit_actions().is_empty());
            input.key_input(input::UiInputKey::Space, false, false);
            f.ui.runtime_mut()
                .update_with_input(size, &input.next_frame_with_delta(None, 0.))
        };
        assert!(
            activated
                .actions
                .iter()
                .any(|a| a.source == reset && a.kind == UiActionKind::Activated)
        );
        for action in &activated.actions {
            f.rows.handle_action(action, &f.views, &mut f.ui);
        }
        let edits = f.views.take_edit_actions();
        let Field::LibraryInput(port) = f.number else {
            unreachable!()
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(
            edits[0].kind,
            BlueprintEditKind::SetProperty {
                node: f.node,
                name: "blueprint.library_input".into(),
                value: blueprint_editor::function_library::override_value(
                    port.to_string(),
                    SemanticValue::Null
                ),
            }
        );
    }
}

#[test]
fn connected_input_displays_its_fallback_without_changing_the_connection_or_pin_inventory() {
    let mut f = Fixture::new();
    let mut graph = BlueprintEditor::from_graph_data(&f.definition.graphs[0].data).unwrap();
    let source = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
    graph.connect(source, 0, f.node, 0).unwrap();
    f.definition.graphs[0].data = graph.to_graph_data().unwrap();
    let original = f.definition.graphs[0].data.clone();
    f.refresh(false);
    let snapshot = f.views.inspector_snapshot().unwrap();
    let row = snapshot
        .fields
        .iter()
        .find(|field| field.field == f.number)
        .unwrap();
    assert!(row.label.contains("已连线"));
    assert_eq!(row.value, "0.5");
    assert_eq!(row.editor, FieldEditorKind::Decimal);
    let input = f.text(f.number);
    f.submit(input, "0.8");
    assert_eq!(f.views.take_edit_actions().len(), 1);
    assert_eq!(f.definition.graphs[0].data, original);
}

#[test]
fn animator_reference_choices_retire_changed_host_metadata_and_emit_one_real_select_intent() {
    use blueprint_editor::inspector_schema::LibraryBindingContext;
    use blueprint_editor::{BindingDeclaration, BindingKind};
    use cell_id::IdGeneratorExt;
    use std::collections::BTreeMap;
    let mut f = Fixture::new();
    let graph = match f.context.graph {
        GraphTarget::Definition { graph, .. } => graph,
    };
    let mut library = f.definition.library_imports[0].library.clone();
    let callable = &mut library.functions[0];
    callable.effect = CallableEffect::Write;
    callable.determinism = CallableDeterminism::Unspecified;
    callable.host_context = Some(HostContextSpec::BoundObject {
        object_kind: HostContextObjectKind::Animator,
    });
    callable.capabilities = vec!["animator.seek".into()];
    callable
        .inputs
        .retain(|input| input.value_type == ScalarType::Number);
    callable.outputs.clear();
    callable.parameters.clear();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: library.identity(),
            function_id: "sample".into(),
            contract_version: "1.0.0".into(),
            contract_digest: format!("sha256:{}", "a".repeat(64)),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "test-v1".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    f.definition.library_imports.clear();
    f.definition
        .graphs
        .iter_mut()
        .find(|value| value.id == graph)
        .unwrap()
        .data = GraphData::default();
    let first = SystemIdGenerator.generate();
    let second = SystemIdGenerator.generate();
    let entity = SystemIdGenerator.generate();
    f.definition.bindings = vec![
        (first, "First Animator"),
        (second, "Second Animator"),
        (entity, "Entity"),
    ]
    .into_iter()
    .map(|(id, name)| BindingDeclaration {
        id,
        name: name.into(),
        kind: BindingKind::LocalTarget,
    })
    .collect();
    f.node = blueprint_editor::function_library::create_call(
        &mut f.definition,
        graph,
        LibraryCatalogEntry {
            library: Arc::new(library),
            reference,
            package_source: None,
        },
        [10., 10.],
    )
    .unwrap();
    f.refresh(false);
    let before = f.definition.clone();
    let metadata = |bindings| {
        crate::inspector_metadata::BlueprintInspectorMetadata::new(
            f.context,
            Arc::new(before.clone()),
            vec![],
        )
        .unwrap()
        .with_library_bindings(Some(LibraryBindingContext {
            public_ui_imports: Default::default(),
            host_kind: blueprint_editor::LibraryHostKind::Scene,
            bindings,
        }))
        .unwrap()
    };
    let actor = blueprint::ObjectKind::Animator;
    let kinds = BTreeMap::from([
        (first, actor),
        (second, actor),
        (entity, blueprint::ObjectKind::Entity),
    ]);
    f.views
        .set_author_metadata(Some(metadata(kinds.clone())))
        .unwrap();
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    f.ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let choices = |views: &BlueprintViews| {
        views
            .inspector_snapshot()
            .unwrap()
            .choices
            .into_iter()
            .find(|(field, _)| *field == Field::LibraryContext)
            .unwrap()
            .1
    };
    let original = choices(&f.views);
    assert_eq!(
        original.len(),
        3,
        "only Null and the two actual Animator categories"
    );
    let old = original
        .iter()
        .find(|choice| choice.value == blueprint_editor::function_library::context_value(first))
        .unwrap()
        .key
        .clone();
    let mut changed = kinds.clone();
    changed.insert(first, blueprint::ObjectKind::Entity);
    f.views
        .set_author_metadata(Some(metadata(changed)))
        .unwrap();
    assert!(
        !f.views
            .submit_inspector_choice(f.context, f.node, Field::LibraryContext, old)
            .unwrap()
    );
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    f.views.set_author_metadata(Some(metadata(kinds))).unwrap();
    f.rows.sync(&mut f.ui, &f.views).unwrap();
    f.ui.runtime_mut()
        .scene_mut()
        .update(Vec2::new(400., 600.), Default::default());
    let fresh = choices(&f.views)
        .into_iter()
        .find(|choice| choice.value == blueprint_editor::function_library::context_value(second))
        .unwrap();
    let target = control(
        &mut f.rows,
        &Field::LibraryContext.key(),
        "blueprint-row-choice",
    );
    f.ui.runtime_mut()
        .perform_semantics_action(eui::SemanticsActionRequest {
            target,
            action: eui::SemanticsAction::SetValue(fresh.key),
        });
    let frame = f.ui.runtime_mut().update(Vec2::new(400., 600.));
    for action in frame.actions {
        f.rows.handle_action(&action, &f.views, &mut f.ui);
    }
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].context, f.context);
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_context".into(),
            value: blueprint_editor::function_library::context_value(second)
        }
    );
    assert_eq!(
        f.definition, before,
        "Frontend emits the original command intent, never owns accepted author state"
    );
}
