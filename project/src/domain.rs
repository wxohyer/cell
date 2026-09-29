use cell_semantics::{SemanticActionRequest, SemanticDiff, SemanticName};
use db::{AssetId, AssetKind};

use crate::ProjectCommandError;

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectDomainApplyResult {
    pub bytes: Vec<u8>,
    pub diff: SemanticDiff,
    pub reverse_diff: SemanticDiff,
}

/// A validated author-format conversion. The session owns publication, backup, and history barriers.
#[derive(Clone, Debug)]
pub struct ProjectDomainMigration {
    pub from_schema: u32,
    pub to_schema: u32,
    pub bytes: Vec<u8>,
    pub identity_map: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDomainAssetReference {
    pub asset: AssetId,
    /// None means any active asset; typed built-in slots declare their required kind.
    pub expected_kind: Option<AssetKind>,
    /// Optional exact revision; validation checks ownership as well as asset identity.
    pub pinned_revision: Option<db::AssetRevisionId>,
}

/// Frozen identities for an entire resource copy or portable package import.
/// Saved and unsaved images use the same map. Exact versions are keyed by their
/// original owner as well as revision; missing pins never fall back to latest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectDocumentIdentityMap {
    /// Trusted destination identity for qualified interface imports. Legacy
    /// context-free domain copy cannot guess or rewrite a project identity.
    pub destination_project: Option<db::ProjectId>,
    pub assets: std::collections::BTreeMap<AssetId, AssetId>,
    pub revisions: std::collections::BTreeMap<(AssetId, db::AssetRevisionId), db::AssetRevisionId>,
}

impl ProjectDocumentIdentityMap {
    pub fn remap(
        &self,
        source: crate::ImportAssetIdentity,
    ) -> Result<crate::ImportAssetIdentity, ProjectCommandError> {
        let Some(asset) = self.assets.get(&source.asset) else {
            return Ok(source);
        };
        let revision = source
            .revision
            .map(|revision| {
                self.revisions
                    .get(&(source.asset, revision))
                    .copied()
                    .ok_or_else(|| {
                        ProjectCommandError::new(
                            crate::ProjectErrorCode::Unsupported,
                            "copied asset has no exact mapping for the referenced revision",
                        )
                    })
            })
            .transpose()?;
        Ok(crate::ImportAssetIdentity {
            asset: *asset,
            revision,
        })
    }
}

pub trait ProjectDomainAdapter: Send + Sync {
    /// Request only the authorized source images needed to project a query.
    /// This uses the same exact/current distinction as relation validation.
    fn query_source_requirements(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }

