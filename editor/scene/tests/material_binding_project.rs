#![cfg(not(target_arch = "wasm32"))]

//! Project-boundary checks use canonical 3D bytes and production relation adapters.
//! Two test-only replacement actions construct author drafts without adding UI APIs.

use std::{collections::BTreeMap, sync::Arc};

use cell_3d::{asset::*, document::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticName, SemanticRef, SemanticSnapshot,
    SemanticValue, diff_complete_snapshots,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference,
    ResourceCatalog,
};
use scene_editor::{
    PrefabProjectAdapter, SceneProjectAdapter, ThreeDResourceAdapter, scene_root_ref,
};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
fn object_path(hash: BlobId) -> VirtualPath {
    let hex = hash.hex();
    path(&format!(".cell/objects/{}/{hex}", &hex[..2]))
}
fn invalid(error: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
}
fn replacement(request: &SemanticActionRequest) -> Result<Vec<u8>, ProjectCommandError> {
    match request.arguments.get(&name("test.document")) {
        Some(SemanticValue::Text(value)) => Ok(value.as_bytes().to_vec()),
        _ => Err(invalid("test replacement requires document text")),
    }
}

// Only draft construction is synthetic. All interpretation and persistence contracts
// remain delegated to the production Scene adapter, registered exactly once.
#[derive(Default)]
struct EditableScene(SceneProjectAdapter);
impl ProjectDomainAdapter for EditableScene {
    fn domain(&self) -> SemanticName {
        self.0.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.0.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.0.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.0.validate_document(bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.0.referenced_assets(bytes)
    }
    fn validates_relations(&self) -> bool {
        self.0.validates_relations()
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.0.validate_relations(asset, bytes, descriptors)
    }
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        self.0.minimum_document_epoch(bytes)
    }
    fn migrate_document(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        self.0.migrate_document(asset, bytes)
    }
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.0
            .duplicate_document_with_identities(source, destination, bytes, identities)
    }
    fn duplicate_document(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.0
            .duplicate_document(source, destination, bytes, assets)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        self.0.operation_schema()
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.0.query_snapshot(asset, bytes, revision)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation != name("test.replace_scene") {
            return self.0.apply_action(asset, bytes, revision, request);
        }
        if request
            .expected_revision
            .is_some_and(|expected| expected != revision)
        {
            return Err(invalid("stale test draft"));
        }
        let after = replacement(request)?;
        self.0.validate_document(&after)?;
        let before_snapshot = self.0.query_snapshot(asset, bytes, revision)?;
        let after_snapshot = self.0.query_snapshot(asset, &after, revision + 1)?;
        Ok(ProjectDomainApplyResult {
            bytes: after,
            diff: diff_complete_snapshots(&before_snapshot, &after_snapshot).map_err(invalid)?,
            reverse_diff: diff_complete_snapshots(&after_snapshot, &before_snapshot)
                .map_err(invalid)?,
        })
    }
}

