use std::collections::BTreeMap;

use eui::{
    BuildOutput, ButtonEvent, DeclarativeError, FontAtlas, Panel, SizeBox, StyleSheet, UiDocument,
    UiFrame, UiRuntime, UiScene, UiValue, WidgetFactoryRegistry, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};

use crate::runtime::WidgetApplication;

const WIDGETS_XML: &str = include_str!("../ui/widgets_demo.eui.xml");
const WIDGETS_CSS: &str = include_str!("../ui/widgets_demo.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1280.0, 820.0);

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct WidgetIds {
    root: WidgetId,
    volume_slider: WidgetId,
    dark_switch: WidgetId,
    name_input: WidgetId,
    count_input: WidgetId,
    mode_segmented: WidgetId,
    theme_dropdown: WidgetId,
    widget_tabs: WidgetId,
    sidebar_menu: WidgetId,
    project_tree: WidgetId,
}

pub struct WidgetsDemo {
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
    ids: WidgetIds,
    size: Vec2,
}

impl WidgetsDemo {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let view_model = default_view_model();
        let (runtime, output) = build_runtime(size, &view_model)
            .expect("failed to build declarative EUI widgets example");
        let ids = WidgetIds::from_output(&output)
            .expect("declarative widgets example is missing required ids");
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
            "reset-widgets" => {
                self.view_model = default_view_model();
                self.set_status("已重置所有控件状态");
                true
            }
            "button-primary" => {
                self.set_status("主要按钮已点击");
                true
            }
            "button-secondary" => {
                self.set_status("次要按钮已点击");
                true
            }
            other => {
                self.set_status(format!("收到声明式命令：{other}"));
                true
            }
        }
    }
}

impl WidgetApplication for WidgetsDemo {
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

        for (_widget, event) in &frame.menu_events {
            if let Some(key) = &event.clicked {
                self.set_status(format!("菜单点击：{key}"));
                changed = true;
            }
        }

        for (_widget, event) in &frame.dropdown_events {
            if let Some(key) = &event.menu.clicked {
                self.view_model
                    .insert("widgets.dropdown".into(), UiValue::Text(key.clone()));
                self.set_status(format!("下拉选择：{key}"));
                changed = true;
            }
        }

        for (_widget, event) in &frame.tree_events {
            if event.selected.is_some() || event.toggled.is_some() {
                self.set_status("树形节点已更新");
                changed = true;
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
        ("widgets.volume".into(), UiValue::Number(50.0)),
        ("widgets.dark".into(), UiValue::Bool(true)),
        ("widgets.mode".into(), UiValue::Number(0.0)),
        ("widgets.name".into(), UiValue::Text("EUI".into())),
        ("widgets.count".into(), UiValue::Number(42.0)),
        ("widgets.dropdown".into(), UiValue::Text("尚未选择".into())),
        (
            "status.text".into(),
            UiValue::Text("就绪 · 控件由 widgets_demo.eui.xml 声明".into()),
        ),
    ])
}

fn build_runtime(
    size: Vec2,
    view_model: &BTreeMap<String, UiValue>,
) -> Result<(UiRuntime, BuildOutput), DeclarativeError> {
    let document = UiDocument::parse(WIDGETS_XML)?;
    let styles = StyleSheet::parse(WIDGETS_CSS)?;
    let mut output = document.build(&styles, &WidgetFactoryRegistry::new())?;
    let root_id = output
        .id("widgets-root")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "WidgetsExample".into(),
            message: "required id 'widgets-root' is missing".into(),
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

impl WidgetIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "WidgetsExample".into(),
                message: format!("required id '{name}' is missing"),
            })
        };

        Ok(Self {
            root: id("widgets-root")?,
            volume_slider: id("volume-slider")?,
            dark_switch: id("dark-switch")?,
            name_input: id("name-input")?,
            count_input: id("count-input")?,
            mode_segmented: id("mode-segmented")?,
            theme_dropdown: id("theme-dropdown")?,
            widget_tabs: id("widget-tabs")?,
            sidebar_menu: id("sidebar-menu")?,
            project_tree: id("project-tree")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declarative_widgets_build_all_supported_controls() {
        let demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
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
                .widget(demo.ids.volume_slider)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Slider>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.dark_switch)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Switch>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.name_input)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.count_input)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::InputNumber>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.mode_segmented)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::SegmentedControl>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.theme_dropdown)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Dropdown>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.widget_tabs)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::TabView>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.sidebar_menu)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Menu>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.project_tree)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::TreeView>()
                .is_some()
        );
    }

    #[test]
    fn declarative_widgets_produce_a_visible_first_frame() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        let mesh = demo.runtime.render(INITIAL_SIZE);
        assert!(
            !mesh.vertices.is_empty() || !mesh.glyphs.is_empty(),
            "declarative widgets example must render a visible first frame"
        );
    }

    #[test]
    fn reset_command_restores_default_bindings() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        demo.view_model
            .insert("widgets.volume".into(), UiValue::Number(80.0));
        demo.view_model
            .insert("widgets.dark".into(), UiValue::Bool(false));

        assert!(demo.execute("reset-widgets"));
        assert_eq!(
            demo.view_model.get("widgets.volume"),
            Some(&UiValue::Number(50.0))
        );
        assert_eq!(
            demo.view_model.get("widgets.dark"),
            Some(&UiValue::Bool(true))
        );
    }
}
