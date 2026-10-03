//! Project and semantic adapter for single-root Prefab definitions.
use crate::SceneProjectAdapter;
use cell_3d::document::{PrefabDocument, PrefabDocumentError, PrefabImportDraft};
use cell_project::{
    ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode,
};
use cell_semantics::*;
use db::{AssetId, AssetKind};
use std::collections::BTreeMap;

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
    main_events: bool,
    event_outputs: bool,
    light_camera: bool,
    parametric: bool,
    runtime: bool,
    effects: bool,
    gaussian: bool,
    behavior: bool,
    public_interfaces: bool,
    reuse: bool,
}
impl PrefabProjectAdapter {
    /// Explicit Scene/Prefab v9 and project epoch16 authoring.
    pub fn parametric_authoring() -> Self {
        let mut adapter = Self::light_camera_authoring();
        adapter.parametric = true;
        adapter
    }

    pub fn light_camera_authoring() -> Self {
        let mut adapter = Self::event_output_authoring();
        adapter.light_camera = true;
        adapter
    }
    /// Opt in to the event data-output writer barrier; existing documents convert only by command.
    pub fn event_output_authoring() -> Self {
        let mut adapter = Self::main_event_authoring();
        adapter.event_outputs = true;
        adapter
    }

    /// Explicit epoch-12 creation and conversion support; legacy constructors remain compatible.
    pub fn main_event_authoring() -> Self {
        let mut adapter = Self::reuse_authoring();
        adapter.main_events = true;
        adapter
    }

