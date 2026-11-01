//! Program Float.title compact-wire proof.
//! No Working/root access, author encoder, family creation, or per-node cache.
use super::*;
use cell_semantics::{
    SemanticIdentity, SemanticNode, SemanticOrigin, SemanticRelation, SemanticState,
};
use std::num::NonZeroU32;

const TITLE_DELTA_ENVELOPE: u64 = 83;
const NODE_UPDATE_ENVELOPE: u64 = 44;
#[cfg(test)]
const TITLE_REQUEST_ENVELOPE: u64 = 209;
#[cfg(test)]
const NODE_LIMIT: u64 = (MAX_DELTA_BYTES / 4) as u64;
const ROW_LIMIT: u64 = MAX_DIFF_BYTES as u64;

/// Extra prepaid work per Float profile attempt, successful or rejected:
/// row/native/shape/catalog visits (4C), limited row and disjoint leaves (4C),
/// plus bounded scalar/DTO events. No NodeData JSON pass is added.
pub(super) const COLD_WORK_PER_FLOAT: u64 = 8 * ROW_LIMIT + 4096;
/// Cold temporary allocation bound, no retained heap. Owning default rows have
/// canonical graph/node paths of 110/160 bytes. The two row visitors each clone
/// their three Ref paths (<= 6*160); the shape gate performs one node target
/// parse/roundtrip and one graph Ref factory (bounded paths, four split entries,
/// fixed kind strings). These finite sequential allocations sum below 4096;
/// the Native allocator test checks cumulative bytes, which also bound peak.
/// Row selection reuses the caller's existing classification, adding no parse.
pub(super) const COLD_STAGE_PER_FLOAT: u64 = 4096;

// Cargo.lock pins serde_json 1.0.151 / zmij 1.0.23. serde_json's finite
// f64 writer uses zmij::Buffer, whose BUFFER_SIZE is 24 bytes. The serializer
// goldens below also cover +/-0, subnormals, finite extremes and exponent ranges.
const NUMBER_BYTES_UPPER: u64 = 24;
const SEMANTIC_NUMBER_UPPER: u64 = 26 + NUMBER_BYTES_UPPER;
const SEMANTIC_BOOL_UPPER: u64 = 29;
const ASSET_BYTES: u64 = 44; // asset: + the canonical UUID + quotes.

/// Constant-size Program create-profile data; never stored per node.
#[derive(Clone, Copy, Debug)]
pub(super) struct FloatTitleProfile {
    node_fixed: u64,
}

/// Inline-only source view. Deliberately contains no old title reference, byte
/// slice, owner/root handle, registry, or family constructor.
#[derive(Clone, Copy, Debug)]
pub(super) struct FloatTitleSource;
impl FloatTitleSource {
    /// O(1): only type tags, collection lengths and inline scalars.
    /// Geometry must be the actual presentation, or NodePresentation::for_node
    /// default for an absent override (which is O(1) for this closed Float).
    pub(super) fn from_node(node: &NodeData, geometry: [f32; 4]) -> Option<Self> {
        // Exhaustive destructure intentionally fails compilation on new fields.
        let NodeData {
            id: _,
            template,
            title: _,
            enabled: _,
            property,
            format_text_arguments,
            pins,
            dynamic_pins,
        } = node;
        let NodeProperty::Float(value) = property else {
            return None;
        };
        if *template != NodeTemplate::Float
            || !value.is_finite()
            || *format_text_arguments != 1
            || pins.len() != 1
            || !dynamic_pins.is_empty()
            || !geometry
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 10_000_000.)
            || geometry[2] <= 0.
            || geometry[3] <= 0.
        {
            return None;
        }
        Some(Self)
    }
}

/// Owning serializer with a real termination condition. Crossing the bound
/// terminates before accepting the next output chunk. A rejected chunk may
/// already have scanned at most the row's native-bounded string input.
struct LimitedCount {
    bytes: u64,
    limit: u64,
}
impl std::io::Write for LimitedCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let next = self
            .bytes
            .checked_add(bytes.len() as u64)
            .filter(|n| *n <= self.limit)
            .ok_or_else(|| std::io::Error::other("Float title cold count limit"))?;
        self.bytes = next;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl LimitedCount {
    fn value<T: ?Sized + Serialize>(&mut self, value: &T) -> Option<()> {
        #[cfg(test)]
        let before = self.bytes;
        serde_json::to_writer(&mut *self, value).ok()?;
        #[cfg(test)]
        record_json_output_work(self.bytes - before);
        Some(())
    }
}
fn limited_count<T: ?Sized + Serialize>(value: &T, limit: u64) -> Option<u64> {
    let mut count = LimitedCount { bytes: 0, limit };
    count.value(value)?;
    Some(count.bytes)
}

