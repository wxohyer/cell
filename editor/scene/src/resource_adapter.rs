//! Project integration for canonical static 3D resource descriptions.

use cell_3d::asset::{
    AssetDocument, AssetError, AssetRef, MAX_ANIMATION_DESCRIPTOR_BYTES, MAX_DESCRIPTOR_BYTES,
    ResourceImportDraft,
};
use cell_project::{
    ImportDocumentContext, ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind};

#[path = "resource_discovery.rs"]
mod discovery;
#[path = "material_actions.rs"]
mod material_actions;
pub use material_actions::{MaterialDefinitionEdit, MaterialTextureBindingEdit};

#[derive(Default)]
pub struct ThreeDResourceAdapter;

impl ThreeDResourceAdapter {
    /// Stable raw no-change diagnostic, mapped to no plan by the shared bridge.
    pub const MATERIAL_NO_CHANGE_MESSAGE: &'static str = material_actions::NO_CHANGE;

    pub fn new() -> Self {
        Self
    }

    /// Stable author target; neither a preview index nor a saved revision identity.
    pub fn material_root_ref(asset: AssetId) -> cell_semantics::SemanticRef {
        material_actions::root_ref(asset)
    }

    /// Prepare against the caller's existing authorized session and frozen baseline.
    /// A validated no-change request has no plan and cannot create author history.
    #[allow(clippy::too_many_arguments)]
    pub async fn prepare_material_action(
        port: &dyn cell_project::ProjectSessionPort,
        project: db::ProjectId,
        asset: AssetId,
        expected_project_revision: cell_project::ProjectRevision,
        request: SemanticActionRequest,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<cell_project::ProjectPreparedCommand>, cell_project::ProjectSessionPortError>
    {
        material_actions::prepare(
            port,
            project,
            asset,
            expected_project_revision,
            request,
            label,
            context,
        )
        .await
    }

    fn decode_kind(
        bytes: &[u8],
        expected: &AssetKind,
    ) -> Result<AssetDocument, ProjectCommandError> {
        let document = AssetDocument::decode(bytes).map_err(asset_error)?;
        if document.kind() != *expected {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "3D resource description does not match its asset kind",
            ));
        }
        Ok(document)
    }
}

// Imported descriptors are immutable full images. Blob payloads stay in the
// resource store and are never folded into the document's working budget.
const RESOURCE_SCHEMA: &str = "cell.resource3d.descriptor";
struct ResourceRoot {
    bytes: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
}

