//! Platform- and domain-neutral semantic snapshots and typed action contracts.

mod action;
mod diff;
mod identity;
mod name;
mod node;
mod provider;
mod value;

pub use action::{
    ActionRisk, ActionStatus, SemanticActionDescriptor, SemanticActionRequest,
    SemanticActionResult, SemanticChange, SemanticDiagnostic, SemanticDiff, SemanticParameter,
    SemanticRequestId, SemanticSeverity,
};
pub use diff::diff_complete_snapshots;
pub use identity::{SemanticIdentity, SemanticPath, SemanticRef, SemanticSessionId};
pub use name::{SemanticName, SemanticNameError};
pub use node::{
    SemanticNode, SemanticOrigin, SemanticProperty, SemanticRelation, SemanticSnapshot,
    SemanticSourceSpan, SemanticState,
};
pub use provider::{SemanticProvider, SemanticProviderError, SemanticQuery};
pub use value::{SemanticValue, SemanticValueKind, SemanticValueSchema};

/// Version of the serialized semantic snapshot schema.
pub const SEMANTIC_SCHEMA_VERSION: u32 = 1;

/// Independent identity and current wire version of serialized semantic diffs.
pub const SEMANTIC_DIFF_SCHEMA_ID: &str = "cell.semantic_diff";
pub const SEMANTIC_DIFF_SCHEMA_VERSION: u32 = 2;
