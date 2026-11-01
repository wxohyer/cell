//! Current complete property-topology variant. Birth is frozen from original
//! Project CID/cursor; the same author reducer validates both replay directions.
use super::topology::{TopologyImage, validate_graph_shape, validate_property_request};
use super::*;
use crate::property_pin_birth::{PinIdentitySource, PropertyPinBirth, object};
use serde::{Deserializer, de::Visitor};

#[derive(Clone, Debug, Serialize)]
pub(super) struct PropertyTopologyDelta {
    schema_version: u32,
    asset: AssetId,
    graph: SemanticRef,
    property_topology: Patch,
}
impl<'de> Deserialize<'de> for PropertyTopologyDelta {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            schema_version: u32,
            asset: AssetId,
            #[serde(deserialize_with = "strict_ref")]
            graph: SemanticRef,
            property_topology: Patch,
        }
        let fields: Fields = object(decoder)?;
        if fields.schema_version != 1 {
            return Err(serde::de::Error::custom(
                "unsupported PropertyTopology version",
            ));
        }
        Ok(Self {
            schema_version: fields.schema_version,
            asset: fields.asset,
            graph: fields.graph,
            property_topology: fields.property_topology,
        })
    }
}
#[derive(Clone, Debug, Serialize)]
struct Patch {
    request: SemanticActionRequest,
    birth: Option<PropertyPinBirth>,
    before: TopologyImage,
    after: TopologyImage,
}
impl<'de> Deserialize<'de> for Patch {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            #[serde(deserialize_with = "strict_request")]
            request: SemanticActionRequest,
            #[serde(deserialize_with = "required_birth")]
            birth: Option<PropertyPinBirth>,
            #[serde(deserialize_with = "object")]
            before: TopologyImage,
            #[serde(deserialize_with = "object")]
            after: TopologyImage,
        }
        let fields: Fields = object(decoder)?;
        Ok(Self {
            request: fields.request,
            birth: fields.birth,
            before: fields.before,
            after: fields.after,
        })
    }
}
fn strict_ref<'de, D: Deserializer<'de>>(decoder: D) -> Result<SemanticRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        kind: cell_semantics::SemanticName,
        #[serde(deserialize_with = "object")]
        identity: Identity,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Identity {
        identity: String,
        document: cell_id::CellId,
        path: cell_semantics::SemanticPath,
    }
    let fields: Fields = object(decoder)?;
    if fields.identity.identity != "document_path" {
        return Err(serde::de::Error::custom(
            "PropertyTopology requires document_path identity",
        ));
    }
    Ok(SemanticRef {
        kind: fields.kind,
        identity: cell_semantics::SemanticIdentity::DocumentPath {
            document: fields.identity.document,
            path: fields.identity.path,
        },
    })
}
fn strict_request<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<SemanticActionRequest, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Fields {
        request_id: cell_semantics::SemanticRequestId,
        #[serde(deserialize_with = "strict_ref")]
        target: SemanticRef,
        operation: cell_semantics::SemanticName,
        arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
        expected_revision: u64,
        dry_run: bool,
    }
    let fields: Fields = object(decoder)?;
    Ok(SemanticActionRequest {
        request_id: fields.request_id,
        target: fields.target,
        operation: fields.operation,
        arguments: fields.arguments,
        expected_revision: Some(fields.expected_revision),
        dry_run: fields.dry_run,
    })
}
fn required_birth<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<Option<PropertyPinBirth>, D::Error> {
    struct Birth;
    impl<'de> Visitor<'de> for Birth {
        type Value = Option<PropertyPinBirth>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("null or strict property Pin birth object")
        }
        fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
            PropertyPinBirth::deserialize(decoder).map(Some)
        }
    }
    decoder.deserialize_option(Birth)
}
fn keys(value: &serde_json::Value, expected: &[&str]) -> Result<(), ProjectCommandError> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid("PropertyTopology record requires object"))?;
    if object.len() != expected.len() || expected.iter().any(|key| !object.contains_key(*key)) {
        return Err(invalid("PropertyTopology record keys differ"));
    }
    Ok(())
}
fn reference(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    keys(value, &["kind", "identity"])?;
    keys(&value["identity"], &["identity", "document", "path"])?;
    Ok(())
}
fn shape(value: &serde_json::Value) -> Result<(), ProjectCommandError> {
    keys(
        value,
        &["schema_version", "asset", "graph", "property_topology"],
    )?;
    reference(&value["graph"])?;
    let patch = &value["property_topology"];
    keys(patch, &["request", "birth", "before", "after"])?;
    let request = &patch["request"];
    keys(
        request,
        &[
            "request_id",
            "target",
            "operation",
            "arguments",
            "expected_revision",
            "dry_run",
        ],
    )?;
    reference(&request["target"])?;
    for image in [&patch["before"], &patch["after"]] {
        keys(image, &["data", "events", "handlers"])?;
    }
    if !patch["birth"].is_null() {
        keys(&patch["birth"], &["command_id", "source_cursor"])?;
        keys(&patch["birth"]["source_cursor"], &["session", "seq"])?;
    }
    Ok(())
}
impl PropertyTopologyDelta {
    // Preserve the former current-property scope contract inside this codec:
    // only the target row/layout may change; retired target Pins may remove
    // their incident edges and the owning presentation cleanup. This is early
    // structural admission, followed by the exact original reducer in apply.
    fn validate_scope(&self) -> Result<(), ProjectCommandError> {
        let patch = &self.property_topology;
        let (_, _, id) = parse_node_target(&patch.request.target).expect("validated node target");
        let before = patch
            .before
            .data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| invalid("property node missing"))?;
        let after = patch
            .after
            .data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| invalid("property node disappeared"))?;
        if before.id != after.id || before.template != after.template {
            return Err(invalid("property cannot replace a node"));
        }
        let mut expected = patch.before.clone();
        *expected
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .expect("checked node") = after.clone();
        match patch.after.data.presentation.nodes.get(&id) {
            Some(layout) => {
                expected.data.presentation.nodes.insert(id, layout.clone());
            }
            None => {
                expected.data.presentation.nodes.remove(&id);
            }
        }
        expected
            .data
            .connections
            .retain(|edge| patch.after.data.connections.contains(edge));
        if patch.before.data.connections.iter().any(|edge| {
            !patch.after.data.connections.contains(edge)
                && edge.from_node != id
                && edge.to_node != id
        }) {
            return Err(invalid("property removes unrelated connections"));
        }
        expected
            .data
            .presentation
            .retain_graph(&expected.data.nodes, &expected.data.connections);
        if !exact_json_eq(&expected, &patch.after) {
            return Err(invalid(
                "property topology changes unrelated nodes/edges/declarations/presentation",
            ));
        }
        Ok(())
    }
    fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, graph) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("PropertyTopology complete graph Ref required"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("PropertyTopology owner differs"));
        }
        Ok(graph)
    }
    fn fresh(&self) -> Result<bool, ProjectCommandError> {
        let (_, _, id) = parse_node_target(&self.property_topology.request.target)
            .ok_or_else(|| invalid("PropertyTopology node target missing"))?;
        let before = self
            .property_topology
            .before
            .data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| invalid("PropertyTopology original node missing"))?;
        let after = self
            .property_topology
            .after
            .data
            .nodes
            .iter()
            .find(|node| node.id == id)
            .ok_or_else(|| invalid("PropertyTopology node removed"))?;
        if before.template != after.template {
            return Err(invalid("PropertyTopology cannot replace node template"));
        }
        let previous: BTreeSet<_> = before.pins.iter().copied().collect();
        Ok(after.pins.iter().any(|pin| !previous.contains(pin)))
    }
    fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if self.schema_version != 1 || self.asset != asset {
            return Err(invalid("PropertyTopology version/asset differs"));
        }
        validate_property_request(&self.property_topology.request, asset, self.target()?)?;
        // A node property cannot author declarations. Check this before replay:
        // inverse evaluation installs `before`, so accepting a forged event
        // signature here could exceed the current root's prepaid arity bounds.
        // These DTOs derive Eq (IDs, names, PinType only); comparison allocates
        // no author JSON and cannot silently acquire float equality semantics.
        fn equal<T: Eq>(a: &T, b: &T) -> bool {
            a == b
        }
        if !equal(
            &self.property_topology.before.events,
            &self.property_topology.after.events,
        ) || !equal(
            &self.property_topology.before.handlers,
            &self.property_topology.after.handlers,
        ) {
            return Err(invalid("PropertyTopology cannot change events or handlers"));
        }
        for image in [
            &self.property_topology.before,
            &self.property_topology.after,
        ] {
            validate_graph_shape(&image.data, DefinitionLimits::default())?;
            if image.events.len() > DefinitionLimits::default().declarations
                || image.handlers.len() > DefinitionLimits::default().declarations
            {
                return Err(invalid("PropertyTopology declaration budget"));
            }
        }
        if self.fresh()? != self.property_topology.birth.is_some() {
            return Err(invalid(
                "PropertyTopology birth presence does not match fresh Pins",
            ));
        }
        if node_budget::compact_count(self)? > MAX_MOVE_DELTA_BYTES as u64 {
            return Err(invalid("PropertyTopology exceeds delta budget"));
        }
        self.validate_scope()?;
        Ok(())
    }
}
pub(super) fn decode(
    asset: AssetId,
    value: &serde_json::Value,
    persistent: bool,
) -> Result<PropertyTopologyDelta, ProjectCommandError> {
    shape(value)?;
    let delta: PropertyTopologyDelta =
        serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
    delta.validate(asset)?;
    if persistent
        && exact_json_eq(
            &delta.property_topology.before,
            &delta.property_topology.after,
        )
    {
        return Err(invalid("PropertyTopology no-op cannot persist"));
    }
    Ok(delta)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    decode(asset, value, true).map(|_| ())
}

