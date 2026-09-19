use cell_semantics::SemanticDiff;
use db::{AssetId, AssetRevisionId, ProjectCheckpointId};
use serde::{Deserialize, Serialize};

use crate::{
    ProjectEntryRef, ProjectEntrySnapshot, ProjectHistoryState, ProjectRevision,
    ProjectSessionState,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change")]
pub enum ProjectChange {
    EntryCreated {
        entry: Box<ProjectEntrySnapshot>,
    },
    EntryRemoved {
        target: ProjectEntryRef,
    },
    EntryRenamed {
        target: ProjectEntryRef,
        before: String,
        after: String,
    },
    EntryMoved {
        target: ProjectEntryRef,
        before_parent: Option<ProjectEntryRef>,
        after_parent: Option<ProjectEntryRef>,
    },
    AssetRevisionChanged {
        asset: AssetId,
        before: Option<AssetRevisionId>,
        after: Option<AssetRevisionId>,
    },
    AssetDependenciesChanged {
        asset: AssetId,
        before: Vec<db::DependencyEdge>,
        after: Vec<db::DependencyEdge>,
    },
    Semantic {
        asset: AssetId,
        diff: SemanticDiff,
        /// Exact author versions. Missing on legacy/remote receipts requires a snapshot refresh.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before_author_revision: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after_author_revision: Option<u64>,
    },
    WorkingCopyChanged {
        asset: AssetId,
        dirty: bool,
    },
    EntrypointChanged {
        role: String,
        before: Option<AssetId>,
        after: Option<AssetId>,
    },
    CheckpointCreated {
        checkpoint: ProjectCheckpointId,
    },
    SessionStateChanged {
        before: ProjectSessionState,
        after: ProjectSessionState,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDiff {
    pub from_revision: ProjectRevision,
    pub to_revision: ProjectRevision,
    pub changes: Vec<ProjectChange>,
    pub history: ProjectHistoryState,
}

impl ProjectDiff {
    pub fn empty(revision: ProjectRevision, history: ProjectHistoryState) -> Self {
        Self {
            from_revision: revision,
            to_revision: revision,
            changes: Vec::new(),
            history,
        }
    }
}
