use super::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator};
use cell_project::{ProjectDomainPrepareContext, ProjectEditCursor};
fn fixture() -> (
    AssetId,
    Arc<dyn ProjectDomainWorkingState>,
    SemanticActionRequest,
    ProjectDomainPrepareContext,
) {
    let mut ids = SequenceIdGenerator::new(924_000_000);
    let asset = ids.generate();
    let mut doc = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let graph = doc.main_graph;
    let d = doc.attachment.inline_definition_mut().unwrap();
    let ty = ids.generate();
    d.types.push(TypeDeclaration {
        id: ty,
        name: "Numbers".into(),
        body: TypeDeclarationKind::Array {
            element: PinType::Number,
            element_numeric: None,
            max_items: 256,
        },
    });
    let mut node = NodeData::new(ids.generate(), NodeTemplate::ArrayMake);
    node.property = NodeProperty::Collection(CollectionProperty {
        ty: Some(PinType::NamedType(ty)),
        count: 0,
        ..Default::default()
    });
    node.dynamic_pins = node_signature(d, graph, &node, &[]).unwrap();
    let pins = NamespacedIdGenerator::new(*node.id.as_raw());
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| pins.derive(format!("pin/{}", pin.id)))
        .collect();
    let node_id = node.id;
    let target = GraphTarget::Definition {
        definition: d.id,
        graph,
    };
    d.graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .push_node(node, [240., 0.]);
    let body = open_program(asset, &encode_program(&doc).unwrap())
        .unwrap()
        .unwrap();
    let request = SemanticActionRequest {
        request_id: ids.generate(),
        target: node_semantic_ref(asset.into_raw(), target, node_id),
        operation: name("blueprint.property_set"),
        arguments: BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.collection_count".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Integer(0)),
        ]),
        expected_revision: Some(0),
        dry_run: false,
    };
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    (asset, body, request, context)
}
#[test]
fn request_pin_growth_bounds_cover_format_array_and_builtin_hosts() {
    let (_, body, mut request, _) = fixture();
    let source = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let cache = source.signature_metrics.as_ref().unwrap();
    let (key, image) = source.image(&request.target).unwrap();
    let check =
        |node: &NodeData, projected: &crate::author_signature::ProjectedSignatureProperty<'_>| {
            let view = projected.view(blueprint_definition::SignatureNodeView::from(node));
            let shape = cache.shape(key.0, view).unwrap();
            let emitted = cache.recipe(key.0, view).unwrap().emit().unwrap();
            assert_eq!(shape.pins, emitted.len() as u64);
            assert_eq!(
                shape.id_bytes,
                emitted.iter().map(|pin| pin.id.len() as u64).sum::<u64>()
            );
            assert_eq!(
                shape.label_bytes,
                emitted
                    .iter()
                    .map(|pin| pin.label.len() as u64)
                    .sum::<u64>()
            );
            shape
        };
    for count in [0, 1, 256] {
        let value = SemanticValue::Integer(count);
        request
            .arguments
            .insert(name("blueprint.property_value"), value.clone());
        let projected = crate::author_signature::project_signature_property(
            &image.node,
            "blueprint.collection_count",
            &value,
        )
        .unwrap();
        assert_eq!(
            property_signature_upper(source, &request).unwrap(),
            check(&image.node, &projected)
        );
    }
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Number(2.));
    assert!(property_signature_upper(source, &request).is_err());
    request.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.title".into()),
    );
    request.arguments.insert(
        name("blueprint.property_value"),
        SemanticValue::Text("new title".into()),
    );
    assert_eq!(
        property_signature_upper(source, &request).unwrap(),
        Default::default()
    );
    // The initial graph has no Format node. Its static proof comes from the
    // actual prepared registry and remains available for a subsequently added
    // declaration, without rebuilding a template/name fee table.
    let format = NodeData::new(
        cell_id::SystemIdGenerator.generate(),
        NodeTemplate::FormatText,
    );
    for value in [SemanticValue::Integer(8), SemanticValue::Number(8.)] {
        let projected = crate::author_signature::project_signature_property(
            &format,
            "blueprint.arguments",
            &value,
        )
        .unwrap();
        check(&format, &projected);
    }
    let convert = NodeData::new(cell_id::SystemIdGenerator.generate(), NodeTemplate::Convert);
    let projected = crate::author_signature::project_signature_property(
        &convert,
        "blueprint.conversion_type",
        &SemanticValue::Text("number".into()),
    )
    .unwrap();
    check(&convert, &projected);
    for signature in cache.host_lease().signatures() {
        let template = match signature.operation.kind() {
            HostOperationKind::Query => NodeTemplate::HostQuery,
            HostOperationKind::Command => NodeTemplate::HostCommand,
            HostOperationKind::Task => NodeTemplate::HostTask,
        };
        let mut node = NodeData::new(cell_id::SystemIdGenerator.generate(), template);
        node.property = NodeProperty::HostCall(HostCallProperty {
            operation: Some(signature.operation),
            version: signature.version,
        });
        let shape = cache
            .shape(key.0, blueprint_definition::SignatureNodeView::from(&node))
            .unwrap();
        let emitted = cache
            .recipe(key.0, blueprint_definition::SignatureNodeView::from(&node))
            .unwrap()
            .emit()
            .unwrap();
        assert_eq!(shape.pins, emitted.len() as u64);
    }
    assert!(size_of::<CreateProfiles>() <= size_of::<BTreeMap<String, CreateProfile>>());
    let empty = CreateProfiles::default();
    assert!(empty.is_empty());
    assert_eq!(profiles_native(&empty).unwrap(), 0);
}

