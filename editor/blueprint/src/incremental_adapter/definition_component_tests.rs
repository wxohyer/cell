//! Component-only tests. Host/Slot/Plot composition and persistent cold authority
//! remain owner-domain gates; an in-memory component does not grant those proofs.
use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectDomainPreparationBudget, ProjectDomainPrepareContext, ProjectEditCursor,
};

#[derive(Default)]
struct Meter {
    charges: [u64; 3],
    limits: Option<[u64; 3]>,
}
impl ProjectDomainPreparationBudget for Meter {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        let next = [
            self.charges[0].checked_add(w),
            self.charges[1].checked_add(s),
            self.charges[2].checked_add(r),
        ];
        let next = next.map(|v| v.unwrap());
        if self
            .limits
            .is_some_and(|limit| next.iter().zip(limit).any(|(got, max)| *got > max))
        {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::BudgetExceeded,
                "component test admission",
            ));
        }
        self.charges = next;
        Ok(())
    }
}
struct Fixture {
    env: BlueprintDefinitionEnvironment,
    root: BlueprintWorkingDefinition,
    asset: AssetId,
    target: GraphTarget,
    source: Vec<u8>,
    nodes: [NodeData; 3],
    context: ProjectDomainPrepareContext,
}
fn fixture() -> Fixture {
    let mut ids = SequenceIdGenerator::new(0x3dc908);
    let asset: AssetId = ids.generate();
    let mut body = behavior::deterministic_initial_behavior::<(), ()>(asset.into_raw());
    let nodes = [
        NodeData::new(ids.generate(), NodeTemplate::Float),
        NodeData::new(ids.generate(), NodeTemplate::Add),
        NodeData::new(ids.generate(), NodeTemplate::FormatText),
    ];
    for node in &nodes {
        body.definition.graphs[0]
            .data
            .push_node(node.clone(), [40., 80.]);
    }
    let target = GraphTarget::Definition {
        definition: body.definition.id,
        graph: body.definition.graphs[0].id,
    };
    let source = serde_json::to_vec_pretty(&body.definition).unwrap();
    let env = BlueprintDefinitionEnvironment::default();
    let mut meter = Meter::default();
    env.prepare(&mut meter).unwrap();
    let upper = env.opening_upper(&source, &mut meter).unwrap();
    assert!(upper.work_units > 0 && upper.staged_bytes > 0 && upper.resident_bytes > 0);
    let root = env.open(asset, &source).unwrap();
    let context = ProjectDomainPrepareContext::new(
        ids.generate(),
        asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 0,
        },
    );
    Fixture {
        env,
        root,
        asset,
        target,
        source,
        nodes,
        context,
    }
}
fn request(
    _f: &Fixture,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target,
        operation: name(operation),
        arguments: args,
        expected_revision: Some(0),
        dry_run: false,
    }
}
fn quoted_apply(
    f: &Fixture,
    q: &SemanticActionRequest,
) -> (ProjectDomainDeltaResult, BlueprintWorkingDefinition) {
    let wire = serde_json::to_vec(q).unwrap().len() as u64;
    let quote = f
        .root
        .prepare_upper(q, wire)
        .unwrap()
        .expect("native component quote");
    assert!(quote.work_units > 0 && quote.staged_bytes > 0 && quote.resident_bytes > 0);
    COUNTS.with(|c| c.set((0, 0)));
    let prepared = f.root.prepare(0, q, Some(&f.context)).unwrap().unwrap();
    validate_definition_record_delta(f.asset, &prepared.delta).unwrap();
    assert!(!prepared.diff.changes.is_empty() && !prepared.reverse_diff.changes.is_empty());
    let transition = f
        .root
        .transition_upper(
            &prepared.delta,
            false,
            serde_json::to_vec(&prepared.delta).unwrap().len() as u64,
        )
        .unwrap()
        .unwrap();
    assert!(
        transition.peak.work_units > 0
            && transition.peak.staged_bytes > 0
            && transition.peak.resident_bytes > 0
    );
    let after = f.root.transition(&prepared.delta, false).unwrap();
    let back = after.transition(&prepared.delta, true).unwrap();
    assert_eq!(
        COUNTS.with(|c| c.get()),
        (0, 0),
        "component prepare and both reducers do not encode/decode a complete host"
    );
    assert_eq!(
        serde_json::to_value(back.materialize()).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&f.source).unwrap()
    );
    (prepared, after)
}
#[test]
fn definition_component_node_birth_current_members_inverse_and_cold_source_are_exact() {
    let f = fixture();
    let q = request(
        &f,
        graph_semantic_ref(f.asset.into_raw(), f.target),
        "blueprint.node_create",
        BTreeMap::from([
            (
                name("blueprint.node_kind"),
                SemanticValue::Text(
                    BlueprintNodeRegistry::new()
                        .definition(NodeTemplate::Float)
                        .kind
                        .to_string(),
                ),
            ),
            (name("blueprint.position_x"), SemanticValue::Number(-0.)),
            (name("blueprint.position_y"), SemanticValue::Number(53.)),
        ]),
    );
    assert!(
        f.root.prepare(0, &q, None).is_err(),
        "new identities require original command context"
    );
    let (prepared, after) = quoted_apply(&f, &q);
    assert!(prepared.delta.get("node_insert").is_some());
    let current = after.materialize();
    let original: BlueprintDefinition = serde_json::from_slice(&f.source).unwrap();
    assert_eq!(
        current.graphs[0].data.nodes.len(),
        original.graphs[0].data.nodes.len() + 1
    );
    let fresh: Vec<_> = current.graphs[0]
        .data
        .nodes
        .iter()
        .filter(|n| {
            !original.graphs[0]
                .data
                .nodes
                .iter()
                .any(|old| old.id == n.id)
        })
        .collect();
    assert_eq!(fresh.len(), 1);
    assert_eq!(fresh[0].template, NodeTemplate::Float);
    let encoded = serde_json::to_vec_pretty(&current).unwrap();
    let mut meter = Meter::default();
    f.env.opening_upper(&encoded, &mut meter).unwrap();
    let cold = f.env.open(f.asset, &encoded).unwrap();
    assert_eq!(
        serde_json::to_value(cold.materialize()).unwrap(),
        serde_json::to_value(&current).unwrap()
    );
    assert!(
        after.transition(&prepared.delta, false).is_err(),
        "duplicate old image must reject"
    );
    let mut foreign = prepared.delta.clone();
    foreign["asset"] =
        serde_json::to_value(cell_id::SystemIdGenerator.generate::<AssetId>()).unwrap();
    assert!(f.root.transition(&foreign, false).is_err());
}
#[test]
fn definition_component_pin_shape_preserves_survivors_and_wire_uses_complete_refs() {
    let f = fixture();
    let format = &f.nodes[2];
    let q = request(
        &f,
        node_semantic_ref(f.asset.into_raw(), f.target, format.id),
        "blueprint.property_set",
        BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.arguments".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Number(2.)),
        ]),
    );
    let (prepared, after) = quoted_apply(&f, &q);
    assert!(prepared.delta.get("pin_shape").is_some());
    let current = after.materialize();
    let pins = &current.graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.id == format.id)
        .unwrap()
        .pins;
    assert_eq!(&pins[..2], &format.pins[..2]);
    assert_eq!(pins[3], format.pins[2]);
    let pin = |node: &NodeData, direction: PinDirection| {
        let index = (0..node.pin_count())
            .find(|i| {
                node.pin(*i)
                    .is_some_and(|p| p.direction == direction && p.data_type == PinType::Number)
            })
            .unwrap();
        pin_semantic_ref(f.asset.into_raw(), f.target, node.id, node.pins[index])
    };
    let source = pin(&f.nodes[0], PinDirection::Output);
    let target = pin(&f.nodes[1], PinDirection::Input);
    let wire = request(
        &f,
        source,
        "blueprint.pin_connect",
        BTreeMap::from([(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(target)),
        )]),
    );
    let (delta, connected) = quoted_apply(&f, &wire);
    assert!(delta.delta.get("wire_patch").is_some());
    assert_eq!(connected.materialize().graphs[0].data.connections.len(), 1);
    let mut bad = wire;
    bad.target.kind = name("blueprint.node");
    assert!(f.root.prepare(0, &bad, Some(&f.context)).is_err());
}
#[test]
fn definition_component_quotes_admit_before_prepare_and_respect_each_axis() {
    let f = fixture();
    let q = request(
        &f,
        node_semantic_ref(f.asset.into_raw(), f.target, f.nodes[0].id),
        "blueprint.property_set",
        BTreeMap::from([
            (
                name("blueprint.property_name"),
                SemanticValue::Text("blueprint.value".into()),
            ),
            (name("blueprint.property_value"), SemanticValue::Number(9.)),
        ]),
    );
    let quote = f
        .root
        .prepare_upper(&q, serde_json::to_vec(&q).unwrap().len() as u64)
        .unwrap()
        .unwrap();
    let needed = [quote.work_units, quote.staged_bytes, quote.resident_bytes];
    for axis in 0..3 {
        assert!(needed[axis] > 0);
        let mut limits = needed;
        limits[axis] -= 1;
        let mut budget = Meter {
            limits: Some(limits),
            ..Meter::default()
        };
        assert!(budget.reserve(needed[0], needed[1], needed[2]).is_err());
        assert_eq!(budget.charges, [0, 0, 0]);
    }
    let mut denied = Meter {
        limits: Some([0, 0, 0]),
        ..Meter::default()
    };
    assert!(f.env.opening_upper(&f.source, &mut denied).is_err());
    let mut malformed = f.source.clone();
    malformed.push(b'x');
    assert!(f.env.open(f.asset, &malformed).is_err());
    assert_eq!(
        serde_json::to_value(f.root.materialize()).unwrap(),
        serde_json::from_slice::<serde_json::Value>(&f.source).unwrap()
    );
}
