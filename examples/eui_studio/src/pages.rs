//! 各页面轻量交互控制器（Plot 曲线投影、Theme Token 实时读取、Checkbox 半选联动等）。

use eui::{DeclarativeUi, Theme, UiValue};
use eui_components::{
    Plot, PlotAnnotation, PlotTickPlacement, PlotView,
    plot::{PlotLineStyle, PlotPoint, Sample},
};
use math::Color32;

const COLOR_PRIMARY_CURVE: Color32 = Color32::from_rgb(0x3b, 0x82, 0xf6);
const COLOR_SECONDARY_CURVE: Color32 = Color32::from_rgb(0x34, 0xd3, 0x99);
const COLOR_ACCENT_CURVE: Color32 = Color32::from_rgb(0xfb, 0xbf, 0x24);
const COLOR_REF_CURVE: Color32 = Color32::from_rgb(0x64, 0x74, 0x8b);
const COLOR_ROOT_POINT: Color32 = Color32::from_rgb(0x60, 0xa5, 0xfa);

fn format_color_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// 将当前生效的 `eui::Theme` 真实色板与度量 Token 同步到 ViewModel，供「设计语言」页展示。
pub fn sync_theme_tokens(declarative: &mut DeclarativeUi, theme_label: &str, density_label: &str) {
    let theme: Theme = declarative.theme();
    let p = theme.palette;
    let m = theme.metrics;
    let summary = format!(
        "当前主题：{theme_label} · 密度：{density_label} · 基础间距 {:.0}px · 圆角 {:.0}px · 控件高 {:.0}px",
        m.spacing, m.corner_radius, m.control_height
    );
    let vm = declarative.view_model_mut();
    vm.insert("tokens.summary".into(), UiValue::Text(summary));
    vm.insert("tokens.color.shell".into(), UiValue::Text(format_color_hex(p.shell)));
    vm.insert("tokens.color.canvas".into(), UiValue::Text(format_color_hex(p.canvas)));
    vm.insert("tokens.color.surface".into(), UiValue::Text(format_color_hex(p.surface)));
    vm.insert("tokens.color.elevated".into(), UiValue::Text(format_color_hex(p.elevated)));
    vm.insert("tokens.color.field".into(), UiValue::Text(format_color_hex(p.field)));
    vm.insert("tokens.color.accent".into(), UiValue::Text(format_color_hex(p.accent)));
    vm.insert("tokens.color.success".into(), UiValue::Text(format_color_hex(p.success)));
    vm.insert("tokens.color.warning".into(), UiValue::Text(format_color_hex(p.warning)));
    vm.insert("tokens.color.danger".into(), UiValue::Text(format_color_hex(p.danger)));
    vm.insert("tokens.metric.spacing".into(), UiValue::Text(format!("{:.0} px", m.spacing)));
    vm.insert("tokens.metric.radius".into(), UiValue::Text(format!("{:.0} px", m.corner_radius)));
    vm.insert(
        "tokens.metric.overlay_radius".into(),
        UiValue::Text(format!("{:.0} px", m.overlay_corner_radius)),
    );
    vm.insert(
        "tokens.metric.ctrl_compact".into(),
        UiValue::Text(format!("{:.0} px", m.control_height_compact)),
    );
    vm.insert(
        "tokens.metric.ctrl_default".into(),
        UiValue::Text(format!("{:.0} px", m.control_height)),
    );
    vm.insert(
        "tokens.metric.ctrl_large".into(),
        UiValue::Text(format!("{:.0} px", m.control_height_emphasized)),
    );
}

