use std::collections::BTreeMap;

use eui::{
    BuildOutput, ButtonEvent, ColorPickerEvent, DatePickerEvent, DeclarativeError, DeclarativeUi,
    FontAtlas, Message, MessageConfig, MessageEvent, MessageKind, SelectEvent, TimePickerEvent,
    UiFrame, UiRuntime, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_winit::{EuiApplication, FrameOutput};
use math::{Color32, Vec2};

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
    time_picker: WidgetId,
    date_picker: WidgetId,
    target_select: WidgetId,
    accent_picker: WidgetId,
    mode_segmented: WidgetId,
    theme_dropdown: WidgetId,
    widget_tabs: WidgetId,
    sidebar_menu: WidgetId,
    project_tree: WidgetId,
    event_list: WidgetId,
    dynamic_badge: WidgetId,
    promo_ribbon: WidgetId,
    settings_collapse: WidgetId,
    feedback_message: WidgetId,
}

pub struct WidgetsDemo {
    declarative: DeclarativeUi,
    #[cfg_attr(not(test), allow(dead_code))]
    ids: WidgetIds,
}

impl WidgetsDemo {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let declarative = DeclarativeUi::new(
            WIDGETS_XML,
            WIDGETS_CSS,
            &WidgetFactoryRegistry::new(),
            default_view_model(),
            "widgets-root",
            "WidgetsExample",
            size,
            Color32::from_rgb(16, 20, 27),
            FontAtlas::from_bytes(include_bytes!("../../../../eui/assets/fonts/simsun.ttf")),
        )
        .expect("failed to build declarative EUI widgets example");
        let ids = WidgetIds::from_output(declarative.output())
            .expect("declarative widgets example is missing required ids");
        Self { declarative, ids }
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.declarative
            .view_model_mut()
            .insert("status.text".into(), UiValue::Text(message.into()));
    }

    fn feedback_message_mut(&mut self) -> Option<&mut Message> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.feedback_message)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Message>())
    }

    fn show_feedback_message(&mut self, message: impl Into<String>, kind: MessageKind) -> bool {
        let Some(message_widget) = self.feedback_message_mut() else {
            return false;
        };
        message_widget.open(MessageConfig::new(message, kind).closable(true));
        true
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            "reset-widgets" => {
                *self.declarative.view_model_mut() = default_view_model();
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
            "message-info" => {
                let changed = self.show_feedback_message(
                    "这是一条 Info 消息 · 点击右上角可关闭",
                    MessageKind::Info,
                );
                if changed {
                    self.set_status("已触发 Info 消息");
                }
                changed
            }
            "message-success" => {
                let changed = self.show_feedback_message(
                    "这是一条 Success 消息 · 操作已完成",
                    MessageKind::Success,
                );
                if changed {
                    self.set_status("已触发 Success 消息");
                }
                changed
            }
            "message-warning" => {
                let changed = self.show_feedback_message(
                    "这是一条 Warning 消息 · 请注意风险",
                    MessageKind::Warning,
                );
                if changed {
                    self.set_status("已触发 Warning 消息");
                }
                changed
            }
            "message-error" => {
                let changed = self
                    .show_feedback_message("这是一条 Error 消息 · 请检查输入", MessageKind::Error);
                if changed {
                    self.set_status("已触发 Error 消息");
                }
                changed
            }
            "message-loading" => {
                let Some(message) = self.feedback_message_mut() else {
                    return false;
                };
                message.open(
                    MessageConfig::new("蓝图资源编译中…", MessageKind::Loading)
                        .persistent()
                        .with_key("compile"),
                );
                self.set_status("已触发可更新的 Loading 消息");
                true
            }
            "message-update" => {
                let Some(message) = self.feedback_message_mut() else {
                    return false;
                };
                message.open(
                    MessageConfig::new("蓝图资源编译完成", MessageKind::Success)
                        .with_key("compile"),
                );
                self.set_status("已按 key 更新 Loading → Success");
                true
            }
            "message-destroy" => {
                let Some(message) = self.feedback_message_mut() else {
                    return false;
                };
                message.destroy(None);
                self.set_status("已关闭全部 Message");
                true
            }
            other => {
                self.set_status(format!("收到声明式命令：{other}"));
                true
            }
        }
    }
}

impl EuiApplication for WidgetsDemo {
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

        for (_widget, event) in &frame.menu_events {
            if let Some(key) = &event.clicked {
                self.set_status(format!("菜单点击：{key}"));
                changed = true;
            }
        }

        for (_widget, event) in &frame.dropdown_events {
            if let Some(key) = &event.menu.clicked {
                self.declarative
                    .view_model_mut()
                    .insert("widgets.dropdown".into(), UiValue::Text(key.clone()));
                self.set_status(format!("下拉选择：{key}"));
                changed = true;
            }
        }

