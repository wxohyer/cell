//! Business capture changes one actual author node through the common Command.
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::{author_commands::BlueprintAuthorPlan, function_library::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use cell_project::{
    ProjectDocumentIdentityMap, ProjectDomainAdapter, ProjectDomainPrepareContext,
    ProjectEditCursor,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn name(x: &str) -> SemanticName {
    x.parse().unwrap()
}
fn entry(task: bool, errors: bool) -> LibraryCatalogEntry {
    let mut spec: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    spec.id = "test.error_author".into();
    let callable = &mut spec.functions[0];
    callable.id = "work".into();
    callable.call_kind = if task {
        CallableKind::Task
    } else {
        CallableKind::Function
    };
    callable.inputs = vec![CallablePortSpec {
        key: "value".into(),
        name: "value".into(),
        value_type: ScalarType::Number,
        default: Some(AuthorValue::Number(0.5)),
        constraints: ScalarConstraints::None,
    }];
    callable.parameters = vec![];
    callable.outputs = vec![CallablePortSpec {
        key: "result".into(),
        name: "result".into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    }];
    callable.errors = if errors {
        vec![CallableErrorSpec {
            code: "test.error_author.range".into(),
            name: "Range".into(),
            description: "declared business error".into(),
            retryable: false,
        }]
    } else {
        vec![]
    };
    spec.validate(Default::default()).unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: spec.identity(),
            function_id: "work".into(),
            contract_version: spec.functions[0].version.clone(),
            contract_digest: cell_blueprint_function::contract_digest(&spec, "work").unwrap(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "m6a-author-test".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    LibraryCatalogEntry {
        library: Arc::new(spec),
        reference,
        package_source: None,
    }
}
fn sync_entry() -> LibraryCatalogEntry {
    let mut entry = entry(false, true);
    entry.reference.implementation = ImplementationRef::Wasm {
        package_digest: format!("sha256:{}", "b".repeat(64)),
        module_digest: format!("sha256:{}", "c".repeat(64)),
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
        entry_key: 0,
    };
    entry
}
fn request(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    kind: BlueprintEditKind,
) -> SemanticActionRequest {
    let d = decode_program(bytes).unwrap();
    let def = d.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: def.id,
        graph: d.main_graph,
    };
    let p = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        graph,
        &BlueprintEditor::from_graph_data(def.graph(d.main_graph).unwrap()).unwrap(),
        kind,
    )
    .unwrap()
    .unwrap();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: p.target,
        operation: name(p.operation),
        arguments: p.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn call(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
fn print(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::PrintString)
        .unwrap()
}
fn fresh(task: bool, errors: bool) -> (db::AssetId, Vec<u8>) {
    fresh_entry(entry(task, errors))
}
fn context(asset: db::AssetId, revision: u64) -> ProjectDomainPrepareContext {
    let mut ids = SequenceIdGenerator::new(601_100_000);
    ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        SystemIdGenerator.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: revision,
        },
    )
}
fn apply_with_new_ids(
    adapter: &BlueprintProjectAdapter,
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Vec<u8> {
    let state = adapter.open_working_state(asset, bytes).unwrap().unwrap();
    let prepared = state
        .prepare_action_with_context(asset, revision, request, Some(&context(asset, revision)))
        .unwrap()
        .unwrap();
    state.transition(&prepared.delta, false).unwrap().encode()
}
fn fresh_entry(entry: LibraryCatalogEntry) -> (db::AssetId, Vec<u8>) {
    let asset = SequenceIdGenerator::new(601_000_000).generate();
    let a = format_environment::prepared_adapter();
    let bytes = a.create_document(asset).unwrap();
    let r = request(
        asset,
        &bytes,
        0,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(300., 40.),
        },
    );
    let bytes = a.apply_action(asset, &bytes, 0, &r).unwrap().bytes;
    let r = request(
        asset,
        &bytes,
        1,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: math::Vec2::new(700., 40.),
        },
    );
    let bytes = apply_with_new_ids(&a, asset, &bytes, 1, &r);
    (asset, bytes)
}
fn mode_request(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    mode: LibraryErrorMode,
) -> SemanticActionRequest {
    request(
        asset,
        bytes,
        revision,
        BlueprintEditKind::SetLibraryErrorMode {
            node: call(&decode_program(bytes).unwrap()).id,
            mode,
        },
    )
}
fn mode(bytes: &[u8]) -> LibraryErrorMode {
    let doc = decode_program(bytes).unwrap();
    let NodeProperty::LibraryCall(c) = &call(&doc).property else {
        panic!()
    };
    c.error_mode
}
fn pin(node: &NodeData, key: &str) -> BlueprintPinId {
    let i = node
        .dynamic_pins
        .iter()
        .position(|p| p.id.as_ref() == key)
        .unwrap();
    node.pins[i]
}
fn print_pin(node: &NodeData, flow: bool) -> BlueprintPinId {
    (0..node.pin_count())
        .find_map(|i| {
            let p = node.pin(i).unwrap();
            (p.direction == PinDirection::Input
                && p.data_type == if flow { PinType::Flow } else { PinType::String })
            .then_some(node.pins[i])
        })
        .unwrap()
}
fn same_original_pins(before: &NodeData, after: &NodeData) {
    for (p, id) in before.dynamic_pins.iter().zip(&before.pins) {
        let index = after
            .dynamic_pins
            .iter()
            .position(|q| (p.direction, &p.id, p.port) == (q.direction, &q.id, q.port))
            .unwrap();
        assert_eq!(*id, after.pins[index]);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn mode_plan_query_noop_and_invalid_targets_keep_the_original_authority() {
    let frozen: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/library-error-mode-typed.json")).unwrap();
    let frozen_library: LibrarySpec = serde_json::from_value(frozen["library"].clone()).unwrap();
    let frozen_reference: ExactCallableRef =
        serde_json::from_value(frozen["reference"].clone()).unwrap();
    assert_eq!(
        cell_blueprint_function::contract_digest(
            &frozen_library,
            &frozen_reference.identity.function_id
        )
        .unwrap(),
        frozen_reference.identity.contract_digest,
        "all embedded-host fixtures retain the actual frozen callable contract"
    );
    let (asset, bytes) = fresh(true, true);
    let a = format_environment::prepared_adapter();
    let doc = decode_program(&bytes).unwrap();
    let node = call(&doc);
    let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    assert_eq!(r.operation.as_str(), "blueprint.library_error_mode");
    assert_eq!(
        r.arguments,
        BTreeMap::from([(
            name("blueprint.error_mode"),
            SemanticValue::Text("capture_business".into())
        )])
    );
    assert_eq!(
        r.target,
        node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: doc.attachment.inline_definition().unwrap().id,
                graph: doc.main_graph
            },
            node.id
        )
    );
    let project = SequenceIdGenerator::new(601_100_000).generate();
    let q = a
        .query_snapshot_with_project(project, asset, &bytes, 2)
        .unwrap();
    let projected = q.nodes.iter().find(|n| n.reference == r.target).unwrap();
    assert_eq!(
        projected.properties[&name("blueprint.library_error_mode")].value,
        SemanticValue::Text("propagate".into())
    );
    assert!(
        projected
            .affordances
            .iter()
            .any(|op| op.operation == r.operation)
    );
    let noop = a
        .apply_action(
            asset,
            &bytes,
            2,
            &mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate),
        )
        .unwrap();
    assert_eq!(noop.bytes, bytes);
    assert!(noop.diff.changes.is_empty());
    let working = a.open_working_state(asset, &bytes).unwrap().unwrap();
    let same_request = mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate);
    let same = working
        .prepare_action(asset, 2, &same_request)
        .unwrap()
        .unwrap();
    assert!(
        working
            .is_noop_action(asset, 2, &same_request, &same)
            .unwrap()
    );
    let mut other_request = same_request.clone();
    other_request.request_id = SequenceIdGenerator::new(601_900_001).generate();
    assert!(
        !working
            .is_noop_action(asset, 2, &other_request, &same)
            .unwrap(),
        "the ephemeral proof is bound to the exact request identity"
    );
    let mut hidden_change = working
        .prepare_action_with_context(asset, 2, &r, Some(&context(asset, 2)))
        .unwrap()
        .unwrap();
    hidden_change.diff.changes.clear();
    hidden_change.reverse_diff.changes.clear();
    assert!(
        !working
            .is_noop_action(asset, 2, &r, &hidden_change)
            .unwrap(),
        "empty Diff cannot classify a real signature change as no-op"
    );
    assert!(
        !working
            .is_noop_action(asset, 2, &same_request, &hidden_change)
            .unwrap(),
        "a prepared delta must match the exact authorized request"
    );
    let mut bad = r.clone();
    bad.expected_revision = Some(1);
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    let mut bad = r.clone();
    bad.target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: doc.attachment.inline_definition().unwrap().id,
            graph: SequenceIdGenerator::new(601_200_000).generate(),
        },
        node.id,
    );
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    let mut bad = r;
    bad.arguments.insert(
        name("blueprint.error_mode"),
        SemanticValue::Text("capture_all".into()),
    );
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    for (task, errors) in [(false, true), (true, false)] {
        let (asset, bytes) = fresh(task, errors);
        let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        assert!(a.apply_action(asset, &bytes, 2, &r).is_err());
        let same = mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate);
        assert!(a.apply_action(asset, &bytes, 2, &same).is_err());
        assert!(
            a.open_working_state(asset, &bytes)
                .unwrap()
                .unwrap()
                .prepare_action(asset, 2, &same)
                .is_err(),
            "no-op proof cannot bypass actual callable eligibility"
        );
        let d = decode_program(&bytes).unwrap();
        assert_eq!(mode(&bytes), LibraryErrorMode::Propagate);
        assert!(!error_mode_eligible(
            d.attachment.inline_definition().unwrap(),
            call(&d)
        ));
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_sparse_delta_retains_original_pins_and_exact_undo_redo_images() {
    let (asset, bytes) = fresh(true, true);
    let a = format_environment::prepared_adapter();
    let before = decode_program(&bytes).unwrap();
    let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
    let delta = state
        .prepare_action_with_context(asset, 2, &r, Some(&context(asset, 2)))
        .unwrap()
        .expect("signature-only edit has one sparse node delta");
    assert_eq!(
        state.encode(),
        bytes,
        "preparation/cancellation cannot mutate author state"
    );
    let captured = state.transition(&delta.delta, false).unwrap();
    let encoded = captured.encode();
    let next = decode_program(&encoded).unwrap();
    same_original_pins(call(&before), call(&next));
    assert_eq!(call(&next).pins.len(), call(&before).pins.len() + 4);
    for key in ["code", "message", "field"] {
        let id = library_error_port_id(key).unwrap();
        assert!(call(&next).dynamic_pins.iter().any(|p| p.port == Some(id)
            && p.id.as_ref() == id.to_string()
            && p.data_type == PinType::String
            && p.direction == PinDirection::Output));
    }
    assert!(
        call(&next)
            .dynamic_pins
            .iter()
            .any(|p| p.id.as_ref() == "failed" && p.port.is_none() && p.data_type == PinType::Flow)
    );
    assert!(
        captured.encoded_size_upper_bound() >= encoded.len(),
        "shape-changing delta must charge pretty JSON growth"
    );
    assert_eq!(
        captured.transition(&delta.delta, true).unwrap().encode(),
        bytes
    );
    assert_eq!(
        captured
            .transition(&delta.delta, true)
            .unwrap()
            .transition(&delta.delta, false)
            .unwrap()
            .encode(),
        encoded
    );
    // The full attachment reducer provides an independent signature oracle.
    // Only the confirmed Program path above can allocate persistent Pin IDs.
    let mut full_doc = before.clone();
    full_doc.attachment = attachment_authoring::apply_attachment_request(
        asset.into_raw(),
        2,
        Some(&before.attachment),
        &r,
        None,
        &StandaloneBehaviorHost,
    )
    .unwrap()
    .attachment
    .unwrap();
    let full_doc = decode_program(&encode_program(&full_doc).unwrap()).unwrap();
    assert_eq!(call(&full_doc).property, call(&next).property);
    assert_eq!(call(&full_doc).dynamic_pins, call(&next).dynamic_pins);
    same_original_pins(call(&before), call(&full_doc));
    let off = mode_request(asset, &encoded, 3, LibraryErrorMode::Propagate);
    let off_delta = captured.prepare_action(asset, 3, &off).unwrap().unwrap();
    let off_state = captured.transition(&off_delta.delta, false).unwrap();
    let full_off = a.apply_action(asset, &encoded, 3, &off).unwrap();
    assert_eq!(off_state.encode(), full_off.bytes);
    assert_eq!(
        call(&decode_program(&off_state.encode()).unwrap()).pins,
        call(&before).pins
    );
    let reopened = a.open_working_state(asset, &encoded).unwrap().unwrap();
    assert_eq!(reopened.encode(), encoded);
    assert_eq!(encode_program(&next).unwrap(), encoded);
    let mut forged = delta.delta.clone();
    let pin = forged.pointer_mut("/pin_shape/after/node/pins/0").unwrap();
    *pin = serde_json::to_value(print(&before).pins[0]).unwrap();
    assert!(state.transition(&forged, false).is_err());
    assert_eq!(state.encode(), bytes);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn every_connected_capture_output_refuses_disable_without_losing_a_wire_or_value() {
    for key in ["failed", "code", "message", "field"] {
        let (asset, bytes) = fresh(true, true);
        let a = format_environment::prepared_adapter();
        let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        let bytes = apply_with_new_ids(&a, asset, &bytes, 2, &r);
        let doc = decode_program(&bytes).unwrap();
        let output = if key == "failed" {
            "failed".into()
        } else {
            library_error_port_id(key).unwrap().to_string()
        };
        let r = request(
            asset,
            &bytes,
            3,
            BlueprintEditKind::Connect {
                from_node: call(&doc).id,
                from_pin: pin(call(&doc), &output),
                to_node: print(&doc).id,
                to_pin: print_pin(print(&doc), key == "failed"),
            },
        );
        let bytes = a.apply_action(asset, &bytes, 3, &r).unwrap().bytes;
        let r = mode_request(asset, &bytes, 4, LibraryErrorMode::Propagate);
        let error = a.apply_action(asset, &bytes, 4, &r).err().unwrap();
        assert!(error.to_string().contains("NeedsRebind"));
        let working = a.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(
            working
                .prepare_action(asset, 4, &r)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        assert_eq!(working.encode(), bytes);
        let mut doc = decode_program(&bytes).unwrap();
        let node = call(&doc).id;
        let before = doc.attachment.inline_definition().unwrap().clone();
        let BehaviorSource::Inline { definition } = &mut doc.attachment.source else {
            panic!()
        };
        assert!(
            set_error_mode(
                definition,
                doc.main_graph,
                node,
                LibraryErrorMode::Propagate
            )
            .is_err()
        );
        assert_eq!(definition.as_ref(), &before);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn captured_fragment_and_whole_document_copy_keep_reserved_port_contracts() {
    let (asset, bytes) = fresh(true, true);
    let a = format_environment::prepared_adapter();
    let enable = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    let bytes = apply_with_new_ids(&a, asset, &bytes, 2, &enable);
    let d = decode_program(&bytes).unwrap();
    let original = call(&d).clone();
    let fragment = copy_blueprint_fragment_for_definition(
        d.attachment.inline_definition().unwrap(),
        d.main_graph,
        &[original.id],
    )
    .unwrap();
    let paste = request(
        asset,
        &bytes,
        3,
        BlueprintEditKind::Paste {
            payload: fragment,
            offset: math::Vec2::new(30., 40.),
        },
    );
    let pasted = a.apply_action(asset, &bytes, 3, &paste).unwrap();
    let pasted = decode_program(&pasted.bytes).unwrap();
    let copied = pasted.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall && node.id != original.id)
        .unwrap();
    assert_ne!(copied.id, original.id);
    assert!(copied.pins.iter().all(|p| !original.pins.contains(p)));
    assert_eq!(copied.dynamic_pins, original.dynamic_pins);
    let NodeProperty::LibraryCall(c) = &copied.property else {
        panic!()
    };
    assert_eq!(c.error_mode, LibraryErrorMode::CaptureBusiness);
    let destination = SequenceIdGenerator::new(601_300_000).generate();
    let duplicate = a
        .duplicate_document_with_identities(
            asset,
            destination,
            &bytes,
            &ProjectDocumentIdentityMap {
                destination_project: None,
                assets: BTreeMap::from([(asset, destination)]),
                revisions: BTreeMap::new(),
            },
        )
        .unwrap();
    let duplicate = decode_program(&duplicate).unwrap();
    let copy = call(&duplicate);
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.dynamic_pins, original.dynamic_pins);
    let NodeProperty::LibraryCall(c) = &copy.property else {
        panic!()
    };
    assert_eq!(c.error_mode, LibraryErrorMode::CaptureBusiness);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn m6d_sync_capture_command_retains_pins_and_sparse_undo_redo_reopen() {
    let (asset, bytes) = fresh_entry(sync_entry());
    let adapter = format_environment::prepared_adapter();
    let before = decode_program(&bytes).unwrap();
    let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let request = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    let delta = state
        .prepare_action_with_context(asset, 2, &request, Some(&context(asset, 2)))
        .unwrap()
        .unwrap();
    assert_eq!(
        state.encode(),
        bytes,
        "cancelled preparation changes no author state"
    );
    let captured = state.transition(&delta.delta, false).unwrap();
    let encoded = captured.encode();
    let next = decode_program(&encoded).unwrap();
    same_original_pins(call(&before), call(&next));
    assert_eq!(call(&next).pins.len(), call(&before).pins.len() + 6);
    for key in ["exec", "then", "failed"] {
        assert!(
            call(&next)
                .dynamic_pins
                .iter()
                .any(|pin| pin.id.as_ref() == key && pin.data_type == PinType::Flow)
        );
    }
    assert_eq!(
        captured.transition(&delta.delta, true).unwrap().encode(),
        bytes
    );
    assert_eq!(
        captured
            .transition(&delta.delta, true)
            .unwrap()
            .transition(&delta.delta, false)
            .unwrap()
            .encode(),
        encoded
    );
    let reopened = adapter
        .open_working_state(asset, &encoded)
        .unwrap()
        .unwrap();
    assert_eq!(reopened.encode(), encoded);
    let same = mode_request(asset, &encoded, 3, LibraryErrorMode::CaptureBusiness);
    let noop = reopened.prepare_action(asset, 3, &same).unwrap().unwrap();
    assert!(reopened.is_noop_action(asset, 3, &same, &noop).unwrap());
    let off = mode_request(asset, &encoded, 3, LibraryErrorMode::Propagate);
    let plain = adapter.apply_action(asset, &encoded, 3, &off).unwrap();
    assert_eq!(
        call(&decode_program(&plain.bytes).unwrap()).pins,
        call(&before).pins
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn m6d_sync_capture_disable_refuses_all_removed_flow_and_error_wires_atomically() {
    for key in ["then", "failed", "code", "message", "field"] {
        let (asset, bytes) = fresh_entry(sync_entry());
        let adapter = format_environment::prepared_adapter();
        let enable = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        let bytes = apply_with_new_ids(&adapter, asset, &bytes, 2, &enable);
        let doc = decode_program(&bytes).unwrap();
        let flow = matches!(key, "then" | "failed");
        let output = if flow {
            key.to_owned()
        } else {
            library_error_port_id(key).unwrap().to_string()
        };
        let connect = request(
            asset,
            &bytes,
            3,
            BlueprintEditKind::Connect {
                from_node: call(&doc).id,
                from_pin: pin(call(&doc), &output),
                to_node: print(&doc).id,
                to_pin: print_pin(print(&doc), flow),
            },
        );
        let bytes = adapter
            .apply_action(asset, &bytes, 3, &connect)
            .unwrap()
            .bytes;
        let off = mode_request(asset, &bytes, 4, LibraryErrorMode::Propagate);
        assert!(
            adapter
                .apply_action(asset, &bytes, 4, &off)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(
            state
                .prepare_action(asset, 4, &off)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        assert_eq!(state.encode(), bytes);
    }
}
