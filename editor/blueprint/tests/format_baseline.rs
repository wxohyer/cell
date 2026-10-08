use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use serde_json::Value;

#[test]
fn program_and_library_require_exact_schema_two_and_explicit_baseline_identity() {
    let mut ids = SequenceIdGenerator::new(4_980_000);
    let asset = ids.generate();
    let program = BlueprintProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    let library = BlueprintLibraryProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    for bytes in [&program, &library] {
        let original: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(original["format_generation"], "cell-baseline-1");
        assert_eq!(original["schema_version"], 2);
        let accepted = |candidate: &Value| {
            let raw = serde_json::to_vec(candidate).unwrap();
            if original["schema_id"] == "cell.blueprint_program" {
                decode_program(&raw).is_ok()
            } else {
                library_document::decode_library(&raw).is_ok()
            }
        };
        assert!(accepted(&original));
        for field in ["format_generation", "schema_id", "schema_version"] {
            let mut missing = original.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(!accepted(&missing), "missing {field}");
        }
        for (field, bad) in [
            ("format_generation", serde_json::json!("old")),
            ("schema_id", serde_json::json!("cell.ui")),
            ("schema_version", serde_json::json!(3)),
        ] {
            let mut invalid = original.clone();
            invalid[field] = bad;
            assert!(!accepted(&invalid), "invalid {field}");
        }
        for version in [0, 1, 3, u32::MAX] {
            let mut invalid = original.clone();
            invalid["schema_version"] = version.into();
            assert!(!accepted(&invalid), "unsupported version {version}");
            if original["schema_id"] == "cell.blueprint_program" {
                let mut document = decode_program(bytes).unwrap();
                document.schema_version = version;
                assert!(encode_program(&document).is_err());
            } else {
                let mut document = library_document::decode_library(bytes).unwrap();
                document.schema_version = version;
                assert!(library_document::encode_library(&document).is_err());
            }
        }
        let mut unknown = original.clone();
        unknown["schema_epoch"] = serde_json::json!(2);
        assert!(!accepted(&unknown));
        if original["schema_id"] == "cell.blueprint_program" {
            let document = decode_program(bytes).unwrap();
            assert_eq!(encode_program(&document).unwrap(), *bytes);
        } else {
            let document = library_document::decode_library(bytes).unwrap();
            assert_eq!(library_document::encode_library(&document).unwrap(), *bytes);
        }
        let mut old = original.clone();
        old["schema_version"] = 1.into();
        old.as_object_mut().unwrap().remove("format_generation");
        old.as_object_mut().unwrap().remove("schema_id");
        assert_eq!(old["schema_version"], 1);
        assert!(!accepted(&old));
    }
    assert!(decode_program(&library).is_err());
    assert!(library_document::decode_library(&program).is_err());
}

