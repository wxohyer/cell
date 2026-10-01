use super::*;
use cell_3d::{
    asset::{AssetRef, LocalId},
    document::{MeshMaterialBinding, PrefabMaterialBinding, PrefabOverride, SceneTransform},
};
use cell_id::SequenceIdGenerator;
use cell_project::ProjectDomainAdapter;
use cell_semantics::{SemanticActionRequest, SemanticValue};

#[test]
fn paste_author_budget_counts_formatted_output_before_mutating_the_document() {
    let mut source_ids = SequenceIdGenerator::new(4_900_000);
    let project = source_ids.generate();
    let source_asset = source_ids.generate();
    let destination_asset = source_ids.generate();
    let mut source = SceneDocument::new("Source");
    let root = source.create_entity(&mut source_ids, None, "Root").unwrap();
    let payload = copy_scene_fragment(project, source_asset, &source, &[root]).unwrap();
    assert!(
        !payload.contains('\n'),
        "the transport fragment remains compact"
    );

    let mut destination = SceneDocument::new("");
    let mut candidate = destination.clone();
    paste_scene_fragment(
        &mut candidate,
        destination_asset,
        &payload,
        None,
        &mut SequenceIdGenerator::new(4_950_000),
    )
    .unwrap();
    let overhead = serde_json::to_vec(&candidate).unwrap().len();
    destination.name = "x".repeat(MAX_SCENE_AUTHOR_BYTES - overhead);
    candidate.name = destination.name.clone();
    assert_eq!(
        serde_json::to_vec(&candidate).unwrap().len(),
        MAX_SCENE_AUTHOR_BYTES
    );
    assert!(serde_json::to_vec_pretty(&candidate).unwrap().len() > MAX_SCENE_AUTHOR_BYTES);
    let before = destination.clone();
    let error = paste_scene_fragment(
        &mut destination,
        destination_asset,
        &payload,
        None,
        &mut SequenceIdGenerator::new(4_950_000),
    )
    .unwrap_err();
    assert!(error.message.contains("author document byte budget"));
    assert_eq!(destination, before);
}

struct Fixture {
    ids: SequenceIdGenerator,
    project: ProjectId,
    asset: AssetId,
    document: SceneDocument,
    root: SceneEntityId,
    child: SceneEntityId,
    instance: SceneEntityId,
    outside: SceneEntityId,
}

