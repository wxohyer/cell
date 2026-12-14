#![cfg(not(target_arch = "wasm32"))]

use cell_3d::{asset::*, document::*, projection::ResourceVersion};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::*;
use db::*;
use scene_editor::*;
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

const SHALLOW_WATER: &[u8] =
    include_bytes!("../../../three_d/src/effects/fixtures/shallow-water.fx");

#[test]
fn fire_effect_document_project_round_trip() {
    exercise_effect_document(
        include_bytes!("../../../three_d/src/effects/fixtures/campfire.fx"),
        "Campfire",
        "CELL_FIRE_EFFECT_PROJECT_FIXTURE",
        "Fire Preview.cell",
    );
}

#[test]
fn fluid_effect_document_project_round_trip() {
    exercise_effect_document(
        SHALLOW_WATER,
        "Water",
        "CELL_FLUID_EFFECT_PROJECT_FIXTURE",
        "Water Preview.cell",
    );
}

fn exercise_effect_document(fixture: &[u8], stem: &str, destination: &str, filename: &str) {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(EffectAdapter::new())])
            .unwrap();
        let asset = cell_id::SystemIdGenerator.generate();
        let adapter = EffectAdapter::new();
        let definition = adapter.decode(fixture).unwrap();
        let AssetData::Effect(initial) = &definition.data else {
            unreachable!()
        };
        let name = initial.name.clone();
        let before = definition.encode().unwrap();
        let lifecycle = ProjectLifecycleCommands::trusted_local(&provider);
        let create = |path| {
            lifecycle.create_document_project(
                ProjectCreateRequest {
                    name: name.clone(),
                    locator: Some(ProjectLocator::DesktopPath(path)),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![AssetImport {
                        id: asset,
                        kind: effect_asset_kind(),
                        path: AssetPath::new(format!("{stem}.fx")).unwrap(),
                        display_name: name.clone(),
                        tags: Default::default(),
                        message: "Import Effect fixture".into(),
                        bytes: before.clone(),
                    }],
                },
            )
        };
        if let Some(root) = std::env::var_os(destination) {
            let path = std::path::PathBuf::from(root).join(filename);
            // QA 项目由生产创建入口写入，保留导入时的模拟参数。
            let initial = create(path.clone()).await.unwrap();
            drop(initial);
            let reopened = provider
                .open_document_project(
                    ProjectLocator::DesktopPath(path.clone()),
                    ProjectAccessMode::ReadOnly,
                )
                .await
                .unwrap();
            let working = reopened.open_saved_document(asset).await.unwrap().working;
            assert_eq!(working.encode(), before);
            drop(reopened);
            eprintln!("Effect QA: {}", path.display());
        }
        let path = temp.path().join(filename);
        let session = create(path.clone()).await.unwrap();
        let opened = session.open_document(asset).await.unwrap();
        let initial_history = session.document_history(opened.baseline).unwrap();
        let mut document = definition;
        let AssetData::Effect(effect) = &mut document.data else {
            panic!("样本必须是 Effect 资源");
        };
        if let Some(water) = effect.systems[0].fluid_mut() {
            water.baffle_enabled = true;
            water.baffle_center = [1., 0.5];
            water.initial_depth = 0.72;
            water.prewarm_steps = 30;
            water.inflow = 0.2;
            water.surface.color = [0.07, 0.32, 0.51];
            water.surface.refraction = 0.25;
            water.tracer_count = 96;
            water.feedback = true;
        } else {
            effect.systems[0].fire_mut().unwrap().motion.buoyancy = 7.5;
        }
        cell_3d::effects::ops::add_system(
            effect,
            cell_3d::effects::ops::SystemTemplate::ParticleSystem,
        )
        .unwrap();
        assert_eq!(effect.emitter_count(), 1);
        let updated = document.encode().unwrap();
        let authored_bytes = || {
            session
                .current_open_document(asset)
                .unwrap()
                .working
                .encode()
        };
        let replace = |bytes| {
            action(
                &session,
                asset,
                effect_root_ref(asset),
                "effect.replace_document",
                [(
                    "effect.document",
                    SemanticValue::Text(String::from_utf8(bytes).unwrap()),
                )],
            )
        };
        let draft = session
            .prepare_document_command(
                opened.baseline,
                cell_id::SystemIdGenerator.generate(),
                replace(updated.clone()),
            )
            .await
            .unwrap();
        assert_eq!(authored_bytes(), before);
        drop(draft);
        let mut invalid: serde_json::Value = serde_json::from_slice(&updated).unwrap();
        invalid["data"]["value"]["systems"][0]["kind"]["definition"]["anchor"] = json!("missing");
        assert!(
            session
                .execute_document_command(
                    opened.baseline,
                    replace(serde_json::to_vec(&invalid).unwrap())
                )
                .await
                .is_err()
        );
        assert_eq!(authored_bytes(), before);
        assert_eq!(
            session.document_history(opened.baseline).unwrap().undo_len,
            initial_history.undo_len
        );
        let accepted = session
            .execute_document_command(opened.baseline, replace(updated.clone()))
            .await
            .unwrap();
        assert_eq!(
            accepted.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        assert_eq!(
            session
                .document_history(accepted.baseline)
                .unwrap()
                .undo_len,
            initial_history.undo_len + 1
        );
        let observe = async |result| {
            session.flush_document_recovery().await.unwrap();
            session
                .acknowledge_observed_command_result(result)
                .await
                .unwrap();
        };
        assert_eq!(authored_bytes(), updated);
        observe(accepted.result).await;
        let undone = session
            .execute_document_command(accepted.baseline, ProjectCommand::Undo)
            .await
            .unwrap();
        assert_eq!(authored_bytes(), before);
        observe(undone.result).await;
        let redone = session
            .execute_document_command(undone.baseline, ProjectCommand::Redo)
            .await
            .unwrap();
        assert_eq!(authored_bytes(), updated);
        observe(redone.result).await;
        let saved = session
            .save_document_project(redone.baseline, cell_id::SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        observe(saved.result).await;
        drop(session);
        let reopened = provider
            .open_document_project(
                ProjectLocator::DesktopPath(path),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(
            reopened
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode(),
            updated
        );
    });
}

