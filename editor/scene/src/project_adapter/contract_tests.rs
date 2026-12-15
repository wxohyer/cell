//! 场景项目适配器的语义契约、实体实例化与引用重映射单元测试。

use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn author_json_reencodes_compact_without_semantic_or_identity_changes() {
    let mut ids = SequenceIdGenerator::new(90);
    let asset = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("人类可读场景");
    let root = scene.create_entity(&mut ids, None, "根对象").unwrap();
    let child = scene.create_entity(&mut ids, Some(root), "子对象").unwrap();
    scene
        .add_component(
            &mut ids,
            child,
            SceneComponentKind::Custom {
                type_name: "Example".into(),
                properties: BTreeMap::from([
                    ("owner".into(), SceneValue::Entity(root)),
                    ("label".into(), SceneValue::Text("你好，世界".into())),
                ]),
            },
        )
        .unwrap();
    let compact = serde_json::to_vec(&scene).unwrap();
    let decoded = adapter.decode(&compact).unwrap();
    let pretty = adapter.encode(&decoded).unwrap();
    let reopened = adapter.decode(&pretty).unwrap();
    assert_eq!(decoded, scene);
    assert_eq!(reopened, scene);
    assert_eq!(adapter.encode(&reopened).unwrap(), pretty);
    assert!(
        std::str::from_utf8(&pretty)
            .unwrap()
            .starts_with("{\n  \"schema_id\": \"cell.scene\",")
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&compact).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&pretty).unwrap(),
    );
    let before = adapter.snapshot(asset, 0, &decoded).unwrap();
    let after = adapter.snapshot(asset, 0, &reopened).unwrap();
    assert!(
        cell_semantics::diff_complete_snapshots(&before, &after)
            .unwrap()
            .changes
            .is_empty()
    );

    let action = request(
        &mut ids,
        entity_ref(asset, child),
        "scene.entity_rename",
        vec![("scene.name", SemanticValue::Text("重命名子对象".into()))],
    );
    let applied = adapter.apply_action(asset, &compact, 0, &action).unwrap();
    let mut expected = scene;
    expected.entities.get_mut(&child).unwrap().name = "重命名子对象".into();
    assert_eq!(adapter.decode(&applied.bytes).unwrap(), expected);
    assert!(
        std::str::from_utf8(&applied.bytes)
            .unwrap()
            .starts_with("{\n  ")
    );
    assert!(!applied.diff.changes.is_empty());
    assert!(!applied.reverse_diff.changes.is_empty());
}

#[test]
fn paged_scene_ensure_creates_one_empty_graph_and_keeps_existing_identity() {
    let mut ids = SequenceIdGenerator::new(42_000);
    let adapter = SceneProjectAdapter::new();
    let asset: AssetId = ids.generate();
    let kind = AssetKind::Scene;
    let bytes = adapter.encode(&SceneDocument::new("旧场景")).unwrap();
    let pages = adapter.encode_document_pages(asset, &kind, &bytes).unwrap();
    let root = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let operation = request(
        &mut ids,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.ensure",
        vec![],
    );
    let context = cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    assert!(
        adapter
            .document_operation_schema()
            .unwrap()
            .operations
            .iter()
            .any(|entry| entry.action.operation == operation.operation)
    );

    let created = adapter
        .prepare_document_page_changes(asset, 0, &root, &pages, &operation, &context)
        .unwrap();
    assert!(!created.splices.is_empty());
    assert!(!created.result.diff.changes.is_empty());
    assert!(!created.result.reverse_diff.changes.is_empty());
    let image = created.candidate.encode();
    let owner = adapter.decode(&image).unwrap();
    let definition = owner
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(definition.graphs.len(), 1);
    let graph = definition
        .graph(definition.main_event_graph.unwrap())
        .unwrap();
    assert!(graph.nodes.is_empty());
    assert!(graph.connections.is_empty());
    assert!(definition.handlers.is_empty());

    let replay = adapter
        .prepare_document_page_changes(asset, 0, &root, &pages, &operation, &context)
        .unwrap();
    assert_eq!(replay.candidate.encode(), image);

    let new_pages = adapter.encode_document_pages(asset, &kind, &image).unwrap();
    let mut repeat = operation;
    repeat.expected_revision = Some(1);
    let repeated = adapter
        .prepare_document_page_changes(asset, 1, &created.candidate, &new_pages, &repeat, &context)
        .unwrap();
    assert!(repeated.splices.is_empty());
    assert!(repeated.result.diff.changes.is_empty());
    assert_eq!(repeated.candidate.encode(), image);
}

