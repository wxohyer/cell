use super::*;
use cell_3d::{animation::*, skinning::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
mod gpu;

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn verify_loaded_on_gpu(data: &crate::model_data::ModelPreviewData) {
    gpu::verify_loaded_on_gpu(data);
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn benchmark_loaded_on_gpu(data: &crate::model_data::ModelPreviewData, round: usize) {
    gpu::benchmark_loaded_on_gpu(data, round);
}

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn mesh_snapshot(skinned: bool) -> Arc<AssetResourceSnapshot> {
    let mut mesh = geometry::cylinder();
    if skinned {
        let mut bytes = mesh.bytes.to_vec();
        let count = mesh.model.document.meshes[0].primitives[0].positions.count;
        let role = mesh.model.document.blocks[0].role.clone();
        let mut append = |format: ElementFormat, values: Vec<u8>| {
            let offset = bytes.len() as u64;
            let len = values.len() as u64;
            bytes.extend(values);
            TypedStream {
                format,
                count,
                stride: format.size() as u32,
                chunks: vec![BlobSpan {
                    role: role.clone(),
                    offset,
                    len,
                }],
            }
        };
        mesh.model.document.meshes[0].primitives[0].joints =
            Some(append(ElementFormat::U16x4, vec![0; count as usize * 8]));
        mesh.model.document.meshes[0].primitives[0].weights = Some(append(
            ElementFormat::F32x4,
            [1_f32, 0., 0., 0.]
                .repeat(count as usize)
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        ));
        mesh.model.document.blocks[0] = DataBlock {
            role,
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        };
        mesh.bytes = bytes.into();
        mesh.model.document.nodes.push(ModelNode {
            id: local("joint"),
            name: "Joint".into(),
            parent: None,
            transform: Transform::default(),
            mesh: None,
        });
        mesh.model.document.skinning = Some(SkinnedModel {
            skeleton: Skeleton {
                id: local("skeleton"),
                joints: vec![local("joint")],
                parents: vec![None],
                rest_pose: vec![Default::default()],
            },
            bindings: vec![SkinBinding {
                skeleton: local("skeleton"),
                joint_nodes: vec![local("joint")],
                inverse_bind: vec![[
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0., 1.],
                ]],
            }],
        });
    }
    let material = geometry::version();
    mesh.model.document.material_slots.push(MaterialSlot {
        id: local("original-material"),
        material: Some(AssetRef {
            asset: material.asset,
            revision: Some(material.revision),
        }),
    });
    mesh.model.document.meshes[0].primitives[0].material_slot = Some(local("original-material"));
    mesh.model.document.validate().unwrap();
    let primitive = mesh.model.document.meshes[0].primitives[0].id.clone();
    let verified = Arc::new(
        mesh.model
            .document
            .decode_verified_primitive(&primitive, 4 * 1024 * 1024, |_| Some(mesh.bytes.as_ref()))
            .unwrap(),
    );
    let prepared = editor_resources::PreparedResources::from_verified(
        BTreeMap::from([(
            PrimitiveKey {
                model: mesh.model.version,
                primitive,
            },
            verified,
        )]),
        Default::default(),
    );
    Arc::new(AssetResourceSnapshot {
        effects: Default::default(),
        project: SystemIdGenerator.generate(),
        project_revision: cell_project::ProjectRevision::INITIAL,
        root: mesh.model.version,
        kind: db::AssetKind::Model,
        model_animations: Default::default(),
        models: BTreeMap::from([(mesh.model.version, Arc::new(mesh.model.document.clone()))]),
        materials: BTreeMap::from([(
            material,
            Arc::new(MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [0.05, 0.22, 0.8, 1.],
                    metallic: 0.5,
                    roughness: 0.25,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: Vec::new(),
            }),
        )]),
        textures: BTreeMap::new(),
        blocks: BTreeMap::from([(mesh.model.document.blocks[0].blob, mesh.bytes)]),
        current_versions: BTreeMap::from([
            (material.asset, material),
            (mesh.model.version.asset, mesh.model.version),
        ]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared,
    })
}
fn clip(node: LocalId) -> AnimationClip {
    AnimationClip {
        name: "Move".into(),
        duration: 1.,
        tracks: vec![NodeAnimationTrack {
            node,
            translation: Some(AnimationChannel {
                interpolation: Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 2., 0., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    }
}
#[test]
fn original_material_and_geometry_identity_survive_ground_composition() {
    let snapshot = mesh_snapshot(true);
    let source = PreparedSource::new(ModelPreviewSource::Mesh(&snapshot), true, None).unwrap();
    let Subject::Mesh { rest, .. } = &source.subject else {
        panic!()
    };
    assert_eq!(rest.model, snapshot.root);
    assert_eq!(rest.draws[0].geometry.model, snapshot.root);
    assert_eq!(
        rest.draws[0].material,
        snapshot.models[&snapshot.root].material_slots[0].material
    );
    assert_eq!(source.stage_parts.len(), 1);
    let floor = &source.stage_parts[0];
    assert_ne!(rest.model, floor.projection.model);
    assert!(rest.draws[0].skin_palette.is_some());
    assert!(floor.projection.draws[0].skin_palette.is_none());
    assert_eq!(
        source.subject_bounds,
        Some(WorldBounds {
            min: [-1.; 3],
            max: [1.; 3]
        })
    );
    source.model(snapshot.root).unwrap().validate().unwrap();
    source
        .model(floor.geometry.model.version)
        .unwrap()
        .validate()
        .unwrap();
    assert!(
        source
            .resolve(&AssetRef {
                asset: snapshot.root.asset,
                revision: Some(SystemIdGenerator.generate())
            })
            .is_none()
    );
}

#[test]
fn corner_stage_resolves_all_parts_and_rebinds_only_the_material_on_tint() {
    let snapshot = mesh_snapshot(false);
    let mut surface = StageSurface {
        index: 3,
        color: math::Color32::from_rgb(100, 100, 100),
        parameters: Default::default(),
    };
    let mut source =
        PreparedSource::new(ModelPreviewSource::Mesh(&snapshot), true, Some(surface)).unwrap();
    let versions = source
        .stage_parts
        .iter()
        .map(|p| p.projection.model)
        .collect::<Vec<_>>();
    assert_eq!(versions.len(), 3);
    assert_eq!(
        versions
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    let initial_material = source.neutral.version;
    surface.color = math::Color32::from_rgb(220, 80, 40);
    source.update_stage(surface).unwrap();
    assert_ne!(initial_material, source.neutral.version);
    assert!(source.material(initial_material).is_none());
    assert_eq!(source.stage_parts.len(), 3);
    for (part, version) in source.stage_parts.iter().zip(&versions) {
        let geometry = &part.geometry;
        assert_eq!(geometry.model.version, *version);
        assert_eq!(source.model(*version), Some(&geometry.model.document));
        assert!(source.model_owner(*version).is_none());
        assert_eq!(part.projection.draws.len(), 1);
        let draw = &part.projection.draws[0];
        assert_eq!(draw.geometry.model, *version);
        assert_eq!(
            source.resolve(draw.material.as_ref().unwrap()),
            Some(source.neutral.version)
        );
        assert!(Arc::ptr_eq(
            &source.decoded_primitive(&draw.geometry).unwrap(),
            &geometry.verified[&draw.geometry.primitive]
        ));
        let block = &geometry.model.document.blocks[0];
        assert_eq!(source.block(block), Some(geometry.bytes.as_ref()));
    }
    let tinted_material = source.neutral.version;
    let wall = source.stage_parts[1].projection.draws[0].world;
    surface.parameters = surface
        .parameters
        .with(crate::model_stage::StageField::Rotation, 15.);
    source.update_stage(surface).unwrap();
    assert_eq!(source.stage_parts.len(), 3);
    assert_ne!(source.stage_parts[1].projection.draws[0].world, wall);
    assert_eq!(source.neutral.version, tinted_material);
    assert!(
        versions
            .iter()
            .all(|version| source.model(*version).is_none())
    );
    surface.index = 0;
    surface.parameters = Default::default();
    source.update_stage(surface).unwrap();
    assert_eq!(source.stage_parts.len(), 1);
    assert_eq!(
        source.model(snapshot.root),
        Some(snapshot.models[&snapshot.root].as_ref())
    );
}

#[test]
fn node_animation_updates_pose_without_mutating_source_or_identity() {
    let snapshot = mesh_snapshot(false);
    let model = Versioned {
        version: snapshot.root,
        document: snapshot.models[&snapshot.root].as_ref().clone(),
    };
    let original = model.clone();
    let animation = clip(model.document.nodes[0].id.clone());
    let posed = pose::project_pose(&model, &animation, 0.5, projection_limits()).unwrap();
    let rest = project_static_model(&model, projection_limits(), &|| false).unwrap();
    assert_eq!(posed.draws[0].world.transform_point([0.; 3]), [1., 0., 0.]);
    assert_eq!(
        posed.bounds,
        Some(WorldBounds {
            min: [0., -1., -1.],
            max: [2., 1., 1.]
        })
    );
    assert_eq!(posed.draws[0].material, rest.draws[0].material);
    assert_eq!(posed.draws[0].geometry, rest.draws[0].geometry);
    assert_eq!(model.version, original.version);
    assert_eq!(model.document, original.document);
    assert_eq!(snapshot.models[&snapshot.root].as_ref(), &original.document);
    assert!(
        pose::project_pose(
            &model,
            &clip(local("unknown-node")),
            0.5,
            projection_limits()
        )
        .is_err()
    );
    assert!(pose::project_pose(&model, &animation, f64::NAN, projection_limits()).is_err());
}
#[test]
fn bone_animation_changes_joint_palette_while_mesh_world_stays_fixed() {
    let snapshot = mesh_snapshot(true);
    let model = Versioned {
        version: snapshot.root,
        document: snapshot.models[&snapshot.root].as_ref().clone(),
    };
    let rest = project_static_model(&model, projection_limits(), &|| false).unwrap();
    let posed =
        pose::project_pose(&model, &clip(local("joint")), 0.5, projection_limits()).unwrap();
    assert_eq!(posed.draws[0].world, rest.draws[0].world);
    assert_eq!(
        posed.draws[0].skin_palette.as_ref().unwrap()[0][3],
        [1., 0., 0., 1.]
    );
    assert_eq!(
        rest.draws[0].skin_palette.as_ref().unwrap()[0][3],
        [0., 0., 0., 1.]
    );
    assert_eq!(model.document.nodes[1].transform.translation, [0.; 3]);
    // 当前规范投影只按网格节点世界变换更新图元包围盒。
    // 移动关节会改变渲染顶点，但尚不提供变形顶点的精确包围盒。
    assert_eq!(posed.bounds, rest.bounds);
}
#[test]
fn viewport_palette_preserves_studio_lighting_panorama_and_recipe_display() {
    let mut preview = ModelPreview::default();
    let environment = preview.environment;
    let unthemed = (None, PreviewDisplay::default());
    assert_eq!(preview.raster_display(), unthemed);
    for theme in [eui::Theme::light(), eui::Theme::dark()] {
        let palette = scene_view::viewport_palette(&theme);
        preview.viewport_palette = Some(palette);
        let (active, display) = preview.raster_display();
        assert_eq!(active, Some(palette));
        assert_eq!(
            display.background,
            Some(PreviewBackground::Opaque(linear_surface_color(
                palette.studio
            )))
        );
        assert_eq!(preview.environment, environment);
    }
    let panorama = ModelEnvironment::prepare(2, 1, vec![[1.; 3]; 2], &|| false).unwrap();
    preview.set_view_lighting(6, Some(panorama.clone()));
    assert_eq!(preview.raster_display().1, PreviewDisplay::default());
    preview.set_view_lighting(0, None);
    let display = PreviewDisplay {
        background: Some(PreviewBackground::Opaque([0.18; 3])),
        content_size: Some((128, 128)),
        ..Default::default()
    };
    preview
        .set_recipe_raster(Some(ModelRecipeRaster {
            camera: cell_3d::render_recipe::ProjectRecipeSettings::default().camera,
            environment: panorama.prepared().clone(),
            environment_settings: Default::default(),
            display,
            exposure: 1.,
            source_lights: false,
        }))
        .unwrap();
    assert_eq!(preview.raster_display(), (None, display));
}

#[test]
fn clear_resources_preserves_view_preferences_and_target_budget_is_bounded() {
    let mut preview = ModelPreview::default();
    preview.orbit.rotate(Vec2::new(0.3, 0.1)).unwrap();
    let orbit = preview.orbit;
    preview.fit_requested = false;
    preview.set_ground(false);
    preview.set_exposure(8.);
    preview.set_light_intensity(0.);
    preview.set_environment(None);
    preview.clear_resources();
    assert_eq!(preview.orbit, orbit);
    assert!(!preview.fit_requested);
    assert!(!preview.ground);
    assert_eq!(preview.exposure, 8.);
    assert_eq!(preview.light_intensity, 0.);
    assert!(preview.environment.is_none());
    assert_eq!(
        target_size(Vec2::new(4000., 2000.), 2., 4096).unwrap(),
        (2048, 1024)
    );
    assert!(target_size(Vec2::new(f32::NAN, 2000.), 2., 4096).is_err());
}

#[test]
fn hidden_group_filters_instances_and_bounds_without_changing_shared_mesh_or_floor() {
    use std::collections::BTreeSet;
    let mut snapshot = mesh_snapshot(false);
    let root = snapshot.root;
    let record = Arc::make_mut(&mut snapshot);
    let model = Arc::make_mut(record.models.get_mut(&root).unwrap());
    let mut inside = model.nodes[0].clone();
    let outside = inside.id.clone();
    inside.id = local("inside");
    inside.parent = Some(local("group"));
    inside.transform.translation = [100., 0., 0.];
    model.nodes.push(inside);
    model.nodes.push(ModelNode {
        id: local("group"),
        name: "Group".into(),
        parent: None,
        transform: Default::default(),
        mesh: None,
    });
    let mut prepared =
        PreparedSource::new(ModelPreviewSource::Mesh(&snapshot), true, None).unwrap();
    let floor = prepared.stage_parts[0].projection.model;
    let mask = crate::model_data::hidden_subtrees(
        &snapshot.models[&root],
        &BTreeSet::from([local("group")]),
    );
    assert_eq!(mask, BTreeSet::from([local("group"), local("inside")]));
    prepared.set_hidden_nodes(&mask).unwrap();
    let Subject::Mesh { rest, .. } = &prepared.subject else {
        unreachable!()
    };
    assert_eq!(rest.draws.len(), 1);
    assert_eq!(rest.draws[0].node, outside);
    assert!(rest.bounds.unwrap().max[0] < 100.);
    prepared
        .set_hidden_nodes(&BTreeSet::from([outside, local("inside")]))
        .unwrap();
    let Subject::Mesh { rest, .. } = &prepared.subject else {
        unreachable!()
    };
    assert!(rest.draws.is_empty());
    assert!(rest.bounds.is_none());
    prepared.set_hidden_nodes(&BTreeSet::new()).unwrap();
    let Subject::Mesh { rest, .. } = &prepared.subject else {
        unreachable!()
    };
    assert_eq!(rest.draws.len(), 2);
    assert_eq!(prepared.stage_parts[0].projection.model, floor);
}
