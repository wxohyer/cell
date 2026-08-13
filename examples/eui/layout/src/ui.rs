use std::collections::BTreeMap;

use eui::{
    BuildOutput, ButtonEvent, DeclarativeError, FontAtlas, Panel, SizeBox, StyleSheet, UiDocument,
    UiFrame, UiRuntime, UiScene, UiValue, WidgetFactoryRegistry, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};

use crate::runtime::LayoutApplication;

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
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
    ids: LayoutIds,
    size: Vec2,
}

impl LayoutDemo {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let view_model = default_view_model();
        let (runtime, output) = build_runtime(size, &view_model)
            .expect("failed to build declarative EUI layout example");
        let ids = LayoutIds::from_output(&output)
            .expect("declarative layout example is missing required ids");
        Self {
            runtime,
            output,
            view_model,
            ids,
            size,
        }
    }

    fn update_size(&mut self, size: Vec2) {
        if (size - self.size).length_squared() <= f32::EPSILON {
            return;
        }
        self.size = size;
        if let Some(root) = self
            .runtime
            .scene_mut()
            .widget_mut(self.ids.root)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<SizeBox>())
        {
            root.set_width(Some(size.x));
            root.set_height(Some(size.y));
        }
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.view_model
            .insert("status.text".into(), UiValue::Text(message.into()));
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            "reset-layout" => {
                self.view_model
                    .insert("layout.gap".into(), UiValue::Number(12.0));
                self.view_model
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

impl LayoutApplication for LayoutDemo {
    fn init() -> Self {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.update_size(size);
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut changed =
            self.output
                .capture_bindings(self.runtime.scene(), &frame, &mut self.view_model);

        for (widget, event) in &frame.button_events {
            if matches!(event, ButtonEvent::Clicked)
                && let Some(command) = self.output.commands().command_for(*widget)
            {
                changed |= self.execute(&command.to_string());
            }
        }

        if changed {
            self.output
                .apply_bindings(&mut self.runtime.scene_mut(), &self.view_model);
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn set_scale_factor(&mut self, value: f32) {
        self.runtime.set_scale_factor(value);
    }

    fn handle_wheel_input(&mut self, delta: f32, _cursor: Option<Vec2>) {
        self.runtime.scroll(Vec2::new(0.0, -delta * 38.0));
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

fn build_runtime(
    size: Vec2,
    view_model: &BTreeMap<String, UiValue>,
) -> Result<(UiRuntime, BuildOutput), DeclarativeError> {
    let document = UiDocument::parse(LAYOUT_XML)?;
    let styles = StyleSheet::parse(LAYOUT_CSS)?;
    let mut output = document.build(&styles, &WidgetFactoryRegistry::new())?;
    let root_id = output
        .id("layout-root")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "LayoutExample".into(),
            message: "required id 'layout-root' is missing".into(),
        })?;

    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.style_mut().background = Some(Color32::from_rgb(16, 20, 27));
    root.add_child(output.take_root());

    let font = FontAtlas::from_bytes(include_bytes!("../../../../eui/assets/fonts/simsun.ttf"));
    let mut scene = UiScene::with_font(root, font);
    output.apply_bindings(&mut scene, view_model);

    if let Some(size_box) = scene
        .widget_mut(root_id)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<SizeBox>())
    {
        size_box.set_width(Some(size.x));
        size_box.set_height(Some(size.y));
    }

    Ok((UiRuntime::new(scene), output))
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
        let scene = demo.runtime.scene();

        assert!(
            scene
                .widget(demo.ids.root)
                .unwrap()
                .as_any()
                .downcast_ref::<SizeBox>()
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
                .downcast_ref::<SizeBox>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.scroll_panel)
                .unwrap()
                .as_any()
                .downcast_ref::<Panel>()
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
        let mesh = demo.runtime.render(INITIAL_SIZE);
        assert!(
            !mesh.vertices.is_empty() || !mesh.glyphs.is_empty(),
            "declarative layout example must render a visible first frame"
        );
    }

    #[test]
    fn reset_command_restores_default_bindings() {
        let mut demo = LayoutDemo::new_with_size(INITIAL_SIZE);
        demo.view_model
            .insert("layout.gap".into(), UiValue::Number(30.0));
        demo.view_model
            .insert("layout.compact".into(), UiValue::Bool(true));

        assert!(demo.execute("reset-layout"));
        assert_eq!(
            demo.view_model.get("layout.gap"),
            Some(&UiValue::Number(12.0))
        );
        assert_eq!(
            demo.view_model.get("layout.compact"),
            Some(&UiValue::Bool(false))
        );
    }
}
