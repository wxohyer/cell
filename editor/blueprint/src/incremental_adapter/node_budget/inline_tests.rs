//! `node_budget` 内联预算与记录度量单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn value_clone_projection_covers_sparse_native_maps_beyond_old_wire_multiple() {
        let value =
            serde_json::Value::Array((0..4096).map(|_| serde_json::json!({"":0})).collect());
        let wire = serde_json::to_vec(&value).unwrap().len() as u64;
        // Actual Rust 1.100.1 BTree leaves reserve eleven inline key/value slots,
        // even with one short entry. Header/allocator overhead is omitted here.
        let native_lower = 4096u64
            * (size_of::<serde_json::Value>()
                + 11 * (size_of::<String>() + size_of::<serde_json::Value>())) as u64;
        assert!(
            wire * 32 < native_lower,
            "regression must defeat the old estimate"
        );
        assert!(native(&value, true).unwrap() >= native_lower);
    }
    #[test]
    fn closed_author_value_view_uses_owned_inline_width_for_maps_and_arrays() {
        use blueprint_definition::function_library::author_value_codec::Borrowed;
        let raw = cell_id::CellId::from_bytes([7; 16]).unwrap();
        let ty = PinType::NamedType(blueprint_definition::TypeId::from_raw(raw));
        assert_eq!(
            std::any::type_name::<Borrowed<'_>>(),
            AUTHOR_VALUE_VIEW,
            "update the closed wrapper proof when toolchain/type names change"
        );
        for count in [0usize, 1, 5, 32] {
            let fields = (0..count)
                .map(|i| {
                    let mut bytes = [7u8; 16];
                    bytes[0] = i as u8 + 1;
                    (
                        blueprint_definition::FieldId::from_raw(
                            cell_id::CellId::from_bytes(bytes).unwrap(),
                        ),
                        AuthorValue::Boolean(false),
                    )
                })
                .collect();
            let value = AuthorValue::Struct { ty, fields };
            let borrowed = Borrowed(&value);
            assert_eq!(
                inline_native(&borrowed),
                std::mem::size_of::<AuthorValue>() as u64
            );
            let leaf = if count == 0 { 0 } else { 1 + (count - 1) / 5 };
            let lower = std::mem::size_of::<AuthorValue>() as u64
                + (leaf
                    * 11
                    * (std::mem::size_of::<blueprint_definition::FieldId>()
                        + std::mem::size_of::<AuthorValue>())) as u64;
            assert!(
                native(&borrowed, true).unwrap() >= lower,
                "owned map slots count={count}"
            );
            let array = AuthorValue::Array {
                ty,
                items: vec![value.clone(); count],
            };
            assert!(
                native(&Borrowed(&array), true).unwrap()
                    >= std::mem::size_of::<AuthorValue>() as u64
                        + count as u64 * std::mem::size_of::<AuthorValue>() as u64
            );
        }
    }
    #[test]
    fn current_property_outputs_and_transitions_fit_actual_allocation_bounds() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};

        fn observe<T>(
            phase: &str,
            upper: cell_project::ProjectDomainTypedActionUpperBound,
            shell: u64,
            retained_upper: u64,
            produce: impl FnOnce() -> Result<T, ProjectCommandError>,
        ) -> T {
            assert!(
                upper.work_units <= 256 << 20,
                "{phase}: original Hot work cap"
            );
            assert!(
                upper.staged_bytes <= 64 << 20,
                "{phase}: original Hot stage cap"
            );
            assert!(
                retained_upper <= upper.resident_bytes && upper.resident_bytes <= 64 << 20,
                "{phase}: original Hot resident cap"
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                use super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_retained_bytes;
                // Borrow preexisting roots and retain the returned output until
                // after the window. Core's independently owned shell is prepaid
                // separately; it is not spare credit for this Domain producer.
                let (result, peak, cumulative, retained) = measured_peak_retained_bytes(produce);
                let result = result.unwrap();
                assert!(
                    peak as u64 + shell <= upper.staged_bytes,
                    "{phase}: peak={peak} shell={shell} upper={upper:?}"
                );
                assert!(
                    retained as u64 + shell <= retained_upper,
                    "{phase}: retained={retained} shell={shell} retained_upper={retained_upper}"
                );
                println!(
                    "PROPERTY_ALLOCATION {phase} peak={peak} cumulative={cumulative} retained={retained} shell={shell} upper={upper:?} retained_upper={retained_upper}"
                );
                result
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = shell;
                produce().unwrap()
            }
        }

        for (template, long_values) in [
            (NodeTemplate::Float, false),
            (NodeTemplate::Text, true),
            (NodeTemplate::PrintString, false),
            (NodeTemplate::PrintString, true),
            (NodeTemplate::FormatText, false),
        ] {
            let mut ids = SequenceIdGenerator::new(779_000_000);
            let asset: AssetId = ids.generate();
            let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
            let graph_id = doc.main_graph;
            let definition = doc.attachment.inline_definition_mut().unwrap();
            let definition_id = definition.id;
            let mut node = NodeData::new(ids.generate(), template);
            if long_values {
                node.title = "T".repeat(256);
                match &mut node.property {
                    NodeProperty::Text(v) => *v = "v".repeat(4096),
                    NodeProperty::PrintString(p) => {
                        p.text = "p".repeat(4096);
                        p.key = "k".repeat(64);
                    }
                    _ => {}
                }
            }
            if template == NodeTemplate::FormatText {
                node.format_text_arguments = 8;
                let reg = BlueprintNodeRegistry::new();
                let mut editor = BlueprintEditor::new();
                editor.add_node_with_id(node.id, template, math::Vec2::ZERO);
                assert!(editor.set_format_text_arguments(node.id, 8));
                node = NodeData::from(editor.node(node.id).unwrap());
                drop(reg);
            }
            let id = node.id;
            definition.graphs[0].data.push_node(node, [0., 0.]);
            let original = encode_program(&doc).unwrap();
            let body = open_program(asset, &original).unwrap().unwrap();
            let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let target = GraphTarget::Definition {
                definition: definition_id,
                graph: graph_id,
            };
            let image = state.node_tables.get(&graph_id).unwrap().get(&id).unwrap();
            let (field, value) = match (template, long_values) {
                (NodeTemplate::PrintString, false) => (
                    "blueprint.text",
                    SemanticValue::Text("changed small Print text".into()),
                ),
                (NodeTemplate::FormatText, _) => (
                    "blueprint.title",
                    SemanticValue::Text("Format with eight arguments".into()),
                ),
                _ => ("blueprint.enabled", SemanticValue::Bool(false)),
            };
            // An independent whole-author oracle changes exactly the requested
            // field. It does not derive expected bytes from the returned Delta.
            let mut expected_doc = doc.clone();
            let expected_node = expected_doc
                .attachment
                .inline_definition_mut()
                .unwrap()
                .graphs
                .iter_mut()
                .find(|graph| graph.id == graph_id)
                .unwrap()
                .data
                .nodes
                .iter_mut()
                .find(|node| node.id == id)
                .unwrap();
            let (record_field, old_witness, new_witness) = match (field, &value) {
                ("blueprint.enabled", SemanticValue::Bool(value)) => {
                    expected_node.enabled = *value;
                    (
                        "behavior.node_enabled",
                        serde_json::to_string(&image.node.enabled).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    )
                }
                ("blueprint.title", SemanticValue::Text(value)) => {
                    expected_node.title = value.clone();
                    (
                        "behavior.node_title",
                        serde_json::to_string(&image.node.title).unwrap(),
                        serde_json::to_string(value).unwrap(),
                    )
                }
                ("blueprint.text", SemanticValue::Text(value)) => {
                    let NodeProperty::PrintString(settings) = &mut expected_node.property else {
                        unreachable!("the original small Print fixture")
                    };
                    settings.text = value.clone();
                    // Scalar author witnesses encode a JSON Value. Preserve
                    // that wire form rather than the struct's field order.
                    (
                        "behavior.node_property",
                        serde_json::to_string(&serde_json::to_value(&image.node.property).unwrap())
                            .unwrap(),
                        serde_json::to_string(
                            &serde_json::to_value(&expected_node.property).unwrap(),
                        )
                        .unwrap(),
                    )
                }
                _ => unreachable!("the original five property fixtures"),
            };
            let expected = encode_program(&expected_doc).unwrap();
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(asset.into_raw(), target, id),
                operation: name("blueprint.property_set"),
                arguments: BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text(field.into()),
                    ),
                    (name("blueprint.property_value"), value),
                ]),
                expected_revision: Some(0),
                dry_run: false,
            };
            let label = format!("{template:?} long_values={long_values} field={field}");
            let shell = cell_project::project_domain_delta_shell_upper_bound(
                "cell.blueprint",
                PROGRAM_SCHEMA,
                4096,
            )
            .unwrap();
            let upper = prepare_upper(state, &request, json_len(&request) as u64).unwrap();
            let (prepared, noop) = observe(&label, upper, shell, upper.resident_bytes, || {
                let prepared = body
                    .prepare_action(asset, 0, &request)?
                    .ok_or_else(|| invalid("property fixture lost its typed producer"))?;
                let noop = body.is_noop_action(asset, 0, &request, &prepared)?;
                Ok((prepared, noop))
            });
            assert!(!noop);
            assert!(json_len(&prepared.delta) <= MAX_DELTA_BYTES);
            assert!(json_len(&prepared.diff) + json_len(&prepared.reverse_diff) <= MAX_DIFF_BYTES);
            assert!(
                prepared.delta.get("topology").is_none()
                    && prepared.delta.get("property_topology").is_none()
                    && prepared.delta.get("pin_shape").is_none(),
                "these five fields retain their bounded local producer: {label}"
            );
            let pair = native(&prepared.diff, false).unwrap()
                + native(&prepared.reverse_diff, false).unwrap();
            assert!(
                pair + shell <= upper.resident_bytes,
                "{label}: actual paired Diff plus independent Core shell"
            );
            for (diff, old, new) in [
                (&prepared.diff, &old_witness, &new_witness),
                (&prepared.reverse_diff, &new_witness, &old_witness),
            ] {
                assert!(
                    matches!(
                        diff.changes.first(),
                        Some(SemanticChange::PropertyChanged {
                            target, property,
                            before: Some(SemanticValue::Text(before)),
                            after: Some(SemanticValue::Text(after)),
                        }) if target == &request.target
                            && property.as_str() == record_field && before == old && after == new
                    ),
                    "{label}: exact paired author-field witness"
                );
            }
            if field == "blueprint.enabled" {
                // G1 explicitly changes node/Pin enabled state; it does not
                // retain four complete families, including untouched long text.
                let mut expected_refs = vec![request.target.clone()];
                expected_refs.extend(
                    image
                        .node
                        .pins
                        .iter()
                        .map(|pin| pin_semantic_ref(asset.into_raw(), target, id, *pin)),
                );
                expected_refs.sort_unstable();
                for (diff, old, new) in [
                    (&prepared.diff, image.node.enabled, false),
                    (&prepared.reverse_diff, false, image.node.enabled),
                ] {
                    assert_eq!(diff.changes.len(), image.node.pins.len() + 3);
                    let mut actual_refs = Vec::new();
                    for change in &diff.changes {
                        if let SemanticChange::NodeEnabledChanged {
                            target,
                            before,
                            after,
                        } = change
                        {
                            assert_eq!((*before, *after), (old, new));
                            actual_refs.push(target.clone());
                        }
                    }
                    actual_refs.sort_unstable();
                    assert_eq!(actual_refs, expected_refs);
                    assert!(diff.changes.iter().any(|change| matches!(
                        change,
                        SemanticChange::PropertyChanged {
                            target, property,
                            before: Some(SemanticValue::Bool(before)),
                            after: Some(SemanticValue::Bool(after)),
                        } if target == &request.target
                            && property.as_str() == "blueprint.enabled"
                            && (*before, *after) == (old, new)
                    )));
                }
            } else if field == "blueprint.title" {
                for diff in [&prepared.diff, &prepared.reverse_diff] {
                    assert_eq!(diff.changes.len(), 2);
                    assert!(
                        matches!(
                            &diff.changes[1],
                            SemanticChange::NodeUpdated { before, after }
                                if before.reference == request.target
                                    && after.reference == request.target
                        ),
                        "Title replaces exactly its node row, not the Pin family"
                    );
                }
                let SemanticChange::NodeUpdated { before, after } = &prepared.diff.changes[1]
                else {
                    unreachable!("checked Title row above")
                };
                let SemanticChange::NodeUpdated {
                    before: reverse_before,
                    after: reverse_after,
                } = &prepared.reverse_diff.changes[1]
                else {
                    unreachable!("checked inverse Title row above")
                };
                assert_eq!(
                    before, reverse_after,
                    "Title inverse restores the complete old row"
                );
                assert_eq!(
                    after, reverse_before,
                    "Title inverse starts from the complete new row"
                );
            }
            let delta_wire = json_len(&prepared.delta) as u64;
            let forward = body
                .transition_budget_upper_bound(&prepared.delta, false, delta_wire)
                .unwrap()
                .unwrap();
            let next = observe(
                "forward transition",
                forward.peak,
                0,
                forward.retained_resident_bytes.unwrap(),
                || body.transition(&prepared.delta, false),
            );
            assert_eq!(
                next.encode(),
                expected,
                "{label}: exact independent author oracle"
            );
            assert_eq!(
                body.encode(),
                original,
                "{label}: borrowed source remains unchanged"
            );
            let reverse = next
                .transition_budget_upper_bound(&prepared.delta, true, delta_wire)
                .unwrap()
                .unwrap();
            let undone = observe(
                "reverse transition",
                reverse.peak,
                0,
                reverse.retained_resident_bytes.unwrap(),
                || next.transition(&prepared.delta, true),
            );
            assert_eq!(undone.encode(), original, "{label}: exact complete inverse");
            assert_eq!(
                undone.transition(&prepared.delta, false).unwrap().encode(),
                expected,
                "{label}: complete redo"
            );

            let mut repeated = request.clone();
            repeated.expected_revision = Some(1);
            let next_state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
            let noop_upper =
                prepare_upper(next_state, &repeated, json_len(&repeated) as u64).unwrap();
            let (proof, noop) = observe(
                "exact repeated property",
                noop_upper,
                shell,
                noop_upper.resident_bytes,
                || {
                    let proof = next
                        .prepare_action(asset, 1, &repeated)?
                        .ok_or_else(|| invalid("repeated property lost its typed producer"))?;
                    let noop = next.is_noop_action(asset, 1, &repeated, &proof)?;
                    Ok((proof, noop))
                },
            );
            assert!(noop);
            assert!(proof.delta.get("property_noop").is_some());
            assert!(proof.diff.changes.is_empty() && proof.reverse_diff.changes.is_empty());
            assert!(json_len(&proof.delta) <= MAX_DELTA_BYTES);
            assert!(next.transition(&proof.delta, false).is_err());
            assert_eq!(
                next.encode(),
                expected,
                "{label}: no-op proof cannot change history"
            );
        }
    }
    #[test]
    fn scanner_reserves_before_parsing_and_rejects_excessive_depth() {
        struct Deny(usize);
        impl cell_project::ProjectDomainPreparationBudget for Deny {
            fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
                self.0 += 1;
                Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "deny scanner",
                ))
            }
        }
        let mut denied = Deny(0);
        let environment = domain_environment::PreparedEnvironment::utility_only().unwrap();
        let error = opening_upper(b"not JSON", &mut denied, &environment).unwrap_err();
        assert_eq!(denied.0, 1);
        assert!(error.message.contains("deny scanner"));
        let nested = format!("{}0{}", "[".repeat(129), "]".repeat(129));
        assert!(opening_bound_after_reservation(nested.as_bytes()).is_err());
        let escaped = br#"{"text":"\ud83d\ude00\n\"\\","values":[-0.0,1,2]}"#;
        assert!(opening_bound_after_reservation(escaped).is_ok());
    }
}

