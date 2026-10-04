#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use std::{cell::Cell, collections::BTreeMap, sync::Arc};

use cell_3d::{asset::*, document::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::AssetId;

fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}

fn triangle() -> ModelAsset {
    let document = AssetDocument::decode(include_bytes!("fixtures/model-v1.json")).unwrap();
    document
        .validate_blob("geometry", include_bytes!("fixtures/triangle-v1.bin"))
        .unwrap();
    let AssetData::Model(model) = document.data else {
        panic!("Model fixture")
    };
    model
}

fn version(ids: &mut SequenceIdGenerator) -> ResourceVersion {
    ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    }
}

fn add_renderer(
    scene: &mut SceneDocument,
    ids: &mut SequenceIdGenerator,
    entity: SceneEntityId,
    model: AssetId,
) -> SceneComponentId {
    scene
        .add_component(
            ids,
            entity,
            SceneComponentKind::MeshRenderer {
                model,

                material_bindings: Vec::new(),
                cast_shadows: true,
                receive_shadows: false,
            },
        )
        .unwrap()
}

struct ModelFixture {
    scene: SceneDocument,
    resources: SceneProjectionResources,
    entity: SceneEntityId,
    component: SceneComponentId,
    model: ResourceVersion,
}

impl ModelFixture {
    fn new(model: ModelAsset) -> Self {
        let mut ids = SequenceIdGenerator::new(810_000);
        let model_version = version(&mut ids);
        let mut scene = SceneDocument::new("Projection");
        let entity = scene.create_entity(&mut ids, None, "Renderer").unwrap();
        let component = add_renderer(&mut scene, &mut ids, entity, model_version.asset);
        let resources = SceneProjectionResources {
            models: BTreeMap::from([(
                model_version.asset,
                Arc::new(Versioned {
                    version: model_version,
                    document: model,
                }),
            )]),
            ..Default::default()
        };
        Self {
            scene,
            resources,
            entity,
            component,
            model: model_version,
        }
    }
    fn project(&self) -> SceneProjection {
        project_static_scene(
            &self.scene,
            &self.resources,
            ProjectionLimits::default(),
            &|| false,
        )
        .unwrap()
    }
}

struct PrefabFixture {
    scene: SceneDocument,
    resources: SceneProjectionResources,
    prefab: ResourceVersion,
    roots: Vec<SceneEntityId>,
    definition_root: SceneEntityId,
    definition_child: SceneEntityId,
}

impl PrefabFixture {
    fn new(count: usize) -> Self {
        let mut ids = SequenceIdGenerator::new(820_000);
        let model = version(&mut ids);
        let prefab = version(&mut ids);
        let mut definition = PrefabDocument::new(prefab.asset, "Definition");
        let definition_root = definition.root;
        let definition_child = definition
            .scene
            .create_entity(&mut ids, Some(definition_root), "Definition Child")
            .unwrap();
        definition
            .scene
            .create_entity(&mut ids, Some(definition_root), "Empty Sibling")
            .unwrap();
        add_renderer(
            &mut definition.scene,
            &mut ids,
            definition_root,
            model.asset,
        );
        add_renderer(
            &mut definition.scene,
            &mut ids,
            definition_child,
            model.asset,
        );
        let mut scene = SceneDocument::new("Prefab placement");
        let roots = (0..count)
            .map(|index| {
                scene
                    .instantiate_prefab(&mut ids, None, prefab.asset, format!("Instance {index}"))
                    .unwrap()
            })
            .collect();
        let resources = SceneProjectionResources {
            prefabs: BTreeMap::from([(
                prefab.asset,
                Arc::new(Versioned {
                    version: prefab,
                    document: definition,
                }),
            )]),
            models: BTreeMap::from([(
                model.asset,
                Arc::new(Versioned {
                    version: model,
                    document: triangle(),
                }),
            )]),
            gaussians: BTreeMap::new(),
            generated: BTreeMap::new(),
        };
        Self {
            scene,
            resources,
            prefab,
            roots,
            definition_root,
            definition_child,
        }
    }
    fn project(&self) -> SceneProjection {
        project_static_scene(
            &self.scene,
            &self.resources,
            ProjectionLimits::default(),
            &|| false,
        )
        .unwrap()
    }
    fn instance(&self, root: SceneEntityId) -> PrefabInstanceId {
        self.scene.entities[&root]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance
    }
    fn definition_mut(&mut self) -> &mut PrefabDocument {
        &mut Arc::make_mut(self.resources.prefabs.get_mut(&self.prefab.asset).unwrap()).document
    }
}

fn instance_component(scene: &SceneDocument, entity: SceneEntityId) -> SceneComponentId {
    *scene.entities[&entity]
        .components
        .iter()
        .find(|id| {
            matches!(
                scene.components[*id].kind,
                SceneComponentKind::PrefabInstance { .. }
            )
        })
        .unwrap()
}

fn near(actual: [f64; 3], expected: [f64; 3]) {
    for (actual, expected) in actual.into_iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-11, "{actual} != {expected}");
    }
}

