//! Author host contract for a standalone current Blueprint program.
use crate::behavior::*;
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NoLocalTarget {}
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
