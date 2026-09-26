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
    /// A complete one-asset, one-step author edit (including its inverse Undo)
    /// with no Catalog, dependency or other project changes. Consumers still
    /// verify domain and dependency closure before retaining a projection.
    pub fn isolated_author_edit(&self) -> Option<(AssetId, u64, u64, bool)> {
        if self.from_revision.value().checked_add(1) != Some(self.to_revision.value()) {
            return None;
        }
        let [
            ProjectChange::Semantic {
                asset,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
                ..
            },
            ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = self.changes.as_slice()
        else {
            return None;
        };
        let adjacent =
            before.checked_add(1) == Some(*after) || after.checked_add(1) == Some(*before);
        (*asset == *dirty_asset && adjacent).then_some((*asset, *before, *after, *dirty))
    }

    pub fn empty(revision: ProjectRevision, history: ProjectHistoryState) -> Self {
        Self {
            from_revision: revision,
            to_revision: revision,
            changes: Vec::new(),
            history,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolated_author_classifier_rejects_incomplete_or_cross_asset_changes() {
        let asset = AssetId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let other = AssetId::from_bytes(2_u128.to_be_bytes()).unwrap();
        let mut diff = ProjectDiff {
            from_revision: ProjectRevision::new(4),
            to_revision: ProjectRevision::new(5),
            changes: vec![
                ProjectChange::Semantic {
                    asset,
                    diff: SemanticDiff::default(),
                    before_author_revision: Some(7),
                    after_author_revision: Some(8),
                },
                ProjectChange::WorkingCopyChanged { asset, dirty: true },
            ],
            history: ProjectHistoryState::default(),
        };
        assert_eq!(diff.isolated_author_edit(), Some((asset, 7, 8, true)));
        diff.changes.push(ProjectChange::AssetDependenciesChanged {
            asset,
            before: Vec::new(),
            after: Vec::new(),
        });
        assert_eq!(diff.isolated_author_edit(), None);
        diff.changes.pop();
        diff.changes[1] = ProjectChange::WorkingCopyChanged {
            asset: other,
            dirty: true,
        };
        assert_eq!(diff.isolated_author_edit(), None);
        diff.changes[1] = ProjectChange::WorkingCopyChanged { asset, dirty: true };
        if let ProjectChange::Semantic {
            before_author_revision,
            ..
        } = &mut diff.changes[0]
        {
            *before_author_revision = None;
        }
        assert_eq!(diff.isolated_author_edit(), None);
    }

    #[test]
    fn isolated_author_classifier_accepts_exact_inverse_undo_only() {
        let asset = AssetId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let mut diff = ProjectDiff {
            from_revision: ProjectRevision::new(5),
            to_revision: ProjectRevision::new(6),
            changes: vec![
                ProjectChange::Semantic {
                    asset,
                    diff: SemanticDiff::default(),
                    before_author_revision: Some(9),
                    after_author_revision: Some(8),
                },
                ProjectChange::WorkingCopyChanged { asset, dirty: true },
            ],
            history: ProjectHistoryState::default(),
        };
        assert_eq!(diff.isolated_author_edit(), Some((asset, 9, 8, true)));
        if let ProjectChange::Semantic {
            after_author_revision,
            ..
        } = &mut diff.changes[0]
        {
            *after_author_revision = Some(7);
        }
        assert_eq!(diff.isolated_author_edit(), None);
    }
}
