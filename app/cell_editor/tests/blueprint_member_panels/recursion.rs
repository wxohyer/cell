use super::*;
use blueprint_definition::{
    AuthorValue, BlueprintDefinition, CompareMode, GraphDefinition, GraphId, InterfaceDeclaration,
    InterfaceVisibility, LocalVariableDeclaration, NodeData, PinType,
};
use blueprint_editor::{author_signature, function_layout};

#[derive(Clone, Copy)]
enum Case {
    Factorial,
    Mutual,
    Unbounded,
}

fn body(def: &mut BlueprintDefinition, id: GraphId) -> &mut GraphDefinition {
    def.graphs.iter_mut().find(|g| g.id == id).unwrap()
}

// Each invocation owns its accumulator, initialized to one for the base case.
fn factorial_body(
    def: &mut BlueprintDefinition,
    current: &InterfaceDeclaration,
    next: &InterfaceDeclaration,
    case: Case,
) {
    let graph = current.graph.unwrap();
    let mut ids = SystemIdGenerator;
    let local = ids.generate();
    let (call, set, get) = (ids.generate(), ids.generate(), ids.generate());
    let body_graph = body(def, graph);
    body_graph.locals.push(LocalVariableDeclaration {
        id: local,
        name: "Product".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(1),
    });
    let data = &mut body_graph.data;
    data.connections.clear();
    let (entry, ret) = (data.nodes[0].id, data.nodes[1].id);
    data.presentation.nodes.get_mut(&ret).unwrap().position = [1610., 0.];
    let mut recurse = NodeData::new(call, T::CallFunction);
    recurse.title = format!("调用 {}", next.name);
    data.push_node(recurse, [680., 210.]);
    data.push_node(NodeData::new(set, T::SetLocal), [1280., 210.]);
    data.push_node(NodeData::new(get, T::GetLocal), [1280., 40.]);
    author_signature::configure_nodes(
        def,
        &[
            (graph, call, P::Export(Some(next.id))),
            (graph, set, P::Local(Some(local))),
            (graph, get, P::Local(Some(local))),
        ],
        &[],
    )
    .unwrap();
    let data = &mut body(def, graph).data;
    let mut g = BlueprintEditor::from_graph_data(data).unwrap();
    let branch = g.add_node(T::Branch, Vec2::new(340., 0.));
    let one = g.add_node(T::Integer, Vec2::new(0., 450.));
    g.node_mut(one).unwrap().property = P::Integer(1);
    let minus = g.add_node(T::Subtract, Vec2::new(340., 450.));
    let product = g.add_node(T::Multiply, Vec2::new(990., 380.));
    let n = &current.inputs[0].id.to_string();
    wire(&mut g, entry, "then", branch, "exec");
    if matches!(case, Case::Unbounded) {
        let never = g.add_node(T::Boolean, Vec2::new(20., 230.));
        g.node_mut(never).unwrap().property = P::Boolean(false);
        wire(&mut g, never, "value", branch, "condition");
    } else {
        let compare = g.add_node(T::Compare, Vec2::new(340., 230.));
        g.node_mut(compare).unwrap().property = P::Comparison(CompareMode::LessEqual);
        wire(&mut g, entry, n, compare, "a");
        wire(&mut g, one, "value", compare, "b");
        wire(&mut g, compare, "result", branch, "condition");
    }
    wire(&mut g, branch, "true", ret, "exec");
    wire(&mut g, branch, "false", call, "exec");
    wire(&mut g, entry, n, minus, "a");
    wire(&mut g, one, "value", minus, "b");
    wire(
        &mut g,
        minus,
        "result",
        call,
        &next.inputs[0].id.to_string(),
    );
    wire(&mut g, entry, n, product, "a");
    wire(&mut g, call, &next.outputs[0].id.to_string(), product, "b");
    wire(&mut g, call, "then", set, "exec");
    wire(&mut g, product, "result", set, "value");
    wire(&mut g, set, "then", ret, "exec");
    wire(&mut g, get, "out", ret, &current.outputs[0].id.to_string());
    *data = g.to_graph_data().unwrap();
}

