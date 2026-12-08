//! 蓝图节点行数据源、引用计量与预编译模式的单元测试。

use super::*;
use crate::{BlueprintNodeRegistry, NodeTemplate};
use actions::{ActionSchemaFlavor, SchemaMapLayout};

#[inline(never)]
fn behavior_source_for_preparation() -> ActionSchemaSource<'static> {
    actions::current_source(ActionSchemaFlavor::Behavior)
}
#[inline(never)]
fn behavior_source_for_measurement() -> ActionSchemaSource<'static> {
    actions::current_source(ActionSchemaFlavor::Behavior)
}

#[test]
fn prepared_current_schema_accepts_independent_source_calls_for_real_row_measurement() {
    let prepared = prepare_row_schema(behavior_source_for_preparation(), &layout, |_| {
        Ok::<_, ()>(())
    })
    .unwrap();
    let registry = BlueprintNodeRegistry::new();
    let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
    let GraphTarget::Definition {
        definition: definition_id,
        graph: graph_id,
    } = graph();
    let definition: BlueprintDefinition = serde_json::from_value(serde_json::json!({
        "id": definition_id,
        "graphs": [{
            "id": graph_id,
            "name": "schema source measurement",
            "data": { "nodes": [node], "connections": [] }
        }]
    }))
    .unwrap();
    definition.validate(Default::default()).unwrap();
    let node = &definition.graph(graph_id).unwrap().nodes[0];
    for _ in 0..8 {
        let actions = behavior_source_for_measurement();
        let mut source = make_source(
            node,
            registry.definition(node.template),
            &actions,
            [0.; 4],
            json_count(node).unwrap(),
        );
        // Behavior actions describe the normalized author row. Its source
        // is the actual node in this owning definition, not a raw getter.
        source.definition = Some(&definition);
        RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(()))
            .expect("the same immutable current schema must retain its source identity");
    }
}

#[test]
fn prepared_current_schema_still_rejects_changed_identity_groups_and_contents() {
    let actions = behavior_source_for_preparation();
    let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
    let rejects = |source: &ActionSchemaSource<'_>| {
        assert!(matches!(
            prepared.check(source, &mut |_| Ok::<_, ()>(())),
            Err(RowBuildError::Source("row action schema source changed"))
        ));
    };
    for field in 0..6 {
        let mut changed = actions;
        match field {
            0 => changed.identity.namespace = "different.source",
            1 => changed.identity.generation += 1,
            2 => changed.identity.schema += 1,
            3 => changed.identity.rules += 1,
            4 => changed.flavor = ActionSchemaFlavor::CurrentProject,
            _ => changed.domain = "different.domain",
        }
        rejects(&changed);
    }
    let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
    groups.pop();
    rejects(&ActionSchemaSource {
        segments: &groups,
        ..actions
    });
    let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
    groups.swap(0, 1);
    rejects(&ActionSchemaSource {
        segments: &groups,
        ..actions
    });

    // Even identical data in unrelated storage is not the prepared source.
    // A same-generation replacement must not inherit the old measurements.
    let mut copied = actions.segments[0].to_vec();
    {
        let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
        groups[0] = &copied;
        rejects(&ActionSchemaSource {
            segments: &groups,
            ..actions
        });
    }
    copied[0].action.label = "changed action contents";
    let mut groups: Vec<&[actions::OperationSource<'_>]> = actions.segments.to_vec();
    groups[0] = &copied;
    rejects(&ActionSchemaSource {
        segments: &groups,
        ..actions
    });
}

