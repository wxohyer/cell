//! Program declarations, graph topology and sorted stable Node rows for the
//! selected author document. Durable roots and all writes belong to Project.

use crate::{
    BehaviorSource, BlueprintProgramDocument, BlueprintWorkingGraph, DefinitionLimits, ExportId,
    GraphData, GraphDefinition, GraphId, GraphPresentation, GraphTarget, INPUT_EVENT_CREATE_ACTION,
    KEY_EVENT_SET_MODIFIERS_ACTION, NoLocalTarget, NodeData, NodeId, NodePresentation, VariableId,
    attachment_working::AttachmentWorking,
    author_commands::{NODE_CREATE_INTERFACE_ARGUMENT, NODE_CREATE_VARIABLE_ARGUMENT},
    parse_graph_target, parse_node_target, parse_pin_target,
    program_adapter::incremental::{self, BlueprintWorkingDefinition},
    standalone_host::PreparedProgramHost,
};
use cell_project::{
    ProjectCommandError, ProjectDocumentPageChanges, ProjectDocumentPageGroup,
    ProjectDocumentPageSplice, ProjectDocumentPages, ProjectDomainAssetReference,
    ProjectDomainPreparationBudget, ProjectDomainPrepareContext, ProjectDomainProjection,
    ProjectDomainSchema, ProjectDomainWorkingState, ProjectErrorCode,
};
use cell_semantics::{
    SemanticActionDescriptor, SemanticActionRequest, SemanticChange, SemanticParameter,
    SemanticQuery, SemanticRef, SemanticSnapshot, SemanticValue, SemanticValueKind,
    SemanticValueSchema,
};
use db::{AssetId, AssetKind, ProjectId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
};

type Result<T> = std::result::Result<T, ProjectCommandError>;
type Environment = incremental::node_budget::domain_environment::PreparedEnvironment;

const SHELL: u8 = 1;
const GRAPH: u8 = 2;
const NODE: u8 = 3;
const FORMAT: [u8; 4] = *b"CBPP";
const VERSION: u8 = 1;
const UNKEYED: [u8; 16] = [0; 16];
const MAX_BODY: usize = 32 << 20;
const ROWS_PER_GROUP: usize = 32;
const TARGET_PAYLOAD: usize = 48 << 10;

const OPERATIONS: &[&str] = &[
    crate::behavior::graph_actions::OPERATION,
    "behavior.function_create",
    "behavior.task_create",
    "behavior.interface_set",
    "behavior.interface_delete",
    "behavior.variable_create",
    "behavior.variable_set",
    "behavior.variable_delete",
    "behavior.local_create",
    "behavior.local_set",
    "behavior.local_delete",
    "blueprint.node_create",
    INPUT_EVENT_CREATE_ACTION,
    "blueprint.key_event_create",
    "blueprint.key_event_set_input",
    KEY_EVENT_SET_MODIFIERS_ACTION,
    "blueprint.node_delete",
    "blueprint.nodes_delete",
    "blueprint.node_move",
    "blueprint.nodes_move",
    "blueprint.organize",
    "blueprint.node_clone",
    "blueprint.nodes_duplicate",
    "blueprint.fragment_paste",
    "blueprint.property_set",
    "blueprint.pin_connect",
    "blueprint.pin_disconnect",
    "blueprint.library_call_create",
    "blueprint.library_error_mode",
];

pub(crate) fn supports_operation(operation: &str) -> bool {
    OPERATIONS.contains(&operation)
}

pub(crate) fn function_edit_parameter(parameter: &str) -> bool {
    matches!(
        parameter,
        "behavior.name"
            | "behavior.kind"
            | "behavior.visibility"
            | "behavior.pure"
            | "behavior.inputs"
            | "behavior.outputs"
    )
}

pub(crate) fn scope_function_edit(
    action: &mut SemanticActionDescriptor,
    callable: Option<crate::InterfaceKind>,
) {
    if action.operation.as_str() == "behavior.interface_set" {
        action.description = Some(
            "Update a Program function or task and its local callers. Only functions support purity. Changing public ports or visibility requires a verified cross-document usage scope."
                .into(),
        );
        action.parameters.retain(|parameter| {
            function_edit_parameter(parameter.name.as_str())
                && !(callable == Some(crate::InterfaceKind::Task)
                    && parameter.name.as_str() == "behavior.pure")
        });
        if let Some(kind) = action
            .parameters
            .iter_mut()
            .find(|parameter| parameter.name.as_str() == "behavior.kind")
        {
            kind.schema.allowed = match callable {
                Some(crate::InterfaceKind::Function) => {
                    vec![SemanticValue::Text("function".into())]
                }
                Some(crate::InterfaceKind::Task) => vec![SemanticValue::Text("task".into())],
                _ => vec![
                    SemanticValue::Text("function".into()),
                    SemanticValue::Text("task".into()),
                ],
            };
        }
    }
}

pub(crate) fn describe_graph_action(action: &mut SemanticActionDescriptor) {
    let description = match action.operation.as_str() {
        crate::behavior::graph_actions::OPERATION => {
            action
                .parameters
                .retain(|p| p.name.as_str() == "behavior.actions");
            action.label = "调整蓝图连线".into();
            "Transfer a wire (pin_disconnect, pin_connect) or insert a node (nodes_move, pin_connect, pin_connect). Use complete references in one graph, without aliases."
        }
        "blueprint.organize" => {
            "Auto-arrange, align or distribute nodes on a graph without collapsed groups."
        }
        "blueprint.node_clone" | "blueprint.nodes_duplicate" => {
            "Duplicate self-contained nodes and variable accesses within this graph. Keep their internal connections and existing variable bindings."
        }
        "blueprint.fragment_paste" => {
            "Paste a self-contained fragment. Exact library dependencies must already be retained by this Program."
        }
        _ => return,
    };
    action.description = Some(description.into());
}

fn describe_node_creation(action: &mut SemanticActionDescriptor) {
    if action.operation.as_str() == "blueprint.node_create" {
        action.parameters.push(SemanticParameter {
            name: "blueprint.connect_pin".parse().expect("static parameter"),
            label: "自动接线".into(),
            description: Some("Connect the first compatible pin to this exact graph pin. A bound variable Get replaces an occupied data input. Unbound GetVariable/SetVariable promotes a data pin to an instance variable.".into()),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Reference),
        });
        action.parameters.push(SemanticParameter {
            name: "blueprint.new_pin".parse().expect("static parameter"),
            label: "新节点引脚".into(),
            description: Some("Optional stable pin key on the newly created node. Reject unavailable or incompatible pins.".into()),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Text),
        });
        action.parameters.push(SemanticParameter {
            name: "blueprint.initial_value".parse().expect("static parameter"),
            label: "常量初值".into(),
            description: Some("Literal for a newly connected constant on an input pin.".into()),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Text),
        });
        action.parameters.push(SemanticParameter {
            name: NODE_CREATE_INTERFACE_ARGUMENT.parse().expect("static parameter"),
            label: "函数或任务".into(),
            description: Some(
                "Bind CallFunction or CallTask to a complete blueprint.interface reference in the current definition."
                    .into(),
            ),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Reference),
        });
        action.parameters.push(SemanticParameter {
            name: NODE_CREATE_VARIABLE_ARGUMENT.parse().expect("static parameter"),
            label: "变量".into(),
            description: Some(
                "Bind GetVariable or SetVariable to a complete blueprint.variable reference in the current definition, or GetLocal or SetLocal to a complete blueprint.local reference in the target graph."
                    .into(),
            ),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Reference),
        });
        action.parameters.push(SemanticParameter {
            name: crate::author_commands::NODE_CREATE_HOST_OPERATION_ARGUMENT
                .parse()
                .expect("static parameter"),
            label: "宿主操作".into(),
            description: Some(
                "Bind HostQuery, HostCommand, or HostTask to a typed built-in host operation identifier."
                    .into(),
            ),
            schema: SemanticValueSchema::of_kind(SemanticValueKind::Text),
        });
    }
}

