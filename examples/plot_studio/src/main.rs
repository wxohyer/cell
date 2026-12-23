mod presets;
mod ui;

use blueprint_definition::{MathExprType, MathExpression, MathValue};
use eui::{
    DeclarativeUi, FontAtlas, MathFormula, SizeBox, Theme, UiActionKind, UiActionValue, UiFrame,
    UiRuntime, UiValue, WidgetFactoryRegistry, widgets::UiPropertyValue,
};
use eui_components::{
    Plot, PlotAnnotation, PlotAspect, PlotTickPlacement, PlotView,
    plot::{PlotPoint, Sample, SampledCurve},
    register_declarative_factories,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::{Color32, Vec2};
use std::{collections::BTreeMap, sync::Arc};

const COLOR_F: Color32 = Color32::from_rgb(0x5b, 0x9d, 0xff);
const COLOR_G: Color32 = Color32::from_rgb(0xb1, 0x8c, 0xff);
const COLOR_H: Color32 = Color32::from_rgb(0xff, 0x8a, 0x66);
const COLOR_PROBE: Color32 = Color32::from_rgb(0x3e, 0xcf, 0x9a);
const COLOR_KEY_INTERCEPT: Color32 = Color32::from_rgb(0xf2, 0xb0, 0x4a);

/// 每条曲线直接持有解析后的蓝图 `MathExpression`（零硬编码公式）。
struct CurveSlot {
    key: &'static str,
    color: Color32,
    source: String,
    visible: bool,
    compiled: Option<Arc<MathExpression>>,
    error: Option<String>,
}

/// 动态参数槽（自动绑定 `MathExpression::inputs()` 中除 `x` 外的自由参数）。
struct ParamSlot {
    name: String,
    value: f64,
    playing: bool,
    phase: f64,
}

pub struct PlotStudio {
    ui: DeclarativeUi,
    size: Vec2,
    curves: [CurveSlot; 3],
    params: [ParamSlot; 3],
    probe_x: f64,
    show_probe: bool,
    show_keypoints: bool,
    formula_numeric: bool,
    equal_units: bool,
    curve_morph: bool,
    dark_theme: bool,
    tick_axes: bool,
    active_preset: String,
}

fn format_short(n: f64) -> String {
    if n.abs() < 1e-9 {
        return "0".into();
    }
    let s = format!("{n:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// 将 LaTeX 公式中的自由参数标识符替换为当前数值（跳过 `\cmd` 命令与 `x`）。
fn substitute_formula_latex(latex: &str, vars: &[(String, f64)]) -> String {
    let chars: Vec<char> = latex.chars().collect();
    let mut out = String::with_capacity(latex.len() + 24);
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        // 原样保留 LaTeX 命令（如 \sin、\cdot、\frac）
        if ch == '\\' {
            out.push(ch);
            i += 1;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            if ident != "x"
                && let Some((_, val)) = vars.iter().find(|(name, _)| name == &ident)
            {
                let formatted = format_short(*val);
                if *val < 0.0 {
                    out.push('(');
                    out.push_str(&formatted);
                    out.push(')');
                } else {
                    out.push_str(&formatted);
                }
            } else {
                out.push_str(&ident);
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

/// 轻量数值关键点检测（零硬编码公式，全部通过蓝图 `MathExpression` 求值）：
/// 自动识别 y 轴截距、x 轴零点（二分法）与局部极值点（黄金分割法）。
fn detect_key_points(
    expr: &MathExpression,
    vars: &[(String, f64)],
    view: PlotView,
    avoid_x: Option<f64>,
) -> Vec<PlotAnnotation> {
    let x_span = view.x[1] - view.x[0];
    let y_span = view.y[1] - view.y[0];
    if x_span <= 0.0 || y_span <= 0.0 {
        return Vec::new();
    }
    let min_sep = x_span * 0.035;
    let mut found: Vec<(f64, PlotAnnotation)> = Vec::new();
    let too_close = |x: f64, list: &[(f64, PlotAnnotation)]| -> bool {
        if let Some(ax) = avoid_x
            && (x - ax).abs() < min_sep * 0.7
        {
            return true;
        }
        list.iter().any(|(px, _)| (x - px).abs() < min_sep)
    };

    // 1. y 轴截距 (0, f(0))
    if view.x[0] <= 0.0
        && view.x[1] >= 0.0
        && let Sample::Valid(y0) = eval_math_expr(expr, 0.0, vars)
        && y0 >= view.y[0]
        && y0 <= view.y[1]
        && !too_close(0.0, &found)
    {
        found.push((
            0.0,
            PlotAnnotation::Point {
                position: PlotPoint::new(0.0, y0),
                label: format!("(0, {})", format_short(y0)),
                color: COLOR_KEY_INTERCEPT,
            },
        ));
    }

    // 2. 均匀采样扫描零点与局部极值
    const STEPS: usize = 160;
    let mut xs = Vec::with_capacity(STEPS + 1);
    let mut ys = Vec::with_capacity(STEPS + 1);
    for i in 0..=STEPS {
        let x = view.x[0] + (i as f64 / STEPS as f64) * x_span;
        let y = match eval_math_expr(expr, x, vars) {
            Sample::Valid(v) => Some(v),
            _ => None,
        };
        xs.push(x);
        ys.push(y);
    }

    // 2a. x 轴零点（二分法，跳过渐近线大跳变）
    let mut root_count = 0usize;
    let jump_limit = y_span * 1.5;
    for i in 0..STEPS {
        if root_count >= 4 {
            break;
        }
        let (Some(ya), Some(yb)) = (ys[i], ys[i + 1]) else {
            continue;
        };
        if ya == 0.0 || yb == 0.0 || (ya * yb < 0.0 && (yb - ya).abs() < jump_limit) {
            let mut a = xs[i];
            let mut b = xs[i + 1];
            let mut fa = ya;
            for _ in 0..14 {
                let m = 0.5 * (a + b);
                let Sample::Valid(fm) = eval_math_expr(expr, m, vars) else {
                    break;
                };
                if fa * fm <= 0.0 {
                    b = m;
                } else {
                    a = m;
                    fa = fm;
                }
            }
            let xr = 0.5 * (a + b);
            if let Sample::Valid(yr) = eval_math_expr(expr, xr, vars)
                && yr.abs() < y_span * 0.04
                && !too_close(xr, &found)
            {
                root_count += 1;
                found.push((
                    xr,
                    PlotAnnotation::Point {
                        position: PlotPoint::new(xr, 0.0),
                        label: format!("({}, 0)", format_short(xr)),
                        color: COLOR_F,
                    },
                ));
            }
        }
    }

    // 2b. 局部极值点（黄金分割法细化）
    let mut ext_count = 0usize;
    let phi = 0.618_033_988_749_894_9_f64;
    for i in 1..STEPS {
        if ext_count >= 4 {
            break;
        }
        let (Some(yp), Some(yc), Some(yn)) = (ys[i - 1], ys[i], ys[i + 1]) else {
            continue;
        };
        let is_min = yc < yp && yc < yn;
        let is_max = yc > yp && yc > yn;
        if !is_min && !is_max {
            continue;
        }
        if (yc - yp).abs() > jump_limit || (yn - yc).abs() > jump_limit {
            continue;
        }
        let mut a = xs[i - 1];
        let mut b = xs[i + 1];
        for _ in 0..12 {
            let c = b - phi * (b - a);
            let d = a + phi * (b - a);
            let (Sample::Valid(fc), Sample::Valid(fd)) =
                (eval_math_expr(expr, c, vars), eval_math_expr(expr, d, vars))
            else {
                break;
            };
            if (is_min && fc < fd) || (is_max && fc > fd) {
                b = d;
            } else {
                a = c;
            }
        }
        let xe = 0.5 * (a + b);
        if let Sample::Valid(ye) = eval_math_expr(expr, xe, vars)
            && ye >= view.y[0]
            && ye <= view.y[1]
            && !too_close(xe, &found)
        {
            ext_count += 1;
            let tag = if is_max { "极大" } else { "极小" };
            found.push((
                xe,
                PlotAnnotation::Point {
                    position: PlotPoint::new(xe, ye),
                    label: format!("{tag} ({}, {})", format_short(xe), format_short(ye)),
                    color: COLOR_F,
                },
            ));
        }
    }

    found.into_iter().map(|(_, a)| a).collect()
}

/// 使用蓝图 `MathExpression` 纯求值内核对单个 `x` 求值，并带步数预算。
fn eval_math_expr(expr: &MathExpression, x: f64, vars: &[(String, f64)]) -> Sample {
    if !x.is_finite() {
        return Sample::gap();
    }
    let mut values = Vec::with_capacity(expr.inputs().len());
    for input in expr.inputs() {
        if input.data_type != MathExprType::Number {
            return Sample::gap();
        }
        let v = if input.name == "x" {
            x
        } else {
            vars.iter()
                .find(|(name, _)| name == &input.name)
                .map(|(_, val)| *val)
                .unwrap_or(0.0)
        };
        values.push(MathValue::Number(v));
    }
    let mut steps = 0usize;
    match expr.eval_with_values(&values, || {
        steps += 1;
        if steps > 512 {
            Err("步数超限".into())
        } else {
            Ok(())
        }
    }) {
        Ok(MathValue::Number(y)) => Sample::from_finite(y),
        _ => Sample::gap(),
    }
}

impl PlotStudio {
    pub fn new() -> Self {
        let mut registry = WidgetFactoryRegistry::default();
        register_declarative_factories(&mut registry).expect("register eui_components factories");
        let preset = &presets::PRESETS[0];
        let model = BTreeMap::from([
            ("ui.tick_mode".into(), UiValue::Number(0.0)),
            ("ui.theme_mode".into(), UiValue::Number(0.0)),
            ("ui.formula_mode".into(), UiValue::Number(0.0)),
            ("expr.f".into(), UiValue::Text(preset.expr_f.into())),
            ("expr.g".into(), UiValue::Text(preset.expr_g.into())),
            ("expr.h".into(), UiValue::Text(preset.expr_h.into())),
            ("vis.f".into(), UiValue::Bool(true)),
            ("vis.g".into(), UiValue::Bool(preset.show_g)),
            ("vis.h".into(), UiValue::Bool(preset.show_h)),
            ("p0.num".into(), UiValue::Number(preset.params[0].1)),
            ("p1.num".into(), UiValue::Number(preset.params[1].1)),
            ("p2.num".into(), UiValue::Number(preset.params[2].1)),
            ("opt.equal".into(), UiValue::Bool(false)),
            ("opt.morph".into(), UiValue::Bool(true)),
            ("opt.probe".into(), UiValue::Bool(true)),
            ("opt.keypoints".into(), UiValue::Bool(true)),
            ("pins.summary".into(), UiValue::Text(String::new())),
            ("expr.status".into(), UiValue::Text("公式就绪".into())),
            ("probe.readout".into(), UiValue::Text(String::new())),
            ("p0.name".into(), UiValue::Text("a".into())),
            ("p1.name".into(), UiValue::Text("b".into())),
            ("p2.name".into(), UiValue::Text("c".into())),
            ("p0.val".into(), UiValue::Text("0.50".into())),
            ("p1.val".into(), UiValue::Text("-1.00".into())),
            ("p2.val".into(), UiValue::Text("-1.50".into())),
        ]);
        let declarative = DeclarativeUi::new_with_theme(
            ui::XML,
            ui::CSS,
            &registry,
            model,
            Theme::dark(),
            FontAtlas::default(),
        )
        .expect("build plot studio declarative UI");

        let mut studio = Self {
            ui: declarative,
            size: Vec2::new(1280., 820.),
            curves: [
                CurveSlot {
                    key: "f",
                    color: COLOR_F,
                    source: preset.expr_f.into(),
                    visible: true,
                    compiled: None,
                    error: None,
                },
                CurveSlot {
                    key: "g",
                    color: COLOR_G,
                    source: preset.expr_g.into(),
                    visible: preset.show_g,
                    compiled: None,
                    error: None,
                },
                CurveSlot {
                    key: "h",
                    color: COLOR_H,
                    source: preset.expr_h.into(),
                    visible: preset.show_h,
                    compiled: None,
                    error: None,
                },
            ],
            params: [
                ParamSlot {
                    name: preset.params[0].0.into(),
                    value: preset.params[0].1,
                    playing: false,
                    phase: 0.0,
                },
                ParamSlot {
                    name: preset.params[1].0.into(),
                    value: preset.params[1].1,
                    playing: false,
                    phase: 0.0,
                },
                ParamSlot {
                    name: preset.params[2].0.into(),
                    value: preset.params[2].1,
                    playing: false,
                    phase: 0.0,
                },
            ],
            probe_x: preset.probe_x,
            show_probe: true,
            show_keypoints: true,
            formula_numeric: false,
            equal_units: false,
            curve_morph: true,
            dark_theme: true,
            tick_axes: true,
            active_preset: preset.id.into(),
        };
        studio.apply_preset(preset.id, false);
        studio
    }

    /// 收集当前所有参数变量 `(name, value)` 供蓝图 `MathExpression` 求值。
    fn param_snapshot(&self) -> Vec<(String, f64)> {
        self.params
            .iter()
            .map(|p| (p.name.clone(), p.value))
            .collect()
    }

    /// 根据所有已解析曲线的 `MathExpression::inputs()` 自动同步自由参数名（保留已有数值）。
    fn sync_dynamic_param_names(&mut self) {
        let mut discovered: Vec<String> = Vec::new();
        for slot in &self.curves {
            if let Some(expr) = &slot.compiled {
                for input in expr.inputs() {
                    if input.name != "x"
                        && input.data_type == MathExprType::Number
                        && !discovered.contains(&input.name)
                    {
                        discovered.push(input.name.clone());
                    }
                }
            }
        }
        let defaults = ["a", "b", "c"];
        for (i, slot) in self.params.iter_mut().enumerate() {
            let next_name = discovered
                .get(i)
                .cloned()
                .unwrap_or_else(|| defaults[i].to_owned());
            if slot.name != next_name {
                slot.name = next_name;
            }
        }
    }

    /// 重新解析指定槽位的蓝图 `MathExpression`，语法合法时才替换已编译内核。
    fn compile_curve_slot(&mut self, index: usize) {
        let source = self.curves[index].source.trim().to_owned();
        if source.is_empty() {
            self.curves[index].compiled = None;
            self.curves[index].error = None;
            return;
        }
        match MathExpression::parse(&source) {
            Ok(expr) => {
                if expr.output_type() != MathExprType::Number {
                    self.curves[index].error =
                        Some(format!("{}(x) 输出必须为数值类型", self.curves[index].key));
                    return;
                }
                self.curves[index].compiled = Some(Arc::new(expr));
                self.curves[index].error = None;
            }
            Err(err) => {
                self.curves[index].error = Some(format!("{}(x): {err}", self.curves[index].key));
            }
        }
    }

    /// 把当前已编译的蓝图 `MathExpression` 与参数投影到 `Plot` 控件、公式视图和读数栏。
    fn sync_plot_and_readouts(&mut self) {
        self.sync_dynamic_param_names();
        let vars = self.param_snapshot();
        let plot_id = self.ui.output().id("plot").unwrap();

        // 更新主公式 MathFormula（支持符号 / 实时代入数值两种模式）。
        if let Some(hero_id) = self.ui.output().id("hero-formula") {
            let base_latex = self.curves[0]
                .compiled
                .as_ref()
                .and_then(|e| e.equation_latex())
                .map(str::to_owned)
                .unwrap_or_else(|| self.curves[0].source.clone());
            let latex = if self.formula_numeric {
                substitute_formula_latex(&base_latex, &vars)
            } else {
                base_latex
            };
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(hero_id, |w| {
                    if let Some(formula) = w.as_any_mut().downcast_mut::<MathFormula>() {
                        formula.set_text(&latex);
                    }
                });
        }

        // 读取当前视口以计算切线长度与关键点范围。
        let mut current_view = PlotView::default();
        let _ = self.ui.runtime().scene().with_widget(plot_id, |w| {
            if let Some(plot) = w.as_any().downcast_ref::<Plot>() {
                current_view = plot.view();
            }
        });

        // 计算可拖探针点、切线段与数值切线斜率（完全通过 MathExpression 求值）。
        let mut annotations = Vec::new();
        let mut tangent_curve: Option<Arc<SampledCurve>> = None;
        let probe_readout = if let Some(expr) = &self.curves[0].compiled {
            let x0 = self.probe_x;
            let h = 1e-4;
            match (
                eval_math_expr(expr, x0, &vars),
                eval_math_expr(expr, x0 - h, &vars),
                eval_math_expr(expr, x0 + h, &vars),
            ) {
                (Sample::Valid(y0), Sample::Valid(ym), Sample::Valid(yp)) => {
                    let slope = (yp - ym) / (2.0 * h);
                    if self.show_probe {
                        // 在 Plot 的 trace 层绘制随探针实时旋转的切线段（保持屏幕视觉长度均匀）。
                        let x_span = (current_view.x[1] - current_view.x[0]).abs().max(1.0);
                        let half_len = (x_span * 0.22).min(4.0);
                        let dx = (half_len / (1.0 + slope * slope).sqrt()).max(x_span * 0.03);
                        tangent_curve = Some(Arc::new(SampledCurve {
                            segments: vec![vec![
                                PlotPoint::new(x0 - dx, y0 - slope * dx),
                                PlotPoint::new(x0 + dx, y0 + slope * dx),
                            ]],
                            ..Default::default()
                        }));
                        annotations.push(PlotAnnotation::Vertical {
                            x: x0,
                            label: format!("x₀ = {x0:.2}"),
                            color: COLOR_PROBE,
                        });
                        annotations.push(PlotAnnotation::Point {
                            position: PlotPoint::new(x0, y0),
                            label: format!("@drag:probe P({x0:.2}, {y0:.2})"),
                            color: COLOR_PROBE,
                        });
                    }
                    format!("探针 P({x0:.2}, {y0:.2}) · 切线斜率 f'(x₀) ≈ {slope:.2}")
                }
                _ => format!("探针 x₀ = {x0:.2} 处于定义域外或间断点"),
            }
        } else {
            "输入合法主公式以启用探针".into()
        };

        // 自动检测主曲线关键点（y 截距 / x 零点 / 局部极值点）。
        if self.show_keypoints
            && let Some(expr) = &self.curves[0].compiled
        {
            let avoid = self.show_probe.then_some(self.probe_x);
            annotations.extend(detect_key_points(expr, &vars, current_view, avoid));
        }

        // 投影到 Plot：每条可见且合法的曲线直接由蓝图 MathExpression 驱动。
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(plot_id, |w| {
                let plot = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                plot.set_curve_transition(self.curve_morph);
                plot.set_tick_placement(if self.tick_axes {
                    PlotTickPlacement::Axes
                } else {
                    PlotTickPlacement::Frame
                });
                let _ = plot.set_aspect(if self.equal_units {
                    PlotAspect::EqualUnits
                } else {
                    PlotAspect::Independent
                });
                for slot in &self.curves {
                    if let Some(expr) = &slot.compiled {
                        let expr = Arc::clone(expr);
                        let vars = vars.clone();
                        let short_label = format!("{}(x)", slot.key);
                        let _ = plot.set_function(slot.key, &short_label, slot.color, move |x| {
                            eval_math_expr(&expr, x, &vars)
                        });
                        let _ = plot.set_series_visible(slot.key, slot.visible);
                    } else {
                        plot.remove_series(slot.key);
                    }
                }
                if let Some(tangent) = tangent_curve {
                    let _ = plot.set_trace("tangent", COLOR_PROBE, tangent);
                } else {
                    plot.remove_trace("tangent");
                }
                let _ = plot.set_annotations(annotations);
            });

        // 同步右侧动态引脚摘要、参数数值与报错信息到 EUI ViewModel。
        let pins_summary = if let Some(expr) = &self.curves[0].compiled {
            let inputs: Vec<String> = expr
                .inputs()
                .iter()
                .map(|i| format!("{}:{}", i.name, i.data_type.label()))
                .collect();
            format!(
                "蓝图引脚: [{}] → {} ({})",
                inputs.join(", "),
                expr.output_label(),
                expr.output_type().label()
            )
        } else {
            "蓝图引脚: 等待合法表达式".into()
        };
        let status = self
            .curves
            .iter()
            .find_map(|c| c.error.clone())
            .unwrap_or_else(|| {
                let active = self
                    .curves
                    .iter()
                    .filter(|c| c.visible && c.compiled.is_some())
                    .count();
                let preset_title = presets::find_preset(&self.active_preset)
                    .map(|p| p.title)
                    .unwrap_or("自定义");
                format!("蓝图 MathExpression 正常 · {preset_title} · 当前绘制 {active} 条曲线")
            });

        let vm = self.ui.view_model_mut();
        vm.insert("pins.summary".into(), UiValue::Text(pins_summary));
        vm.insert("expr.status".into(), UiValue::Text(status));
        vm.insert("probe.readout".into(), UiValue::Text(probe_readout));
        for (i, p) in self.params.iter().enumerate() {
            vm.insert(format!("p{i}.name"), UiValue::Text(format!("{} =", p.name)));
            vm.insert(
                format!("p{i}.val"),
                UiValue::Text(format!("{:.2}", p.value)),
            );
            vm.insert(format!("p{i}.num"), UiValue::Number(p.value));
        }
        self.ui.apply_bindings();
    }

    pub fn apply_preset(&mut self, id: &str, animate_view: bool) {
        let Some(preset) = presets::find_preset(id) else {
            return;
        };
        self.active_preset = preset.id.into();
        self.curves[0].source = preset.expr_f.into();
        self.curves[1].source = preset.expr_g.into();
        self.curves[2].source = preset.expr_h.into();
        self.curves[0].visible = true;
        self.curves[1].visible = preset.show_g;
        self.curves[2].visible = preset.show_h;
        for i in 0..3 {
            self.params[i].name = preset.params[i].0.into();
            self.params[i].value = preset.params[i].1;
            self.params[i].playing = false;
            self.params[i].phase = (preset.params[i].1 / 3.0).clamp(-1.0, 1.0).asin();
            self.compile_curve_slot(i);
        }
        self.probe_x = preset.probe_x;

        let vm = self.ui.view_model_mut();
        vm.insert("expr.f".into(), UiValue::Text(preset.expr_f.into()));
        vm.insert("expr.g".into(), UiValue::Text(preset.expr_g.into()));
        vm.insert("expr.h".into(), UiValue::Text(preset.expr_h.into()));
        vm.insert("vis.f".into(), UiValue::Bool(true));
        vm.insert("vis.g".into(), UiValue::Bool(preset.show_g));
        vm.insert("vis.h".into(), UiValue::Bool(preset.show_h));
        for i in 0..3 {
            vm.insert(format!("p{i}.num"), UiValue::Number(preset.params[i].1));
        }
        self.sync_play_button_labels();

        let plot_id = self.ui.output().id("plot").unwrap();
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(plot_id, |w| {
                let plot = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                if animate_view {
                    let _ = plot.animate_to_view(preset.view, 7.5);
                } else {
                    let _ = plot.set_initial_view(preset.view);
                }
            });
        self.sync_plot_and_readouts();
    }

    fn sync_play_button_labels(&mut self) {
        let ids = ["play-p0", "play-p1", "play-p2"];
        for (i, btn_id) in ids.iter().enumerate() {
            let label = if self.params[i].playing { "⏸" } else { "▶" };
            if let Some(wid) = self.ui.output().id(btn_id) {
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(wid, |w| {
                        if let Some(btn) = w.as_any_mut().downcast_mut::<eui::Button>() {
                            btn.set_label(label);
                        }
                    });
            }
        }
    }

    fn handle_command(&mut self, command: &str) {
        if let Some(preset_id) = command.strip_prefix("preset:") {
            self.apply_preset(preset_id, true);
            return;
        }
        match command {
            "toggle_p0" => {
                self.params[0].playing = !self.params[0].playing;
                self.sync_play_button_labels();
            }
            "toggle_p1" => {
                self.params[1].playing = !self.params[1].playing;
                self.sync_play_button_labels();
            }
            "toggle_p2" => {
                self.params[2].playing = !self.params[2].playing;
                self.sync_play_button_labels();
            }
            "reset_view" => {
                if let Some(plot_id) = self.ui.output().id("plot") {
                    let _ = self
                        .ui
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(plot_id, |w| {
                            let plot = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                            let _ = plot.animate_reset_view();
                        });
                }
            }
            "fit_data" => {
                if let Some(plot_id) = self.ui.output().id("plot") {
                    let _ = self
                        .ui
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(plot_id, |w| {
                            let plot = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                            let _ = plot.fit_data();
                        });
                }
            }
            _ => {}
        }
    }

    /// 吸收 ViewModel 绑定变化（表达式输入、滑杆拖拽、开关、主题与刻度切换）。
    fn reconcile_bindings(&mut self) -> bool {
        let mut need_plot_sync = false;
        let vm = self.ui.view_model();

        // 1. 刻度模式（SegmentedControl 绑定值为选中下标 0/1）
        match vm.get("ui.tick_mode") {
            Some(UiValue::Number(idx)) => {
                let axes = idx.round() as i64 == 0;
                if self.tick_axes != axes {
                    self.tick_axes = axes;
                    need_plot_sync = true;
                }
            }
            Some(UiValue::Text(mode)) => {
                let axes = mode != "frame";
                if self.tick_axes != axes {
                    self.tick_axes = axes;
                    need_plot_sync = true;
                }
            }
            _ => {}
        }

        // 2. 深浅主题 & 公式显示模式
        let mut switch_theme = None;
        match vm.get("ui.theme_mode") {
            Some(UiValue::Number(idx)) => {
                let dark = idx.round() as i64 == 0;
                if self.dark_theme != dark {
                    self.dark_theme = dark;
                    switch_theme = Some(if dark { Theme::dark() } else { Theme::light() });
                }
            }
            Some(UiValue::Text(mode)) => {
                let dark = mode != "light";
                if self.dark_theme != dark {
                    self.dark_theme = dark;
                    switch_theme = Some(if dark { Theme::dark() } else { Theme::light() });
                }
            }
            _ => {}
        }
        match vm.get("ui.formula_mode") {
            Some(UiValue::Number(idx)) => {
                let numeric = idx.round() as i64 == 1;
                if self.formula_numeric != numeric {
                    self.formula_numeric = numeric;
                    need_plot_sync = true;
                }
            }
            Some(UiValue::Text(mode)) => {
                let numeric = mode == "value";
                if self.formula_numeric != numeric {
                    self.formula_numeric = numeric;
                    need_plot_sync = true;
                }
            }
            _ => {}
        }

        // 3. 三条表达式与显隐开关
        let expr_keys = ["expr.f", "expr.g", "expr.h"];
        let vis_keys = ["vis.f", "vis.g", "vis.h"];
        let mut recompile = [false; 3];
        for i in 0..3 {
            if let Some(UiValue::Text(txt)) = vm.get(expr_keys[i])
                && *txt != self.curves[i].source
            {
                self.curves[i].source = txt.clone();
                recompile[i] = true;
                need_plot_sync = true;
            }
            if let Some(UiValue::Bool(vis)) = vm.get(vis_keys[i])
                && *vis != self.curves[i].visible
            {
                self.curves[i].visible = *vis;
                need_plot_sync = true;
            }
        }

        // 4. 参数滑杆
        for i in 0..3 {
            if let Some(UiValue::Number(v)) = vm.get(&format!("p{i}.num"))
                && v.is_finite()
                && (*v - self.params[i].value).abs() > 1e-6
            {
                self.params[i].value = *v;
                self.params[i].phase = (*v / 3.0).clamp(-1.0, 1.0).asin();
                need_plot_sync = true;
            }
        }

        // 5. 画布选项开关
        if let Some(UiValue::Bool(eq)) = vm.get("opt.equal")
            && *eq != self.equal_units
        {
            self.equal_units = *eq;
            need_plot_sync = true;
        }
        if let Some(UiValue::Bool(morph)) = vm.get("opt.morph")
            && *morph != self.curve_morph
        {
            self.curve_morph = *morph;
            need_plot_sync = true;
        }
        if let Some(UiValue::Bool(probe)) = vm.get("opt.probe")
            && *probe != self.show_probe
        {
            self.show_probe = *probe;
            need_plot_sync = true;
        }
        if let Some(UiValue::Bool(kp)) = vm.get("opt.keypoints")
            && *kp != self.show_keypoints
        {
            self.show_keypoints = *kp;
            need_plot_sync = true;
        }

        if let Some(theme) = switch_theme {
            let _ = self.ui.set_theme(theme);
            need_plot_sync = true;
        }
        for i in 0..3 {
            if recompile[i] {
                self.compile_curve_slot(i);
            }
        }
        if need_plot_sync {
            self.sync_plot_and_readouts();
        }
        need_plot_sync
    }

    fn step_playing_params(&mut self, dt: f64) -> bool {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return false;
        }
        let mut changed = false;
        for (i, slot) in self.params.iter_mut().enumerate() {
            if slot.playing {
                let speed = 1.2 + i as f64 * 0.35;
                slot.phase += dt * speed;
                slot.value = (slot.phase.sin() * 3.0 * 100.0).round() / 100.0;
                changed = true;
            }
        }
        if changed {
            self.sync_plot_and_readouts();
        }
        changed
    }
}

impl EuiApplication for PlotStudio {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        if self.size != size {
            if let Some(id) = self.ui.output().id("root") {
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        let root = w.as_any_mut().downcast_mut::<SizeBox>().unwrap();
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    });
            }
            self.size = size;
        }
        let _ = self.step_playing_params(input.delta_seconds() as f64);
        self.ui.runtime_mut().update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        if changed {
            self.reconcile_bindings();
        }
        let plot_id = self.ui.output().id("plot");
        for action in &frame.actions {
            if action.kind == UiActionKind::Activated
                && let Some(command) = self.ui.command_for(action.source).map(str::to_owned)
            {
                self.handle_command(&command);
                changed = true;
            } else if action.kind == UiActionKind::Moved
                && Some(action.source) == plot_id
                && let UiActionValue::Property {
                    key,
                    value: UiPropertyValue::Vector2([x, _]),
                } = &action.value
                && key == "probe"
                && x.is_finite()
            {
                self.probe_x = *x;
                self.sync_plot_and_readouts();
                changed = true;
            }
        }
        if changed {
            let (base, overlay) = self.ui.runtime_mut().render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}

fn main() -> anyhow::Result<()> {
    run_app::<PlotStudio>(
        WindowSpec::new("Cell · Plot Studio (MathExpression + EUI)", (1280, 820))
            .with_min_size(960, 640),
    )
}

#[cfg(test)]
mod tests;
