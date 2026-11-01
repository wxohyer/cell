use crate::{SemanticChange, SemanticDiff, SemanticNode, SemanticProviderError, SemanticSnapshot};
use std::collections::{BTreeMap, BTreeSet};

/// Computes a deterministic, lossless diff of complete domain projections.
pub fn diff_complete_snapshots(
    before: &SemanticSnapshot,
    after: &SemanticSnapshot,
) -> Result<SemanticDiff, SemanticProviderError> {
    if before.next_cursor.is_some()
        || after.next_cursor.is_some()
        || before.scope.is_some()
        || after.scope.is_some()
        || before.domain != after.domain
        || before.schema_version != after.schema_version
    {
        return Err(SemanticProviderError::InvalidQuery(
            "diff requires complete compatible snapshots".into(),
        ));
    }
    let before_nodes = before
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    let after_nodes = after
        .nodes
        .iter()
        .map(|node| (node.reference.clone(), node))
        .collect::<BTreeMap<_, _>>();
    if before_nodes.len() != before.nodes.len() || after_nodes.len() != after.nodes.len() {
        return Err(SemanticProviderError::InvalidQuery(
            "duplicate node identity in snapshot".into(),
        ));
    }
    let mut changes = Vec::new();
    for (reference, node) in &after_nodes {
        let Some(old) = before_nodes.get(reference) else {
            changes.push(SemanticChange::NodeAdded {
                node: Box::new((*node).clone()),
            });
            continue;
        };
        // Compare borrowed metadata: relations and property values have their own deltas.
        // A descriptor change still requires the original complete-row replacement.
        if !metadata_equal_except_enabled(old, node) || !property_shapes_equal(old, node) {
            changes.push(SemanticChange::NodeUpdated {
                before: Box::new((*old).clone()),
                after: Box::new((*node).clone()),
            });
            continue;
        }
        if old.state.enabled != node.state.enabled {
            changes.push(SemanticChange::NodeEnabledChanged {
                target: reference.clone(),
                before: old.state.enabled,
                after: node.state.enabled,
            });
        }
        let property_names = old
            .properties
            .keys()
            .chain(node.properties.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for property in property_names {
            let before = old
                .properties
                .get(&property)
                .map(|value| value.value.clone());
            let after = node
                .properties
                .get(&property)
                .map(|value| value.value.clone());
            if before != after {
                changes.push(SemanticChange::PropertyChanged {
                    target: reference.clone(),
                    property,
                    before,
                    after,
                });
            }
        }
        if old.relations == node.relations {
            continue;
        }
        for relation in &node.relations {
            if !old.relations.contains(relation) {
                changes.push(SemanticChange::RelationAdded {
                    relation: relation.clone(),
                });
            }
        }
        for relation in &old.relations {
            if !node.relations.contains(relation) {
                changes.push(SemanticChange::RelationRemoved {
                    relation: relation.clone(),
                });
            }
        }
    }
    for reference in before_nodes.keys() {
        if !after_nodes.contains_key(reference) {
            changes.push(SemanticChange::NodeRemoved {
                target: reference.clone(),
            });
        }
    }
    Ok(SemanticDiff { changes })
}

fn metadata_equal_except_enabled(before: &SemanticNode, after: &SemanticNode) -> bool {
    // Exhaustive patterns make newly added metadata a compile-time review point.
    let SemanticNode {
        reference: a_reference,
        kind: a_kind,
        label: a_label,
        description: a_description,
        state: a_state,
        properties: _,
        relations: _,
        affordances: a_affordances,
        origin: a_origin,
    } = before;
    let SemanticNode {
        reference: b_reference,
        kind: b_kind,
        label: b_label,
        description: b_description,
        state: b_state,
        properties: _,
        relations: _,
        affordances: b_affordances,
        origin: b_origin,
    } = after;
    let crate::SemanticState {
        enabled: _,
        selected: a_selected,
        focused: a_focused,
        expanded: a_expanded,
        read_only: a_read_only,
        status: a_status,
    } = a_state;
    let crate::SemanticState {
        enabled: _,
        selected: b_selected,
        focused: b_focused,
        expanded: b_expanded,
        read_only: b_read_only,
        status: b_status,
    } = b_state;
    a_reference == b_reference
        && a_kind == b_kind
        && a_label == b_label
        && a_description == b_description
        && a_selected == b_selected
        && a_focused == b_focused
        && a_expanded == b_expanded
        && a_read_only == b_read_only
        && a_status == b_status
        && a_affordances == b_affordances
        && a_origin == b_origin
}

fn property_shapes_equal(before: &SemanticNode, after: &SemanticNode) -> bool {
    before.properties.len() == after.properties.len()
        && before.properties.iter().zip(&after.properties).all(
            |((key, value), (next_key, next))| {
                let crate::SemanticProperty {
                    value: _,
                    mutable,
                    sensitive,
                } = value;
                let crate::SemanticProperty {
                    value: _,
                    mutable: next_mutable,
                    sensitive: next_sensitive,
                } = next;
                key == next_key && mutable == next_mutable && sensitive == next_sensitive
            },
        )
}