#[test]
fn paged_scene_ready_handler_survives_reopen_and_is_idempotent() {
    let mut ids = SequenceIdGenerator::new(43_000);
    let adapter = SceneProjectAdapter::new();
    let asset = ids.generate();
    let bytes = adapter.create_document(asset).unwrap();
    let pages = adapter
        .encode_document_pages(asset, &AssetKind::Scene, &bytes)
        .unwrap();
    let root = adapter
        .open_document_pages(asset, &AssetKind::Scene, &pages)
        .unwrap();
    let mut operation = request(
        &mut ids,
        blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
        "behavior.event_handler_ensure",
        vec![(
            "behavior.host_event",
            SemanticValue::Text("scene.ready".into()),
        )],
    );
    assert!(
        adapter
            .document_operation_schema()
            .unwrap()
            .operations
            .iter()
            .any(|entry| entry.action.operation == operation.operation)
    );
    let cursor = cell_project::ProjectEditCursor {
        session: ids.generate(),
        seq: 0,
    };
    let context = cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        cursor,
    );
    let created = adapter
        .prepare_document_page_changes(asset, 0, &root, &pages, &operation, &context)
        .unwrap();
    assert!(!created.splices.is_empty());
    assert!(!created.result.diff.changes.is_empty());
    assert!(!created.result.reverse_diff.changes.is_empty());
    let image = created.candidate.encode();
    let replay = adapter
        .prepare_document_page_changes(asset, 0, &root, &pages, &operation, &context)
        .unwrap();
    assert_eq!(replay.candidate.encode(), image);

    let saved = adapter
        .encode_document_pages(asset, &AssetKind::Scene, &image)
        .unwrap();
    let reopened = adapter
        .open_document_pages(asset, &AssetKind::Scene, &saved)
        .unwrap();
    let scene = adapter.decode(&reopened.encode()).unwrap();
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    assert_eq!(definition.handlers.len(), 1);
    let handler = &definition.handlers[0];
    assert_eq!(handler.host_event, "scene.ready");
    assert!(handler.target.is_none());
    assert_eq!(Some(handler.graph), definition.main_event_graph);
    assert!(
        definition
            .graph(handler.graph)
            .unwrap()
            .nodes
            .iter()
            .any(|node| node.id == handler.entry)
    );

    operation.request_id = ids.generate();
    operation.expected_revision = Some(1);
    let next = cell_project::ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        ids.generate(),
        cell_project::ProjectEditCursor { seq: 1, ..cursor },
    );
    let repeated = adapter
        .prepare_document_page_changes(asset, 1, &reopened, &saved, &operation, &next)
        .unwrap();
    assert!(repeated.splices.is_empty());
    assert!(repeated.result.diff.changes.is_empty());
    assert_eq!(repeated.candidate.encode(), image);
}

