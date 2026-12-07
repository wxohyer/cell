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

#[cfg(test)]
pub(crate) fn open_program(
    asset: AssetId,
    bytes: &[u8],
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    // 显式纯候选入口；正式ProjectAdapter只调用下方带已准备env的入口。
    open_program_with_environment(
        asset,
        bytes,
        node_budget::domain_environment::PreparedEnvironment::utility_only()?,
    )
}
pub(crate) fn open_program_with_environment(
    asset: AssetId,
    bytes: &[u8],
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    open_program_source(asset, bytes, environment, None)
}

pub(crate) fn open_program_shared_with_environment(
    asset: AssetId,
    bytes: Arc<Vec<u8>>,
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    // 不把调用方多余的 capacity 变为新的 Base 长期责任。
    if bytes.capacity() != bytes.len() {
        return open_program_with_environment(asset, bytes.as_slice(), environment);
    }
    open_program_source(asset, bytes.as_slice(), environment, Some(bytes.clone()))
}

fn open_program_source(
    asset: AssetId,
    bytes: &[u8],
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_decode();
    let document = crate::program_document::decode_program_with_host(
        bytes,
        &crate::standalone_host::PreparedProgramHost {
            catalog: environment.catalog(),
            registry: environment.registry(),
        },
    )?;
    open_validated_program(asset, bytes, document, environment, original)
}

pub(crate) fn open_validated_program(
    asset: AssetId,
    bytes: &[u8],
    document: BlueprintProgramDocument,
    environment: Arc<node_budget::domain_environment::PreparedEnvironment>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    if document.attachment.inline_definition().is_none() {
        return Ok(None);
    }
    let mut references: Vec<_> = document
        .attachment
        .slot
        .resources
        .values()
        .cloned()
        .collect();
    references.extend(public_interface::definition_referenced_assets(
        document.attachment.inline_definition().unwrap(),
    ));
    open_with_original(
        asset,
        bytes,
        Document::Program(document),
        references,
        PROGRAM_SCHEMA,
        Some(environment),
        original,
    )
    .map(Some)
}
pub(crate) fn open_library(
    asset: AssetId,
    bytes: &[u8],
    references: Vec<ProjectDomainAssetReference>,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    count_decode();
    let document = library_document::decode_library(bytes)?;
    open(
        asset,
        bytes,
        Document::Library(document),
        references,
        LIBRARY_SCHEMA,
        None,
    )
    .map(Some)
}
fn open(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    open_with_original(
        asset,
        bytes,
        document,
        references,
        schema,
        environment,
        None,
    )
}

fn open_with_original(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    Ok(open_root(
        asset,
        bytes,
        document,
        references,
        schema,
        environment,
        original,
    )?)
}
fn open_root(
    asset: AssetId,
    bytes: &[u8],
    document: Document,
    references: Vec<ProjectDomainAssetReference>,
    schema: &'static str,
    environment: Option<Arc<node_budget::domain_environment::PreparedEnvironment>>,
    original: Option<Arc<Vec<u8>>>,
) -> Result<Arc<Working>, ProjectCommandError> {
    let definition = document.definition();
    let opening_root = match document {
        Document::Program(_) => Some(node_budget::OpeningRoot::Program),
        Document::Definition(_) if environment.is_some() => {
            Some(node_budget::OpeningRoot::Definition)
        }
        _ => None,
    };
    let indexed = opening_root.is_some();
    let opening = opening_root
        .map(|root| {
            node_budget::opening_analysis_for(
                bytes,
                environment
                    .as_ref()
                    .ok_or_else(|| invalid("indexed definition environment missing"))?,
                root,
                |_| Ok(()),
            )
        })
        .transpose()?;
    let mut locations = BTreeMap::new();
    let mut node_tables = NodeTables::default();
    let mut required_enabled = BTreeSet::new();
    let mut text_bytes = 0;
    for (graph_index, graph) in definition.graphs.iter().enumerate() {
        // This is the exact cold Definition rule: a graph containing its
        // FunctionEntry must retain enabled Entry and Return endpoints. Typed
        // node/declaration effects cannot change graph membership or templates.
        let function_graph = graph
            .data
            .nodes
            .iter()
            .any(|node| node.template == NodeTemplate::FunctionEntry);
        let mut members = NodeMembers::default();
        text_bytes += graph.name.len();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: graph.id,
        };
        for (node_index, node) in graph.data.nodes.iter().enumerate() {
            if !indexed {
                locations.insert((graph.id, node.id), (graph_index, node_index));
            }
            text_bytes += node_text(node);
            if function_graph
                && matches!(
                    node.template,
                    NodeTemplate::FunctionEntry | NodeTemplate::Return
                )
            {
                required_enabled.insert(node_semantic_ref(asset.into_raw(), target, node.id));
            }
            let image = NodeImage {
                node: Arc::new(node.clone()),
                presentation: graph.data.presentation.nodes.get(&node.id).cloned(),
            };
            members = members
                .append_new(node.id, Arc::new(image), MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("cold node identity/order table invalid"))?
                .0;
        }
        node_tables = node_tables.inserted(graph.id, members).0;
    }
    // Pretty-print expansion is measured once at the cold boundary. Subsequent
    // constant-shape field substitutions adjust their exact serialized length.
    count_encode();
    // 借用同一 pretty 编码流精确计长，不为长度复制全文或构造正文 Vec。
    let canonical_len = match &document {
        Document::Program(document) => pretty_record_contribution(document, 0),
        Document::Library(document) => pretty_record_contribution(document, 0),
        Document::Definition(definition) => pretty_record_contribution(
            definition,
            if indexed {
                ATTACHMENT_DEFINITION_INDENT
            } else {
                0
            },
        ),
    };
    if canonical_len > MAX_BODY_BYTES {
        return Err(invalid("typed document exceeds byte budget"));
    }
    let variables = DeclarationMembers::from_values(&document.definition().variables)?;
    let interfaces = DeclarationMembers::from_values(&document.definition().interfaces)?;
    let mut groups = GroupTables::default();
    for graph in &document.definition().graphs {
        let mut entries = PersistentAuthorMap::default();
        for (id, group) in &graph.data.presentation.groups {
            entries = entries.inserted(*id, group.clone()).0;
        }
        groups = groups.inserted(graph.id, entries).0;
    }
    let current_members = current_members::CurrentMembers::cold(definition)?;
    let node_indexes = if indexed {
        Some(node_insert::NodeIndexes::cold_for(
            definition,
            matches!(opening_root, Some(node_budget::OpeningRoot::Definition)),
        )?)
    } else {
        None
    };
    let wires = if indexed {
        Some(wire_state::ProgramWires::cold(definition)?)
    } else {
        None
    };
    let registry = environment
        .as_ref()
        .map(|env| env.registry_lease())
        .unwrap_or_else(|| Arc::new(BlueprintNodeRegistry::new()));
    let (profiles, aux_native, retained_native, author_document_native) = if let Some(indexes) =
        &node_indexes
    {
        let profiles = node_budget::create_profiles(
            asset,
            definition,
            environment
                .as_ref()
                .ok_or_else(|| invalid("creation source environment missing"))?,
            opening.as_ref().map_or(
                node_budget::type_resolution_cost::TypeResolutionMetrics::default(),
                |(_, resolution, _)| *resolution,
            ),
        )?;
        let doc_native = match &document {
            Document::Program(d) => node_budget::native(d, false)?,
            Document::Definition(d) => node_budget::native(d, false)?,
            _ => unreachable!(),
        };
        let mut aux_native = 0u64;
        for v in &definition.variables {
            aux_native = node_budget::sum(&[aux_native, node_budget::variable_native(v)?, 1024])?;
        }
        for v in &definition.interfaces {
            aux_native = node_budget::sum(&[aux_native, node_budget::interface_native(v)?, 1024])?;
        }
        for graph in &definition.graphs {
            for group in graph.data.presentation.groups.values() {
                aux_native =
                    node_budget::sum(&[aux_native, node_budget::native(group, true)?, 512])?;
            }
        }
        let retained_native = node_budget::sum(&[
            doc_native,
            indexes.payload_native(),
            node_budget::members(indexes.live_count(), 0)?,
            aux_native,
            environment
                .as_ref()
                .ok_or_else(|| invalid("root environment missing"))?
                .retained_upper()?,
            node_budget::profiles_native(&profiles)?,
            node_budget::native(&references, false)?,
            node_budget::native(&required_enabled, false)?,
            node_budget::map::<GraphId, NodeMembers>(definition.graphs.len())?,
            bytes.len() as u64,
            // backing 字节仍完整计入；共享只消重复分配，不发行预算信用。
            original
                .as_ref()
                .map_or(0, |_| OriginalBytes::shared_allocation_upper()),
            std::mem::size_of::<BlueprintDefinition>() as u64
                + std::mem::size_of::<Base>() as u64
                + 4096,
        ])?;
        (profiles, aux_native, retained_native, doc_native)
    } else {
        (node_budget::CreateProfiles::default(), 0, 0, 0)
    };
    let headers = matches!(opening_root, Some(node_budget::OpeningRoot::Definition))
        .then(|| definition_headers::Headers::cold(definition))
        .transpose()?;
    let mut opened = Working {
        library_epoch: None,
        witness_shapes: headers
            .as_ref()
            .map(|_| definition_record_witness::WitnessRowShapes::cold(definition).map(Arc::new))
            .transpose()?,
        headers,
        current_members,
        groups,
        variables,
        interfaces,
        encoded_upper_bound: canonical_len,
        text_bytes,
        schema,
        node_tables: node_tables.clone(),
        node_indexes,
        signature_metrics: None,
        signature_native: 0,
        wires: wires.clone(),
        aux_native,
        retained_native: 0,
        changed_nodes: PersistentAuthorMap::default(),
        collection_edit_stats: CollectionEditStats::default(),
        base: Arc::new(Base {
            asset,
            document,
            original: original.map_or_else(
                || OriginalBytes::Owned(bytes.to_vec()),
                OriginalBytes::Shared,
            ),
            locations,
            initial_nodes: node_tables,
            initial_wires: wires,
            required_enabled,
            references,
            registry,
            retained_native,
            author_document_native,
            create_profiles: profiles,
            environment,
        }),
    };
    if indexed {
        let (metrics, native) = signature_construction::build(opened.base.clone())?;
        opened.signature_metrics = Some(metrics);
        opened.signature_native = native;
        let mut meter = node_projection_metrics::MeasurementMeter::new(
            opening.as_ref().expect("opening credit").2,
        );
        let lookup = opened.signature_metrics.as_ref().expect("cold cache");
        let definition = opened.base.document.definition();
        let environment = opened.base.environment.as_ref().expect("cold environment");
        let indexes = opened.node_indexes.as_mut().expect("cold indexes");
        for graph in &definition.graphs {
            for node in &graph.data.nodes {
                let key = (graph.id, node.id);
                let projection = node_projection_metrics::measure_body(
                    asset,
                    definition,
                    graph.id,
                    node,
                    &opened.base.registry,
                    indexes
                        .node_compact_bytes(key)
                        .ok_or_else(|| invalid("cold record metric missing"))?
                        as u64,
                    environment.row_schema(),
                    lookup,
                    |c| meter.reserve(c),
                )?;
                indexes.set_projection(key, projection)?;
            }
        }
    }
    opened.refresh_retained_native()?;
    if indexed {
        let bound = &opening.as_ref().expect("Program opening analysis").0;
        if opened.retained_native > bound.resident_bytes {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "Blueprint opened native root exceeds prepaid shape bound",
            ));
        }
    }
    Ok(Arc::new(opened))
}

