//! 测试 proof 来自真实 ProjectResourceSession 权威支持的正式工厂。
use super::*;
use crate::material_data::{MaterialPreviewInput, MaterialPreviewSource};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetRevision, BlobId, ProjectId, ProjectManifest, ResourceCatalog};
use scene_editor::{
    SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob, SceneSnapshotReadPort,
    SceneSourceProvenance,
};
use std::{cell::RefCell, collections::BTreeMap};
type Error = ProjectSessionPortError;
type Authority = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
/// 测试中保留一份真实权威；RefCell guard 不跨异步读取存活。
struct AuthorityCell(RefCell<Option<Authority>>);
impl AuthorityCell {
    fn new(core: Authority) -> Self {
        Self(RefCell::new(Some(core)))
    }
    fn borrow(&self) -> std::cell::Ref<'_, Authority> {
        std::cell::Ref::map(self.0.borrow(), |core| {
            core.as_ref().expect("authority is in use")
        })
    }
    fn lease(&self) -> AuthorityLease<'_> {
        let core = { self.0.borrow_mut().take().expect("authority is in use") };
        AuthorityLease {
            slot: &self.0,
            core: Some(core),
        }
    }
}
/// 测试中暂取真实项目权威的作用域守卫，释放时归还原槽位。
struct AuthorityLease<'a> {
    slot: &'a RefCell<Option<Authority>>,
    core: Option<Authority>,
}
impl std::ops::Deref for AuthorityLease<'_> {
    type Target = Authority;
    fn deref(&self) -> &Authority {
        self.core.as_ref().unwrap()
    }
}
impl Drop for AuthorityLease<'_> {
    fn drop(&mut self) {
        let previous = self.slot.replace(self.core.take());
        assert!(
            previous.is_none(),
            "the same authority must be restored exactly once"
        );
    }
}
/// 材质资格测试的真实项目读取端口，保留授权、目录和精确资源头。
pub(crate) struct Port {
    authority: AuthorityCell,
    principal: PrincipalContext,
    manifest: ProjectManifest,
    catalog: SceneProjectionCatalog,
    headers: BTreeMap<ResourceVersion, Vec<u8>>,
    published: BTreeMap<ResourceVersion, db::AssetRevisionId>,
}
impl ProjectSessionQueryPort for Port {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.authority.borrow().state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(self.authority.borrow().history_state())
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        let a = self.authority.borrow();
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            a.state(),
            a.revision(),
            false,
        ))
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[AssetId],
        r: ProjectRevision,
    ) -> Result<(), Error> {
        self.authority
            .borrow()
            .authorize_asset_views(&self.principal, p, a, r)
    }
    fn read_asset_metadata(
        &self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
    ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
        Box::pin(async move {
            let authority = self.authority.lease();
            authority
                .read_asset_metadata(&self.principal, p, a, r)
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
            let authority = self.authority.lease();
            authority
                .read_author_document(&self.principal, &r, &c)
                .await
        })
    }
    fn read_resource_blob(
        &self,
        r: ProjectResourceBlobRequest,
        c: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let authority = self.authority.lease();
            authority.read_resource_blob(&self.principal, &r, &c).await
        })
    }
}
impl SceneSnapshotReadPort for Port {
    fn author<'a>(
        &'a self,
        p: ProjectId,
        a: AssetId,
        r: ProjectRevision,
        max: u64,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneAuthorInput> {
        Box::pin(async move {
            let document = ProjectSessionQueryPort::read_author_document(
                self,
                ProjectAuthorDocumentRequest {
                    project: p,
                    asset: a,
                    expected_project_revision: r,
                    max_bytes: max,
                },
                c,
            )
            .await?;
            let version = ResourceVersion {
                asset: a,
                revision: self.catalog.assets[&a].current_revision.unwrap(),
            };
            Ok(SceneAuthorInput {
                document,
                provenance: self.catalog.provenance[&version].clone(),
            })
        })
    }
    fn catalog(&self, _: ProjectId, _: ProjectRevision) -> Result<SceneProjectionCatalog, Error> {
        Ok(self.catalog.clone())
    }
    fn check_generation(&self, p: ProjectId, r: ProjectRevision) -> Result<(), Error> {
        self.authorize_asset_views(
            p,
            &self.catalog.assets.keys().copied().collect::<Vec<_>>(),
            r,
        )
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
            self.check_generation(p, r)?;
            if role == "content" {
                let bytes = self.headers[&v].clone();
                assert!(bytes.len() as u64 <= max);
                return Ok(SceneReadBlob {
                    view: v,
                    role: role.into(),
                    blob: BlobId::for_bytes(&bytes),
                    bytes,
                });
            }
            let blob = ProjectSessionQueryPort::read_resource_blob(
                self,
                ProjectResourceBlobRequest {
                    project: p,
                    asset: v.asset,
                    revision: self.published[&v],
                    role: role.into(),
                    max_bytes: max,
                    expected_project_revision: Some(r),
                },
                c,
            )
            .await?;
            Ok(SceneReadBlob {
                view: v,
                role: role.into(),
                blob: blob.blob,
                bytes: blob.bytes,
            })
        })
    }
}
fn path(s: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, s).unwrap()
}
fn store(storage: &MemoryStorage, bytes: &[u8]) -> BlobId {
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
pub(crate) fn fixture(
    new_binding: bool,
) -> (
    Arc<AssetResourceSnapshot>,
    Arc<AuthorMaterialResourceSnapshot>,
    MaterialPreviewLease,
) {
    let (saved, proof, lease, _) = fixture_with_port(new_binding);
    (saved, proof, lease)
}
pub(crate) fn fixture_with_port(
    new_binding: bool,
) -> (
    Arc<AssetResourceSnapshot>,
    Arc<AuthorMaterialResourceSnapshot>,
    MaterialPreviewLease,
    Port,
) {
    fixture_with_pattern(new_binding, false)
}
pub(crate) fn fixture_with_pattern(
    new_binding: bool,
    patterned_saved: bool,
) -> (
    Arc<AssetResourceSnapshot>,
    Arc<AuthorMaterialResourceSnapshot>,
    MaterialPreviewLease,
    Port,
) {
    pollster::block_on(async {
        let (base, _, lease) = super::tests::fixture();
        let mut saved = (*base).clone();
        if patterned_saved {
            let version = *saved.textures.keys().next().unwrap();
            let pixels: Arc<[u8]> = Arc::from([
                255, 128, 32, 255, 16, 220, 40, 255, 24, 32, 255, 255, 240, 240, 240, 255,
            ]);
            let hash = BlobId::for_bytes(&pixels);
            let mut texture = saved.textures[&version].as_ref().clone();
            texture.blocks[0].blob = hash;
            texture.blocks[0].len = 16;
            texture.mips[0].width = 2;
            texture.mips[0].height = 2;
            texture.mips[0].chunks[0].len = 16;
            saved.textures.insert(version, Arc::new(texture));
            saved.blocks.clear();
            saved.blocks.insert(hash, pixels);
            saved.prepared = scene_editor::PreparedResources::prepare(
                Some(Arc::new(
                    editor_resources::resource_cache::ResourceCache::default(),
                )),
                &BTreeMap::new(),
                &saved.textures,
                &std::collections::BTreeSet::from([version]),
                &saved.blocks,
                &OperationContext::default(),
            )
            .await
            .unwrap();
        }
        let mut saved_material = (*saved.materials[&saved.root]).clone();
        let mut params = saved_material.model.base_parameters().unwrap();
        params.base_color = [1.; 4];
        params.emissive = [0.; 3];
        saved_material.model.apply_base_parameters(params).unwrap();
        saved_material.alpha = AlphaMode::Opaque;
        saved_material.double_sided = false;
        saved
            .materials
            .insert(saved.root, Arc::new(saved_material.clone()));
        let old_ref = saved_material.textures[0].texture;
        let old_version = ResourceVersion {
            asset: old_ref.asset,
            revision: old_ref.revision.unwrap(),
        };
        let mut ids = SequenceIdGenerator::new(8814000);
        let principal = PrincipalContext::new(ids.generate());
        let new_tex: AssetId = ids.generate();
        let new_rev = ids.generate();
        let root_view = ResourceVersion {
            asset: saved.root.asset,
            revision: ids.generate(),
        };
        let new_view = ResourceVersion {
            asset: new_tex,
            revision: ids.generate(),
        };
        let pixels = vec![16, 40, 255, 255];
        let hash = BlobId::for_bytes(&pixels);
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: hash,
                len: 4,
            }],
            mips: vec![TextureMip {
                width: 1,
                height: 1,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 4,
                }],
            }],
        };
        let mut material = saved_material.clone();
        if new_binding {
            material.textures[0].texture = AssetRef {
                asset: new_tex,
                revision: None,
            };
            material.alpha = AlphaMode::Mask { cutoff: 0.25 };
            material.double_sided = true;
        }
        let author_bytes = AssetDocument::new(AssetData::Material(material))
            .encode()
            .unwrap();
        let root_bytes = AssetDocument::new(AssetData::Material(saved_material))
            .encode()
            .unwrap();
        let old_texture =
            AssetDocument::new(AssetData::Texture((*saved.textures[&old_version]).clone()))
                .encode()
                .unwrap();
        let new_texture = AssetDocument::new(AssetData::Texture(texture))
            .encode()
            .unwrap();
        let storage = MemoryStorage::default();
        let mut catalog = ResourceCatalog::new(saved.project, "Author preview fixture");
        for cap in ["project.view", "asset.view"] {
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
        let data = [
            (saved.root, AssetKind::Material, "Root.material", root_bytes),
            (old_version, AssetKind::Texture, "Old.texture", old_texture),
            (
                ResourceVersion {
                    asset: new_tex,
                    revision: new_rev,
                },
                AssetKind::Texture,
                "New.texture",
                new_texture,
            ),
        ];
        for (version, kind, name, bytes) in &data {
            let content = store(&storage, bytes);
            let mut blobs = vec![db::BlobReference {
                role: "content".into(),
                blob: content,
                len: bytes.len() as u64,
            }];
            if kind == &AssetKind::Texture {
                let raw = if version.asset == new_tex {
                    pixels.as_slice()
                } else {
                    saved.blocks.values().next().unwrap().as_ref()
                };
                blobs.push(db::BlobReference {
                    role: "pixels".into(),
                    blob: store(&storage, raw),
                    len: raw.len() as u64,
                });
            }
            catalog.assets.insert(
                version.asset,
                serde_json::from_value(serde_json::json!({"id":version.asset,"kind":kind,
                "path":name,"display_name":name,"tags":[],"current_revision":version.revision,
                "created_at":"2026-10-08T00:00:00Z","updated_at":"2026-10-08T00:00:00Z"}))
                .unwrap(),
            );
            catalog.revisions.insert(version.revision,serde_json::from_value::<AssetRevision>(serde_json::json!({
                "id":version.revision,"asset_id":version.asset,"parent":null,"author":principal.principal(),
                "created_at":"2026-10-08T00:00:00Z","message":"fixture saved","blobs":blobs})).unwrap());
            storage
                .write_atomic(
                    &path(&format!("Content/{name}")),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            saved.root.asset,
            ProjectWorkingCopy {
                domain: "cell.resource3d".into(),
                revision: if new_binding { 2 } else { 1 },
                bytes: Arc::new(author_bytes).into(),
                dirty: true,
            },
        );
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
        let revision = authority.revision();
        saved.project_revision = revision;
        let root_author = authority
            .read_author_document(
                &principal,
                &ProjectAuthorDocumentRequest {
                    project: saved.project,
                    asset: saved.root.asset,
                    expected_project_revision: revision,
                    max_bytes: 8 * 1024 * 1024,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        let selected = if new_binding { new_view } else { old_version };
        let mut projection = authority.state().catalog.clone();
        projection
            .assets
            .retain(|id, _| *id == saved.root.asset || *id == selected.asset);
        projection.revisions.clear();
        let mut sources = BTreeMap::new();
        let mut headers = BTreeMap::new();
        let mut published = BTreeMap::new();
        for (view, saved_version, author) in [
            (root_view, saved.root.revision, Some(root_author)),
            (
                selected,
                if new_binding {
                    new_rev
                } else {
                    old_version.revision
                },
                if new_binding {
                    Some(
                        authority
                            .read_author_document(
                                &principal,
                                &ProjectAuthorDocumentRequest {
                                    project: saved.project,
                                    asset: new_tex,
                                    expected_project_revision: revision,
                                    max_bytes: 8 * 1024 * 1024,
                                },
                                &OperationContext::default(),
                            )
                            .await
                            .unwrap(),
                    )
                } else {
                    None
                },
            ),
        ] {
            let mut record = authority.state().catalog.revisions[&saved_version].clone();
            record.id = view.revision;
            let bytes = if let Some(author) = author {
                let bytes = author.document.bytes.as_ref().clone();
                let hash = BlobId::for_bytes(&bytes);
                sources.insert(
                    view,
                    SceneSourceProvenance::Author {
                        project_revision: revision,
                        document_revision: author.document.revision,
                        fingerprint: hash,
                        dirty: author.document.dirty,
                        saved_revision: author.saved_revision,
                        author_cursor: None,
                    },
                );
                let content = record
                    .blobs
                    .iter_mut()
                    .find(|b| b.role == "content")
                    .unwrap();
                content.blob = hash;
                content.len = bytes.len() as u64;
                bytes
            } else {
                let bytes = data
                    .iter()
                    .find(|(v, _, _, _)| v.asset == view.asset)
                    .unwrap()
                    .3
                    .clone();
                sources.insert(
                    view,
                    SceneSourceProvenance::Published {
                        revision: saved_version,
                        content_hash: BlobId::for_bytes(&bytes),
                    },
                );
                bytes
            };
            projection
                .assets
                .get_mut(&view.asset)
                .unwrap()
                .current_revision = Some(view.revision);
            projection.revisions.insert(view.revision, record);
            headers.insert(view, bytes);
            published.insert(view, saved_version);
        }
        let port = Port {
            manifest: ProjectManifest::new(saved.project, "Author preview fixture"),
            authority: AuthorityCell::new(authority),
            principal,
            catalog: SceneProjectionCatalog {
                records: projection,
                provenance: sources,
            },
            headers,
            published,
        };
        let before = port.authority.borrow().history_state();
        let proof = AuthorMaterialResourceSnapshot::load_with_reader(
            &port,
            &port,
            saved.root.asset,
            scene_editor::SceneSnapshotRequest {
                project: saved.project,
                revision,
                limits: scene_editor::SceneSnapshotLimits {
                    max_author_bytes: 8 * 1024 * 1024,
                    max_descriptor_bytes: 8 * 1024 * 1024,
                    max_resource_bytes: 64 * 1024 * 1024,
                    max_resources: 128,
                    max_blocks: 256,
                    projection: Default::default(),
                },
                context: Default::default(),
            },
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::default(),
            )),
        )
        .await
        .unwrap();
        assert_eq!(before, port.authority.borrow().history_state());
        (Arc::new(saved), proof, lease, port)
    })
}
pub(crate) fn candidate(proof: &AuthorMaterialResourceSnapshot) -> MaterialPreviewCandidate {
    let key = proof.key();
    MaterialPreviewCandidate {
        version: MaterialAuthorVersion {
            project: key.project,
            asset: key.asset,
            project_revision: key.project_revision,
            author_revision: key.author_revision,
        },
        saved_revision: key.saved_revision,
        kind: MaterialPreviewSourceKind::Author,
        generation: 1,
        parameters: proof.material().model.base_parameters().unwrap(),
    }
}