        for (_widget, event) in &frame.time_picker_events {
            match event {
                TimePickerEvent::Opened => {
                    self.set_status("时间面板已打开");
                    changed = true;
                }
                TimePickerEvent::Changed(value) => {
                    self.set_status(format!(
                        "时间选择：{:02}:{:02}:{:02}",
                        value.hour(),
                        value.minute(),
                        value.second()
                    ));
                    changed = true;
                }
                TimePickerEvent::Cleared => {
                    self.set_status("时间已清除");
                    changed = true;
                }
                _ => {}
            }
        }

        for (_widget, event) in &frame.date_picker_events {
            match event {
                DatePickerEvent::Opened => {
                    self.set_status("日期面板已打开");
                    changed = true;
                }
                DatePickerEvent::Changed(value) => {
                    self.set_status(format!(
                        "日期选择：{:04}-{:02}-{:02}",
                        value.year(),
                        value.month(),
                        value.day()
                    ));
                    changed = true;
                }
                DatePickerEvent::Cleared => {
                    self.set_status("日期已清除");
                    changed = true;
                }
                _ => {}
            }
        }

        for (_widget, event) in &frame.select_events {
            match event {
                SelectEvent::Opened => self.set_status("Select 已打开，可直接输入筛选"),
                SelectEvent::Changed(index) => {
                    self.set_status(format!("Select 已选择第 {} 项", index + 1))
                }
                SelectEvent::Cleared => self.set_status("Select 已清除"),
                SelectEvent::None | SelectEvent::Closed => continue,
            }
            changed = true;
        }

        for (_widget, event) in &frame.color_picker_events {
            match event {
                ColorPickerEvent::Opened => self.set_status("ColorPicker 面板已打开"),
                ColorPickerEvent::Changed { color, .. } | ColorPickerEvent::Completed(color) => {
                    let [r, g, b, a] = color.to_rgba();
                    self.set_status(format!("颜色：#{r:02X}{g:02X}{b:02X}{a:02X}"));
                }
                ColorPickerEvent::Cleared => self.set_status("颜色已清除"),
                ColorPickerEvent::None | ColorPickerEvent::Closed => continue,
            }
            changed = true;
        }

        for (_widget, event) in &frame.tree_events {
            if event.selected.is_some() || event.toggled.is_some() {
                self.set_status("树形节点已更新");
                changed = true;
            }
        }

        for (_widget, event) in &frame.list_events {
            if event.selection_changed {
                self.set_status("列表选择已更新");
                changed = true;
            }
        }

        for (_widget, event) in &frame.message_events {
            match event {
                MessageEvent::Closed { reason, .. } => {
                    self.set_status(format!("Message 已关闭 · {reason:?}"));
                    changed = true;
                }
                MessageEvent::Clicked { .. } => {
                    self.set_status("Message 已点击");
                    changed = true;
                }
                MessageEvent::None | MessageEvent::Opened { .. } => {}
            }
        }

