//! Same-thread allocator observations; this exercises the public adapter and
//! working-state entry points rather than the cost helpers in this module.
use super::*;
use crate::project_adapter::domain_full_oracle_tests::allocation_meter::{Sample, measure};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectDomainAdapter, ProjectDomainPreparationBudget, ProjectDomainPrepareContext,
    ProjectEditCursor,
};
use cell_semantics::SemanticValue as V;
#[derive(Default)]
struct Reservations {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for Reservations {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        self.work = add(self.work, w)?;
        self.stage = add(self.stage, s)?;
        self.resident = add(self.resident, r)?;
        Ok(())
    }
}
fn cover(label: &str, peak: u64, stage: u64, retained: u64, s: Sample) {
    assert!(
        s.allocated <= stage,
        "{label}: cumulative allocated={} > staged={stage}",
        s.allocated
    );
    assert!(
        s.peak <= peak,
        "{label}: observed peak={} > resident={peak}",
        s.peak
    );
    assert!(
        s.live <= retained,
        "{label}: observed retained={} > returned={retained}",
        s.live
    );
}
#[test]
fn exact_open_and_local_records_cover_actual_return_peak_and_cumulative_allocation() {
    for count in [1usize, 128] {
        let mut ids = SequenceIdGenerator::new(0x61225);
        let asset = ids.generate();
        let adapter = crate::UiProjectAdapter::new();
        adapter
            .prepare_environment(&mut Reservations::default())
            .unwrap();
        let mut doc = adapter
            .decode_layout(&adapter.create_document(asset).unwrap())
            .unwrap();
        let parent = doc.root;
        let slot = cell_ui_eui::with_author_registry(|r| doc.default_slot(parent, r)).unwrap();
        for i in 1..count {
            let mut n = UiLayoutNode::new_with_id("Label", ids.generate());
            n.name = format!("item-{i}");
            doc.nodes
                .get_mut(&parent)
                .unwrap()
                .children
                .push(cell_ui::ChildLink {
                    child: n.id,
                    public_slot: None,
                    slot,
                });
            doc.nodes.insert(n.id, n);
        }
        let bytes = adapter.encode_layout(&doc).unwrap();
        let mut reservations = Reservations::default();
        let (opening, scan) = measure(|| {
            adapter
                .working_state_open_upper_bound(asset, &bytes, &mut reservations)
                .unwrap()
                .unwrap()
        });
        cover(
            "existing source quote",
            reservations.resident,
            reservations.stage,
            0,
            scan,
        );
        // Actual exact Full: input validation, typed open and canonical source
        // verification (the UI canonical codec itself checks its input).
        let (body, opened) = measure(|| {
            adapter.validate_document(&bytes).unwrap();
            let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
            adapter.validate_document(&bytes).unwrap();
            let canonical = adapter.canonical_image_bytes(asset, &bytes).unwrap();
            adapter.validate_document(&canonical).unwrap();
            state
        });
        cover(
            "exact Full",
            opening.resident_bytes,
            opening.staged_bytes,
            body.retained_root_upper_bound().unwrap(),
            opened,
        );
        assert!(opening.work_units >= bytes.len() as u64 * 5);
        let context = ProjectDomainPrepareContext::new(
            ids.generate(),
            asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
        );
        let make = |kind: &str, args: Vec<(&str, V)>| SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: crate::widget_ref(asset, parent),
            operation: kind.parse().unwrap(),
            expected_revision: Some(0),
            dry_run: false,
            arguments: args
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
        };
        let mut requests = vec![
            make(
                "ui.widget_create",
                vec![
                    ("ui.widget_kind", V::Text("Frame".into())),
                    ("ui.name", V::Text("added Frame".into())),
                ],
            ),
            make(
                "ui.property_set",
                vec![
                    ("ui.property_name", V::Text("name".into())),
                    ("ui.property_value", V::Text("renamed parent".into())),
                ],
            ),
            make(
                "ui.stylesheet_set",
                vec![(
                    "ui.stylesheet",
                    V::Text(".absent { color: #ff3344; }".into()),
                )],
            ),
        ];
        if let Some(first) = doc.nodes[&parent].children.first() {
            let source = first.child;
            let reference = V::Reference(Box::new(crate::widget_ref(asset, source)));
            let fragment = cell_ui_eui::with_author_registry(|registry| {
                let budget = LayoutBudget::default();
                doc.copy_fragment(&[source], registry, budget)
                    .unwrap()
                    .encode(registry, budget)
                    .unwrap()
            });
            requests.extend([
                make("ui.widget_paste", vec![("ui.fragment", V::Text(fragment))]),
                make("ui.widget_paste", vec![("ui.source", reference.clone())]),
                make(
                    "ui.widget_duplicate",
                    vec![("ui.nodes", V::List(vec![reference.clone(), reference]))],
                ),
            ]);
        }
        for request in requests {
            let size = serde_json::to_vec(&request).unwrap().len() as u64;
            let scratch = body.prepare_quote_scratch_upper(&request, size).unwrap();
            let (a, quote) = measure(|| {
                adapter
                    .typed_action_upper_bound(asset, body.as_ref(), 0, &request, size)
                    .unwrap()
                    .unwrap()
            });
            if !copy::handles(request.operation.as_str()) {
                assert_eq!(
                    scratch, 0,
                    "existing local quotes must stay allocation-free"
                );
            }
            cover("numeric prepare quote", scratch, scratch, 0, quote);
            let (value, prepared) = measure(|| {
                body.prepare_action_with_context(asset, 0, &request, Some(&context))
                    .unwrap()
                    .unwrap()
            });
            cover(
                request.operation.as_str(),
                a.resident_bytes,
                a.staged_bytes,
                a.resident_bytes,
                prepared,
            );
            assert!(a.work_units >= size);
            let size = serde_json::to_vec(&value.delta).unwrap().len() as u64;
            let written = serde_json::to_vec(&(&value.diff, &value.reverse_diff))
                .unwrap()
                .len() as u64;
            assert!(
                a.work_units >= size + written,
                "returned witnesses must be visited by prepare"
            );
            if copy::handles(request.operation.as_str()) {
                // The cause still asks the verifier to reconstruct the
                // forest. A shortened receipt must never lower this quote.
                let mut forged = value.delta.clone();
                forged["plan"]["records"]["steps"] = serde_json::json!([]);
                let truncated = serde_json::to_vec(&forged).unwrap().len() as u64;
                assert!(
                    body.transition_budget_upper_bound(&forged, false, truncated)
                        .is_err()
                );
            }
            let mut current = body.clone();
            for reverse in [false, true] {
                let scratch = current
                    .transition_quote_scratch_upper(&value.delta, reverse, size)
                    .unwrap();
                let (t, q) = measure(|| {
                    current
                        .transition_budget_upper_bound(&value.delta, reverse, size)
                        .unwrap()
                        .unwrap()
                });
                if !copy::handles(request.operation.as_str()) {
                    assert_eq!(
                        scratch, 0,
                        "existing local replay quotes must stay allocation-free"
                    );
                }
                cover("numeric transition quote", scratch, scratch, 0, q);
                let (next, observed) =
                    measure(|| current.transition(&value.delta, reverse).unwrap());
                cover(
                    request.operation.as_str(),
                    t.peak.resident_bytes,
                    t.peak.staged_bytes,
                    t.retained_resident_bytes.unwrap(),
                    observed,
                );
                assert!(t.peak.work_units >= size);
                eprintln!(
                    "UI_RECORD_AXES nodes={count} op={} reverse={reverse} input={size} quote_work={} allocated={}/{} peak={}/{} retained={}/{}",
                    request.operation,
                    t.peak.work_units,
                    observed.allocated,
                    t.peak.staged_bytes,
                    observed.peak,
                    t.peak.resident_bytes,
                    observed.live,
                    t.retained_resident_bytes.unwrap()
                );
                current = next;
            }
            assert_eq!(
                current.encode(),
                bytes,
                "original canonical size/fields are recovered"
            );
        }
        eprintln!(
            "UI_OPEN_AXES nodes={count} bytes={} quote_alloc={}/{} open_work={} open_stage={}/{} open_peak={}/{} root={}/{}",
            bytes.len(),
            scan.allocated,
            reservations.stage,
            opening.work_units,
            opened.allocated,
            opening.staged_bytes,
            opened.peak,
            opening.resident_bytes,
            opened.live,
            body.retained_root_upper_bound().unwrap()
        );
    }
}