/// 为指定 `<Plot id="...">` 应用数学预设曲线（支持 Overview Hero Plot 与 Plot 独立页）。
pub fn apply_plot_preset(
    declarative: &mut DeclarativeUi,
    widget_id_name: &str,
    preset: &str,
    freq: f64,
    tick_axes: bool,
    reset_view: bool,
) {
    let Some(plot_id) = declarative.output().id(widget_id_name) else {
        return;
    };
    let w = freq.clamp(0.5, 4.0);
    let _ = declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(plot_id, |widget| {
            let Some(plot) = widget.as_any_mut().downcast_mut::<Plot>() else {
                return;
            };
            plot.set_tick_placement(if tick_axes {
                PlotTickPlacement::Axes
            } else {
                PlotTickPlacement::Frame
            });
            let view = match preset {
                "arc" => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite(-0.35 * x * x + 1.4 * x + 0.4)
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_SECONDARY_CURVE, move |x| {
                        Sample::from_finite(1.5 * x.sin())
                    });
                    let _ = plot.set_series_style("g", Some(1.8), PlotLineStyle::Solid);
                    let _ = plot.set_function("h", "h(x)", COLOR_ACCENT_CURVE, move |x| {
                        Sample::from_finite(1.0 / (x - 1.0))
                    });
                    let _ = plot.set_series_style("h", Some(1.6), PlotLineStyle::Dashed);
                    let _ = plot.set_series_visible("h", true);
                    PlotView::new([-6.8, 6.8], [-8.0, 8.0])
                }
                "wave" => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite(2.4 * (w * x + 0.5).sin())
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_SECONDARY_CURVE, move |x| {
                        Sample::from_finite(2.4 * (w * x + 0.5).cos())
                    });
                    let _ = plot.set_series_style("g", Some(1.8), PlotLineStyle::Solid);
                    let _ = plot.set_series_visible("h", false);
                    PlotView::new([-8.0, 8.0], [-5.0, 5.0])
                }
                "asymptote" => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, |x| {
                        Sample::from_finite(1.6 / (x - 1.0) + 0.5)
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_SECONDARY_CURVE, |_| {
                        Sample::from_finite(0.5)
                    });
                    let _ = plot.set_series_style("g", Some(1.6), PlotLineStyle::Dashed);
                    let _ = plot.set_series_visible("h", false);
                    PlotView::new([-7.0, 9.0], [-6.0, 6.0])
                }
                "damped" => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite(3.5 * (-0.25 * x.abs()).exp() * (2.2 * x).cos())
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_ACCENT_CURVE, |x| {
                        Sample::from_finite(3.5 * (-0.25 * x.abs()).exp())
                    });
                    let _ = plot.set_series_style("g", Some(1.6), PlotLineStyle::Dashed);
                    let _ = plot.set_function("h", "h(x)", COLOR_ACCENT_CURVE, |x| {
                        Sample::from_finite(-3.5 * (-0.25 * x.abs()).exp())
                    });
                    let _ = plot.set_series_style("h", Some(1.6), PlotLineStyle::Dashed);
                    let _ = plot.set_series_visible("h", true);
                    PlotView::new([-9.0, 9.0], [-4.5, 4.5])
                }
                "log_sqrt" => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, |x| {
                        let d = x + 1.5;
                        if d > 0.0 {
                            Sample::from_finite(1.5 * d.ln() + 0.5)
                        } else {
                            Sample::from_finite(f64::NAN)
                        }
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_SECONDARY_CURVE, |x| {
                        let d = x + 1.5;
                        if d >= 0.0 {
                            Sample::from_finite(1.5 * d.sqrt() + 0.5)
                        } else {
                            Sample::from_finite(f64::NAN)
                        }
                    });
                    let _ = plot.set_series_style("g", Some(1.8), PlotLineStyle::Solid);
                    let _ = plot.set_series_visible("h", false);
                    PlotView::new([-4.0, 10.0], [-5.0, 7.0])
                }
                "gaussian" => {
                    let _ = plot.set_function("f", "exp(-(ωx/2)²)", COLOR_PRIMARY_CURVE, move |x| {
                        let t = 0.5 * w * x;
                        Sample::from_finite((-t * t).exp())
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "f'(x)", COLOR_SECONDARY_CURVE, move |x| {
                        let t = 0.5 * w * x;
                        Sample::from_finite(-w * t * (-t * t).exp())
                    });
                    let _ = plot.set_series_style("g", Some(1.8), PlotLineStyle::Dashed);
                    let _ = plot.set_series_visible("h", false);
                    PlotView::new([-6.0, 6.0], [-1.5, 1.5])
                }
                // "classic" / "harmonic" / default：plot_studio 经典抛物线 + 正弦对比
                _ => {
                    let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite(0.5 * x * x - x - 1.5)
                    });
                    let _ = plot.set_series_style("f", Some(2.6), PlotLineStyle::Solid);
                    let _ = plot.set_function("g", "g(x)", COLOR_SECONDARY_CURVE, move |x| {
                        Sample::from_finite(1.5 * (w * x).sin())
                    });
                    let _ = plot.set_series_style("g", Some(1.8), PlotLineStyle::Solid);
                    let _ = plot.set_series_visible("h", false);
                    PlotView::new([-7.0, 7.0], [-5.5, 6.5])
                }
            };
            if reset_view && let Ok(view) = view {
                let _ = plot.set_initial_view(view);
            }
        });
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() < 0.005 { 0.0 } else { v }
}

