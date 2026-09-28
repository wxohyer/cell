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
    scene.schema_version = 7;
    assert!(matches!(
        scene.validate(),
        Err(SceneDocumentError::UnsupportedSchema(7))
    ));
    assert!(scene.migrate_behavior().is_err());
}