impl cell_project::ProjectDomainWorkingState for ResourceRoot {
    fn schema(&self) -> &str {
        RESOURCE_SCHEMA
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes.clone()
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<cell_project::ProjectDomainDeltaResult>, ProjectCommandError> {
        Ok(None)
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        Err(unsupported(
            "resource descriptors do not accept incremental history",
        ))
    }
}

impl ProjectDomainAdapter for ThreeDResourceAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }
    fn supports_document_pages_for_kind(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Material
    }
    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        if *kind != AssetKind::Material {
            return Err(unsupported("only Material has a paged editor"));
        }
        let canonical = self.canonical_image_bytes(asset, bytes)?;
        Ok(cell_project::ProjectDocumentPages {
            groups: vec![cell_project::ProjectDocumentPageGroup {
                role: 1,
                first: [0; 16],
                last: [0; 16],
                chunks: std::sync::Arc::from([canonical]),
            }],
        })
    }
    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        if *kind != AssetKind::Material {
            return Err(unsupported("only Material has a paged editor"));
        }
        let [group] = pages.groups.as_slice() else {
            return Err(invalid("material document expects one page group"));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(invalid("material page group shape mismatch"));
        }
        self.open_working_state(asset, &group.chunks[0])?
            .ok_or_else(|| invalid("material working state unavailable"))
    }
    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<cell_project::ProjectDocumentPageEdit, ProjectCommandError> {
        let [group] = pages.groups.as_slice() else {
            return Err(invalid("material document expects one page group"));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(invalid("material page group shape mismatch"));
        }
        let applied = self.apply_action(asset, &group.chunks[0], revision, request)?;
        let changed = applied.bytes != group.chunks[0];
        let candidate = if changed {
            self.open_working_state(asset, &applied.bytes)?
                .ok_or_else(|| invalid("material working state unavailable"))?
        } else {
            std::sync::Arc::clone(source)
        };
        let replacement = changed.then(|| {
            (
                0,
                cell_project::ProjectDocumentPageGroup {
                    role: 1,
                    first: [0; 16],
                    last: [0; 16],
                    chunks: std::sync::Arc::from([applied.bytes]),
                },
            )
        });
        Ok(cell_project::ProjectDocumentPageEdit {
            candidate,
            result: cell_project::ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            },
            replacement,
        })
    }
    fn prepare_document_resource_page_changes(
        &self,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        let current = source.encode();
        let applied =
            self.apply_action_with_sources(context.asset(), &current, revision, request, sources)?;
        let candidate = self
            .open_working_state(context.asset(), &applied.bytes)?
            .ok_or_else(|| invalid("material working state unavailable"))?;
        let after =
            self.encode_document_pages(context.asset(), &AssetKind::Material, &applied.bytes)?;
        let splices = cell_project::ProjectDocumentPageSplice::between(pages, after);
        Ok(cell_project::ProjectDocumentPageChanges {
            candidate,
            result: cell_project::ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            },
            splices,
        })
    }
    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: RESOURCE_SCHEMA,
            canonical_version: 1,
            working_schema: RESOURCE_SCHEMA,
            delta_version: 1,
            operations: &[],
            max_body_bytes: MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
            max_delta_bytes: MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
            max_paired_diff_bytes: 2 * MAX_ANIMATION_DESCRIPTOR_BYTES as u64,
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(RESOURCE_SCHEMA)
    }
    fn supports_incremental_action(&self, _: &SemanticActionRequest) -> bool {
        // Material edits still require source-aware, full-document validation.
        false
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        AssetDocument::decode(bytes)
            .and_then(|doc| doc.encode())
            .map_err(asset_error)
    }
    fn canonical_document_size_upper_bound(
        &self,
        source: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        budget.reserve(source.len() as u64, 0, 0)?;
        Ok(Some(MAX_ANIMATION_DESCRIPTOR_BYTES))
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        let bytes = self.canonical_image_bytes(asset, bytes)?;
        let references = self.referenced_assets(&bytes)?;
        Ok(Some(std::sync::Arc::new(ResourceRoot {
            bytes,
            references,
        })))
    }

    fn requires_local_identity_allocation(&self, request: &SemanticActionRequest) -> bool {
        material_actions::allocates_identity(request)
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        material_actions::source_requirements(asset, bytes, request, descriptors)
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validates_relations_for_kind(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Material
    }
    fn validate_relations(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        material_actions::relations(bytes, descriptors)
    }
    fn domain(&self) -> SemanticName {
        "cell.resource3d".parse().expect("built-in resource domain")
    }

    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        Ok(material_actions::schema())
    }
    fn query_snapshot_with_project(
        &self,
        _project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        material_actions::snapshot(asset, bytes, revision)
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(
            kind,
            AssetKind::Model | AssetKind::Material | AssetKind::Texture | AssetKind::Animation
        )
    }

    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let descriptor_budget = if *context.kind == AssetKind::Animation {
            MAX_ANIMATION_DESCRIPTOR_BYTES
        } else {
            MAX_DESCRIPTOR_BYTES
        };
        if bytes.len() > descriptor_budget {
            return Err(asset_error(AssetError::Budget));
        }
        #[derive(serde::Deserialize)]
        struct Header {
            schema_id: String,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|e| asset_error(e.into()))?;
        let bindings = context
            .bindings
            .iter()
            .map(|(slot, r)| {
                (
                    slot.clone(),
                    AssetRef {
                        asset: r.asset,
                        revision: r.revision,
                    },
                )
            })
            .collect();
        let document = if header.schema_id == "cell.resource_import" {
            ResourceImportDraft::decode(bytes)
                .and_then(|draft| draft.resolve(&bindings))
                .map_err(asset_error)?
        } else {
            let mut document = Self::decode_kind(bytes, context.kind)?;
            for (slot, reference) in &bindings {
                document.bind(slot, *reference).map_err(asset_error)?;
            }
            document
        };
        if document.kind() != *context.kind {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "3D draft kind does not match candidate",
            ));
        }
        document
            .validate_blob_manifest(context.blobs)
            .map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        Self::decode_kind(document, kind)?
            .validate_blob(role, bytes)
            .map_err(asset_error)
    }

    fn validate_resolved_import_manifest(
        &self,
        kind: &AssetKind,
        document: &[u8],
        blobs: &[db::BlobReference],
    ) -> Result<(), ProjectCommandError> {
        Self::decode_kind(document, kind)?
            .validate_blob_manifest(blobs)
            .map_err(asset_error)
    }

    fn supports_preserved_blob_commit(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Model)
    }

    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(AssetDocument::decode(bytes)
            .map_err(asset_error)?
            .references()
            .into_iter()
            .map(|(reference, kind)| ProjectDomainAssetReference {
                asset: reference.asset,
                expected_kind: Some(kind),
                pinned_revision: reference.revision,
            })
            .collect())
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Err(unsupported(
            "3D resources require a complete candidate graph import",
        ))
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        material_actions::apply(asset, bytes, revision, request)
    }
    fn apply_action_with_context(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
        context: &cell_project::ProjectDomainActionContext<'_>,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        material_actions::apply_with_context(asset, bytes, revision, request, descriptors, context)
    }

    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = AssetDocument::decode(bytes).map_err(asset_error)?;
        crate::package_remap::asset_document_exact_resources(&mut document, identities)?;
        document.encode().map_err(asset_error)
    }

    fn prepare_package_document_with_identities(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = Self::decode_kind(bytes, context.kind)?;
        if document
            .references()
            .iter()
            .any(|(reference, _)| !identities.assets.contains_key(&reference.asset))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "resource package is missing a referenced asset",
            ));
        }
        crate::package_remap::asset_document_exact_resources(&mut document, identities)?;
        document
            .validate_blob_manifest(context.blobs)
            .map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        AssetDocument::decode(bytes)
            .map(|_| ())
            .map_err(asset_error)
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }

    fn validate_content_only_commit(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        let document = Self::decode_kind(bytes, kind)?;
        if !document.blobs().is_empty() {
            return Err(unsupported(
                "3D resources with data blocks require a complete candidate graph import",
            ));
        }
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn asset_error(error: AssetError) -> ProjectCommandError {
    let code = match &error {
        AssetError::Unsupported => ProjectErrorCode::Unsupported,
        AssetError::Budget => ProjectErrorCode::BudgetExceeded,
        AssetError::Invalid(_) | AssetError::Json(_) => ProjectErrorCode::InvalidRequest,
    };
    ProjectCommandError::new(code, error.to_string())
}