pub(crate) fn node_create_schema() -> &'static ProjectDomainSchema {
    static SCHEMA: LazyLock<ProjectDomainSchema> = LazyLock::new(|| {
        let mut profile = schema(crate::behavior::behavior_operation_schema_ref().clone());
        profile
            .operations
            .retain(|op| op.action.operation.as_str() == "blueprint.node_create");
        profile
    });
    &SCHEMA
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shell {
    program: BlueprintProgramDocument,
    graph_order: Vec<GraphId>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeRow<Node, Presentation> {
    graph: GraphId,
    ordinal: u32,
    node: Node,
    presentation: Presentation,
}

type OwnedNodeRow = NodeRow<NodeData, Option<NodePresentation>>;
type BorrowedNodeRow<'a> = NodeRow<&'a NodeData, Option<&'a NodePresentation>>;

struct Working {
    attachment: AttachmentWorking<NoLocalTarget>,
    original_slot_bytes: usize,
    next_ordinals: Arc<BTreeMap<GraphId, u32>>,
}

impl Working {
    fn definition(&self) -> &BlueprintWorkingDefinition {
        self.attachment
            .working_definition()
            .expect("inline Program")
    }

    fn materialize_program(&self) -> BlueprintProgramDocument {
        BlueprintProgramDocument::new(
            self.attachment.materialize(),
            self.definition().main_graph().expect("Program main graph"),
        )
    }
}

impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        self.definition().paged_program_state().schema()
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        if schema == self.schema() {
            return Some(self.definition());
        }
        None
    }

    fn encoded_size_upper_bound(&self) -> usize {
        self.definition()
            .paged_program_state()
            .encoded_size_upper_bound()
            .saturating_sub(self.original_slot_bytes)
            .saturating_add(self.attachment.slot_encoded_upper() as usize)
    }

    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(&self.materialize_program()).expect("validated current Program")
    }

    fn prepare_action(
        &self,
        _asset: AssetId,
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<Option<cell_project::ProjectDomainDeltaResult>> {
        Ok(None)
    }

    fn transition(
        &self,
        _delta: &serde_json::Value,
        _reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>> {
        Err(unsupported(
            "paged Program transitions require the document session",
        ))
    }

    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        self.definition().paged_program_state().referenced_assets()
    }
}

pub(crate) fn schema(mut schema: ProjectDomainSchema) -> ProjectDomainSchema {
    schema
        .operations
        .retain(|op| supports_operation(op.action.operation.as_str()));
    for operation in &mut schema.operations {
        scope_function_edit(&mut operation.action, None);
        describe_graph_action(&mut operation.action);
        describe_node_creation(&mut operation.action);
    }
    schema
}

pub(crate) fn can_query(asset: AssetId, root: &dyn ProjectDomainWorkingState) -> bool {
    root.as_any().is_some_and(|root| root.is::<Working>()) && definition(root, asset).is_ok()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn query(
    environment: &Environment,
    project: ProjectId,
    asset: AssetId,
    revision: u64,
    root: &dyn ProjectDomainWorkingState,
    query: &SemanticQuery,
    offset: usize,
    limit: usize,
    projection: Option<&ProjectDomainProjection>,
    budget_sink: &mut dyn ProjectDomainPreparationBudget,
) -> Result<Option<(SemanticSnapshot, usize)>> {
    let profile = schema(environment.operation_schema().clone());
    if projection.is_some_and(|projection| projection.schema_only) {
        return Ok(Some((SemanticSnapshot::new(profile.domain, revision), 0)));
    }
    let size = root.encoded_size_upper_bound() as u64;
    budget_sink.reserve(size * 8, size * 6, size * 4)?;
    let root = root
        .as_any()
        .and_then(|root| root.downcast_ref::<Working>())
        .filter(|root| root.attachment.asset() == asset)
        .ok_or_else(|| invalid("selected Program document is missing"))?;
    let doc = root.materialize_program();
    let mut snapshot = crate::program_adapter::query_document_with_host(
        project,
        asset,
        &doc,
        revision,
        &Default::default(),
        &host(environment),
    )?;
    for node in &mut snapshot.nodes {
        node.affordances.retain_mut(|action| {
            describe_graph_action(action);
            describe_node_creation(action);
            let operation = action.operation.as_str();
            if operation == "blueprint.organize" {
                return parse_graph_target(&node.reference)
                    .and_then(|(_, target)| root.definition().graph(target))
                    .is_some_and(|graph| graph.groups_iter().len() == 0);
            }
            if operation == "blueprint.node_clone" {
                return parse_node_target(&node.reference).is_some_and(|(_, target, id)| {
                    root.definition().graph(target).is_some_and(|graph| {
                        graph
                            .node(id)
                            .is_some_and(crate::fragment::can_duplicate_record)
                    })
                });
            }
            if !matches!(
                operation,
                "behavior.interface_set" | "behavior.interface_delete"
            ) {
                return supports_operation(operation);
            }
            let set = operation == "behavior.interface_set";
            let definition = root.definition();
            crate::behavior::member_id(
                &node.reference,
                asset.into_raw(),
                definition.id(),
                "interfaces",
            )
            .ok()
            .and_then(|id| definition.interface(id))
            .is_some_and(|row| {
                scope_function_edit(action, Some(row.kind));
                matches!(
                    row.kind,
                    crate::InterfaceKind::Function | crate::InterfaceKind::Task
                ) && row.graph.is_some()
                    && (set || row.visibility == crate::InterfaceVisibility::Private)
            })
        });
    }
    cell_project::filter_domain_snapshot(&mut snapshot, query)?;
    let total = snapshot.nodes.len();
    snapshot.nodes = snapshot
        .nodes
        .into_iter()
        .skip(offset)
        .take(limit)
        .collect();
    Ok(Some((snapshot, total)))
}

pub(crate) fn encode(
    environment: &Environment,
    asset: AssetId,
    kind: &AssetKind,
    bytes: &[u8],
) -> Result<ProjectDocumentPages> {
    require_blueprint(kind)?;
    let mut program = crate::program_document::decode_program_with_host(bytes, &host(environment))?;
    let BehaviorSource::Inline { definition } = &mut program.attachment.source else {
        return Err(unsupported(
            "selected Program pages require an inline definition",
        ));
    };
    let graphs = std::mem::take(&mut definition.graphs);
    let graph_order = graphs.iter().map(|graph| graph.id).collect();
    let mut groups = vec![group(
        asset,
        SHELL,
        UNKEYED,
        UNKEYED,
        &Shell {
            program,
            graph_order,
        },
    )?];
    groups.extend(encode_definition_graph_pages(asset, graphs, &[])?);
    let pages = ProjectDocumentPages { groups };
    pages.validate_payload_extent(MAX_BODY)?;
    Ok(pages)
}

/// Independent topology and node pages shared by Program and inline host documents.
pub fn encode_definition_graph_pages(
    asset: AssetId,
    mut graphs: Vec<GraphDefinition>,
    previous_node_ends: &[[u8; 16]],
) -> Result<Vec<ProjectDocumentPageGroup>> {
    let mut groups = Vec::new();
    graphs.sort_unstable_by_key(|graph| graph.id);
    let mut rows = Vec::new();
    for graph in &mut graphs {
        let mut presentation = std::mem::take(&mut graph.data.presentation.nodes);
        for (ordinal, node) in std::mem::take(&mut graph.data.nodes)
            .into_iter()
            .enumerate()
        {
            let appearance = presentation.remove(&node.id);
            rows.push(NodeRow {
                graph: graph.id,
                ordinal: ordinal as u32,
                node,
                presentation: appearance,
            });
        }
        let key = graph.id.to_bytes();
        groups.push(group(asset, GRAPH, key, key, graph)?);
    }
    rows.sort_unstable_by_key(|row| row.node.id);
    // Keep established node ranges stable while coalescing tiny shards (< 8 nodes)
    // so long incremental authoring histories never fragment into single-node pages.
    let mut ranges: Vec<&[OwnedNodeRow]> = Vec::new();
    let mut remaining = rows.as_slice();
    for end in previous_node_ends {
        let count = remaining.partition_point(|row| row.node.id.to_bytes() <= *end);
        let (range, rest) = remaining.split_at(count);
        if !range.is_empty() {
            ranges.push(range);
        }
        remaining = rest;
    }
    if !remaining.is_empty() {
        ranges.push(remaining);
    }
    const MIN_COALESCE_ROWS: usize = ROWS_PER_GROUP / 4;
    let mut merged: Vec<Vec<&OwnedNodeRow>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(prev) = merged.last_mut()
            && (prev.len() < MIN_COALESCE_ROWS || range.len() < MIN_COALESCE_ROWS)
            && prev.len() + range.len() <= ROWS_PER_GROUP
        {
            prev.extend(range.iter());
        } else {
            merged.push(range.iter().collect());
        }
    }
    for range in merged {
        groups.extend(encode_nodes(asset, range.into_iter().map(borrow))?);
    }
    Ok(groups)
}

