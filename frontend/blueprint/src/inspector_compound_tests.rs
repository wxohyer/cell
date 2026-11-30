//! 复合库值复用保留式属性面板与既有作者队列；描述符有意不代表已安装的可执行实现。
use super::tests::{control, fixture_for};
use super::*;
use crate::blueprint_actions::{BlueprintAppliedReceipt, BlueprintEditAction};
use crate::library_type_test_support::LibraryTypes;
use blueprint_editor::function_library_contract::*;
use blueprint_editor::{
    AuthorValue, BlueprintDefinition, BlueprintEditKind, BlueprintEditor, FieldId, GraphData,
    GraphDefinition, GraphTarget, LibraryCatalogEntry, NodeId, NodeProperty, NodeTemplate, PinType,
    TypeDeclaration, TypeDeclarationKind, TypeId,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::SemanticValue;
use math::Vec2;
use std::sync::Arc;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

/// 复合库值属性测试夹具，组合真实声明、保留行和嵌套字段身份。
struct Fixture {
    views: BlueprintViews,
    ui: DeclarativeUi,
    rows: BlueprintNodeInspector,
    definition: BlueprintDefinition,
    node: NodeId,
    context: BlueprintEditContext,
    input: Field,
    parameter: Field,
    types: LibraryTypes,
    gain: FieldId,
    color: FieldId,
    vector: FieldId,
    choice: TypeId,
    choose_first: blueprint_editor::VariantId,
    choose_second: blueprint_editor::VariantId,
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
        let types = LibraryTypes::new(84_100_000);
        let mut ids = SequenceIdGenerator::new(84_200_000);
        let gain = ids.generate();
        let color = ids.generate();
        let vector = ids.generate();
        let choice = ids.generate();
        let choose_first = ids.generate();
        let choose_second = ids.generate();
        let mut library = types.library.library.clone();
        let TypeDeclarationKind::Struct { fields } = &mut library.types[0].body else {
            panic!("actual fixture root must remain a Record")
        };
        for (id, name, data_type, numeric) in [
            (
                gain,
                "gain",
                PinType::Number,
                Some(blueprint_editor::NumericContract {
                    value_type: ScalarType::Number32,
                    constraints: ScalarConstraints::Number {
                        min: Some(-1.),
                        max: Some(2.),
                    },
                }),
            ),
            (color, "color", PinType::Color, None),
            (vector, "vector", PinType::Vector, None),
        ] {
            fields.push(blueprint_editor::StructFieldDeclaration {
                id,
                name: name.into(),
                data_type,
                numeric,
            });
        }
        library.types.push(TypeDeclaration {
            id: choice,
            name: "ParameterOnlyChoice".into(),
            body: TypeDeclarationKind::Enum {
                variants: vec![
                    blueprint_editor::EnumVariantDeclaration {
                        id: choose_first,
                        name: "Keep".into(),
                    },
                    blueprint_editor::EnumVariantDeclaration {
                        id: choose_second,
                        name: "Replace".into(),
                    },
                ],
            },
        });
        // 从真实声明生成完整本地默认值，再通过生产元数据路径限定到新调用的真实导入。
        let default = crate::slot_inspector::default_value(
            &crate::slot_inspector::SlotTypes {
                local: library.types.clone(),
                ..Default::default()
            },
            PinType::NamedType(types.root),
            0,
        )
        .unwrap();
        let callable = &mut library.functions[0];
        callable.inputs = vec![CallablePortSpec {
            key: "envelope".into(),
            name: "Envelope".into(),
            value_type: ScalarType::Named(types.root),
            default: Some(default),
            constraints: ScalarConstraints::None,
        }];
        callable.parameters = vec![CallableParameterSpec {
            key: "policy".into(),
            name: "Policy".into(),
            value_type: ScalarType::Named(choice),
            default: None,
            constraints: ScalarConstraints::None,
        }];
        let function_id = callable.id.clone();
        library.validate(Default::default()).unwrap();
        let input = Field::LibraryInput(
            derive_port_id(
                library.namespace,
                &function_id,
                CallablePortRole::Input,
                "envelope",
            )
            .unwrap(),
        );
        let parameter = Field::LibraryParameter(
            derive_parameter_id(library.namespace, &function_id, "policy").unwrap(),
        );
        let mut reference = types.library.callables[0].clone();
        reference.identity.library = library.identity();
        let node = blueprint_editor::function_library::create_call(
            &mut definition,
            graph,
            LibraryCatalogEntry {
                library: Arc::new(library),
                reference,
                package_source: None,
            },
            [10., 10.],
        )
        .unwrap();
        let mut result = Self {
            views,
            ui,
            rows,
            definition,
            node,
            context,
            input,
            parameter,
            types,
            gain,
            color,
            vector,
            choice,
            choose_first,
            choose_second,
        };
        result.refresh();
        result
    }

    fn refresh(&mut self) {
        let GraphTarget::Definition { graph, .. } = self.context.graph;
        self.views
            .set_edit_context(Some(self.context), false, false);
        self.views.sync_author_snapshot(
            Arc::new(
                BlueprintEditor::from_graph_data(self.definition.graph(graph).unwrap()).unwrap(),
            ),
            self.context,
            Some(self.node),
            "author snapshot".into(),
        );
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
        self.sync();
    }

    fn sync(&mut self) {
        self.rows.sync(&mut self.ui, &self.views).unwrap();
        self.ui
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(500., 800.), Default::default());
    }

    fn action(&mut self, id: WidgetId, kind: UiActionKind, value: UiActionValue) {
        assert!(self.rows.handle_action(
            &UiAction::new(id, kind).with_value(value),
            &self.views,
            &mut self.ui,
        ));
        self.sync();
    }

    fn open(&mut self, field: Field) {
        assert_eq!(
            self.rows
                .current
                .iter()
                .find(|key| key.field == field.key())
                .unwrap()
                .variant,
            "library-value-v1"
        );
        let id = control(&mut self.rows, &field.key(), "blueprint-row-value");
        self.action(id, UiActionKind::Activated, UiActionValue::None);
        assert!(self.rows.library_value_draft.is_some());
    }

    fn form_control(&mut self, name: &str) -> WidgetId {
        self.rows
            .library_value_draft
            .as_mut()
            .unwrap()
            .form
            .output_mut()
            .id(name)
            .unwrap()
    }

    fn press(&mut self, name: &str) {
        let id = self.form_control(name);
        self.action(id, UiActionKind::Activated, UiActionValue::None);
    }

    fn select(&mut self, name: &str, label: &str) {
        let id = self.form_control(name);
        // 读取实际保留选项；顺序来自真实 schema，不复制 SlotInspector 的遍历实现。
        let (index, key) = self
            .ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .options()
                    .iter()
                    .enumerate()
                    .find(|(_, option)| option.label() == label)
                    .map(|(index, option)| (index, option.value().to_owned()))
                    .unwrap_or_else(|| panic!("missing actual {name} option {label}"))
            })
            .unwrap();
        self.action(
            id,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                index,
                key: Some(UiSelectionKey::Text(key)),
            },
        );
    }

    fn edit(&mut self, path: &str, text: &str) {
        self.select("slot-path", path);
        let id = self.form_control("slot-value");
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text(text);
            });
        self.action(
            id,
            UiActionKind::ValueChanged,
            UiActionValue::Text(text.into()),
        );
    }

    fn candidate(&self) -> AuthorValue {
        self.rows
            .library_value_draft
            .as_ref()
            .unwrap()
            .form
            .value_candidate()
            .unwrap()
    }

    fn ty(&self, type_id: TypeId) -> PinType {
        let NodeProperty::LibraryCall(call) = &self.definition.graphs[0].data.nodes[0].property
        else {
            panic!()
        };
        PinType::LibraryType {
            import: call
                .import
                .expect("create_call must bind a real library import"),
            type_id,
        }
    }

    fn expect_edit(&self, action: &BlueprintEditAction, field: Field, value: &AuthorValue) {
        let (name, id) = match field {
            Field::LibraryInput(id) => ("blueprint.library_input", id.to_string()),
            Field::LibraryParameter(id) => ("blueprint.library_parameter", id.to_string()),
            _ => panic!(),
        };
        assert_eq!(action.context, self.context);
        assert_eq!(
            action.kind,
            BlueprintEditKind::SetProperty {
                node: self.node,
                name: name.into(),
                value: blueprint_editor::function_library::override_value(
                    id,
                    blueprint_editor::function_library::library_author_semantic(value),
                ),
            },
            "compound confirmation must not dispatch a behavior.slot_* request",
        );
    }

    fn deliver(&mut self, action: &BlueprintEditAction) {
        let BlueprintEditKind::SetProperty { name, value, .. } = &action.kind else {
            panic!()
        };
        let mut property = self.definition.graphs[0].data.nodes[0].property.clone();
        blueprint_editor::function_library::apply_override(
            &self.definition,
            &mut property,
            name,
            value,
        )
        .unwrap();
        self.definition.graphs[0].data.nodes[0].property = property;
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn compound_controls_stage_nested_values_then_confirm_one_exact_normalized_input() {
    let mut f = Fixture::new();
    let before = f.definition.clone();
    let spec = f.views.inspector_snapshot().unwrap();
    assert_eq!(
        spec.fields
            .iter()
            .find(|spec| spec.field == f.input)
            .unwrap()
            .editor,
        FieldEditorKind::AuthorValue,
    );
    f.open(f.input);
    f.select("slot-path", "值.rows");
    f.press("slot-add");
    f.edit("值.rows[0].count", "12");
    f.select("slot-path", "值.rows[0].mode");
    f.select("slot-choice", "Open");
    f.edit("值.gain", "0.1");
    f.edit("值.color", "-0, 2.5, -3.25, 1");
    f.edit("值.vector", "-0, 4.25, -6.5");
    assert!(f.rows.has_unconfirmed_draft(f.ui.runtime().scene()));
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    let mut expected = f.candidate();
    let AuthorValue::Struct { ty, fields } = &mut expected else {
        panic!()
    };
    assert_eq!(*ty, f.ty(f.types.root));
    let AuthorValue::Array { ty, items } = &fields[&f.types.rows] else {
        panic!()
    };
    assert_eq!(*ty, f.ty(f.types.list));
    let AuthorValue::Struct { ty, fields: row } = &items[0] else {
        panic!()
    };
    assert_eq!(*ty, f.ty(f.types.row));
    assert_eq!(row[&f.types.count], AuthorValue::Integer(12));
    assert_eq!(
        row[&f.types.row_mode],
        AuthorValue::Enum {
            ty: f.ty(f.types.mode),
            variant: f.types.second,
        }
    );
    fields.insert(f.gain, AuthorValue::Number(f64::from(0.1_f32)));
    fields.insert(f.color, AuthorValue::Color([0., 2.5, -3.25, 1.]));
    fields.insert(f.vector, AuthorValue::Vector([0., 4.25, -6.5]));
    f.press("slot-apply");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    f.expect_edit(&actions[0], f.input, &expected);
    let draft = f.rows.library_value_draft.as_ref().unwrap();
    assert!(draft.dispatching);
    assert_eq!(draft.submitted.as_ref(), Some(&expected));
    let AuthorValue::Struct { fields, .. } = draft.submitted.as_ref().unwrap() else {
        panic!()
    };
    let AuthorValue::Color(color) = fields[&f.color] else {
        panic!()
    };
    let AuthorValue::Vector(vector) = fields[&f.vector] else {
        panic!()
    };
    assert_eq!(color[0].to_bits(), 0.0_f32.to_bits());
    assert_eq!(vector[0].to_bits(), 0.0_f64.to_bits());
    // 归一化候选保留到待处理回执；重复确认不能越过它，只读投影保持不变。
    f.press("slot-apply");
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn parameter_only_enum_suggestion_cancel_and_reset_never_synthesize_an_override() {
    let mut f = Fixture::new();
    let (_, value, _) = f
        .views
        .inspector_library_value_editor(f.context, f.node, f.parameter)
        .unwrap();
    assert!(value.is_none());
    f.open(f.parameter);
    assert_eq!(
        f.candidate(),
        AuthorValue::Enum {
            ty: f.ty(f.choice),
            variant: f.choose_first
        }
    );
    assert!(
        f.views.take_edit_actions().is_empty(),
        "opening a suggestion is not confirmation"
    );
    f.select("slot-choice", "Replace");
    f.press("slot-cancel");
    assert!(f.rows.library_value_draft.is_none());
    assert!(f.views.take_edit_actions().is_empty());
    assert!(
        !f.views
            .inspector_field_has_override(f.context, f.node, f.parameter)
    );
    f.open(f.parameter);
    f.select("slot-choice", "Replace");
    let expected = AuthorValue::Enum {
        ty: f.ty(f.choice),
        variant: f.choose_second,
    };
    f.press("slot-apply");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    f.expect_edit(&actions[0], f.parameter, &expected);
    f.deliver(&actions[0]);
    f.context.document_revision += 1;
    f.context.project_revision = cell_project::ProjectRevision::new(2);
    f.refresh();
    let reset = control(&mut f.rows, &f.parameter.key(), "blueprint-row-reset");
    // Route real keyboard events through the mounted Button rather than synthesizing a reset action.
    f.ui.runtime_mut().scene_mut().request_focus(reset);
    f.sync();
    assert_eq!(f.ui.runtime().scene().focused_widget(), Some(reset));
    for key in [eui::UiKey::Space, eui::UiKey::Escape, eui::UiKey::Enter] {
        let frame = f.ui.runtime_mut().scene_mut().update_with_event(
            Vec2::new(500., 800.),
            Default::default(),
            eui::UiEventKind::Key(eui::UiKeyEvent {
                key,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        if key != eui::UiKey::Escape {
            let edge = if key == eui::UiKey::Space {
                UiActionKind::Pressed
            } else {
                UiActionKind::Activated
            };
            assert!(
                frame
                    .actions
                    .iter()
                    .any(|a| a.source == reset && a.kind == edge)
            );
        }
        for action in &frame.actions {
            f.rows.handle_action(action, &f.views, &mut f.ui);
        }
        if key != eui::UiKey::Enter {
            assert!(f.views.take_edit_actions().is_empty());
        }
    }
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let Field::LibraryParameter(field) = f.parameter else {
        panic!()
    };
    assert_eq!(
        actions[0].kind,
        BlueprintEditKind::SetProperty {
            node: f.node,
            name: "blueprint.library_parameter".into(),
            value: blueprint_editor::function_library::override_value(field, SemanticValue::Null),
        }
    );
    f.deliver(&actions[0]);
    f.context.document_revision += 1;
    f.context.project_revision = cell_project::ProjectRevision::new(3);
    f.refresh();
    assert!(
        !f.views
            .inspector_field_has_override(f.context, f.node, f.parameter)
    );
    assert!(
        f.views
            .inspector_library_value_editor(f.context, f.node, f.parameter)
            .unwrap()
            .1
            .is_none()
    );
    f.action(reset, UiActionKind::Activated, UiActionValue::None);
    assert!(f.views.take_edit_actions().is_empty());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn busy_rejection_and_revision_conflict_preserve_the_original_compound_draft_lease() {
    let mut f = Fixture::new();
    f.open(f.input);
    f.edit("值.label", "retained draft 🦀");
    let candidate = f.candidate();
    let lease = f.context;
    // 刻意编辑其它行也不能静默丢弃未确认表单；用户须先确认或取消。
    f.open(f.parameter);
    assert_eq!(f.rows.library_value_draft.as_ref().unwrap().field, f.input);
    assert_eq!(f.candidate(), candidate);
    assert!(f.views.take_edit_actions().is_empty());
    f.views.set_edit_context(Some(lease), false, true);
    f.sync();
    f.press("slot-apply");
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.candidate(), candidate);
    assert_eq!(f.rows.library_value_draft.as_ref().unwrap().context, lease);
    f.views.set_edit_context(Some(lease), false, false);
    f.sync();
    f.press("slot-apply");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    f.views.move_submission_result(&actions[0], false);
    f.sync();
    let draft = f.rows.library_value_draft.as_ref().unwrap();
    assert!(!draft.dispatching);
    assert!(draft.error.is_some());
    assert_eq!(draft.context, lease);
    assert_eq!(f.candidate(), candidate);
    f.context.document_revision += 1;
    f.context.project_revision = cell_project::ProjectRevision::new(2);
    f.refresh();
    for _ in 0..2 {
        f.press("slot-apply");
        assert!(f.views.take_edit_actions().is_empty());
        assert_eq!(f.rows.library_value_draft.as_ref().unwrap().context, lease);
        assert_eq!(f.candidate(), candidate);
    }
    f.press("slot-cancel");
    assert!(f.rows.library_value_draft.is_none());
    f.open(f.input);
    assert_eq!(
        f.rows.library_value_draft.as_ref().unwrap().context,
        f.context
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn dismissing_a_dispatched_modal_cannot_cancel_or_retarget_a_late_applied_field() {
    let mut f = Fixture::new();
    f.open(f.input);
    f.edit("值.label", "accepted later");
    f.press("slot-apply");
    let actions = f.views.take_edit_actions();
    assert_eq!(actions.len(), 1);
    let action = &actions[0];
    // App::apply_blueprint_action 先同步确认分派，随后 apply_project_outcome 改变 Busy/上下文投影；
    // Applied 作者交付仍是下面独立且可能迟到的步骤。
    f.views.move_submission_result(action, true);
    f.press("slot-cancel");
    assert!(f.rows.library_value_draft.is_none());
    f.views.set_edit_context(None, false, true);
    f.views.move_submission_result(action, true);
    assert!(f.views.inspector_snapshot().is_none());
    // 命令上下文临时交接会隐藏属性面板；恢复相同上下文仍应显示原提交字段待处理。
    f.views.set_edit_context(Some(f.context), false, true);
    let pending = f.views.inspector_snapshot().unwrap().pending;
    assert!(
        pending.is_some(),
        "accepted dispatch stays pending through a temporary command-context handoff"
    );
    assert!(f.views.take_edit_actions().is_empty());
    let before = f.context;
    f.deliver(action);
    f.context.document_revision += 1;
    f.context.project_revision = cell_project::ProjectRevision::new(2);
    f.refresh();
    f.views.set_applied_receipt(Some(BlueprintAppliedReceipt {
        before,
        after: f.context,
    }));
    assert!(f.views.inspector_snapshot().unwrap().pending.is_none());
    let (_, value, _) = f
        .views
        .inspector_library_value_editor(f.context, f.node, f.input)
        .unwrap();
    let AuthorValue::Struct { fields, .. } = value.unwrap() else {
        panic!()
    };
    assert_eq!(
        fields[&f.types.label],
        AuthorValue::String("accepted later".into())
    );
    assert!(f.views.take_edit_actions().is_empty());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn late_invalid_member_and_nonfinite_components_cannot_escape_as_partial_field_commands() {
    let mut f = Fixture::new();
    let before = f.definition.clone();
    f.open(f.input);
    f.edit("值.label", "valid earlier field");
    f.edit("值.gain", "3");
    let candidate = f.candidate();
    f.press("slot-apply");
    assert!(f.views.take_edit_actions().is_empty());
    assert!(f.rows.library_value_draft.as_ref().unwrap().error.is_some());
    assert_eq!(f.candidate(), candidate);
    assert_eq!(f.definition, before);
    f.edit("值.gain", "0.1");
    for (path, bad) in [("值.color", "0, inf, 0, 1"), ("值.vector", "0, NaN, 0")] {
        f.edit(path, bad);
        f.press("slot-apply");
        assert!(f.views.take_edit_actions().is_empty());
        assert_eq!(f.definition, before);
        f.edit(
            path,
            if path.ends_with("color") {
                "0, 2.5, -3.25, 1"
            } else {
                "0, 4.25, -6.5"
            },
        );
    }
    // 具有未授权导入的结构相等根不属于本次调用；真实提交入口必须拒绝整个借用元组。
    let mut foreign = f.candidate();
    let AuthorValue::Struct { ty, .. } = &mut foreign else {
        panic!()
    };
    *ty = PinType::LibraryType {
        import: SequenceIdGenerator::new(84_900_000).generate(),
        type_id: f.types.root,
    };
    assert!(
        f.views
            .submit_inspector_author_value(f.context, f.node, f.input, foreign)
            .is_err()
    );
    assert!(f.views.take_edit_actions().is_empty());
    assert_eq!(f.definition, before);
    f.press("slot-apply");
    assert_eq!(
        f.views.take_edit_actions().len(),
        1,
        "repairing the invalid leaf permits one whole-value confirmation"
    );
}