#[test]
fn paged_scene_local_reference_binds_one_exact_target_and_rejects_foreign_owners() {
    let mut ids = SequenceIdGenerator::new(44_000);
    let adapter = SceneProjectAdapter::new();
    let asset = ids.generate();
    let mut scene = adapter
        .decode(&adapter.create_document(asset).unwrap())
        .unwrap();
    let entity = scene.create_entity(&mut ids, None, "Owner").unwrap();
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = definition.main_event_graph.unwrap();
    let target = blueprint_editor::graph_semantic_ref(
        asset.into_raw(),
        blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
    );
    let mut operation = request(
        &mut ids,
        target,
        "behavior.local_reference_create",
        vec![
            ("behavior.name", SemanticValue::Text("Owner".into())),
            (
                "behavior.target",
                SemanticValue::Reference(Box::new(entity_ref(asset, entity))),
            ),
            ("blueprint.position_x", SemanticValue::Number(80.)),
            ("blueprint.position_y", SemanticValue::Number(40.)),
        ],
    );
    let bytes = adapter.encode(&scene).unwrap();
    let pages = adapter
        .encode_document_pages(asset, &AssetKind::Scene, &bytes)
        .unwrap();
    let root = adapter
        .open_document_pages(asset, &AssetKind::Scene, &pages)
        .unwrap();
    let context = cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let prepare = |request: &SemanticActionRequest| {
        adapter.prepare_document_page_changes(asset, 0, &root, &pages, request, &context)
    };
    let bound = prepare(&operation).unwrap();
    assert!(!bound.splices.is_empty());
    assert!(!bound.result.diff.changes.is_empty());
    assert!(!bound.result.reverse_diff.changes.is_empty());
    let image = bound.candidate.encode();
    assert_eq!(prepare(&operation).unwrap().candidate.encode(), image);
    let saved = adapter
        .encode_document_pages(asset, &AssetKind::Scene, &image)
        .unwrap();
    let reopened = adapter
        .open_document_pages(asset, &AssetKind::Scene, &saved)
        .unwrap();
    let after = adapter.decode(&reopened.encode()).unwrap();
    let attachment = after.attachment.unwrap();
    let next = attachment.inline_definition().unwrap();
    assert_eq!(next.bindings.len(), 1);
    assert_eq!(attachment.slot.targets.len(), 1);
    let binding = next.bindings[0].id;
    assert_eq!(
        attachment.slot.targets[&binding],
        cell_3d::document::SceneBehaviorTarget::Entity { entity }
    );
    let nodes = &next.graph(graph).unwrap().nodes;
    assert_eq!(nodes.len(), 1);
    assert_eq!(
        nodes[0].property,
        blueprint_editor::NodeProperty::Binding(Some(binding))
    );
    operation.arguments.insert(
        name("behavior.target"),
        SemanticValue::Reference(Box::new(entity_ref(ids.generate(), entity))),
    );
    assert!(prepare(&operation).is_err());
    assert_eq!(root.encode(), bytes);
}

fn request(
    ids: &mut SequenceIdGenerator,
    target: SemanticRef,
    operation: &str,
    arguments: Vec<(&str, SemanticValue)>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation: name(operation),
        arguments: arguments.into_iter().map(|(k, v)| (name(k), v)).collect(),
        expected_revision: Some(0),
        dry_run: false,
    }
}
#[test]
fn targets_bind_document_and_full_component_owner_path() {
    let mut ids = SequenceIdGenerator::new(100);
    let asset = ids.generate();
    let foreign = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("test");
    let a = scene.create_entity(&mut ids, None, "A").unwrap();
    let b = scene.create_entity(&mut ids, None, "B").unwrap();
    let component = scene
        .add_component(
            &mut ids,
            a,
            SceneComponentKind::Custom {
                type_name: "test".into(),
                properties: BTreeMap::new(),
            },
        )
        .unwrap();
    let bytes = adapter.encode(&scene).unwrap();
    for target in [
        component_ref(foreign, a, component),
        component_ref(asset, b, component),
    ] {
        let action = request(
            &mut ids,
            target,
            "scene.component_property_set",
            vec![
                ("scene.property", SemanticValue::Text("value".into())),
                ("scene.value", SemanticValue::Integer(1)),
            ],
        );
        assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
    }
    let mut action = request(
        &mut ids,
        entity_ref(asset, a),
        "scene.entity_reorder",
        vec![("scene.index", SemanticValue::Integer(1))],
    );
    action.target.kind = name("scene.component");
    assert!(adapter.apply_action(asset, &bytes, 0, &action).is_err());
}