pub(crate) fn open(
    environment: Arc<Environment>,
    asset: AssetId,
    kind: &AssetKind,
    pages: &ProjectDocumentPages,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    require_blueprint(kind)?;
    pages.validate_payload_extent(MAX_BODY)?;
    let (shell, groups) = pages
        .groups
        .split_first()
        .ok_or_else(|| invalid("Program shell missing"))?;
    let Shell {
        mut program,
        graph_order,
    } = decode_shell(asset, shell)?;
    let BehaviorSource::Inline { definition: inline } = &mut program.attachment.source else {
        return Err(invalid("Program shell is missing its inline definition"));
    };
    let limits = DefinitionLimits::default();
    if !inline.graphs.is_empty() || graph_order.len() > limits.graphs {
        return Err(invalid("invalid Program shell graph inventory"));
    }
    let (graphs, next_ordinals) = decode_graph_pages_with_order(asset, graph_order, groups)?;
    inline.graphs = graphs;
    open_program(environment, asset, program, next_ordinals)
}

fn open_program(
    environment: Arc<Environment>,
    asset: AssetId,
    program: BlueprintProgramDocument,
    next_ordinals: BTreeMap<GraphId, u32>,
) -> Result<Arc<dyn ProjectDomainWorkingState>> {
    let bytes = crate::program_document::encode_program_with_host(&program, &host(&environment))?;
    let bytes = Arc::new(bytes.into_boxed_slice().into_vec());
    environment.require_record_construction_plan()?;
    let slot_id = program.attachment.slot_id;
    let slot = program.attachment.slot.clone();
    let inner = incremental::open_validated_program(
        asset,
        bytes.as_slice(),
        program,
        environment,
        Some(bytes.clone()),
        true,
    )?
    .ok_or_else(|| invalid("paged Program working root is missing"))?;
    let attachment = AttachmentWorking::from_inline(
        slot_id,
        definition(inner.as_ref(), asset)?,
        slot,
        |local| match *local {},
    )?;
    Ok(Arc::new(Working {
        original_slot_bytes: attachment.slot_exact_bytes() as usize,
        attachment,
        next_ordinals: Arc::new(next_ordinals),
    }))
}

/// Restore declared graph and node order, checking every page's owner and range.
pub fn decode_definition_graph_pages(
    asset: AssetId,
    graph_order: Vec<GraphId>,
    groups: &[ProjectDocumentPageGroup],
) -> Result<Vec<GraphDefinition>> {
    decode_graph_pages_with_order(asset, graph_order, groups).map(|(graphs, _)| graphs)
}

fn decode_graph_pages_with_order(
    asset: AssetId,
    graph_order: Vec<GraphId>,
    groups: &[ProjectDocumentPageGroup],
) -> Result<(Vec<GraphDefinition>, BTreeMap<GraphId, u32>)> {
    let limits = DefinitionLimits::default();
    if graph_order.len() > limits.graphs {
        return Err(budget("graph inventory exceeds definition limit"));
    }
    let mut output = Vec::with_capacity(graph_order.len());
    let mut next_ordinals = BTreeMap::new();
    let mut graphs = BTreeMap::<_, (GraphDefinition, Vec<OwnedNodeRow>)>::new();
    let mut node_count = 0;
    for group in groups {
        match group.role {
            GRAPH => {
                if graphs.len() >= limits.graphs {
                    return Err(budget("Program graph page count exceeds definition limit"));
                }
                let graph: GraphDefinition = decode_group(asset, group)?;
                let key = graph.id.to_bytes();
                if (group.first, group.last) != (key, key)
                    || !graph.data.nodes.is_empty()
                    || !graph.data.presentation.nodes.is_empty()
                {
                    return Err(invalid("Program graph page ownership or contents differ"));
                }
                if graphs.insert(graph.id, (graph, Vec::new())).is_some() {
                    return Err(invalid("repeated graph page"));
                }
            }
            NODE => {
                let rows = decode_nodes(asset, group)?;
                node_count += rows.len();
                if node_count > limits.nodes {
                    return Err(budget("Program node page count exceeds definition limit"));
                }
                for row in rows {
                    let (_, nodes) = graphs
                        .get_mut(&row.graph)
                        .ok_or_else(|| invalid("Program node belongs to a missing graph"))?;
                    nodes.push(row);
                }
            }
            _ => return Err(invalid("unknown Program page role")),
        }
    }
    for id in graph_order {
        let (mut graph, mut rows) = graphs
            .remove(&id)
            .ok_or_else(|| invalid("missing or repeated Program graph in declaration order"))?;
        rows.sort_unstable_by_key(|row| row.ordinal);
        let mut next_ordinal = 0;
        for row in rows {
            if row.ordinal < next_ordinal {
                return Err(invalid("Program node order contains a repeated ordinal"));
            }
            // Deleted nodes leave gaps so subsequent immutable groups retain
            // their original payloads. Ordinals only describe graph order.
            next_ordinal = row
                .ordinal
                .checked_add(1)
                .ok_or_else(|| invalid("Program node order exhausted"))?;
            if let Some(presentation) = row.presentation {
                graph
                    .data
                    .presentation
                    .nodes
                    .insert(row.node.id, presentation);
            }
            graph.data.nodes.push(row.node);
        }
        next_ordinals.insert(id, next_ordinal);
        output.push(graph);
    }
    if !graphs.is_empty() {
        return Err(invalid(
            "unexpected graph outside Program declaration order",
        ));
    }
    Ok((output, next_ordinals))
}

