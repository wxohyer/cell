#![cfg(not(target_arch = "wasm32"))]
#[path = "support/material_proof_project.rs"]
mod support;
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext};
use db::*;
use scene_editor::{
    AuthorMaterialAnchor, MaterialDraftDependencies, MaterialDraftTextureReaders, SceneAuthorInput,
    SceneProjectionCatalog, SceneReadBlob, SceneSnapshotLimits, SceneSnapshotReadPort,
    SceneSnapshotRequest, SceneSourceProvenance, ThreeDResourceAdapter,
    resource_cache::ResourceCache,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::Arc,
};
use support::*;

#[derive(Clone, Copy, Default)]
enum Fault {
    #[default]
    None,
    Header,
    Payload,
    Provenance,
    Revoke,
    ChangeRoot,
    Cancel,
}
struct Reader {
    port: Arc<Port>,
    catalog: SceneProjectionCatalog,
    header: Vec<u8>,
    view: ResourceVersion,
    published: AssetRevisionId,
    fault: Cell<Fault>,
}
impl SceneSnapshotReadPort for Reader {
    fn author<'a>(
        &'a self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
        max: u64,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            let document = self
                .port
                .read_author_document(
                    ProjectAuthorDocumentRequest {
                        project: p,
                        asset: a,
                        expected_project_revision: r,
                        max_bytes: max,
                    },
                    c,
                )
                .await?;
            Ok(SceneAuthorInput {
                document,
                provenance: self.catalog.provenance[&self.view].clone(),
            })
        })
    }
    fn catalog(&self, _: ProjectId, _: ProjectRevision) -> Result<SceneProjectionCatalog, Error> {
        let mut c = self.catalog.clone();
        if matches!(self.fault.get(), Fault::Provenance) {
            if let SceneSourceProvenance::Author {
                document_revision, ..
            } = c.provenance.get_mut(&self.view).unwrap()
            {
                *document_revision += 1;
            }
        }
        Ok(c)
    }
    fn check_generation(&self, p: ProjectId, r: ProjectRevision) -> Result<(), Error> {
        self.port.authorize_asset_views(p, &[self.view.asset], r)
    }
    fn read<'a>(
        &'a self,
        p: ProjectId,
        v: ResourceVersion,
        role: &'a str,
        max: u64,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            if v != self.view {
                return Err(Error::new(
                    ProjectSessionErrorCode::InvalidTarget,
                    "test reader",
                    "view mismatch",
                ));
            }
            let mut result = if role == "content" {
                let bytes = if matches!(self.fault.get(), Fault::Header) {
                    let mut bytes = self.header.clone();
                    bytes.push(b' ');
                    bytes
                } else {
                    self.header.clone()
                };
                SceneReadBlob {
                    view: v,
                    role: role.into(),
                    blob: BlobId::for_bytes(&bytes),
                    bytes,
                }
            } else {
                let b = self
                    .port
                    .read_resource_blob(
                        ProjectResourceBlobRequest {
                            project: p,
                            asset: v.asset,
                            revision: self.published,
                            role: role.into(),
                            max_bytes: max,
                            expected_project_revision: Some(r),
                        },
                        c.clone(),
                    )
                    .await?;
                SceneReadBlob {
                    view: v,
                    role: role.into(),
                    blob: b.blob,
                    bytes: b.bytes,
                }
            };
            if role != "content" {
                match self.fault.get() {
                    Fault::Payload => result.bytes[0] ^= 255,
                    Fault::Revoke => self.port.use_denied.set(true),
                    Fault::ChangeRoot => self.port.change_root().await,
                    Fault::Cancel => c.cancellation.cancel(),
                    _ => {}
                }
            }
            Ok(result)
        })
    }
}
struct Fixture {
    port: Arc<Port>,
    readers: BTreeMap<(AssetId, Option<AssetRevisionId>), Reader>,
    refs: Vec<AssetRef>,
    cache: Arc<ResourceCache>,
}
impl MaterialDraftTextureReaders for Fixture {
    fn reader(&self, reference: AssetRef) -> Option<&dyn SceneSnapshotReadPort> {
        self.readers
            .get(&(reference.asset, reference.revision))
            .map(|r| r as &dyn SceneSnapshotReadPort)
    }
}
fn texture(pixels: &[u8], width: u32, height: u32) -> TextureAsset {
    TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width,
            height,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: pixels.len() as u64,
            }],
        }],
    }
}
impl Fixture {
    async fn new(unpublished: bool) -> Self {
        Self::with_root(unpublished, true).await
    }
    async fn with_root(unpublished: bool, repair: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(921148);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let denied = PrincipalContext::new(ids.generate());
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(project, "Draft Texture proof");
        for cap in ["project.view", "asset.view", "project.domain.edit"] {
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
        let root = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let old_bad = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let selected: AssetId = ids.generate();
        let old_pin = ids.generate();
        let new_pin = ids.generate();
        let private = ids.generate();
        let root_bytes = AssetDocument::new(AssetData::Material(material(Some(if repair {
            old_bad.asset
        } else {
            selected
        }))))
        .encode()
        .unwrap();
        add_saved(
            &mut catalog,
            &storage,
            &principal,
            root,
            AssetKind::Material,
            "Root.material",
            &root_bytes,
            None,
        );
        let bad = AssetDocument::new(AssetData::Texture(texture(&[255; 4], 1, 1)))
            .encode()
            .unwrap();
        add_saved(
            &mut catalog,
            &storage,
            &principal,
            old_bad,
            AssetKind::Texture,
            "OldBad.texture",
            &bad,
            None,
        );
        let a = [10; 16];
        let b = [30; 16];
        let old_bytes = AssetDocument::new(AssetData::Texture(texture(&a, 2, 2)))
            .encode()
            .unwrap();
        let new_bytes = AssetDocument::new(AssetData::Texture(texture(&b, 2, 2)))
            .encode()
            .unwrap();
        for (revision, bytes, pixels) in [(old_pin, &old_bytes, &a), (new_pin, &new_bytes, &b)] {
            add_saved(
                &mut catalog,
                &storage,
                &principal,
                ResourceVersion {
                    asset: selected,
                    revision,
                },
                AssetKind::Texture,
                "Selected.texture",
                bytes,
                Some(("pixels", pixels)),
            );
        }
        let author_texture = AssetDocument::new(AssetData::Texture(texture(
            if unpublished { &a } else { &b },
            1,
            4,
        )))
        .encode()
        .unwrap();
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for (asset, bytes, revision, dirty) in [
            (root.asset, root_bytes, 7, false),
            (selected, author_texture.clone(), 12, true),
        ] {
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "cell.resource3d".into(),
                    revision,
                    bytes: Arc::new(bytes),
                    dirty,
                },
            );
        }
        let mut core = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        core.register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        let port = Arc::new(Port {
            core: RefCell::new(core),
            principal,
            denied,
            root: root.asset,
            manifest: ProjectManifest::new(project, "Draft Texture proof"),
            use_denied: Cell::new(false),
            author_reads: Cell::new(0),
            payload_reads: Cell::new(0),
            change_after_read: Cell::new(false),
            deny_after_read: Cell::new(false),
            corrupt_response: Cell::new(false),
        });
        let refs = vec![
            AssetRef {
                asset: selected,
                revision: None,
            },
            AssetRef {
                asset: selected,
                revision: Some(old_pin),
            },
            AssetRef {
                asset: selected,
                revision: Some(new_pin),
            },
        ];
        let mut readers = BTreeMap::new();
        for reference in &refs {
            let (header, view, published, provenance) = if let Some(pin) = reference.revision {
                let bytes = if pin == old_pin {
                    old_bytes.clone()
                } else {
                    new_bytes.clone()
                };
                let provenance = SceneSourceProvenance::Published {
                    revision: pin,
                    content_hash: BlobId::for_bytes(&bytes),
                };
                (
                    bytes,
                    ResourceVersion {
                        asset: selected,
                        revision: pin,
                    },
                    pin,
                    provenance,
                )
            } else {
                (
                    author_texture.clone(),
                    ResourceVersion {
                        asset: selected,
                        revision: private,
                    },
                    new_pin,
                    SceneSourceProvenance::Author {
                        project_revision: port.core.borrow().revision(),
                        document_revision: 12,
                        fingerprint: BlobId::for_bytes(&author_texture),
                        dirty: true,
                        saved_revision: Some(new_pin),
                        author_cursor: port.author_cursor().unwrap(),
                    },
                )
            };
            let mut records = port.current_catalog().unwrap();
            records.assets.retain(|asset, _| *asset == selected);
            let mut record = records.revisions[&published].clone();
            records.revisions.clear();
            record.id = view.revision;
            record
                .blobs
                .iter_mut()
                .find(|b| b.role == "content")
                .map(|content| {
                    content.blob = BlobId::for_bytes(&header);
                    content.len = header.len() as u64;
                });
            records.revisions.insert(view.revision, record);
            records.assets.get_mut(&selected).unwrap().current_revision = Some(view.revision);
            readers.insert(
                (reference.asset, reference.revision),
                Reader {
                    port: port.clone(),
                    catalog: SceneProjectionCatalog {
                        records,
                        provenance: BTreeMap::from([(view, provenance)]),
                    },
                    header,
                    view,
                    published,
                    fault: Cell::new(Fault::None),
                },
            );
        }
        Self {
            port,
            readers,
            refs,
            cache: Arc::new(ResourceCache::default()),
        }
    }
    async fn anchor(&self) -> Arc<AuthorMaterialAnchor> {
        AuthorMaterialAnchor::load(
            self.port.as_ref(),
            self.port.root_key().await,
            OperationContext::default(),
        )
        .await
        .unwrap()
    }
    fn request(&self) -> SceneSnapshotRequest {
        SceneSnapshotRequest {
            project: self.port.manifest.project_id,
            revision: self.port.core.borrow().revision(),
            limits: SceneSnapshotLimits {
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
    async fn load(
        &self,
        anchor: &Arc<AuthorMaterialAnchor>,
        refs: &[AssetRef],
        previous: Option<&MaterialDraftDependencies>,
    ) -> Result<Arc<MaterialDraftDependencies>, Error> {
        MaterialDraftDependencies::load_with_readers(
            self.port.as_ref(),
            anchor,
            refs,
            self,
            self.request(),
            Some(self.cache.clone()),
            previous,
        )
        .await
    }
}

struct CompleteReader<'a> {
    root: Reader,
    texture: &'a Reader,
}
impl SceneSnapshotReadPort for CompleteReader<'_> {
    fn author<'a>(
        &'a self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
        max: u64,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        self.root.author(p, a, r, max, c)
    }
    fn catalog(&self, p: ProjectId, r: ProjectRevision) -> Result<SceneProjectionCatalog, Error> {
        let mut catalog = self.root.catalog(p, r)?;
        let texture = self.texture.catalog(p, r)?;
        catalog.records.assets.extend(texture.records.assets);
        catalog.records.revisions.extend(texture.records.revisions);
        catalog.provenance.extend(texture.provenance);
        Ok(catalog)
    }
    fn check_generation(&self, p: ProjectId, r: ProjectRevision) -> Result<(), Error> {
        self.root.check_generation(p, r)?;
        self.texture.check_generation(p, r)
    }
    fn read<'a>(
        &'a self,
        p: ProjectId,
        v: ResourceVersion,
        role: &'a str,
        max: u64,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        if v == self.root.view {
            self.root.read(p, v, role, max, r, c)
        } else {
            self.texture.read(p, v, role, max, r, c)
        }
    }
}
#[test]
fn author_reuse_keeps_real_root_owner_and_private_views_never_satisfy_published_pins() {
    pollster::block_on(async {
        let f = Fixture::with_root(false, false).await;
        let key = f.port.root_key().await;
        let author = f
            .port
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: key.project,
                    asset: key.asset,
                    expected_project_revision: key.project_revision,
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let view = ResourceVersion {
            asset: key.asset,
            revision: SequenceIdGenerator::new(920531).generate(),
        };
        let mut records = f.port.current_catalog().unwrap();
        records.assets.retain(|asset, _| *asset == key.asset);
        let mut record = records.revisions[&key.saved_revision.unwrap()].clone();
        records.revisions.clear();
        record.id = view.revision;
        let content = record
            .blobs
            .iter_mut()
            .find(|b| b.role == "content")
            .unwrap();
        content.blob = key.author_fingerprint;
        content.len = author.document.bytes.len() as u64;
        records.revisions.insert(view.revision, record);
        records.assets.get_mut(&key.asset).unwrap().current_revision = Some(view.revision);
        let root = Reader {
            port: f.port.clone(),
            catalog: SceneProjectionCatalog {
                records,
                provenance: BTreeMap::from([(
                    view,
                    SceneSourceProvenance::Author {
                        project_revision: key.project_revision,
                        document_revision: key.author_revision,
                        fingerprint: key.author_fingerprint,
                        dirty: key.dirty,
                        saved_revision: key.saved_revision,
                        author_cursor: key.author_cursor,
                    },
                )]),
            },
            header: author.document.bytes.as_ref().clone(),
            view,
            published: key.saved_revision.unwrap(),
            fault: Cell::new(Fault::None),
        };
        let reader = CompleteReader {
            root,
            texture: &f.readers[&(f.refs[0].asset, None)],
        };
        let complete = scene_editor::AuthorMaterialResourceSnapshot::load_with_reader(
            f.port.as_ref(),
            &reader,
            key.asset,
            f.request(),
            Some(f.cache.clone()),
        )
        .await
        .unwrap();
        let anchor = complete.anchor();
        assert_eq!(anchor.key(), &key);
        assert!(Arc::ptr_eq(anchor.material(), complete.material()));
        let calls = f.port.author_reads.get();
        let payloads = f.port.payload_reads.get();
        let reuse =
            MaterialDraftDependencies::reuse_author(&anchor, &complete, &[f.refs[0]]).unwrap();
        assert_eq!(f.port.author_reads.get(), calls);
        assert_eq!(f.port.payload_reads.get(), payloads);
        let private_view = reuse.resolve_texture(f.refs[0]).unwrap();
        let private_pin = AssetRef {
            asset: private_view.asset,
            revision: Some(private_view.revision),
        };
        assert!(
            MaterialDraftDependencies::reuse_author(&anchor, &complete, &[private_pin]).is_err()
        );
        reuse.validate_owner(&anchor).unwrap();
        drop(complete);
        assert!(reuse.validate_owner(&anchor).is_err());
    });
}

