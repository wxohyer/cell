//! Author host contract for a standalone current Blueprint program.
use crate::behavior::*;
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum NoLocalTarget {}
pub struct StandaloneBehaviorHost;
impl BehaviorHost<ProjectDomainAssetReference, NoLocalTarget> for StandaloneBehaviorHost {
    fn is_ui_resource_binding(
        &self,
        _: BindingId,
        resource: Option<&ProjectDomainAssetReference>,
    ) -> bool {
        resource.is_some_and(|resource| matches!(&resource.expected_kind, Some(db::AssetKind::Custom(kind)) if kind == "ui"))
    }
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
        if target.is_some()
            || (!["blueprint.ready", "blueprint.closed"].contains(&event)
                && BlueprintInputEvent::from_host_event(event).is_none())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "unsupported standalone Blueprint host event",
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

/// 正式Project消费者只借已经由原preparation预算建立的不可变目录。
/// 生命周期事件与资源规则仍使用同一Standalone领域Host，不另设存储规则。
pub(crate) struct PreparedProgramHost<'a> {
    pub(crate) catalog: &'a [blueprint::HostOperationSpec],
    pub(crate) registry: &'a BlueprintNodeRegistry,
}
impl BehaviorHost<ProjectDomainAssetReference, NoLocalTarget> for PreparedProgramHost<'_> {
    // This private host's snapshot consumers are the enclosing Program
    // snapshot/apply/query kernels. They retain the final canonicalize call.
    fn defer_snapshot_node_order(&self) -> bool {
        true
    }

    fn host_operation_specs(&self) -> std::borrow::Cow<'_, [blueprint::HostOperationSpec]> {
        std::borrow::Cow::Borrowed(self.catalog)
    }
    fn semantic_registry(&self) -> Option<&BlueprintNodeRegistry> {
        Some(self.registry)
    }
    fn is_ui_resource_binding(
        &self,
        binding: BindingId,
        resource: Option<&ProjectDomainAssetReference>,
    ) -> bool {
        StandaloneBehaviorHost.is_ui_resource_binding(binding, resource)
    }
    fn local_from_reference(
        &self,
        reference: &SemanticRef,
    ) -> Result<NoLocalTarget, ProjectCommandError> {
        StandaloneBehaviorHost.local_from_reference(reference)
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&NoLocalTarget>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        StandaloneBehaviorHost.event_schema(event, target)
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<ProjectDomainAssetReference, ProjectCommandError> {
        StandaloneBehaviorHost.resource_from_value(value)
    }
    fn validate_resource(
        &self,
        value: &ProjectDomainAssetReference,
    ) -> Result<(), ProjectCommandError> {
        StandaloneBehaviorHost.validate_resource(value)
    }
    fn validate_local(&self, value: &NoLocalTarget) -> Result<(), ProjectCommandError> {
        StandaloneBehaviorHost.validate_local(value)
    }
}