/// A caller that already owns an enclosing prepare can consume the *actual*
/// candidate on its stack. No publication, shared cache or replay token.
fn capture_definition_candidate(out: Option<&mut Option<Working>>, candidate: Working) {
    if let Some(out) = out {
        *out = Some(candidate);
    }
}
impl Working {
    // Only builders that paid for every current root, metric and cache install
    // these indexes. Legacy embedded/Library shells have no structural capability.
    fn indexed_definition(&self) -> bool {
        self.node_indexes.is_some()
            && matches!(
                (&self.base.document, self.schema),
                (Document::Program(_), PROGRAM_SCHEMA)
                    | (Document::Definition(_), DEFINITION_COMPONENT_SCHEMA)
            )
    }
    fn current_binding_kind(&self, id: BindingId) -> Option<BindingKind> {
        let base = self.base.document.definition();
        match &self.headers {
            Some(h) => h.bindings.get(&id).map(|r| r.read(&base.bindings).kind),
            None => base.bindings.iter().find(|b| b.id == id).map(|b| b.kind),
        }
    }
    fn validate_library_context(&self, property: &NodeProperty) -> Result<(), ProjectCommandError> {
        self.base
            .document
            .validate_library_context(self.schema_source(), property, |id| {
                self.current_binding_kind(id)
            })
    }
    fn requires_enabled(
        &self,
        reference: &SemanticRef,
        graph: GraphId,
        template: NodeTemplate,
    ) -> bool {
        if let Some(indexes) = &self.node_indexes {
            indexes.is_function_graph(graph)
                && matches!(template, NodeTemplate::FunctionEntry | NodeTemplate::Return)
        } else {
            self.base.required_enabled.contains(reference)
        }
    }
    fn check_node_raw_domain(&self, node: &NodeData) -> Result<(), ProjectCommandError> {
        let Some(headers) = &self.headers else {
            return Ok(());
        };
        let indexes = self.indexes();
        if headers.identities.contains(node.id.as_raw())
            || indexes.has_known_pin(BlueprintPinId::from_raw(*node.id.as_raw()))
            || node.pins.iter().any(|pin| {
                pin.as_raw() == node.id.as_raw()
                    || headers.identities.contains(pin.as_raw())
                    || indexes.has_known_node(NodeId::from_raw(*pin.as_raw()))
            })
        {
            return Err(invalid(
                "node or Pin reuses a Definition identity from another domain",
            ));
        }
        Ok(())
    }
    fn indexes(&self) -> &node_insert::NodeIndexes {
        self.node_indexes
            .as_ref()
            .expect("standalone indexed author root")
    }
    fn refresh_retained_native(&mut self) -> Result<(), ProjectCommandError> {
        let Some(indexes) = &self.node_indexes else {
            self.retained_native = 0;
            return Ok(());
        };
        self.retained_native = node_budget::sum(&[
            self.base.retained_native,
            self.signature_native,
            indexes.retained_native()?,
            match (&self.wires, &self.base.initial_wires) {
                (Some(current), Some(base)) => node_budget::sum(&[
                    base.retained_native(),
                    if current.shares_root(base) {
                        0
                    } else {
                        current.retained_native()
                    },
                ])?,
                (Some(current), None) => current.retained_native(),
                (None, Some(base)) => base.retained_native(),
                (None, None) => 0,
            },
            node_budget::members(
                indexes.live_count(),
                indexes.known_count().saturating_sub(indexes.live_count()),
            )?,
            node_budget::map::<GraphId, NodeMembers>(self.node_tables.len())?,
            node_budget::map::<NodeKey, ()>(self.changed_nodes.len())?,
            self.aux_native,
            self.current_members.retained_native(),
            self.headers.as_ref().map_or(0, |h| h.retained),
            self.witness_shapes
                .as_ref()
                .map(|s| s.root_retained())
                .transpose()?
                .unwrap_or(0),
            node_budget::map::<GraphId, PersistentAuthorMap<PresentationId, CollapsedGroup>>(
                self.groups.len(),
            )?,
            std::mem::size_of::<Self>() as u64 + 256,
        ])?;
        Ok(())
    }
    /// Shared exact original-byte fast-path predicate for standalone and embedded
    /// hosts. Called only at explicit encoding boundaries, never to read a slice.
    fn current_mode_candidate(
        &self,
        graph: GraphId,
        current: &NodeData,
        presentation: Option<&NodePresentation>,
        mode: LibraryErrorMode,
        assigned_pins: Option<&[BlueprintPinId]>,
    ) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
        if let Some(wires) = &self.wires {
            crate::library_error_authoring::mode_candidate_with_connections(
                self.schema_source(),
                graph,
                current,
                presentation,
                mode,
                assigned_pins,
                &|node, pin| wires.graph(graph).has_pin(node, pin),
            )
        } else {
            crate::library_error_authoring::mode_candidate(
                self.schema_source(),
                graph,
                current,
                presentation,
                mode,
                assigned_pins,
            )
        }
    }
    fn is_original(&self) -> bool {
        let definition = self.base.document.definition();
        self.headers
            .as_ref()
            .is_none_or(|h| h.exact_original(definition))
            && self.changed_nodes.is_empty()
            && self.current_members.exact_original(definition)
            && match (&self.wires, &self.base.initial_wires) {
                (Some(current), Some(base)) => current.exact_contents(base),
                (None, None) => true,
                _ => false,
            }
            && self.groups.len() == definition.graphs.len()
            && definition.graphs.iter().all(|graph| {
                self.groups.get(&graph.id).is_some_and(|groups| {
                    groups.len() == graph.data.presentation.groups.len()
                        && groups.iter().eq(graph.data.presentation.groups.iter())
                })
            })
            && self.variables.len() == definition.variables.len()
            && self
                .variables
                .iter()
                .zip(&definition.variables)
                .all(|(a, b)| exact_json_eq(a, b))
            && self.interfaces.iter().eq(definition.interfaces.iter())
    }
    fn variable_from_ref(
        &self,
        target: &SemanticRef,
    ) -> Result<(VariableId, &VariableDeclaration), ProjectCommandError> {
        let DeclarationTarget::Variable(definition, id) =
            declaration_target(self.base.asset, target)?
        else {
            return Err(invalid("variable Ref kind differs"));
        };
        if definition != self.base.document.definition().id {
            return Err(invalid("variable definition differs"));
        }
        self.variables
            .get(&id)
            .map(|value| (id, value))
            .ok_or_else(|| invalid("current variable identity missing"))
    }
    fn interface_from_ref(
        &self,
        target: &SemanticRef,
    ) -> Result<(blueprint_definition::ExportId, &InterfaceDeclaration), ProjectCommandError> {
        let DeclarationTarget::Interface(definition, id) =
            declaration_target(self.base.asset, target)?
        else {
            return Err(invalid("interface Ref kind differs"));
        };
        if definition != self.base.document.definition().id {
            return Err(invalid("interface definition differs"));
        }
        self.interfaces
            .get(&id)
            .map(|value| (id, value))
            .ok_or_else(|| invalid("current interface identity missing"))
    }
    #[cfg(test)]
    fn group_table(
        &self,
        graph_index: usize,
    ) -> &PersistentAuthorMap<PresentationId, CollapsedGroup> {
        let id = self.base.document.definition().graphs[graph_index].id;
        self.graph_groups(id)
    }
    fn graph_groups(&self, id: GraphId) -> &PersistentAuthorMap<PresentationId, CollapsedGroup> {
        self.groups.get(&id).expect("current graph group table")
    }
    fn replace_group(
        &mut self,
        graph: GraphId,
        id: PresentationId,
        group: CollapsedGroup,
    ) -> Result<CollectionEditStats, ProjectCommandError> {
        let before = self.graph_groups(graph).get(&id).cloned();
        let (current, c) = self.current_members.replace_group_metadata(
            graph,
            id,
            before.as_ref(),
            Some(&group),
        )?;
        let (members, a) = self.graph_groups(graph).inserted(id, group);
        let (groups, b) = self.groups.inserted(graph, members);
        self.groups = groups;
        self.current_members = current;
        a.checked_add(b)
            .and_then(|w| w.checked_add(c))
            .map_err(|_| invalid("group collection work count overflow"))
    }
    fn materialize_definition(&self) -> BlueprintDefinition {
        let base = self.base.document.definition();
        let mut definition = if self.headers.is_some() {
            // Current component roots supply graph, local, node, edge and
            // declaration bodies. Only unchanged library/type sources are copied.
            BlueprintDefinition {
                id: base.id,
                types: base.types.clone(),
                imports: base.imports.clone(),
                library_imports: base.library_imports.clone(),
                main_event_graph: self.current_members.main_event_graph(),
                graphs: Vec::new(),
                variables: Vec::new(),
                events: Vec::new(),
                interfaces: Vec::new(),
                handlers: Vec::new(),
                bindings: Vec::new(),
            }
        } else {
            base.clone()
        };
        self.write_current_members(&mut definition);
        self.apply_node_images(&mut definition);
        definition
    }
    fn write_current_members(&self, definition: &mut BlueprintDefinition) {
        // Explicit full DTO construction for canonical encode/materialize only.
        if let Some(headers) = &self.headers {
            headers.install(self.base.document.definition(), definition);
        }
        self.current_members.install(definition);
        definition.variables = self.variables.iter().cloned().collect();
        definition.interfaces = self.interfaces.iter().cloned().collect();
        for graph in &mut definition.graphs {
            graph.data.presentation.groups = self
                .groups
                .get(&graph.id)
                .expect("validated graph group table")
                .iter()
                .map(|(id, group)| (*id, group.clone()))
                .collect();
        }
    }
    fn base_image(&self, key: NodeKey) -> Option<&NodeImage> {
        self.base
            .initial_nodes
            .get(&key.0)
            .and_then(|nodes| nodes.get(&key.1))
    }
    fn image(&self, target: &SemanticRef) -> Result<(NodeKey, NodeImage), ProjectCommandError> {
        let (owner, GraphTarget::Definition { definition, graph }, node) =
            parse_node_target(target)
                .ok_or_else(|| invalid("complete owning node identity missing"))?;
        if owner != self.base.asset.into_raw() || definition != self.base.document.definition().id {
            return Err(invalid("complete owning node identity differs"));
        }
        let image = self
            .node_tables
            .get(&graph)
            .and_then(|nodes| nodes.get(&node))
            .ok_or_else(|| invalid("complete owning node identity missing"))?;
        Ok(((graph, node), image.clone()))
    }
    /// Explicit complete graph DTO boundary, shared by canonical encode,
    /// compile/export materialization, organization and topology replay.
    fn install_current_graph(&self, graph: GraphId, data: &mut GraphData) {
        let members = self
            .node_tables
            .get(&graph)
            .expect("validated graph member root");
        self.current_members.install_graph(graph, data);
        data.nodes = members
            .iter()
            .map(|(_, image)| image.node.as_ref().clone())
            .collect();
        data.presentation.nodes = members
            .iter()
            .filter_map(|(id, image)| image.presentation.as_ref().map(|p| (*id, p.clone())))
            .collect();
        if let Some(wires) = &self.wires {
            wires.graph(graph).install(data);
        }
    }
    fn apply_node_images(&self, definition: &mut BlueprintDefinition) {
        if self.node_indexes.is_some() {
            for graph in &mut definition.graphs {
                self.install_current_graph(graph.id, &mut graph.data);
            }
        } else {
            for (key, _) in self.changed_nodes.iter() {
                let (graph, index) = self.base.locations[key];
                let image = self
                    .node_tables
                    .get(&key.0)
                    .and_then(|nodes| nodes.get(&key.1))
                    .expect("current node identity");
                let data = &mut definition.graphs[graph].data;
                data.nodes[index] = image.node.as_ref().clone();
                if let Some(presentation) = &image.presentation {
                    data.presentation.nodes.insert(key.1, presentation.clone());
                } else {
                    data.presentation.nodes.remove(&key.1);
                }
            }
        }
    }
    fn editor(&self, image: &NodeImage) -> BlueprintEditor {
        crate::author_signature::target_editor(&image.node, image.presentation.as_ref())
    }
    fn apply(&self, delta: &NodeDelta, reverse: bool) -> Result<Self, ProjectCommandError> {
        self.apply_field(delta, reverse, false)
    }
    fn apply_field(
        &self,
        delta: &NodeDelta,
        reverse: bool,
        move_batch: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.schema_version != 1
            || delta.asset != self.base.asset
            || json_len(delta) > MAX_DELTA_BYTES
        {
            return Err(invalid("incremental delta identity or budget differs"));
        }
        let (key, mut image) = self.image(&delta.target)?;
        let old = image.clone();
        macro_rules! assign {
            ($actual:expr, $before:expr, $after:expr) => {{
                let (expected, replacement) = if reverse {
                    ($after, $before)
                } else {
                    ($before, $after)
                };
                if !exact_json_eq(&$actual, expected) {
                    return Err(invalid("incremental delta old value differs"));
                }
                $actual = replacement.clone();
            }};
        }
        match &delta.edit {
            FieldDelta::LibraryErrorMode {
                before,
                after,
                before_presentation,
                after_presentation,
            } => {
                if self.indexed_definition() {
                    return Err(invalid("Program mode changes require PinShape1"));
                }
                let (_, target, _) = parse_node_target(&delta.target)
                    .ok_or_else(|| invalid("complete mode target required"))?;
                let GraphTarget::Definition { graph, .. } = target;
                let NodeProperty::LibraryCall(call) = &after.property else {
                    return Err(invalid("library mode delta requires a call node"));
                };
                let (expected, appearance) = self.current_mode_candidate(
                    graph,
                    before,
                    before_presentation.as_ref(),
                    call.error_mode,
                    Some(&after.pins),
                )?;
                if &expected != after.as_ref() || &appearance != after_presentation {
                    return Err(invalid(
                        "library mode delta differs from the actual signature transition",
                    ));
                }
                let (expected, replacement, expected_presentation, replacement_presentation) =
                    if reverse {
                        (after, before, after_presentation, before_presentation)
                    } else {
                        (before, after, before_presentation, after_presentation)
                    };
                if image.node.as_ref() != expected.as_ref()
                    || &image.presentation != expected_presentation
                {
                    return Err(invalid("library mode delta old image differs"));
                }
                if self.node_indexes.is_none() {
                    let mut pins = BTreeSet::new();
                    for (graph, members) in self.node_tables.iter() {
                        for (id, current) in members.iter() {
                            let node = if (*graph, *id) == key {
                                replacement.as_ref()
                            } else {
                                current.node.as_ref()
                            };
                            if node.pins.iter().any(|pin| !pins.insert(*pin)) {
                                return Err(invalid(
                                    "library mode delta duplicates a persistent Pin identity",
                                ));
                            }
                        }
                    }
                    if pins.len() > DefinitionLimits::default().ports {
                        return Err(invalid("library mode exceeds definition port budget"));
                    }
                }
                image.node = Arc::new(replacement.as_ref().clone());
                image.presentation = replacement_presentation.clone();
            }
            FieldDelta::Title { before, after } => {
                assign!(Arc::make_mut(&mut image.node).title, before, after)
            }
            FieldDelta::Enabled { before, after } => {
                assign!(Arc::make_mut(&mut image.node).enabled, before, after)
            }
            FieldDelta::Property { before, after } => {
                if matches!(before, NodeProperty::PrintString(_)) && !self.indexed_definition() {
                    return Err(invalid(
                        "PrintString field delta is only available for standalone programs",
                    ));
                }
                if matches!(before, NodeProperty::LibraryCall(_)) {
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    crate::function_library::validate_override_delta(
                        self.schema_source(),
                        old,
                        new,
                        |id| self.current_binding_kind(id),
                    )?;
                    self.validate_library_context(new)?;
                } else if !fixed_property(before)
                    || !fixed_property(after)
                    || std::mem::discriminant(before) != std::mem::discriminant(after)
                {
                    return Err(invalid(
                        "incremental scalar cannot change a signature or declaration",
                    ));
                }
                assign!(Arc::make_mut(&mut image.node).property, before, after);
                if let NodeProperty::Color(values) = &image.node.property
                    && values.iter().any(|value| !(0. ..=1.).contains(value))
                {
                    return Err(invalid("color outside allowed range"));
                }
            }
            FieldDelta::Presentation { before, after } => {
                let original = before
                    .clone()
                    .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
                let replacement = after
                    .as_ref()
                    .ok_or_else(|| invalid("node presentation is required"))?;
                validate_presentation_edit(Some(&original), replacement, move_batch)?;
                assign!(image.presentation, before, after);
            }
        }
        // The exact current typed record was validated when this immutable
        // root was installed. These closed shared fields cannot alter property,
        // signature or identity; reuse that source validation instead of
        // traversing unrelated override trees and reconstructing Pin sets.
        let preserves_author_record = self.node_indexes.is_some()
            && matches!(
                delta.edit,
                FieldDelta::Title { .. }
                    | FieldDelta::Enabled { .. }
                    | FieldDelta::Presentation { .. }
            );
        if !preserves_author_record {
            image
                .node
                .validate()
                .map_err(|error| invalid(error.to_string()))?;
        }
        if self.requires_enabled(&delta.target, key.0, image.node.template) && !image.node.enabled {
            return Err(invalid(
                "function graph entry and return must remain enabled",
            ));
        }
        let text_bytes = if preserves_author_record {
            self.text_bytes
                .checked_sub(old.node.title.len())
                .and_then(|bytes| bytes.checked_add(image.node.title.len()))
        } else {
            self.text_bytes
                .checked_sub(node_text(&old.node))
                .and_then(|bytes| bytes.checked_add(node_text(&image.node)))
        }
        .filter(|bytes| *bytes <= DefinitionLimits::default().text_bytes)
        .ok_or_else(|| invalid("incremental text budget exceeded"))?;
        let node_changed = !Arc::ptr_eq(&old.node, &image.node);
        let public_metrics = self
            .node_indexes
            .as_ref()
            .and_then(|indexes| indexes.record_metrics(key))
            .map(|metric| {
                node_projection_metrics::public_replacement(
                    metric,
                    &old.node,
                    &image.node,
                    &delta.edit,
                )
            })
            .transpose()?
            .flatten();
        let node_len = |node: &NodeData| {
            // Only shared Title/Enabled retain JSON shape and use their cached
            // compact substitution below. Other touched records can add/remove
            // nested fields; count the real pretty stream and outer indentation.
            let indent = match &self.base.document {
                Document::Program(_) => 16,
                Document::Library(_) => 12,
                Document::Definition(_) if self.indexed_definition() => {
                    10 + ATTACHMENT_DEFINITION_INDENT
                }
                Document::Definition(_) => 10,
            };
            pretty_record_contribution(node, indent)
        };
        let old_len = if node_changed {
            if public_metrics.is_some() {
                self.indexes()
                    .node_compact_bytes(key)
                    .expect("public source record metric")
            } else {
                node_len(&old.node)
            }
        } else {
            0
        } + old.presentation.as_ref().map_or(0, json_len);
        let new_len = if node_changed {
            public_metrics.map_or_else(|| node_len(&image.node), |m| m.compact_bytes.get() as usize)
        } else {
            0
        } + image.presentation.as_ref().map_or(0, json_len);
        // An absent presentation entry needs its key and pretty-print whitespace.
        // Charge a conservative fixed allowance, refundable when Undo removes it.
        let extra = usize::from(old.presentation.is_none() && image.presentation.is_some()) * 1024;
        let refund = usize::from(old.presentation.is_some() && image.presentation.is_none()) * 1024;
        let encoded_upper_bound = self
            .encoded_upper_bound
            .checked_sub(old_len)
            .and_then(|bytes| bytes.checked_add(new_len))
            .and_then(|bytes| bytes.checked_add(extra))
            .and_then(|bytes| bytes.checked_sub(refund))
            .filter(|bytes| *bytes <= MAX_BODY_BYTES)
            .ok_or_else(|| invalid("incremental document byte budget exceeded"))?;
        let changed = self.base_image(key) != Some(&image);
        let node_indexes = if let Some(indexes) = &self.node_indexes {
            let mut indexes = indexes.replaced_using_metrics(
                key,
                Some(&old.node),
                Some(&image.node),
                false,
                public_metrics,
            )?;
            if public_metrics.is_none() && !Arc::ptr_eq(&old.node, &image.node) {
                indexes.set_projection(
                    key,
                    node_projection_metrics::measure_body(
                        self.base.asset,
                        self.schema_source(),
                        key.0,
                        &image.node,
                        &self.base.registry,
                        indexes
                            .node_compact_bytes(key)
                            .ok_or_else(|| invalid("replacement record metric missing"))?
                            as u64,
                        self.base
                            .environment
                            .as_ref()
                            .ok_or_else(|| invalid("replacement row environment missing"))?
                            .row_schema(),
                        self.signature_metrics
                            .as_ref()
                            .ok_or_else(|| invalid("record cache lookup missing"))?,
                        |_| Ok(()),
                    )?,
                )?;
            }
            indexes.update_presentation(
                key.0,
                old.presentation.is_some(),
                image.presentation.is_some(),
            )?;
            Some(indexes)
        } else {
            None
        };
        let members = self
            .node_tables
            .get(&key.0)
            .expect("checked graph node table");
        let (members, member_stats) = members
            .replace_exact(&key.1, &old, Arc::new(image), MemberBudget::UNRESTRICTED)
            .map_err(|_| invalid("node membership changed before the field transition"))?;
        let (node_tables, graph_stats) = self.node_tables.inserted(key.0, members);
        let (changed_nodes, change_stats) = if changed {
            self.changed_nodes.inserted(key, ())
        } else {
            self.changed_nodes.removed(&key)
        };
        let collection_edit_stats = member_stats
            .checked_add(graph_stats)
            .and_then(|s| s.checked_add(change_stats))
            .and_then(|s| {
                s.checked_add(
                    node_indexes
                        .as_ref()
                        .map_or(CollectionEditStats::default(), |i| i.work()),
                )
            })
            .map_err(|_| invalid("collection work count overflow"))?;
        let mut state = Self {
            base: self.base.clone(),
            node_tables,
            node_indexes,
            signature_metrics: self.signature_metrics.clone(),
            signature_native: self.signature_native,
            wires: self.wires.clone(),
            changed_nodes,
            collection_edit_stats,
            schema: self.schema,
            text_bytes,
            encoded_upper_bound,
            variables: self.variables.clone(),
            interfaces: self.interfaces.clone(),
            groups: self.groups.clone(),
            current_members: self.current_members.clone(),
            headers: self.headers.clone(),
            witness_shapes: self.witness_shapes.clone(),
            library_epoch: self.library_epoch.clone(),
            aux_native: self.aux_native,
            retained_native: 0,
        };
        state.refresh_retained_native()?;
        Ok(state)
    }
}