/// Desmos 式二次函数工作台：主曲线（加粗实线）+ 基准 y=x²（虚线）+ 顶点/根标注点。
pub fn apply_quadratic_plot(
    declarative: &mut DeclarativeUi,
    a: f64,
    b: f64,
    c: f64,
    show_ref: bool,
    show_kp: bool,
    tick_axes: bool,
    reset_view: bool,
) {
    let a = clean_zero(a);
    let b = clean_zero(b);
    let c = clean_zero(c);
    let is_linear = a.abs() < 0.005;
    let mut annotations = Vec::new();
    let (opening, vertex_text, disc_text, roots_text) = if is_linear {
        let root_str = if b.abs() < 0.005 {
            "无零点".to_owned()
        } else {
            let x0 = clean_zero(-c / b);
            if show_kp {
                annotations.push(PlotAnnotation::Point {
                    position: PlotPoint::new(x0, 0.0),
                    label: format!("({x0:.2}, 0)"),
                    color: COLOR_ROOT_POINT,
                });
            }
            format!("x = {x0:.2}")
        };
        (
            "直线 (a = 0)".to_owned(),
            "无顶点".to_owned(),
            "不适用".to_owned(),
            root_str,
        )
    } else {
        let h = clean_zero(-b / (2.0 * a));
        let k = clean_zero(a * h * h + b * h + c);
        let disc = clean_zero(b * b - 4.0 * a * c);
        let opening = if a > 0.0 {
            "向上 ↑".to_owned()
        } else {
            "向下 ↓".to_owned()
        };
        if show_kp {
            annotations.push(PlotAnnotation::Vertical {
                x: h,
                label: format!("x={h:.2}"),
                color: COLOR_REF_CURVE,
            });
            annotations.push(PlotAnnotation::Point {
                position: PlotPoint::new(h, k),
                label: format!("({h:.2}, {k:.2})"),
                color: COLOR_ACCENT_CURVE,
            });
        }
        let roots_text = if disc < -1e-6 {
            "无实数根".to_owned()
        } else if disc.abs() <= 1e-6 {
            if show_kp {
                annotations.push(PlotAnnotation::Point {
                    position: PlotPoint::new(h, 0.0),
                    label: format!("({h:.2}, 0)"),
                    color: COLOR_ROOT_POINT,
                });
            }
            format!("重根 {h:.2}")
        } else {
            let s = disc.sqrt();
            let r1 = clean_zero((-b - s) / (2.0 * a));
            let r2 = clean_zero((-b + s) / (2.0 * a));
            let (lo, hi) = if r1 <= r2 { (r1, r2) } else { (r2, r1) };
            if show_kp {
                annotations.push(PlotAnnotation::Point {
                    position: PlotPoint::new(lo, 0.0),
                    label: format!("{lo:.2}"),
                    color: COLOR_ROOT_POINT,
                });
                annotations.push(PlotAnnotation::Point {
                    position: PlotPoint::new(hi, 0.0),
                    label: format!("{hi:.2}"),
                    color: COLOR_ROOT_POINT,
                });
            }
            format!("{lo:.2} , {hi:.2}")
        };
        (
            opening,
            format!("({h:.2}, {k:.2})"),
            format!("{disc:.2}"),
            roots_text,
        )
    };

    let format_signed = |v: f64, suffix: &str| {
        if v.abs() < 0.005 {
            String::new()
        } else if v > 0.0 {
            format!(" + {v:.2}{suffix}")
        } else {
            format!(" - {:.2}{suffix}", v.abs())
        }
    };
    let latex = if is_linear {
        format!("y = {b:.2}x{}", format_signed(c, ""))
    } else {
        format!(
            "y = {a:.2}x^2{}{}",
            format_signed(b, "x"),
            format_signed(c, "")
        )
    };

    if let Some(plot_id) = declarative.output().id("demo-main-plot") {
        let _ = declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(plot_id, |widget| {
                let Some(plot) = widget.as_any_mut().downcast_mut::<Plot>() else {
                    return;
                };
                plot.set_tick_placement(if tick_axes {
                    PlotTickPlacement::Axes
                } else {
                    PlotTickPlacement::Frame
                });
                // 原地更新曲线函数与可见性，避免每帧 remove_series 销毁缓存造成卡顿与闪烁。
                let _ = plot.set_series_visible("g", false);
                let _ = plot.set_series_visible("h", false);
                if show_ref {
                    let _ = plot.set_function("ref", "y = x²", COLOR_REF_CURVE, |x| {
                        Sample::from_finite(x * x)
                    });
                    let _ = plot.set_series_style("ref", Some(1.6), PlotLineStyle::Dashed);
                    let _ = plot.set_series_visible("ref", true);
                } else {
                    let _ = plot.set_series_visible("ref", false);
                }
                let _ = plot.set_function("f", "f(x)", COLOR_PRIMARY_CURVE, move |x| {
                    Sample::from_finite(a * x * x + b * x + c)
                });
                let _ = plot.set_series_style("f", Some(3.0), PlotLineStyle::Solid);
                let _ = plot.set_series_visible("f", true);
                let _ = plot.set_annotations(annotations);
                if reset_view && let Ok(view) = PlotView::new([-8.0, 8.0], [-6.0, 6.0]) {
                    let _ = plot.set_initial_view(view);
                }
            });
    }

    let vm = declarative.view_model_mut();
    vm.insert("demo.plot.latex".into(), UiValue::Text(latex));
    vm.insert("demo.plot.a_val".into(), UiValue::Text(format!("{a:.2}")));
    vm.insert("demo.plot.b_val".into(), UiValue::Text(format!("{b:.2}")));
    vm.insert("demo.plot.c_val".into(), UiValue::Text(format!("{c:.2}")));
    vm.insert("demo.plot.opening".into(), UiValue::Text(opening));
    vm.insert("demo.plot.vertex".into(), UiValue::Text(vertex_text));
    vm.insert("demo.plot.disc".into(), UiValue::Text(disc_text));
    vm.insert("demo.plot.roots".into(), UiValue::Text(roots_text));
    vm.insert(
        "demo.plot.readout".into(),
        UiValue::Text(format!("a={a:.2} · b={b:.2} · c={c:.2}")),
    );
}

