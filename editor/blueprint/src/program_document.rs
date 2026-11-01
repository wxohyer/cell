//! Current Blueprint program format. Its required identity rejects all pre-baseline files.
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use serde::{Deserialize, Serialize};
pub const BLUEPRINT_PROGRAM_SCHEMA_ID: &str = "cell.blueprint_program";
pub const BLUEPRINT_PROGRAM_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintProgramDocument {
    pub schema_id: String,
    pub schema_version: u32,
    pub attachment: BehaviorAttachment<ProjectDomainAssetReference, NoLocalTarget>,
    pub main_graph: GraphId,
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
impl BlueprintProgramDocument {
    pub fn validate(&self) -> Result<(), ProjectCommandError> {
        self.validate_with_host(&StandaloneBehaviorHost)
    }
    pub(crate) fn validate_with_host(
        &self,
        host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
    ) -> Result<(), ProjectCommandError> {
        if self.schema_id != BLUEPRINT_PROGRAM_SCHEMA_ID
            || self.schema_version != BLUEPRINT_PROGRAM_SCHEMA_VERSION
        {
            return Err(invalid("unsupported Blueprint program schema"));
        }
        blueprint_definition::validate_unresolved_attachment(&self.attachment, Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        if let Some(definition) = self.attachment.inline_definition() {
            crate::behavior::validate_behavior_parts(definition, &self.attachment.slot, host)?;
            if definition.graph(self.main_graph).is_none() {
                return Err(invalid("program main graph missing"));
            }
            if definition
                .main_event_graph
                .is_some_and(|main| main != self.main_graph)
            {
                return Err(invalid(
                    "program main graph differs from the definition event canvas",
                ));
            }
        }
        Ok(())
    }
    pub fn new(
        attachment: BehaviorAttachment<ProjectDomainAssetReference, NoLocalTarget>,
        main_graph: GraphId,
    ) -> Self {
        Self {
            schema_id: BLUEPRINT_PROGRAM_SCHEMA_ID.into(),
            schema_version: BLUEPRINT_PROGRAM_SCHEMA_VERSION,
            attachment,
            main_graph,
        }
    }
}
pub fn decode_program(bytes: &[u8]) -> Result<BlueprintProgramDocument, ProjectCommandError> {
    decode_program_with_host(bytes, &StandaloneBehaviorHost)
}
pub(crate) fn decode_program_with_host(
    bytes: &[u8],
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<BlueprintProgramDocument, ProjectCommandError> {
    crate::codec_work_observation::record(0);
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "program exceeds 32MiB",
        ));
    }
    let document: BlueprintProgramDocument =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    document.validate_with_host(host)?;
    Ok(document)
}
pub fn encode_program(document: &BlueprintProgramDocument) -> Result<Vec<u8>, ProjectCommandError> {
    encode_program_with_host(document, &StandaloneBehaviorHost)
}
pub(crate) fn encode_program_with_host(
    document: &BlueprintProgramDocument,
    host: &impl crate::behavior::BehaviorHost<ProjectDomainAssetReference, NoLocalTarget>,
) -> Result<Vec<u8>, ProjectCommandError> {
    crate::codec_work_observation::record(1);
    document.validate_with_host(host)?;
    let bytes = serde_json::to_vec_pretty(document).map_err(|e| invalid(e.to_string()))?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "program exceeds 32MiB",
        ));
    }
    Ok(bytes)
}

/// Read-only context declaration metadata; the caller preserves the original owner lease.
pub fn library_binding_context(
    document: &BlueprintProgramDocument,
) -> crate::inspector_schema::LibraryBindingContext {
    let public_ui_imports = document.attachment.inline_definition().map(|definition|
        definition.imports.iter().filter(|import| document.attachment.slot.resources.get(&import.binding)
            .is_some_and(|resource| matches!(&resource.expected_kind, Some(db::AssetKind::Custom(kind)) if kind == "ui")))
            .map(|import| import.id).collect()).unwrap_or_default();
    crate::inspector_schema::LibraryBindingContext {
        host_kind: LibraryHostKind::Blueprint,
        bindings: Default::default(),
        public_ui_imports,
    }
}