impl Fixture {
    fn new(external_reference: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(5_000_000);
        let project = ids.generate();
        let asset = ids.generate();
        let mut document = SceneDocument::new("Author scene");
        document.schema_version = 2;
        let root = document.create_entity(&mut ids, None, "Root").unwrap();
        let child = document
            .create_entity(&mut ids, Some(root), "Child")
            .unwrap();
        let outside = document.create_entity(&mut ids, None, "Outside").unwrap();
        let prefab = ids.generate();
        let model = ids.generate();
        let material = AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        };
        let instance = document
            .instantiate_prefab(&mut ids, Some(child), prefab, "Instance")
            .unwrap();
        document.entities.get_mut(&root).unwrap().active = false;
        document
            .set_transform(
                child,
                SceneTransform {
                    translation: [5.0, -2.0, 1.25],
                    rotation: [0.0, 0.6, 0.0, 0.8],
                    scale: [-2.0, 3.0, 0.5],
                },
            )
            .unwrap();
        document
            .add_component(
                &mut ids,
                child,
                SceneComponentKind::MeshRenderer {
                    model,
                    materials: vec![],
                    material_bindings: vec![MeshMaterialBinding {
                        model,
                        slot: LocalId::new("body").unwrap(),
                        material: Some(material),
                    }],
                    cast_shadows: false,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let controller = ids.generate();
        let clip = ids.generate();
        document
            .add_component(
                &mut ids,
                child,
                SceneComponentKind::Animator {
                    controller: Some(controller),
                    clips: vec![clip],
                    autoplay: false,
                    speed: -1.5,
                },
            )
            .unwrap();
        document
            .add_component(
                &mut ids,
                root,
                SceneComponentKind::Custom {
                    type_name: "custom.links".into(),
                    properties: BTreeMap::from([
                        ("self".into(), SceneValue::Entity(root)),
                        ("child".into(), SceneValue::Entity(child)),
                        ("instance".into(), SceneValue::Entity(instance)),
                        ("asset".into(), SceneValue::Asset(model)),
                        ("untouched".into(), SceneValue::Vector(vec![1.0, 2.0, 3.0])),
                        (
                            "external".into(),
                            if external_reference {
                                SceneValue::Entity(outside)
                            } else {
                                SceneValue::Null
                            },
                        ),
                    ]),
                },
            )
            .unwrap();
        let definition_entity = ids.generate();
        let definition_component = ids.generate();
        for component in document.components.values_mut() {
            if let SceneComponentKind::PrefabInstance {
                material_bindings, ..
            } = &mut component.kind
            {
                material_bindings.push(PrefabMaterialBinding {
                    prefab,
                    entity: definition_entity,
                    component: definition_component,
                    model,
                    slot: LocalId::new("body").unwrap(),
                    material: Some(material),
                });
            }
        }
        document.validate().unwrap();
        Self {
            ids,
            project,
            asset,
            document,
            root,
            child,
            instance,
            outside,
        }
    }
}

fn custom(scene: &SceneDocument, entity: SceneEntityId) -> &BTreeMap<String, SceneValue> {
    scene.entities[&entity]
        .components
        .iter()
        .find_map(|id| match &scene.components[id].kind {
            SceneComponentKind::Custom { properties, .. } => Some(properties),
            _ => None,
        })
        .unwrap()
}

fn prefab(scene: &SceneDocument, entity: SceneEntityId) -> &SceneComponentKind {
    scene.entities[&entity]
        .components
        .iter()
        .find_map(|id| {
            let kind = &scene.components[id].kind;
            matches!(kind, SceneComponentKind::PrefabInstance { .. }).then_some(kind)
        })
        .unwrap()
}

#[test]
fn complete_duplicate_keeps_subtree_components_bindings_and_allocates_all_identities() {
    let mut f = Fixture::new(true);
    let before = f.document.clone();
    let roots =
        duplicate_scene_entities(&mut f.document, &[f.child, f.root, f.root], &mut f.ids).unwrap();
    assert_eq!(
        roots.len(),
        1,
        "parent + child selection must duplicate exactly one subtree"
    );
    let root = roots[0];
    let child = f.document.entities[&root].children[0];
    let instance = f.document.entities[&child].children[0];
    assert_eq!(f.document.entities.len(), before.entities.len() + 3);
    assert_eq!(f.document.roots, vec![f.root, root, f.outside]);
    assert_eq!(f.document.entities[&root].name, "Root Copy");
    assert!(!f.document.entities[&root].active);
    assert_eq!(f.document.entities[&child].parent, Some(root));
    assert_eq!(f.document.entities[&instance].parent, Some(child));
    assert_eq!(f.document.transform(child), before.transform(f.child));
    for (source, copied) in [(f.root, root), (f.child, child), (f.instance, instance)] {
        assert!(!before.entities.contains_key(&copied));
        let old = &before.entities[&source].components;
        let new = &f.document.entities[&copied].components;
        assert_eq!(old.len(), new.len());
        for (old, new) in old.iter().zip(new) {
            assert!(!before.components.contains_key(new));
            assert_eq!(f.document.components[new].entity, copied);
            if !matches!(
                before.components[old].kind,
                SceneComponentKind::Custom { .. } | SceneComponentKind::PrefabInstance { .. }
            ) {
                assert_eq!(
                    f.document.components[new].kind, before.components[old].kind,
                    "all Transform, Renderer and Animator fields must survive exactly"
                );
            }
        }
    }
    let props = custom(&f.document, root);
    assert_eq!(props["self"], SceneValue::Entity(root));
    assert_eq!(props["child"], SceneValue::Entity(child));
    assert_eq!(props["instance"], SceneValue::Entity(instance));
    assert_eq!(props["external"], SceneValue::Entity(f.outside));
    assert_eq!(props["asset"], custom(&before, f.root)["asset"]);
    assert_eq!(props["untouched"], custom(&before, f.root)["untouched"]);
    let SceneComponentKind::PrefabInstance {
        prefab: old_prefab,
        instance: old_instance,
        material_bindings: old_bindings,
        ..
    } = prefab(&before, f.instance)
    else {
        unreachable!()
    };
    let SceneComponentKind::PrefabInstance {
        prefab: new_prefab,
        instance: new_instance,
        local_to_entity,
        overrides,
        material_bindings,
        ..
    } = prefab(&f.document, instance)
    else {
        unreachable!()
    };
    assert_eq!(new_prefab, old_prefab);
    assert_ne!(new_instance, old_instance);
    assert_eq!(local_to_entity["root"], instance);
    assert!(overrides.is_empty());
    assert_eq!(
        material_bindings, old_bindings,
        "definition IDs and exact material revisions are external stable identities"
    );
    assert_eq!(
        f.document.entities[&instance]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance,
        *new_instance
    );
    for (id, entity) in &before.entities {
        assert_eq!(&f.document.entities[id], entity);
    }
    for (id, component) in &before.components {
        assert_eq!(&f.document.components[id], component);
    }
    f.document.validate().unwrap();
}

#[test]
fn legacy_prefab_overrides_remap_internal_entity_values_without_losing_other_fields() {
    let mut f = Fixture::new(false);
    f.document.schema_version = 1;
    for component in f.document.components.values_mut() {
        match &mut component.kind {
            SceneComponentKind::MeshRenderer {
                material_bindings, ..
            } => material_bindings.clear(),
            SceneComponentKind::PrefabInstance {
                overrides,
                material_bindings,
                ..
            } => {
                material_bindings.clear();
                overrides.push(PrefabOverride {
                    local_key: "root".into(),
                    property_path: "target".into(),
                    value: SceneValue::Entity(f.child),
                });
            }
            _ => {}
        }
    }
    f.document.validate().unwrap();
    let root = duplicate_scene_entities(&mut f.document, &[f.root], &mut f.ids).unwrap()[0];
    let child = f.document.entities[&root].children[0];
    let instance = f.document.entities[&child].children[0];
    let SceneComponentKind::PrefabInstance { overrides, .. } = prefab(&f.document, instance) else {
        unreachable!()
    };
    assert_eq!(
        overrides,
        &[PrefabOverride {
            local_key: "root".into(),
            property_path: "target".into(),
            value: SceneValue::Entity(child)
        }]
    );
}

#[test]
fn gaussian_component_survives_duplicate_and_cross_scene_fragment_paste() {
    let mut f = Fixture::new(false);
    f.document = f.document.migrate_gaussian().unwrap().unwrap();
    let source = f.ids.generate::<AssetId>();
    f.document
        .add_component(
            &mut f.ids,
            f.child,
            SceneComponentKind::GaussianRenderer { source },
        )
        .unwrap();
    let duplicated = duplicate_scene_entities(&mut f.document, &[f.child], &mut f.ids).unwrap()[0];
    assert!(
        f.document.entities[&duplicated]
            .components
            .iter()
            .any(|id| matches!(
                f.document.components[id].kind,
                SceneComponentKind::GaussianRenderer { source: value } if value == source
            ))
    );

    let payload = copy_scene_fragment(f.project, f.asset, &f.document, &[f.child]).unwrap();
    let destination_asset = f.ids.generate();
    let mut destination = SceneDocument::new("Destination")
        .migrate_gaussian()
        .unwrap()
        .unwrap();
    let pasted = paste_scene_fragment(
        &mut destination,
        destination_asset,
        &payload,
        None,
        &mut f.ids,
    )
    .unwrap()[0];
    assert!(
        destination.entities[&pasted]
            .components
            .iter()
            .any(|id| matches!(
                destination.components[id].kind,
                SceneComponentKind::GaussianRenderer { source: value } if value == source
            ))
    );
}

#[test]
fn immutable_copy_survives_source_deletion_and_cross_scene_paste_has_fresh_roots() {
    let mut f = Fixture::new(false);
    let original = f.document.clone();
    let payload = copy_scene_fragment(
        f.project,
        f.asset,
        &f.document,
        &[f.root, f.child, f.outside],
    )
    .unwrap();
    assert_eq!(f.document, original, "Copy is a query");
    delete_scene_entities(&mut f.document, &[f.root, f.outside]).unwrap();
    assert!(f.document.entities.is_empty());
    let destination_asset = f.ids.generate();
    let mut destination = SceneDocument::new("Destination");
    destination.schema_version = 2;
    let roots = paste_scene_fragment(
        &mut destination,
        destination_asset,
        &payload,
        None,
        &mut f.ids,
    )
    .unwrap();
    assert_eq!(roots.len(), 2);
    assert_eq!(destination.entities.len(), original.entities.len());
    assert_eq!(destination.components.len(), original.components.len());
    assert_eq!(destination.entities[&roots[0]].name, "Root");
    let once = destination.clone();
    let repeated = paste_scene_fragment(
        &mut destination,
        destination_asset,
        &payload,
        None,
        &mut f.ids,
    )
    .unwrap();
    assert!(repeated.iter().all(|id| !once.entities.contains_key(id)));
    assert_eq!(destination.entities.len(), once.entities.len() * 2);
    assert_eq!(destination.components.len(), once.components.len() * 2);
    destination.validate().unwrap();
}

#[test]
fn cross_scene_external_references_schema_and_invalid_fragment_reject_without_partial_insert() {
    let mut f = Fixture::new(true);
    let payload = copy_scene_fragment(f.project, f.asset, &f.document, &[f.root]).unwrap();
    let destination_asset = f.ids.generate();
    let mut destination = f.document.clone();
    let before = destination.clone();
    assert!(
        paste_scene_fragment(
            &mut destination,
            destination_asset,
            &payload,
            None,
            &mut f.ids
        )
        .is_err(),
        "matching IDs in a different Scene do not authenticate an external entity reference"
    );
    assert_eq!(destination, before);
    let missing_parent = f.ids.generate();
    for (text, parent) in [
        ("{}".to_owned(), None),
        (payload.clone(), Some(missing_parent)),
        (" ".repeat(MAX_SCENE_FRAGMENT_BYTES + 1), None),
    ] {
        assert!(
            paste_scene_fragment(&mut destination, f.asset, &text, parent, &mut f.ids).is_err()
        );
        assert_eq!(destination, before);
    }
    destination.schema_version = 1;
    let before = destination.clone();
    assert!(paste_scene_fragment(&mut destination, f.asset, &payload, None, &mut f.ids).is_err());
    assert_eq!(
        destination, before,
        "schema mismatch never implicitly migrates a document"
    );
}

#[test]
fn deleting_an_incoming_entity_reference_rejects_atomically_and_multi_root_delete_is_complete() {
    let mut f = Fixture::new(true);
    let before = f.document.clone();
    assert!(delete_scene_entities(&mut f.document, &[f.outside]).is_err());
    assert_eq!(f.document, before);
    delete_scene_entities(&mut f.document, &[f.child, f.root, f.outside]).unwrap();
    assert!(f.document.entities.is_empty());
    assert!(f.document.components.is_empty());
    assert!(f.document.roots.is_empty());
}

#[test]
fn malformed_fragment_budget_topology_and_identity_fail_before_any_mutation() {
    let mut f = Fixture::new(false);
    let payload = copy_scene_fragment(f.project, f.asset, &f.document, &[f.root]).unwrap();
    let mut fragment = decode_scene_fragment(&payload).unwrap();
    fragment
        .document
        .entities
        .get_mut(&f.child)
        .unwrap()
        .children
        .push(f.root);
    let malformed = serde_json::to_string(&fragment).unwrap();
    let before = f.document.clone();
    assert!(paste_scene_fragment(&mut f.document, f.asset, &malformed, None, &mut f.ids).is_err());
    assert_eq!(f.document, before);
    assert!(
        scene_selection_roots(&f.document, &vec![f.root; MAX_SCENE_FRAGMENT_ENTITIES + 1]).is_err()
    );
    assert!(copy_scene_fragment(f.project, f.asset, &f.document, &[]).is_err());
    let missing = f.ids.generate();
    assert!(delete_scene_entities(&mut f.document, &[f.root, missing]).is_err());
    assert_eq!(f.document, before);
}

#[test]
fn complete_clone_and_paste_are_available_through_windowless_domain_actions() {
    let mut f = Fixture::new(false);
    let adapter = crate::SceneProjectAdapter::new();
    let bytes = adapter.encode(&f.document).unwrap();
    let payload = copy_scene_fragment(f.project, f.asset, &f.document, &[f.root]).unwrap();
    for (operation, target, arguments) in [
        (
            "scene.entity_clone",
            crate::entity_ref(f.asset, f.root),
            BTreeMap::new(),
        ),
        (
            "scene.entities_clone",
            crate::scene_root_ref(f.asset),
            BTreeMap::from([(
                "scene.entities".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(crate::entity_ref(
                    f.asset, f.root,
                )))]),
            )]),
        ),
        (
            "scene.fragment_paste",
            crate::scene_root_ref(f.asset),
            BTreeMap::from([(
                "scene.fragment".parse().unwrap(),
                SemanticValue::Text(payload),
            )]),
        ),
    ] {
        let result = adapter
            .apply_action(
                f.asset,
                &bytes,
                7,
                &SemanticActionRequest {
                    request_id: f.ids.generate(),
                    target,
                    operation: operation.parse().unwrap(),
                    arguments,
                    expected_revision: Some(7),
                    dry_run: false,
                },
            )
            .unwrap();
        let after = adapter.decode(&result.bytes).unwrap();
        assert_eq!(
            after.entities.len(),
            f.document.entities.len() + 3,
            "{operation}"
        );
        assert_eq!(
            after.components.len(),
            f.document.components.len()
                + f.document
                    .components
                    .values()
                    .filter(|c| c.entity != f.outside)
                    .count()
        );
        assert!(!result.diff.changes.is_empty());
        assert!(!result.reverse_diff.changes.is_empty());
    }
}
