use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use serde_json::Value;

#[test]
fn program_and_library_require_exact_baseline_identity_even_when_old_version_is_one() {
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
        assert_eq!(original["schema_version"], 1);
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
            ("schema_version", serde_json::json!(2)),
        ] {
            let mut invalid = original.clone();
            invalid[field] = bad;
            assert!(!accepted(&invalid), "invalid {field}");
        }
        let mut old = original.clone();
        old.as_object_mut().unwrap().remove("format_generation");
        old.as_object_mut().unwrap().remove("schema_id");
        assert_eq!(old["schema_version"], 1);
        assert!(!accepted(&old));
    }
    assert!(decode_program(&library).is_err());
    assert!(library_document::decode_library(&program).is_err());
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
