//! A bounded list of ordinary author actions in one existing graph.
//! No graph/document DTO or persistent identities are accepted as constructors.
use super::*;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use std::collections::BTreeMap;
pub const OPERATION: &str = "behavior.graph_actions";
#[path = "graph_actions/request_profile.rs"]
mod request_profile;
pub use request_profile::{validate_raw_request_extent, validate_request_extent};
#[path = "graph_actions/sequence.rs"]
mod sequence;
pub(crate) use sequence::prepare_graph_only;
pub use sequence::{
    prepare_indexed, transition_sequence, validate_sequence, verifies_replayed_intent,
    verifies_replayed_intent_in_window,
};

#[path = "graph_actions/sequence_budget.rs"]
mod sequence_budget;
pub use sequence_budget::{
    prepare_indexed_upper, quote_scratch_upper, request_decode_scratch_upper,
    transition_quote_scratch_upper,
};
#[path = "graph_actions/host_price.rs"]
mod host_price;
pub use host_price::{HostPricing, host_steps_upper};
#[path = "graph_actions/receipt_budget.rs"]
mod receipt_budget;
pub use receipt_budget::transition_sequence_upper;
#[path = "graph_actions/record_profiles.rs"]
mod record_profiles;
#[path = "graph_actions/verification.rs"]
mod verification;
pub use verification::{VerificationWindow, verification_window};
pub const MAX_ACTIONS: usize = 1024;
const MAX_ALIASES: usize = 2048;
fn key(value: &str) -> SemanticName {
    value.parse().expect("fixed semantic key")
}
fn fail(text: &'static str) -> ProjectCommandError {
    failure(text)
}
fn object(
    value: &SemanticValue,
) -> Result<&BTreeMap<SemanticName, SemanticValue>, ProjectCommandError> {
    match value {
        SemanticValue::Object(value) => Ok(value),
        _ => Err(fail("graph action must be an object")),
    }
}
fn text<'a>(
    value: &'a BTreeMap<SemanticName, SemanticValue>,
    field: &str,
) -> Result<&'a str, ProjectCommandError> {
    match value.get(field) {
        Some(SemanticValue::Text(value)) => Ok(value),
        _ => Err(fail("graph action text field missing")),
    }
}
fn alias_name(value: &str) -> Result<(), ProjectCommandError> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.:".contains(&c))
    {
        return Err(fail("graph alias must be bounded ASCII name"));
    }
    Ok(())
}
fn allowed(operation: &str) -> bool {
    matches!(
        operation,
        "blueprint.node_create"
            | "blueprint.library_call_create"
            | "blueprint.property_set"
            | "blueprint.library_error_mode"
            | "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
            | "blueprint.node_move"
            | "blueprint.nodes_move"
            | "behavior.host_node_create"
            | "behavior.local_reference_create"
    )
}
fn node<'a>(
    definition: &'a BlueprintDefinition,
    graph: GraphId,
    id: NodeId,
) -> Result<&'a NodeData, ProjectCommandError> {
    definition
        .graph(graph)
        .and_then(|g| g.nodes.iter().find(|n| n.id == id))
        .ok_or_else(|| fail("graph alias refers to a missing node"))
}
enum LiveNode<'a> {
    Author(&'a NodeData),
    Editor(&'a BlueprintNode),
}
impl LiveNode<'_> {
    fn pins(&self) -> &[BlueprintPinId] {
        match self {
            Self::Author(n) => &n.pins,
            Self::Editor(n) => &n.pin_ids,
        }
    }
    fn pin_count(&self) -> usize {
        match self {
            Self::Author(n) => n.pin_count(),
            Self::Editor(n) => n.pin_count(),
        }
    }
    fn pin_key(&self, index: usize) -> Option<&str> {
        match self {
            Self::Author(n) => n.pin(index).map(|p| p.id.as_ref()),
            Self::Editor(n) => n.pin(index).map(|p| p.id.as_ref()),
        }
    }
    fn pin_flow_direction(&self, index: usize) -> Option<PinDirection> {
        let pin = match self {
            Self::Author(n) => n.pin(index)?,
            Self::Editor(n) => n.pin(index)?,
        };
        (pin.data_type == PinType::Flow).then_some(pin.direction)
    }
}
fn live_node<'a>(
    definition: &'a BlueprintDefinition,
    graph: GraphId,
    id: NodeId,
    pending: Option<&'a BlueprintEditor>,
) -> Result<LiveNode<'a>, ProjectCommandError> {
    match pending {
        Some(editor) => editor
            .node(id)
            .map(LiveNode::Editor)
            .ok_or_else(|| fail("graph alias refers to a missing candidate node")),
        None => node(definition, graph, id).map(LiveNode::Author),
    }
}
fn cache_profile(data: &GraphData) -> bool {
    data.presentation.comments.is_empty()
        && data.presentation.groups.is_empty()
        && data.presentation.group_pins.is_empty()
        && data.presentation.routes.is_empty()
}
fn editor_step(operation: &str, arguments: &BTreeMap<SemanticName, SemanticValue>) -> bool {
    matches!(
        operation,
        "blueprint.node_create"
            | "blueprint.node_move"
            | "blueprint.nodes_move"
            | "blueprint.pin_connect"
            | "blueprint.pin_disconnect"
    ) || (operation == "blueprint.property_set"
        && matches!(arguments.get(&key("blueprint.property_name")),Some(SemanticValue::Text(name)) if crate::author_signature::signature_preserving_property(name)&&!name.starts_with("blueprint.library_")))
}
fn commit_editor(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    pending: &mut Option<BlueprintEditor>,
) -> Result<(), ProjectCommandError> {
    if let Some(editor) = pending.take() {
        let data = editor.to_graph_data().map_err(definition_error)?;
        definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .ok_or_else(|| fail("candidate graph missing"))?
            .data = data;
    }
    Ok(())
}
fn same_graph(
    definition: &BlueprintDefinition,
    document: CellId,
    graph: GraphTarget,
    target: &SemanticRef,
    pending: Option<&BlueprintEditor>,
) -> Result<(), ProjectCommandError> {
    let GraphTarget::Definition { graph: id, .. } = graph;
    if parse_graph_target(target) == Some((document, graph)) {
        return Ok(());
    }
    if let Some((owner, actual, n)) = parse_node_target(target) {
        if owner == document && actual == graph {
            live_node(definition, id, n, pending)?;
            return Ok(());
        }
    }
    if let Some((owner, actual, n, p)) = parse_pin_target(target) {
        if owner == document
            && actual == graph
            && live_node(definition, id, n, pending)?.pins().contains(&p)
        {
            return Ok(());
        }
    }
    Err(fail(
        "graph action target must belong to its complete current graph",
    ))
}
fn resolve(
    value: &SemanticValue,
    definition: &BlueprintDefinition,
    document: CellId,
    graph: GraphTarget,
    aliases: &BTreeMap<String, NodeId>,
    pending: Option<&BlueprintEditor>,
    depth: usize,
) -> Result<SemanticValue, ProjectCommandError> {
    let lookup = |id| {
        let GraphTarget::Definition { graph: g, .. } = graph;
        live_node(definition, g, id, pending)
    };
    resolve_from(value, document, graph, aliases, &lookup, depth)
}