/// Shared parser for author preparation and the original-cause check on
/// a self-contained paired move. The transition separately verifies the
/// current row image, allowed geometry, graph membership and group closure.
type RequestedMoves = (
    cell_id::CellId,
    GraphTarget,
    Vec<SemanticRef>,
    Vec<[f64; 2]>,
);
fn requested_move_rows(
    asset: AssetId,
    request: &SemanticActionRequest,
) -> Result<RequestedMoves, ProjectCommandError> {
    let (owner, graph, targets, points) = if request.operation.as_str() == "blueprint.node_move" {
        let (owner, graph, _) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete node target required"))?;
        let number = |key| -> Result<f64, ProjectCommandError> {
            match crate::project_adapter::argument(request, key)? {
                SemanticValue::Number(value) => Ok(*value),
                _ => Err(invalid("node position must be a number")),
            }
        };
        (
            owner,
            graph,
            vec![request.target.clone()],
            vec![[
                number("blueprint.position_x")?,
                number("blueprint.position_y")?,
            ]],
        )
    } else {
        let (owner, graph) = parse_graph_target(&request.target)
            .ok_or_else(|| invalid("complete graph target required"))?;
        let (SemanticValue::List(nodes), SemanticValue::List(positions)) = (
            crate::project_adapter::argument(request, "blueprint.nodes")?,
            crate::project_adapter::argument(request, "blueprint.positions")?,
        ) else {
            return Err(invalid("move nodes and positions must be lists"));
        };
        if nodes.is_empty()
            || nodes.len() > DefinitionLimits::default().nodes
            || nodes.len() != positions.len()
        {
            return Err(invalid(
                "move batch needs exactly one position for each node",
            ));
        }
        let targets = nodes
            .iter()
            .map(|value| match value {
                SemanticValue::Reference(reference) => Ok((**reference).clone()),
                _ => Err(invalid("paired node must be a complete reference")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let points = positions
            .iter()
            .map(|value| match value {
                SemanticValue::List(values) => match values.as_slice() {
                    [SemanticValue::Number(x), SemanticValue::Number(y)] => Ok([*x, *y]),
                    _ => Err(invalid("paired position must be [x,y]")),
                },
                _ => Err(invalid("paired position must be [x,y]")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        (owner, graph, targets, points)
    };
    if owner != asset.into_raw() {
        return Err(invalid("move graph belongs to another document"));
    }
    fn scope(
        value: &SemanticValue,
        owner: cell_id::CellId,
        graph: GraphTarget,
        depth: usize,
        count: &mut usize,
    ) -> Result<(), ProjectCommandError> {
        *count += 1;
        if depth > 64 || *count > 32768 {
            return Err(invalid("move argument scope budget exceeded"));
        }
        match value {
            SemanticValue::Reference(reference) => {
                let target = parse_graph_target(reference)
                    .or_else(|| {
                        parse_node_target(reference).map(|(owner, graph, _)| (owner, graph))
                    })
                    .or_else(|| {
                        parse_pin_target(reference).map(|(owner, graph, _, _)| (owner, graph))
                    });
                if target != Some((owner, graph)) {
                    return Err(invalid(
                        "move argument reference belongs to another graph or document",
                    ));
                }
            }
            SemanticValue::List(values) => {
                for value in values {
                    scope(value, owner, graph, depth + 1, count)?;
                }
            }
            SemanticValue::Object(values) => {
                for value in values.values() {
                    scope(value, owner, graph, depth + 1, count)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut count = 0;
    for value in request.arguments.values() {
        scope(value, owner, graph, 0, &mut count)?;
    }
    Ok((owner, graph, targets, points))
}

impl Working {
    fn apply_moves(&self, batch: &MoveBatch, reverse: bool) -> Result<Self, ProjectCommandError> {
        let (owner, graph) = parse_graph_target(&batch.graph)
            .ok_or_else(|| invalid("complete move graph required"))?;
        let GraphTarget::Definition {
            definition,
            graph: graph_id,
        } = graph;
        if batch.schema_version != 1
            || batch.asset != self.base.asset
            || owner != self.base.asset.into_raw()
            || definition != self.base.document.definition().id
            || self.node_tables.get(&graph_id).is_none()
            || batch.moves.is_empty()
            || batch.moves.len() > DefinitionLimits::default().nodes
            || json_len(batch) > MAX_MOVE_DELTA_BYTES
        {
            return Err(invalid("move batch identity or budget differs"));
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut state = self.clone();
        let mut collection_work = CollectionEditStats::default();
        for movement in &batch.moves {
            let (target_owner, target_graph, node) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("complete paired node reference required"))?;
            if target_owner != owner || target_graph != graph || !seen.insert(node) {
                return Err(invalid("move batch contains a foreign or repeated node"));
            }
            state = state.apply_field(
                &NodeDelta {
                    schema_version: 1,
                    asset: batch.asset,
                    target: movement.target.clone(),
                    edit: FieldDelta::Presentation {
                        before: movement.before.clone(),
                        after: Some(movement.after.clone()),
                    },
                },
                reverse,
                true,
            )?;
            collection_work = collection_work
                .checked_add(state.collection_edit_stats)
                .map_err(|_| invalid("collection work count overflow"))?;
        }
        // Validate against the original forward calculation even on Undo. A
        // rounded f32 card position cannot be inverted exactly by subtraction.
        let mut original = if reverse { state.clone() } else { self.clone() };
        let mut groups_seen = std::collections::BTreeSet::new();
        for movement in &batch.groups {
            if !groups_seen.insert(movement.id) {
                return Err(invalid("move batch repeats a group"));
            }
            let mut unchanged = movement.before.clone();
            unchanged.position = movement.after.position;
            if unchanged != movement.after
                || movement
                    .after
                    .position
                    .iter()
                    .chain(&movement.before.position)
                    .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
                || movement
                    .before
                    .members
                    .iter()
                    .any(|member| !seen.contains(member))
            {
                return Err(invalid("member move may only translate its complete group"));
            }
            let before = if reverse {
                &movement.after
            } else {
                &movement.before
            };
            if state.graph_groups(graph_id).get(&movement.id) != Some(before) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    "group presentation changed before the move",
                ));
            }
            if reverse {
                let work =
                    original.replace_group(graph_id, movement.id, movement.before.clone())?;
                collection_work = collection_work
                    .checked_add(work)
                    .map_err(|_| invalid("collection work count overflow"))?;
            }
        }
        let expected_groups = original.planned_group_moves(graph_id, &batch.moves, false)?;
        if expected_groups.len() != batch.groups.len() {
            return Err(invalid(
                "move batch omits or adds a group presentation change",
            ));
        }
        for movement in &batch.groups {
            let expected = expected_groups
                .iter()
                .find(|expected| expected.id == movement.id)
                .ok_or_else(|| invalid("move batch contains an unrelated group change"))?;
            if movement.before != expected.before || movement.after != expected.after {
                return Err(invalid(
                    "group presentation does not match its members' translation",
                ));
            }
            let (before, after) = if reverse {
                (&movement.after, &movement.before)
            } else {
                (&movement.before, &movement.after)
            };
            state.encoded_upper_bound = state
                .encoded_upper_bound
                .checked_sub(json_len(before))
                .and_then(|bytes| bytes.checked_add(json_len(after)))
                .filter(|bytes| *bytes <= MAX_BODY_BYTES)
                .ok_or_else(|| invalid("group translation exceeds document budget"))?;
            let work = state.replace_group(graph_id, movement.id, after.clone())?;
            collection_work = collection_work
                .checked_add(work)
                .map_err(|_| invalid("collection work count overflow"))?;
        }
        state.collection_edit_stats = collection_work;
        Ok(state)
    }

    /// The same sparse official reducer determines cards during preparation and
    /// replay. Untrusted recovery payloads cannot omit or invent card movement.
    /// A presentation translation neither reads nor changes graph body, routes
    /// or Pin inventories. Visit group IDs from actual member reverse links;
    /// their first member selects each prospective group exactly once.
    fn indexed_group_moves(
        &self,
        g: GraphId,
        moves: &[MoveDelta],
        reverse: bool,
    ) -> Result<Vec<GroupMoveDelta>, ProjectCommandError> {
        let nodes = self
            .node_tables
            .get(&g)
            .ok_or_else(|| invalid("missing move graph"))?;
        let groups = self.graph_groups(g);
        let mut deltas = BTreeMap::new();
        for movement in moves {
            let (_, _, id) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("invalid move node ref"))?;
            let image = nodes
                .get(&id)
                .ok_or_else(|| invalid("move node is not live"))?;
            let old = image
                .presentation
                .clone()
                .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
            let after = if reverse {
                movement
                    .before
                    .clone()
                    .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]))
            } else {
                movement.after.clone()
            };
            if !organization::geometry_valid(after.position, after.size)
                || deltas
                    .insert(
                        id,
                        [
                            after.position[0] - old.position[0],
                            after.position[1] - old.position[1],
                        ],
                    )
                    .is_some()
            {
                return Err(invalid("invalid node geometry or repeated move target"));
            }
        }
        let mut selected = BTreeMap::new();
        for id in deltas.keys() {
            if let Some(refs) = self.current_members.references.node_refs((g, *id)) {
                refs.try_visit_borrowed(|r, _| -> Result<(), ProjectCommandError> {
                    let node_indexes::AttachmentRef::Group(group) = r else {
                        return Ok(());
                    };
                    let row = groups
                        .get(group)
                        .ok_or_else(|| invalid("current move group ref differs"))?;
                    if row.members.first() == Some(id)
                        && row.members.iter().all(|member| deltas.contains_key(member))
                    {
                        selected.insert(*group, row);
                    }
                    Ok(())
                })?;
            }
        }
        let mut result = Vec::with_capacity(selected.len());
        for (&id, &group) in &selected {
            let new = organization::moved_group_position(group, &deltas);
            if !organization::moved_group_valid(group, new) {
                return Err(invalid("invalid translated group geometry or title"));
            }
            let mut depth = 1;
            let mut parent = group.parent;
            while let Some(ancestor) = parent.and_then(|i| selected.get(&i)) {
                depth += 1;
                if depth > 64 {
                    return Err(invalid("selected group hierarchy exceeds depth budget"));
                }
                parent = ancestor.parent;
            }
            let mut after = group.clone();
            after.position = new;
            result.push(GroupMoveDelta {
                id,
                before: group.clone(),
                after,
            });
        }
        Ok(result)
    }
    fn planned_group_moves(
        &self,
        graph_id: GraphId,
        moves: &[MoveDelta],
        reverse: bool,
    ) -> Result<Vec<GroupMoveDelta>, ProjectCommandError> {
        if self.headers.is_some() {
            return self.indexed_group_moves(graph_id, moves, reverse);
        }
        let lease = BlueprintWorkingGraph {
            state: Arc::new(self.clone()),
            graph: graph_id,
            source_index: None, // group movement consumes node rows only
        };
        let mut sparse = BlueprintEditor::new();
        let mut positions = Vec::with_capacity(moves.len());
        let mut seen = std::collections::BTreeSet::new();
        for movement in moves {
            let (_, _, node) = parse_node_target(&movement.target)
                .ok_or_else(|| invalid("complete paired node reference required"))?;
            let view = lease
                .node_view(node)
                .ok_or_else(|| invalid("move node missing"))?;
            let current = lease
                .node_presentation(node)
                .ok_or_else(|| invalid("move presentation missing"))?
                .into_owned();
            let replacement = if reverse {
                movement.before.clone().unwrap_or_else(|| {
                    NodePresentation::for_node(lease.node(node).expect("checked node"), [0., 0.])
                })
            } else {
                movement.after.clone()
            };
            sparse.nodes.push(view);
            sparse.presentation.nodes.insert(node, current);
            positions.push((
                node,
                math::Vec2::new(replacement.position[0], replacement.position[1]),
            ));
            seen.insert(node);
        }
        for (id, group) in self.graph_groups(graph_id).iter() {
            if !group.members.is_empty() && group.members.iter().all(|member| seen.contains(member))
            {
                sparse.presentation.groups.insert(*id, group.clone());
            }
        }
        let candidate_groups: std::collections::BTreeSet<_> =
            sparse.presentation.groups.keys().copied().collect();
        // An untouched outer parent is detached only in this temporary graph.
        for group in sparse.presentation.groups.values_mut() {
            if group
                .parent
                .is_some_and(|parent| !candidate_groups.contains(&parent))
            {
                group.parent = None;
            }
        }
        organization::apply_member_move(&mut sparse, &positions).map_err(invalid)?;
        let mut changes = Vec::new();
        for (id, mut after) in sparse.presentation.groups {
            let before = self
                .graph_groups(graph_id)
                .get(&id)
                .expect("selected current group");
            after.parent = before.parent;
            // Retain unchanged whole-group images too: they prove that replay
            // did not omit a card at a floating-point rounding boundary.
            changes.push(GroupMoveDelta {
                id,
                before: before.clone(),
                after,
            });
        }
        Ok(changes)
    }

    /// Layout-only organization reuses the same reversible move delta as direct
    /// author moves. Keep metadata edits on the full adapter until their typed
    /// representation is implemented; never silently omit a presentation field.
    fn prepare_organization(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        let Some((owner, target)) = parse_graph_target(&request.target) else {
            return Ok(None);
        };
        if owner != asset.into_raw() {
            return Err(invalid("organization graph belongs to another document"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let SemanticValue::Text(encoded) =
            crate::project_adapter::argument(request, "blueprint.organization")?
        else {
            return Err(invalid("organization operation must be text"));
        };
        if encoded.len() > 1024 * 1024 {
            return Err(invalid("organization request exceeds budget"));
        }
        let operation: organization::OrganizationOperation =
            serde_json::from_str(encoded).map_err(|error| invalid(error.to_string()))?;
        if !matches!(
            operation,
            organization::OrganizationOperation::AutoArrange { .. }
                | organization::OrganizationOperation::Align { .. }
                | organization::OrganizationOperation::Distribute { .. }
        ) {
            return Ok(None);
        }
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("organization definition identity differs"));
        }
        let graph_index = self
            .base
            .document
            .definition()
            .graphs
            .iter()
            .position(|candidate| candidate.id == graph)
            .ok_or_else(|| invalid("organization graph missing"))?;
        if !self.graph_groups(graph).is_empty() {
            return Ok(None);
        }
        let mut current = self.base.document.definition().graphs[graph_index]
            .data
            .clone();
        let members = self.node_tables.get(&graph).expect("checked graph members");
        current.nodes = members
            .iter()
            .map(|(_, image)| image.node.as_ref().clone())
            .collect();
        current.presentation.nodes = members
            .iter()
            .filter_map(|(id, image)| image.presentation.as_ref().map(|p| (*id, p.clone())))
            .collect();
        if let Some(wires) = &self.wires {
            wires.graph(graph).install(&mut current);
        }
        let candidate = organization::reduce_organization(&current, &operation)
            .map_err(|error| invalid(error.to_string()))?;
        let mut only_positions = current.presentation.clone();
        only_positions.nodes = candidate.nodes.clone();
        if only_positions != candidate {
            return Ok(None);
        }
        let mut nodes = Vec::new();
        let mut positions = Vec::new();
        for node in &current.nodes {
            let after = &candidate.nodes[&node.id];
            let before = current.node_presentation(node);
            if before.size != after.size {
                return Ok(None);
            }
            if current.presentation.nodes.get(&node.id) == Some(after) {
                continue;
            }
            nodes.push(SemanticValue::Reference(Box::new(node_semantic_ref(
                asset.into_raw(),
                target,
                node.id,
            ))));
            positions.push(SemanticValue::List(
                after
                    .position
                    .iter()
                    .map(|value| SemanticValue::Number(f64::from(*value)))
                    .collect(),
            ));
        }
        if nodes.is_empty() {
            return Ok(None);
        }
        let mut movement = request.clone();
        movement.operation = name("blueprint.nodes_move");
        movement.arguments = BTreeMap::from([
            (name("blueprint.nodes"), SemanticValue::List(nodes)),
            (name("blueprint.positions"), SemanticValue::List(positions)),
        ]);
        self.prepare_moves(asset, revision, &movement).map(Some)
    }

    fn prepare_moves(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        self.prepare_moves_with_noop(asset, revision, request)
            .map(|(prepared, _)| prepared)
    }
    fn prepare_moves_with_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(ProjectDomainDeltaResult, bool), ProjectCommandError> {
        self.prepare_moves_with_noop_capture(asset, revision, request, None)
    }
    fn prepare_moves_with_noop_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<(ProjectDomainDeltaResult, bool), ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "move author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("move owner or dry-run differs"));
        }
        let (owner, graph, targets, points) = requested_move_rows(asset, request)?;
        let mut moves = Vec::with_capacity(targets.len());
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        let mut seen = std::collections::BTreeSet::new();
        for (target, point) in targets.into_iter().zip(points) {
            let (target_owner, target_graph, node) = parse_node_target(&target)
                .ok_or_else(|| invalid("complete paired node target required"))?;
            if target_owner != owner || target_graph != graph || !seen.insert(node) {
                return Err(invalid("move contains a foreign or repeated node"));
            }
            if point
                .iter()
                .any(|value| !value.is_finite() || value.abs() > 10_000_000.)
            {
                return Err(invalid("node position exceeds finite coordinate budget"));
            }
            let (_, image) = self.image(&target)?;
            let appearance = image
                .presentation
                .clone()
                .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
            let after = NodePresentation {
                position: [point[0] as f32, point[1] as f32],
                size: appearance.size,
            };
            for (key, before, after) in [
                (
                    "blueprint.position_x",
                    appearance.position[0],
                    after.position[0],
                ),
                (
                    "blueprint.position_y",
                    appearance.position[1],
                    after.position[1],
                ),
            ] {
                if before.to_bits() != after.to_bits() {
                    let change = |before, after| SemanticChange::PropertyChanged {
                        target: target.clone(),
                        property: name(key),
                        before: Some(SemanticValue::Number(f64::from(before))),
                        after: Some(SemanticValue::Number(f64::from(after))),
                    };
                    diff.changes.push(change(before, after));
                    reverse_diff.changes.push(change(after, before));
                }
            }
            if !exact_json_eq(&image.presentation, &Some(after.clone())) {
                let before = SemanticValue::Text(
                    serde_json::to_string(&image.presentation).expect("typed presentation"),
                );
                let after_value = SemanticValue::Text(
                    serde_json::to_string(&Some(&after)).expect("typed presentation"),
                );
                let change = |before, after| SemanticChange::PropertyChanged {
                    target: target.clone(),
                    property: name("behavior.node_presentation"),
                    before: Some(before),
                    after: Some(after),
                };
                diff.changes
                    .push(change(before.clone(), after_value.clone()));
                reverse_diff.changes.push(change(after_value, before));
            }
            moves.push(MoveDelta {
                target,
                before: image.presentation,
                after,
            });
        }
        let GraphTarget::Definition {
            graph: graph_id, ..
        } = graph;
        if self.node_tables.get(&graph_id).is_none() {
            return Err(invalid("move graph missing"));
        }
        let groups = self.planned_group_moves(graph_id, &moves, false)?;
        for movement in &groups {
            if movement.before == movement.after {
                continue;
            }
            let id = movement.id;
            let before_value = SemanticValue::Text(
                serde_json::to_string(&GroupMoveImage {
                    id,
                    group: &movement.before,
                })
                .expect("typed group presentation"),
            );
            let after_value = SemanticValue::Text(
                serde_json::to_string(&GroupMoveImage {
                    id,
                    group: &movement.after,
                })
                .expect("typed group presentation"),
            );
            let change = |before, after| SemanticChange::PropertyChanged {
                target: graph_semantic_ref(owner, graph),
                property: name("behavior.group_presentation"),
                before: Some(before),
                after: Some(after),
            };
            diff.changes
                .push(change(before_value.clone(), after_value.clone()));
            reverse_diff.changes.push(change(after_value, before_value));
        }
        let batch = MoveBatch {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(owner, graph),
            moves,
            groups,
        };
        if json_len(&batch) > MAX_MOVE_DELTA_BYTES
            || json_len(&diff) + json_len(&reverse_diff) > MAX_MOVE_DIFF_BYTES
        {
            return Err(invalid("move batch delta/diff budget exceeded"));
        }
        capture_definition_candidate(candidate, self.apply_moves(&batch, false)?);
        // Only the reviewed fixed-membership, empty-group case is a proof.
        // None -> Some is an authored presentation even at identical x/y.
        let unchanged = self.graph_groups(graph_id).is_empty()
            && batch.groups.is_empty()
            && batch.moves.iter().all(|movement| {
                movement
                    .before
                    .as_ref()
                    .is_some_and(|before| exact_json_eq(before, &movement.after))
            });
        Ok((
            ProjectDomainDeltaResult {
                delta: json(&batch)?,
                diff,
                reverse_diff,
            },
            unchanged,
        ))
    }
}

impl Working {
    fn apply_member(
        &self,
        delta: &MemberDelta,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.schema_version != 1
            || delta.asset != self.base.asset
            || json_len(delta) > MAX_DELTA_BYTES
        {
            return Err(invalid("member delta identity or budget differs"));
        }
        let (before, after) = if reverse {
            (&delta.after, &delta.before)
        } else {
            (&delta.before, &delta.after)
        };
        let mut state = self.clone();
        state.collection_edit_stats = CollectionEditStats::default();
        let (old_size, new_size) = match (delta.member.as_str(), before, after) {
            (
                "variables",
                MemberFields::Variable {
                    name: before_name,
                    data_type: before_type,
                    default: before_default,
                },
                MemberFields::Variable {
                    name: after_name,
                    data_type: after_type,
                    default: after_default,
                },
            ) => {
                if before_type != after_type || before_default.is_some() != after_default.is_some()
                {
                    return Err(invalid("member delta cannot change type or default shape"));
                }
                let (id, variable) = self.variable_from_ref(&delta.target)?;
                if &variable.name != before_name
                    || &variable.data_type != before_type
                    || before_default
                        .as_ref()
                        .is_some_and(|value| value != &variable.default)
                {
                    return Err(invalid("variable delta old value differs"));
                }
                if after_name.trim().is_empty() || after_name.len() > 1024 {
                    return Err(invalid("invalid variable name"));
                }
                if let Some(value) = after_default {
                    if !matches!(
                        value,
                        AuthorValue::Integer(_)
                            | AuthorValue::Number(_)
                            | AuthorValue::Boolean(_)
                            | AuthorValue::String(_)
                            | AuthorValue::Text(_)
                            | AuthorValue::Name(_)
                            | AuthorValue::Color(_)
                            | AuthorValue::Vector(_)
                    ) || std::mem::discriminant(value)
                        != std::mem::discriminant(&variable.default)
                    {
                        return Err(invalid(
                            "variable initial change requires the same scalar kind",
                        ));
                    }
                    value
                        .validate_type(variable.data_type)
                        .map_err(|error| invalid(error.to_string()))?;
                }
                let old_size = json_len(before_name) + before_default.as_ref().map_or(0, json_len);
                let new_size = json_len(after_name) + after_default.as_ref().map_or(0, json_len);
                let mut replacement = variable.clone();
                replacement.name.clone_from(after_name);
                if let Some(value) = after_default {
                    replacement.default.clone_from(value);
                }
                if self.node_indexes.is_some() {
                    state.aux_native = state
                        .aux_native
                        .checked_sub(node_budget::variable_native(variable)?)
                        .and_then(|n| {
                            n.checked_add(node_budget::variable_native(&replacement).ok()?)
                        })
                        .ok_or_else(|| invalid("variable native cache overflow"))?;
                }
                let (members, work) = self.variables.replace_exact(&id, variable, replacement)?;
                state.variables = members;
                state.collection_edit_stats = work;
                (old_size, new_size)
            }
            (
                "interfaces",
                MemberFields::Interface { name: before_name },
                MemberFields::Interface { name: after_name },
            ) => {
                let (id, interface) = self.interface_from_ref(&delta.target)?;
                if &interface.name != before_name {
                    return Err(invalid("interface delta old value differs"));
                }
                if after_name.trim().is_empty() || after_name.len() > 1024 {
                    return Err(invalid("invalid interface name"));
                }
                let mut replacement = interface.clone();
                replacement.name.clone_from(after_name);
                if self.node_indexes.is_some() {
                    state.aux_native = state
                        .aux_native
                        .checked_sub(node_budget::interface_native(interface)?)
                        .and_then(|n| {
                            n.checked_add(node_budget::interface_native(&replacement).ok()?)
                        })
                        .ok_or_else(|| invalid("interface native cache overflow"))?;
                }
                let (members, work) = self.interfaces.replace_exact(&id, interface, replacement)?;
                state.interfaces = members;
                state.collection_edit_stats = work;
                (json_len(before_name), json_len(after_name))
            }
            _ => return Err(invalid("member delta target/field kind differs")),
        };
        state.encoded_upper_bound = self
            .encoded_upper_bound
            .checked_sub(old_size)
            .and_then(|bytes| bytes.checked_add(new_size))
            .filter(|bytes| *bytes <= MAX_BODY_BYTES)
            .ok_or_else(|| invalid("member document budget exceeded"))?;
        state.refresh_retained_native()?;
        Ok(state)
    }

    fn prepare_member(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_member_capture(asset, revision, request, None)
    }
    fn prepare_member_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        // Function signatures also own entry/return/call-site pins. They are a
        // multi-node command, not an isolated declaration-field delta.
        if request.operation.as_str() == "behavior.interface_set"
            && self
                .interface_from_ref(&request.target)
                .ok()
                .is_some_and(|(_, interface)| {
                    interface.kind == InterfaceKind::Function && interface.graph.is_some()
                })
        {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "member author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("member owner or dry-run differs"));
        }
        let text = |key: &str| -> Result<Option<&str>, ProjectCommandError> {
            request
                .arguments
                .get(&name(key))
                .map(|value| match value {
                    SemanticValue::Text(value) => Ok(value.as_str()),
                    _ => Err(invalid("member field must be text")),
                })
                .transpose()
        };
        let mut diff = SemanticDiff::default();
        let mut reverse_diff = SemanticDiff::default();
        let mut field = |property: &str, before: serde_json::Value, after: serde_json::Value| {
            if before != after {
                let change = |before, after| SemanticChange::PropertyChanged {
                    target: request.target.clone(),
                    property: name(property),
                    before: Some(SemanticValue::Text(
                        serde_json::to_string(&before).expect("typed member field"),
                    )),
                    after: Some(SemanticValue::Text(
                        serde_json::to_string(&after).expect("typed member field"),
                    )),
                };
                diff.changes.push(change(before.clone(), after.clone()));
                reverse_diff.changes.push(change(after, before));
            }
        };
        let (member, before, after) = if request.operation.as_str() == "behavior.variable_set" {
            let (_, variable) = self.variable_from_ref(&request.target)?;
            if let Some(value) = request.arguments.get(&name("behavior.type"))
                && public_interface::parse_pin_type_semantic(value)? != variable.data_type
            {
                return Ok(None);
            }
            let next_default = request
                .arguments
                .get(&name("behavior.value"))
                .map(behavior::parse_author_value)
                .transpose()?
                .unwrap_or_else(|| variable.default.clone());
            let changed_default = next_default != variable.default;
            if changed_default
                && (!matches!(
                    &next_default,
                    AuthorValue::Integer(_)
                        | AuthorValue::Number(_)
                        | AuthorValue::Boolean(_)
                        | AuthorValue::String(_)
                        | AuthorValue::Text(_)
                        | AuthorValue::Name(_)
                        | AuthorValue::Color(_)
                        | AuthorValue::Vector(_)
                ) || std::mem::discriminant(&next_default)
                    != std::mem::discriminant(&variable.default))
            {
                return Ok(None);
            }
            let next_name = text("behavior.name")?.unwrap_or(&variable.name).to_owned();
            field(
                "behavior.variable_name",
                json(&variable.name)?,
                json(&next_name)?,
            );
            if changed_default {
                field(
                    "behavior.variable_default",
                    json(&variable.default)?,
                    json(&next_default)?,
                );
            }
            (
                "variables",
                MemberFields::Variable {
                    name: variable.name.clone(),
                    data_type: variable.data_type,
                    default: changed_default.then(|| variable.default.clone()),
                },
                MemberFields::Variable {
                    name: next_name,
                    data_type: variable.data_type,
                    default: changed_default.then_some(next_default),
                },
            )
        } else {
            let (_, interface) = self.interface_from_ref(&request.target)?;
            if let Some(kind) = text("behavior.kind")? {
                let expected = match interface.kind {
                    InterfaceKind::Property => "property",
                    InterfaceKind::Command => "command",
                    InterfaceKind::Event => "event",
                    InterfaceKind::Function => "function",
                    InterfaceKind::Task => "task",
                };
                if kind != expected {
                    return Ok(None);
                }
            }
            if let Some(value) = request.arguments.get(&name("behavior.pure")) {
                let SemanticValue::Bool(value) = value else {
                    return Err(invalid("boolean purity required"));
                };
                if interface.kind != InterfaceKind::Function
                    || *value != (interface.purity == blueprint_definition::FunctionPurity::Pure)
                {
                    return Ok(None);
                }
            }
            if let Some(value) = text("behavior.visibility")? {
                let expected =
                    if interface.visibility == blueprint_definition::InterfaceVisibility::Public {
                        "public"
                    } else {
                        "private"
                    };
                if value != expected {
                    return Ok(None);
                }
            }
            for (key, ports) in [
                ("behavior.inputs", interface.inputs.as_slice()),
                ("behavior.outputs", interface.outputs.as_slice()),
            ] {
                if let Some(value) = request.arguments.get(&name(key)) {
                    let SemanticValue::List(values) = value else {
                        return Err(invalid("ports must be a list"));
                    };
                    if values.len() != ports.len() || values.len() > 256 {
                        return Ok(None);
                    }
                    let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                        &request.target.identity
                    else {
                        return Err(invalid("complete interface target required"));
                    };
                    for (value, port) in values.iter().zip(ports) {
                        let SemanticValue::Object(fields) = value else {
                            return Err(invalid("port must be an object"));
                        };
                        if fields.keys().any(|key| {
                            !matches!(
                                key.as_str(),
                                "behavior.name" | "behavior.type" | "behavior.port"
                            )
                        }) {
                            return Err(invalid("unknown port field"));
                        }
                        let expected = SemanticRef::document_path(
                            name("blueprint.interface_port"),
                            *document,
                            cell_semantics::SemanticPath::new(format!(
                                "{}/ports/{}",
                                path.as_str(),
                                port.id
                            ))
                            .expect("typed port path"),
                        );
                        if fields.get(&name("behavior.port"))
                            != Some(&SemanticValue::Reference(Box::new(expected)))
                            || fields.get(&name("behavior.name"))
                                != Some(&SemanticValue::Text(port.name.clone()))
                            || fields
                                .get(&name("behavior.type"))
                                .map(public_interface::parse_pin_type_semantic)
                                .transpose()?
                                != Some(port.data_type)
                        {
                            return Ok(None);
                        }
                    }
                }
            }
            for (key, expected) in [
                (
                    "behavior.graph",
                    interface.graph.map(|graph| {
                        graph_semantic_ref(
                            asset.into_raw(),
                            GraphTarget::Definition {
                                definition: self.base.document.definition().id,
                                graph,
                            },
                        )
                    }),
                ),
                (
                    "behavior.variable",
                    interface.variable.map(|id| {
                        behavior::member_ref(
                            asset.into_raw(),
                            self.base.document.definition().id,
                            "variables",
                            id,
                        )
                    }),
                ),
                (
                    "behavior.event",
                    interface.event.map(|id| {
                        behavior::member_ref(
                            asset.into_raw(),
                            self.base.document.definition().id,
                            "events",
                            id,
                        )
                    }),
                ),
            ] {
                if let Some(value) = request.arguments.get(&name(key)) {
                    let expected = expected
                        .map(|reference| SemanticValue::Reference(Box::new(reference)))
                        .unwrap_or(SemanticValue::Null);
                    if value != &expected {
                        return Ok(None);
                    }
                }
            }
            if request.arguments.contains_key(&name("behavior.mode")) {
                return Ok(None);
            }
            let next_name = text("behavior.name")?.unwrap_or(&interface.name).to_owned();
            field(
                "behavior.interface_name",
                json(&interface.name)?,
                json(&next_name)?,
            );
            (
                "interfaces",
                MemberFields::Interface {
                    name: interface.name.clone(),
                },
                MemberFields::Interface { name: next_name },
            )
        };
        let delta = MemberDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            member: member.into(),
            before,
            after,
        };
        if json_len(&delta) > MAX_DELTA_BYTES
            || json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES
        {
            return Ok(None);
        }
        capture_definition_candidate(candidate, self.apply_member(&delta, false)?);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}

impl Working {
    fn prepare_override_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !crate::function_library::is_override_request(request) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "library override author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library override owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let SemanticValue::Text(property) =
            crate::project_adapter::argument(request, "blueprint.property_name")?
        else {
            return Err(invalid("property name must be text"));
        };
        let mut candidate = before.node.property.clone();
        crate::function_library::apply_override(
            self.schema_source(),
            &mut candidate,
            property,
            crate::project_adapter::argument(request, "blueprint.property_value")?,
        )?;
        self.validate_library_context(&candidate)?;
        // Compare the actual normalized author encoding. Canonical Number
        // normalization belongs to the owning reducer, not this proof hook.
        let encode_property = |property: &NodeProperty| {
            serde_json::to_vec(property).map_err(|error| invalid(error.to_string()))
        };
        if encode_property(&candidate)? != encode_property(&before.node.property)? {
            return Ok(None);
        }
        // The owning reducer validated the complete field address and value.
        // Recompute this proof against the authorized current body; it must
        // never become a transition/history delta, including for large nodes.
        let arguments =
            serde_json::to_vec(&request.arguments).map_err(|error| invalid(error.to_string()))?;
        let arguments_digest = db::BlobId::for_bytes(&arguments).hex();
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"library_override_noop": {
                "schema_version":1,"asset":asset,"revision":revision,
                "request_id":request.request_id,"target":request.target,"property":property,
                "arguments_digest":arguments_digest,
            }}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    fn prepare_context_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !crate::function_library::is_context_request(request) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "library context author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library context owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let NodeProperty::LibraryCall(call) = &before.node.property else {
            return Err(invalid("library context requires LibraryCall"));
        };
        crate::function_library::validate_context_edit_target_with_bindings(
            self.schema_source(),
            call,
            |id| self.current_binding_kind(id),
        )?;
        let target = crate::function_library::parse_context_target(
            crate::project_adapter::argument(request, "blueprint.property_value")?,
        )?;
        if target != call.context_target {
            return Ok(None);
        }
        self.validate_library_context(&before.node.property)?;
        // Ephemeral exact proof: Project must recompute it after complete source,
        // permission and CAS checks; it is never an applicable history delta.
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"library_context_noop": {
                "schema_version":1,"asset":asset,"revision":revision,
                "request_id":request.request_id,"target":request.target,"context_target":target,
            }}),
            diff: SemanticDiff::default(),
            reverse_diff: SemanticDiff::default(),
        }))
    }
    fn prepare_error_mode(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "incremental author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("library mode owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let (_, target, _id) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete library mode node required"))?;
        let GraphTarget::Definition { graph, .. } = target;
        let mode = crate::library_error_authoring::parse_error_mode(
            crate::project_adapter::argument(request, "blueprint.error_mode")?,
        )?;
        if matches!(&before.node.property, NodeProperty::LibraryCall(call) if call.error_mode == mode)
        {
            crate::library_error_authoring::validate_mode_target(
                self.schema_source(),
                graph,
                &before.node,
            )?;
            // An ephemeral proof, never a journal/recovery delta. Large existing
            // overrides need no encoding/copy just to prove the same mode. Only
            // is_noop_action may accept this exact proof, after recomputing it.
            return Ok(Some(ProjectDomainDeltaResult {
                delta: serde_json::json!({"library_error_mode_noop": {
                    "schema_version": 1,
                    "asset": asset,
                    "revision": revision,
                    "request_id": request.request_id,
                    "target": &request.target,
                    "mode": crate::library_error_authoring::error_mode_name(mode),
                }}),
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            }));
        }
        if json_len(&before.node) > MAX_DELTA_BYTES / 4 {
            return Ok(None);
        }
        let (after_node, after_presentation) = self.current_mode_candidate(
            graph,
            &before.node,
            before.presentation.as_ref(),
            mode,
            None,
        )?;
        let delta = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit: FieldDelta::LibraryErrorMode {
                before: Box::new(before.node.as_ref().clone()),
                after: Box::new(after_node),
                before_presentation: before.presentation.clone(),
                after_presentation,
            },
        };
        if json_len(&delta) > MAX_DELTA_BYTES {
            return Ok(None);
        }
        let applied = self.apply(&delta, false)?;
        let (_, after) = applied.image(&request.target)?;
        let before_editor = self.editor(&before);
        let after_editor = applied.editor(&after);
        let old_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision,
            &before_editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &before.node)
        .expect("indexed mode author node");
        let new_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))?,
            &after_editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &after.node)
        .expect("mode retains author node");
        let mut diff = cell_semantics::diff_complete_snapshots(&old_snapshot, &new_snapshot)
            .map_err(|error| invalid(error.to_string()))?;
        let mut reverse_diff =
            cell_semantics::diff_complete_snapshots(&new_snapshot, &old_snapshot)
                .map_err(|error| invalid(error.to_string()))?;
        if before != after {
            let record = |image: &NodeImage| json(&(&image.node, &image.presentation));
            let old =
                SemanticValue::Text(serde_json::to_string(&record(&before)?).expect("mode image"));
            let new =
                SemanticValue::Text(serde_json::to_string(&record(&after)?).expect("mode image"));
            let change = |before, after| SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name("behavior.library_error_mode_record"),
                before: Some(before),
                after: Some(after),
            };
            diff.changes.insert(0, change(old.clone(), new.clone()));
            reverse_diff.changes.insert(0, change(new, old));
        }
        if json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES {
            return Ok(None);
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}

