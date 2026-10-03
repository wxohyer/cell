use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn behavior_upgrade_preserves_author_hierarchy_and_previous_schema_chain() {
    let mut ids = SequenceIdGenerator::new(64_000_000);
    let mut scene = SceneDocument::new("行为格式迁移");
    let root = scene.create_entity(&mut ids, None, "root").unwrap();
    let child = scene.create_entity(&mut ids, Some(root), "child").unwrap();
    scene
        .set_transform(
            child,
            SceneTransform {
                translation: [1., 2., 3.],
                ..SceneTransform::default()
            },
        )
        .unwrap();
    let before = scene.clone();
    let migrated = scene.migrate_behavior().unwrap().unwrap();
    assert_eq!(migrated.schema_version, SCENE_BEHAVIOR_SCHEMA_VERSION);
    assert_eq!(migrated.entities, before.entities);
    assert_eq!(migrated.components, before.components);
    assert_eq!(migrated.roots, before.roots);
    assert_eq!(migrated.name, before.name);
    assert!(migrated.migrate_behavior().unwrap().is_none());
    let bytes = serde_json::to_vec(&migrated).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, migrated);
    assert_eq!(scene, before);
}

#[test]
fn prefab_behavior_upgrade_has_one_owner_and_matching_inner_version() {
    let asset = SequenceIdGenerator::new(64_000_100).generate();
    let before = PrefabDocument::new(asset, "行为预制体");
    let migrated = before.migrate_behavior().unwrap().unwrap();
    assert_eq!(migrated.schema_version, 6);
    assert_eq!(migrated.scene.schema_version, 6);
    assert_eq!(migrated.root, before.root);
    assert_eq!(migrated.scene.entities, before.scene.entities);
    assert!(migrated.migrate_behavior().unwrap().is_none());
    let mut invalid = migrated;
    invalid.schema_version = 5;
    assert!(invalid.validate().is_err());
}

#[test]
fn future_scene_format_cannot_be_rewritten_by_this_writer() {
    let mut scene = SceneDocument::new("future");
    scene.schema_version = SCENE_LIGHT_CAMERA_SCHEMA_VERSION + 1;
    assert!(matches!(
        scene.validate(),
        Err(SceneDocumentError::UnsupportedSchema(version))
            if version == SCENE_LIGHT_CAMERA_SCHEMA_VERSION + 1
    ));
    assert!(scene.migrate_behavior().is_err());
}

fn inline_scene() -> SceneDocument {
    use blueprint_definition::*;
    let mut ids = SequenceIdGenerator::new(64000200);
    let mut scene = SceneDocument::new("legacy inline")
        .migrate_behavior()
        .unwrap()
        .unwrap();
    scene.behavior = Some(EmbeddedBehavior {
        definition: BlueprintDefinition {
            main_event_graph: None,
            id: ids.generate(),
            graphs: vec![],
            variables: vec![],
            events: vec![],
            interfaces: vec![],
            handlers: vec![],
            bindings: vec![],
            imports: vec![],
            types: vec![],
        },
        slot: Default::default(),
    });
    scene
}
#[test]
fn reuse_upgrade_has_explicit_slot_and_old_six_save_stays_byte_stable() {
    let scene = inline_scene();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let same: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(serde_json::to_vec(&same).unwrap(), bytes);
    let slot = SequenceIdGenerator::new(64000300).generate();
    let upgraded = scene.migrate_reuse(slot).unwrap().unwrap();
    assert_eq!(upgraded.schema_version, 7);
    assert!(upgraded.behavior.is_none());
    assert_eq!(upgraded.attachment.as_ref().unwrap().slot_id, slot);
    assert_eq!(
        upgraded.attachment.as_ref().unwrap().inline_definition(),
        Some(&scene.behavior.as_ref().unwrap().definition)
    );
    let bytes = serde_json::to_vec(&upgraded).unwrap();
    assert!(
        !String::from_utf8(bytes.clone())
            .unwrap()
            .contains("\"behavior\"")
    );
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, upgraded);
}
#[test]
fn reuse_codec_rejects_cross_version_fields_even_when_null_and_shared_has_no_body() {
    let scene = inline_scene();
    let mut six = serde_json::to_value(&scene).unwrap();
    six["attachment"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<SceneDocument>(six).is_err());
    let mut ids = SequenceIdGenerator::new(64000400);
    let mut seven = scene.migrate_reuse(ids.generate()).unwrap().unwrap();
    let definition = seven.attachment.as_ref().unwrap().definition_id();
    seven.attachment.as_mut().unwrap().source = blueprint_definition::BehaviorSource::Shared {
        resource: SceneBehaviorResource {
            asset: ids.generate(),
            revision: None,
            kind: db::AssetKind::Custom("blueprint_library".into()),
        },
        definition,
    };
    seven.validate().unwrap();
    let mut value = serde_json::to_value(&seven).unwrap();
    assert!(value["attachment"]["source"]["definition"].is_string());
    assert!(value["attachment"]["source"].get("graphs").is_none());
    value["behavior"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<SceneDocument>(value).is_err());
}