fn fx_json() -> Vec<u8> {
    serde_json::to_vec(&json!({"schema_id":"cell.effect","schema_version":1,"data":{"kind":"effect","value":{
"name":"Intake","profile":"teaching_v1","tick_rate":120,"duration_ticks":120,"play_mode":"periodic","seed":1,
"resources":[{"id":"smoke","kind":"texture","source":{"alias":"fx.smoke"}}],
"anchors":[{"id":"root","preview_transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]}}],"paths":[],"systems":[],
"surfaces":[{"id":"flow","anchor":"root","transform":{"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1]},"window":[0,120],"geometry":{"kind":"quad","size":[1,1]},"output":{"texture":"smoke","blend":"alpha","intensity":1},"color_over_phase":[{"u":0,"value":[0,0,1,0]},{"u":1,"value":[0,0,1,1]}],"scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":1,"value":[1,1,1]}]}]
}}})).unwrap()
}
#[test]
fn effect_import_binds_texture_alias_and_rejects_invalid_atlas() {
    let mut ids = SequenceIdGenerator::new(3000);
    let key = |name| CandidateAssetKey::new(name).unwrap();
    let target = ImportAssetTarget::candidate(key("texture"));
    let candidate = effect_import_candidate(
        &fx_json(),
        key("effect"),
        AssetPath::new("Fx/Intake.fx").unwrap(),
        &BTreeMap::from([("fx.smoke".into(), target.clone())]),
    )
    .unwrap();
    assert_eq!(
        candidate.bindings,
        BTreeMap::from([("smoke".into(), target)])
    );
    let version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let bytes = EffectAdapter::new()
        .prepare_import_document(
            &candidate.document,
            &ImportDocumentContext {
                destination_project: None,
                identity: ImportAssetIdentity {
                    asset: ids.generate(),
                    revision: Some(ids.generate()),
                },
                kind: &candidate.kind,
                blobs: &[],
                bindings: &BTreeMap::from([(
                    "smoke".into(),
                    ImportAssetIdentity {
                        asset: version.asset,
                        revision: Some(version.revision),
                    },
                )]),
            },
        )
        .unwrap();
    let AssetData::Effect(mut effect) = AssetDocument::decode(&bytes).unwrap().data else {
        panic!()
    };
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels".into(),
            blob: BlobId::for_bytes(&[255; 16]),
            len: 16,
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels".into(),
                offset: 0,
                len: 16,
            }],
        }],
    };
    let validate = |effect: &cell_3d::effects::EffectAsset| {
        editor_resources::effect_resources::validate(
            effect,
            |reference| {
                (reference.asset == version.asset && reference.revision == Some(version.revision))
                    .then_some(&texture)
            },
            |_| None,
            |_| Some(version),
        )
    };
    validate(&effect).unwrap();
    effect.surfaces[0].output.flipbook = Some(cell_3d::effects::Flipbook {
        columns: 3,
        rows: 1,
        first_frame: 0,
        frame_count: 1,
        padding_pixels: 0,
        order: cell_3d::effects::FlipbookOrder::RowMajorTopLeft,
        sampling: cell_3d::effects::FlipbookSampling::Lifetime,
    });
    assert!(validate(&effect).is_err());
}

fn action<'a>(
    session: &ProjectDocumentProjectHandle,
    asset: AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: impl IntoIterator<Item = (&'a str, SemanticValue)>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            operation: operation.parse().unwrap(),
            target,
            arguments: arguments
                .into_iter()
                .map(|(name, value)| (name.parse().unwrap(), value))
                .collect(),
            expected_revision: Some(
                session
                    .current_open_document(asset)
                    .unwrap()
                    .baseline
                    .document_revision(),
            ),
            dry_run: false,
        },
    }
}