fn id(byte: u8) -> CellId {
    CellId::from_bytes([byte; 16]).unwrap()
}
fn layout(
    entries: usize,
    key: usize,
    value: usize,
    max: usize,
) -> Result<SchemaMapLayout, &'static str> {
    let nodes = if entries == 0 {
        0
    } else {
        1 + (entries - 1) / 5
    };
    let native = (nodes * (11 * (key + value) + 12 * size_of::<usize>() + 256)) as u64;
    Ok(SchemaMapLayout {
        native_bytes: native,
        work_units: native + (entries * max * 8) as u64,
        temporary_bytes: 128,
    })
}
fn graph() -> GraphTarget {
    GraphTarget::Definition {
        definition: DefinitionId::from_raw(id(41)),
        graph: GraphId::from_raw(id(42)),
    }
}
fn raw_operations() -> [actions::OperationSource<'static>; 7] {
    [
        "blueprint.node_explain",
        "blueprint.node_move",
        "blueprint.node_clone",
        "blueprint.property_set",
        "blueprint.node_delete",
        "blueprint.library_call_rebind",
        "blueprint.library_error_mode",
    ]
    .map(|operation| actions::OperationSource {
        target_kinds: &[],
        action: actions::raw_action_source(operation).expect("actual raw node action"),
    })
}
fn raw_schema<'a>(
    segments: &'a [&'a [actions::OperationSource<'a>]],
) -> ActionSchemaSource<'a> {
    ActionSchemaSource {
        flavor: ActionSchemaFlavor::Custom,
        identity: actions::SchemaSourceIdentity {
            namespace: "cell.blueprint.actions.raw-node-row",
            generation: 1,
            schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            rules: 1,
        },
        domain: "cell.blueprint",
        segments,
    }
}
fn report_first_difference(
    template: NodeTemplate,
    mode: &str,
    left: &SemanticNode,
    right: &SemanticNode,
) {
    fn first(
        path: &str,
        left: &serde_json::Value,
        right: &serde_json::Value,
    ) -> Option<(String, String, String)> {
        if left == right {
            return None;
        }
        match (left, right) {
            (serde_json::Value::Object(left), serde_json::Value::Object(right)) => {
                let null = serde_json::Value::Null;
                for key in left.keys().chain(right.keys()) {
                    let left = left.get(key).unwrap_or(&null);
                    let right = right.get(key).unwrap_or(&null);
                    if let Some(diff) = first(&format!("{path}/{key}"), left, right) {
                        return Some(diff);
                    }
                }
            }
            (serde_json::Value::Array(left), serde_json::Value::Array(right))
                if left.len() == right.len() =>
            {
                for (index, (left, right)) in left.iter().zip(right).enumerate() {
                    if let Some(diff) = first(&format!("{path}/{index}"), left, right) {
                        return Some(diff);
                    }
                }
            }
            _ => {}
        }
        Some((path.to_owned(), left.to_string(), right.to_string()))
    }
    if left != right {
        let diff = first(
            "",
            &serde_json::to_value(left).unwrap(),
            &serde_json::to_value(right).unwrap(),
        )
        .unwrap();
        eprintln!(
            "NODE_ROW_FIRST_DIFF template={template:?} mode={mode} path={} left={} right={}",
            diff.0, diff.1, diff.2
        );
    }
}
fn current_getter_row(
    node: &NodeData,
    registry: &BlueprintNodeRegistry,
    geometry: [f32; 4],
) -> SemanticNode {
    let mut editor = crate::BlueprintEditor::new();
    editor.nodes.push(BlueprintNode {
        id: node.id,
        template: node.template,
        title: node.title.clone(),
        position: math::Vec2::new(geometry[0], geometry[1]),
        size: math::Vec2::new(geometry[2], geometry[3]),
        enabled: node.enabled,
        property: node.property.clone(),
        format_text_arguments: node.format_text_arguments,
        pin_ids: node.pins.clone(),
        dynamic_pins: node.dynamic_pins.clone(),
    });
    editor.selected_node = Some(node.id);
    let adapter =
        crate::BlueprintSemanticAdapter::new_for_graph(id(40), graph(), 0, &editor, registry);
    adapter
        .node_family_snapshot(node.id)
        .expect("current getter family")
        .nodes
        .into_iter()
        .find(|row| row.reference == crate::node_semantic_ref(id(40), graph(), node.id))
        .expect("current raw node row")
}
fn make_source<'a>(
    node: &'a NodeData,
    registry: &'a BlueprintNodeDefinition,
    actions: &'a ActionSchemaSource<'a>,
    geometry: [f32; 4],
    record_compact_upper: u64,
) -> NodeRowSource<'a> {
    NodeRowSource {
        document: id(40),
        graph: graph(),
        node: NodeRecordView::from_author(node),
        geometry,
        selected: true,
        registry,
        definition: None,
        signature_lookup: None,
        actions,
        overrides: RowOverrides::default(),
        record_compact_upper,
    }
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn all_real_node_rows_count_exact_json_and_dominate_owning_allocations() {
    let registry = BlueprintNodeRegistry::new();
    let raw_operations = raw_operations();
    let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
    let actions = raw_schema(raw_segments);
    for template in NodeTemplate::ALL {
        let mut node = NodeData::new(NodeId::from_raw(id(43)), template);
        node.title = format!("actual \"{}\"\n标题", template.title());
        let record = json_count(&node).unwrap();
        let source = make_source(
            &node,
            registry.definition(template),
            &actions,
            [1.25, -2., 300., 180.],
            record,
        );
        let measured = measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap();
        let metrics = measured.metrics();
        let ((row, _), peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
            let row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
            (row, ())
        });
        assert_eq!(
            metrics.compact_bytes,
            json_count(&row).unwrap(),
            "template={template:?}"
        );
        assert!(
            peak as u64 <= metrics.native_bytes + metrics.temporary_bytes,
            "template={template:?} peak={peak} metrics={metrics:?}"
        );
        assert_eq!(
            row.reference,
            crate::node_semantic_ref(id(40), graph(), node.id)
        );
        assert_eq!(
            row.relations[0].target,
            crate::graph_semantic_ref(id(40), graph())
        );
        assert_eq!(row.label, node.title);
        let oracle = current_getter_row(&node, &registry, source.geometry);
        report_first_difference(template, "raw", &row, &oracle);
        assert_eq!(
            row, oracle,
            "raw current getter mismatch template={template:?}"
        );
        let author_definition: BlueprintDefinition = serde_json::from_value(serde_json::json!({
            "id": match graph() { GraphTarget::Definition { definition, .. } => definition }, "graphs": []
        })).unwrap();
        let author_actions = actions::current_source(ActionSchemaFlavor::Behavior);
        let mut author_source = make_source(
            &node,
            registry.definition(template),
            &author_actions,
            source.geometry,
            record,
        );
        author_source.definition = Some(&author_definition);
        let author_measured =
            measure_node_row(&author_source, &layout, |_| Ok::<_, ()>(())).unwrap();
        let author_metrics = author_measured.metrics();
        let author_row = materialize_node_row(author_measured, |_| Ok::<_, ()>(())).unwrap();
        let mut normalized_oracle = oracle;
        crate::behavior::normalize_author_node_row(
            &author_definition,
            &node,
            &mut normalized_oracle,
        );
        report_first_difference(template, "author", &author_row, &normalized_oracle);
        assert_eq!(
            author_row, normalized_oracle,
            "normalized current getter mismatch template={template:?}"
        );
        assert_eq!(
            author_metrics.compact_bytes,
            json_count(&author_row).unwrap()
        );
        let moved = make_source(
            &node,
            registry.definition(template),
            &actions,
            [-100000., 0.000001, 400.125, 250.],
            record,
        );
        let moved_metrics = measure_node_row(&moved, &layout, |_| Ok::<_, ()>(()))
            .unwrap()
            .metrics();
        assert_eq!(
            metrics.body_compact_bytes, moved_metrics.body_compact_bytes,
            "template={template:?}"
        );
        assert_eq!(
            metrics.body_native_bytes, moved_metrics.body_native_bytes,
            "template={template:?}"
        );
    }
}
#[test]
fn title_override_is_actual_label_and_opaque_overrides_are_preserved() {
    let registry = BlueprintNodeRegistry::new();
    let raw_operations = raw_operations();
    let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
    let actions = raw_schema(raw_segments);
    let mut node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
    let NodeProperty::LibraryCall(call) = &mut node.property else {
        unreachable!()
    };
    call.function_id = "unregistered.external.function".into();
    call.parameter_overrides.insert(
        blueprint_definition::FieldId::from_raw(id(45)),
        blueprint_definition::AuthorValue::Text("large \"覆盖\"\nvalue".repeat(1024)),
    );
    let mut source = make_source(
        &node,
        registry.definition(node.template),
        &actions,
        [0., 0., 320., 180.],
        json_count(&node).unwrap(),
    );
    source.overrides = RowOverrides {
        title: Some("new \"actual\" title"),
        enabled: Some(false),
    };
    let measured = measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap();
    let metrics = measured.metrics();
    let row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
    assert_eq!(row.label, "new \"actual\" title");
    assert!(!row.state.enabled);
    let value = &row.properties[&name("blueprint.value").unwrap()].value;
    let SemanticValue::Text(value) = value else {
        panic!("opaque author property")
    };
    assert_eq!(
        serde_json::from_str::<NodeProperty>(value).unwrap(),
        node.property
    );
    assert_eq!(json_count(&row).unwrap(), metrics.compact_bytes);
}
#[test]
fn original_reservation_errors_precede_measurement_and_materialization() {
    let registry = BlueprintNodeRegistry::new();
    let raw_operations = raw_operations();
    let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
    let actions = raw_schema(raw_segments);
    let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
    let source = make_source(
        &node,
        registry.definition(node.template),
        &actions,
        [0., 0., 200., 120.],
        json_count(&node).unwrap(),
    );
    assert!(matches!(
        measure_node_row(&source, &layout, |_| Err(91u16)),
        Err(RowBuildError::Reservation(91))
    ));
    let measured = measure_node_row(&source, &layout, |_| Ok::<_, u16>(())).unwrap();
    assert!(matches!(
        materialize_node_row(measured, |_| Err(92u16)),
        Err(RowBuildError::Reservation(92))
    ));
    // Raw rows cannot silently consume a normalized catalog that omits
    // their explanatory action. The missing operation stays observable.
    let behavior_actions = actions::current_source(ActionSchemaFlavor::Behavior);
    let mismatched = make_source(
        &node,
        registry.definition(node.template),
        &behavior_actions,
        source.geometry,
        source.record_compact_upper,
    );
    assert!(matches!(
        measure_node_row(&mismatched, &layout, |_| Ok::<_, u16>(())),
        Err(RowBuildError::MissingAffordance {
            operation: "blueprint.node_explain"
        })
    ));
}
#[test]
fn opaque_json_cannot_exceed_the_bound_of_its_exact_author_record() {
    let registry = BlueprintNodeRegistry::new();
    let raw_operations = raw_operations();
    let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
    let actions = raw_schema(raw_segments);
    let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
    let source = make_source(
        &node,
        registry.definition(node.template),
        &actions,
        [0., 0., 300., 180.],
        1,
    );
    assert!(matches!(
        measure_node_row(&source, &layout, |_| Ok::<_, ()>(())),
        Err(RowBuildError::Source(_))
    ));
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn typed_reference_metrics_match_actual_node_and_pin_refs_without_heap() {
    let node = NodeId::from_raw(id(43));
    let pin = BlueprintPinId::from_raw(id(44));
    let (node_metrics, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
        measure_node_reference(id(40), graph(), node, |_| Ok::<_, ()>(())).unwrap());
    assert_eq!(
        peak, 0,
        "typed node reference measurement must not own a path"
    );
    assert_eq!(
        node_metrics.compact_bytes,
        json_count(&crate::node_semantic_ref(id(40), graph(), node)).unwrap()
    );
    let (pin_metrics, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
        measure_pin_reference(id(40), graph(), node, pin, |_| Ok::<_, ()>(())).unwrap());
    assert_eq!(
        peak, 0,
        "typed pin reference measurement must not own a path"
    );
    assert_eq!(
        pin_metrics.compact_bytes,
        json_count(&crate::pin_semantic_ref(id(40), graph(), node, pin)).unwrap()
    );
    assert!(pin_metrics.path_bytes > node_metrics.path_bytes);
    assert!(pin_metrics.native_bytes > node_metrics.native_bytes);
}
#[test]
#[cfg(not(target_arch = "wasm32"))]
fn prepared_schema_upper_covers_every_exact_measure_callback_and_row() {
    let registry = BlueprintNodeRegistry::new();
    let raw_operations = raw_operations();
    let raw_segments: &[&[actions::OperationSource<'_>]] = &[&raw_operations];
    let actions = raw_schema(raw_segments);
    let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
    for template in NodeTemplate::ALL {
        let mut node = NodeData::new(NodeId::from_raw(id(43)), template);
        node.title = "a \"real\"\nUnicode 标题".into();
        if let NodeProperty::LibraryCall(call) = &mut node.property {
            call.parameter_overrides.insert(
                blueprint_definition::FieldId::from_raw(id(45)),
                blueprint_definition::AuthorValue::Text("opaque \"override\"\n".repeat(4096)),
            );
        }
        let source = make_source(
            &node,
            registry.definition(template),
            &actions,
            [1.25, -2., 300., 180.],
            json_count(&node).unwrap(),
        );
        let (upper, peak, _) = crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(||
            RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(())).unwrap());
        assert_eq!(
            peak, 0,
            "schema-only visitor emitted owning/scalar data for {template:?}"
        );
        let mut work = 0;
        let mut stage = 0;
        let measured = measure_node_row_prepared(&source, &prepared, &layout, |cost| {
            work += cost.work_units;
            stage += cost.staged_bytes;
            Ok::<_, ()>(())
        })
        .unwrap();
        let metrics = measured.metrics();
        assert!(
            work <= upper.measure_work_units,
            "template={template:?} work={work} upper={upper:?}"
        );
        assert!(
            stage <= upper.measure_staged_bytes,
            "template={template:?} stage={stage} upper={upper:?}"
        );
        assert!(
            metrics.native_bytes <= upper.native_bytes
                && metrics.compact_bytes <= upper.compact_bytes,
            "template={template:?} metrics={metrics:?} upper={upper:?}"
        );
        assert!(
            metrics.work_units <= upper.materialize_work_units,
            "template={template:?} metrics={metrics:?} upper={upper:?}"
        );
        let prepared_row = materialize_node_row(measured, |_| Ok::<_, ()>(())).unwrap();
        let plain = materialize_node_row(
            measure_node_row(&source, &layout, |_| Ok::<_, ()>(())).unwrap(),
            |_| Ok::<_, ()>(()),
        )
        .unwrap();
        assert_eq!(
            prepared_row, plain,
            "prepared source changed row {template:?}"
        );
    }
    let mut changed = actions;
    changed.identity.generation += 1;
    let node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::Float);
    let source = make_source(
        &node,
        registry.definition(node.template),
        &changed,
        [0.; 4],
        json_count(&node).unwrap(),
    );
    assert!(matches!(
        RowSchemaUpper::measure(&source, &prepared, &layout, |_| Ok::<_, ()>(())),
        Err(RowBuildError::Source("row action schema source changed"))
    ));
}
#[test]
fn cached_signature_bridge_keeps_unselected_nodes_allocation_free_and_rejects_missing_selected_source()
 {
    let registry = BlueprintNodeRegistry::new();
    let actions = actions::current_source(ActionSchemaFlavor::Behavior);
    let prepared = prepare_row_schema(actions, &layout, |_| Ok::<_, ()>(())).unwrap();
    let definition = BlueprintDefinition::new(match graph() {
        GraphTarget::Definition { definition, .. } => definition,
    });
    let mut node = NodeData::new(NodeId::from_raw(id(43)), NodeTemplate::LibraryCall);
    {
        let mut source = make_source(
            &node,
            registry.definition(node.template),
            &actions,
            [0.; 4],
            json_count(&node).unwrap(),
        );
        source.definition = Some(&definition);
        source.signature_lookup = Some(RowSignatureLookup {
            lookup: &definition,
            source_work: 128,
            source_temporary: 128,
        });
        let measured =
            measure_node_row_prepared(&source, &prepared, &layout, |_| Ok::<_, ()>(()))
                .unwrap();
        assert_eq!(measured.metrics().eligibility_work_units, 0);
        assert_eq!(measured.metrics().eligibility_temporary_bytes, 0);
    }
    let NodeProperty::LibraryCall(call) = &mut node.property else {
        unreachable!()
    };
    call.import = Some(blueprint_definition::LibraryImportId::from_raw(id(46)));
    call.function_id = "actually_missing_function".into();
    let mut source = make_source(
        &node,
        registry.definition(node.template),
        &actions,
        [0.; 4],
        json_count(&node).unwrap(),
    );
    source.definition = Some(&definition);
    source.signature_lookup = Some(RowSignatureLookup {
        lookup: &definition,
        source_work: 128,
        source_temporary: 128,
    });
    assert!(matches!(
        measure_node_row_prepared(&source, &prepared, &layout, |_| Ok::<_, ()>(())),
        Err(RowBuildError::Source(
            "selected node eligibility source is missing from the matched signature cache"
        ))
    ));
}
