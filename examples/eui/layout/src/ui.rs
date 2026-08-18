use std::collections::BTreeMap;

use eui::{
    BuildOutput, ButtonEvent, DeclarativeError, DeclarativeUi, FontAtlas, UiFrame, UiRuntime,
    UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_winit::{EuiApplication, FrameOutput};
use math::{Color32, Vec2};

const LAYOUT_XML: &str = include_str!("../ui/layout_demo.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/layout_demo.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1280.0, 800.0);

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct LayoutIds {
    root: WidgetId,
    shell_dock: WidgetId,
    sidebar_vbox: WidgetId,
    linear_hbox: WidgetId,
    linear_vbox: WidgetId,
    grid_panel: WidgetId,
    uniform_grid: WidgetId,
    size_box_demo: WidgetId,
    scroll_panel: WidgetId,
    canvas_demo: WidgetId,
    layout_tabs: WidgetId,
    gap_slider: WidgetId,
    compact_switch: WidgetId,
}

pub struct LayoutDemo {
    declarative: DeclarativeUi,
    #[cfg_attr(not(test), allow(dead_code))]
    ids: LayoutIds,
}

impl LayoutDemo {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let declarative = DeclarativeUi::new(
            LAYOUT_XML,
            LAYOUT_CSS,
            &WidgetFactoryRegistry::new(),
            default_view_model(),
            "layout-root",
            "LayoutExample",
            size,
            Color32::from_rgb(16, 20, 27),
            FontAtlas::from_bytes(include_bytes!("../../../../eui/assets/fonts/simsun.ttf")),
        )
        .expect("failed to build declarative EUI layout example");
        let ids = LayoutIds::from_output(declarative.output())
            .expect("declarative layout example is missing required ids");
        Self { declarative, ids }
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.declarative
            .view_model_mut()
            .insert("status.text".into(), UiValue::Text(message.into()));
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            "reset-layout" => {
                self.declarative
                    .view_model_mut()
                    .insert("layout.gap".into(), UiValue::Number(12.0));
                self.declarative
                    .view_model_mut()
                    .insert("layout.compact".into(), UiValue::Bool(false));
                self.set_status("已重置间距与紧凑模式");
                true
            }
            other => {
                self.set_status(format!("收到声明式命令：{other}"));
                false
            }
        }
    }
}

impl EuiApplication for LayoutDemo {
    fn init() -> Self {
        Self::new()
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.declarative.resize(size);
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.declarative.capture_bindings(&frame);

        for (widget, event) in &frame.button_events {
            if matches!(event, ButtonEvent::Clicked)
                && let Some(command) = self.declarative.command_for(*widget).map(str::to_owned)
            {
                changed |= self.execute(&command);
            }
        }

        let mesh_changed = changed || frame.mesh_changed;
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, mesh_changed)
    }
}

fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("layout.gap".into(), UiValue::Number(12.0)),
        ("layout.compact".into(), UiValue::Bool(false)),
        (
            "status.text".into(),
            UiValue::Text("就绪 · 布局由 layout_demo.eui.xml 声明".into()),
        ),
    ])
}

impl LayoutIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "LayoutExample".into(),
                message: format!("required id '{name}' is missing"),
            })
        };

        Ok(Self {
            root: id("layout-root")?,
            shell_dock: id("shell-dock")?,
            sidebar_vbox: id("sidebar-vbox")?,
            linear_hbox: id("linear-hbox")?,
            linear_vbox: id("linear-vbox")?,
            grid_panel: id("grid-panel")?,
            uniform_grid: id("uniform-grid")?,
            size_box_demo: id("size-box-demo")?,
            scroll_panel: id("scroll-panel")?,
            canvas_demo: id("canvas-demo")?,
            layout_tabs: id("layout-tabs")?,
            gap_slider: id("gap-slider")?,
            compact_switch: id("compact-switch")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarative_layout_builds_all_supported_layout_components() {
        let demo = LayoutDemo::new_with_size(INITIAL_SIZE);
        let scene = demo.declarative.runtime().scene();

        assert!(
            scene
                .widget(demo.ids.root)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::SizeBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.shell_dock)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::DockPanel>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.sidebar_vbox)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::VBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.linear_hbox)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::HBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.linear_vbox)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::VBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.grid_panel)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::GridPanel>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.uniform_grid)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::UniformGridPanel>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.size_box_demo)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::SizeBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.scroll_panel)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Panel>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.canvas_demo)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Canvas>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.layout_tabs)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::TabView>()
                .is_some()
        );
    }

    #[test]
    fn declarative_layout_produces_a_visible_first_frame() {
        let mut demo = LayoutDemo::new_with_size(INITIAL_SIZE);
        let mesh = demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(
            !mesh.vertices.is_empty() || !mesh.glyphs.is_empty(),
            "declarative layout example must render a visible first frame"
        );
    }

    #[test]
    fn reset_command_restores_default_bindings() {
        let mut demo = LayoutDemo::new_with_size(INITIAL_SIZE);
        demo.declarative
            .view_model_mut()
            .insert("layout.gap".into(), UiValue::Number(30.0));
        demo.declarative
            .view_model_mut()
            .insert("layout.compact".into(), UiValue::Bool(true));

        assert!(demo.execute("reset-layout"));
        assert_eq!(
            demo.declarative.view_model().get("layout.gap"),
            Some(&UiValue::Number(12.0))
        );
        assert_eq!(
            demo.declarative.view_model().get("layout.compact"),
            Some(&UiValue::Bool(false))
        );
    }
}