impl FloatTitleProfile {
    /// Cold only. Caller passes the already constructed, normalized, canonical
    /// default Float node row. None disables the exemption, never document open.
    pub(super) fn from_default(
        node: &NodeData,
        row: &SemanticNode,
    ) -> Result<Option<Self>, ProjectCommandError> {
        if !default_data(node)
            || row.properties.len() != PROPERTIES.len()
            || row.affordances.len() != ACTIONS.len()
            || row.relations.len() != 1
        {
            return Ok(None);
        }
        let Some(row_native) = native(row, false).ok() else {
            return Ok(None);
        };
        if row_native > ROW_LIMIT || !default_shape(node, row) {
            return Ok(None);
        }
        let profile = (|| {
            // One shared writer budget for the entire disjoint leaf group.
            let mut leaves = LimitedCount {
                bytes: 0,
                limit: ROW_LIMIT,
            };
            leaves.value(row.label.as_str())?;
            leaves.value(&row.state.enabled)?;
            for key in DYNAMIC_PROPERTIES {
                leaves.value(
                    &row.properties
                        .iter()
                        .find(|(k, _)| k.as_str() == key)?
                        .1
                        .value,
                )?;
            }
            Some(Self {
                node_fixed: limited_count(row, ROW_LIMIT)?.checked_sub(leaves.bytes)?,
            })
        })();
        Ok(profile)
    }

    /// Pure arithmetic over cached source size and the owning Core's exact
    /// request byte count. No serializer, request-text scan, identity factory,
    /// heap allocation or author-text traversal occurs here. This proof only
    /// removes a reconstruction reservation; the reducer still owns identity,
    /// permissions, revision and producer selection.
    pub(super) fn prove(
        &self,
        cached_n: Option<NonZeroU32>,
        _source: FloatTitleSource,
        request: &SemanticActionRequest,
        request_wire: u64,
    ) -> Result<Option<FloatLocalProof>, ProjectCommandError> {
        if request.operation.as_str() != "blueprint.property_set"
            || request.dry_run
            || request.arguments.len() != 2
            || request.expected_revision.is_none()
        {
            return Ok(None);
        }
        let argument = |name: &str| {
            request
                .arguments
                .iter()
                .find(|(k, _)| k.as_str() == name)
                .map(|(_, v)| v)
        };
        if !matches!(argument("blueprint.property_name"), Some(SemanticValue::Text(p)) if p == "blueprint.title")
            || !matches!(
                argument("blueprint.property_value"),
                Some(SemanticValue::Text(_))
            )
        {
            return Ok(None);
        }
        let proof = (|| {
            let n = u64::from(cached_n?.get());
            // Exact cached NodeData bytes dominate its quoted title subtree.
            // Retain this deliberately loose bound; never inspect old text.
            let qold = n;
            let old_record =
                TEXT_VALUE_ENVELOPE.checked_add(qold.checked_mul(2)?.checked_add(2)?)?;
            let row_inline = sum(&[
                self.node_fixed,
                5,
                SEMANTIC_BOOL_UPPER,
                SEMANTIC_NUMBER_UPPER.checked_mul(5)?,
                TEXT_VALUE_ENVELOPE,
            ])
            .ok()?;
            // T and Qnew are disjoint serialized request subtrees, hence
            // T + Qnew <= request_wire. Do not treat either as an exact length.
            let delta = sum(&[TITLE_DELTA_ENVELOPE, ASSET_BYTES, qold, request_wire]).ok()?;
            // Each direction has one full NodeUpdated and one title witness.
            // Their request-dependent term is T+4*Qnew <= 4*request_wire.
            let pair = sum(&[
                DIFF_EMPTY_ENVELOPE,
                NODE_UPDATE_ENVELOPE,
                row_inline.checked_mul(2)?,
                qold.checked_mul(2)?,
                PROPERTY_CHANGE_ENVELOPE,
                21,
                old_record,
                TEXT_VALUE_ENVELOPE + 2,
                request_wire.checked_mul(4)?,
                1,
            ])
            .ok()?
            .checked_mul(2)?;
            let noop = sum(&[NOOP_ENVELOPE, 20, request_wire, delta]).ok()?;
            Some(FloatLocalProof {
                node: n,
                delta,
                pair,
                noop,
            })
        })();
        Ok(proof)
    }
}

