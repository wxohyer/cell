use super::*;
use crate::function_library::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[test]
fn library_override_draft_history_and_reset_never_encode_or_clone_the_library() {
    let mut ids = SequenceIdGenerator::new(82_950_000);
    let asset: AssetId = ids.generate();
    let mut body = behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = body.definition.graphs[0].id;
    let library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let entry = LibraryCatalogEntry {
        package_source: None,
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test".into(),
                targets: vec![LibraryTarget::Native],
            },
        },
        library: Arc::new(library),
    };
    let port = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    let node = create_call(&mut body.definition, graph, entry, [1., 2.]).unwrap();
    let target = GraphTarget::Definition {
        definition: body.definition.id,
        graph,
    };
    let document =
        BlueprintProgramDocument::new(BehaviorAttachment::from_inline(ids.generate(), body), graph);
    let bytes = encode_program(&document).unwrap();
    let state = open_program(asset, &bytes).unwrap().unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node),
        operation: name("blueprint.property_set"),
        expected_revision: Some(9),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.library_input".into()),
            ),
            (
                name("blueprint.property_value"),
                override_value(port, SemanticValue::Number(16.)),
            ),
        ]),
    };
    COUNTS.with(|counts| counts.set((0, 0)));
    let change = state.prepare_action(asset, 9, &request).unwrap().unwrap();
    let applied = state.transition(&change.delta, false).unwrap();
    let undone = applied.transition(&change.delta, true).unwrap();
    let redone = undone.transition(&change.delta, false).unwrap();
    let original = state.as_any().unwrap().downcast_ref::<Working>().unwrap();
    for version in [&applied, &undone, &redone] {
        let working = version.as_any().unwrap().downcast_ref::<Working>().unwrap();
        assert!(
            Arc::ptr_eq(&original.base, &working.base),
            "all revisions share the exact retained library snapshot"
        );
    }
    assert_eq!(COUNTS.with(|counts| counts.get()), (0, 0));
    assert!(json_len(&change.delta) < 4096);
    assert!(json_len(&change.diff) < 16 * 1024);
    assert!(
        !serde_json::to_string(&change.diff)
            .unwrap()
            .contains("behavior.graph_record")
    );
    assert_eq!(undone.encode(), bytes);
    let mut bad = change.delta.clone();
    // Alter the function while preserving the delta's exact old node value.
    let mut parsed: NodeDelta = serde_json::from_value(bad.clone()).unwrap();
    let FieldDelta::Property {
        after: NodeProperty::LibraryCall(call),
        ..
    } = &mut parsed.edit
    else {
        panic!("library property delta")
    };
    call.function_id = "foreign".into();
    bad = json(&parsed).unwrap();
    assert!(state.transition(&bad, false).is_err());
    let mut reset = request.clone();
    reset.arguments.insert(
        name("blueprint.property_value"),
        override_value(port, SemanticValue::Null),
    );
    let reset_change = applied.prepare_action(asset, 9, &reset).unwrap().unwrap();
    let reset_state = applied.transition(&reset_change.delta, false).unwrap();
    assert_eq!(reset_state.encode(), bytes);
}
