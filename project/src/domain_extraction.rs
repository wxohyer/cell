//! Domain-owned extraction data. The Project allocator chooses identities;
//! the adapter returns candidates, never writes a second resource itself.
use crate::{ProjectDomainAssetReference, ProjectRevision};
use cell_semantics::{SemanticDiff, SemanticRef};
use db::{AssetId, AssetKind, AssetRevisionId, ProjectId};
use std::collections::BTreeMap;

pub struct ProjectDomainExtractionContext {
    pub project: ProjectId,
    pub owner: AssetId,
    pub new_asset: AssetId,
    pub new_revision: AssetRevisionId,
    pub expected_project_revision: ProjectRevision,
    pub expected_owner_revision: u64,
    pub pin_new_reference: bool,
}

pub struct ProjectDomainExtractionInput<'a> {
    pub current: &'a [u8],
    pub saved: Option<&'a [u8]>,
    pub request: &'a cell_semantics::SemanticActionRequest,
}

/// One new artifact; auxiliary blobs and arbitrary asset mutations are not
/// part of this author-document extraction contract.
pub struct ProjectDomainArtifact {
    pub asset: AssetId,
    pub kind: AssetKind,
    pub domain: String,
    pub current: Vec<u8>,
    pub saved: Option<Vec<u8>>,
}

pub struct ProjectDomainExtraction {
    pub owner_current: Vec<u8>,
    pub owner_saved: Option<Vec<u8>>,
    pub owner_diff: SemanticDiff,
    pub owner_reverse_diff: SemanticDiff,
    pub artifact: ProjectDomainArtifact,
    pub references: Vec<ProjectDomainAssetReference>,
    pub semantic_mapping: BTreeMap<SemanticRef, SemanticRef>,
}
