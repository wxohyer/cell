//! In-process evidence of the exact original frozen Saved publication closure.
//! It is neither a wire DTO nor an execution grant, and contains no author bytes.
use super::{FrozenAssetKey, FrozenRunInput, RunReadPolicy};
use crate::input::FrozenBlob;
use cell_project::{
    ProjectDocumentSource, ProjectEditCursor, ProjectRevision, ProjectSessionErrorCode as Code,
    ProjectSessionPort, ProjectSessionPortError,
};
use cell_storage::{OperationContext, StorageError};
use db::{AssetId, AssetKind, AssetPath, BlobId, ProjectId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
struct ExactSource {
    key: FrozenAssetKey,
    kind: AssetKind,
    path: AssetPath,
    blobs: BTreeMap<String, FrozenBlob>,
}

/// Metadata copied from the builder's actual Frozen input, never a new freeze.
/// Private fields and the absence of a decoder prevent fabricating it from IPC.
/// A Host still binds the original Session pointer/generation and must call the
/// freshness checks again before delivery; possession grants no permission.
#[derive(Clone, Debug)]
pub struct PublicationSourceEvidence {
    project: ProjectId,
    revision: ProjectRevision,
    author_cursor: Option<ProjectEditCursor>,
    fingerprint: BlobId,
    assets: Vec<AssetId>,
    resources: Vec<ExactSource>,
}

fn error(code: Code, message: &str) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "verify publication source", message)
}
fn check_context(context: &OperationContext) -> Result<(), ProjectSessionPortError> {
    context.check(0).map_err(|cause| {
        error(
            match cause {
                StorageError::Cancelled => Code::Cancelled,
                StorageError::BudgetExceeded { .. } | StorageError::SizeLimitExceeded { .. } => {
                    Code::BudgetExceeded
                }
                _ => Code::StorageUnavailable,
            },
            "publication source verification cancelled or outside its read budget",
        )
    })
}