fn resolve_from<'a>(
    value: &SemanticValue,
    document: CellId,
    graph: GraphTarget,
    aliases: &BTreeMap<String, NodeId>,
    lookup: &impl Fn(NodeId) -> Result<LiveNode<'a>, ProjectCommandError>,
    depth: usize,
) -> Result<SemanticValue, ProjectCommandError> {
    if depth > 32 {
        return Err(fail("graph action argument depth exceeds 32"));
    }
    match value {
        SemanticValue::Object(fields) if fields.contains_key(&key("behavior.node_alias")) => {
            if fields.keys().any(|k| {
                ![
                    "behavior.node_alias",
                    "behavior.pin_key",
                    "behavior.pin_index",
                ]
                .contains(&k.as_str())
            }) || (fields.contains_key(&key("behavior.pin_key"))
                && fields.contains_key(&key("behavior.pin_index")))
            {
                return Err(fail("unknown or ambiguous graph alias reference field"));
            }
            let name = text(fields, "behavior.node_alias")?;
            let id = *aliases
                .get(name)
                .ok_or_else(|| fail("graph alias is absent or refers forward"))?;
            let current = lookup(id)?;
            let index = if let Some(pin) = fields.get(&key("behavior.pin_index")) {
                let SemanticValue::Integer(index) = pin else {
                    return Err(fail("graph pin index must be integer"));
                };
                Some(
                    usize::try_from(*index)
                        .map_err(|_| fail("graph pin index must be nonnegative"))?,
                )
            } else if fields.contains_key(&key("behavior.pin_key")) {
                let pin = text(fields, "behavior.pin_key")?;
                let matched = (0..current.pin_count())
                    .find(|i| current.pin_key(*i).is_some_and(|key| key == pin))
                    .or_else(|| {
                        // Accept standard flow aliases ("then" <-> unique Flow Output,
                        // "exec" <-> unique Flow Input or event Flow Output) when exact key is absent.
                        let unique_flow = |dir: PinDirection| -> Option<usize> {
                            let mut matches = (0..current.pin_count())
                                .filter(|i| current.pin_flow_direction(*i) == Some(dir));
                            let first = matches.next()?;
                            if matches.next().is_some() { None } else { Some(first) }
                        };
                        match pin {
                            "then" => unique_flow(PinDirection::Output),
                            "exec" => unique_flow(PinDirection::Input)
                                .or_else(|| unique_flow(PinDirection::Output)),
                            _ => None,
                        }
                    });
                Some(matched.ok_or_else(|| {
                    let available: Vec<&str> = (0..current.pin_count())
                        .filter_map(|i| current.pin_key(i))
                        .collect();
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        format!(
                            "graph alias pin key missing: `{pin}` not in [{}]",
                            available.join(", ")
                        ),
                    )
                })?)
            } else {
                None
            };
            let reference = if let Some(index) = index {
                let pin = *current
                    .pins()
                    .get(index)
                    .ok_or_else(|| fail("graph alias pin index missing"))?;
                pin_semantic_ref(document, graph, id, pin)
            } else {
                node_semantic_ref(document, graph, id)
            };
            Ok(SemanticValue::Reference(Box::new(reference)))
        }
        SemanticValue::Object(fields) => Ok(SemanticValue::Object(
            fields
                .iter()
                .map(|(k, v)| {
                    Ok((
                        k.clone(),
                        resolve_from(v, document, graph, aliases, lookup, depth + 1)?,
                    ))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        )),
        SemanticValue::List(items) => Ok(SemanticValue::List(
            items
                .iter()
                .map(|v| resolve_from(v, document, graph, aliases, lookup, depth + 1))
                .collect::<Result<_, _>>()?,
        )),
        value => Ok(value.clone()),
    }
}
/// Mutates only the disposable candidate owned by apply_behavior_request. Every
/// error drops that whole candidate, including identities allocated by earlier steps.
pub(super) fn apply<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
) -> Result<(), ProjectCommandError> {
    apply_projection(
        document,
        behavior,
        request,
        host,
        descriptors,
        pin_identity,
        true,
    )
}

