//! Read-only fixture projection of a current Inline attachment. No alternate codec.
pub(crate) fn inline_owned<R: Clone, L: Clone>(
    attachment: &blueprint_editor::BehaviorAttachment<R, L>,
) -> blueprint_editor::EmbeddedBehavior<R, L> {
    blueprint_editor::EmbeddedBehavior {
        definition: attachment
            .inline_definition()
            .expect("fixture owns Inline source")
            .clone(),
        slot: attachment.slot.clone(),
    }
}

/// Author cache derived from an actual declaration, with its complete Inline
/// source. Shared factories replace this with the real library source below.
pub(crate) fn public_signature(
    definition: &blueprint_editor::BlueprintDefinition,
    qualified: blueprint_editor::QualifiedInterface,
) -> Result<blueprint_editor::PublicInterfaceSignature, blueprint_editor::DefinitionError> {
    let signature = blueprint_editor::public_interface_signature_with_source(
        definition,
        qualified,
        blueprint_editor::DeclarationSource {
            project: qualified.project,
            asset: qualified.owner_asset,
            definition: definition.id,
            pinned_revision: None,
        },
    )?;
    Ok(signature)
}

/// A complete current Program for a fresh import fixture. Comparison tests use
/// the retained author's graph data rather than regenerate these persistent IDs.
pub(crate) fn encode_graph_for_import(graph: &blueprint_editor::BlueprintEditor) -> Vec<u8> {
    use blueprint_editor::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph_id = ids.generate();
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "Main".into(),
        locals: Vec::new(),
        data: graph.to_graph_data().unwrap(),
    });
    definition.main_event_graph = Some(graph_id);
    encode_program(&BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior {
                definition,
                slot: Default::default(),
            },
        ),
        graph_id,
    ))
    .unwrap()
}
