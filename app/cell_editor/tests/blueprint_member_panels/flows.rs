use super::*;
use blueprint_editor::{
    BlueprintEditor, NodeId, NodeProperty as P, NodeTemplate as T, decode_program, encode_program,
};

fn wire(g: &mut BlueprintEditor, from: NodeId, out: &str, to: NodeId, input: &str) {
    let pin = |node, id: &str| {
        g.node(node)
            .unwrap()
            .pins()
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("{id}: {:?}", g.node(node).unwrap().pins()))
    };
    g.connect(from, pin(from, out), to, pin(to, input)).unwrap();
}

fn print(g: &mut BlueprintEditor, text: &str, y: f32) -> NodeId {
    let id = g.add_node(T::PrintString, Vec2::new(850., y));
    let P::PrintString(prop) = &mut g.node_mut(id).unwrap().property else {
        unreachable!()
    };
    prop.text = text.into();
    id
}

fn graph(bytes: &[u8], case: &str) -> Vec<u8> {
    let mut doc = decode_program(bytes).unwrap();
    let graph = doc.main_graph;
    let def = doc.attachment.inline_definition_mut().unwrap();
    let data = &mut def.graphs.iter_mut().find(|g| g.id == graph).unwrap().data;
    let mut g = BlueprintEditor::from_graph_data(data).unwrap();
    let start = g
        .nodes
        .iter()
        .find(|n| n.template == T::BeginPlay)
        .unwrap()
        .id;
    let mid = Vec2::new(430., 80.);
    match case {
        "yes" | "no" => {
            let branch = g.add_node(T::Branch, mid);
            let condition = g.add_node(T::Boolean, Vec2::new(50., 300.));
            g.node_mut(condition).unwrap().property = P::Boolean(case == "yes");
            let yes = print(&mut g, "yes", 40.);
            let no = print(&mut g, "no", 380.);
            wire(&mut g, start, "then", branch, "exec");
            wire(&mut g, condition, "value", branch, "condition");
            wire(&mut g, branch, "true", yes, "exec");
            wire(&mut g, branch, "false", no, "exec");
        }
        "delayed" => {
            let delay = g.add_node(T::Delay, mid);
            let done = print(&mut g, "delayed", 80.);
            wire(&mut g, start, "then", delay, "exec");
            wire(&mut g, delay, "completed", done, "exec");
        }
        "sum" => {
            let add = g.add_node(T::Add, mid);
            let done = print(&mut g, "sum", 80.);
            for (key, v, y) in [("a", 3., 240.), ("b", 4., 440.)] {
                let n = g.add_node(T::Float, Vec2::new(50., y));
                g.node_mut(n).unwrap().property = P::Float(v);
                wire(&mut g, n, "value", add, key);
            }
            wire(&mut g, start, "then", done, "exec");
            wire(&mut g, add, "result", done, "value");
        }
        "loop" => {
            let body = g.add_node(T::ForLoop, mid);
            let index = print(&mut g, "index", 30.);
            let done = print(&mut g, "done", 380.);
            for (key, v, y) in [("first_index", 1, 240.), ("last_index", 3, 440.)] {
                let n = g.add_node(T::Integer, Vec2::new(50., y));
                g.node_mut(n).unwrap().property = P::Integer(v);
                wire(&mut g, n, "value", body, key);
            }
            wire(&mut g, start, "then", body, "exec");
            wire(&mut g, body, "loop_body", index, "exec");
            wire(&mut g, body, "index", index, "value");
            wire(&mut g, body, "completed", done, "exec");
        }
        _ => unreachable!(),
    }
    *data = g.to_graph_data().unwrap();
    encode_program(&doc).unwrap()
}

macro_rules! trial {
    ($name:ident,$case:literal) => {
        #[test]
        fn $name() {
            if std::env::var_os(CHILD).is_none() {
                run_project(concat!("flows::", stringify!($name)), |bytes| {
                    graph(bytes, $case)
                });
                return;
            }
            debug_case($case);
        }
    };
}
trial!(branch_true, "yes");
trial!(branch_false, "no");
trial!(delayed_output, "delayed");
trial!(add_numbers, "sum");
trial!(loop_indices, "loop");

