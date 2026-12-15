//! Project and semantic adapter for single-root Prefab definitions.
use crate::SceneProjectAdapter;
use cell_3d::document::{PrefabDocument, PrefabDocumentError, PrefabImportDraft};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode,
};
use cell_semantics::*;
use db::{AssetId, AssetKind};

/// Canonical author references retain the entity portion of component identity.
pub fn prefab_entity_ref(asset: AssetId, entity: cell_3d::document::SceneEntityId) -> SemanticRef {
    let mut reference = crate::entity_ref(asset, entity);
    translate_ref(&mut reference, "scene", "prefab").expect("canonical Scene entity reference");
    reference
}
pub fn prefab_component_ref(
    asset: AssetId,
    entity: cell_3d::document::SceneEntityId,
    component: cell_3d::document::SceneComponentId,
) -> SemanticRef {
    let mut reference = crate::component_ref(asset, entity, component);
    translate_ref(&mut reference, "scene", "prefab").expect("canonical Scene component reference");
    reference
}

#[derive(Default)]
pub struct PrefabProjectAdapter {
    pub(crate) environment: blueprint_editor::BlueprintDefinitionEnvironment,
}
impl PrefabProjectAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn encode(&self, prefab: &PrefabDocument) -> Result<Vec<u8>, ProjectCommandError> {
        prefab.validate().map_err(prefab_error)?;
        serde_json::to_vec_pretty(prefab).map_err(invalid)
    }
    pub fn decode(&self, bytes: &[u8]) -> Result<PrefabDocument, ProjectCommandError> {
        let prefab: PrefabDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        prefab.validate().map_err(prefab_error)?;
        Ok(prefab)
    }
    fn snapshot(
        &self,
        asset: AssetId,
        prefab: &PrefabDocument,
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.snapshot_with_source(asset, prefab, revision, None)
    }
    pub(crate) fn snapshot_with_source(
        &self,
        asset: AssetId,
        prefab: &PrefabDocument,
        revision: u64,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let adapter = SceneProjectAdapter::new();
        let mut snapshot = adapter.query_snapshot_for_owner_with_source(
            asset,
            &prefab.scene,
            revision,
            true,
            resolved,
        )?;
        snapshot.domain = "cell.prefab".parse().unwrap();
        for node in &mut snapshot.nodes {
            let is_root_entity = node.reference == crate::entity_ref(asset, prefab.root);
            let is_document = node.reference.kind.as_str() == "scene.document";
            translate_ref(&mut node.reference, "scene", "prefab")?;
            node.kind = translate_name(&node.kind, "scene", "prefab");
            node.properties = std::mem::take(&mut node.properties)
                .into_iter()
                .map(|(name, mut property)| {
                    translate_value(&mut property.value, "scene", "prefab")?;
                    Ok((translate_name(&name, "scene", "prefab"), property))
                })
                .collect::<Result<_, ProjectCommandError>>()?;
            for relation in &mut node.relations {
                translate_ref(&mut relation.source, "scene", "prefab")?;
                translate_ref(&mut relation.target, "scene", "prefab")?;
            }
            node.affordances.retain(|action| {
                action.operation.as_str() != "scene.prefab_instantiate"
                    && !(is_document
                        && matches!(
                            action.operation.as_str(),
                            "scene.entity_create"
                                | "scene.light_create"
                                | "scene.area_light_create"
                                | "scene.camera_create"
                                | "scene.controlled_camera_create"
                                | "scene.parametric_mesh_create"
                                | "scene.curve_create"
                                | "scene.camera_main_set"
                                | "scene.audio_source_create"
                                | "scene.audio_listener_main_set"
                                | "scene.entities_delete"
                                | "scene.entities_clone"
                                | "scene.entities_reparent"
                                | "scene.entities_active_set"
                                | "scene.fragment_paste"
                        ))
                    && !(is_root_entity
                        && matches!(
                            action.operation.as_str(),
                            "scene.entity_delete"
                                | "scene.entity_clone"
                                | "scene.entity_reparent"
                                | "scene.entity_reorder"
                        ))
            });
            for action in &mut node.affordances {
                translate_action(action, "scene", "prefab");
            }
            if let Some(origin) = &mut node.origin {
                origin.source_kind = translate_name(&origin.source_kind, "scene", "prefab");
                if let Some(path) = &mut origin.path {
                    *path = path.replacen("scene/", "prefab/", 1);
                }
            }
            if is_document {
                node.description = Some("Single-root Prefab Definition".into());
            }
        }
        snapshot.canonicalize();
        Ok(snapshot)
    }

    pub(crate) fn apply_action_to_prefab(
        &self,
        asset: AssetId,
        before: &PrefabDocument,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(PrefabDocument, cell_semantics::SemanticDiff, cell_semantics::SemanticDiff), ProjectCommandError> {
        let descriptors = Default::default();
        cell_project::validate_domain_request(&self.operation_schema()?, request)?;
        let source = crate::attachment::resolved_source(&before.scene, &descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let before_snapshot = self.snapshot_with_source(asset, before, revision, resolved)?;
        let target = before_snapshot
            .nodes
            .iter()
            .find(|node| node.reference == request.target)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::InvalidTarget,
                    "Prefab target does not belong to this definition",
                )
            })?;
        if !target
            .affordances
            .iter()
            .any(|action| action.operation == request.operation)
        {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "operation is unavailable on this Prefab target; the definition root cannot be removed or moved",
            ));
        }
        let mut translated = request.clone();
        translated.operation = translate_name(&translated.operation, "prefab", "scene");
        translate_ref(&mut translated.target, "prefab", "scene")?;
        translated.arguments = translated
            .arguments
            .into_iter()
            .map(|(name, mut value)| {
                translate_value(&mut value, "prefab", "scene")?;
                Ok((translate_name(&name, "prefab", "scene"), value))
            })
            .collect::<Result<_, ProjectCommandError>>()?;
        let adapter = SceneProjectAdapter::new();
        let mut after = before.clone();
        if translated.operation.as_str() == "behavior.source_set" {
            let applied =
                blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                    asset.into_raw(),
                    revision,
                    after.scene.attachment.as_ref(),
                    &translated,
                    &descriptors,
                    &crate::behavior::SceneBehaviorHost {
                        asset: Some(asset),
                        scene: &after.scene,
                        is_prefab: true,
                    },
                    crate::behavior::project_reference,
                )?;
            after.scene.attachment = applied.attachment;
        } else {
            adapter.edit_document_for_owner_with_sources(
                asset,
                &mut after.scene,
                revision,
                &translated,
                true,
                &descriptors,
            )?;
        }
        after.validate().map_err(prefab_error)?;
        let next_source = crate::attachment::resolved_source(&after.scene, &descriptors)?;
        let after_snapshot = self.snapshot_with_source(
            asset,
            &after,
            revision
                .checked_add(1)
                .ok_or_else(|| error(ProjectErrorCode::InvalidRequest, "revision exhausted"))?,
            crate::attachment::borrowed_source(next_source.as_ref()),
        )?;
        let diff = diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?;
        let reverse_diff =
            diff_complete_snapshots(&after_snapshot, &before_snapshot).map_err(invalid)?;
        Ok((after, diff, reverse_diff))
    }
}