#[test]
fn draft_repair_reads_only_new_refs_keeps_dirty_and_two_pins_and_reuses_sealed_allocations() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let anchor = f.anchor().await;
        let before = f.port.core.borrow().state().clone();
        let history = f.port.history_state().unwrap();
        let proof = f.load(&anchor, &f.refs, None).await.unwrap();
        assert_eq!(proof.sources().count(), 3);
        assert_eq!(proof.stats().unique_raw_bytes, 32);
        assert_eq!(proof.stats().decoded_bytes, 48);
        let floating = proof.resolve_texture(f.refs[0]).unwrap();
        assert_eq!(proof.texture(floating).unwrap().mips[0].height, 4);
        assert_eq!(proof.decoded_mips(floating).unwrap()[0].bytes(), &[30; 16]);
        for reference in &f.refs[1..] {
            let view = proof.resolve_texture(*reference).unwrap();
            assert_eq!(view.revision, reference.revision.unwrap());
            assert_eq!(proof.texture(view).unwrap().mips[0].height, 2);
        }
        assert_eq!(
            proof
                .decoded_mips(proof.resolve_texture(f.refs[1]).unwrap())
                .unwrap()[0]
                .bytes(),
            &[10; 16]
        );
        assert_eq!(
            proof
                .decoded_mips(proof.resolve_texture(f.refs[2]).unwrap())
                .unwrap()[0]
                .bytes(),
            &[30; 16]
        );
        let reads = f.port.payload_reads.get();
        assert_eq!(reads, 2);
        let warm = f.load(&anchor, &f.refs, Some(&proof)).await.unwrap();
        assert_eq!(f.port.payload_reads.get(), reads);
        assert_eq!(warm.stats().payload_bytes_read, 0);
        for reference in &f.refs {
            let view = proof.resolve_texture(*reference).unwrap();
            assert!(Arc::ptr_eq(
                &proof.decoded_mips(view).unwrap(),
                &warm.decoded_mips(view).unwrap()
            ));
        }
        let before_reads = f.port.author_reads.get();
        let subset = proof.subset(&anchor, &[f.refs[0]]).unwrap();
        assert_eq!(subset.sources().count(), 1);
        assert_eq!(f.port.author_reads.get(), before_reads);
        assert_eq!(f.port.core.borrow().state(), &before);
        assert_eq!(f.port.history_state().unwrap(), history);
        let other_anchor = f.anchor().await;
        assert!(proof.validate_owner(&other_anchor).is_err());
        assert!(f.load(&other_anchor, &f.refs, Some(&proof)).await.is_err());
        f.port.use_denied.set(true);
        assert_eq!(
            warm.reauthorize(f.port.as_ref(), &anchor, OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
    });
}