impl PublicationSourceEvidence {
    pub(super) fn from_frozen(input: &FrozenRunInput) -> Result<Self, String> {
        if input.policy != RunReadPolicy::SavedPublished || input.assets.is_empty() {
            return Err("publication evidence requires a nonempty SavedPublished closure".into());
        }
        let mut resources = Vec::with_capacity(input.assets.len());
        let mut assets = BTreeSet::new();
        for (key, asset) in &input.assets {
            super::exact_key(input, *key)?;
            if asset.key != *key {
                return Err(
                    "publication evidence resource identity differs from frozen key".into(),
                );
            }
            assets.insert(key.asset);
            resources.push(ExactSource {
                key: *key,
                kind: asset.kind.clone(),
                path: asset.path.clone(),
                blobs: asset.blobs.clone(),
            });
        }
        Ok(Self {
            project: input.project,
            revision: input.project_revision,
            author_cursor: input.author_cursor,
            fingerprint: input.fingerprint,
            assets: assets.into_iter().collect(),
            resources,
        })
    }
    pub fn project(&self) -> ProjectId {
        self.project
    }
    pub fn project_revision(&self) -> ProjectRevision {
        self.revision
    }
    pub fn author_cursor(&self) -> Option<ProjectEditCursor> {
        self.author_cursor
    }
    pub fn assets(&self) -> &[AssetId] {
        &self.assets
    }
    pub fn frozen_fingerprint(&self) -> BlobId {
        self.fingerprint
    }
    pub fn exact_keys(&self) -> impl ExactSizeIterator<Item = FrozenAssetKey> + '_ {
        self.resources.iter().map(|resource| resource.key)
    }

    fn verify_identity(
        &self,
        session: &dyn ProjectSessionPort,
    ) -> Result<(), ProjectSessionPortError> {
        if session.manifest().project_id != self.project {
            return Err(error(
                Code::InvalidTarget,
                "publication belongs to another Project",
            ));
        }
        // Do not use Explorer here: some native projection implementations take
        // a blocking lock. The formal authorization call below checks exact PR
        // under its try-lock, while the cursor reader preserves typed Busy.
        if session.author_cursor()? != self.author_cursor {
            return Err(error(
                Code::RevisionConflict,
                "original publication revision or author cursor changed",
            ));
        }
        Ok(())
    }

    /// Short synchronous final check for the original Host's safe install point.
    /// Permission uses CURRENT policy while existence uses the original Saved root.
    /// Existing dirty state is allowed; a change after freezing is rejected.
    pub fn verify_current(
        &self,
        session: &dyn ProjectSessionPort,
    ) -> Result<(), ProjectSessionPortError> {
        self.verify_identity(session)?;
        if let Some(documents) = session.document_session() {
            documents.authorize_project_view()?;
            let state = documents.state()?;
            if state.publication_uncertain {
                return Err(error(
                    Code::RecoveryRequired,
                    "recover before saved publication",
                ));
            }
            if state.save_in_flight {
                return Err(error(Code::Busy, "saved publication is in flight"));
            }
            if state.author != self.revision.value() {
                return Err(error(
                    Code::RevisionConflict,
                    "original document source changed",
                ));
            }
            for asset in &self.assets {
                documents.authorize_asset_view(*asset)?;
            }
        } else {
            session.authorize_saved_publication_asset_views(
                self.project,
                &self.assets,
                self.revision,
            )?;
        }
        // Authorization providers may yield different metadata/permissions; retain
        // the same exact source after this formal permission observation too.
        self.verify_identity(session)
    }

    /// Fresh saved Head and exact revision/blob inventory through the existing
    /// authoritative Saved snapshot API. This reads no body, compiles nothing and
    /// never rebinds to latest. Invoke after output staging, before final delivery.
    pub async fn verify_saved_head(
        &self,
        session: &dyn ProjectSessionPort,
        context: &OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        check_context(context)?;
        self.verify_current(session)?;
        if let Some(documents) = session.document_session() {
            for resource in &self.resources {
                check_context(context)?;
                let revision = resource.key.pinned.ok_or_else(|| {
                    error(
                        Code::InvalidTarget,
                        "publication evidence has no exact saved revision",
                    )
                })?;
                let asset = documents
                    .read_project_document_metadata(
                        ProjectDocumentSource::Saved,
                        resource.key.asset,
                    )
                    .await?;
                if asset.id != resource.key.asset
                    || asset.kind != resource.kind
                    || asset.path != resource.path
                    || asset.current_revision != Some(revision)
                {
                    return Err(error(
                        Code::RevisionConflict,
                        "original saved document metadata changed",
                    ));
                }
                // Primary content was materialized and hashed from this immutable
                // revision when freezing. Only the separate role index needs a read.
                let roles = documents
                    .document_blob_manifest(
                        self.project,
                        resource.key.asset,
                        revision,
                        self.revision,
                        context.clone(),
                    )
                    .await?;
                if roles.len() + 1 != resource.blobs.len()
                    || roles.iter().any(|blob| {
                        resource.blobs.get(&blob.role).is_none_or(|expected| {
                            expected.hash != blob.blob || expected.bytes != blob.len
                        })
                    })
                {
                    return Err(error(
                        Code::RevisionConflict,
                        "original saved document role inventory changed",
                    ));
                }
            }
            check_context(context)?;
            return self.verify_current(session);
        }
        let saved = session
            .saved_publication_snapshot(self.project, self.revision)
            .await?;
        check_context(context)?;
        if saved.catalog.project_id != self.project {
            return Err(error(
                Code::InvalidTarget,
                "saved publication snapshot belongs to another Project",
            ));
        }
        if saved.project_revision != self.revision {
            return Err(error(
                Code::RevisionConflict,
                "saved publication revision changed",
            ));
        }
        for resource in &self.resources {
            let asset = saved
                .catalog
                .assets
                .get(&resource.key.asset)
                .ok_or_else(|| {
                    error(
                        Code::RevisionConflict,
                        "an original publication asset left the Saved root",
                    )
                })?;
            if asset.kind != resource.kind || asset.path != resource.path {
                return Err(error(
                    Code::RevisionConflict,
                    "original saved source metadata changed",
                ));
            }
            let revision = resource.key.pinned.ok_or_else(|| {
                error(
                    Code::InvalidTarget,
                    "publication evidence has no exact saved revision",
                )
            })?;
            let revision = saved
                .catalog
                .revisions
                .get(&revision)
                .filter(|record| record.asset_id == resource.key.asset)
                .ok_or_else(|| {
                    error(
                        Code::RevisionConflict,
                        "original saved revision identity changed",
                    )
                })?;
            if revision.blobs.len() != resource.blobs.len()
                || revision.blobs.iter().any(|blob| {
                    resource.blobs.get(&blob.role).is_none_or(|expected| {
                        expected.hash != blob.blob || expected.bytes != blob.len
                    })
                })
            {
                return Err(error(
                    Code::RevisionConflict,
                    "original exact saved blob inventory changed",
                ));
            }
        }
        check_context(context)?;
        self.verify_current(session)
    }
}

#[cfg(test)]
#[path = "publication_source_tests.rs"]
mod tests;