async fn apply(session: &ProjectDocumentProjectHandle, asset: AssetId, command: ProjectCommand) {
    let baseline = session.current_open_document(asset).unwrap().baseline;
    let receipt = session
        .execute_document_command(baseline, command)
        .await
        .unwrap();
    assert_eq!(
        receipt.result.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        receipt.result.diagnostics
    );
    assert_ne!(
        receipt.baseline.document_revision(),
        baseline.document_revision()
    );
    session.flush_document_recovery().await.unwrap();
    session
        .acknowledge_observed_command_result(receipt.result)
        .await
        .unwrap();
}

#[test]
fn effects_candidate_scene_command_history_copy_and_reopen() {
    exercise_scene_effect_project(SceneFixture::Fire);
}

#[test]
fn scene_fire_light_receivers_round_trip() {
    exercise_scene_effect_project(SceneFixture::FireReceivers);
}

#[test]
fn fluid_scene_and_prefab_share_the_saved_effect_but_not_the_instance() {
    exercise_scene_effect_project(SceneFixture::Fluid);
}

#[test]
fn fluid_material_tracers_and_fire_survive_scene_and_prefab_reopen() {
    exercise_scene_effect_project(SceneFixture::WaterCampfire);
}

#[derive(Clone, Copy, PartialEq)]
enum SceneFixture {
    WaterCampfire,
    Fire,
    FireReceivers,
    Fluid,
}

/// A diffuse reference surface makes the two fires' illumination distinguishable
/// from their own emissive pixels. All four receivers share one saved material.
fn add_fire_receivers(
    doc: &mut SceneDocument,
    ids: &mut cell_id::SystemIdGenerator,
    camera: SceneEntityId,
    material: AssetId,
) -> MaterialAsset {
    use cell_3d::parametric::{CubeMesh, ParametricSurface, PlaneMesh, UvSphereMesh};
    let surface = ParametricSurface {
        material: Some(AssetRef {
            asset: material,
            revision: None,
        }),
        cast_shadows: true,
        receive_shadows: true,
    };
    let sphere = SceneComponentKind::UvSphereMesh(UvSphereMesh {
        radius: 0.55,
        longitude_segments: 48,
        latitude_segments: 24,
        surface: surface.clone(),
        ..Default::default()
    });
    let floor = SceneComponentKind::PlaneMesh(PlaneMesh {
        length: 8.4,
        width: 7.4,
        surface: surface.clone(),
        ..Default::default()
    });
    let cube = SceneComponentKind::CubeMesh(CubeMesh {
        length: 0.92,
        width: 0.92,
        height: 0.92,
        surface,
        ..Default::default()
    });
    // An empty light list selects the runtime's bright studio rig. A dim white
    // fill preserves a measurable baseline even with fire illumination disabled.
    let fill = SceneComponentKind::PointLight(cell_3d::light::PointLight {
        color_linear: [1.; 3],
        intensity_candela: 3.,
        range_meters: Some(12.),
    });
    // The fires are at x = ±1.35, z = 0. Stagger the occluders towards
    // the camera so both outward shadows fall on the visible foreground.
    for (name, kind, translation, yaw) in [
        ("地面", floor, [0., 0., 0.45], 0.),
        ("左侧受光球", sphere.clone(), [-2., 0.55, 1.25], 0.),
        ("右侧受光球", sphere, [2., 0.55, 1.25], 0.),
        ("双面受光方块", cube, [0., 0.46, 0.85], 45_f64.to_radians()),
        ("中性补光", fill, [0., 3.8, 2.5], 0.),
    ] {
        let entity = doc.create_entity(ids, None, name).unwrap();
        doc.add_component(ids, entity, kind).unwrap();
        doc.set_transform(
            entity,
            SceneTransform {
                translation,
                rotation: [0., (yaw * 0.5).sin(), 0., (yaw * 0.5).cos()],
                ..Default::default()
            },
        )
        .unwrap();
    }
    let pitch = -33_f64.to_radians();
    doc.set_transform(
        camera,
        SceneTransform {
            translation: [0., 5.4, 7.5],
            rotation: [(pitch * 0.5).sin(), 0., 0., (pitch * 0.5).cos()],
            ..Default::default()
        },
    )
    .unwrap();
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.62, 0.62, 0.62, 1.],
            metallic: 0.,
            roughness: 0.78,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: Default::default(),
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }
}

