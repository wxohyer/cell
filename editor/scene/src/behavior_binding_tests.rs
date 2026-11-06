use crate::{PrefabProjectAdapter, SceneProjectAdapter};
use blueprint_definition::*;
use cell_3d::document::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use std::collections::BTreeMap;

pub(crate) fn fixture() -> (db::AssetId, SceneDocument, SceneEntityId, SceneComponentId) {
    let mut ids = SequenceIdGenerator::new(66_000_000);
    let asset = ids.generate();
    let mut scene = SceneDocument::new("owned behavior");
    let entity = scene.create_entity(&mut ids, None, "bound").unwrap();
    let component = scene.entities[&entity].components[0];
    let binding = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "target".into(),
        kind: BindingKind::LocalTarget,
    });
    scene.attachment = Some(BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition,
            slot: BehaviorSlot {
                targets: BTreeMap::from([(
                    binding,
                    SceneBehaviorTarget::Component { entity, component },
                )]),
                ..Default::default()
            },
        },
    ));
    scene.validate().unwrap();
    (asset, scene, entity, component)
}

#[test]
fn codec_transform_and_resource_copy_keep_one_definition_and_rewrite_local_targets() {
    let (asset, mut scene, entity, component) = fixture();
    let adapter = SceneProjectAdapter::new();
    let behavior = scene.attachment.clone();
    scene
        .set_transform(
            entity,
            SceneTransform {
                translation: [7., 8., 9.],
                ..Default::default()
            },
        )
        .unwrap();
    let bytes = adapter.encode(&scene).unwrap();
    let reopened = adapter.decode(&bytes).unwrap();
    assert_eq!(reopened.attachment, behavior);
    let destination = SequenceIdGenerator::new(66_001_000).generate();
    let copy = adapter
        .decode(
            &adapter
                .duplicate_document_with_identities(
                    asset,
                    destination,
                    &bytes,
                    &ProjectDocumentIdentityMap {
                        destination_project: None,
                        assets: BTreeMap::from([(asset, destination)]),
                        revisions: Default::default(),
                    },
                )
                .unwrap(),
        )
        .unwrap();
    let behavior = copy.attachment.as_ref().unwrap();
    assert_ne!(
        behavior.inline_definition().unwrap().id,
        scene
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .id
    );
    let target = behavior.slot.targets.values().next().unwrap();
    let SceneBehaviorTarget::Component {
        entity: target_entity,
        component: target_component,
    } = target
    else {
        panic!("wrong target kind")
    };
    assert_ne!(*target_entity, entity);
    assert_ne!(*target_component, component);
    assert_eq!(copy.components[target_component].entity, *target_entity);
    assert_eq!(copy.entities[target_entity].name, "bound");
    assert_eq!(adapter.encode(&scene).unwrap(), bytes);
}

#[test]
fn deletion_or_subtree_copy_cannot_silently_drop_owner_bindings() {
    let (asset, mut scene, entity, _) = fixture();
    let before = scene.clone();
    assert!(crate::fragment::delete_scene_entities(&mut scene, &[entity]).is_err());
    assert_eq!(scene, before);
    let project = SequenceIdGenerator::new(66_001_100).generate();
    assert!(crate::copy_scene_fragment(project, asset, &scene, &[entity]).is_err());
    let mut ids = SequenceIdGenerator::new(66_001_200);
    assert!(crate::fragment::duplicate_scene_entities(&mut scene, &[entity], &mut ids).is_err());
    assert_eq!(scene, before);
}