#[test]
fn replay_collection_type_fee_uses_frozen_before_arity() {
    let (_, body, mut request, _) = fixture();
    request.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.collection_type".into()),
    );
    let source = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
    let (_, target, node) = parse_node_target(&request.target).unwrap();
    let (_, author) = source.image(&request.target).unwrap();
    let NodeProperty::Collection(property) = &author.node.property else {
        unreachable!()
    };
    request.arguments.insert(
        name("blueprint.property_value"),
        crate::public_interface::pin_type_semantic(property.ty.unwrap()),
    );

    let mut image = serde_json::json!({"before": source.topology_image(target).unwrap()});
    let data = image["before"]["data"]["nodes"].as_array_mut().unwrap();
    let value = data
        .iter_mut()
        .find(|value| value["id"] == serde_json::to_value(node).unwrap())
        .unwrap();
    value["property"]["value"]["count"] = serde_json::json!(256);
    // The current author's count is zero. A hostile before-image still cannot
    // borrow its fee, even when exact replay will reject the forged after-image.
    assert_eq!(property_signature_upper(source, &request).unwrap().pins, 1);
    assert_eq!(
        property_signature_value(source, &serde_json::to_value(&request).unwrap(), &image)
            .unwrap()
            .pins,
        257
    );
    let pins = image["before"]["data"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == serde_json::to_value(node).unwrap())
        .unwrap()["pins"]
        .as_array()
        .unwrap()
        .len();
    let uuid = node.as_raw().as_uuid();
    for text in [
        format!("bpnode:{}", uuid.to_string().to_uppercase()),
        format!("bpnode:{}", uuid.simple()),
        format!("bpnode:{}", uuid.braced()),
        format!("bpnode:{}", uuid.urn()),
    ] {
        assert_eq!(
            serde_json::from_value::<NodeId>(serde_json::json!(text)).unwrap(),
            node
        );
        let mut alternate = image.clone();
        let nodes = alternate["before"]["data"]["nodes"].as_array_mut().unwrap();
        let row = nodes
            .iter_mut()
            .find(|n| n["id"] == serde_json::to_value(node).unwrap())
            .unwrap();
        row["id"] = serde_json::json!(text);
        let raw = serde_json::to_value(&request).unwrap();
        assert!(property_old_pins_value(&raw, &alternate) >= pins);
        assert_eq!(
            property_signature_value(source, &raw, &alternate)
                .unwrap()
                .pins,
            257
        );
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn array_count_0_1_256_prepaid_growth_dominates_receipt_native_and_allocator_peak() {
    for count in [0, 1, 256] {
        let (asset, body, mut request, context) = fixture();
        request.arguments.insert(
            name("blueprint.property_value"),
            SemanticValue::Integer(count),
        );
        let source = body.as_any().unwrap().downcast_ref::<Working>().unwrap();
        let wire = json_len(&request) as u64;
        let upper = prepare_upper(source, &request, wire).unwrap();
        assert!(
            upper.work_units <= 256 << 20
                && upper.staged_bytes <= 64 << 20
                && upper.resident_bytes <= 64 << 20,
            "count={count} upper={upper:?}"
        );
        let (result, peak, total) =
            super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
                body.prepare_action_with_context(asset, 0, &request, Some(&context))
            });
        let result = result.unwrap().unwrap();
        let receipt = sum(&[
            native(&result.delta, true).unwrap(),
            native(&result.diff, true).unwrap(),
            native(&result.reverse_diff, true).unwrap(),
            size_of::<ProjectDomainDeltaResult>() as u64,
        ])
        .unwrap();
        assert!(
            receipt <= upper.resident_bytes,
            "count={count} receipt={receipt} upper={upper:?}"
        );
        assert!(
            peak as u64 <= upper.staged_bytes,
            "count={count} peak={peak} cumulative={total} upper={upper:?}"
        );
        println!(
            "PROPERTY_GROWTH count={count} receipt_native={receipt} allocator_peak={peak} cumulative_allocated={total} work={} stage={} resident={}",
            upper.work_units, upper.staged_bytes, upper.resident_bytes
        );
        if count > 0 {
            let bytes = json_len(&result.delta) as u64;
            let transition = transition_upper(source, &result.delta, bytes, false).unwrap();
            assert!(
                transition.work_units <= 256 << 20
                    && transition.staged_bytes <= 64 << 20
                    && transition.resident_bytes <= 64 << 20,
                "count={count} transition={transition:?}"
            );
            let next = body.transition(&result.delta, false).unwrap();
            assert!(
                next.retained_root_upper_bound().unwrap()
                    <= source.retained_native + transition.resident_bytes
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn builtin_host_inventory_cold_shape_and_native_probe() {
    let ((specs, inventory), peak, total) =
        super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
            let specs = blueprint::builtin_operation_specs();
            let inventory = behavior::host_operation_inventory(&specs).unwrap();
            (specs, SemanticValue::List(inventory))
        });
    fn shape(value: &SemanticValue, depth: usize, out: &mut [usize; 8]) {
        out[0] += 1;
        out[3] = out[3].max(depth);
        match value {
            SemanticValue::Text(text) => {
                out[1] += text.len();
                out[7] += 1;
            }
            SemanticValue::List(values) => {
                out[4] += 1;
                out[6] += values.len();
                for value in values {
                    shape(value, depth + 1, out)
                }
            }
            SemanticValue::Object(values) => {
                out[5] += 1;
                assert!((2..=5).contains(&values.len()));
                out[2] += values.len();
                for (key, value) in values {
                    out[1] += key.as_str().len();
                    shape(value, depth + 1, out)
                }
            }
            SemanticValue::Reference(_) => {
                panic!("static host inventory unexpectedly contains Ref")
            }
            _ => {}
        }
    }
    let mut observed = [0; 8];
    shape(&inventory, 0, &mut observed);
    println!(
        "BUILTIN_INVENTORY ops={} values={} string_bytes={} map_entries={} depth={} native={} json={} allocator_peak={} cumulative={}",
        specs.len(),
        observed[0],
        observed[1],
        observed[2],
        observed[3],
        native(&inventory, false).unwrap(),
        json_len(&inventory),
        peak,
        total
    );
    assert_eq!(observed, [877, 14_478, 652, 4, 109, 224, 224, 490]);
    let ports: usize = specs.iter().map(|s| s.inputs.len() + s.outputs.len()).sum();
    let cost = catalog_cost::build(&blueprint::BuiltinHostCatalog, &mut |_| Ok(())).unwrap();
    assert_eq!(specs.len() as u64, cost.actual.operations);
    assert_eq!(ports as u64, cost.actual.ports);
    assert_eq!(observed[1] as u64, cost.inventory.string_bytes);
    assert_eq!(observed[2] as u64, cost.inventory.keys);
    assert_eq!(observed[4] as u64, cost.inventory.lists);
    assert_eq!(observed[5] as u64, cost.inventory.objects);
    assert_eq!(observed[6] as u64, cost.inventory.elements);
    assert_eq!(observed[7] as u64, cost.inventory.texts);
    let mut nominal = 0;
    for spec in &specs {
        for port in spec.inputs.iter().chain(&spec.outputs) {
            assert!(
                port.name.len() as u64 <= cost.actual.max_port_name_bytes,
                "operation={:?} name={:?} type={:?}",
                spec.operation,
                port.name,
                port.ty
            );
            if let blueprint::ValueType::Typed(key) = &port.ty {
                nominal += 1;
                assert_eq!(
                    spec.operation,
                    blueprint::HostOperation::UiPlotSetAnnotations
                );
                assert_eq!(port.name, "items");
                assert_eq!(
                    &port.ty,
                    &blueprint::plot_protocol::annotation_snapshot_type()
                );
                let blueprint::TypeSource::Library(source) = &key.source else {
                    panic!("Plot must have exact library provenance")
                };
                assert_eq!(source.identity().id, "org.cell.plot");
                assert_eq!(source.identity().version, "1.0.0");
                assert_eq!(
                    source.identity().namespace.to_string(),
                    blueprint::plot_protocol::NAMESPACE
                );
                assert_eq!(source.contract_version(), "1");
                assert_eq!(
                    source.contract_digest(),
                    blueprint::plot_protocol::TYPE_DIGEST
                );
                assert_eq!(
                    source.publication(),
                    &blueprint::LibraryTypePublication::Builtin {
                        release: "cell-plot-1".into(),
                        targets: vec![
                            blueprint_definition::function_library::LibraryTarget::Native,
                            blueprint_definition::function_library::LibraryTarget::Web
                        ],
                    }
                );
                assert_eq!(source.package_source(), None);
                assert!(source.retained_bytes() as u64 <= cost.actual.retained_source_bytes);
            }
        }
    }
    assert_eq!(nominal, 1);
    let upper = cost.full_property(1).unwrap();
    assert!(peak as u64 <= upper.staged_bytes);
    assert!(total as u64 <= upper.work_units);
    println!(
        "BUILTIN_INVENTORY_FORMULA single_native={} bound={upper:?}",
        cost.inventory_native().unwrap()
    );
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn replay_fee_accessors_cover_owning_graph_node_property_and_value_sequences() {
    let (asset, original, mut request, context) = fixture();
    let mut document = decode_program(&original.encode()).unwrap();
    let graph = document.main_graph;
    let (_, _, collection) = parse_node_target(&request.target).unwrap();
    let definition = document.attachment.inline_definition_mut().unwrap();
    let definition_id = definition.id;
    let selected_type = definition.types[0].id;
    let mut ids = SequenceIdGenerator::new(931_000_000);
    let mut format = NodeData::new(ids.generate(), NodeTemplate::FormatText);
    let output = format.pins.pop().unwrap();
    format.format_text_arguments = 2;
    format.pins.push(ids.generate());
    format.pins.push(output);
    let target = format.id;
    let target_pin = format.pins[2];
    let source = NodeData::new(ids.generate(), NodeTemplate::Float);
    let edge = ConnectionData {
        from_node: source.id,
        from_pin: source.pins[0],
        to_node: target,
        to_pin: target_pin,
    };
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.push_node(format, [240., 240.]);
    data.push_node(source, [0., 240.]);
    data.connections.push(edge.clone());
    let id = ids.generate();
    data.presentation.routes.insert(
        id,
        blueprint_definition::WireRoute {
            id,
            connection: edge,
            points: (0..64).map(|n| [n as f32, n as f32 + 1.]).collect(),
            name: Some("old route name ".repeat(64)),
        },
    );
    let before = encode_program(&document).unwrap();
    let state = open_program(asset, &before).unwrap().unwrap();
    request.target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition_id,
            graph,
        },
        target,
    );
    request.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.arguments".into()),
    );
    request
        .arguments
        .insert(name("blueprint.property_value"), SemanticValue::Integer(1));
    let prepared = state
        .prepare_action_with_context(asset, 0, &request, Some(&context))
        .unwrap()
        .unwrap();
    let after = state.transition(&prepared.delta, false).unwrap();
    let current = after.as_any().unwrap().downcast_ref::<Working>().unwrap();
    assert_eq!(current.wires.as_ref().unwrap().edge_count(), 0);
    let mut sequence = prepared.delta.clone();
    for side in ["before", "after"] {
        let d = &mut sequence["property_topology"][side]["data"];
        for node in d["nodes"].as_array_mut().unwrap() {
            if node["property"]["kind"] == "collection" {
                let c = &node["property"]["value"];
                node["property"] = serde_json::json!([
                    "collection",
                    [c["ty"], c["field"], c["variant"], c["body"], c["count"]]
                ]);
            }
            *node = serde_json::json!([
                node["id"],
                node["template"],
                node["title"],
                node["enabled"],
                node["property"],
                node["format_text_arguments"],
                node["pins"],
                node.get("dynamic_pins")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!([]))
            ]);
        }
        let p = &mut d["presentation"];
        for route in p["routes"].as_object_mut().unwrap().values_mut() {
            *route = serde_json::json!([
                route["id"],
                route["connection"],
                route["points"],
                route["name"]
            ]);
        }
        *p = serde_json::json!([
            p["nodes"],
            p["comments"],
            p["groups"],
            p["group_pins"],
            p["routes"]
        ]);
        *d = serde_json::json!([d["nodes"], d["connections"], d["presentation"]]);
    }
    let arguments = &mut sequence["property_topology"]["request"]["arguments"];
    arguments["blueprint.property_name"] = serde_json::json!(["text", "blueprint.arguments"]);
    arguments["blueprint.property_value"] = serde_json::json!(["integer", 1]);
    // This is an accepted spelling of the current owning DTO, not a new reader.
    property_topology::validate_persisted(asset, &sequence).unwrap();
    let patch = &sequence["property_topology"];
    assert_eq!(property_old_pins_value(&patch["request"], patch), 4);
    assert_eq!(
        property_signature_value(current, &patch["request"], patch)
            .unwrap()
            .pins,
        3
    );
    // The untouched ArrayMake is also a legitimate tuple-form NodeProperty;
    // its before count must remain visible when a selector computes arity.
    let mut selector = request.clone();
    selector.target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition_id,
            graph,
        },
        collection,
    );
    selector.arguments.insert(
        name("blueprint.property_name"),
        SemanticValue::Text("blueprint.collection_type".into()),
    );
    selector.arguments.insert(
        name("blueprint.property_value"),
        crate::public_interface::pin_type_semantic(PinType::NamedType(selected_type)),
    );
    assert_eq!(
        property_signature_value(current, &serde_json::to_value(&selector).unwrap(), patch)
            .unwrap()
            .pins,
        property_signature_upper(current, &selector).unwrap().pins
    );
    assert_eq!(
        property_relations::edges(current, Some(&sequence)).unwrap(),
        1
    );
    let restored = after.transition(&sequence, true).unwrap();
    assert_eq!(restored.encode(), before);
    let sequence_upper =
        transition_upper(current, &sequence, json_len(&sequence) as u64, true).unwrap();
    assert!(
        restored.retained_root_upper_bound().unwrap()
            <= current.retained_native + sequence_upper.resident_bytes
    );
    let raw_before = &sequence["property_topology"]["before"]["data"];
    let presentation = fee_field(raw_before, "presentation", 2).unwrap();
    let route = fee_field(presentation, "routes", 4)
        .unwrap()
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(
        fee_field(route, "points", 2)
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        64
    );
    assert_eq!(
        fee_field(route, "name", 3).unwrap().as_str().unwrap().len(),
        "old route name ".len() * 64
    );
    let (result, peak, allocated) =
        super::super::wire_patch::tests::noalloc_wire_hooks::measured_peak_bytes(|| {
            after.transition(&sequence, true)
        });
    assert!(result.is_ok());
    assert!(
        peak as u64 <= sequence_upper.staged_bytes,
        "peak={peak} upper={sequence_upper:?}"
    );
    assert!(
        allocated as u64 <= sequence_upper.work_units,
        "allocated={allocated} upper={sequence_upper:?}"
    );
}