/// 刷新数据录入演示页的实时状态读数文案。
fn set_text_if_changed(
    vm: &mut std::collections::BTreeMap<String, UiValue>,
    key: &str,
    value: String,
) -> bool {
    if matches!(vm.get(key), Some(UiValue::Text(existing)) if existing == &value) {
        return false;
    }
    vm.insert(key.into(), UiValue::Text(value));
    true
}

pub fn sync_demo_readouts(declarative: &mut DeclarativeUi) -> bool {
    let vm = declarative.view_model();
    let input_basic = match vm.get("demo.input.basic") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("当前输入：\"{s}\""),
        _ => "当前输入：（空）".into(),
    };
    let select_backend = match vm.get("demo.select.backend") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("已选择后端：{s}"),
        _ => "已选择后端：（未选择）".into(),
    };
    let select_preset = match vm.get("demo.select.preset") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("已选择容器：{s}"),
        _ => "已选择容器：（未选择）".into(),
    };
    let cb_hot = matches!(vm.get("demo.checkbox.hotreload"), Some(UiValue::Bool(true)));
    let cb_focus = matches!(vm.get("demo.checkbox.focus"), Some(UiValue::Bool(true)));
    let cb_basic = format!(
        "热重载：{} · 焦点轨迹：{}",
        if cb_hot { "开启" } else { "关闭" },
        if cb_focus { "开启" } else { "关闭" }
    );
    let sw_main = matches!(vm.get("demo.switch.main"), Some(UiValue::Bool(true)));
    let sw_compact = matches!(vm.get("demo.switch.compact"), Some(UiValue::Bool(true)));
    let sw_readout = format!(
        "标准：{} · 小尺寸：{}",
        if sw_main { "开" } else { "关" },
        if sw_compact { "开" } else { "关" }
    );
    let sl_single = match vm.get("demo.slider.single") {
        Some(UiValue::Number(n)) => format!("当前透明度：{:.0}%", n),
        _ => "当前透明度：72%".into(),
    };
    let sl_single_num = match vm.get("demo.slider.single") {
        Some(UiValue::Number(n)) => format!("{:.0}%", n),
        _ => "72%".into(),
    };
    let sl_rough_num = match vm.get("demo.slider.roughness") {
        Some(UiValue::Number(n)) => format!("{:.2}", n),
        _ => "0.35".into(),
    };
    let sl_metal_num = match vm.get("demo.slider.metallic") {
        Some(UiValue::Number(n)) => format!("{:.2}", n),
        _ => "0.90".into(),
    };
    let sl_range = match vm.get("demo.slider.range") {
        Some(UiValue::Range { start, end }) => format!("当前范围：[{:.0}, {:.0}]", start, end),
        _ => "当前范围：[20, 75]".into(),
    };
    let prog_val = match vm.get("demo.progress.value") {
        Some(UiValue::Number(n)) => format!("当前进度：{:.0}%", n.clamp(0.0, 100.0)),
        _ => "当前进度：64%".into(),
    };
    let typo_edit = match vm.get("demo.typography.editable") {
        Some(UiValue::Text(s)) => format!("当前可编辑文案：\"{s}\""),
        _ => "当前可编辑文案：（空）".into(),
    };
    let seg_view = match vm.get("demo.segmented.view") {
        Some(UiValue::Text(s)) => format!("当前视图模式：{s}"),
        Some(UiValue::Number(n)) => format!("当前视图下标：{:.0}", n),
        _ => "当前视图模式：list".into(),
    };
    let picker_date = match vm.get("demo.picker.date") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("已选日期：{s}"),
        _ => "已选日期：（未选择）".into(),
    };
    let picker_time = match vm.get("demo.picker.time") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("已选时间：{s}"),
        _ => "已选时间：（未选择）".into(),
    };
    let picker_color = match vm.get("demo.picker.color") {
        Some(UiValue::Text(s)) if !s.is_empty() => format!("已选颜色：{s}"),
        _ => "已选颜色：（未选择）".into(),
    };
    let badge_count = match vm.get("demo.badge.count") {
        Some(UiValue::Number(n)) => format!("当前未读数：{:.0}", n.max(0.0)),
        _ => "当前未读数：5".into(),
    };

    let vm_mut = declarative.view_model_mut();
    let mut dirty = false;
    dirty |= set_text_if_changed(vm_mut, "demo.input.basic_readout", input_basic);
    dirty |= set_text_if_changed(vm_mut, "demo.select.backend_readout", select_backend);
    dirty |= set_text_if_changed(vm_mut, "demo.select.preset_readout", select_preset);
    dirty |= set_text_if_changed(vm_mut, "demo.checkbox.basic_readout", cb_basic);
    dirty |= set_text_if_changed(vm_mut, "demo.switch.readout", sw_readout);
    dirty |= set_text_if_changed(vm_mut, "demo.slider.single_readout", sl_single);
    dirty |= set_text_if_changed(vm_mut, "demo.slider.single_num", sl_single_num);
    dirty |= set_text_if_changed(vm_mut, "demo.slider.roughness_num", sl_rough_num);
    dirty |= set_text_if_changed(vm_mut, "demo.slider.metallic_num", sl_metal_num);
    dirty |= set_text_if_changed(vm_mut, "demo.slider.range_readout", sl_range);
    dirty |= set_text_if_changed(vm_mut, "demo.progress.readout", prog_val);
    dirty |= set_text_if_changed(vm_mut, "demo.typography.readout", typo_edit);
    dirty |= set_text_if_changed(vm_mut, "demo.segmented.readout", seg_view);
    dirty |= set_text_if_changed(vm_mut, "demo.picker.date_readout", picker_date);
    dirty |= set_text_if_changed(vm_mut, "demo.picker.time_readout", picker_time);
    dirty |= set_text_if_changed(vm_mut, "demo.picker.color_readout", picker_color);
    dirty |= set_text_if_changed(vm_mut, "demo.badge.readout", badge_count);
    dirty
}