#[test]
fn attached_inline_and_shared_bound_subtrees_reject_copy_without_changing_format_or_identity() {
    for shared in [false, true] {
        let (asset, scene, entity, _) = fixture();
        let mut ids = SequenceIdGenerator::new(66_001_250);
        let mut scene = scene;
        if shared {
            let attachment = scene.attachment.as_mut().unwrap();
            attachment.source = BehaviorSource::Shared {
                definition: attachment.source.definition_id(),
                resource: SceneBehaviorResource {
                    asset: ids.generate(),
                    revision: None,
                    kind: db::AssetKind::Custom("blueprint_library".into()),
                },
            };
        }
        let parent = scene.create_entity(&mut ids, None, "parent").unwrap();
        scene.reparent(entity, Some(parent), 0).unwrap();
        let unbound = scene.create_entity(&mut ids, None, "unbound").unwrap();
        scene.validate().unwrap();
        let before = scene.clone();
        let bytes = serde_json::to_vec(&scene).unwrap();
        let project = ids.generate();
        for selection in [vec![entity], vec![parent], vec![unbound, parent]] {
            let error = crate::copy_scene_fragment(project, asset, &scene, &selection).unwrap_err();
            assert!(error.to_string().contains("behavior-bound targets"));
            assert!(
                crate::fragment::duplicate_scene_entities(&mut scene, &selection, &mut ids)
                    .is_err()
            );
            assert_eq!(scene, before);
            assert_eq!(serde_json::to_vec(&scene).unwrap(), bytes);
        }
        let copied =
            crate::fragment::duplicate_scene_entities(&mut scene, &[unbound], &mut ids).unwrap()[0];
        assert_ne!(copied, unbound);
        assert_eq!(scene.schema_version, before.schema_version);
        assert_eq!(scene.attachment, before.attachment);
        assert_eq!(scene.attachment, before.attachment);
        assert_eq!(scene.transform(copied), before.transform(unbound));
        scene.validate().unwrap();
    }
}

#[test]
fn scene_fragment_cannot_inject_owner_attachment() {
    let (asset, scene, _, _) = fixture();
    let mut ids = SequenceIdGenerator::new(66_001_290);
    let payload = serde_json::json!({
        "schema_id": "cell.scene_fragment",
        "schema_version": 1,
        "source_project": ids.generate::<db::ProjectId>(),
        "source_scene": asset,
        "document": scene,
    })
    .to_string();
    let error = crate::fragment::decode_scene_fragment(&payload).unwrap_err();
    assert!(error.to_string().contains("owner-level behavior"));
}

#[test]
fn prefab_keeps_embedded_blueprint_namespace_but_translates_host_paths() {
    let (asset, scene, entity, _) = fixture();
    let prefab = PrefabDocument {
        schema_id: "cell.prefab".into(),
        schema_version: cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION,
        root: entity,
        scene,
    };
    let adapter = PrefabProjectAdapter::new();
    let bytes = adapter.encode(&prefab).unwrap();
    let snapshot = adapter
        .query_snapshot_with_project(
            db::ProjectManifest::new(
                cell_id::IdGeneratorExt::generate::<db::ProjectId>(&mut cell_id::SystemIdGenerator),
                "Current domain query",
            )
            .project_id,
            asset,
            &bytes,
            0,
        )
        .unwrap();
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .filter(|node| node.reference.kind.as_str() == "behavior.owner")
            .count(),
        1
    );
    assert!(
        snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "prefab.document")
    );
    assert!(
        !snapshot
            .nodes
            .iter()
            .any(|node| node.reference.kind.as_str() == "scene.document")
    );
    assert_eq!(adapter.decode(&bytes).unwrap(), prefab);
}