fn plan_node_resize(
    asset: AssetId,
    request: &SemanticActionRequest,
    image: NodeImage,
    axis: usize,
) -> Result<Option<(NodeDelta, f32, f32)>, ProjectCommandError> {
    let mut layout = image
        .presentation
        .clone()
        .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
    let old_dimension = layout.size[axis];
    let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
    if !crate::project_adapter::resize_node(&mut layout.size, axis, value)? {
        return Ok(None);
    }
    let new_dimension = layout.size[axis];
    let delta = NodeDelta {
        schema_version: 1,
        asset,
        target: request.target.clone(),
        edit: FieldDelta::Presentation {
            before: image.presentation,
            after: Some(layout),
        },
    };
    Ok(Some((delta, old_dimension, new_dimension)))
}

impl Working {
    fn prepare_resize(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        property: &str,
        axis: usize,
        image: NodeImage,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<ProjectDomainDeltaResult, ProjectCommandError> {
        let Some((delta, old_dimension, new_dimension)) =
            plan_node_resize(asset, request, image, axis)?
        else {
            return Ok(ProjectDomainDeltaResult {
                delta: serde_json::json!({
                    "property_noop": { "revision": revision, "request": request }
                }),
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            });
        };
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        let next = self.apply(&delta, false)?;
        let FieldDelta::Presentation { before, after } = &delta.edit else {
            unreachable!("node resize produces a presentation delta");
        };
        let appearance_value = |layout: &Option<NodePresentation>| {
            SemanticValue::Text(serde_json::to_string(layout).expect("typed node presentation"))
        };
        let old_appearance = appearance_value(before);
        let new_appearance = appearance_value(after);
        let property_change = |property, before, after| SemanticChange::PropertyChanged {
            target: request.target.clone(),
            property: name(property),
            before: Some(before),
            after: Some(after),
        };
        let diff = |old_dimension, new_dimension, old_appearance, new_appearance| SemanticDiff {
            changes: vec![
                property_change(
                    property,
                    SemanticValue::Number(f64::from(old_dimension)),
                    SemanticValue::Number(f64::from(new_dimension)),
                ),
                property_change("behavior.node_presentation", old_appearance, new_appearance),
            ],
        };
        let diff_forward = diff(
            old_dimension,
            new_dimension,
            old_appearance.clone(),
            new_appearance.clone(),
        );
        let diff_reverse = diff(new_dimension, old_dimension, new_appearance, old_appearance);
        if json_len(&diff_forward) + json_len(&diff_reverse) > MAX_DIFF_BYTES {
            return Err(invalid("node resize diff budget exceeded"));
        }
        capture_definition_candidate(candidate, next);
        Ok(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff: diff_forward,
            reverse_diff: diff_reverse,
        })
    }

