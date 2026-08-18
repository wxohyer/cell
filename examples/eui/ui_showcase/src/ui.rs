use std::collections::BTreeMap;

use eui::{
    BuildOutput, Collapse, DatePickerEvent, DeclarativeError, DeclarativeUi, FontAtlas, Message,
    MessageConfig, MessageEvent, MessageKind, ModalEvent, PopconfirmEvent, PopoverEvent, TabView,
    TimePickerEvent, UiActionKind, UiFrame, UiRuntime, UiValue, WidgetFactoryRegistry, WidgetId,
    WrapBox,
};
use eui_components::{ActiveStatGroups, StatOverlay, StatSnapshot};
use eui_winit::{EuiApplication, FrameOutput, HostFrameStats};
use math::{Color32, Vec2};

use crate::native::{FeedbackOverlayStage, FloatingWindowStage, dynamic_chip, register_factories};

const SHOWCASE_XML: &str = include_str!("../ui/showcase.eui.xml");
const SHOWCASE_CSS: &str = include_str!("../ui/showcase.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1600.0, 1000.0);
const METRIC_REFRESH_MS: f64 = 250.0;

#[derive(Clone, Copy)]
struct ShowcaseIds {
    #[cfg_attr(not(test), allow(dead_code))]
    root: WidgetId,
    sidebar_navigation: WidgetId,
    page_tabs: WidgetId,
    feedback_message: WidgetId,
    feedback_overlay_stage: WidgetId,
    dynamic_wrap_preview: WidgetId,
    floating_window_stage: WidgetId,
    live_stat_overlay: WidgetId,
}

pub struct UiShowcase {
    declarative: DeclarativeUi,
    ids: ShowcaseIds,
    metric_elapsed_ms: f64,
    pending_model_sync: bool,
    last_search_query: String,
    layout_item_serial: usize,
    layout_compact_spacing: bool,
}

impl UiShowcase {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_factories(&mut factories);
        let declarative = DeclarativeUi::new(
            SHOWCASE_XML,
            SHOWCASE_CSS,
            &factories,
            default_view_model(),
            "showcase-root",
            "UiShowcase",
            size,
            Color32::from_rgb(15, 19, 24),
            FontAtlas::from_bytes(include_bytes!("../../../../eui/assets/fonts/simsun.ttf")),
        )
        .expect("failed to build Cell EUI Showcase");
        let ids = ShowcaseIds::from_output(declarative.output())
            .expect("showcase document is missing required ids");
        Self {
            declarative,
            ids,
            metric_elapsed_ms: 0.0,
            pending_model_sync: false,
            last_search_query: String::new(),
            layout_item_serial: 6,
            layout_compact_spacing: false,
        }
    }

    fn set_model_text(&mut self, path: &str, value: impl Into<String>) {
        self.declarative
            .view_model_mut()
            .insert(path.to_owned(), UiValue::Text(value.into()));
        self.pending_model_sync = true;
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.set_model_text("status.text", message);
    }

    fn navigate(&mut self, page: usize, label: &str) -> bool {
        let page_id = self
            .declarative
            .runtime()
            .scene()
            .widget(self.ids.page_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .and_then(|tabs| tabs.pages().get(page))
            .map(|page| page.id());
        let Some(page_id) = page_id else {
            return false;
        };
        let Some(tabs) = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.page_tabs)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<TabView>())
        else {
            return false;
        };
        tabs.set_active(page_id);
        let sidebar_group = match page {
            0 | 1 => Some("library"),
            2..=7 => Some("components"),
            8 => Some("composites"),
            _ => None,
        };
        if let Some(collapse) = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.sidebar_navigation)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Collapse>())
        {
            collapse.set_active_keys(sidebar_group);
        }
        self.set_status(format!("已打开 {label} · Desktop / Dark / Compact"));
        true
    }

    fn sync_search_route(&mut self) -> bool {
        let query = self
            .declarative
            .view_model()
            .get("filters.query")
            .and_then(|value| match value {
                UiValue::Text(value) => Some(value.trim().to_lowercase()),
                UiValue::Number(_) | UiValue::Bool(_) => None,
            })
            .unwrap_or_default();
        if query == self.last_search_query {
            return false;
        }
        self.last_search_query.clone_from(&query);
        if query.is_empty() {
            self.set_status("搜索已清除 · Overview 保持当前页面");
            return true;
        }

        if let Some((page, label)) = search_route(&query) {
            self.navigate(page, label)
        } else {
            self.set_status(format!("未找到组件 · {query}"));
            true
        }
    }

    fn feedback_message_mut(&mut self) -> Option<&mut Message> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.feedback_message)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Message>())
    }

    fn show_message(&mut self, text: &str, kind: MessageKind) -> bool {
        let Some(messages) = self.feedback_message_mut() else {
            return false;
        };
        messages.open(MessageConfig::new(text, kind).closable(true));
        true
    }

    fn feedback_overlay_stage_mut(&mut self) -> Option<&mut FeedbackOverlayStage> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.feedback_overlay_stage)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<FeedbackOverlayStage>())
    }

    fn dynamic_wrap_preview_mut(&mut self) -> Option<&mut WrapBox> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.dynamic_wrap_preview)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<WrapBox>())
    }

    fn floating_window_stage_mut(&mut self) -> Option<&mut FloatingWindowStage> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.floating_window_stage)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<FloatingWindowStage>())
    }

    fn publish_layout_item_count(&mut self, count: usize) {
        self.set_model_text("layout.item-count", format!("{count} items"));
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            "nav-overview" => self.navigate(0, "Overview"),
            "nav-foundations" => self.navigate(1, "Foundations"),
            "nav-general" => self.navigate(2, "General"),
            "nav-navigation" => self.navigate(3, "Navigation"),
            "nav-data-entry" => self.navigate(4, "Data Entry"),
            "nav-data-display" => self.navigate(5, "Data Display"),
            "nav-feedback" => self.navigate(6, "Feedback & Overlay"),
            "nav-layout" => self.navigate(7, "Layout & Container"),
            "nav-composites" => self.navigate(8, "eui_components"),
            "nav-diagnostics" => self.navigate(9, "Diagnostics"),
            "button-primary" => {
                self.set_status("Button::Clicked · General / Primary");
                true
            }
            "message-info" => {
                let changed = self.show_message("Info · 组件信息已更新", MessageKind::Info);
                self.set_status("Message::Info 已触发");
                changed
            }
            "message-success" => {
                let changed = self.show_message("Success · 自动化检查通过", MessageKind::Success);
                self.set_status("Message::Success 已触发");
                changed
            }
            "message-warning" => {
                let changed =
                    self.show_message("Warning · Web 视觉验收待完成", MessageKind::Warning);
                self.set_status("Message::Warning 已触发");
                changed
            }
            "message-error" => {
                let changed = self.show_message("Error · 示例错误状态", MessageKind::Error);
                self.set_status("Message::Error 已触发");
                changed
            }
            "feedback-open-popover" => {
                let changed = self.feedback_overlay_stage_mut().is_some_and(|stage| {
                    stage.show_popover();
                    true
                });
                self.set_status("Popover::Opened · 点击浮层外关闭");
                changed
            }
            "feedback-open-popconfirm" => {
                let changed = self.feedback_overlay_stage_mut().is_some_and(|stage| {
                    stage.show_popconfirm();
                    true
                });
                self.set_status("Popconfirm::Opened · 请选择确认或取消");
                changed
            }
            "feedback-open-modal" => {
                let changed = self.feedback_overlay_stage_mut().is_some_and(|stage| {
                    stage.show_modal();
                    true
                });
                self.set_status("Modal::Opened · 背景交互已屏蔽");
                changed
            }
            "layout-add-item" => {
                self.layout_item_serial += 1;
                let serial = self.layout_item_serial;
                let count = self.dynamic_wrap_preview_mut().map(|wrap| {
                    wrap.push(dynamic_chip(serial));
                    wrap.children().len()
                });
                if let Some(count) = count {
                    self.publish_layout_item_count(count);
                    self.set_status(format!("WrapBox::Added · Item {serial:02}"));
                    true
                } else {
                    false
                }
            }
            "layout-remove-item" => {
                let count = self.dynamic_wrap_preview_mut().and_then(|wrap| {
                    wrap.pop()?;
                    Some(wrap.children().len())
                });
                if let Some(count) = count {
                    self.publish_layout_item_count(count);
                    self.set_status("WrapBox::Removed · 已重新流式布局");
                    true
                } else {
                    self.set_status("WrapBox 已为空 · 没有可删除的子项");
                    true
                }
            }
            "layout-toggle-spacing" => {
                self.layout_compact_spacing = !self.layout_compact_spacing;
                let compact = self.layout_compact_spacing;
                let changed = self.dynamic_wrap_preview_mut().is_some_and(|wrap| {
                    wrap.set_spacing(Vec2::splat(if compact { 4.0 } else { 14.0 }));
                    true
                });
                self.set_status(if compact {
                    "WrapBox::Spacing · Compact 4 px"
                } else {
                    "WrapBox::Spacing · Comfortable 14 px"
                });
                changed
            }
            "layout-reset-items" => {
                let changed = self.dynamic_wrap_preview_mut().is_some_and(|wrap| {
                    wrap.clear();
                    for index in 1..=6 {
                        wrap.push(dynamic_chip(index));
                    }
                    wrap.set_spacing(Vec2::splat(8.0));
                    true
                });
                self.layout_item_serial = 6;
                self.layout_compact_spacing = false;
                self.publish_layout_item_count(6);
                self.set_status("WrapBox::Reset · 6 items / 8 px spacing");
                changed
            }
            "layout-open-window" => {
                let changed = self.floating_window_stage_mut().is_some_and(|stage| {
                    stage.open_window();
                    true
                });
                self.set_status("Window::Opened · 可拖动、缩放、折叠和关闭");
                changed
            }
            _ => false,
        }
    }

    fn publish_host_metrics(&mut self, stats: HostFrameStats) {
        let frame_interval_ms = stats.frame_interval_ms.max(0.0);
        let fps = if frame_interval_ms > 0.0 {
            1_000.0 / frame_interval_ms
        } else {
            0.0
        };
        self.set_model_text(
            "metrics.draw-calls",
            format!("{} submitted", stats.ui.draw_calls),
        );
        self.set_model_text(
            "metrics.meshes",
            format!("{} ranges", stats.ui.primitive_ranges),
        );
        self.set_model_text(
            "metrics.frame",
            format!("{fps:.1} FPS · {:.2} ms CPU", stats.cpu_frame_ms),
        );

        if let Some(overlay) = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .widget_mut(self.ids.live_stat_overlay)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<StatOverlay>())
        {
            overlay.set_stats(
                ActiveStatGroups {
                    fps: true,
                    drawcalls: true,
                },
                StatSnapshot {
                    fps,
                    frame_interval_ms,
                    cpu_frame_ms: stats.cpu_frame_ms,
                    ui_draw_calls: stats.ui.draw_calls,
                    ui_vertices: stats.ui.vertices,
                    ui_indices: stats.ui.indices,
                    ui_primitive_ranges: stats.ui.primitive_ranges,
                    ui_submitted_triangles: stats.ui.submitted_triangles,
                },
            );
        }
    }
}

