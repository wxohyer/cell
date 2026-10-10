use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn fixture() -> BlueprintAuthorForm {
    let mut ids = SequenceIdGenerator::new(87_000_000);
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: "NewFunction".into(),
        locals: vec![],
        data: GraphData::default(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "NewFunction".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    blueprint_editor::function_layout::initialize_function(&mut definition, export).unwrap();
    let context = DeclarationContext {
        project: ids.generate(),
        asset: ids.generate(),
        definition: definition.id,
        graph: Some(graph),
        project_revision: cell_project::ProjectRevision::new(0),
        document_revision: 0,
    };
    BlueprintAuthorForm::new_functions(context, definition, &Theme::default()).1
}
#[test]
fn new_parameter_inherits_the_selected_type() {
    let mut form = fixture();
    form.draft.ty = PinType::Text;
    let action = UiAction::new(
        form.template.id("member-add-input").unwrap(),
        UiActionKind::Activated,
    );
    assert!(matches!(
        form.action(&action).unwrap(),
        Some(MemberFormEvent::Rebuild)
    ));
    assert_eq!(form.draft.inputs[0].ty, PinType::Text);
    form.draft.ty = PinType::Number;
    let action = UiAction::new(
        form.template.id("member-add-output").unwrap(),
        UiActionKind::Activated,
    );
    assert!(matches!(
        form.action(&action).unwrap(),
        Some(MemberFormEvent::Rebuild)
    ));
    assert_eq!(form.draft.outputs[0].ty, PinType::Number);
}
#[test]
fn function_form_has_no_legacy_upgrade_entry() {
    let form = fixture();
    assert!(form.template.id("member-normalize").is_none());
}