        for (_widget, event) in &frame.collapse_events {
            let state = if event.expanded { "展开" } else { "收起" };
            self.set_status(format!("Collapse {}：{}", state, event.key));
            changed = true;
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
        ("widgets.volume".into(), UiValue::Number(50.0)),
        ("widgets.dark".into(), UiValue::Bool(true)),
        ("widgets.mode".into(), UiValue::Number(0.0)),
        ("widgets.name".into(), UiValue::Text("EUI".into())),
        ("widgets.count".into(), UiValue::Number(42.0)),
        ("widgets.time".into(), UiValue::Text("13:30:56".into())),
        ("widgets.date".into(), UiValue::Text("2026-08-15".into())),
        ("widgets.target".into(), UiValue::Text("web".into())),
        ("widgets.accent".into(), UiValue::Text("#3FB2FF".into())),
        ("widgets.dropdown".into(), UiValue::Text("尚未选择".into())),
        (
            "status.text".into(),
            UiValue::Text("就绪 · 控件由 widgets_demo.eui.xml 声明".into()),
        ),
    ])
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
            time_picker: id("time-picker")?,
            date_picker: id("date-picker")?,
            target_select: id("target-select")?,
            accent_picker: id("accent-picker")?,
            mode_segmented: id("mode-segmented")?,
            theme_dropdown: id("theme-dropdown")?,
            widget_tabs: id("widget-tabs")?,
            sidebar_menu: id("sidebar-menu")?,
            project_tree: id("project-tree")?,
            event_list: id("event-list")?,
            dynamic_badge: id("dynamic-badge")?,
            promo_ribbon: id("promo-ribbon")?,
            settings_collapse: id("settings-collapse")?,
            feedback_message: id("feedback-message")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Widget;

    #[test]
    fn declarative_widgets_build_all_supported_controls() {
        let demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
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
                .widget(demo.ids.time_picker)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::TimePicker>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.date_picker)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::DatePicker>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.target_select)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Select>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.accent_picker)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .is_some()
        );
        assert_eq!(
            scene
                .widget(demo.ids.target_select)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .value(),
            Some("web")
        );
        assert_eq!(
            scene
                .widget(demo.ids.accent_picker)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::ColorPicker>()
                .unwrap()
                .value(),
            Some(Color32::from_rgb(0x3f, 0xb2, 0xff))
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
        assert!(
            scene
                .widget(demo.ids.event_list)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::ListView>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.dynamic_badge)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Badge>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.promo_ribbon)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::BadgeRibbon>()
                .is_some()
        );
        assert!(
            scene
                .widget(demo.ids.feedback_message)
                .unwrap()
                .as_any()
                .downcast_ref::<eui::Message>()
                .is_some()
        );
    }

    #[test]
    fn declarative_widgets_produce_a_visible_first_frame() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        let mesh = demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(
            !mesh.vertices.is_empty() || !mesh.glyphs.is_empty(),
            "declarative widgets example must render a visible first frame"
        );
    }

    #[test]
    fn time_picker_layout_is_inside_input_row() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let picker = demo
            .declarative
            .runtime()
            .scene()
            .widget(demo.ids.time_picker)
            .and_then(|widget| widget.as_any().downcast_ref::<eui::TimePicker>())
            .unwrap();
        assert!(picker.bounds().width() > 0.0);
        assert!(picker.bounds().height() > 0.0);
    }

    #[test]
    fn date_picker_layout_is_inside_input_row() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        let picker = demo
            .declarative
            .runtime()
            .scene()
            .widget(demo.ids.date_picker)
            .and_then(|widget| widget.as_any().downcast_ref::<eui::DatePicker>())
            .unwrap();
        assert!(picker.bounds().width() > 0.0);
        assert!(picker.bounds().height() > 0.0);
    }

    #[test]
    fn badge_tab_with_ribbons_produces_visible_geometry() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        let badge_tab = {
            let tabs = demo
                .declarative
                .runtime()
                .scene()
                .widget(demo.ids.widget_tabs)
                .and_then(|widget| widget.as_any().downcast_ref::<eui::TabView>())
                .unwrap();
            tabs.pages()[3].id()
        };
        demo.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(demo.ids.widget_tabs)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<eui::TabView>())
            .unwrap()
            .set_active(badge_tab);

        let mesh = demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.glyphs.is_empty());
    }

    #[test]
    fn collapse_tab_builds_container_items_and_active_keys() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        let collapse_tab = {
            let tabs = demo
                .declarative
                .runtime()
                .scene()
                .widget(demo.ids.widget_tabs)
                .and_then(|widget| widget.as_any().downcast_ref::<eui::TabView>())
                .unwrap();
            tabs.pages()[4].id()
        };
        demo.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(demo.ids.widget_tabs)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<eui::TabView>())
            .unwrap()
            .set_active(collapse_tab);

        let collapse = demo
            .declarative
            .runtime()
            .scene()
            .widget(demo.ids.settings_collapse)
            .and_then(|widget| widget.as_any().downcast_ref::<eui::Collapse>())
            .unwrap();
        assert_eq!(collapse.items().len(), 3);
        assert_eq!(collapse.active_keys(), vec!["general", "advanced"]);
        assert!(collapse.item("general").unwrap().svg_icon().is_some());
        assert_eq!(
            collapse.item("advanced").unwrap().icon_mode(),
            eui::CollapseIconMode::Stroke { width: 1.5 }
        );
        assert_eq!(
            collapse.item("advanced").unwrap().trigger(),
            eui::CollapseTrigger::Icon
        );
        assert_eq!(
            collapse.item("disabled").unwrap().trigger(),
            eui::CollapseTrigger::Disabled
        );
    }

    #[test]
    fn reset_command_restores_default_bindings() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        demo.declarative
            .view_model_mut()
            .insert("widgets.volume".into(), UiValue::Number(80.0));
        demo.declarative
            .view_model_mut()
            .insert("widgets.dark".into(), UiValue::Bool(false));

        assert!(demo.execute("reset-widgets"));
        assert_eq!(
            demo.declarative.view_model().get("widgets.volume"),
            Some(&UiValue::Number(50.0))
        );
        assert_eq!(
            demo.declarative.view_model().get("widgets.dark"),
            Some(&UiValue::Bool(true))
        );
    }

    #[test]
    fn keyed_loading_message_updates_in_place() {
        let mut demo = WidgetsDemo::new_with_size(INITIAL_SIZE);
        demo.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(demo.execute("message-loading"));
        assert!(demo.execute("message-update"));
        let message = demo
            .declarative
            .runtime()
            .scene()
            .widget(demo.ids.feedback_message)
            .and_then(|widget| widget.as_any().downcast_ref::<eui::Message>())
            .unwrap();
        assert_eq!(message.items().len(), 1);
        assert_eq!(message.items()[0].kind(), MessageKind::Success);
        assert_eq!(message.items()[0].content(), "蓝图资源编译完成");
    }
}