fn exercise_scene_effect_project(fixture: SceneFixture) {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let destination = match fixture {
            SceneFixture::Fire => "CELL_SCENE_FIRE_PROJECT_FIXTURE",
            SceneFixture::FireReceivers => "CELL_SCENE_FIRE_LIGHT_FIXTURE",
            SceneFixture::Fluid => "CELL_SCENE_FLUID_PROJECT_FIXTURE",
            SceneFixture::WaterCampfire => "CELL_SCENE_WATER_CAMPFIRE_FIXTURE",
        };
        let with_receivers = fixture == SceneFixture::FireReceivers;
        let mixed = fixture == SceneFixture::WaterCampfire;
        let water = fixture == SceneFixture::Fluid || mixed;
        let (stem, title, project_name, bytes, offset) = if water {
            if mixed {
                (
                    "WaterCampfire",
                    "水中浮台与营火",
                    "Water Campfire",
                    include_bytes!("../../../examples/particles/09_water_campfire.fx").as_slice(),
                    4.35,
                )
            } else {
                (
                    "Water",
                    "挡板绕流与示踪",
                    "Scene Fluid",
                    include_bytes!("../../../examples/particles/08_baffle_tracers.fx").as_slice(),
                    4.35,
                )
            }
        } else {
            (
                "Campfire",
                "营火与火星",
                "Scene Fire",
                include_bytes!("../../../examples/particles/07_campfire_sparks.fx").as_slice(),
                1.35,
            )
        };
        let path = std::env::var_os(destination)
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| temp.path().to_path_buf())
            .join(format!("{project_name}.cell"));
        let locator = ProjectLocator::DesktopPath(path.clone());
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![
                Arc::new(SceneProjectAdapter::new()),
                Arc::new(PrefabProjectAdapter::new()),
                Arc::new(EffectAdapter::new()),
                Arc::new(ThreeDResourceAdapter::new()),
            ])
            .unwrap();
        let mut ids = cell_id::SystemIdGenerator;
        let scene: AssetId = ids.generate();
        let prefab: AssetId = ids.generate();
        let effect: AssetId = ids.generate();
        let candidate = effect_import_candidate(
            bytes,
            CandidateAssetKey::new(stem.to_ascii_lowercase()).unwrap(),
            AssetPath::new(format!("{stem}.fx")).unwrap(),
            &BTreeMap::new(),
        )
        .unwrap();
        let definition = PrefabDocument::new(prefab, stem);
        let mut doc = SceneDocument::new(title);
        let host = doc.create_entity(&mut ids, None, "Scene").unwrap();
        let instance_host = doc
            .instantiate_prefab(&mut ids, None, prefab, "Prefab")
            .unwrap();
        let instance = doc.entities[&instance_host]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance;
        let camera = doc.create_entity(&mut ids, None, "Camera").unwrap();
        let mut optics = SceneCamera::perspective_default();
        if with_receivers {
            optics.field_of_view = 48.;
        }
        let main = doc
            .add_component(&mut ids, camera, optics.into_component())
            .unwrap();
        doc.set_main_camera(Some(main)).unwrap();
        for (entity, translation) in [
            (host, [-offset, 0., 0.]),
            (instance_host, [offset, 0., 0.]),
            (camera, [0., 1.5, 7.]),
        ] {
            doc.set_transform(
                entity,
                SceneTransform {
                    translation,
                    ..Default::default()
                },
            )
            .unwrap();
        }
        if water {
            let half_pitch = -0.5 * 36_f64.to_radians();
            doc.set_transform(
                camera,
                SceneTransform {
                    translation: [0., 10., 13.],
                    rotation: [half_pitch.sin(), 0., 0., half_pitch.cos()],
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let asset = |id, kind, path: &str, bytes| AssetImport {
            id,
            kind,
            path: AssetPath::new(path).unwrap(),
            display_name: path.into(),
            tags: Default::default(),
            message: "Scene and Prefab with a shared Effect".into(),
            bytes,
        };
        let material = with_receivers.then(|| {
            let id = ids.generate();
            (id, add_fire_receivers(&mut doc, &mut ids, camera, id))
        });
        let mut assets = vec![
            asset(
                scene,
                AssetKind::Scene,
                "Main.scene",
                SceneProjectAdapter::new().encode(&doc).unwrap(),
            ),
            asset(
                prefab,
                AssetKind::Prefab,
                &format!("{stem}.prefab"),
                PrefabProjectAdapter::new().encode(&definition).unwrap(),
            ),
            asset(
                effect,
                candidate.kind,
                candidate.path.as_str(),
                candidate.document,
            ),
        ];
        if let Some((id, definition)) = &material {
            let bytes = AssetDocument::new(AssetData::Material(definition.clone()))
                .encode()
                .unwrap();
            assets.push(asset(*id, AssetKind::Material, "Matte.cellmaterial", bytes));
        }
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: project_name.into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(scene),
                    assets,
                },
            )
            .await
            .unwrap();
        session.open_document(prefab).await.unwrap();
        let place = action(
            &session,
            prefab,
            prefab_entity_ref(prefab, definition.root),
            "prefab.effect_instantiate",
            [
                (
                    "prefab.effect_asset",
                    SemanticValue::Text(effect.to_string()),
                ),
                (
                    "prefab.effect_anchors",
                    SemanticValue::List(vec![SemanticValue::Text("root".into())]),
                ),
                ("prefab.name", SemanticValue::Text(title.into())),
            ],
        );
        apply(&session, prefab, place).await;
        session.open_document(scene).await.unwrap();
        let scene_now = || {
            SceneProjectAdapter::new()
                .decode(
                    &session
                        .current_open_document(scene)
                        .unwrap()
                        .working
                        .encode(),
                )
                .unwrap()
        };
        let place = action(
            &session,
            scene,
            entity_ref(scene, host),
            "scene.effect_instantiate",
            [
                (
                    "scene.effect_asset",
                    SemanticValue::Text(effect.to_string()),
                ),
                (
                    "scene.effect_anchors",
                    SemanticValue::List(vec![SemanticValue::Text("root".into())]),
                ),
                ("scene.name", SemanticValue::Text(title.into())),
            ],
        );
        apply(&session, scene, place).await;
        let original = scene_now();
        let (component, entity, binding) = original
            .components
            .values()
            .find_map(|c| match &c.kind {
                SceneComponentKind::Effect(fx) => Some((c.id, c.entity, fx.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(binding.effect.asset, effect);
        assert_eq!(binding.effect.revision, None);
        let add = action(
            &session,
            scene,
            entity_ref(scene, host),
            "scene.effect_add",
            [(
                "scene.effect",
                SemanticValue::Text(serde_json::to_string(&binding).unwrap()),
            )],
        );
        let baseline = session.current_open_document(scene).unwrap().baseline;
        let draft = session
            .prepare_document_command(baseline, ids.generate(), add)
            .await
            .unwrap();
        assert_eq!(scene_now(), original);
        assert_eq!(
            session.current_open_document(scene).unwrap().baseline,
            baseline
        );
        apply(&session, scene, ProjectCommand::Undo).await;
        assert_eq!(scene_now(), doc);
        assert!(
            session
                .apply_prepared_document_command(draft)
                .await
                .is_err()
        );
        assert_eq!(scene_now(), doc);
        apply(&session, scene, ProjectCommand::Redo).await;
        assert_eq!(scene_now(), original);
        let before = session.current_open_document(scene).unwrap().baseline;
        let set = |value: &EffectComponent| {
            action(
                &session,
                scene,
                component_ref(scene, entity, component),
                "scene.effect_set",
                [(
                    "scene.effect",
                    SemanticValue::Text(serde_json::to_string(value).unwrap()),
                )],
            )
        };
        let mut wrong = binding.clone();
        let EffectTarget::Scene { scene: owner, .. } =
            &mut wrong.anchors.values_mut().next().unwrap().target
        else {
            panic!()
        };
        *owner = ids.generate();
        assert!(
            session
                .execute_document_command(before, set(&wrong))
                .await
                .is_err()
        );
        let mut wrong_kind = binding.clone();
        wrong_kind.effect.asset = prefab;
        assert!(
            session
                .execute_document_command(before, set(&wrong_kind))
                .await
                .is_err()
        );
        assert_eq!(scene_now(), original);
        let unchanged = session
            .execute_document_command(before, set(&binding))
            .await
            .unwrap();
        assert_eq!(unchanged.result.status, ProjectCommandStatus::Validated);
        assert_eq!(unchanged.baseline, before);
        assert_eq!(scene_now(), original);
        let copy = action(
            &session,
            scene,
            entity_ref(scene, entity),
            "scene.entity_clone",
            [],
        );
        apply(&session, scene, copy).await;
        let copied = scene_now();
        let mut count = 0;
        for c in copied.components.values() {
            if let SceneComponentKind::Effect(fx) = &c.kind {
                count += 1;
                let target = &fx.anchors.values().next().unwrap().target;
                assert_eq!(target.entity(), c.entity);
                assert_eq!(copied.components[&target.component()].entity, c.entity);
            }
        }
        assert_eq!(count, 2);
        apply(&session, scene, ProjectCommand::Undo).await;
        assert_eq!(scene_now(), original);
        // Two mounts of the same water asset deliberately differ in both time and look.
        // An accidental cache keyed only by asset or system would synchronize the ripples.
        let expected = if water {
            let mut shifted = binding.clone();
            shifted.phase_offset_ticks = 90;
            shifted.tint = [0.6, 0.72, 1., 1.];
            apply(&session, scene, set(&shifted)).await;
            scene_now()
        } else {
            original
        };
        let save = session
            .save_document_project(
                session.current_open_document(scene).unwrap().baseline,
                ids.generate(),
            )
            .await
            .unwrap();
        assert_eq!(save.result.status, ProjectCommandStatus::Applied);
        session
            .acknowledge_observed_command_result(save.result)
            .await
            .unwrap();
        drop(session);

        let session = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        let saved_scene = session.open_saved_document(scene).await.unwrap();
        let saved_prefab = session.open_saved_document(prefab).await.unwrap();
        let saved_effect = session.open_saved_document(effect).await.unwrap();
        let scene_doc = SceneProjectAdapter::new()
            .decode(&saved_scene.working.encode())
            .unwrap();
        assert_eq!(scene_doc, expected);
        let prefab_doc = PrefabProjectAdapter::new()
            .decode(&saved_prefab.working.encode())
            .unwrap();
        let AssetData::Effect(fx) = EffectAdapter::new()
            .decode(&saved_effect.working.encode())
            .unwrap()
            .data
        else {
            panic!()
        };
        assert_eq!(fx.has_fire(), !water || mixed);
        assert_eq!(fx.has_fluid(), water);
        assert_eq!(fx.emitter_count(), usize::from(!water || mixed));
        if water {
            let tank = fx.systems[0].fluid().unwrap();
            assert_eq!(tank.tracer_count, if mixed { 160 } else { 384 });
            assert_eq!(tank.surface.absorption, [2.1, 0.5, 0.35]);
        }
        assert!(
            session
                .execute_document_command(saved_scene.baseline, ProjectCommand::Undo)
                .await
                .is_err()
        );
        let version = ResourceVersion {
            asset: effect,
            revision: saved_effect.asset.current_revision.unwrap(),
        };
        let prefab_version = ResourceVersion {
            asset: prefab,
            revision: saved_prefab.asset.current_revision.unwrap(),
        };
        let project = session.manifest().project_id;
        let snapshot = |saved: &ProjectDocumentSnapshot, kind, doc| {
            let asset = saved.asset.id;
            let mut input =
                SceneRuntimeSnapshot::from_scene_document(project, asset, kind, doc).unwrap();
            input.current_versions.insert(effect, version);
            input.effects.insert(version, Arc::new(fx.clone()));
            if kind == SceneRootKind::Scene {
                input.resources.prefabs.insert(
                    prefab,
                    Arc::new(cell_3d::projection::Versioned {
                        version: prefab_version,
                        document: prefab_doc.clone(),
                    }),
                );
            }
            input.projection = cell_3d::projection::project_static_scene(
                &input.scene,
                &input.resources,
                Default::default(),
                &|| false,
            )
            .unwrap();
            SceneResourceSnapshot {
                runtime: Arc::new(input),
                project_revision: saved.baseline.project_revision(),
                author_revision: saved.baseline.document_revision(),
                author_dirty: false,
                provenance: None,
                stats: Default::default(),
            }
        };
        use cell_3d::projection::{ProjectedComponentId, ProjectedEntityId};
        let standalone_snapshot = snapshot(
            &saved_prefab,
            SceneRootKind::Prefab,
            prefab_doc.scene.clone(),
        );
        let standalone = standalone_snapshot.effect_instances().unwrap();
        let [local] = standalone.as_slice() else {
            panic!("one local effect expected")
        };
        let ProjectedEntityId::Author(local_entity) = local.entity else {
            panic!()
        };
        let ProjectedComponentId::Author(local_component) = local.component else {
            panic!()
        };
        assert_eq!(local.effect, version);
        assert_eq!(local.anchors.values().next().unwrap().entity, local.entity);
        let local_target = standalone_snapshot
            .effect_transform_target(local.entity)
            .unwrap();
        assert!(matches!(local_target, EffectTarget::PrefabLocal { .. }));
        assert_eq!(
            local_target,
            local.binding.anchors.values().next().unwrap().target
        );
        let mut combined = snapshot(&saved_scene, SceneRootKind::Scene, scene_doc);
        if let Some((id, expected)) = material {
            let source = session
                .read_execution_document(
                    ProjectAuthorDocumentRequest {
                        project,
                        asset: id,
                        expected_project_revision: session.current_revision().unwrap(),
                        max_bytes: 64 * 1024,
                    },
                    None,
                    Default::default(),
                )
                .await
                .unwrap();
            assert_eq!(
                AssetDocument::decode(&source.document.bytes).unwrap().data,
                AssetData::Material(expected)
            );
            assert!(source.saved_revision.is_some());
            assert_eq!(combined.projection.draws.len(), 4);
            assert_eq!(combined.projection.lights.len(), 1);
            assert!(combined.projection.draws.iter().all(|draw| draw.material
                == Some(AssetRef {
                    asset: id,
                    revision: None
                })
                && draw.cast_shadows
                && draw.receive_shadows));
            assert!(
                fx.systems
                    .iter()
                    .filter_map(|s| s.fire())
                    .any(|fire| fire.lighting.illuminate_scene && fire.lighting.intensity > 0.)
            );
        }
        let instances = combined.effect_instances().unwrap();
        assert_eq!(instances.len(), 2);
        for item in instances {
            assert_eq!(item.effect, version);
            if water {
                let authored = item.entity == ProjectedEntityId::Author(entity);
                assert_eq!(
                    item.binding.phase_offset_ticks,
                    if authored { 90 } else { 0 }
                );
                assert_eq!(
                    item.binding.tint,
                    if authored {
                        [0.6, 0.72, 1., 1.]
                    } else {
                        [1.; 4]
                    }
                );
            }
            assert_eq!(item.anchors.values().next().unwrap().entity, item.entity);
            match item.entity {
                ProjectedEntityId::Author(id) => {
                    assert_eq!(id, entity);
                    assert_eq!(item.component, ProjectedComponentId::Author(component));
                }
                ProjectedEntityId::Prefab {
                    instance: id,
                    entity,
                } => {
                    assert_eq!(id, instance);
                    assert_eq!(entity, local_entity);
                    assert_eq!(
                        item.component,
                        ProjectedComponentId::Prefab {
                            instance,
                            component: local_component
                        }
                    );
                }
            }
        }
        // Manual Scene bindings can also select a Transform inside an expanded Prefab.
        let mut target = combined
            .effect_transform_target(ProjectedEntityId::Prefab {
                instance,
                entity: local_entity,
            })
            .unwrap();
        let set_target = |snapshot: &mut SceneResourceSnapshot, target: EffectTarget| {
            let SceneComponentKind::Effect(binding) =
                &mut snapshot.scene.components.get_mut(&component).unwrap().kind
            else {
                panic!()
            };
            binding.anchors.values_mut().next().unwrap().target = target;
        };
        set_target(&mut combined, target.clone());
        assert_eq!(combined.effect_instances().unwrap().len(), 2);
        let EffectTarget::Scene {
            component: selected,
            ..
        } = &mut target
        else {
            panic!()
        };
        // The root Transform exists, but belongs to a different Prefab entity.
        *selected = prefab_doc.scene.entities[&prefab_doc.root].components[0];
        set_target(&mut combined, target);
        assert!(combined.effect_instances().is_err());
        eprintln!("{project_name} QA: {}", path.display());
    });
}

#[test]
fn prefab_effect_bindings_copy_internal_component_and_entity_identity() {
    let mut ids = SequenceIdGenerator::new(7700);
    let source: AssetId = ids.generate();
    let destination: AssetId = ids.generate();
    let effect: AssetId = ids.generate();
    let mut prefab = PrefabDocument::new(source, "Engine FX");
    let root = prefab.root;
    let transform = prefab.scene.entities[&root].components[0];
    prefab
        .scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::Effect(EffectComponent {
                effect: AssetRef {
                    asset: effect,
                    revision: None,
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors: BTreeMap::from([(
                    LocalId::new("root").unwrap(),
                    EffectAnchorBinding {
                        target: EffectTarget::PrefabLocal {
                            entity: root,
                            component: transform,
                            model_node: None,
                        },
                        offset: SceneTransform::default(),
                    },
                )]),
                clock: EffectClockBinding::Scene {
                    group: LocalId::new("lesson").unwrap(),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            }),
        )
        .unwrap();
    let adapter = PrefabProjectAdapter::new();
    let bytes = adapter.encode(&prefab).unwrap();
    let copied = adapter
        .duplicate_document_with_identities(
            source,
            destination,
            &bytes,
            &cell_project::ProjectDocumentIdentityMap {
                assets: std::clone::Clone::clone(&BTreeMap::from([(source, destination)])),
                ..Default::default()
            },
        )
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();
    assert_ne!(copied.root, root);
    let fx = copied
        .scene
        .components
        .values()
        .find_map(|c| {
            if let SceneComponentKind::Effect(fx) = &c.kind {
                Some(fx)
            } else {
                None
            }
        })
        .unwrap();
    let target = &fx.anchors.values().next().unwrap().target;
    assert_eq!(target.entity(), copied.root);
    assert_ne!(target.component(), transform);
    assert_eq!(
        copied.scene.components[&target.component()].entity,
        copied.root
    );
    assert_eq!(fx.effect.asset, effect);
}

#[test]
fn effect_replacement_has_complete_diff_and_rejects_foreign_target_and_aliases() {
    let mut ids = SequenceIdGenerator::new(9900);
    let asset: AssetId = ids.generate();
    let texture: AssetId = ids.generate();
    let mut document = AssetDocument::decode(&fx_json()).unwrap();
    document
        .bind(
            "smoke",
            AssetRef {
                asset: texture,
                revision: None,
            },
        )
        .unwrap();
    let before = document.encode().unwrap();
    let adapter = EffectAdapter::new();
    let AssetData::Effect(effect) = &mut document.data else {
        unreachable!()
    };
    effect.seed = 2;
    effect.name = "Changed FX".into();
    let after = document.encode().unwrap();
    let mut request = SemanticActionRequest {
        request_id: ids.generate(),
        target: effect_root_ref(asset),
        operation: "effect.replace_document".parse().unwrap(),
        arguments: BTreeMap::from([(
            "effect.document".parse().unwrap(),
            SemanticValue::Text(String::from_utf8(after.clone()).unwrap()),
        )]),
        expected_revision: Some(3),
        dry_run: false,
    };
    let result = adapter.apply_action(asset, &before, 3, &request).unwrap();
    assert_eq!(result.bytes, after);
    assert!(!result.diff.changes.is_empty());
    assert!(!result.reverse_diff.changes.is_empty());
    request.target = effect_root_ref(ids.generate());
    assert!(adapter.apply_action(asset, &before, 3, &request).is_err());
    assert!(adapter.validate_document(&fx_json()).is_err());
    assert!(
        adapter
            .duplicate_document_with_identities(
                asset,
                ids.generate(),
                &before,
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::from([(texture, ids.generate())])),
                    ..Default::default()
                }
            )
            .is_ok()
    );
    document
        .bind(
            "smoke",
            AssetRef {
                asset: texture,
                revision: Some(ids.generate()),
            },
        )
        .unwrap();
    assert!(
        adapter
            .duplicate_document_with_identities(
                asset,
                ids.generate(),
                &document.encode().unwrap(),
                &cell_project::ProjectDocumentIdentityMap {
                    assets: std::clone::Clone::clone(&BTreeMap::from([(texture, ids.generate())])),
                    ..Default::default()
                }
            )
            .is_err()
    );
}

#[test]
fn package_effect_remaps_pinned_revision_and_preserves_floating_reference() {
    let mut ids = SequenceIdGenerator::new(9920);
    let source: AssetId = ids.generate();
    let texture: AssetId = ids.generate();
    let destination = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let texture_copy = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let identities = BTreeMap::from([(source, destination), (texture, texture_copy)]);
    let kind = effect_asset_kind();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: destination,
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    for revision in [None, Some(ids.generate())] {
        let mut document = AssetDocument::decode(&fx_json()).unwrap();
        document
            .bind(
                "smoke",
                AssetRef {
                    asset: texture,
                    revision,
                },
            )
            .unwrap();
        let bytes = document.encode().unwrap();
        let exact = cell_project::ProjectDocumentIdentityMap {
            assets: identities
                .iter()
                .map(|(old, new)| (*old, new.asset))
                .collect(),
            revisions: revision
                .zip(texture_copy.revision)
                .map(|(old, new)| BTreeMap::from([((texture, old), new)]))
                .unwrap_or_default(),
            ..Default::default()
        };
        let copied = EffectAdapter::new()
            .prepare_package_document_with_identities(source, &bytes, &context, &exact)
            .unwrap();
        let refs = EffectAdapter::new().referenced_assets(&copied).unwrap();
        assert_eq!(refs[0].asset, texture_copy.asset);
        assert_eq!(refs[0].pinned_revision, revision.and(texture_copy.revision));
        assert!(
            EffectAdapter::new()
                .prepare_package_document_with_identities(
                    source,
                    &bytes,
                    &context,
                    &Default::default()
                )
                .is_err()
        );
    }
}

#[test]
fn package_prefab_remaps_pinned_effect_and_local_anchor_together() {
    let mut ids = SequenceIdGenerator::new(9940);
    let source: AssetId = ids.generate();
    let effect: AssetId = ids.generate();
    let destination = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let effect_copy = ImportAssetIdentity {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let mut prefab = PrefabDocument::new(source, "Pinned FX");
    let root = prefab.root;
    let transform = prefab.scene.entities[&root].components[0];
    let effect_revision = ids.generate();
    prefab
        .scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::Effect(EffectComponent {
                effect: AssetRef {
                    asset: effect,
                    revision: Some(effect_revision),
                },
                enabled: true,
                seed_override: None,
                tint: [1.; 4],
                intensity: 1.,
                anchors: BTreeMap::from([(
                    LocalId::new("root").unwrap(),
                    EffectAnchorBinding {
                        target: EffectTarget::PrefabLocal {
                            entity: root,
                            component: transform,
                            model_node: None,
                        },
                        offset: SceneTransform::default(),
                    },
                )]),
                clock: EffectClockBinding::Scene {
                    group: LocalId::new("lesson").unwrap(),
                },
                clip_phase_maps: vec![],
                phase_offset_ticks: 0,
            }),
        )
        .unwrap();
    let adapter = PrefabProjectAdapter::new();
    let bindings = BTreeMap::new();
    let context = ImportDocumentContext {
        destination_project: None,
        identity: destination,
        kind: &AssetKind::Prefab,
        blobs: &[],
        bindings: &bindings,
    };
    let copy = adapter
        .prepare_package_document_with_identities(
            source,
            &adapter.encode(&prefab).unwrap(),
            &context,
            &cell_project::ProjectDocumentIdentityMap {
                assets: BTreeMap::from([(source, destination.asset), (effect, effect_copy.asset)]),
                revisions: BTreeMap::from([(
                    (effect, effect_revision),
                    effect_copy.revision.unwrap(),
                )]),
                ..Default::default()
            },
        )
        .unwrap();
    let copy = adapter.decode(&copy).unwrap();
    assert_ne!(copy.root, root);
    let fx = copy
        .scene
        .components
        .values()
        .find_map(|c| match &c.kind {
            SceneComponentKind::Effect(fx) => Some(fx),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        fx.effect,
        AssetRef {
            asset: effect_copy.asset,
            revision: effect_copy.revision
        }
    );
    let anchor = &fx.anchors.values().next().unwrap().target;
    assert_eq!(anchor.entity(), copy.root);
    assert_eq!(copy.scene.components[&anchor.component()].entity, copy.root);
}