    /// Apply the selected property through the ordinary author reducer. This
    /// projects one field without snapshots or reopening the graph.
    fn project_scalar_edit(
        &self,
        asset: AssetId,
        request: &SemanticActionRequest,
        before: &NodeImage,
        target: GraphTarget,
        id: NodeId,
        property: Option<&str>,
        mut editor: BlueprintEditor,
    ) -> Result<(BlueprintEditor, NodeDelta), ProjectCommandError> {
        let registry = &self.base.registry;
        if let Some(
            property @ ("blueprint.library_input"
            | "blueprint.library_parameter"
            | "blueprint.library_context"),
        ) = property
        {
            let value = crate::project_adapter::argument(request, "blueprint.property_value")?;
            if property == "blueprint.library_context" {
                crate::function_library::apply_context_with_bindings(
                    self.schema_source(),
                    &mut editor.node_mut(id).expect("indexed node").property,
                    value,
                    |id| self.current_binding_kind(id),
                )?;
            } else {
                crate::function_library::apply_override(
                    self.schema_source(),
                    &mut editor.node_mut(id).expect("indexed node").property,
                    property,
                    value,
                )?;
            }
        } else {
            editor = crate::project_adapter::apply_semantic_request_to_owned_candidate(
                editor,
                registry,
                asset.into_raw(),
                target,
                request,
            )?;
        }
        let edited = editor.node(id).expect("scalar reducer retains node");
        self.validate_library_context(&edited.property)?;
        let edit = match property {
            Some("blueprint.title") => FieldDelta::Title {
                before: before.node.title.clone(),
                after: edited.title.clone(),
            },
            Some("blueprint.enabled") => FieldDelta::Enabled {
                before: before.node.enabled,
                after: edited.enabled,
            },
            Some(_) => FieldDelta::Property {
                before: before.node.property.clone(),
                after: edited.property.clone(),
            },
            None => FieldDelta::Presentation {
                before: before.presentation.clone(),
                after: Some(NodePresentation {
                    position: [edited.position.x, edited.position.y],
                    size: [edited.size.x, edited.size.y],
                }),
            },
        };
        let delta = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit,
        };
        Ok((editor, delta))
    }
    fn prepare_topology_with_birth_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if request.operation.as_str() == "blueprint.property_set" {
            self.prepare_pin_shape_capture(asset, revision, request, birth, candidate)
        } else {
            self.prepare_topology(asset, revision, request)
        }
    }
    fn prepare_action_with_birth(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_action_with_birth_capture(asset, revision, request, birth, None)
    }
    fn prepare_action_with_birth_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&crate::property_pin_birth::PropertyPinBirth>,
        mut candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if matches!(
            request.operation.as_str(),
            "blueprint.node_create" | "blueprint.library_call_create"
        ) {
            if !self.indexed_definition() {
                return Ok(None);
            }
            return Err(invalid(
                "node_create requires the original Project command preparation context",
            ));
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.pin_connect" | "blueprint.pin_disconnect"
            )
        {
            return self.prepare_wire_patch_capture(asset, revision, request, candidate);
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.node_delete" | "blueprint.nodes_delete"
            )
        {
            return self.prepare_node_delete_capture(asset, revision, request, candidate);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_delete"
                | "blueprint.nodes_delete"
                | "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
        ) {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        if request.operation.as_str() == "blueprint.organize" {
            return self.prepare_organization(asset, revision, request);
        }
        if request.operation.as_str() == "blueprint.library_error_mode" {
            if self.indexed_definition() {
                return self.prepare_pin_shape_capture(asset, revision, request, birth, candidate);
            }
            return self.prepare_error_mode(asset, revision, request);
        }
        if let Some(proof) = self.prepare_override_noop(asset, revision, request)? {
            return Ok(Some(proof));
        }
        if let Some(proof) = self.prepare_context_noop(asset, revision, request)? {
            return Ok(Some(proof));
        }

        if matches!(
            request.operation.as_str(),
            "behavior.variable_set" | "behavior.interface_set"
        ) {
            return self.prepare_member_capture(asset, revision, request, candidate);
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.node_move" | "blueprint.nodes_move"
        ) {
            return self
                .prepare_moves_with_noop_capture(asset, revision, request, candidate)
                .map(|(r, _)| Some(r));
        }
        if !matches!(
            request.operation.as_str(),
            "blueprint.property_set" | "blueprint.node_move"
        ) {
            return Ok(None);
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "incremental author revision changed",
            ));
        }
        if asset != self.base.asset || request.dry_run {
            return Err(invalid("incremental action owner or dry-run differs"));
        }
        cell_project::validate_domain_request(behavior::behavior_operation_schema_ref(), request)?;
        let (_, before) = self.image(&request.target)?;
        let (_, target, id) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("complete node target required"))?;
        let property = if request.operation.as_str() == "blueprint.property_set" {
            let SemanticValue::Text(property) =
                crate::project_adapter::argument(request, "blueprint.property_name")?
            else {
                return Err(invalid("property name must be text"));
            };
            if let Some(axis) = crate::project_adapter::node_dimension(property) {
                return self
                    .prepare_resize(asset, revision, request, property, axis, before, candidate)
                    .map(Some);
            }
            if matches!(before.node.property, NodeProperty::PrintString(_))
                && !self.indexed_definition()
                && !matches!(property.as_str(), "blueprint.title" | "blueprint.enabled")
            {
                return Ok(None);
            }
            if !matches!(
                property.as_str(),
                "blueprint.title"
                    | "blueprint.enabled"
                    | "blueprint.value"
                    | "blueprint.library_input"
                    | "blueprint.library_parameter"
                    | "blueprint.library_context"
                    | "blueprint.print_to_screen"
                    | "blueprint.print_to_log"
                    | "blueprint.duration"
                    | "blueprint.text_color"
                    | "blueprint.key"
                    | "blueprint.text"
            ) || (property == "blueprint.value"
                && (!fixed_property(&before.node.property)
                    || before.node.template.requires_definition_context()))
            {
                return self.prepare_topology_with_birth_capture(
                    asset, revision, request, birth, candidate,
                );
            }
            Some(property.as_str())
        } else {
            None
        };
        if matches!(property, Some("blueprint.title" | "blueprint.enabled"))
            && self.indexed_definition()
        {
            if let Some(result) = self.prepare_common_field_capture(
                asset,
                revision,
                request,
                candidate.as_deref_mut(),
            )? {
                return Ok(Some(result));
            }
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        // Large touched nodes use the full adapter rather than unbounded scalar receipts.
        if json_len(&before.node) > MAX_DELTA_BYTES / 4 {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        let registry = &self.base.registry;
        let editor = self.editor(&before);
        let old_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            revision,
            &editor,
            registry,
        )
        .author_node_family_snapshot(self.schema_source(), &before.node)
        .expect("indexed author node");
        let (editor, delta) =
            self.project_scalar_edit(asset, request, &before, target, id, property, editor)?;
        let edited = editor.node(id).expect("projected scalar node");
        if json_len(&delta) > MAX_DELTA_BYTES {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        // Prepare validates the exact reversible payload before any Project mutation.
        let applied = self.apply(&delta, false)?;
        let (_, after_image) = applied.image(&request.target)?;
        let (field, old, new) = match &delta.edit {
            FieldDelta::Title { before, after } => {
                ("behavior.node_title", json(before)?, json(after)?)
            }
            FieldDelta::Enabled { before, after } => {
                ("behavior.node_enabled", json(before)?, json(after)?)
            }
            FieldDelta::Property { before, after } => {
                ("behavior.node_property", json(before)?, json(after)?)
            }
            FieldDelta::LibraryErrorMode { .. } => {
                unreachable!("mode has its own complete receipt")
            }
            FieldDelta::Presentation { before, after } => {
                ("behavior.node_presentation", json(before)?, json(after)?)
            }
        };
        let unchanged = exact_json_eq(&old, &new);
        let property_noop = unchanged
            && self.indexed_definition()
            && request.operation.as_str() == "blueprint.property_set"
            && !crate::function_library::is_override_request(request)
            && !crate::function_library::is_context_request(request)
            && exact_json_eq(before.node.as_ref(), &crate::NodeData::from(edited));
        // An exact no-op needs no successor revision. The full reducer and identity
        // checks above still run at the revision ceiling; actual edits must advance.
        let next_revision = if property_noop {
            revision
        } else {
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("author revision exhausted"))?
        };
        let new_snapshot = BlueprintSemanticAdapter::new_for_graph(
            asset.into_raw(),
            target,
            next_revision,
            &editor,
            registry,
        )
        .author_node_family_snapshot(self.schema_source(), &after_image.node)
        .expect("scalar reducer retains author node");
        let mut diff = cell_semantics::diff_complete_snapshots(&old_snapshot, &new_snapshot)
            .map_err(|error| invalid(error.to_string()))?;
        let mut reverse_diff =
            cell_semantics::diff_complete_snapshots(&new_snapshot, &old_snapshot)
                .map_err(|error| invalid(error.to_string()))?;
        if !unchanged {
            let change = |before, after| SemanticChange::PropertyChanged {
                target: request.target.clone(),
                property: name(field),
                before: Some(SemanticValue::Text(
                    serde_json::to_string(&before).expect("typed field"),
                )),
                after: Some(SemanticValue::Text(
                    serde_json::to_string(&after).expect("typed field"),
                )),
            };
            diff.changes.insert(0, change(old.clone(), new.clone()));
            reverse_diff.changes.insert(0, change(new, old));
        }
        if json_len(&diff) + json_len(&reverse_diff) > MAX_DIFF_BYTES {
            return self
                .prepare_topology_with_birth_capture(asset, revision, request, birth, candidate);
        }
        if property_noop {
            if !diff.changes.is_empty() || !reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged property has nonempty semantic diff"));
            }
            // This transient proof is bound to the request and author revision.
            // It is re-executed by is_noop_action and never enters history.
            let proof = serde_json::json!({"property_noop": {
                "revision": revision, "request": request, "delta": delta,
            }});
            if json_len(&proof) > MAX_DELTA_BYTES {
                return self.prepare_topology_with_birth_capture(
                    asset, revision, request, birth, candidate,
                );
            }
            return Ok(Some(ProjectDomainDeltaResult {
                delta: proof,
                diff,
                reverse_diff,
            }));
        }
        capture_definition_candidate(candidate, applied);
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
}