    /// Opt into schema 6 author behavior; existing adapters retain their migration targets.
    /// Explicit Scene/Prefab 7 authoring. Older images retain their own codec until migration.
    pub fn reuse_authoring() -> Self {
        Self {
            reuse: true,
            ..Self::public_interface_authoring()
        }
    }
    pub fn public_interface_authoring() -> Self {
        Self {
            public_interfaces: true,
            ..Self::new_behavior()
        }
    }
    pub fn new_behavior() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: true,
            behavior: true,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }

    pub fn new() -> Self {
        Self {
            runtime: false,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_effects() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_runtime() -> Self {
        Self {
            runtime: true,
            effects: false,
            gaussian: false,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
    }
    pub fn new_gaussian() -> Self {
        Self {
            runtime: true,
            effects: true,
            gaussian: true,
            behavior: false,
            public_interfaces: false,
            reuse: false,
            main_events: false,
            event_outputs: false,
            light_camera: false,
            parametric: false,
        }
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
    fn snapshot_with_source(
        &self,
        asset: AssetId,
        prefab: &PrefabDocument,
        revision: u64,
        resolved: Option<blueprint_editor::attachment_authoring::ResolvedAttachmentDefinition<'_>>,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let adapter = if self.main_events {
            SceneProjectAdapter::main_event_authoring()
        } else if self.behavior {
            SceneProjectAdapter::new_behavior()
        } else {
            SceneProjectAdapter::new()
        };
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
                                | "scene.parametric_mesh_create"
                                | "scene.curve_create"
                                | "scene.camera_main_set"
                                | "scene.entities_delete"
                                | "scene.entities_clone"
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
}
impl ProjectDomainAdapter for PrefabProjectAdapter {
    fn minimum_project_epoch(&self) -> u32 {
        if self.parametric {
            return 16;
        }
        if self.light_camera {
            return 15;
        }
        if self.event_outputs {
            return 13;
        }
        if self.main_events {
            return 12;
        }
        if self.reuse {
            11
        } else if self.public_interfaces {
            10
        } else if self.behavior {
            9
        } else if self.gaussian {
            7
        } else if self.effects {
            7
        } else if self.runtime {
            6
        } else {
            2
        }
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
        let behavior = if let Some(behavior) = &scene.behavior {
            blueprint_editor::public_interface::validate_interface_imports(
                behavior,
                descriptors,
                |r| cell_project::ProjectDomainAssetReference {
                    asset: r.asset,
                    pinned_revision: r.revision,
                    expected_kind: Some(r.kind.clone()),
                },
            )?
        } else {
            cell_project::ProjectDomainRelationCheck::Complete
        };
        let attachment = crate::attachment::validate_resolved(asset, &scene, true, descriptors)?;
        Ok(blueprint_editor::public_interface::merge_relation_checks([
            a, b, behavior, attachment,
        ]))
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        let scene = &prefab.scene;
        Ok(match prefab.schema_version {
            1 => 2,
            2 => 5,
            3 => 6,
            4 => 7,
            5 => 7,
            6 => scene
                .behavior
                .as_ref()
                .map(|behavior| blueprint_editor::required_behavior_epoch(&behavior.definition))
                .unwrap_or(8),
            7 => scene
                .attachment
                .as_ref()
                .and_then(|a| a.inline_definition())
                .map(blueprint_editor::required_behavior_epoch)
                .unwrap_or(11)
                .max(11),
            cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION => 15,
            cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION => 16,
            _ => unreachable!("validated schema"),
        })
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<cell_project::ProjectDomainMigration>, ProjectCommandError> {
        let before = self.decode(bytes)?;
        let Some(after) = (if self.parametric {
            before.migrate_parametric()
        } else if self.reuse {
            before.migrate_reuse(crate::behavior::migration_slot(asset, &before.scene))
        } else if self.behavior {
            before.migrate_behavior()
        } else if self.gaussian {
            before.migrate_gaussian()
        } else if self.effects {
            before.migrate_effects()
        } else if self.runtime {
            before.migrate_runtime()
        } else {
            before.migrate_material_bindings()
        })
        .map_err(prefab_error)?
        else {
            return Ok(None);
        };
        Ok(Some(cell_project::ProjectDomainMigration {
            from_schema: before.schema_version,
            to_schema: after.schema_version,
            bytes: self.encode(&after)?,
            identity_map: crate::material_bindings::identity_map(&before.scene),
        }))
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
        if !self.behavior {
            schema.operations.retain(|operation| {
                !operation.action.operation.as_str().starts_with("behavior.")
                    && !operation
                        .action
                        .operation
                        .as_str()
                        .starts_with("blueprint.")
            });
        }
        schema.domain = self.domain();
        schema.operations.retain(|op| {
            !matches!(
                op.action.operation.as_str(),
                "scene.prefab_instantiate" | "scene.camera_main_set"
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
        if scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION {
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
        } else {
            Ok(cell_project::ProjectDomainRelationCheck::Complete)
        }
    }
    fn query_source_requirements(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &cell_project::ProjectDomainDescriptors,
    ) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
        let prefab = self.decode(bytes)?;
        let scene = &prefab.scene;
        if let Some(behavior) = &scene.behavior {
            return blueprint_editor::public_interface::validate_interface_imports(
                behavior,
                descriptors,
                crate::behavior::project_reference,
            );
        }
        crate::attachment::validate_resolved(asset, &scene, true, descriptors)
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
        let source = crate::attachment::resolved_source(&scene, descriptors)?;
        let resolved = crate::attachment::borrowed_source(source.as_ref());
        let mut snapshot = self.snapshot_with_source(asset, &prefab, revision, resolved)?;
        crate::attachment::enrich_query(&mut snapshot, project, asset, &scene, source.as_ref());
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
        let mut snapshot = self.query_snapshot(asset, bytes, revision)?;
        if let Some(behavior) = self.decode(bytes)?.scene.behavior {
            blueprint_editor::public_interface::enrich_public_interface_query(
                &mut snapshot,
                project.into_raw(),
                asset.into_raw(),
                &behavior.definition,
            );
        }
        Ok(snapshot)
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self.snapshot(asset, &self.decode(bytes)?, revision)?;
        blueprint_editor::behavior::prune_behavior_snapshot_for_query(&mut snapshot);
        Ok(snapshot)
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
        if self.reuse {
            prefab = prefab
                .migrate_reuse(crate::behavior::migration_slot(asset, &prefab.scene))
                .map_err(prefab_error)?
                .unwrap();
        } else if self.behavior {
            prefab = prefab.migrate_behavior().map_err(prefab_error)?.unwrap();
        }
        if self.light_camera {
            prefab.schema_version = cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
            prefab.scene.schema_version = cell_3d::document::SCENE_LIGHT_CAMERA_SCHEMA_VERSION;
        }
        if self.parametric {
            prefab.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
            prefab.scene.schema_version = cell_3d::document::SCENE_PARAMETRIC_SCHEMA_VERSION;
        }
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
        let adapter = if self.main_events {
            SceneProjectAdapter::main_event_authoring()
        } else if self.behavior {
            SceneProjectAdapter::new_behavior()
        } else {
            SceneProjectAdapter::new()
        };
        let mut after = before;
        if translated.operation.as_str() == "behavior.source_set"
            && after.scene.schema_version >= cell_3d::document::SCENE_REUSE_SCHEMA_VERSION
        {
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
            adapter.edit_document_for_owner_with_source(
                asset,
                &mut after.scene,
                revision,
                &translated,
                true,
                resolved,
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
    fn duplicate_document(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        prefab.scene = adapter.decode(&adapter.duplicate_document(
            source,
            destination,
            &adapter.encode(&prefab.scene)?,
            assets,
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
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
        let adapter = SceneProjectAdapter::reuse_authoring();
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

    fn prepare_package_document(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &cell_project::ImportDocumentContext<'_>,
        identities: &BTreeMap<AssetId, cell_project::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !context.blobs.is_empty() {
            return Err(invalid("Prefab packages do not contain opaque data blocks"));
        }
        let mut prefab = self.decode(bytes)?;
        let adapter = SceneProjectAdapter::new();
        let assets = identities
            .iter()
            .map(|(old, new)| (*old, new.asset))
            .collect();
        prefab.scene = adapter.decode(&adapter.duplicate_with_revisions(
            source,
            context.identity.asset,
            &adapter.encode(&prefab.scene)?,
            &assets,
            Some(identities),
        )?)?;
        prefab.root = prefab.scene.roots[0];
        self.encode(&prefab)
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
        | PrefabDocumentError::Scene(_) => ProjectErrorCode::InvalidRequest,
    };
    error(code, &error_value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::document::{SceneComponentKind, SceneDocumentError, SceneValue};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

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
                .starts_with("{\n  \"format\": \"cell.prefab\",")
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