#[cfg(test)]
mod record_metric_tests {
    use super::*;
    #[test]
    fn scalar_records_keep_exact_signed_zero_and_current_codec_metrics() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        for (old, new) in [
            (1., 1.25),
            (0., -0.),
            (-0., 0.),
            (1., 1.),
            (f64::MIN, f64::MAX),
            (f64::MIN_POSITIVE, f64::EPSILON),
        ] {
            let mut ids = SequenceIdGenerator::new(889_000_000);
            let asset: AssetId = ids.generate();
            let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
            let graph = doc.main_graph;
            let definition = doc.attachment.inline_definition_mut().unwrap();
            let target = GraphTarget::Definition {
                definition: definition.id,
                graph,
            };
            let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
            node.title = "escaped \"title\"\n and Unicode 字".into();
            node.property = NodeProperty::Float(old);
            let id = node.id;
            assert_eq!(
                compact_node_bytes(&node).unwrap().get() as usize,
                json_len(&node)
            );
            definition.graphs[0].data.push_node(node, [0., 0.]);
            let before = encode_program(&doc).unwrap();
            let body = open_program(asset, &before).unwrap().unwrap();
            let request = SemanticActionRequest {
                request_id: ids.generate(),
                target: node_semantic_ref(asset.into_raw(), target, id),
                operation: name("blueprint.property_set"),
                arguments: BTreeMap::from([
                    (
                        name("blueprint.property_name"),
                        SemanticValue::Text("blueprint.value".into()),
                    ),
                    (name("blueprint.property_value"), SemanticValue::Number(new)),
                ]),
                expected_revision: Some(0),
                dry_run: false,
            };
            let prepared = body.prepare_action(asset, 0, &request).unwrap().unwrap();
            if old.to_bits() == new.to_bits() {
                assert!(body.is_noop_action(asset, 0, &request, &prepared).unwrap());
                assert!(prepared.diff.changes.is_empty());
            } else {
                let next = body.transition(&prepared.delta, false).unwrap();
                let state = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
                let current = state.node_tables.get(&graph).unwrap().get(&id).unwrap();
                assert_eq!(
                    state.indexes().node_compact_bytes((graph, id)).unwrap(),
                    json_len(current.node.as_ref())
                );
                let NodeProperty::Float(actual) = current.node.property else {
                    panic!("scalar record kind")
                };
                assert_eq!(actual.to_bits(), new.to_bits());
                assert_eq!(
                    next.transition(&prepared.delta, true).unwrap().encode(),
                    before
                );
            }
            let mut invalid = request.clone();
            invalid.arguments.insert(
                name("blueprint.property_value"),
                SemanticValue::Number(f64::INFINITY),
            );
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
            invalid = request.clone();
            invalid.expected_revision = None;
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
            invalid = request;
            invalid
                .arguments
                .insert(name("blueprint.extra"), SemanticValue::Bool(true));
            assert!(body.prepare_action(asset, 0, &invalid).is_err());
        }
    }
    #[test]
    fn compact_record_metrics_track_canonical_title_updates_across_former_boundary() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(890_000_000);
        let asset: AssetId = ids.generate();
        let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let definition_id = definition.id;
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
        let id = node.id;
        node.title.clear();
        let fixed = compact_count(&node).unwrap() as usize;
        node.title = "x".repeat(MAX_DELTA_BYTES / 4 - fixed);
        assert_eq!(compact_count(&node).unwrap(), (MAX_DELTA_BYTES / 4) as u64);
        definition.graphs[0].data.push_node(node, [0., 0.]);
        let body = open_program(asset, &encode_program(&doc).unwrap())
            .unwrap()
            .unwrap();
        let state = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition: definition_id,
                    graph,
                },
                id,
            ),
            operation: name("blueprint.property_set"),
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.value".into()),
                ),
                (name("blueprint.property_value"), SemanticValue::Number(2.)),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        assert_eq!(
            state.indexes().node_compact_bytes((graph, id)),
            Some(MAX_DELTA_BYTES / 4)
        );
        let image = state.node_tables.get(&graph).unwrap().get(&id).unwrap();
        let title = NodeDelta {
            schema_version: 1,
            asset,
            target: request.target.clone(),
            edit: FieldDelta::Title {
                before: image.node.title.clone(),
                after: format!("{}x", image.node.title),
            },
        };
        let next = body
            .transition(&serde_json::to_value(&title).unwrap(), false)
            .unwrap();
        let after = next.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let fee = after.indexes().payload_fee((graph, id)).unwrap();
        assert_eq!(fee.compact_bytes.get() as usize, MAX_DELTA_BYTES / 4 + 1);
        assert_eq!(
            fee.compact_bytes.get() as u64,
            compact_count(
                after
                    .node_tables
                    .get(&graph)
                    .unwrap()
                    .get(&id)
                    .unwrap()
                    .node
                    .as_ref()
            )
            .unwrap()
        );
        let restored = next
            .transition(&serde_json::to_value(&title).unwrap(), true)
            .unwrap();
        let restored = restored
            .as_any()
            .unwrap()
            .downcast_ref::<Working>()
            .unwrap();
        assert_eq!(
            restored.indexes().payload_fee((graph, id)),
            state.indexes().payload_fee((graph, id))
        );
    }
}