impl Working {
    fn transition_record(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.get("property_noop").is_some() || delta.get("wire_noop").is_some() {
            return Err(invalid("no-op proof cannot be replayed"));
        }
        if delta.get("node_delete").is_some() {
            let delta = node_delete::decode(self.base.asset, delta)?;
            return self.apply_node_delete(&delta, reverse);
        }
        if delta.get("pin_shape").is_some() {
            let delta = pin_shape::decode(self.base.asset, delta, true)?;
            return self.apply_pin_shape(&delta, reverse);
        }
        if delta.get("property_topology").is_some() {
            return Err(invalid("PropertyTopology is not a current Program delta"));
        }
        if delta.get("wire_patch").is_some() {
            if !self.indexed_definition() {
                return Err(invalid(
                    "standalone wire variant is unavailable for embedded/Library",
                ));
            }
            let wire = wire_patch::decode_for_transition(self.base.asset, delta)?;
            return self.apply_wire_patch(&wire, reverse);
        }
        if delta.get("node_insert").is_some() {
            node_insert::validate_persisted(self.base.asset, delta)?;
            let insert =
                serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
            return self.apply_node_insert(&insert, reverse);
        }
        if delta.get("member").is_some() {
            if json_len(delta) > MAX_DELTA_BYTES {
                return Err(invalid("member delta exceeds budget"));
            }
            let member = serde_json::from_value(delta.clone())
                .map_err(|error| invalid(error.to_string()))?;
            return self.apply_member(&member, reverse);
        }
        if delta.get("moves").is_some() {
            if json_len(delta) > MAX_MOVE_DELTA_BYTES {
                return Err(invalid("move batch exceeds budget"));
            }
            let batch = serde_json::from_value(delta.clone())
                .map_err(|error| invalid(error.to_string()))?;
            return self.apply_moves(&batch, reverse);
        }
        if json_len(delta) > MAX_DELTA_BYTES {
            return Err(invalid("incremental delta exceeds budget"));
        }
        let delta =
            serde_json::from_value(delta.clone()).map_err(|error| invalid(error.to_string()))?;
        self.apply(&delta, reverse)
    }
}

