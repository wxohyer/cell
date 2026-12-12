//! 蓝图成员作者表单（`author_members`）的单元测试套件。

use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
fn select_type(
    form: &mut BlueprintAuthorForm,
    ty: PinType,
) -> Result<Option<MemberFormEvent>, String> {
    let index = form
        .types
        .iter()
        .position(|(_, candidate)| *candidate == ty)
        .unwrap();
    let source = form.template.id("member-type").unwrap();
    form.action(
        &UiAction::new(source, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index,
                key: Some(UiSelectionKey::Text(index.to_string())),
            },
        ),
    )
}
fn fixture() -> (
    BlueprintProjectAdapter,
    Vec<u8>,
    BlueprintAuthorForm,
    SequenceIdGenerator,
) {
    let mut ids = SequenceIdGenerator::new(9900100);
    let adapter = crate::test_support::prepared_adapter();
    let asset = ids.generate();
    let bytes = adapter.create_document(asset).unwrap();
    let doc = decode_program(&bytes).unwrap();
    let def = doc.attachment.inline_definition().unwrap().clone();
    let context = BlueprintEditContext {
        project: ids.generate(),
        asset,
        graph: GraphTarget::Definition {
            definition: def.id,
            graph: doc.main_graph,
        },
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    let (_, form) = BlueprintAuthorForm::new(context, def, &Theme::default());
    (adapter, bytes, form, ids)
}
#[test]
fn unchanged_library_source_projection_keeps_mesh_clean() {
    let (root, view) = LibrarySourceView::new(&Theme::default());
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<OverlayPanel id="host"/>"#,
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let host = ui.output().id("host").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::OverlayPanel>()
                .unwrap()
                .add_child(
                    root,
                    eui::OverlaySlot {
                        horizontal: eui::Align::Stretch,
                        vertical: eui::Align::Stretch,
                        ..Default::default()
                    },
                )
                .unwrap();
        });
    let choices = vec!["Library".to_string()];
    view.sync(&mut ui, &choices, Some(0), "name", "ready", true);
    let size = math::Vec2::new(480., 600.);
    for _ in 0..2 {
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
    }
    for _ in 0..3 {
        view.sync(&mut ui, &choices, Some(0), "name", "ready", true);
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(
            !frame.mesh_changed,
            "same library source form must not repaint"
        );
    }
    // 一次投影最终控件策略，包括库所属项的禁用状态；每次同步先启用再禁用仍会使其失效。
    for host_controls in [true, false] {
        let state = LibraryFormState {
            choices: &choices,
            selected: Some(0),
            asset_name: "draft",
            status: "source current",
            ready: false,
            can_extract: false,
            can_open: false,
            host_controls,
        };
        view.sync_controls(&mut ui, state);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        for _ in 0..3 {
            view.sync_controls(&mut ui, state);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
        }
    }
}
#[test]
fn unchanged_declaration_sync_keeps_layout_and_mesh_clean() {
    for variables in [true, false] {
        let (_, _, initial, _) = fixture();
        let context = initial.context();
        let definition = initial.definition.clone();
        let (root, mut form) = if variables {
            BlueprintAuthorForm::new_variables_shared(context, definition, &Theme::default())
        } else {
            BlueprintAuthorForm::new_functions_shared(context, definition, &Theme::default())
        };
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(host, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::OverlayPanel>()
                .unwrap()
                .add_child(
                    root,
                    eui::OverlaySlot {
                        horizontal: eui::Align::Stretch,
                        vertical: eui::Align::Stretch,
                        ..Default::default()
                    },
                )
                .unwrap();
        });
        form.install_rows(&mut ui);
        form.sync(&mut ui, true, "ready");
        let size = math::Vec2::new(480., 600.);
        for _ in 0..2 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        let field = form.template.id("member-name").unwrap();
        form.action(
            &UiAction::new(field, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("local draft".into())),
        )
        .unwrap();
        form.sync(&mut ui, true, "ready");
        assert!(ui.runtime_mut().scene_mut().request_keyboard_focus(field));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(field, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<TextInput>()
                    .unwrap()
                    .set_cursor(3);
            });
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        for _ in 0..3 {
            form.sync(&mut ui, true, "ready");
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0, "variables={variables}");
            assert!(
                !frame.mesh_changed,
                "unchanged declaration projection dirtied the window: variables={variables}"
            );
            assert_eq!(ui.runtime().scene().focused_widget(), Some(field));
            ui.runtime()
                .scene()
                .with_widget(field, |widget| {
                    let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                    assert_eq!(input.text(), "local draft");
                    assert_eq!(input.cursor(), 3);
                })
                .unwrap();
        }
        form.draft.name = "updated draft".into();
        form.sync(&mut ui, false, "permission changed");
        let changed = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(
            changed.mesh_changed,
            "meaningful edits must still update controls"
        );
        ui.runtime()
            .scene()
            .with_widget(field, |widget| {
                let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.text(), "updated draft");
                assert!(input.is_read_only());
            })
            .unwrap();
        form.sync(&mut ui, false, "permission changed");
        let stable = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(!stable.mesh_changed);
    }
}

