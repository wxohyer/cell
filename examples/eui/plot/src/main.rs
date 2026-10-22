use eui::{
    DeclarativeUi, FontAtlas, SizeBox, UiActionKind, UiFrame, UiRuntime, UiValue, Widget,
    WidgetFactoryRegistry,
};
use eui_components::plot::{PlotPoint, Sample};
use eui_components::{Plot, PlotAspect, PlotAxes, PlotView, register_declarative_factories};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::{Color32, Vec2};
use std::collections::BTreeMap;
const XML: &str = r#"<SizeBox id="root" padding="0" width="1180" height="820"><VBox padding="20" spacing="12">
<Label font-size="24">通用 Plot · 独立函数绘图</Label>
<Label>拖动平移 · 滚轮缩放 · 方向键移动 · Page Up/Down 缩放 · Home 复位</Label>
<WrapBox spacing="8"><Button text="sin(x)" on-click="sin"/><Button text="exp(x)" on-click="exp"/><Button text="1/x" on-click="reciprocal"/><Button text="ln(x)" on-click="ln"/><Button text="sqrt(x)" on-click="sqrt"/><Button text="分段函数" on-click="step"/><Button text="点列" on-click="points"/></WrapBox>
<WrapBox spacing="8"><Button text="复位视图" on-click="reset"/><Button text="适配当前数据" on-click="fit"/><Button text="双轴" on-click="both"/><Button text="仅 X 轴" on-click="x"/><Button text="仅 Y 轴" on-click="y"/><Button text="锁定导航" on-click="locked"/><Button text="单位等比例" on-click="equal"/></WrapBox>
<HBox spacing="8"><Label>x min</Label><InputNumber bind="xmin"/><Label>x max</Label><InputNumber bind="xmax"/><Label>y min</Label><InputNumber bind="ymin"/><Label>y max</Label><InputNumber bind="ymax"/><Button text="应用范围" on-click="range"/></HBox>
<Plot id="plot" slot-width="100%" slot-grow="1"/>
<Label id="status" bind="status"/>
</VBox></SizeBox>"#;
struct Demo {
    ui: DeclarativeUi,
    size: Vec2,
}
impl Demo {
    fn select(plot: &mut Plot, source: &str) {
        let orange = Color32::from_rgb(244, 150, 60);
        plot.clear_series();
        plot.set_aspect(PlotAspect::Independent).unwrap();
        plot.set_navigation(PlotAxes::Both, PlotAxes::Both).unwrap();
        let view = match source {
            "exp" => PlotView::new([-4., 4.], [-1., 12.]),
            "ln" => PlotView::new([-4., 8.], [-4., 4.]),
            _ => PlotView::new([-8., 8.], [-5., 5.]),
        }
        .unwrap();
        plot.set_initial_view(view).unwrap();
        if source == "points" {
            plot.set_points(
                "curve",
                "测量数据",
                orange,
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
            let label = source.clone();
            plot.set_function("curve", &label, orange, move |x| match source.as_str() {
                "exp" => Sample::from_finite(x.exp()),
                "reciprocal" => {
                    if x == 0. {
                        Sample::gap()
                    } else {
                        Sample::from_finite(1. / x)
                    }
                }
                "ln" => {
                    if x > 0. {
                        Sample::from_finite(x.ln())
                    } else {
                        Sample::gap()
                    }
                }
                "sqrt" => {
                    if x >= 0. {
                        Sample::from_finite(x.sqrt())
                    } else {
                        Sample::gap()
                    }
                }
                "step" => Sample::valid(if x < 0. { -2. } else { 2. }),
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
                    "reset" => p.reset_view().map(|_| ()),
                    "fit" => p.fit_data().map(|_| ()),
                    "range" => p.set_view(v).map(|_| ()),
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
        let mut app=Self{ui:DeclarativeUi::new(XML,"Button {width: 120; height: 34;} InputNumber {width: 100; height: 34;} Label {color: #d9e0e9;} VBox {background: #11161d;}",&registry,model,Color32::from_rgb(17,22,29),FontAtlas::default()).unwrap(),size:Vec2::new(1180.,820.)};
        app.command("sin");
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
            FrameOutput::new(self.ui.runtime_mut().render(size), true)
        } else {
            FrameOutput::new(frame.mesh, frame.mesh_changed)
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
