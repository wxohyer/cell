//! Test factories own explicit Definition/Graph/Slot identities and always use the current Program codec.
//! They are not production aliases or alternate persistence formats.
#![allow(dead_code)]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_project::{ProjectCommandError, ProjectDomainAssetReference};

pub fn fixture_graph() -> GraphTarget {
    let mut ids = SequenceIdGenerator::new(94_700_000);
    GraphTarget::Definition {
        definition: ids.generate(),
        graph: ids.generate(),
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct AuthorProgramFixture {
    pub slot_id: BehaviorSlotId,
    pub schema_version: u32,
    pub behavior: EmbeddedBehavior<ProjectDomainAssetReference, NoLocalTarget>,
    pub main_graph: GraphId,
}
pub fn fixture_decode(bytes: &[u8]) -> Result<AuthorProgramFixture, ProjectCommandError> {
    let program = decode_program(bytes)?;
    let definition = program
        .attachment
        .inline_definition()
        .expect("fixture owns Inline body")
        .clone();
    Ok(AuthorProgramFixture {
        slot_id: program.attachment.slot_id,
        schema_version: program.schema_version,
        behavior: EmbeddedBehavior {
            definition,
            slot: program.attachment.slot,
        },
        main_graph: program.main_graph,
    })
}
pub fn fixture_encode(source: &AuthorProgramFixture) -> Result<Vec<u8>, ProjectCommandError> {
    let slot = source.slot_id;
    encode_program(&BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(slot, source.behavior.clone()),
        source.main_graph,
    ))
}
pub trait FixtureAdapter {
    fn encode(&self, editor: &BlueprintEditor) -> Result<Vec<u8>, ProjectCommandError>;
    fn decode(&self, bytes: &[u8]) -> Result<BlueprintEditor, ProjectCommandError>;
    fn fixture_decode(&self, bytes: &[u8]) -> Result<AuthorProgramFixture, ProjectCommandError> {
        fixture_decode(bytes)
    }
    fn fixture_encode(
        &self,
        source: &AuthorProgramFixture,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        fixture_encode(source)
    }
}
impl FixtureAdapter for BlueprintProjectAdapter {
    fn encode(&self, editor: &BlueprintEditor) -> Result<Vec<u8>, ProjectCommandError> {
        let GraphTarget::Definition { definition, graph } = fixture_graph();
        let mut body = BlueprintDefinition::new(definition);
        body.graphs.push(GraphDefinition {
            id: graph,
            name: "Fixture".into(),
            locals: vec![],
            data: editor.to_graph_data().map_err(|e| {
                ProjectCommandError::new(
                    cell_project::ProjectErrorCode::InvalidRequest,
                    e.to_string(),
                )
            })?,
        });
        fixture_encode(&AuthorProgramFixture {
            slot_id: NamespacedIdGenerator::new(definition.into_raw()).derive("fixture-slot"),
            schema_version: program_document::BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            behavior: EmbeddedBehavior {
                definition: body,
                slot: Default::default(),
            },
            main_graph: graph,
        })
    }
    fn decode(&self, bytes: &[u8]) -> Result<BlueprintEditor, ProjectCommandError> {
        self.decode_graph(bytes, None).map(|(_, editor)| editor)
    }
}

/// Exact, deterministic code source for compiler fixtures; instance bindings stay outside code.
pub fn fixture_source(owner: blueprint::SourceOwner) -> blueprint::DefinitionSourceKey {
    blueprint::DefinitionSourceKey {
        resource: blueprint::FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: blueprint::ResourceKind::Blueprint,
            version: blueprint::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [7; 32],
            },
        },
        definition: owner.definition,
    }
}
