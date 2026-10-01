//! Strict schema-3 standalone codec. Legacy model encoding cannot rewrite this format.
use crate::behavior::*;
use crate::*;
use cell_id::CellId;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoLocalTarget {}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegacyViewSeed {
    pub origin: [f32; 2],
    pub zoom: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandaloneBlueprintDocument {
    pub schema_version: u32,
    pub behavior: EmbeddedBehavior<ProjectDomainAssetReference, NoLocalTarget>,
    pub main_graph: GraphId,
    pub legacy_view: Option<LegacyViewSeed>,
}
pub struct StandaloneBehaviorHost;
impl BehaviorHost<ProjectDomainAssetReference, NoLocalTarget> for StandaloneBehaviorHost {
    fn local_from_reference(&self, _: &SemanticRef) -> Result<NoLocalTarget, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "standalone Blueprint has no host-local author objects",
        ))
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&NoLocalTarget>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        if target.is_some() || !["blueprint.ready", "blueprint.closed"].contains(&event) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "unsupported standalone Blueprint lifecycle event",
            ));
        }
        Ok(Vec::new())
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<ProjectDomainAssetReference, ProjectCommandError> {
        parse_resource_reference(value)
    }
    fn validate_resource(
        &self,
        _: &ProjectDomainAssetReference,
    ) -> Result<(), ProjectCommandError> {
        Ok(())
    }
    fn validate_local(&self, local: &NoLocalTarget) -> Result<(), ProjectCommandError> {
        match *local {}
    }
}
impl StandaloneBlueprintDocument {
    pub fn validate(&self) -> Result<(), ProjectCommandError> {
        if self.schema_version != 3 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "unsupported standalone Blueprint schema",
            ));
        }
        if crate::uses_reuse_features(&self.behavior.definition) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "NeedsMigration: Blueprint4 required for M7 reuse/compound facts",
            ));
        }
        validate_behavior_content(&self.behavior, &StandaloneBehaviorHost)?;
        if self.behavior.definition.graph(self.main_graph).is_none() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "standalone main graph is missing",
            ));
        }
        if self.legacy_view.is_some_and(|view| {
            !view.zoom.is_finite()
                || view.zoom <= 0.
                || view.origin.iter().any(|value| !value.is_finite())
        }) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid legacy view seed",
            ));
        }
        Ok(())
    }
}
pub fn decode_definition(bytes: &[u8]) -> Result<StandaloneBlueprintDocument, ProjectCommandError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "Blueprint document exceeds 32 MiB",
        ));
    }
    let document: StandaloneBlueprintDocument = serde_json::from_slice(bytes).map_err(|error| {
        ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
    })?;
    document.validate()?;
    Ok(document)
}
pub fn encode_definition(
    document: &StandaloneBlueprintDocument,
) -> Result<Vec<u8>, ProjectCommandError> {
    document.validate()?;
    let bytes = serde_json::to_vec_pretty(document).map_err(|error| {
        ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
    })?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "Blueprint document exceeds 32 MiB",
        ));
    }
    Ok(bytes)
}
pub fn empty_definition(document: CellId) -> StandaloneBlueprintDocument {
    let behavior = crate::behavior::deterministic_initial_behavior(document);
    let main_graph = behavior.definition.graphs[0].id;
    StandaloneBlueprintDocument {
        schema_version: 3,
        behavior,
        main_graph,
        legacy_view: None,
    }
}