fn build(bytes: &[u8], case: Case) -> Vec<u8> {
    let mut doc = decode_program(&function_graph(bytes)).unwrap();
    let def = doc.attachment.inline_definition_mut().unwrap();
    let caller = &mut body(def, doc.main_graph).data;
    caller
        .nodes
        .iter_mut()
        .find(|n| n.template == T::Integer)
        .unwrap()
        .property = P::Integer(5);
    let first = &mut def.interfaces[0];
    first.name = "Factorial".into();
    first.visibility = InterfaceVisibility::Public;
    let first = first.clone();
    body(def, first.graph.unwrap()).name = first.name.clone();
    function_layout::rebind_function(def, first.id, &[]).unwrap();
    if matches!(case, Case::Mutual) {
        let mut second = first.clone();
        second.id = SystemIdGenerator.generate();
        second.name = "Alternate".into();
        let graph = SystemIdGenerator.generate();
        second.graph = Some(graph);
        second.inputs[0].id = SystemIdGenerator.generate();
        second.outputs[0].id = SystemIdGenerator.generate();
        def.interfaces.push(second.clone());
        def.graphs.push(GraphDefinition {
            id: graph,
            name: second.name.clone(),
            locals: vec![],
            data: Default::default(),
        });
        function_layout::initialize_function(def, second.id).unwrap();
        factorial_body(def, &first, &second, case);
        factorial_body(def, &second, &first, case);
    } else {
        factorial_body(def, &first, &first, case);
    }
    encode_program(&doc).unwrap()
}

fn exercise(test: &str, case: Case) {
    if std::env::var_os(CHILD).is_none() {
        run_project(test, |bytes| build(bytes, case));
        return;
    }
    let (mut app, mut input) = open_blueprint();
    click(&mut app, &mut input, "调试当前图");
    wait_for(&mut app, &mut input, "entry", |a| {
        control(a, "步入").is_some_and(|n| n.enabled)
    });
    click(&mut app, &mut input, "继续运行");
    wait_for(&mut app, &mut input, "recursive function result", |a| {
        let log = visible_labels(a);
        match case {
            Case::Unbounded => {
                log.contains("TreeItem Operand")
                    && log.contains("TreeItem Product")
                    && log.contains("已暂停")
            }
            _ => log.contains("Alert 120 "),
        }
    });
    if matches!(case, Case::Unbounded) {
        click(&mut app, &mut input, "堆栈 64");
        wait_for(&mut app, &mut input, "recursive call stack", |a| {
            visible_labels(a).contains("#1 · Factorial")
        });
        click(&mut app, &mut input, "现场");
        wait_for(&mut app, &mut input, "recursive fault details", |a| {
            let log = visible_labels(a);
            log.contains("调用深度达到上限")
                && log.contains("调用 Factorial")
                && log.contains("64 个已捕获调用帧")
                && control(a, "定位故障节点").is_some_and(|button| button.enabled)
        });
        click(&mut app, &mut input, "定位故障节点");
        wait_for(&mut app, &mut input, "fault source", |a| {
            visible_labels(a).contains("调试现场 · Factorial · 只读")
        });
        click(&mut app, &mut input, "关闭只读现场");
        wait_for(&mut app, &mut input, "return to fault", |a| {
            control(a, "继续运行").is_some_and(|button| button.enabled)
        });
        click(&mut app, &mut input, "继续运行");
        wait_for(&mut app, &mut input, "faulted invocation retired", |a| {
            label(a, "已完成").is_some()
        });
    }
}

#[test]
fn factorial() {
    exercise("flows::recursion::factorial", Case::Factorial);
}
#[test]
fn mutual() {
    exercise("flows::recursion::mutual", Case::Mutual);
}
#[test]
fn depth_fault() {
    exercise("flows::recursion::depth_fault", Case::Unbounded);
}
