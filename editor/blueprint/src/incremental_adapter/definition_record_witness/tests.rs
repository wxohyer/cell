use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectDomainPreparationBudget, ProjectDomainPrepareContext, ProjectEditCursor,
};
use wire_patch::tests::noalloc_wire_hooks::{measured, measured_peak_bytes};

struct Meter;
impl ProjectDomainPreparationBudget for Meter {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

#[test]
fn long_literal_growth_is_text_not_more_containers() {
    let value = |s: &str| serde_json::json!({"quoted":[s,{"id":7}],"n":false});
    let short = Shape::from_value(&value("a")).unwrap();
    assert_eq!(
        (
            short.objects,
            short.fields,
            short.arrays,
            short.items,
            short.strings
        ),
        (2, 3, 1, 2, 4)
    );
    let long_value = value(&"λ\n".repeat(32768));
    let long = Shape::from_value(&long_value).unwrap();
    let mut same = long;
    same.compact_bytes = short.compact_bytes;
    assert_eq!(short, same);
    assert_eq!(
        long.compact_bytes as usize,
        serde_json::to_vec(&long_value).unwrap().len()
    );
    let increment = long.upper().unwrap().staged_bytes - short.upper().unwrap().staged_bytes;
    // This field grows as one owned string and its encodings. Its extra
    // bytes cannot increase the count of JSON object/map nodes.
    assert!(increment < 64 * (long.compact_bytes - short.compact_bytes));
}

#[test]
fn witness_scope_cache_and_allocations_one_128_and_dense() {
    let env = BlueprintDefinitionEnvironment::default();
    env.prepare(&mut Meter).unwrap();
    let mut staged = Vec::new();
    for (count, dense) in [(1, false), (128, false), (128, true)] {
        let mut ids = SequenceIdGenerator::new(0x6def);
        let asset: AssetId = ids.generate();
        let mut def =
            behavior::deterministic_initial_behavior::<(), ()>(asset.into_raw()).definition;
        let mut node = NodeData::new(ids.generate(), NodeTemplate::Float);
        node.title = "witness source".into();
        let id = node.id;
        let pin = *node.pins.first().unwrap();
        let graph = &mut def.graphs[0];
        graph.data.push_node(node.clone(), [0., 0.]);
        for i in 1..count {
            let sink = NodeData::new(ids.generate(), NodeTemplate::Add);
            if dense {
                for (idx, to_pin) in sink.pins.iter().enumerate() {
                    if sink.pin(idx).is_some_and(|p| {
                        p.direction == PinDirection::Input && p.data_type == PinType::Number
                    }) {
                        graph.data.connections.push(ConnectionData {
                            from_node: id,
                            from_pin: pin,
                            to_node: sink.id,
                            to_pin: *to_pin,
                        });
                    }
                }
            }
            graph.data.push_node(sink, [i as f32 * 50., 140.]);
        }
        let graph = graph.id;
        let target = GraphTarget::Definition {
            definition: def.id,
            graph,
        };
        let source = serde_json::to_vec(&def).unwrap();
        env.opening_upper(&source, &mut Meter).unwrap();
        let before = env.open(asset, &source).unwrap();
        let record = Key::Node(graph, id);
        assert_eq!(
            before.record_shape(&record),
            Some(Shape::from_value(&node).unwrap())
        );
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target: node_semantic_ref(asset.into_raw(), target, id),
            operation: name("blueprint.property_set"),
            expected_revision: Some(0),
            dry_run: false,
            arguments: BTreeMap::from([
                (
                    name("blueprint.property_name"),
                    SemanticValue::Text("blueprint.title".into()),
                ),
                (
                    name("blueprint.property_value"),
                    SemanticValue::Text("new <λ>".into()),
                ),
            ]),
        };
        let request_bytes = serde_json::to_vec(&request).unwrap().len() as u64;
        let (quote, allocs) = measured(|| {
            before
                .record_witness_prepare_upper(&request, request_bytes)
                .unwrap()
        });
        assert_eq!(allocs, 0);
        let context = ProjectDomainPrepareContext::new(
            ids.generate(),
            asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
        );
        let prepared = before
            .prepare(0, &request, Some(&context))
            .unwrap()
            .unwrap();
        let delta = &prepared.delta;
        let paid_wire = serde_json::to_vec(delta).unwrap().len() as u64;
        let (transition, allocs) = measured(|| {
            before
                .record_witness_transition_upper(delta, paid_wire)
                .unwrap()
        });
        assert_eq!(allocs, 0);
        let after = before.transition(delta, false).unwrap();
        let (changes, peak, total) =
            measured_peak_bytes(|| before.record_changes(&after, delta).unwrap());
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].record, record);
        assert_eq!(
            changes[0].before.as_ref(),
            before.record_value(&record).unwrap().as_ref()
        );
        assert_eq!(
            changes[0].after.as_ref(),
            after.record_value(&record).unwrap().as_ref()
        );
        for upper in [quote, transition] {
            assert!(peak as u64 <= upper.resident_bytes && total as u64 <= upper.staged_bytes);
        }
        // Adding unrelated members can change the charged persistent path
        // height; it cannot increase the changed record's actual allocation.
        staged.push(total);
    }
    assert!(staged.iter().all(|n| *n <= staged[0] * 2 + 4096));
}
