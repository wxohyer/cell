use std::collections::BTreeMap;

use eui::{
    BuildOutput, ButtonEvent, DatePickerEvent, DeclarativeError, DeclarativeUi, FontAtlas, Message,
    MessageConfig, MessageEvent, MessageKind, TabView, TimePickerEvent, UiFrame, UiRuntime,
    UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ActiveStatGroups, StatOverlay, StatSnapshot};
use eui_winit::{EuiApplication, FrameOutput, HostFrameStats};
use math::{Color32, Vec2};

use crate::native::register_factories;

const SHOWCASE_XML: &str = include_str!("../ui/showcase.eui.xml");
const SHOWCASE_CSS: &str = include_str!("../ui/showcase.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1600.0, 1000.0);
const METRIC_REFRESH_MS: f64 = 250.0;

#[derive(Clone, Copy)]
struct ShowcaseIds {
    #[cfg_attr(not(test), allow(dead_code))]
    root: WidgetId,
    page_tabs: WidgetId,
    feedback_message: WidgetId,
    live_stat_overlay: WidgetId,
}

pub struct UiShowcase {
    declarative: DeclarativeUi,
    ids: ShowcaseIds,
    metric_elapsed_ms: f64,
    pending_model_sync: bool,
    last_search_query: String,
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

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.declarative.resize(size);
        self.declarative.runtime_mut().update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let bindings_changed = self.declarative.capture_bindings(&frame);
        let mut changed = bindings_changed || self.pending_model_sync;
        self.pending_model_sync = false;
        if bindings_changed {
            changed |= self.sync_search_route();
        }

        for (widget, event) in &frame.button_events {
            if matches!(event, ButtonEvent::Clicked)
                && let Some(command) = self.declarative.command_for(*widget).map(str::to_owned)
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
            page_tabs: id("page-tabs")?,
            feedback_message: id("feedback-message")?,
            live_stat_overlay: id("live-stat-overlay")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::SizeBox;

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
}