#[derive(Default)]
struct EditableResources(ThreeDResourceAdapter);
impl ProjectDomainAdapter for EditableResources {
    fn domain(&self) -> SemanticName {
        self.0.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.0.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.0.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.0.validate_document(bytes)
    }
    fn validate_content_only_commit(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.0.validate_content_only_commit(kind, bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.0.referenced_assets(bytes)
    }
    fn duplicate_document(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.0
            .duplicate_document(source, destination, bytes, assets)
    }
    fn apply_action(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.operation != name("test.replace_model")
            || request
                .expected_revision
                .is_some_and(|expected| expected != revision)
        {
            return Err(invalid("invalid test Model action"));
        }
        let bytes = replacement(request)?;
        if !matches!(
            AssetDocument::decode(&bytes).map_err(invalid)?.data,
            AssetData::Model(_)
        ) {
            return Err(invalid("replacement must be a canonical Model"));
        }
        Ok(ProjectDomainApplyResult {
            bytes,
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

fn register(session: &mut Session) {
    session
        .register_domain_adapter(Arc::new(EditableScene::default()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(EditableResources::default()))
        .unwrap();
}

fn model(slots: &[&str]) -> AssetDocument {
    let document = AssetDocument::new(AssetData::Model(ModelAsset {
        lighting: None,
        skinning: None,
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![],
        nodes: vec![ModelNode {
            id: local("node:root"),
            name: "Root".into(),
            parent: None,
            transform: Transform::default(),
            mesh: None,
        }],
        meshes: vec![],
        material_slots: slots
            .iter()
            .map(|slot| MaterialSlot {
                id: local(slot),
                material: None,
            })
            .collect(),
    }));
    document.encode().unwrap();
    document
}
fn material() -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [1., 0.5, 0.25, 1.],
            metallic: 0.,
            roughness: 0.5,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }))
}
fn renderer(model: AssetId) -> SceneComponentKind {
    SceneComponentKind::MeshRenderer {
        model,
        materials: vec![],
        material_bindings: vec![],
        cast_shadows: true,
        receive_shadows: true,
    }
}
fn mesh_bindings(
    scene: &mut SceneDocument,
    component: SceneComponentId,
) -> &mut Vec<MeshMaterialBinding> {
    let SceneComponentKind::MeshRenderer {
        material_bindings, ..
    } = &mut scene.components.get_mut(&component).unwrap().kind
    else {
        panic!("renderer")
    };
    material_bindings
}
fn instance_bindings(
    scene: &mut SceneDocument,
    component: SceneComponentId,
) -> &mut Vec<PrefabMaterialBinding> {
    let SceneComponentKind::PrefabInstance {
        material_bindings, ..
    } = &mut scene.components.get_mut(&component).unwrap().kind
    else {
        panic!("instance")
    };
    material_bindings
}

#[derive(Clone)]
struct Identities {
    scene: AssetId,
    prefab: AssetId,
    model: AssetId,
    foreign_model: AssetId,
    material: AssetId,
    mesh: SceneComponentId,
    instance: SceneComponentId,
    definition_entity: SceneEntityId,
    definition_component: SceneComponentId,
}
struct Snapshot {
    state: ProjectResourceState,
    revision: ProjectRevision,
    history: ProjectHistoryState,
    head: Vec<u8>,
}
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    identity: Identities,
}
impl Fixture {
    async fn new(dirty_scene: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(34_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let scene_asset = ids.generate();
        let prefab_asset = ids.generate();
        let model_asset = ids.generate();
        let foreign_model = ids.generate();
        let material_asset = ids.generate();
        let mut prefab = PrefabDocument::new(prefab_asset, "Definition");
        let definition_entity = prefab
            .scene
            .create_entity(&mut ids, Some(prefab.root), "Body")
            .unwrap();
        let definition_component = prefab
            .scene
            .add_component(&mut ids, definition_entity, renderer(model_asset))
            .unwrap();
        let mut scene = SceneDocument::new("Saved Scene");
        let entity = scene.create_entity(&mut ids, None, "Author mesh").unwrap();
        let mesh = scene
            .add_component(&mut ids, entity, renderer(model_asset))
            .unwrap();
        let placement = scene
            .instantiate_prefab(&mut ids, None, prefab_asset, "Placement")
            .unwrap();
        let instance = scene.entities[&placement]
            .components
            .iter()
            .copied()
            .find(|id| {
                matches!(
                    scene.components[id].kind,
                    SceneComponentKind::PrefabInstance { .. }
                )
            })
            .unwrap();
        let mut catalog = ResourceCatalog::new(project, "Stable material binding tests");
        for capability in [
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.import",
            "project.resource.create",
            "project.resource.duplicate",
            "project.resource.delete",
            "project.resource.restore",
            "project.resource.reconcile",
            "project.checkpoint",
            "project.migrate",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let storage = MemoryStorage::default();
        let now = chrono::Utc::now();
        for (asset, kind, asset_path, bytes) in [
            (
                scene_asset,
                AssetKind::Scene,
                "Main.scene",
                SceneProjectAdapter::new().encode(&scene).unwrap(),
            ),
            (
                prefab_asset,
                AssetKind::Prefab,
                "Body.prefab",
                PrefabProjectAdapter::new().encode(&prefab).unwrap(),
            ),
            (
                model_asset,
                AssetKind::Model,
                "Body.cellmodel",
                model(&["slot:a", "slot:b"]).encode().unwrap(),
            ),
            (
                foreign_model,
                AssetKind::Model,
                "Foreign.cellmodel",
                model(&["slot:a", "slot:b"]).encode().unwrap(),
            ),
            (
                material_asset,
                AssetKind::Material,
                "Copper.cellmaterial",
                material().encode().unwrap(),
            ),
        ] {
            let revision = ids.generate();
            let hash = BlobId::for_bytes(&bytes);
            storage
                .write_atomic(&object_path(hash), &bytes, &OperationContext::default())
                .unwrap();
            storage
                .write_atomic(
                    &path(&format!("Content/{asset_path}")),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind,
                    path: AssetPath::new(asset_path).unwrap(),
                    display_name: asset_path.into(),
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
            catalog.revisions.insert(
                revision,
                AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: now,
                    message: "canonical saved seed".into(),
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
        }
        // Model removal must be checked through author roots even without an old dependency index.
        assert!(catalog.dependencies.is_empty());
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        if dirty_scene {
            scene.name = "Dirty Scene".into();
            state.working_copies.insert(
                scene_asset,
                ProjectWorkingCopy {
                    domain: "cell.scene".into(),
                    revision: 7,
                    bytes: SceneProjectAdapter::new().encode(&scene).unwrap().into(),
                    dirty: true,
                },
            );
        }
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(35_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        register(&mut session);
        Self {
            session,
            principal,
            ids: SequenceIdGenerator::new(36_000_000),
            identity: Identities {
                scene: scene_asset,
                prefab: prefab_asset,
                model: model_asset,
                foreign_model,
                material: material_asset,
                mesh,
                instance,
                definition_entity,
                definition_component,
            },
        }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            state: self.session.state().clone(),
            revision: self.session.revision(),
            history: self.session.history_state(),
            head: self.head(),
        }
    }
    fn head(&self) -> Vec<u8> {
        self.session
            .storage()
            .read(&path(".cell/HEAD.json"), &OperationContext::default())
            .unwrap()
    }
    fn unchanged(&self, before: &Snapshot) {
        assert_eq!(self.session.state(), &before.state);
        assert_eq!(self.session.revision(), before.revision);
        assert_eq!(self.session.history_state(), before.history);
        assert_eq!(self.head(), before.head);
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "material relation regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn applied(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }
    fn replace_command(
        &mut self,
        asset: AssetId,
        operation: &str,
        bytes: Vec<u8>,
    ) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.ids.generate(),
                target: if asset == self.identity.scene {
                    scene_root_ref(asset)
                } else {
                    SemanticRef::persistent(name("cell.resource3d"), asset.into_raw())
                },
                operation: name(operation),
                arguments: [(
                    name("test.document"),
                    SemanticValue::Text(String::from_utf8(bytes).unwrap()),
                )]
                .into(),
                expected_revision: self
                    .session
                    .state()
                    .working_copies
                    .get(&asset)
                    .map(|copy| copy.revision),
                dry_run: false,
            },
        }
    }
    async fn edit_scene(&mut self, scene: &SceneDocument) {
        let command = self.replace_command(
            self.identity.scene,
            "test.replace_scene",
            SceneProjectAdapter::new().encode(scene).unwrap(),
        );
        self.applied(command).await;
    }
    async fn edit_model(&mut self, slots: &[&str]) {
        let command = self.replace_command(
            self.identity.model,
            "test.replace_model",
            model(slots).encode().unwrap(),
        );
        self.applied(command).await;
    }
    async fn commit(&mut self, asset: AssetId) {
        self.applied(ProjectCommand::CommitWorkingCopy {
            asset,
            message: "saved binding".into(),
        })
        .await;
    }
    fn saved(&self, asset: AssetId) -> Vec<u8> {
        let catalog = &self.session.state().catalog;
        let revision = catalog.assets[&asset].current_revision.unwrap();
        let blob = catalog.revisions[&revision]
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .unwrap();
        self.session
            .storage()
            .read(&object_path(blob.blob), &OperationContext::default())
            .unwrap()
    }
    fn scene(&self) -> SceneDocument {
        let bytes = self
            .session
            .state()
            .working_copies
            .get(&self.identity.scene)
            .map(|copy| copy.bytes.as_ref().clone())
            .unwrap_or_else(|| self.saved(self.identity.scene));
        SceneProjectAdapter::new().decode(&bytes).unwrap()
    }
    async fn migrate(&mut self) {
        let before = self.snapshot();
        let plan = self
            .session
            .prepare_domain_migration(
                self.principal.clone(),
                &[self.identity.scene, self.identity.prefab],
            )
            .await
            .unwrap();
        assert!(plan.needs_migration());
        self.unchanged(&before);
        let result = self.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let head: serde_json::Value = serde_json::from_slice(&self.head()).unwrap();
        assert_eq!(head["schema_version"], 5);
    }
    fn bound_scene(&self, slot: &str, value: Option<AssetRef>) -> SceneDocument {
        let mut scene = self.scene();
        *mesh_bindings(&mut scene, self.identity.mesh) = vec![MeshMaterialBinding {
            model: self.identity.model,
            slot: local(slot),
            material: value,
        }];
        *instance_bindings(&mut scene, self.identity.instance) = vec![PrefabMaterialBinding {
            prefab: self.identity.prefab,
            entity: self.identity.definition_entity,
            component: self.identity.definition_component,
            model: self.identity.model,
            slot: local(slot),
            material: value,
        }];
        scene
    }
    async fn read(&self, asset: AssetId) -> Result<ProjectAuthorDocument, ProjectSessionPortError> {
        self.session
            .read_author_document(
                &self.principal,
                &ProjectAuthorDocumentRequest {
                    project: self.session.state().catalog.project_id,
                    asset,
                    expected_project_revision: self.session.revision(),
                    max_bytes: 256 * 1024,
                },
                &OperationContext::default(),
            )
            .await
    }
    async fn reopen(self) -> Self {
        let Self {
            session,
            principal,
            ids,
            identity,
        } = self;
        let mut session = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(37_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        register(&mut session);
        Self {
            session,
            principal,
            ids,
            identity,
        }
    }
    async fn external(&mut self, asset: AssetId, bytes: &[u8]) -> ProjectCommandResult {
        let relative = format!(
            "Content/{}",
            self.session.state().catalog.assets[&asset].path.as_str()
        );
        self.session
            .storage()
            .write_atomic(&path(&relative), bytes, &OperationContext::default())
            .unwrap();
        let plan = self
            .session
            .prepare_external_changes(self.principal.clone(), std::slice::from_ref(&relative))
            .await
            .unwrap();
        self.session
            .apply_external_changes(
                plan,
                &[(relative, ExternalChangeResolution::AcceptExternal)].into(),
            )
            .await
    }
}

#[test]
fn explicit_migration_preserves_saved_and_dirty_images_and_reopens_at_epoch_five() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        let saved_scene = SceneProjectAdapter::new()
            .decode(&f.saved(f.identity.scene))
            .unwrap();
        let draft_scene = f.scene();
        let saved_prefab = PrefabProjectAdapter::new()
            .decode(&f.saved(f.identity.prefab))
            .unwrap();
        let old_revision = f.session.state().catalog.assets[&f.identity.scene].current_revision;
        f.migrate().await;
        assert_ne!(
            f.session.state().catalog.assets[&f.identity.scene].current_revision,
            old_revision
        );
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&f.saved(f.identity.scene))
                .unwrap(),
            saved_scene.migrate_material_bindings().unwrap().unwrap()
        );
        assert_eq!(
            f.scene(),
            draft_scene.migrate_material_bindings().unwrap().unwrap()
        );
        assert_eq!(
            PrefabProjectAdapter::new()
                .decode(&f.saved(f.identity.prefab))
                .unwrap(),
            saved_prefab.migrate_material_bindings().unwrap().unwrap()
        );
        assert!(f.session.state().working_copies[&f.identity.scene].dirty);
        assert!(!f.session.history_state().can_undo);
        let before = f.snapshot();
        let repeated = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.identity.scene, f.identity.prefab])
            .await
            .unwrap();
        assert!(!repeated.needs_migration());
        assert!(repeated.entries().is_empty());
        f.unchanged(&before);
        let expected = f.read(f.identity.scene).await.unwrap();
        let f = f.reopen().await;
        let before = f.snapshot();
        assert_eq!(f.read(f.identity.scene).await.unwrap(), expected);
        assert_eq!(f.scene().name, "Dirty Scene");
        assert_eq!(
            SceneProjectAdapter::new()
                .decode(&f.saved(f.identity.scene))
                .unwrap()
                .name,
            "Saved Scene"
        );
        f.unchanged(&before);
    });
}