impl Default for UiShowcase {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for UiShowcase {
    fn init() -> Self {
        let mut showcase = Self::new();
        if let Ok(page) = std::env::var("UI_SHOWCASE_PAGE") {
            let route = match page.trim().to_ascii_lowercase().as_str() {
                "overview" => Some((0, "Overview")),
                "foundations" => Some((1, "Foundations")),
                "general" => Some((2, "General")),
                "navigation" => Some((3, "Navigation")),
                "data-entry" => Some((4, "Data Entry")),
                "data-display" => Some((5, "Data Display")),
                "feedback" => Some((6, "Feedback & Overlay")),
                "layout" => Some((7, "Layout & Container")),
                "composites" => Some((8, "eui_components")),
                "diagnostics" => Some((9, "Diagnostics")),
                _ => None,
            };
            if let Some((index, label)) = route {
                showcase.navigate(index, label);
            }
        }
        showcase
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn needs_continuous_redraw(&self) -> bool {
        true
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        if stats.frame_interval_ms.is_finite() && stats.frame_interval_ms > 0.0 {
            self.metric_elapsed_ms += stats.frame_interval_ms;
        }
        if self.metric_elapsed_ms >= METRIC_REFRESH_MS {
            self.metric_elapsed_ms %= METRIC_REFRESH_MS;
            self.publish_host_metrics(stats);
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.declarative.resize(size);
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let bindings_changed = self.declarative.capture_bindings(&frame);
        let mut changed = bindings_changed || self.pending_model_sync;
        self.pending_model_sync = false;
        if bindings_changed {
            changed |= self.sync_search_route();
        }

        for action in &frame.actions {
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                changed |= self.execute(&command);
            }
        }

        for (_, event) in &frame.menu_events {
            if let Some(key) = &event.clicked {
                self.set_status(format!("Menu::Clicked · {key}"));
                changed = true;
            }
        }
        for (_, event) in &frame.dropdown_events {
            if let Some(key) = &event.menu.clicked {
                self.set_status(format!("Dropdown::Selected · {key}"));
                changed = true;
            }
        }
        for (_, event) in &frame.time_picker_events {
            if let TimePickerEvent::Changed(value) = event {
                self.set_status(format!(
                    "TimePicker::Changed · {:02}:{:02}:{:02}",
                    value.hour(),
                    value.minute(),
                    value.second()
                ));
                changed = true;
            }
        }
        for (_, event) in &frame.date_picker_events {
            if let DatePickerEvent::Changed(value) = event {
                self.set_status(format!(
                    "DatePicker::Changed · {:04}-{:02}-{:02}",
                    value.year(),
                    value.month(),
                    value.day()
                ));
                changed = true;
            }
        }
        for (_, event) in &frame.message_events {
            match event {
                MessageEvent::Clicked { .. } => {
                    self.set_status("Message::Clicked");
                    changed = true;
                }
                MessageEvent::Closed { reason, .. } => {
                    self.set_status(format!("Message::Closed · {reason:?}"));
                    changed = true;
                }
                MessageEvent::None | MessageEvent::Opened { .. } => {}
            }
        }
        for (_, event) in &frame.popover_events {
            if matches!(event, PopoverEvent::Closed) {
                self.set_status("Popover::Closed");
                changed = true;
            }
        }
        for (_, event) in &frame.popconfirm_events {
            let status = match event {
                PopconfirmEvent::Confirmed => Some("Popconfirm::Confirmed"),
                PopconfirmEvent::Cancelled => Some("Popconfirm::Cancelled"),
                PopconfirmEvent::Closed => Some("Popconfirm::Closed"),
                PopconfirmEvent::None | PopconfirmEvent::Opened => None,
            };
            if let Some(status) = status {
                self.set_status(status);
                changed = true;
            }
        }
        for (_, event) in &frame.modal_events {
            if matches!(event, ModalEvent::Dismissed) {
                self.set_status("Modal::Dismissed · 背景交互恢复");
                changed = true;
            }
        }
        for (_, event) in &frame.window_events {
            if event.closed {
                self.set_status("Window::Closed · 点击按钮可再次打开");
                changed = true;
            } else if let Some(collapsed) = event.collapsed {
                self.set_status(if collapsed {
                    "Window::Collapsed"
                } else {
                    "Window::Expanded"
                });
                changed = true;
            }
        }

        changed |= self.pending_model_sync;
        self.pending_model_sync = false;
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

fn search_route(query: &str) -> Option<(usize, &'static str)> {
    const ROUTES: &[(usize, &str, &[&str])] = &[
        (
            1,
            "Foundations",
            &[
                "foundation",
                "token",
                "typography",
                "spacing",
                "radius",
                "基础",
            ],
        ),
        (
            2,
            "General",
            &[
                "general", "button", "icon", "text", "label", "image", "divider", "通用",
            ],
        ),
        (
            3,
            "Navigation",
            &[
                "navigation",
                "menu",
                "dropdown",
                "tab",
                "segmented",
                "contextmenu",
                "导航",
            ],
        ),
        (
            4,
            "Data Entry",
            &[
                "data entry",
                "input",
                "picker",
                "switch",
                "slider",
                "checkbox",
                "radio",
                "select",
                "color",
                "录入",
            ],
        ),
        (
            5,
            "Data Display",
            &[
                "data display",
                "badge",
                "list",
                "tree",
                "inspector",
                "details",
                "collapse",
                "progress",
                "展示",
            ],
        ),
        (
            6,
            "Feedback & Overlay",
            &[
                "feedback",
                "overlay",
                "message",
                "modal",
                "popover",
                "popconfirm",
                "反馈",
                "浮层",
            ],
        ),
        (
            7,
            "Layout & Container",
            &[
                "layout",
                "container",
                "canvas",
                "dock",
                "grid",
                "hbox",
                "vbox",
                "panel",
                "sizebox",
                "retainer",
                "wrap",
                "scroll",
                "window",
                "布局",
                "容器",
            ],
        ),
        (
            8,
            "eui_components",
            &[
                "composite",
                "eui_components",
                "logview",
                "statoverlay",
                "workspace",
                "shell",
                "组合",
            ],
        ),
        (
            9,
            "Diagnostics",
            &["diagnostic", "metrics", "acceptance", "诊断", "验收"],
        ),
    ];
    ROUTES.iter().find_map(|(page, label, terms)| {
        terms
            .iter()
            .any(|term| query.contains(term))
            .then_some((*page, *label))
    })
}

fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("filters.query".into(), UiValue::Text(String::new())),
        ("demo.name".into(), UiValue::Text("Print String".into())),
        ("demo.count".into(), UiValue::Number(42.0)),
        ("demo.time".into(), UiValue::Text("13:30:56".into())),
        ("demo.date".into(), UiValue::Text("2026-08-18".into())),
        ("demo.enabled".into(), UiValue::Bool(true)),
        ("demo.progress".into(), UiValue::Number(62.0)),
        ("layout.item-count".into(), UiValue::Text("6 items".into())),
        (
            "metrics.draw-calls".into(),
            UiValue::Text("waiting for host".into()),
        ),
        (
            "metrics.meshes".into(),
            UiValue::Text("waiting for host".into()),
        ),
        (
            "metrics.frame".into(),
            UiValue::Text("waiting for host".into()),
        ),
        (
            "status.text".into(),
            UiValue::Text("Design implementation · waiting for desktop visual review".into()),
        ),
    ])
}

impl ShowcaseIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "UiShowcase".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            root: id("showcase-root")?,
            sidebar_navigation: id("sidebar-navigation")?,
            page_tabs: id("page-tabs")?,
            feedback_message: id("feedback-message")?,
            feedback_overlay_stage: id("feedback-overlay-stage")?,
            dynamic_wrap_preview: id("dynamic-wrap-preview")?,
            floating_window_stage: id("floating-window-stage")?,
            live_stat_overlay: id("live-stat-overlay")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{SizeBox, WrapBox};