#[test]
fn explicit_schema_one_migration_preserves_source_and_returns_current_program_and_library() {
    let mut ids = SequenceIdGenerator::new(4_984_000);
    let asset = ids.generate();
    let program = BlueprintProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    let mut program = decode_program(&program).unwrap();
    for graph in &mut program.attachment.inline_definition_mut().unwrap().graphs {
        for node in &graph.data.nodes {
            graph
                .data
                .presentation
                .nodes
                .entry(node.id)
                .or_insert_with(|| NodePresentation::for_node(node, [17., 29.]));
        }
    }
    let program = encode_program(&program).unwrap();
    let library = BlueprintLibraryProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    let mut library = library_document::decode_library(&library).unwrap();
    let mut editor = BlueprintEditor::new();
    editor.add_node(NodeTemplate::Float, math::Vec2::new(17., 29.));
    library.definition.graphs.push(GraphDefinition {
        id: ids.generate(),
        name: "Migration fixture".into(),
        locals: vec![],
        data: editor.to_graph_data().unwrap(),
    });
    let library = library_document::encode_library(&library).unwrap();
    for current in [&program, &library] {
        let mut old: Value = serde_json::from_slice(current).unwrap();
        old["schema_version"] = 1.into();
        let definition = if old["schema_id"] == "cell.blueprint_program" {
            &mut old["attachment"]["source"]["definition"]
        } else {
            &mut old["definition"]
        };
        for graph in definition["graphs"].as_array_mut().unwrap() {
            let data = graph["data"].as_object_mut().unwrap();
            let presentation = data.remove("presentation").unwrap_or_default();
            for node in data["nodes"].as_array_mut().unwrap() {
                let id = node["id"].as_str().unwrap().to_owned();
                let layout = &presentation["nodes"][id];
                node["position"] = layout["position"].clone();
                node["size"] = layout["size"].clone();
            }
        }
        let original = serde_json::to_vec(&old).unwrap();
        let backup = original.clone();
        let candidate = presentation_migration::migrate_node_presentation(&original).unwrap();
        assert_eq!(original, backup);
        assert_eq!(
            serde_json::from_slice::<Value>(
                &presentation_migration::migrate_node_presentation(current).unwrap()
            )
            .unwrap(),
            serde_json::from_slice::<Value>(current).unwrap()
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&candidate).unwrap()["schema_version"],
            2
        );
        if old["schema_id"] == "cell.blueprint_program" {
            assert!(decode_program(&original).is_err());
            assert_eq!(
                decode_program(&candidate).unwrap(),
                decode_program(current).unwrap()
            );
        } else {
            assert!(library_document::decode_library(&original).is_err());
            assert_eq!(
                library_document::decode_library(&candidate).unwrap(),
                library_document::decode_library(current).unwrap()
            );
        }
    }
}

#[test]
fn explicit_schema_one_migration_advances_scene_and_both_prefab_envelopes() {
    for (old, current) in [
        (
            include_str!("../../../three_d/tests/fixtures/scene-v1.json"),
            include_str!("../../../three_d/tests/fixtures/scene-v2.json"),
        ),
        (
            include_str!("../../../three_d/tests/fixtures/prefab-v1.json"),
            include_str!("../../../three_d/tests/fixtures/prefab-v2.json"),
        ),
    ] {
        let original = old.as_bytes().to_vec();
        let backup = original.clone();
        let candidate = presentation_migration::migrate_node_presentation(&original).unwrap();
        assert_eq!(original, backup);
        assert_eq!(
            serde_json::from_slice::<Value>(&candidate).unwrap(),
            serde_json::from_str::<Value>(current).unwrap()
        );
    }
}

#[test]
fn new_program_owns_one_event_canvas_and_copy_remaps_it_without_touching_source() {
    let mut ids = SequenceIdGenerator::new(4_981_000);
    let asset = ids.generate();
    let destination = ids.generate();
    let adapter = BlueprintProjectAdapter::new();
    let bytes = adapter.create_document(asset).unwrap();
    assert_eq!(bytes, adapter.create_document(asset).unwrap());
    let source = decode_program(&bytes).unwrap();
    let definition = source.attachment.inline_definition().unwrap();
    assert_eq!(definition.main_event_graph, Some(source.main_graph));
    assert_eq!(definition.handlers.len(), 1);
    assert_eq!(definition.handlers[0].host_event, "blueprint.ready");
    let copied = adapter
        .duplicate_document_with_identities(
            asset,
            destination,
            &bytes,
            &ProjectDocumentIdentityMap::default(),
        )
        .unwrap();
    let target = decode_program(&copied).unwrap();
    assert_ne!(source.main_graph, target.main_graph);
    assert_ne!(source.attachment.slot_id, target.attachment.slot_id);
    assert_eq!(source, decode_program(&bytes).unwrap());
    assert_eq!(
        target,
        decode_program(&encode_program(&target).unwrap()).unwrap()
    );
    let (scope, _) = adapter.decode_graph(&copied, None).unwrap();
    assert_eq!(
        scope,
        GraphTarget::Definition {
            definition: target.attachment.definition_id(),
            graph: target.main_graph
        }
    );
    assert!(
        adapter
            .decode_graph(
                &copied,
                Some(GraphTarget::Definition {
                    definition: source.attachment.definition_id(),
                    graph: source.main_graph
                })
            )
            .is_err()
    );
}

