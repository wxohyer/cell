use eui::{
    DeclarativeUi, FontAtlas, SizeBox, UiActionKind, UiFrame, UiRuntime, UiValue,
    WidgetFactoryRegistry,
};
use eui_components::plot::{PlotPoint, Sample};
use eui_components::{
    Plot, PlotAnnotation, PlotAspect, PlotAxes, PlotTickPlacement, PlotView,
    register_declarative_factories,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::{Color32, Vec2};
use std::collections::BTreeMap;
const XML: &str = r#"<SizeBox id="root" padding="0" width="1180" height="820"><VBox padding="20" spacing="12">
<Label font-size="24">通用 Plot · 独立函数绘图</Label>
<Label>拖动平移 · 滚轮平滑缩放 · 双击复位 · 切换预设体验曲线形变过渡动画</Label>
<WrapBox spacing="8"><Button text="经典二次" on-click="quad_classic"/><Button text="开口向下" on-click="quad_down"/><Button text="投篮弧线" on-click="quad_arc"/><Button text="多曲线对比" on-click="multi"/><Button text="sin(x)" on-click="sin"/><Button text="1/(x-1)" on-click="reciprocal"/><Button text="ln(x)" on-click="ln"/><Button text="点列" on-click="points"/></WrapBox>
<WrapBox spacing="8"><Button text="沿轴刻度" on-click="ticks_axes"/><Button text="边框刻度" on-click="ticks_frame"/><Button text="平滑复位" on-click="reset"/><Button text="适配数据" on-click="fit"/><Button text="双轴" on-click="both"/><Button text="仅 X 轴" on-click="x"/><Button text="单位等比例" on-click="equal"/></WrapBox>
<HBox spacing="8"><Label>x min</Label><InputNumber bind="xmin"/><Label>x max</Label><InputNumber bind="xmax"/><Label>y min</Label><InputNumber bind="ymin"/><Label>y max</Label><InputNumber bind="ymax"/><Button text="应用范围" on-click="range"/></HBox>
<Plot id="plot" tick-placement="axes" slot-width="100%" slot-grow="1"/>
<Label id="status" bind="status"/>
</VBox></SizeBox>"#;
struct Demo {
    ui: DeclarativeUi,
    size: Vec2,
}
impl Demo {
    fn select(plot: &mut Plot, source: &str) {
        let blue = Color32::from_rgb(0x5b, 0x9d, 0xff);
        let purple = Color32::from_rgb(0xb1, 0x8c, 0xff);
        let coral = Color32::from_rgb(0xff, 0x8a, 0x66);
        let amber = Color32::from_rgb(0xf2, 0xb0, 0x4a);
        plot.set_aspect(PlotAspect::Independent).unwrap();
        plot.set_navigation(PlotAxes::Both, PlotAxes::Both).unwrap();
        match source {
            "quad_classic" | "quad_down" | "quad_arc" => {
                let (a, b, c, label) = match source {
                    "quad_down" => (-0.6, 1.2, 3.0, "f(x) = -0.6x² + 1.2x + 3"),
                    "quad_arc" => (-0.35, 1.4, 0.4, "f(x) = -0.35x² + 1.4x + 0.4"),
                    _ => (0.5, -1.0, -1.5, "f(x) = 0.5x² - x - 1.5"),
                };
                plot.remove_series("sin");
                plot.remove_series("inv");
                plot.set_function("curve", label, blue, move |x| {
                    Sample::valid(a * x * x + b * x + c)
                })
                .unwrap();
                let vx = -b / (2.0 * a);
                let vy = a * vx * vx + b * vx + c;
                let _ = plot.set_annotations(vec![
                    PlotAnnotation::Vertical {
                        x: vx,
                        label: format!("x = {vx:.2}"),
                        color: blue,
                    },
                    PlotAnnotation::Point {
                        position: PlotPoint::new(vx, vy),
                        label: format!("顶点 ({vx:.2}, {vy:.2})"),
                        color: blue,
                    },
                ]);
                return;
            }
            "multi" => {
                plot.set_function("curve", "f(x) = -0.35x² + 1.4x + 0.4", blue, |x| {
                    Sample::valid(-0.35 * x * x + 1.4 * x + 0.4)
                })
                .unwrap();
                plot.set_function("sin", "g(x) = 1.5 sin(x)", purple, |x| {
                    Sample::valid(1.5 * x.sin())
                })
                .unwrap();
                plot.set_function("inv", "h(x) = 1 / (x - 1)", coral, |x| {
                    if (x - 1.0).abs() < 1e-9 {
                        Sample::gap()
                    } else {
                        Sample::from_finite(1.0 / (x - 1.0))
                    }
                })
                .unwrap();
                let _ = plot.set_annotations(vec![PlotAnnotation::Point {
                    position: PlotPoint::new(2.0, 1.8),
                    label: "顶点 (2, 1.8)".into(),
                    color: blue,
                }]);
                return;
            }
            _ => {}
        }
        plot.remove_series("sin");
        plot.remove_series("inv");
        let _ = plot.set_annotations(Vec::new());
        if source == "points" {
            plot.set_points(
                "curve",
                "测量数据",
                amber,
                vec![vec![
                    PlotPoint::new(-4., -1.),
                    PlotPoint::new(-2., 2.),
                    PlotPoint::new(0., 1.),
                    PlotPoint::new(2., 3.),
                    PlotPoint::new(4., 0.),
                ]],
            )
            .unwrap();
        } else {
            let source = source.to_owned();
            let label = match source.as_str() {
                "reciprocal" => "h(x) = 1 / (x - 1)".to_owned(),
                "ln" => "ln(x)".to_owned(),
                _ => "sin(x)".to_owned(),
            };
            plot.set_function("curve", &label, blue, move |x| match source.as_str() {
                "reciprocal" => {
                    if (x - 1.0).abs() < 1e-9 {
                        Sample::gap()
                    } else {
                        Sample::from_finite(1. / (x - 1.0))
                    }
                }
                "ln" => {
                    if x > 0. {
                        Sample::from_finite(x.ln())
                    } else {
                        Sample::gap()
                    }
                }
                _ => Sample::valid(x.sin()),
            })
            .unwrap();
        }
    }
    fn command(&mut self, command: &str) {
        let id = self.ui.output().id("plot").unwrap();
        let number = |key: &str| match self.ui.view_model().get(key) {
            Some(UiValue::Number(n)) => *n,
            _ => 0.,
        };
        let v = PlotView {
            x: [number("xmin"), number("xmax")],
            y: [number("ymin"), number("ymax")],
        };
        let result = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                let p = w.as_any_mut().downcast_mut::<Plot>().unwrap();
                match command {
                    "reset" => p.animate_reset_view().map(|_| ()),
                    "ticks_axes" => {
                        p.set_tick_placement(PlotTickPlacement::Axes);
                        Ok(())
                    }
                    "ticks_frame" => {
                        p.set_tick_placement(PlotTickPlacement::Frame);
                        Ok(())
                    }
                    "fit" => p.fit_data().map(|_| ()),
                    "range" => p.animate_to_view(v, 10.0).map(|_| ()),
                    "equal" => p
                        .set_navigation(PlotAxes::Both, PlotAxes::Both)
                        .and_then(|_| p.set_aspect(PlotAspect::EqualUnits)),
                    "both" | "x" | "y" | "locked" => {
                        p.set_aspect(PlotAspect::Independent).and_then(|_| {
                            let a = match command {
                                "x" => PlotAxes::X,
                                "y" => PlotAxes::Y,
                                "locked" => PlotAxes::None,
                                _ => PlotAxes::Both,
                            };
                            p.set_navigation(a, a)
                        })
                    }
                    _ => {
                        Self::select(p, command);
                        Ok(())
                    }
                }
            })
            .unwrap();
        self.ui.view_model_mut().insert(
            "status".into(),
            UiValue::Text(
                result
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| format!("{command} · 已应用")),
            ),
        );
    }
}
impl EuiApplication for Demo {
    fn init() -> Self {
        let mut registry = WidgetFactoryRegistry::default();
        register_declarative_factories(&mut registry).unwrap();
        let model = BTreeMap::from([
            ("xmin".into(), UiValue::Number(-8.)),
            ("xmax".into(), UiValue::Number(8.)),
            ("ymin".into(), UiValue::Number(-5.)),
            ("ymax".into(), UiValue::Number(5.)),
            (
                "status".into(),
                UiValue::Text("独立示例 · 不需要 Blueprint、Player 或项目".into()),
            ),
        ]);
        let mut app=Self{ui:DeclarativeUi::new(XML,"Button {width: 112; height: 34;} InputNumber {width: 100; height: 34;} Label {color: #d9e0e9;} VBox {background: #0d0e11;}",&registry,model,Color32::from_rgb(13,14,17),FontAtlas::default()).unwrap(),size:Vec2::new(1180.,820.)};
        app.command("multi");
        app
    }
    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }
    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        if self.size != size {
            let id = self.ui.output().id("root").unwrap();
            self.ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    let root = w.as_any_mut().downcast_mut::<SizeBox>().unwrap();
                    root.set_width(Some(size.x));
                    root.set_height(Some(size.y));
                });
            self.size = size;
        }
        self.ui.runtime_mut().update_with_input(size, input)
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        for a in &frame.actions {
            if a.kind == UiActionKind::Activated
                && let Some(command) = self.ui.command_for(a.source).map(str::to_owned)
            {
                self.command(&command);
                changed = true;
            }
        }
        if changed {
            self.ui.apply_bindings();
            let (base, overlay) = self.ui.runtime_mut().render_split(size);
            FrameOutput::with_overlay(base, overlay, true)
        } else {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
}
fn main() -> anyhow::Result<()> {
    run_app::<Demo>(
        WindowSpec::new("Cell Plot · Independent Functions", (1180, 820)).with_min_size(900, 640),
    )
}

#[cfg(test)]
mod tests;