#[test]
fn instance_variable_form_creates_typed_default_and_retains_identity_on_edit() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    form.category = MemberCategory::Variable;
    form.draft.name = "速度".into();
    form.draft.ty = PinType::Number;
    form.draft.initial = "1.5".into();
    let intent = form.request(false).unwrap();
    assert_eq!(intent.operation.as_str(), "behavior.variable_create");
    let result = adapter
        .apply_action(
            form.context.asset,
            &bytes,
            0,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        )
        .unwrap();
    let definition = decode_program(&result.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    assert_eq!(definition.variables[0].default, AuthorValue::Number(1.5));
    let id = definition.variables[0].id;
    form.definition = definition.into();
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    form.draft.name = "播放速度".into();
    form.draft.initial = "2".into();
    let intent = form.request(false).unwrap();
    let changed = adapter
        .apply_action(
            form.context.asset,
            &result.bytes,
            1,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(1),
                dry_run: false,
            },
        )
        .unwrap();
    let document = decode_program(&changed.bytes).unwrap();
    let variable = &document.attachment.inline_definition().unwrap().variables[0];
    assert_eq!(variable.id, id);
    assert_eq!(variable.default, AuthorValue::Number(2.));
    form.draft.initial = "NaN".into();
    assert!(form.request(false).is_err());
}
#[test]
fn local_create_has_explicit_literal_and_zero_graph_cannot_create_local() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    form.category = MemberCategory::Local;
    form.draft.name = "counter".into();
    let intent = form.request(false).unwrap();
    assert!(intent.arguments.contains_key(&name("behavior.value")));
    let result = adapter
        .apply_action(
            form.context.asset,
            &bytes,
            0,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        )
        .unwrap();
    let def = decode_program(&result.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    assert_eq!(def.graphs.iter().map(|g| g.locals.len()).sum::<usize>(), 1);
    form.context.graph = None;
    assert!(form.request(false).is_err());
    form.category = MemberCategory::Array;
    assert_eq!(
        form.request(false).unwrap().operation.as_str(),
        "behavior.type_create"
    );
}
#[test]
fn current_blueprint_variable_mode_uses_existing_declaration_commands() {
    let (_, _, form, _) = fixture();
    let (_, mut variables) = BlueprintAuthorForm::new_variables(
        form.context,
        form.definition.clone(),
        &Theme::default(),
    );
    assert_eq!(
        variables.categories(),
        &[
            MemberCategory::Variable,
            MemberCategory::Local,
            MemberCategory::Function
        ]
    );
    assert_eq!(variables.category, MemberCategory::Variable);
    assert!(variables.template.id("member-scope").is_some());
    variables.draft.name = "Speed".into();
    assert_eq!(
        variables.request(false).unwrap().operation.as_str(),
        "behavior.variable_create"
    );
    variables.category = MemberCategory::Local;
    assert_eq!(
        variables.request(false).unwrap().operation.as_str(),
        "behavior.local_create"
    );
    variables.category = MemberCategory::Function;
    assert_eq!(
        variables.request(false).unwrap().operation.as_str(),
        "behavior.function_create"
    );
}
#[test]
fn existing_default_type_change_keeps_nonzero_value_and_rejects_incompatible_choice() {
    let (_, _, mut form, mut ids) = fixture();
    Arc::make_mut(&mut form.definition)
        .variables
        .push(VariableDeclaration {
            id: ids.generate(),
            name: "count".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(37),
        });
    form.category = MemberCategory::Variable;
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    select_type(&mut form, PinType::Number).unwrap();
    assert_eq!(form.draft.initial, "37");
    assert_eq!(form.draft.original, Some(AuthorValue::Integer(37)));
    let value = &form.request(false).unwrap().arguments[&name("behavior.value")];
    assert_eq!(
        blueprint_editor::behavior::parse_author_value(value).unwrap(),
        AuthorValue::Number(37.)
    );

    Arc::make_mut(&mut form.definition).variables[0].data_type = PinType::String;
    Arc::make_mut(&mut form.definition).variables[0].default =
        AuthorValue::String("true".into());
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    let error = match select_type(&mut form, PinType::Boolean) {
        Err(error) => error,
        Ok(_) => panic!("incompatible type must retain the current draft"),
    };
    assert!(error.contains("不能安全转换"));
    assert_eq!(form.draft.ty, PinType::String);
    assert_eq!(form.draft.initial, "true");
    assert_eq!(
        form.draft.original,
        Some(AuthorValue::String("true".into()))
    );

    let graph = form.context.graph.unwrap();
    Arc::make_mut(&mut form.definition)
        .graphs
        .iter_mut()
        .find(|value| value.id == graph)
        .unwrap()
        .locals
        .push(LocalVariableDeclaration {
            id: ids.generate(),
            name: "local_count".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(29),
        });
    form.category = MemberCategory::Local;
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    select_type(&mut form, PinType::Number).unwrap();
    assert_eq!(form.draft.initial, "29");
    let value = &form.request(false).unwrap().arguments[&name("behavior.value")];
    assert_eq!(
        blueprint_editor::behavior::parse_author_value(value).unwrap(),
        AuthorValue::Number(29.)
    );
}
#[test]
fn array_default_tree_stays_draft_until_one_formal_variable_set_and_cancel_restores_original() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    let mut document = decode_program(&bytes).unwrap();
    let array_type = ids.generate();
    let variable = ids.generate();
    let definition = document.attachment.inline_definition_mut().unwrap();
    definition.types.push(TypeDeclaration {
        id: array_type,
        name: "Counts".into(),
        body: TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::Integer,
            max_items: 2,
        },
    });
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "counts".into(),
        data_type: PinType::NamedType(array_type),
        default: AuthorValue::Array {
            ty: PinType::NamedType(array_type),
            items: vec![],
        },
    });
    let bytes = encode_program(&document).unwrap();
    form.definition = document
        .attachment
        .inline_definition()
        .unwrap()
        .clone()
        .into();
    form.category = MemberCategory::Variable;
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    // 真实已有成员选择同时设置草稿和索引；取消时用该索引恢复所选声明。
    form.selected = 1;
    let (_, mut complex) = crate::slot_inspector::SlotInspector::new(
        vec![crate::slot_inspector::SlotEntry {
            target: form.draft.target.clone().unwrap(),
            label: "counts".into(),
            editor: crate::slot_inspector::SlotEditorKind::Value {
                ty: form.draft.ty,
                value: form.draft.original.clone().unwrap(),
                types: form.default_types().unwrap(),
            },
        }],
        &Theme::default(),
    )
    .unwrap();
    complex.set_declaration_mode();
    form.complex = Some(complex);
    let add = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-add")
        .unwrap();
    assert!(matches!(
        form.action(&UiAction::new(add, UiActionKind::Activated))
            .unwrap(),
        Some(MemberFormEvent::Rebuild)
    ));
    form.complex
        .as_mut()
        .unwrap()
        .rebuild_view(&Theme::default());
    let add = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-add")
        .unwrap();
    form.action(&UiAction::new(add, UiActionKind::Activated))
        .unwrap();
    form.complex
        .as_mut()
        .unwrap()
        .rebuild_view(&Theme::default());
    let add = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-add")
        .unwrap();
    let budget_error = match form.action(&UiAction::new(add, UiActionKind::Activated)) {
        Err(error) => error,
        Ok(_) => panic!("array must obey the declared capacity"),
    };
    assert!(budget_error.contains("容量"));
    let remove = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-remove")
        .unwrap();
    form.action(&UiAction::new(remove, UiActionKind::Activated))
        .unwrap();
    form.complex
        .as_mut()
        .unwrap()
        .rebuild_view(&Theme::default());
    let path = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-path")
        .unwrap();
    form.action(
        &UiAction::new(path, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("1".into())),
            },
        ),
    )
    .unwrap();
    form.complex
        .as_mut()
        .unwrap()
        .rebuild_view(&Theme::default());
    let input = form
        .complex
        .as_mut()
        .unwrap()
        .output_mut()
        .id("slot-value")
        .unwrap();
    form.action(
        &UiAction::new(input, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("7".into())),
    )
    .unwrap();
    assert_eq!(
        decode_program(&bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .variables[0]
            .default,
        AuthorValue::Array {
            ty: PinType::NamedType(array_type),
            items: vec![]
        }
    );
    let submit = form
        .action(&UiAction::new(
            form.template.id("member-apply").unwrap(),
            UiActionKind::Activated,
        ))
        .unwrap();
    let Some(MemberFormEvent::Submit(intent)) = submit else {
        panic!("one formal declaration request required")
    };
    assert_eq!(intent.operation.as_str(), "behavior.variable_set");
    let request = cell_semantics::SemanticActionRequest {
        request_id: ids.generate(),
        target: intent.target,
        operation: intent.operation,
        arguments: intent.arguments,
        expected_revision: Some(0),
        dry_run: false,
    };
    let result = adapter
        .apply_action(form.context.asset, &bytes, 0, &request)
        .unwrap();
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    let reopened =
        decode_program(&encode_program(&decode_program(&result.bytes).unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        reopened.attachment.inline_definition().unwrap().variables[0].default,
        AuthorValue::Array {
            ty: PinType::NamedType(array_type),
            items: vec![AuthorValue::Integer(7)]
        }
    );

    form.action(&UiAction::new(
        form.template.id("member-cancel").unwrap(),
        UiActionKind::Activated,
    ))
    .unwrap();
    assert!(form.complex.is_none());
    let reset = form.request(false).unwrap();
    assert_eq!(
        blueprint_editor::behavior::parse_author_value(
            &reset.arguments[&name("behavior.value")]
        )
        .unwrap(),
        AuthorValue::Array {
            ty: PinType::NamedType(array_type),
            items: vec![]
        }
    );
}
#[test]
fn local_default_edit_keeps_id_and_rejects_invalid_scalar() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    form.category = MemberCategory::Local;
    form.draft.name = "offset".into();
    form.draft.ty = PinType::Vector;
    form.draft.initial = "1, 2, 3".into();
    let intent = form.request(false).unwrap();
    let created = adapter
        .apply_action(
            form.context.asset,
            &bytes,
            0,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        )
        .unwrap();
    let definition = decode_program(&created.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    let graph = definition
        .graphs
        .iter()
        .find(|graph| !graph.locals.is_empty())
        .unwrap();
    let id = graph.locals[0].id;
    assert_eq!(graph.locals[0].default, AuthorValue::Vector([1., 2., 3.]));
    form.definition = definition.into();
    form.refresh_choices();
    form.draft = form.choices[0].1.clone();
    form.draft.initial = "4, 5, 6".into();
    let intent = form.request(false).unwrap();
    assert_eq!(intent.operation.as_str(), "behavior.local_set");
    let changed = adapter
        .apply_action(
            form.context.asset,
            &created.bytes,
            1,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(1),
                dry_run: false,
            },
        )
        .unwrap();
    let definition = decode_program(&changed.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    let local = definition
        .graphs
        .iter()
        .flat_map(|graph| &graph.locals)
        .find(|local| local.id == id)
        .unwrap();
    assert_eq!(local.default, AuthorValue::Vector([4., 5., 6.]));
    form.draft.initial = "1, NaN, 3".into();
    assert!(form.request(false).is_err());
}
#[test]
fn function_form_builds_one_formal_command_and_port_rename_keeps_identity() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    form.draft.name = "calculate".into();
    form.draft.visibility = InterfaceVisibility::Private;
    form.draft.inputs.push(RowDraft {
        name: "input".into(),
        ty: PinType::Integer,
        reference: None,
    });
    form.draft.outputs.push(RowDraft {
        name: "result".into(),
        ty: PinType::Integer,
        reference: None,
    });
    let intent = form.request(false).unwrap();
    assert_eq!(intent.operation.as_str(), "behavior.function_create");
    form.mark_submitted(&intent);
    let request = cell_semantics::SemanticActionRequest {
        request_id: ids.generate(),
        target: intent.target,
        operation: intent.operation,
        arguments: intent.arguments,
        expected_revision: Some(0),
        dry_run: false,
    };
    let result = adapter
        .apply_action(form.context.asset, &bytes, 0, &request)
        .unwrap();
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    assert_eq!(form.definition.interfaces.len(), 0);
    let doc = decode_program(&result.bytes).unwrap();
    let definition = doc.attachment.inline_definition().unwrap().clone();
    assert_eq!(definition.interfaces.len(), 1);
    assert_eq!(definition.interfaces[0].inputs.len(), 1);
    assert_eq!(definition.interfaces[0].outputs.len(), 1);
    let port = definition.interfaces[0].inputs[0].id;
    let context = DeclarationContext {
        document_revision: 1,
        ..form.context
    };
    let definition = Arc::new(definition);
    assert!(form.accept_submission(form.context, context, definition.clone()));
    let (_, mut edited) =
        BlueprintAuthorForm::new_declaration(context, definition, &Theme::default());
    edited.refresh_choices();
    edited.draft = edited.choices[0].1.clone();
    edited.draft.inputs[0].name = "renamed".into();
    let intent = edited.request(false).unwrap();
    let request = cell_semantics::SemanticActionRequest {
        request_id: ids.generate(),
        target: intent.target,
        operation: intent.operation,
        arguments: intent.arguments,
        expected_revision: Some(1),
        dry_run: false,
    };
    let changed = adapter
        .apply_action(context.asset, &result.bytes, 1, &request)
        .unwrap();
    let changed = decode_program(&changed.bytes).unwrap();
    assert_eq!(
        changed.attachment.inline_definition().unwrap().interfaces[0].inputs[0].name,
        "renamed"
    );
    assert_eq!(
        changed.attachment.inline_definition().unwrap().interfaces[0].inputs[0].id,
        port
    );
    assert!(
        adapter
            .apply_action(context.asset, &result.bytes, 2, &request)
            .is_err()
    );
}
#[test]
fn functions_panel_is_restricted_retains_controls_for_canvas_revisions_and_rejects_stale_draft_rebase()
 {
    let (_, _, form, _) = fixture();
    let (_, mut functions) = BlueprintAuthorForm::new_functions(
        form.context,
        form.definition.clone(),
        &Theme::default(),
    );
    assert_eq!(
        functions.categories(),
        &[MemberCategory::Function, MemberCategory::Task]
    );
    let control = functions.template.id("member-name").unwrap();
    let keys: Vec<_> = functions
        .member_tree
        .iter()
        .map(|row| row.key.clone())
        .collect();
    let mut next = functions.context;
    next.document_revision += 1;
    assert!(
        !functions
            .refresh_author(next, functions.definition.clone())
            .unwrap()
    );
    assert_eq!(functions.template.id("member-name"), Some(control));
    assert_eq!(
        functions
            .member_tree
            .iter()
            .map(|row| row.key.clone())
            .collect::<Vec<_>>(),
        keys
    );
    functions.draft.name = "draft".into();
    functions.dirty = true;
    let previous = functions.context;
    next.document_revision += 1;
    assert!(
        functions
            .refresh_author(next, functions.definition.clone())
            .is_err()
    );
    assert_eq!(functions.context, previous);
    assert_eq!(functions.draft.name, "draft");
}
#[test]
fn function_form_flags_are_typed_and_task_cannot_be_pure() {
    let (_, _, form, _) = fixture();
    let (_, mut functions) = BlueprintAuthorForm::new_functions(
        form.context,
        form.definition.clone(),
        &Theme::default(),
    );
    functions.draft.name = "value".into();
    functions
        .action(
            &UiAction::new(
                functions.template.id("member-pure").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Bool(true)),
        )
        .unwrap();
    functions
        .action(
            &UiAction::new(
                functions.template.id("member-visibility").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("private".into())),
            }),
        )
        .unwrap();
    let request = functions.request(false).unwrap();
    assert_eq!(
        request.arguments[&name("behavior.pure")],
        SemanticValue::Bool(true)
    );
    assert_eq!(
        request.arguments[&name("behavior.visibility")],
        SemanticValue::Text("private".into())
    );
    functions.category = MemberCategory::Task;
    assert!(
        functions
            .action(
                &UiAction::new(
                    functions.template.id("member-pure").unwrap(),
                    UiActionKind::ValueChanged
                )
                .with_value(UiActionValue::Bool(true))
            )
            .is_err()
    );
}
#[test]
fn function_tree_navigation_and_reordering_keep_exact_graph_and_port_identity() {
    let (adapter, bytes, mut form, mut ids) = fixture();
    form.draft.name = "organized".into();
    form.draft.visibility = InterfaceVisibility::Private;
    for label in ["first", "second"] {
        form.draft.inputs.push(RowDraft {
            name: label.into(),
            ty: PinType::Integer,
            reference: None,
        });
    }
    let intent = form.request(false).unwrap();
    let created = adapter
        .apply_action(
            form.context.asset,
            &bytes,
            0,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        )
        .unwrap();
    let definition = decode_program(&created.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    let interface = &definition.interfaces[0];
    let target_graph = GraphTarget::Definition {
        definition: definition.id,
        graph: interface.graph.unwrap(),
    };
    let ports: Vec<_> = interface.inputs.iter().map(|port| port.id).collect();
    assert_eq!(ports.len(), 2);
    assert_ne!(ports[0], ports[1]);
    let next = DeclarationContext {
        document_revision: 1,
        ..form.context
    };
    let roots = crate::hierarchy::member_roots(next, &definition);
    let selected =
        crate::hierarchy::member_selection(next, &definition, &roots[0].children[1].key)
            .unwrap();
    let (_, mut functions) =
        BlueprintAuthorForm::new_functions(next, definition, &Theme::default());
    functions.select_member(&selected).unwrap();
    let old_source = functions.template.id("member-open-graph").unwrap();
    assert!(
        matches!(functions.action(&UiAction::new(old_source, UiActionKind::Activated)).unwrap(), Some(MemberFormEvent::OpenGraph(graph)) if graph == target_graph)
    );
    functions.reorder_port(next, false, 1, 0).unwrap();
    let changed = functions.request(false).unwrap();
    let result = adapter
        .apply_action(
            next.asset,
            &created.bytes,
            1,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: changed.target,
                operation: changed.operation,
                arguments: changed.arguments,
                expected_revision: Some(1),
                dry_run: false,
            },
        )
        .unwrap();
    let reopened = decode_program(&result.bytes).unwrap();
    assert_eq!(
        reopened.attachment.inline_definition().unwrap().interfaces[0]
            .inputs
            .iter()
            .map(|port| port.id)
            .collect::<Vec<_>>(),
        vec![ports[1], ports[0]]
    );
    functions.rebuild(&Theme::default());
    assert!(
        functions
            .action(&UiAction::new(old_source, UiActionKind::Activated))
            .unwrap()
            .is_none()
    );
}
#[test]
fn display_retirement_cancels_only_unsubmitted_member_drafts() {
    let (_, _, mut form, _) = fixture();
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<OverlayPanel id="host"/>"#,
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    form.category = MemberCategory::Struct;
    form.refresh_choices();
    form.draft.name = "PendingPair".into();
    form.draft.inputs.push(RowDraft {
        name: "count".into(),
        ty: PinType::Integer,
        reference: None,
    });
    form.dirty = true;
    let request = form.request(false).unwrap();
    form.mark_submitted(&request);
    let pending_draft = form.draft.clone();
    assert!(!form.cancel_unconfirmed_draft(&mut ui));
    assert!(
        form.draft == pending_draft,
        "submitted draft must be retained"
    );
    assert_eq!(
        form.submitted.as_ref().unwrap().request.operation,
        request.operation
    );
    assert_eq!(
        form.submitted.as_ref().unwrap().request.target,
        request.target
    );
    assert!(form.dirty);
    // 未发送请求的新本地表单可以丢弃同形草稿。
    let (_, _, mut local, _) = fixture();
    local.category = MemberCategory::Struct;
    local.refresh_choices();
    local.draft = pending_draft;
    local.dirty = true;
    assert!(local.cancel_unconfirmed_draft(&mut ui));
    assert!(!local.has_draft(ui.runtime().scene()));
    assert!(local.submitted.is_none());
}

