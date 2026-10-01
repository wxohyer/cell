#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::collections::{BTreeMap, BTreeSet};

use cell_3d::{
    asset::{AssetError, AssetRef},
    document::{
        PREFAB_MODEL_BINDING, PrefabDocument, PrefabImportDraft, SceneComponentId,
        SceneComponentKind, SceneTransform,
    },
};
use db::AssetId;

const PREFAB_ASSET: &str = "asset:00000000-0000-0000-0000-000000000001";
const MODEL_ASSET: &str = "asset:00000000-0000-0000-0000-000000000002";
const FIRST_CLIP: &str = "asset:00000000-0000-0000-0000-000000000003";
const SECOND_CLIP: &str = "asset:00000000-0000-0000-0000-000000000004";
const ROOT: &str = "sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b";
const TRANSFORM: &str = "scenecomponent:020c2952-c49c-5fb4-a531-c5436481236c";
const RENDERER: &str = "scenecomponent:23483a0c-98ba-5ec8-bb63-c641ba4ac4a1";

// Fixed v1 bytes retain the existing prefab-v1 fixture's root/Transform and add the
// namespace-derived MeshRenderer. This expectation does not call the ID derivation code.
const RESOLVED_V1: &str = r#"{"format":"cell.prefab","schema_version":1,"root":"sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b","scene":{"schema_version":1,"name":"Prefab","roots":["sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b"],"entities":{"sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b":{"id":"sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b","name":"Prefab","active":true,"parent":null,"children":[],"components":["scenecomponent:020c2952-c49c-5fb4-a531-c5436481236c","scenecomponent:23483a0c-98ba-5ec8-bb63-c641ba4ac4a1"],"prefab_source":null}},"components":{"scenecomponent:020c2952-c49c-5fb4-a531-c5436481236c":{"id":"scenecomponent:020c2952-c49c-5fb4-a531-c5436481236c","entity":"sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b","kind":{"component":"transform","translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0,1.0],"scale":[1.0,1.0,1.0]}},"scenecomponent:23483a0c-98ba-5ec8-bb63-c641ba4ac4a1":{"id":"scenecomponent:23483a0c-98ba-5ec8-bb63-c641ba4ac4a1","entity":"sceneentity:5908a4a6-b115-5f72-983c-1300e6e2d93b","kind":{"component":"mesh_renderer","model":"asset:00000000-0000-0000-0000-000000000002","materials":[],"cast_shadows":true,"receive_shadows":true}}}}}"#;

fn asset(value: &str) -> AssetId {
    value.parse().unwrap()
}

fn bindings(model: AssetId) -> BTreeMap<String, AssetRef> {
    BTreeMap::from([(
        PREFAB_MODEL_BINDING.into(),
        AssetRef {
            asset: model,
            revision: None,
        },
    )])
}

