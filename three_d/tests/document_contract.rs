use cell_3d::document::{PrefabDocument, PrefabDocumentError, SceneDocument, SceneDocumentError};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::AssetId;

// Fixed current field order, ID prefixes and namespace-derived Prefab identity.
// These fixtures are independent of the codec and include the mandatory baseline header.
#[test]
fn scene_v2_bytes_and_identity_are_preserved_and_v1_is_rejected() {
    let fixture = include_str!("fixtures/scene-v2.json").trim();
    let mut ids = SequenceIdGenerator::default();
    let mut scene = SceneDocument::new("Root");
    scene.create_entity(&mut ids, None, "Root").unwrap();
    assert_eq!(serde_json::to_string(&scene).unwrap(), fixture);
    let reopened: SceneDocument = serde_json::from_str(fixture).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, scene);
    assert!(serde_json::from_str::<SceneDocument>(include_str!("fixtures/scene-v1.json")).is_err());
}

#[test]
fn prefab_v2_bytes_and_derived_identity_are_preserved_and_v1_is_rejected() {
    let fixture = include_str!("fixtures/prefab-v2.json").trim();
    let asset = SequenceIdGenerator::default().generate::<AssetId>();
    let prefab = PrefabDocument::new(asset, "Prefab");
    assert_eq!(serde_json::to_string(&prefab).unwrap(), fixture);
    let reopened: PrefabDocument = serde_json::from_str(fixture).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, prefab);
    assert!(
        serde_json::from_str::<PrefabDocument>(include_str!("fixtures/prefab-v1.json")).is_err()
    );
}

#[test]
fn prefab_errors_remain_pure_and_distinguish_invalid_from_unsupported() {
    let asset = SequenceIdGenerator::default().generate::<AssetId>();
    let original = PrefabDocument::new(asset, "Prefab");
    let mut document = original.clone();
    document.schema_version = 1;
    assert_eq!(
        document.validate(),
        Err(PrefabDocumentError::UnsupportedFormat)
    );
    document = original.clone();
    document.root = "sceneentity:00000000-0000-0000-0000-000000000099"
        .parse()
        .unwrap();
    assert_eq!(document.validate(), Err(PrefabDocumentError::InvalidRoot));
    document = original.clone();
    document.scene.roots.clear();
    assert_eq!(
        document.validate(),
        Err(PrefabDocumentError::Scene(
            SceneDocumentError::InvalidHierarchy
        ))
    );
    document = original;
    document
        .scene
        .instantiate_prefab(
            &mut SequenceIdGenerator::new(100),
            Some(document.root),
            asset,
            "Nested",
        )
        .unwrap();
    assert_eq!(
        document.validate(),
        Err(PrefabDocumentError::NestedPrefabUnsupported)
    );
}