#[test]
fn effect_instantiate_creates_one_entity_with_transform_and_complete_binding() {
    let mut ids = SequenceIdGenerator::new(100);
    let scene_asset = ids.generate();
    let effect_asset: AssetId = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let scene = SceneDocument::new("test");
    let bytes = adapter.encode(&scene).unwrap();
    let action = request(
        &mut ids,
        scene_root_ref(scene_asset),
        "scene.effect_instantiate",
        vec![
            (
                "scene.effect_asset",
                SemanticValue::Text(effect_asset.to_string()),
            ),
            (
                "scene.effect_anchors",
                SemanticValue::List(vec![
                    SemanticValue::Text("root".into()),
                    SemanticValue::Text("exhaust".into()),
                ]),
            ),
            ("scene.name", SemanticValue::Text("Engine FX".into())),
        ],
    );
    let applied = adapter
        .apply_action(scene_asset, &bytes, 0, &action)
        .unwrap();
    let scene = adapter.decode(&applied.bytes).unwrap();
    assert_eq!(scene.entities.len(), 1);
    let entity = scene.entities.values().next().unwrap();
    assert_eq!(entity.name, "Engine FX");
    let effect = entity
        .components
        .iter()
        .find_map(|id| match &scene.components[id].kind {
            SceneComponentKind::Effect(effect) => Some(effect),
            _ => None,
        })
        .unwrap();
    assert_eq!(effect.effect.asset, effect_asset);
    assert_eq!(effect.anchors.len(), 2);
    assert!(effect.anchors.values().all(|anchor| {
        matches!(
            anchor.target,
            cell_3d::document::EffectTarget::Scene { entity: owner, .. }
                if owner == entity.id
        )
    }));
    assert!(!applied.diff.changes.is_empty());
    assert!(!applied.reverse_diff.changes.is_empty());
}
#[test]
fn gaussian_instantiate_is_one_reversible_semantic_change_and_roundtrips() {
    let mut ids = SequenceIdGenerator::new(500);
    let scene_asset = ids.generate();
    let gaussian = ids.generate::<AssetId>();
    let adapter = SceneProjectAdapter::new();
    let scene = SceneDocument::new("test");
    let bytes = adapter.encode(&scene).unwrap();
    let action = request(
        &mut ids,
        scene_root_ref(scene_asset),
        "scene.gaussian_instantiate",
        vec![
            ("scene.gaussian", SemanticValue::Text(gaussian.to_string())),
            ("scene.name", SemanticValue::Text("Campus Scan".into())),
        ],
    );
    let applied = adapter
        .apply_action(scene_asset, &bytes, 0, &action)
        .unwrap();
    assert!(!applied.diff.changes.is_empty());
    assert!(!applied.reverse_diff.changes.is_empty());
    let pages = adapter
        .encode_document_pages(scene_asset, &AssetKind::Scene, &bytes)
        .unwrap();
    let root = adapter
        .open_document_pages(scene_asset, &AssetKind::Scene, &pages)
        .unwrap();
    let context = cell_project::ProjectDomainPrepareContext::new(
        ids.generate(),
        scene_asset,
        ids.generate(),
        cell_project::ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let paged = adapter
        .prepare_document_page_changes(scene_asset, 0, &root, &pages, &action, &context)
        .unwrap();
    assert!(!paged.splices.is_empty());
    assert_eq!(paged.candidate.encode(), applied.bytes);
    assert_eq!(paged.result.diff, applied.diff);
    assert_eq!(paged.result.reverse_diff, applied.reverse_diff);
    let reopened = adapter.decode(&applied.bytes).unwrap();
    assert_eq!(reopened.entities.len(), 1);
    let entity = reopened.entities.values().next().unwrap();
    assert_eq!(entity.name, "Campus Scan");
    assert_eq!(entity.components.len(), 2);
    assert!(entity.components.iter().any(|id| matches!(
        reopened.components[id].kind,
        SceneComponentKind::GaussianRenderer { source } if source == gaussian
    )));
    assert_eq!(
        adapter.decode(&adapter.encode(&reopened).unwrap()).unwrap(),
        reopened
    );
    let references = adapter.referenced_assets(&applied.bytes).unwrap();
    assert!(references.iter().any(|reference| {
        reference.asset == gaussian
            && reference.expected_kind == Some(AssetKind::Custom("gaussian-splat".into()))
            && reference.pinned_revision.is_none()
    }));
}
#[test]
fn gaussian_reference_remaps_during_scene_duplicate() {
    let mut ids = SequenceIdGenerator::new(800);
    let source_scene = ids.generate::<AssetId>();
    let destination_scene = ids.generate::<AssetId>();
    let old_gaussian = ids.generate::<AssetId>();
    let new_gaussian = ids.generate::<AssetId>();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("scan");
    scene
        .instantiate_gaussian(&mut ids, None, old_gaussian, "Scan")
        .unwrap();
    let copied = adapter
        .duplicate_document_with_identities(
            source_scene,
            destination_scene,
            &adapter.encode(&scene).unwrap(),
            &cell_project::ProjectDocumentIdentityMap {
                assets: BTreeMap::from([(old_gaussian, new_gaussian)]),
                ..Default::default()
            },
        )
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();
    assert!(copied.components.values().any(|component| matches!(
        component.kind,
        SceneComponentKind::GaussianRenderer { source } if source == new_gaussian
    )));
}
#[test]
fn prefab_placement_adds_imported_animator_in_the_same_transaction() {
    let mut ids = SequenceIdGenerator::new(900);
    let scene_asset = ids.generate::<AssetId>();
    let prefab = ids.generate::<AssetId>();
    let first = ids.generate::<AssetId>();
    let second = ids.generate::<AssetId>();
    let adapter = SceneProjectAdapter::new();
    let bytes = adapter.encode(&SceneDocument::new("placement")).unwrap();
    let action = request(
        &mut ids,
        scene_root_ref(scene_asset),
        "scene.prefab_instantiate",
        vec![
            ("scene.prefab", SemanticValue::Text(prefab.to_string())),
            ("scene.name", SemanticValue::Text("Engine".into())),
            (
                "scene.clips",
                SemanticValue::List(vec![
                    SemanticValue::Text(first.to_string()),
                    SemanticValue::Text(second.to_string()),
                ]),
            ),
        ],
    );
    let applied = adapter
        .apply_action(scene_asset, &bytes, 0, &action)
        .unwrap();
    let pages = adapter
        .encode_document_pages(scene_asset, &AssetKind::Scene, &bytes)
        .unwrap();
    let original = adapter
        .open_document_pages(scene_asset, &AssetKind::Scene, &pages)
        .unwrap();
    let edit =
        crate::document_pages::prepare(&adapter, scene_asset, 0, &original, &pages, &action)
            .unwrap();
    assert_eq!(edit.candidate.encode().as_slice(), applied.bytes.as_slice());
    assert!(
        edit.candidate
            .referenced_assets()
            .iter()
            .any(|r| r.asset == prefab && r.expected_kind == Some(AssetKind::Prefab))
    );
    let placed = adapter.decode(&applied.bytes).unwrap();
    assert_eq!(placed.entities.len(), 1);
    let entity = placed.entities.values().next().unwrap();
    assert_eq!(entity.components.len(), 3);
    assert!(entity.components.iter().any(|id| matches!(
        &placed.components[id].kind,
        SceneComponentKind::Animator {
            controller: None,
            clips,
            autoplay: true,
            speed,
        } if clips == &vec![first, second] && *speed == 1.0
    )));
    assert!(!applied.diff.changes.is_empty());
    assert!(!applied.reverse_diff.changes.is_empty());
}
#[test]
fn order_material_and_colliding_custom_names_are_observable() {
    let mut ids = SequenceIdGenerator::new(100);
    let asset = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("test");
    let a = scene.create_entity(&mut ids, None, "A").unwrap();
    scene.create_entity(&mut ids, None, "B").unwrap();
    let model = ids.generate();
    let old_material: AssetId = ids.generate();
    let material: AssetId = ids.generate();
    let component = scene
        .add_component(
            &mut ids,
            a,
            SceneComponentKind::MeshRenderer {
                model,

                material_bindings: vec![cell_3d::document::MeshMaterialBinding {
                    model,
                    slot: cell_3d::asset::LocalId::new("body").unwrap(),
                    material: Some(cell_3d::asset::AssetRef {
                        asset: old_material,
                        revision: None,
                    }),
                }],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    let bytes = adapter.encode(&scene).unwrap();
    let order = request(
        &mut ids,
        entity_ref(asset, a),
        "scene.entity_reorder",
        vec![("scene.index", SemanticValue::Integer(1))],
    );
    let material = request(
        &mut ids,
        component_ref(asset, a, component),
        "scene.material_binding_set",
        vec![
            ("scene.model", SemanticValue::Text(model.to_string())),
            ("scene.slot", SemanticValue::Text("body".into())),
            ("scene.binding_mode", SemanticValue::Text("material".into())),
            ("scene.material", SemanticValue::Text(material.to_string())),
        ],
    );
    for action in [order, material] {
        let applied = adapter.apply_action(asset, &bytes, 0, &action).unwrap();
        assert_ne!(applied.bytes, bytes);
        assert!(!applied.diff.changes.is_empty());
        assert!(!applied.reverse_diff.changes.is_empty());
    }
    let custom = scene
        .add_component(
            &mut ids,
            a,
            SceneComponentKind::Custom {
                type_name: "test".into(),
                properties: BTreeMap::from([
                    ("x-y".into(), SceneValue::Integer(1)),
                    ("x_y".into(), SceneValue::Integer(2)),
                ]),
            },
        )
        .unwrap();
    let before = adapter.snapshot(asset, 0, &scene).unwrap();
    if let SceneComponentKind::Custom { properties, .. } =
        &mut scene.components.get_mut(&custom).unwrap().kind
    {
        properties.insert("x-y".into(), SceneValue::Integer(3));
    }
    assert!(
        !cell_semantics::diff_complete_snapshots(
            &before,
            &adapter.snapshot(asset, 1, &scene).unwrap()
        )
        .unwrap()
        .changes
        .is_empty()
    );
}
#[test]
fn inconsistent_parent_and_component_links_fail_without_mutation() {
    let mut ids = SequenceIdGenerator::new(100);
    let mut scene = SceneDocument::new("test");
    let a = scene.create_entity(&mut ids, None, "A").unwrap();
    scene.entities.get_mut(&a).unwrap().parent = Some(ids.generate());
    let invalid = scene.clone();
    assert!(scene.validate().is_err());
    assert!(scene.reorder(a, 0).is_err());
    assert_eq!(scene, invalid);
    assert!(
        SceneProjectAdapter::new()
            .decode(&serde_json::to_vec(&scene).unwrap())
            .is_err()
    );
    scene.entities.get_mut(&a).unwrap().parent = None;
    let component = scene.entities[&a].components[0];
    scene
        .entities
        .get_mut(&a)
        .unwrap()
        .components
        .push(component);
    assert!(scene.validate().is_err());
    scene.entities.get_mut(&a).unwrap().components.pop();
    scene.components.get_mut(&component).unwrap().id = ids.generate();
    assert!(scene.validate().is_err());
}

#[test]
fn ui_surface_and_audio_source_references_remap_during_scene_duplicate() {
    let mut ids = SequenceIdGenerator::new(850);
    let source_scene = ids.generate::<AssetId>();
    let destination_scene = ids.generate::<AssetId>();
    let old_ui = ids.generate::<AssetId>();
    let new_ui = ids.generate::<AssetId>();
    let old_audio = ids.generate::<AssetId>();
    let new_audio = ids.generate::<AssetId>();
    let source_node = ids.generate();
    let adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("media");
    let entity = scene.create_entity(&mut ids, None, "PanelAndSpeaker").unwrap();
    let mut ui_surface = cell_3d::ui_surface::UiSurface::default();
    ui_surface.source = Some(cell_3d::asset::AssetRef {
        asset: old_ui,
        revision: None,
    });
    ui_surface.node = Some(source_node);
    scene
        .add_component(&mut ids, entity, SceneComponentKind::UiSurface(ui_surface))
        .unwrap();
    let mut audio_source = cell_3d::audio::AudioSource::default();
    audio_source.clip = Some(cell_3d::asset::AssetRef {
        asset: old_audio,
        revision: None,
    });
    scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::AudioSource(audio_source),
        )
        .unwrap();

    let copied = adapter
        .duplicate_document_with_identities(
            source_scene,
            destination_scene,
            &adapter.encode(&scene).unwrap(),
            &cell_project::ProjectDocumentIdentityMap {
                assets: BTreeMap::from([(old_ui, new_ui), (old_audio, new_audio)]),
                ..Default::default()
            },
        )
        .unwrap();
    let copied = adapter.decode(&copied).unwrap();

    let mut expected_ui = cell_3d::ui_surface::UiSurface::default();
    expected_ui.source = Some(cell_3d::asset::AssetRef {
        asset: new_ui,
        revision: None,
    });
    expected_ui.node = Some(source_node);
    expected_ui.remap_copied_node(new_ui);

    assert!(copied.components.values().any(|component| matches!(
        &component.kind,
        SceneComponentKind::UiSurface(surface)
            if surface.source == expected_ui.source && surface.node == expected_ui.node
    )));
    assert!(copied.components.values().any(|component| matches!(
        &component.kind,
        SceneComponentKind::AudioSource(source)
            if source.clip == Some(cell_3d::asset::AssetRef { asset: new_audio, revision: None })
    )));
}