#[test]
fn adapter_snapshots_expose_schema_and_binding_changes_and_keep_pinned_references() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let adapter = SceneProjectAdapter::new();
        let original = f.scene();
        let original_prefab = f.saved(f.identity.prefab);
        let before = adapter
            .query_snapshot(f.identity.scene, &adapter.encode(&original).unwrap(), 1)
            .unwrap();
        f.migrate().await;
        let pin = f.session.state().catalog.assets[&f.identity.material].current_revision;
        let binding = AssetRef {
            asset: f.identity.material,
            revision: pin,
        };
        let scene = f.bound_scene("slot:a", Some(binding));
        let bytes = adapter.encode(&scene).unwrap();
        let after = adapter.query_snapshot(f.identity.scene, &bytes, 2).unwrap();
        let diff = diff_complete_snapshots(&before, &after).unwrap();
        assert!(diff.changes.iter().any(|change| matches!(change, SemanticChange::PropertyChanged { property, before: Some(SemanticValue::Integer(1)), after: Some(SemanticValue::Integer(2)), .. } if property == &name("scene.schema_version"))));
        for component in [f.identity.mesh, f.identity.instance] {
            let target = scene_editor::component_ref(
                f.identity.scene,
                scene.components[&component].entity,
                component,
            );
            // Enabling the new Action also changes node metadata, so the lossless diff carries
            // the entire node, including both old/new records and its new v2 affordance.
            assert!(diff.changes.iter().any(|change| matches!(change, SemanticChange::NodeUpdated { before, after }
                if after.reference == target && before.reference == target
                    && before.properties[&name("scene.record")] != after.properties[&name("scene.record")]
                    && before.affordances != after.affordances)));
        }
        let references = adapter.referenced_assets(&bytes).unwrap();
        assert!(
            references
                .iter()
                .any(|reference| reference.asset == f.identity.material
                    && reference.pinned_revision == pin
                    && reference.expected_kind == Some(AssetKind::Material))
        );
        assert!(
            references
                .iter()
                .any(|reference| reference.asset == f.identity.prefab
                    && reference.expected_kind == Some(AssetKind::Prefab))
        );
        assert_eq!(adapter.minimum_document_epoch(&bytes).unwrap(), 5);
        assert_eq!(
            adapter
                .minimum_document_epoch(&adapter.encode(&original).unwrap())
                .unwrap(),
            2
        );
        let prefab_adapter = PrefabProjectAdapter::new();
        let prefab_before = prefab_adapter
            .query_snapshot(f.identity.prefab, &original_prefab, 1)
            .unwrap();
        let prefab_after = prefab_adapter
            .query_snapshot(f.identity.prefab, &f.saved(f.identity.prefab), 2)
            .unwrap();
        let prefab_diff = diff_complete_snapshots(&prefab_before, &prefab_after).unwrap();
        assert!(prefab_diff.changes.iter().any(|change| matches!(change, SemanticChange::PropertyChanged { property, before: Some(SemanticValue::Integer(1)), after: Some(SemanticValue::Integer(2)), .. } if property == &name("prefab.schema_version"))));
    });
}

