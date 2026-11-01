//! Program Float.enabled compact receipt proof. Only cached size, inline shape
//! and the owning Core's request-wire count are read; degree is not visited.
use super::*;
const ENABLED_DELTA_ENVELOPE: u64 = 85;
const NODE_ENABLED_ENVELOPE: u64 = 62;
const PIN_REF_GROWTH: u64 = 46;

pub(super) fn prove(
    state: &Working,
    request: &SemanticActionRequest,
    wire: u64,
) -> Result<Option<FloatLocalProof>, ProjectCommandError> {
    if state.schema != PROGRAM_SCHEMA
        || !matches!(state.base.document, Document::Program(_))
        || request.operation.as_str() != "blueprint.property_set"
        || request.dry_run
        || request.expected_revision.is_none()
        || request.arguments.len() != 2
    {
        return Ok(None);
    }
    if !request.arguments.iter().any(|(key, value)| {
        key.as_str() == "blueprint.property_name"
            && matches!(value, SemanticValue::Text(name) if name == "blueprint.enabled")
    }) || !request.arguments.iter().any(|(key, value)| {
        key.as_str() == "blueprint.property_value" && matches!(value, SemanticValue::Bool(_))
    }) {
        return Ok(None);
    }
    let Some(key) = ref_key(&request.target) else {
        return Ok(None);
    };
    let Some(image) = state.node_tables.get(&key.0).and_then(|m| m.get(&key.1)) else {
        return Ok(None);
    };
    if image.node.template != NodeTemplate::Float
        || !matches!(image.node.property, NodeProperty::Float(value) if value.is_finite())
        || image.node.format_text_arguments != 1
        || image.node.pins.len() != 1
        || !image.node.dynamic_pins.is_empty()
    {
        return Ok(None);
    }
    let Some(node) = state.indexes().float_compact_bytes(key) else {
        return Ok(None);
    };
    let proof = (|| {
        // Complete Node Ref JSON T is a subtree of W. The single persistent
        // Pin Ref adds /pin/bppin:UUID and changes blueprint.node to blueprint.pin:
        // P = T + 47 - 1 = T + 46. No Ref factory/old title/edge scan is needed.
        let delta = sum(&[ENABLED_DELTA_ENVELOPE, 44, wire, 10]).ok()?;
        let state_changes = sum(&[NODE_ENABLED_ENVELOPE, wire, 10])
            .ok()?
            .checked_mul(2)?;
        let public_property = sum(&[PROPERTY_CHANGE_ENVELOPE, wire, 19, 2 * 29]).ok()?;
        let witness = sum(&[
            PROPERTY_CHANGE_ENVELOPE,
            wire,
            23,
            2 * (TEXT_VALUE_ENVELOPE + 5 + 2),
        ])
        .ok()?;
        let pair = sum(&[
            DIFF_EMPTY_ENVELOPE,
            state_changes,
            PIN_REF_GROWTH,
            public_property,
            witness,
            3,
        ])
        .ok()?
        .checked_mul(2)?;
        let noop = sum(&[NOOP_ENVELOPE, 20, wire, delta]).ok()?;
        Some(FloatLocalProof {
            node: node as u64,
            delta,
            pair,
            noop,
        })
    })();
    Ok(proof)
}

#[cfg(test)]
#[path = "float_enabled_tests.rs"]
mod tests;
