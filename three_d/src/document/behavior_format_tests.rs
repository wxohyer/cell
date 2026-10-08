use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn inline_scene() -> SceneDocument {
    use blueprint_definition::*;
    let mut ids = SequenceIdGenerator::new(64_000_200);
    let mut scene = SceneDocument::new("current inline");
    let behavior = EmbeddedBehavior {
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
    };
    scene.attachment = Some(BehaviorAttachment::from_inline(ids.generate(), behavior));
    scene
}
#[test]
fn current_attachment_roundtrip_preserves_author_hierarchy_and_ids() {
    let mut scene = inline_scene();
    let mut ids = SequenceIdGenerator::new(64_000_000);
    let root = scene.create_entity(&mut ids, None, "root").unwrap();
    let child = scene.create_entity(&mut ids, Some(root), "child").unwrap();
    scene
        .set_transform(
            child,
            SceneTransform {
                translation: [1., 2., 3.],
                ..Default::default()
            },
        )
        .unwrap();
    scene.validate().unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, scene);
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(value.get("behavior").is_none());
    assert!(value.get("attachment").is_some());
}
#[test]
fn current_prefab_attachment_has_one_owner_and_matching_headers() {
    let mut ids = SequenceIdGenerator::new(64_000_100);
    let mut prefab = PrefabDocument::new(ids.generate(), "behavior Prefab");
    prefab.scene.attachment = inline_scene().attachment;
    prefab.validate().unwrap();
    let reopened: PrefabDocument =
        serde_json::from_slice(&serde_json::to_vec(&prefab).unwrap()).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, prefab);
    assert_eq!(prefab.schema_version, 2);
    assert_eq!(prefab.scene.schema_version, 2);
}
#[test]
fn current_shared_attachment_has_no_embedded_body_and_rejects_old_behavior_even_null() {
    let mut ids = SequenceIdGenerator::new(64_000_400);
    let mut scene = inline_scene();
    let definition = scene.attachment.as_ref().unwrap().definition_id();
    scene.attachment.as_mut().unwrap().source = blueprint_definition::BehaviorSource::Shared {
        resource: SceneBehaviorResource {
            asset: ids.generate(),
            revision: None,
            kind: db::AssetKind::Custom("blueprint_library".into()),
        },
        definition,
    };
    scene.validate().unwrap();
    let mut value = serde_json::to_value(&scene).unwrap();
    assert!(value["attachment"]["source"]["definition"].is_string());
    assert!(value["attachment"]["source"].get("graphs").is_none());
    value["behavior"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<SceneDocument>(value).is_err());
}
#[test]
fn current_codec_rejects_all_old_headers_without_mutating_source() {
    let scene = inline_scene();
    let original = serde_json::to_value(&scene).unwrap();
    for version in [0, 1, 3, 4, 5, 6, 7, 8, 9, 99] {
        let mut value = original.clone();
        value["schema_version"] = version.into();
        assert!(serde_json::from_value::<SceneDocument>(value).is_err());
    }
    for field in ["format_generation", "schema_id"] {
        let mut value = original.clone();
        value.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<SceneDocument>(value).is_err());
        let mut value = original.clone();
        value[field] = "old".into();
        assert!(serde_json::from_value::<SceneDocument>(value).is_err());
    }
    assert_eq!(serde_json::to_value(scene).unwrap(), original);
}
#[test]
fn optional_current_attachment_and_main_keep_legal_null_semantics() {
    let scene = SceneDocument::new("empty");
    let mut value = serde_json::to_value(&scene).unwrap();
    assert!(value.get("main_camera").is_none());
    assert!(value.get("attachment").is_none());
    value["main_camera"] = serde_json::Value::Null;
    value["attachment"] = serde_json::Value::Null;
    assert_eq!(
        serde_json::from_value::<SceneDocument>(value).unwrap(),
        scene
    );
}