#[test]
fn candidate_actions_reject_missing_slots_and_foreign_definition_members_even_for_none() {
    pollster::block_on(async {
        for scenario in [
            "mesh-slot",
            "definition-entity",
            "definition-component",
            "component-owner",
            "definition-model",
            "definition-slot",
        ] {
            let mut f = Fixture::new(false).await;
            f.migrate().await;
            let mut scene = f.bound_scene("slot:a", None);
            match scenario {
                "mesh-slot" => {
                    mesh_bindings(&mut scene, f.identity.mesh)[0].slot = local("slot:missing")
                }
                "definition-entity" => {
                    instance_bindings(&mut scene, f.identity.instance)[0].entity = f.ids.generate()
                }
                "definition-component" => {
                    instance_bindings(&mut scene, f.identity.instance)[0].component =
                        f.ids.generate()
                }
                "component-owner" => {
                    let definition = PrefabProjectAdapter::new()
                        .decode(&f.saved(f.identity.prefab))
                        .unwrap();
                    instance_bindings(&mut scene, f.identity.instance)[0].entity = definition.root;
                }
                "definition-model" => {
                    instance_bindings(&mut scene, f.identity.instance)[0].model =
                        f.identity.foreign_model
                }
                _ => {
                    instance_bindings(&mut scene, f.identity.instance)[0].slot =
                        local("slot:missing")
                }
            }
            // Local IDs are well formed; only the saved descriptor can reject these targets.
            scene.validate().unwrap();
            let bytes = SceneProjectAdapter::new().encode(&scene).unwrap();
            let command = f.replace_command(f.identity.scene, "test.replace_scene", bytes);
            let mut request = f.request(command);
            let before = f.snapshot();
            let error = f
                .session
                .prepare_command(&request)
                .await
                .err()
                .expect(scenario);
            assert_eq!(
                error.code,
                ProjectErrorCode::InvalidTarget,
                "{scenario}: {error:?}"
            );
            f.unchanged(&before);
            for dry_run in [true, false] {
                request.dry_run = dry_run;
                let result = f.session.execute(&request).await;
                assert_eq!(
                    result.status,
                    ProjectCommandStatus::Rejected,
                    "{scenario}: {result:?}"
                );
                assert_eq!(
                    result.diagnostics[0].code,
                    ProjectErrorCode::InvalidTarget,
                    "{scenario}"
                );
                f.unchanged(&before);
            }
        }
    });
}

