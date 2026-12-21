use super::*;
use crate::{material_preview::geometry, render_recipe_data::*, render_recipe_inspector::*};
use cell_3d::{asset::*, projection::*, render_recipe::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectRevision;
use math::Vec2;
use render::three_d::*;
use scene_editor::AssetResourceSnapshot;
use std::collections::BTreeMap;
fn model() -> Arc<AssetResourceSnapshot> {
    let mut m = geometry::cylinder();
    let mat = geometry::version();
    let slot = LocalId::new("source-material").unwrap();
    m.model.document.material_slots.push(MaterialSlot {
        id: slot.clone(),
        material: Some(AssetRef {
            asset: mat.asset,
            revision: Some(mat.revision),
        }),
    });
    m.model.document.meshes[0].primitives[0].material_slot = Some(slot);
    let mut prims = BTreeMap::new();
    for primitive in &m.model.document.meshes[0].primitives {
        prims.insert(
            PrimitiveKey {
                model: m.model.version,
                primitive: primitive.id.clone(),
            },
            Arc::new(
                m.model
                    .document
                    .decode_verified_primitive(&primitive.id, 4 * 1024 * 1024, |_| {
                        Some(m.bytes.as_ref())
                    })
                    .unwrap(),
            ),
        );
    }
    Arc::new(AssetResourceSnapshot {
        project: SystemIdGenerator.generate(),
        project_revision: ProjectRevision::new(7),
        root: m.model.version,
        kind: db::AssetKind::Model,
        effects: Default::default(),
        model_animations: Default::default(),
        models: BTreeMap::from([(m.model.version, Arc::new(m.model.document.clone()))]),
        materials: BTreeMap::from([(
            mat,
            Arc::new(MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [0.8, 0.6, 0.3, 1.],
                    metallic: 0.2,
                    roughness: 0.3,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: PbrExtensions::NEUTRAL,
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: vec![],
            }),
        )]),
        textures: Default::default(),
        blocks: BTreeMap::from([(m.model.document.blocks[0].blob, m.bytes)]),
        current_versions: BTreeMap::from([
            (m.model.version.asset, m.model.version),
            (mat.asset, mat),
        ]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: editor_resources::PreparedResources::from_verified(prims, Default::default()),
    })
}
fn data(source: Arc<AssetResourceSnapshot>, value: f32) -> Arc<RecipePreviewData> {
    let mut d = RenderRecipeAsset::new().definition();
    d.source = RecipeSource::Model {
        model: AssetRef {
            asset: source.root.asset,
            revision: Some(source.root.revision),
        },
    };
    d.settings.camera.position = [2., 1.5, 4.];
    d.settings.output.size = [128, 128];
    d.settings.lighting = RecipeLighting::None;
    let environment = if value == 0. {
        RecipePreviewEnvironmentKey::Black
    } else {
        d.environment = RecipeEnvironment::Builtin {
            profile: RecipeBuiltinEnvironment::NeutralStudio,
        };
        RecipePreviewEnvironmentKey::BuiltinNeutral
    };
    let key = RecipePreviewKey {
        baseline: RecipePreviewBaseline {
            author_cursor: None,
            saved_revision: None,
            dirty: false,
            content_hash: db::BlobId::for_bytes(b"fixture recipe author"),
        },
        version: RecipeAuthorVersion {
            project: source.project,
            asset: SystemIdGenerator.generate(),
            project_revision: source.project_revision,
            author_revision: 3,
        },
        lease: RecipeViewLease {
            session_generation: 1,
            view_generation: 2,
        },
        options_generation: 1,
        candidate_generation: 1,
        kind: RecipeCandidateKind::Author,
        model: source.root,
        environment,
    };
    Arc::new(
        RecipePreviewData::new(
            key,
            Arc::new(d),
            source,
            None,
            Arc::new(
                PreparedEnvironment::prepare(1, 1, &[[value; 3]], Default::default(), &|| false)
                    .unwrap(),
            ),
        )
        .unwrap(),
    )
}
#[test]
fn recipe_capability_and_exact_model_environment_identity_are_explicit() {
    let source = model();
    let baseline = data(source.clone(), 0.04);
    assert!(baseline.capability().ready());
    assert!(baseline.capability().text().contains("光栅不执行"));
    let mut d = baseline.definition().clone();
    d.settings.stage = RecipeStage::Floor;
    let unsupported = RecipePreviewData::new(
        baseline.key().clone(),
        Arc::new(d),
        source.clone(),
        None,
        baseline.prepared_environment().clone(),
    )
    .unwrap();
    assert!(!unsupported.capability().ready());
    let mut key = baseline.key().clone();
    key.model.revision = SystemIdGenerator.generate();
    assert!(
        RecipePreviewData::new(
            key,
            Arc::new(baseline.definition().clone()),
            source.clone(),
            None,
            baseline.prepared_environment().clone()
        )
        .is_err()
    );
    let black = data(source, 0.);
    assert_ne!(
        black.prepared_environment().digest(),
        baseline.prepared_environment().digest()
    );
    assert!(
        RecipePreviewData::new(
            black.key().clone(),
            Arc::new(black.definition().clone()),
            black.model().clone(),
            None,
            baseline.prepared_environment().clone()
        )
        .is_err()
    );
}
#[test]
fn fixed_camera_keeps_exact_origin_and_exposure_without_fit_or_clamp() {
    let source = model();
    let base = data(source, 0.04);
    let mut d = base.definition().clone();
    d.settings.camera.origin = [f64::from_bits(0x43ab_cdef_1234_5678), 0., -0.];
    d.settings.output.exposure_ev = 10.;
    let a = RecipePreviewData::new(
        base.key().clone(),
        Arc::new(d),
        base.model().clone(),
        None,
        base.prepared_environment().clone(),
    )
    .unwrap();
    let controls = a.raster_settings().unwrap();
    assert_eq!(controls.exposure, 1024.);
    let c = fixed_camera_from_recipe(&controls.camera, Vec2::splat(128.)).unwrap();
    assert_eq!(
        c.origin.map(f64::to_bits),
        a.definition().settings.camera.origin.map(f64::to_bits)
    );
    let mut m = ModelPreview::default();
    m.set_recipe_raster(Some(controls)).unwrap();
    assert!(!m.fit_requested);
}
#[test]
fn source_retirement_drops_output_key_and_candidate_changes_keep_same_model_owner() {
    let source = model();
    let base = data(source, 0.04);
    let mut preview = RenderRecipePreview::default();
    preview.set_data(Some(base.clone()));
    let old = preview.key().unwrap().clone();
    let mut d = base.definition().clone();
    d.settings.output.exposure_ev = 1.;
    let mut key = old.clone();
    key.kind = RecipeCandidateKind::Draft;
    key.candidate_generation += 1;
    let draft = Arc::new(
        RecipePreviewData::new(
            key.clone(),
            Arc::new(d),
            base.model().clone(),
            None,
            base.prepared_environment().clone(),
        )
        .unwrap(),
    );
    assert!(Arc::ptr_eq(draft.model(), base.model()));
    assert!(Arc::ptr_eq(
        draft.prepared_environment(),
        base.prepared_environment()
    ));
    preview.set_data(Some(draft));
    assert_eq!(preview.key(), Some(&key));
    assert!(preview.rendered_key().is_none());
    preview.set_data(Some(base));
    assert_eq!(preview.key(), Some(&old));
    preview.invalidate("授权已失效");
    assert!(preview.key().is_none());
    assert!(preview.rendered_key().is_none());
    assert!(preview.pending_clear);
}

#[test]
fn complete_baseline_and_same_key_different_definition_cannot_reuse_output() {
    let base = data(model(), 0.04);
    let mut preview = RenderRecipePreview::default();
    preview.set_data(Some(base.clone()));
    let mut d = base.definition().clone();
    d.settings.output.exposure_ev = 1.;
    let forged = Arc::new(
        RecipePreviewData::new(
            base.key().clone(),
            Arc::new(d),
            base.model().clone(),
            None,
            base.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(forged));
    assert!(preview.key().is_none());
    assert!(preview.pending_clear);
    assert!(preview.error().unwrap().contains("不同配方"));
    let mut key = base.key().clone();
    key.baseline.content_hash = db::BlobId::for_bytes(b"different accepted author");
    key.baseline.dirty = true;
    let changed = Arc::new(
        RecipePreviewData::new(
            key.clone(),
            Arc::new(base.definition().clone()),
            base.model().clone(),
            None,
            base.prepared_environment().clone(),
        )
        .unwrap(),
    );
    preview.set_data(Some(changed));
    assert_eq!(preview.key(), Some(&key));
    assert!(preview.rendered_key().is_none());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn clean_floating_model_and_hdr_install_from_frozen_exact_roots_without_current_map_fabrication() {
    let base = data(model(), 0.04);
    let exact = hdr(&base);
    let mut definition = exact.definition().clone();
    if let RecipeSource::Model { model } = &mut definition.source {
        model.revision = None;
    }
    if let RecipeEnvironment::Texture { texture, .. } = &mut definition.environment {
        texture.revision = None;
    }
    let mut model = exact.model().as_ref().clone();
    model.current_versions.remove(&model.root.asset);
    let mut environment = exact.environment_snapshot().unwrap().as_ref().clone();
    environment.current_versions.remove(&environment.root.asset);
    let original = definition.clone();
    let mut key = exact.key().clone();
    key.baseline.dirty = false;
    key.kind = RecipeCandidateKind::Author;
    let installed = RecipePreviewData::new(
        key.clone(),
        Arc::new(definition),
        Arc::new(model),
        Some(Arc::new(environment)),
        exact.prepared_environment().clone(),
    )
    .unwrap();
    assert_eq!(installed.definition(), &original);
    assert_eq!(installed.model().root, key.model);
    assert!(
        !installed
            .model()
            .current_versions
            .contains_key(&key.model.asset)
    );
    assert!(
        !installed
            .environment_snapshot()
            .unwrap()
            .current_versions
            .contains_key(&installed.environment_snapshot().unwrap().root.asset)
    );
    assert!(installed.capability().ready());
}

#[test]
fn raster_approximation_feedback_reads_existing_materials_without_admitting_or_editing() {
    let baseline = model();
    let original = baseline.materials.values().next().unwrap().as_ref().clone();
    assert!(raster_approximation_text([&original]).is_none());
    for (which, expected) in [(0, "玻璃"), (1, "各向异性"), (2, "布料光泽"), (3, "次表面")]
    {
        let mut material = original.clone();
        let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
            panic!()
        };
        match which {
            0 => {
                extensions.transmission.factor = 1.;
                extensions.transmission.profile = PbrTransmissionProfile::Solid;
            }
            1 => extensions.anisotropy.strength = 0.5,
            2 => {
                extensions.sheen.weight = 0.5;
                extensions.sheen.tint = [1.; 3];
            }
            _ => extensions.subsurface.weight = 0.5,
        }
        let before = material.clone();
        let text = raster_approximation_text([&material]).unwrap();
        assert!(text.contains(expected) && text.contains("近似"));
        assert!(!text.contains("LTC"));
        assert_eq!(material, before);
        let mut snapshot = (*baseline).clone();
        let key = *snapshot.materials.keys().next().unwrap();
        snapshot.materials.insert(key, Arc::new(material));
        let feedback = data(Arc::new(snapshot), 0.04);
        assert!(feedback.capability().ready()); // 展示不改变原能力判断。
        assert!(feedback.raster_capability_text().contains(expected));
        assert!(feedback.raster_capability_text().contains('\n'));
        let mut definition = feedback.definition().clone();
        definition.settings.stage = RecipeStage::Floor;
        let unavailable = RecipePreviewData::new(
            feedback.key().clone(),
            Arc::new(definition),
            feedback.model().clone(),
            None,
            feedback.prepared_environment().clone(),
        )
        .unwrap();
        assert!(!unavailable.capability().ready());
        assert!(unavailable.raster_capability_text().contains("不可用"));
        assert!(!unavailable.raster_capability_text().contains("实时近似"));
    }
    let mut dormant = original.clone();
    let MaterialModel::Pbr { extensions, .. } = &mut dormant.model else {
        panic!()
    };
    extensions.anisotropy.rotation = 0.5;
    extensions.sheen.roughness = 0.2;
    extensions.subsurface.radius = [2.; 3];
    assert!(raster_approximation_text([&dormant]).is_none());
    assert_eq!(
        baseline.materials.values().next().unwrap().as_ref(),
        &original
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn hdr(base: &Arc<RecipePreviewData>) -> Arc<RecipePreviewData> {
    // 精确规范 half proof；大于 1 的 RGB 保留为辐射值。
    let bytes: Arc<[u8]> = vec![
        0, 0x40, 0, 0x34, 0, 0x34, 0, 0x3c, 0, 0x34, 0, 0x40, 0, 0x34, 0, 0x3c,
    ]
    .into();
    let version = geometry::version();
    let block = DataBlock {
        role: "pixels/0".into(),
        blob: db::BlobId::for_bytes(&bytes),
        len: 16,
    };
    let t = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![block.clone()],
        mips: vec![TextureMip {
            width: 2,
            height: 1,
            chunks: vec![BlobSpan {
                role: block.role.clone(),
                offset: 0,
                len: 16,
            }],
        }],
    };
    let proof = Arc::new(t.decode_verified_mips(1024, |_| Some(&bytes)).unwrap());
    let prepared = Arc::new(
        render::three_d::environment_texture::prepare_environment_from_texture(
            &proof,
            Default::default(),
            Default::default(),
            48 * 1024 * 1024,
            &|| false,
        )
        .unwrap(),
    );
    let env = Arc::new(AssetResourceSnapshot {
        project: base.key().version.project,
        project_revision: base.key().version.project_revision,
        root: version,
        kind: db::AssetKind::Texture,
        effects: Default::default(),
        model_animations: Default::default(),
        models: Default::default(),
        materials: Default::default(),
        textures: BTreeMap::from([(version, Arc::new(t.clone()))]),
        blocks: BTreeMap::from([(block.blob, bytes)]),
        current_versions: BTreeMap::from([(version.asset, version)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: editor_resources::PreparedResources::from_verified(
            Default::default(),
            BTreeMap::from([(version, proof)]),
        ),
    });
    let mut d = base.definition().clone();
    d.environment = RecipeEnvironment::Texture {
        texture: AssetRef {
            asset: version.asset,
            revision: Some(version.revision),
        },
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    let mut key = base.key().clone();
    key.candidate_generation += 1;
    key.kind = RecipeCandidateKind::Draft;
    key.environment = RecipePreviewEnvironmentKey::Texture {
        version,
        content_hash: db::BlobId::for_bytes(
            &AssetDocument::new(AssetData::Texture(t.clone()))
                .encode()
                .unwrap(),
        ),
        mip_fingerprint: t.mip_fingerprint().unwrap(),
    };
    Arc::new(
        RecipePreviewData::new(key, Arc::new(d), base.model().clone(), Some(env), prepared)
            .unwrap(),
    )
}
