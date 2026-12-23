use eui_components::PlotView;

/// 教学预设仅提供纯数学表达式字符串、初始参数与建议视口；
/// 所有函数求值均由 `blueprint_definition::MathExpression` 内核完成。
#[derive(Clone, Copy, Debug)]
pub struct StudioPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub expr_f: &'static str,
    pub expr_g: &'static str,
    pub expr_h: &'static str,
    pub show_g: bool,
    pub show_h: bool,
    pub params: [(&'static str, f64); 3],
    pub view: PlotView,
    pub probe_x: f64,
}

pub const PRESETS: &[StudioPreset] = &[
    StudioPreset {
        id: "classic",
        title: "经典抛物线",
        expr_f: "y = a * x^2 + b * x + c",
        expr_g: "y = 1.5 * sin(x)",
        expr_h: "y = 1 / (x - 1)",
        show_g: true,
        show_h: false,
        params: [("a", 0.5), ("b", -1.0), ("c", -1.5)],
        view: PlotView {
            x: [-7.0, 7.0],
            y: [-5.5, 6.5],
        },
        probe_x: 1.0,
    },
    StudioPreset {
        id: "arc",
        title: "投篮弧线",
        expr_f: "y = a * x^2 + b * x + c",
        expr_g: "y = 1.5 * sin(x)",
        expr_h: "y = 1 / (x - 1)",
        show_g: true,
        show_h: true,
        params: [("a", -0.35), ("b", 1.4), ("c", 0.4)],
        view: PlotView {
            x: [-6.8, 6.8],
            y: [-8.0, 8.0],
        },
        probe_x: 2.0,
    },
    StudioPreset {
        id: "wave",
        title: "三角调幅",
        expr_f: "y = a * sin(b * x + c)",
        expr_g: "y = a * cos(b * x + c)",
        expr_h: "y = a * sin(2 * b * x)",
        show_g: true,
        show_h: false,
        params: [("a", 2.4), ("b", 1.2), ("c", 0.5)],
        view: PlotView {
            x: [-8.0, 8.0],
            y: [-5.0, 5.0],
        },
        probe_x: 0.8,
    },
    StudioPreset {
        id: "asymptote",
        title: "渐近线",
        expr_f: "y = a / (x - b) + c",
        expr_g: "y = c",
        expr_h: "y = 0.5 * x",
        show_g: true,
        show_h: false,
        params: [("a", 1.6), ("b", 1.0), ("c", 0.5)],
        view: PlotView {
            x: [-7.0, 9.0],
            y: [-6.0, 6.0],
        },
        probe_x: 2.5,
    },
    StudioPreset {
        id: "damped",
        title: "阻尼振荡",
        expr_f: "y = a * exp(-0.25 * abs(x)) * cos(b * x + c)",
        expr_g: "y = a * exp(-0.25 * abs(x))",
        expr_h: "y = -a * exp(-0.25 * abs(x))",
        show_g: true,
        show_h: true,
        params: [("a", 3.5), ("b", 2.2), ("c", 0.0)],
        view: PlotView {
            x: [-9.0, 9.0],
            y: [-4.5, 4.5],
        },
        probe_x: 1.2,
    },
    StudioPreset {
        id: "log_sqrt",
        title: "对数与根式",
        expr_f: "y = a * ln(x - b) + c",
        expr_g: "y = a * sqrt(x - b) + c",
        expr_h: "y = x - b",
        show_g: true,
        show_h: false,
        params: [("a", 1.5), ("b", -1.5), ("c", 0.5)],
        view: PlotView {
            x: [-4.0, 10.0],
            y: [-5.0, 7.0],
        },
        probe_x: 1.5,
    },
];

pub fn find_preset(id: &str) -> Option<&'static StudioPreset> {
    PRESETS.iter().find(|p| p.id == id)
}
