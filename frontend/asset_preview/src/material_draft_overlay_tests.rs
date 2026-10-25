//! 使用真实 Project 支持的候选依赖，不手工伪造 Draft proof。
use super::*;
use cell_id::NamespacedIdGenerator;
use cell_project::*;
use cell_storage::OperationContext;
use scene_editor::{
    AuthorMaterialAnchor, MaterialDefinitionEdit, MaterialDraftDependencies,
    MaterialDraftTextureReaders, SceneAuthorInput, SceneProjectionCatalog, SceneReadBlob,
    SceneSnapshotLimits, SceneSnapshotReadPort, SceneSnapshotRequest, SceneSourceProvenance,
    resource_cache::ResourceCache,
};
use std::collections::BTreeMap;
/// 测试中的精确纹理读取器，借用真实项目端口与目录以构造封闭依赖。
struct Reader<'a> {
    port: &'a super::author_tests::Port,
    catalog: SceneProjectionCatalog,
    header: Vec<u8>,
    view: ResourceVersion,
    published: db::AssetRevisionId,
}
impl SceneSnapshotReadPort for Reader<'_> {
    fn author<'a>(
        &'a self,
        p: db::ProjectId,
        a: db::AssetId,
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
    fn catalog(
        &self,
        _: db::ProjectId,
        _: ProjectRevision,
    ) -> Result<SceneProjectionCatalog, ProjectSessionPortError> {
        Ok(self.catalog.clone())
    }
    fn check_generation(
        &self,
        p: db::ProjectId,
        r: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.port.authorize_asset_views(p, &[self.view.asset], r)
    }
    fn read<'a>(
        &'a self,
        p: db::ProjectId,
        v: ResourceVersion,
        role: &'a str,
        max: u64,
        r: ProjectRevision,
        c: OperationContext,
    ) -> ProjectSessionFuture<'a, SceneReadBlob> {
        Box::pin(async move {
            assert_eq!(v, self.view);
            if role == "content" {
                return Ok(SceneReadBlob {
                    view: v,
                    role: role.into(),
                    blob: db::BlobId::for_bytes(&self.header),
                    bytes: self.header.clone(),
                });
            }
            let blob = self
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
/// 测试纹理读取器集合，按资产和精确 pin 为草稿依赖提供来源。
struct Readers<'a>(BTreeMap<(db::AssetId, Option<db::AssetRevisionId>), Reader<'a>>);
impl MaterialDraftTextureReaders for Readers<'_> {
    fn reader(&self, reference: AssetRef) -> Option<&dyn SceneSnapshotReadPort> {
        self.0
            .get(&(reference.asset, reference.revision))
            .map(|reader| reader as &dyn SceneSnapshotReadPort)
    }
}
/// 完整材质草稿测试夹具，持有真实作者根、依赖、候选和预览租约。
pub(crate) struct Fixture {
    pub author: Arc<AuthorMaterialResourceSnapshot>,
    pub anchor: Arc<AuthorMaterialAnchor>,
    pub dependencies: Arc<MaterialDraftDependencies>,
    pub candidate: MaterialDefinitionPreviewCandidate,
    pub lease: MaterialPreviewLease,
}
impl Fixture {
    pub fn source(&self) -> MaterialPreviewSource {
        MaterialPreviewSource::Draft {
            anchor: self.anchor.clone(),
            dependencies: self.dependencies.clone(),
        }
    }
    pub fn overlay(
        &self,
        candidate: &MaterialDefinitionPreviewCandidate,
    ) -> Result<MaterialPreviewOverlay, String> {
        QualifiedMaterialDraft::new(
            &self.anchor,
            &self.dependencies,
            candidate,
            candidate.source_key.as_ref().map(|_| &self.author),
        )
        .map(QualifiedMaterialDraft::overlay)
    }
}
pub(crate) fn fixture() -> Fixture {
    pollster::block_on(async {
        let (saved, author, lease, port) = super::author_tests::fixture_with_pattern(true, true);
        let anchor = author.anchor();
        let key = anchor.key();
        let baseline = crate::material_inspector::MaterialDefinitionBaseline {
            version: crate::material_inspector::MaterialAuthorVersion {
                project: key.project,
                asset: key.asset,
                project_revision: key.project_revision,
                author_revision: key.author_revision,
            },
            author_cursor: key.author_cursor,
            saved_revision: key.saved_revision,
            dirty: key.dirty,
            author_fingerprint: key.author_fingerprint,
            lease,
        };
        let original = MaterialDefinitionPreviewCandidate {
            baseline,
            definition: MaterialDefinitionEdit::from_material(anchor.material()).unwrap(),
            source_key: Some(author.key().clone()),
            options_generation: 1,
            generation: 1,
            kind: MaterialPreviewSourceKind::Author,
        };
        let mut candidate = original.clone();
        candidate.kind = MaterialPreviewSourceKind::Draft;
        candidate.generation = 2;
        candidate.definition.textures[0].texture = saved.materials[&saved.root].textures[0].texture;
        candidate.definition.alpha = AlphaMode::Opaque;
        candidate.definition.double_sided = false;
        let mut readers = Readers(BTreeMap::new());
        let references = candidate
            .definition
            .textures
            .iter()
            .map(|binding| binding.texture)
            .collect::<Vec<_>>();
        for reference in &references {
            let mut records = port.current_catalog().unwrap();
            let published = reference
                .revision
                .or(records.assets[&reference.asset].current_revision)
                .unwrap();
            let (header, provenance, revision) = if let Some(pin) = reference.revision {
                let blob = port
                    .read_resource_blob(
                        ProjectResourceBlobRequest {
                            project: key.project,
                            asset: reference.asset,
                            revision: pin,
                            role: "content".into(),
                            max_bytes: 1024 * 1024,
                            expected_project_revision: Some(key.project_revision),
                        },
                        OperationContext::default(),
                    )
                    .await
                    .unwrap();
                (
                    blob.bytes,
                    SceneSourceProvenance::Published {
                        revision: pin,
                        content_hash: blob.blob,
                    },
                    pin,
                )
            } else {
                let a = port
                    .read_author_document(
                        ProjectAuthorDocumentRequest {
                            project: key.project,
                            asset: reference.asset,
                            expected_project_revision: key.project_revision,
                            max_bytes: 1024 * 1024,
                        },
                        OperationContext::default(),
                    )
                    .await
                    .unwrap();
                let hash = db::BlobId::for_bytes(&a.document.bytes);
                let private = NamespacedIdGenerator::new(reference.asset.into_raw())
                    .derive(format!("draft-test-{}", hash));
                (
                    a.document.bytes.as_ref().clone(),
                    SceneSourceProvenance::Author {
                        project_revision: a.project_revision,
                        document_revision: a.document.revision,
                        fingerprint: hash,
                        dirty: a.document.dirty,
                        saved_revision: a.saved_revision,
                        author_cursor: key.author_cursor,
                    },
                    private,
                )
            };
            let view = ResourceVersion {
                asset: reference.asset,
                revision,
            };
            records.assets.retain(|asset, _| *asset == reference.asset);
            let mut record = records.revisions[&published].clone();
            records.revisions.clear();
            record.id = revision;
            let content = record
                .blobs
                .iter_mut()
                .find(|b| b.role == "content")
                .unwrap();
            content.blob = db::BlobId::for_bytes(&header);
            content.len = header.len() as u64;
            records.revisions.insert(revision, record);
            records
                .assets
                .get_mut(&reference.asset)
                .unwrap()
                .current_revision = Some(revision);
            readers.0.insert(
                (reference.asset, reference.revision),
                Reader {
                    port: &port,
                    catalog: SceneProjectionCatalog {
                        records,
                        provenance: BTreeMap::from([(view, provenance)]),
                    },
                    header,
                    view,
                    published,
                },
            );
        }
        let dependencies = MaterialDraftDependencies::load_with_readers(
            &port,
            &anchor,
            &references,
            &readers,
            SceneSnapshotRequest {
                project: key.project,
                revision: key.project_revision,
                limits: SceneSnapshotLimits {
                    max_author_bytes: 8 * 1024 * 1024,
                    max_descriptor_bytes: 8 * 1024 * 1024,
                    max_resource_bytes: 64 * 1024 * 1024,
                    max_resources: 128,
                    max_blocks: 256,
                    projection: Default::default(),
                },
                context: OperationContext::default(),
            },
            Some(Arc::new(ResourceCache::default())),
            None,
        )
        .await
        .unwrap();
        Fixture {
            author,
            anchor,
            dependencies,
            candidate,
            lease,
        }
    })
}
#[test]
fn full_draft_uses_new_real_pixels_without_saved_root_and_rejects_owner_lease_key_mismatch() {
    let f = fixture();
    let source = f.source();
    assert!(source.snapshot_resources().is_none());
    source.validate().unwrap();
    let overlay = f.overlay(&f.candidate).unwrap();
    overlay.validate_render_source(&source, f.lease).unwrap();
    assert_eq!(
        overlay.metadata().textures[0].texture,
        f.candidate.definition.textures[0].texture
    );
    assert_ne!(
        overlay.metadata().textures[0].texture,
        f.anchor.material().textures[0].texture
    );
    assert_eq!(overlay.metadata().alpha, AlphaMode::Opaque);
    assert!(!overlay.metadata().double_sided);
    assert!(
        overlay
            .validate_render_source(&MaterialPreviewSource::Author(f.author.clone()), f.lease)
            .is_err()
    );
    assert!(
        overlay
            .validate_render_source(
                &source,
                MaterialPreviewLease {
                    view_generation: f.lease.view_generation + 1,
                    ..f.lease
                }
            )
            .is_err()
    );
    let other = f
        .dependencies
        .subset(
            &f.anchor,
            &f.candidate
                .definition
                .textures
                .iter()
                .map(|binding| binding.texture)
                .collect::<Vec<_>>(),
        )
        .unwrap();
    assert!(
        overlay
            .validate_render_source(
                &MaterialPreviewSource::Draft {
                    anchor: f.anchor.clone(),
                    dependencies: other
                },
                f.lease
            )
            .is_err()
    );
    let mut bad = f.candidate.clone();
    bad.baseline.author_fingerprint = db::BlobId::for_bytes(b"forged");
    assert!(f.overlay(&bad).is_err());
    let mut no_proof = f.candidate.clone();
    no_proof.source_key = None;
    assert!(
        QualifiedMaterialDraft::new(&f.anchor, &f.dependencies, &no_proof, Some(&f.author))
            .is_err()
    );
    QualifiedMaterialDraft::new(&f.anchor, &f.dependencies, &no_proof, None).unwrap();
}
#[test]
fn seven_role_typed_metadata_private_slots_keep_none_and_f64_without_author_mutation() {
    let f = fixture();
    let baseline = f.anchor.material().as_ref().clone();
    let mut candidate = f.candidate.clone();
    for (usage, color_space, channels) in [
        (
            TextureUsage::MetallicRoughness,
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        (
            TextureUsage::Normal,
            ColorSpace::Linear,
            TextureChannels::NormalRgbPositiveY,
        ),
        (
            TextureUsage::Occlusion,
            ColorSpace::Linear,
            TextureChannels::Red,
        ),
        (
            TextureUsage::Emissive,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
        (
            TextureUsage::SpecularWeight,
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        (
            TextureUsage::SpecularColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
    ] {
        let mut binding = candidate.definition.textures[0].clone();
        binding.existing_id = None;
        binding.usage = usage;
        binding.color_space = color_space;
        binding.channels = channels;
        candidate.definition.textures.push(binding);
    }
    candidate.definition.extensions.specular_color = [2., 0.123456789012345, 1.];
    candidate.definition.alpha = AlphaMode::Mask {
        cutoff: 0.123456789012345,
    };
    candidate.definition.double_sided = true;
    let overlay = f.overlay(&candidate).unwrap();
    assert_eq!(overlay.metadata().textures.len(), 7);
    assert!(
        candidate.definition.textures[1..]
            .iter()
            .all(|b| b.existing_id.is_none())
    );
    assert_eq!(f.anchor.material().as_ref(), &baseline);
    assert_eq!(overlay.metadata().alpha, candidate.definition.alpha);
    let mut bad = candidate.clone();
    bad.definition.extensions.specular_color[0] = 1e200;
    assert!(f.overlay(&bad).is_err());
    assert_eq!(bad.definition.extensions.specular_color[0], 1e200);
    let mut bad = candidate.clone();
    bad.definition.alpha = AlphaMode::Mask { cutoff: 1e-300 };
    assert!(f.overlay(&bad).is_err());
    let mut bad = candidate.clone();
    bad.definition.textures[0].transform.rotation = 1e200;
    assert!(f.overlay(&bad).is_err());
}
