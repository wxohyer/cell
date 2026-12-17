use cell_semantics::SemanticDiff;
use db::{AssetId, AssetRevisionId, ProjectCheckpointId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{
    ProjectEntryRef, ProjectEntrySnapshot, ProjectHistoryState, ProjectRevision,
    ProjectSessionState,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change")]
pub enum ProjectChange {
    ResourceArchiveSavedSelectionChanged {
        before: db::BlobId,
        after: db::BlobId,
    },
    /// 资产库存与业务元数据的逻辑Saved选择；不覆盖正文版本或实际Published。
    ResourceSavedSelectionChanged {
        before: db::BlobId,
        after: db::BlobId,
    },
    FoldersSavedSelectionChanged {
        before: db::BlobId,
        after: db::BlobId,
    },
    /// Logical Saved Settings 的选择变更；作者 Settings 和物理发布可保持不变。
    SettingsSavedSelectionChanged {
        before: db::BlobId,
        after: db::BlobId,
    },
    ProjectSettingsChanged {
        before: Box<db::ProjectSettings>,
        after: Box<db::ProjectSettings>,
    },
    ResourceTrashPurged {
        batch: crate::ProjectCommandId,
    },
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
        /// Exact author versions when this change describes an in-memory author edit.
        /// Saved-document changes without an author edge require a snapshot refresh.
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
    CheckpointRemoved {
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
    /// Exact author-only changes in one project revision, including a composite
    /// Undo. Every changed asset must carry one Semantic version edge and one
    /// WorkingCopyChanged status; any Catalog or dependency change rejects the
    /// classification. This is a projection hint, never a write credential.
    pub fn author_edits_without_catalog_changes(
        &self,
    ) -> Option<BTreeMap<AssetId, (u64, u64, bool)>> {
        if self.from_revision.value().checked_add(1) != Some(self.to_revision.value()) {
            return None;
        }
        let mut versions = BTreeMap::new();
        let mut dirty = BTreeMap::new();
        for change in &self.changes {
            match change {
                ProjectChange::Semantic {
                    asset,
                    before_author_revision: Some(before),
                    after_author_revision: Some(after),
                    ..
                } if before.checked_add(1) == Some(*after)
                    || after.checked_add(1) == Some(*before) =>
                {
                    if versions.insert(*asset, (*before, *after)).is_some() {
                        return None;
                    }
                }
                ProjectChange::WorkingCopyChanged {
                    asset,
                    dirty: is_dirty,
                } => {
                    if dirty.insert(*asset, *is_dirty).is_some() {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if versions.is_empty() || versions.len() != dirty.len() {
            return None;
        }
        versions
            .into_iter()
            .map(|(asset, (before, after))| {
                Some((asset, (before, after, dirty.get(&asset).copied()?)))
            })
            .collect()
    }

    /// A complete one-asset, one-step author edit (including its inverse Undo)
    /// with no Catalog, dependency or other project changes. Consumers still
    /// verify domain and dependency closure before retaining a projection.
    pub fn isolated_author_edit(&self) -> Option<(AssetId, u64, u64, bool)> {
        let mut edits = self.author_edits_without_catalog_changes()?;
        (edits.len() == 1).then(|| {
            let (asset, (before, after, dirty)) = edits.pop_first().unwrap();
            (asset, before, after, dirty)
        })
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
    fn boxed_project_settings_keep_the_existing_diff_wire_shape() {
        let before = serde_json::json!({
            "name": "Before", "author": "Author", "description": "Description",
            "version": "1.0", "icon": "cube", "raytracing_enabled": false, "main": null,
        });
        let mut after = before.clone();
        after["name"] = "After".into();
        let wire = serde_json::json!({
            "change": "project_settings_changed", "before": before, "after": after,
        });

        let change: ProjectChange = serde_json::from_value(wire.clone()).unwrap();

        assert_eq!(serde_json::to_value(change).unwrap(), wire);
    }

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

    #[test]
    fn composite_author_classifier_requires_every_exact_pair_and_no_catalog_change() {
        let first = AssetId::from_bytes(1_u128.to_be_bytes()).unwrap();
        let second = AssetId::from_bytes(2_u128.to_be_bytes()).unwrap();
        let semantic = |asset, before, after| ProjectChange::Semantic {
            asset,
            diff: SemanticDiff::default(),
            before_author_revision: Some(before),
            after_author_revision: Some(after),
        };
        let mut diff = ProjectDiff {
            from_revision: ProjectRevision::new(10),
            to_revision: ProjectRevision::new(11),
            changes: vec![
                semantic(first, 2, 3),
                semantic(second, 9, 8),
                ProjectChange::WorkingCopyChanged {
                    asset: second,
                    dirty: true,
                },
                ProjectChange::WorkingCopyChanged {
                    asset: first,
                    dirty: false,
                },
            ],
            history: ProjectHistoryState::default(),
        };
        assert_eq!(
            diff.author_edits_without_catalog_changes(),
            Some(BTreeMap::from([
                (first, (2, 3, false)),
                (second, (9, 8, true)),
            ]))
        );
        assert_eq!(diff.isolated_author_edit(), None);

        diff.changes.push(ProjectChange::AssetDependenciesChanged {
            asset: first,
            before: Vec::new(),
            after: Vec::new(),
        });
        assert_eq!(diff.author_edits_without_catalog_changes(), None);
        diff.changes.pop();
        diff.changes.push(ProjectChange::WorkingCopyChanged {
            asset: first,
            dirty: true,
        });
        assert_eq!(diff.author_edits_without_catalog_changes(), None);
        diff.changes.pop();
        diff.changes[1] = semantic(second, 9, 7);
        assert_eq!(diff.author_edits_without_catalog_changes(), None);
    }
}