#[test]
fn draft_fake_readers_cancel_revocation_and_publication_races_never_qualify() {
    pollster::block_on(async {
        for fault in [
            Fault::Header,
            Fault::Provenance,
            Fault::Payload,
            Fault::Revoke,
            Fault::ChangeRoot,
            Fault::Cancel,
        ] {
            let f = Fixture::new(false).await;
            let anchor = f.anchor().await;
            f.readers[&(f.refs[0].asset, None)].fault.set(fault);
            assert!(f.load(&anchor, &[f.refs[0]], None).await.is_err());
        }
        let f = Fixture::new(true).await;
        let anchor = f.anchor().await;
        assert!(f.load(&anchor, &[f.refs[0]], None).await.is_err());
        assert_eq!(
            f.port.payload_reads.get(),
            0,
            "unpublished role/hash rejected before decode"
        );
    });
}

#[test]
fn draft_shared_budgets_empty_repair_and_cache_none_are_explicit() {
    pollster::block_on(async {
        let f = Fixture::new(false).await;
        let anchor = f.anchor().await;
        let no_cache = MaterialDraftDependencies::load_with_readers(
            f.port.as_ref(),
            &anchor,
            &f.refs,
            &f,
            f.request(),
            None,
            None,
        )
        .await
        .unwrap_err();
        assert_eq!(no_cache.code(), ProjectSessionErrorCode::Unsupported);
        let empty = MaterialDraftDependencies::load_with_readers(
            f.port.as_ref(),
            &anchor,
            &[],
            &f,
            f.request(),
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(empty.sources().count(), 0);
        for budget in [15, 31, 47] {
            let mut request = f.request();
            request.limits.max_resource_bytes = budget;
            assert_eq!(
                MaterialDraftDependencies::load_with_readers(
                    f.port.as_ref(),
                    &anchor,
                    &f.refs,
                    &f,
                    request,
                    Some(f.cache.clone()),
                    None
                )
                .await
                .unwrap_err()
                .code(),
                ProjectSessionErrorCode::BudgetExceeded
            );
            assert_eq!(f.port.payload_reads.get(), 0);
        }
        let proof = f.load(&anchor, &f.refs, None).await.unwrap();
        let mut request = f.request();
        request.limits.max_descriptor_bytes = proof.stats().descriptor_bytes_read - 1;
        assert_eq!(
            MaterialDraftDependencies::load_with_readers(
                f.port.as_ref(),
                &anchor,
                &f.refs,
                &f,
                request,
                Some(f.cache.clone()),
                Some(&proof)
            )
            .await
            .unwrap_err()
            .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert!(f.load(&anchor, &vec![f.refs[0]; 8], None).await.is_err());
        let dedup = f
            .load(&anchor, &[f.refs[0], f.refs[0]], None)
            .await
            .unwrap();
        assert_eq!(dedup.sources().count(), 1);
    });
}
