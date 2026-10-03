#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{
    asset::{AssetRef, LocalId},
    document::*,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::AssetId;

struct Fixture {
    scene: SceneDocument,
    mesh: SceneComponentId,
    instance: SceneComponentId,
    mesh_binding: MeshMaterialBinding,
    prefab_binding: PrefabMaterialBinding,
    ids: SequenceIdGenerator,
}

impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(31_000_000);
        let model = ids.generate();
        let prefab = ids.generate();
        let mut scene = SceneDocument::new("Stable bindings");
        let root = scene.create_entity(&mut ids, None, "Mesh").unwrap();
        let mesh = scene
            .add_component(
                &mut ids,
                root,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: Vec::new(),
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let placement = scene
            .instantiate_prefab(&mut ids, None, prefab, "Placement")
            .unwrap();
        let instance = scene.entities[&placement]
            .components
            .iter()
            .copied()
            .find(|id| {
                matches!(
                    scene.components[id].kind,
                    SceneComponentKind::PrefabInstance { .. }
                )
            })
            .unwrap();
        Self {
            scene,
            mesh,
            instance,
            mesh_binding: MeshMaterialBinding {
                model,
                slot: LocalId::new("slot:surface").unwrap(),
                material: None,
            },
            // These IDs intentionally belong to a Definition, not the author Scene.
            prefab_binding: PrefabMaterialBinding {
                prefab,
                entity: ids.generate(),
                component: ids.generate(),
                model,
                slot: LocalId::new("slot:surface").unwrap(),
                material: None,
            },
            ids,
        }
    }

    fn mesh_bindings(&mut self) -> &mut Vec<MeshMaterialBinding> {
        let SceneComponentKind::MeshRenderer {
            material_bindings, ..
        } = &mut self.scene.components.get_mut(&self.mesh).unwrap().kind
        else {
            unreachable!()
        };
        material_bindings
    }

    fn prefab_bindings(&mut self) -> &mut Vec<PrefabMaterialBinding> {
        let SceneComponentKind::PrefabInstance {
            material_bindings, ..
        } = &mut self.scene.components.get_mut(&self.instance).unwrap().kind
        else {
            unreachable!()
        };
        material_bindings
    }

    fn bind_both(&mut self) {
        let mesh = self.mesh_binding.clone();
        let prefab = self.prefab_binding.clone();
        self.mesh_bindings().push(mesh);
        self.prefab_bindings().push(prefab);
    }
}

