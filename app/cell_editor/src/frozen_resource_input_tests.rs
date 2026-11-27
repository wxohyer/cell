//! Real Project authority; transport only injects concurrent commands/read cancellation.
use super::*;
use crate::test_session::TestSessionCell;
use cell_3d::asset::*;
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
    authority: Rc<TestSessionCell<Authority>>,
    principal: PrincipalContext,
    manifest: ProjectManifest,
    after_author: RefCell<Option<ProjectCommand>>,
    after_payload: RefCell<Option<ProjectCommand>>,
    reads: RefCell<Vec<ProjectResourceBlobRequest>>,
    authorization_calls: Cell<usize>,
    authorization_busy: Cell<usize>,
    explorer_queries: Cell<usize>,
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
        let mut authority = self.authority.checkout();
        let result = authority.accept_in_session(&request).await;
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
        let mut authority = self.authority.checkout();
        let result = authority.execute(&request).await;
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
        self.explorer_queries.set(self.explorer_queries.get() + 1);
        let a = self.authority.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            a.state(),
            a.revision(),
            false,
        ))
    }
    fn current_project_revision(&self) -> Result<ProjectRevision, ProjectSessionPortError> {
        Ok(self.revision())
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
            let authority = self.authority.checkout();
            authority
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
            let authority = self.authority.checkout();
            authority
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
            let document = {
                let authority = self.authority.checkout();
                authority
                    .read_author_document(&self.principal, &request, &context)
                    .await?
            };
            let injected = self.after_author.borrow_mut().take();
            if let Some(command) = injected {
                self.command(command).await;
            }
            #[cfg(feature = "memory-authoring-test")]
            {
                let injected = self.memory_after_author.borrow_mut().take();
                if let Some(command) = injected {
                    self.accept(command).await;
                }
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
            let result = {
                let authority = self.authority.checkout();
                authority
                    .read_resource_blob(&self.principal, &request, &context)
                    .await
            };
            if request.role != "content" {
                let command = self.after_payload.borrow_mut().take();
                if let Some(command) = command {
                    self.command(command).await;
                }
            }
            result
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
            let mut authority = self.authority.checkout();
            Ok(authority.execute(&request).await)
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
    material: AssetId,
    texture: AssetId,
    old: AssetRevisionId,
    current: AssetRevisionId,
}
fn binding(texture: AssetId, pin: Option<AssetRevisionId>, usage: TextureUsage) -> TextureBinding {
    let normal = usage == TextureUsage::Normal;
    TextureBinding {
        id: LocalId::new(if normal { "normal" } else { "base" }).unwrap(),
        texture: AssetRef {
            asset: texture,
            revision: pin,
        },
        usage,
        color_space: if normal {
            ColorSpace::Linear
        } else {
            ColorSpace::Srgb
        },
        channels: if normal {
            TextureChannels::NormalRgbPositiveY
        } else {
            TextureChannels::Rgba
        },
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}
impl Fixture {
    async fn new(unsaved_root: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(996_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let material = ids.generate();
        let texture = ids.generate();
        let material_saved = ids.generate();
        let old = ids.generate();
        let current = ids.generate();
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Author Material closure");
        for capability in [
            "project.view",
            "asset.view",
            "project.checkpoint",
            "project.domain.edit",
            "project.domain.commit",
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
        let pixels_old = vec![64u8; 16];
        let pixels_new = vec![128u8; 16];
        let make_texture = |pixels: &[u8], width, height| {
            AssetDocument::new(AssetData::Texture(TextureAsset {
                encoding: cell_3d::asset::TextureEncoding::Raw,
                format: PixelFormat::Rgba8Unorm,
                origin: PixelOrigin::TopLeft,
                blocks: vec![DataBlock {
                    role: "pixels".into(),
                    blob: BlobId::for_bytes(pixels),
                    len: 16,
                }],
                mips: vec![TextureMip {
                    width,
                    height,
                    chunks: vec![BlobSpan {
                        role: "pixels".into(),
                        offset: 0,
                        len: 16,
                    }],
                }],
            }))
            .encode()
            .unwrap()
        };
        let old_bytes = make_texture(&pixels_old, 2, 2);
        let current_bytes = make_texture(&pixels_new, 2, 2);
        let dirty_bytes = make_texture(&pixels_new, 4, 1);
        let mat = MaterialAsset {
            model: MaterialModel::Pbr {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
                extensions: PbrExtensions::NEUTRAL,
            },
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![
                binding(texture, None, TextureUsage::BaseColor),
                binding(texture, Some(old), TextureUsage::Normal),
            ],
        };
        let mat_bytes = AssetDocument::new(AssetData::Material(mat))
            .encode()
            .unwrap();
        catalog.assets.insert(
            material,
            record(
                material,
                AssetKind::Material,
                "Material.material",
                (!unsaved_root).then_some(material_saved),
            ),
        );
        catalog.assets.insert(
            texture,
            record(
                texture,
                AssetKind::Texture,
                "Texture.texture",
                Some(current),
            ),
        );
        for (rev, bytes, pixels, parent) in [
            (old, &old_bytes, &pixels_old, None),
            (current, &current_bytes, &pixels_new, Some(old)),
        ] {
            let mut r = revision(&storage, rev, texture, parent, &principal, bytes);
            r.blobs.push(db::BlobReference {
                role: "pixels".into(),
                blob: object(&storage, pixels),
                len: 16,
            });
            catalog.revisions.insert(rev, r);
        }
        if !unsaved_root {
            catalog.revisions.insert(
                material_saved,
                revision(
                    &storage,
                    material_saved,
                    material,
                    None,
                    &principal,
                    &mat_bytes,
                ),
            );
            storage
                .write_atomic(
                    &path("Content/Material.material"),
                    &mat_bytes,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        storage
            .write_atomic(
                &path("Content/Texture.texture"),
                &current_bytes,
                &OperationContext::default(),
            )
            .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for (asset, bytes) in [(material, mat_bytes), (texture, dirty_bytes)] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "cell.resource3d".into(),
                    revision: 4,
                    bytes: Arc::new(bytes).into(),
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
        authority
            .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
            .unwrap();
        Self {
            material,
            texture,
            old,
            current,
            port: Port {
                authority: Rc::new(TestSessionCell::new(authority)),
                principal,
                manifest: ProjectManifest::new(project, "Author Material closure"),
                after_author: RefCell::new(None),
                after_payload: RefCell::new(None),
                reads: RefCell::new(vec![]),
                authorization_calls: Cell::new(0),
                authorization_busy: Cell::new(0),
                explorer_queries: Cell::new(0),
                busy_after_payload: Cell::new(false),
                cancel_on_authorization: RefCell::new(None),
                #[cfg(feature = "memory-authoring-test")]
                memory_after_author: RefCell::new(None),
            },
        }
    }
    async fn freeze(
        &self,
        limits: MaterialReadLimits,
        context: OperationContext,
    ) -> Result<AuthorMaterialSnapshot, Error> {
        freeze_author_material(
            &self.port,
            self.material,
            self.port.revision(),
            limits,
            context,
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::default(),
            )),
        )
        .await
    }
    fn edit(&self) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset: self.material,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: scene_editor::ThreeDResourceAdapter::material_texture_binding_ref(
                    self.material,
                    &LocalId::new("normal").unwrap(),
                ),
                operation: "material.texture_binding_remove".parse().unwrap(),
                arguments: BTreeMap::new(),
                expected_revision: Some(4),
                dry_run: false,
            },
        }
    }
    async fn deny(&self) {
        let mut authority = self.port.authority.checkout();
        let mut policies = authority.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                cell_id::SystemIdGenerator.generate(),
                SubjectSelector::Principal(self.port.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&authority.state().catalog, self.texture).unwrap(),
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
fn frozen_exact_checkpoint_reuses_descriptor_proof_but_rechecks_permission_busy_and_cancel() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let input = crate::run_input::resolve_asset(
            &f.port,
            f.material,
            f.port.revision(),
            crate::run_input::RunReadPolicy::ConfirmedAuthor,
            Default::default(),
            Default::default(),
        )
        .await
        .unwrap();
        let reader = FrozenResourceReader::build(&input, &f.port, input.root, false).unwrap();
        let view = reader
            .versions
            .iter()
            .find_map(|(view, key)| (*key == input.root).then_some(*view))
            .unwrap();
        let source = &input.assets[&input.root];
        let reads = f.port.reads.borrow().len();
        let explorer = f.port.explorer_queries.get();
        let authority = f.port.baseline();
        for _ in 0..3 {
            assert_eq!(
                reader
                    .reauthorize_resource(
                        input.project,
                        view,
                        source.fingerprint,
                        source.bytes.len() as u64,
                        input.project_revision,
                        Default::default()
                    )
                    .await
                    .unwrap(),
                0
            );
        }
        assert_eq!(reader.verified_descriptors.lock().unwrap().len(), 1);
        assert_eq!(
            f.port.reads.borrow().len(),
            reads,
            "checkpoint does not reread descriptor bytes"
        );
        assert_eq!(
            f.port.explorer_queries.get(),
            explorer,
            "fresh authorization uses the narrow revision query"
        );
        assert_eq!(
            f.port.baseline(),
            authority,
            "checkpoint cannot mutate author history or files"
        );
        assert_eq!(
            reader
                .reauthorize_resource(
                    input.project,
                    view,
                    BlobId::for_bytes(b"wrong"),
                    source.bytes.len() as u64,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::InvalidTarget
        );
        assert_eq!(
            reader
                .reauthorize_resource(
                    cell_id::SystemIdGenerator.generate(),
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::InvalidTarget
        );
        assert_eq!(
            reader
                .reauthorize_resource(
                    input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64 + 1,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::InvalidTarget
        );
        f.port.authorization_busy.set(2);
        assert_eq!(
            reader
                .reauthorize_resource(
                    input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap(),
            0
        );
        let context = OperationContext::default();
        *f.port.cancel_on_authorization.borrow_mut() = Some(context.cancellation.clone());
        assert_eq!(
            reader
                .reauthorize_resource(
                    input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    input.project_revision,
                    context
                )
                .await
                .unwrap_err()
                .code(),
            Code::Cancelled
        );
        let strict = FrozenResourceReader::build(&input, &f.port, input.root, true).unwrap();
        f.port.command(f.edit()).await;
        assert_eq!(
            strict
                .reauthorize_resource(
                    input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::RevisionConflict,
            "strict author input must not survive an actual author/project edit"
        );
        f.deny().await;
        assert_eq!(
            reader
                .reauthorize_resource(
                    input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::PermissionDenied,
            "a warm immutable proof never grants current permission"
        );
        let clean = Fixture::new(false).await;
        let mut clean_input = crate::run_input::resolve_asset(
            &clean.port,
            clean.material,
            clean.port.revision(),
            crate::run_input::RunReadPolicy::ConfirmedAuthor,
            Default::default(),
            Default::default(),
        )
        .await
        .unwrap();
        let root = clean_input.root;
        Arc::make_mut(&mut clean_input.assets.get_mut(&root).unwrap().bytes)[0] ^= 1;
        let changed = FrozenResourceReader::build(&clean_input, &clean.port, root, false).unwrap();
        let view = changed
            .versions
            .iter()
            .find_map(|(view, key)| (*key == root).then_some(*view))
            .unwrap();
        let source = &clean_input.assets[&root];
        assert_eq!(
            changed
                .reauthorize_resource(
                    clean_input.project,
                    view,
                    source.fingerprint,
                    source.bytes.len() as u64,
                    clean_input.project_revision,
                    Default::default()
                )
                .await
                .unwrap_err()
                .code(),
            Code::InvalidTarget,
            "each new immutable input borrow must establish its own digest proof"
        );
    });
}

#[test]
fn author_material_dirty_floating_and_exact_pin_coexist_without_writes_or_private_io() {
    pollster::block_on(async {
        for unsaved in [false, true] {
            let f = Fixture::new(unsaved).await;
            let before = f.port.baseline();
            let snapshot = f
                .freeze(Default::default(), Default::default())
                .await
                .unwrap();
            assert_eq!(snapshot.key().saved_revision.is_none(), unsaved);
            assert!(snapshot.key().dirty);
            let floating = snapshot
                .resolve_texture(AssetRef {
                    asset: f.texture,
                    revision: None,
                })
                .unwrap();
            let pinned = snapshot
                .resolve_texture(AssetRef {
                    asset: f.texture,
                    revision: Some(f.old),
                })
                .unwrap();
            assert_ne!(floating, pinned);
            assert_eq!(pinned.revision, f.old);
            assert_ne!(floating.revision, f.current);
            assert_eq!(snapshot.resources().textures[&floating].mips[0].width, 4);
            assert_eq!(snapshot.resources().textures[&pinned].mips[0].width, 2);
            for version in [floating, pinned] {
                assert!(
                    snapshot
                        .resources()
                        .prepared
                        .mips(version, &snapshot.resources().textures[&version])
                        .is_some()
                );
            }
            assert!(matches!(
                snapshot.sources()[&floating],
                SceneSourceProvenance::Author {
                    dirty: true,
                    document_revision: 4,
                    ..
                }
            ));
            assert!(
                matches!(snapshot.sources()[&pinned], SceneSourceProvenance::Published { revision, .. } if revision==f.old)
            );
            assert!(
                f.port
                    .reads
                    .borrow()
                    .iter()
                    .all(|r| r.revision == f.old || r.revision == f.current)
            );
            assert!(
                f.port
                    .reads
                    .borrow()
                    .iter()
                    .filter(|r| r.role == "pixels")
                    .all(|r| r.expected_project_revision == Some(snapshot.key().project_revision))
            );
            snapshot
                .reauthorize(&f.port, Default::default())
                .await
                .unwrap();
            assert_eq!(before, f.port.baseline());
        }
    });
}

#[test]
fn author_material_rejects_pr_change_during_payload_and_retained_owner_after_change() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let snapshot = f
            .freeze(Default::default(), Default::default())
            .await
            .unwrap();
        *f.port.after_payload.borrow_mut() = Some(f.edit());
        let result = f.freeze(Default::default(), Default::default()).await;
        assert_eq!(result.err().unwrap().code(), Code::RevisionConflict);
        assert_eq!(
            snapshot
                .reauthorize(&f.port, Default::default())
                .await
                .unwrap_err()
                .code(),
            Code::RevisionConflict
        );
    });
}

#[test]
fn author_material_permissions_cancel_and_budget_fail_without_author_writes() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let before = f.port.baseline();
        for limits in [
            MaterialReadLimits {
                descriptor_bytes: 1,
                ..Default::default()
            },
            MaterialReadLimits {
                payload_bytes: 1,
                ..Default::default()
            },
            MaterialReadLimits {
                resources: 1,
                ..Default::default()
            },
        ] {
            assert_eq!(
                f.freeze(limits, Default::default())
                    .await
                    .err()
                    .unwrap()
                    .code(),
                Code::BudgetExceeded
            );
        }
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            f.freeze(Default::default(), context)
                .await
                .err()
                .unwrap()
                .code(),
            Code::Cancelled
        );
        let context = OperationContext::default();
        *f.port.cancel_on_authorization.borrow_mut() = Some(context.cancellation.clone());
        assert_eq!(
            f.freeze(Default::default(), context)
                .await
                .err()
                .unwrap()
                .code(),
            Code::Cancelled
        );
        assert_eq!(before, f.port.baseline());
        let snapshot = f
            .freeze(Default::default(), Default::default())
            .await
            .unwrap();
        f.deny().await;
        assert!(
            snapshot
                .reauthorize(&f.port, Default::default())
                .await
                .is_err()
        );
        assert_eq!(
            f.freeze(Default::default(), Default::default())
                .await
                .err()
                .unwrap()
                .code(),
            Code::PermissionDenied
        );
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn author_material_rejects_same_pr_cursor_change() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let old_pr = f.port.revision();
        *f.port.memory_after_author.borrow_mut() = Some(f.edit());
        assert_eq!(
            f.freeze(Default::default(), Default::default())
                .await
                .err()
                .unwrap()
                .code(),
            Code::RevisionConflict
        );
        assert_eq!(f.port.revision(), old_pr);
    });
}