/// This is a metering fixture for a single subtree retirement, not the scale
/// project's authoring recipe. Build the function through its actual command;
/// seed two caller-owned links to exercise the exact inverse record payloads.
#[test]
fn tree_retirement_with_curve_and_binding_repays_both_directions() {
    use blueprint_definition::{BindingDeclaration, BindingKind, PinType};
    let mut ids = SequenceIdGenerator::new(0x630310);
    let asset = ids.generate();
    let adapter = crate::project_adapter::prepared_test_adapter();
    let raw = adapter.create_document(asset).unwrap();
    let mut doc = adapter.decode_layout(&raw).unwrap();
    let plot = ids.generate();
    let mut n = UiLayoutNode::new_with_id("Plot", plot);
    n.name = "curve target".into();
    let slot = cell_ui_eui::with_author_registry(|reg| doc.default_slot(doc.root, reg)).unwrap();
    doc.nodes
        .get_mut(&doc.root)
        .unwrap()
        .children
        .push(cell_ui::ChildLink {
            public_slot: None,
            child: plot,
            slot,
        });
    doc.nodes.insert(plot, n);
    let base = adapter.encode_layout(&doc).unwrap();
    let mut state = adapter.open_working_state(asset, &base).unwrap().unwrap();
    let ctxt = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    let mut issue = |revision, target, kind: &str, args: Vec<(&str, V)>| {
        let req = SemanticActionRequest {
            request_id: ids.generate(),
            expected_revision: Some(revision),
            dry_run: false,
            target,
            operation: kind.parse().unwrap(),
            arguments: args
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v))
                .collect(),
        };
        let prepared = state
            .prepare_action_with_context(asset, revision, &req, Some(&ctxt))
            .unwrap()
            .unwrap();
        state = state.transition(&prepared.delta, false).unwrap();
        adapter.decode_layout(&state.encode()).unwrap()
    };
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .id;
    let port = |s: &str| {
        V::Object(BTreeMap::from([
            ("behavior.name".parse().unwrap(), V::Text(s.into())),
            (
                "behavior.type".parse().unwrap(),
                blueprint_editor::public_interface::pin_type_semantic(PinType::Number),
            ),
        ]))
    };
    let mut doc = issue(
        0,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), definition),
        "behavior.function_create",
        vec![
            ("behavior.name", V::Text("sample".into())),
            ("behavior.inputs", V::List(vec![port("x")])),
            ("behavior.outputs", V::List(vec![port("y")])),
            ("behavior.pure", V::Bool(true)),
        ],
    );
    let a = doc.attachment.as_mut().unwrap();
    let blueprint_definition::BehaviorSource::Inline { definition } = &mut a.source else {
        unreachable!()
    };
    let binding = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        kind: BindingKind::LocalTarget,
        name: "tracked widget".into(),
    });
    a.slot.targets.insert(
        binding,
        crate::behavior::UiBehaviorTarget::Widget { node: plot },
    );
    let f = definition
        .interfaces
        .iter()
        .find(|i| i.name == "sample")
        .unwrap();
    doc.plot_curves.push(cell_ui::plot::PlotCurveBinding {
        version: 1,
        id: ids.generate(),
        definition: definition.id,
        target: plot,
        behavior_slot: a.slot_id,
        function: f.id,
        x: f.inputs[0].id,
        y: f.outputs[0].id,
        valid: None,
        parameters: BTreeMap::new(),
        label: "held curve".into(),
        color: [1., 0., 0., 1.],
        domain: None,
    });
    let bytes = adapter.encode_layout(&doc).unwrap();
    let mut reservations = Reservations::default();
    let (opening, scan) = measure(|| {
        adapter
            .working_state_open_upper_bound(asset, &bytes, &mut reservations)
            .unwrap()
            .unwrap()
    });
    cover(
        "linked opening preflight",
        reservations.resident,
        reservations.stage,
        0,
        scan,
    );
    let (source, opened) = measure(|| {
        adapter.validate_document(&bytes).unwrap();
        let root = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        adapter.validate_document(&bytes).unwrap();
        let canonical = adapter.canonical_image_bytes(asset, &bytes).unwrap();
        adapter.validate_document(&canonical).unwrap();
        root
    });
    cover(
        "linked exact Full",
        opening.resident_bytes,
        opening.staged_bytes,
        source.retained_root_upper_bound().unwrap(),
        opened,
    );

    let request = SemanticActionRequest {
        request_id: ids.generate(),
        expected_revision: Some(0),
        dry_run: false,
        target: crate::widget_ref(asset, plot),
        operation: "ui.widget_delete".parse().unwrap(),
        arguments: BTreeMap::new(),
    };
    let input = serde_json::to_vec(&request).unwrap().len() as u64;
    let (a, scan) = measure(|| {
        adapter
            .typed_action_upper_bound(asset, source.as_ref(), 0, &request, input)
            .unwrap()
            .unwrap()
    });
    assert_eq!(scan.allocated, 0);
    let (prepared, observed) = measure(|| {
        source
            .prepare_action_with_context(asset, 0, &request, Some(&ctxt))
            .unwrap()
            .unwrap()
    });
    cover(
        "delete linked Plot",
        a.resident_bytes,
        a.staged_bytes,
        a.resident_bytes,
        observed,
    );
    let plan = &prepared.delta["plan"];
    assert_eq!(plan["retired_curves"].as_array().unwrap().len(), 1);
    assert_eq!(plan["unbind"]["records"].as_array().unwrap().len(), 1);
    let input = serde_json::to_vec(&prepared.delta).unwrap().len() as u64;
    let mut s = source;
    for reverse in [false, true] {
        let (t, scan) = measure(|| {
            s.transition_budget_upper_bound(&prepared.delta, reverse, input)
                .unwrap()
                .unwrap()
        });
        assert_eq!(scan.allocated, 0);
        let (n, observed) = measure(|| s.transition(&prepared.delta, reverse).unwrap());
        cover(
            "linked Plot transition",
            t.peak.resident_bytes,
            t.peak.staged_bytes,
            t.retained_resident_bytes.unwrap(),
            observed,
        );
        s = n;
    }
    assert_eq!(s.encode(), bytes);
}
