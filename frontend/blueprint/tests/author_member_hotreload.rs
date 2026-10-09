use blueprint_editor::*;
use blueprint_editor_frontend::author_members::{
    BlueprintAuthorForm, DeclarationContext, MemberFormEvent,
};
use cell_id::IdGeneratorExt;
use eui::{Theme, UiAction, UiActionKind, UiActionValue};
use std::sync::Arc;

fn fixture() -> (DeclarationContext, Arc<BlueprintDefinition>) {
    let mut ids = cell_id::SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let mut editor = BlueprintEditor::new();
    editor.add_node(NodeTemplate::Float, math::Vec2::ZERO);
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "function".into(),
        locals: vec![],
        data: editor.to_graph_data().unwrap(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: ids.generate(),
        name: "function".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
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
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    };
    (context, Arc::new(definition))
}
fn source(form: &mut BlueprintAuthorForm, key: &str) -> eui::WidgetId {
    form.outputs_mut()[0].id(key).unwrap()
}

#[test]
fn shared_constructor_auto_selects_current_function_and_opens_exact_graph() {
    let (context, definition) = fixture();
    let (_, mut form) =
        BlueprintAuthorForm::new_functions_shared(context, definition, &Theme::default());
    let action = UiAction::new(
        source(&mut form, "member-open-graph"),
        UiActionKind::Activated,
    );
    assert!(
        matches!(form.action(&action).unwrap(), Some(MemberFormEvent::OpenGraph(GraphTarget::Definition { definition, graph })) if definition == context.definition && Some(graph) == context.graph)
    );
}

#[test]
fn disjoint_body_edit_renews_dirty_rename_and_retains_control_identity() {
    let (context, definition) = fixture();
    let (_, mut form) =
        BlueprintAuthorForm::new_functions_shared(context, definition.clone(), &Theme::default());
    let field = source(&mut form, "member-name");
    let tree = source(&mut form, "member-tree");
    form.action(
        &UiAction::new(field, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("renamed".into())),
    )
    .unwrap();
    let mut updated = (*definition).clone();
    updated.graphs[0].data.nodes[0].property = NodeProperty::Float(9.);
    let next = DeclarationContext {
        document_revision: 2,
        ..context
    };
    assert!(
        form.refresh_unchanged_context(next, Arc::new(updated))
            .unwrap()
    );
    assert_eq!(form.context(), next);
    assert_eq!(source(&mut form, "member-name"), field);
    assert_eq!(source(&mut form, "member-tree"), tree);
    let submit = UiAction::new(source(&mut form, "member-apply"), UiActionKind::Activated);
    let Some(MemberFormEvent::Submit(request)) = form.action(&submit).unwrap() else {
        panic!("retained Draft required")
    };
    assert_eq!(
        request.arguments[&cell_semantics::SemanticName::new("behavior.name").unwrap()],
        cell_semantics::SemanticValue::Text("renamed".into())
    );
}

#[test]
fn dirty_purity_toggle_cannot_renew_after_owned_effect_body_change() {
    let (context, definition) = fixture();
    let (_, mut form) =
        BlueprintAuthorForm::new_functions_shared(context, definition.clone(), &Theme::default());
    let field = source(&mut form, "member-pure");
    form.action(
        &UiAction::new(field, UiActionKind::ValueChanged).with_value(UiActionValue::Bool(true)),
    )
    .unwrap();
    let mut updated = (*definition).clone();
    updated.graphs[0].data.nodes[0].property = NodeProperty::Float(7.);
    assert!(
        form.refresh_unchanged_context(
            DeclarationContext {
                document_revision: 2,
                ..context
            },
            Arc::new(updated)
        )
        .is_err()
    );
    assert_eq!(form.context(), context);
    assert_eq!(source(&mut form, "member-pure"), field);
}

#[test]
fn dirty_declaration_change_is_retained_as_conflict_without_rebasing() {
    let (context, definition) = fixture();
    let (_, mut form) =
        BlueprintAuthorForm::new_functions_shared(context, definition.clone(), &Theme::default());
    let field = source(&mut form, "member-name");
    form.action(
        &UiAction::new(field, UiActionKind::ValueChanged)
            .with_value(UiActionValue::Text("draft".into())),
    )
    .unwrap();
    let mut updated = (*definition).clone();
    updated.interfaces[0].name = "external".into();
    assert!(
        form.refresh_unchanged_context(
            DeclarationContext {
                document_revision: 2,
                ..context
            },
            Arc::new(updated)
        )
        .is_err()
    );
    assert_eq!(source(&mut form, "member-name"), field);
    assert_eq!(form.context(), context);
}