#[test]
fn typed_members_emit_full_refs_and_cancel_retires_the_old_form_ids() {
    let (_, _, mut form, _) = fixture();
    form.category = MemberCategory::Struct;
    form.refresh_choices();
    form.draft.name = "Pair".into();
    form.draft.inputs.push(RowDraft {
        name: "count".into(),
        ty: PinType::Integer,
        reference: None,
    });
    let request = form.request(false).unwrap();
    assert_eq!(request.operation.as_str(), "behavior.type_create");
    let source = form.template.id("member-apply").unwrap();
    form.rebuild(&Theme::default());
    assert!(
        form.action(&UiAction::new(source, UiActionKind::Activated))
            .unwrap()
            .is_none()
    );
    form.category = MemberCategory::Array;
    form.draft.capacity = "4097".into();
    assert!(form.request(false).is_err());
}
#[test]
fn purity_only_author_delivery_refreshes_mounted_tree_icons_without_replacing_controls() {
    let (adapter, bytes, mut creator, mut ids) = fixture();
    creator.draft.name = "same identity and label".into();
    let intent = creator.request(false).unwrap();
    let applied = adapter
        .apply_action(
            creator.context.asset,
            &bytes,
            0,
            &cell_semantics::SemanticActionRequest {
                request_id: ids.generate(),
                target: intent.target,
                operation: intent.operation,
                arguments: intent.arguments,
                expected_revision: Some(0),
                dry_run: false,
            },
        )
        .unwrap();
    let definition = decode_program(&applied.bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    assert_eq!(definition.interfaces[0].purity, FunctionPurity::Impure);
    let context = DeclarationContext {
        document_revision: 1,
        ..creator.context()
    };
    let (root, mut form) = BlueprintAuthorForm::new_functions_shared(
        context,
        Arc::new(definition.clone()),
        &Theme::default(),
    );
    let mut ui = DeclarativeUi::new_with_theme(
        r#"<OverlayPanel id="host"/>"#,
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let host = ui.output().id("host").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::OverlayPanel>()
                .unwrap()
                .add_child(
                    root,
                    eui::OverlaySlot {
                        horizontal: eui::Align::Stretch,
                        vertical: eui::Align::Stretch,
                        ..Default::default()
                    },
                )
                .unwrap()
        })
        .unwrap();
    form.install_rows(&mut ui);
    form.sync(&mut ui, true, "ready");
    let tree_id = form.template.id("member-tree").unwrap();
    let name_id = form.template.id("member-name").unwrap();
    let before = ui.runtime().scene().with_widget(tree_id, |widget| { let tree = widget.as_any().downcast_ref::<TreeView>().unwrap();let row = &tree.roots()[0].children[1];assert!(matches!(&row.icon, Some(eui::TreeNodeIcon::Ref(icon)) if *icon == cell_icons::builtin::editor::FUNCTION));(row.key.clone(),row.label.clone(),row.secondary.clone()) }).unwrap();
    let mut pure = definition;
    pure.interfaces[0].purity = FunctionPurity::Pure;
    let next = DeclarationContext {
        document_revision: 2,
        ..context
    };
    assert!(form.refresh_author(next, Arc::new(pure)).unwrap());
    form.sync(&mut ui, true, "ready");
    ui.runtime_mut()
        .scene_mut()
        .update(math::Vec2::new(640., 720.), Default::default());
    assert_eq!(form.template.id("member-tree"), Some(tree_id));
    assert_eq!(form.template.id("member-name"), Some(name_id));
    ui.runtime().scene().with_widget(tree_id, |widget| {let tree=widget.as_any().downcast_ref::<TreeView>().unwrap();let row=&tree.roots()[0].children[1];assert_eq!((row.key.clone(),row.label.clone(),row.secondary.clone()),before);assert!(matches!(&row.icon,Some(eui::TreeNodeIcon::Ref(icon)) if *icon==cell_icons::builtin::editor::FUNCTION_PURE),"purity-only change must reach the mounted row, not merely the next DTO");}).unwrap();
    form.member_tree[0].expanded_icon = Some(eui::TreeNodeIcon::reference(
        cell_icons::builtin::editor::FUNCTION_ASYNC,
    ));
    form.sync(&mut ui, true, "ready");
    ui.runtime().scene().with_widget(tree_id, |widget| {let tree=widget.as_any().downcast_ref::<TreeView>().unwrap();assert!(matches!(&tree.roots()[0].expanded_icon,Some(eui::TreeNodeIcon::Ref(icon)) if *icon==cell_icons::builtin::editor::FUNCTION_ASYNC),"expanded-icon-only change must not be skipped by row equality");}).unwrap();
}