fn invalid_binding(scene: &SceneDocument) {
    assert!(matches!(
        scene.validate(),
        Err(SceneDocumentError::InvalidMaterialBinding(_))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn v1_defaults_and_fixed_bytes_stay_unchanged_and_empty_fields_are_omitted() {
    assert_eq!(SCENE_DOCUMENT_SCHEMA_VERSION, 1);
    assert_eq!(SceneDocument::new("New").schema_version, 1);
    for bytes in [
        include_str!("fixtures/scene-v1.json").trim(),
        include_str!("fixtures/prefab-v1.json").trim(),
    ] {
        if bytes.contains("cell.prefab") {
            let document: PrefabDocument = serde_json::from_str(bytes).unwrap();
            document.validate().unwrap();
            assert_eq!(serde_json::to_string(&document).unwrap(), bytes);
        } else {
            let document: SceneDocument = serde_json::from_str(bytes).unwrap();
            document.validate().unwrap();
            assert_eq!(serde_json::to_string(&document).unwrap(), bytes);
        }
    }
    let fixture = Fixture::new();
    let bytes = serde_json::to_string(&fixture.scene).unwrap();
    assert!(!bytes.contains("material_bindings"));
    let reopened: SceneDocument = serde_json::from_str(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, fixture.scene);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn v1_rejects_each_new_binding_field_even_when_the_value_is_explicit_none() {
    for mesh in [true, false] {
        let mut fixture = Fixture::new();
        if mesh {
            let binding = fixture.mesh_binding.clone();
            fixture.mesh_bindings().push(binding);
        } else {
            let binding = fixture.prefab_binding.clone();
            fixture.prefab_bindings().push(binding);
        }
        let bytes = serde_json::to_vec(&fixture.scene).unwrap();
        let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
        invalid_binding(&reopened);
        assert!(reopened.migrate_material_bindings().is_err());
        assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn v2_rejects_legacy_mesh_skinned_and_prefab_values_without_mutating_v1() {
    for mode in 0..3 {
        let mut fixture = Fixture::new();
        let material = fixture.ids.generate::<AssetId>();
        match mode {
            0 => {
                let SceneComponentKind::MeshRenderer { materials, .. } = &mut fixture
                    .scene
                    .components
                    .get_mut(&fixture.mesh)
                    .unwrap()
                    .kind
                else {
                    unreachable!()
                };
                materials.push(material);
            }
            1 => {
                fixture
                    .scene
                    .components
                    .get_mut(&fixture.mesh)
                    .unwrap()
                    .kind = SceneComponentKind::SkinnedMeshRenderer {
                    model: fixture.mesh_binding.model,
                    materials: vec![material],
                    skin: None,
                };
            }
            _ => {
                let SceneComponentKind::PrefabInstance { overrides, .. } = &mut fixture
                    .scene
                    .components
                    .get_mut(&fixture.instance)
                    .unwrap()
                    .kind
                else {
                    unreachable!()
                };
                overrides.push(PrefabOverride {
                    local_key: "root".into(),
                    property_path: "material".into(),
                    value: SceneValue::Asset(material),
                });
            }
        }
        fixture.scene.validate().unwrap();
        let before = serde_json::to_vec(&fixture.scene).unwrap();
        assert_eq!(
            fixture.scene.migrate_material_bindings(),
            Err(SceneDocumentError::LegacyMaterialMigration)
        );
        assert_eq!(serde_json::to_vec(&fixture.scene).unwrap(), before);
        fixture.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
        invalid_binding(&fixture.scene);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn duplicate_targets_are_rejected_independently_of_material_value() {
    for mesh in [true, false] {
        let mut fixture = Fixture::new();
        fixture.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
        fixture.bind_both();
        fixture.scene.validate().unwrap();
        let material = Some(AssetRef {
            asset: fixture.ids.generate(),
            revision: Some(fixture.ids.generate()),
        });
        if mesh {
            let mut duplicate = fixture.mesh_binding.clone();
            duplicate.material = material;
            fixture.mesh_bindings().push(duplicate);
        } else {
            let mut duplicate = fixture.prefab_binding.clone();
            duplicate.material = material;
            fixture.prefab_bindings().push(duplicate);
        }
        invalid_binding(&fixture.scene);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn foreign_model_or_definition_is_rejected_even_for_explicit_none() {
    for mesh in [true, false] {
        let mut fixture = Fixture::new();
        fixture.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
        fixture.bind_both();
        let foreign = fixture.ids.generate();
        if mesh {
            fixture.mesh_bindings()[0].model = foreign;
        } else {
            fixture.prefab_bindings()[0].prefab = foreign;
        }
        invalid_binding(&fixture.scene);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_component_identity_keeps_equal_slot_names_distinct() {
    let mut fixture = Fixture::new();
    fixture.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    fixture.bind_both();
    let mut other_component = fixture.prefab_binding.clone();
    other_component.component = fixture.ids.generate();
    fixture.prefab_bindings().push(other_component);
    // Pure format validation does not mistake Definition IDs for author Scene IDs.
    // Existence and ownership of those remote members are checked by the Adapter.
    fixture.scene.validate().unwrap();
    let bytes = serde_json::to_vec(&fixture.scene).unwrap();
    assert_eq!(
        serde_json::from_slice::<SceneDocument>(&bytes).unwrap(),
        fixture.scene
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn empty_scene_migration_changes_only_version_and_repeating_is_noop() {
    let fixture = Fixture::new();
    let before = fixture.scene.clone();
    let migrated = fixture.scene.migrate_material_bindings().unwrap().unwrap();
    assert_eq!(fixture.scene, before);
    assert_eq!(
        migrated.schema_version,
        SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION
    );
    let mut expected = before;
    expected.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    assert_eq!(migrated, expected);
    assert_eq!(migrated.migrate_material_bindings().unwrap(), None);
    let bytes = serde_json::to_vec(&migrated).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(reopened.migrate_material_bindings().unwrap(), None);
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_versions_must_match_and_migration_preserves_all_definition_ids() {
    let mut ids = SequenceIdGenerator::new(32_000_000);
    let prefab = PrefabDocument::new(ids.generate(), "Definition");
    assert_eq!(prefab.schema_version, 1);
    let migrated = prefab.migrate_material_bindings().unwrap().unwrap();
    let mut expected = prefab.clone();
    expected.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    expected.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    assert_eq!(migrated, expected);
    assert_eq!(migrated.root, prefab.root);
    assert_eq!(migrated.migrate_material_bindings().unwrap(), None);
    for (outer, inner) in [
        (1, 2),
        (2, 1),
        (
            SCENE_LIGHT_CAMERA_SCHEMA_VERSION + 1,
            SCENE_LIGHT_CAMERA_SCHEMA_VERSION + 1,
        ),
    ] {
        let mut invalid = prefab.clone();
        invalid.schema_version = outer;
        invalid.scene.schema_version = inner;
        let before = serde_json::to_vec(&invalid).unwrap();
        assert_eq!(
            invalid.validate(),
            Err(PrefabDocumentError::UnsupportedFormat)
        );
        assert!(invalid.migrate_material_bindings().is_err());
        assert_eq!(serde_json::to_vec(&invalid).unwrap(), before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_with_positional_materials_cannot_be_guessed_into_v2() {
    let mut ids = SequenceIdGenerator::new(33_000_000);
    let mut prefab = PrefabDocument::new(ids.generate(), "Legacy Definition");
    let model = ids.generate();
    let material = ids.generate();
    prefab
        .scene
        .add_component(
            &mut ids,
            prefab.root,
            SceneComponentKind::MeshRenderer {
                model,
                materials: vec![material],
                material_bindings: Vec::new(),
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    prefab.validate().unwrap();
    let before = serde_json::to_vec(&prefab).unwrap();
    assert_eq!(
        prefab.migrate_material_bindings(),
        Err(PrefabDocumentError::Scene(
            SceneDocumentError::LegacyMaterialMigration
        ))
    );
    assert_eq!(serde_json::to_vec(&prefab).unwrap(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn material_inheritance_explicit_none_floating_and_pin_survive_json_roundtrip() {
    let mut fixture = Fixture::new();
    fixture.scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
    let material = fixture.ids.generate();
    let pin = fixture.ids.generate();
    for (slot, value) in [
        ("none", None),
        (
            "floating",
            Some(AssetRef {
                asset: material,
                revision: None,
            }),
        ),
        (
            "pinned",
            Some(AssetRef {
                asset: material,
                revision: Some(pin),
            }),
        ),
    ] {
        let mut mesh = fixture.mesh_binding.clone();
        mesh.slot = LocalId::new(slot).unwrap();
        mesh.material = value;
        fixture.mesh_bindings().push(mesh);
        let mut prefab = fixture.prefab_binding.clone();
        prefab.slot = LocalId::new(slot).unwrap();
        prefab.material = value;
        fixture.prefab_bindings().push(prefab);
    }
    fixture.scene.validate().unwrap();
    let bytes = serde_json::to_vec(&fixture.scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, fixture.scene);
    assert_eq!(serde_json::to_vec(&reopened).unwrap(), bytes);
    let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    for component in [fixture.mesh, fixture.instance] {
        let bindings = json["components"][component.to_string()]["kind"]["material_bindings"]
            .as_array()
            .unwrap();
        assert_eq!(bindings.len(), 3);
        assert_eq!(bindings[0]["material"], serde_json::Value::Null);
        assert_eq!(bindings[1]["material"]["revision"], serde_json::Value::Null);
        assert_eq!(bindings[2]["material"]["revision"], pin.to_string());
        assert!(bindings.iter().all(|value| value["slot"] != "inherited"));
    }
    assert_eq!(reopened.migrate_material_bindings().unwrap(), None);
}
