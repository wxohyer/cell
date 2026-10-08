#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{
    asset::{AssetRef, LocalId},
    document::*,
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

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
fn current_defaults_and_fixed_bytes_preserve_identity_and_omit_empty_fields() {
    assert_eq!(SCENE_DOCUMENT_SCHEMA_VERSION, 2);
    assert_eq!(SceneDocument::new("New").schema_version, 2);
    for bytes in [
        include_str!("fixtures/scene-v2.json").trim(),
        include_str!("fixtures/prefab-v2.json").trim(),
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
fn current_binding_field_supports_explicit_none() {
    let mut fixture = Fixture::new();
    fixture.bind_both();
    fixture.scene.validate().unwrap();
    let bytes = serde_json::to_vec(&fixture.scene).unwrap();
    let reopened: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    reopened.validate().unwrap();
    assert_eq!(reopened, fixture.scene);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn current_codec_rejects_old_positional_materials_and_property_overrides() {
    let fixture = Fixture::new();
    let original = serde_json::to_value(&fixture.scene).unwrap();
    for (component, field) in [(fixture.mesh, "materials"), (fixture.instance, "overrides")] {
        let mut value = original.clone();
        value["components"][component.to_string()]["kind"][field] = serde_json::json!([]);
        assert!(serde_json::from_value::<SceneDocument>(value).is_err());
    }
    assert_eq!(serde_json::to_value(&fixture.scene).unwrap(), original);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn duplicate_targets_are_rejected_independently_of_material_value() {
    for mesh in [true, false] {
        let mut fixture = Fixture::new();
        fixture.scene.schema_version = SCENE_DOCUMENT_SCHEMA_VERSION;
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
        fixture.scene.schema_version = SCENE_DOCUMENT_SCHEMA_VERSION;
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
    fixture.scene.schema_version = SCENE_DOCUMENT_SCHEMA_VERSION;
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
fn material_inheritance_explicit_none_floating_and_pin_survive_json_roundtrip() {
    let mut fixture = Fixture::new();
    fixture.scene.schema_version = SCENE_DOCUMENT_SCHEMA_VERSION;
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
}