/// Closed Float title/enabled request native policy, dominating the parent's generic Native
/// visitor without invoking SemanticPath's allocating serde(into=String).
/// It reads only borrowed string lengths. Exhaustive shapes keep DTO additions
/// visible; this never validates the target's authority.
pub(super) fn request_native(
    request: &SemanticActionRequest,
) -> Result<Option<u64>, ProjectCommandError> {
    let SemanticActionRequest {
        request_id: _,
        target,
        operation,
        arguments,
        expected_revision: _,
        dry_run: _,
    } = request;
    let cell_semantics::SemanticRef { kind, identity } = target;
    let SemanticIdentity::DocumentPath { document: _, path } = identity else {
        return Ok(None);
    };
    if operation.as_str() != "blueprint.property_set" || arguments.len() != 2 {
        return Ok(None);
    }
    let property = arguments
        .iter()
        .find(|(key, _)| key.as_str() == "blueprint.property_name")
        .map(|(_, value)| value);
    let value = arguments
        .iter()
        .find(|(key, _)| key.as_str() == "blueprint.property_value")
        .map(|(_, value)| value);
    if !matches!((property, value),
        (Some(SemanticValue::Text(p)), Some(SemanticValue::Text(_))) if p == "blueprint.title")
        && !matches!((property, value),
            (Some(SemanticValue::Text(p)), Some(SemanticValue::Bool(_))) if p == "blueprint.enabled")
    {
        return Ok(None);
    }
    let mut counter = Native {
        bytes: size_of::<SemanticActionRequest>() as u64 + 32,
        empty_map_guard: true,
    };
    // Request ID semreq:UUID; document is a raw CellId. Tags below are the
    // strings produced by the owning internally-tagged enum serializers.
    for len in [
        43,
        kind.as_str().len(),
        13,
        36,
        path.as_str().len(),
        operation.as_str().len(),
    ] {
        counter
            .string(len)
            .map_err(|_| invalid("Float title request native overflow"))?;
    }
    for (key, value) in arguments {
        counter
            .string(key.as_str().len())
            .map_err(|_| invalid("Float common request key overflow"))?;
        // Both closed enum tags are four bytes: text / bool. A Bool has no
        // owned payload; a Text clone is charged by its borrowed source length.
        counter
            .string(4)
            .map_err(|_| invalid("Float common request tag overflow"))?;
        if let SemanticValue::Text(text) = value {
            counter
                .string(text.len())
                .map_err(|_| invalid("Float common request text overflow"))?;
        }
    }
    // Two BTree KV entries use one leaf under the existing Native policy. Use
    // complete owning KV widths, which also dominate serde entry wrappers
    // whose generic inline_native types can be borrowed references.
    counter
        .add(
            11 * (size_of::<cell_semantics::SemanticName>() + size_of::<SemanticValue>()) as u64
                + 12 * size_of::<usize>() as u64
                + 256,
        )
        .map_err(|_| invalid("Float title request map overflow"))?;
    Ok(Some(counter.bytes))
}

