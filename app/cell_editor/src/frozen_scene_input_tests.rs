//! Frozen Scene preparation through the real Project authority and production adapters.
use super::*;
use crate::run_input::{RunInputLimits, RunReadPolicy, resolve_asset};
use blueprint_editor::{
    BehaviorSlot, BindingDeclaration, BindingKind, BlueprintDefinition, EmbeddedBehavior,
};
use cell_3d::document::{SceneBehaviorResource, SceneDocument};
use cell_3d::{
    asset::*,
    document::{PrefabDocument, SceneComponentKind},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, Storage, StorageScheme, VirtualPath};
use db::{AssetKind, AssetRecord, AssetRevision, ProjectManifest, ResourceCatalog};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Authority = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;

/// Only transports calls and injects a real concurrent command at a read boundary.
/// Author bytes, authorization, revisions and history are owned by ProjectResourceSession.
struct Port {
    authority: Rc<RefCell<Authority>>,
    principal: PrincipalContext,
    manifest: ProjectManifest,
    after_author: RefCell<Option<ProjectCommand>>,
    reads: RefCell<Vec<ProjectResourceBlobRequest>>,
    authorization_calls: Cell<usize>,
    authorization_busy: Cell<usize>,
    busy_after_payload: Cell<bool>,
    cancel_on_authorization: RefCell<Option<cell_storage::CancellationToken>>,
    #[cfg(feature = "memory-authoring-test")]
    memory_after_author: RefCell<Option<ProjectCommand>>,
}
impl Port {
    #[cfg(feature = "memory-authoring-test")]
    async fn accept(&self, command: ProjectCommand) {
        let request = ProjectSessionEditRequest {
            command: self.request(command),
            expected: self.authority.borrow().edit_cursor(),
        };
        let result = self
            .authority
            .borrow_mut()
            .accept_in_session(&request)
            .await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
    }
    fn revision(&self) -> ProjectRevision {
        self.authority.borrow().revision()
    }
    fn request(&self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: self.revision(),
            principal: self.principal.clone(),
            label: "运行解析回归中的并发作品命令".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn command(&self, command: ProjectCommand) {
        let request = self.request(command);
        let result = self.authority.borrow_mut().execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
    fn baseline(
        &self,
    ) -> (
        ProjectRevision,
        ProjectResourceState,
        ProjectHistoryState,
        Vec<u8>,
    ) {
        let authority = self.authority.borrow();
        let head = authority
            .storage()
            .read(&path(".cell/HEAD.json"), &OperationContext::default())
            .unwrap();
        (
            authority.revision(),
            authority.state().clone(),
            authority.history_state(),
            head,
        )
    }
}
fn command_error(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command("real fixture query", e.code, e.message)
}
impl ProjectSessionQueryPort for Port {
    fn authorize_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.authorization_calls
            .set(self.authorization_calls.get() + 1);
        if let Some(token) = self.cancel_on_authorization.borrow_mut().take() {
            token.cancel();
        }
        if self.authorization_busy.get() > 0
            && (!self.busy_after_payload.get() || !self.reads.borrow().is_empty())
        {
            self.authorization_busy
                .set(self.authorization_busy.get() - 1);
            return Err(ProjectSessionPortError::new(
                Code::Busy,
                "authorize asset views",
                "test resource session busy",
            ));
        }
        self.authority
            .borrow()
            .authorize_asset_views(&self.principal, project, assets, revision)
    }

    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        #[cfg(feature = "memory-authoring-test")]
        {
            Ok(Some(self.authority.borrow().edit_cursor()))
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            Ok(None)
        }
    }
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        let a = self.authority.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            a.state(),
            a.revision(),
            false,
        ))
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
        Ok(self.authority.borrow().state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.authority.borrow().history_state())
    }
    fn query_entrypoint(
        &self,
        query: ProjectEntrypointQuery,
    ) -> ProjectSessionFuture<'_, ProjectEntrypointView> {
        Box::pin(async move {
            self.authority
                .borrow()
                .query_entrypoint(&self.principal, &query)
                .await
                .map_err(command_error)
        })
    }
    fn read_asset_metadata(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.authority
                .borrow()
                .read_asset_metadata(&self.principal, project, asset, revision)
                .await
                .map_err(command_error)
        })
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            let document = self
                .authority
                .borrow()
                .read_author_document(&self.principal, &request, &context)
                .await?;
            let injected = self.after_author.borrow_mut().take();
            if let Some(command) = injected {
                self.command(command).await;
            }
            #[cfg(feature = "memory-authoring-test")]
            if let Some(command) = self.memory_after_author.borrow_mut().take() {
                self.accept(command).await;
            }
            Ok(document)
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        self.reads.borrow_mut().push(request.clone());
        Box::pin(async move {
            self.authority
                .borrow()
                .read_resource_blob(&self.principal, &request, &context)
                .await
        })
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError> {
        Ok(self.authority.borrow().edit_cursor())
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_author_image(
        &self,
        project: ProjectId,
        asset: AssetId,
        revision: ProjectRevision,
        cursor: ProjectEditCursor,
        max_bytes: u64,
    ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.authority.borrow().session_author_image(
            &self.principal,
            project,
            asset,
            revision,
            cursor,
            max_bytes,
        )
    }
}
impl ProjectSessionAdapterPort for Port {
    fn register_domain_adapter(
        &self,
        adapter: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.authority
            .borrow_mut()
            .register_domain_adapter(adapter)
            .map_err(command_error)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_count())
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(self.authority.borrow().domain_adapter_names())
    }
}
impl ProjectSessionCommandPort for Port {
    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            let request = self.request(command);
            Ok(self.authority.borrow_mut().execute(&request).await)
        })
    }
}
impl ProjectSessionExternalPort for Port {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
fn object(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
    let hash = BlobId::for_bytes(bytes);
    let hex = hash.hex();
    storage
        .write_atomic(
            &path(&format!(".cell/objects/{}/{hex}", &hex[..2])),
            bytes,
            &OperationContext::default(),
        )
        .unwrap();
    hash
}
fn record(
    asset: AssetId,
    kind: AssetKind,
    name: &str,
    revision: Option<AssetRevisionId>,
) -> AssetRecord {
    serde_json::from_value(serde_json::json!({"id":asset,"kind":kind,"path":name,"display_name":name,"tags":[],"current_revision":revision,"created_at":"2026-09-29T00:00:00Z","updated_at":"2026-09-29T00:00:00Z"})).unwrap()
}
fn revision(
    storage: &MemoryStorage,
    id: AssetRevisionId,
    asset: AssetId,
    parent: Option<AssetRevisionId>,
    principal: &PrincipalContext,
    bytes: &[u8],
) -> AssetRevision {
    let hash = object(storage, bytes);
    serde_json::from_value(serde_json::json!({"id":id,"asset_id":asset,"parent":parent,"author":principal.principal(),"created_at":"2026-09-29T00:00:00Z","message":"运行输入保存基线","blobs":[{"role":"content","blob":hash,"len":bytes.len()}]})).unwrap()
}

struct Fixture {
    port: Port,
    root: AssetId,
    prefab: AssetId,
    never_saved: AssetId,
    model: AssetId,
    prefab_old: AssetRevisionId,
    model_old: AssetRevisionId,
    model_current: AssetRevisionId,
    geometry_old: Vec<u8>,
    geometry_current: Vec<u8>,
    prefab_dirty: PrefabDocument,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(992_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = ids.generate();
        let prefab = ids.generate();
        let never_saved = ids.generate();
        let model = ids.generate();
        let root_saved = ids.generate();
        let prefab_old = ids.generate();
        let prefab_current = ids.generate();
        let model_old = ids.generate();
        let model_current = ids.generate();
        let geometry_old =
            include_bytes!("../../../three_d/tests/fixtures/triangle-v1.bin").to_vec();
        let mut geometry_current = geometry_old.clone();
        geometry_current[0..4].copy_from_slice(&2_f32.to_le_bytes());
        let mut model_doc = AssetDocument::decode(include_bytes!(
            "../../../three_d/tests/fixtures/model-v1.json"
        ))
        .unwrap();
        let model_old_bytes = model_doc.encode().unwrap();
        let AssetData::Model(ref mut body) = model_doc.data else {
            panic!()
        };
        body.blocks[0].blob = BlobId::for_bytes(&geometry_current);
        body.meshes[0].primitives[0].bounds.max[0] = 2.;
        model_doc
            .validate_blob("geometry", &geometry_current)
            .unwrap();
        let model_current_bytes = model_doc.encode().unwrap();
        let mut prefab_doc = PrefabDocument::new(prefab, "Published Prefab");
        prefab_doc.schema_version = 6;
        prefab_doc.scene.schema_version = 6;
        prefab_doc
            .scene
            .add_component(
                &mut ids,
                prefab_doc.root,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![],
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let adapter = scene_editor::PrefabProjectAdapter::new_behavior();
        let prefab_old_bytes = adapter.encode(&prefab_doc).unwrap();
        prefab_doc.scene.name = "Current Prefab".into();
        let prefab_current_bytes = adapter.encode(&prefab_doc).unwrap();
        prefab_doc.scene.name = "Confirmed dirty Prefab".into();
        prefab_doc
            .scene
            .entities
            .get_mut(&prefab_doc.root)
            .unwrap()
            .name = "Dirty Engine".into();
        let prefab_dirty = prefab_doc.clone();
        let prefab_dirty_bytes = adapter.encode(&prefab_doc).unwrap();
        let mut new_prefab = PrefabDocument::new(never_saved, "Never Saved Prefab");
        new_prefab.schema_version = 6;
        new_prefab.scene.schema_version = 6;
        new_prefab
            .scene
            .add_component(
                &mut ids,
                new_prefab.root,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![],
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let new_bytes = adapter.encode(&new_prefab).unwrap();
        let mut scene = SceneDocument::new("Published Scene");
        scene.schema_version = 6;
        scene
            .instantiate_prefab(&mut ids, None, prefab, "Published instance")
            .unwrap();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let mut slot = BehaviorSlot::default();
        for (asset, pin, kind, name) in [
            (
                prefab,
                Some(prefab_old),
                AssetKind::Prefab,
                "Historical prefab",
            ),
            (
                model,
                Some(model_old),
                AssetKind::Model,
                "Historical geometry",
            ),
        ] {
            let id = ids.generate();
            definition.bindings.push(BindingDeclaration {
                id,
                name: name.into(),
                kind: BindingKind::Resource,
            });
            slot.resources.insert(
                id,
                SceneBehaviorResource {
                    asset,
                    revision: pin,
                    kind,
                },
            );
        }
        scene.behavior = Some(EmbeddedBehavior { definition, slot });
        let scene_adapter = scene_editor::SceneProjectAdapter::new_behavior();
        let saved_root = scene_adapter.encode(&scene).unwrap();
        scene.name = "Confirmed dirty Scene".into();
        scene
            .instantiate_prefab(&mut ids, None, never_saved, "Unsaved descriptor instance")
            .unwrap();
        let dirty_root = scene_adapter.encode(&scene).unwrap();
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Frozen Scene Formal Project");
        for capability in [
            "project.view",
            "asset.view",
            "project.migrate",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
            "project.resource.set_entrypoint",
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
        for (asset, kind, name, current) in [
            (
                root,
                AssetKind::Scene,
                "Scenes/Main.scene",
                Some(root_saved),
            ),
            (
                prefab,
                AssetKind::Prefab,
                "Prefabs/Engine.prefab",
                Some(prefab_current),
            ),
            (
                never_saved,
                AssetKind::Prefab,
                "Prefabs/NeverSaved.prefab",
                None,
            ),
            (
                model,
                AssetKind::Model,
                "Models/Triangle.model",
                Some(model_current),
            ),
        ] {
            catalog
                .assets
                .insert(asset, record(asset, kind, name, current));
        }
        for (id, asset, parent, bytes) in [
            (root_saved, root, None, &saved_root),
            (prefab_old, prefab, None, &prefab_old_bytes),
            (
                prefab_current,
                prefab,
                Some(prefab_old),
                &prefab_current_bytes,
            ),
            (model_old, model, None, &model_old_bytes),
            (model_current, model, Some(model_old), &model_current_bytes),
        ] {
            let mut r = revision(&storage, id, asset, parent, &principal, bytes);
            if asset == model {
                let geometry = if id == model_old {
                    &geometry_old
                } else {
                    &geometry_current
                };
                r.blobs.push(db::BlobReference {
                    role: "geometry".into(),
                    blob: object(&storage, geometry),
                    len: geometry.len() as u64,
                });
            }
            catalog.revisions.insert(id, r);
        }
        for (name, bytes) in [
            ("Content/Scenes/Main.scene", &saved_root),
            ("Content/Prefabs/Engine.prefab", &prefab_current_bytes),
            ("Content/Models/Triangle.model", &model_current_bytes),
        ] {
            storage
                .write_atomic(&path(name), bytes, &OperationContext::default())
                .unwrap();
        }
        let mut state =
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap();
        for (asset, domain, bytes) in [
            (root, "cell.scene", dirty_root),
            (prefab, "cell.prefab", prefab_dirty_bytes),
            (never_saved, "cell.prefab", new_bytes),
        ] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: domain.into(),
                    revision: 4,
                    bytes: Arc::new(bytes),
                    dirty: true,
                },
            );
        }
        let mut authority = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        for adapter in [
            Arc::new(scene_adapter) as Arc<dyn ProjectDomainAdapter>,
            Arc::new(adapter),
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        ] {
            authority.register_domain_adapter(adapter).unwrap();
        }
        let migration = authority
            .prepare_domain_migration(principal.clone(), &[])
            .await
            .unwrap();
        assert_eq!(
            authority.apply_domain_migration(migration).await.status,
            ProjectCommandStatus::Applied
        );
        Self {
            port: Port {
                authority: Rc::new(RefCell::new(authority)),
                principal,
                manifest: ProjectManifest::new(project, "Frozen Scene Formal Project"),
                after_author: RefCell::new(None),
                reads: RefCell::new(vec![]),
                authorization_calls: Cell::new(0),
                authorization_busy: Cell::new(0),
                busy_after_payload: Cell::new(false),
                cancel_on_authorization: RefCell::new(None),
                #[cfg(feature = "memory-authoring-test")]
                memory_after_author: RefCell::new(None),
            },
            root,
            prefab,
            never_saved,
            model,
            prefab_old,
            model_old,
            model_current,
            geometry_old,
            geometry_current,
            prefab_dirty,
        }
    }
    async fn freeze(&self) -> FrozenRunInput {
        resolve_asset(
            &self.port,
            self.root,
            self.port.revision(),
            RunReadPolicy::ConfirmedAuthor,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap()
    }
    async fn deny(&self, asset: AssetId) {
        let mut authority = self.port.authority.borrow_mut();
        let mut policies = authority.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                cell_id::SystemIdGenerator.generate(),
                SubjectSelector::Principal(self.port.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&authority.state().catalog, asset).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        authority
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
    }
}

#[test]
fn formal_frozen_scene_prepares_dirty_root_prefab_and_never_saved_descriptor_without_writes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.port.baseline();
        let frozen = f.freeze().await;
        assert!(frozen.assets[&frozen.root].dirty);
        let current_prefab = frozen.floating[&f.prefab];
        assert!(frozen.assets[&current_prefab].dirty);
        assert!(
            frozen.assets[&frozen.floating[&f.never_saved]]
                .saved_revision
                .is_none()
        );
        let prepared = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(prepared.source.scene.name, "Confirmed dirty Scene");
        assert_eq!(
            prepared.source.resources.prefabs[&f.prefab].document,
            f.prefab_dirty
        );
        assert_eq!(prepared.source.projection.draws.len(), 2);
        assert!(
            prepared
                .source
                .demand
                .covers(cell_3d::display::ResourceDemand::FULL)
        );
        let root = prepared.source.author_provenance().unwrap();
        assert!(
            matches!(root,SceneSourceProvenance::Author{dirty:true,fingerprint,..} if *fingerprint==frozen.assets[&frozen.root].fingerprint)
        );
        for asset in [f.prefab, f.never_saved] {
            let v = prepared.source.current_versions[&asset];
            assert!(
                matches!(prepared.source.resource_provenance(v),Some(SceneSourceProvenance::Author{dirty:true,saved_revision,..}) if asset!=f.never_saved || saved_revision.is_none())
            );
            assert_eq!(prepared.versions[&v], frozen.floating[&asset]);
        }
        assert_eq!(f.port.baseline(), before);
    });
}
#[test]
fn formal_frozen_catalog_keeps_historical_pins_and_current_private_views_with_exact_payload_roles()
{
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.port.baseline();
        let frozen = f.freeze().await;
        let reader = FrozenSceneReader::new(&frozen, &f.port, frozen.root).unwrap();
        let current_model_key = frozen.floating[&f.model];
        let current = reader
            .versions
            .iter()
            .find(|(_, key)| **key == current_model_key)
            .map(|(v, _)| *v)
            .unwrap();
        let historical = ResourceVersion {
            asset: f.model,
            revision: f.model_old,
        };
        assert_eq!(
            reader.versions[&historical],
            FrozenAssetKey {
                asset: f.model,
                pinned: Some(f.model_old)
            }
        );
        assert_ne!(current, historical);
        let current_prefab = reader.catalog.records.assets[&f.prefab]
            .current_revision
            .unwrap();
        assert_ne!(current_prefab, f.prefab_old);
        assert!(reader.catalog.records.revisions.contains_key(&f.prefab_old));
        for (view, expected, revision) in [
            (current, &f.geometry_current, f.model_current),
            (historical, &f.geometry_old, f.model_old),
        ] {
            let blob = reader
                .read(
                    frozen.project,
                    view,
                    "geometry",
                    1024,
                    frozen.project_revision,
                    OperationContext::default(),
                )
                .await
                .unwrap();
            assert_eq!(&blob.bytes, expected);
            assert_eq!(blob.blob, BlobId::for_bytes(expected));
            assert!(
                f.port
                    .reads
                    .borrow()
                    .iter()
                    .any(|r| r.asset == f.model && r.revision == revision && r.role == "geometry")
            );
        }
        assert_eq!(
            reader
                .read(
                    frozen.project,
                    current,
                    "undeclared-role",
                    1024,
                    frozen.project_revision,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        assert_eq!(f.port.baseline(), before);
    });
}
#[test]
fn formal_frozen_prepare_survives_later_author_changes_but_never_reads_the_new_author_body() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let body = f.port.authority.borrow().state().working_copies[&f.root].revision;
        f.port
            .command(ProjectCommand::ApplySemanticAction {
                asset: f.root,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: scene_editor::scene_root_ref(f.root),
                    operation: "scene.entity_create".parse().unwrap(),
                    arguments: BTreeMap::from([(
                        "scene.name".parse().unwrap(),
                        cell_semantics::SemanticValue::Text("Later author entity".into()),
                    )]),
                    expected_revision: Some(body),
                    dry_run: false,
                },
            })
            .await;
        let after_author = f.port.baseline();
        let prepared = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(
            &prepared.source.scene,
            &scene_editor::SceneProjectAdapter::new_behavior()
                .decode(&frozen.assets[&frozen.root].bytes)
                .unwrap()
        );
        assert!(
            !prepared
                .source
                .scene
                .entities
                .values()
                .any(|e| e.name == "Later author entity")
        );
        assert!(f.port.revision() > frozen.project_revision);
        assert_eq!(f.port.baseline(), after_author);
    });
}
#[test]
fn formal_frozen_prepare_reauthorizes_revoked_dependency_and_preserves_author_baseline() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        f.deny(f.model).await;
        let after_revoke = f.port.baseline();
        let reader = FrozenSceneReader::new(&frozen, &f.port, frozen.root).unwrap();
        assert_eq!(
            reader
                .check_generation(frozen.project, frozen.project_revision)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert!(
            prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
                .await
                .is_err()
        );
        assert_eq!(f.port.baseline(), after_revoke);
    });
}
#[test]
fn formal_frozen_reader_budget_cancel_and_foreign_projection_ids_fail_without_writes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.port.baseline();
        let frozen = f.freeze().await;
        let reader = FrozenSceneReader::new(&frozen, &f.port, frozen.root).unwrap();
        let root_view = *reader
            .versions
            .iter()
            .find(|(_, key)| **key == frozen.root)
            .unwrap()
            .0;
        assert_eq!(
            reader
                .author(
                    frozen.project,
                    f.root,
                    frozen.project_revision,
                    1,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(
            reader
                .read(
                    frozen.project,
                    root_view,
                    "content",
                    1,
                    frozen.project_revision,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        let cancel = OperationContext::default();
        cancel.cancellation.cancel();
        assert_eq!(
            reader
                .author(
                    frozen.project,
                    f.root,
                    frozen.project_revision,
                    32 * 1024 * 1024,
                    cancel.clone()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::Cancelled
        );
        assert!(
            prepare_scene(&frozen, &f.port, frozen.root, cancel)
                .await
                .is_err()
        );
        assert_eq!(
            reader
                .read(
                    frozen.project,
                    ResourceVersion {
                        asset: f.model,
                        revision: cell_id::SystemIdGenerator.generate()
                    },
                    "geometry",
                    1024,
                    frozen.project_revision,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        assert_eq!(f.port.baseline(), before);
    });
}

#[test]
fn native_public_session_prepares_new_scene_and_prefab_without_publishing_or_head_changes() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root_path = temp.path().join("FrozenSceneNative.cell");
        let seed = 992_500_000;
        let project = SequenceIdGenerator::new(seed).generate();
        let workspace = db::ProjectWorkspace::create(
            &root_path,
            ProjectManifest::new(project, "FrozenSceneNative"),
        )
        .unwrap();
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        drop(
            db::ResourceRepository::create(
                storage,
                SequenceIdGenerator::new(seed),
                "FrozenSceneNative",
            )
            .await
            .unwrap(),
        );
        let session = DesktopProjectSession::open(&root_path, ProjectAccessMode::Writable)
            .await
            .unwrap();
        for adapter in [
            Arc::new(scene_editor::SceneProjectAdapter::new_behavior())
                as Arc<dyn ProjectDomainAdapter>,
            Arc::new(scene_editor::PrefabProjectAdapter::new_behavior()),
        ] {
            ProjectSessionAdapterPort::register_domain_adapter(&session, adapter).unwrap();
        }
        let migration = ProjectSessionCommandPort::prepare_domain_migration(
            &session,
            vec![],
            "冻结场景回归格式屏障".into(),
            session.revision(),
        )
        .await
        .unwrap();
        assert_eq!(
            ProjectSessionCommandPort::apply_domain_migration(&session, migration)
                .await
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let mut assets = Vec::new();
        for (name, kind) in [
            ("Main.scene", AssetKind::Scene),
            ("New.prefab", AssetKind::Prefab),
        ] {
            let plan = ProjectSessionCommandPort::prepare_command(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: name.into(),
                    kind,
                },
                "正式创建未保存资源".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assets.push(plan.affected_assets()[0]);
            assert_eq!(
                ProjectSessionCommandPort::apply_prepared(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        let initial = ProjectSessionQueryPort::read_author_document(
            &session,
            ProjectAuthorDocumentRequest {
                project,
                asset: assets[0],
                expected_project_revision: session.revision(),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
        let command = ProjectCommand::ApplySemanticAction {
            asset: assets[0],
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::scene_root_ref(assets[0]),
                operation: "scene.prefab_instantiate".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "scene.prefab".parse().unwrap(),
                        cell_semantics::SemanticValue::Text(assets[1].to_string()),
                    ),
                    (
                        "scene.name".parse().unwrap(),
                        cell_semantics::SemanticValue::Text("Native never-saved instance".into()),
                    ),
                ]),
                expected_revision: Some(initial.document.revision),
                dry_run: false,
            },
        };
        assert_eq!(
            ProjectSessionCommandPort::execute_command_at_revision(
                &session,
                command,
                "正式创建Prefab实例".into(),
                session.revision()
            )
            .await
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let head_path = root_path.join(cell_project::publication::PROJECT_HEAD_PATH);
        let before = (
            session.current_catalog(),
            session.history_state(),
            session.working_copy(assets[0]),
            session.working_copy(assets[1]),
            session.revision(),
            std::fs::read(&head_path).unwrap(),
        );
        let frozen = resolve_asset(
            &session,
            assets[0],
            session.revision(),
            RunReadPolicy::ConfirmedAuthor,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        // Creation may provide a clean initial body. Match the formal author
        // response rather than guessing dirty/saved state from the file name.
        for asset in &assets {
            let author = ProjectSessionQueryPort::read_author_document(
                &session,
                ProjectAuthorDocumentRequest {
                    project,
                    asset: *asset,
                    expected_project_revision: session.revision(),
                    max_bytes: 32 * 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
            let source = &frozen.assets[&frozen.floating[asset]];
            assert_eq!(source.dirty, author.document.dirty);
            assert_eq!(source.saved_revision, author.saved_revision);
            assert_eq!(source.author_revision, Some(author.document.revision));
            assert_eq!(source.bytes, author.document.bytes);
        }
        let prepared = prepare_scene(&frozen, &session, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(prepared.source.resources.prefabs.len(), 1);
        assert_eq!(prepared.source.projection.entities.len(), 2);
        assert!(prepared.source.author_provenance().is_some());
        assert_eq!(
            (
                session.current_catalog(),
                session.history_state(),
                session.working_copy(assets[0]),
                session.working_copy(assets[1]),
                session.revision(),
                std::fs::read(&head_path).unwrap()
            ),
            before
        );
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn formal_memory_author_cursor_and_unpublished_scene_bytes_are_frozen_without_head_or_history_writes()
 {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let revision = f.port.authority.borrow().state().working_copies[&f.root].revision;
        f.port
            .accept(ProjectCommand::ApplySemanticAction {
                asset: f.root,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: scene_editor::scene_root_ref(f.root),
                    operation: "scene.entity_create".parse().unwrap(),
                    arguments: BTreeMap::from([(
                        "scene.name".parse().unwrap(),
                        cell_semantics::SemanticValue::Text("Memory-only frozen entity".into()),
                    )]),
                    expected_revision: Some(revision),
                    dry_run: false,
                },
            })
            .await;
        let before = f.port.baseline();
        let cursor = f.port.authority.borrow().edit_cursor();
        let frozen = f.freeze().await;
        assert_eq!(frozen.author_cursor, Some(cursor));
        let prepared = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert!(
            prepared
                .source
                .scene
                .entities
                .values()
                .any(|e| e.name == "Memory-only frozen entity")
        );
        assert!(
            matches!(prepared.source.author_provenance(),Some(SceneSourceProvenance::Author{author_cursor:Some(c),..}) if *c==cursor)
        );
        assert_eq!(f.port.authority.borrow().edit_cursor(), cursor);
        assert_eq!(f.port.baseline(), before);
    });
}

#[test]
fn frozen_async_author_catalog_generation_and_blob_each_retry_only_their_authorization() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let baseline = f.port.baseline();
        let reader = FrozenSceneReader::new(&frozen, &f.port, frozen.root).unwrap();
        let view = *reader
            .versions
            .iter()
            .find(|(_, key)| **key == frozen.root)
            .unwrap()
            .0;
        for stage in 0..4 {
            f.port.authorization_calls.set(0);
            f.port.authorization_busy.set(2);
            let context = OperationContext::default();
            match stage {
                0 => {
                    reader
                        .author(
                            frozen.project,
                            frozen.root.asset,
                            frozen.project_revision,
                            32 * 1024 * 1024,
                            context,
                        )
                        .await
                        .unwrap();
                }
                1 => {
                    reader
                        .catalog_async(frozen.project, frozen.project_revision, context)
                        .await
                        .unwrap();
                }
                2 => {
                    reader
                        .check_generation_async(frozen.project, frozen.project_revision, context)
                        .await
                        .unwrap();
                }
                _ => {
                    reader
                        .read(
                            frozen.project,
                            view,
                            "content",
                            32 * 1024 * 1024,
                            frozen.project_revision,
                            context,
                        )
                        .await
                        .unwrap();
                }
            }
            assert_eq!(
                f.port.authorization_calls.get(),
                if stage == 3 { 4 } else { 3 }
            );
        }
        assert_eq!(f.port.baseline(), baseline);
    });
}
#[test]
fn frozen_authorization_exhaustion_cancel_and_sync_calls_keep_existing_boundaries() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let before = f.port.baseline();
        let reader = FrozenSceneReader::new(&frozen, &f.port, frozen.root).unwrap();
        f.port.authorization_busy.set(20);
        f.port.authorization_calls.set(0);
        assert_eq!(
            reader
                .catalog(frozen.project, frozen.project_revision)
                .unwrap_err()
                .code(),
            Code::Busy
        );
        assert_eq!(
            f.port.authorization_calls.get(),
            1,
            "sync catalog must never retry or sleep"
        );
        assert_eq!(
            reader
                .check_generation(frozen.project, frozen.project_revision)
                .unwrap_err()
                .code(),
            Code::Busy
        );
        assert_eq!(f.port.authorization_calls.get(), 2);
        f.port.authorization_calls.set(0);
        assert_eq!(
            reader
                .catalog_async(
                    frozen.project,
                    frozen.project_revision,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::Busy
        );
        assert_eq!(f.port.authorization_calls.get(), 9);
        let context = OperationContext::default();
        *f.port.cancel_on_authorization.borrow_mut() = Some(context.cancellation.clone());
        f.port.authorization_busy.set(9);
        f.port.authorization_calls.set(0);
        assert_eq!(
            reader
                .check_generation_async(frozen.project, frozen.project_revision, context)
                .await
                .unwrap_err()
                .code(),
            Code::Cancelled
        );
        assert_eq!(f.port.authorization_calls.get(), 1);
        f.port.authorization_busy.set(0);
        f.port.authorization_calls.set(0);
        assert_eq!(f.port.baseline(), before);
        f.deny(f.model).await;
        let denied = f.port.baseline();
        assert_eq!(
            reader
                .catalog_async(
                    frozen.project,
                    frozen.project_revision,
                    OperationContext::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied
        );
        assert_eq!(f.port.authorization_calls.get(), 1);
        assert_eq!(f.port.baseline(), denied);
    });
}
#[test]
fn frozen_plan_late_authorization_busy_preserves_completed_payload_and_progress() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let frozen = f.freeze().await;
        let before = f.port.baseline();
        f.port.reads.borrow_mut().clear();
        let baseline = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        let keys = |requests: &Vec<ProjectResourceBlobRequest>| {
            requests
                .iter()
                .map(|r| (r.asset, r.revision, r.role.clone()))
                .collect::<Vec<_>>()
        };
        let expected = keys(&f.port.reads.borrow());
        assert!(!expected.is_empty());
        f.port.reads.borrow_mut().clear();
        f.port.authorization_busy.set(3);
        f.port.busy_after_payload.set(true);
        let retried = prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
            .await
            .unwrap();
        assert_eq!(
            f.port.authorization_busy.get(),
            0,
            "a later authorization stage must actually see contention"
        );
        assert_eq!(
            keys(&f.port.reads.borrow()),
            expected,
            "successful earlier payloads must not be read again"
        );
        assert_eq!(retried.source.scene, baseline.source.scene);
        assert_eq!(retried.source.stats, baseline.source.stats);
        assert_eq!(f.port.baseline(), before);
    });
}