    /// A source change may require a new resource which is absent from the
    /// existing body. Resolve it under the same caller before invoking a reducer.
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        _request: &SemanticActionRequest,
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        self.query_source_requirements(asset, bytes, descriptors)
    }

    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot_with_project(project, asset, bytes, revision)
    }

    /// Exact-version package contract. Existing package adapters keep their old
    /// entry point when there is at most one imported version per source asset.
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &crate::ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        for reference in self.referenced_assets(bytes)? {
            identities.remap(crate::ImportAssetIdentity {
                asset: reference.asset,
                revision: reference.pinned_revision,
            })?;
        }
        let mut assets = std::collections::BTreeMap::new();
        for (source, target) in &identities.assets {
            let mut revisions = identities
                .revisions
                .iter()
                .filter(|((asset, _), _)| asset == source)
                .map(|(_, revision)| *revision);
            let revision = revisions.next();
            if revisions.next().is_some() {
                return Err(ProjectCommandError::new(
                    crate::ProjectErrorCode::Unsupported,
                    "legacy package adapter cannot remap multiple exact source revisions",
                ));
            }
            assets.insert(
                *source,
                crate::ImportAssetIdentity {
                    asset: *target,
                    revision,
                },
            );
        }
        self.prepare_package_document(source, bytes, context, &assets)
    }
    /// Portable bodies and their source closure are verified from the same sealed
    /// package. Destination catalog images never replace a source exact pin.
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &crate::ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
        _sources: &crate::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.prepare_package_document_with_identities(source, bytes, context, identities)
    }
    /// A document owned by this domain accompanies any referenced resource during packaging.
    /// Used for typed ownership records that preserve a resource's associated outputs.
    fn packages_with_referenced_assets(&self, _target_kind: &AssetKind) -> bool {
        false
    }
    /// Copy a portable author document using identities allocated for the entire package.
    /// Domains with pinned versions or auxiliary blocks must override this method.
    fn prepare_package_document(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &crate::ImportDocumentContext<'_>,
        assets: &std::collections::BTreeMap<AssetId, crate::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(ProjectCommandError::new(
                crate::ProjectErrorCode::Unsupported,
                "domain does not support packaged auxiliary blocks",
            ));
        }
        if self.referenced_assets(bytes)?.iter().any(|reference| {
            reference.pinned_revision.is_some() && assets.contains_key(&reference.asset)
        }) {
            return Err(ProjectCommandError::new(
                crate::ProjectErrorCode::Unsupported,
                "domain must implement exact-version package copying",
            ));
        }
        self.duplicate_document(
            source,
            context.identity.asset,
            bytes,
            &assets
                .iter()
                .map(|(source, target)| (*source, target.asset))
                .collect(),
        )
    }
    /// Resolve import-local binding slots into author-format references. No storage writes.
    fn prepare_import_document(
        &self,
        _bytes: &[u8],
        _context: &crate::ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support candidate graph import",
        ))
    }
    /// Validate one already hash-verified data block against its canonical descriptor.
    /// Called for every role, even when the same bytes are shared by several candidates.
    fn validate_import_blob(
        &self,
        _kind: &AssetKind,
        _document: &[u8],
        _role: &str,
        _bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support imported data blocks",
        ))
    }

    fn operation_schema(&self) -> Result<crate::ProjectDomainSchema, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain discovery is not implemented",
        ))
    }
    fn query_snapshot(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain projection is not implemented",
        ))
    }
    /// Query-only enrichment with the actual project identity. The default
    /// preserves legacy domain projections and never fabricates a project for
    /// source interfaces or adds query metadata to the persistent document.
    fn query_snapshot_with_project(
        &self,
        _project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot(asset, bytes, revision)
    }
    fn referenced_assets(
        &self,
        _bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(Default::default())
    }
    /// Opt in to bounded cross-resource validation of saved and author documents.
    /// Existing domains retain their single-document contract until explicitly enabled.
    fn validates_relations(&self) -> bool {
        false
    }
    /// Check domain-owned identities using verified saved descriptors. Return only
    /// the missing reads; repeating an entirely satisfied request is a protocol error.
    /// Project owns I/O, authorization, budgets, and publication of the evidence.
    fn validate_relations(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
    fn minimum_project_epoch(&self) -> u32 {
        2
    }
    /// Per-image requirement, for domains that continue to support older author formats.
    fn minimum_document_epoch(&self, _bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        Ok(self.minimum_project_epoch())
    }
    fn domain(&self) -> SemanticName;
    fn supports(&self, kind: &AssetKind) -> bool;
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError>;
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError>;
    /// The same author reducer with trusted authorized source images. Shared
    /// source declarations must never be read from a frontend or signature cache.
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action(asset, bytes, revision, request)
    }
    /// A pure candidate callback for an atomic author-resource extraction. The
    /// Project allocator and sealed command own publication and history.
    fn prepare_extraction(
        &self,
        _context: &crate::ProjectDomainExtractionContext,
        _input: crate::ProjectDomainExtractionInput<'_>,
        _descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainExtraction, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not support author-resource extraction",
        ))
    }
    /// Copies one image using a deterministic mapping shared by saved and draft images.
    /// References to assets outside `assets` must remain unchanged.
    fn duplicate_document(
        &self,
        _source: AssetId,
        _destination: AssetId,
        _bytes: &[u8],
        _assets: &std::collections::BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            crate::ProjectErrorCode::Unsupported,
            "domain does not implement identity-preserving copy",
        ))
    }
    /// Copies a document with the complete asset and exact-version map.
    /// Legacy asset-only adapters are safe only for unpinned internal references.
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if self.referenced_assets(bytes)?.iter().any(|reference| {
            reference.pinned_revision.is_some() && identities.assets.contains_key(&reference.asset)
        }) {
            return Err(ProjectCommandError::new(
                crate::ProjectErrorCode::Unsupported,
                "domain must implement exact-version document copying",
            ));
        }
        self.duplicate_document(source, destination, bytes, &identities.assets)
    }
    /// Exact saved/confirmed author dependencies resolved with this copy's
    /// principal and source image. This cache is evidence, never a writer.
    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
        _sources: &crate::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_document_with_identities(source, destination, bytes, identities)
    }
    fn migrate_document(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        Ok(None)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError>;
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }
    /// A publication path that creates only the primary `content` role.
    /// Domains with auxiliary data must reject descriptions requiring absent blocks.
    fn validate_content_only_commit(
        &self,
        _kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.validate_commit(bytes)
    }
}
