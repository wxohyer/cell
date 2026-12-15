//! 宿主共享行为作者门面：拆分校验、语义快照、Schema 值转换、请求规划与内容变更子模块。
use crate::*;
pub use blueprint::{HostOperationSpec, builtin_operation_specs};
use cell_id::{CellId, NamespacedIdGenerator};
#[cfg(test)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[path = "behavior_author_identity.rs"]
pub mod author_identity;
#[path = "graph_actions.rs"]
pub mod graph_actions;
use cell_project::{ProjectCommandError, ProjectDomainSchema, ProjectErrorCode};
use cell_semantics::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[cfg(test)]
#[path = "schema_cache_tests.rs"]
mod schema_cache_tests;

pub trait BehaviorHost<R, L> {
    /// Definition-only library hosts validate an abstract parameter, never a
    /// live Widget. Actual owner hosts keep the default missing-target error.
    fn abstract_binding_for_local(&self, _target: &L) -> Option<BindingId> {
        None
    }
    fn abstract_local(&self, _binding: BindingId) -> Result<Option<L>, ProjectCommandError> {
        Ok(None)
    }

    /// Owning endpoint policy for contextual library calls, independent of ordinary Host nodes.
    fn library_host_kind(&self) -> Option<blueprint_definition::LibraryHostKind> {
        None
    }

    /// Author resource contract only; this never resolves a runtime receiver.
    fn is_ui_resource_binding(&self, _binding: BindingId, _resource: Option<&R>) -> bool {
        false
    }

    fn host_operation_specs(&self) -> std::borrow::Cow<'_, [blueprint::HostOperationSpec]> {
        std::borrow::Cow::Owned(blueprint::builtin_operation_specs())
    }
    fn semantic_registry(&self) -> Option<&BlueprintNodeRegistry> {
        None
    }
    /// Only the private Program composition host defers intermediate node
    /// ordering. Independent snapshots keep their canonical public order.
    fn defer_snapshot_node_order(&self) -> bool {
        false
    }

    fn local_from_reference(&self, reference: &SemanticRef) -> Result<L, ProjectCommandError>;
    /// Whether two validated local references should share a declaration.
    /// Hosts which allow independent rebinding keep independent slots.
    fn share_local_reference(&self, _existing: &L, _incoming: &L) -> bool {
        false
    }
    fn local_matches_reference(
        &self,
        _local: &L,
        _reference: &SemanticRef,
    ) -> Result<bool, ProjectCommandError> {
        Err(failure("host local reference equality unavailable"))
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&L>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError>;
    /// Missing author-local targets stay saveable only when the host validates
    /// the retained event vocabulary and parameter shape without a live target.
    fn validate_unbound_event(
        &self,
        _event: &str,
        _parameters: &[PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        Err(failure("event target binding is missing"))
    }
    fn resource_from_value(&self, value: &SemanticValue) -> Result<R, ProjectCommandError>;
    fn validate_resource(&self, resource: &R) -> Result<(), ProjectCommandError>;
    fn validate_local(&self, target: &L) -> Result<(), ProjectCommandError>;
    fn validate_local_query(
        &self,
        _target: &L,
        _operation: blueprint::HostOperation,
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "host local query capability unavailable",
        ))
    }
    fn local_object_kind(&self, _target: &L) -> Result<ObjectKind, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "host local category introspection unavailable",
        ))
    }
}
const OWNER_ACTIONS_PRESENT: &[&str] = &[
    "behavior.ensure",
    "behavior.remove",
    "behavior.event_handler_ensure",
    "behavior.event_handler_bind",
];
const OWNER_ACTIONS_EMPTY: &[&str] = &["behavior.ensure", "behavior.event_handler_ensure"];
const DEFINITION_ACTIONS: &[&str] = &[
    "behavior.graph_create",
    "behavior.function_create",
    "behavior.task_create",
    "behavior.variable_create",
    "behavior.event_create",
    "behavior.interface_create",
    "behavior.binding_create",
    "behavior.import_create",
];
const GRAPH_BEHAVIOR_ACTIONS: &[&str] = &[
    "behavior.graph_delete",
    "behavior.graph_rename",
    "behavior.graph_actions",
    "behavior.local_reference_create",
    "behavior.host_node_create",
    "blueprint.library_call_create",
];
const VARIABLE_ACTIONS: &[&str] = &[
    "behavior.variable_set",
    "behavior.variable_delete",
    "behavior.slot_initial_set",
    "behavior.slot_initial_remove",
];
const EVENT_ACTIONS: &[&str] = &["behavior.event_set", "behavior.event_delete"];
const INTERFACE_ACTIONS: &[&str] = &["behavior.interface_set", "behavior.interface_delete"];
const RESOURCE_BINDING_ACTIONS: &[&str] = &["behavior.binding_remove", "behavior.resource_bind"];
const LOCAL_BINDING_ACTIONS: &[&str] = &["behavior.binding_remove", "behavior.local_bind"];
const HANDLER_ACTIONS: &[&str] = &["behavior.handler_remove"];