#[test]
fn node_animation_overlay_rebuilds_model_worlds_without_mutating_author_projection() {
    let fixture = ModelFixture::new(triangle());
    let projection = fixture.project();
    let clip = cell_3d::animation::AnimationClip {
        name: "slide".into(),
        duration: 1.,
        tracks: vec![cell_3d::animation::NodeAnimationTrack {
            node: local("node:root"),
            translation: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 2., 0., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    let animated = apply_node_animation(
        &projection,
        &fixture.resources.models[&fixture.model.asset],
        &clip,
        0.5,
    )
    .unwrap();
    assert_eq!(projection.draws[0].world.columns()[3], [0., 0., 0.]);
    near(animated.draws[0].world.columns()[3], [1., 0., 0.]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn scene_and_model_preview_agree_through_engine_rotation_sign_boundary() {
    use cell_3d::animation::{AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack};
    let fixture = ModelFixture::new(triangle());
    let projection = fixture.project();
    let model = &fixture.resources.models[&fixture.model.asset];
    let clip = AnimationClip {
        name: "intake-compression".into(),
        duration: 8.,
        tracks: vec![NodeAnimationTrack {
            node: local("node:root"),
            translation: None,
            rotation: Some(AnimationChannel {
                interpolation: Interpolation::Linear,
                components: 4,
                times: vec![1.9666666984558103, 2.],
                values: vec![
                    0.,
                    0.,
                    -0.9996573328971864,
                    0.026176992803812027,
                    -0.,
                    -0.,
                    1.,
                    4.3711388286737935e-8,
                ],
                in_tangents: None,
                out_tangents: None,
            }),
            scale: None,
        }],
    };
    let author_before = serde_json::to_vec(&fixture.scene).unwrap();
    let model_before = model.document.clone();
    let clip_before = serde_json::to_vec(&clip).unwrap();
    for time in [1.95, 1.9666666984558103, 1.98, 119. / 60., 1.99, 2., 2.01] {
        // Scene editor overlays a sampled pose onto a rest Scene projection.
        let scene_pose = apply_node_animation(&projection, model, &clip, time).unwrap();
        // Model preview samples transient Model locals before canonical Model projection.
        let mut posed = model.as_ref().clone();
        for sample in clip.sample(time, |_| SceneTransform::default()).unwrap() {
            posed.document.nodes[0].transform = Transform {
                translation: sample.transform.translation,
                rotation: sample.transform.rotation,
                scale: sample.transform.scale,
            };
        }
        let model_pose =
            project_static_model(&posed, ProjectionLimits::default(), &|| false).unwrap();
        let point = scene_pose.draws[0].world.transform_point([1., 0., 0.]);
        near(
            point,
            model_pose.draws[0].world.transform_point([1., 0., 0.]),
        );
        assert!(
            point[0] < -0.998,
            "unexpected half-revolution at {time}: {point:?}"
        );
        assert_eq!(scene_pose.draws[0].geometry, projection.draws[0].geometry);
    }
    assert_eq!(serde_json::to_vec(&fixture.scene).unwrap(), author_before);
    assert_eq!(model.document, model_before);
    assert_eq!(serde_json::to_vec(&clip).unwrap(), clip_before);
    assert_eq!(fixture.project(), projection);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn zero_scale_rest_node_can_be_revealed_by_scene_animation() {
    let mut model = triangle();
    model.nodes[0].transform.scale = [0.; 3];
    let fixture = ModelFixture::new(model);
    let projection = fixture.project();
    assert_eq!(projection.draws[0].world.determinant(), 0.);
    let clip = cell_3d::animation::AnimationClip {
        name: "reveal".into(),
        duration: 1.,
        tracks: vec![cell_3d::animation::NodeAnimationTrack {
            node: fixture.resources.models[&fixture.model.asset]
                .document
                .nodes[0]
                .id
                .clone(),
            translation: None,
            rotation: None,
            scale: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 1., 1., 1.],
                in_tangents: None,
                out_tangents: None,
            }),
        }],
    };
    let animated = apply_node_animation(
        &projection,
        &fixture.resources.models[&fixture.model.asset],
        &clip,
        1.,
    )
    .unwrap();
    assert_ne!(animated.draws[0].world.determinant(), 0.);
}

fn projected_entity(projection: &SceneProjection, id: ProjectedEntityId) -> &ProjectedEntity {
    projection
        .entities
        .iter()
        .find(|entity| entity.id == id)
        .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_markers_require_exact_pairs_root_mapping_and_unique_instance_identity() {
    for case in 0..9 {
        let mut f = PrefabFixture::new(2);
        let root = f.roots[0];
        let component = instance_component(&f.scene, root);
        let mut ids = SequenceIdGenerator::new(830_000);
        match case {
            0 => f.scene.entities.get_mut(&root).unwrap().prefab_source = None,
            1 => {
                assert!(f.scene.remove_component(component));
            }
            2 => {
                f.scene
                    .entities
                    .get_mut(&root)
                    .unwrap()
                    .prefab_source
                    .as_mut()
                    .unwrap()
                    .prefab = ids.generate()
            }
            3 => {
                f.scene
                    .entities
                    .get_mut(&root)
                    .unwrap()
                    .prefab_source
                    .as_mut()
                    .unwrap()
                    .instance = ids.generate()
            }
            4 => {
                f.scene
                    .entities
                    .get_mut(&root)
                    .unwrap()
                    .prefab_source
                    .as_mut()
                    .unwrap()
                    .local_key = "child".into()
            }
            5 | 6 => {
                let SceneComponentKind::PrefabInstance {
                    local_to_entity, ..
                } = &mut f.scene.components.get_mut(&component).unwrap().kind
                else {
                    panic!()
                };
                if case == 5 {
                    local_to_entity.insert("root".into(), f.roots[1]);
                } else {
                    local_to_entity.insert("extra".into(), root);
                }
            }
            7 => {
                let kind = f.scene.components[&component].kind.clone();
                f.scene.add_component(&mut ids, root, kind).unwrap();
            }
            _ => {
                let shared_instance = f.instance(root);
                let other = f.roots[1];
                f.scene
                    .entities
                    .get_mut(&other)
                    .unwrap()
                    .prefab_source
                    .as_mut()
                    .unwrap()
                    .instance = shared_instance;
                let other_component = instance_component(&f.scene, other);
                let SceneComponentKind::PrefabInstance { instance, .. } =
                    &mut f.scene.components.get_mut(&other_component).unwrap().kind
                else {
                    panic!()
                };
                *instance = shared_instance;
            }
        }
        // These are structurally legal v1 Scenes; the static instance profile adds this check.
        f.scene.validate().unwrap();
        let before = serde_json::to_vec(&f.scene).unwrap();
        let error =
            project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| {
                false
            })
            .unwrap_err();
        assert!(
            matches!(error, ProjectionError::InvalidInstance(_)),
            "case {case}: {error}"
        );
        assert_eq!(serde_json::to_vec(&f.scene).unwrap(), before);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_expansion_has_stable_derived_ids_and_never_copies_author_entities() {
    let mut f = PrefabFixture::new(2);
    let author_bytes = serde_json::to_vec(&f.scene).unwrap();
    let definition_bytes =
        serde_json::to_vec(&f.resources.prefabs[&f.prefab.asset].document).unwrap();
    let first = f.project();
    assert_eq!(f.scene.entities.len(), 2);
    assert_eq!(first.entities.len(), 8);
    assert_eq!(first.draws.len(), 4);
    assert_eq!(first.unique_primitives, 1);
    assert_eq!(
        first
            .entities
            .iter()
            .filter(|entity| matches!(entity.id, ProjectedEntityId::Author(_)))
            .count(),
        2
    );
    for &root in &f.roots {
        let instance = f.instance(root);
        let derived_root = ProjectedEntityId::Prefab {
            instance,
            entity: f.definition_root,
        };
        assert_eq!(
            projected_entity(&first, derived_root).parent,
            Some(ProjectedEntityId::Author(root))
        );
        assert_eq!(
            projected_entity(
                &first,
                ProjectedEntityId::Prefab {
                    instance,
                    entity: f.definition_child
                }
            )
            .parent,
            Some(derived_root)
        );
        assert!(first.draws.iter().any(|draw| matches!(draw.id.component, ProjectedComponentId::Prefab { instance: owner, .. } if owner == instance)));
    }
    assert_ne!(f.instance(f.roots[0]), f.instance(f.roots[1]));
    assert_eq!(serde_json::to_vec(&f.scene).unwrap(), author_bytes);
    assert_eq!(
        serde_json::to_vec(&f.resources.prefabs[&f.prefab.asset].document).unwrap(),
        definition_bytes
    );
    assert_eq!(f.project(), first);

    // Names and sibling order change presentation without reallocating identities.
    let definition_root = f.definition_root;
    let definition_child = f.definition_child;
    let definition = f.definition_mut();
    definition
        .scene
        .entities
        .get_mut(&definition_root)
        .unwrap()
        .children
        .reverse();
    definition
        .scene
        .entities
        .get_mut(&definition_child)
        .unwrap()
        .name = "Renamed Child".into();
    let reordered = f.project();
    let entity_identity = |projection: &SceneProjection| {
        projection
            .entities
            .iter()
            .map(|entity| (entity.id, (entity.parent, entity.world, entity.active)))
            .collect::<BTreeMap<_, _>>()
    };
    let draw_identity = |projection: &SceneProjection| {
        projection
            .draws
            .iter()
            .map(|draw| (draw.id.clone(), draw.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(entity_identity(&first), entity_identity(&reordered));
    assert_eq!(draw_identity(&first), draw_identity(&reordered));
    assert_eq!(serde_json::to_vec(&f.scene).unwrap(), author_bytes);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn prefab_definition_root_transform_does_not_move_authored_children_of_placement() {
    let mut f = PrefabFixture::new(1);
    let root = f.roots[0];
    f.scene
        .set_transform(
            root,
            SceneTransform {
                translation: [5., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let mut ids = SequenceIdGenerator::new(840_000);
    let authored_child = f
        .scene
        .create_entity(&mut ids, Some(root), "Author Child")
        .unwrap();
    f.scene
        .set_transform(
            authored_child,
            SceneTransform {
                translation: [3., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let definition_root = f.definition_root;
    let definition_child = f.definition_child;
    let definition = f.definition_mut();
    definition
        .scene
        .set_transform(
            definition_root,
            SceneTransform {
                translation: [0., 10., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    definition
        .scene
        .set_transform(
            definition_child,
            SceneTransform {
                translation: [0., 0., 2.],
                ..Default::default()
            },
        )
        .unwrap();
    let projection = f.project();
    let instance = f.instance(root);
    near(
        projected_entity(&projection, ProjectedEntityId::Author(root))
            .world
            .transform_point([0.; 3]),
        [5., 0., 0.],
    );
    near(
        projected_entity(&projection, ProjectedEntityId::Author(authored_child))
            .world
            .transform_point([0.; 3]),
        [8., 0., 0.],
    );
    near(
        projected_entity(
            &projection,
            ProjectedEntityId::Prefab {
                instance,
                entity: definition_root,
            },
        )
        .world
        .transform_point([0.; 3]),
        [5., 10., 0.],
    );
    near(
        projected_entity(
            &projection,
            ProjectedEntityId::Prefab {
                instance,
                entity: definition_child,
            },
        )
        .world
        .transform_point([0.; 3]),
        [5., 10., 2.],
    );
    let bounds = projection.bounds.unwrap();
    near(bounds.min, [5., 10., 0.]);
    near(bounds.max, [6., 11., 2.]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn scene_hierarchy_preserves_shear_and_transformed_bounds() {
    let mut f = ModelFixture::new(triangle());
    let mut ids = SequenceIdGenerator::new(850_000);
    let child = f
        .scene
        .create_entity(&mut ids, Some(f.entity), "Rotated child")
        .unwrap();
    assert!(f.scene.remove_component(f.component));
    add_renderer(&mut f.scene, &mut ids, child, f.model.asset);
    f.scene
        .set_transform(
            f.entity,
            SceneTransform {
                scale: [2., 1., 1.],
                translation: [1., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let half = std::f64::consts::FRAC_PI_8;
    f.scene
        .set_transform(
            child,
            SceneTransform {
                rotation: [0., 0., half.sin(), half.cos()],
                translation: [0., 3., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let projection = f.project();
    let draw = &projection.draws[0];
    let columns = draw.world.columns();
    let dot: f64 = columns[0]
        .into_iter()
        .zip(columns[1])
        .map(|(a, b)| a * b)
        .sum();
    assert!(
        (dot + 1.5).abs() < 1e-12,
        "nonorthogonal basis must survive: {dot}"
    );
    let sqrt_two = std::f64::consts::SQRT_2;
    near(
        draw.world.transform_point([1., 2., 3.]),
        [1. - sqrt_two, 3. + 3. / sqrt_two, 3.],
    );
    assert!((draw.world.determinant() - 2.).abs() < 1e-12);
    let bounds = projection.bounds.unwrap();
    near(bounds.min, [1. - sqrt_two, 3., 0.]);
    near(bounds.max, [1. + sqrt_two, 3. + sqrt_two, 0.]);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn one_thousand_model_instances_share_one_primitive_and_stable_draw_identity() {
    let mut model = triangle();
    let original = model.nodes[0].clone();
    model.nodes = (0..1000)
        .map(|index| {
            let mut node = original.clone();
            node.id = local(&format!("node:{index:04}"));
            node.transform.translation = [index as f64, 0., 0.];
            node
        })
        .collect();
    let mut f = ModelFixture::new(model);
    let before = serde_json::to_vec(&f.scene).unwrap();
    let projection = f.project();
    assert_eq!(projection.entities.len(), 1);
    assert_eq!(projection.model_nodes, 1000);
    assert_eq!(projection.draws.len(), 1000);
    assert_eq!(projection.unique_primitives, 1);
    assert_eq!(
        projection
            .draws
            .iter()
            .map(|draw| &draw.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1000
    );
    assert!(projection.draws.iter().all(|draw| {
        draw.geometry
            == PrimitiveKey {
                model: f.model,
                primitive: local("primitive:surface"),
            }
            .into()
    }));
    assert!(
        projection
            .draws
            .iter()
            .all(|draw| draw.cast_shadows && !draw.receive_shadows)
    );
    assert!(projection.draws.iter().all(|draw| draw.material.is_none()));
    near(projection.bounds.unwrap().min, [0.; 3]);
    near(projection.bounds.unwrap().max, [1000., 1., 0.]);
    let shared = Arc::make_mut(f.resources.models.get_mut(&f.model.asset).unwrap());
    shared.document.nodes.reverse();
    assert_eq!(f.project(), projection);
    assert_eq!(serde_json::to_vec(&f.scene).unwrap(), before);
    assert_eq!(f.resources.models[&f.model.asset].document.blocks.len(), 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn model_material_slots_resolve_by_local_id_and_preserve_exact_resource_pins() {
    let mut ids = SequenceIdGenerator::new(860_000);
    let material_a = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let material_b = AssetRef {
        asset: ids.generate(),
        revision: None,
    };
    let mut model = triangle();
    model.material_slots[0].material = Some(material_a);
    model.material_slots.push(MaterialSlot {
        id: local("slot:other"),
        material: Some(material_b),
    });
    let mut mesh = model.meshes[0].clone();
    mesh.id = local("mesh:other");
    mesh.primitives[0].id = local("primitive:other");
    mesh.primitives[0].material_slot = Some(local("slot:other"));
    let mut node = model.nodes[0].clone();
    node.id = local("node:other");
    node.parent = Some(model.nodes[0].id.clone());
    node.mesh = Some(mesh.id.clone());
    model.nodes.push(node);
    model.meshes.push(mesh);
    let mut f = ModelFixture::new(model);
    let projection = f.project();
    assert_eq!(projection.draws.len(), 2);
    let materials: BTreeMap<_, _> = projection
        .draws
        .iter()
        .map(|draw| (draw.id.primitive.clone(), draw.material))
        .collect();
    assert_eq!(materials[&local("primitive:surface")], Some(material_a));
    assert_eq!(materials[&local("primitive:other")], Some(material_b));
    let model = &mut Arc::make_mut(f.resources.models.get_mut(&f.model.asset).unwrap()).document;
    model.material_slots.reverse();
    model.meshes.reverse();
    model.nodes.reverse();
    assert_eq!(f.project(), projection);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn skinned_renderer_requires_a_valid_current_model_skeleton() {
    let mut f = ModelFixture::new(triangle());
    f.scene.components.get_mut(&f.component).unwrap().kind =
        SceneComponentKind::SkinnedMeshRenderer {
            model: f.model.asset,
            skin: None,
        };
    assert!(
        matches!(project_static_scene(&f.scene,&f.resources,ProjectionLimits::default(),&||false),Err(ProjectionError::SkinnedRenderer(ProjectedComponentId::Author(id))) if id==f.component)
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_stable_slots_never_silently_render_as_inherited_materials() {
    let invalid_target = |scene: &SceneDocument, resources: &SceneProjectionResources| {
        assert!(matches!(
            project_static_scene(scene, resources, ProjectionLimits::default(), &|| false),
            Err(ProjectionError::InvalidMaterialBinding(_))
        ));
    };
    let mut direct = ModelFixture::new(triangle());
    let inherited = direct.project();
    direct.scene = direct.scene.clone();
    assert_eq!(direct.project(), inherited);
    let SceneComponentKind::MeshRenderer {
        material_bindings, ..
    } = &mut direct
        .scene
        .components
        .get_mut(&direct.component)
        .unwrap()
        .kind
    else {
        panic!()
    };
    material_bindings.push(MeshMaterialBinding {
        model: direct.model.asset,
        slot: local("slot-0"),
        material: None,
    });
    invalid_target(&direct.scene, &direct.resources);

    let mut instance = PrefabFixture::new(1);
    let definition = &instance.resources.prefabs[&instance.prefab.asset].document;
    let renderer = definition
        .scene
        .components
        .values()
        .find_map(|component| match component.kind {
            SceneComponentKind::MeshRenderer { model, .. } => {
                Some((component.entity, component.id, model))
            }
            _ => None,
        })
        .unwrap();
    instance.scene = instance.scene.clone();
    let id = instance_component(&instance.scene, instance.roots[0]);
    let SceneComponentKind::PrefabInstance {
        material_bindings, ..
    } = &mut instance.scene.components.get_mut(&id).unwrap().kind
    else {
        panic!()
    };
    material_bindings.push(PrefabMaterialBinding {
        prefab: instance.prefab.asset,
        entity: renderer.0,
        component: renderer.1,
        model: renderer.2,
        slot: local("slot-0"),
        material: None,
    });
    invalid_target(&instance.scene, &instance.resources);

    let mut definition = PrefabFixture::new(1);
    let stored = Arc::make_mut(
        definition
            .resources
            .prefabs
            .get_mut(&definition.prefab.asset)
            .unwrap(),
    );
    stored.document = stored.document.clone();
    for component in stored.document.scene.components.values_mut() {
        if let SceneComponentKind::MeshRenderer {
            model,
            material_bindings,
            ..
        } = &mut component.kind
        {
            material_bindings.push(MeshMaterialBinding {
                model: *model,
                slot: local("slot-0"),
                material: None,
            });
            break;
        }
    }
    invalid_target(&definition.scene, &definition.resources);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn missing_mismatched_and_nested_resources_are_never_silently_skipped() {
    let mut ids = SequenceIdGenerator::new(880_000);
    let mut f = ModelFixture::new(triangle());
    let model = f.resources.models.remove(&f.model.asset).unwrap();
    assert!(
        matches!(project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| false), Err(ProjectionError::Resource(id)) if id == f.model.asset)
    );
    f.resources.models.insert(f.model.asset, model);
    Arc::make_mut(f.resources.models.get_mut(&f.model.asset).unwrap())
        .version
        .asset = ids.generate();
    assert!(
        matches!(project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| false), Err(ProjectionError::Resource(id)) if id == f.model.asset)
    );
    let mut f = PrefabFixture::new(1);
    let definition = f.resources.prefabs.remove(&f.prefab.asset).unwrap();
    assert!(
        matches!(project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| false), Err(ProjectionError::Resource(id)) if id == f.prefab.asset)
    );
    f.resources.prefabs.insert(f.prefab.asset, definition);
    Arc::make_mut(f.resources.prefabs.get_mut(&f.prefab.asset).unwrap())
        .version
        .asset = ids.generate();
    assert!(
        matches!(project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| false), Err(ProjectionError::Resource(id)) if id == f.prefab.asset)
    );
    Arc::make_mut(f.resources.prefabs.get_mut(&f.prefab.asset).unwrap()).version = f.prefab;
    let definition_root = f.definition_root;
    let definition = f.definition_mut();
    let nested_asset = ids.generate();
    definition
        .scene
        .instantiate_prefab(&mut ids, Some(definition_root), nested_asset, "Nested")
        .unwrap();
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| {
            false
        }),
        Err(ProjectionError::Prefab(
            PrefabDocumentError::NestedPrefabUnsupported
        ))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn document_expansion_draw_and_name_budgets_have_inclusive_boundaries() {
    let f = ModelFixture::new(triangle());
    let exact = ProjectionLimits {
        max_document_entities: 1,
        max_document_components: 2,
        max_expanded_entities: 1,
        max_model_nodes: 1,
        max_draws: 1,
        max_depth: 0,
        max_name_bytes: "Renderer".len(),
    };
    assert_eq!(
        project_static_scene(&f.scene, &f.resources, exact, &|| false)
            .unwrap()
            .draws
            .len(),
        1
    );
    for case in 0..6 {
        let mut limits = exact;
        match case {
            0 => limits.max_document_entities = 0,
            1 => limits.max_document_components = 1,
            2 => limits.max_expanded_entities = 0,
            3 => limits.max_model_nodes = 0,
            4 => limits.max_draws = 0,
            _ => limits.max_name_bytes -= 1,
        }
        let error = project_static_scene(&f.scene, &f.resources, limits, &|| false).unwrap_err();
        assert!(
            matches!(error, ProjectionError::Budget(_)),
            "case {case}: {error}"
        );
    }
    let f = PrefabFixture::new(1);
    let limits = ProjectionLimits {
        max_document_entities: 1,
        ..Default::default()
    };
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("document entities"))
    ));
    let limits = ProjectionLimits {
        max_expanded_entities: 3,
        ..Default::default()
    };
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("expanded entities"))
    ));
    let limits = ProjectionLimits {
        max_depth: 0,
        ..Default::default()
    };
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("entity depth"))
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn inactive_renderers_still_bound_distinct_model_caches_and_count_shared_expansion() {
    let mut f = ModelFixture::new(triangle());
    f.scene.entities.get_mut(&f.entity).unwrap().active = false;
    let mut ids = SequenceIdGenerator::new(890_000);
    let second = version(&mut ids);
    f.resources.models.insert(
        second.asset,
        Arc::new(Versioned {
            version: second,
            document: triangle(),
        }),
    );
    let second_component = add_renderer(&mut f.scene, &mut ids, f.entity, second.asset);
    let limits = ProjectionLimits {
        max_draws: 1,
        max_model_nodes: 2,
        ..Default::default()
    };
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("model draws"))
    ));
    let limits = ProjectionLimits {
        max_model_nodes: 1,
        ..Default::default()
    };
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("cached model nodes"))
    ));
    let SceneComponentKind::MeshRenderer { model, .. } =
        &mut f.scene.components.get_mut(&second_component).unwrap().kind
    else {
        panic!()
    };
    *model = f.model.asset;
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, limits, &|| false),
        Err(ProjectionError::Budget("expanded model nodes"))
    ));
    let limits = ProjectionLimits {
        max_draws: 1,
        max_model_nodes: 2,
        ..Default::default()
    };
    let projection = project_static_scene(&f.scene, &f.resources, limits, &|| false).unwrap();
    assert_eq!(projection.model_nodes, 2);
    assert!(projection.draws.is_empty());
    assert_eq!(projection.unique_primitives, 0);
    assert_eq!(projection.bounds, None);
    assert!(!projection.entities[0].active);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn model_depth_includes_already_cached_parents_regardless_of_array_order() {
    let mut model = triangle();
    model.nodes[0].id = local("node:a");
    let mut child = model.nodes[0].clone();
    child.id = local("node:b");
    child.parent = Some(local("node:a"));
    model.nodes.push(child);
    let mut f = ModelFixture::new(model);
    for reverse in [false, true] {
        if reverse {
            Arc::make_mut(f.resources.models.get_mut(&f.model.asset).unwrap())
                .document
                .nodes
                .reverse();
        }
        let limits = ProjectionLimits {
            max_depth: 0,
            ..Default::default()
        };
        assert!(matches!(
            project_static_scene(&f.scene, &f.resources, limits, &|| false),
            Err(ProjectionError::Budget("model depth"))
        ));
        let limits = ProjectionLimits {
            max_depth: 1,
            ..Default::default()
        };
        assert_eq!(
            project_static_scene(&f.scene, &f.resources, limits, &|| false)
                .unwrap()
                .draws
                .len(),
            2
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_before_and_during_projection_preserves_author_input_and_allows_retry() {
    let f = PrefabFixture::new(2);
    let before = serde_json::to_vec(&f.scene).unwrap();
    assert!(matches!(
        project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| {
            true
        }),
        Err(ProjectionError::Cancelled)
    ));
    let checks = Cell::new(0);
    let cancelled = || {
        checks.set(checks.get() + 1);
        checks.get() >= 8
    };
    assert!(matches!(
        project_static_scene(
            &f.scene,
            &f.resources,
            ProjectionLimits::default(),
            &cancelled
        ),
        Err(ProjectionError::Cancelled)
    ));
    assert!(checks.get() >= 8);
    assert_eq!(serde_json::to_vec(&f.scene).unwrap(), before);
    assert_eq!(f.project().draws.len(), 4);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn finite_local_transforms_and_bounds_cannot_publish_overflowed_world_values() {
    for bounds_overflow in [false, true] {
        let mut model = triangle();
        let scale = if bounds_overflow {
            model.meshes[0].primitives[0].bounds.max[0] = f64::MAX;
            [2., 1., 1.]
        } else {
            model.nodes[0].transform.scale = [1e200; 3];
            [1e200; 3]
        };
        model.validate().unwrap();
        let mut f = ModelFixture::new(model);
        f.scene
            .set_transform(
                f.entity,
                SceneTransform {
                    scale,
                    ..Default::default()
                },
            )
            .unwrap();
        f.scene.validate().unwrap();
        let error =
            project_static_scene(&f.scene, &f.resources, ProjectionLimits::default(), &|| {
                false
            })
            .unwrap_err();
        assert!(
            matches!(error, ProjectionError::WorldOverflow),
            "bounds={bounds_overflow}: {error}"
        );
    }
}

#[test]
fn targeted_effect_clock_never_animates_a_second_instance_of_the_same_model() {
    let mut fixture = ModelFixture::new(triangle());
    let mut ids = SequenceIdGenerator::new(899_000);
    let second = fixture
        .scene
        .create_entity(&mut ids, None, "Second engine")
        .unwrap();
    let second_component = add_renderer(&mut fixture.scene, &mut ids, second, fixture.model.asset);
    let clip = cell_3d::animation::AnimationClip {
        name: "cycle".into(),
        duration: 1.,
        tracks: vec![cell_3d::animation::NodeAnimationTrack {
            node: local("node:root"),
            translation: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 0., 0., 2., 0., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    let rest = fixture.project();
    let model = &fixture.resources.models[&fixture.model.asset];
    let first = apply_node_animation_to_instance(
        &rest,
        model,
        &clip,
        0.5,
        ProjectedComponentId::Author(fixture.component),
    )
    .unwrap();
    for draw in &first.draws {
        near(
            draw.world.columns()[3],
            if draw.id.component == ProjectedComponentId::Author(fixture.component) {
                [1., 0., 0.]
            } else {
                [0., 0., 0.]
            },
        );
    }
    let both = apply_node_animation_to_instance(
        &first,
        model,
        &clip,
        0.25,
        ProjectedComponentId::Author(second_component),
    )
    .unwrap();
    for draw in &both.draws {
        near(
            draw.world.columns()[3],
            if draw.id.component == ProjectedComponentId::Author(fixture.component) {
                [1., 0., 0.]
            } else {
                [0.5, 0., 0.]
            },
        );
    }
    near(rest.draws[0].world.columns()[3], [0., 0., 0.]);
}

#[test]
fn effect_anchor_samples_non_mesh_ancestors_without_frame_history() {
    let mut model = triangle();
    model.nodes[0].parent = Some(local("pivot"));
    model.nodes.push(ModelNode {
        id: local("pivot"),
        name: "Non-mesh anchor".into(),
        parent: None,
        transform: Transform {
            translation: [0., 3., 0.],
            ..Transform::default()
        },
        mesh: None,
    });
    model.validate().unwrap();
    let clip = cell_3d::animation::AnimationClip {
        name: "pivot".into(),
        duration: 1.,
        tracks: vec![cell_3d::animation::NodeAnimationTrack {
            node: local("pivot"),
            translation: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 3,
                times: vec![0., 1.],
                values: vec![0., 3., 0., 2., 3., 0.],
                in_tangents: None,
                out_tangents: None,
            }),
            rotation: None,
            scale: None,
        }],
    };
    near(
        sample_model_node_transform(&model, &local("pivot"), None)
            .unwrap()
            .columns()[3],
        [0., 3., 0.],
    );
    for time in [0.75, 0.25, 0.75, 0., 1.] {
        near(
            sample_model_node_transform(&model, &local("node:root"), Some((&clip, time)))
                .unwrap()
                .columns()[3],
            [2. * time, 3., 0.],
        );
    }
}

#[test]
fn runtime_empty_overrides_equal_static_and_parent_active_filters_whole_subtree() {
    let f = PrefabFixture::new(2);
    let before = f.scene.clone();
    let baseline = f.project();
    assert_eq!(
        project_runtime_scene(
            &f.scene,
            &f.resources,
            &Default::default(),
            Default::default(),
            &|| false
        )
        .unwrap(),
        baseline
    );
    let a = ProjectedEntityId::Author(f.roots[0]);
    let b = ProjectedEntityId::Author(f.roots[1]);
    let mut overrides = RuntimeProjectionOverrides::default();
    overrides.transforms.insert(
        a,
        SceneTransform {
            translation: [20., 2., 0.],
            ..Default::default()
        },
    );
    let moved = project_runtime_scene(
        &f.scene,
        &f.resources,
        &overrides,
        Default::default(),
        &|| false,
    )
    .unwrap();
    for e in &moved.entities {
        if e.id == a
            || matches!(e.id,ProjectedEntityId::Prefab{instance,..} if instance==f.instance(f.roots[0]))
        {
            near(e.world.transform_point([0.; 3]), [20., 2., 0.]);
        } else {
            assert_eq!(
                e,
                baseline.entities.iter().find(|old| old.id == e.id).unwrap()
            );
        }
    }
    overrides.active.insert(a, false);
    let hidden = project_runtime_scene(
        &f.scene,
        &f.resources,
        &overrides,
        Default::default(),
        &|| false,
    )
    .unwrap();
    assert!(hidden.entities.iter().filter(|e|e.id==a || matches!(e.id,ProjectedEntityId::Prefab{instance,..} if instance==f.instance(f.roots[0]))).all(|e|!e.active));
    assert_eq!(hidden.draws.len(), 2);
    assert!(hidden.entities.iter().find(|e| e.id == b).unwrap().active);
    assert_eq!(f.scene, before);
}
#[test]
fn runtime_prefab_local_transform_active_and_target_validation_are_instance_scoped() {
    let mut f = PrefabFixture::new(2);
    let child = f.definition_child;
    f.definition_mut()
        .scene
        .entities
        .get_mut(&child)
        .unwrap()
        .active = false;
    let baseline = f.project();
    let a = ProjectedEntityId::Prefab {
        instance: f.instance(f.roots[0]),
        entity: child,
    };
    let b = ProjectedEntityId::Prefab {
        instance: f.instance(f.roots[1]),
        entity: child,
    };
    let mut overrides = RuntimeProjectionOverrides::default();
    overrides.active.insert(a, true);
    overrides.transforms.insert(
        a,
        SceneTransform {
            translation: [3., 0., 0.],
            ..Default::default()
        },
    );
    let p = project_runtime_scene(
        &f.scene,
        &f.resources,
        &overrides,
        Default::default(),
        &|| false,
    )
    .unwrap();
    near(
        p.entities
            .iter()
            .find(|e| e.id == a)
            .unwrap()
            .world
            .transform_point([0.; 3]),
        [3., 0., 0.],
    );
    assert!(p.entities.iter().find(|e| e.id == a).unwrap().active);
    assert!(!p.entities.iter().find(|e| e.id == b).unwrap().active);
    assert_eq!(p.draws.len(), baseline.draws.len() + 1);
    let mut ids = SequenceIdGenerator::new(999_000);
    overrides
        .active
        .insert(ProjectedEntityId::Author(ids.generate()), true);
    assert!(matches!(
        project_runtime_scene(
            &f.scene,
            &f.resources,
            &overrides,
            Default::default(),
            &|| false
        ),
        Err(ProjectionError::RuntimeTarget(_))
    ));
}

#[test]
fn runtime_transform_and_active_apply_to_gaussians_canonical_lights_and_geometry_together() {
    for light in [
        SceneComponentKind::PointLight(cell_3d::light::PointLight {
            color_linear: [1.; 3],
            intensity_candela: 1.,
            range_meters: Some(5.),
        }),
        SceneComponentKind::DirectionalLight(cell_3d::light::DirectionalLight {
            color_linear: [1.; 3],
            illuminance_lux: 10.,
        }),
        SceneComponentKind::SpotLight(cell_3d::light::SpotLight {
            color_linear: [1.; 3],
            intensity_candela: 2.,
            range_meters: Some(6.),
            inner_cone_angle_rad: 0.,
            outer_cone_angle_rad: 0.5,
        }),
    ] {
        let mut f = ModelFixture::new(triangle());
        f.scene.schema_version = SCENE_DOCUMENT_SCHEMA_VERSION;
        let mut ids = SequenceIdGenerator::new(992_000);
        let gaussian = version(&mut ids);
        f.resources.gaussians.insert(gaussian.asset, gaussian);
        f.scene
            .add_component(
                &mut ids,
                f.entity,
                SceneComponentKind::GaussianRenderer {
                    source: gaussian.asset,
                },
            )
            .unwrap();
        f.scene.add_component(&mut ids, f.entity, light).unwrap();
        let key = ProjectedEntityId::Author(f.entity);
        let mut o = RuntimeProjectionOverrides::default();
        o.transforms.insert(
            key,
            SceneTransform {
                translation: [6., 7., 8.],
                ..Default::default()
            },
        );
        let p = project_runtime_scene(&f.scene, &f.resources, &o, Default::default(), &|| false)
            .unwrap();
        near(p.gaussians[0].world.transform_point([0.; 3]), [6., 7., 8.]);
        near(p.lights[0].world.transform_point([0.; 3]), [6., 7., 8.]);
        near(p.draws[0].world.transform_point([0.; 3]), [6., 7., 8.]);
        o.active.insert(key, false);
        let p = project_runtime_scene(&f.scene, &f.resources, &o, Default::default(), &|| false)
            .unwrap();
        assert!(p.gaussians.is_empty());
        assert!(p.lights.is_empty());
        assert!(p.draws.is_empty());
        assert!(p.bounds.is_none());
    }
}

#[test]
fn mixed_canonical_scene_lights_obey_global_active_budget_without_truncation_or_author_changes() {
    use cell_3d::light::{DirectionalLight, MAX_PUNCTUAL_LIGHTS, PointLight, SpotLight};
    let mut scene = SceneDocument::new("Canonical light budget");
    let mut ids = SequenceIdGenerator::new(993_000);
    for index in 0..MAX_PUNCTUAL_LIGHTS {
        let entity = scene
            .create_entity(&mut ids, None, format!("Light {index}"))
            .unwrap();
        let kind = match index % 3 {
            0 => SceneComponentKind::PointLight(PointLight {
                color_linear: [1.; 3],
                intensity_candela: 1.,
                range_meters: None,
            }),
            1 => SceneComponentKind::DirectionalLight(DirectionalLight {
                color_linear: [1.; 3],
                illuminance_lux: 2.,
            }),
            _ => SceneComponentKind::SpotLight(SpotLight {
                color_linear: [1.; 3],
                intensity_candela: 3.,
                range_meters: None,
                inner_cone_angle_rad: 0.,
                outer_cone_angle_rad: 0.5,
            }),
        };
        scene.add_component(&mut ids, entity, kind).unwrap();
    }
    let resources = SceneProjectionResources::default();
    let before = scene.clone();
    let projection =
        project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    assert_eq!(projection.lights.len(), MAX_PUNCTUAL_LIGHTS);
    assert_eq!(scene, before);
    assert!(
        projection
            .lights
            .iter()
            .any(|v| matches!(v.light, cell_3d::light::PunctualLight::Spot { .. }))
    );
    let extra = scene
        .create_entity(&mut ids, None, "Inactive extra light")
        .unwrap();
    scene
        .add_component(
            &mut ids,
            extra,
            SceneComponentKind::PointLight(PointLight {
                color_linear: [1.; 3],
                intensity_candela: 4.,
                range_meters: None,
            }),
        )
        .unwrap();
    scene.entities.get_mut(&extra).unwrap().active = false;
    let before = scene.clone();
    assert_eq!(
        project_static_scene(&scene, &resources, Default::default(), &|| false)
            .unwrap()
            .lights
            .len(),
        MAX_PUNCTUAL_LIGHTS
    );
    let mut overrides = RuntimeProjectionOverrides::default();
    overrides
        .active
        .insert(ProjectedEntityId::Author(extra), true);
    assert!(matches!(
        project_runtime_scene(&scene, &resources, &overrides, Default::default(), &|| {
            false
        }),
        Err(ProjectionError::Budget("scene lights"))
    ));
    assert_eq!(
        scene, before,
        "over-budget runtime projection leaves the entire author graph intact"
    );
}