/// A resource edit can change both the retained declaration and the exact
/// dependency set. Rebuild the indexed root with the same validation as open,
/// but persist only the shell and the affected stable node group.
pub(crate) fn prepare_library_call(
    environment: Arc<Environment>,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    sources: &cell_project::ProjectDomainDescriptors,
) -> Result<ProjectDocumentPageChanges> {
    let asset = context.asset();
    let root = source
        .as_any()
        .and_then(|s| s.downcast_ref::<Working>())
        .ok_or_else(|| invalid("selected Program working root is missing"))?;
    let (_, target) = parse_graph_target(&request.target)
        .ok_or_else(|| invalid("library creation requires a graph"))?;
    let GraphTarget::Definition { graph, .. } = target;
    let mut ordinals = root.next_ordinals.as_ref().clone();
    let slot = ordinals
        .get_mut(&graph)
        .ok_or_else(|| invalid("Program graph order missing"))?;
    let ordinal = *slot;
    *slot = ordinal
        .checked_add(1)
        .ok_or_else(|| budget("Program node order exhausted"))?;
    let applied = crate::program_adapter::create_library_call(
        asset,
        &source.encode(),
        revision,
        request,
        sources,
        context,
        &host(&environment),
    )?;
    let program =
        crate::program_document::decode_program_with_host(&applied.bytes, &host(&environment))?;
    let candidate = open_program(environment, asset, program, ordinals)?;
    let next = candidate
        .as_any()
        .and_then(|s| s.downcast_ref::<Working>())
        .ok_or_else(|| invalid("prepared Program working root is missing"))?;
    let birth = incremental::node_insert::NodeCreateBirth::from_context(context);
    let node = crate::project_adapter::confirmed_create_id(request, &birth)?;
    let mut splices = Vec::new();
    edit_shell(
        asset,
        pages,
        &root.attachment,
        &next.attachment,
        &Effect {
            library_imports: true,
            ..Default::default()
        },
        &mut splices,
    )?;
    edit_nodes(
        asset,
        pages,
        &[GraphNodeEdits {
            graph,
            before: root.definition().graph(target),
            after: next.definition().graph(target),
            nodes: BTreeMap::from([(node, Some(ordinal))]),
        }],
        &mut splices,
    )?;
    Ok(ProjectDocumentPageChanges {
        candidate,
        result: cell_project::ProjectDomainDeltaResult {
            delta: serde_json::Value::Null,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        },
        splices,
    })
}

pub(crate) fn prepare(
    asset: AssetId,
    revision: u64,
    source: &Arc<dyn ProjectDomainWorkingState>,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
) -> Result<ProjectDocumentPageChanges> {
    if !supports_operation(request.operation.as_str()) {
        return Err(unsupported("operation has no paged Program producer"));
    }
    let root = source
        .as_any()
        .and_then(|root| root.downcast_ref::<Working>())
        .ok_or_else(|| invalid("selected Program working root is missing"))?;
    let current = definition(root, asset)?;
    if matches!(
        request.operation.as_str(),
        "behavior.function_create" | "behavior.task_create" | "behavior.interface_delete"
    ) {
        return prepare_function(root, &current, revision, pages, request, context);
    }
    let member_edit = matches!(
        request.operation.as_str(),
        "behavior.variable_create"
            | "behavior.variable_set"
            | "behavior.variable_delete"
            | "behavior.local_create"
            | "behavior.local_set"
            | "behavior.local_delete"
            | "behavior.interface_set"
    );
    let connected = request.operation.as_str() == "blueprint.node_create"
        && request.arguments.contains_key("blueprint.connect_pin");
    if !connected
        && (request.arguments.contains_key("blueprint.initial_value")
            || request.arguments.contains_key("blueprint.new_pin"))
    {
        return Err(invalid("an input literal or new pin requires a connection"));
    }
    let wiring = request.operation.as_str() == crate::behavior::graph_actions::OPERATION;
    let (result, attachment) = if wiring {
        let (result, next) = current.prepare_paged_wiring(revision, request, context)?;
        if result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty() {
            return Ok(noop(source, result));
        }
        (result, root.attachment.with_definition(next)?)
    } else if connected
        || matches!(
            request.operation.as_str(),
            "blueprint.node_clone" | "blueprint.nodes_duplicate" | "blueprint.fragment_paste"
        )
    {
        current.prepare_paged_fragment(&root.attachment, revision, request, context)?
    } else if member_edit {
        let (result, attachment) =
            current.prepare_paged_member(&root.attachment, revision, request, context)?;
        if result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty() {
            return Ok(noop(source, result));
        }
        (result, attachment)
    } else {
        let current_state = current.paged_program_state();
        let (result, candidate) = current
            .prepare_paged_action(revision, request, context)?
            .ok_or_else(|| unsupported("action has no local Program effect"))?;
        if result.diff.changes.is_empty()
            && result.reverse_diff.changes.is_empty()
            && (request.operation.as_str() == "blueprint.organize"
                || current_state.is_noop_action(asset, revision, request, &result)?)
        {
            return Ok(noop(source, result));
        }
        let inner = match candidate {
            Some(candidate) => candidate,
            None => current_state.transition(&result.delta, false)?,
        };
        let attachment = root
            .attachment
            .with_definition(definition(inner.as_ref(), asset)?)?;
        (result, attachment)
    };
    let next = attachment.working_definition().expect("inline Program");
    let footprint = effect(asset, current.id(), request, &result.diff, member_edit)?;
    let mut splices = Vec::new();
    if footprint.event_declarations || footprint.variable.is_some() || footprint.interface.is_some()
    {
        edit_shell(
            asset,
            pages,
            &root.attachment,
            &attachment,
            &footprint,
            &mut splices,
        )?;
    }
    let mut next_ordinals = Arc::clone(&root.next_ordinals);
    let mut edited_nodes = Vec::new();
    for (target, footprint) in footprint.graphs {
        let before = current
            .graph(target)
            .ok_or_else(|| invalid("Program edit graph is missing"))?;
        let after = next
            .graph(target)
            .ok_or_else(|| invalid("prepared Program graph is missing"))?;
        if footprint.topology {
            edit_graph(asset, pages, Some(&before), Some(&after), &mut splices)?;
        }
        let GraphTarget::Definition { graph, .. } = target;
        let ordinal = *root
            .next_ordinals
            .get(&graph)
            .ok_or_else(|| invalid("Program graph order is missing"))?;
        let mut nodes: BTreeMap<_, _> = footprint.nodes.into_iter().map(|id| (id, None)).collect();
        if after.node_count() > before.node_count() {
            // Page keys are sorted by identity. Author order follows the
            // accepted member chain, independent of key and Diff ordering.
            let mut next = ordinal;
            for id in after.appended_nodes(&before)? {
                let slot = nodes
                    .get_mut(&id)
                    .ok_or_else(|| invalid("new Program node missing from semantic effect"))?;
                *slot = Some(next);
                next = next
                    .checked_add(1)
                    .ok_or_else(|| budget("Program node order exhausted"))?;
            }
            Arc::make_mut(&mut next_ordinals).insert(graph, next);
        }
        edited_nodes.push(GraphNodeEdits {
            graph,
            before: Some(before),
            after: Some(after),
            nodes,
        });
    }
    edit_nodes(asset, pages, &edited_nodes, &mut splices)?;
    if splices.is_empty() {
        if !result.diff.changes.is_empty() || !result.reverse_diff.changes.is_empty() {
            return Err(invalid(
                "Program semantic effect has no changed author pages",
            ));
        }
        return Ok(noop(source, result));
    }
    let candidate = Arc::new(Working {
        attachment,
        original_slot_bytes: root.original_slot_bytes,
        next_ordinals,
    });
    if candidate.encoded_size_upper_bound() > MAX_BODY {
        return Err(budget("Program exceeds its byte limit"));
    }
    Ok(ProjectDocumentPageChanges {
        candidate,
        result,
        splices,
    })
}