fn apply_projection<R: Clone + Serialize, L: Clone + Serialize>(
    document: CellId,
    behavior: &mut EmbeddedBehavior<R, L>,
    request: &SemanticActionRequest,
    host: &impl BehaviorHost<R, L>,
    descriptors: &cell_project::ProjectDomainDescriptors,
    pin_identity: crate::property_pin_birth::PinIdentitySource<'_>,
    reuse_projection: bool,
) -> Result<(), ProjectCommandError> {
    if author_identity::current_context().is_none() {
        return Err(fail(
            "graph actions require original Project preparation context",
        ));
    }
    let (owner, graph) = parse_graph_target(&request.target)
        .ok_or_else(|| fail("graph actions need one complete graph target"))?;
    let GraphTarget::Definition {
        definition,
        graph: graph_id,
    } = graph;
    if owner != document
        || definition != behavior.definition.id
        || behavior.definition.graph(graph_id).is_none()
    {
        return Err(fail(
            "graph actions target belongs to another current owner",
        ));
    }
    if request
        .arguments
        .keys()
        .any(|k| !["behavior.actions", "behavior.aliases"].contains(&k.as_str()))
    {
        return Err(fail("unknown graph actions argument"));
    }
    let Some(SemanticValue::List(actions)) = request.arguments.get(&key("behavior.actions")) else {
        return Err(fail("graph actions must be a list"));
    };
    if actions.is_empty() || actions.len() > MAX_ACTIONS {
        return Err(fail("graph actions count exceeds 1..1024"));
    }
    let mut aliases = BTreeMap::new();
    if let Some(value) = request.arguments.get(&key("behavior.aliases")) {
        let SemanticValue::List(rows) = value else {
            return Err(fail("graph aliases must be a list"));
        };
        if rows.len() > MAX_ALIASES {
            return Err(fail("graph alias count exceeds budget"));
        }
        for row in rows {
            let row = object(row)?;
            if row.len() != 2
                || row
                    .keys()
                    .any(|k| !["behavior.alias", "behavior.reference"].contains(&k.as_str()))
            {
                return Err(fail(
                    "graph initial alias needs name and complete reference",
                ));
            }
            let name = text(row, "behavior.alias")?;
            alias_name(name)?;
            let Some(SemanticValue::Reference(reference)) = row.get(&key("behavior.reference"))
            else {
                return Err(fail("graph initial alias needs a complete node reference"));
            };
            let (owner, actual, id) = parse_node_target(reference)
                .ok_or_else(|| fail("graph initial alias needs a node reference"))?;
            if owner != document || actual != graph {
                return Err(fail("graph initial alias crosses graph"));
            }
            node(&behavior.definition, graph_id, id)?;
            if aliases.insert(name.to_owned(), id).is_some() {
                return Err(fail("duplicate graph alias"));
            }
        }
    }
    let mut pending = None;
    let registry = host
        .semantic_registry()
        .map(std::borrow::Cow::Borrowed)
        .unwrap_or_else(|| std::borrow::Cow::Owned(BlueprintNodeRegistry::new()));
    for step in actions {
        let fields = object(step)?;
        if fields.keys().any(|k| {
            ![
                "behavior.operation",
                "behavior.arguments",
                "behavior.target",
                "behavior.alias",
            ]
            .contains(&k.as_str())
        }) {
            return Err(fail(
                "unknown graph action field; author records are not constructors",
            ));
        }
        let operation = text(fields, "behavior.operation")?;
        if !allowed(operation) {
            return Err(fail("operation is not a supported graph action"));
        }
        let alias = fields
            .get(&key("behavior.alias"))
            .map(|_| text(fields, "behavior.alias"))
            .transpose()?;
        if let Some(alias) = alias {
            alias_name(alias)?;
            if aliases.contains_key(alias) || aliases.len() >= MAX_ALIASES {
                return Err(fail("duplicate or excessive graph alias"));
            }
        }
        let raw_args = object(
            fields
                .get(&key("behavior.arguments"))
                .ok_or_else(|| fail("graph action arguments required"))?,
        )?;
        // Scalar fields already have a target-only kernel. Do not build a
        // whole projection just for one field after a signature/Host boundary.
        let cached = reuse_projection
            && (pending.is_some() || operation != "blueprint.property_set")
            && editor_step(operation, raw_args)
            && cache_profile(
                behavior
                    .definition
                    .graph(graph_id)
                    .ok_or_else(|| fail("current graph missing"))?,
            );
        if !cached {
            commit_editor(&mut behavior.definition, graph_id, &mut pending)?;
        }
        if cached && pending.is_none() {
            pending = Some(
                BlueprintEditor::from_graph_data(
                    behavior.definition.graph(graph_id).expect("checked graph"),
                )
                .map_err(definition_error)?,
            );
        }
        let target = fields
            .get(&key("behavior.target"))
            .map(|value| {
                resolve(
                    value,
                    &behavior.definition,
                    document,
                    graph,
                    &aliases,
                    pending.as_ref(),
                    0,
                )
            })
            .transpose()?
            .unwrap_or_else(|| SemanticValue::Reference(Box::new(request.target.clone())));
        let SemanticValue::Reference(target) = target else {
            return Err(fail(
                "graph action target must be complete reference or node alias",
            ));
        };
        same_graph(
            &behavior.definition,
            document,
            graph,
            &target,
            pending.as_ref(),
        )?;
        let args = fields
            .get(&key("behavior.arguments"))
            .ok_or_else(|| fail("graph action arguments required"))?;
        let args = resolve(
            args,
            &behavior.definition,
            document,
            graph,
            &aliases,
            pending.as_ref(),
            0,
        )?;
        let arguments = object(&args)?.clone();
        let step_request = SemanticActionRequest {
            request_id: author_identity::fresh("graph-step-request"),
            target: *target,
            operation: operation
                .parse()
                .map_err(|_| fail("graph action operation invalid"))?,
            arguments,
            expected_revision: request.expected_revision,
            dry_run: false,
        };
        cell_project::validate_domain_request(behavior_operation_schema_ref(), &step_request)?;
        let before = pending.as_ref().map_or_else(
            || {
                behavior
                    .definition
                    .graph(graph_id)
                    .expect("current graph")
                    .nodes
                    .len()
            },
            |editor| editor.nodes.len(),
        );
        crate::function_library::validate_request_source(&step_request, descriptors)?;
        if let Some(editor) = pending.as_mut() {
            let context = author_identity::current_context().expect("checked source scope");
            crate::project_adapter::apply_semantic_request_for_graph_in_candidate_with_context(
                editor,
                &registry,
                document,
                graph,
                &step_request,
                &context,
            )?;
        } else {
            super::apply_content_request(
                document,
                behavior,
                &step_request,
                host,
                descriptors,
                pin_identity,
            )?;
        }
        if let Some(alias) = alias {
            if let Some(editor) = pending.as_ref() {
                let added = editor
                    .nodes
                    .get(before..)
                    .ok_or_else(|| fail("graph action removed candidate nodes"))?;
                if added.len() != 1 {
                    return Err(fail(
                        "graph alias requires exactly one created candidate node",
                    ));
                }
                aliases.insert(alias.to_owned(), added[0].id);
                continue;
            }
            let data = behavior
                .definition
                .graph(graph_id)
                .ok_or_else(|| fail("graph action removed its owner"))?;
            let added = data
                .nodes
                .get(before..)
                .ok_or_else(|| fail("graph action removed current nodes"))?;
            let id = if added.len() == 1 {
                added[0].id
            } else if operation == "behavior.host_node_create" {
                let operation = text(object(&args)?, "behavior.operation")?;
                let found:Vec<_>=added.iter().filter(|n|matches!(&n.property,NodeProperty::HostCall(p) if p.operation.is_some_and(|op|op.identifier()==operation))).collect();
                if found.len() != 1 {
                    return Err(fail("host action has no unique primary created node"));
                }
                found[0].id
            } else {
                return Err(fail("graph alias requires exactly one created node"));
            };
            aliases.insert(alias.to_owned(), id);
        }
    }
    commit_editor(&mut behavior.definition, graph_id, &mut pending)?;
    Ok(())
}