impl ProjectDomainAdapter for PrefabProjectAdapter {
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
        crate::document_pages::prefab_schema(self)
    }

    fn encode_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<cell_project::ProjectDocumentPages, ProjectCommandError> {
        crate::document_pages::encode_prefab(self, asset, kind, bytes)
    }

    fn open_document_pages(
        &self,
        asset: AssetId,
        kind: &AssetKind,
        pages: &cell_project::ProjectDocumentPages,
    ) -> Result<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>, ProjectCommandError>
    {
        crate::document_pages::open_prefab(self, asset, kind, pages)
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
            || crate::document_pages::prepare_prefab(self, asset, revision, source, pages, request);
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
            canonical_codec: "cell.prefab",
            canonical_version: 1,
            working_schema: crate::blueprint_incremental::PREFAB_EMBEDDED_BLUEPRINT_SCHEMA,
            delta_version: 1,
            operations: crate::blueprint_incremental::spatial_working::PREFAB_OPERATIONS,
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
        crate::blueprint_incremental::spatial_working::canonical(true, bytes)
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
        if schema != crate::blueprint_incremental::PREFAB_EMBEDDED_BLUEPRINT_SCHEMA {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "persistent working schema differs",
            ));
        }
        if crate::blueprint_incremental::spatial_working::is_delta(delta) {
            crate::blueprint_incremental::spatial_working::validate_persisted(asset, true, delta)?;
        } else {
            blueprint_editor::validate_persisted_blueprint_delta(asset, delta)?;
        }
        Ok(())
    }

    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        crate::blueprint_incremental::spatial_working::allowed(true, request.operation.as_str())
            || request.operation.as_str() == "blueprint.library_error_mode"
            || blueprint_editor::function_library::is_context_request(request)
    }
    fn supports_byte_noop_action(&self, request: &SemanticActionRequest) -> bool {
        crate::blueprint_incremental::spatial_working::allowed(true, request.operation.as_str())
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(crate::blueprint_incremental::PREFAB_EMBEDDED_BLUEPRINT_SCHEMA)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        crate::blueprint_incremental::open_prefab(asset, bytes, self.decode(bytes)?)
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
        let scene = self.decode(bytes)?.scene;
        let a = crate::material_bindings::validate(&scene, descriptors)?;
        let b = crate::effect_bindings::validate(asset, &scene, true, descriptors)?;

        let attachment = crate::attachment::validate_resolved(asset, &scene, true, descriptors)?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            a, b, attachment,
        ]))
    }

    fn domain(&self) -> SemanticName {
        "cell.prefab".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Prefab
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if *context.kind != AssetKind::Prefab || !context.blobs.is_empty() {
            return Err(invalid("Prefab candidate kind or blob manifest"));
        }
        let draft = PrefabImportDraft::decode(bytes).map_err(invalid)?;
        let bindings = context
            .bindings
            .iter()
            .map(|(slot, identity)| {
                (
                    slot.clone(),
                    cell_3d::asset::AssetRef {
                        asset: identity.asset,
                        revision: identity.revision,
                    },
                )
            })
            .collect();
        let prefab = draft
            .resolve(context.identity.asset, &bindings)
            .map_err(invalid)?;
        self.encode(&prefab)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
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

        schema.domain = self.domain();
        schema.operations.retain(|op| {
            !matches!(
                op.action.operation.as_str(),
                "scene.prefab_instantiate"
                    | "scene.camera_main_set"
                    | "scene.audio_listener_main_set"
            )
        });
        for op in &mut schema.operations {
            op.target_kinds = op
                .target_kinds
                .iter()
                .filter(|kind| kind.as_str() != "scene.document")
                .map(|kind| translate_name(kind, "scene", "prefab"))
                .collect();
            translate_action(&mut op.action, "scene", "prefab");
        }
        Ok(schema)
    }
    fn action_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        request: &SemanticActionRequest,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let document = self.decode(bytes)?;
        let scene = &document.scene;

        let current = self.query_source_requirements(asset, bytes, descriptors)?;
        let requested =
            blueprint_editor::attachment_authoring::requested_attachment_source_requirements(
                request,
                descriptors,
                &crate::behavior::SceneBehaviorHost {
                    asset: Some(asset),
                    scene,
                    is_prefab: true,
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
        let prefab = self.decode(bytes)?;
        let scene = &prefab.scene;

        crate::attachment::validate_resolved(asset, scene, true, descriptors)
    }
    fn query_snapshot_with_sources(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        let scene = &prefab.scene;
        let source = crate::attachment::resolved_source(scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let mut snapshot = self.snapshot_with_source(asset, &prefab, revision, resolved)?;
        crate::attachment::enrich_query(&mut snapshot, project, asset, scene, source.as_ref());
        Ok(snapshot)
    }
    fn prepare_extraction(
        &self,
        context: &cell_project::ProjectDomainExtractionContext,
        input: cell_project::ProjectDomainExtractionInput<'_>,
        _descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainExtraction, ProjectCommandError> {
        let mut prefab = self.decode(input.current)?;
        let before = self.snapshot(context.owner, &prefab, context.expected_owner_revision)?;
        let library = crate::attachment::extract(context, input.request, &mut prefab.scene, true)?;
        let after = self.snapshot_with_source(
            context.owner,
            &prefab,
            context
                .expected_owner_revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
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
            self.encode(&prefab)?,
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

    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(crate::discovery::referenced_assets(
            &self.decode(bytes)?.scene,
        ))
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = PrefabDocument::new(asset, "Prefab");
        prefab.scene.attachment = Some(crate::behavior::initial_attachment(asset));
        self.encode(&prefab)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        crate::behavior::validate_host(None, &prefab.scene, true)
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
        cell_project::validate_domain_request(&self.operation_schema()?, request)?;
        let before = self.decode(bytes)?;
        let source = crate::attachment::resolved_source(&before.scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let before_snapshot = self.snapshot_with_source(asset, &before, revision, resolved)?;
        let target = before_snapshot
            .nodes
            .iter()
            .find(|node| node.reference == request.target)
            .ok_or_else(|| {
                error(
                    ProjectErrorCode::InvalidTarget,
                    "Prefab target does not belong to this definition",
                )
            })?;
        if !target
            .affordances
            .iter()
            .any(|action| action.operation == request.operation)
        {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "operation is unavailable on this Prefab target; the definition root cannot be removed or moved",
            ));
        }
        let mut translated = request.clone();
        translated.operation = translate_name(&translated.operation, "prefab", "scene");
        translate_ref(&mut translated.target, "prefab", "scene")?;
        translated.arguments = translated
            .arguments
            .into_iter()
            .map(|(name, mut value)| {
                translate_value(&mut value, "prefab", "scene")?;
                Ok((translate_name(&name, "prefab", "scene"), value))
            })
            .collect::<Result<_, ProjectCommandError>>()?;
        let adapter = SceneProjectAdapter::new();
        let mut after = before;
        if translated.operation.as_str() == "behavior.source_set" {
            let applied =
                blueprint_editor::attachment_authoring::apply_attachment_request_with_sources(
                    asset.into_raw(),
                    revision,
                    after.scene.attachment.as_ref(),
                    &translated,
                    descriptors,
                    &crate::behavior::SceneBehaviorHost {
                        asset: Some(asset),
                        scene: &after.scene,
                        is_prefab: true,
                    },
                    crate::behavior::project_reference,
                )?;
            after.scene.attachment = applied.attachment;
        } else {
            adapter.edit_document_for_owner_with_sources(
                asset,
                &mut after.scene,
                revision,
                &translated,
                true,
                descriptors,
            )?;
        }
        after.validate().map_err(prefab_error)?;
        let next_source = crate::attachment::resolved_source(&after.scene, descriptors)?;
        let after_snapshot = self.snapshot_with_source(
            asset,
            &after,
            revision
                .checked_add(1)
                .ok_or_else(|| invalid("revision exhausted"))?,
            crate::attachment::borrowed_source(next_source.as_ref()),
        )?;
        Ok(ProjectDomainApplyResult {
            bytes: self.encode(&after)?,
            diff: diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?,
            reverse_diff: diff_complete_snapshots(&after_snapshot, &before_snapshot)
                .map_err(invalid)?,
        })
    }

    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        prefab.scene = adapter.decode(&adapter.duplicate_with_identity_map(
            source,
            destination,
            &adapter.encode(&prefab.scene)?,
            identities,
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
    }

    fn duplicate_document_with_sources(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
        sources: &cell_project::ProjectDomainDescriptors,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        prefab.scene = adapter.decode(&adapter.duplicate_with_identity_sources(
            source,
            destination,
            &adapter.encode(&prefab.scene)?,
            identities,
            Some(sources),
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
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
            return Err(invalid("Prefab package cannot include opaque blobs"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|r| !identities.assets.contains_key(&r.asset))
        {
            return Err(invalid("package missing referenced asset"));
        }
        self.duplicate_document_with_sources(
            source,
            context.identity.asset,
            bytes,
            identities,
            sources,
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
            return Err(invalid("Prefab packages do not contain opaque data blocks"));
        }
        if self
            .referenced_assets(bytes)?
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("resource package is missing a referenced asset"));
        }
        self.duplicate_document_with_identities(source, context.identity.asset, bytes, identities)
    }
}
pub(crate) fn normalize_prefab_entity_node(
    node: &mut SemanticNode,
) -> Result<(), ProjectCommandError> {
    node.kind = translate_name(&node.kind, "prefab", "scene");
    translate_ref(&mut node.reference, "prefab", "scene")?;
    for relation in &mut node.relations {
        translate_ref(&mut relation.source, "prefab", "scene")?;
        translate_ref(&mut relation.target, "prefab", "scene")?;
    }
    Ok(())
}
pub(crate) fn scene_request_to_prefab(
    request: &mut SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    request.operation = translate_name(&request.operation, "scene", "prefab");
    translate_ref(&mut request.target, "scene", "prefab")?;
    request.arguments = std::mem::take(&mut request.arguments)
        .into_iter()
        .map(|(key, mut value)| {
            translate_value(&mut value, "scene", "prefab")?;
            Ok((translate_name(&key, "scene", "prefab"), value))
        })
        .collect::<Result<_, ProjectCommandError>>()?;
    Ok(())
}
fn translate_name(name: &SemanticName, from: &str, to: &str) -> SemanticName {
    name.as_str()
        .strip_prefix(&format!("{from}."))
        .map(|suffix| {
            format!("{to}.{suffix}")
                .parse()
                .expect("translated semantic name")
        })
        .unwrap_or_else(|| name.clone())
}
fn translate_ref(
    reference: &mut SemanticRef,
    from: &str,
    to: &str,
) -> Result<(), ProjectCommandError> {
    let SemanticIdentity::DocumentPath { path, .. } = &mut reference.identity else {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "Prefab author reference must be a document path",
        ));
    };
    // Embedded Blueprint identities belong to this outer asset and have their own
    // canonical namespace; only the host Scene/Prefab paths are translated.
    if (reference.kind.as_str() == "behavior.owner" && path.as_str() == "behavior")
        || ((reference.kind.as_str().starts_with("blueprint.")
            || reference.kind.as_str().starts_with("behavior."))
            && path.as_str().starts_with("behavior/"))
    {
        return Ok(());
    }
    let suffix = path
        .as_str()
        .strip_prefix(&format!("{from}/"))
        .ok_or_else(|| {
            error(
                ProjectErrorCode::InvalidTarget,
                "reference has the wrong domain path",
            )
        })?;
    *path = SemanticPath::new(format!("{to}/{suffix}")).map_err(invalid)?;
    reference.kind = translate_name(&reference.kind, from, to);
    Ok(())
}
fn translate_value(
    value: &mut SemanticValue,
    from: &str,
    to: &str,
) -> Result<(), ProjectCommandError> {
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        match value {
            SemanticValue::Reference(reference) => translate_ref(reference, from, to)?,
            SemanticValue::List(values) => pending.extend(values),
            SemanticValue::Object(values) => pending.extend(values.values_mut()),
            _ => {}
        }
    }
    Ok(())
}
fn translate_action(action: &mut SemanticActionDescriptor, from: &str, to: &str) {
    action.operation = translate_name(&action.operation, from, to);
    action.label = action.operation.to_string();
    for parameter in &mut action.parameters {
        parameter.name = translate_name(&parameter.name, from, to);
        parameter.label = parameter.name.to_string();
    }
}
fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn invalid(error: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}

fn prefab_error(error_value: PrefabDocumentError) -> ProjectCommandError {
    let code = match error_value {
        PrefabDocumentError::UnsupportedFormat | PrefabDocumentError::NestedPrefabUnsupported => {
            ProjectErrorCode::Unsupported
        }
        PrefabDocumentError::InvalidRoot
        | PrefabDocumentError::InvalidMainCamera
        | PrefabDocumentError::InvalidMainAudioListener
        | PrefabDocumentError::Scene(_) => ProjectErrorCode::InvalidRequest,
    };
    error(code, &error_value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::document::{SceneComponentKind, SceneDocumentError, SceneValue};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use std::collections::BTreeMap;

    #[test]
    fn author_json_reencodes_compact_prefab_without_semantic_or_identity_changes() {
        let mut ids = SequenceIdGenerator::new(95);
        let asset = ids.generate();
        let adapter = PrefabProjectAdapter::new();
        let mut prefab = PrefabDocument::new(asset, "可读预制体");
        let child = prefab
            .scene
            .create_entity(&mut ids, Some(prefab.root), "按钮")
            .unwrap();
        prefab
            .scene
            .add_component(
                &mut ids,
                child,
                SceneComponentKind::Custom {
                    type_name: "Example".into(),
                    properties: BTreeMap::from([("owner".into(), SceneValue::Entity(prefab.root))]),
                },
            )
            .unwrap();
        let compact = serde_json::to_vec(&prefab).unwrap();
        let decoded = adapter.decode(&compact).unwrap();
        let pretty = adapter.encode(&decoded).unwrap();
        let reopened = adapter.decode(&pretty).unwrap();
        assert_eq!(decoded, prefab);
        assert_eq!(reopened, prefab);
        assert_eq!(adapter.encode(&reopened).unwrap(), pretty);
        assert!(
            std::str::from_utf8(&pretty)
                .unwrap()
                .starts_with("{\n  \"schema_id\": \"cell.prefab\",")
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&compact).unwrap(),
            serde_json::from_slice::<serde_json::Value>(&pretty).unwrap(),
        );
        let before = adapter.snapshot(asset, &decoded, 0).unwrap();
        let after = adapter.snapshot(asset, &reopened, 0).unwrap();
        assert!(
            diff_complete_snapshots(&before, &after)
                .unwrap()
                .changes
                .is_empty()
        );

        let action = SemanticActionRequest {
            request_id: ids.generate(),
            target: prefab_entity_ref(asset, child),
            operation: "prefab.entity_rename".parse().unwrap(),
            arguments: BTreeMap::from([(
                "prefab.name".parse().unwrap(),
                SemanticValue::Text("重命名按钮".into()),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let applied = adapter.apply_action(asset, &compact, 0, &action).unwrap();
        let mut expected = prefab;
        expected.scene.entities.get_mut(&child).unwrap().name = "重命名按钮".into();
        assert_eq!(adapter.decode(&applied.bytes).unwrap(), expected);
        assert!(
            std::str::from_utf8(&applied.bytes)
                .unwrap()
                .starts_with("{\n  ")
        );
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
    }

    #[test]
    fn document_error_mapping_preserves_project_error_codes() {
        for (document_error, expected) in [
            (
                PrefabDocumentError::UnsupportedFormat,
                ProjectErrorCode::Unsupported,
            ),
            (
                PrefabDocumentError::NestedPrefabUnsupported,
                ProjectErrorCode::Unsupported,
            ),
            (
                PrefabDocumentError::InvalidRoot,
                ProjectErrorCode::InvalidRequest,
            ),
            (
                PrefabDocumentError::Scene(SceneDocumentError::InvalidHierarchy),
                ProjectErrorCode::InvalidRequest,
            ),
        ] {
            assert_eq!(prefab_error(document_error).code, expected);
        }
    }
}
