use std::collections::BTreeMap;

use cell_id::CellId;
use serde::{Deserialize, Serialize};

use crate::{
    SemanticName, SemanticNode, SemanticRef, SemanticRelation, SemanticValue, SemanticValueSchema,
};

cell_id::define_id!(pub struct SemanticRequestId("semreq"));

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionRisk {
    #[default]
    ReadOnly,
    Reversible,
    Destructive,
    External,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticParameter {
    pub name: SemanticName,
    pub label: String,
    pub description: Option<String>,
    pub schema: SemanticValueSchema,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionDescriptor {
    pub operation: SemanticName,
    pub label: String,
    pub description: Option<String>,
    pub parameters: Vec<SemanticParameter>,
    pub permission: Option<SemanticName>,
    pub risk: ActionRisk,
    pub reversible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionRequest {
    pub request_id: SemanticRequestId,
    pub target: SemanticRef,
    pub operation: SemanticName,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
    pub expected_revision: Option<u64>,
    pub dry_run: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionStatus {
    Validated,
    Applied,
    Rejected,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticActionResult {
    pub request_id: SemanticRequestId,
    pub status: ActionStatus,
    pub revision: Option<u64>,
    pub diff: SemanticDiff,
    pub diagnostics: Vec<SemanticDiagnostic>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SemanticDiff {
    pub changes: Vec<SemanticChange>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change")]
pub enum SemanticChange {
    /// Replaces node metadata or property descriptors without changing identity.
    NodeUpdated {
        before: Box<SemanticNode>,
        after: Box<SemanticNode>,
    },
    NodeAdded {
        node: Box<SemanticNode>,
    },
    NodeRemoved {
        target: SemanticRef,
    },
    PropertyChanged {
        target: SemanticRef,
        property: SemanticName,
        before: Option<SemanticValue>,
        after: Option<SemanticValue>,
    },
    RelationAdded {
        relation: SemanticRelation,
    },
    RelationRemoved {
        relation: SemanticRelation,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SemanticDiagnostic {
    pub code: SemanticName,
    pub severity: SemanticSeverity,
    pub message: String,
    pub related: Vec<SemanticRef>,
    pub suggested_actions: Vec<SemanticActionDescriptor>,
    pub trace_id: Option<CellId>,
}
