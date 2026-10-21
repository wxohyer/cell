use blueprint::*;
use blueprint_definition::{FunctionPurity, GraphId, PortId, VariableId};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::{collections::BTreeMap, sync::Arc};

pub struct Fixture {
    pub program: CompiledProgram,
    pub selector: NumericFunctionSelector,
    pub parameter: PortId,
    pub graph: GraphId,
    pub variable: VariableId,
}
pub fn fixture() -> Fixture {
    let mut ids = SystemIdGenerator;
    let owner = SourceOwner {
        project: ids.generate::<OwnerId>().into_raw(),
        resource: ids.generate::<OwnerId>().into_raw(),
        definition: ids.generate(),
    };
    let mut program = CompiledProgram::new(owner);
    let graph_id = ids.generate();
    let export = ids.generate();
    let x: PortId = ids.generate();
    let a: PortId = ids.generate();
    let y: PortId = ids.generate();
    let variable = ids.generate();
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    for (name, id) in [("x", x), ("a", a)] {
        graph.add_node(Node::new(
            name,
            NodeKind::Input {
                name: id.to_string(),
                ty: ValueType::Float,
            },
        ));
    }
    graph.add_node(Node::new("mul", NodeKind::Mul));
    graph.add_node(Node::new(
        "return",
        NodeKind::Return {
            outputs: BTreeMap::from([(y.to_string(), ValueType::Float)]),
        },
    ));
    graph.connect("x", "out", "mul", "lhs").unwrap();
    graph.connect("a", "out", "mul", "rhs").unwrap();
    graph
        .connect("mul", "prod", "return", &y.to_string())
        .unwrap();
    graph.connect_execution("begin", "then", "return").unwrap();
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        EntryKey::Function(export),
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![
                EntryPort {
                    id: x,
                    name: "x".into(),
                    ty: ValueType::Float,
                },
                EntryPort {
                    id: a,
                    name: "a".into(),
                    ty: ValueType::Float,
                },
            ],
            outputs: vec![EntryPort {
                id: y,
                name: "y".into(),
                ty: ValueType::Float,
            }],
        },
    );
    program
        .function_purities
        .insert(export, FunctionPurity::Pure);
    program
        .variables
        .insert(variable, (ValueType::Float, Value::Float(1.)));
    Fixture {
        program,
        selector: NumericFunctionSelector {
            function: export,
            x,
            y,
            valid: None,
        },
        parameter: a,
        graph: graph_id,
        variable,
    }
}
