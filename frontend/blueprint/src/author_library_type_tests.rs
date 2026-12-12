use super::*;
use crate::library_type_test_support::LibraryTypes;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;

#[test]
fn readonly_library_type_picker_variable_draft_cancel_and_command_reopen_keep_source() {
    let metadata = LibraryTypes::new(82_000_000);
    let mut ids = SequenceIdGenerator::new(82_001_000);
    let adapter = crate::test_support::prepared_adapter();
    let asset = ids.generate();
    let mut document = decode_program(&adapter.create_document(asset).unwrap()).unwrap();
    let definition = document.attachment.inline_definition_mut().unwrap();
    definition.library_imports.push(metadata.library.clone());
    let ty = metadata.direct(metadata.root);
    let definition = definition.clone();
    let bytes = encode_program(&document).unwrap();
    let context = BlueprintEditContext {
        project: ids.generate(),
        asset,
        graph: GraphTarget::Definition {
            definition: definition.id,
            graph: document.main_graph,
        },
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    let (_, mut form) = BlueprintAuthorForm::new(context, definition.clone(), &Theme::default());
    form.category = MemberCategory::Variable;
    form.refresh_choices();
    let labels = form
        .types
        .iter()
        .filter(|(_, candidate)| *candidate == ty)
        .map(|(label, _)| label)
        .collect::<Vec<_>>();
    assert_eq!(labels.len(), 1);
    assert!(labels[0].contains("只读类型库 1.0.0 / Envelope"));
    assert!(!labels[0].contains("已安装"));
    let baseline = form.definition.clone();
    for cancel in [true, false] {
        form.draft.name = "envelope".into();
        let index = form
            .types
            .iter()
            .position(|(_, candidate)| *candidate == ty)
            .unwrap();
        assert!(matches!(
            form.action(
                &UiAction::new(
                    form.template.id("member-type").unwrap(),
                    UiActionKind::SelectionChanged
                )
                .with_value(UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::Text(index.to_string()))
                })
            )
            .unwrap(),
            Some(MemberFormEvent::Rebuild)
        ));
        assert_eq!(form.definition, baseline);
        assert_eq!(
            decode_program(&bytes)
                .unwrap()
                .attachment
                .inline_definition()
                .unwrap(),
            baseline.as_ref()
        );
        if cancel {
            assert!(matches!(
                form.action(&UiAction::new(
                    form.template.id("member-cancel").unwrap(),
                    UiActionKind::Activated
                ))
                .unwrap(),
                Some(MemberFormEvent::Rebuild)
            ));
            assert_eq!(form.draft.ty, PinType::Integer);
            assert!(!form.dirty);
            form.rebuild(&Theme::default());
            continue;
        }
        let Some(MemberFormEvent::Submit(request)) = form
            .action(&UiAction::new(
                form.template.id("member-apply").unwrap(),
                UiActionKind::Activated,
            ))
            .unwrap()
        else {
            panic!("one Project command request required")
        };
        assert_eq!(request.operation.as_str(), "behavior.variable_create");
        let initial = blueprint_editor::behavior::parse_author_value(
            &request.arguments[&name("behavior.value")],
        )
        .unwrap();
        definition
            .validate_author_value(&initial, ty, Default::default())
            .unwrap();
        assert_eq!(initial.data_type(), Some(ty));
        let result = adapter
            .apply_action(
                asset,
                &bytes,
                0,
                &cell_semantics::SemanticActionRequest {
                    request_id: ids.generate(),
                    target: request.target,
                    operation: request.operation,
                    arguments: request.arguments,
                    expected_revision: Some(0),
                    dry_run: false,
                },
            )
            .unwrap();
        let reopened = decode_program(&result.bytes).unwrap();
        let changed = reopened.attachment.inline_definition().unwrap();
        assert_eq!(changed.library_imports, definition.library_imports);
        assert_eq!(changed.variables.len(), 1);
        assert_eq!(changed.variables[0].data_type, ty);
        assert_eq!(changed.variables[0].default, initial);
        assert_eq!(
            form.definition, baseline,
            "Frontend still holds the original authorized read"
        );
    }
}

#[test]
fn public_library_picker_keeps_outer_and_library_ids_and_local_type_editing_stays_local() {
    let metadata = LibraryTypes::new(82_010_000);
    let mut ids = SequenceIdGenerator::new(82_011_000);
    let outer = ids.generate();
    let definition = metadata.receiver(outer, metadata.signature(82_012_000), 82_013_000);
    let context = DeclarationContext {
        project: ids.generate(),
        asset: ids.generate(),
        definition: definition.id,
        graph: None,
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    let (_, mut form) =
        BlueprintAuthorForm::new_declaration(context, definition, &Theme::default());
    form.category = MemberCategory::Variable;
    form.refresh_choices();
    let ty = metadata.imported(outer, metadata.root);
    assert!(form.types.iter().any(|(label, candidate)| *candidate == ty
        && label.contains("Forwarded contract / 只读类型库 1.0.0 / Envelope")));
    form.draft.ty = ty;
    let value = form.resolved_default().unwrap();
    assert_eq!(value.data_type(), Some(ty));
    for category in [
        MemberCategory::Array,
        MemberCategory::Struct,
        MemberCategory::Enum,
    ] {
        form.category = category;
        form.refresh_choices();
        assert!(
            !form.types.iter().any(|(_, candidate)| matches!(
                candidate,
                PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
            )),
            "local type declaration tables cannot claim foreign children"
        );
    }
}
