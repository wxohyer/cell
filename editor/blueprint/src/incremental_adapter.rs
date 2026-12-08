//! Indexed, structurally shared author bodies. The byte projection is owned by Project.
//! Topology-preserving node/declaration fields and sparse member moves use this reducer.
use crate::*;
use cell_project::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectDomainDeltaResult,
    ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticRef, SemanticValue,
};
use db::AssetId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(crate) const PROGRAM_SCHEMA: &str = "cell.blueprint.program-working.v1";
pub(crate) const LIBRARY_SCHEMA: &str = "cell.blueprint.library-working.v1";
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_DELTA_BYTES: usize = 64 * 1024;
const MAX_DIFF_BYTES: usize = 128 * 1024;
const MAX_MOVE_DELTA_BYTES: usize = 4 * 1024 * 1024;
const MAX_MOVE_DIFF_BYTES: usize = 8 * 1024 * 1024;
#[path = "incremental_adapter/common_mutation_plan.rs"]
mod common_mutation_plan;
#[path = "incremental_adapter/cost_math.rs"]
pub(crate) mod cost_math;
#[path = "embedded_incremental_adapter.rs"]
mod embedded;
#[path = "incremental_adapter/node_budget.rs"]
pub(crate) mod node_budget;
#[path = "incremental_adapter/node_delete.rs"]
pub(crate) mod node_delete;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "incremental_adapter/node_delete_scale_tests.rs"]
mod node_delete_scale_tests;
#[path = "incremental_adapter/node_insert.rs"]
pub(crate) mod node_insert;
#[path = "incremental_adapter/node_projection_metrics.rs"]
mod node_projection_metrics;
#[path = "incremental_adapter/pin_shape.rs"]
pub(crate) mod pin_shape;
#[cfg(test)]
#[path = "incremental_adapter/property_tests.rs"]
mod property_tests;
#[path = "incremental_adapter/signature_cache_budget.rs"]
mod signature_cache_budget;
#[path = "incremental_adapter/signature_construction.rs"]
mod signature_construction;
#[path = "incremental_adapter/signature_metrics.rs"]
mod signature_metrics;
#[path = "incremental_adapter/topology.rs"]
mod topology;
#[path = "incremental_adapter/wire_kernel.rs"]
mod wire_kernel;
#[path = "incremental_adapter/wire_patch.rs"]
pub(crate) mod wire_patch;
#[path = "incremental_adapter/wire_state.rs"]
mod wire_state;
pub use embedded::{
    EmbeddedBlueprintHost, open_embedded_blueprint_working_state,
    validate_persisted_blueprint_delta,
};

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn json<T: Serialize>(value: &T) -> Result<serde_json::Value, ProjectCommandError> {
    serde_json::to_value(value).map_err(|error| invalid(error.to_string()))
}
/// Floating point PartialEq treats signed zeros as equal. Author JSON retains
/// their signs, so touched fields/nodes need exact wire equality as well.
fn exact_json_eq<T: Serialize + PartialEq>(left: &T, right: &T) -> bool {
    left == right
        && serde_json::to_vec(left).expect("typed local field")
            == serde_json::to_vec(right).expect("typed local field")
}
fn json_len<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value)
        .expect("validated node data")
        .len()
}
fn name(value: &str) -> cell_semantics::SemanticName {
    value.parse().expect("built-in name")
}

