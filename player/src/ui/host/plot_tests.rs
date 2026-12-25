//! Frozen Host operations over real retained Plot widgets and RunSession instances.
use super::*;
use crate::{ApplicationRun, prepared::*};
#[path = "../../../../blueprint/tests/support/numeric_program.rs"]
mod numeric;
fn fixture() -> (
    RuntimeUiHost,
    ApplicationRun<PreparedRunInput>,
    UiNodeId,
    blueprint_definition::VariableId,
    Vec<cell_ui::plot::PlotSeriesId>,
) {
    fixture_with_domain(None)
}
fn fixture_with_domain(
    domain: Option<[f64; 2]>,
) -> (
    RuntimeUiHost,
    ApplicationRun<PreparedRunInput>,
    UiNodeId,
    blueprint_definition::VariableId,
    Vec<cell_ui::plot::PlotSeriesId>,
) {
    let (raw, _) = crate::tests::fixture();
    let key = FrozenAssetKey {
        asset: db::AssetId::from_raw(raw.root.asset),
        pinned: raw.root.pinned.map(db::AssetRevisionId::from_raw),
    };
    let source = FrozenResourceRef {
        kind: ResourceKind::Ui,
        ..raw.assets[&raw.root].source
    };
    let node = cell_ui::UiLayoutNode::<FrozenResourceRef>::new("Plot");

    let node_id = node.id;
    let mut math = numeric::fixture();
    math.program.owner.project = raw.project;
    math.program.owner.resource = raw.root.asset;
    let variable = math.variable;
    // Two independently written coefficients make freezing a half-written
    // parameter tuple observable: y = a * b * x, initially a = b = 1.
    let second_parameter = SystemIdGenerator.generate();
    let second_variable = SystemIdGenerator.generate();
    math.program
        .variables
        .insert(second_variable, (ValueType::Float, Value::Float(1.)));
    math.program
        .entries
        .get_mut(&EntryKey::Function(math.selector.function))
        .unwrap()
        .inputs
        .push(EntryPort {
            id: second_parameter,
            name: "b".into(),
            ty: ValueType::Float,
        });
    let graph = Arc::make_mut(math.program.graphs.get_mut(&math.graph).unwrap());
    graph.add_node(Node::new(
        "b",
        NodeKind::Input {
            name: second_parameter.to_string(),
            ty: ValueType::Float,
        },
    ));
    graph.add_node(Node::new("mul_b", NodeKind::Mul));
    graph.connect("mul", "prod", "mul_b", "lhs").unwrap();
    graph.connect("b", "out", "mul_b", "rhs").unwrap();
    graph
        .connect("mul_b", "prod", "return", &math.selector.y.to_string())
        .unwrap();
    let slot = SystemIdGenerator.generate();
    let code_source = DefinitionSourceKey {
        definition: math.program.owner.definition,
        resource: source,
    };
    math.program.definition_source = Some(code_source);
    let plan = InstanceBindingPlan {
        binding_owner: BindingOwner {
            project: raw.project,
            asset: raw.root.asset,
            slot,
        },
        endpoint_source: source,
        definition_source: code_source,
        bindings: BTreeMap::new(),
        initial_values: BTreeMap::new(),
        variable_bindings: BTreeMap::new(),
        imports: BTreeMap::new(),
    };
    let curves: Vec<_> = (0..2)
        .map(|index| cell_ui::plot::PlotCurveBinding {
            version: cell_ui::plot::PLOT_BINDING_VERSION,
            id: SystemIdGenerator.generate(),
            target: node_id,
            behavior_slot: slot,
            definition: math.program.owner.definition,
            function: math.selector.function,
            x: math.selector.x,
            y: math.selector.y,
            valid: None,
            parameters: BTreeMap::from([
                (math.parameter, variable),
                (second_parameter, second_variable),
            ]),
            label: format!("curve{index}"),
            color: [0.2, 0.4, 0.8, 1.],
            domain,
            stroke_width: None,
            line_style: Default::default(),
        })
        .collect();
    let series = curves.iter().map(|curve| curve.id).collect();
    let mut root = cell_ui::UiLayoutNode::<FrozenResourceRef>::new("OverlayPanel");
    root.children.push(cell_ui::ChildLink {
        child: node_id,
        public_slot: None,
        slot: cell_ui::StoredSlot::Overlay {
            item: Default::default(),
            horizontal: cell_ui::StoredAlign::Stretch,
            vertical: cell_ui::StoredAlign::Stretch,
        },
    });
    let data = cell_ui::runtime::UiRuntimeData {
        plot_curves: curves,
        property_bindings: vec![],
        root: root.id,
        nodes: BTreeMap::from([(root.id, root), (node_id, node)]),
        stylesheet: String::new(),
        public_slots: BTreeMap::new(),
    };
    let registry = cell_ui_eui::author_registry();
    let document = super::super::prepared_scene::PreparedUiDocument::from_runtime_data(
        &data,
        1,
        Some(slot.into_raw()),
        &registry,
        cell_ui::LayoutBudget::default(),
    )
    .unwrap();
    let input = Arc::new(PreparedRunInput {
        published_content_id: None,
        installation: None,
        library_catalog: Arc::new(Vec::new()),
        function_libraries: Arc::default(),
        sync_functions: Arc::default(),
        frozen: Arc::new(PlayerResourceDirectory {
            project: db::ProjectId::from_raw(raw.project),
            root: key,
            assets: BTreeMap::from([(
                key,
                FrozenRunAsset {
                    key,
                    path: db::AssetPath::new("Main.ui").unwrap(),
                    kind: db::AssetKind::Custom("ui".into()),
                    fingerprint: db::BlobId::for_bytes(b"runtime-ui-gate"),
                    source: Some(source),
                    logical_bytes: 0,
                    audio: None,
                },
            )]),
            floating: BTreeMap::new(),
        }),
        entry: RunEntryKind::Ui,
        entry_policy: RuntimeEntryPolicy::ProjectMain,
        programs: BTreeMap::from([(key, Arc::new(math.program))]),
        binding_plans: BTreeMap::from([(key, plan)]),
        resources: vec![source],
        library_types: vec![],
        scenes: BTreeMap::new(),
        effects: BTreeMap::new(),
        ui_documents: BTreeMap::from([(key, Arc::new(document))]),
        constructor_overrides: BTreeMap::new(),
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: None,
        resource_retention: Vec::new(),
    });
    let mut host = RuntimeUiHost::new(
        input.clone(),
        registry,
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        Theme::default(),
    );
    let run = ApplicationRun::start(input, &mut host).unwrap();
    host.arrange(run.root_owner(), Vec2::new(480., 160.))
        .unwrap();
    (host, run, node_id, variable, series)
}
fn scope(run: &ApplicationRun<PreparedRunInput>) -> InvocationScope {
    let instance = run
        .root_instance()
        .expect("Plot fixture must install an actual compiled behavior");
    InvocationScope {
        run: instance.owner.run,
        owner: instance.owner,
        instance,
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    }
}
fn args(host: &RuntimeUiHost, scope: &InvocationScope, node: UiNodeId) -> HostValues {
    HostValues::from([(
        "target".into(),
        Value::Handle(RuntimeHandle::Object(
            host.widget_handle(scope.owner, node).unwrap(),
        )),
    )])
}
fn operation(
    host: &mut RuntimeUiHost,
    scope: &InvocationScope,
    op: HostOperation,
    args: HostValues,
) -> std::result::Result<HostValues, String> {
    let call = EffectCallId {
        invocation: scope.invocation,
        frame: SystemIdGenerator.generate(),
        node: "plot-test".into(),
        ordinal: 1,
    };
    if op.kind() == HostOperationKind::Query {
        host.query(scope, &call, op, args)
    } else {
        host.command(scope, &call, op, args)
    }
}
fn viewport(host: &mut RuntimeUiHost, scope: &InvocationScope, node: UiNodeId) -> HostValues {
    let args = args(host, scope, node);
    operation(host, scope, HostOperation::UiPlotGetViewport, args).unwrap()
}
type CurveSnapshot = (cell_ui_eui::plot::Status, Vec<Vec<math::plot::PlotPoint>>);
fn widget_curves(
    host: &RuntimeUiHost,
    owner: OwnerHandle,
    node: UiNodeId,
    series: &[cell_ui::plot::PlotSeriesId],
) -> Vec<CurveSnapshot> {
    let driver = host.driver(owner).unwrap();
    let widget = driver.widget_for(node).unwrap();
    driver
        .scene()
        .with_widget(widget, |widget| {
            let plot = widget
                .as_any()
                .downcast_ref::<eui_components::plot::Plot>()
                .unwrap();
            series
                .iter()
                .map(|id| {
                    (
                        plot.series_status(&id.to_string()).unwrap().clone(),
                        plot.sampled_curve(&id.to_string())
                            .unwrap()
                            .segments
                            .clone(),
                    )
                })
                .collect()
        })
        .unwrap()
}
fn pump_without_advancing_time(
    host: &mut RuntimeUiHost,
    run: &mut ApplicationRun<PreparedRunInput>,
) {
    let before = run.observe().active_time;
    host.pump_plots(run.session_mut()).unwrap();
    assert_eq!(run.observe().active_time, before);
}
fn parameter_revision(host: &mut RuntimeUiHost, scope: &InvocationScope, node: UiNodeId) -> i64 {
    let Value::Int(revision) = viewport(host, scope, node)["parameter_revision"] else {
        panic!("parameter revision must be an Integer")
    };
    revision
}
fn assert_ready_line(curve: &CurveSnapshot, slope: f64) {
    assert_eq!(curve.0, cell_ui_eui::plot::Status::Ready);
    assert!(curve.1.iter().any(|segment| !segment.is_empty()));
    for p in curve.1.iter().flatten() {
        assert!((p.y - slope * p.x).abs() < 1e-12);
    }
}
fn assert_sampling_preserves(current: &[CurveSnapshot], previous: &[CurveSnapshot]) {
    assert_eq!(current.len(), previous.len());
    for ((status, segments), (_, previous_segments)) in current.iter().zip(previous) {
        assert_eq!(*status, cell_ui_eui::plot::Status::Sampling);
        // Preserve segment boundaries and point order, not just a nonempty image.
        assert_eq!(segments, previous_segments);
    }
}
fn finish_line_replacement(
    host: &mut RuntimeUiHost,
    run: &mut ApplicationRun<PreparedRunInput>,
    scope: &InvocationScope,
    node: UiNodeId,
    series: &[cell_ui::plot::PlotSeriesId],
    previous: &[CurveSnapshot],
    slope: f64,
    revision: i64,
) -> Vec<CurveSnapshot> {
    for _ in 0..1000 {
        run.session_mut()
            .tick(std::time::Duration::ZERO, host)
            .unwrap();
        pump_without_advancing_time(host, run);
        assert_eq!(parameter_revision(host, scope, node), revision);
        let current = widget_curves(host, scope.owner, node, series);
        // Each series replaces its own complete result when ready. Different
        // series need not finish in the same pump/frame.
        for (curve, old) in current.iter().zip(previous) {
            if curve.0 == cell_ui_eui::plot::Status::Sampling {
                assert_eq!(curve.1, old.1);
            } else {
                assert_ready_line(curve, slope);
            }
        }
        if current
            .iter()
            .all(|curve| curve.0 == cell_ui_eui::plot::Status::Ready)
        {
            return current;
        }
    }
    panic!("both complete curves must eventually reach the final parameter revision")
}
#[test]
fn viewport_host_noop_and_invalid_changes_are_atomic_and_widget_scope_is_enforced() {
    let (mut host, run, node, _, _) = fixture();
    let scope = scope(&run);
    let initial = viewport(&mut host, &scope, node);
    let mut set = args(&host, &scope, node);
    for key in ["x_min", "x_max", "y_min", "y_max"] {
        set.insert(key.into(), initial[key].clone());
    }
    set.insert("policy".into(), Value::Name("exact".into()));
    let unchanged = operation(
        &mut host,
        &scope,
        HostOperation::UiPlotSetViewport,
        set.clone(),
    )
    .unwrap();
    assert_eq!(unchanged["changed"], Value::Bool(false));
    assert_eq!(viewport(&mut host, &scope, node), initial);
    for invalid in [Value::Float(f64::NAN), Value::Float(100.)] {
        let mut rejected = set.clone();
        rejected.insert("x_min".into(), invalid);
        assert!(
            operation(
                &mut host,
                &scope,
                HostOperation::UiPlotSetViewport,
                rejected
            )
            .is_err()
        );
        assert_eq!(viewport(&mut host, &scope, node), initial);
    }
    let mut foreign = scope;
    foreign.owner.generation += 1;
    foreign.instance.owner = foreign.owner;
    let foreign_args = args(&host, &scope, node);
    assert!(
        operation(
            &mut host,
            &foreign,
            HostOperation::UiPlotGetViewport,
            foreign_args
        )
        .is_err()
    );
    let mut wrong_kind = args(&host, &scope, node);
    let Value::Handle(RuntimeHandle::Object(mut object)) = wrong_kind["target"].clone() else {
        panic!()
    };
    object.kind = ObjectKind::Entity;
    wrong_kind.insert(
        "target".into(),
        Value::Handle(RuntimeHandle::Object(object)),
    );
    assert!(
        operation(
            &mut host,
            &scope,
            HostOperation::UiPlotGetViewport,
            wrong_kind
        )
        .is_err()
    );
}
#[test]
fn two_curve_parameter_generation_replaces_old_geometry_together_without_advancing_runtime_in_pump()
{
    let (mut host, mut run, node, variable, series) = fixture();
    let scope = scope(&run);
    pump_without_advancing_time(&mut host, &mut run);
    let initial_revision = parameter_revision(&mut host, &scope, node);
    let initial = widget_curves(&host, scope.owner, node, &series);
    for (status, segments) in &initial {
        assert_eq!(*status, cell_ui_eui::plot::Status::Sampling);
        assert!(segments.is_empty(), "no completed geometry exists at first");
    }
    for _ in 0..4 {
        pump_without_advancing_time(&mut host, &mut run);
        assert_eq!(widget_curves(&host, scope.owner, node, &series), initial);
        assert_eq!(
            parameter_revision(&mut host, &scope, node),
            initial_revision
        );
    }
    let previous = finish_line_replacement(
        &mut host,
        &mut run,
        &scope,
        node,
        &series,
        &initial,
        1.,
        initial_revision,
    );
    run.session_mut()
        .set_variable(scope.instance, variable, Value::Float(3.))
        .unwrap();
    pump_without_advancing_time(&mut host, &mut run);
    assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
    let final_revision = parameter_revision(&mut host, &scope, node);
    assert_eq!(final_revision, initial_revision + 1);
    for _ in 0..4 {
        pump_without_advancing_time(&mut host, &mut run);
        assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
        assert_eq!(parameter_revision(&mut host, &scope, node), final_revision);
    }
    let completed = finish_line_replacement(
        &mut host,
        &mut run,
        &scope,
        node,
        &series,
        &previous,
        3.,
        final_revision,
    );
    for (new, old) in completed.iter().zip(&previous) {
        assert_ne!(new.1, old.1);
    }
    pump_without_advancing_time(&mut host, &mut run);
    assert_eq!(widget_curves(&host, scope.owner, node, &series), completed);
    assert_eq!(parameter_revision(&mut host, &scope, node), final_revision);
}

