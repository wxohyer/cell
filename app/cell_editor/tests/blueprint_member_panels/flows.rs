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
