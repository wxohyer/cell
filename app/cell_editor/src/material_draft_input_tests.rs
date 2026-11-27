//! The transport delegates bytes, permissions, authors and revision ownership to real Project Core.
use super::*;
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, Storage, StorageScheme, VirtualPath};
use db::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
type Core = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
type HeaderRead = (AssetId, Option<AssetRevisionId>, u64, u64);

/// The asynchronous operation owns the sole Core, not a lock guard. Returning
/// early or cancelling the future restores that same authority to its slot.
struct CoreCheckout<'a> {
    owner: &'a Mutex<Option<Core>>,
    core: Option<Core>,
}
impl std::ops::Deref for CoreCheckout<'_> {
    type Target = Core;
    fn deref(&self) -> &Core {
        self.core.as_ref().expect("owned fixture Core")
    }
}
impl std::ops::DerefMut for CoreCheckout<'_> {
    fn deref_mut(&mut self) -> &mut Core {
        self.core.as_mut().expect("owned fixture Core")
    }
}
impl Drop for CoreCheckout<'_> {
    fn drop(&mut self) {
        let mut slot = self.owner.lock().unwrap();
        assert!(slot.is_none(), "fixture Core already returned");
        *slot = self.core.take();
    }
}
struct Port {
    core: Arc<Mutex<Option<Core>>>,
    principal: PrincipalContext,
    denied: PrincipalContext,
    manifest: ProjectManifest,
    no_io: AtomicBool,
    deny: AtomicBool,
    author_reads: AtomicUsize,
    payload_reads: AtomicUsize,
    headers: Mutex<Vec<HeaderRead>>,
    cancel_payload: Mutex<Option<cell_storage::CancellationToken>>,
    change_after_author: AtomicBool,
    root: AssetId,
}
impl Port {
    fn checkout(&self) -> Result<CoreCheckout<'_>, Error> {
        let core = self
            .core
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| error(Code::Busy, "fixture Core is executing another operation"))?;
        Ok(CoreCheckout {
            owner: &self.core,
            core: Some(core),
        })
    }
    fn bound(&self) -> &PrincipalContext {
        if self.deny.load(Ordering::Relaxed) {
            &self.denied
        } else {
            &self.principal
        }
    }
    fn io(&self) -> Result<(), Error> {
        if self.no_io.load(Ordering::Relaxed) {
            Err(error(Code::Internal, "fast path performed forbidden IO"))
        } else {
            Ok(())
        }
    }
    fn baseline(
        &self,
    ) -> (
        ProjectRevision,
        ProjectHistoryState,
        ProjectResourceState,
        Vec<u8>,
    ) {
        let c = self.checkout().unwrap();
        (
            c.revision(),
            c.history_state(),
            c.state().clone(),
            c.storage()
                .read(&path(".cell/HEAD.json"), &OperationContext::default())
                .unwrap(),
        )
    }
    async fn read_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
        saved: bool,
    ) -> Result<ProjectResourceBlob, Error> {
        self.io()?;
        let result = {
            let authority = self.checkout()?;
            if saved {
                authority
                    .read_saved_publication_blob(self.bound(), &r, &c)
                    .await?
            } else {
                authority.read_resource_blob(self.bound(), &r, &c).await?
            }
        };
        if r.role == "content" {
            self.headers.lock().unwrap().push((
                r.asset,
                Some(r.revision),
                r.max_bytes,
                result.bytes.len() as u64,
            ));
        } else {
            self.payload_reads.fetch_add(1, Ordering::Relaxed);
            if let Some(token) = self.cancel_payload.lock().unwrap().take() {
                token.cancel();
            }
        }
        Ok(result)
    }
    async fn change(&self) {
        let mut c = self.checkout().unwrap();
        let request = ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: c.revision(),
            principal: self.principal.clone(),
            label: "actual concurrent root rename".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: self.root },
                name: "Changed.cellmaterial".into(),
            },
        };
        assert_eq!(
            c.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
    }
}
impl ProjectSessionAdapterPort for Port {
    fn register_domain_adapter(&self, _: Arc<dyn ProjectDomainAdapter>) -> Result<(), Error> {
        panic!("wrapper cannot register authorities")
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, Error> {
        Ok(1)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, Error> {
        Ok(vec!["cell.resource3d".into()])
    }
}
impl ProjectSessionCommandPort for Port {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("wrapper cannot write Project")
    }
}
impl ProjectSessionExternalPort for Port {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        panic!("wrapper cannot reload writer")
    }
}
impl ProjectSessionQueryPort for Port {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        self.io()?;
        Ok(self.checkout()?.state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.checkout()?.history_state())
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, Error> {
        Ok(Some(self.checkout()?.edit_cursor()))
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        let c = self.checkout()?;
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            c.state(),
            c.revision(),
            false,
        ))
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), Error> {
        self.checkout()?
            .authorize_asset_views(self.bound(), p, a, r)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            self.io()?;
            self.checkout()?
                .read_asset_metadata(self.bound(), p, a, r)
                .await
                .map_err(|e| Error::from_command("fixture metadata", e.code, e.message))
        })
    }
    fn read_author_document(
        &self,
        r: ProjectAuthorDocumentRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.io()?;
            let result = {
                self.checkout()?
                    .read_author_document(self.bound(), &r, &c)
                    .await?
            };
            self.author_reads.fetch_add(1, Ordering::Relaxed);
            self.headers.lock().unwrap().push((
                r.asset,
                None,
                r.max_bytes,
                result.document.bytes.len() as u64,
            ));
            if self.change_after_author.swap(false, Ordering::Relaxed) {
                self.change().await;
            }
            Ok(result)
        })
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        expected: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            self.io()?;
            self.checkout()?
                .saved_publication_snapshot(self.bound(), project, expected)
                .await
        })
    }
    fn read_saved_publication_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move { self.read_blob(r, c, true).await })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move { self.read_blob(r, c, false).await })
    }
}
fn path(p: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, p).unwrap()
}
fn store(s: &MemoryStorage, b: &[u8]) -> BlobId {
    let id = BlobId::for_bytes(b);
    let hex = id.hex();
    s.write_atomic(
        &path(&format!(".cell/objects/{}/{hex}", &hex[..2])),
        b,
        &OperationContext::default(),
    )
    .unwrap();
    id
}
fn saved(
    c: &mut ResourceCatalog,
    s: &MemoryStorage,
    p: &PrincipalContext,
    v: ResourceVersion,
    name: &str,
    doc: AssetDocument,
    payload: Option<&[u8]>,
) {
    let bytes = doc.encode().unwrap();
    let now = c.created_at;
    let mut blobs = vec![BlobReference {
        role: "content".into(),
        blob: store(s, &bytes),
        len: bytes.len() as u64,
    }];
    if let Some(b) = payload {
        blobs.push(BlobReference {
            role: "pixels".into(),
            blob: store(s, b),
            len: b.len() as u64,
        });
    }
    c.assets.insert(
        v.asset,
        AssetRecord {
            id: v.asset,
            kind: doc.kind(),
            path: AssetPath::new(name).unwrap(),
            display_name: name.into(),
            tags: Default::default(),
            current_revision: Some(v.revision),
            created_at: now,
            updated_at: now,
        },
    );
    c.revisions.insert(
        v.revision,
        AssetRevision {
            id: v.revision,
            asset_id: v.asset,
            parent: None,
            author: p.principal(),
            created_at: now,
            message: "real fixture".into(),
            blobs,
        },
    );
    s.write_atomic(
        &path(&format!("Content/{name}")),
        &bytes,
        &OperationContext::default(),
    )
    .unwrap();
}
fn texture(pixels: &[u8], w: u32, h: u32) -> TextureAsset {
    TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: w,
            height: h,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    }
}
fn binding(reference: AssetRef, usage: TextureUsage, id: &str) -> TextureBinding {
    TextureBinding {
        id: LocalId::new(id).unwrap(),
        texture: reference,
        usage,
        color_space: if matches!(usage, TextureUsage::BaseColor | TextureUsage::Emissive) {
            ColorSpace::Srgb
        } else {
            ColorSpace::Linear
        },
        channels: match usage {
            TextureUsage::BaseColor => TextureChannels::Rgba,
            TextureUsage::Normal => TextureChannels::NormalRgbPositiveY,
            _ => TextureChannels::Rgb,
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
fn material() -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.8, 0.3, 0.1, 1.],
            metallic: 0.,
            roughness: 0.5,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }
}
struct Fixture {
    port: Arc<Port>,
    root: AssetId,
    selected: AssetId,
    old: AssetRevisionId,
    new: AssetRevisionId,
    definition: MaterialDefinitionEdit,
}
impl Fixture {
    async fn new(bad_old: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(99_421_305);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let denied = PrincipalContext::new(ids.generate());
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Material Draft wrapper");
        for cap in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.resource.rename",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let selected = ids.generate();
        let old = ids.generate();
        let new = ids.generate();
        saved(
            &mut catalog,
            &storage,
            &principal,
            ResourceVersion {
                asset: selected,
                revision: old,
            },
            "Selected.celltexture",
            AssetDocument::new(AssetData::Texture(texture(&[10; 16], 2, 2))),
            Some(&[10; 16]),
        );
        saved(
            &mut catalog,
            &storage,
            &principal,
            ResourceVersion {
                asset: selected,
                revision: new,
            },
            "Selected.celltexture",
            AssetDocument::new(AssetData::Texture(texture(&[30; 16], 2, 2))),
            Some(&[30; 16]),
        );
        let bad = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        saved(
            &mut catalog,
            &storage,
            &principal,
            bad,
            "Bad.celltexture",
            AssetDocument::new(AssetData::Texture(texture(&[255; 4], 1, 1))),
            None,
        );
        let root = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut body = material();
        body.textures.push(binding(
            AssetRef {
                asset: if bad_old { bad.asset } else { selected },
                revision: None,
            },
            TextureUsage::BaseColor,
            "original",
        ));
        let root_bytes = AssetDocument::new(AssetData::Material(body.clone()))
            .encode()
            .unwrap();
        saved(
            &mut catalog,
            &storage,
            &principal,
            root,
            "Root.cellmaterial",
            AssetDocument::new(AssetData::Material(body.clone())),
            None,
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            root.asset,
            ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: 7,
                bytes: Arc::new(root_bytes).into(),
                dirty: false,
            },
        );
        state.working_copies.insert(
            selected,
            ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: 12,
                bytes: Arc::new(
                    AssetDocument::new(AssetData::Texture(texture(&[30; 16], 1, 4)))
                        .encode()
                        .unwrap(),
                )
                .into(),
                dirty: true,
            },
        );
        let mut core = Core::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        core.register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
            .unwrap();
        let port = Arc::new(Port {
            core: Arc::new(Mutex::new(Some(core))),
            principal,
            denied,
            manifest: ProjectManifest::new(project, "Material Draft wrapper"),
            no_io: AtomicBool::new(false),
            deny: AtomicBool::new(false),
            author_reads: AtomicUsize::new(0),
            payload_reads: AtomicUsize::new(0),
            headers: Mutex::new(Vec::new()),
            cancel_payload: Mutex::new(None),
            change_after_author: AtomicBool::new(false),
            root: root.asset,
        });
        let mut definition = MaterialDefinitionEdit::from_material(&body).unwrap();
        definition.textures.clear();
        for (reference, usage, id) in [
            (
                AssetRef {
                    asset: selected,
                    revision: None,
                },
                TextureUsage::BaseColor,
                "float",
            ),
            (
                AssetRef {
                    asset: selected,
                    revision: Some(old),
                },
                TextureUsage::Normal,
                "old",
            ),
            (
                AssetRef {
                    asset: selected,
                    revision: Some(new),
                },
                TextureUsage::Emissive,
                "new",
            ),
        ] {
            let mut edit =
                scene_editor::MaterialTextureBindingEdit::from(&binding(reference, usage, id));
            edit.existing_id = None;
            definition.textures.push(edit);
        }
        Self {
            port,
            root: root.asset,
            selected,
            old,
            new,
            definition,
        }
    }
    fn session(&self) -> ProjectSessionHandle {
        self.port.clone()
    }
    async fn key(&self) -> AuthorMaterialRootKey {
        let session = self.session();
        let project = session.manifest().project_id;
        let revision =
            ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
        let a = session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: self.root,
                    expected_project_revision: revision,
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        AuthorMaterialRootKey {
            project,
            project_revision: revision,
            author_cursor: session.author_cursor().unwrap(),
            asset: self.root,
            author_revision: a.document.revision,
            author_fingerprint: BlobId::for_bytes(&a.document.bytes),
            saved_revision: a.saved_revision,
            dirty: a.document.dirty,
        }
    }
    async fn request(&self) -> MaterialDraftInputRequest {
        MaterialDraftInputRequest {
            root: self.key().await,
            definition: Arc::new(self.definition.clone()),
        }
    }
}
fn cache() -> Arc<ResourceCache> {
    Arc::new(ResourceCache::default())
}
#[test]
fn pending_core_checkout_returns_busy_and_cancellation_restores_authority() {
    use std::future::Future;
    pollster::block_on(async {
        let fixture = Fixture::new(false).await;
        let before = fixture.port.baseline();
        let mut operation = Box::pin(async {
            let core = fixture.port.checkout().unwrap();
            std::future::pending::<()>().await;
            drop(core);
        });
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(operation.as_mut().poll(&mut context).is_pending());
        assert!(fixture.port.core.try_lock().unwrap().is_none());
        assert_eq!(
            fixture.port.current_catalog().unwrap_err().code(),
            Code::Busy
        );
        assert_eq!(fixture.port.author_cursor().unwrap_err().code(), Code::Busy);
        drop(operation);
        assert_eq!(fixture.port.baseline(), before);
    });
}
#[test]
fn actual_core_repair_dirty_and_two_pins_share_one_budget_and_preserve_history() {
    pollster::block_on(async {
        let f = Fixture::new(true).await;
        let session = f.session();
        let request = f.request().await;
        let before = f.port.baseline();
        let shared = cache();
        let input = freeze_material_draft_input(
            &session,
            request,
            MaterialReadLimits::default(),
            OperationContext::default(),
            shared.clone(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(input.sources().count(), 3);
        assert_eq!(input.statistics().unique_raw_bytes, 32);
        assert_eq!(input.statistics().decoded_bytes, 48);
        assert_eq!(f.port.payload_reads.load(Ordering::Relaxed), 2);
        for (pin, expected) in [
            (Some(f.old), [10; 16]),
            (Some(f.new), [30; 16]),
            (None, [30; 16]),
        ] {
            let reference = AssetRef {
                asset: f.selected,
                revision: pin,
            };
            let v = input.dependencies().resolve_texture(reference).unwrap();
            if let Some(pin) = pin {
                assert_eq!(v.revision, pin);
            } else {
                assert_ne!(v.revision, f.new);
                assert!(input.sources().any(|s| s.view == v
                    && matches!(
                        s.provenance,
                        scene_editor::SceneSourceProvenance::Author { dirty: true, .. }
                    )));
            }
            assert_eq!(
                input.dependencies().decoded_mips(v).unwrap()[0].bytes(),
                &expected
            );
        }
        let header_total = input.statistics().anchor_descriptor_bytes
            + input.statistics().prefrozen_descriptor_bytes
            + input.statistics().factory_descriptor_bytes;
        assert!(header_total <= 8 * 1024 * 1024);
        assert_eq!(f.port.baseline(), before);
        let reads = f.port.payload_reads.load(Ordering::Relaxed);
        let warm = freeze_material_draft_input(
            &session,
            f.request().await,
            MaterialReadLimits::default(),
            OperationContext::default(),
            shared,
            Some(&input),
        )
        .await
        .unwrap();
        assert!(Arc::ptr_eq(input.anchor(), warm.anchor()));
        assert_eq!(f.port.payload_reads.load(Ordering::Relaxed), reads);
        assert_eq!(warm.statistics().payload_bytes_read, 0);
        assert_eq!(f.port.baseline(), before);
    })
}
#[test]
fn actual_core_fast_100_has_zero_io_and_rejects_owner_refs_permission_and_cancel() {
    pollster::block_on(async {
        let f = Fixture::new(true).await;
        let session = f.session();
        let shared = cache();
        let input = freeze_material_draft_input(
            &session,
            f.request().await,
            MaterialReadLimits::default(),
            OperationContext::default(),
            shared.clone(),
            None,
        )
        .await
        .unwrap();
        let before = f.port.baseline();
        let reads = (
            f.port.author_reads.load(Ordering::Relaxed),
            f.port.payload_reads.load(Ordering::Relaxed),
        );
        let prepared = shared.stats().preparations;
        f.port.no_io.store(true, Ordering::Relaxed);
        for n in 0..100 {
            let mut d = f.definition.clone();
            d.base.roughness = n as f64 / 100.;
            let next = derive_material_draft_input(
                &session,
                input.root_key(),
                Arc::new(d),
                &shared,
                &input,
                &OperationContext::default(),
            )
            .unwrap();
            assert!(Arc::ptr_eq(next.anchor(), input.anchor()));
            assert!(Arc::ptr_eq(next.dependencies(), input.dependencies()));
            assert_eq!(
                next.statistics().anchor_descriptor_bytes
                    + next.statistics().prefrozen_descriptor_bytes
                    + next.statistics().factory_descriptor_bytes
                    + next.statistics().payload_bytes_read,
                0
            );
        }
        assert_eq!(shared.stats().preparations, prepared);
        assert_eq!(
            (
                f.port.author_reads.load(Ordering::Relaxed),
                f.port.payload_reads.load(Ordering::Relaxed)
            ),
            reads
        );
        assert_eq!(
            derive_material_draft_input(
                &session,
                input.root_key(),
                Arc::new(f.definition.clone()),
                &cache(),
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        let mut d = f.definition.clone();
        d.textures.remove(0);
        assert_eq!(
            derive_material_draft_input(
                &session,
                input.root_key(),
                Arc::new(d),
                &shared,
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::Unsupported
        );
        let mut root = input.root_key().clone();
        root.author_fingerprint = BlobId::for_bytes(b"foreign root");
        assert_eq!(
            derive_material_draft_input(
                &session,
                &root,
                Arc::new(f.definition.clone()),
                &shared,
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        f.port.deny.store(true, Ordering::Relaxed);
        assert_eq!(
            derive_material_draft_input(
                &session,
                input.root_key(),
                Arc::new(f.definition.clone()),
                &shared,
                &input,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::PermissionDenied
        );
        f.port.deny.store(false, Ordering::Relaxed);
        let ctx = OperationContext::default();
        ctx.cancellation.cancel();
        assert_eq!(
            derive_material_draft_input(
                &session,
                input.root_key(),
                Arc::new(f.definition.clone()),
                &shared,
                &input,
                &ctx
            )
            .err()
            .unwrap()
            .code(),
            Code::Cancelled
        );
        f.port.no_io.store(false, Ordering::Relaxed);
        assert_eq!(f.port.baseline(), before);
    })
}

#[test]
fn actual_core_total_headers_remaining_and_aggregate_decoded_budget_fail_before_pixels() {
    pollster::block_on(async {
        let f = Fixture::new(true).await;
        let session = f.session();
        let shared = cache();
        let good = freeze_material_draft_input(
            &session,
            f.request().await,
            MaterialReadLimits::default(),
            OperationContext::default(),
            shared,
            None,
        )
        .await
        .unwrap();
        let cap = good.statistics().anchor_descriptor_bytes
            + good.statistics().prefrozen_descriptor_bytes;
        let req = f.request().await;
        f.port.headers.lock().unwrap().clear();
        let pixels = f.port.payload_reads.load(Ordering::Relaxed);
        let failure = freeze_material_draft_input(
            &session,
            req,
            MaterialReadLimits {
                descriptor_bytes: cap,
                ..Default::default()
            },
            OperationContext::default(),
            cache(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(failure.code(), Code::BudgetExceeded);
        let mut remaining = cap;
        for (_, _, max, bytes) in f.port.headers.lock().unwrap().iter() {
            assert!(*max <= remaining);
            remaining = remaining.checked_sub(*bytes).unwrap();
        }
        assert_eq!(remaining, 0);
        assert_eq!(f.port.payload_reads.load(Ordering::Relaxed), pixels);
        let bad = freeze_material_draft_input(
            &session,
            f.request().await,
            MaterialReadLimits {
                payload_bytes: 47,
                ..Default::default()
            },
            OperationContext::default(),
            cache(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(bad.code(), Code::BudgetExceeded);
        assert_eq!(f.port.payload_reads.load(Ordering::Relaxed), pixels);
        let mut oversized = f.definition.clone();
        oversized.textures.extend(f.definition.textures.clone());
        oversized.textures.extend(f.definition.textures.clone());
        assert_eq!(
            freeze_material_draft_input(
                &session,
                MaterialDraftInputRequest {
                    root: f.key().await,
                    definition: Arc::new(oversized)
                },
                MaterialReadLimits::default(),
                OperationContext::default(),
                cache(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::BudgetExceeded
        );
        let mut empty = f.definition.clone();
        empty.textures.clear();
        let no_pixels = freeze_material_draft_input(
            &session,
            MaterialDraftInputRequest {
                root: f.key().await,
                definition: Arc::new(empty),
            },
            MaterialReadLimits::default(),
            OperationContext::default(),
            cache(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(no_pixels.sources().count(), 0);
        assert_eq!(no_pixels.statistics().unique_raw_bytes, 0);
        assert_eq!(f.port.payload_reads.load(Ordering::Relaxed), pixels);
    })
}
#[test]
fn actual_core_wrong_pins_kinds_mid_root_change_and_payload_cancellation_reject() {
    pollster::block_on(async {
        let f = Fixture::new(true).await;
        let session = f.session();
        let before = f.port.baseline();
        let mut r = f.request().await;
        let unrelated = r.root.saved_revision;
        r.definition = Arc::new({
            let mut d = f.definition.clone();
            d.textures[1].texture.revision = unrelated;
            d
        });
        assert_eq!(
            freeze_material_draft_input(
                &session,
                r,
                MaterialReadLimits::default(),
                OperationContext::default(),
                cache(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::InvalidTarget
        );
        let mut r = f.request().await;
        r.definition = Arc::new({
            let mut d = f.definition.clone();
            d.textures[0].texture.asset = f.root;
            d
        });
        assert_eq!(
            freeze_material_draft_input(
                &session,
                r,
                MaterialReadLimits::default(),
                OperationContext::default(),
                cache(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::InvalidTarget
        );
        assert_eq!(f.port.baseline(), before);
        let ctx = OperationContext::default();
        *f.port.cancel_payload.lock().unwrap() = Some(ctx.cancellation.clone());
        assert_eq!(
            freeze_material_draft_input(
                &session,
                f.request().await,
                MaterialReadLimits::default(),
                ctx,
                cache(),
                None
            )
            .await
            .err()
            .unwrap()
            .code(),
            Code::Cancelled
        );
        assert_eq!(f.port.baseline(), before);
        let r = f.request().await;
        f.port.change_after_author.store(true, Ordering::Relaxed);
        let result = freeze_material_draft_input(
            &session,
            r,
            MaterialReadLimits::default(),
            OperationContext::default(),
            cache(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(result.code(), Code::RevisionConflict);
    })
}
#[test]
fn actual_author_begin_same_refs_is_zero_io_and_subsequent_foreign_handle_cannot_derive() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let session = f.session();
        let shared = cache();
        let author = crate::frozen_resource_input::freeze_author_material(
            session.as_ref(),
            f.root,
            f.key().await.project_revision,
            MaterialReadLimits::default(),
            OperationContext::default(),
            Some(shared.clone()),
        )
        .await
        .unwrap();
        let definition = Arc::new(
            MaterialDefinitionEdit::from_material(author.qualified_source().material()).unwrap(),
        );
        let root = author.key().root_key();
        f.port.no_io.store(true, Ordering::Relaxed);
        let begin = reuse_material_draft_input_from_author(
            &session,
            &root,
            definition.clone(),
            &shared,
            author.qualified_source(),
            &OperationContext::default(),
        )
        .unwrap();
        assert_eq!(
            begin.statistics().anchor_descriptor_bytes
                + begin.statistics().prefrozen_descriptor_bytes
                + begin.statistics().factory_descriptor_bytes,
            0
        );
        assert!(Arc::ptr_eq(
            begin.anchor().material(),
            author.qualified_source().material()
        ));
        let mut changed = (*definition).clone();
        changed.textures.clear();
        assert_eq!(
            reuse_material_draft_input_from_author(
                &session,
                &root,
                Arc::new(changed),
                &shared,
                author.qualified_source(),
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::Unsupported
        );
        assert_eq!(
            reuse_material_draft_input_from_author(
                &session,
                &root,
                definition.clone(),
                &cache(),
                author.qualified_source(),
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        let foreign: ProjectSessionHandle = Arc::new(Port {
            core: f.port.core.clone(),
            principal: f.port.principal.clone(),
            denied: f.port.denied.clone(),
            manifest: f.port.manifest.clone(),
            no_io: AtomicBool::new(true),
            deny: AtomicBool::new(false),
            author_reads: AtomicUsize::new(0),
            payload_reads: AtomicUsize::new(0),
            headers: Mutex::new(Vec::new()),
            cancel_payload: Mutex::new(None),
            change_after_author: AtomicBool::new(false),
            root: f.root,
        });
        // Both ports reach the same real Core state; the already frozen input binds its exact handle.
        assert_eq!(
            derive_material_draft_input(
                &foreign,
                &root,
                definition,
                &shared,
                &begin,
                &OperationContext::default()
            )
            .err()
            .unwrap()
            .code(),
            Code::RevisionConflict
        );
        // A bare domain Author proof has no Session creation witness: the Host separately guards
        // Begin origin, so this test deliberately makes no false cross-Session claim about reuse.
    })
}
