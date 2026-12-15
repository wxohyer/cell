//! Immutable author fragments. The clipboard is a snapshot, never a source-document handle.

use std::collections::{BTreeMap, BTreeSet};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use math::Vec2;
use serde::{Deserialize, Serialize};

use crate::{
    BlueprintEditor, BlueprintNode, BlueprintPinId, CanvasView, NodeId, NodeProperty, NodeTemplate,
};

const FRAGMENT_DOMAIN: &str = "cell.blueprint";
const FRAGMENT_SCHEMA_VERSION: u32 = 1;
const MAX_FRAGMENT_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_FRAGMENT_NODES: usize = 4096;
const MAX_FRAGMENT_CONNECTIONS: usize = 16384;
const MAX_COORDINATE: f64 = 1e7;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlueprintFragment {
    schema_id: String,
    domain: String,
    schema_version: u32,
    library_imports: Vec<blueprint_definition::LibraryImport>,
    nodes: Vec<FragmentNode>,
    connections: Vec<FragmentConnection>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentNode {
    id: NodeId,
    template: NodeTemplate,
    title: String,
    position: [f32; 2],
    size: [f32; 2],
    enabled: bool,
    property: NodeProperty,
    format_text_arguments: usize,
    pins: Vec<BlueprintPinId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dynamic_pins: Vec<crate::PinDefinition>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FragmentConnection {
    from_node: NodeId,
    from_pin: BlueprintPinId,
    to_node: NodeId,
    to_pin: BlueprintPinId,
}

/// Extract selected author nodes and their internal connections without changing the document.
/// The result can be pasted after the source nodes or the source document have changed.
pub fn copy_blueprint_fragment(
    document: &BlueprintEditor,
    nodes: &[NodeId],
) -> Result<String, ProjectCommandError> {
    copy_fragment(document, nodes, &[])
}

/// Copy a graph projection with retained dependency metadata from the same
/// accepted author snapshot. This does not require materializing unrelated graphs.
pub fn copy_blueprint_fragment_with_context(
    document: &BlueprintEditor,
    imports: &[blueprint_definition::LibraryImport],
    nodes: &[NodeId],
) -> Result<String, ProjectCommandError> {
    copy_fragment(document, nodes, imports)
}

/// Copy the selected graph together with its exact retained library dependencies.
/// Dependencies remain author snapshots; no executable catalog is reconstructed here.
pub fn copy_blueprint_fragment_for_definition(
    definition: &crate::BlueprintDefinition,
    graph: crate::GraphId,
    nodes: &[NodeId],
) -> Result<String, ProjectCommandError> {
    let data = definition
        .graph(graph)
        .ok_or_else(|| invalid("fragment graph is absent"))?;
    let editor = BlueprintEditor::from_graph_data(data).map_err(|e| invalid(e.to_string()))?;
    copy_fragment(&editor, nodes, &definition.library_imports)
}

fn copy_fragment(
    document: &BlueprintEditor,
    nodes: &[NodeId],
    imports: &[blueprint_definition::LibraryImport],
) -> Result<String, ProjectCommandError> {
    if nodes.is_empty() || nodes.len() > MAX_FRAGMENT_NODES {
        return Err(invalid("Blueprint fragment must contain 1..=4096 nodes"));
    }
    crate::project_adapter::validate_identities(document)?;
    let mut selected = BTreeSet::new();
    let mut stored = Vec::new();
    let mut string_bytes = 0usize;
    let mut required_imports = BTreeSet::new();
    for id in nodes {
        if !selected.insert(*id) {
            continue;
        }
        let node = document
            .node(*id)
            .ok_or_else(|| invalid("Blueprint selection contains a missing node"))?;
        validate_node(node)?;
        if let NodeProperty::LibraryCall(property) = &node.property {
            if let Some(id) = property.import {
                if !imports.iter().any(|import| import.id == id) {
                    return Err(invalid("library fragment requires its owning definition"));
                }
                required_imports.insert(id);
            }
        }
        let typed_imports = fragment_library_imports(&node.property, &node.dynamic_pins)?;
        if typed_imports
            .iter()
            .any(|id| !imports.iter().any(|import| import.id == *id))
        {
            return Err(invalid(
                "library type fragment requires its owning definition",
            ));
        }
        required_imports.extend(typed_imports);
        let property_bytes = match &node.property {
            NodeProperty::Text(text) | NodeProperty::Object(text) => text.len(),
            NodeProperty::PrintString(settings) => {
                settings.text.len().saturating_add(settings.key.len())
            }
            _ => 0,
        };
        string_bytes = string_bytes
            .saturating_add(node.title.len())
            .saturating_add(property_bytes);
        if string_bytes > MAX_FRAGMENT_BYTES {
            return Err(invalid("Blueprint fragment exceeds 1 MiB"));
        }
        stored.push(FragmentNode {
            id: node.id,
            template: node.template,
            title: node.title.clone(),
            position: [node.position.x, node.position.y],
            size: [node.size.x, node.size.y],
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pins: node.pin_ids.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
        });
    }
    let mut connections = Vec::new();
    for edge in &document.connections {
        if !selected.contains(&edge.from_node) || !selected.contains(&edge.to_node) {
            continue;
        }
        if connections.len() >= MAX_FRAGMENT_CONNECTIONS {
            return Err(invalid("Blueprint fragment exceeds its connection budget"));
        }
        connections.push(FragmentConnection {
            from_node: edge.from_node,
            from_pin: document
                .node(edge.from_node)
                .and_then(|node| node.pin_id(edge.from_pin))
                .ok_or_else(|| invalid("Blueprint fragment has a missing source pin"))?,
            to_node: edge.to_node,
            to_pin: document
                .node(edge.to_node)
                .and_then(|node| node.pin_id(edge.to_pin))
                .ok_or_else(|| invalid("Blueprint fragment has a missing target pin"))?,
        });
    }
    let fragment = BlueprintFragment {
        schema_id: "cell.blueprint_fragment".into(),
        domain: FRAGMENT_DOMAIN.into(),
        schema_version: FRAGMENT_SCHEMA_VERSION,
        library_imports: imports
            .iter()
            .filter(|import| required_imports.contains(&import.id))
            .cloned()
            .collect(),
        nodes: stored,
        connections,
    };
    // A bounded writer avoids allocating an arbitrarily large encoded clipboard string.
    let mut output = BoundedBytes(Vec::new());
    serde_json::to_writer(&mut output, &fragment).map_err(|error| invalid(error.to_string()))?;
    let payload = String::from_utf8(output.0).map_err(|error| invalid(error.to_string()))?;
    // The same decoder validates extracted and external fragments, including topology.
    decode_fragment(&payload)?;
    Ok(payload)
}

struct BoundedBytes(Vec<u8>);

impl std::io::Write for BoundedBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_FRAGMENT_BYTES {
            return Err(std::io::Error::other("Blueprint fragment exceeds 1 MiB"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn validate_coordinate(value: f64) -> Result<(), ProjectCommandError> {
    if !value.is_finite() || value.abs() > MAX_COORDINATE {
        return Err(invalid(
            "Blueprint coordinates must be finite and within +/-10000000",
        ));
    }
    Ok(())
}

/// Eligibility on a paged Program projection. The Command also checks the
/// current graph, exact library dependencies, selection and aggregate limits.
pub fn can_copy_fragment_node(node: &BlueprintNode) -> bool {
    portable(node.template, &node.property, &node.dynamic_pins)
}

/// Same-graph duplicates keep current variable references without accepting
/// any such references from external clipboard payloads.
pub fn can_duplicate_node(node: &BlueprintNode) -> bool {
    variable_access(&node.property) || can_copy_fragment_node(node)
}

pub(crate) fn can_duplicate_record(node: &crate::NodeData) -> bool {
    variable_access(&node.property) || portable(node.template, &node.property, &node.dynamic_pins)
}

fn variable_access(property: &NodeProperty) -> bool {
    matches!(
        property,
        NodeProperty::Local(Some(_)) | NodeProperty::Variable(Some(_))
    )
}

fn portable(
    template: NodeTemplate,
    property: &NodeProperty,
    pins: &[crate::PinDefinition],
) -> bool {
    !matches!(
        template,
        NodeTemplate::BeginPlay
            | NodeTemplate::InputEvent
            | NodeTemplate::FunctionEntry
            | NodeTemplate::Return
            | NodeTemplate::EventParameter
    ) && !declaration_bound(property)
        && fragment_library_imports(property, pins).is_ok()
}

fn declaration_bound(property: &NodeProperty) -> bool {
    matches!(
        property,
        NodeProperty::Local(Some(_))
            | NodeProperty::Variable(Some(_))
            | NodeProperty::Event(Some(_))
            | NodeProperty::Parameter(Some(_))
            | NodeProperty::Binding(Some(_))
            | NodeProperty::Export(Some(_))
            | NodeProperty::PublicInterface(_)
            | NodeProperty::HostCall(crate::HostCallProperty {
                operation: Some(_),
                ..
            })
            | NodeProperty::Collection(crate::CollectionProperty { body: Some(_), .. })
            | NodeProperty::LibraryCall(blueprint_definition::LibraryCallProperty {
                context_target: Some(_),
                ..
            })
    )
}

fn validate_node(node: &BlueprintNode) -> Result<(), ProjectCommandError> {
    if node.template == crate::NodeTemplate::InputEvent
        || (node.template == crate::NodeTemplate::BeginPlay && !node.dynamic_pins.is_empty())
        || declaration_bound(&node.property)
    {
        return Err(invalid(
            "symbol-bound fragments require definition closure copy; use whole asset duplication",
        ));
    }
    crate::NodeData::from(node)
        .validate()
        .map_err(|error| invalid(error.to_string()))
}

struct DecodedFragment {
    graph: BlueprintEditor,
    imports: Vec<blueprint_definition::LibraryImport>,
}

fn decode_fragment(payload: &str) -> Result<DecodedFragment, ProjectCommandError> {
    if payload.len() > MAX_FRAGMENT_BYTES {
        return Err(invalid("Blueprint fragment exceeds 1 MiB"));
    }
    let fragment: BlueprintFragment =
        serde_json::from_str(payload).map_err(|error| invalid(error.to_string()))?;
    if fragment.schema_id != "cell.blueprint_fragment"
        || fragment.domain != FRAGMENT_DOMAIN
        || fragment.schema_version != FRAGMENT_SCHEMA_VERSION
    {
        return Err(invalid("Unsupported Blueprint fragment domain or schema"));
    }
    if fragment.nodes.is_empty()
        || fragment.nodes.len() > MAX_FRAGMENT_NODES
        || fragment.connections.len() > MAX_FRAGMENT_CONNECTIONS
    {
        return Err(invalid(
            "Blueprint fragment exceeds its node or connection budget",
        ));
    }
    let mut nodes = Vec::with_capacity(fragment.nodes.len());
    for stored in fragment.nodes {
        let node = BlueprintNode {
            id: stored.id,
            template: stored.template,
            title: stored.title,
            position: Vec2::new(stored.position[0], stored.position[1]),
            size: Vec2::new(stored.size[0], stored.size[1]),
            enabled: stored.enabled,
            property: stored.property,
            format_text_arguments: stored.format_text_arguments,
            pin_ids: stored.pins,
            dynamic_pins: stored.dynamic_pins,
        };
        validate_node(&node)?;
        nodes.push(node);
    }
    let mut graph = BlueprintEditor::from_document_parts(CanvasView::default(), nodes, Vec::new());
    crate::project_adapter::validate_identities(&graph)?;
    let mut targets = BTreeSet::new();
    let mut sources = BTreeSet::new();
    for edge in fragment.connections {
        let from = graph
            .node(edge.from_node)
            .and_then(|node| node.pin_index(edge.from_pin))
            .ok_or_else(|| invalid("Blueprint fragment source pin is missing or external"))?;
        let to = graph
            .node(edge.to_node)
            .and_then(|node| node.pin_index(edge.to_pin))
            .ok_or_else(|| invalid("Blueprint fragment target pin is missing or external"))?;
        // Loading must reject replacement rather than silently discard author edges.
        let flow = graph
            .node(edge.from_node)
            .unwrap()
            .pin(from)
            .unwrap()
            .data_type
            == crate::PinType::Flow;
        if (flow && !sources.insert((edge.from_node, edge.from_pin)))
            || (!flow && !targets.insert((edge.to_node, edge.to_pin)))
        {
            return Err(invalid("Blueprint fragment contains ambiguous connections"));
        }
        graph
            .connect(edge.from_node, from, edge.to_node, to)
            .map_err(|error| {
                invalid(format!("Invalid Blueprint fragment connection: {error:?}"))
            })?;
    }
    let mut required = BTreeSet::new();
    for node in &graph.nodes {
        required.extend(fragment_library_imports(
            &node.property,
            &node.dynamic_pins,
        )?);
    }
    let ids = fragment
        .library_imports
        .iter()
        .map(|import| import.id)
        .collect::<BTreeSet<_>>();
    if ids != required || ids.len() != fragment.library_imports.len() {
        return Err(invalid(
            "fragment library dependency closure is incomplete or contains unused imports",
        ));
    }
    if !fragment.library_imports.is_empty() {
        // Validate contracts, signatures, overrides and cross-import identities without
        // requiring any installed implementation or executing code from the clipboard.
        let mut definition = crate::BlueprintDefinition::new(SystemIdGenerator.generate());
        definition.library_imports = fragment.library_imports.clone();
        definition.graphs.push(crate::GraphDefinition {
            id: SystemIdGenerator.generate(),
            name: "Fragment".into(),
            locals: vec![],
            data: graph.to_graph_data().map_err(|e| invalid(e.to_string()))?,
        });
        definition
            .validate(Default::default())
            .map_err(|e| invalid(e.to_string()))?;
    }
    Ok(DecodedFragment {
        graph,
        imports: fragment.library_imports,
    })
}

/// Decode the same bounded clipboard snapshot for placement. Does not authorize
/// a paste or resolve the fragment's dependencies against a destination.
pub fn preview_blueprint_fragment(payload: &str) -> Result<BlueprintEditor, ProjectCommandError> {
    Ok(decode_fragment(payload)?.graph)
}

pub(crate) fn paste_blueprint_fragment(
    document: &mut BlueprintEditor,
    payload: &str,
    offset_x: f64,
    offset_y: f64,
) -> Result<Vec<NodeId>, ProjectCommandError> {
    validate_coordinate(offset_x)?;
    validate_coordinate(offset_y)?;
    let decoded = decode_fragment(payload)?;
    if !decoded.imports.is_empty() {
        return Err(invalid(
            "library fragment paste requires its owning definition",
        ));
    }
    paste_graph(document, decoded.graph, offset_x, offset_y)
}

/// A clipboard cannot confer access to a foreign project's package. Keep the
/// author contract as an unresolved placeholder until an explicit authorized bind.
pub(crate) fn package_context_payload(
    payload: &str,
    project: Option<db::ProjectId>,
) -> Result<String, ProjectCommandError> {
    decode_fragment(payload)?;
    let mut fragment: BlueprintFragment =
        serde_json::from_str(payload).map_err(|e| invalid(e.to_string()))?;
    for import in &mut fragment.library_imports {
        if import
            .package_source
            .is_some_and(|source| project.map(|p| p.into_raw()) != Some(source.project))
        {
            import.package_source = None;
        }
    }
    // Distinct foreign assets can carry the same immutable package. Once their
    // unavailable Project provenance is cleared they share one unresolved key.
    // Fold only exact compatible snapshots and rewrite fragment-local import IDs;
    // source node/Pin IDs and retained callable references remain untouched.
    let mut imports: Vec<blueprint_definition::LibraryImport> = Vec::new();
    let mut remapped = BTreeMap::new();
    for import in std::mem::take(&mut fragment.library_imports) {
        let key = import.source_key().map_err(|e| invalid(e.to_string()))?;
        let mut matching = None;
        for (index, existing) in imports.iter().enumerate() {
            if existing.source_key().map_err(|e| invalid(e.to_string()))? == key {
                matching = Some(index);
                break;
            }
        }
        if let Some(index) = matching {
            let existing = &mut imports[index];
            if existing.library != import.library {
                return Err(invalid("unresolved fragment source contracts conflict"));
            }
            remapped.insert(import.id, existing.id);
            for callable in import.callables {
                if let Some(previous) = existing
                    .callables
                    .iter()
                    .find(|previous| previous.identity.function_id == callable.identity.function_id)
                {
                    if previous != &callable {
                        return Err(invalid(
                            "unresolved fragment source implementations conflict",
                        ));
                    }
                } else {
                    existing.callables.push(callable);
                }
            }
        } else {
            remapped.insert(import.id, import.id);
            imports.push(import);
        }
    }
    for node in &mut fragment.nodes {
        remap_fragment_library_imports(&mut node.property, &mut node.dynamic_pins, &remapped)?;
    }
    fragment.library_imports = imports;
    serde_json::to_string(&fragment).map_err(|e| invalid(e.to_string()))
}
pub(crate) fn package_source_requirements(
    payload: &str,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let normalized = package_context_payload(payload, descriptors.project())?;
    let decoded = decode_fragment(&normalized)?;
    let mut definition = crate::BlueprintDefinition::new(SystemIdGenerator.generate());
    definition.library_imports = decoded.imports;
    crate::function_library::definition_source_requirements(&definition, descriptors)
}

/// Atomic author operation used by the existing Project Command adapter.
pub(crate) fn paste_blueprint_fragment_for_definition(
    definition: &mut crate::BlueprintDefinition,
    target: crate::GraphId,
    payload: &str,
    offset_x: f64,
    offset_y: f64,
) -> Result<Vec<NodeId>, ProjectCommandError> {
    validate_coordinate(offset_x)?;
    validate_coordinate(offset_y)?;
    let mut decoded = decode_fragment(payload)?;
    let mut candidate = definition.clone();
    let mut mapping = BTreeMap::new();
    for mut import in decoded.imports {
        let old = import.id;
        let source_key = import
            .source_key()
            .map_err(|error| invalid(error.to_string()))?;
        let mut matching = None;
        for (index, existing) in candidate.library_imports.iter().enumerate() {
            if existing
                .source_key()
                .map_err(|error| invalid(error.to_string()))?
                == source_key
            {
                matching = Some(index);
                break;
            }
        }
        if let Some(index) = matching {
            let existing = &mut candidate.library_imports[index];
            if existing.library != import.library
                || existing.package_source != import.package_source
            {
                return Err(invalid(
                    "pasted library release differs from destination contract",
                ));
            }
            for callable in import.callables {
                if let Some(previous) = existing
                    .callables
                    .iter()
                    .find(|previous| previous.identity.function_id == callable.identity.function_id)
                {
                    if previous != &callable {
                        return Err(invalid(
                            "pasted function differs from destination exact implementation",
                        ));
                    }
                } else {
                    existing.callables.push(callable);
                }
            }
            mapping.insert(old, existing.id);
        } else {
            import.id = SystemIdGenerator.generate();
            mapping.insert(old, import.id);
            candidate.library_imports.push(import);
        }
    }
    for node in &mut decoded.graph.nodes {
        remap_fragment_library_imports(&mut node.property, &mut node.dynamic_pins, &mapping)?;
    }
    let data = candidate
        .graph(target)
        .ok_or_else(|| invalid("fragment target graph is absent"))?;
    let mut editor = BlueprintEditor::from_graph_data(data).map_err(|e| invalid(e.to_string()))?;
    let inserted = paste_graph(&mut editor, decoded.graph, offset_x, offset_y)?;
    candidate
        .graphs
        .iter_mut()
        .find(|graph| graph.id == target)
        .unwrap()
        .data = editor.to_graph_data().map_err(|e| invalid(e.to_string()))?;
    candidate
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    *definition = candidate;
    Ok(inserted)
}

/// Only the fragment is materialized. A clipboard grants no permission to
/// install a new library, change a package source, or add a callable.
pub(crate) fn confirmed_fragment(
    payload: &str,
    retained: &[blueprint_definition::LibraryImport],
    offset: [f64; 2],
) -> Result<crate::GraphData, ProjectCommandError> {
    let mut decoded = decode_fragment(payload)?;
    let mut mapping = BTreeMap::new();
    for import in &decoded.imports {
        let existing = retained
            .iter()
            .find(|row| {
                row.package_source == import.package_source
                    && row.reference_owner == import.reference_owner
                    && row.library == import.library
                    && import
                        .callables
                        .iter()
                        .all(|call| row.callables.contains(call))
            })
            .ok_or_else(|| invalid("fragment requires an exact retained library and callable"))?;
        mapping.insert(import.id, existing.id);
    }
    for node in &mut decoded.graph.nodes {
        remap_fragment_library_imports(&mut node.property, &mut node.dynamic_pins, &mapping)?;
        if !can_copy_fragment_node(node) {
            return Err(invalid(
                "fragment requires its owning declaration or graph entry",
            ));
        }
    }
    remap_confirmed(decoded.graph, offset)
}

pub(crate) fn confirmed_duplicate(
    subset: &crate::GraphData,
    offset: [f64; 2],
    single: bool,
) -> Result<crate::GraphData, ProjectCommandError> {
    // Count the actual selected records before projecting them. No external
    // bindings are decoded and no unrelated graph or declaration is copied.
    serde_json::to_writer(BoundedBytes(Vec::new()), subset).map_err(|e| invalid(e.to_string()))?;
    let mut graph = BlueprintEditor::from_graph_data(subset).map_err(|e| invalid(e.to_string()))?;
    if single {
        let [node] = graph.nodes.as_mut_slice() else {
            return Err(invalid("clone requires one current node"));
        };
        node.title.push_str(" Copy");
    }
    remap_confirmed(graph, offset)
}

fn remap_confirmed(
    graph: BlueprintEditor,
    offset: [f64; 2],
) -> Result<crate::GraphData, ProjectCommandError> {
    if crate::behavior::author_identity::current_context().is_none() {
        return Err(invalid("fragment insertion requires Project confirmation"));
    }
    validate_coordinate(offset[0])?;
    validate_coordinate(offset[1])?;
    let mut editor = BlueprintEditor::new();
    paste_graph(&mut editor, graph, offset[0], offset[1])?;
    editor.to_graph_data().map_err(|e| invalid(e.to_string()))
}

fn paste_graph(
    document: &mut BlueprintEditor,
    mut graph: BlueprintEditor,
    offset_x: f64,
    offset_y: f64,
) -> Result<Vec<NodeId>, ProjectCommandError> {
    if document.nodes.len().saturating_add(graph.nodes.len()) > MAX_FRAGMENT_NODES
        || document
            .connections
            .len()
            .saturating_add(graph.connections.len())
            > MAX_FRAGMENT_CONNECTIONS
    {
        return Err(invalid(
            "Pasted Blueprint exceeds the document node or connection budget",
        ));
    }
    let mut used_nodes = document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<BTreeSet<_>>();
    let mut used_pins = document
        .nodes
        .iter()
        .flat_map(|node| node.pin_ids.iter().copied())
        .collect::<BTreeSet<_>>();
    used_nodes.extend(graph.nodes.iter().map(|node| node.id));
    used_pins.extend(
        graph
            .nodes
            .iter()
            .flat_map(|node| node.pin_ids.iter().copied()),
    );
    let mut mapping = BTreeMap::new();
    let mut inserted = Vec::with_capacity(graph.nodes.len());
    for node in &mut graph.nodes {
        let x = f64::from(node.position.x) + offset_x;
        let y = f64::from(node.position.y) + offset_y;
        validate_coordinate(x)?;
        validate_coordinate(y)?;
        node.position = Vec2::new(x as f32, y as f32);
        let id = fresh_node_id(&mut used_nodes)?;
        mapping.insert(node.id, id);
        node.id = id;
        inserted.push(id);
        for pin in &mut node.pin_ids {
            *pin = fresh_pin_id(&mut used_pins)?;
        }
    }
    for edge in &mut graph.connections {
        edge.from_node = *mapping
            .get(&edge.from_node)
            .ok_or_else(|| invalid("Blueprint fragment source mapping is missing"))?;
        edge.to_node = *mapping
            .get(&edge.to_node)
            .ok_or_else(|| invalid("Blueprint fragment target mapping is missing"))?;
    }
    // All fallible work is confined to this local graph, so invalid payloads never partially paste.
    crate::project_adapter::validate_identities(&graph)?;
    document.nodes.extend(graph.nodes);
    document.connections.extend(graph.connections);
    document.selected_node = inserted.last().copied();
    Ok(inserted)
}

fn fresh_node_id(used: &mut BTreeSet<NodeId>) -> Result<NodeId, ProjectCommandError> {
    for _ in 0..16 {
        let id = crate::behavior::author_identity::fresh("fragment-node");
        if used.insert(id) {
            return Ok(id);
        }
    }
    Err(invalid(
        "Unable to allocate a fresh Blueprint node identity",
    ))
}

fn fresh_pin_id(
    used: &mut BTreeSet<BlueprintPinId>,
) -> Result<BlueprintPinId, ProjectCommandError> {
    for _ in 0..16 {
        let id = crate::behavior::author_identity::fresh("fragment-pin");
        if used.insert(id) {
            return Ok(id);
        }
    }
    Err(invalid("Unable to allocate a fresh Blueprint pin identity"))
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_fragment_carries_exact_dependencies_and_remaps_only_local_identities() {
        let (source, _, node) = crate::program_compiler::library_tests::fixture();
        let graph = source.graphs[0].id;
        let editor = BlueprintEditor::from_graph_data(source.graph(graph).unwrap()).unwrap();
        assert!(copy_blueprint_fragment(&editor, &[node]).is_err());
        let payload = copy_blueprint_fragment_for_definition(&source, graph, &[node]).unwrap();
        assert!(paste_blueprint_fragment(&mut BlueprintEditor::new(), &payload, 0., 0.).is_err());
        let mut destination = crate::BlueprintDefinition::new(SystemIdGenerator.generate());
        let target = SystemIdGenerator.generate();
        destination.graphs.push(crate::GraphDefinition {
            id: target,
            name: "Target".into(),
            locals: vec![],
            data: Default::default(),
        });
        let inserted =
            paste_blueprint_fragment_for_definition(&mut destination, target, &payload, 40., 50.)
                .unwrap();
        assert_eq!(destination.library_imports.len(), 1);
        assert_ne!(
            destination.library_imports[0].id,
            source.library_imports[0].id
        );
        assert_eq!(
            destination.library_imports[0].library,
            source.library_imports[0].library
        );
        assert_eq!(
            destination.library_imports[0].callables,
            source.library_imports[0].callables
        );
        let pasted = &destination.graphs[0].data.nodes[0];
        assert_eq!(pasted.id, inserted[0]);
        assert_ne!(pasted.id, node);
        assert_ne!(pasted.pins, source.graphs[0].data.nodes[0].pins);
        assert_eq!(
            pasted.dynamic_pins,
            source.graphs[0].data.nodes[0].dynamic_pins
        );
        let NodeProperty::LibraryCall(property) = &pasted.property else {
            unreachable!()
        };
        assert_eq!(property.import, Some(destination.library_imports[0].id));
        assert_eq!(
            destination.graphs[0]
                .data
                .node_presentation(pasted)
                .position,
            [70., 90.]
        );
        paste_blueprint_fragment_for_definition(&mut destination, target, &payload, 0., 0.)
            .unwrap();
        assert_eq!(
            destination.library_imports.len(),
            1,
            "reuse the exact existing import"
        );
        destination.validate(Default::default()).unwrap();
    }

    #[test]
    fn library_fragment_rejects_incomplete_or_conflicting_dependencies_atomically() {
        let (mut destination, _, node) = crate::program_compiler::library_tests::fixture();
        let graph = destination.graphs[0].id;
        let payload = copy_blueprint_fragment_for_definition(&destination, graph, &[node]).unwrap();
        let before = destination.clone();
        for mutation in ["missing", "unused", "signature", "implementation", "old"] {
            let mut value: serde_json::Value = serde_json::from_str(&payload).unwrap();
            match mutation {
                "missing" => value["library_imports"] = serde_json::json!([]),
                "unused" => {
                    let mut extra = value["library_imports"][0].clone();
                    extra["id"] = serde_json::to_value(
                        SystemIdGenerator.generate::<blueprint_definition::LibraryImportId>(),
                    )
                    .unwrap();
                    value["library_imports"].as_array_mut().unwrap().push(extra);
                }
                "signature" => {
                    value["library_imports"][0]["library"]["functions"][0]["inputs"][0]["name"] =
                        "changed retained contract".into()
                }
                "implementation" => {
                    value["library_imports"][0]["callables"][0]["identity"]["contract_digest"] =
                        format!("sha256:{}", "b".repeat(64)).into()
                }
                "old" => {
                    value.as_object_mut().unwrap().remove("library_imports");
                }
                _ => unreachable!(),
            }
            assert!(
                paste_blueprint_fragment_for_definition(
                    &mut destination,
                    graph,
                    &value.to_string(),
                    0.,
                    0.
                )
                .is_err(),
                "{mutation}"
            );
            assert_eq!(destination, before, "{mutation}");
        }
        assert!(
            paste_blueprint_fragment_for_definition(&mut destination, graph, &payload, 1e8, 0.)
                .is_err()
        );
        assert_eq!(destination, before);
    }

    #[test]
    fn fragment_capacity_and_late_position_failure_leave_destination_unchanged() {
        let mut source = BlueprintEditor::new();
        let first = source.add_node(NodeTemplate::Float, Vec2::ZERO);
        let payload = copy_blueprint_fragment(&source, &[first]).unwrap();
        let mut destination = BlueprintEditor::new();
        for _ in 0..MAX_FRAGMENT_NODES {
            destination.add_node(NodeTemplate::Float, Vec2::ZERO);
        }
        let before = destination.to_graph_data().unwrap();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_err());
        assert_eq!(destination.selected_node, selected);
        assert_eq!(destination.to_graph_data().unwrap(), before);
        destination.nodes.pop();
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_ok());
        assert_eq!(destination.nodes.len(), MAX_FRAGMENT_NODES);

        let second = source.add_node(NodeTemplate::Float, Vec2::new(1e7, 0.));
        let payload = copy_blueprint_fragment(&source, &[first, second]).unwrap();
        let mut destination = BlueprintEditor::default();
        let before = destination.to_graph_data().unwrap();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 1., 0.).is_err());
        assert_eq!(destination.selected_node, selected);
        assert_eq!(destination.to_graph_data().unwrap(), before);
    }

    #[test]
    fn fragment_copy_rejects_missing_empty_and_oversized_content() {
        let mut source = BlueprintEditor::new();
        let id = source.add_node(NodeTemplate::String, Vec2::ZERO);
        assert!(copy_blueprint_fragment(&source, &[]).is_err());
        assert!(copy_blueprint_fragment(&source, &[SystemIdGenerator.generate()]).is_err());
        source.node_mut(id).unwrap().property = NodeProperty::Text("x".repeat(MAX_FRAGMENT_BYTES));
        assert!(copy_blueprint_fragment(&source, &[id]).is_err());
    }

    #[test]
    fn fragment_connection_capacity_is_checked_before_insertion() {
        let mut destination = BlueprintEditor::new();
        let source = destination.add_node(NodeTemplate::String, Vec2::ZERO);
        while destination.connections.len() < MAX_FRAGMENT_CONNECTIONS {
            let target = destination.add_node(NodeTemplate::FormatText, Vec2::ZERO);
            destination.set_format_text_arguments(target, 8);
            for input in 0..=8 {
                if destination.connections.len() == MAX_FRAGMENT_CONNECTIONS {
                    break;
                }
                // The fixture has unique inputs and a valid String output; avoid O(E^2)
                // replacement scans while constructing a maximum-size graph.
                destination.connections.push(crate::BlueprintConnection {
                    from_node: source,
                    from_pin: 0,
                    to_node: target,
                    to_pin: input,
                    data_type: crate::PinType::String,
                });
            }
        }
        let mut fragment_source = BlueprintEditor::new();
        let text = fragment_source.add_node(NodeTemplate::String, Vec2::ZERO);
        let format = fragment_source.add_node(NodeTemplate::FormatText, Vec2::ZERO);
        fragment_source.connect(text, 0, format, 0).unwrap();
        let payload = copy_blueprint_fragment(&fragment_source, &[text, format]).unwrap();
        let before_nodes = destination.nodes.len();
        let selected = destination.selected_node;
        assert!(paste_blueprint_fragment(&mut destination, &payload, 0., 0.).is_err());
        assert_eq!(destination.nodes.len(), before_nodes);
        assert_eq!(destination.connections.len(), MAX_FRAGMENT_CONNECTIONS);
        assert_eq!(destination.selected_node, selected);
    }
}

fn fragment_library_imports(
    property: &NodeProperty,
    pins: &[crate::PinDefinition],
) -> Result<BTreeSet<crate::LibraryImportId>, ProjectCommandError> {
    let mut required = BTreeSet::new();
    let mut add = |ty: crate::PinType| -> Result<(), ProjectCommandError> {
        match ty {
            crate::PinType::LibraryType { import, .. } => {
                required.insert(import);
            }
            crate::PinType::NamedType(_)
            | crate::PinType::ImportedType { .. }
            | crate::PinType::ImportedLibraryType { .. } => {
                return Err(invalid(
                    "fragment requires complete Definition/public type closure; use whole asset copy",
                ));
            }
            _ => {}
        }
        Ok(())
    };
    for pin in pins {
        add(pin.data_type)?;
    }
    if let NodeProperty::Type(ty) = property {
        add(*ty)?;
    }
    if let NodeProperty::Collection(p) = property
        && let Some(ty) = p.ty
    {
        add(ty)?;
    }
    if let NodeProperty::LibraryCall(p) = property
        && let Some(id) = p.import
    {
        required.insert(id);
    }
    Ok(required)
}
fn remap_fragment_library_imports(
    property: &mut NodeProperty,
    pins: &mut [crate::PinDefinition],
    mapping: &BTreeMap<crate::LibraryImportId, crate::LibraryImportId>,
) -> Result<(), ProjectCommandError> {
    let remap = |ty: &mut crate::PinType| -> Result<(), ProjectCommandError> {
        if let crate::PinType::LibraryType { import, .. } = ty {
            *import = *mapping
                .get(import)
                .ok_or_else(|| invalid("fragment library type mapping missing"))?;
        }
        Ok(())
    };
    for pin in pins {
        remap(&mut pin.data_type)?;
    }
    if let NodeProperty::Type(ty) = property {
        remap(ty)?;
    }
    if let NodeProperty::Collection(p) = property
        && let Some(ty) = &mut p.ty
    {
        remap(ty)?;
    }
    if let NodeProperty::LibraryCall(p) = property
        && let Some(id) = &mut p.import
    {
        *id = *mapping
            .get(id)
            .ok_or_else(|| invalid("fragment callable mapping missing"))?;
    }
    Ok(())
}
