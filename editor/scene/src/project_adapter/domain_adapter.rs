//! SceneProjectAdapter 的 ProjectDomainAdapter trait 完整实现。

use super::*;

impl ProjectDomainAdapter for SceneProjectAdapter {
    fn prepare_environment(
        &self,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        self.environment.prepare(budget)
    }

    fn supports_document_project_creation(&self) -> bool {
        true
    }

    fn document_operation_schema(
        &self,
    ) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        crate::document_pages::schema(self)
    }

    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        crate::document_pages::encode(self, asset, kind, bytes)
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        crate::document_pages::open(self, asset, kind, pages)
    }

    fn prepare_document_page_changes(
        &self,
        asset: AssetId,
        revision: u64,
        source: &std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>,
        pages: &cell_project::ProjectDocumentPages,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<cell_project::ProjectDocumentPageChanges, ProjectCommandError> {
        let prepare =
            || crate::document_pages::prepare(self, asset, revision, source, pages, request);
        let operation = request.operation.as_str();
        if operation.starts_with("behavior.") || operation.starts_with("blueprint.") {
            blueprint_editor::behavior::author_identity::with_confirmed_behavior_ids(
                asset, revision, request, context, prepare,
            )
        } else {
            prepare()
        }
    }

    fn supports_independent_working_read(
        &self,
        asset: AssetId,
        root: &dyn cell_project::ProjectDomainWorkingState,
    ) -> bool {
        crate::document_pages::can_query(asset, root)
    }

    fn query_working_page(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        revision: u64,
        root: &dyn cell_project::ProjectDomainWorkingState,
        query: &cell_semantics::SemanticQuery,
        offset: usize,
        limit: usize,
        projection: Option<&cell_project::ProjectDomainProjection>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<(SemanticSnapshot, usize)>, ProjectCommandError> {
        crate::document_pages::query(
            self, project, asset, revision, root, query, offset, limit, projection, budget,
        )
    }

    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: "cell.scene",
            canonical_version: 1,
            working_schema: crate::blueprint_incremental::SCENE_EMBEDDED_BLUEPRINT_SCHEMA,
            delta_version: 1,
            operations: crate::blueprint_incremental::spatial_working::SCENE_OPERATIONS,
            max_body_bytes: crate::blueprint_incremental::spatial_working::MAX_BODY_BYTES as u64,
            max_delta_bytes: 4 * 1024 * 1024,
            max_paired_diff_bytes: 8 * 1024 * 1024,
        })
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        crate::blueprint_incremental::spatial_working::canonical(false, bytes)
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(64 * 1024)
    }
    fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize> {
        input_len.checked_mul(2)?.checked_add(65536)
    }
    fn validate_persisted_delta(
        &self,
        asset: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<(), ProjectCommandError> {
        if schema != crate::blueprint_incremental::SCENE_EMBEDDED_BLUEPRINT_SCHEMA {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "persistent working schema differs",
            ));
        }
        if crate::blueprint_incremental::spatial_working::is_delta(delta) {
            crate::blueprint_incremental::spatial_working::validate_persisted(asset, false, delta)?;
        } else {
            blueprint_editor::validate_persisted_blueprint_delta(asset, delta)?;
        }
        Ok(())
    }

    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        crate::blueprint_incremental::spatial_working::allowed(false, request.operation.as_str())
            || request.operation.as_str() == "blueprint.library_error_mode"
            || blueprint_editor::function_library::is_context_request(request)
    }
    fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool {
        crate::blueprint_incremental::spatial_working::allowed(false, request.operation.as_str())
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::blueprint_incremental::SCENE_EMBEDDED_BLUEPRINT_SCHEMA)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        crate::blueprint_incremental::open_scene(asset, bytes, self.decode(bytes)?)
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        let a = crate::material_bindings::validate(&scene, descriptors)?;
        let b = crate::effect_bindings::validate(asset, &scene, false, descriptors)?;

        let attachment = crate::attachment::validate_resolved(asset, &scene, false, descriptors)?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            a, b, attachment,
        ]))
    }

    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        let mut schema = crate::discovery::schema();
        let attached = blueprint_editor::attachment_authoring::attachment_operation_schema();
        for operation in attached.operations {
            if let Some(existing) = schema
                .operations
                .iter_mut()
                .find(|entry| entry.action.operation == operation.action.operation)
            {
                existing.target_kinds.extend(operation.target_kinds);
            } else {
                schema.operations.push(operation);
            }
        }

        Ok(schema)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(crate::discovery::referenced_assets(&self.decode(bytes)?))
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let scene = &document;

        let current = self.query_source_requirements(asset, bytes, descriptors)?;
        let requested =
            blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
                request,
                descriptors,
                &crate::behavior::SceneBehaviorHost {
                    asset: Some(asset),
                    scene,
                    is_prefab: false,
                },
                crate::behavior::project_reference,
            )?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            current, requested,
        ]))
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let scene = self.decode(bytes)?;

        crate::attachment::validate_resolved(asset, &scene, false, descriptors)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let scene = self.decode(bytes)?;
        let source = crate::attachment::resolved_source(&scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let mut snapshot =
            self.query_snapshot_for_owner_with_source(asset, &scene, revision, false, resolved)?;
        crate::attachment::enrich_query(&mut snapshot, project, asset, &scene, source.as_ref());
        Ok(snapshot)
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        _descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        let mut scene = self.decode(input.current)?;
        let before = self.snapshot_for_owner_with_source(
            context.owner,
            context.expected_owner_revision,
            &scene,
            false,
            None,
        )?;
        let library = crate::attachment::extract(context, input.request, &mut scene, false)?;
        let after = self.snapshot_for_owner_with_source(
            context.owner,
            context
                .expected_owner_revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            &scene,
            false,
            Some(
                blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition {
                    document: context.new_asset.into_raw(),
                    definition: &library.definition,
                },
            ),
        )?;
        crate::attachment::extraction_result(
            context,
            input,
            self.encode(&scene)?,
            &library,
            &before,
            &after,
        )
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.query_snapshot_with_sources(project, asset, bytes, revision, &Default::default())
    }

    fn domain(&self) -> SemanticName {
        name("cell.scene")
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Scene)
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let mut scene = SceneDocument::new("Scene");
        scene.attachment = Some(crate::behavior::initial_attachment(asset));
        self.encode(&scene)
    }

    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.apply_action_with_sources(asset, bytes, revision, request, &Default::default())
    }
    fn apply_action_with_sources(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut scene = self.decode(bytes)?;
        let source = crate::attachment::resolved_source(&scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let before =
            self.snapshot_for_owner_with_source(asset, revision, &scene, false, resolved)?;
        if request.operation.as_str() == "behavior.source_set" {
            let applied =
                blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                    asset.into_raw(),
                    revision,
                    scene.attachment.as_ref(),
                    request,
                    descriptors,
                    &crate::behavior::SceneBehaviorHost {
                        asset: Some(asset),
                        scene: &scene,
                        is_prefab: false,
                    },
                    crate::behavior::project_reference,
                )?;
            scene.attachment = applied.attachment;
        } else {
            self.edit_document_for_owner_with_sources(
                asset,
                &mut scene,
                revision,
                request,
                false,
                descriptors,
            )?;
        }
        let next_source = crate::attachment::resolved_source(&scene, descriptors)?;
        let after = self.snapshot_for_owner_with_source(
            asset,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            &scene,
            false,
            crate::attachment::borrowed_source(next_source.as_ref()),
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&scene)?,
            diff: cell_semantics::diff_complete_snapshots(&before, &after)
                .map_err(adapter_error)?,
            reverse_diff: cell_semantics::diff_complete_snapshots(&after, &before)
                .map_err(adapter_error)?,
        })
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_map(source, destination, bytes, identities)
    }

    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.duplicate_with_identity_sources(source, destination, bytes, identities, Some(sources))
    }
    fn prepare_package_document_with_sources(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Scene package cannot include opaque blobs"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|r| !identities.assets.contains_key(&r.asset))
        {
            return Err(invalid("package missing referenced asset"));
        }
        self.duplicate_with_identity_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            Some(sources),
        )
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Scene packages do not contain opaque data blocks"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("resource package is missing a referenced asset"));
        }
        self.duplicate_with_identity_map(source, context.identity.asset, bytes, identities)
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let scene = self.decode(bytes)?;
        crate::behavior::validate_host(None, &scene, false)
    }
}
