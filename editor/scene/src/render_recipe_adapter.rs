//! Stable recipe author contract, composed into the caller's existing ProjectSession.
use cell_3d::{
    asset::{AssetData, AssetDocument, AssetError, PixelFormat, PixelOrigin},
    render_recipe::*,
};
use cell_project::*;
use cell_semantics::*;
use db::{AssetId, AssetKind};

#[path = "render_recipe_actions.rs"]
mod actions;
#[path = "recipe_working.rs"]
mod working;

#[derive(Default)]
pub struct RenderRecipeProjectAdapter;
pub fn render_recipe_asset_kind() -> AssetKind {
    AssetKind::Custom(RENDER_RECIPE_SCHEMA.into())
}
pub fn render_recipe_root_ref(asset: AssetId) -> SemanticRef {
    actions::root_ref(asset)
}
pub(super) fn invalid(e: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, e.to_string())
}
pub(super) fn recipe_error(e: AssetError) -> ProjectCommandError {
    let code = match e {
        AssetError::Budget => ProjectErrorCode::BudgetExceeded,
        AssetError::Unsupported => ProjectErrorCode::Unsupported,
        _ => ProjectErrorCode::InvalidRequest,
    };
    ProjectCommandError::new(code, e.to_string())
}
impl RenderRecipeProjectAdapter {
    pub const NO_CHANGE_MESSAGE: &'static str = actions::NO_CHANGE;
    pub fn new() -> Self {
        Self
    }
    pub fn decode(&self, bytes: &[u8]) -> Result<RenderRecipeAsset, ProjectCommandError> {
        RenderRecipeAsset::decode(bytes).map_err(recipe_error)
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn prepare_render_recipe_action(
        port: &dyn ProjectSessionPort,
        project: db::ProjectId,
        asset: AssetId,
        expected_project_revision: ProjectRevision,
        request: SemanticActionRequest,
        label: String,
        context: cell_storage::OperationContext,
    ) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
        actions::prepare(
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
}
fn refs(document: &RenderRecipeAsset) -> Vec<ProjectDomainAssetReference> {
    document
        .references()
        .into_iter()
        .map(|(r, kind)| ProjectDomainAssetReference {
            asset: r.asset,
            expected_kind: Some(kind),
            pinned_revision: r.revision,
        })
        .collect()
}
fn relations(
    document: &RenderRecipeAsset,
    descriptors: &ProjectDomainDescriptors,
) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
    let mut missing = vec![];
    for (r, kind) in document.references() {
        let Some(d) = descriptors.get(r.asset, r.revision) else {
            missing.push(ProjectDomainAssetReference {
                asset: r.asset,
                expected_kind: Some(kind),
                pinned_revision: r.revision,
            });
            continue;
        };
        if d.asset != r.asset || r.revision.is_some_and(|rev| rev != d.revision) || d.kind != kind {
            return Err(invalid("render recipe dependency identity/kind mismatch"));
        }
        let body = AssetDocument::decode(&d.bytes).map_err(recipe_error)?;
        if body.kind() != kind {
            return Err(invalid("render recipe dependency descriptor kind mismatch"));
        }
        // Pixel nonnegative/finite proof and render budgets belong to the
        // authorized environment loader, not descriptor-only author I/O.
        if let AssetData::Texture(texture) = body.data
            && (texture.format != PixelFormat::Rgba16Float
                || texture.origin != PixelOrigin::TopLeft)
        {
            return Err(invalid(
                "render recipe environment requires linear RGBA16F TopLeft radiance texture",
            ));
        }
    }
    Ok(if missing.is_empty() {
        ProjectDomainRelationCheck::Complete
    } else {
        ProjectDomainRelationCheck::Require(missing)
    })
}
impl ProjectDomainAdapter for RenderRecipeProjectAdapter {
    fn supports_document_project_creation(&self) -> bool {
        true
    }
    fn encode_document_pages(
        &self,
        _asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<ProjectDocumentPages, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("render recipe kind mismatch"));
        }
        let canonical = self.decode(bytes)?.encode().map_err(recipe_error)?;
        Ok(ProjectDocumentPages {
            groups: vec![ProjectDocumentPageGroup {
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
        pages: &ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("render recipe kind mismatch"));
        }
        let [group] = pages.groups.as_slice() else {
            return Err(invalid("render recipe document expects one page group"));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(invalid("render recipe page group shape mismatch"));
        }
        working::open(asset, &group.chunks[0])
    }
    fn prepare_document_page_edit(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn ProjectDomainWorkingState>,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDocumentPageEdit, ProjectCommandError> {
        let [group] = pages.groups.as_slice() else {
            return Err(invalid("render recipe document expects one page group"));
        };
        if group.role != 1 || group.chunks.len() != 1 {
            return Err(invalid("render recipe page group shape mismatch"));
        }
        let applied = self.apply_action(asset, &group.chunks[0], revision, request)?;
        let changed = applied.bytes != group.chunks[0];
        let candidate = if changed {
            working::open(asset, &applied.bytes)?
        } else {
            std::sync::Arc::clone(source)
        };
        let replacement = changed.then(|| {
            (
                0,
                ProjectDocumentPageGroup {
                    role: 1,
                    first: [0; 16],
                    last: [0; 16],
                    chunks: std::sync::Arc::from([applied.bytes]),
                },
            )
        });
        Ok(ProjectDocumentPageEdit {
            candidate,
            result: ProjectDomainDeltaResult {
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
        source: &std::sync::Arc<dyn ProjectDomainWorkingState>,
        pages: &ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDocumentPageChanges, ProjectCommandError> {
        let current = source.encode();
        let applied =
            self.apply_action_with_sources(context.asset(), &current, revision, request, sources)?;
        let candidate = working::open(context.asset(), &applied.bytes)?;
        let after = self.encode_document_pages(
            context.asset(),
            &render_recipe_asset_kind(),
            &applied.bytes,
        )?;
        let splices = ProjectDocumentPageSplice::between(pages, after);
        Ok(ProjectDocumentPageChanges {
            candidate,
            result: ProjectDomainDeltaResult {
                delta: serde_json::Value::Null,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            },
            splices,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: RENDER_RECIPE_SCHEMA,
            canonical_version: 1,
            working_schema: working::SCHEMA,
            delta_version: 1,
            operations: working::OPERATIONS,
            max_body_bytes: MAX_RENDER_RECIPE_BYTES as u64,
            max_delta_bytes: working::MAX_DELTA as u64,
            max_paired_diff_bytes: working::MAX_DIFF as u64,
        })
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.decode(bytes)?.encode().map_err(recipe_error)
    }
    fn canonical_document_size_upper_bound(
        &self,
        source: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        budget.reserve(source.len() as u64, 0, 0)?;
        Ok(Some(MAX_RENDER_RECIPE_BYTES))
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(16 * 1024)
    }
    fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize> {
        input_len.checked_mul(2)?.checked_add(4096)
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(working::SCHEMA)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<std::sync::Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        working::open(asset, bytes).map(Some)
    }
    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        working::validate_persisted(asset, schema, delta)?;
        Ok(())
    }
    fn supports_incremental_action(&self, request: &SemanticActionRequest) -> bool {
        working::OPERATIONS.contains(&request.operation.as_str())
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        working::OPERATIONS.contains(&request.operation.as_str())
    }
    fn domain(&self) -> SemanticName {
        actions::n(RENDER_RECIPE_SCHEMA)
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == render_recipe_asset_kind()
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(actions::schema())
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        RenderRecipeAsset::new().encode().map_err(recipe_error)
    }
    fn query_snapshot_with_project(
        &self,
        _: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        actions::snapshot(asset, bytes, revision)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(refs(&self.decode(bytes)?))
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        relations(&self.decode(bytes)?, descriptors)
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        relations(&actions::candidate(asset, bytes, request)?, descriptors)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        actions::apply(asset, bytes, revision, request)
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let document = actions::candidate(asset, bytes, request)?;
        if !matches!(
            relations(&document, descriptors)?,
            ProjectDomainRelationCheck::Complete
        ) {
            return Err(invalid("render recipe source reads are incomplete"));
        }
        self.apply_action(asset, bytes, revision, request)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.decode(bytes).map(|_| ())
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !self.supports(context.kind) || !context.blobs.is_empty() || !context.bindings.is_empty()
        {
            return Err(invalid(
                "render recipe import requires its kind and no blob or alias bindings",
            ));
        }
        self.decode(bytes)?.encode().map_err(recipe_error)
    }
    fn validate_content_only_commit(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("render recipe content kind mismatch"));
        }
        self.validate_document(bytes)
    }
    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = self.decode(bytes)?;
        crate::package_remap::render_recipe_exact_resources(&mut document, identities)?;
        document.encode().map_err(recipe_error)
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !self.supports(context.kind) || !context.blobs.is_empty() {
            return Err(invalid(
                "render recipe package requires its kind and no data blocks",
            ));
        }
        let references = self.decode(bytes)?.references();
        if references
            .iter()
            .any(|(r, _)| !identities.assets.contains_key(&r.asset))
        {
            return Err(invalid(
                "render recipe package is missing a referenced asset",
            ));
        }
        // Project's current and historical package paths carry different slot
        // names. Neither is an author alias: each must match the exact mapped
        // identity of the real, typed source/environment reference. Their Model
        // and Texture kinds remain in the rewritten body for Project relations.
        let mapped = references
            .iter()
            .map(|(r, kind)| {
                Ok((
                    r,
                    kind,
                    identities.remap(ImportAssetIdentity {
                        asset: r.asset,
                        revision: r.revision,
                    })?,
                ))
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        let matches = |index: usize,
                       r: &cell_3d::asset::AssetRef,
                       expected: &ImportAssetIdentity,
                       slot: &str,
                       target: &ImportAssetIdentity| {
            (slot == format!("{}:{}", r.asset, r.revision.is_some())
                || slot == format!("source.{index}"))
                && target == expected
        };
        if !context.bindings.is_empty()
            && (context.bindings.len() != mapped.len()
                || context.bindings.iter().any(|(slot, target)| {
                    !mapped
                        .iter()
                        .enumerate()
                        .any(|(index, (r, _, expected))| matches(index, r, expected, slot, target))
                })
                || mapped.iter().enumerate().any(|(index, (r, _, expected))| {
                    context
                        .bindings
                        .iter()
                        .filter(|(slot, target)| matches(index, r, expected, slot, target))
                        .count()
                        != 1
                }))
        {
            return Err(invalid(
                "render recipe package binding is not an exact mapped typed reference",
            ));
        }
        self.duplicate_document_with_identities(source, source, bytes, identities)
    }
}
