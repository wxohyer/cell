//! Schema 4 program attachments. Ordinary schema 2/3 saves never enter this codec.
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintProgramDocument {
    pub schema_version: u32,
    pub attachment: BehaviorAttachment<ProjectDomainAssetReference, NoLocalTarget>,
    pub main_graph: GraphId,
    pub legacy_view: Option<LegacyViewSeed>,
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
impl BlueprintProgramDocument {
    pub fn validate(&self) -> Result<(), ProjectCommandError> {
        if self.schema_version != 4 {
            return Err(invalid("unsupported Blueprint program schema"));
        }
        blueprint_definition::validate_unresolved_attachment(&self.attachment, Default::default())
            .map_err(|e| invalid(e.to_string()))?;
        if let Some(definition) = self.attachment.inline_definition() {
            crate::behavior::validate_behavior_parts(
                definition,
                &self.attachment.slot,
                &StandaloneBehaviorHost,
            )?;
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
        if self.legacy_view.is_some_and(|s| {
            !s.zoom.is_finite() || s.zoom <= 0. || s.origin.iter().any(|x| !x.is_finite())
        }) {
            return Err(invalid("invalid legacy view"));
        }
        Ok(())
    }
    pub fn from_legacy(
        document: StandaloneBlueprintDocument,
        slot_id: BehaviorSlotId,
    ) -> Result<Self, ProjectCommandError> {
        document.validate()?;
        let result = Self {
            schema_version: 4,
            attachment: BehaviorAttachment::from_inline(slot_id, document.behavior),
            main_graph: document.main_graph,
            legacy_view: document.legacy_view,
        };
        result.validate()?;
        Ok(result)
    }
}
pub fn decode_program(bytes: &[u8]) -> Result<BlueprintProgramDocument, ProjectCommandError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "program exceeds 32MiB",
        ));
    }
    let document: BlueprintProgramDocument =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    document.validate()?;
    Ok(document)
}
pub fn encode_program(document: &BlueprintProgramDocument) -> Result<Vec<u8>, ProjectCommandError> {
    document.validate()?;
    let bytes = serde_json::to_vec_pretty(document).map_err(|e| invalid(e.to_string()))?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "program exceeds 32MiB",
        ));
    }
    Ok(bytes)
}
