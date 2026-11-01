use std::collections::BTreeMap;

use cell_id::CellId;
use serde::{Deserialize, Serialize};

use crate::{
    SEMANTIC_SCHEMA_VERSION, SemanticActionDescriptor, SemanticName, SemanticRef, SemanticValue,
};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct SemanticState {
    pub enabled: bool,
    pub selected: bool,
    pub focused: bool,
    pub expanded: Option<bool>,
    pub read_only: bool,
    pub status: Option<SemanticName>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticProperty {
    pub value: SemanticValue,
    pub mutable: bool,
    pub sensitive: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SemanticRelation {
    pub kind: SemanticName,
    pub source: SemanticRef,
    pub target: SemanticRef,
    pub label: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SemanticSourceSpan {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticOrigin {
    pub source_kind: SemanticName,
    pub document: Option<CellId>,
    pub path: Option<String>,
    pub span: Option<SemanticSourceSpan>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticNode {
    pub reference: SemanticRef,
    pub kind: SemanticName,
    pub label: String,
    pub description: Option<String>,
    pub state: SemanticState,
    pub properties: BTreeMap<SemanticName, SemanticProperty>,
    pub relations: Vec<SemanticRelation>,
    pub affordances: Vec<SemanticActionDescriptor>,
    pub origin: Option<SemanticOrigin>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticSnapshot {
    #[serde(deserialize_with = "semanticsnapshot_schema")]
    pub schema_id: String,
    #[serde(deserialize_with = "baseline_version")]
    pub schema_version: u32,
    pub domain: SemanticName,
    pub scope: Option<SemanticRef>,
    pub revision: u64,
    pub nodes: Vec<SemanticNode>,
    pub next_cursor: Option<String>,
}

impl SemanticSnapshot {
    pub fn new(domain: SemanticName, revision: u64) -> Self {
        Self {
            schema_id: "cell.semantic_snapshot".into(),
            schema_version: SEMANTIC_SCHEMA_VERSION,
            domain,
            scope: None,
            revision,
            nodes: Vec::new(),
            next_cursor: None,
        }
    }

    /// Produces stable output for snapshots built from hash-based domain stores.
    pub fn canonicalize(&mut self) {
        self.nodes
            .sort_by(|left, right| left.reference.cmp(&right.reference));
        self.canonicalize_metadata();
    }

    /// Normalizes row metadata when an enclosing composition performs the
    /// final node ordering. This preserves every row and identity.
    pub fn canonicalize_metadata(&mut self) {
        for node in &mut self.nodes {
            node.relations.sort_by(|left, right| {
                (&left.kind, &left.source, &left.target).cmp(&(
                    &right.kind,
                    &right.source,
                    &right.target,
                ))
            });
            node.affordances
                .sort_by(|left, right| left.operation.cmp(&right.operation));
        }
    }
}

fn semanticsnapshot_schema<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell.semantic_snapshot" {
        return Err(serde::de::Error::custom("unsupported Cell format identity"));
    }
    Ok(value)
}

fn baseline_version<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    let value = <u32 as serde::Deserialize>::deserialize(de)?;
    if value != 1 {
        return Err(serde::de::Error::custom("unsupported Cell format version"));
    }
    Ok(value)
}

#[cfg(test)]
mod baseline_tests {
    use super::*;
    #[test]
    fn deferred_node_order_preserves_metadata_and_final_canonical_snapshot() {
        let reference = |byte| {
            SemanticRef::persistent(
                "test.node".parse().unwrap(),
                CellId::from_bytes([byte; 16]).unwrap(),
            )
        };
        let a = reference(1);
        let z = reference(2);
        let action = |operation: &str| SemanticActionDescriptor {
            operation: operation.parse().unwrap(),
            label: operation.into(),
            description: None,
            parameters: Vec::new(),
            permission: None,
            risk: crate::ActionRisk::Reversible,
            reversible: true,
        };
        let node = |reference: SemanticRef| SemanticNode {
            reference: reference.clone(),
            kind: "test.node".parse().unwrap(),
            label: "row".into(),
            description: None,
            state: SemanticState::default(),
            properties: BTreeMap::new(),
            relations: vec![
                SemanticRelation {
                    kind: "test.z".parse().unwrap(),
                    source: reference.clone(),
                    target: a.clone(),
                    label: None,
                },
                SemanticRelation {
                    kind: "test.a".parse().unwrap(),
                    source: reference.clone(),
                    target: z.clone(),
                    label: None,
                },
            ],
            affordances: vec![action("test.z"), action("test.a")],
            origin: None,
        };
        let mut snapshot = SemanticSnapshot::new("test.domain".parse().unwrap(), 7);
        snapshot.nodes = vec![node(z.clone()), node(a.clone())];
        let mut canonical = snapshot.clone();
        canonical.canonicalize();
        snapshot.canonicalize_metadata();
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .map(|n| &n.reference)
                .collect::<Vec<_>>(),
            vec![&z, &a]
        );
        for row in &snapshot.nodes {
            assert_eq!(row.relations.len(), 2);
            assert_eq!(row.affordances.len(), 2);
            assert_eq!(row.relations[0].kind.as_str(), "test.a");
            assert_eq!(row.affordances[0].operation.as_str(), "test.a");
        }
        snapshot.canonicalize();
        assert_eq!(snapshot, canonical);
        assert_eq!(
            serde_json::to_vec(&snapshot).unwrap(),
            serde_json::to_vec(&canonical).unwrap()
        );
    }
    #[test]
    fn snapshot_headers_reject_missing_identity_wrong_family_and_unknown_version() {
        let snapshot = SemanticSnapshot::new("cell.scene".parse().unwrap(), 7);
        let current = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_value::<SemanticSnapshot>(current.clone()).unwrap(),
            snapshot
        );
        for field in ["schema_id", "schema_version"] {
            let mut invalid = current.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<SemanticSnapshot>(invalid).is_err(),
                "{field} must be explicit"
            );
        }
        for (field, value) in [
            ("schema_id", serde_json::json!("cell.control_settings")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut invalid = current.clone();
            invalid[field] = value;
            assert!(serde_json::from_value::<SemanticSnapshot>(invalid).is_err());
        }
    }
}