impl Working {
    fn prepare_with_context_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
        candidate: Option<&mut Option<Working>>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if matches!(
            request.operation.as_str(),
            "blueprint.node_create" | "blueprint.library_call_create"
        ) && self.indexed_definition()
        {
            let context = context.ok_or_else(|| {
                invalid("node_create requires the original Project command preparation context")
            })?;
            return self.prepare_node_insert_capture(asset, revision, request, context, candidate);
        }
        if self.indexed_definition()
            && matches!(
                request.operation.as_str(),
                "blueprint.property_set" | "blueprint.library_error_mode"
            )
        {
            let birth = context
                .map(|context| {
                    crate::property_pin_birth::PropertyPinBirth::from_context(asset, context)
                })
                .transpose()?;
            return self.prepare_action_with_birth_capture(
                asset,
                revision,
                request,
                birth.as_ref(),
                candidate,
            );
        }
        self.prepare_action_with_birth_capture(asset, revision, request, None, candidate)
    }
}
impl ProjectDomainWorkingState for Working {
    fn requires_transition_budget(&self) -> bool {
        matches!(self.base.document, Document::Program(_))
    }
    fn retained_root_upper_bound(&self) -> Option<u64> {
        self.requires_transition_budget()
            .then_some(self.retained_native)
    }
    fn transition_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTypedActionUpperBound>, ProjectCommandError> {
        self.transition_budget_upper_bound(delta, reverse, encoded_delta_bytes)
            .map(|upper| upper.map(|upper| upper.peak))
    }
    fn transition_budget_upper_bound(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
        encoded_delta_bytes: u64,
    ) -> Result<Option<cell_project::ProjectDomainTransitionUpperBound>, ProjectCommandError> {
        if !self.requires_transition_budget() {
            return Ok(None);
        }
        Ok(Some(node_budget::transition_upper(
            self,
            delta,
            encoded_delta_bytes,
            reverse,
        )?))
    }
    fn schema(&self) -> &str {
        self.schema
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    /// Read-only component access is borrowed from this exact immutable root.
    /// Lease authorization, root identity and budgets remain at the Project port.
    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        (schema == self.schema()).then_some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        // Any changed node makes is_original() false, so encode() must use the
        // current canonical projection. In particular a cold source containing
        // an inserted node must not retain its longer byte credit after Undo.
        // Empty dirty roots can still emit original valid noncanonical bytes;
        // retain that separate bound without scanning the author collections.
        if self.changed_nodes.is_empty() {
            self.encoded_upper_bound.max(self.base.original.len())
        } else {
            self.encoded_upper_bound
        }
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.base.references
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if request.operation.as_str() == "blueprint.property_set"
            && (self.indexed_definition()
                || crate::project_adapter::argument_text(request, "blueprint.property_name")
                    .is_ok_and(|property| {
                        crate::project_adapter::node_dimension(property).is_some()
                    }))
            && !crate::function_library::is_override_request(request)
            && !crate::function_library::is_context_request(request)
        {
            if !prepared.diff.changes.is_empty()
                || !prepared.reverse_diff.changes.is_empty()
                || prepared.delta.get("property_noop").is_none()
            {
                return Ok(false);
            }
            return Ok(self
                .prepare_action(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && exact_json_eq(&verified.delta, &prepared.delta)
                }));
        }
        if matches!(
            request.operation.as_str(),
            "blueprint.pin_connect" | "blueprint.pin_disconnect"
        ) {
            if !prepared.diff.changes.is_empty()
                || !prepared.reverse_diff.changes.is_empty()
                || prepared.delta.get("wire_noop").is_none()
            {
                return Ok(false);
            }
            let verified = if self.indexed_definition() {
                self.prepare_wire_patch(asset, revision, request)?
            } else {
                self.prepare_topology(asset, revision, request)?
            };
            let Some(verified) = verified else {
                return Ok(false);
            };
            return Ok(verified.delta.get("wire_noop").is_some()
                && verified.diff.changes.is_empty()
                && verified.reverse_diff.changes.is_empty()
                && exact_json_eq(&verified.delta, &prepared.delta));
        }
        if request.operation.as_str() == "blueprint.nodes_move" {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            // The move parser below bounds both lists before traversing them;
            // admit exactly its two named arguments rather than serializing an
            // arbitrary caller-supplied argument tree to validate this proof.
            if request.arguments.len() != 2
                || !request.arguments.contains_key(&name("blueprint.nodes"))
                || !request.arguments.contains_key(&name("blueprint.positions"))
            {
                return Err(invalid("move no-op arguments differ"));
            }
            let (verified, unchanged) = self.prepare_moves_with_noop(asset, revision, request)?;
            // Equality first bounds the compared JSON to the freshly prepared
            // shape/fields. Exact wire equality then distinguishes signed zero;
            // numeric Value equality or an empty Diff alone is insufficient.
            return Ok(unchanged
                && verified.diff.changes.is_empty()
                && verified.reverse_diff.changes.is_empty()
                && exact_json_eq(&verified.delta, &prepared.delta));
        }
        if crate::function_library::is_override_request(request) {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            return Ok(self
                .prepare_override_noop(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.delta == prepared.delta
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && verified.delta.get("library_override_noop").is_some()
                }));
        }
        if crate::function_library::is_context_request(request) {
            if !prepared.diff.changes.is_empty() || !prepared.reverse_diff.changes.is_empty() {
                return Ok(false);
            }
            return Ok(self
                .prepare_context_noop(asset, revision, request)?
                .is_some_and(|verified| {
                    verified.delta == prepared.delta
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && verified.delta.get("library_context_noop").is_some()
                }));
        }
        if request.operation.as_str() != "blueprint.library_error_mode"
            || !prepared.diff.changes.is_empty()
            || !prepared.reverse_diff.changes.is_empty()
        {
            return Ok(false);
        }
        if self.indexed_definition() {
            return Ok(self
                .prepare_pin_shape(asset, revision, request, None)?
                .is_some_and(|verified| {
                    verified.delta.get("property_noop").is_some()
                        && verified.diff.changes.is_empty()
                        && verified.reverse_diff.changes.is_empty()
                        && exact_json_eq(&verified.delta, &prepared.delta)
                }));
        }
        // Re-run the same bounded author reducer against this immutable state.
        // Empty presentation Diff alone cannot establish that authorship is
        // unchanged: the exact node, Pin inventory and appearance must agree.
        let Some(verified) = self.prepare_error_mode(asset, revision, request)? else {
            return Ok(false);
        };
        if prepared.delta != verified.delta
            || !verified.diff.changes.is_empty()
            || !verified.reverse_diff.changes.is_empty()
        {
            return Ok(false);
        }
        Ok(verified.delta.get("library_error_mode_noop").is_some())
    }
    fn prepare_action_with_context(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_with_context_capture(asset, revision, request, context, None)
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        self.prepare_action_with_birth(asset, revision, request, None)
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if self.indexed_definition()
            && matches!(
                delta.get("topology").and_then(serde_json::Value::as_str),
                Some("pin_connect" | "pin_disconnect" | "nodes_delete")
            )
        {
            return Err(invalid("standalone topology wire variant is not current"));
        }
        if delta.get("topology").is_some() {
            topology::validate_persisted(self.base.asset, delta)?;
            let delta =
                serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
            return self.apply_topology(&delta, reverse);
        }
        Ok(Arc::new(self.transition_record(delta, reverse)?))
    }
    fn encode(&self) -> Vec<u8> {
        if self.is_original() {
            return self.base.original.as_vec().clone();
        }
        count_encode();
        if self.headers.is_some() {
            return serde_json::to_vec_pretty(&self.materialize_definition())
                .expect("validated current Definition");
        }
        self.base.document.with_definition(|definition| {
            self.write_current_members(definition);
            self.apply_node_images(definition);
        })
    }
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
/// An immutable lease on the current typed definition. Clone only shares roots.
/// Graph nodes are read through the lease, including every accepted scalar delta.
#[derive(Clone)]
pub struct BlueprintWorkingDefinition {
    state: Arc<Working>,
}

/// Current graph projection without a byte image or an owned full graph clone.
#[derive(Clone)]
pub struct BlueprintWorkingGraph {
    state: Arc<Working>,
    graph: GraphId,
    source_index: Option<usize>,
}

pub fn project_working_definition(
    bytes: &cell_project::ProjectDocumentBytes,
) -> Option<BlueprintWorkingDefinition> {
    working_definition_from_state(bytes.working_state()?.as_ref())
}

/// Borrows an embedded component through its owning immutable root.
pub fn working_definition_from_state(
    state: &dyn ProjectDomainWorkingState,
) -> Option<BlueprintWorkingDefinition> {
    state
        .as_any()
        .and_then(working_definition_from_component)
        .or_else(|| working_definition_from_component(state.component(state.schema())?))
}
/// A read-only definition lease borrowed from an owning Project root component.
pub fn working_definition_from_component(
    any: &dyn std::any::Any,
) -> Option<BlueprintWorkingDefinition> {
    if let Some(component) = any.downcast_ref::<BlueprintWorkingDefinition>() {
        return Some(component.clone());
    }
    if let Some(state) = any.downcast_ref::<Working>() {
        return Some(BlueprintWorkingDefinition {
            state: Arc::new(state.clone()),
        });
    }
    let embedded = any.downcast_ref::<embedded::EmbeddedWorking>()?;
    (embedded.definitions.len() == 1).then(|| BlueprintWorkingDefinition {
        state: embedded.definitions.values().next().unwrap().clone(),
    })
}

pub fn project_working_definition_for(
    bytes: &cell_project::ProjectDocumentBytes,
    definition: DefinitionId,
) -> Option<BlueprintWorkingDefinition> {
    if let Some(lease) = project_working_definition(bytes).filter(|lease| lease.id() == definition)
    {
        return Some(lease);
    }
    let state = bytes.working_state()?;
    let any = state.as_any()?;
    let embedded = any
        .downcast_ref::<embedded::EmbeddedWorking>()
        .or_else(|| {
            state
                .component(state.schema())?
                .downcast_ref::<embedded::EmbeddedWorking>()
        })?;
    Some(BlueprintWorkingDefinition {
        state: embedded.definitions.get(&definition)?.clone(),
    })
}

pub fn project_working_graph(
    bytes: &cell_project::ProjectDocumentBytes,
    target: GraphTarget,
) -> Option<BlueprintWorkingGraph> {
    let GraphTarget::Definition { definition, .. } = target;
    project_working_definition_for(bytes, definition)?.graph(target)
}

