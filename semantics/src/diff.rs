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
        let mut metadata = (*old).clone();
        metadata.properties = node.properties.clone();
        metadata.relations = node.relations.clone();
        let property_shape = |node: &SemanticNode| {
            node.properties
                .iter()
                .map(|(key, value)| (key.clone(), value.mutable, value.sensitive))
                .collect::<Vec<_>>()
        };
        if metadata != **node || property_shape(old) != property_shape(node) {
            changes.push(SemanticChange::NodeUpdated {
                before: Box::new((*old).clone()),
                after: Box::new((*node).clone()),
            });
            continue;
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
