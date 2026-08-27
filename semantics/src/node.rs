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