#[test]
fn saved_model_changes_protect_both_unchanged_saved_scene_and_different_dirty_scene() {
    pollster::block_on(async {
        for surviving in ["slot:a", "slot:b"] {
            let mut f = Fixture::new(false).await;
            f.migrate().await;
            let saved = f.bound_scene("slot:a", None);
            f.edit_scene(&saved).await;
            f.commit(f.identity.scene).await;
            let dirty = f.bound_scene("slot:b", None);
            f.edit_scene(&dirty).await;
            let saved_before = f.saved(f.identity.scene);
            let draft_before = f.session.state().working_copies[&f.identity.scene].clone();
            // A dependency draft may differ: bindings resolve its current saved revision.
            f.edit_model(&[surviving]).await;
            assert_eq!(
                f.read(f.identity.scene).await.unwrap().document,
                draft_before
            );
            let before = f.snapshot();
            let request = f.request(ProjectCommand::CommitWorkingCopy {
                asset: f.identity.model,
                message: "remove a referenced slot".into(),
            });
            let error = f
                .session
                .prepare_command(&request)
                .await
                .err()
                .expect("an unchanged Scene root references the removed slot");
            assert_eq!(
                error.code,
                ProjectErrorCode::InvalidTarget,
                "{surviving}: {error:?}"
            );
            let result = f.session.execute(&request).await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
            f.unchanged(&before);
            assert_eq!(f.saved(f.identity.scene), saved_before);
            assert_eq!(
                f.session.state().working_copies[&f.identity.scene],
                draft_before
            );
            let AssetData::Model(saved_model) = AssetDocument::decode(&f.saved(f.identity.model))
                .unwrap()
                .data
            else {
                panic!()
            };
            assert_eq!(saved_model.material_slots.len(), 2);
            let f = f.reopen().await;
            let before = f.snapshot();
            assert_eq!(
                f.read(f.identity.scene).await.unwrap().document,
                draft_before
            );
            f.unchanged(&before);
        }
    });
}

async fn bind_definition(f: &mut Fixture, value: Option<AssetRef>) {
    let adapter = PrefabProjectAdapter::new();
    let mut definition = adapter.decode(&f.saved(f.identity.prefab)).unwrap();
    *mesh_bindings(&mut definition.scene, f.identity.definition_component) =
        vec![MeshMaterialBinding {
            model: f.identity.model,
            slot: local("slot:a"),
            material: value,
        }];
    let result = f
        .external(f.identity.prefab, &adapter.encode(&definition).unwrap())
        .await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}

