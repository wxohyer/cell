//! 渲染元数据始终是当前作者节点签名的投影。
use crate::blueprint_paint::{pin_color, template_color};
use blueprint_editor::{NodeTemplate, PinType};

#[test]
fn basic_templates_are_present_and_every_runtime_template_has_visible_paint() {
    for (index, template) in NodeTemplate::ALL.iter().enumerate() {
        assert!(
            !NodeTemplate::ALL[..index].contains(template),
            "{template:?}"
        );
    }
    assert!(NodeTemplate::ALL.contains(&NodeTemplate::InputEvent));
    assert!(NodeTemplate::ALL.contains(&NodeTemplate::FunctionEntry));
    assert!(NodeTemplate::ALL.contains(&NodeTemplate::LibraryCall));
    assert!(!NodeTemplate::BASIC_ALL.contains(&NodeTemplate::LibraryCall));
    for template in NodeTemplate::BASIC_ALL {
        assert!(NodeTemplate::ALL.contains(&template));
    }
    for template in NodeTemplate::ALL {
        assert!(!template.title().is_empty());
        assert!(!template.description().is_empty());
        assert!(template_color(template, true).a() > 0);
        assert!(template_color(template, false).a() > 0);
        assert_ne!(
            template_color(template, true),
            template_color(template, false)
        );
    }
}

#[test]
fn flow_templates_have_distinct_icons_in_the_basic_node_catalog() {
    use NodeTemplate::*;
    let mut icons = std::collections::BTreeSet::new();
    for template in [
        SwitchOnInt,
        SwitchOnString,
        DoN,
        DoOnce,
        FlipFlop,
        ForLoop,
        ForLoopWithBreak,
        Gate,
        MultiGate,
        Sequence,
        WhileLoop,
    ] {
        assert!(NodeTemplate::BASIC_ALL.contains(&template), "{template:?}");
        let icon = crate::blueprint_paint::default_header_icon(template).unwrap();
        assert!(icons.insert(icon), "{template:?}");
    }
}

#[test]
fn typed_runtime_handles_and_resources_have_distinct_object_display() {
    assert_ne!(pin_color(PinType::Handle), pin_color(PinType::Object));
    assert_ne!(pin_color(PinType::Resource), pin_color(PinType::Object));
    assert_ne!(pin_color(PinType::Resource), pin_color(PinType::Handle));
}

#[test]
fn dynamic_pin_names_types_and_port_identity_survive_real_author_projection() {
    use blueprint_editor::{
        BlueprintDefinition, BlueprintEditor, EventDeclaration, GraphData, GraphDefinition,
        NodeData, NodeProperty, PinDirection, PortDeclaration,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    let mut ids = SequenceIdGenerator::new(890_000);
    let id = ids.generate();
    let graph = ids.generate();
    let event = ids.generate();
    let port = ids.generate();
    let mut definition = BlueprintDefinition::new(ids.generate());
    definition.events = vec![EventDeclaration {
        host_event: None,
        entry: None,
        id: event,
        name: "ResultReady".into(),
        parameters: vec![
            PortDeclaration {
                id: port,
                name: "文本输出".into(),
                data_type: PinType::String,
            },
            PortDeclaration {
                id: ids.generate(),
                name: "计数输出".into(),
                data_type: PinType::Integer,
            },
            PortDeclaration {
                id: ids.generate(),
                name: "可用输出".into(),
                data_type: PinType::Boolean,
            },
        ],
    }];
    definition.graphs = vec![GraphDefinition {
        locals: Vec::new(),
        id: graph,
        name: "main".into(),
        data: {
            let mut data = GraphData::default();
            data.push_node(NodeData::new(id, NodeTemplate::WaitEvent), [10., 20.]);
            data
        },
    }];
    blueprint_editor::author_signature::configure_node(
        &mut definition,
        graph,
        id,
        NodeProperty::Event(Some(event)),
        &[],
    )
    .unwrap();
    definition.validate(Default::default()).unwrap();
    let data = &definition.graphs[0].data;
    let document = BlueprintEditor::from_graph_data(data).unwrap();
    let projected = document.node(id).unwrap();
    assert_eq!(projected.pin_count(), 5); // 执行口、完成口及三个真实声明输出。
    assert_eq!(projected.pins(), data.nodes[0].dynamic_pins);
    assert_eq!(projected.pin(2).unwrap().port, Some(port));
    assert_eq!(projected.pin(2).unwrap().label.as_ref(), "文本输出");
    assert_eq!(projected.pin(2).unwrap().id.as_ref(), port.to_string());
    assert!(
        projected
            .pins()
            .iter()
            .all(|pin| pin.data_type != PinType::Any)
    );
    let first = crate::blueprint_paint::BlueprintPaint::pin_offset(projected, 2).unwrap();
    let second = crate::blueprint_paint::BlueprintPaint::pin_offset(projected, 3).unwrap();
    assert!(second.y > first.y);
    let rows = projected
        .pins()
        .iter()
        .filter(|pin| pin.direction == PinDirection::Output)
        .count();
    assert!(projected.size.y >= 70. + rows as f32 * 26.);
    assert_eq!(document.to_graph_data().unwrap(), *data);
}