fn prepare_function(
    root: &Working,
    current: &BlueprintWorkingDefinition,
    revision: u64,
    pages: &ProjectDocumentPages,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
) -> Result<ProjectDocumentPageChanges> {
    let asset = current.asset();
    let (result, attachment, interface, graph) =
        current.prepare_paged_function(&root.attachment, revision, request, context)?;
    let next = attachment.working_definition().expect("inline Program");
    let target = GraphTarget::Definition {
        definition: current.id(),
        graph,
    };
    let before = current.graph(target);
    let after = next.graph(target);
    let mut next_ordinals = Arc::clone(&root.next_ordinals);
    let nodes = match (&before, &after) {
        (None, Some(created)) => {
            Arc::make_mut(&mut next_ordinals).insert(graph, created.node_count() as u32);
            created
                .nodes()
                .enumerate()
                .map(|(ordinal, node)| (node.id, Some(ordinal as u32)))
                .collect()
        }
        (Some(removed), None) => {
            Arc::make_mut(&mut next_ordinals).remove(&graph);
            removed.nodes().map(|node| (node.id, None)).collect()
        }
        _ => {
            return Err(invalid(
                "Program function edit must add or remove its graph",
            ));
        }
    };
    let mut splices = Vec::new();
    edit_shell(
        asset,
        pages,
        &root.attachment,
        &attachment,
        &Effect {
            interface: Some(interface),
            ..Effect::default()
        },
        &mut splices,
    )?;
    edit_graph(asset, pages, before.as_ref(), after.as_ref(), &mut splices)?;
    edit_nodes(
        asset,
        pages,
        &[GraphNodeEdits {
            graph,
            before,
            after,
            nodes,
        }],
        &mut splices,
    )?;
    let candidate = Arc::new(Working {
        attachment,
        original_slot_bytes: root.original_slot_bytes,
        next_ordinals,
    });
    if candidate.encoded_size_upper_bound() > MAX_BODY {
        return Err(budget("Program exceeds its byte limit"));
    }
    Ok(ProjectDocumentPageChanges {
        candidate,
        result,
        splices,
    })
}

fn noop(
    source: &Arc<dyn ProjectDomainWorkingState>,
    result: cell_project::ProjectDomainDeltaResult,
) -> ProjectDocumentPageChanges {
    ProjectDocumentPageChanges {
        candidate: source.clone(),
        result,
        splices: Vec::new(),
    }
}

fn edit_graph(
    asset: AssetId,
    pages: &ProjectDocumentPages,
    before: Option<&BlueprintWorkingGraph>,
    after: Option<&BlueprintWorkingGraph>,
    splices: &mut Vec<ProjectDocumentPageSplice>,
) -> Result<()> {
    let GraphTarget::Definition { graph, .. } = before
        .or(after)
        .ok_or_else(|| invalid("Program topology edit needs a graph"))?
        .target();
    let key = graph.to_bytes();
    let start = pages
        .groups
        .partition_point(|group| (group.role, group.last) < (GRAPH, key));
    let old = pages
        .groups
        .get(start)
        .filter(|group| (group.role, group.first, group.last) == (GRAPH, key, key));
    let prior = before.map(|graph| graph_group(asset, graph)).transpose()?;
    if prior.as_ref().map(|group| &group.chunks) != old.map(|group| &group.chunks) {
        return Err(invalid("Program graph topology differs from author state"));
    }
    let edited = after.map(|graph| graph_group(asset, graph)).transpose()?;
    if edited.as_ref().map(|group| &group.chunks) != old.map(|group| &group.chunks) {
        splices.push(ProjectDocumentPageSplice {
            start,
            remove: usize::from(old.is_some()),
            insert: edited.into_iter().collect(),
        });
    }
    Ok(())
}

fn definition(
    root: &dyn ProjectDomainWorkingState,
    asset: AssetId,
) -> Result<BlueprintWorkingDefinition> {
    incremental::working_definition_from_state(root)
        .filter(|definition| definition.asset() == asset && definition.main_graph().is_some())
        .ok_or_else(|| invalid("selected Program Definition identity differs"))
}

#[derive(Default)]
struct Effect {
    graphs: BTreeMap<GraphTarget, GraphEffect>,
    event_declarations: bool,
    library_imports: bool,
    variable: Option<VariableId>,
    interface: Option<ExportId>,
}

#[derive(Default)]
struct GraphEffect {
    nodes: BTreeSet<NodeId>,
    topology: bool,
}