/// Exact local pretty contribution. Streaming keeps this a borrowed record
/// pass; no String, Value, complete document or snapshot is constructed.
fn pretty_record_contribution<T: Serialize>(value: &T, indent: usize) -> usize {
    struct Counter {
        bytes: usize,
        lines: usize,
    }
    impl std::io::Write for Counter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes = self
                .bytes
                .checked_add(bytes.len())
                .ok_or_else(|| std::io::Error::other("pretty record count overflow"))?;
            self.lines = self
                .lines
                .checked_add(bytes.iter().filter(|byte| **byte == b'\n').count())
                .ok_or_else(|| std::io::Error::other("pretty record lines overflow"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = Counter { bytes: 0, lines: 0 };
    serde_json::to_writer_pretty(&mut out, value).expect("validated local record");
    out.bytes
        .checked_add(
            out.lines
                .checked_mul(indent)
                .expect("bounded local indentation"),
        )
        .expect("bounded local contribution")
}

const ATTACHMENT_DEFINITION_INDENT: usize = 6;
const DEFINITION_COMPONENT_SCHEMA: &str = "cell.blueprint.definition";

enum Document {
    Program(BlueprintProgramDocument),
    Library(library_document::LibraryDocument),
    Definition(BlueprintDefinition),
}
impl Document {
    fn definition(&self) -> &BlueprintDefinition {
        match self {
            Self::Program(document) => document
                .attachment
                .inline_definition()
                .expect("inline author body"),
            Self::Library(document) => &document.definition,
            Self::Definition(definition) => definition,
        }
    }
    fn validate_library_context(
        &self,
        schema: &BlueprintDefinition,
        property: &NodeProperty,
        binding_kind: impl Fn(BindingId) -> Option<BindingKind>,
    ) -> Result<(), ProjectCommandError> {
        let NodeProperty::LibraryCall(call) = property else {
            return Ok(());
        };
        schema
            .validate_library_context_with_bindings(call, binding_kind)
            .map_err(|error| invalid(error.to_string()))?;
        if let Some(blueprint_definition::LibraryContextTarget::PublicInterface { import }) =
            call.context_target
        {
            let binding = schema
                .imports
                .iter()
                .find(|candidate| candidate.id == import)
                .ok_or_else(|| invalid("public library context import missing"))?
                .binding;
            let valid = match self {
                Self::Program(document) => document.attachment.slot.resources.get(&binding).is_some_and(|resource|
                    matches!(&resource.expected_kind, Some(db::AssetKind::Custom(kind)) if kind == "ui")),
                Self::Library(document) => matches!(document.requirements.bindings.get(&binding), Some(blueprint_definition::BindingRequirement::Resource { resource_kind: blueprint_definition::ResourceKind::Ui, .. })),
                // Embedded shell verifies its immutable resource metadata independently.
                Self::Definition(_) => true,
            };
            if !valid {
                return Err(invalid(
                    "public library context requires a UI resource declaration",
                ));
            }
        }
        if let Self::Library(document) = self {
            let (_, spec, _) = schema
                .library_callable(call)
                .map_err(|error| invalid(error.to_string()))?;
            if let Some(expected) = spec
                .host_context
                .and_then(|context| context.bound_object_kind())
            {
                if expected == blueprint_definition::ObjectKind::Animator
                    && document.requirements.host_kind
                        != blueprint_definition::LibraryHostKind::Scene
                {
                    return Err(invalid("Animator library context requires a Scene host"));
                }
                if let Some(blueprint_definition::LibraryContextTarget::Binding { binding }) =
                    call.context_target
                    && document.requirements.bindings.get(&binding)
                        != Some(&blueprint_definition::BindingRequirement::Local {
                            object_kind: expected,
                        })
                {
                    return Err(invalid(
                        "library object context requires the exact abstract target category",
                    ));
                }
            }
        }
        Ok(())
    }
    fn with_definition(&self, edit: impl FnOnce(&mut BlueprintDefinition)) -> Vec<u8> {
        match self {
            Self::Program(document) => {
                let mut document = document.clone();
                let BehaviorSource::Inline { definition } = &mut document.attachment.source else {
                    unreachable!()
                };
                edit(definition);
                serde_json::to_vec_pretty(&document).expect("validated program body")
            }
            Self::Library(document) => {
                let mut document = document.clone();
                edit(&mut document.definition);
                serde_json::to_vec_pretty(&document).expect("validated Library body")
            }
            Self::Definition(definition) => {
                let mut definition = definition.clone();
                edit(&mut definition);
                serde_json::to_vec_pretty(&definition).expect("validated embedded definition")
            }
        }
    }
}

use blueprint_definition::author_collections::{
    CollectionEditStats, MemberBudget, PersistentAuthorMap,
};
#[path = "declaration_members.rs"]
mod declaration_members;
use declaration_members::{DeclarationMembers, DeclarationTarget, declaration_target};
type GroupTables =
    PersistentAuthorMap<GraphId, PersistentAuthorMap<PresentationId, CollapsedGroup>>;

type NodeKey = (GraphId, NodeId);
#[path = "incremental_adapter/definition_declaration_store.rs"]
mod definition_declaration_store;
#[path = "incremental_adapter/definition_declarations.rs"]
mod definition_declarations;
pub(crate) use definition_declarations::program_input_events::validate_program_declaration_delta;
pub use definition_declarations::SequenceLibraryGrowth;
#[path = "incremental_adapter/definition_record_witness.rs"]
mod definition_record_witness;
pub use definition_record_witness::{
    BlueprintDefinitionRecordChange, BlueprintDefinitionRecordKey, BlueprintDefinitionWitnessShape,
};
#[path = "incremental_adapter/current_members.rs"]
mod current_members;
#[path = "incremental_adapter/definition_headers.rs"]
mod definition_headers;
#[path = "incremental_adapter/definition_identities.rs"]
mod definition_identities;
#[path = "incremental_adapter/definition_library_sources.rs"]
mod definition_library_sources;
#[path = "incremental_adapter/definition_metadata.rs"]
mod definition_metadata;
#[path = "incremental_adapter/definition_node_users.rs"]
mod definition_node_users;
#[path = "incremental_adapter/definition_presentation_records.rs"]
mod definition_presentation_records;
#[path = "incremental_adapter/definition_signatures.rs"]
mod definition_signatures;
#[path = "incremental_adapter/node_indexes.rs"]
mod node_indexes;
use blueprint_definition::author_collections::stable_order as ordered_members;
type NodeMembers = ordered_members::OrderedMembers<NodeId, NodeImage>;
type NodeTables = PersistentAuthorMap<GraphId, NodeMembers>;

enum OriginalBytes {
    Owned(Vec<u8>),
    Shared(Arc<Vec<u8>>),
}

const _: () = {
    use std::mem::{align_of, size_of};
    assert!(size_of::<OriginalBytes>() == size_of::<Vec<u8>>());
    assert!(align_of::<OriginalBytes>() == align_of::<Vec<u8>>());
};

impl OriginalBytes {
    fn as_vec(&self) -> &Vec<u8> {
        match self {
            Self::Owned(bytes) => bytes,
            Self::Shared(bytes) => bytes.as_ref(),
        }
    }

    fn len(&self) -> usize {
        self.as_vec().len()
    }

    fn shared_allocation_upper() -> u64 {
        use std::mem::{align_of, size_of};
        (size_of::<Vec<u8>>() + 2 * size_of::<usize>() + align_of::<Vec<u8>>()) as u64
    }
}

struct Base {
    asset: AssetId,
    document: Document,
    original: OriginalBytes,
    locations: BTreeMap<NodeKey, (usize, usize)>,
    initial_nodes: NodeTables,
    initial_wires: Option<wire_state::ProgramWires>,
    required_enabled: BTreeSet<SemanticRef>,
    references: Vec<ProjectDomainAssetReference>,
    registry: Arc<BlueprintNodeRegistry>,
    retained_native: u64,
    // Numeric owning DTO size from the original cold visitor. Shared registry,
    // environment and persistent lookup roots are excluded from this metric.
    author_document_native: u64,
    create_profiles: node_budget::CreateProfiles,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
}

#[derive(Clone)]
struct NodeImage {
    node: Arc<NodeData>,
    presentation: Option<NodePresentation>,
}
impl PartialEq for NodeImage {
    fn eq(&self, other: &Self) -> bool {
        exact_json_eq(&self.presentation, &other.presentation)
            && (Arc::ptr_eq(&self.node, &other.node)
                || exact_json_eq(self.node.as_ref(), other.node.as_ref()))
    }
}

#[derive(Clone)]
struct Working {
    base: Arc<Base>,
    node_tables: NodeTables,
    node_indexes: Option<node_insert::NodeIndexes>,
    signature_metrics: Option<Arc<signature_metrics::SignatureMetrics>>,
    signature_native: u64,
    wires: Option<wire_state::ProgramWires>,
    changed_nodes: PersistentAuthorMap<NodeKey, ()>,
    collection_edit_stats: CollectionEditStats,
    schema: &'static str,
    text_bytes: usize,
    encoded_upper_bound: usize,
    variables: DeclarationMembers<VariableDeclaration>,
    interfaces: DeclarationMembers<InterfaceDeclaration>,
    groups: GroupTables,
    library_epoch: Option<Arc<definition_library_sources::LibraryEpoch>>,
    witness_shapes: Option<Arc<definition_record_witness::WitnessRowShapes>>,
    headers: Option<Arc<definition_headers::Headers>>,
    current_members: current_members::CurrentMembers,
    aux_native: u64,
    retained_native: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "field", deny_unknown_fields)]
enum FieldDelta {
    Title {
        before: String,
        after: String,
    },
    Enabled {
        before: bool,
        after: bool,
    },
    Property {
        before: NodeProperty,
        after: NodeProperty,
    },
    LibraryErrorMode {
        before: Box<NodeData>,
        after: Box<NodeData>,
        before_presentation: Option<NodePresentation>,
        after_presentation: Option<NodePresentation>,
    },
    Presentation {
        before: Option<NodePresentation>,
        after: Option<NodePresentation>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeDelta {
    schema_version: u32,
    asset: AssetId,
    target: SemanticRef,
    edit: FieldDelta,
}

fn validate_presentation_edit(
    before: Option<&NodePresentation>,
    after: &NodePresentation,
    move_only: bool,
) -> Result<(), ProjectCommandError> {
    if !after.validate() || before.is_some_and(|before| !before.validate()) {
        return Err(invalid("invalid node presentation"));
    }
    if let Some(before) = before
        && before.size != after.size
    {
        let same_position = before.position.map(f32::to_bits) == after.position.map(f32::to_bits);
        let same_axis = before
            .size
            .iter()
            .zip(after.size)
            .any(|(old, new)| *old == new);
        if move_only || !same_position || !same_axis {
            return Err(invalid(
                "node presentation resize must change only one dimension",
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveDelta {
    target: SemanticRef,
    before: Option<NodePresentation>,
    after: NodePresentation,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBatch {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    moves: Vec<MoveDelta>,
    #[serde(default)]
    groups: Vec<GroupMoveDelta>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupMoveDelta {
    id: PresentationId,
    before: CollapsedGroup,
    after: CollapsedGroup,
}

#[derive(Serialize)]
struct GroupMoveImage<'a> {
    id: PresentationId,
    group: &'a CollapsedGroup,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
enum MemberFields {
    Variable {
        name: String,
        data_type: PinType,
        default: Option<AuthorValue>,
    },
    Interface {
        name: String,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberDelta {
    schema_version: u32,
    asset: AssetId,
    target: SemanticRef,
    member: String,
    before: MemberFields,
    after: MemberFields,
}

fn scalar(property: &NodeProperty) -> bool {
    matches!(
        property,
        NodeProperty::Float(_)
            | NodeProperty::Integer(_)
            | NodeProperty::Text(_)
            | NodeProperty::Object(_)
            | NodeProperty::Boolean(_)
            | NodeProperty::Color(_)
            | NodeProperty::Vector(_)
            | NodeProperty::Duration(_)
    )
}
fn fixed_property(property: &NodeProperty) -> bool {
    scalar(property) || matches!(property, NodeProperty::PrintString(_))
}
fn node_text(node: &NodeData) -> usize {
    node.text_bytes()
}


#[path = "incremental_adapter/definition_cause.rs"]
mod definition_cause;
#[path = "incremental_adapter/definition_query_cost.rs"]
mod definition_query_cost;
pub use definition_query_cost::BlueprintDefinitionQueryCost;
#[path = "incremental_adapter/definition_component.rs"]
mod definition_component;
#[cfg(test)]
#[path = "incremental_adapter/definition_component_tests.rs"]
mod definition_component_tests;
pub use definition_component::{
    BlueprintDefinitionEnvironment, PreparedDefinitionChange, validate_definition_record_delta,
};

#[path = "incremental_adapter/open_state.rs"]
mod open_state;
#[path = "incremental_adapter/working_core.rs"]
mod working_core;
#[path = "incremental_adapter/working_members.rs"]
mod working_members;
#[path = "incremental_adapter/working_moves.rs"]
mod working_moves;
#[path = "incremental_adapter/working_prepare_and_state.rs"]
mod working_prepare_and_state;
#[path = "incremental_adapter/working_projection.rs"]
mod working_projection;

#[allow(unused_imports)]
use open_state::{capture_definition_candidate, open, open_program_source, open_root, open_with_original};
#[allow(unused_imports)]
use working_moves::{RequestedMoves, requested_move_rows};
#[allow(unused_imports)]
use working_prepare_and_state::plan_node_resize;

#[cfg(test)]
pub(crate) use open_state::open_program;
pub(crate) use open_state::{
    open_library, open_program_shared_with_environment, open_program_with_environment,
    open_validated_program,
};
pub use working_projection::{
    BlueprintIncrementalTarget, BlueprintWorkingDefinition, BlueprintWorkingGraph,
    project_incremental_targets, project_working_definition, project_working_definition_for,
    project_working_graph, working_definition_from_component, working_definition_from_state,
};

#[cfg(test)]
thread_local! { static COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) }; }
fn count_decode() {
    crate::codec_work_observation::record(2);
    #[cfg(test)]
    COUNTS.with(|counts| {
        let (decode, encode) = counts.get();
        counts.set((decode + 1, encode));
    });
}
fn count_encode() {
    crate::codec_work_observation::record(3);
    #[cfg(test)]
    COUNTS.with(|counts| {
        let (decode, encode) = counts.get();
        counts.set((decode, encode + 1));
    });
}
#[cfg(test)]
#[path = "incremental_adapter_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "incremental_adapter/shared_original_tests.rs"]
mod shared_original_tests;

#[cfg(test)]
#[path = "library_incremental_tests.rs"]
mod library_incremental_tests;

#[cfg(test)]
#[path = "p2_collections_tests.rs"]
mod p2_collections_tests;

#[cfg(test)]
#[path = "p2_declaration_collection_tests.rs"]
mod p2_declaration_collection_tests;

#[cfg(test)]
#[path = "incremental_adapter/working_state_roots_tests.rs"]
mod working_state_roots_tests;