fn components(prefab: &PrefabDocument) -> BTreeSet<SceneComponentId> {
    prefab.scene.components.keys().copied().collect()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn draft_roundtrip_resolves_to_fixed_formal_prefab_v1_bytes() {
    assert_eq!(PREFAB_MODEL_BINDING, "model");
    let draft = PrefabImportDraft::new("Prefab");
    let compact = br#"{"schema_id":"cell.prefab_import","schema_version":1,"name":"Prefab"}"#;
    let decoded = PrefabImportDraft::decode(compact).unwrap();
    assert_eq!(decoded, draft);
    let bytes = decoded.encode().unwrap();
    assert_eq!(
        bytes,
        b"{\n  \"schema_id\": \"cell.prefab_import\",\n  \"schema_version\": 1,\n  \"name\": \"Prefab\"\n}"
    );
    let reopened = PrefabImportDraft::decode(&bytes).unwrap();
    assert_eq!(reopened, draft);
    assert_eq!(reopened.encode().unwrap(), bytes);
    let prefab = draft
        .resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET)))
        .unwrap();
    prefab.validate().unwrap();
    let bytes = serde_json::to_vec(&prefab).unwrap();
    assert_eq!(bytes, RESOLVED_V1.as_bytes());
    let reopened: PrefabDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, prefab);
    assert_eq!(prefab.root.to_string(), ROOT);
    assert_eq!(prefab.scene.roots, [prefab.root]);
    assert_eq!(prefab.scene.entities.len(), 1);
    assert_eq!(prefab.scene.components.len(), 2);
    assert_eq!(
        prefab.scene.transform(prefab.root),
        Some(&SceneTransform::default())
    );
    let renderer: SceneComponentId = RENDERER.parse().unwrap();
    assert!(matches!(
        &prefab.scene.components[&renderer].kind,
        SceneComponentKind::MeshRenderer {
            model,
            materials,
            cast_shadows: true,
            receive_shadows: true,
            ..
        } if *model == asset(MODEL_ASSET) && materials.is_empty()
    ));

    let mut original_shell = prefab;
    original_shell.scene.components.remove(&renderer);
    original_shell
        .scene
        .entities
        .get_mut(&original_shell.root)
        .unwrap()
        .components
        .retain(|id| id != &renderer);
    assert_eq!(
        serde_json::to_string(&original_shell).unwrap(),
        include_str!("fixtures/prefab-v1.json").trim()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn animated_v2_resolves_ordered_clip_bindings_to_root_animator() {
    let draft = PrefabImportDraft::new_animated("Animated Prefab", 2).unwrap();
    assert_eq!(draft.schema_version, 2);
    assert_eq!(draft.animation_count, 2);
    let compact = serde_json::to_vec(&draft).unwrap();
    let decoded = PrefabImportDraft::decode(&compact).unwrap();
    assert_eq!(decoded, draft);
    let bytes = decoded.encode().unwrap();
    let reopened = PrefabImportDraft::decode(&bytes).unwrap();
    assert_eq!(reopened, draft);
    assert_eq!(reopened.encode().unwrap(), bytes);
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("\"animation_count\": 2")
    );

    let mut bound = bindings(asset(MODEL_ASSET));
    bound.insert(
        PrefabImportDraft::animation_binding(0),
        AssetRef {
            asset: asset(FIRST_CLIP),
            revision: None,
        },
    );
    bound.insert(
        PrefabImportDraft::animation_binding(1),
        AssetRef {
            asset: asset(SECOND_CLIP),
            revision: None,
        },
    );
    let prefab = draft.resolve(asset(PREFAB_ASSET), &bound).unwrap();
    prefab.validate().unwrap();
    assert_eq!(prefab.scene.entities.len(), 1);
    assert_eq!(prefab.scene.components.len(), 3);
    let animators: Vec<_> = prefab
        .scene
        .components
        .values()
        .filter_map(|component| match &component.kind {
            SceneComponentKind::Animator {
                controller,
                clips,
                autoplay,
                speed,
            } => Some((controller, clips, autoplay, speed)),
            _ => None,
        })
        .collect();
    assert_eq!(animators.len(), 1);
    assert_eq!(animators[0].0, &None);
    assert_eq!(animators[0].1, &vec![asset(FIRST_CLIP), asset(SECOND_CLIP)]);
    assert!(*animators[0].2);
    assert_eq!(*animators[0].3, 1.0);

    let repeated = draft.resolve(asset(PREFAB_ASSET), &bound).unwrap();
    assert_eq!(
        repeated, prefab,
        "generated Animator identity must be stable"
    );

    let mut missing_slot = bound.clone();
    let second = missing_slot
        .remove(&PrefabImportDraft::animation_binding(1))
        .unwrap();
    missing_slot.insert("animation/0002".into(), second);
    assert!(matches!(
        draft.resolve(asset(PREFAB_ASSET), &missing_slot),
        Err(AssetError::Invalid("Prefab draft Animation binding"))
    ));

    let mut pinned = bound.clone();
    pinned
        .get_mut(&PrefabImportDraft::animation_binding(0))
        .unwrap()
        .revision = Some(
        "revision:00000000-0000-0000-0000-000000000009"
            .parse()
            .unwrap(),
    );
    assert!(matches!(
        draft.resolve(asset(PREFAB_ASSET), &pinned),
        Err(AssetError::Invalid("Prefab cannot encode pinned bindings"))
    ));

    let mut duplicate = bound;
    duplicate
        .get_mut(&PrefabImportDraft::animation_binding(1))
        .unwrap()
        .asset = asset(FIRST_CLIP);
    assert!(matches!(
        draft.resolve(asset(PREFAB_ASSET), &duplicate),
        Err(AssetError::Invalid(
            "Prefab draft bindings must reference distinct external assets"
        ))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn model_binding_requires_exactly_one_unpinned_nonself_target() {
    let draft = PrefabImportDraft::new("Prefab");
    let reference = AssetRef {
        asset: asset(MODEL_ASSET),
        revision: None,
    };
    let missing = BTreeMap::new();
    let wrong_slot = BTreeMap::from([("Model".into(), reference)]);
    let extra = BTreeMap::from([
        (PREFAB_MODEL_BINDING.into(), reference),
        ("extra".into(), reference),
    ]);
    let pinned = BTreeMap::from([(
        PREFAB_MODEL_BINDING.into(),
        AssetRef {
            revision: Some(
                "revision:00000000-0000-0000-0000-000000000009"
                    .parse()
                    .unwrap(),
            ),
            ..reference
        },
    )]);
    let self_reference = bindings(asset(PREFAB_ASSET));
    for (bindings, expected) in [
        (missing, "Prefab draft requires one Model binding"),
        (wrong_slot, "Prefab draft Model binding"),
        (extra, "Prefab draft requires one Model binding"),
        (pinned, "Prefab v1 cannot encode a pinned Model binding"),
        (self_reference, "Prefab cannot be its own Model"),
    ] {
        let error = draft.resolve(asset(PREFAB_ASSET), &bindings).unwrap_err();
        assert!(
            matches!(error, AssetError::Invalid(reason) if reason == expected),
            "{error}"
        );
    }
    draft
        .resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET)))
        .unwrap()
        .validate()
        .unwrap();
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn codec_rejects_malformed_unknown_and_oversized_input_with_distinct_errors() {
    for invalid in [
        b"".as_slice(),
        b"{",
        b"null",
        b"[]",
        br#"{"schema_id":"cell.prefab_import","schema_version":1}"#,
        br#"{"schema_id":"cell.prefab_import","schema_version":1,"name":"Prefab","model":"external"}"#,
        br#"{"schema_id":"cell.prefab_import","schema_version":1,"name":"Prefab","name":"Other"}"#,
        br#"{"schema_id":"cell.prefab_import","schema_version":1,"name":"Prefab"} trailing"#,
    ] {
        assert!(
            matches!(PrefabImportDraft::decode(invalid), Err(AssetError::Json(_))),
            "unexpected acceptance/classification for {invalid:?}"
        );
    }
    for (schema_id, schema_version) in [
        ("cell.prefab_import", 0),
        ("cell.prefab_import", 3),
        ("cell.prefab", 1),
    ] {
        let mut draft = PrefabImportDraft::new("Prefab");
        draft.schema_id = schema_id.into();
        draft.schema_version = schema_version;
        assert!(matches!(draft.encode(), Err(AssetError::Unsupported)));
        assert!(matches!(
            PrefabImportDraft::decode(&serde_json::to_vec(&draft).unwrap()),
            Err(AssetError::Unsupported)
        ));
        assert!(matches!(
            draft.resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET))),
            Err(AssetError::Unsupported)
        ));
    }
    let mut v1_with_animations = PrefabImportDraft::new("Prefab");
    v1_with_animations.animation_count = 1;
    let mut empty_v2 = PrefabImportDraft::new("Prefab");
    empty_v2.schema_version = 2;
    for draft in [v1_with_animations, empty_v2] {
        assert!(matches!(
            PrefabImportDraft::decode(&serde_json::to_vec(&draft).unwrap()),
            Err(AssetError::Invalid("Prefab draft animation bindings"))
        ));
    }
    assert!(matches!(
        PrefabImportDraft::new_animated("Prefab", 257),
        Err(AssetError::Invalid("Prefab draft animation bindings"))
    ));

    let draft = PrefabImportDraft::new("Prefab");
    let mut padded = draft.encode().unwrap();
    padded.resize(4096, b' ');
    assert_eq!(PrefabImportDraft::decode(&padded).unwrap(), draft);
    padded.push(b' ');
    assert!(matches!(
        PrefabImportDraft::decode(&padded),
        Err(AssetError::Budget)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn names_are_bounded_by_utf8_bytes_and_reject_blank_or_control_characters() {
    for name in [
        "".into(),
        "   ".into(),
        "\u{2003}".into(),
        "Prefab\n".into(),
        "Pre\tfab".into(),
        "Pre\0fab".into(),
        "Prefab\u{7f}".into(),
        "Prefab\u{85}".into(),
        "x".repeat(257),
        "é".repeat(129),
    ] {
        let draft = PrefabImportDraft::new(name);
        assert!(matches!(
            draft.encode(),
            Err(AssetError::Invalid("Prefab draft name"))
        ));
        assert!(matches!(
            PrefabImportDraft::decode(&serde_json::to_vec(&draft).unwrap()),
            Err(AssetError::Invalid("Prefab draft name"))
        ));
        assert!(matches!(
            draft.resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET))),
            Err(AssetError::Invalid("Prefab draft name"))
        ));
    }
    for name in ["x".repeat(256), "é".repeat(128), "  预制体  ".into()] {
        let draft = PrefabImportDraft::new(&name);
        let bytes = draft.encode().unwrap();
        assert!(std::str::from_utf8(&bytes).unwrap().contains(&name));
        let reopened = PrefabImportDraft::decode(&bytes).unwrap();
        assert_eq!(reopened.name, name);
        let prefab = reopened
            .resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET)))
            .unwrap();
        assert_eq!(prefab.scene.name, name);
        assert_eq!(prefab.scene.entities[&prefab.root].name, name);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn generated_identities_depend_on_prefab_namespace_and_survive_name_or_model_changes() {
    let draft = PrefabImportDraft::new("Prefab");
    let original = draft
        .resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET)))
        .unwrap();
    let expected: BTreeSet<SceneComponentId> =
        BTreeSet::from([TRANSFORM.parse().unwrap(), RENDERER.parse().unwrap()]);
    assert_eq!(components(&original), expected);
    let repeated = draft
        .resolve(asset(PREFAB_ASSET), &bindings(asset(MODEL_ASSET)))
        .unwrap();
    assert_eq!(repeated, original);

    let another_model = asset("asset:00000000-0000-0000-0000-000000000004");
    for (draft, model) in [
        (PrefabImportDraft::new("Renamed Prefab"), asset(MODEL_ASSET)),
        (draft.clone(), another_model),
    ] {
        let changed = draft
            .resolve(asset(PREFAB_ASSET), &bindings(model))
            .unwrap();
        assert_eq!(changed.root, original.root);
        assert_eq!(components(&changed), expected);
        assert_eq!(changed.scene.name, draft.name);
        let renderer: SceneComponentId = RENDERER.parse().unwrap();
        assert!(matches!(
            &changed.scene.components[&renderer].kind,
            SceneComponentKind::MeshRenderer { model: actual, .. } if *actual == model
        ));
        assert_eq!(
            changed.scene.entities[&changed.root].components,
            original.scene.entities[&original.root].components
        );
    }

    let other = draft
        .resolve(
            asset("asset:00000000-0000-0000-0000-000000000003"),
            &bindings(asset(MODEL_ASSET)),
        )
        .unwrap();
    assert_ne!(other.root, original.root);
    assert!(components(&other).is_disjoint(&components(&original)));
    assert_eq!(other.scene.entities.len(), 1);
    assert_eq!(other.scene.components.len(), 2);
    other.validate().unwrap();
}
