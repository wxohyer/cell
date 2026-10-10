use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn fixture() -> (BlueprintAuthorForm, ExportId) {
    let mut ids = SequenceIdGenerator::new(87_000_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "Legacy".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Legacy".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let context = DeclarationContext {
        project: ids.generate(),
        asset: ids.generate(),
        definition: definition.id,
        graph: Some(graph),
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    let (_, form) = BlueprintAuthorForm::new_functions(context, definition, &Theme::default());
    (form, export)
}

#[test]
fn migration_button_uses_the_existing_member_command_and_exact_target() {
    let (mut form, export) = fixture();
    let action = UiAction::new(
        form.template.id("member-normalize").unwrap(),
        UiActionKind::Activated,
    );
    let Some(MemberFormEvent::Submit(request)) = form.action(&action).unwrap() else {
        panic!("migration must submit a command");
    };
    assert_eq!(request.operation.as_str(), "behavior.function_normalize");
    assert_eq!(
        request.target,
        blueprint_editor::behavior::member_ref(
            form.context.asset.into_raw(),
            form.context.definition,
            "interfaces",
            export
        )
    );
    assert!(request.arguments.is_empty());
    let before = form.context;
    form.mark_submitted(&request);
    let mut after = before;
    after.document_revision += 1;
    assert!(!form.accept_submission(before, after, form.definition.clone()));
    let mut migrated = form.definition.as_ref().clone();
    blueprint_editor::function_layout::normalize_function(&mut migrated, export, &[]).unwrap();
    assert!(form.accept_submission(before, after, Arc::new(migrated)));
    assert!(form.submitted.is_none());
}

#[test]
fn migration_does_not_overwrite_a_declaration_draft() {
    let (mut form, _) = fixture();
    form.dirty = true;
    form.draft.name = "Unsaved".into();
    let action = UiAction::new(
        form.template.id("member-normalize").unwrap(),
        UiActionKind::Activated,
    );
    assert!(form.action(&action).is_err());
    assert_eq!(form.draft.name, "Unsaved");
    assert!(form.submitted.is_none());
}