#[test]
fn event_inventory_is_owner_specific_and_no_entity_events_are_claimed() {
    let (asset, scene, entity, _) = fixture();
    for prefab in [false, true] {
        let snapshot = if prefab {
            let document = PrefabDocument {
                schema_id: "cell.prefab".into(),
                schema_version: cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION,
                root: entity,
                scene: scene.clone(),
            };
            let adapter = PrefabProjectAdapter::new();
            adapter
                .query_snapshot_with_project(
                    db::ProjectManifest::new(
                        cell_id::IdGeneratorExt::generate::<db::ProjectId>(
                            &mut cell_id::SystemIdGenerator,
                        ),
                        "Current domain query",
                    )
                    .project_id,
                    asset,
                    &adapter.encode(&document).unwrap(),
                    0,
                )
                .unwrap()
        } else {
            let adapter = SceneProjectAdapter::new();
            adapter
                .query_snapshot_with_project(
                    db::ProjectManifest::new(
                        cell_id::IdGeneratorExt::generate::<db::ProjectId>(
                            &mut cell_id::SystemIdGenerator,
                        ),
                        "Current domain query",
                    )
                    .project_id,
                    asset,
                    &adapter.encode(&scene).unwrap(),
                    0,
                )
                .unwrap()
        };
        let owner = snapshot
            .nodes
            .iter()
            .find(|node| node.reference.kind.as_str() == "behavior.owner")
            .unwrap();
        let catalog = &owner.properties[&"behavior.host_events"
            .parse::<cell_semantics::SemanticName>()
            .unwrap()]
            .value;
        let cell_semantics::SemanticValue::List(values) = catalog else {
            panic!("catalog is not a list")
        };
        assert_eq!(values.len(), 3);
        let cell_semantics::SemanticValue::Object(audio) = &values[2] else {
            panic!("audio event is not an object")
        };
        assert_eq!(
            audio[&"behavior.event"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()],
            cell_semantics::SemanticValue::Text("audio.ended".into())
        );
        assert_eq!(
            audio[&"behavior.target_kind"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()],
            cell_semantics::SemanticValue::Text("audio_source".into())
        );
        assert_eq!(
            audio[&"behavior.target_required"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()],
            cell_semantics::SemanticValue::Bool(true)
        );
        let cell_semantics::SemanticValue::Object(first) = &values[0] else {
            panic!("event is not an object")
        };
        assert_eq!(
            first[&"behavior.event"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()],
            cell_semantics::SemanticValue::Text(
                if prefab {
                    "prefab.ready"
                } else {
                    "scene.ready"
                }
                .into()
            )
        );
        assert_eq!(
            first[&"behavior.target_allowed"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()],
            cell_semantics::SemanticValue::Bool(false)
        );
        assert_eq!(
            owner.properties[&"behavior.local_target_events"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()]
                .value,
            cell_semantics::SemanticValue::List(Vec::new())
        );
        let action = owner
            .affordances
            .iter()
            .find(|action| action.operation.as_str() == "behavior.event_handler_ensure")
            .unwrap();
        assert_eq!(
            action
                .parameters
                .iter()
                .find(|parameter| parameter.name.as_str() == "behavior.host_event")
                .unwrap()
                .schema
                .allowed
                .len(),
            2
        );
    }
}

#[test]
fn host_namespace_or_payload_mismatch_cannot_be_saved() {
    let (asset, mut scene, _, _) = fixture();
    let mut ids = SequenceIdGenerator::new(66_200_000);
    let graph = ids.generate();
    let event = ids.generate();
    let entry = ids.generate();
    let behavior = scene.attachment.as_mut().unwrap();
    behavior.inline_definition_mut().unwrap().main_event_graph = Some(graph);
    behavior
        .inline_definition_mut()
        .unwrap()
        .graphs
        .push(GraphDefinition {
            locals: Vec::new(),
            id: graph,
            name: "Ready".into(),
            data: GraphData {
                presentation: Default::default(),
                nodes: vec![NodeData::new(entry, NodeTemplate::BeginPlay)],
                connections: Vec::new(),
            },
        });
    behavior
        .inline_definition_mut()
        .unwrap()
        .events
        .push(EventDeclaration {
            host_event: None,
            entry: None,
            id: event,
            name: "Ready".into(),
            parameters: Vec::new(),
        });
    behavior
        .inline_definition_mut()
        .unwrap()
        .handlers
        .push(EventHandlerDeclaration {
            id: ids.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: "prefab.ready".into(),
        });
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter.encode(&scene).unwrap();
    assert!(adapter.validate_document(&bytes).is_err());
    assert!(
        adapter
            .query_snapshot_with_project(
                db::ProjectManifest::new(
                    cell_id::IdGeneratorExt::generate::<db::ProjectId>(
                        &mut cell_id::SystemIdGenerator
                    ),
                    "Current domain query"
                )
                .project_id,
                asset,
                &bytes,
                0
            )
            .is_err()
    );
    scene
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .handlers[0]
        .host_event = "scene.ready".into();
    let bytes = adapter.encode(&scene).unwrap();
    adapter.validate_document(&bytes).unwrap();
    scene
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .events[0]
        .parameters
        .push(PortDeclaration {
            id: ids.generate(),
            name: "unexpected".into(),
            data_type: PinType::Number,
        });
    assert!(
        adapter
            .validate_document(&adapter.encode(&scene).unwrap())
            .is_err()
    );
}