fn effect(
    asset: AssetId,
    definition: crate::DefinitionId,
    request: &SemanticActionRequest,
    diff: &cell_semantics::SemanticDiff,
    member_edit: bool,
) -> Result<Effect> {
    let owner = asset.into_raw();
    let mut effect = Effect::default();
    let interface = (request.operation.as_str() == "behavior.interface_set")
        .then(|| crate::behavior::member_id(&request.target, owner, definition, "interfaces"))
        .transpose()?;
    let variable_edit = matches!(
        request.operation.as_str(),
        "behavior.variable_create" | "behavior.variable_set" | "behavior.variable_delete"
    );
    let local = match request.operation.as_str() {
        "behavior.local_create" => {
            let (_, target) = parse_graph_target(&request.target)
                .filter(|(candidate, _)| *candidate == owner)
                .ok_or_else(|| invalid("Program local creation needs a complete graph identity"))?;
            Some((target, None))
        }
        "behavior.local_set" | "behavior.local_delete" => {
            let (graph, id) =
                crate::local_authoring::local_target(owner, definition, &request.target)?;
            Some((GraphTarget::Definition { definition, graph }, Some(id)))
        }
        _ => None,
    };
    let mut local_effect = None;
    let scope = if let Some((target, _)) = local {
        Some(target)
    } else if member_edit {
        None
    } else {
        let (_, target) = parse_graph_target(&request.target)
            .or_else(|| parse_node_target(&request.target).map(|(owner, graph, _)| (owner, graph)))
            .or_else(|| {
                parse_pin_target(&request.target).map(|(owner, graph, _, _)| (owner, graph))
            })
            .filter(|(candidate, _)| *candidate == owner)
            .ok_or_else(|| invalid("paged Program action needs a complete graph identity"))?;
        effect.graphs.entry(target).or_default().topology = matches!(
            request.operation.as_str(),
            "blueprint.node_delete" | "blueprint.nodes_delete"
        );
        Some(target)
    };
    for change in &diff.changes {
        let (reference, topology) = match change {
            SemanticChange::NodeAdded { node } => (&node.reference, false),
            SemanticChange::NodeRemoved { target } => (target, false),
            SemanticChange::NodeUpdated { after, .. } => (&after.reference, false),
            SemanticChange::NodeEnabledChanged { target, .. } => (target, false),
            SemanticChange::PropertyChanged {
                target, property, ..
            } => (target, property.as_str() == "behavior.group_presentation"),
            SemanticChange::RelationAdded { relation }
            | SemanticChange::RelationRemoved { relation } => {
                let connection = relation.kind.as_str() == "blueprint.connected_to";
                effect.note_graph_ref(&relation.target, owner, definition, scope, connection)?;
                (&relation.source, connection)
            }
        };
        effect.note_graph_ref(reference, owner, definition, scope, topology)?;
        effect.event_declarations |= matches!(
            reference.kind.as_str(),
            "blueprint.event" | "blueprint.handler"
        );
        if reference.kind.as_str() == "blueprint.variable" {
            let id = crate::behavior::member_id(reference, owner, definition, "variables")?;
            let promotion = request.operation.as_str() == "blueprint.node_create"
                && request.arguments.contains_key("blueprint.connect_pin")
                && !request
                    .arguments
                    .contains_key(NODE_CREATE_VARIABLE_ARGUMENT);
            if (!variable_edit && !promotion)
                || effect.variable.is_some_and(|previous| previous != id)
            {
                return Err(invalid(
                    "Program variable effect differs from request scope",
                ));
            }
            effect.variable = Some(id);
        }
        if reference.kind.as_str() == "blueprint.interface" {
            let id = crate::behavior::member_id(reference, owner, definition, "interfaces")?;
            if interface != Some(id) {
                return Err(invalid(
                    "Program function effect differs from request scope",
                ));
            }
            effect.interface = Some(id);
        }
        if reference.kind.as_str() == "blueprint.local" {
            let (graph, id) = crate::local_authoring::local_target(owner, definition, reference)?;
            let target = GraphTarget::Definition { definition, graph };
            if !local.is_some_and(|(graph, expected)| {
                graph == target && expected.is_none_or(|expected| expected == id)
            }) || local_effect.is_some_and(|previous| previous != id)
            {
                return Err(invalid("Program local effect differs from request scope"));
            }
            local_effect = Some(id);
            effect.graphs.entry(target).or_default().topology = true;
        }
    }
    if variable_edit && effect.variable.is_none() {
        return Err(invalid(
            "Program variable edit is missing its declaration effect",
        ));
    }
    if effect.interface != interface {
        return Err(invalid(
            "Program function edit is missing its declaration effect",
        ));
    }
    if local.is_some() && local_effect.is_none() {
        return Err(invalid(
            "Program local edit is missing its declaration effect",
        ));
    }
    Ok(effect)
}

impl Effect {
    fn note_graph_ref(
        &mut self,
        reference: &SemanticRef,
        owner: cell_id::CellId,
        definition: crate::DefinitionId,
        scope: Option<GraphTarget>,
        topology: bool,
    ) -> Result<()> {
        use crate::graph_address::{
            parse_connection_record_target, parse_group_pins_record_target,
            parse_wire_route_record_target,
        };
        let affected = parse_node_target(reference)
            .or_else(|| parse_pin_target(reference).map(|(owner, graph, id, _)| (owner, graph, id)))
            .map(|(owner, graph, id)| (owner, graph, Some(id), topology))
            .or_else(|| {
                parse_graph_target(reference).map(|(owner, graph)| (owner, graph, None, topology))
            })
            .or_else(|| {
                parse_connection_record_target(reference)
                    .map(|(owner, graph, _)| (owner, graph, None, true))
            })
            .or_else(|| {
                parse_wire_route_record_target(reference)
                    .map(|(owner, graph, _)| (owner, graph, None, true))
            })
            .or_else(|| {
                parse_group_pins_record_target(reference)
                    .map(|(owner, graph, _)| (owner, graph, None, true))
            });
        let Some((candidate, target, node, topology)) = affected else {
            return Ok(());
        };
        let GraphTarget::Definition {
            definition: graph_definition,
            ..
        } = target;
        if candidate != owner
            || graph_definition != definition
            || scope.is_some_and(|scope| scope != target)
        {
            return Err(invalid("Program graph effect has foreign identity"));
        }
        let graph = self.graphs.entry(target).or_default();
        graph.nodes.extend(node);
        graph.topology |= topology;
        Ok(())
    }
}