/// SemanticValue::Text(JSON-encoded title). No old string traversal.
#[cfg(test)]
fn title_record_upper(q: u64, raw: u64) -> Option<u64> {
    if q < raw.checked_add(2)? {
        return None;
    }
    let first = q.checked_mul(2)?.checked_add(2)?;
    let second = q.checked_mul(3)?.checked_sub(raw.checked_mul(2)?)?;
    TEXT_VALUE_ENVELOPE.checked_add(first.min(second))
}
const DYNAMIC_PROPERTIES: [&str; 7] = [
    "blueprint.title",
    "blueprint.enabled",
    "blueprint.position_x",
    "blueprint.position_y",
    "blueprint.width",
    "blueprint.height",
    "blueprint.value",
];
const PROPERTIES: [(&str, bool); 10] = [
    ("blueprint.category", false),
    ("blueprint.enabled", true),
    ("blueprint.height", false),
    ("blueprint.intent", false),
    ("blueprint.position_x", true),
    ("blueprint.position_y", true),
    ("blueprint.requires_definition_context", false),
    ("blueprint.title", true),
    ("blueprint.value", true),
    ("blueprint.width", false),
];
const ACTIONS: [&str; 4] = [
    "blueprint.node_clone",
    "blueprint.node_delete",
    "blueprint.node_move",
    "blueprint.property_set",
];
fn default_data(node: &NodeData) -> bool {
    FloatTitleSource::from_node(node, [0., 0., 1., 1.]).is_some()
        && node.title == NodeTemplate::Float.title()
        && node.enabled
        && matches!(node.property, NodeProperty::Float(v) if v.to_bits() == 1f64.to_bits())
}
fn default_shape(node: &NodeData, row: &SemanticNode) -> bool {
    // These exhaustive patterns make newly added fields a review/compile gate.
    let SemanticNode {
        reference,
        kind,
        label,
        description,
        state,
        properties,
        relations,
        affordances,
        origin,
    } = row;
    let SemanticState {
        enabled,
        selected,
        focused,
        expanded,
        read_only,
        status,
    } = state;
    if FloatTitleSource::from_node(node, [0., 0., 1., 1.]).is_none()
        || node.title != NodeTemplate::Float.title()
        || !node.enabled
        || !matches!(node.property, NodeProperty::Float(v) if v.to_bits() == 1f64.to_bits())
        || kind.as_str() != "blueprint.data.float"
        || label != &node.title
        || description.as_deref() != Some("提供一个浮点数值")
        || *enabled != node.enabled
        || *selected
        || *focused
        || *read_only
        || expanded.is_some()
        || status.is_some()
        || properties.len() != PROPERTIES.len()
        || relations.len() != 1
        || affordances.len() != ACTIONS.len()
    {
        return false;
    }
    let Some((owner, graph, id)) = parse_node_target(reference) else {
        return false;
    };
    if id != node.id {
        return false;
    }
    for ((key, prop), (expected, mutable)) in properties.iter().zip(PROPERTIES) {
        let cell_semantics::SemanticProperty {
            value: _,
            mutable: actual,
            sensitive,
        } = prop;
        if key.as_str() != expected || *actual != mutable || *sensitive {
            return false;
        }
    }
    let get = |key: &str| {
        properties
            .iter()
            .find(|(k, _)| k.as_str() == key)
            .map(|(_, p)| &p.value)
    };
    let size = NodeTemplate::Float.default_size_array();
    for (key, expected) in [
        ("blueprint.position_x", 0.),
        ("blueprint.position_y", 0.),
        ("blueprint.width", f64::from(size[0])),
        ("blueprint.height", f64::from(size[1])),
        ("blueprint.value", 1.),
    ] {
        if !matches!(get(key), Some(SemanticValue::Number(v)) if v.to_bits() == expected.to_bits())
        {
            return false;
        }
    }
    if !matches!(get("blueprint.title"), Some(SemanticValue::Text(v)) if v == &node.title)
        || !matches!(get("blueprint.enabled"), Some(SemanticValue::Bool(true)))
        || !matches!(
            get("blueprint.requires_definition_context"),
            Some(SemanticValue::Bool(false))
        )
        || !matches!(get("blueprint.category"), Some(SemanticValue::Text(v)) if v == "数据")
        || !matches!(get("blueprint.intent"), Some(SemanticValue::Text(v)) if v == "blueprint.intent.provide")
    {
        return false;
    }
    let SemanticRelation {
        kind,
        source,
        target,
        label,
    } = &relations[0];
    if kind.as_str() != "semantic.contained_by"
        || source != reference
        || *target != graph_semantic_ref(owner, graph)
        || label.is_some()
    {
        return false;
    }
    let Some(SemanticOrigin {
        source_kind,
        document,
        path,
        span,
    }) = origin
    else {
        return false;
    };
    let cell_semantics::SemanticRef {
        kind: ref_kind,
        identity,
    } = reference;
    let SemanticIdentity::DocumentPath {
        document: ref_owner,
        path: ref_path,
    } = identity
    else {
        return false;
    };
    if ref_kind.as_str() != "blueprint.node"
        || source_kind.as_str() != "editor.blueprint_node"
        || *document != Some(*ref_owner)
        || path.as_deref() != Some(ref_path.as_str())
        || span.is_some()
    {
        return false;
    }
    // No catalog clone/family: normalized actions must equal the borrowed static
    // catalog, and no newly discovered operation can silently enter Knode.
    let catalog = behavior::behavior_operation_schema_ref();
    for (actual, operation) in affordances.iter().zip(ACTIONS) {
        if actual.operation.as_str() != operation
            || !catalog
                .operations
                .iter()
                .any(|entry| entry.action.operation == actual.operation && entry.action == *actual)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
#[path = "float_title_tests.rs"]
mod tests;