fn empty_annotations() -> Value {
    let entry = crate::functions::builtin::catalog()
        .iter()
        .find(|entry| {
            entry.library.id == "org.cell.plot" && entry.reference.identity.function_id == "empty"
        })
        .unwrap();
    let binding = CompiledLibraryCall::new_typed(
        entry.reference.clone(),
        &entry.library,
        &entry.reference.identity.contract_digest,
        Default::default(),
        blueprint::plot_protocol::source(),
    )
    .unwrap();
    crate::functions::builtin::invoke(
        crate::functions::builtin::catalog(),
        &binding,
        NamedValues::new(),
    )
    .unwrap()
    .into_values()
    .next()
    .unwrap()
}
fn point_annotations() -> Value {
    let catalog = crate::functions::builtin::catalog();
    let binding = |function: &str| {
        let entry = catalog
            .iter()
            .find(|entry| {
                entry.library.id == "org.cell.plot"
                    && entry.reference.identity.function_id == function
            })
            .unwrap();
        CompiledLibraryCall::new_typed(
            entry.reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            Default::default(),
            blueprint::plot_protocol::source(),
        )
        .unwrap()
    };
    let point = binding("point");
    let arguments = point
        .inputs()
        .iter()
        .map(|(id, field)| {
            (
                *id,
                match field.key.as_str() {
                    "x" => Value::Float(2.),
                    "y" => Value::Float(4.),
                    "label" => Value::Str("vertex probe".into()),
                    "color" => Value::Color([0.2, 0.4, 0.8, 1.]),
                    _ => panic!("unexpected point input"),
                },
            )
        })
        .collect();
    let point = crate::functions::builtin::invoke(catalog, &point, arguments)
        .unwrap()
        .into_values()
        .next()
        .unwrap();
    let append = binding("append");
    let items = empty_annotations();
    let arguments = append
        .inputs()
        .iter()
        .map(|(id, field)| {
            (
                *id,
                match field.key.as_str() {
                    "items" => items.clone(),
                    "item" => point.clone(),
                    _ => panic!("unexpected append input"),
                },
            )
        })
        .collect();
    crate::functions::builtin::invoke(catalog, &append, arguments)
        .unwrap()
        .into_values()
        .next()
        .unwrap()
}
#[test]
fn annotation_host_accepts_exact_sdk_snapshot_and_rejects_untyped_or_retired_revision() {
    let (mut host, mut run, node, _, _) = fixture();
    let scope = scope(&run);
    host.pump_plots(run.session_mut()).unwrap();
    let current = viewport(&mut host, &scope, node)["parameter_revision"].clone();
    let Value::Int(revision) = current else {
        panic!()
    };
    let mut accepted = args(&host, &scope, node);
    accepted.insert("items".into(), point_annotations());
    accepted.insert("expected_parameter_revision".into(), Value::Int(revision));
    assert_eq!(
        operation(
            &mut host,
            &scope,
            HostOperation::UiPlotSetAnnotations,
            accepted.clone()
        )
        .unwrap()["accepted"],
        Value::Bool(true)
    );
    let mut wrong = accepted.clone();
    wrong.insert("items".into(), Value::Str("[]".into()));
    assert!(
        operation(
            &mut host,
            &scope,
            HostOperation::UiPlotSetAnnotations,
            wrong
        )
        .is_err()
    );
    let mut retired = accepted;
    retired.insert(
        "expected_parameter_revision".into(),
        Value::Int(revision + 1),
    );
    assert_eq!(
        operation(
            &mut host,
            &scope,
            HostOperation::UiPlotSetAnnotations,
            retired
        )
        .unwrap()["accepted"],
        Value::Bool(false)
    );
    assert_eq!(
        viewport(&mut host, &scope, node)["parameter_revision"],
        Value::Int(revision)
    );
    run.pause().unwrap();
    host.synchronize_gate(run.observe().state).unwrap();
    let args = args(&host, &scope, node);
    assert!(operation(&mut host, &scope, HostOperation::UiPlotGetViewport, args).is_err());
}
#[test]
fn pending_author_handler_blocks_parameter_freeze_until_its_queue_quiesces() {
    let (mut host, mut run, node, variable, series) = fixture();
    let scope = scope(&run);
    pump_without_advancing_time(&mut host, &mut run);
    let previous_revision = parameter_revision(&mut host, &scope, node);
    let initial = widget_curves(&host, scope.owner, node, &series);
    let previous = finish_line_replacement(
        &mut host,
        &mut run,
        &scope,
        node,
        &series,
        &initial,
        1.,
        previous_revision,
    );
    let binding = host.driver(scope.owner).unwrap().plot_bindings()[0].clone();
    assert_eq!(binding.parameters.len(), 2);
    let second_variable = *binding
        .parameters
        .values()
        .find(|candidate| **candidate != variable)
        .unwrap();
    let mut arguments = NamedValues::from([(binding.x, Value::Float(1.))]);
    arguments.extend(
        binding
            .parameters
            .keys()
            .map(|port| (*port, Value::Float(2.))),
    );
    run.session_mut()
        .start(
            scope.instance,
            EntryKey::Function(binding.function),
            arguments,
        )
        .unwrap();
    // The ordinary handler is still active between the two writes: (2, 1)
    // must never become a published parameter generation.
    run.session_mut()
        .set_variable(scope.instance, variable, Value::Float(2.))
        .unwrap();
    assert!(
        run.session()
            .observe_instance(scope.instance)
            .unwrap()
            .tasks
            > 0
    );
    assert_eq!(
        run.session()
            .variable(scope.instance, second_variable)
            .unwrap(),
        Value::Float(1.)
    );
    for _ in 0..4 {
        pump_without_advancing_time(&mut host, &mut run);
        assert_eq!(
            parameter_revision(&mut host, &scope, node),
            previous_revision
        );
        assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
    }
    run.session_mut()
        .set_variable(scope.instance, second_variable, Value::Float(2.))
        .unwrap();
    // Even the final tuple stays unpublished until the handler queue quiesces.
    pump_without_advancing_time(&mut host, &mut run);
    assert_eq!(
        parameter_revision(&mut host, &scope, node),
        previous_revision
    );
    assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
    run.session_mut()
        .tick(std::time::Duration::ZERO, &mut host)
        .unwrap();
    let observation = run.session().observe_instance(scope.instance).unwrap();
    assert_eq!(observation.tasks, 0);
    assert_eq!(observation.queued_events, 0);
    pump_without_advancing_time(&mut host, &mut run);
    let final_revision = parameter_revision(&mut host, &scope, node);
    assert_eq!(final_revision, previous_revision + 1);
    assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
    let completed = finish_line_replacement(
        &mut host,
        &mut run,
        &scope,
        node,
        &series,
        &previous,
        4.,
        final_revision,
    );
    for (new, old) in completed.iter().zip(&previous) {
        assert_ne!(new.1, old.1);
    }
    pump_without_advancing_time(&mut host, &mut run);
    assert_eq!(widget_curves(&host, scope.owner, node, &series), completed);
    assert_eq!(parameter_revision(&mut host, &scope, node), final_revision);
}
#[test]
fn numeric_failure_clears_the_last_complete_geometry_instead_of_retaining_it_as_ready() {
    let (mut host, mut run, node, variable, series) = fixture();
    let scope = scope(&run);
    pump_without_advancing_time(&mut host, &mut run);
    let revision = parameter_revision(&mut host, &scope, node);
    let initial = widget_curves(&host, scope.owner, node, &series);
    let previous = finish_line_replacement(
        &mut host, &mut run, &scope, node, &series, &initial, 1., revision,
    );
    let binding = host.driver(scope.owner).unwrap().plot_bindings()[0].clone();
    for variable in binding.parameters.values() {
        run.session_mut()
            .set_variable(scope.instance, *variable, Value::Float(f64::MAX))
            .unwrap();
    }
    assert_eq!(
        run.session().variable(scope.instance, variable).unwrap(),
        Value::Float(f64::MAX)
    );
    pump_without_advancing_time(&mut host, &mut run);
    assert_sampling_preserves(&widget_curves(&host, scope.owner, node, &series), &previous);
    for _ in 0..1000 {
        run.session_mut()
            .tick(std::time::Duration::ZERO, &mut host)
            .unwrap();
        pump_without_advancing_time(&mut host, &mut run);
        let current = widget_curves(&host, scope.owner, node, &series);
        for (curve, old) in current.iter().zip(&previous) {
            match &curve.0 {
                cell_ui_eui::plot::Status::Sampling => assert_eq!(curve.1, old.1),
                cell_ui_eui::plot::Status::Error(message) => {
                    assert!(message.contains("finite"), "unexpected error: {message}");
                    assert!(curve.1.is_empty());
                }
                status => panic!("nonfinite function results must fail, got {status:?}"),
            }
        }
        if current
            .iter()
            .all(|curve| matches!(curve.0, cell_ui_eui::plot::Status::Error(_)))
        {
            assert_eq!(parameter_revision(&mut host, &scope, node), revision + 1);
            return;
        }
    }
    panic!("both failed numeric curves must retire their cached geometry")
}