#[test]
fn package_document_retains_behavior_and_maps_declared_resource_and_local_bindings() {
    let (source, mut scene, entity, _) = fixture();
    let mut ids = SequenceIdGenerator::new(66_300_000);
    let destination = ids.generate();
    let material = ids.generate();
    let copied_material = ids.generate();
    let old_pin = ids.generate();
    let new_pin = ids.generate();
    let binding = ids.generate();
    let behavior = scene.attachment.as_mut().unwrap();
    behavior
        .inline_definition_mut()
        .unwrap()
        .bindings
        .push(BindingDeclaration {
            id: binding,
            name: "surface".into(),
            kind: BindingKind::Resource,
        });
    behavior.slot.resources.insert(
        binding,
        SceneBehaviorResource {
            asset: material,
            revision: Some(old_pin),
            kind: db::AssetKind::Material,
        },
    );
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter.encode(&scene).unwrap();
    assert!(
        adapter
            .referenced_assets(&bytes)
            .unwrap()
            .iter()
            .any(|reference| reference.asset == material
                && reference.pinned_revision == Some(old_pin)
                && reference.expected_kind == Some(db::AssetKind::Material))
    );
    let map = ProjectDocumentIdentityMap {
        destination_project: None,
        assets: BTreeMap::from([(source, destination), (material, copied_material)]),
        revisions: BTreeMap::from([((material, old_pin), new_pin)]),
    };
    let bindings = BTreeMap::new();
    let kind = db::AssetKind::Scene;
    let context = cell_project::ImportDocumentContext {
        destination_project: None,
        identity: cell_project::ImportAssetIdentity {
            asset: destination,
            revision: Some(ids.generate()),
        },
        kind: &kind,
        blobs: &[],
        bindings: &bindings,
    };
    let imported = adapter
        .decode(
            &adapter
                .prepare_package_document_with_identities(source, &bytes, &context, &map)
                .unwrap(),
        )
        .unwrap();
    let behavior = imported.attachment.as_ref().unwrap();
    assert_eq!(
        behavior.slot.resources.values().next().unwrap(),
        &SceneBehaviorResource {
            asset: copied_material,
            revision: Some(new_pin),
            kind: db::AssetKind::Material
        }
    );
    assert!(behavior.slot.targets.values().all(|target| match target {
        SceneBehaviorTarget::Entity { entity: id }
        | SceneBehaviorTarget::Component { entity: id, .. } =>
            *id != entity && imported.entities.contains_key(id),
    }));
    assert_ne!(
        behavior.inline_definition().unwrap().id,
        scene
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .id
    );
    let mut incomplete = map.clone();
    incomplete.assets.remove(&material);
    assert!(
        adapter
            .prepare_package_document_with_identities(source, &bytes, &context, &incomplete)
            .is_err()
    );
    assert_eq!(adapter.encode(&scene).unwrap(), bytes);
}

#[test]
fn audio_ended_requires_current_source_and_has_closed_typed_payload() {
    use blueprint_editor::behavior::BehaviorHost;
    let (asset, mut scene, entity, transform) = fixture();
    let mut ids = SequenceIdGenerator::new(66_205_000);
    let source = scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::AudioSource(cell_3d::audio::AudioSource::default()),
        )
        .unwrap();
    for is_prefab in [false, true] {
        let host = crate::behavior::SceneBehaviorHost {
            asset: Some(asset),
            scene: &scene,
            is_prefab,
        };
        assert!(host.event_schema("audio.ended", None).is_err());
        assert!(
            host.event_schema("audio.ended", Some(&SceneBehaviorTarget::Entity { entity }))
                .is_err()
        );
        assert!(
            host.event_schema(
                "audio.ended",
                Some(&SceneBehaviorTarget::Component {
                    entity,
                    component: transform
                })
            )
            .is_err()
        );
        let schema = host
            .event_schema(
                "audio.ended",
                Some(&SceneBehaviorTarget::Component {
                    entity,
                    component: source,
                }),
            )
            .unwrap();
        assert_eq!(schema.len(), 2);
        assert_eq!(schema[0].name, "serial");
        assert_eq!(schema[0].data_type, PinType::Integer);
        assert_eq!(schema[1].name, "reason");
        assert_eq!(schema[1].data_type, PinType::Text);
    }
}