#[cfg(test)]
#[path = "graph_actions_tests.rs"]
mod tests;

/// Discover exactly the source dependencies required by the contained ordinary
/// actions. Alias resolution affects only author-local graph references; package
/// and callable source evidence keeps its original typed request representation.
pub fn source_requirements(
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    use cell_project::ProjectDomainRelationCheck;
    if request.operation.as_str() != OPERATION {
        return Ok(ProjectDomainRelationCheck::Complete);
    }
    let Some(SemanticValue::List(actions)) = request.arguments.get(&key("behavior.actions")) else {
        return Err(fail("graph actions must be a list"));
    };
    if actions.is_empty() || actions.len() > MAX_ACTIONS {
        return Err(fail("graph actions count exceeds 1..1024"));
    }
    validate_request_extent(request)?;
    let mut required = Vec::new();
    for step in actions {
        let fields = object(step)?;
        let operation = text(fields, "behavior.operation")?;
        if !allowed(operation) {
            return Err(fail("operation is not a supported graph action"));
        }
        let arguments = object(
            fields
                .get(&key("behavior.arguments"))
                .ok_or_else(|| fail("graph action arguments required"))?,
        )?;
        if operation != "blueprint.library_call_create"
            || matches!(
                arguments.get("blueprint.package_source"),
                None | Some(SemanticValue::Null)
            )
        {
            continue;
        }
        let arguments = arguments.clone();
        let candidate = SemanticActionRequest {
            request_id: request.request_id,
            target: request.target.clone(),
            operation: operation
                .parse()
                .map_err(|_| fail("graph action operation invalid"))?,
            arguments,
            expected_revision: request.expected_revision,
            dry_run: request.dry_run,
        };
        match crate::function_library::request_source_requirements(&candidate, descriptors)? {
            ProjectDomainRelationCheck::Complete => {}
            ProjectDomainRelationCheck::Require(values) => {
                for value in values {
                    if !required.contains(&value) {
                        required.push(value);
                    }
                }
            }
            _ => return Err(fail("graph action source requirement is unsupported")),
        }
    }
    if required.is_empty() {
        Ok(ProjectDomainRelationCheck::Complete)
    } else {
        Ok(ProjectDomainRelationCheck::Require(required))
    }
}
