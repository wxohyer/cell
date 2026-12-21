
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

