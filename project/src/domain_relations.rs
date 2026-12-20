//! Bounded domain relation checks over one frozen candidate Catalog.
//!
//! Adapters interpret relationships; Project only resolves and verifies descriptors.
//! Dependencies always name saved revisions, including while a different draft exists.
//! The caller fixes the Head around this operation and retains the returned object
//! evidence through publication/recovery. A matching in-memory object does not prove
//! the existing CAS object is intact; `verify_stored_objects` provides that separate
//! guard, with its own bounded read budget for the recheck.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use db::{AssetId, AssetKind, AssetRevisionId, BlobId};

use crate::{
    ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode,
};


/// A primary `content` descriptor verified against its exact saved revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDomainDescriptor {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
    pub hash: BlobId,
    pub bytes: Arc<[u8]>,
}

/// Complete confirmed author image from the same candidate state. It is not a
/// saved descriptor and is never presented as an immutable CAS revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectDomainAuthorDescriptor {
    pub project: db::ProjectId,
    pub asset: AssetId,
    pub kind: AssetKind,
    pub document_revision: u64,
    pub saved_revision: Option<AssetRevisionId>,
    pub dirty: bool,
    pub hash: BlobId,
    pub bytes: Arc<[u8]>,
}

/// Read-only descriptor cache. A floating lookup uses the frozen Catalog's current
/// saved revision; loading a historical pin never changes that interpretation.
#[derive(Clone, Debug, Default)]
pub struct ProjectDomainDescriptors {
    project: Option<db::ProjectId>,
    current: BTreeMap<AssetId, AssetRevisionId>,
    saved: BTreeMap<(AssetId, AssetRevisionId), ProjectDomainDescriptor>,
    author: BTreeMap<AssetId, ProjectDomainAuthorDescriptor>,
}

impl ProjectDomainDescriptors {
    /// Called only after the package graph/seal and all source bodies have been
    /// validated. These original identities never become destination identities.
    pub(crate) fn from_verified_package(
        project: db::ProjectId,
        author: Vec<ProjectDomainAuthorDescriptor>,
        saved: Vec<ProjectDomainDescriptor>,
    ) -> Result<Self, ProjectCommandError> {
        let mut result = Self {
            project: Some(project),
            ..Default::default()
        };
        let mut bytes = 0usize;
        for d in saved {
            bytes = bytes.checked_add(d.bytes.len()).ok_or_else(budget_error)?;
            if BlobId::for_bytes(&d.bytes) != d.hash
                || result.saved.insert((d.asset, d.revision), d).is_some()
            {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate or corrupt exact package source",
                ));
            }
        }
        for d in author {
            bytes = bytes.checked_add(d.bytes.len()).ok_or_else(budget_error)?;
            if d.project != project || BlobId::for_bytes(&d.bytes) != d.hash {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "package source project/hash mismatch",
                ));
            }
            if let Some(rev) = d.saved_revision {
                if !result.saved.contains_key(&(d.asset, rev)) {
                    return Err(error(
                        ProjectErrorCode::InvalidRequest,
                        "package author source lacks its exact saved baseline",
                    ));
                }
                result.current.insert(d.asset, rev);
            }
            if result.author.insert(d.asset, d).is_some() {
                return Err(error(
                    ProjectErrorCode::InvalidRequest,
                    "duplicate author package source",
                ));
            }
        }
        if bytes > 64 * 1024 * 1024 || result.saved.len() + result.author.len() > 2048 {
            return Err(budget_error());
        }
        Ok(result)
    }
    #[allow(dead_code)]
    pub(crate) fn asset_ids(&self) -> BTreeSet<AssetId> {
        self.saved
            .keys()
            .map(|(asset, _)| *asset)
            .chain(self.author.keys().copied())
            .collect()
    }
    #[allow(dead_code)]
    pub(crate) fn retained_bytes(&self) -> usize {
        self.saved
            .values()
            .map(|d| d.bytes.len())
            .chain(self.author.values().map(|d| d.bytes.len()))
            .sum()
    }
    /// Query cursors include source provenance, so an unchanged owner's body
    /// cannot keep a cursor alive across changes to its shared definition.
    #[allow(dead_code)]
    pub(crate) fn query_fingerprint(&self) -> Result<BlobId, ProjectCommandError> {
        let saved: Vec<_> = self
            .saved
            .iter()
            .map(|(key, value)| (key, &value.kind, value.hash))
            .collect();
        let author: Vec<_> = self
            .author
            .iter()
            .map(|(key, value)| {
                (
                    key,
                    &value.kind,
                    value.document_revision,
                    value.saved_revision,
                    value.dirty,
                    value.hash,
                )
            })
            .collect();
        let bytes = serde_json::to_vec(&(self.project, &self.current, saved, author))
            .map_err(|cause| error(crate::ProjectErrorCode::InvalidRequest, &cause.to_string()))?;
        Ok(BlobId::for_bytes(&bytes))
    }
    pub fn project(&self) -> Option<db::ProjectId> {
        self.project
    }
    pub fn get_author(&self, asset: AssetId) -> Option<&ProjectDomainAuthorDescriptor> {
        self.author.get(&asset)
    }
    pub fn get(
        &self,
        asset: AssetId,
        pinned_revision: Option<AssetRevisionId>,
    ) -> Option<&ProjectDomainDescriptor> {
        let revision = pinned_revision.or_else(|| self.current.get(&asset).copied())?;
        self.saved.get(&(asset, revision))
    }
}

/// Each `Require` round must make at least one previously unavailable descriptor
/// available. Validators may use several rounds for domain-owned indirect identities.
/// Validation permits at most 32 callbacks, including the callback returning Complete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectDomainRelationCheck {
    Complete,
    Require(Vec<ProjectDomainAssetReference>),
    /// Floating references require confirmed author images. Exact pins continue
    /// to use saved descriptors; a pin cannot silently become a current draft.
    RequireAuthor(Vec<ProjectDomainAssetReference>),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ProjectRelationEvidence {
    pub(crate) objects: BTreeMap<BlobId, u64>,
    pub(crate) assets: BTreeSet<AssetId>,
}

fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}

fn budget_error() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "relation validation exceeds descriptor, byte, request, or round budget",
    )
}