impl Working {
    pub(super) fn prepare_property_topology(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        birth: Option<&PropertyPinBirth>,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA || !matches!(self.base.document, Document::Program(_)) {
            return Ok(None);
        }
        if asset != self.base.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("PropertyTopology source/revision/dry-run differs"));
        }
        let (_, target, _) = parse_node_target(&request.target)
            .ok_or_else(|| invalid("PropertyTopology node Ref required"))?;
        validate_property_request(request, asset, target)?;
        let before = self.topology_image(target)?;
        let host = self.program_host()?;
        let applied = crate::program_adapter::apply_with_host(
            asset,
            &self.encode(),
            revision,
            request,
            &Default::default(),
            PinIdentitySource::ProgramConfirmed(birth),
            &host,
        )?;
        let document = crate::program_document::decode_program_with_host(&applied.bytes, &host)?;
        let definition = document
            .attachment
            .inline_definition()
            .ok_or_else(|| invalid("PropertyTopology Inline source required"))?;
        let GraphTarget::Definition { graph, .. } = target;
        let mut delta = PropertyTopologyDelta {
            schema_version: 1,
            asset,
            graph: graph_semantic_ref(asset.into_raw(), target),
            property_topology: Patch {
                request: request.clone(),
                birth: birth.copied(),
                before,
                after: TopologyImage {
                    data: definition
                        .graph(graph)
                        .ok_or_else(|| invalid("PropertyTopology graph missing"))?
                        .clone(),
                    events: definition.events.clone(),
                    handlers: definition.handlers.clone(),
                },
            },
        };
        if !delta.fresh()? {
            delta.property_topology.birth = None;
        }
        // prepare always means a fresh confirmation. Redo/inverse use apply
        // below and must not repeat this check against later retired knowledge.
        let (_, _, node_id) =
            parse_node_target(&request.target).expect("validated property target");
        let old = delta
            .property_topology
            .before
            .data
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .expect("validated original node");
        let new = delta
            .property_topology
            .after
            .data
            .nodes
            .iter()
            .find(|node| node.id == node_id)
            .expect("formal reducer retains node");
        let survivors: BTreeSet<_> = old.pins.iter().copied().collect();
        if new
            .pins
            .iter()
            .any(|pin| !survivors.contains(pin) && self.indexes().has_known_pin(*pin))
        {
            return Err(invalid("new property Pin identity already known"));
        }
        delta.validate(asset)?;
        if json_len(&applied.diff) + json_len(&applied.reverse_diff) > MAX_MOVE_DIFF_BYTES {
            return Err(invalid("PropertyTopology paired Diff budget"));
        }
        if exact_json_eq(
            &delta.property_topology.before,
            &delta.property_topology.after,
        ) {
            if !applied.diff.changes.is_empty() || !applied.reverse_diff.changes.is_empty() {
                return Err(invalid("PropertyTopology no-op has semantic changes"));
            }
            return Ok(Some(ProjectDomainDeltaResult {
                delta: serde_json::json!({"property_noop":delta}),
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            }));
        }
        let next = self.apply_property_topology(&delta, false)?;
        if next.encode() != applied.bytes {
            return Err(invalid(
                "PropertyTopology affects fields outside frozen image",
            ));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        }))
    }
    pub(super) fn apply_property_topology(
        &self,
        delta: &PropertyTopologyDelta,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if self.schema != PROGRAM_SCHEMA || !matches!(self.base.document, Document::Program(_)) {
            return Err(invalid("PropertyTopology only supports standalone Program"));
        }
        delta.validate(self.base.asset)?;
        let target = delta.target()?;
        let patch = &delta.property_topology;
        let (expected, replacement) = if reverse {
            (&patch.after, &patch.before)
        } else {
            (&patch.before, &patch.after)
        };
        if !exact_json_eq(&self.topology_image(target)?, expected) {
            return Err(invalid("PropertyTopology current image differs"));
        }
        let GraphTarget::Definition { graph, .. } = target;
        let original = self.base.document.with_definition(|definition| {
            self.write_current_members(definition);
            self.apply_node_images(definition);
            definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .expect("checked graph")
                .data = patch.before.data.clone();
            definition.events.clone_from(&patch.before.events);
            definition.handlers.clone_from(&patch.before.handlers);
        });
        let host = self.program_host()?;
        let replay = crate::program_adapter::apply_with_host(
            self.base.asset,
            &original,
            patch.request.expected_revision.expect("validated revision"),
            &patch.request,
            &Default::default(),
            PinIdentitySource::ProgramConfirmed(patch.birth.as_ref()),
            &host,
        )?;
        let after = self.base.document.with_definition(|definition| {
            self.write_current_members(definition);
            self.apply_node_images(definition);
            definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .expect("checked graph")
                .data = patch.after.data.clone();
            definition.events.clone_from(&patch.after.events);
            definition.handlers.clone_from(&patch.after.handlers);
        });
        if replay.bytes != after {
            return Err(invalid(
                "PropertyTopology differs from original property reducer/birth",
            ));
        }
        self.install_topology_image(target, replacement)
    }
}

#[cfg(test)]
#[path = "property_topology_tests.rs"]
mod tests;
