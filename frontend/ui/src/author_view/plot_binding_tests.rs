use super::*;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use std::collections::BTreeMap;
use ui_editor::layout_document::UiLayoutNode;
use ui_editor::plot_authoring::*;
fn fixture() -> (
    BlueprintDefinition,
    PlotCurveBinding,
    BTreeMap<ui_editor::UiNodeId, UiLayoutNode>,
) {
    let mut ids = SystemIdGenerator;
    let mut d = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let function = ids.generate();
    let x = ids.generate();
    let a = ids.generate();
    let y = ids.generate();
    let variable = ids.generate();
    let node = UiLayoutNode::new("Plot");
    d.variables.push(VariableDeclaration {
        id: variable,
        name: "a".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(1.),
    });
    d.interfaces.push(InterfaceDeclaration {
        id: function,
        name: "f(x,a)".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: x,
                name: "x".into(),
                data_type: PinType::Number,
            },
            PortDeclaration {
                id: a,
                name: "a".into(),
                data_type: PinType::Number,
            },
        ],
        outputs: vec![PortDeclaration {
            id: y,
            name: "y".into(),
            data_type: PinType::Number,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(function));
    let mut ret = NodeData::new(ids.generate(), NodeTemplate::Return);
    ret.property = NodeProperty::Export(Some(function));
    d.graphs.push(GraphDefinition {
        id: graph,
        name: "f".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![entry, ret],
            connections: vec![],
            presentation: Default::default(),
        },
    });
    for i in 0..2 {
        let mut n = d.graphs[0].data.nodes[i].clone();
        n.dynamic_pins = node_signature(&d, graph, &n, &[]).unwrap();
        let ns = NamespacedIdGenerator::new(*n.id.as_raw());
        n.pins = n
            .dynamic_pins
            .iter()
            .map(|p| ns.derive(format!("pin/{}", p.id)))
            .collect();
        d.graphs[0].data.nodes[i] = n;
    }
    let e = &d.graphs[0].data.nodes[0];
    let r = &d.graphs[0].data.nodes[1];
    d.graphs[0].data.connections = vec![
        ConnectionData {
            from_node: e.id,
            from_pin: e.pins[0],
            to_node: r.id,
            to_pin: r.pins[0],
        },
        ConnectionData {
            from_node: e.id,
            from_pin: e.pins[1],
            to_node: r.id,
            to_pin: r.pins[1],
        },
    ];
    d.validate(Default::default()).unwrap();
    let c = PlotCurveBinding {
        version: PLOT_BINDING_VERSION,
        id: ids.generate(),
        target: node.id,
        behavior_slot: ids.generate(),
        definition: d.id,
        function,
        x,
        y,
        valid: None,
        parameters: BTreeMap::from([(a, variable)]),
        label: "曲线".into(),
        color: [0.2, 0.4, 0.8, 1.],
        domain: Some([-2., 2.]),
        stroke_width: None,
        line_style: Default::default(),
    };
    (d, c, BTreeMap::from([(node.id, node)]))
}

fn views_fixture() -> (UiAuthorViews, PlotCurveBinding) {
    let (definition, curve, nodes) = fixture();
    let mut document = LayoutDocument::new("Plot form QA", nodes[&curve.target].clone());
    document.attachment = Some(BehaviorAttachment::from_inline(
        curve.behavior_slot,
        EmbeddedBehavior {
            definition,
            slot: Default::default(),
        },
    ));
    let views = UiAuthorViews::new();
    {
        let mut state = views.state.borrow_mut();
        state.document = Some(Arc::new(document));
        state.revision = 7;
        state.selected = Some(curve.target);
        state.selected_nodes = vec![curve.target];
    }
    (views, curve)
}
fn lease(views: &UiAuthorViews) -> UiInspectorLease {
    let state = views.state.borrow();
    UiInspectorLease {
        revision: state.revision,
        selected: state.selected.unwrap(),
        selected_nodes: state.selected_nodes.clone(),
        geometry: None,
    }
}
fn field(views: &UiAuthorViews, key: &str, value: &str) {
    assert!(
        views
            .submit_inspector_field(lease(views), key, value)
            .unwrap()
    );
}
#[test]
fn plot_form_edits_are_draft_only_and_confirmation_queues_one_complete_action() {
    let (views, curve) = views_fixture();
    let before = views.state.borrow().document.clone().unwrap();
    field(&views, "plot.function", &curve.function.to_string());
    field(&views, "plot.x", &curve.x.to_string());
    field(&views, "plot.y", &curve.y.to_string());
    assert!(views.drain_actions().is_empty());
    assert!(
        views
            .submit_inspector_field(lease(&views), "plot.confirm", "apply")
            .is_err()
    );
    assert!(views.drain_actions().is_empty());
    let (port, variable) = curve.parameters.iter().next().unwrap();
    field(
        &views,
        &format!("plot.parameter.{port}"),
        &variable.to_string(),
    );
    assert!(views.drain_actions().is_empty());
    field(&views, "plot.confirm", "apply");
    let actions = views.drain_actions();
    assert_eq!(actions.len(), 1);
    let UiAuthorAction::CreatePlotCurve {
        revision,
        curve: completed,
        ..
    } = &actions[0]
    else {
        panic!("wrong command")
    };
    assert_eq!(*revision, 7);
    assert_eq!(completed.parameters, curve.parameters);
    assert_eq!(completed.function, curve.function);
    assert_eq!(
        views.state.borrow().document.as_deref(),
        Some(before.as_ref())
    );
}
#[test]
fn plot_form_cancel_and_stale_lease_leave_document_and_action_queue_unchanged() {
    let (views, curve) = views_fixture();
    let before = views.state.borrow().document.clone().unwrap();
    field(&views, "plot.function", &curve.function.to_string());
    field(&views, "plot.confirm", "cancel");
    assert!(views.state.borrow().plot.draft.is_none());
    assert!(views.drain_actions().is_empty());
    let mut retired = lease(&views);
    retired.revision -= 1;
    assert!(
        !views
            .submit_inspector_field(retired, "plot.function", &curve.function.to_string())
            .unwrap()
    );
    assert!(views.state.borrow().plot.draft.is_none());
    assert!(views.drain_actions().is_empty());
    assert_eq!(
        views.state.borrow().document.as_deref(),
        Some(before.as_ref())
    );
}
#[test]
fn plot_catalog_installation_rejects_revision_target_slot_and_definition_mismatch() {
    let (views, curve) = views_fixture();
    let document = views.state.borrow().document.clone().unwrap();
    let definition = document
        .attachment
        .as_ref()
        .unwrap()
        .source
        .inline_definition()
        .unwrap();
    let catalog =
        PlotFunctionCatalog::from_definition(curve.target, curve.behavior_slot, definition, None)
            .unwrap();
    assert!(!views.set_plot_function_catalog(6, 42, Arc::new(catalog.clone())));
    for kind in 0..3 {
        let mut stale = catalog.clone();
        match kind {
            0 => stale.target = SystemIdGenerator.generate(),
            1 => stale.behavior_slot = SystemIdGenerator.generate(),
            _ => stale.definition = SystemIdGenerator.generate(),
        }
        assert!(!views.set_plot_function_catalog(7, 42, Arc::new(stale)));
        assert!(!views.has_plot_function_catalog(42));
    }
    assert!(views.set_plot_function_catalog(7, 42, Arc::new(catalog)));
    assert!(views.has_plot_function_catalog(42));
    views.clear_plot_function_catalog();
    assert!(!views.has_plot_function_catalog(42));
}