fn debug_case(case: &str) {
    let (mut app, mut input) = open_blueprint();
    click(&mut app, &mut input, "调试当前图");
    wait_for(&mut app, &mut input, "initial pause", |a| {
        control(a, "步过").is_some_and(|n| n.enabled)
    });
    if case == "loop" {
        let mut seen = vec![];
        for _ in 0..20 {
            click(&mut app, &mut input, "步过");
            let log = visible_labels(&app);
            for value in ["1", "2", "3", "done"] {
                if log.contains(&format!("Alert {value} ")) && !seen.contains(&value) {
                    seen.push(value);
                }
            }
            if seen.contains(&"3") || !control(&app, "步过").is_some_and(|n| n.enabled) {
                break;
            }
        }
        assert_eq!(seen, ["1", "2", "3"], "{}", visible_labels(&app));
    }
    click(&mut app, &mut input, "继续运行");
    for tick in 0..45 {
        app.service_host_work();
        let f = app.update(&input.next_frame_with_delta(None, 1. / 60.), SIZE);
        app.process_frame(f, SIZE);
        app.observe_host_frame(Default::default());
        if case == "delayed" && tick < 3 {
            assert!(!visible_labels(&app).contains("Alert delayed "));
        }
    }
    let log = visible_labels(&app);
    let expected = match case {
        "sum" => "7",
        "loop" => "done",
        v => v,
    };
    assert!(
        log.contains(&format!("Alert {expected} ")) && !log.contains("运行诊断"),
        "{log}"
    );
}

fn function_graph(bytes: &[u8]) -> Vec<u8> {
    use blueprint_definition::{
        FunctionPurity, GraphDefinition, InterfaceDeclaration, InterfaceKind, NodeData, PinType,
        PortDeclaration,
    };
    let mut doc = decode_program(bytes).unwrap();
    let main = doc.main_graph;
    let def = doc.attachment.inline_definition_mut().unwrap();
    let mut ids = SystemIdGenerator;
    let graph = ids.generate();
    let export = ids.generate();
    let port = |name: &str| PortDeclaration {
        id: SystemIdGenerator.generate(),
        name: name.into(),
        data_type: PinType::Integer,
    };
    let input = port("Operand");
    let output = port("Result");
    let (arg, result) = (input.id.to_string(), output.id.to_string());
    def.graphs.push(GraphDefinition {
        id: graph,
        name: "Identity".into(),
        locals: vec![],
        data: Default::default(),
    });
    def.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Identity".into(),
        graph: Some(graph),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: Default::default(),
        inputs: vec![input],
        outputs: vec![output],
        variable: None,
        event: None,
    });
    blueprint_editor::function_layout::initialize_function(def, export).unwrap();
    let body = &mut def.graphs.iter_mut().find(|g| g.id == graph).unwrap().data;
    let mut g = BlueprintEditor::from_graph_data(body).unwrap();
    let (entry, ret) = (g.nodes[0].id, g.nodes[1].id);
    wire(&mut g, entry, &arg, ret, &result);
    *body = g.to_graph_data().unwrap();
    let call = ids.generate();
    def.graphs
        .iter_mut()
        .find(|g| g.id == main)
        .unwrap()
        .data
        .push_node(NodeData::new(call, T::CallFunction), [420., 80.]);
    blueprint_editor::author_signature::configure_node(
        def,
        main,
        call,
        P::Export(Some(export)),
        &[],
    )
    .unwrap();
    let data = &mut def.graphs.iter_mut().find(|g| g.id == main).unwrap().data;
    let mut g = BlueprintEditor::from_graph_data(data).unwrap();
    let start = g
        .nodes
        .iter()
        .find(|n| n.template == T::BeginPlay)
        .unwrap()
        .id;
    let n = g.add_node(T::Integer, Vec2::new(50., 300.));
    g.node_mut(n).unwrap().property = P::Integer(42);
    let done = print(&mut g, "result", 80.);
    wire(&mut g, start, "then", call, "exec");
    wire(&mut g, n, "value", call, &arg);
    wire(&mut g, call, "then", done, "exec");
    wire(&mut g, call, &result, done, "value");
    *data = g.to_graph_data().unwrap();
    encode_program(&doc).unwrap()
}