fn copied_asset(f: &Fixture, before: &Snapshot, kind: AssetKind) -> AssetId {
    let ids: Vec<_> = f
        .session
        .state()
        .catalog
        .assets
        .values()
        .filter(|asset| asset.kind == kind && !before.state.catalog.assets.contains_key(&asset.id))
        .map(|asset| asset.id)
        .collect();
    assert_eq!(ids.len(), 1);
    ids[0]
}

#[test]
fn four_copy_combinations_anchor_definition_targets_to_the_copied_definition_only() {
    pollster::block_on(async {
        for mode in 0..4 {
            let mut f = Fixture::new(false).await;
            f.migrate().await;
            let value = Some(AssetRef {
                asset: f.identity.material,
                revision: None,
            });
            bind_definition(&mut f, value).await;
            let saved = f.bound_scene("slot:a", value);
            f.edit_scene(&saved).await;
            f.commit(f.identity.scene).await;
            let dirty = f.bound_scene("slot:b", value);
            f.edit_scene(&dirty).await;
            let assets = match mode {
                0 => vec![f.identity.scene],
                1 => vec![f.identity.scene, f.identity.model],
                2 => vec![f.identity.scene, f.identity.prefab, f.identity.model],
                _ => vec![f.identity.prefab],
            };
            let before = f.snapshot();
            let destination = ProjectEntryRef::Project {
                id: before.state.catalog.project_id,
            };
            f.applied(ProjectCommand::DuplicateAssets {
                assets,
                destination,
            })
            .await;
            let expected_model = if matches!(mode, 1 | 2) {
                copied_asset(&f, &before, AssetKind::Model)
            } else {
                f.identity.model
            };
            let definition = if mode >= 2 {
                copied_asset(&f, &before, AssetKind::Prefab)
            } else {
                f.identity.prefab
            };
            let definition_namespace = cell_id::NamespacedIdGenerator::new(*definition.as_raw());
            let definition_entity = if mode >= 2 {
                definition_namespace.derive(format!("entity/{}", f.identity.definition_entity))
            } else {
                f.identity.definition_entity
            };
            let definition_component = if mode >= 2 {
                definition_namespace
                    .derive(format!("component/{}", f.identity.definition_component))
            } else {
                f.identity.definition_component
            };
            if mode < 3 {
                let copied = copied_asset(&f, &before, AssetKind::Scene);
                let namespace = cell_id::NamespacedIdGenerator::new(*copied.as_raw());
                let mesh = namespace.derive(format!("component/{}", f.identity.mesh));
                let instance = namespace.derive(format!("component/{}", f.identity.instance));
                for (bytes, slot) in [
                    (f.saved(copied), "slot:a"),
                    (
                        f.session.state().working_copies[&copied]
                            .bytes
                            .as_ref()
                            .clone(),
                        "slot:b",
                    ),
                ] {
                    let mut scene = SceneProjectAdapter::new().decode(&bytes).unwrap();
                    assert_eq!(
                        mesh_bindings(&mut scene, mesh),
                        &vec![MeshMaterialBinding {
                            model: expected_model,
                            slot: local(slot),
                            material: value
                        }]
                    );
                    let targets = instance_bindings(&mut scene, instance);
                    assert_eq!(
                        targets,
                        &vec![PrefabMaterialBinding {
                            prefab: definition,
                            entity: definition_entity,
                            component: definition_component,
                            // Copying only the Model cannot rewrite the unchanged Definition.
                            model: if mode == 2 {
                                expected_model
                            } else {
                                f.identity.model
                            },
                            slot: local(slot),
                            material: value
                        }]
                    );
                }
                assert!(f.session.state().working_copies[&copied].dirty);
                assert!(f.read(copied).await.is_ok());
            }
            if mode >= 2 {
                let mut copied = PrefabProjectAdapter::new()
                    .decode(&f.saved(definition))
                    .unwrap();
                assert!(copied.scene.entities.contains_key(&definition_entity));
                assert_eq!(
                    mesh_bindings(&mut copied.scene, definition_component),
                    &vec![MeshMaterialBinding {
                        model: expected_model,
                        slot: local("slot:a"),
                        material: value
                    }]
                );
                assert!(f.read(definition).await.is_ok());
            }
            assert_eq!(
                f.saved(f.identity.scene),
                SceneProjectAdapter::new().encode(&saved).unwrap()
            );
            assert_eq!(
                f.session.state().working_copies[&f.identity.scene],
                before.state.working_copies[&f.identity.scene]
            );
            if mode == 2 {
                let copied_state = f.session.state().clone();
                let copied_history = f.session.history_state();
                f.applied(ProjectCommand::Undo).await;
                assert_eq!(
                    f.session.state().catalog.assets,
                    before.state.catalog.assets
                );
                let undone_history = f.session.history_state();
                assert_eq!(undone_history.undo_len + 1, copied_history.undo_len);
                assert_eq!(undone_history.redo_len, copied_history.redo_len + 1);
                assert!(undone_history.can_redo);
                f.applied(ProjectCommand::Redo).await;
                assert_eq!(f.session.history_state(), copied_history);
                let mut redone_state = f.session.state().clone();
                // History replay advances the Catalog's activity time. All identities,
                // revisions, saved content references and draft bytes must match exactly.
                assert!(redone_state.catalog.updated_at >= copied_state.catalog.updated_at);
                redone_state.catalog.updated_at = copied_state.catalog.updated_at;
                assert_eq!(redone_state, copied_state);
            }
        }
    });
}

