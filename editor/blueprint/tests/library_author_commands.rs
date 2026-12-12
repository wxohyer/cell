//! Same formal author operation for palette plans and headless callers.
#[path = "support/format_environment.rs"]
mod format_environment;
use blueprint_editor::{author_commands::*, function_library::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAdapter, ProjectErrorCode};
use cell_semantics::*;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn catalog() -> LibraryCatalogEntry {
    let mut library: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    library.functions[0].parameters.push(CallableParameterSpec {
        key: "label".into(),
        name: "Label".into(),
        value_type: ScalarType::String,
        default: Some(blueprint_definition::AuthorValue::String("default".into())),
        constraints: ScalarConstraints::None,
    });
    LibraryCatalogEntry {
        package_source: None,
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "a".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "author-fixture".into(),
                targets: vec![LibraryTarget::Native],
            },
        },
        library: Arc::new(library),
    }
}
fn fixture() -> (db::AssetId, BlueprintProgramDocument) {
    let mut ids = SequenceIdGenerator::new(63_200_000);
    let asset: db::AssetId = ids.generate();
    let body = behavior::deterministic_initial_behavior(asset.into_raw());
    let graph = body.definition.graphs[0].id;
    (
        asset,
        BlueprintProgramDocument::new(BehaviorAttachment::from_inline(ids.generate(), body), graph),
    )
}
fn request(plan: BlueprintAuthorPlan, revision: u64) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn plan(
    asset: db::AssetId,
    doc: &BlueprintProgramDocument,
    kind: BlueprintEditKind,
) -> BlueprintAuthorPlan {
    let def = doc.attachment.inline_definition().unwrap();
    BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: def.id,
            graph: doc.main_graph,
        },
        &BlueprintEditor::from_graph_data(def.graph(doc.main_graph).unwrap()).unwrap(),
        kind,
    )
    .unwrap()
    .unwrap()
}
fn node(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall)
        .unwrap()
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn library_creation_is_one_complete_author_change_with_exact_scope_and_reopen() {
    let (asset, doc) = fixture();
    let before = encode_program(&doc).unwrap();
    let entry = catalog();
    let action = request(
        plan(
            asset,
            &doc,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::new(64., 96.),
            },
        ),
        7,
    );
    let adapter = format_environment::prepared_adapter();
    let schema = behavior::behavior_operation_schema();
    assert!(
        schema
            .operations
            .iter()
            .any(|op| op.action.operation == action.operation)
    );
    let prepared = adapter.apply_action(asset, &before, 7, &action).unwrap();
    // Preparation does not publish or mutate the source; Project can drop this candidate.
    assert_eq!(encode_program(&doc).unwrap(), before);
    let saved = decode_program(&prepared.bytes).unwrap();
    let def = saved.attachment.inline_definition().unwrap();
    assert_eq!(def.library_imports.len(), 1);
    assert_eq!(def.library_imports[0].library, *entry.library);
    assert_eq!(node(&saved).pins.len(), 4);
    assert_eq!(node(&saved).dynamic_pins.len(), 4);
    let diff = serde_json::to_string(&prepared.diff).unwrap();
    assert!(diff.contains("blueprint.library_import"));
    assert!(diff.contains("behavior.declaration"));
    assert!(diff.contains("behavior.library_import_order"));
    assert!(diff.contains("author-fixture"));
    assert!(
        serde_json::to_string(&prepared.reverse_diff)
            .unwrap()
            .contains("blueprint.library_import")
    );
    let second = request(
        plan(
            asset,
            &saved,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::new(160., 96.),
            },
        ),
        8,
    );
    let repeated = adapter
        .apply_action(asset, &prepared.bytes, 8, &second)
        .unwrap();
    assert_eq!(
        decode_program(&repeated.bytes)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports
            .len(),
        1
    );
    let mut stale = action.clone();
    stale.expected_revision = Some(6);
    assert_eq!(
        adapter
            .apply_action(asset, &before, 7, &stale)
            .err()
            .expect("stale author revision must be rejected")
            .code,
        ProjectErrorCode::RevisionConflict
    );
    let mut foreign = action.clone();
    foreign.target = graph_semantic_ref(
        cell_id::SystemIdGenerator
            .generate::<db::AssetId>()
            .into_raw(),
        GraphTarget::Definition {
            definition: def.id,
            graph: saved.main_graph,
        },
    );
    assert!(adapter.apply_action(asset, &before, 7, &foreign).is_err());
    let mut wrong_kind = action.clone();
    wrong_kind.target.kind = "blueprint.node".parse().unwrap();
    assert!(
        adapter
            .apply_action(asset, &before, 7, &wrong_kind)
            .is_err()
    );
    let mut changed = entry;
    // A new implementation publication is a distinct import. Within the same
    // publication, however, changing the exact function contract remains invalid.
    changed.reference.identity.contract_digest = format!("sha256:{}", "b".repeat(64));
    let rebind = request(
        plan(
            asset,
            &saved,
            BlueprintEditKind::CreateLibraryCall {
                entry: changed,
                position: math::Vec2::ZERO,
            },
        ),
        8,
    );
    assert!(
        adapter
            .apply_action(asset, &prepared.bytes, 8, &rebind)
            .is_err()
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn field_commands_match_sparse_delta_and_reject_foreign_fields_or_type_coercion() {
    let (asset, doc) = fixture();
    let adapter = format_environment::prepared_adapter();
    let entry = catalog();
    let action = request(
        plan(
            asset,
            &doc,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::ZERO,
            },
        ),
        0,
    );
    let created = adapter
        .apply_action(asset, &encode_program(&doc).unwrap(), 0, &action)
        .unwrap();
    let doc = decode_program(&created.bytes).unwrap();
    let id = node(&doc).id;
    let port = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    let field = derive_parameter_id(entry.library.namespace, "lerp", "label").unwrap();
    let working = adapter
        .open_working_state(asset, &created.bytes)
        .unwrap()
        .unwrap();
    let edit = |name: &str, value| {
        request(
            plan(
                asset,
                &doc,
                BlueprintEditKind::SetProperty {
                    node: id,
                    name: name.into(),
                    value,
                },
            ),
            1,
        )
    };
    let action = edit(
        "blueprint.library_input",
        override_value(port, SemanticValue::Number(18.5)),
    );
    let complete = adapter
        .apply_action(asset, &created.bytes, 1, &action)
        .unwrap();
    let delta = working
        .prepare_action(asset, 1, &action)
        .unwrap()
        .expect("bounded library edit uses delta");
    let def = doc.attachment.inline_definition().unwrap();
    let target = GraphTarget::Definition {
        definition: def.id,
        graph: doc.main_graph,
    };
    let baseline = BlueprintEditor::from_graph_data(def.graph(doc.main_graph).unwrap()).unwrap();
    let projected = adapter
        .replay_confirmed_property_for_graph_with_libraries(
            asset,
            target,
            1,
            &baseline,
            &def.library_imports,
            &action,
            &delta.diff,
        )
        .expect("confirmed field projects from the frozen import snapshot");
    assert_ne!(
        projected.node(id).unwrap().property,
        baseline.node(id).unwrap().property
    );
    let mut corrupt_value = delta.diff.clone();
    let SemanticChange::PropertyChanged { after, .. } = &mut corrupt_value.changes[0] else {
        panic!("expected exact node property receipt");
    };
    *after = Some(SemanticValue::Text("{}".into()));
    assert!(
        adapter
            .replay_confirmed_property_for_graph_with_libraries(
                asset,
                target,
                1,
                &baseline,
                &def.library_imports,
                &action,
                &corrupt_value
            )
            .is_none()
    );
    let mut duplicate_change = delta.diff.clone();
    duplicate_change
        .changes
        .push(duplicate_change.changes[0].clone());
    assert!(
        adapter
            .replay_confirmed_property_for_graph_with_libraries(
                asset,
                target,
                1,
                &baseline,
                &def.library_imports,
                &action,
                &duplicate_change
            )
            .is_none()
    );
    let mut forged = delta.diff.clone();
    forged.changes.clear();
    assert!(
        adapter
            .replay_confirmed_property_for_graph_with_libraries(
                asset,
                target,
                1,
                &baseline,
                &def.library_imports,
                &action,
                &forged
            )
            .is_none()
    );
    assert!(
        adapter
            .replay_confirmed_property_for_graph_with_libraries(
                asset,
                target,
                1,
                &baseline,
                &[],
                &action,
                &delta.diff
            )
            .is_none()
    );
    let applied = working.transition(&delta.delta, false).unwrap();
    assert_eq!(
        decode_program(&applied.encode()).unwrap(),
        decode_program(&complete.bytes).unwrap()
    );
    let undone = applied.transition(&delta.delta, true).unwrap();
    assert_eq!(undone.encode(), created.bytes);
    assert_eq!(
        undone.transition(&delta.delta, false).unwrap().encode(),
        applied.encode()
    );
    assert_eq!(
        working.encode(),
        created.bytes,
        "prepared/cancelled draft leaves authority unchanged"
    );
    assert!(
        !serde_json::to_string(&delta.diff)
            .unwrap()
            .contains("behavior.graph_record")
    );
    assert!(
        !serde_json::to_string(&delta.delta)
            .unwrap()
            .contains("示例数学库")
    );
    let reset = edit(
        "blueprint.library_input",
        override_value(port, SemanticValue::Null),
    );
    let reset_delta = applied.prepare_action(asset, 1, &reset).unwrap().unwrap();
    assert_eq!(
        applied
            .transition(&reset_delta.delta, false)
            .unwrap()
            .encode(),
        created.bytes
    );
    let parameter = edit(
        "blueprint.library_parameter",
        override_value(field, SemanticValue::Text("中文 label".into())),
    );
    assert!(
        working
            .prepare_action(asset, 1, &parameter)
            .unwrap()
            .is_some()
    );
    for bad in [
        edit(
            "blueprint.library_input",
            override_value(port, SemanticValue::Integer(5)),
        ),
        edit(
            "blueprint.library_input",
            override_value(field, SemanticValue::Number(1.)),
        ),
        edit(
            "blueprint.library_parameter",
            override_value(port, SemanticValue::Text("bad".into())),
        ),
        edit(
            "blueprint.library_input",
            SemanticValue::Object(BTreeMap::new()),
        ),
    ] {
        assert!(working.prepare_action(asset, 1, &bad).is_err());
    }
    let mut stale = action;
    stale.expected_revision = Some(0);
    assert_eq!(
        working
            .prepare_action(asset, 1, &stale)
            .err()
            .expect("stale author revision must be rejected")
            .code,
        ProjectErrorCode::RevisionConflict
    );
    let mut tampered = delta.delta;
    tampered["edit"]["after"]["value"]["function_id"] = serde_json::json!("other");
    assert!(working.transition(&tampered, false).is_err());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn number32_author_override_rounds_before_constraints_and_preserves_ports_on_reopen() {
    let (asset, initial) = fixture();
    let mut entry = catalog();
    let function = &mut Arc::make_mut(&mut entry.library).functions[0];
    function.inputs[0].value_type = ScalarType::Number32;
    function.inputs[0].default = Some(blueprint_definition::AuthorValue::Number(0.1));
    function.inputs[0].constraints = ScalarConstraints::Number {
        min: None,
        max: Some(0.2),
    };
    let adapter = format_environment::prepared_adapter();
    let create = request(
        plan(
            asset,
            &initial,
            BlueprintEditKind::CreateLibraryCall {
                entry: entry.clone(),
                position: math::Vec2::ZERO,
            },
        ),
        0,
    );
    let created = adapter
        .apply_action(asset, &encode_program(&initial).unwrap(), 0, &create)
        .unwrap();
    let document = decode_program(&created.bytes).unwrap();
    let id = node(&document).id;
    let port = derive_port_id(
        entry.library.namespace,
        "lerp",
        CallablePortRole::Input,
        "a",
    )
    .unwrap();
    let action = |value| {
        request(
            plan(
                asset,
                &document,
                BlueprintEditKind::SetProperty {
                    node: id,
                    name: "blueprint.library_input".into(),
                    value: override_value(port, SemanticValue::Number(value)),
                },
            ),
            1,
        )
    };
    let working = adapter
        .open_working_state(asset, &created.bytes)
        .unwrap()
        .unwrap();
    let accepted = action(0.15);
    let prepared = working
        .prepare_action(asset, 1, &accepted)
        .unwrap()
        .unwrap();
    assert_eq!(
        working.encode(),
        created.bytes,
        "preparation preserves authoritative bytes"
    );
    let changed = working.transition(&prepared.delta, false).unwrap();
    let reopened = decode_program(&changed.encode()).unwrap();
    let NodeProperty::LibraryCall(property) = &node(&reopened).property else {
        panic!("library property expected")
    };
    assert_eq!(
        property.input_overrides[&port],
        blueprint_definition::AuthorValue::Number(0.15f32 as f64)
    );
    assert_eq!(node(&reopened).pins, node(&document).pins);
    assert_eq!(node(&reopened).dynamic_pins, node(&document).dynamic_pins);
    assert_eq!(
        reopened
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports[0]
            .library
            .functions[0]
            .inputs[0]
            .value_type,
        ScalarType::Number32
    );
    assert_eq!(encode_program(&reopened).unwrap(), changed.encode());
    assert_eq!(
        changed.transition(&prepared.delta, true).unwrap().encode(),
        created.bytes
    );
    assert!(working.prepare_action(asset, 1, &action(0.3)).is_err());
    assert_eq!(working.encode(), created.bytes);

    // The boundary is checked after binary32 rounding, including the case where
    // the original f64 equals max but its rounded value is slightly greater.
    let mut bounded = entry;
    Arc::make_mut(&mut bounded.library).functions[0].inputs[0].constraints =
        ScalarConstraints::Number {
            min: None,
            max: Some(0.1),
        };
    assert!(bounded.validate().is_err());
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn clone_and_duplicate_commands_keep_library_dependency_and_allocate_fresh_pins() {
    let (asset, original) = fixture();
    let adapter = format_environment::prepared_adapter();
    let created = adapter
        .apply_action(
            asset,
            &encode_program(&original).unwrap(),
            0,
            &request(
                plan(
                    asset,
                    &original,
                    BlueprintEditKind::CreateLibraryCall {
                        entry: catalog(),
                        position: math::Vec2::new(10., 20.),
                    },
                ),
                0,
            ),
        )
        .unwrap();
    let doc = decode_program(&created.bytes).unwrap();
    let source = node(&doc);
    for kind in [
        BlueprintEditKind::Clone {
            node: source.id,
            position: math::Vec2::new(90., 100.),
        },
        BlueprintEditKind::DuplicateMany {
            nodes: vec![source.id],
            offset: math::Vec2::new(80., 80.),
        },
    ] {
        let changed = adapter
            .apply_action(
                asset,
                &created.bytes,
                1,
                &request(plan(asset, &doc, kind), 1),
            )
            .unwrap();
        let reopened = decode_program(&changed.bytes).unwrap();
        let def = reopened.attachment.inline_definition().unwrap();
        assert_eq!(
            def.library_imports,
            doc.attachment.inline_definition().unwrap().library_imports
        );
        let copy = def
            .graph(doc.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::LibraryCall && node.id != source.id)
            .unwrap();
        assert_eq!(copy.property, source.property);
        assert!(copy.pins.iter().all(|pin| !source.pins.contains(pin)));
    }
}