pub struct BehaviorApplyResult<R, L> {
    pub behavior: Option<EmbeddedBehavior<R, L>>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}
fn failure(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn definition_error(error: DefinitionError) -> ProjectCommandError {
    ProjectCommandError::new(
        if error == DefinitionError::Budget {
            ProjectErrorCode::BudgetExceeded
        } else {
            ProjectErrorCode::InvalidRequest
        },
        error.to_string(),
    )
}
fn name(value: &str) -> SemanticName {
    value.parse().expect("built-in behavior name")
}
pub fn behavior_owner_ref(document: CellId) -> SemanticRef {
    SemanticRef::document_path(
        name("behavior.owner"),
        document,
        SemanticPath::new("behavior").unwrap(),
    )
}
pub fn definition_ref(document: CellId, id: DefinitionId) -> SemanticRef {
    SemanticRef::document_path(
        name("blueprint.definition"),
        document,
        SemanticPath::new(format!("behavior/{id}")).unwrap(),
    )
}

mod content_mutations;
mod request_planning;
mod schema_and_values;
mod snapshot;
mod validation;

use content_mutations::*;
use request_planning::*;
use schema_and_values::*;
#[cfg(test)]
use snapshot::*;

pub use content_mutations::{
    declaration_port_ref, host_operation_inventory, remap_embedded_behavior,
    remap_embedded_behavior_with_sources, resource_reference_semantic,
};
pub(crate) use content_mutations::query_owner_actions;

pub use request_planning::{apply_behavior_request, apply_behavior_request_with_sources};
pub(crate) use request_planning::{
    AppendedDeclaration, appended_declaration,
    apply_behavior_request_with_sources_and_pin_identity, bind_event_plan, ensure_input,
    fresh_callable, interface_value, mutate_behavior_parts_with_sources, optional_node_position,
    variable_value,
};

pub use schema_and_values::{
    author_value_semantic, behavior_operation_schema, data_type_name,
    deterministic_initial_behavior, fresh_author_behavior, parse_author_value, parse_data_type,
    prepare_authoring_environment,
};
#[cfg(test)]
pub(crate) use schema_and_values::behavior_operation_schema_base_ref;
pub(crate) use schema_and_values::{
    argument, behavior_operation_schema_ref, convert_author_default, member_id, optional_text,
    ports, reference_argument, required_text,
};

pub use snapshot::{
    expected_graph_record_diff, member_ref, normalize_graph_node,
    prune_behavior_snapshot_for_query, shared_behavior_snapshot,
};
#[cfg(test)]
pub(crate) use snapshot::normalize_author_node_row;
pub(crate) use snapshot::{
    event_snapshot_node, graph_snapshot_nodes, handler_snapshot_node, interface_snapshot_nodes,
    variable_snapshot_node,
};

pub use validation::{
    parse_resource_reference, validate_behavior, validate_behavior_content,
    validate_behavior_parts,
};
pub(crate) use validation::{
    validate_behavior_host, validate_handler_host, validate_handler_target,
    validate_library_node_target,
};
