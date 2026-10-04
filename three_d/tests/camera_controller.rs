use cell_3d::{camera_controller::*, document::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn all_three_current_controllers_roundtrip_as_independent_components() {
    let mut ids = SequenceIdGenerator::new(88_000_000);
    let mut scene = SceneDocument::new("three cameras");
    for kind in CameraControllerKind::ALL {
        let entity = scene.create_entity(&mut ids, None, kind.type_id()).unwrap();
        scene
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        let config = kind.default_config();
        config.validate().unwrap();
        let component = scene
            .add_component(&mut ids, entity, config.clone().into_component())
            .unwrap();
        assert_eq!(
            CameraControllerConfig::from_component(&scene.components[&component].kind),
            Some(config)
        );
    }
    scene.validate().unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, scene);
    let json = String::from_utf8(bytes).unwrap();
    for kind in CameraControllerKind::ALL {
        assert!(json.contains(kind.type_id()));
    }
    for runtime in ["pivot", "velocity", "pressed_keys", "captured_pointer"] {
        assert!(!json.contains(runtime));
    }
    let prefab = PrefabDocument::new(ids.generate(), "default");
    assert_eq!(prefab.schema_id, "cell.prefab");
}
#[test]
fn component_dependencies_and_uniqueness_reject_without_mutating_author_data() {
    let mut ids = SequenceIdGenerator::new(88_001_000);
    let mut scene = SceneDocument::new("rules");
    let entity = scene.create_entity(&mut ids, None, "camera").unwrap();
    let before = scene.clone();
    assert_eq!(
        scene.add_component(
            &mut ids,
            entity,
            CameraControllerKind::Fly.default_config().into_component()
        ),
        Err(SceneDocumentError::CameraControllerRequiresCamera(entity))
    );
    assert_eq!(scene, before);
    let camera = scene
        .add_component(
            &mut ids,
            entity,
            SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    let before = scene.clone();
    assert_eq!(
        scene.add_component(
            &mut ids,
            entity,
            SceneCamera::perspective_default().into_component()
        ),
        Err(SceneDocumentError::DuplicateCamera(entity))
    );
    assert_eq!(scene, before);
    let controller = scene
        .add_component(
            &mut ids,
            entity,
            CameraControllerKind::Orbit
                .default_config()
                .into_component(),
        )
        .unwrap();
    let before = scene.clone();
    assert_eq!(
        scene.add_component(
            &mut ids,
            entity,
            CameraControllerKind::Fly.default_config().into_component()
        ),
        Err(SceneDocumentError::DuplicateCameraController(entity))
    );
    assert_eq!(scene, before);
    let mut forged = scene.clone();
    forged.components.remove(&camera);
    forged
        .entities
        .get_mut(&entity)
        .unwrap()
        .components
        .retain(|id| *id != camera);
    assert_eq!(
        forged.validate(),
        Err(SceneDocumentError::CameraControllerRequiresCamera(entity))
    );
    let mut forged = scene.clone();
    forged.components.get_mut(&controller).unwrap().kind =
        SceneCamera::perspective_default().into_component();
    assert_eq!(
        forged.validate(),
        Err(SceneDocumentError::DuplicateCamera(entity))
    );
}
#[test]
fn removing_camera_cascades_controller_and_main_while_transform_identity_survives() {
    let mut ids = SequenceIdGenerator::new(88_002_000);
    let mut scene = SceneDocument::new("cascade");
    let entity = scene.create_entity(&mut ids, None, "camera").unwrap();
    let transform = scene.entities[&entity].components[0];
    let camera = scene
        .add_component(
            &mut ids,
            entity,
            SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    let controller = scene
        .add_component(
            &mut ids,
            entity,
            CameraControllerKind::PlanarMove
                .default_config()
                .into_component(),
        )
        .unwrap();
    scene.set_main_camera(Some(camera)).unwrap();
    let before = scene.clone();
    assert!(scene.remove_component(camera));
    scene.validate().unwrap();
    assert_eq!(scene.main_camera, None);
    assert!(!scene.components.contains_key(&controller));
    assert_eq!(scene.entities[&entity].components, [transform]);
    assert_eq!(scene.components[&transform], before.components[&transform]);
    assert!(!scene.remove_component(transform));
    let reopened: SceneDocument =
        serde_json::from_slice(&serde_json::to_vec(&scene).unwrap()).unwrap();
    assert_eq!(reopened, scene);
    let mut alone = before;
    assert!(alone.remove_component(controller));
    assert_eq!(alone.main_camera, Some(camera));
    alone.validate().unwrap();
}
#[test]
fn config_validates_disabled_modes_and_rejects_nonfinite_limits_and_zero_up() {
    let default = OrbitCameraController::default();
    for (field, value) in [
        ("focus", f64::NAN),
        ("decay", 0.),
        ("rotation", f64::INFINITY),
        ("min_distance", 0.),
        ("pitch", 90.),
        ("height", -1.),
    ] {
        let mut c = default.clone();
        c.enabled = false;
        match field {
            "focus" => c.focus_distance = value,
            "decay" => c.inertia_decay = value,
            "rotation" => c.rotation_sensitivity_deg = value,
            "min_distance" => c.min_distance = value,
            "pitch" => c.max_pitch_deg = value,
            _ => c.max_orthographic_height = value,
        }
        assert!(c.validate().is_err(), "{field}");
    }
    for kind in [CameraControllerKind::PlanarMove, CameraControllerKind::Fly] {
        let mut config = kind.default_config();
        match &mut config {
            CameraControllerConfig::PlanarMove(c) => {
                c.enabled = false;
                c.world_up = [0.; 3];
            }
            CameraControllerConfig::Fly(c) => {
                c.enabled = false;
                c.world_up = [0.; 3];
            }
            _ => unreachable!(),
        }
        assert!(config.validate().is_err());
    }
}
#[test]
fn controller_codec_does_not_default_missing_fields_or_accept_runtime_state() {
    for kind in CameraControllerKind::ALL {
        let original = serde_json::to_value(kind.default_config().into_component()).unwrap();
        let mut missing = original.clone();
        missing.as_object_mut().unwrap().remove("enabled");
        assert!(serde_json::from_value::<SceneComponentKind>(missing).is_err());
        let mut extra = original;
        extra["pivot"] = serde_json::json!([0., 0., 0.]);
        assert!(serde_json::from_value::<SceneComponentKind>(extra).is_err());
    }
}