/// A Host can lie consistently about a dependency while returning the exact real root.
/// The formal factory must compare with Project, not trust this reader's own hashes.
struct ForgedReader<'a> {
    base: &'a FrozenResourceReader<'a>,
    view: ResourceVersion,
    bytes: Vec<u8>,
    forge_catalog: bool,
    forge_payload: bool,
}
impl SceneSnapshotReadPort for ForgedReader<'_> {
    fn author<'a>(
        &'a self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
        max: u64,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        self.base.author(p, a, r, max, c)
    }
    fn catalog(&self, p: ProjectId, r: ProjectRevision) -> Result<SceneProjectionCatalog, Error> {
        let mut catalog = self.base.catalog(p, r)?;
        if self.forge_catalog {
            let hash = BlobId::for_bytes(&self.bytes);
            let SceneSourceProvenance::Author { fingerprint, .. } =
                catalog.provenance.get_mut(&self.view).unwrap()
            else {
                panic!()
            };
            *fingerprint = hash;
            let content = catalog
                .records
                .revisions
                .get_mut(&self.view.revision)
                .unwrap()
                .blobs
                .iter_mut()
                .find(|v| v.role == "content")
                .unwrap();
            content.blob = hash;
            content.len = self.bytes.len() as u64;
        }
        Ok(catalog)
    }
    fn check_generation(&self, p: ProjectId, r: ProjectRevision) -> Result<(), Error> {
        self.base.check_generation(p, r)
    }
    fn read<'a>(
        &'a self,
        p: ProjectId,
        view: ResourceVersion,
        role: &'a str,
        max: u64,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            let mut result = self.base.read(p, view, role, max, r, c).await?;
            if view == self.view {
                if role == "content" && !self.forge_payload {
                    result.bytes = self.bytes.clone();
                    result.blob = BlobId::for_bytes(&result.bytes);
                } else if role == "pixels" && self.forge_payload {
                    result.bytes[0] ^= 255;
                }
            }
            Ok(result)
        })
    }
}
fn formal_request(f: &Fixture) -> scene_editor::SceneSnapshotRequest {
    scene_editor::SceneSnapshotRequest {
        project: f.port.manifest.project_id,
        revision: f.port.revision(),
        limits: scene_editor::SceneSnapshotLimits {
            max_author_bytes: 8 * 1024 * 1024,
            max_descriptor_bytes: 8 * 1024 * 1024,
            max_resource_bytes: 64 * 1024 * 1024,
            max_resources: 128,
            max_blocks: 256,
            projection: Default::default(),
        },
        context: OperationContext::default(),
    }
}

