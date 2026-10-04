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
    #[serde(deserialize_with = "baseline_generation")]
    pub format_generation: String,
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
            format_generation: "cell-baseline-1".into(),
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

fn baseline_generation<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell-baseline-1" {
        return Err(serde::de::Error::custom(
            "unsupported Cell format generation",
        ));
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
    fn snapshot_headers_reject_missing_generation_wrong_family_and_unknown_version() {
        let snapshot = SemanticSnapshot::new("cell.scene".parse().unwrap(), 7);
        let current = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            serde_json::from_value::<SemanticSnapshot>(current.clone()).unwrap(),
            snapshot
        );
        for field in ["format_generation", "schema_id", "schema_version"] {
            let mut invalid = current.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(
                serde_json::from_value::<SemanticSnapshot>(invalid).is_err(),
                "{field} must be explicit"
            );
        }
        for (field, value) in [
            ("format_generation", serde_json::json!("old")),
            ("schema_id", serde_json::json!("cell.control_settings")),
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut invalid = current.clone();
            invalid[field] = value;
            assert!(serde_json::from_value::<SemanticSnapshot>(invalid).is_err());
        }
    }
}
