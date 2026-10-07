use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectRevision, ProjectWorkingCopy};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn fixture() -> (
    Arc<AssetResourceSnapshot>,
    ProjectAuthorDocument,
    MaterialPreviewLease,
) {
    let mut ids = SequenceIdGenerator::new(8064021);
    let project = ids.generate();
    let root = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let tex = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let pixels: Arc<[u8]> = Arc::from([255, 128, 64, 255]);
    let blob = db::BlobId::for_bytes(&pixels);
    let texture = Arc::new(TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob,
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
    });
    let material = Arc::new(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.2, 0.5, 0.8, 1.],
            metallic: 0.2,
            roughness: 0.4,
            emissive: [2., 0., 0.],
            normal_scale: 1.,
            occlusion_strength: 1.,
        },
        alpha: AlphaMode::Mask { cutoff: 0.25 },
        double_sided: true,
        textures: vec![TextureBinding {
            id: LocalId::new("base").unwrap(),
            texture: AssetRef {
                asset: tex.asset,
                revision: Some(tex.revision),
            },
            usage: TextureUsage::BaseColor,
            color_space: ColorSpace::Srgb,
            channels: TextureChannels::Rgba,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::ClampToEdge,
                min: FilterMode::Linear,
                mag: FilterMode::Nearest,
                mip: None,
            },
        }],
    });
    let textures = BTreeMap::from([(tex, texture)]);
    let blocks = BTreeMap::from([(blob, pixels)]);
    let prepared = pollster::block_on(scene_editor::PreparedResources::prepare(
        Some(Arc::new(
            editor_resources::resource_cache::ResourceCache::default(),
        )),
        &BTreeMap::new(),
        &textures,
        &BTreeSet::from([tex]),
        &blocks,
        &cell_storage::OperationContext::default(),
    ))
    .unwrap();
    let base = Arc::new(AssetResourceSnapshot {
        project,
        project_revision: ProjectRevision::new(7),
        root,
        kind: db::AssetKind::Material,
        effects: Default::default(),
        models: BTreeMap::new(),
        materials: BTreeMap::from([(root, material.clone())]),
        textures,
        blocks,
        current_versions: BTreeMap::from([(root.asset, root), (tex.asset, tex)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared,
    });
    let author = ProjectAuthorDocument {
        project,
        project_revision: base.project_revision,
        asset: root.asset,
        saved_revision: Some(root.revision),
        document: ProjectWorkingCopy {
            domain: "cell.resource3d".into(),
            revision: 3,
            bytes: Arc::new(
                AssetDocument::new(AssetData::Material(material.as_ref().clone()))
                    .encode()
                    .unwrap(),
            ),
            dirty: true,
        },
        references: vec![cell_project::ProjectDomainAssetReference {
            asset: tex.asset,
            expected_kind: Some(db::AssetKind::Texture),
            pinned_revision: Some(tex.revision),
        }],
    };
    (
        base,
        author,
        MaterialPreviewLease {
            session_generation: 8,
            view_generation: 9,
        },
    )
}
pub(crate) fn candidate(author: &ProjectAuthorDocument) -> MaterialPreviewCandidate {
    let document = AssetDocument::decode(&author.document.bytes).unwrap();
    let AssetData::Material(material) = document.data else {
        panic!()
    };
    MaterialPreviewCandidate {
        version: MaterialAuthorVersion {
            project: author.project,
            asset: author.asset,
            project_revision: author.project_revision,
            author_revision: author.document.revision,
        },
        saved_revision: author.saved_revision,
        kind: MaterialPreviewSourceKind::Author,
        generation: 1,
        parameters: material.model,
    }
}
#[test]
fn qualification_rejects_wrong_owner_versions_lease_and_changed_author_closure() {
    let (base, author, lease) = fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let overlay = qualified.overlay(&candidate(&author)).unwrap();
    overlay.validate_source(&base, lease).unwrap();
    let mut wrong = author.clone();
    wrong.asset = SequenceIdGenerator::new(8064999).generate();
    assert!(QualifiedMaterialAuthor::new(&base, &wrong, lease).is_err());
    wrong = author.clone();
    wrong.project_revision = ProjectRevision::new(8);
    assert!(QualifiedMaterialAuthor::new(&base, &wrong, lease).is_err());
    wrong = author.clone();
    wrong.saved_revision = None;
    assert!(QualifiedMaterialAuthor::new(&base, &wrong, lease).is_err());
    let mut doc = AssetDocument::decode(&author.document.bytes).unwrap();
    let AssetData::Material(mat) = &mut doc.data else {
        panic!()
    };
    mat.alpha = AlphaMode::Blend;
    wrong = author.clone();
    wrong.document.bytes = Arc::new(doc.encode().unwrap());
    assert!(
        QualifiedMaterialAuthor::new(&base, &wrong, lease)
            .unwrap_err()
            .contains("Alpha")
    );
    let mut doc = AssetDocument::decode(&author.document.bytes).unwrap();
    let AssetData::Material(mat) = &mut doc.data else {
        panic!()
    };
    mat.textures[0].uv_set = 1;
    wrong = author.clone();
    wrong.document.bytes = Arc::new(doc.encode().unwrap());
    assert!(QualifiedMaterialAuthor::new(&base, &wrong, lease).is_err());
    assert!(
        overlay
            .validate_source(
                &base,
                MaterialPreviewLease {
                    session_generation: 99,
                    ..lease
                }
            )
            .is_err()
    );
    let mut changed_base = base.as_ref().clone();
    changed_base.materials.insert(
        base.root,
        Arc::new(base.materials[&base.root].as_ref().clone()),
    );
    assert!(
        overlay
            .validate_source(&Arc::new(changed_base), lease)
            .is_err()
    );
}
#[test]
fn hundred_candidates_share_fixed_metadata_and_reject_gpu_range_without_clamping() {
    let (base, author, lease) = fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let bytes = author.document.bytes.clone();
    let metadata = qualified.data.material.clone();
    let mut value = candidate(&author);
    value.kind = MaterialPreviewSourceKind::Draft;
    for n in 0..100 {
        value.generation += 1;
        if let MaterialModel::Pbr { roughness, .. } = &mut value.parameters {
            *roughness = n as f64 / 100.;
        }
        let overlay = qualified.overlay(&value).unwrap();
        assert!(Arc::ptr_eq(overlay.metadata(), &metadata));
        assert_eq!(
            overlay.metadata().textures,
            base.materials[&base.root].textures
        );
    }
    assert!(Arc::ptr_eq(&author.document.bytes, &bytes));
    let MaterialModel::Pbr { emissive, .. } = &mut value.parameters else {
        panic!()
    };
    *emissive = [1e100, 0., 0.];
    assert!(qualified.overlay(&value).unwrap_err().contains("f32"));
    let MaterialModel::Pbr { emissive, .. } = &value.parameters else {
        panic!()
    };
    assert_eq!(emissive[0], 1e100);
    let mut stale = value.clone();
    stale.version.author_revision += 1;
    assert!(qualified.overlay(&stale).is_err());
}

#[test]
fn exact_closure_owner_rejects_detached_clones_even_when_root_material_arc_is_unchanged() {
    let (base, author, lease) = fixture();
    let qualified = QualifiedMaterialAuthor::new(&base, &author, lease).unwrap();
    let overlay = qualified.overlay(&candidate(&author)).unwrap();
    let same_owner = base.clone();
    overlay.validate_source(&same_owner, lease).unwrap();
    for variation in 0..5 {
        let mut detached = base.as_ref().clone();
        match variation {
            0 => {} // Even an equal detached value is not the sealed owner.
            1 => detached.textures.clear(),
            2 => detached.current_versions.clear(),
            3 => detached.prepared = Default::default(),
            _ => detached.demand = cell_3d::display::ResourceDemand::GEOMETRY_ONLY,
        }
        assert!(Arc::ptr_eq(
            &detached.materials[&base.root],
            &base.materials[&base.root]
        ));
        let detached = Arc::new(detached);
        assert!(
            overlay
                .validate_source(&detached, lease)
                .unwrap_err()
                .contains("owner"),
            "case {variation} must not reuse root-only qualification"
        );
    }
}