#[test]
fn copy_preserves_external_material_pins_and_remaps_internal_historical_pins_atomically() {
    pollster::block_on(async {
        for prefab_owner in [false, true] {
            let mut f = Fixture::new(false).await;
            f.migrate().await;
            let value = Some(AssetRef {
                asset: f.identity.material,
                revision: f.session.state().catalog.assets[&f.identity.material].current_revision,
            });
            if prefab_owner {
                bind_definition(&mut f, value).await;
            } else {
                let scene = f.bound_scene("slot:a", value);
                f.edit_scene(&scene).await;
                f.commit(f.identity.scene).await;
            }
            let owner = if prefab_owner {
                f.identity.prefab
            } else {
                f.identity.scene
            };
            // Keep the old material revision addressable while a new current revision exists.
            let mut current_material = material();
            let AssetData::Material(current) = &mut current_material.data else {
                panic!()
            };
            current.double_sided = true;
            let result = f
                .external(f.identity.material, &current_material.encode().unwrap())
                .await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            assert_ne!(
                f.session.state().catalog.assets[&f.identity.material].current_revision,
                value.unwrap().revision
            );
            assert!(f.read(owner).await.is_ok());
            let kind = if prefab_owner {
                AssetKind::Prefab
            } else {
                AssetKind::Scene
            };
            let before = f.snapshot();
            let destination = ProjectEntryRef::Project {
                id: before.state.catalog.project_id,
            };
            f.applied(ProjectCommand::DuplicateAssets {
                assets: vec![owner],
                destination: destination.clone(),
            })
            .await;
            let copied = copied_asset(&f, &before, kind);
            let refs = if prefab_owner {
                PrefabProjectAdapter::new()
                    .referenced_assets(&f.saved(copied))
                    .unwrap()
            } else {
                SceneProjectAdapter::new()
                    .referenced_assets(&f.saved(copied))
                    .unwrap()
            };
            assert!(
                refs.iter()
                    .any(|reference| reference.asset == f.identity.material
                        && reference.pinned_revision == value.unwrap().revision)
            );
            let before = f.snapshot();
            let request = f.request(ProjectCommand::DuplicateAssets {
                assets: vec![owner, f.identity.material],
                destination,
            });
            let plan = f.session.prepare_command(&request).await.unwrap();
            f.unchanged(&before);
            let result = f.session.apply_prepared(plan).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            let copied_owner = copied_asset(
                &f,
                &before,
                if prefab_owner {
                    AssetKind::Prefab
                } else {
                    AssetKind::Scene
                },
            );
            let copied_material = copied_asset(&f, &before, AssetKind::Material);
            let refs = if prefab_owner {
                PrefabProjectAdapter::new()
                    .referenced_assets(&f.saved(copied_owner))
                    .unwrap()
            } else {
                SceneProjectAdapter::new()
                    .referenced_assets(&f.saved(copied_owner))
                    .unwrap()
            };
            let pin = refs
                .iter()
                .find(|reference| reference.asset == copied_material)
                .unwrap()
                .pinned_revision
                .unwrap();
            assert_ne!(Some(pin), value.unwrap().revision);
            assert_eq!(
                f.session.state().catalog.revisions[&pin].asset_id,
                copied_material
            );
            assert_ne!(
                f.session.state().catalog.assets[&copied_material].current_revision,
                Some(pin)
            );
            assert!(f.read(copied_owner).await.is_ok());
        }
    });
}

#[test]
fn new_material_references_block_deletion_and_removing_records_restores_inheritance() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.migrate().await;
        let scene = f.bound_scene(
            "slot:a",
            Some(AssetRef {
                asset: f.identity.material,
                revision: None,
            }),
        );
        f.edit_scene(&scene).await;
        f.commit(f.identity.scene).await;
        let before = f.snapshot();
        let request = f.request(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset {
                id: f.identity.material,
            }],
        });
        let error = f
            .session
            .prepare_command(&request)
            .await
            .err()
            .expect("new bindings must participate in delete protection");
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert_eq!(
            error.message,
            "delete would break dependencies from 1 active assets"
        );
        f.unchanged(&before);
        let mut inherit = f.scene();
        mesh_bindings(&mut inherit, f.identity.mesh).clear();
        instance_bindings(&mut inherit, f.identity.instance).clear();
        f.edit_scene(&inherit).await;
        f.commit(f.identity.scene).await;
        f.applied(ProjectCommand::DeleteEntries {
            targets: vec![ProjectEntryRef::Asset {
                id: f.identity.material,
            }],
        })
        .await;
        assert!(
            !f.session
                .state()
                .catalog
                .assets
                .contains_key(&f.identity.material)
        );
        assert!(f.read(f.identity.scene).await.is_ok());
    });
}

