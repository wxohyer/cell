//! Real accepted map/struct-sequence inputs must pay the same current-member
//! construction. The oracle is the owning decoder and its actual installed root.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainPreparationBudget;
use serde_json::{Value, json};

fn fixture() -> (AssetId, BlueprintProgramDocument) {
    let mut ids = SequenceIdGenerator::new(0x33c004);
    let asset = ids.generate();
    let mut document = decode_program(&crate::program_adapter::empty(asset).unwrap()).unwrap();
    let definition = document.attachment.inline_definition_mut().unwrap();
    let data = &mut definition.graphs[0].data;
    let ready = data.nodes[0].clone();
    let comment = ids.generate();
    let group = ids.generate();
    data.presentation.comments.insert(
        comment,
        CommentBox {
            id: comment,
            title: "large aux 文本 \"\\\n".repeat(4096),
            position: [-0., 0.],
            size: [500., 300.],
            color: [0., 0., 0., 1.],
            members: vec![ready.id],
        },
    );
    data.presentation.groups.insert(
        group,
        CollapsedGroup {
            id: group,
            title: "group aux 文本".repeat(1024),
            members: vec![ready.id],
            parent: None,
            position: [0., 0.],
            size: [600., 400.],
        },
    );
    data.presentation.group_pins.insert(
        group,
        vec![blueprint_definition::GroupPin {
            node: ready.id,
            pin: ready.pins[0],
        }],
    );
    (asset, document)
}
fn sequence(value: &mut Value, fields: &[&str]) {
    let mut fields_map = std::mem::take(value).as_object().unwrap().clone();
    let mut values = Vec::new();
    for field in fields {
        values.push(fields_map.remove(*field).unwrap_or_else(|| match *field {
            "types" | "locals" | "imports" | "library_imports" | "dynamic_pins" => json!([]),
            _ => Value::Null,
        }));
    }
    assert!(fields_map.is_empty(), "current DTO field inventory changed");
    *value = Value::Array(values);
}
fn spelling(document: &BlueprintProgramDocument, all_structs: bool) -> Vec<u8> {
    let mut value = serde_json::to_value(document).unwrap();
    let definition = &mut value["attachment"]["source"]["definition"];
    for graph in definition["graphs"].as_array_mut().unwrap() {
        let data = &mut graph["data"];
        let presentation = &mut data["presentation"];
        if all_structs {
            for comment in presentation["comments"]
                .as_object_mut()
                .unwrap()
                .values_mut()
            {
                sequence(
                    comment,
                    &["id", "title", "position", "size", "color", "members"],
                );
            }
            for group in presentation["groups"].as_object_mut().unwrap().values_mut() {
                sequence(
                    group,
                    &["id", "title", "members", "parent", "position", "size"],
                );
            }
            for pins in presentation["group_pins"]
                .as_object_mut()
                .unwrap()
                .values_mut()
            {
                for pin in pins.as_array_mut().unwrap() {
                    sequence(pin, &["node", "pin"]);
                }
            }
        }
        sequence(
            presentation,
            &["nodes", "comments", "groups", "group_pins", "routes"],
        );
        if all_structs {
            for node in data["nodes"].as_array_mut().unwrap() {
                sequence(
                    node,
                    &[
                        "id",
                        "template",
                        "title",
                        "enabled",
                        "property",
                        "format_text_arguments",
                        "pins",
                        "dynamic_pins",
                    ],
                );
            }
            sequence(data, &["nodes", "connections", "presentation"]);
            sequence(graph, &["locals", "id", "name", "data"]);
        }
    }
    if all_structs {
        for event in definition["events"].as_array_mut().unwrap() {
            sequence(event, &["host_event", "entry", "id", "name", "parameters"]);
        }
        for handler in definition["handlers"].as_array_mut().unwrap() {
            sequence(
                handler,
                &["id", "event", "graph", "entry", "target", "host_event"],
            );
        }
        sequence(
            definition,
            &[
                "types",
                "id",
                "graphs",
                "main_event_graph",
                "variables",
                "events",
                "interfaces",
                "handlers",
                "bindings",
                "imports",
                "library_imports",
            ],
        );
        sequence(&mut value["attachment"], &["slot_id", "source", "slot"]);
        sequence(
            &mut value,
            &["schema_id", "schema_version", "attachment", "main_graph"],
        );
    }
    serde_json::to_vec(&value).unwrap()
}
fn scan(bytes: &[u8]) -> Shape {
    let mut shape = Shape::default();
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    Seed {
        shape: &mut shape,
        depth: 0,
        array_item: false,
        points_array: false,
        current_members: false,
        place: CurrentPlace::Program,
    }
    .deserialize(&mut decoder)
    .unwrap();
    decoder.end().unwrap();
    shape
}
struct Gate {
    calls: usize,
    resident: u64,
}
impl cell_project::ProjectDomainPreparationBudget for Gate {
    fn reserve(&mut self, _: u64, _: u64, resident: u64) -> Result<(), ProjectCommandError> {
        self.calls += 1;
        self.resident = self.resident.checked_sub(resident).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "deny current root installation",
            )
        })?;
        Ok(())
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn accepted_struct_sequences_pay_current_aux_before_owning_decode() {
    let (asset, document) = fixture();
    let map = encode_program(&document).unwrap();
    let map_shape = scan(&map);
    assert!(
        map_shape.current_strings > 64 * 1024,
        "the large actual aux text is counted"
    );
    let expected_current =
        current_members::opening_upper(map_shape.current_items, map_shape.current_strings, 1)
            .unwrap();
    let path_stage = |raw: &[u8], shape: Shape| {
        let counts =
            signature_cache_budget::raw_program_counts_after_scan_reservation(raw).unwrap();
        current_members::opening_path_stage(
            counts.current_opening_rows(1),
            shape.current_presentation,
        )
        .unwrap()
    };
    let expected_stage = path_stage(&map, map_shape);
    assert!(expected_stage < expected_current.1);
    let retained = open_program(asset, &map).unwrap().unwrap();
    let environment = retained
        .as_any()
        .unwrap()
        .downcast_ref::<Working>()
        .unwrap()
        .base
        .environment
        .as_ref()
        .unwrap();
    for raw in [
        map.clone(),
        spelling(&document, false),
        spelling(&document, true),
    ] {
        assert_eq!(
            decode_program(&raw).unwrap(),
            document,
            "this is an already-supported owning spelling"
        );
        let shape = scan(&raw);
        assert_eq!(
            (shape.current_items, shape.current_strings),
            (map_shape.current_items, map_shape.current_strings)
        );
        let current =
            current_members::opening_upper(shape.current_items, shape.current_strings, 1).unwrap();
        assert_eq!(
            current, expected_current,
            "equivalent aux records receive equal independent fees"
        );
        assert_eq!(
            path_stage(&raw, shape),
            expected_stage,
            "both accepted wire spellings have identical typed paths"
        );
        let bound = opening_analysis(&raw, environment, |_| Ok(())).unwrap().0;
        let opened = open_program_with_environment(asset, &raw, environment.clone())
            .unwrap()
            .unwrap();
        let actual = opened.as_any().unwrap().downcast_ref::<Working>().unwrap();
        assert!(bound.resident_bytes >= actual.retained_native);
        assert!(current.0 >= actual.current_members.retained_native());
        #[cfg(not(target_arch = "wasm32"))]
        {
            use crate::program_adapter::incremental::wire_patch::tests::noalloc_wire_hooks::measured_allocated_bytes;
            let definition = document.attachment.inline_definition().unwrap();
            let (rebuilt, _, allocated) =
                measured_allocated_bytes(|| current_members::CurrentMembers::cold(definition));
            assert!(rebuilt.unwrap().exact_original(definition));
            assert!(
                allocated as u64 <= expected_stage + current.0,
                "current auxiliary indexes allocated {allocated}; paths {expected_stage}, payload {}",
                current.0
            );
        }
        assert_eq!(
            working_definition_from_state(opened.as_ref())
                .unwrap()
                .materialize(),
            *document.attachment.inline_definition().unwrap()
        );
        // The same predecode gate and cumulative reserve fail before invoking
        // owning open; the previously retained author root is untouched.
        let mut gate = Gate {
            calls: 0,
            resident: bound.resident_bytes - 1,
        };
        COUNTS.with(|c| c.set((0, 0)));
        let admitted = opening_upper(&raw, &mut gate, environment).unwrap();
        assert!(
            gate.reserve(
                admitted.work_units,
                admitted.staged_bytes,
                admitted.resident_bytes
            )
            .is_err()
        );
        assert!(gate.calls > 1);
        assert_eq!(COUNTS.with(|c| c.get()), (0, 0));
        assert_eq!(retained.encode(), map);
    }
    // NodeData and its Pin arrays have independent existing fees. Growing
    // those arrays must not fabricate additional auxiliary records/text.
    let mut nodes = document.clone();
    let mut ids = SequenceIdGenerator::new(0x33c005);
    for _ in 0..64 {
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Text);
        node.property = NodeProperty::Text("ordinary node text".repeat(1024));
        nodes.attachment.inline_definition_mut().unwrap().graphs[0]
            .data
            .push_node(node, [0., 0.]);
    }
    let ordinary = scan(&encode_program(&nodes).unwrap());
    assert_eq!(
        (ordinary.current_items, ordinary.current_strings),
        (map_shape.current_items, map_shape.current_strings)
    );
}