#[test]
fn formal_author_material_rejects_correct_root_with_forged_texture_and_payload() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let baseline = f.port.baseline();
        let input = crate::run_input::resolve_asset(
            &f.port,
            f.material,
            f.port.revision(),
            crate::run_input::RunReadPolicy::ConfirmedAuthor,
            Default::default(),
            Default::default(),
        )
        .await
        .unwrap();
        let reader = FrozenResourceReader::build(&input, &f.port, input.root, true).unwrap();
        let view = *reader
            .versions
            .iter()
            .find(|(_, v)| v.asset == f.texture && v.pinned.is_none())
            .unwrap()
            .0;
        let mut doc =
            AssetDocument::decode(&input.assets[&input.floating[&f.texture]].bytes).unwrap();
        let AssetData::Texture(ref mut texture) = doc.data else {
            panic!()
        };
        texture.mips[0].width = 1;
        texture.mips[0].height = 4;
        let bytes = doc.encode().unwrap();
        let cache = Arc::new(editor_resources::resource_cache::ResourceCache::default());
        let good = scene_editor::AuthorMaterialResourceSnapshot::load_with_reader(
            &f.port,
            &reader,
            f.material,
            formal_request(&f),
            Some(cache.clone()),
        )
        .await
        .unwrap();
        assert_eq!(good.material().textures.len(), 2);
        for (forge_catalog, forge_payload) in [(true, false), (false, false), (false, true)] {
            let bad = ForgedReader {
                base: &reader,
                view,
                bytes: bytes.clone(),
                forge_catalog,
                forge_payload,
            };
            // A fresh cache exercises malicious payload bytes. The two header cases also
            // run with a warm legitimate cache, which cannot substitute for authorization.
            let selected = if forge_payload {
                Arc::new(editor_resources::resource_cache::ResourceCache::default())
            } else {
                cache.clone()
            };
            let result = scene_editor::AuthorMaterialResourceSnapshot::load_with_reader(
                &f.port,
                &bad,
                f.material,
                formal_request(&f),
                Some(selected),
            )
            .await;
            assert!(
                result.is_err(),
                "forged Host source passed formal qualification"
            );
        }
        good.reauthorize(&f.port, Default::default()).await.unwrap();
        assert_eq!(baseline, f.port.baseline());
        f.deny().await;
        assert!(good.reauthorize(&f.port, Default::default()).await.is_err());
        assert!(
            scene_editor::AuthorMaterialResourceSnapshot::load_with_reader(
                &f.port,
                &reader,
                f.material,
                formal_request(&f),
                Some(cache)
            )
            .await
            .is_err()
        );
    });
}