fn edit_shell(
    asset: AssetId,
    pages: &ProjectDocumentPages,
    before: &AttachmentWorking<NoLocalTarget>,
    after: &AttachmentWorking<NoLocalTarget>,
    footprint: &Effect,
    splices: &mut Vec<ProjectDocumentPageSplice>,
) -> Result<()> {
    let old = pages
        .groups
        .first()
        .ok_or_else(|| invalid("Program shell missing"))?;
    let mut shell = decode_shell(asset, old)?;
    let current = before.working_definition().expect("inline Program");
    let next = after.working_definition().expect("inline Program");
    let definition = shell
        .program
        .attachment
        .inline_definition_mut()
        .ok_or_else(|| invalid("Program shell is missing its inline definition"))?;
    if definition.id != current.id() {
        return Err(invalid(
            "Program shell definition differs from author state",
        ));
    }
    if footprint.library_imports {
        if !definition
            .library_imports
            .iter()
            .eq(current.current_library_imports())
        {
            return Err(invalid(
                "Program library declarations differ from author state",
            ));
        }
        definition.library_imports = next.current_library_imports().cloned().collect();
    }
    if footprint.event_declarations {
        if definition.main_event_graph != current.main_event_graph()
            || !definition.events.iter().eq(current.events())
            || !definition.handlers.iter().eq(current.handlers())
        {
            return Err(invalid(
                "Program shell declarations differ from author state",
            ));
        }
        definition.main_event_graph = next.main_event_graph();
        definition.events = next.events().cloned().collect();
        definition.handlers = next.handlers().cloned().collect();
    }
    if let Some(id) = footprint.interface {
        if !definition.interfaces.iter().eq(current.interfaces_iter())
            || !shell
                .graph_order
                .iter()
                .copied()
                .eq(current.graph_targets().map(|target| {
                    let GraphTarget::Definition { graph, .. } = target;
                    graph
                }))
        {
            return Err(invalid(
                "Program shell callable inventory differs from author state",
            ));
        }
        match (
            definition.interfaces.iter().position(|row| row.id == id),
            next.interface(id),
        ) {
            (Some(index), Some(row)) => definition.interfaces[index] = row.clone(),
            (None, Some(row)) => definition.interfaces.push(row.clone()),
            (Some(index), None) => {
                definition.interfaces.remove(index);
            }
            _ => return Err(invalid("Program function shell membership differs")),
        }
        shell.graph_order = next
            .graph_targets()
            .map(|target| {
                let GraphTarget::Definition { graph, .. } = target;
                graph
            })
            .collect();
    }
    if let Some(id) = footprint.variable {
        if definition.variables.len() != current.variables_iter().len() {
            return Err(invalid(
                "Program shell variable inventory differs from author state",
            ));
        }
        let index = definition.variables.iter().position(|row| row.id == id);
        let before_row = index.map(|index| &definition.variables[index]);
        if !same(&before_row, &current.variable(id))? {
            return Err(invalid("Program shell variable differs from author state"));
        }
        match (index, next.variable(id)) {
            (Some(index), Some(row)) => definition.variables[index] = row.clone(),
            (Some(index), None) => {
                definition.variables.remove(index);
            }
            (None, Some(row)) => definition.variables.push(row.clone()),
            (None, None) => return Err(invalid("Program shell change has no variable")),
        }
        if !definition
            .variables
            .iter()
            .map(|row| row.id)
            .eq(next.variables_iter().map(|row| row.id))
        {
            return Err(invalid(
                "Program shell variable order differs from author state",
            ));
        }
        let values = &mut shell.program.attachment.slot.initial_values;
        if !same(&values.get(&id), &before.initial_value(id))? {
            return Err(invalid(
                "Program shell Slot value differs from author state",
            ));
        }
        match after.initial_value(id) {
            Some(value) => {
                values.insert(id, value.clone());
            }
            None => {
                values.remove(&id);
            }
        }
    }
    let edited = group(asset, SHELL, UNKEYED, UNKEYED, &shell)?;
    if edited.chunks != old.chunks {
        splices.push(ProjectDocumentPageSplice {
            start: 0,
            remove: 1,
            insert: vec![edited],
        });
    }
    Ok(())
}

struct GraphNodeEdits {
    graph: GraphId,
    before: Option<BlueprintWorkingGraph>,
    after: Option<BlueprintWorkingGraph>,
    /// New rows carry the authored order ordinal.
    nodes: BTreeMap<NodeId, Option<u32>>,
}

fn edit_nodes(
    asset: AssetId,
    pages: &ProjectDocumentPages,
    edits: &[GraphNodeEdits],
    splices: &mut Vec<ProjectDocumentPageSplice>,
) -> Result<()> {
    let mut by_group = BTreeMap::<usize, Vec<(NodeId, Option<u32>, &GraphNodeEdits)>>::new();
    for edit in edits {
        for (&id, &ordinal) in &edit.nodes {
            let key = id.to_bytes();
            let upper = pages
                .groups
                .partition_point(|page| (page.role, page.last) < (NODE, key));
            let index = pages
                .groups
                .get(upper)
                .filter(|page| page.role == NODE && page.first <= key)
                .map(|_| upper)
                .or_else(|| {
                    upper
                        .checked_sub(1)
                        .filter(|index| pages.groups[*index].role == NODE)
                })
                .or_else(|| {
                    pages
                        .groups
                        .get(upper)
                        .filter(|page| page.role == NODE)
                        .map(|_| upper)
                });
            by_group
                .entry(index.unwrap_or(upper))
                .or_default()
                .push((id, ordinal, edit));
        }
    }
    // A stable NodeId page can contain rows owned by several graphs.
    for (start, edits) in by_group {
        let prior = pages.groups.get(start).filter(|group| group.role == NODE);
        let mut rows: Vec<OwnedNodeRow> = prior
            .map(|page| decode_nodes(asset, page))
            .transpose()?
            .unwrap_or_default();
        let mut changed = false;
        for (id, ordinal, edit) in edits {
            let graph = edit.graph;
            let original = edit.before.as_ref().and_then(|graph| graph.node(id));
            let candidate = edit.after.as_ref().and_then(|graph| graph.node(id));
            let new_presentation = edit
                .after
                .as_ref()
                .and_then(|graph| graph.node_presentation_override(id));
            match rows.binary_search_by_key(&id, |row| row.node.id) {
                Ok(index) => {
                    let row = &mut rows[index];
                    if row.graph != graph
                        || !same(&Some(&row.node), &original)?
                        || !same(
                            &row.presentation.as_ref(),
                            &edit
                                .before
                                .as_ref()
                                .and_then(|graph| graph.node_presentation_override(id)),
                        )?
                    {
                        return Err(invalid("Program page node differs from author state"));
                    }
                    match candidate {
                        None => {
                            rows.remove(index);
                            changed = true;
                        }
                        Some(candidate) => {
                            if !same(&row.node, candidate)?
                                || !same(&row.presentation.as_ref(), &new_presentation)?
                            {
                                row.node = candidate.clone();
                                row.presentation = new_presentation.cloned();
                                changed = true;
                            }
                        }
                    }
                }
                Err(index) => {
                    if original.is_some() {
                        return Err(invalid("unexpected Program page membership change"));
                    }
                    let ordinal =
                        ordinal.ok_or_else(|| invalid("Program page insertion order missing"))?;
                    let candidate =
                        candidate.ok_or_else(|| invalid("Program effect node is missing"))?;
                    rows.insert(
                        index,
                        NodeRow {
                            graph,
                            ordinal,
                            node: candidate.clone(),
                            presentation: new_presentation.cloned(),
                        },
                    );
                    changed = true;
                }
            }
        }
        if changed {
            let insert = encode_nodes(asset, rows.iter().map(borrow))?;
            splices.push(ProjectDocumentPageSplice {
                start,
                remove: usize::from(prior.is_some()),
                insert,
            });
        }
    }
    Ok(())
}