#[test]
fn program_cannot_revive_events_without_a_main_canvas() {
    let asset = SequenceIdGenerator::new(4_982_000).generate();
    let mut doc = decode_program(
        &BlueprintProjectAdapter::new()
            .create_document(asset)
            .unwrap(),
    )
    .unwrap();
    doc.attachment
        .inline_definition_mut()
        .unwrap()
        .main_event_graph = None;
    assert!(encode_program(&doc).is_err());
}

#[test]
fn deleting_default_ready_entry_atomically_clears_handlers_retains_declaration_and_emits_complete_diff()
 {
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    let mut ids = SequenceIdGenerator::new(4_983_000);
    let asset = ids.generate();
    let adapter = BlueprintProjectAdapter::new();
    let source = adapter.create_document(asset).unwrap();
    let original = decode_program(&source).unwrap();
    let def = original.attachment.inline_definition().unwrap();
    let entry = def.handlers[0].entry;
    let handler = def.handlers[0].id;
    let event = def.events[0].clone();
    let graph = GraphTarget::Definition {
        definition: def.id,
        graph: original.main_graph,
    };
    for batch in [false, true] {
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: if batch {
                graph_semantic_ref(asset.into_raw(), graph)
            } else {
                node_semantic_ref(asset.into_raw(), graph, entry)
            },
            operation: if batch {
                "blueprint.nodes_delete"
            } else {
                "blueprint.node_delete"
            }
            .parse()
            .unwrap(),
            arguments: if batch {
                std::collections::BTreeMap::from([(
                    "blueprint.nodes".parse().unwrap(),
                    SemanticValue::List(vec![SemanticValue::Reference(Box::new(
                        node_semantic_ref(asset.into_raw(), graph, entry),
                    ))]),
                )])
            } else {
                Default::default()
            },
            expected_revision: Some(0),
            dry_run: false,
        };
        let result = adapter.apply_action(asset, &source, 0, &request).unwrap();
        let current = decode_program(&result.bytes).unwrap();
        let body = current.attachment.inline_definition().unwrap();
        assert!(body.graph(current.main_graph).unwrap().nodes.is_empty());
        assert!(body.handlers.is_empty());
        assert_eq!(body.events[0].id, event.id);
        assert_eq!(body.events[0].parameters, event.parameters);
        assert_eq!(body.events[0].host_event, event.host_event);
        assert_eq!(body.events[0].entry, None);
        let before = attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            0,
            Some(&original.attachment),
            None,
            &StandaloneBehaviorHost,
        )
        .unwrap();
        let after = attachment_authoring::shared_attachment_snapshot(
            asset.into_raw(),
            1,
            Some(&current.attachment),
            None,
            &StandaloneBehaviorHost,
        )
        .unwrap();
        assert_eq!(
            result.diff,
            cell_semantics::diff_complete_snapshots(&before, &after).unwrap()
        );
        assert_eq!(
            result.reverse_diff,
            cell_semantics::diff_complete_snapshots(&after, &before).unwrap()
        );
        assert!(result.diff.changes.iter().any(|change|matches!(change,cell_semantics::SemanticChange::NodeRemoved{target} if *target==behavior::member_ref(asset.into_raw(),def.id,"handlers",handler))));
        let bind = SemanticActionRequest {
            request_id: ids.generate(),
            target: behavior::behavior_owner_ref(asset.into_raw()),
            operation: "behavior.event_handler_ensure".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([(
                "behavior.host_event".parse().unwrap(),
                SemanticValue::Text("blueprint.ready".into()),
            )]),
            expected_revision: Some(1),
            dry_run: false,
        };
        let recreated = adapter
            .apply_action(asset, &result.bytes, 1, &bind)
            .unwrap();
        let recreated = decode_program(&recreated.bytes).unwrap();
        let body = recreated.attachment.inline_definition().unwrap();
        assert_ne!(body.handlers[0].id, handler);
        assert_ne!(body.handlers[0].entry, entry);
        assert!(body.events.iter().any(|e| e.id == event.id));
    }
}