#[test]
fn legacy_positional_material_migration_failure_keeps_saved_draft_and_epoch_unchanged() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let mut legacy = f.scene();
        let SceneComponentKind::MeshRenderer { materials, .. } =
            &mut legacy.components.get_mut(&f.identity.mesh).unwrap().kind
        else {
            panic!()
        };
        materials.push(f.identity.material);
        f.edit_scene(&legacy).await;
        f.commit(f.identity.scene).await;
        legacy.name = "Unsaved legacy name".into();
        f.edit_scene(&legacy).await;
        let before = f.snapshot();
        assert!(
            f.session
                .prepare_domain_migration(f.principal.clone(), &[f.identity.scene])
                .await
                .is_err()
        );
        f.unchanged(&before);
        let head: serde_json::Value = serde_json::from_slice(&before.head).unwrap();
        assert_eq!(head["schema_version"], 4);
        let f = f.reopen().await;
        assert_eq!(
            f.read(f.identity.scene).await.unwrap().document.bytes,
            before.state.working_copies[&f.identity.scene].bytes
        );
    });
}

#[test]
fn model_slot_reordering_preserves_bindings_and_material_revision_ownership_is_checked() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.migrate().await;
        let scene = f.bound_scene("slot:a", None);
        f.edit_scene(&scene).await;
        f.commit(f.identity.scene).await;
        let author = f.read(f.identity.scene).await.unwrap().document;
        f.edit_model(&["slot:b", "slot:a"]).await;
        f.commit(f.identity.model).await;
        assert_eq!(f.read(f.identity.scene).await.unwrap().document, author);
        for value in [
            AssetRef {
                asset: f.identity.material,
                revision: f.session.state().catalog.assets[&f.identity.model].current_revision,
            },
            AssetRef {
                asset: f.identity.model,
                revision: None,
            },
        ] {
            let scene = f.bound_scene("slot:a", Some(value));
            let command = f.replace_command(
                f.identity.scene,
                "test.replace_scene",
                SceneProjectAdapter::new().encode(&scene).unwrap(),
            );
            let request = f.request(command);
            let before = f.snapshot();
            let error = f
                .session
                .prepare_command(&request)
                .await
                .err()
                .expect("Material kind and pinned revision owner must match");
            assert_eq!(error.code, ProjectErrorCode::InvalidTarget, "{error:?}");
            f.unchanged(&before);
        }
    });
}

#[test]
fn shared_bindings_require_unique_descriptors_without_merging_distinct_material_pins() {
    let mut ids = SequenceIdGenerator::new(38_000_000);
    let asset = ids.generate();
    let model = ids.generate();
    let material = ids.generate();
    let first_pin = ids.generate();
    let second_pin = ids.generate();
    let mut scene = SceneDocument::new("Shared descriptor budget");
    scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    let entity = scene
        .create_entity(&mut ids, None, "Shared renderers")
        .unwrap();
    for index in 0..8_192 {
        let revision = match index % 3 {
            0 => None,
            1 => Some(first_pin),
            _ => Some(second_pin),
        };
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![],
                    material_bindings: vec![MeshMaterialBinding {
                        model,
                        slot: local("slot:shared"),
                        material: Some(AssetRef {
                            asset: material,
                            revision,
                        }),
                    }],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
    }
    scene.validate().unwrap();
    let adapter = SceneProjectAdapter::new();
    let check = adapter
        .validate_relations(
            asset,
            &adapter.encode(&scene).unwrap(),
            &ProjectDomainDescriptors::default(),
        )
        .unwrap();
    let ProjectDomainRelationCheck::Require(requirements) = check else {
        panic!("an empty descriptor cache must request the shared dependencies");
    };
    // The generic Project budget counts Require entries before resolving cache hits.
    // Thousands of instances need one Model and three exact Material identities.
    assert_eq!(requirements.len(), 4);
    let expected = std::iter::once(ProjectDomainAssetReference {
        asset: model,
        expected_kind: Some(AssetKind::Model),
        pinned_revision: None,
    })
    .chain(
        [None, Some(first_pin), Some(second_pin)]
            .into_iter()
            .map(|revision| ProjectDomainAssetReference {
                asset: material,
                expected_kind: Some(AssetKind::Material),
                pinned_revision: revision,
            }),
    );
    for reference in expected {
        assert_eq!(
            requirements
                .iter()
                .filter(|actual| **actual == reference)
                .count(),
            1,
            "{reference:?}"
        );
    }
}
