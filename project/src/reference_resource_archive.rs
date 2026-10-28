//! 唯一资源档案metadata校验；正文exact image的读取与hydrate由持久化reader完成。
use super::*;
use crate::reference_format as refs;
use std::collections::BTreeSet;

pub(crate) fn validate_archive_metadata(
    value: &refs::ResourceArchive,
    catalog: &db::ResourceCatalog,
    b: &mut refs::Budget,
) -> Result<(), ProjectCommandError> {
    refs::require(
        value.entries.len() <= crate::PROJECT_FOLDERS_MAX_COUNT,
        "resource archive entry count",
    )?;
    refs::require(
        value.entries.windows(2).all(|p| p[0].target < p[1].target),
        "resource archive canonical targets",
    )?;
    let mut assets = BTreeSet::new();
    for entry in &value.entries {
        refs::require(
            !matches!(entry.target, crate::ProjectEntryRef::Project { .. }),
            "project root cannot be archived",
        )?;
        refs::require(
            entry.folders.windows(2).all(|p| p[0] < p[1])
                && entry.assets.windows(2).all(|p| p[0].id < p[1].id)
                && entry
                    .owners
                    .windows(2)
                    .all(|p| p[0].author.owner < p[1].author.owner),
            "archive canonical records",
        )?;
        for record in &entry.assets {
            refs::require(
                assets.insert(record.id)
                    && catalog
                        .assets
                        .get(&record.id)
                        .or_else(|| catalog.retired_assets.get(&record.id))
                        .is_some_and(|known| {
                            known.id == record.id
                                && known.kind == record.kind
                                && known.created_at == record.created_at
                        }),
                "archive retired owner identity",
            )?;
        }
        let ids: BTreeSet<_> = entry.assets.iter().map(|r| r.id).collect();
        refs::require(
            entry
                .owners
                .iter()
                .map(|o| o.author.owner)
                .collect::<BTreeSet<_>>()
                == ids,
            "archive must preserve every actual author owner",
        )?;
        match &entry.target {
            crate::ProjectEntryRef::Asset { id } => refs::require(
                ids.len() == 1 && ids.contains(id) && entry.folders.is_empty(),
                "asset archive exact target",
            )?,
            crate::ProjectEntryRef::Folder { path } => {
                refs::require(
                    entry.folders.first() == Some(path),
                    "archive complete Folder root",
                )?;
                for folder in entry.folders.iter().skip(1) {
                    let suffix = folder.as_str().strip_prefix(path.as_str());
                    refs::require(
                        suffix.is_some_and(|s| s.starts_with('/')),
                        "archive Folder subtree prefix",
                    )?;
                    let parent = folder
                        .as_str()
                        .rsplit_once('/')
                        .map(|(p, _)| p)
                        .ok_or_else(|| refs::invalid("archive child parent"))?;
                    refs::require(
                        entry
                            .folders
                            .binary_search_by(|p| p.as_str().cmp(parent))
                            .is_ok(),
                        "archive internal Folder parent missing",
                    )?;
                }
                refs::require(
                    entry.assets.iter().all(|a| {
                        a.path
                            .as_str()
                            .strip_prefix(path.as_str())
                            .is_some_and(|s| s.starts_with('/'))
                    }),
                    "archive asset outside deleted Folder",
                )?;
            }
            crate::ProjectEntryRef::Project { .. } => {
                return Err(refs::invalid("project root archive forbidden"));
            }
        }
        for edge in &entry.dependencies {
            refs::require(
                ids.contains(&edge.source) && catalog.assets.contains_key(&edge.target)
                    || ids.contains(&edge.source)
                        && catalog.retired_assets.contains_key(&edge.target),
                "archive dependency identity",
            )?;
            if let Some(pin) = edge.pinned_revision {
                refs::require(
                    catalog
                        .revisions
                        .get(&pin)
                        .is_some_and(|r| r.asset_id == edge.target),
                    "archive exact dependency pin owner",
                )?;
            }
        }

        refs::require(
            entry.entrypoints.values().all(|id| ids.contains(id))
                && entry.owners.iter().all(|o| ids.contains(&o.author.owner)),
            "archive owner membership",
        )?;
        for owner in &entry.owners {
            owner.image.check(catalog.project_id, refs::Role::Image)?;
            refs::require(
                owner.author.revision < u64::MAX
                    && !owner.codec.domain.is_empty()
                    && !owner.codec.canonical_codec.is_empty()
                    && owner.codec.canonical_version > 0
                    && !owner.codec.working_schema.is_empty()
                    && owner.codec.delta_version > 0,
                "archive author metadata",
            )?;
        }
    }
    refs::encode(value, crate::PROJECT_FOLDERS_OBJECT_BYTES, b)?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectResourceArchiveSource {
    Author,
    SelectedSaved,
    Published,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectResourceArchiveCoverage {
    MetadataOnly,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveSourceQuery {
    pub project: db::ProjectId,
    pub expected_revision: ProjectRevision,
    pub expected_cursor: ProjectEditCursor,
    pub source: ProjectResourceArchiveSource,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveEntrySummary {
    pub target: crate::ProjectEntryRef,
    pub folders: Vec<db::AssetPath>,
    pub assets: Vec<crate::ProjectAssetPathRecord>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectResourceArchiveSourceView {
    pub project: db::ProjectId,
    pub revision: ProjectRevision,
    pub cursor: ProjectEditCursor,
    pub source: ProjectResourceArchiveSource,
    pub source_token: db::BlobId,
    pub archive_token: db::BlobId,
    pub entries: Vec<ProjectResourceArchiveEntrySummary>,
    pub coverage: ProjectResourceArchiveCoverage,
    pub read_only: bool,
    pub author_dirty_vs_selected: bool,
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub fn authorize_resource_archive_asset_views(
        &self,
        principal: &PrincipalContext,
        project: db::ProjectId,
        assets: &[db::AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), crate::ProjectSessionPortError> {
        use crate::{ProjectSessionErrorCode as C, ProjectSessionPortError as E};
        let fail = |c, m| E::new(c, "authorize resource archive asset views", m);
        if project != self.state.catalog.project_id {
            return Err(fail(
                C::InvalidTarget,
                "archive authorization project changed",
            ));
        }
        if expected_revision != self.revision {
            return Err(fail(
                C::RevisionConflict,
                "archive authorization revision changed",
            ));
        }
        if self.recovery_required {
            return Err(fail(
                C::RecoveryRequired,
                "archive authority requires recovery",
            ));
        }
        if assets.len() > 2048 {
            return Err(fail(C::BudgetExceeded, "archive authorization owner bound"));
        }
        let unique: BTreeSet<_> = assets.iter().copied().collect();
        if (unique.len() + 1)
            .checked_mul(self.state.catalog.policies.rules().count())
            .is_none_or(|n| n > 4 * 1024 * 1024)
        {
            return Err(fail(
                C::BudgetExceeded,
                "archive authorization policy budget",
            ));
        }
        bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024).map_err(|e| {
            E::from_command("authorize resource archive asset views", e.code, e.message)
        })?;
        self.authorize(principal, "project.view").map_err(|e| {
            E::from_command("authorize resource archive asset views", e.code, e.message)
        })?;
        for id in unique {
            if !self.state.catalog.assets.contains_key(&id)
                && !self.state.catalog.retired_assets.contains_key(&id)
            {
                return Err(fail(C::NotFound, "archive owner is unknown"));
            }
            self.authorize_requirement(
                principal,
                &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", id),
            )
            .map_err(|e| {
                E::from_command("authorize resource archive asset views", e.code, e.message)
            })?;
        }
        Ok(())
    }
    pub async fn query_project_resource_archive_source(
        &self,
        principal: &PrincipalContext,
        query: &ProjectResourceArchiveSourceQuery,
    ) -> Result<ProjectResourceArchiveSourceView, ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        refs::require(
            query.project == self.state.catalog.project_id,
            "archive query project",
        )?;
        if query.expected_revision != self.revision || query.expected_cursor != self.edit_cursor() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "archive query source changed",
            ));
        }
        self.read_authority_receipt()
            .await
            .map_err(|e| refs::invalid(e.to_string()))?;
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("resource archive authority absent"))?;
        let mut b = refs::Budget::cold();
        let reference = match query.source {
            ProjectResourceArchiveSource::Author => runtime.archive.clone(),
            ProjectResourceArchiveSource::SelectedSaved => runtime.selected_archive.clone(),
            ProjectResourceArchiveSource::Published => {
                let p: refs::PublishedCommit = refs::read_mixed(
                    &self.storage,
                    &runtime.pending,
                    &runtime.head.head.root_view.published_commit,
                    runtime.project,
                    refs::Role::PublishedCommit,
                    &mut b,
                )
                .await?;
                p.archive
            }
        };
        let value: refs::ResourceArchive = refs::read_mixed(
            &self.storage,
            &runtime.pending,
            &reference,
            runtime.project,
            refs::Role::ResourceArchive,
            &mut b,
        )
        .await?;
        validate_archive_metadata(&value, &self.state.catalog, &mut b)?;
        let assets: Vec<_> = value
            .entries
            .iter()
            .flat_map(|e| e.assets.iter().map(|a| a.id))
            .collect();
        self.authorize_resource_archive_asset_views(
            principal,
            query.project,
            &assets,
            query.expected_revision,
        )
        .map_err(|e| ProjectCommandError::new(ProjectErrorCode::PermissionDenied, e.to_string()))?;
        let entries: Vec<_> = value
            .entries
            .into_iter()
            .map(|e| ProjectResourceArchiveEntrySummary {
                target: e.target,
                folders: e.folders,
                assets: e
                    .assets
                    .into_iter()
                    .map(|a| crate::ProjectAssetPathRecord {
                        asset: a.id,
                        path: a.path,
                        display_name: a.display_name,
                    })
                    .collect(),
            })
            .collect();
        let bytes = refs::encode(&entries, crate::PROJECT_FOLDERS_QUERY_MAX_BYTES, &mut b)?;
        b.work(bytes.len() as u64)?;
        let view = ProjectResourceArchiveSourceView {
            project: query.project,
            revision: self.revision,
            cursor: self.edit_cursor(),
            source: query.source,
            source_token: db::BlobId::for_bytes(&bytes),
            archive_token: reference.digest,
            entries,
            coverage: ProjectResourceArchiveCoverage::MetadataOnly,
            read_only: query.source != ProjectResourceArchiveSource::Author
                || self.access_mode != ProjectAccessMode::Writable,
            author_dirty_vs_selected: runtime.archive != runtime.selected_archive,
        };
        refs::encode(&view, crate::PROJECT_FOLDERS_QUERY_MAX_BYTES, &mut b)?;
        self.read_authority_receipt()
            .await
            .map_err(|e| refs::invalid(e.to_string()))?;
        Ok(view)
    }
}
