use blueprint_definition::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_ui::{UiLayoutNode, plot::*};
use std::collections::BTreeMap;
fn fixture() -> (
    BlueprintDefinition,
    PlotCurveBinding,
    BTreeMap<cell_ui::UiNodeId, UiLayoutNode<()>>,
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
#[test]
fn binding_and_catalog_require_exact_context_complete_parameter_roles_and_current_signature() {
    let (d, c, _) = fixture();
    assert!(c.validate_definition(&d).is_ok());
    let catalog =
        PlotFunctionCatalog::from_definition(c.target, c.behavior_slot, &d, None).unwrap();
    assert!(catalog.validate_curve(&c).is_ok());
    let mut changed = c.clone();
    changed.parameters.clear();
    assert!(catalog.validate_curve(&changed).is_err());
    changed = c.clone();
    changed.behavior_slot = SystemIdGenerator.generate();
    assert!(catalog.validate_curve(&changed).is_err());
    changed = c.clone();
    changed.definition = SystemIdGenerator.generate();
    assert!(catalog.validate_curve(&changed).is_err());
    changed = c.clone();
    changed.target = SystemIdGenerator.generate();
    assert!(catalog.validate_curve(&changed).is_err());
    let mut impure = d.clone();
    impure.interfaces[0].purity = FunctionPurity::Impure;
    assert!(c.validate_definition(&impure).is_err());
    let mut bad_variable = d.clone();
    bad_variable.variables[0].data_type = PinType::Boolean;
    bad_variable.variables[0].default = AuthorValue::Boolean(true);
    assert!(c.validate_definition(&bad_variable).is_err());
}
#[test]
fn list_rejects_duplicate_series_ids_wrong_targets_and_fifth_series() {
    let (_, c, nodes) = fixture();
    assert!(validate_plot_bindings(std::slice::from_ref(&c), &nodes).is_ok());
    assert!(validate_plot_bindings(&[c.clone(), c.clone()], &nodes).is_err());
    let mut wrong = c.clone();
    wrong.target = SystemIdGenerator.generate();
    assert!(validate_plot_bindings(&[wrong], &nodes).is_err());
    let mut wrong_nodes = nodes.clone();
    wrong_nodes.get_mut(&c.target).unwrap().tag = "Label".into();
    assert!(validate_plot_bindings(std::slice::from_ref(&c), &wrong_nodes).is_err());
    let curves = (0..=MAX_PLOT_SERIES_PER_WIDGET)
        .map(|_| PlotCurveBinding {
            id: SystemIdGenerator.generate(),
            ..c.clone()
        })
        .collect::<Vec<_>>();
    assert!(validate_plot_bindings(&curves[..MAX_PLOT_SERIES_PER_WIDGET], &nodes).is_ok());
    assert!(validate_plot_bindings(&curves, &nodes).is_err());
}
#[test]
fn strict_wire_rejects_duplicate_parameter_keys_runtime_handle_fields_and_unknown_versions() {
    let (_, c, _) = fixture();
    let wire = serde_json::to_string(&c).unwrap();
    assert_eq!(serde_json::from_str::<PlotCurveBinding>(&wire).unwrap(), c);
    let (p, v) = c.parameters.iter().next().unwrap();
    let member = format!("\"parameters\":{{\"{p}\":\"{v}\"}}");
    assert!(wire.contains(&member));
    let duplicate = wire.replace(
        &member,
        &format!("\"parameters\":{{\"{p}\":\"{v}\",\"{p}\":\"{v}\"}}"),
    );
    assert!(serde_json::from_str::<PlotCurveBinding>(&duplicate).is_err());
    let mut unknown = serde_json::to_value(&c).unwrap();
    unknown["runtime_handle"] = serde_json::json!(1);
    assert!(serde_json::from_value::<PlotCurveBinding>(unknown).is_err());
    let mut version = c;
    version.version += 1;
    assert!(version.validate_values().is_err());
}
#[test]
fn nonfinite_style_and_invalid_domains_fail_without_mutating_the_original_binding() {
    let (_, c, _) = fixture();
    for domain in [[1., 1.], [2., 1.], [f64::NEG_INFINITY, 1.], [0., 1e-15]] {
        let mut bad = c.clone();
        bad.domain = Some(domain);
        assert!(bad.validate_values().is_err());
    }
    let mut bad = c.clone();
    bad.color[0] = f32::NAN;
    assert!(bad.validate_values().is_err());
    assert!(c.validate_values().is_ok());
}

#[test]
fn curve_style_fields_are_backward_compatible_and_validated() {
    let (_, mut c, _) = fixture();
    // Default style fields are omitted from canonical wire JSON.
    let mut legacy = serde_json::to_value(&c).unwrap();
    let obj = legacy.as_object_mut().unwrap();
    assert!(!obj.contains_key("stroke_width"));
    assert!(!obj.contains_key("line_style"));
    let decoded: PlotCurveBinding = serde_json::from_value(legacy).unwrap();
    assert_eq!(decoded.stroke_width, None);
    assert_eq!(decoded.line_style, PlotLineStyle::Solid);

    // Explicit dashed / dotted + stroke_width round-trip cleanly.
    c.stroke_width = Some(3.5);
    c.line_style = PlotLineStyle::Dashed;
    assert!(c.validate_values().is_ok());
    let wire = serde_json::to_string(&c).unwrap();
    assert!(wire.contains("\"line_style\":\"dashed\""), "{wire}");
    assert_eq!(serde_json::from_str::<PlotCurveBinding>(&wire).unwrap(), c);

    // Invalid stroke widths fail validation.
    for width in [0.1, 12.5, f32::NAN, f32::INFINITY] {
        let mut bad = c.clone();
        bad.stroke_width = Some(width);
        assert!(bad.validate_values().is_err(), "expected err for {width}");
    }
}
