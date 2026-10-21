//! The saved lesson is the product: UI nodes, ordinary Blueprint graphs and bindings.
#[path = "graph.rs"]
mod graph;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_ui::{plot::*, *};
use graph::{GraphRecipe, Out};
use std::collections::BTreeMap;
use ui_editor::layout_document::LayoutDocument;
type Widget = UiLayoutNode<cell_project::ProjectDomainAssetReference>;
fn widget(tag: &str, name: &str, text: &str) -> Widget {
    let mut w = Widget::new(tag);
    w.name = name.into();
    w.text = text.into();
    // Recipe rows have explicit outer heights; container defaults must not consume them.
    if matches!(tag, "HBox" | "VBox") {
        w.attributes.insert("padding".into(), "0".into());
    }
    if tag == "ScrollView" {
        w.attributes
            .insert("horizontal-scroll".into(), "false".into());
    }
    w
}
fn append(
    doc: &mut LayoutDocument,
    parent: UiNodeId,
    mut node: Widget,
    width: Option<f32>,
    height: Option<f32>,
    grow: f32,
) -> UiNodeId {
    let base = node.name.clone();
    let mut suffix = 1;
    while doc.nodes.values().any(|other| other.name == node.name) {
        node.name = format!("{base} · {suffix}");
        suffix += 1;
    }
    let id = node.id;
    let item = StoredItemLayout {
        width: width
            .map(StoredLength::Pixels)
            .unwrap_or(StoredLength::Auto),
        height: height
            .map(StoredLength::Pixels)
            .unwrap_or(StoredLength::Auto),
        ..Default::default()
    };
    let slot = match doc.nodes[&parent].tag.as_str() {
        "OverlayPanel" => StoredSlot::Overlay {
            item,
            horizontal: StoredAlign::Stretch,
            vertical: StoredAlign::Stretch,
        },
        "ScrollView" => StoredSlot::Content {},
        _ => StoredSlot::Linear {
            item,
            grow,
            cross_align: StoredAlign::Stretch,
        },
    };
    doc.nodes
        .get_mut(&parent)
        .unwrap()
        .children
        .push(ChildLink {
            child: id,
            public_slot: None,
            slot,
        });
    doc.nodes.insert(id, node);
    id
}
fn label(
    doc: &mut LayoutDocument,
    parent: UiNodeId,
    name: &str,
    text: &str,
    height: f32,
) -> UiNodeId {
    append(
        doc,
        parent,
        widget("Label", name, text),
        None,
        Some(height),
        0.,
    )
}
fn button(doc: &mut LayoutDocument, parent: UiNodeId, text: &str) -> UiNodeId {
    append(
        doc,
        parent,
        widget("Button", text, text),
        None,
        Some(34.),
        1.,
    )
}
struct Controls {
    plot: BindingId,
    trace: BindingId,
    formula: BindingId,
    properties: BindingId,
    status: BindingId,
    mode: BindingId,
    sliders: [BindingId; 3],
    numbers: [BindingId; 3],
    labels: [BindingId; 3],
}
#[derive(Clone, Copy)]
struct Variables {
    a: VariableId,
    b: VariableId,
    c: VariableId,
    h: VariableId,
    k: VariableId,
    r1: VariableId,
    r2: VariableId,
    form: VariableId,
    u: [VariableId; 3],
    independent: VariableId,
    strict: VariableId,
    draft_valid: VariableId,
    trace: VariableId,
    segment: VariableId,
    family: VariableId,
    pending_family: VariableId,
    answers: VariableId,
    snapshots: [[VariableId; 3]; 3],
}
fn curve(
    g: &mut GraphRecipe,
    form: i64,
    plot: UiNodeId,
    slot: BehaviorSlotId,
    v: Variables,
) -> PlotCurveBinding {
    let names = match form {
        0 => ["x", "a", "b", "c"],
        1 => ["x", "a", "h", "k"],
        _ => ["x", "a", "r₁", "r₂"],
    };
    let title = match form {
        0 => "General · a*x*x+b*x+c",
        1 => "Vertex · a*(x-h)^2+k",
        _ => "Factored · a*(x-r₁)*(x-r₂)",
    };
    let (function, ins, outs, entry, ret) = g.pure(title, &names, false);
    let x = Out(entry.0, ins[0].to_string());
    let a = Out(entry.0, ins[1].to_string());
    let p = Out(entry.0, ins[2].to_string());
    let q = Out(entry.0, ins[3].to_string());
    let y = match form {
        0 => {
            let square = g.binary(NodeTemplate::Multiply, x.clone(), x.clone());
            let ax = g.binary(NodeTemplate::Multiply, a, square);
            let bx = g.binary(NodeTemplate::Multiply, p, x);
            let sum = g.binary(NodeTemplate::Add, ax, bx);
            g.binary(NodeTemplate::Add, sum, q)
        }
        1 => {
            let offset = g.binary(NodeTemplate::Subtract, x, p);
            let square = g.binary(NodeTemplate::Multiply, offset.clone(), offset);
            let result = g.binary(NodeTemplate::Multiply, a, square);
            g.binary(NodeTemplate::Add, result, q)
        }
        _ => {
            let left = g.binary(NodeTemplate::Subtract, x.clone(), p);
            let right = g.binary(NodeTemplate::Subtract, x, q);
            let product = g.binary(NodeTemplate::Multiply, left, right);
            g.binary(NodeTemplate::Multiply, a, product)
        }
    };
    g.wire(y, ret, outs[0].to_string());
    let variables = match form {
        0 => [v.a, v.b, v.c],
        1 => [v.a, v.h, v.k],
        _ => [v.a, v.r1, v.r2],
    };
    PlotCurveBinding {
        version: 1,
        id: SystemIdGenerator.generate(),
        target: plot,
        behavior_slot: slot,
        definition: g.definition.id,
        function,
        x: ins[0],
        y: outs[0],
        valid: None,
        parameters: ins[1..].iter().copied().zip(variables).collect(),
        label: match form {
            0 => "一般式",
            1 => "顶点式",
            _ => "交点式",
        }
        .into(),
        color: match form {
            0 => [0.19, 0.73, 0.98, 1.],
            1 => [0.98, 0.65, 0.23, 1.],
            _ => [0.78, 0.48, 0.94, 1.],
        },
        domain: None,
    }
}
fn annotate(g: &mut GraphRecipe, c: &Controls, items: Out) {
    let revision = g.int(0);
    g.host(
        HostOperation::UiPlotSetAnnotations,
        c.plot,
        vec![("items", items), ("expected_parameter_revision", revision)],
    );
}
fn append_annotation(g: &mut GraphRecipe, items: Out, item: Out) -> Out {
    g.call(
        "org.cell.plot",
        "append",
        vec![("items", items), ("item", item)],
    )["result"]
        .clone()
}
fn point(g: &mut GraphRecipe, x: Out, y: Out, text: &str, color: [f32; 4]) -> Out {
    let label = g.string(text);
    let color = g.color(color);
    g.call(
        "org.cell.plot",
        "point",
        vec![("x", x), ("y", y), ("label", label), ("color", color)],
    )["result"]
        .clone()
}
fn reject(g: &mut GraphRecipe, v: Variables, c: &Controls, text: &str) {
    let no = g.boolean(false);
    g.set(v.draft_valid, no);
    g.text_literal(c.status, text);
}
fn active_parameters(g: &mut GraphRecipe, v: Variables) -> ExportId {
    let (export, ret) = g.command("保持活动表达式的原始完整精度参数");
    let is_vertex = g.equal_int(v.form, 1);
    let (vertex, other) = g.branch(is_vertex);
    g.flow = Some(vertex);
    let h = g.get(v.u[1]);
    let k = g.get(v.u[2]);
    g.set(v.h, h);
    g.set(v.k, k);
    g.return_to(ret);
    g.flow = Some(other);
    let is_factored = g.equal_int(v.form, 2);
    let (factored, general) = g.branch(is_factored);
    g.flow = Some(factored);
    let r1 = g.get(v.u[1]);
    let r2 = g.get(v.u[2]);
    g.set(v.r1, r1);
    g.set(v.r2, r2);
    g.return_to(ret);
    g.flow = Some(general);
    g.return_to(ret);
    export
}
fn complete_refresh(g: &mut GraphRecipe, c: &Controls, ret: blueprint_definition::NodeId) {
    g.text_literal(
        c.status,
        "参数、公式与性质已确认；曲线按预算更新。显示数值为近似值。",
    );
    g.return_to(ret);
}
fn clear_traces(g: &mut GraphRecipe, c: &Controls, series: &[PlotSeriesId]) {
    for id in series {
        let id = g.name(&id.to_string());
        g.host(HostOperation::UiPlotClearTrace, c.plot, vec![("trace", id)]);
    }
}
fn trace_point(
    g: &mut GraphRecipe,
    v: Variables,
    c: &Controls,
    series: PlotSeriesId,
    x: Out,
    y: Out,
) {
    let trace = g.name(&series.to_string());
    let revision = g.int(0);
    let segment = g.get(v.segment);
    let lifetime = g.float(30.);
    g.host(
        HostOperation::UiPlotAppendTracePoint,
        c.plot,
        vec![
            ("trace", trace),
            ("x", x),
            ("y", y),
            ("expected_parameter_revision", revision),
            ("segment", segment),
            ("lifetime", lifetime),
        ],
    );
}
fn commit_family(
    g: &mut GraphRecipe,
    v: Variables,
    c: &Controls,
    series: &[PlotSeriesId],
) -> ExportId {
    let (export, ret) = g.command("换参数家族时分段；轨迹计数有界且不回绕");
    let family = g.get(v.family);
    let pending = g.get(v.pending_family);
    let same = g.compare(CompareMode::Equal, family, pending);
    let (same, changed) = g.branch(same);
    g.flow = Some(same);
    g.return_to(ret);
    g.flow = Some(changed);
    let current = g.get(v.segment);
    let maximum = g.int(1_000_000);
    let allowed = g.compare(CompareMode::Less, current, maximum);
    let (allowed, full) = g.branch(allowed);
    g.flow = Some(full);
    let no = g.boolean(false);
    g.set(v.trace, no.clone());
    g.value(c.trace, no);
    clear_traces(g, c, series);
    g.return_to(ret);
    g.flow = Some(allowed);
    let previous = g.get(v.segment);
    let previous = g.convert(previous, PinType::Number);
    let one = g.float(1.);
    let next = g.binary(NodeTemplate::Add, previous, one);
    let next = g.convert(next, PinType::Integer);
    g.set(v.segment, next);
    let family = g.get(v.pending_family);
    g.set(v.family, family);
    g.return_to(ret);
    export
}
fn refresh(
    g: &mut GraphRecipe,
    v: Variables,
    c: &Controls,
    series: &[PlotSeriesId],
    active_parameters: ExportId,
) -> ExportId {
    let (export, ret) = g.command("刷新公式、系数、性质、标记与轨迹（同一快照）");
    g.text_literal(c.status, "正在更新本轮参数、公式、性质与标记…");
    let vertex = g.call_vars("vertex", &[("a", v.a), ("b", v.b), ("c", v.c)]);
    g.set(v.h, vertex["x"].clone());
    g.set(v.k, vertex["y"].clone());
    let roots = g.call_vars("roots", &[("a", v.a), ("b", v.b), ("c", v.c)]);
    g.set(v.r1, roots["first"].clone());
    g.set(v.r2, roots["second"].clone());
    g.invoke(active_parameters);
    for i in 0..3 {
        g.sync(c.sliders[i], v.u[i]);
        g.sync(c.numbers[i], v.u[i]);
    }
    let args = vec![
        ("form", g.get(v.form)),
        ("a", g.get(v.u[0])),
        ("p", g.get(v.u[1])),
        ("q", g.get(v.u[2])),
    ];
    let formula = g.call("org.cell.polynomial", "latex", args)["result"].clone();
    g.text(c.formula, formula);
    let properties =
        g.call_vars("describe", &[("a", v.a), ("b", v.b), ("c", v.c)])["result"].clone();
    g.text(c.properties, properties);
    for i in 0..3 {
        let name = g.name(&series[i].to_string());
        let visible = g.equal_int(v.form, i as i64);
        g.host(
            HostOperation::UiPlotSetCurveVisible,
            c.plot,
            vec![("series", name), ("visible", visible)],
        );
    }
    let same = g.get(v.independent);
    let (independent, equivalent) = g.branch(same);
    g.flow = Some(independent);
    g.text_literal(
        c.mode,
        "独立探究 · 每种表达式保留自己的参数，切换可能改变曲线",
    );
    let independent_end = g.flow.take();
    g.flow = Some(equivalent);
    g.text_literal(c.mode, "同一函数的三种表示 · 切换写法保持函数和视图");
    let equivalent_end = g.flow.take();
    let join = g.add(
        NodeTemplate::Branch,
        NodeProperty::None,
        "按当前形式说明系数",
    );
    if let Some(e) = independent_end {
        g.wire(e, join, "exec");
    }
    if let Some(e) = equivalent_end {
        g.wire(e, join, "exec");
    }
    let general = g.equal_int(v.form, 0);
    g.wire(general, join, "condition");
    g.flow = Some(Out(join, "true".into()));
    g.text_literal(c.labels[0], "a · 二次项系数（严格任务中 a≠0）");
    g.text_literal(c.labels[1], "b · 一次项系数");
    g.text_literal(c.labels[2], "c · y轴截距");
    let end0 = g.flow.take();
    g.flow = Some(Out(join, "false".into()));
    let is_vertex = g.equal_int(v.form, 1);
    let (flow1, flow2) = g.branch(is_vertex);
    g.flow = Some(flow1);
    g.text_literal(c.labels[0], "a · 固定顶点时观察开口与宽窄");
    g.text_literal(c.labels[1], "h · 顶点横坐标");
    g.text_literal(c.labels[2], "k · 顶点纵坐标");
    let end1 = g.flow.take();
    g.flow = Some(flow2);
    g.text_literal(c.labels[0], "a · 开口系数");
    g.text_literal(c.labels[1], "r₁ · 第一个实根");
    g.text_literal(c.labels[2], "r₂ · 第二个实根");
    let end2 = g.flow.take();
    let check = g.add(
        NodeTemplate::Branch,
        NodeProperty::None,
        "存在二次顶点时绘制辅助信息",
    );
    for flow in [end0, end1, end2].into_iter().flatten() {
        g.wire(flow, check, "exec");
    }
    g.wire(vertex["valid"].clone(), check, "condition");
    let empty = g.call("org.cell.plot", "empty", vec![])["result"].clone();
    g.flow = Some(Out(check, "false".into()));
    annotate(g, c, empty.clone());
    complete_refresh(g, c, ret);
    g.flow = Some(Out(check, "true".into()));
    let marker_label = SystemIdGenerator.generate();
    g.definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == g.graph)
        .unwrap()
        .locals
        .push(LocalVariableDeclaration {
            id: marker_label,
            name: "顶点标记说明".into(),
            data_type: PinType::String,
            default: AuthorValue::String("V · 顶点".into()),
        });
    let one = g.int(1);
    let repeated = g.compare(CompareMode::Equal, roots["count"].clone(), one);
    let (repeated, normal) = g.branch(repeated);
    let mut label_ends = Vec::new();
    for (flow, label) in [(repeated, "V = x₁ · 重根"), (normal, "V · 顶点")] {
        g.flow = Some(flow);
        let node = g.add(
            NodeTemplate::SetLocal,
            NodeProperty::Local(Some(marker_label)),
            "避免重根与顶点重复标记",
        );
        let label = g.string(label);
        g.wire(label, node, "value");
        g.effect(node);
        label_ends.push(g.flow.take().unwrap());
    }
    let label = g.add(
        NodeTemplate::GetLocal,
        NodeProperty::Local(Some(marker_label)),
        "当前顶点标记说明",
    );
    let color = g.color([1., 0.66, 0.18, 1.]);
    let marker = g.call(
        "org.cell.plot",
        "point",
        vec![
            ("x", vertex["x"].clone()),
            ("y", vertex["y"].clone()),
            ("label", Out(label, "out".into())),
            ("color", color),
        ],
    )["result"]
        .clone();
    let items = append_annotation(g, empty, marker);
    let label = g.string("对称轴");
    let color = g.color([0.7, 0.75, 0.84, 1.]);
    let axis = g.call(
        "org.cell.plot",
        "vertical",
        vec![
            ("x", vertex["x"].clone()),
            ("label", label),
            ("color", color),
        ],
    )["result"]
        .clone();
    let items = append_annotation(g, items, axis);
    let tracing = g.get(v.trace);
    let (yes, no) = g.branch(tracing);
    for end in label_ends {
        g.wire(end, yes.0, "exec");
    }
    g.flow = Some(yes);
    let first = g.equal_int(v.family, 0);
    let (a, other) = g.branch(first);
    g.flow = Some(a);
    trace_point(g, v, c, series[0], vertex["x"].clone(), vertex["y"].clone());
    let end_a = g.flow.take();
    g.flow = Some(other);
    let second = g.equal_int(v.family, 1);
    let (p, q) = g.branch(second);
    g.flow = Some(p);
    trace_point(g, v, c, series[1], vertex["x"].clone(), vertex["y"].clone());
    let end_p = g.flow.take();
    g.flow = Some(q);
    trace_point(g, v, c, series[2], vertex["x"].clone(), vertex["y"].clone());
    let end_q = g.flow.take();
    let root_check = g.add(NodeTemplate::Branch, NodeProperty::None, "实根数量决定标记");
    for flow in [end_a, end_p, end_q, Some(no)].into_iter().flatten() {
        g.wire(flow, root_check, "exec");
    }
    let zero = g.int(1);
    let has_roots = g.compare(CompareMode::Greater, roots["count"].clone(), zero);
    g.wire(has_roots, root_check, "condition");
    g.flow = Some(Out(root_check, "false".into()));
    annotate(g, c, items.clone());
    complete_refresh(g, c, ret);
    g.flow = Some(Out(root_check, "true".into()));
    let y = g.float(0.);
    let first = point(
        g,
        roots["first"].clone(),
        y,
        "x₁ · 根",
        [0.85, 0.42, 0.93, 1.],
    );
    let first = append_annotation(g, items, first);
    let y = g.float(0.);
    let second = point(
        g,
        roots["second"].clone(),
        y,
        "x₂ · 根",
        [0.85, 0.42, 0.93, 1.],
    );
    let both = append_annotation(g, first, second);
    annotate(g, c, both);
    complete_refresh(g, c, ret);
    export
}
fn restore(g: &mut GraphRecipe, v: Variables, refresh: ExportId) -> ExportId {
    let (export, ret) = g.command("取消数字草稿，恢复活动表达式的已接受参数");
    let a = g.get(v.a);
    g.set(v.u[0], a);
    let yes = g.boolean(true);
    g.set(v.draft_valid, yes);
    let general = g.equal_int(v.form, 0);
    let (zero, other) = g.branch(general);
    g.flow = Some(zero);
    let p = g.get(v.b);
    let q = g.get(v.c);
    g.set(v.u[1], p);
    g.set(v.u[2], q);
    g.invoke(refresh);
    g.return_to(ret);
    g.flow = Some(other);
    let vertex = g.equal_int(v.form, 1);
    let (one, two) = g.branch(vertex);
    for (flow, p, q) in [(one, v.h, v.k), (two, v.r1, v.r2)] {
        g.flow = Some(flow);
        let p = g.get(p);
        let q = g.get(q);
        g.set(v.u[1], p);
        g.set(v.u[2], q);
        g.invoke(refresh);
        g.return_to(ret);
    }
    export
}
fn sync_view(
    g: &mut GraphRecipe,
    result: blueprint_definition::NodeId,
    bindings: &[BindingId],
    variables: &[VariableId],
) {
    for (index, key) in [
        "actual_x_min",
        "actual_x_max",
        "actual_y_min",
        "actual_y_max",
    ]
    .into_iter()
    .enumerate()
    {
        let value = Out(result, key.into());
        g.set(variables[index], value.clone());
        g.value(bindings[index], value);
    }
}
fn apply(
    g: &mut GraphRecipe,
    v: Variables,
    c: &Controls,
    refresh: ExportId,
    family: ExportId,
) -> ExportId {
    let (export, ret) = g.command("接受有效表达式并记录独立模板");
    let args = vec![
        ("form", g.get(v.form)),
        ("a", g.get(v.u[0])),
        ("p", g.get(v.u[1])),
        ("q", g.get(v.u[2])),
    ];
    let coefficients = g.call("org.cell.polynomial", "coefficients", args);
    let (valid, invalid) = g.branch(coefficients["valid"].clone());
    g.flow = Some(invalid);
    reject(g, v, c, "表达式超出有限数值范围；原函数和视图保留");
    g.return_to(ret);
    g.flow = Some(valid);
    g.invoke(family);
    let a = g.get(v.u[0]);
    g.set(v.a, a);
    g.set(v.b, coefficients["b"].clone());
    g.set(v.c, coefficients["c"].clone());
    let yes = g.boolean(true);
    g.set(v.draft_valid, yes);
    let general = g.equal_int(v.form, 0);
    let (zero, other) = g.branch(general);
    g.flow = Some(zero);
    for i in 0..3 {
        let value = g.get(v.u[i]);
        g.set(v.snapshots[0][i], value);
    }
    g.invoke(refresh);
    g.return_to(ret);
    g.flow = Some(other);
    let vertex = g.equal_int(v.form, 1);
    let (one, two) = g.branch(vertex);
    for (flow, index) in [(one, 1), (two, 2)] {
        g.flow = Some(flow);
        for i in 0..3 {
            let value = g.get(v.u[i]);
            g.set(v.snapshots[index][i], value);
        }
        g.invoke(refresh);
        g.return_to(ret);
    }
    export
}
fn commit(g: &mut GraphRecipe, v: Variables, c: &Controls, apply: ExportId) -> ExportId {
    let (export, ret) = g.command("确认系数：严格二次任务检查 a≠0");
    let strict = g.get(v.strict);
    let (strict, observe) = g.branch(strict);
    g.flow = Some(observe);
    g.invoke(apply);
    g.return_to(ret);
    g.flow = Some(strict);
    let a = g.get(v.u[0]);
    let zero = g.float(0.);
    let valid = g.compare(CompareMode::NotEqual, a, zero);
    let (valid, invalid) = g.branch(valid);
    g.flow = Some(valid);
    g.invoke(apply);
    g.return_to(ret);
    g.flow = Some(invalid);
    reject(
        g,
        v,
        c,
        "严格二次函数要求 a≠0；0 未接受，原函数保留。修改数值或取消无效输入。",
    );
    g.return_to(ret);
    export
}
fn switch(
    g: &mut GraphRecipe,
    target: i64,
    v: Variables,
    c: &Controls,
    commit: ExportId,
    refresh: ExportId,
    series: &[PlotSeriesId],
) -> ExportId {
    let (export, ret) = g.command(&format!(
        "切换到{}：等价转换或恢复独立快照",
        ["一般式", "顶点式", "交点式"][target as usize]
    ));
    let current = g.equal_int(v.form, target);
    let (same, different) = g.branch(current);
    g.flow = Some(same);
    g.return_to(ret);
    g.flow = Some(different);
    let valid = g.get(v.draft_valid);
    let (valid, invalid) = g.branch(valid);
    g.flow = Some(invalid);
    g.text_literal(c.status, "先修正或取消无效数字输入，再切换表达式");
    g.return_to(ret);
    g.flow = Some(valid);
    let independent = g.get(v.independent);
    let (independent, equivalent) = g.branch(independent);
    g.flow = Some(independent);
    clear_traces(g, c, series);
    let code = g.int(target);
    g.set(v.form, code);
    for i in 0..3 {
        let value = g.get(v.snapshots[target as usize][i]);
        g.set(v.u[i], value);
    }
    g.invoke(commit);
    g.return_to(ret);
    g.flow = Some(equivalent);
    let args = vec![
        ("form", g.int(target)),
        ("a", g.get(v.a)),
        ("b", g.get(v.b)),
        ("c", g.get(v.c)),
    ];
    let converted = g.call("org.cell.polynomial", "representation", args);
    let (valid, invalid) = g.branch(converted["valid"].clone());
    g.flow = Some(invalid);
    g.text_literal(
        c.status,
        "该形式不可用：需要非零二次项、实根及足够数值精度；函数、形式和视图保留",
    );
    g.return_to(ret);
    g.flow = Some(valid);
    clear_traces(g, c, series);
    let code = g.int(target);
    g.set(v.form, code);
    let a = g.get(v.a);
    g.set(v.u[0], a);
    g.set(v.u[1], converted["p"].clone());
    g.set(v.u[2], converted["q"].clone());
    g.invoke(refresh);
    g.return_to(ret);
    export
}
fn gallery(
    doc: &mut LayoutDocument,
    g: &mut GraphRecipe,
    root: UiNodeId,
    slot: BehaviorSlotId,
) -> UiNodeId {
    let mut panel = widget("VBox", "通用函数画廊", " ");
    panel.visible = false;
    let panel = append(doc, root, panel, None, None, 1.);
    label(
        doc,
        panel,
        "画廊说明",
        "正弦 / 指数 / 对数 / 倒数 / 分段函数；定义域外保留缺口，不跨间断点连线。",
        30.,
    );
    let coefficient_row = append(
        doc,
        panel,
        widget("HBox", "画廊系数", ""),
        None,
        Some(62.),
        0.,
    );
    let mut coefficients = Vec::new();
    let mut coefficient_controls = Vec::new();
    for (key, title, value) in [
        ("a", "a · 振幅 / 整体倍数", 1.),
        ("b", "b · 频率 / 增长率", 1.),
        ("c", "c · 正弦相位（弧度）", 0.),
    ] {
        let column = append(
            doc,
            coefficient_row,
            widget("VBox", &format!("画廊{key}列"), ""),
            None,
            None,
            1.,
        );
        label(doc, column, &format!("画廊{key}标签"), title, 24.);
        let mut number = widget("InputNumber", &format!("画廊系数{key}"), "");
        number.attributes.extend(BTreeMap::from([
            ("min".into(), "-3".into()),
            ("max".into(), "3".into()),
            ("step".into(), "0.1".into()),
            ("value".into(), value.to_string()),
        ]));
        let number = append(doc, column, number, None, Some(34.), 0.);
        let variable = g.variable(
            &format!("画廊系数{key}"),
            PinType::Number,
            AuthorValue::Number(value),
        );
        coefficients.push(variable);
        coefficient_controls.push(g.bind(&format!("画廊系数{key}"), number));
    }
    let row = append(
        doc,
        panel,
        widget("HBox", "函数画廊上排", ""),
        None,
        None,
        1.,
    );
    let row2 = append(
        doc,
        panel,
        widget("HBox", "函数画廊下排", ""),
        None,
        None,
        1.,
    );
    for (index, (function, label_text, valid)) in [
        ("sin", "a·sin(bx+c)", false),
        ("exp", "a·exp(bx)", false),
        ("try_log", "ln(x)", true),
        ("try_divide", "1/x", true),
        ("step", "分段：x<0 时 -2，否则 2", false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut plot = widget("Plot", label_text, "");
        plot.attributes.extend(BTreeMap::from([
            ("x-min".into(), "-5".into()),
            ("x-max".into(), "5".into()),
            ("y-min".into(), "-4".into()),
            ("y-max".into(), "6".into()),
        ]));
        let plot = append(
            doc,
            if index < 3 { row } else { row2 },
            plot,
            None,
            None,
            1.,
        );
        let names: &[&str] = match function {
            "sin" => &["x", "a", "b", "c"],
            "exp" => &["x", "a", "b"],
            _ => &["x"],
        };
        let (export, ins, outs, entry, ret) = g.pure(label_text, names, valid);
        let x = Out(entry.0, ins[0].to_string());
        if function == "step" {
            let zero = g.float(0.);
            let condition = g.compare(CompareMode::Less, x, zero);
            // A pure branch with a graph-local result, one shared Return.
            let local = SystemIdGenerator.generate();
            g.definition
                .graphs
                .iter_mut()
                .find(|graph| graph.id == g.graph)
                .unwrap()
                .locals
                .push(LocalVariableDeclaration {
                    id: local,
                    name: "分段结果".into(),
                    data_type: PinType::Number,
                    default: AuthorValue::Number(0.),
                });
            g.flow = Some(Out(entry.0, "then".into()));
            let (negative, positive) = g.branch(condition);
            // Remove the direct entry→return edge installed for ordinary pure functions.
            // A dedicated branch rewrite below preserves one Return.
            g.remove_wire(entry.0, ret, "exec");
            for (flow, value) in [(negative, -2.), (positive, 2.)] {
                g.flow = Some(flow);
                let set = g.add(
                    NodeTemplate::SetLocal,
                    NodeProperty::Local(Some(local)),
                    "分段值",
                );
                let value = g.float(value);
                g.wire(value, set, "value");
                g.effect(set);
                g.return_to(ret);
            }
            let get = g.add(
                NodeTemplate::GetLocal,
                NodeProperty::Local(Some(local)),
                "返回所选分段",
            );
            g.wire(Out(get, "out".into()), ret, outs[0].to_string());
        } else if function == "sin" || function == "exp" {
            let a = Out(entry.0, ins[1].to_string());
            let b = Out(entry.0, ins[2].to_string());
            let bx = g.binary(NodeTemplate::Multiply, b, x);
            let input = if function == "sin" {
                let c = Out(entry.0, ins[3].to_string());
                g.binary(NodeTemplate::Add, bx, c)
            } else {
                bx
            };
            let input = g.convert(input, PinType::Number);
            let result =
                g.call("org.cell.math", function, vec![("value", input)])["result"].clone();
            let y = g.binary(NodeTemplate::Multiply, a, result);
            g.wire(y, ret, outs[0].to_string());
        } else {
            let args = match function {
                "try_divide" => {
                    let one = g.float(1.);
                    vec![("lhs", one), ("rhs", x)]
                }
                "try_log" => {
                    let base = g.float(std::f64::consts::E);
                    vec![("value", x), ("base", base)]
                }
                _ => vec![("value", x)],
            };
            let result = g.call("org.cell.math", function, args);
            g.wire(result["result"].clone(), ret, outs[0].to_string());
            if valid {
                g.wire(result["valid"].clone(), ret, outs[1].to_string());
            }
        }
        doc.plot_curves.push(PlotCurveBinding {
            version: 1,
            id: SystemIdGenerator.generate(),
            target: plot,
            behavior_slot: slot,
            definition: g.definition.id,
            function: export,
            x: ins[0],
            y: outs[0],
            valid: valid.then(|| outs[1]),
            parameters: ins[1..]
                .iter()
                .copied()
                .zip(coefficients.iter().copied())
                .collect(),
            label: label_text.into(),
            color: [0.98, 0.66, 0.24, 1.],
            domain: None,
        });
    }
    for (index, target) in coefficient_controls.into_iter().enumerate() {
        let value = g
            .event(
                &format!("画廊系数{index}确认"),
                "ui.value_changed",
                Some(target),
                Some(PinType::Number),
            )
            .unwrap();
        g.set(coefficients[index], value);
    }
    panel
}
pub fn document() -> LayoutDocument {
    let mut root = widget("VBox", "抛物线实验室", " ");
    root.attributes.insert("padding".into(), "12".into());
    let mut doc = LayoutDocument::new("抛物线实验室 · 2×45分钟", root);
    let root = doc.root;
    doc.stylesheet = "Label { font-size: 15; } Button { font-size: 14; }".into();
    let heading = label(
        &mut doc,
        root,
        "课题",
        "抛物线实验室  /  从表达式到图像",
        40.,
    );
    doc.nodes
        .get_mut(&heading)
        .unwrap()
        .attributes
        .insert("font-size".into(), "25".into());
    let toolbar = append(
        &mut doc,
        root,
        widget("HBox", "课堂导航", ""),
        None,
        Some(38.),
        0.,
    );
    let lesson_tab = button(&mut doc, toolbar, "二次函数实验");
    let gallery_tab = button(&mut doc, toolbar, "通用函数画廊");
    let answer_button = button(&mut doc, toolbar, "显示 / 隐藏性质答案");
    let reset_button = button(&mut doc, toolbar, "重置参数");
    let cancel_button = button(&mut doc, toolbar, "取消无效输入");
    let mode_label = label(
        &mut doc,
        root,
        "模式说明",
        "同一函数的三种表示 · 切换写法保持函数和视图",
        28.,
    );
    let body = append(
        &mut doc,
        root,
        widget("OverlayPanel", "课堂主内容区", ""),
        None,
        None,
        1.,
    );
    let workspace = append(
        &mut doc,
        body,
        widget("HBox", "实验工作区", ""),
        None,
        None,
        1.,
    );
    let left_scroll = append(
        &mut doc,
        workspace,
        widget("ScrollView", "系数区独立滚动", ""),
        Some(255.),
        None,
        0.,
    );
    let left = append(
        &mut doc,
        left_scroll,
        widget("VBox", "表达式与系数", ""),
        None,
        None,
        0.,
    );
    let forms = append(
        &mut doc,
        left,
        widget("HBox", "表达式选择", ""),
        None,
        Some(36.),
        0.,
    );
    let form_buttons = [
        button(&mut doc, forms, "一般式"),
        button(&mut doc, forms, "顶点式"),
        button(&mut doc, forms, "交点式"),
    ];
    let mut independent = widget("Checkbox", "独立探究", "独立探究（分式保存参数）");
    independent
        .attributes
        .insert("checked".into(), "false".into());
    let independent = append(&mut doc, left, independent, None, Some(30.), 0.);
    let mut degenerate = widget("Checkbox", "观察退化", "观察退化（允许 a=0）");
    degenerate
        .attributes
        .insert("checked".into(), "false".into());
    let degenerate = append(&mut doc, left, degenerate, None, Some(30.), 0.);
    let mut formula = widget("MathFormula", "当前表达式", "y=x^2-2x-3");
    formula.attributes.insert("font-size".into(), "24".into());
    let mut formula_frame = widget("ScrollView", "公式预览框内横向滚动", "");
    formula_frame
        .attributes
        .insert("horizontal-scroll".into(), "true".into());
    formula_frame
        .attributes
        .insert("vertical-scroll".into(), "false".into());
    let formula_frame = append(&mut doc, left, formula_frame, None, Some(80.), 0.);
    let formula = append(&mut doc, formula_frame, formula, None, None, 0.);
    let mut sliders = Vec::new();
    let mut numbers = Vec::new();
    let mut coefficient_labels = Vec::new();
    for (index, (text, value)) in [
        ("a · 二次项系数", 1.),
        ("b · 一次项系数", -2.),
        ("c · y轴截距", -3.),
    ]
    .into_iter()
    .enumerate()
    {
        coefficient_labels.push(label(&mut doc, left, text, text, 25.));
        let row = append(
            &mut doc,
            left,
            widget("HBox", &format!("系数{index}输入"), ""),
            None,
            Some(38.),
            0.,
        );
        let mut slider = widget("Slider", &format!("系数{index}滑条"), "");
        let mut number = widget("InputNumber", &format!("系数{index}数字"), "");
        for node in [&mut slider, &mut number] {
            node.attributes.extend(BTreeMap::from([
                ("min".into(), "-1000000000".into()),
                ("max".into(), "1000000000".into()),
                ("step".into(), "0.1".into()),
                ("value".into(), value.to_string()),
            ]));
        }
        number
            .attributes
            .insert("format".into(), "roundtrip".into());
        number.attributes.remove("min");
        number.attributes.remove("max");
        // Slider uses the teaching range; the number field retains out-of-range equivalent values.
        slider
            .attributes
            .insert("min".into(), if index == 0 { "-3" } else { "-8" }.into());
        slider
            .attributes
            .insert("max".into(), if index == 0 { "3" } else { "8" }.into());
        sliders.push(append(&mut doc, row, slider, None, None, 1.));
        numbers.push(append(&mut doc, row, number, Some(92.), None, 0.));
    }
    let presets = append(
        &mut doc,
        left,
        widget("HBox", "判别式实验预设", ""),
        None,
        Some(36.),
        0.,
    );
    let preset_buttons = [
        button(&mut doc, presets, "两根"),
        button(&mut doc, presets, "重根"),
        button(&mut doc, presets, "无根"),
    ];
    label(
        &mut doc,
        left,
        "输入提示",
        "Enter/失焦确认数字，Esc取消数字草稿。\n严格任务a=0不生效；数值显示经过舍入。
滑条仅作有限范围探究，完整值以数字框为准。",
        50.,
    );
    let center = append(
        &mut doc,
        workspace,
        widget("VBox", "通用 Plot 绘图区", ""),
        None,
        None,
        1.,
    );
    let plot_tools = append(
        &mut doc,
        center,
        widget("HBox", "视图工具", ""),
        None,
        Some(36.),
        0.,
    );
    let view_reset = button(&mut doc, plot_tools, "复位视图");
    let fit = button(&mut doc, plot_tools, "适配关键点");
    let lock_x = button(&mut doc, plot_tools, "仅 X");
    let both = button(&mut doc, plot_tools, "双轴");
    let equal = button(&mut doc, plot_tools, "单位等比例");
    let mut plot = widget("Plot", "函数曲线", " ");
    plot.attributes.extend(BTreeMap::from([
        ("x-min".into(), "-6".into()),
        ("x-max".into(), "6".into()),
        ("y-min".into(), "-8".into()),
        ("y-max".into(), "8".into()),
    ]));
    let plot = append(&mut doc, center, plot, None, None, 1.);
    label(
        &mut doc,
        center,
        "坐标范围字段说明",
        "坐标范围（从左到右）：x 最小 / x 最大 / y 最小 / y 最大",
        22.,
    );
    let ranges = append(
        &mut doc,
        center,
        widget("HBox", "自定义坐标范围", ""),
        None,
        Some(36.),
        0.,
    );
    let mut range_nodes = Vec::new();
    for (name, value) in [
        ("x最小值", -6.),
        ("x最大值", 6.),
        ("y最小值", -8.),
        ("y最大值", 8.),
    ] {
        let mut n = widget("InputNumber", name, "");
        n.attributes.extend(BTreeMap::from([
            ("min".into(), "-1000000000".into()),
            ("max".into(), "1000000000".into()),
            ("value".into(), value.to_string()),
        ]));
        range_nodes.push(append(&mut doc, ranges, n, None, None, 1.));
    }
    let ranges_apply = button(&mut doc, ranges, "应用范围");
    let trace_bar = append(
        &mut doc,
        center,
        widget("HBox", "通用轨迹", ""),
        None,
        Some(30.),
        0.,
    );
    let trace = append(
        &mut doc,
        trace_bar,
        widget("Checkbox", "顶点轨迹", "30秒顶点轨迹"),
        None,
        None,
        1.,
    );
    let trace_clear = button(&mut doc, trace_bar, "清除轨迹");
    let right_scroll = append(
        &mut doc,
        workspace,
        widget("ScrollView", "性质区独立滚动", ""),
        Some(260.),
        None,
        0.,
    );
    let right = append(
        &mut doc,
        right_scroll,
        widget("VBox", "先预测再验证", ""),
        None,
        None,
        0.,
    );
    label(
        &mut doc,
        right,
        "观察任务",
        "先预测，再调节一个参数\n保持其余系数与坐标比例不变\n比较图像、记录数据，最后解释。",
        82.,
    );
    let mut properties = widget("Label", "数学性质", "答案已隐藏；先独立计算再显示性质。");
    properties.visible = false;
    let properties = append(&mut doc, right, properties, None, Some(240.), 0.);
    let record = widget(
        "TextInput",
        "观察记录",
        "预测：\n记录：\n计算验证：\n解释：",
    );
    append(&mut doc, right, record, None, Some(90.), 0.);
    let status = label(&mut doc, root, "状态", "准备实验", 40.);
    let task_bar = append(
        &mut doc,
        root,
        widget("HBox", "两课时活动", ""),
        None,
        Some(36.),
        0.,
    );
    let task1 = button(&mut doc, task_bar, "第1课时 · 顶点与平移");
    let task2 = button(&mut doc, task_bar, "第2课时 · 三式与方程");
    let task = label(
        &mut doc,
        root,
        "课堂任务",
        "第1课时 45分钟：5′取点 → 12′固定顶点调a → 12′调h/k → 10′应用 → 6′退出条。先预测，后验证。",
        46.,
    );
    let mut g = GraphRecipe::new();
    let number = |g: &mut GraphRecipe, name: &str, value| {
        g.variable(name, PinType::Number, AuthorValue::Number(value))
    };
    let a = number(&mut g, "当前函数 a", 1.);
    let b = number(&mut g, "当前函数 b", -2.);
    let c = number(&mut g, "当前函数 c", -3.);
    let h = number(&mut g, "派生顶点 h", 1.);
    let k = number(&mut g, "派生顶点 k", -4.);
    let r1 = number(&mut g, "派生实根 r₁", -1.);
    let r2 = number(&mut g, "派生实根 r₂", 3.);
    let u = [
        number(&mut g, "当前输入 a", 1.),
        number(&mut g, "当前输入 p", -2.),
        number(&mut g, "当前输入 q", -3.),
    ];
    let form = g.variable(
        "活动表达式 0一般/1顶点/2交点",
        PinType::Integer,
        AuthorValue::Integer(0),
    );
    let independent_var = g.variable("独立探究", PinType::Boolean, AuthorValue::Boolean(false));
    let strict = g.variable("严格二次条件", PinType::Boolean, AuthorValue::Boolean(true));
    let draft_valid = g.variable("数字输入有效", PinType::Boolean, AuthorValue::Boolean(true));
    let trace_var = g.variable("显示轨迹", PinType::Boolean, AuthorValue::Boolean(false));
    let segment = g.variable("轨迹分段", PinType::Integer, AuthorValue::Integer(0));
    let family = g.variable("已接受参数家族", PinType::Integer, AuthorValue::Integer(0));
    let pending_family = g.variable("输入参数家族", PinType::Integer, AuthorValue::Integer(0));
    let answers = g.variable("显示答案", PinType::Boolean, AuthorValue::Boolean(false));
    let mut snapshots = [[u[0]; 3]; 3];
    for (i, values) in [[1., -2., -3.], [1., 1., -4.], [1., -1., 3.]]
        .into_iter()
        .enumerate()
    {
        for j in 0..3 {
            snapshots[i][j] = number(&mut g, &format!("独立模板{i}参数{j}"), values[j]);
        }
    }
    let v = Variables {
        a,
        b,
        c,
        h,
        k,
        r1,
        r2,
        form,
        u,
        independent: independent_var,
        strict,
        draft_valid,
        trace: trace_var,
        segment,
        family,
        pending_family,
        answers,
        snapshots,
    };
    let mut bind = |name: &str, node| g.bind(name, node);
    let controls = Controls {
        plot: bind("Plot", plot),
        trace: bind("顶点轨迹显示控件", trace),
        formula: bind("公式", formula),
        properties: bind("性质", properties),
        status: bind("状态", status),
        mode: bind("模式", mode_label),
        sliders: sliders
            .into_iter()
            .enumerate()
            .map(|(i, id)| bind(&format!("slider{i}"), id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
        numbers: numbers
            .into_iter()
            .enumerate()
            .map(|(i, id)| bind(&format!("number{i}"), id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
        labels: coefficient_labels
            .into_iter()
            .enumerate()
            .map(|(i, id)| bind(&format!("label{i}"), id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    };
    let slot = SystemIdGenerator.generate();
    for code in 0..3 {
        doc.plot_curves.push(curve(&mut g, code, plot, slot, v));
    }
    let series = doc.plot_curves.iter().map(|c| c.id).collect::<Vec<_>>();
    let gallery_panel = gallery(&mut doc, &mut g, body, slot);
    let active_parameters = active_parameters(&mut g, v);
    let refresh = refresh(&mut g, v, &controls, &series, active_parameters);
    let restore = restore(&mut g, v, refresh);
    let family = commit_family(&mut g, v, &controls, &series);
    let apply = apply(&mut g, v, &controls, refresh, family);
    let commit = commit(&mut g, v, &controls, apply);
    let switches = (0..3)
        .map(|i| switch(&mut g, i, v, &controls, commit, refresh, &series))
        .collect::<Vec<_>>();
    g.event("进入实验：初始化派生信息", "ui.mount", None, None);
    g.invoke(refresh);
    for i in 0..3 {
        for target in [controls.sliders[i], controls.numbers[i]] {
            let value = g
                .event(
                    &format!("系数{i}确认"),
                    "ui.value_changed",
                    Some(target),
                    Some(PinType::Number),
                )
                .unwrap();
            let value = if target == controls.sliders[i] {
                let ten = g.float(10.);
                let scaled = g.binary(NodeTemplate::Multiply, value, ten);
                let half = g.float(0.5);
                let rounded = g.binary(NodeTemplate::Add, scaled, half);
                let rounded = g.convert(rounded, PinType::Number);
                let integer =
                    g.call("org.cell.math", "floor", vec![("value", rounded)])["result"].clone();
                let ten = g.float(10.);
                g.binary(NodeTemplate::Divide, integer, ten)
            } else {
                value
            };
            let family = g.int(i as i64);
            g.set(v.pending_family, family);
            g.set(v.u[i], value);
            g.invoke(commit);
        }
    }
    for i in 0..3 {
        let target = g.bind(&format!("选择形式{i}"), form_buttons[i]);
        g.event(&format!("切换形式{i}"), "ui.activate", Some(target), None);
        g.invoke(switches[i]);
    }
    let independent_binding = g.bind("独立探究模式", independent);
    let value = g
        .event(
            "切换同一函数 / 独立探究",
            "ui.value_changed",
            Some(independent_binding),
            Some(PinType::Boolean),
        )
        .unwrap();
    let valid = g.get(v.draft_valid);
    let (yes, no) = g.branch(valid);
    g.flow = Some(no);
    let previous = g.get(v.independent);
    g.value(independent_binding, previous);
    g.text_literal(controls.status, "先修正或取消无效输入，再切换探究模式");
    g.flow = Some(yes);
    clear_traces(&mut g, &controls, &series);
    g.set(v.independent, value);
    g.invoke(refresh);
    let degenerate_binding = g.bind("观察退化模式", degenerate);
    let value = g
        .event(
            "明确允许或禁止退化",
            "ui.value_changed",
            Some(degenerate_binding),
            Some(PinType::Boolean),
        )
        .unwrap();
    let (observe, strict) = g.branch(value);
    g.flow = Some(observe);
    let no = g.boolean(false);
    g.set(v.strict, no);
    g.invoke(commit);
    g.flow = Some(strict);
    let a = g.get(v.a);
    let zero = g.float(0.);
    let valid = g.compare(CompareMode::NotEqual, a, zero);
    let (valid, invalid) = g.branch(valid);
    g.flow = Some(invalid);
    let yes = g.boolean(true);
    g.value(degenerate_binding, yes);
    g.text_literal(
        controls.status,
        "当前a=0，先设置非零a后再进入严格二次任务；观察模式保留",
    );
    g.flow = Some(valid);
    let yes = g.boolean(true);
    g.set(v.strict, yes);
    g.invoke(commit);
    let answer_binding = g.bind("显示性质答案", answer_button);
    g.event(
        "答案可隐藏，先预测再核对",
        "ui.activate",
        Some(answer_binding),
        None,
    );
    let current = g.get(v.answers);
    let next = g.not(current);
    g.set(v.answers, next.clone());
    g.host(
        HostOperation::UiSetVisible,
        controls.properties,
        vec![("value", next)],
    );
    let reset_binding = g.bind("重置实验参数", reset_button);
    g.event(
        "恢复一般式教学初值，不改变视口",
        "ui.activate",
        Some(reset_binding),
        None,
    );
    clear_traces(&mut g, &controls, &series);
    let family = g.int(0);
    g.set(v.pending_family, family);
    let code = g.int(0);
    g.set(v.form, code);
    for (id, value) in v.u.into_iter().zip([1., -2., -3.]) {
        let value = g.float(value);
        g.set(id, value);
    }
    g.invoke(commit);
    let cancel_binding = g.bind("取消无效输入", cancel_button);
    g.event(
        "取消草稿，恢复已接受函数",
        "ui.activate",
        Some(cancel_binding),
        None,
    );
    g.invoke(restore);
    for (i, target) in preset_buttons.into_iter().enumerate() {
        let target = g.bind(&format!("判别式预设{i}"), target);
        g.event(
            &format!("观察判别式预设{i}"),
            "ui.activate",
            Some(target),
            None,
        );
        clear_traces(&mut g, &controls, &series);
        let family = g.int(0);
        g.set(v.pending_family, family);
        let zero = g.int(0);
        g.set(v.form, zero);
        for (id, value) in v.u.into_iter().zip([1., -2., [-3., 1., 2.][i]]) {
            let value = g.float(value);
            g.set(id, value);
        }
        g.invoke(commit);
    }
    let mut range_variables = Vec::new();
    let mut range_bindings = Vec::new();
    for (i, (node, initial)) in range_nodes.into_iter().zip([-6., 6., -8., 8.]).enumerate() {
        let variable = number(&mut g, &format!("视图范围草稿{i}"), initial);
        range_variables.push(variable);
        let target = g.bind(&format!("视图范围输入{i}"), node);
        range_bindings.push(target);
        let value = g
            .event(
                &format!("记录范围草稿{i}"),
                "ui.value_changed",
                Some(target),
                Some(PinType::Number),
            )
            .unwrap();
        g.set(variable, value);
    }
    let reset_view_binding = g.bind("复位视图", view_reset);
    g.event(
        "只复位视口，不改系数",
        "ui.activate",
        Some(reset_view_binding),
        None,
    );
    let view_result = g.host(HostOperation::UiPlotResetView, controls.plot, vec![]);
    sync_view(&mut g, view_result, &range_bindings, &range_variables);
    let fit_binding = g.bind("适配关键点", fit);
    g.event(
        "从有限标记适配关键点",
        "ui.activate",
        Some(fit_binding),
        None,
    );
    let mode = g.name("annotations");
    let padding = g.float(0.2);
    let view_result = g.host(
        HostOperation::UiPlotFit,
        controls.plot,
        vec![("mode", mode), ("padding", padding)],
    );
    sync_view(&mut g, view_result, &range_bindings, &range_variables);
    for (name, target, pan, zoom, aspect) in [
        ("仅X导航", lock_x, "x", "x", "independent"),
        ("双轴导航", both, "both", "both", "independent"),
        ("锁定单位比例", equal, "both", "both", "equal_units"),
    ] {
        let target = g.bind(name, target);
        g.event(name, "ui.activate", Some(target), None);
        let pan = g.name(pan);
        let zoom = g.name(zoom);
        let aspect = g.name(aspect);
        let view_result = g.host(
            HostOperation::UiPlotSetNavigation,
            controls.plot,
            vec![("pan_axes", pan), ("zoom_axes", zoom), ("aspect", aspect)],
        );
        sync_view(&mut g, view_result, &range_bindings, &range_variables);
    }
    let range_binding = g.bind("应用视图范围", ranges_apply);
    g.event(
        "原子确认四个轴范围",
        "ui.activate",
        Some(range_binding),
        None,
    );
    let xmin = g.get(range_variables[0]);
    let xmax = g.get(range_variables[1]);
    let valid = g.compare(CompareMode::Less, xmin, xmax);
    let (xvalid, xinvalid) = g.branch(valid);
    g.flow = Some(xinvalid);
    g.text_literal(controls.status, "X最小值必须小于最大值；原视图保留");
    g.flow = Some(xvalid);
    let ymin = g.get(range_variables[2]);
    let ymax = g.get(range_variables[3]);
    let valid = g.compare(CompareMode::Less, ymin, ymax);
    let (valid, invalid) = g.branch(valid);
    g.flow = Some(invalid);
    g.text_literal(controls.status, "Y最小值必须小于最大值；原视图保留");
    g.flow = Some(valid);
    for (lo, hi) in [
        (range_variables[0], range_variables[1]),
        (range_variables[2], range_variables[3]),
    ] {
        let lo = g.get(lo);
        let hi = g.get(hi);
        let span = g.binary(NodeTemplate::Subtract, hi, lo);
        let minimum = g.float(1e-12);
        let enough = g.compare(CompareMode::GreaterEqual, span, minimum);
        let (yes, no) = g.branch(enough);
        g.flow = Some(no);
        g.text_literal(controls.status, "坐标跨度至少1e-12；原视图保留");
        g.flow = Some(yes);
    }
    let args = vec![
        ("x_min", g.get(range_variables[0])),
        ("x_max", g.get(range_variables[1])),
        ("y_min", g.get(range_variables[2])),
        ("y_max", g.get(range_variables[3])),
        ("policy", g.name("contain")),
    ];
    let view_result = g.host(HostOperation::UiPlotSetViewport, controls.plot, args);
    sync_view(&mut g, view_result, &range_bindings, &range_variables);
    let values = g.event_fields(
        "视口交互后同步范围输入框",
        "plot.viewport_changed",
        controls.plot,
        &[
            ("x_min", PinType::Number),
            ("x_max", PinType::Number),
            ("y_min", PinType::Number),
            ("y_max", PinType::Number),
            ("revision", PinType::Integer),
            ("reason", PinType::Name),
            ("interaction", PinType::Integer),
        ],
    );
    for (i, key) in ["x_min", "x_max", "y_min", "y_max"].into_iter().enumerate() {
        g.set(range_variables[i], values[key].clone());
        g.value(range_bindings[i], values[key].clone());
    }
    let trace_binding = g.bind("顶点轨迹开关", trace);
    let value = g
        .event(
            "开启或关闭顶点轨迹记录",
            "ui.value_changed",
            Some(trace_binding),
            Some(PinType::Boolean),
        )
        .unwrap();
    g.set(v.trace, value);
    let valid = g.get(v.draft_valid);
    let (yes, _no) = g.branch(valid);
    g.flow = Some(yes);
    g.invoke(refresh);
    let trace_clear_binding = g.bind("清除轨迹", trace_clear);
    g.event(
        "清除通用轨迹，不复位视图或系数",
        "ui.activate",
        Some(trace_clear_binding),
        None,
    );
    clear_traces(&mut g, &controls, &series);
    let workspace_binding = g.bind("二次函数实验区", workspace);
    let gallery_binding = g.bind("通用函数画廊区", gallery_panel);
    for (title, node, show_gallery) in [
        ("显示教案实验", lesson_tab, false),
        ("显示通用函数画廊", gallery_tab, true),
    ] {
        let target = g.bind(title, node);
        g.event(title, "ui.activate", Some(target), None);
        g.visible(workspace_binding, !show_gallery);
        g.visible(gallery_binding, show_gallery);
    }
    let task_binding = g.bind("课堂任务", task);
    for (index, node, text, values, form) in [
        (
            0,
            task1,
            "第1课时 45分钟：5′取点 → 12′固定顶点调a → 12′调h/k → 10′实际应用 → 6′退出条。\n先预测：改变一般式b是否只是水平平移？用数据解释。",
            [1., 0., 0.],
            1,
        ),
        (
            1,
            task2,
            "第2课时 45分钟：5′复习 → 12′配方 → 10′三式互证 → 10′根与Δ → 8′评价。\n验证 x²−2x−3=(x−1)²−4=(x+1)(x−3)，解释无实根时为何仍能绘图。",
            [1., -2., -3.],
            0,
        ),
    ] {
        let target = g.bind(&format!("第{}课时", index + 1), node);
        g.event(
            &format!("进入第{}课时并明确恢复教学预设", index + 1),
            "ui.activate",
            Some(target),
            None,
        );
        g.text_literal(task_binding, text);
        clear_traces(&mut g, &controls, &series);
        let family = g.int(0);
        g.set(v.pending_family, family);
        let code = g.int(form);
        g.set(v.form, code);
        for (id, value) in v.u.into_iter().zip(values) {
            let value = g.float(value);
            g.set(id, value);
        }
        g.invoke(commit);
        g.host(HostOperation::UiPlotResetView, controls.plot, vec![]);
    }
    let (definition, slot_values) = g.finish();
    doc.attachment = Some(BehaviorAttachment::from_inline(
        slot,
        EmbeddedBehavior {
            definition,
            slot: slot_values,
        },
    ));
    doc
}