#[test]
fn sealed_author_qualification_uses_complete_owner_key_and_real_reference_mapping() {
    let (saved, proof, lease) = fixture(true);
    let qualified = QualifiedMaterialAuthor::from_author_snapshot(&proof, lease).unwrap();
    let candidate = candidate(&proof);
    assert!(qualified.overlay(&candidate).is_err());
    let overlay = qualified.overlay_author(&candidate, proof.key()).unwrap();
    let input = MaterialPreviewInput {
        source: MaterialPreviewSource::Author(proof.clone()),
        model: None,
    };
    overlay
        .validate_render_source(&input.source, lease)
        .unwrap();
    assert_ne!(
        overlay.metadata().textures,
        saved.materials[&saved.root].textures
    );
    assert_eq!(overlay.metadata().alpha, AlphaMode::Mask { cutoff: 0.25 });
    assert!(overlay.metadata().double_sided);
    let reference = overlay.metadata().textures[0].texture;
    assert!(reference.revision.is_none());
    let view = proof.resolve_texture(reference).unwrap();
    assert_eq!(
        Some(view),
        proof
            .resources()
            .current_versions
            .get(&reference.asset)
            .copied()
    );
    let mut stale = proof.key().clone();
    stale.closure_fingerprint = BlobId::for_bytes(b"old closure");
    assert!(qualified.overlay_author(&candidate, &stale).is_err());
    let clone = Arc::new(proof.as_ref().clone()); // resources Arc 和键相同，但完整 proof owner 不同。
    assert!(Arc::ptr_eq(clone.resources(), proof.resources()));
    assert!(
        overlay
            .validate_render_source(&MaterialPreviewSource::Author(clone), lease)
            .is_err()
    );
    assert!(overlay.validate_source(proof.resources(), lease).is_err());
    assert!(
        overlay
            .validate_render_source(
                &input.source,
                MaterialPreviewLease {
                    view_generation: lease.view_generation + 1,
                    ..lease
                }
            )
            .is_err()
    );
}