#[test]
fn disjoint_explicit_domain_clears_the_last_complete_geometry_without_resampling() {
    let (mut host, mut run, node, _, series) = fixture_with_domain(Some([0., 1.]));
    let scope = scope(&run);
    pump_without_advancing_time(&mut host, &mut run);
    let revision = parameter_revision(&mut host, &scope, node);
    let initial = widget_curves(&host, scope.owner, node, &series);
    finish_line_replacement(
        &mut host, &mut run, &scope, node, &series, &initial, 1., revision,
    );
    let mut set = args(&host, &scope, node);
    set.insert("min".into(), Value::Float(2.));
    set.insert("max".into(), Value::Float(3.));
    set.insert("policy".into(), Value::Name("exact".into()));
    operation(&mut host, &scope, HostOperation::UiPlotSetXRange, set).unwrap();
    pump_without_advancing_time(&mut host, &mut run);
    for (status, segments) in widget_curves(&host, scope.owner, node, &series) {
        assert_eq!(status, cell_ui_eui::plot::Status::Ready);
        assert!(segments.is_empty());
    }
    assert_eq!(parameter_revision(&mut host, &scope, node), revision);
}

#[test]
fn hiding_plot_releases_pending_vm_reservations_and_stop_retires_widget_scope() {
    let (mut host, mut run, node, _, series) = fixture();
    let scope = scope(&run);
    host.pump_plots(run.session_mut()).unwrap();
    let ancestor = host.ui[&scope.owner].root;
    assert_ne!(ancestor, node);
    host.driver_mut(scope.owner)
        .unwrap()
        .set_visible(ancestor, false)
        .unwrap();
    host.pump_plots(run.session_mut()).unwrap();
    let binding = host.driver(scope.owner).unwrap().plot_bindings()[0].clone();
    let plan = run
        .session()
        .numeric_function(
            scope.instance,
            NumericFunctionSelector {
                function: binding.function,
                x: binding.x,
                y: binding.y,
                valid: binding.valid,
            },
        )
        .unwrap();
    let parameters: NamedValues = binding
        .parameters
        .keys()
        .map(|port| (*port, Value::Float(1.)))
        .collect();
    let mut handles = vec![];
    for _ in 0..3 {
        handles.push(run.session_mut().begin_numeric_batch(scope.instance,plan.clone(),parameters.clone(),vec![1.],cell_runtime::NumericBatchLimits{retained_bytes:16*1024*1024,..Default::default()}).expect("hiding must release the two 12MiB curve reservations before admitting three 16MiB jobs"));
    }
    for handle in handles {
        run.session_mut()
            .cancel_numeric_batch(handle, &mut host)
            .unwrap();
    }
    host.driver_mut(scope.owner)
        .unwrap()
        .set_visible(ancestor, true)
        .unwrap();
    pump_without_advancing_time(&mut host, &mut run);
    let revision = parameter_revision(&mut host, &scope, node);
    let initial = widget_curves(&host, scope.owner, node, &series);
    finish_line_replacement(
        &mut host, &mut run, &scope, node, &series, &initial, 1., revision,
    );
    let retired_target = args(&host, &scope, node);
    run.stop(&mut host);
    assert!(host.driver(scope.owner).is_err());
    assert!(host.widget_handle(scope.owner, node).is_err());
    pump_without_advancing_time(&mut host, &mut run);
    assert!(
        operation(
            &mut host,
            &scope,
            HostOperation::UiPlotGetViewport,
            retired_target,
        )
        .is_err()
    );
}