#[test]
fn btree_native_visitors_keep_distinct_empty_map_guards_and_independent_roots() {
    let overhead = 12 * size_of::<usize>() as u64 + 256;
    let empty = BTreeMap::<u8, u64>::new();
    let base = size_of::<BTreeMap<u8, u64>>() as u64 + 32;
    assert_eq!(native(&empty, false).unwrap(), base);
    assert_eq!(native(&empty, true).unwrap(), base + 11 * 192 + overhead);
    let populated: BTreeMap<_, _> = (0u8..6).map(|k| (k, 0u64)).collect();
    // Serde collect_map passes references to the borrowed key and value.
    // This visitor accounts for their observed widths, unlike static layouts.
    let observed_width = (size_of::<&u8>() + size_of::<&u64>()) as u64;
    for guard in [true, false] {
        assert_eq!(
            native(&populated, guard).unwrap(),
            base + 2 * (11 * observed_width + overhead)
        );
    }

    let mut json = json_owning::JsonOwning::default();
    json.map(0).unwrap();
    assert_eq!(json.bytes, 0);
    json.map(1).unwrap();
    json.map(1).unwrap();
    let leaf = 11 * (size_of::<String>() + size_of::<serde_json::Value>()) as u64 + overhead;
    assert_eq!(json.bytes, 2 * leaf);
    assert!(json_owning::JsonOwning::default().map(u64::MAX).is_err());
}
