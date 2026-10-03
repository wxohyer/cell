#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::{collections::BTreeMap, sync::Arc};

use cell_3d::{asset::*, document::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::AssetId;

const SURFACE: &str = "slot:surface";
const OTHER: &str = "slot:other";

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn renderer(model: AssetId) -> SceneComponentKind {
    SceneComponentKind::MeshRenderer {
        model,
        materials: vec![],
        material_bindings: vec![],
        cast_shadows: true,
        receive_shadows: true,
    }
}
fn bindings(
    scene: &mut SceneDocument,
    component: SceneComponentId,
) -> &mut Vec<MeshMaterialBinding> {
    let SceneComponentKind::MeshRenderer {
        material_bindings, ..
    } = &mut scene.components.get_mut(&component).unwrap().kind
    else {
        panic!("renderer")
    };
    material_bindings
}
fn material(
    projection: &SceneProjection,
    component: ProjectedComponentId,
    primitive: &str,
) -> Option<AssetRef> {
    let draws: Vec<_> = projection
        .draws
        .iter()
        .filter(|draw| draw.id.component == component && draw.id.primitive == local(primitive))
        .collect();
    assert_eq!(
        draws.len(),
        1,
        "one stable draw for {component:?}/{primitive}"
    );
    draws[0].material
}

struct Fixture {
    scene: SceneDocument,
    resources: SceneProjectionResources,
    model: ResourceVersion,
    materials: [AssetRef; 5],
    ids: SequenceIdGenerator,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(39_000_000);
        let model = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let materials = std::array::from_fn(|index| AssetRef {
            asset: ids.generate(),
            revision: (index % 2 == 0).then(|| ids.generate()),
        });
        let document = AssetDocument::decode(include_bytes!("fixtures/model-v1.json")).unwrap();
        document
            .validate_blob("geometry", include_bytes!("fixtures/triangle-v1.bin"))
            .unwrap();
        let AssetData::Model(mut description) = document.data else {
            panic!("canonical Model fixture")
        };
        description.material_slots[0].material = Some(materials[0]);
        description.material_slots.push(MaterialSlot {
            id: local(OTHER),
            material: Some(materials[1]),
        });
        let mut other = description.meshes[0].primitives[0].clone();
        other.id = local("primitive:other");
        other.material_slot = Some(local(OTHER));
        description.meshes[0].primitives.push(other);
        description.validate().unwrap();
        let mut scene = SceneDocument::new("Material projection");
        scene.schema_version = SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION;
        Self {
            scene,
            resources: SceneProjectionResources {
                models: BTreeMap::from([(
                    model.asset,
                    Arc::new(Versioned {
                        version: model,
                        document: description,
                    }),
                )]),
                ..Default::default()
            },
            model,
            materials,
            ids,
        }
    }
    fn direct(&mut self, entity: Option<SceneEntityId>) -> (SceneEntityId, SceneComponentId) {
        let entity = entity.unwrap_or_else(|| {
            self.scene
                .create_entity(&mut self.ids, None, "Author")
                .unwrap()
        });
        let component = self
            .scene
            .add_component(&mut self.ids, entity, renderer(self.model.asset))
            .unwrap();
        (entity, component)
    }
    fn bind_direct(&mut self, component: SceneComponentId, slot: &str, value: Option<AssetRef>) {
        bindings(&mut self.scene, component).push(MeshMaterialBinding {
            model: self.model.asset,
            slot: local(slot),
            material: value,
        });
    }
    fn model_mut(&mut self) -> &mut ModelAsset {
        &mut Arc::make_mut(self.resources.models.get_mut(&self.model.asset).unwrap()).document
    }
    fn remove_draws(&mut self) {
        let model = self.model_mut();
        model.meshes.clear();
        model.blocks.clear();
        for node in &mut model.nodes {
            node.mesh = None;
        }
        model.validate().unwrap();
    }
    fn project(&self) -> Result<SceneProjection, ProjectionError> {
        project_static_scene(
            &self.scene,
            &self.resources,
            ProjectionLimits::default(),
            &|| false,
        )
    }
    fn prefab(&mut self) -> Prefab {
        let version = ResourceVersion {
            asset: self.ids.generate(),
            revision: self.ids.generate(),
        };
        let mut definition = PrefabDocument::new(version.asset, "Definition")
            .migrate_material_bindings()
            .unwrap()
            .unwrap();
        let root = definition.root;
        let child = definition
            .scene
            .create_entity(&mut self.ids, Some(root), "Child")
            .unwrap();
        // Two components on the same entity and a third on another entity all share a Model.
        let targets = [root, root, child].map(|entity| {
            let component = definition
                .scene
                .add_component(&mut self.ids, entity, renderer(self.model.asset))
                .unwrap();
            (entity, component)
        });
        let placements = [0, 1].map(|index| {
            self.scene
                .instantiate_prefab(
                    &mut self.ids,
                    None,
                    version.asset,
                    format!("Instance {index}"),
                )
                .unwrap()
        });
        let instances = placements.map(|entity| {
            self.scene.entities[&entity]
                .prefab_source
                .as_ref()
                .unwrap()
                .instance
        });
        let components = placements.map(|entity| {
            self.scene.entities[&entity]
                .components
                .iter()
                .copied()
                .find(|component| {
                    matches!(
                        self.scene.components[component].kind,
                        SceneComponentKind::PrefabInstance { .. }
                    )
                })
                .unwrap()
        });
        self.resources.prefabs.insert(
            version.asset,
            Arc::new(Versioned {
                version,
                document: definition,
            }),
        );
        Prefab {
            version,
            targets,
            placements,
            instances,
            components,
        }
    }
    fn bind_definition(
        &mut self,
        prefab: &Prefab,
        target: usize,
        slot: &str,
        value: Option<AssetRef>,
    ) {
        let definition = &mut Arc::make_mut(
            self.resources
                .prefabs
                .get_mut(&prefab.version.asset)
                .unwrap(),
        )
        .document;
        bindings(&mut definition.scene, prefab.targets[target].1).push(MeshMaterialBinding {
            model: self.model.asset,
            slot: local(slot),
            material: value,
        });
    }
    fn instance_bindings(
        &mut self,
        prefab: &Prefab,
        instance: usize,
    ) -> &mut Vec<PrefabMaterialBinding> {
        let SceneComponentKind::PrefabInstance {
            material_bindings, ..
        } = &mut self
            .scene
            .components
            .get_mut(&prefab.components[instance])
            .unwrap()
            .kind
        else {
            panic!("instance")
        };
        material_bindings
    }
    fn bind_instance(
        &mut self,
        prefab: &Prefab,
        instance: usize,
        target: usize,
        slot: &str,
        value: Option<AssetRef>,
    ) {
        let binding = PrefabMaterialBinding {
            prefab: prefab.version.asset,
            entity: prefab.targets[target].0,
            component: prefab.targets[target].1,
            model: self.model.asset,
            slot: local(slot),
            material: value,
        };
        self.instance_bindings(prefab, instance).push(binding);
    }
}
struct Prefab {
    version: ResourceVersion,
    targets: [(SceneEntityId, SceneComponentId); 3],
    placements: [SceneEntityId; 2],
    instances: [PrefabInstanceId; 2],
    components: [SceneComponentId; 2],
}
impl Prefab {
    fn component(&self, instance: usize, target: usize) -> ProjectedComponentId {
        ProjectedComponentId::Prefab {
            instance: self.instances[instance],
            component: self.targets[target].1,
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn direct_renderer_override_none_and_inheritance_are_component_local_and_share_geometry() {
    let mut f = Fixture::new();
    let (entity, override_component) = f.direct(None);
    let (_, clear_component) = f.direct(Some(entity));
    let (_, inherit_component) = f.direct(None);
    f.bind_direct(override_component, SURFACE, Some(f.materials[2]));
    f.bind_direct(clear_component, SURFACE, None);
    let before = f.scene.clone();
    let model_before = f.resources.models[&f.model.asset].document.clone();
    let projection = f.project().unwrap();
    for (component, expected) in [
        (override_component, Some(f.materials[2])),
        (clear_component, None),
        (inherit_component, Some(f.materials[0])),
    ] {
        let component = ProjectedComponentId::Author(component);
        assert_eq!(
            material(&projection, component, "primitive:surface"),
            expected
        );
        assert_eq!(
            material(&projection, component, "primitive:other"),
            Some(f.materials[1])
        );
    }
    assert_eq!(projection.draws.len(), 6);
    assert_eq!(projection.unique_primitives, 2);
    assert!(
        projection
            .draws
            .iter()
            .all(|draw| draw.geometry.model().unwrap().model == f.model)
    );
    assert_eq!(f.scene, before);
    assert_eq!(f.resources.models[&f.model.asset].document, model_before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_and_single_instance_bindings_follow_full_identity_and_precedence() {
    let mut f = Fixture::new();
    let prefab = f.prefab();
    f.bind_definition(&prefab, 0, SURFACE, Some(f.materials[2]));
    f.bind_definition(&prefab, 1, SURFACE, None);
    f.bind_instance(&prefab, 0, 0, SURFACE, Some(f.materials[4]));
    f.bind_instance(&prefab, 0, 1, SURFACE, Some(f.materials[3]));
    f.bind_instance(&prefab, 0, 2, SURFACE, None);
    let before = f.scene.clone();
    let definition_before = f.resources.prefabs[&prefab.version.asset].document.clone();
    let projection = f.project().unwrap();
    let expected = [
        [Some(f.materials[4]), Some(f.materials[3]), None],
        [Some(f.materials[2]), None, Some(f.materials[0])],
    ];
    for (instance, values) in expected.iter().enumerate() {
        for (target, value) in values.iter().enumerate() {
            let component = prefab.component(instance, target);
            assert_eq!(
                material(&projection, component, "primitive:surface"),
                *value
            );
            assert_eq!(
                material(&projection, component, "primitive:other"),
                Some(f.materials[1])
            );
        }
    }
    assert_eq!(projection.draws.len(), 12);
    assert_eq!(projection.unique_primitives, 2);
    assert_eq!(f.scene, before);
    assert_eq!(
        f.resources.prefabs[&prefab.version.asset].document,
        definition_before
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn removing_an_instance_record_restores_definition_while_explicit_none_masks_it() {
    let mut f = Fixture::new();
    let prefab = f.prefab();
    f.bind_definition(&prefab, 0, SURFACE, Some(f.materials[2]));
    for value in [Some(f.materials[4]), None] {
        f.instance_bindings(&prefab, 0).clear();
        f.bind_instance(&prefab, 0, 0, SURFACE, value);
        let projection = f.project().unwrap();
        assert_eq!(
            material(&projection, prefab.component(0, 0), "primitive:surface"),
            value
        );
        assert_eq!(
            material(&projection, prefab.component(1, 0), "primitive:surface"),
            Some(f.materials[2])
        );
    }
    f.instance_bindings(&prefab, 0).clear();
    let projection = f.project().unwrap();
    for instance in 0..2 {
        assert_eq!(
            material(
                &projection,
                prefab.component(instance, 0),
                "primitive:surface"
            ),
            Some(f.materials[2])
        );
    }
    assert_eq!(projection.unique_primitives, 2);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn slot_primitive_and_binding_order_do_not_change_resolved_materials_or_draw_identity() {
    let mut f = Fixture::new();
    let (_, direct) = f.direct(None);
    let prefab = f.prefab();
    for slot in [SURFACE, OTHER] {
        f.bind_direct(direct, slot, Some(f.materials[2]));
        f.bind_definition(&prefab, 0, slot, Some(f.materials[3]));
        f.bind_instance(
            &prefab,
            0,
            0,
            slot,
            if slot == SURFACE {
                None
            } else {
                Some(f.materials[4])
            },
        );
    }
    let before = f.project().unwrap();
    f.model_mut().material_slots.reverse();
    f.model_mut().meshes[0].primitives.reverse();
    bindings(&mut f.scene, direct).reverse();
    let definition =
        &mut Arc::make_mut(f.resources.prefabs.get_mut(&prefab.version.asset).unwrap()).document;
    bindings(&mut definition.scene, prefab.targets[0].1).reverse();
    f.instance_bindings(&prefab, 0).reverse();
    assert_eq!(f.project().unwrap(), before);
    assert_eq!(before.unique_primitives, 2);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn direct_binding_target_is_checked_for_inactive_and_drawless_renderers() {
    for mode in ["active", "inactive", "drawless"] {
        let mut f = Fixture::new();
        let (entity, component) = f.direct(None);
        f.bind_direct(component, SURFACE, None);
        if mode == "inactive" {
            f.scene.entities.get_mut(&entity).unwrap().active = false;
        }
        if mode == "drawless" {
            f.remove_draws();
        }
        let valid = f.project().unwrap();
        assert_eq!(valid.draws.len(), if mode == "active" { 2 } else { 0 });
        let before = f.scene.clone();
        bindings(&mut f.scene, component)[0].slot = local("slot:missing");
        f.scene.validate().unwrap();
        assert!(f.project().is_err(), "missing slot must fail for {mode}");
        f.scene = before;
        let foreign: AssetId = f.ids.generate();
        bindings(&mut f.scene, component)[0].model = foreign;
        assert!(f.project().is_err(), "foreign Model must fail for {mode}");
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_binding_rejects_missing_or_foreign_members_before_inactive_or_drawless_filtering() {
    for mode in ["active", "inactive", "drawless"] {
        for invalid in [
            "entity",
            "component",
            "component-owner",
            "non-renderer",
            "model",
            "prefab",
            "slot",
        ] {
            let mut f = Fixture::new();
            let prefab = f.prefab();
            f.bind_instance(&prefab, 0, 0, SURFACE, None);
            if mode == "inactive" {
                for placement in prefab.placements {
                    f.scene.entities.get_mut(&placement).unwrap().active = false;
                }
            }
            if mode == "drawless" {
                f.remove_draws();
            }
            let valid = f.project().unwrap();
            assert_eq!(valid.draws.len(), if mode == "active" { 12 } else { 0 });
            let mut target = f.instance_bindings(&prefab, 0)[0].clone();
            match invalid {
                "entity" => target.entity = f.ids.generate(),
                "component" => target.component = f.ids.generate(),
                "component-owner" => target.entity = prefab.targets[2].0,
                "non-renderer" => {
                    target.component = f.resources.prefabs[&prefab.version.asset]
                        .document
                        .scene
                        .entities[&target.entity]
                        .components[0]
                }
                "model" => target.model = f.ids.generate(),
                "prefab" => target.prefab = f.ids.generate(),
                _ => target.slot = local("slot:missing"),
            }
            f.instance_bindings(&prefab, 0)[0] = target;
            assert!(f.project().is_err(), "{invalid} must fail for {mode}");
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn definition_renderer_target_is_validated_even_without_an_instance_override_or_draws() {
    for mode in ["active", "inactive", "drawless"] {
        let mut f = Fixture::new();
        let prefab = f.prefab();
        f.bind_definition(&prefab, 0, SURFACE, None);
        if mode == "inactive" {
            for placement in prefab.placements {
                f.scene.entities.get_mut(&placement).unwrap().active = false;
            }
        }
        if mode == "drawless" {
            f.remove_draws();
        }
        f.project().unwrap();
        let definition =
            &mut Arc::make_mut(f.resources.prefabs.get_mut(&prefab.version.asset).unwrap())
                .document;
        bindings(&mut definition.scene, prefab.targets[0].1)[0].slot = local("slot:missing");
        definition.validate().unwrap();
        assert!(
            f.project().is_err(),
            "Definition missing slot must fail for {mode}"
        );
    }
}