    #[test]
    fn showcase_builds_all_product_pages_and_native_factories() {
        let showcase = UiShowcase::new_with_size(INITIAL_SIZE);
        let scene = showcase.declarative.runtime().scene();
        assert!(
            scene
                .widget(showcase.ids.root)
                .unwrap()
                .as_any()
                .downcast_ref::<SizeBox>()
                .is_some()
        );
        let tabs = scene
            .widget(showcase.ids.page_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .unwrap();
        assert_eq!(tabs.pages().len(), 10);
        assert!(
            scene
                .widget(showcase.ids.live_stat_overlay)
                .unwrap()
                .as_any()
                .downcast_ref::<StatOverlay>()
                .is_some()
        );
        assert!(
            scene
                .widget(showcase.ids.feedback_overlay_stage)
                .unwrap()
                .as_any()
                .downcast_ref::<FeedbackOverlayStage>()
                .is_some()
        );
        assert!(
            scene
                .widget(showcase.ids.dynamic_wrap_preview)
                .unwrap()
                .as_any()
                .downcast_ref::<WrapBox>()
                .is_some()
        );
    }

    #[test]
    fn showcase_routes_sidebar_commands_to_hidden_pages() {
        let mut showcase = UiShowcase::new_with_size(INITIAL_SIZE);
        assert!(showcase.execute("nav-composites"));
        let tabs = showcase
            .declarative
            .runtime()
            .scene()
            .widget(showcase.ids.page_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .unwrap();
        assert_eq!(tabs.active(), Some(tabs.pages()[8].id()));
        let collapse = showcase
            .declarative
            .runtime()
            .scene()
            .widget(showcase.ids.sidebar_navigation)
            .and_then(|widget| widget.as_any().downcast_ref::<Collapse>())
            .unwrap();
        assert!(collapse.accordion());
        assert_eq!(collapse.active_keys(), vec!["composites"]);
    }

    #[test]
    fn showcase_search_routes_component_names_and_reports_unknown_queries() {
        let mut showcase = UiShowcase::new_with_size(INITIAL_SIZE);
        showcase.set_model_text("filters.query", "ColorPicker");
        assert!(showcase.sync_search_route());
        let tabs = showcase
            .declarative
            .runtime()
            .scene()
            .widget(showcase.ids.page_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .unwrap();
        assert_eq!(tabs.active(), Some(tabs.pages()[4].id()));

        showcase.set_model_text("filters.query", "不存在的组件");
        assert!(showcase.sync_search_route());
        assert_eq!(
            showcase.declarative.view_model().get("status.text"),
            Some(&UiValue::Text("未找到组件 · 不存在的组件".into()))
        );
    }

    #[test]
    fn showcase_produces_visible_first_frame() {
        let mut showcase = UiShowcase::new_with_size(INITIAL_SIZE);
        let mesh = showcase.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn host_metrics_are_published_from_real_observer_values() {
        let mut showcase = UiShowcase::new_with_size(INITIAL_SIZE);
        let mut stats = HostFrameStats {
            frame_interval_ms: 250.0,
            cpu_frame_ms: 2.5,
            ..HostFrameStats::default()
        };
        stats.ui.draw_calls = 3;
        stats.ui.primitive_ranges = 18;
        showcase.observe_host_frame(stats);
        assert_eq!(
            showcase.declarative.view_model().get("metrics.draw-calls"),
            Some(&UiValue::Text("3 submitted".into()))
        );
        assert_eq!(
            showcase.declarative.view_model().get("metrics.meshes"),
            Some(&UiValue::Text("18 ranges".into()))
        );
    }

    #[test]
    fn showcase_commands_open_overlays_and_reflow_dynamic_container() {
        let mut showcase = UiShowcase::new_with_size(INITIAL_SIZE);

        assert!(showcase.execute("feedback-open-popover"));
        assert!(
            showcase
                .declarative
                .runtime()
                .scene()
                .widget(showcase.ids.feedback_overlay_stage)
                .and_then(|widget| widget.as_any().downcast_ref::<FeedbackOverlayStage>())
                .unwrap()
                .popover_visible()
        );

        assert!(showcase.execute("layout-add-item"));
        let child_count = showcase
            .declarative
            .runtime()
            .scene()
            .widget(showcase.ids.dynamic_wrap_preview)
            .and_then(|widget| widget.as_any().downcast_ref::<WrapBox>())
            .unwrap()
            .children()
            .len();
        assert_eq!(child_count, 7);
        assert_eq!(
            showcase.declarative.view_model().get("layout.item-count"),
            Some(&UiValue::Text("7 items".into()))
        );

        assert!(showcase.execute("layout-remove-item"));
        assert!(showcase.execute("layout-open-window"));
        assert!(
            showcase
                .declarative
                .runtime()
                .scene()
                .widget(showcase.ids.floating_window_stage)
                .and_then(|widget| widget.as_any().downcast_ref::<FloatingWindowStage>())
                .unwrap()
                .window_is_open()
        );
    }
}