#[test]
fn unified_pinch_requests_a_controlled_view_and_only_host_projection_applies_it() {
    let (mut host, mut run, node, _, _) = fixture();
    let scope = scope(&run);
    let widget = host.driver(scope.owner).unwrap().widget_for(node).unwrap();
    let (initial, center, mode) = host
        .driver(scope.owner)
        .unwrap()
        .scene()
        .with_widget(widget, |widget| {
            let plot = widget
                .as_any()
                .downcast_ref::<eui_components::plot::Plot>()
                .unwrap();
            (
                plot.view(),
                {
                    let rect = plot.plot_rect();
                    (rect.min + rect.max) * 0.5
                },
                plot.view_mode(),
            )
        })
        .unwrap();
    assert_eq!(mode, eui_components::plot::PlotViewMode::Controlled);
    let mut input = input::UiInputCollector::default();
    input.focus_gained();
    input.pointer_moved(center);
    input.pinch(0.2);
    let frame = host
        .update_input_frame(
            run.session_mut(),
            scope.owner,
            Vec2::new(480., 160.),
            &input.next_frame_with_delta(None, 0.),
        )
        .unwrap();
    assert!(
        frame
            .events
            .iter()
            .any(|event| event.kind == RuntimeUiEventKind::PlotViewRequested)
    );
    let before_projection = host
        .driver(scope.owner)
        .unwrap()
        .scene()
        .with_widget(widget, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::plot::Plot>()
                .unwrap()
                .view()
        })
        .unwrap();
    assert_eq!(before_projection, initial);
    let accepted = viewport(&mut host, &scope, node);
    assert_ne!(accepted["x_min"], Value::Float(initial.x[0]));
    host.pump_plots(run.session_mut()).unwrap();
    let applied = host
        .driver(scope.owner)
        .unwrap()
        .scene()
        .with_widget(widget, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::plot::Plot>()
                .unwrap()
                .view()
        })
        .unwrap();
    assert_eq!(accepted["x_min"], Value::Float(applied.x[0]));
    assert_eq!(accepted["x_max"], Value::Float(applied.x[1]));
}