#[test]
fn function_debug() {
    if std::env::var_os(CHILD).is_none() {
        run_project("flows::function_debug", function_graph);
        return;
    }
    let (mut app, mut input) = open_blueprint();
    wait_for(&mut app, &mut input, "Identity declaration", |a| {
        function_row(a, "Identity", "非纯函数")
    });
    let row = declaration_row(&app, "Identity", "非纯函数").unwrap();
    // Single click selects the declaration without navigating away from the caller.
    input.pointer_moved((row.bounds.min + row.bounds.max) * 0.5);
    input.primary_pressed();
    frame(&mut app, &mut input);
    input.primary_released();
    frame(&mut app, &mut input);
    wait_for(&mut app, &mut input, "editable function", |a| {
        control(a, "编辑函数").is_some_and(|n| n.enabled)
    });
    click(&mut app, &mut input, "编辑函数");
    edit_function_text(&mut app, &mut input, "Identity", "PassThrough");
    click(&mut app, &mut input, "确认修改");
    wait_for(&mut app, &mut input, "renamed function", |a| {
        function_row(a, "PassThrough", "非纯函数")
            && document_recovery_synced(a)
            && control(a, "调试当前图").is_some_and(|n| n.enabled)
    });
    click(&mut app, &mut input, "调试当前图");
    wait_for(&mut app, &mut input, "pause", |a| {
        control(a, "步过").is_some_and(|n| n.enabled)
    });
    // The argument may pause separately when evaluated on demand.
    let close = "关闭冻结代码，返回调试控制";
    for _ in 0..8 {
        click(&mut app, &mut input, "步入");
        frame(&mut app, &mut input);
        if control(&app, close).is_some() {
            let log = visible_labels(&app);
            assert!(log.contains("运行冻结代码 · PassThrough · 只读"), "{log}");
            click(&mut app, &mut input, close);
            break;
        }
    }
    wait_for(&mut app, &mut input, "callee argument", |a| {
        tree_rows(a, "Operand").iter().any(|row| {
            row.semantics
                .value
                .as_deref()
                .is_some_and(|v| v.ends_with("当前值: 42"))
        })
    });
    click(&mut app, &mut input, "堆栈 2");
    wait_for(&mut app, &mut input, "callee and caller stack", |a| {
        let log = visible_labels(a);
        log.contains("#1 · PassThrough") && log.contains("#2 · main")
    });
    click(&mut app, &mut input, "步出");
    wait_for(&mut app, &mut input, "caller restored", |a| {
        control(a, "堆栈 1").is_some() && visible_labels(a).contains("#1 · main")
    });
    click(&mut app, &mut input, "继续运行");
    wait_for(&mut app, &mut input, "function result", |a| {
        visible_labels(a).contains("Alert 42 ")
    });
}

#[test]
fn debug_new_function_implementation_directly() {
    debug_new_member(
        "flows::debug_new_function_implementation_directly",
        "新建函数",
        "EmptyFunction",
        "非纯函数",
    );
}

#[test]
fn debug_new_task_implementation_directly() {
    debug_new_member(
        "flows::debug_new_task_implementation_directly",
        "新建任务",
        "EmptyTask",
        "异步任务",
    );
}

fn debug_new_member(test: &str, create: &str, member: &str, kind: &str) {
    if std::env::var_os(CHILD).is_none() {
        run_project(test, |bytes| bytes.to_vec());
        return;
    }
    let (mut app, mut input) = open_blueprint();
    let enabled = |app: &CellEditor, name| control(app, name).is_some_and(|node| node.enabled);
    wait_for(&mut app, &mut input, create, |a| enabled(a, create));
    click(&mut app, &mut input, create);
    wait_for(&mut app, &mut input, "new member form", |a| {
        control(a, "创建").is_some()
    });
    edit_function_text(&mut app, &mut input, "", member);
    click(&mut app, &mut input, "创建");
    wait_for(&mut app, &mut input, "created member implementation", |a| {
        function_row(a, member, kind) && enabled(a, "打开实现图") && document_recovery_synced(a)
    });
    click(&mut app, &mut input, "打开实现图");
    let graph_suffix = format!(" · {member}");
    wait_for(&mut app, &mut input, "implementation graph ready", |a| {
        enabled(a, "调试当前图")
            && find_semantic(a, |node| {
                node.semantics.description.as_deref() == Some("Current location")
                    && node
                        .semantics
                        .label
                        .as_deref()
                        .is_some_and(|label| label.ends_with(&graph_suffix))
            })
            .is_some()
    });

    click(&mut app, &mut input, "调试当前图");
    let member_frame = format!("#1 · {member} · 帧");
    wait_for(&mut app, &mut input, "paused in the selected member", |a| {
        label(a, "已暂停").is_some() && enabled(a, "继续运行") && enabled(a, "堆栈 1")
    });
    click(&mut app, &mut input, "堆栈 1");
    wait_for(&mut app, &mut input, "selected implementation frame", |a| {
        visible_labels(a).contains(&member_frame)
    });
    click(&mut app, &mut input, "继续运行");
    wait_for(&mut app, &mut input, "member invocation completed", |a| {
        label(a, "已完成").is_some()
    });
    let log = visible_labels(&app);
    assert!(!log.contains("运行诊断"), "{log}");
}

#[path = "recursion.rs"]
mod recursion;
