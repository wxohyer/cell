//! 各页面轻量交互控制器（Plot 曲线投影、Theme Token 实时读取、Checkbox 半选联动等）。

use eui::{DeclarativeUi, Theme, UiValue};
use eui_components::{
    Plot, PlotTickPlacement, PlotView,
    plot::Sample,
};
use math::Color32;

const COLOR_PRIMARY_CURVE: Color32 = Color32::from_rgb(0x4c, 0x91, 0xff);
const COLOR_SECONDARY_CURVE: Color32 = Color32::from_rgb(0x46, 0xc9, 0x94);
const COLOR_ACCENT_CURVE: Color32 = Color32::from_rgb(0xf2, 0xb0, 0x4a);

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
            plot.remove_series("f");
            plot.remove_series("g");
            plot.remove_series("h");
            let view = match preset {
                "damped" => {
                    let _ = plot.set_function("f", "e^(-0.25|x|)·cos(ωx)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite((-0.25 * x.abs()).exp() * (w * x).cos())
                    });
                    let _ = plot.set_function("g", "±e^(-0.25|x|)", COLOR_ACCENT_CURVE, |x| {
                        Sample::from_finite((-0.25 * x.abs()).exp())
                    });
                    PlotView::new([-8.0, 8.0], [-1.4, 1.4])
                }
                "gaussian" => {
                    let _ = plot.set_function("f", "exp(-(ωx/2)²)", COLOR_PRIMARY_CURVE, move |x| {
                        let t = 0.5 * w * x;
                        Sample::from_finite((-t * t).exp())
                    });
                    let _ = plot.set_function("g", "f'(x)", COLOR_SECONDARY_CURVE, move |x| {
                        let t = 0.5 * w * x;
                        Sample::from_finite(-w * t * (-t * t).exp())
                    });
                    PlotView::new([-6.0, 6.0], [-1.5, 1.5])
                }
                _ => {
                    let _ = plot.set_function("f", "sin(ωx)", COLOR_PRIMARY_CURVE, move |x| {
                        Sample::from_finite((w * x).sin())
                    });
                    let _ = plot.set_function("g", "0.5·cos(2ωx)", COLOR_SECONDARY_CURVE, move |x| {
                        Sample::from_finite(0.5 * (2.0 * w * x).cos())
                    });
                    PlotView::new([-6.5, 6.5], [-1.6, 1.6])
                }
            };
            if reset_view && let Ok(view) = view {
                let _ = plot.set_initial_view(view);
            }
        });
}

/// 刷新数据录入演示页的实时状态读数文案。
pub fn sync_demo_readouts(declarative: &mut DeclarativeUi) {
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
        Some(UiValue::Number(n)) => format!("当前单值：{:.0}%", n),
        _ => "当前单值：36%".into(),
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
    vm_mut.insert("demo.input.basic_readout".into(), UiValue::Text(input_basic));
    vm_mut.insert(
        "demo.select.backend_readout".into(),
        UiValue::Text(select_backend),
    );
    vm_mut.insert(
        "demo.select.preset_readout".into(),
        UiValue::Text(select_preset),
    );
    vm_mut.insert("demo.checkbox.basic_readout".into(), UiValue::Text(cb_basic));
    vm_mut.insert("demo.switch.readout".into(), UiValue::Text(sw_readout));
    vm_mut.insert("demo.slider.single_readout".into(), UiValue::Text(sl_single));
    vm_mut.insert("demo.slider.range_readout".into(), UiValue::Text(sl_range));
    vm_mut.insert("demo.progress.readout".into(), UiValue::Text(prog_val));
    vm_mut.insert("demo.typography.readout".into(), UiValue::Text(typo_edit));
    vm_mut.insert("demo.segmented.readout".into(), UiValue::Text(seg_view));
    vm_mut.insert("demo.picker.date_readout".into(), UiValue::Text(picker_date));
    vm_mut.insert("demo.picker.time_readout".into(), UiValue::Text(picker_time));
    vm_mut.insert("demo.picker.color_readout".into(), UiValue::Text(picker_color));
    vm_mut.insert("demo.badge.readout".into(), UiValue::Text(badge_count));
}