impl BlueprintWorkingDefinition {
    /// Branch/path work of the latest transition (summed for move batches),
    /// including declaration/name roots and reverse-validation group scratch.
    /// This does not count scans, payload bytes, allocator traffic or live memory.
    pub fn collection_edit_stats(&self) -> CollectionEditStats {
        self.state.collection_edit_stats
    }
    pub fn variables_iter(&self) -> impl Clone + ExactSizeIterator<Item = &VariableDeclaration> {
        self.state.variables.iter()
    }
    pub fn interfaces_iter(&self) -> impl Clone + ExactSizeIterator<Item = &InterfaceDeclaration> {
        self.state.interfaces.iter()
    }
    pub fn variable_count(&self) -> usize {
        self.state.variables.len()
    }
    pub fn interface_count(&self) -> usize {
        self.state.interfaces.len()
    }
    pub fn variable(&self, id: blueprint_definition::VariableId) -> Option<&VariableDeclaration> {
        self.state.variables.get(&id)
    }
    pub fn interface(&self, id: blueprint_definition::ExportId) -> Option<&InterfaceDeclaration> {
        self.state.interfaces.get(&id)
    }
    /// Borrow the immutable import snapshot for local field views/replay.
    pub fn library_imports(&self) -> &[blueprint_definition::LibraryImport] {
        &self.state.schema_source().library_imports
    }
    pub fn asset(&self) -> AssetId {
        self.state.base.asset
    }
    pub fn id(&self) -> DefinitionId {
        self.state.base.document.definition().id
    }
    pub fn main_graph(&self) -> Option<GraphId> {
        match &self.state.base.document {
            Document::Program(document) => Some(document.main_graph),
            Document::Definition(_) if self.state.headers.is_some() => {
                self.state.current_members.main_event_graph()
            }
            Document::Library(_) | Document::Definition(_) => None,
        }
    }
    pub fn graph(&self, target: GraphTarget) -> Option<BlueprintWorkingGraph> {
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.id() {
            return None;
        }
        let source_index = match &self.state.headers {
            Some(headers) => headers.graphs.get(&graph)?.source,
            None => Some(
                self.state
                    .base
                    .document
                    .definition()
                    .graphs
                    .iter()
                    .position(|g| g.id == graph)?,
            ),
        };
        Some(BlueprintWorkingGraph {
            state: self.state.clone(),
            graph,
            source_index,
        })
    }
    pub fn graph_targets(&self) -> impl Iterator<Item = GraphTarget> + '_ {
        let headers = self.state.headers.as_ref();
        let baseline = headers
            .is_none()
            .then_some(self.state.base.document.definition().graphs.as_slice());
        headers
            .into_iter()
            .flat_map(|h| h.graphs.iter().map(|(id, _)| *id))
            .chain(baseline.into_iter().flatten().map(|g| g.id))
            .map(|graph| GraphTarget::Definition {
                definition: self.id(),
                graph,
            })
    }
    /// Exact accepted identity roots for domain record codecs, including retired
    /// identities. None means this host has no standalone identity-root contract.
    pub fn known_node_identities(
        &self,
    ) -> Option<impl Iterator<Item = (NodeId, GraphId, bool)> + '_> {
        Some(self.state.node_indexes.as_ref()?.known_nodes())
    }
    pub fn known_pin_identities(
        &self,
    ) -> Option<impl Iterator<Item = (BlueprintPinId, GraphId, NodeId, bool, usize)> + '_> {
        Some(self.state.node_indexes.as_ref()?.known_pins())
    }
    pub fn accepted_insert_proofs(
        &self,
    ) -> Option<impl Iterator<Item = (GraphId, NodeId, db::BlobId)> + '_> {
        Some(self.state.node_indexes.as_ref()?.accepted_insert_proofs())
    }
    pub fn bindings_iter(&self) -> impl Clone + ExactSizeIterator<Item = &BindingDeclaration> {
        let source = &self.state.base.document.definition().bindings;
        match &self.state.headers {
            Some(h) => definition_headers::Rows::Current {
                rows: h.bindings.iter(),
                source,
            },
            None => definition_headers::Rows::Baseline(source.iter()),
        }
    }
    pub fn bindings(&self) -> std::borrow::Cow<'_, [BindingDeclaration]> {
        match &self.state.headers {
            Some(_) => std::borrow::Cow::Owned(self.bindings_iter().cloned().collect()),
            None => std::borrow::Cow::Borrowed(&self.state.base.document.definition().bindings),
        }
    }
    pub fn events(&self) -> impl Clone + ExactSizeIterator<Item = &EventDeclaration> {
        self.state.current_members.events()
    }
    pub fn handlers(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &blueprint_definition::EventHandlerDeclaration> {
        self.state.current_members.handlers()
    }
    pub fn known_handler_records(
        &self,
    ) -> impl Iterator<
        Item = (
            blueprint_definition::HandlerId,
            bool,
            &blueprint_definition::EventHandlerDeclaration,
            Option<blueprint_definition::HandlerId>,
            Option<blueprint_definition::HandlerId>,
        ),
    > {
        self.state.current_members.known_handlers()
    }
    pub(crate) fn prepare_paged_action(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<
        Option<(
            ProjectDomainDeltaResult,
            Option<Arc<dyn ProjectDomainWorkingState>>,
        )>,
        ProjectCommandError,
    > {
        let mut candidate = None;
        let result = self.state.prepare_with_context_capture(
            self.asset(),
            revision,
            request,
            Some(context),
            Some(&mut candidate),
        )?;
        Ok(result.map(|result| {
            let candidate =
                candidate.map(|root| Arc::new(root) as Arc<dyn ProjectDomainWorkingState>);
            (result, candidate)
        }))
    }

    pub(crate) fn materialize_program(&self) -> Option<BlueprintProgramDocument> {
        let Document::Program(program) = &self.state.base.document else {
            return None;
        };
        Some(BlueprintProgramDocument::new(
            BehaviorAttachment {
                slot_id: program.attachment.slot_id,
                source: BehaviorSource::Inline {
                    definition: Box::new(self.materialize()),
                },
                slot: program.attachment.slot.clone(),
            },
            program.main_graph,
        ))
    }

    /// Explicit full typed snapshot for compilation/export. This clones the
    /// complete definition; warm projection delivery should use graph leases.
    pub fn materialize(&self) -> BlueprintDefinition {
        self.state.materialize_definition()
    }
}

impl BlueprintWorkingGraph {
    fn baseline(&self) -> Option<&GraphDefinition> {
        self.source_index
            .map(|i| &self.state.base.document.definition().graphs[i])
    }
    fn data(&self) -> &GraphData {
        &self.baseline().expect("legacy graph data source").data
    }
    pub fn target(&self) -> GraphTarget {
        GraphTarget::Definition {
            definition: self.state.base.document.definition().id,
            graph: self.graph,
        }
    }
    pub fn asset(&self) -> AssetId {
        self.state.base.asset
    }
    pub fn name(&self) -> &str {
        self.state
            .headers
            .as_ref()
            .and_then(|h| h.graphs.get(&self.graph))
            .and_then(|g| g.name.as_deref())
            .or_else(|| self.baseline().map(|g| g.name.as_str()))
            .expect("current graph name")
    }
    fn node_members(&self) -> &NodeMembers {
        self.state
            .node_tables
            .get(&self.graph)
            .expect("validated current graph members")
    }
    pub fn nodes(&self) -> impl Iterator<Item = &NodeData> {
        self.node_members()
            .iter()
            .map(|(_, image)| image.node.as_ref())
    }
    pub fn node_count(&self) -> usize {
        self.node_members().len()
    }
    /// Borrowed current slot inventory; retired payloads and stable slot links
    /// remain observable separately from the live canonical Node list.
    pub fn known_node_records(
        &self,
    ) -> impl Iterator<
        Item = (
            NodeId,
            bool,
            &NodeData,
            Option<&NodePresentation>,
            Option<NodeId>,
            Option<NodeId>,
        ),
    > {
        let members = self.node_members();
        members.known_iter().map(move |(id, live, image)| {
            (
                id,
                live,
                image.node.as_ref(),
                image.presentation.as_ref(),
                *members.previous(&id).unwrap(),
                *members.next(&id).unwrap(),
            )
        })
    }
    pub fn node(&self, id: NodeId) -> Option<&NodeData> {
        self.node_members()
            .get(&id)
            .map(|image| image.node.as_ref())
    }
    pub fn node_presentation(&self, id: NodeId) -> Option<std::borrow::Cow<'_, NodePresentation>> {
        let image = self.node_members().get(&id)?;
        Some(image.presentation.as_ref().map_or_else(
            || std::borrow::Cow::Owned(NodePresentation::for_node(image.node.as_ref(), [0., 0.])),
            std::borrow::Cow::Borrowed,
        ))
    }
    /// Exact current override; absence is preserved independently of default geometry.
    pub fn node_presentation_override(&self, id: NodeId) -> Option<&NodePresentation> {
        self.node_members().get(&id)?.presentation.as_ref()
    }
    pub fn node_view(&self, id: NodeId) -> Option<BlueprintNode> {
        let node = self.node(id)?;
        let appearance = self.node_presentation(id)?;
        Some(BlueprintNode {
            id,
            template: node.template,
            title: node.title.clone(),
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pin_ids: node.pins.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
            position: math::Vec2::new(appearance.position[0], appearance.position[1]),
            size: math::Vec2::new(appearance.size[0], appearance.size[1]),
        })
    }
    pub fn connections_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &ConnectionData> + std::iter::FusedIterator {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wire_state::ConnectionsIter::Program(wires.graph(graph).connections()),
            None => wire_state::ConnectionsIter::Other(self.data().connections.iter()),
        }
    }
    pub fn connection_count(&self) -> usize {
        let graph = self.graph;
        self.state.wires.as_ref().map_or_else(
            || self.data().connections.len(),
            |wires| wires.graph(graph).edges.len(),
        )
    }
    pub fn groups_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (blueprint_definition::PresentationId, &CollapsedGroup)>
    {
        self.state
            .groups
            .get(&self.graph)
            .expect("current graph groups")
            .iter()
            .map(|(id, group)| (*id, group))
    }
    pub fn group(&self, id: blueprint_definition::PresentationId) -> Option<&CollapsedGroup> {
        self.state
            .groups
            .get(&self.graph)
            .expect("current graph groups")
            .get(&id)
    }
    pub fn comments(&self) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &CommentBox)> {
        let graph = self.graph;
        self.state
            .current_members
            .comments(graph)
            .iter()
            .map(|(id, value)| (*id, value))
    }
    pub fn group_pins(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &Vec<blueprint_definition::GroupPin>)>
    {
        let graph = self.graph;
        self.state
            .current_members
            .group_pins(graph)
            .iter()
            .map(|(id, value)| (*id, value))
    }
    pub fn routes_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &WireRoute)> + std::iter::FusedIterator
    {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wire_state::RoutesIter::Program(wires.graph(graph).routes.iter()),
            None => wire_state::RoutesIter::Other(self.data().presentation.routes.iter()),
        }
    }
    pub fn route(&self, id: PresentationId) -> Option<&WireRoute> {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wires.graph(graph).routes.get(&id),
            None => self.data().presentation.routes.get(&id),
        }
    }

    pub fn locals_iter(&self) -> impl Clone + ExactSizeIterator<Item = &LocalVariableDeclaration> {
        let source = self.baseline().map_or(&[][..], |g| g.locals.as_slice());
        match self
            .state
            .headers
            .as_ref()
            .and_then(|h| h.graphs.get(&self.graph))
        {
            Some(g) => definition_headers::Rows::Current {
                rows: g.locals.iter(),
                source,
            },
            None => definition_headers::Rows::Baseline(source.iter()),
        }
    }
    pub fn local_count(&self) -> usize {
        self.locals_iter().len()
    }
    pub fn locals(&self) -> std::borrow::Cow<'_, [LocalVariableDeclaration]> {
        match &self.state.headers {
            Some(_) => std::borrow::Cow::Owned(self.locals_iter().cloned().collect()),
            None => {
                std::borrow::Cow::Borrowed(&self.baseline().expect("legacy graph header").locals)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum BlueprintIncrementalTarget {
    Node {
        graph: GraphTarget,
        node: NodeId,
    },
    Variable {
        definition: DefinitionId,
        variable: VariableId,
    },
    Interface {
        definition: DefinitionId,
        interface: ExportId,
    },
}

/// Discover the actual persistent node/member footprint in an Accepted receipt.
/// None means a structural/byte-adapter receipt requiring an explicit read.
/// GUI delivery must still match the receipt cursor and owning project/asset.
pub fn project_incremental_targets(
    changes: &[cell_project::ProjectChange],
    asset: AssetId,
) -> Option<Vec<BlueprintIncrementalTarget>> {
    let mut targets = std::collections::BTreeSet::new();
    let mut semantic = false;
    for change in changes {
        match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset: owner, .. }
                if *owner == asset => {}
            cell_project::ProjectChange::Semantic {
                asset: owner, diff, ..
            } if *owner == asset => {
                semantic = true;
                for change in &diff.changes {
                    if let SemanticChange::PropertyChanged {
                        target, property, ..
                    } = change
                    {
                        if matches!(
                            property.as_str(),
                            "behavior.node_title"
                                | "behavior.node_enabled"
                                | "behavior.node_property"
                                | "behavior.node_presentation"
                        ) {
                            let (owner, graph, node) = parse_node_target(target)?;
                            if owner != asset.into_raw() {
                                return None;
                            }
                            targets.insert(BlueprintIncrementalTarget::Node { graph, node });
                        } else if matches!(
                            property.as_str(),
                            "behavior.variable_name"
                                | "behavior.variable_default"
                                | "behavior.interface_name"
                        ) {
                            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                                &target.identity
                            else {
                                return None;
                            };
                            if *document != asset.into_raw() {
                                return None;
                            }
                            let parts = path.as_str().split('/').collect::<Vec<_>>();
                            let ["behavior", definition, collection, id] = parts.as_slice() else {
                                return None;
                            };
                            let definition = definition.parse::<DefinitionId>().ok()?;
                            let member = match (property.as_str(), *collection) {
                                (
                                    "behavior.variable_name" | "behavior.variable_default",
                                    "variables",
                                ) => {
                                    let variable = id.parse::<VariableId>().ok()?;
                                    if behavior::member_ref(
                                        *document,
                                        definition,
                                        "variables",
                                        variable,
                                    ) != *target
                                    {
                                        return None;
                                    }
                                    BlueprintIncrementalTarget::Variable {
                                        definition,
                                        variable,
                                    }
                                }
                                ("behavior.interface_name", "interfaces") => {
                                    let interface = id.parse::<ExportId>().ok()?;
                                    if behavior::member_ref(
                                        *document,
                                        definition,
                                        "interfaces",
                                        interface,
                                    ) != *target
                                    {
                                        return None;
                                    }
                                    BlueprintIncrementalTarget::Interface {
                                        definition,
                                        interface,
                                    }
                                }
                                _ => return None,
                            };
                            targets.insert(member);
                        } else if !property.as_str().starts_with("blueprint.")
                            || parse_node_target(target)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| parse_pin_target(target).map(|(owner, _, _, _)| owner))
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else if let SemanticChange::NodeEnabledChanged {
                        target,
                        before,
                        after,
                    } = change
                    {
                        // A state patch is projection evidence only. The exact
                        // canonical author witness is still required to name
                        // an editable footprint, and the mirror validates it
                        // against its current baseline before changing a row.
                        if before == after
                            || parse_node_target(target)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| parse_pin_target(target).map(|(owner, _, _, _)| owner))
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else if let SemanticChange::NodeUpdated { before, after } = change {
                        if before.reference != after.reference
                            || parse_node_target(&before.reference)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| {
                                    parse_pin_target(&before.reference)
                                        .map(|(owner, _, _, _)| owner)
                                })
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
            }
            _ => return None,
        }
    }
    (semantic && !targets.is_empty()).then(|| targets.into_iter().collect())
}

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