fn graph_group(asset: AssetId, graph: &BlueprintWorkingGraph) -> Result<ProjectDocumentPageGroup> {
    let GraphTarget::Definition { graph: id, .. } = graph.target();
    let page = GraphDefinition {
        id,
        name: graph.name().into(),
        locals: graph.locals_iter().cloned().collect(),
        data: GraphData {
            nodes: Vec::new(),
            connections: graph.connections_iter().cloned().collect(),
            presentation: GraphPresentation {
                nodes: BTreeMap::new(),
                comments: graph
                    .comments()
                    .map(|(id, row)| (id, row.clone()))
                    .collect(),
                groups: graph
                    .groups_iter()
                    .map(|(id, row)| (id, row.clone()))
                    .collect(),
                group_pins: graph
                    .group_pins()
                    .map(|(id, row)| (id, row.clone()))
                    .collect(),
                routes: graph
                    .routes_iter()
                    .map(|(id, row)| (id, row.clone()))
                    .collect(),
            },
        },
    };
    let key = id.to_bytes();
    group(asset, GRAPH, key, key, &page)
}

fn borrow(row: &OwnedNodeRow) -> BorrowedNodeRow<'_> {
    NodeRow {
        graph: row.graph,
        ordinal: row.ordinal,
        node: &row.node,
        presentation: row.presentation.as_ref(),
    }
}

fn encode_nodes<'a>(
    asset: AssetId,
    rows: impl Iterator<Item = BorrowedNodeRow<'a>>,
) -> Result<Vec<ProjectDocumentPageGroup>> {
    let mut sized = Vec::new();
    let mut total_bytes = 2usize;
    for row in rows {
        let size = serde_json::to_vec(&row).map_err(invalid)?.len() + 1;
        total_bytes += size;
        sized.push((row, size));
    }
    if sized.is_empty() {
        return Ok(Vec::new());
    }
    let target_groups = sized
        .len()
        .div_ceil(ROWS_PER_GROUP)
        .max(total_bytes.div_ceil(TARGET_PAYLOAD))
        .max(1);
    let mut groups = Vec::with_capacity(target_groups);
    let mut cursor = 0;
    let mut groups_left = target_groups;
    while cursor < sized.len() {
        let remaining_rows = sized.len() - cursor;
        let ideal_count = remaining_rows
            .div_ceil(groups_left.max(1))
            .clamp(1, ROWS_PER_GROUP);
        let mut pending = Vec::with_capacity(ideal_count);
        let mut bytes = 2usize;
        while cursor < sized.len() && pending.len() < ideal_count {
            let next_size = sized[cursor].1;
            if !pending.is_empty() && bytes + next_size > TARGET_PAYLOAD {
                break;
            }
            bytes += next_size;
            pending.push(sized[cursor].0);
            cursor += 1;
        }
        groups.push(node_group(asset, &pending)?);
        groups_left = groups_left.saturating_sub(1);
    }
    Ok(groups)
}

fn node_group(asset: AssetId, rows: &[BorrowedNodeRow<'_>]) -> Result<ProjectDocumentPageGroup> {
    let first = rows[0].node.id.to_bytes();
    let last = rows[rows.len() - 1].node.id.to_bytes();
    group(asset, NODE, first, last, &rows)
}

/// Replace presentations in one previously validated node group. Rows retain
/// their graph and ordinal, including when the group contains several graphs.
pub fn update_definition_node_page(
    asset: AssetId,
    page: &ProjectDocumentPageGroup,
    graph: GraphId,
    updates: &BTreeMap<NodeId, NodePresentation>,
) -> Result<ProjectDocumentPageGroup> {
    if page.role != NODE || updates.is_empty() {
        return Err(invalid("expected a node page and presentation updates"));
    }
    let mut rows = decode_nodes(asset, page)?;
    for (id, presentation) in updates {
        if !presentation.validate() {
            return Err(invalid("invalid node presentation"));
        }
        let index = rows
            .binary_search_by_key(id, |row| row.node.id)
            .map_err(|_| invalid("moved node missing from its page"))?;
        if rows[index].graph != graph {
            return Err(invalid("moved node graph differs from its page"));
        }
        rows[index].presentation = Some(presentation.clone());
    }
    node_group(asset, &rows.iter().map(borrow).collect::<Vec<_>>())
}

fn decode_nodes(asset: AssetId, page: &ProjectDocumentPageGroup) -> Result<Vec<OwnedNodeRow>> {
    let rows: Vec<OwnedNodeRow> = decode_group(asset, page)?;
    if rows.is_empty()
        || rows.len() > ROWS_PER_GROUP
        || rows.first().map(|row| row.node.id.to_bytes()) != Some(page.first)
        || rows.last().map(|row| row.node.id.to_bytes()) != Some(page.last)
        || rows
            .windows(2)
            .any(|pair| pair[0].node.id >= pair[1].node.id)
    {
        return Err(invalid("Program node page keys differ from ordered rows"));
    }
    Ok(rows)
}

fn group(
    asset: AssetId,
    role: u8,
    first: [u8; 16],
    last: [u8; 16],
    value: &impl Serialize,
) -> Result<ProjectDocumentPageGroup> {
    let bytes = serde_json::to_vec(value).map_err(invalid)?;
    ProjectDocumentPageGroup::encode_payload(
        asset,
        FORMAT,
        VERSION,
        (role, first, last),
        &bytes,
        MAX_BODY,
    )
}

fn decode_group<T: DeserializeOwned + Serialize>(
    asset: AssetId,
    group: &ProjectDocumentPageGroup,
) -> Result<T> {
    let bytes = group.decode_payload(asset, FORMAT, VERSION, MAX_BODY)?;
    let value = serde_json::from_slice(&bytes).map_err(invalid)?;
    if serde_json::to_vec(&value).map_err(invalid)? != bytes.as_ref() {
        return Err(invalid("Program page payload is not canonical"));
    }
    Ok(value)
}

fn decode_shell(asset: AssetId, shell: &ProjectDocumentPageGroup) -> Result<Shell> {
    if (shell.role, shell.first, shell.last) != (SHELL, UNKEYED, UNKEYED) {
        return Err(invalid("invalid Program shell key"));
    }
    decode_group(asset, shell)
}

fn same<T: Serialize>(before: &T, after: &T) -> Result<bool> {
    Ok(serde_json::to_vec(before).map_err(invalid)?
        == serde_json::to_vec(after).map_err(invalid)?)
}

fn host(environment: &Environment) -> PreparedProgramHost<'_> {
    PreparedProgramHost {
        catalog: environment.catalog(),
        registry: environment.registry(),
    }
}

fn require_blueprint(kind: &AssetKind) -> Result<()> {
    if *kind != AssetKind::Blueprint {
        return Err(unsupported(
            "Program author pages require a Blueprint asset",
        ));
    }
    Ok(())
}

fn unsupported(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn budget(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}

fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}
