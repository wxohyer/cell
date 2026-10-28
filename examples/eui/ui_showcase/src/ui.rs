use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use cell_console::{ConsoleLineKind, ConsoleSession};
use cell_core::control::{ControlService, Permission, Principal};
use eui::{
    BuildOutput, Collapse, DeclarativeError, DeclarativeImageResource, DeclarativeUi,
    DeclarativeUiResources, Drawer, DrawerPlacement, Dropdown, FontAtlas, FontRequest, Message,
    MessageConfig, MessageKind, SegmentedControl, TabView, ThemeDefinition, ThemeDensity,
    ThemeMode, UiActionKind, UiActionValue, UiFrame, UiRuntime, UiTextureAtlas, UiValue,
    WidgetFactoryRegistry, WidgetId, WrapBox,
};
use eui_components::{
    ActiveStatGroups, CommandSuggestion, ConsoleDrawer, ConsoleDrawerIds, LogEntry, LogKind,
    StatOverlay, StatSnapshot,
};
use eui_control::{FramePolicy, UiFrameControl};
use eui_winit::{EuiApplication, FrameOutput, HostFrameStats};
use input::{InputConfig, InputFrame};
use math::Vec2;

use crate::native::{
    FeedbackOverlayStage, FloatingWindowStage, NavigationContextPreview, dynamic_chip,
    register_factories,
};

const SHOWCASE_XML: &str = include_str!("../ui/showcase.eui.xml");
const SHOWCASE_CSS: &str = include_str!("../ui/showcase.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1600.0, 1000.0);
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "performance_walkthrough.rs"]
mod performance_walkthrough;
const METRIC_REFRESH_MS: f64 = 250.0;
#[cfg(not(target_arch = "wasm32"))]
const PLATFORM_LABEL: &str = "Desktop";
#[cfg(target_arch = "wasm32")]
const PLATFORM_LABEL: &str = "Web";
#[cfg(not(target_arch = "wasm32"))]
const PLATFORM_TARGET: &str = "ui_showcase · desktop";
#[cfg(target_arch = "wasm32")]
const PLATFORM_TARGET: &str = "ui_showcase · web";
#[cfg(not(target_arch = "wasm32"))]
const WEB_STATE: &str = "PENDING";
#[cfg(target_arch = "wasm32")]
const WEB_STATE: &str = "LIVE";
#[cfg(not(target_arch = "wasm32"))]
const WEB_RUNTIME_CAPTION: &str = "TODO · not implied by desktop";
#[cfg(target_arch = "wasm32")]
const WEB_RUNTIME_CAPTION: &str = "RUNNING · served browser interaction";

#[derive(Clone, Copy)]
struct ShowcaseIds {
    icon_lab: WidgetId,
    vector_lab: WidgetId,
    #[cfg_attr(not(test), allow(dead_code))]
    root: WidgetId,
    theme_selector: WidgetId,
    navigation_native: WidgetId,
    density_dropdown: WidgetId,
    platform_dropdown: WidgetId,
    sidebar_navigation: WidgetId,
    page_tabs: WidgetId,
    feedback_message: WidgetId,
    feedback_overlay_stage: WidgetId,
    showcase_drawer: WidgetId,
    dynamic_wrap_preview: WidgetId,
    floating_window_stage: WidgetId,
    live_stat_overlay: WidgetId,
    console_drawer: WidgetId,
}

pub struct UiShowcase {
    border_beam_demo: crate::border_beam_demo::BorderBeamDemo,
    button_demo: crate::button_demo::ButtonDemo,
    segmented_demo: crate::segmented_demo::SegmentedDemo,
    splitter_demo: crate::splitter_demo::SplitterDemo,
    switch_demo: crate::switch_demo::SwitchDemo,
    progress_demo: ProgressDemo,
    text_input_demo: crate::text_input_demo::TextInputDemo,
    time_picker_demo: crate::time_picker_demo::TimePickerDemo,
    icon_clipboard: Option<String>,
    last_icon_dpr: f32,
    last_vector_gpu: [u64; 6],
    declarative: DeclarativeUi,
    ids: ShowcaseIds,
    metric_elapsed_ms: f64,
    metric_cpu_total_ms: f64,
    metric_sample_count: u32,
    pending_model_sync: bool,
    last_search_query: String,
    layout_item_serial: usize,
    layout_compact_spacing: bool,
    last_viewport: Option<(u32, u32)>,
    last_layout_size: Option<Vec2>,
    control: ControlService,
    console_session: ConsoleSession,
    console_principal: Principal,
    console_ids: ConsoleDrawerIds,
    console_restore_focus: Option<WidgetId>,
    frame_control: UiFrameControl,
    theme_mode: ThemeMode,
    density: ThemeDensity,
}

impl UiShowcase {
    pub fn new() -> Self {
        Self::build()
    }

    /// Runs the complete retained Showcase tree without a platform host.
    ///
    /// This entry point intentionally lives with the application so Criterion,
    /// tests, and future performance tooling all measure the same product tree.
    #[doc(hidden)]
    pub fn benchmark_frame(&mut self, delta_seconds: f32) -> UiFrame {
        self.declarative.runtime_mut().advance_time(delta_seconds);
        self.declarative.runtime_mut().update(INITIAL_SIZE)
    }

    /// Starts the real Showcase Drawer transition used by the animation benchmark.
    #[doc(hidden)]
    pub fn benchmark_set_drawer_open(&mut self, open: bool) {
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.showcase_drawer,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Drawer>()
                    .expect("showcase-drawer must remain a Drawer")
                    .set_open(open);
            },
        );
    }

    fn build() -> Self {
        Self::build_with_appearance(ThemeMode::Dark, ThemeDensity::Compact)
    }

    fn build_with_appearance(theme_mode: ThemeMode, density: ThemeDensity) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_factories(&mut factories).expect("showcase factories must have unique valid tags");
        let mut registry = cell_icons::IconRegistry::default();
        registry
            .register_pack(cell_icons::builtin::pack().expect("embedded Cell icon manifest"))
            .expect("validated Cell icon package");
        registry
            .register_pack(cell_icons::fixtures::pack().expect("embedded test icon manifest"))
            .expect("validated icon fixtures");
        let icons = eui::IconResourceContext::shared(registry);
        let factory_icons = icons.clone();
        factories
            .register("IconLab", move |_, _| {
                Ok(Box::new(crate::icon_lab::IconLab::new(
                    factory_icons.clone(),
                )))
            })
            .expect("icon lab factory");
        factories
            .register("VectorLab", |_, _| {
                Ok(Box::new(crate::vector_lab::VectorLab::new()))
            })
            .expect("vector lab factory");
        let images = Rc::new(RefCell::new(UiTextureAtlas::default()));
        let frame_skin = images
            .borrow_mut()
            .insert_rgba8(16, 16, &frame_skin_pixels());
        factories.set_image_resource(
            "frame-skin",
            DeclarativeImageResource {
                handle: frame_skin,
                size: Vec2::new(16.0, 16.0),
                sdf_distance_range: None,
            },
        );
        let sdf_frame = images
            .borrow_mut()
            .insert_sdf_rgba8(32, 32, &sdf_frame_pixels(12.0), 12.0);
        factories.set_image_resource(
            "sdf-frame",
            DeclarativeImageResource {
                handle: sdf_frame,
                size: Vec2::new(32.0, 32.0),
                sdf_distance_range: Some(12.0),
            },
        );
        let resources =
            DeclarativeUiResources::new(Rc::new(RefCell::new(FontAtlas::default())), images)
                .with_icons(icons);
        let theme = match theme_mode {
            ThemeMode::Dark => ThemeDefinition::dark(),
            ThemeMode::Light => ThemeDefinition::light(),
        }
        .with_density(density)
        .resolve()
        .expect("showcase theme must remain valid");
        let mut declarative = DeclarativeUi::with_shared_resources_and_theme(
            SHOWCASE_XML,
            SHOWCASE_CSS,
            &factories,
            default_view_model(),
            theme,
            resources,
        )
        .expect("failed to build Cell EUI Showcase");
        crate::segmented_demo::SegmentedDemo::configure(&mut declarative);
        crate::splitter_demo::SplitterDemo::configure(&mut declarative);
        crate::switch_demo::SwitchDemo::configure(&mut declarative);
        ProgressDemo::configure(&mut declarative);
        crate::border_beam_demo::BorderBeamDemo::configure(&mut declarative);
        crate::text_input_demo::TextInputDemo::configure(&mut declarative);
        crate::time_picker_demo::TimePickerDemo::configure(&mut declarative);
        let font_resolution = declarative
            .runtime()
            .font_atlas()
            .borrow()
            .font_manager()
            .resolve_fallback(&FontRequest::default(), '中');
        declarative.view_model_mut().insert(
            "runtime.font-family".into(),
            UiValue::Text(
                font_resolution
                    .family
                    .unwrap_or_else(|| "unresolved".into()),
            ),
        );
        declarative.view_model_mut().insert(
            "runtime.font-source".into(),
            UiValue::Text(
                font_resolution
                    .source
                    .map(|source| format!("{source:?}"))
                    .unwrap_or_else(|| "Unresolved".into()),
            ),
        );
        crate::plot_lab::execute(&mut declarative, "plot-sin");
        let ids = ShowcaseIds::from_output(declarative.output())
            .expect("showcase document is missing required ids");
        let console_ids = declarative
            .runtime()
            .scene()
            .with_widget(ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .map(ConsoleDrawer::ids)
            })
            .flatten()
            .expect("runtime-console must remain a ConsoleDrawer");
        let frame_control = UiFrameControl::dirty();
        let mut control = ControlService::default();
        frame_control
            .register(control.registry_mut())
            .expect("standard UI frame command must be valid");
        let console_principal = Principal::local("ui-showcase", Permission::Admin);
        let mut console_session = ConsoleSession::default();
        console_session.push_event("Cell Runtime Console 已连接 · ui_showcase / local");
        console_session
            .push_event("可用帧命令：ui.frame fixed <fps> · ui.frame max · ui.frame dirty");
        console_session.submit_local(&mut control, console_principal.clone(), "ui.frame status");
        let mut showcase = Self {
            button_demo: crate::button_demo::ButtonDemo::default(),
            segmented_demo: crate::segmented_demo::SegmentedDemo::default(),
            splitter_demo: crate::splitter_demo::SplitterDemo::default(),
            switch_demo: crate::switch_demo::SwitchDemo::default(),
            progress_demo: ProgressDemo::default(),
            border_beam_demo: crate::border_beam_demo::BorderBeamDemo::default(),
            text_input_demo: crate::text_input_demo::TextInputDemo::default(),
            time_picker_demo: crate::time_picker_demo::TimePickerDemo::default(),
            icon_clipboard: None,
            last_icon_dpr: 0.0,
            last_vector_gpu: [0; 6],
            declarative,
            ids,
            metric_elapsed_ms: 0.0,
            metric_cpu_total_ms: 0.0,
            metric_sample_count: 0,
            pending_model_sync: false,
            last_search_query: String::new(),
            layout_item_serial: 6,
            layout_compact_spacing: false,
            last_viewport: None,
            last_layout_size: None,
            control,
            console_session,
            console_principal,
            console_ids,
            console_restore_focus: None,
            frame_control,
            theme_mode,
            density,
        };
        showcase.sync_appearance_controls();
        showcase
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(showcase.ids.platform_dropdown, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Dropdown>()
                    .expect("platform-dropdown must remain a Dropdown")
                    .set_label(PLATFORM_LABEL);
            });
        showcase.sync_frame_policy_labels();
        showcase.sync_console_output();
        showcase.refresh_console_suggestions();
        showcase
    }

    fn appearance_label(&self) -> String {
        format!("{:?} / {:?}", self.theme_mode, self.density)
    }

    fn sync_appearance_controls(&mut self) {
        let selected = usize::from(self.theme_mode == ThemeMode::Light);
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.theme_selector,
            |widget| {
                let control = widget
                    .as_any_mut()
                    .downcast_mut::<SegmentedControl>()
                    .expect("theme-selector must remain a SegmentedControl");
                if let Some(segment) = control.segments().get(selected) {
                    control.set_selected(segment.id);
                }
            },
        );
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.density_dropdown,
            |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Dropdown>()
                    .expect("density-dropdown must remain a Dropdown")
                    .set_label(match self.density {
                        ThemeDensity::Compact => "Compact",
                        ThemeDensity::Comfortable => "Comfortable",
                    });
            },
        );
        self.set_model_text("runtime.appearance", self.appearance_label());
    }

    fn set_appearance(&mut self, mode: ThemeMode, density: ThemeDensity) -> bool {
        if self.theme_mode == mode && self.density == density {
            return false;
        }
        let theme = match mode {
            ThemeMode::Dark => ThemeDefinition::dark(),
            ThemeMode::Light => ThemeDefinition::light(),
        }
        .with_density(density)
        .with_reduced_motion(self.declarative.theme().motion.reduced_motion)
        .resolve()
        .expect("valid showcase theme");
        self.declarative
            .set_theme(theme)
            .expect("validated showcase style tokens");
        self.theme_mode = mode;
        self.density = density;
        self.sync_appearance_controls();
        self.set_status(format!("Theme::Changed · {}", self.appearance_label()));
        true
    }

    fn set_model_text(&mut self, path: &str, value: impl Into<String>) {
        let value = UiValue::Text(value.into());
        if self.declarative.view_model().get(path) == Some(&value) {
            return;
        }
        self.declarative
            .view_model_mut()
            .insert(path.to_owned(), value);
        self.pending_model_sync = true;
    }

    fn show_dropdown_activation(&mut self, source: WidgetId, key: &str) -> bool {
        let mut changed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(source, |widget| {
                let Some(dropdown) = widget.as_any_mut().downcast_mut::<Dropdown>() else {
                    return;
                };
                let Some(label) = dropdown.item_label(key).map(str::to_owned) else {
                    return;
                };
                if dropdown.label() != label {
                    dropdown.set_label(label);
                    changed = true;
                }
            });
        changed
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.set_model_text("status.text", message);
    }

    fn with_console_drawer_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut ConsoleDrawer) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.console_drawer, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ConsoleDrawer>()
                    .map(visitor)
            })
            .flatten()
    }

    fn console_open(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .is_some_and(ConsoleDrawer::is_open)
            })
            .unwrap_or(false)
    }

    fn set_console_open(&mut self, open: bool) -> bool {
        if self.console_open() == open {
            return false;
        }
        if open {
            self.console_restore_focus = self.declarative.runtime().scene().focused_widget();
        }
        self.with_console_drawer_mut(|drawer| drawer.set_open(open));
        if open {
            self.refresh_console_suggestions();
            let focus_id = self
                .declarative
                .runtime()
                .scene()
                .with_widget(self.ids.console_drawer, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ConsoleDrawer>()
                        .map(ConsoleDrawer::command_focus_id)
                })
                .flatten()
                .unwrap_or(self.console_ids.command);
            self.declarative.runtime_mut().focus_widget(focus_id);
            self.set_status("Console::Opened · ` 关闭 · 输入 ui.frame status 查看绘制策略");
        } else {
            if let Some(previous) = self.console_restore_focus.take() {
                self.declarative.runtime_mut().focus_widget(previous);
            }
            self.set_status("Console::Closed · 已恢复之前的焦点");
        }
        true
    }

    fn toggle_console(&mut self) -> bool {
        self.set_console_open(!self.console_open())
    }

    fn console_command_text(&self) -> String {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .map(|drawer| drawer.command_text().to_owned())
            })
            .flatten()
            .unwrap_or_default()
    }

    fn console_search_text(&self) -> String {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.console_drawer, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ConsoleDrawer>()
                    .map(|drawer| drawer.search_text().to_owned())
            })
            .flatten()
            .unwrap_or_default()
    }

    fn sync_console_output(&mut self) -> bool {
        let rows = self
            .console_session
            .output()
            .map(|line| {
                let kind = match line.kind {
                    ConsoleLineKind::Input => LogKind::Command,
                    ConsoleLineKind::Success => LogKind::Success,
                    ConsoleLineKind::Pending => LogKind::Pending,
                    ConsoleLineKind::Error => LogKind::Error,
                    ConsoleLineKind::Event => LogKind::Info,
                };
                LogEntry::new(line.sequence, kind, line.text.clone()).with_progress(line.progress)
            })
            .collect::<Vec<_>>();
        self.with_console_drawer_mut(|drawer| drawer.set_rows(rows))
            .is_some()
    }

    fn sync_console_filter(&mut self) -> bool {
        let query = self.console_search_text();
        self.with_console_drawer_mut(|drawer| drawer.set_filter(query, Vec::new()))
            .is_some()
    }

    fn refresh_console_suggestions(&mut self) -> bool {
        let query = self.console_command_text().trim().to_ascii_lowercase();
        let suggestions = [
            ("list", "列出全部系统变量与命令"),
            ("help", "列出目录或查看指定条目"),
            ("ui.frame status", "显示当前帧策略"),
            ("ui.frame dirty", "仅在 UI 变脏时重绘"),
            ("ui.frame max", "跟随窗口事件循环尽快重绘"),
            ("ui.frame fixed 30", "固定 30 FPS"),
            ("ui.frame fixed 60", "固定 60 FPS"),
            ("ui.frame fixed 120", "固定 120 FPS"),
            ("clear", "清空 Console 输出"),
        ]
        .into_iter()
        .filter(|(command, _)| !query.is_empty() && command.starts_with(&query))
        .map(|(command, description)| {
            CommandSuggestion::from_value(command).with_secondary(description)
        })
        .collect();
        self.with_console_drawer_mut(|drawer| drawer.set_command_suggestions(suggestions))
            .is_some()
    }

    fn submit_console(&mut self, line: impl Into<String>) -> bool {
        let line = line.into();
        let line = line.trim();
        if line.is_empty() {
            return false;
        }
        if line.eq_ignore_ascii_case("clear") {
            self.console_session.clear_output();
            self.console_session
                .record_frontend_command("clear", Ok("Console 输出已清空".to_owned()));
        } else {
            self.console_session.submit_local(
                &mut self.control,
                self.console_principal.clone(),
                line.to_owned(),
            );
        }
        self.with_console_drawer_mut(|drawer| drawer.set_command_text(String::new()));
        self.refresh_console_suggestions();
        self.sync_frame_policy_labels();
        self.sync_console_output();
        self.set_status(format!("Console::Executed · {line}"));
        true
    }

    fn sync_frame_policy_labels(&mut self) {
        let policy = self.frame_control.policy();
        let label = frame_policy_label(policy);
        self.set_model_text("runtime.frame-policy", label.clone());
        self.with_console_drawer_mut(|drawer| {
            drawer.set_target_label("ui_showcase · local");
            drawer.set_policy_label(label);
        });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.live_stat_overlay, |widget| {
                if let Some(overlay) = widget.as_any_mut().downcast_mut::<StatOverlay>() {
                    overlay.set_rate_label(if policy == FramePolicy::Dirty {
                        "Redraw Hz"
                    } else {
                        "FPS"
                    });
                }
            });
    }

    fn navigate(&mut self, page: usize, label: &str) -> bool {
        let page_id = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.page_tabs, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .and_then(|tabs| tabs.pages().get(page))
                    .map(|page| page.id())
            })
            .flatten();
        let Some(page_id) = page_id else {
            return false;
        };
        let changed = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.page_tabs, |widget| {
                let Some(tabs) = widget.as_any_mut().downcast_mut::<TabView>() else {
                    return false;
                };
                tabs.set_active(page_id);
                true
            })
            .unwrap_or(false);
        if !changed {
            return false;
        }
        let sidebar_group = match page {
            0 | 1 => Some("library"),
            2..=7 | 12 | 15 => Some("components"),
            8 => Some("composites"),
            _ => None,
        };
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.sidebar_navigation,
            |widget| {
                if let Some(collapse) = widget.as_any_mut().downcast_mut::<Collapse>() {
                    collapse.set_active_keys(sidebar_group);
                }
            },
        );
        self.set_status(format!(
            "已打开 {label} · {PLATFORM_LABEL} / {}",
            self.appearance_label()
        ));
        true
    }

    fn sync_search_route(&mut self) -> bool {
        let query = self
            .declarative
            .view_model()
            .get("filters.query")
            .and_then(|value| match value {
                UiValue::Text(value) => Some(value.trim().to_lowercase()),
                UiValue::Number(_) | UiValue::Bool(_) | UiValue::Range { .. } => None,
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

    fn with_feedback_message_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut Message) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.feedback_message, |widget| {
                widget.as_any_mut().downcast_mut::<Message>().map(visitor)
            })
            .flatten()
    }

    fn show_message(&mut self, text: &str, kind: MessageKind) -> bool {
        self.with_feedback_message_mut(|messages| {
            messages.open(MessageConfig::new(text, kind).closable(true));
        })
        .is_some()
    }

    fn with_feedback_overlay_stage_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut FeedbackOverlayStage) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.feedback_overlay_stage, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<FeedbackOverlayStage>()
                    .map(visitor)
            })
            .flatten()
    }

    fn with_showcase_drawer_mut<R>(&mut self, visitor: impl FnOnce(&mut Drawer) -> R) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.showcase_drawer, |widget| {
                widget.as_any_mut().downcast_mut::<Drawer>().map(visitor)
            })
            .flatten()
    }

    fn open_showcase_drawer(&mut self, placement: DrawerPlacement) -> bool {
        let changed = self
            .with_showcase_drawer_mut(|drawer| {
                drawer.set_placement(placement);
                let _ = drawer.set_open(true);
            })
            .is_some();
        if changed {
            self.set_status(format!(
                "Drawer::Opened · {placement:?} · 遮罩 / Esc / 关闭按钮可用"
            ));
        }
        changed
    }

    fn with_dynamic_wrap_preview_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut WrapBox) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.dynamic_wrap_preview, |widget| {
                widget.as_any_mut().downcast_mut::<WrapBox>().map(visitor)
            })
            .flatten()
    }

    fn with_floating_window_stage_mut<R>(
        &mut self,
        visitor: impl FnOnce(&mut FloatingWindowStage) -> R,
    ) -> Option<R> {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.floating_window_stage, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<FloatingWindowStage>()
                    .map(visitor)
            })
            .flatten()
    }

    fn publish_layout_item_count(&mut self, count: usize) {
        self.set_model_text("layout.item-count", format!("{count} items"));
    }

    fn show_breadcrumb_activation(&mut self, source: WidgetId, value: &UiActionValue) -> bool {
        let is_breadcrumb = self
            .declarative
            .runtime()
            .scene()
            .with_widget(source, |widget| widget.as_any().is::<eui::Breadcrumb>())
            .unwrap_or(false);
        if !is_breadcrumb {
            return false;
        }
        let UiActionValue::Selection { key: Some(key), .. } = value else {
            return false;
        };
        let status = format!("Breadcrumb::Activated · key = {key:?}");
        self.set_model_text("breadcrumb.status", status.clone());
        self.set_status(status);
        true
    }

    fn update_tooltip_demo(&mut self, clear_title: bool) -> bool {
        let Some(id) = self.declarative.output().id("tooltip-demo-host") else {
            return false;
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                let tooltip = widget
                    .as_any_mut()
                    .downcast_mut::<eui::Tooltip>()
                    .expect("Tooltip demo");
                if clear_title {
                    let title = if tooltip.title().is_empty() {
                        "宿主静默控制 open，切换主题保留状态。"
                    } else {
                        ""
                    };
                    tooltip.set_title(title);
                } else {
                    tooltip.set_open(!tooltip.is_open());
                }
            });
        true
    }

    fn update_descriptions_demo(&mut self, command: &str) -> bool {
        if command == "descriptions-narrow" || command == "descriptions-wide" {
            let id = self
                .declarative
                .output()
                .id("descriptions-demo-width")
                .expect("Descriptions SizeBox");
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::SizeBox>()
                        .expect("SizeBox")
                        .set_width(Some(if command == "descriptions-narrow" {
                            360.0
                        } else {
                            780.0
                        }));
                });
        } else if command == "descriptions-extra" || command == "descriptions-content" {
            self.set_model_text(
                "descriptions.events",
                format!("{} · 真实子控件 Activated；未执行作品编辑", command),
            );
        } else {
            let id = self
                .declarative
                .output()
                .id("descriptions-demo-main")
                .expect("Descriptions demo");
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    let details = widget
                        .as_any_mut()
                        .downcast_mut::<eui::Descriptions>()
                        .expect("Descriptions");
                    match command {
                        "descriptions-large" => details.set_size(eui::DescriptionSize::Large),
                        "descriptions-medium" => details.set_size(eui::DescriptionSize::Medium),
                        "descriptions-small" => details.set_size(eui::DescriptionSize::Small),
                        "descriptions-border" => details.set_bordered(!details.is_bordered()),
                        "descriptions-colon" => details.set_colon(!details.colon()),
                        "descriptions-layout" => details.set_layout(
                            if details.layout_kind() == eui::DescriptionLayout::Horizontal {
                                eui::DescriptionLayout::Vertical
                            } else {
                                eui::DescriptionLayout::Horizontal
                            },
                        ),
                        _ => {}
                    }
                });
        }
        true
    }

    fn execute(&mut self, command: &str) -> bool {
        match command {
            command if command.starts_with("descriptions-") => {
                self.update_descriptions_demo(command)
            }
            "tooltip-toggle-open" => self.update_tooltip_demo(false),
            "tooltip-toggle-title" => self.update_tooltip_demo(true),
            "toggle-console" => self.toggle_console(),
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
            "nav-icons" => self.navigate(10, "图标资源"),
            "nav-vectors" => self.navigate(11, "二维图形"),
            "nav-slot-layout" => self.navigate(12, "Slot · 自适应布局"),
            "nav-formulas" => self.navigate(13, "数学公式"),
            "nav-plots" => self.navigate(14, "函数绘图"),
            "nav-border-beam" => self.navigate(15, "边框流光"),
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
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_popover();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Popover::Opened · 点击浮层外关闭");
                changed
            }
            "feedback-open-popconfirm" => {
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_popconfirm();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Popconfirm::Opened · 请选择确认或取消");
                changed
            }
            "feedback-open-modal" => {
                let changed = self
                    .with_feedback_overlay_stage_mut(|stage| {
                        stage.show_modal();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Modal::Opened · 背景交互已屏蔽");
                changed
            }
            "drawer-left" => self.open_showcase_drawer(DrawerPlacement::Left),
            "drawer-right" => self.open_showcase_drawer(DrawerPlacement::Right),
            "drawer-top" => self.open_showcase_drawer(DrawerPlacement::Top),
            "drawer-bottom" => self.open_showcase_drawer(DrawerPlacement::Bottom),
            "drawer-close" => {
                let changed = self
                    .with_showcase_drawer_mut(|drawer| drawer.set_open(false).is_some())
                    .unwrap_or(false);
                self.set_status("Drawer::Closed · Content action");
                changed
            }
            "slot-scene-click" => {
                self.set_status("工具层空白穿透 · 场景内容收到点击");
                true
            }
            "layout-add-item" => {
                self.layout_item_serial += 1;
                let serial = self.layout_item_serial;
                let count = self.with_dynamic_wrap_preview_mut(|wrap| {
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
                let count = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.pop()?;
                        Some(wrap.children().len())
                    })
                    .flatten();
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
                let changed = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.set_spacing(Vec2::splat(if compact { 4.0 } else { 14.0 }));
                        true
                    })
                    .unwrap_or(false);
                self.set_status(if compact {
                    "WrapBox::Spacing · Compact 4 px"
                } else {
                    "WrapBox::Spacing · Comfortable 14 px"
                });
                changed
            }
            "layout-reset-items" => {
                let changed = self
                    .with_dynamic_wrap_preview_mut(|wrap| {
                        wrap.clear();
                        for index in 1..=6 {
                            wrap.push(dynamic_chip(index));
                        }
                        wrap.set_spacing(Vec2::splat(8.0));
                        true
                    })
                    .unwrap_or(false);
                self.layout_item_serial = 6;
                self.layout_compact_spacing = false;
                self.publish_layout_item_count(6);
                self.set_status("WrapBox::Reset · 6 items / 8 px spacing");
                changed
            }
            "layout-open-window" => {
                let changed = self
                    .with_floating_window_stage_mut(|stage| {
                        stage.open_window();
                        true
                    })
                    .unwrap_or(false);
                self.set_status("Window::Opened · 可拖动、缩放、折叠和关闭");
                changed
            }
            _ => {
                crate::plot_lab::execute(&mut self.declarative, command)
                    || crate::formula_lab::execute(&mut self.declarative, command)
            }
        }
    }

    fn publish_host_metrics(&mut self, stats: HostFrameStats) {
        let frame_interval_ms = stats.frame_interval_ms.max(0.0);
        let fps = if frame_interval_ms > 0.0 {
            1_000.0 / frame_interval_ms
        } else {
            0.0
        };
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.live_stat_overlay, |widget| {
                if let Some(overlay) = widget.as_any_mut().downcast_mut::<StatOverlay>() {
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
            });
    }
}

fn frame_skin_pixels() -> Vec<u8> {
    let mut pixels = vec![0; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let outside_x = !(4..12).contains(&x);
            let outside_y = !(4..12).contains(&y);
            let edge = outside_x || outside_y;
            let corner = outside_x && outside_y;
            let color = if corner {
                [63, 178, 255, 255]
            } else if edge {
                [48, 68, 88, 255]
            } else {
                [25, 34, 44, 255]
            };
            let index = (y * 16 + x) * 4;
            pixels[index..index + 4].copy_from_slice(&color);
        }
    }
    pixels
}

fn sdf_frame_pixels(distance_range: f32) -> Vec<u8> {
    let mut pixels = vec![0; 32 * 32 * 4];
    let center = 15.5;
    let half = 11.5;
    let radius = 6.0;
    for y in 0..32 {
        for x in 0..32 {
            let px = (x as f32 - center).abs() - (half - radius);
            let py = (y as f32 - center).abs() - (half - radius);
            let outside_x = px.max(0.0);
            let outside_y = py.max(0.0);
            let distance = (outside_x * outside_x + outside_y * outside_y).sqrt()
                + px.max(py).min(0.0)
                - radius;
            let encoded = (0.5 + distance / (2.0 * distance_range)).clamp(0.0, 1.0);
            let index = (y * 32 + x) * 4;
            pixels[index] = 0;
            pixels[index + 1] = 0;
            pixels[index + 2] = 0;
            pixels[index + 3] = (encoded * 255.0).round() as u8;
        }
    }
    pixels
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
                "data-display" | "descriptions" => Some((5, "Data Display")),
                "feedback" | "progress" | "tooltip" => Some((6, "Feedback & Overlay")),
                "layout" => Some((7, "Layout & Container")),
                "composites" => Some((8, "eui_components")),
                "diagnostics" => Some((9, "Diagnostics")),
                "icons" => Some((10, "图标资源")),
                "vectors" => Some((11, "二维图形")),
                "slot-layout" => Some((12, "Slot · 自适应布局")),
                "formulas" => Some((13, "数学公式")),
                "plots" => Some((14, "函数绘图")),
                "border-beam" | "borderbeam" => Some((15, "边框流光")),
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

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.icon_clipboard.take()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                schema_id: "cell.input_config",
                schema_version: 1,
                contexts: [(
                    name: "showcase-console",
                    priority: 1000,
                    enabled: true,
                    actions: [
                        (name: "toggle-console", consume: true, bindings: [(type: "keyboard", key: "Backquote")]),
                    ],
                )],
            )"#,
        )
        .expect("showcase console input config must remain valid")
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        if input.just_triggered("toggle-console") {
            self.toggle_console();
        } else if self.console_open() && input.ui().cancel_requested() {
            self.set_console_open(false);
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.button_demo.is_running()
    }

    fn frame_policy(&self) -> FramePolicy {
        self.frame_control.policy()
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        let vector = stats.ui.vector;
        let values = [
            vector.vector_preparations,
            vector.geometry_upload_bytes,
            vector.vector_bytes,
            vector.raster_bytes,
            vector.geometry_bytes,
            vector.msaa_bytes,
        ];
        // Do not visit or invalidate the lab on stable observations. In particular,
        // cache_hits must not turn a diagnostics repaint into another repaint.
        if self.last_vector_gpu != values {
            self.last_vector_gpu = values;
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.vector_lab, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<crate::vector_lab::VectorLab>()
                        .expect("vector lab")
                        .set_gpu_stats(values);
                });
        }
        if stats.frame_interval_ms.is_finite() && stats.frame_interval_ms > 0.0 {
            self.metric_elapsed_ms += stats.frame_interval_ms;
            self.metric_cpu_total_ms += stats.cpu_frame_ms.max(0.0);
            self.metric_sample_count += 1;
        }
        if self.metric_elapsed_ms >= METRIC_REFRESH_MS {
            let sample_count = f64::from(self.metric_sample_count.max(1));
            let averaged = HostFrameStats {
                frame_interval_ms: self.metric_elapsed_ms / sample_count,
                cpu_frame_ms: self.metric_cpu_total_ms / sample_count,
                ui: stats.ui,
                resources: stats.resources,
            };
            self.metric_elapsed_ms = 0.0;
            self.metric_cpu_total_ms = 0.0;
            self.metric_sample_count = 0;
            self.publish_host_metrics(averaged);
        }
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.pending_model_sync |= self
            .button_demo
            .advance(&mut self.declarative, input.delta_seconds());
        if self.last_layout_size != Some(size) {
            self.last_layout_size = Some(size);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.root, |widget| {
                    if let Some(root) = widget.as_any_mut().downcast_mut::<eui::SizeBox>() {
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    }
                });
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let viewport = (
            size.x.round().max(0.0) as u32,
            size.y.round().max(0.0) as u32,
        );
        if self.last_viewport != Some(viewport) {
            self.last_viewport = Some(viewport);
            self.set_model_text(
                "runtime.viewport",
                format!("{} × {}", viewport.0, viewport.1),
            );
        }
        let requested_appearance = frame.actions.iter().find_map(|action| {
            if action.source == self.ids.theme_selector
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                return Some((
                    if index == 0 {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    self.density,
                ));
            }
            if action.source == self.ids.density_dropdown
                && action.kind == UiActionKind::Activated
                && let UiActionValue::Text(key) = &action.value
            {
                let density = match key.as_str() {
                    "compact" => ThemeDensity::Compact,
                    "comfortable" => ThemeDensity::Comfortable,
                    _ => return None,
                };
                return Some((self.theme_mode, density));
            }
            None
        });
        if let Some((mode, density)) = requested_appearance
            && self.set_appearance(mode, density)
        {
            self.last_layout_size = Some(size);
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.root, |widget| {
                    if let Some(root) = widget.as_any_mut().downcast_mut::<eui::SizeBox>() {
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    }
                });
            crate::formula_lab::sync_status(&mut self.declarative);
            self.declarative.apply_bindings();
            return FrameOutput::new(self.declarative.runtime_mut().render(size), true);
        }
        let dpr = self.declarative.runtime().scene().scale_factor();
        let mut icon_changed = false;
        if !frame.actions.is_empty() || self.last_icon_dpr != dpr {
            let mut copied = None;
            let dpr_changed = self.last_icon_dpr != dpr;
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.icon_lab,
                |widget| {
                    let lab = widget
                        .as_any_mut()
                        .downcast_mut::<crate::icon_lab::IconLab>()
                        .expect("icon lab");
                    if dpr_changed {
                        lab.set_dpr(dpr);
                        icon_changed = true;
                    }
                    icon_changed |= lab.handle_actions(&frame.actions);
                    copied = lab.take_copy_text();
                },
            );
            self.last_icon_dpr = dpr;
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.vector_lab,
                |widget| {
                    let lab = widget
                        .as_any_mut()
                        .downcast_mut::<crate::vector_lab::VectorLab>()
                        .expect("vector lab");
                    if dpr_changed {
                        lab.set_dpr(dpr);
                        icon_changed = true;
                    }
                    icon_changed |= lab.handle_actions(&frame.actions);
                },
            );
            if copied.is_some() {
                self.icon_clipboard = copied;
            }
        }
        let bindings_changed = self.declarative.capture_bindings(&frame);
        let navigation_action = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.navigation_native, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<NavigationContextPreview>()
                    .expect("NavigationNative context preview")
                    .handles_actions(&frame.actions)
            })
            .unwrap_or(false);
        let navigation_changed = navigation_action
            && self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(self.ids.navigation_native, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<NavigationContextPreview>()
                        .expect("NavigationNative context preview")
                        .handle_actions(&frame.actions)
                })
                .unwrap_or(false);
        let button_changed = self.button_demo.sync(&mut self.declarative, &frame.actions);
        let segmented_changed = self
            .segmented_demo
            .sync(&mut self.declarative, &frame.actions);
        let splitter_changed = self
            .splitter_demo
            .sync(&mut self.declarative, &frame.actions);
        let switch_changed = self.switch_demo.sync(&mut self.declarative, &frame.actions);
        let border_beam_changed = self
            .border_beam_demo
            .sync(&mut self.declarative, &frame.actions);
        let progress_changed = self
            .progress_demo
            .sync(&mut self.declarative, &frame.actions);
        let text_input_changed = self
            .text_input_demo
            .sync(&mut self.declarative, &frame.actions);
        let time_picker_changed = self
            .time_picker_demo
            .sync(&mut self.declarative, &frame.actions);
        let checkbox_changed = crate::checkbox_demo::sync(&mut self.declarative, &frame.actions);
        let mut changed = bindings_changed
            || navigation_changed
            || button_changed
            || segmented_changed
            || splitter_changed
            || switch_changed
            || progress_changed
            || border_beam_changed
            || checkbox_changed
            || text_input_changed
            || time_picker_changed
            || self.pending_model_sync
            || icon_changed;
        self.pending_model_sync = false;
        if bindings_changed {
            changed |= self.sync_search_route();
        }

        let search_changed = frame.actions.iter().any(|action| {
            action.source == self.console_ids.search && action.kind == UiActionKind::ValueChanged
        });
        if search_changed {
            changed |= self.sync_console_filter();
        }
        let command_changed = frame.actions.iter().any(|action| {
            action.source == self.console_ids.command && action.kind == UiActionKind::ValueChanged
        });
        if command_changed {
            changed |= self.refresh_console_suggestions();
        }
        let command_submitted = frame.actions.iter().find_map(|action| {
            (action.source == self.console_ids.command && action.kind == UiActionKind::Submitted)
                .then(|| match &action.value {
                    UiActionValue::Text(text) => text.clone(),
                    _ => self.console_command_text(),
                })
        });
        if let Some(command) = command_submitted {
            changed |= self.submit_console(command);
        }

        for action in &frame.actions {
            if action.kind == UiActionKind::Activated {
                changed |= self.show_breadcrumb_activation(action.source, &action.value);
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                changed |= self.execute(&command);
            }
            if action.kind == UiActionKind::Activated
                && let UiActionValue::Text(key) = &action.value
            {
                changed |= self.show_dropdown_activation(action.source, key);
            }
        }

        for action in &frame.actions {
            let status = match (&action.kind, &action.value) {
                (
                    UiActionKind::SelectionChanged,
                    UiActionValue::Selection { key: Some(key), .. },
                ) => Some(format!("Selection::Changed · {key:?}")),
                (UiActionKind::SelectionChanged, UiActionValue::Item { key: Some(key), .. }) => {
                    Some(format!("Item::Selected · {key}"))
                }
                (
                    UiActionKind::ValueChanged,
                    UiActionValue::Time {
                        hour,
                        minute,
                        second,
                    },
                ) => Some(format!(
                    "TimePicker::Changed · {hour:02}:{minute:02}:{second:02}"
                )),
                (UiActionKind::ValueChanged, UiActionValue::Date { year, month, day }) => Some(
                    format!("DatePicker::Changed · {year:04}-{month:02}-{day:02}"),
                ),
                (UiActionKind::Activated, UiActionValue::Message { .. }) => {
                    Some("Message::Clicked".into())
                }
                (UiActionKind::Activated, UiActionValue::Text(key)) => {
                    Some(format!("Dropdown::Activated · {key}"))
                }
                (UiActionKind::Closed, UiActionValue::Message { reason, .. }) => {
                    Some(format!("Message::Closed · {reason:?}"))
                }
                (UiActionKind::Confirmed, _) => Some("Popconfirm::Confirmed".into()),
                (UiActionKind::Cancelled, _) => Some("Popconfirm::Cancelled".into()),
                (UiActionKind::Dismissed, _) => Some("Overlay::Dismissed · 背景交互恢复".into()),
                (UiActionKind::Closed, UiActionValue::OpenSource(source)) => {
                    Some(format!("Drawer::Closed · {source:?}"))
                }
                (UiActionKind::Closed, UiActionValue::None) => Some("Overlay::Closed".into()),
                (UiActionKind::Collapsed, _) => Some("Widget::Collapsed".into()),
                (UiActionKind::Expanded, _) => Some("Widget::Expanded".into()),
                _ => None,
            };
            if let Some(status) = status {
                self.set_status(status);
                changed = true;
            }
        }

        changed |= self.pending_model_sync;
        self.pending_model_sync = false;
        let mut mesh_changed = changed || frame.mesh_changed;
        let mut mesh = if changed {
            self.declarative.apply_bindings();
            self.declarative.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        if crate::formula_lab::sync_status(&mut self.declarative) {
            self.declarative.apply_bindings();
            mesh = self.declarative.runtime_mut().render(size);
            mesh_changed = true;
        }
        FrameOutput::new(mesh, mesh_changed)
    }
}

fn search_route(query: &str) -> Option<(usize, &'static str)> {
    const ROUTES: &[(usize, &str, &[&str])] = &[
        (
            15,
            "边框流光",
            &[
                "border-beam",
                "borderbeam",
                "border beam",
                "边框流光",
                "流光",
            ],
        ),
        (
            14,
            "函数绘图",
            &["plot", "plots", "绘图", "曲线", "sin", "指数"],
        ),
        (
            13,
            "数学公式",
            &["formulas", "formula", "latex", "数学公式", "二次函数"],
        ),
        (10, "图标资源", &["icons", "图标", "图标资源"]),
        (11, "二维图形", &["vectors", "vector", "二维图形", "矢量"]),
        (12, "Slot · 自适应布局", &["slot", "锚点", "自适应布局"]),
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
                "breadcrumb",
                "面包屑",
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
                "descriptions",
                "描述列表",
                "badge",
                "list",
                "tree",
                "inspector",
                "details",
                "collapse",
                "展示",
            ],
        ),
        (
            6,
            "Feedback & Overlay",
            &[
                "feedback",
                "tooltip",
                "文字提示",
                "progress",
                "circle",
                "dashboard",
                "进度",
                "overlay",
                "message",
                "modal",
                "popover",
                "popconfirm",
                "drawer",
                "抽屉",
                "反馈",
                "浮层",
            ],
        ),
        (
            7,
            "Layout & Container",
            &[
                "layout",
                "splitter",
                "分隔",
                "分栏",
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
        (
            "descriptions.events".into(),
            UiValue::Text("只读展示 · 等待真实子控件操作".into()),
        ),
        ("radio.value".into(), UiValue::Text("apple".into())),
        (
            "formula.source".into(),
            UiValue::Text(crate::formula_lab::DEFAULT_SOURCE.into()),
        ),
        ("formula.status".into(), UiValue::Text("待排版".into())),
        ("demo.name".into(), UiValue::Text("Print String".into())),
        ("demo.component".into(), UiValue::Text(String::new())),
        ("demo.count".into(), UiValue::Number(42.0)),
        ("demo.time".into(), UiValue::Text("13:30:56".into())),
        ("demo.date".into(), UiValue::Text("2026-08-18".into())),
        (
            "demo.date-selected".into(),
            UiValue::Text("2026-10-24".into()),
        ),
        (
            "demo.date-confirmed".into(),
            UiValue::Text("2026-10-24".into()),
        ),
        (
            "demo.date-formatted".into(),
            UiValue::Text("24/10/2026".into()),
        ),
        ("demo.enabled".into(), UiValue::Bool(true)),
        ("demo.progress".into(), UiValue::Number(62.0)),
        ("progress.value".into(), UiValue::Number(62.0)),
        ("progress.gap-degree".into(), UiValue::Number(90.0)),
        ("progress.gap-placement".into(), UiValue::Text("top".into())),
        ("progress.steps-count".into(), UiValue::Number(5.0)),
        ("progress.steps-gap".into(), UiValue::Number(8.0)),
        (
            "progress.summary".into(),
            UiValue::Text("当前 62% · Slider Change 0 · 按钮赋值 0 · 进度事件 0".into()),
        ),
        (
            "progress.motion".into(),
            UiValue::Text("活动高光：关闭 · 减少动态效果：关闭".into()),
        ),
        ("demo.slider-value".into(), UiValue::Number(35.0)),
        ("demo.color-value".into(), UiValue::Text("#1677FF80".into())),
        (
            "demo.color-gradient".into(),
            UiValue::Text("linear-gradient(90deg, #1677FF 0%, #52C41A 100%)".into()),
        ),
        (
            "demo.slider-range".into(),
            UiValue::Range {
                start: 20.0,
                end: 80.0,
            },
        ),
        ("layout.item-count".into(), UiValue::Text("6 items".into())),
        (
            "runtime.appearance".into(),
            UiValue::Text("Dark / Compact".into()),
        ),
        (
            "runtime.platform".into(),
            UiValue::Text(PLATFORM_LABEL.into()),
        ),
        (
            "runtime.target".into(),
            UiValue::Text(PLATFORM_TARGET.into()),
        ),
        (
            "runtime.viewport".into(),
            UiValue::Text("waiting for host".into()),
        ),
        (
            "runtime.frame-policy".into(),
            UiValue::Text("Fixed 60 FPS".into()),
        ),
        (
            "runtime.font-family".into(),
            UiValue::Text("resolving".into()),
        ),
        (
            "runtime.font-source".into(),
            UiValue::Text("resolving".into()),
        ),
        ("runtime.web-state".into(), UiValue::Text(WEB_STATE.into())),
        (
            "runtime.web-runtime-caption".into(),
            UiValue::Text(WEB_RUNTIME_CAPTION.into()),
        ),
        (
            "breadcrumb.status".into(),
            UiValue::Text("点击祖先项查看稳定 key；末项表示当前位置。".into()),
        ),
        (
            "status.text".into(),
            UiValue::Text(format!(
                "Design implementation · {PLATFORM_LABEL} runtime ready"
            )),
        ),
    ])
    .into_iter()
    .chain(crate::checkbox_demo::initial_model())
    .chain(crate::border_beam_demo::initial_model())
    .chain(crate::button_demo::initial_model())
    .chain(crate::segmented_demo::initial_model())
    .chain(crate::splitter_demo::initial_model())
    .chain(crate::switch_demo::initial_model())
    .chain(crate::text_input_demo::initial_model())
    .chain(crate::time_picker_demo::initial_model())
    .collect()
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
            icon_lab: id("icon-lab")?,
            vector_lab: id("vector-lab")?,
            root: id("showcase-root")?,
            theme_selector: id("theme-selector")?,
            navigation_native: id("navigation-native")?,
            density_dropdown: id("density-dropdown")?,
            platform_dropdown: id("platform-dropdown")?,
            sidebar_navigation: id("sidebar-navigation")?,
            page_tabs: id("page-tabs")?,
            feedback_message: id("feedback-message")?,
            feedback_overlay_stage: id("feedback-overlay-stage")?,
            showcase_drawer: id("showcase-drawer")?,
            dynamic_wrap_preview: id("dynamic-wrap-preview")?,
            floating_window_stage: id("floating-window-stage")?,
            live_stat_overlay: id("live-stat-overlay")?,
            console_drawer: id("runtime-console")?,
        })
    }
}

fn frame_policy_label(policy: FramePolicy) -> String {
    match policy {
        FramePolicy::Dirty => "Dirty only".to_owned(),
        FramePolicy::Fixed { frames_per_second } => format!("Fixed {frames_per_second} FPS"),
        FramePolicy::Max => "Max FPS".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FrameContainer, SizeBox, Typography, Widget, WidgetId, WrapBox};

    fn typography_id(widget: &dyn Widget, prefix: &str) -> Option<WidgetId> {
        if widget
            .as_any()
            .downcast_ref::<Typography>()
            .is_some_and(|typography| typography.text_content().starts_with(prefix))
        {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = typography_id(child, prefix);
            }
        });
        found
    }

    fn nearest_frame(
        widget: &dyn Widget,
        target: WidgetId,
        ancestor: Option<(WidgetId, math::Rect)>,
    ) -> Option<(WidgetId, math::Rect)> {
        let ancestor = widget
            .as_any()
            .downcast_ref::<FrameContainer>()
            .map(|frame| (frame.id(), frame.bounds()))
            .or(ancestor);
        if widget.id() == target {
            return ancestor;
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = nearest_frame(child, target, ancestor);
            }
        });
        found
    }

    #[test]
    fn breadcrumb_examples_and_stable_key_action_are_registered() {
        let mut showcase = UiShowcase::build();
        assert_eq!(search_route("breadcrumb"), Some((3, "Navigation")));
        assert_eq!(search_route("面包屑"), Some((3, "Navigation")));
        for (name, count, enabled) in [
            ("breadcrumb-default", 1, true),
            ("breadcrumb-interactive", 3, true),
            ("breadcrumb-disabled", 3, false),
            ("breadcrumb-empty", 0, true),
            ("breadcrumb-long", 6, true),
        ] {
            let id = showcase.declarative.output().id(name).unwrap();
            let actual = showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let breadcrumb = widget.as_any().downcast_ref::<eui::Breadcrumb>().unwrap();
                    (breadcrumb.items().len(), breadcrumb.is_enabled())
                });
            assert_eq!(actual, Some((count, enabled)), "{name}");
        }
        let id = showcase
            .declarative
            .output()
            .id("breadcrumb-interactive")
            .unwrap();
        let value = UiActionValue::Selection {
            index: 1,
            key: Some(eui::UiSelectionKey::Text("assets".into())),
        };
        assert!(showcase.show_breadcrumb_activation(id, &value));
        assert_eq!(
            showcase.declarative.view_model().get("breadcrumb.status"),
            Some(&UiValue::Text(
                "Breadcrumb::Activated · key = Text(\"assets\")".into()
            ))
        );
        assert!(!showcase.show_breadcrumb_activation(showcase.ids.theme_selector, &value));
    }

    #[test]
    fn showcase_builds_all_product_pages_and_native_factories() {
        let showcase = UiShowcase::build();
        let scene = showcase.declarative.runtime().scene();
        assert!(
            scene
                .with_widget(showcase.ids.root, |widget| widget.as_any().is::<SizeBox>())
                .unwrap_or(false)
        );
        let page_count = scene
            .with_widget(showcase.ids.page_tabs, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TabView>()
                    .map(|tabs| tabs.pages().len())
            })
            .flatten()
            .unwrap();
        assert_eq!(page_count, 16);
        let inspector_id = showcase
            .declarative
            .output()
            .id("showcase-inspector")
            .unwrap();
        let inspector_state = scene
            .with_widget(inspector_id, |widget| {
                let inspector = widget.as_any().downcast_ref::<eui::Inspector>().unwrap();
                (
                    inspector.categories_len(),
                    inspector.visible_property_count(),
                    inspector.show_advanced(),
                )
            })
            .unwrap();
        assert_eq!(inspector_state, (2, 4, true));
        assert!(
            scene
                .with_widget(showcase.ids.live_stat_overlay, |widget| {
                    widget.as_any().is::<StatOverlay>()
                })
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(showcase.ids.feedback_overlay_stage, |widget| {
                    widget.as_any().is::<FeedbackOverlayStage>()
                })
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(showcase.ids.dynamic_wrap_preview, |widget| {
                    widget.as_any().is::<WrapBox>()
                })
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(showcase.ids.console_drawer, |widget| {
                    widget.as_any().is::<ConsoleDrawer>()
                })
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(showcase.ids.showcase_drawer, |widget| {
                    widget.as_any().is::<Drawer>()
                })
                .unwrap_or(false)
        );
    }

    #[test]
    fn showcase_routes_sidebar_commands_to_hidden_pages() {
        let mut showcase = UiShowcase::build();
        assert!(showcase.execute("nav-composites"));
        let active_page = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.page_tabs, |widget| {
                let tabs = widget.as_any().downcast_ref::<TabView>().unwrap();
                (tabs.active(), tabs.pages()[8].id())
            })
            .unwrap();
        assert_eq!(active_page.0, Some(active_page.1));
        let collapse_state = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.sidebar_navigation, |widget| {
                let collapse = widget.as_any().downcast_ref::<Collapse>().unwrap();
                (
                    collapse.accordion(),
                    collapse
                        .active_keys()
                        .into_iter()
                        .map(str::to_owned)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap();
        assert!(collapse_state.0);
        assert_eq!(collapse_state.1, vec!["composites".to_owned()]);
    }

    #[test]
    fn showcase_search_routes_component_names_and_reports_unknown_queries() {
        let mut showcase = UiShowcase::build();
        showcase.set_model_text("filters.query", "ColorPicker");
        assert!(showcase.sync_search_route());
        let active_page = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.page_tabs, |widget| {
                let tabs = widget.as_any().downcast_ref::<TabView>().unwrap();
                (tabs.active(), tabs.pages()[4].id())
            })
            .unwrap();
        assert_eq!(active_page.0, Some(active_page.1));

        showcase.set_model_text("filters.query", "不存在的组件");
        assert!(showcase.sync_search_route());
        assert_eq!(
            showcase.declarative.view_model().get("status.text"),
            Some(&UiValue::Text("未找到组件 · 不存在的组件".into()))
        );
    }

    #[test]
    fn slot_stage_fills_available_width_and_keeps_anchors_after_resize() {
        let mut showcase = UiShowcase::build();
        showcase.execute("nav-slot-layout");
        let surface = showcase
            .declarative
            .output()
            .id("slot-scene-surface")
            .unwrap();
        let corner = showcase
            .declarative
            .output()
            .id("slot-corner-tool")
            .unwrap();
        let bottom = showcase
            .declarative
            .output()
            .id("slot-bottom-tool")
            .unwrap();
        for size in [Vec2::new(1600.0, 1000.0), Vec2::new(1180.0, 720.0)] {
            showcase.declarative.runtime_mut().render(size);
            let scene = showcase.declarative.runtime().scene();
            let surface = scene.with_widget(surface, |w| w.bounds()).unwrap();
            let corner = scene.with_widget(corner, |w| w.bounds()).unwrap();
            let bottom = scene.with_widget(bottom, |w| w.bounds()).unwrap();
            assert!(
                surface.width() > 300.0,
                "stage must not collapse to the label width"
            );
            let clip = scene
                .with_widget(
                    showcase
                        .declarative
                        .output()
                        .id("slot-page-scroll")
                        .unwrap(),
                    |w| w.hit_test_children_clip().unwrap(),
                )
                .unwrap();
            assert!(surface.max.x <= clip.max.x && surface.min.x >= clip.min.x);
            let host_clip = scene
                .with_widget(
                    showcase
                        .declarative
                        .output()
                        .id("showcase-content-host")
                        .unwrap(),
                    |w| w.hit_test_children_clip().unwrap(),
                )
                .unwrap();
            assert!(
                surface.max.x <= host_clip.max.x && surface.min.x >= host_clip.min.x,
                "hidden tab labels must not widen the document host"
            );
            assert!((corner.max.x - (surface.max.x - 16.0)).abs() < 0.01);
            assert!((bottom.width() - surface.width() * 0.5).abs() < 0.01);
        }
    }

    #[test]
    fn showcase_produces_visible_first_frame() {
        let mut showcase = UiShowcase::build();
        let mesh = showcase.declarative.runtime_mut().render(INITIAL_SIZE);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
    }

    #[test]
    fn expanded_typography_stays_inside_its_showcase_frame() {
        let mut showcase = UiShowcase::build();
        assert!(showcase.execute("nav-foundations"));
        showcase.declarative.runtime_mut().render(INITIAL_SIZE);

        let typography = typography_id(
            showcase.declarative.runtime().scene().root(),
            "Ellipsis 将长段落",
        )
        .expect("ellipsis typography");
        showcase
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(typography, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Typography>()
                    .unwrap()
                    .set_expanded(true);
            });
        showcase.declarative.runtime_mut().render(INITIAL_SIZE);

        let scene = showcase.declarative.runtime().scene();
        let typography_bounds = scene
            .with_widget(typography, Widget::bounds)
            .expect("typography bounds");
        let (frame_id, frame_bounds) =
            nearest_frame(scene.root(), typography, None).expect("typography frame ancestor");
        let measured_frame = scene
            .with_widget(frame_id, |widget| {
                widget.measure(eui::LayoutConstraints::loose(Vec2::new(
                    frame_bounds.width(),
                    f32::INFINITY,
                )))
            })
            .expect("measured frame");
        assert!(
            typography_bounds.min.x >= frame_bounds.min.x - 0.5,
            "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
        );
        assert!(
            typography_bounds.max.x <= frame_bounds.max.x + 0.5,
            "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
        );
        assert!(
            typography_bounds.min.y >= frame_bounds.min.y - 0.5,
            "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
        );
        assert!(
            typography_bounds.max.y <= frame_bounds.max.y + 0.5,
            "typography={typography_bounds:?}, frame={frame_bounds:?}, measured={measured_frame:?}"
        );
    }

    #[test]
    fn showcase_steady_frame_reuses_the_retained_mesh() {
        let mut showcase = UiShowcase::build();
        let mut first = showcase.benchmark_frame(0.0);
        for _ in 0..120 {
            if !first.animations_active {
                break;
            }
            first = showcase.benchmark_frame(1.0 / 60.0);
        }
        assert!(!first.animations_active);
        let steady = showcase.benchmark_frame(0.0);

        assert!(!steady.mesh_changed, "timings={:?}", steady.timings);
        assert!(std::sync::Arc::ptr_eq(&first.mesh, &steady.mesh));
        assert!(steady.timings.base_mesh_reused);
        assert_eq!(steady.timings.tree_nodes_visited, 0);
        assert_eq!(steady.timings.widgets_advanced, 0);
    }

    #[test]
    fn drawer_command_wakes_dirty_mode_and_animation_is_paint_only_after_entry_layout() {
        let mut showcase = UiShowcase::build();
        let mut settled = showcase.benchmark_frame(0.0);
        for _ in 0..120 {
            if !settled.animations_active {
                break;
            }
            settled = showcase.benchmark_frame(1.0 / 60.0);
        }
        assert!(!settled.animations_active);

        assert!(showcase.execute("drawer-right"));
        assert!(showcase.declarative.runtime().needs_frame());

        let mut previous_x = f32::INFINITY;
        let mut finished = false;
        for index in 0..20 {
            let frame = showcase.benchmark_frame(1.0 / 60.0);
            if index == 0 {
                assert_eq!(frame.timings.layout_passes, 1);
            } else {
                assert_eq!(frame.timings.layout_passes, 0);
            }
            let (open, panel_x) = showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(showcase.ids.showcase_drawer, |widget| {
                    let drawer = widget.as_any().downcast_ref::<Drawer>().unwrap();
                    (drawer.is_open(), drawer.panel_bounds().min.x)
                })
                .unwrap();
            assert!(open, "the opening transition must not flash closed");
            assert!(panel_x <= previous_x + 0.01);
            previous_x = panel_x;
            if !frame.animations_active {
                finished = true;
                break;
            }
        }
        assert!(finished);
        assert!(!showcase.declarative.runtime().needs_frame());
    }

    #[test]
    fn console_toggles_and_executes_standard_frame_commands() {
        let mut showcase = UiShowcase::build();
        assert!(!showcase.console_open());
        assert!(showcase.execute("toggle-console"));
        assert!(showcase.console_open());

        assert!(showcase.submit_console("ui.frame fixed 30"));
        assert_eq!(showcase.frame_control.policy(), FramePolicy::fixed(30));
        assert!(showcase.submit_console("ui.frame max"));
        assert_eq!(showcase.frame_control.policy(), FramePolicy::Max);
        assert!(showcase.submit_console("ui.frame dirty"));
        assert_eq!(showcase.frame_control.policy(), FramePolicy::Dirty);
        assert!(
            showcase.console_session.output().any(|line| {
                line.kind == ConsoleLineKind::Success && line.text.contains("dirty")
            })
        );
    }

    #[test]
    fn console_completion_is_filtered_and_closes_after_accept_or_submit() {
        let mut showcase = UiShowcase::build();
        showcase.with_console_drawer_mut(|drawer| drawer.set_command_text("ui.frame f"));
        showcase.refresh_console_suggestions();
        let completed = showcase
            .with_console_drawer_mut(ConsoleDrawer::accept_command_completion)
            .flatten();
        assert_eq!(completed.as_deref(), Some("ui.frame fixed 30"));

        assert!(showcase.submit_console("ui.frame fixed 30"));
        let next = showcase
            .with_console_drawer_mut(ConsoleDrawer::accept_command_completion)
            .flatten();
        assert!(next.is_none());
    }

    #[test]
    fn host_metrics_are_published_from_real_observer_values() {
        let mut showcase = UiShowcase::build();
        let mut stats = HostFrameStats {
            frame_interval_ms: 250.0,
            cpu_frame_ms: 2.5,
            ..HostFrameStats::default()
        };
        stats.ui.draw_calls = 3;
        stats.ui.primitive_ranges = 18;
        showcase.observe_host_frame(stats);
        let snapshot = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.live_stat_overlay, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<StatOverlay>()
                    .map(StatOverlay::snapshot)
            })
            .flatten()
            .unwrap();
        assert_eq!(snapshot.ui_draw_calls, 3);
        assert_eq!(snapshot.ui_primitive_ranges, 18);
    }

    #[test]
    fn gpu_host_cache_hits_do_not_reinvalidate_vector_diagnostics() {
        let mut showcase = UiShowcase::build();
        let mut stats = HostFrameStats::default();
        stats.ui.vector.vector_preparations = 1;
        stats.ui.vector.geometry_upload_bytes = 1200;
        showcase.observe_host_frame(stats);
        assert_eq!(showcase.last_vector_gpu, [1, 1200, 0, 0, 0, 0]);
        showcase
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(showcase.ids.vector_lab, |widget| {
                widget.mark_clean()
            });
        stats.ui.vector.cache_hits += 1000;
        showcase.observe_host_frame(stats);
        assert!(
            !showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(showcase.ids.vector_lab, |widget| widget.is_dirty())
                .unwrap()
        );
    }

    #[test]
    fn host_metrics_publish_the_sampling_window_average() {
        let mut showcase = UiShowcase::build();
        showcase.observe_host_frame(HostFrameStats {
            frame_interval_ms: 125.0,
            cpu_frame_ms: 2.0,
            ..HostFrameStats::default()
        });
        showcase.observe_host_frame(HostFrameStats {
            frame_interval_ms: 125.0,
            cpu_frame_ms: 12.0,
            ..HostFrameStats::default()
        });

        let snapshot = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.live_stat_overlay, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<StatOverlay>()
                    .map(StatOverlay::snapshot)
            })
            .flatten()
            .unwrap();
        assert_eq!(snapshot.fps, 8.0);
        assert_eq!(snapshot.cpu_frame_ms, 7.0);
    }

    #[test]
    fn host_metric_refresh_reuses_the_static_showcase_mesh() {
        let mut showcase = UiShowcase::build();
        assert!(showcase.execute("nav-composites"));
        let mut frame = showcase.benchmark_frame(0.0);
        for _ in 0..120 {
            if !frame.animations_active {
                break;
            }
            frame = showcase.benchmark_frame(1.0 / 60.0);
        }

        showcase.observe_host_frame(HostFrameStats {
            frame_interval_ms: 250.0,
            cpu_frame_ms: 4.0,
            ..HostFrameStats::default()
        });
        let activated = showcase.benchmark_frame(1.0 / 60.0);
        assert!(activated.mesh_changed);
        showcase.observe_host_frame(HostFrameStats {
            frame_interval_ms: 250.0,
            cpu_frame_ms: 5.0,
            ..HostFrameStats::default()
        });
        let refreshed = showcase.benchmark_frame(1.0 / 60.0);

        assert!(refreshed.mesh_changed);
        assert!(
            refreshed.timings.base_mesh_reused,
            "timings={:?}",
            refreshed.timings
        );
        assert_eq!(refreshed.timings.layout_passes, 0);
    }

    #[test]
    fn showcase_defaults_to_event_driven_redraw() {
        let showcase = UiShowcase::build();
        assert_eq!(showcase.frame_control.policy(), FramePolicy::Dirty);
        assert_eq!(
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(showcase.ids.live_stat_overlay, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<StatOverlay>()
                        .map(|overlay| overlay.rate_label().to_owned())
                })
                .flatten(),
            Some("Redraw Hz".to_owned())
        );
    }

    #[test]
    fn text_input_demo_matrix_uses_real_widgets_and_theme_round_trip_keeps_values() {
        let mut showcase = UiShowcase::build();
        let toggle = showcase
            .declarative
            .output()
            .id("text-input-demo-toggle")
            .unwrap();
        assert_eq!(
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(toggle, |widget| widget.activation_focus_policy()),
            Some(eui::ActivationFocusPolicy::Preserve)
        );
        for (mode, density) in [
            (ThemeMode::Light, ThemeDensity::Comfortable),
            (ThemeMode::Dark, ThemeDensity::Compact),
        ] {
            showcase.set_appearance(mode, density);
            for (name, height) in [
                ("text-input-demo-small", 24.),
                ("text-input-demo-medium", 32.),
                ("text-input-demo-large", 40.),
            ] {
                let id = showcase.declarative.output().id(name).unwrap();
                showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                        assert_eq!(input.style().min_size.y, height, "{name}");
                        assert_eq!(
                            input.style().text_color,
                            showcase.declarative.theme().palette.text
                        );
                    })
                    .unwrap();
            }
            for (name, variant) in [
                ("outlined", eui::TextInputVariant::Outlined),
                ("filled", eui::TextInputVariant::Filled),
                ("borderless", eui::TextInputVariant::Borderless),
                ("underlined", eui::TextInputVariant::Underlined),
            ] {
                let id = showcase
                    .declarative
                    .output()
                    .id(&format!("text-input-demo-{name}"))
                    .unwrap();
                showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        assert_eq!(
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .unwrap()
                                .variant(),
                            variant
                        );
                    })
                    .unwrap();
            }
            for name in ["text-input-demo-controlled", "text-input-demo-mirror"] {
                let id = showcase.declarative.output().id(name).unwrap();
                showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| {
                        assert_eq!(
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .unwrap()
                                .text(),
                            "A🔥中"
                        );
                    })
                    .unwrap();
            }
            let id = showcase
                .declarative
                .output()
                .id("text-input-demo-password")
                .unwrap();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                    assert!(input.is_password() && input.has_password_reveal());
                    assert!(widget.semantics().sensitive);
                    assert!(widget.semantics().value.is_none());
                })
                .unwrap();
        }
    }

    #[test]
    fn showcase_updates_semantic_css_in_place_for_light_comfortable_appearance() {
        let mut showcase = UiShowcase::build();
        assert!(showcase.set_appearance(ThemeMode::Light, ThemeDensity::Comfortable));

        let theme = showcase.declarative.theme();
        assert_eq!(theme.mode, ThemeMode::Light);
        assert_eq!(theme.density, ThemeDensity::Comfortable);
        assert_eq!(theme.metrics.control_height, 36.0);
        let canvas = showcase
            .declarative
            .runtime()
            .scene()
            .root()
            .as_any()
            .downcast_ref::<FrameContainer>()
            .and_then(|root| root.frame().fill());
        assert_eq!(canvas, Some(theme.palette.canvas));
        assert_eq!(
            showcase.declarative.view_model().get("runtime.appearance"),
            Some(&UiValue::Text("Light / Comfortable".into()))
        );
    }

    #[test]
    fn appearance_change_preserves_retina_font_scale_and_widget_identity() {
        let mut showcase = UiShowcase::build();
        assert!(showcase.declarative.runtime_mut().set_scale_factor(2.0));
        let root_id = showcase.declarative.runtime().scene().root().id();
        let font_identity = showcase
            .declarative
            .runtime()
            .font_atlas()
            .borrow()
            .texture_version()
            .identity;

        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Light] {
            assert!(showcase.set_appearance(mode, ThemeDensity::Compact));
            assert_eq!(showcase.declarative.runtime().scene().root().id(), root_id);
            assert_eq!(
                showcase
                    .declarative
                    .runtime()
                    .font_atlas()
                    .borrow()
                    .texture_version()
                    .identity,
                font_identity
            );
            assert_eq!(
                showcase
                    .declarative
                    .runtime()
                    .font_atlas()
                    .borrow()
                    .scale_factor(),
                2.0
            );
        }
    }

    #[test]
    fn theme_round_trip_keeps_search_text_and_resolves_its_color() {
        let mut showcase = UiShowcase::build();
        let id = showcase.declarative.output().id("global-search").unwrap();
        showcase.set_model_text("filters.query", "abc");
        showcase.declarative.apply_bindings();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            showcase.set_appearance(mode, ThemeDensity::Compact);
            showcase
                .declarative
                .runtime_mut()
                .update(Vec2::new(1280.0, 720.0));
            let theme = showcase.declarative.theme();
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                    assert_eq!(input.text(), "abc");
                    assert_eq!(input.style().text_color, theme.palette.text);
                })
                .unwrap();
        }
    }

    #[test]
    fn showcase_commands_open_overlays_and_reflow_dynamic_container() {
        let mut showcase = UiShowcase::build();

        assert!(showcase.execute("feedback-open-popover"));
        assert!(
            showcase
                .declarative
                .runtime()
                .scene()
                .with_widget(showcase.ids.feedback_overlay_stage, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<FeedbackOverlayStage>()
                        .is_some_and(FeedbackOverlayStage::popover_visible)
                })
                .unwrap_or(false)
        );

        for (command, placement) in [
            ("drawer-left", DrawerPlacement::Left),
            ("drawer-right", DrawerPlacement::Right),
            ("drawer-top", DrawerPlacement::Top),
            ("drawer-bottom", DrawerPlacement::Bottom),
        ] {
            assert!(showcase.execute(command));
            assert!(
                showcase
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(showcase.ids.showcase_drawer, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Drawer>()
                            .is_some_and(|drawer| {
                                drawer.is_open() && drawer.placement() == placement
                            })
                    })
                    .unwrap_or(false)
            );
        }
        assert!(showcase.execute("drawer-close"));

        assert!(showcase.execute("layout-add-item"));
        let child_count = showcase
            .declarative
            .runtime()
            .scene()
            .with_widget(showcase.ids.dynamic_wrap_preview, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<WrapBox>()
                    .map(|wrap| wrap.children().len())
            })
            .flatten()
            .unwrap();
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
                .with_widget(showcase.ids.floating_window_stage, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<FloatingWindowStage>()
                        .is_some_and(FloatingWindowStage::window_is_open)
                })
                .unwrap_or(false)
        );
    }
    #[test]
    fn data_entry_slider_bindings_keep_live_leases_and_cancel_the_shared_model() {
        use input::{UiInputCollector, UiInputKey};
        let mut app = UiShowcase::build();
        assert!(app.navigate(4, "Data Entry"));
        let size = INITIAL_SIZE;
        let mut input = UiInputCollector::default();
        let drive = |app: &mut UiShowcase, input: &mut UiInputCollector| {
            let frame = EuiApplication::update(app, &input.next_frame_with_delta(None, 0.0), size);
            EuiApplication::process_frame(app, frame.clone(), size);
            frame
        };
        drive(&mut app, &mut input);
        let scalar = app.declarative.output().id("slider-demo-bound").unwrap();
        let number = app.declarative.output().id("slider-demo-input").unwrap();
        let range = app.declarative.output().id("slider-demo-range").unwrap();
        let point = |app: &UiShowcase, id, fraction| {
            let scene = app.declarative.runtime().scene();
            // Semantic bounds include every ancestor's scroll translation.
            let b = scene.semantics_tree().unwrap().find(id).unwrap().bounds;
            let point = scene
                .with_widget(id, |w| {
                    let slider = w.as_any().downcast_ref::<eui::Slider>().unwrap();
                    Vec2::new(
                        b.min.x
                            + slider.style().padding.x
                            + (b.width() - 2.0 * slider.style().padding.x) * fraction,
                        (b.min.y + b.max.y) * 0.5,
                    )
                })
                .unwrap();
            assert_eq!(scene.hit_test_widget(point), Some(id));
            point
        };
        let bounds = |app: &UiShowcase, id| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.bounds())
                .unwrap()
        };
        let scroll_into_view = |app: &mut UiShowcase, input: &mut UiInputCollector, id| {
            app.declarative
                .runtime_mut()
                .perform_semantics_action(eui::SemanticsActionRequest {
                    target: id,
                    action: eui::SemanticsAction::ScrollIntoView,
                });
            let scrolled = drive(app, input);
            assert!(
                scrolled.actions.is_empty(),
                "scrolling must not edit a value"
            );
        };
        scroll_into_view(&mut app, &mut input, scalar);
        let original_bounds = [bounds(&app, scalar), bounds(&app, number)];
        input.pointer_moved(point(&app, scalar, 0.35));
        input.primary_pressed();
        let begin = drive(&mut app, &mut input);
        assert_eq!(
            begin
                .actions
                .iter()
                .filter(|a| a.source == scalar && a.kind == UiActionKind::EditStarted)
                .count(),
            1
        );
        for fraction in [0.45, 0.55] {
            input.pointer_moved(point(&app, scalar, fraction));
            let moved = drive(&mut app, &mut input);
            let expected = f64::from((fraction * 100.0).round());
            assert_eq!(
                app.declarative.view_model()["demo.slider-value"],
                UiValue::Number(expected)
            );
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(number, |w| w
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .unwrap()
                        .value())
                    .unwrap(),
                expected
            );
            assert_eq!(
                app.declarative.output().id("slider-demo-input"),
                Some(number)
            );
            assert_eq!(
                [bounds(&app, scalar), bounds(&app, number)],
                original_bounds
            );
            assert_eq!(
                moved.timings.layout_passes, 0,
                "scalar binding updates should stay paint-only"
            );
            assert!(!moved.actions.iter().any(|a| a.source == scalar
                && matches!(
                    a.kind,
                    UiActionKind::EditStarted | UiActionKind::EditCancelled
                )));
        }
        input.key_input(UiInputKey::Escape, true, false);
        drive(&mut app, &mut input);
        assert_eq!(
            app.declarative.view_model()["demo.slider-value"],
            UiValue::Number(35.0)
        );
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(number, |w| w
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value())
                .unwrap(),
            35.0
        );
        input.primary_released();
        drive(&mut app, &mut input);
        scroll_into_view(&mut app, &mut input, range);
        input.pointer_moved(point(&app, range, 0.2));
        input.primary_pressed();
        let begin = drive(&mut app, &mut input);
        assert_eq!(
            begin
                .actions
                .iter()
                .filter(|a| a.source == range && a.kind == UiActionKind::EditStarted)
                .count(),
            1
        );
        for fraction in [0.3, 0.4] {
            input.pointer_moved(point(&app, range, fraction));
            let moved = drive(&mut app, &mut input);
            assert_eq!(
                app.declarative.view_model()["demo.slider-range"],
                UiValue::Range {
                    start: f64::from((fraction * 100.0).round()),
                    end: 80.0
                }
            );
            assert_eq!(
                app.declarative.output().id("slider-demo-range"),
                Some(range)
            );
            assert!(!moved.actions.iter().any(|a| a.source == range
                && matches!(
                    a.kind,
                    UiActionKind::EditStarted | UiActionKind::EditCancelled
                )));
        }
        input.key_input(UiInputKey::Escape, true, false);
        drive(&mut app, &mut input);
        assert_eq!(
            app.declarative.view_model()["demo.slider-range"],
            UiValue::Range {
                start: 20.0,
                end: 80.0
            }
        );
    }
}

#[cfg(test)]
#[path = "formula_tests.rs"]
mod formula_tests;

#[cfg(test)]
#[path = "plot_tests.rs"]
mod plot_tests;

#[cfg(test)]
#[path = "checkbox_demo_tests.rs"]
mod checkbox_demo_tests;

#[cfg(test)]
#[path = "time_picker_demo_tests.rs"]
mod time_picker_demo_tests;

#[cfg(test)]
#[path = "switch_demo_tests.rs"]
mod switch_demo_tests;

#[cfg(test)]
#[path = "segmented_demo_tests.rs"]
mod segmented_demo_tests;

#[cfg(test)]
#[path = "splitter_demo_tests.rs"]
mod splitter_demo_tests;

/// Observes ordinary application state; the Progress widgets remain read-only projections.
#[derive(Default)]
struct ProgressDemo {
    slider_changes: usize,
    host_assignments: usize,
    progress_actions: usize,
}

impl ProgressDemo {
    fn configure(ui: &mut DeclarativeUi) {
        for name in [
            "decrease",
            "increase",
            "zero",
            "complete",
            "reset",
            "active-toggle",
            "motion-toggle",
        ] {
            let id = ui
                .output()
                .id(&format!("progress-demo-{name}"))
                .expect("Progress demo button");
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .expect("Progress driver Button")
                        .set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                });
        }
    }

    fn update_config(
        ui: &mut DeclarativeUi,
        name: &str,
        update: impl FnOnce(&mut eui::ProgressConfig),
    ) {
        let id = ui.output().id(name).expect("Progress configuration target");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                let progress = widget
                    .as_any_mut()
                    .downcast_mut::<eui::ProgressBar>()
                    .expect("Progress configuration target type");
                let mut config = progress.config().clone();
                update(&mut config);
                progress
                    .set_config(config)
                    .expect("bounded demo Progress configuration");
            });
    }

    fn sync(&mut self, ui: &mut DeclarativeUi, actions: &[eui::UiAction]) -> bool {
        let mut changed = false;
        for action in actions {
            if ui.output().id("progress-demo-slider") == Some(action.source)
                && action.kind == UiActionKind::ValueChanged
            {
                self.slider_changes += 1;
                changed = true;
            }
            if ["line", "circle", "dashboard", "motion"]
                .iter()
                .any(|name| ui.output().id(&format!("progress-demo-{name}")) == Some(action.source))
            {
                self.progress_actions += 1;
                changed = true;
            }
            if matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
            ) && let UiActionValue::Number(value) = action.value
                && value.is_finite()
            {
                if ui.output().id("progress-demo-gap-degree") == Some(action.source) {
                    Self::update_config(ui, "progress-demo-gap-top", |config| {
                        config.gap_degree = value.clamp(0.0, 295.0) as f32;
                    });
                    changed = true;
                }
                for (name, count) in [("steps-count", true), ("steps-gap", false)] {
                    if ui.output().id(&format!("progress-demo-{name}")) == Some(action.source) {
                        Self::update_config(ui, "progress-demo-circle-steps", |config| {
                            let steps = config.steps.as_mut().expect("configured circle steps");
                            if count {
                                steps.count = value.round().clamp(1.0, 256.0) as usize;
                            } else {
                                steps.gap = value.clamp(0.0, 24.0) as f32;
                            }
                        });
                        if count {
                            ui.view_model_mut().insert(
                                "progress.steps-count".into(),
                                UiValue::Number(value.round().clamp(1.0, 256.0)),
                            );
                        }
                        changed = true;
                    }
                }
            }
            if ui.output().id("progress-demo-gap-placement") == Some(action.source)
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
                && let Some(placement) = [
                    eui::ProgressGapPlacement::Top,
                    eui::ProgressGapPlacement::Bottom,
                    eui::ProgressGapPlacement::Start,
                    eui::ProgressGapPlacement::End,
                ]
                .get(index)
                .copied()
            {
                Self::update_config(ui, "progress-demo-gap-top", |config| {
                    config.gap_placement = placement
                });
                changed = true;
            }
            if action.kind != UiActionKind::Activated {
                continue;
            }
            for (name, delta, absolute) in [
                ("decrease", -10.0, None),
                ("increase", 10.0, None),
                ("zero", 0.0, Some(0.0)),
                ("complete", 0.0, Some(100.0)),
                ("reset", 0.0, Some(62.0)),
            ] {
                if ui.output().id(&format!("progress-demo-{name}")) == Some(action.source) {
                    let value = match ui.view_model().get("progress.value") {
                        Some(UiValue::Number(value)) => *value,
                        _ => 62.0,
                    };
                    ui.view_model_mut().insert(
                        "progress.value".into(),
                        UiValue::Number(absolute.unwrap_or(value + delta).clamp(0.0, 100.0)),
                    );
                    self.host_assignments += 1;
                    changed = true;
                }
            }
            if ui.output().id("progress-demo-active-toggle") == Some(action.source) {
                let id = ui
                    .output()
                    .id("progress-demo-motion")
                    .expect("motion Progress");
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let progress = widget
                            .as_any_mut()
                            .downcast_mut::<eui::ProgressBar>()
                            .expect("motion ProgressBar");
                        let mut config = progress.config().clone();
                        config.status = if config.status == eui::ProgressStatus::Active {
                            eui::ProgressStatus::Normal
                        } else {
                            eui::ProgressStatus::Active
                        };
                        progress
                            .set_config(config)
                            .expect("valid demo Progress config");
                    });
                changed = true;
            }
            if ui.output().id("progress-demo-motion-toggle") == Some(action.source) {
                let theme = ui.theme();
                ui.set_theme(theme.with_reduced_motion(!theme.motion.reduced_motion))
                    .expect("valid reduced motion theme");
                changed = true;
            }
        }
        if changed {
            let value = match ui.view_model().get("progress.value") {
                Some(UiValue::Number(value)) => *value,
                _ => 62.0,
            };
            ui.view_model_mut().insert(
                "progress.summary".into(),
                UiValue::Text(format!(
                    "当前 {value:.0}% · Slider Change {} · 按钮赋值 {} · 进度事件 {}",
                    self.slider_changes, self.host_assignments, self.progress_actions,
                )),
            );
            let active = ui
                .output()
                .id("progress-demo-motion")
                .and_then(|id| {
                    ui.runtime().scene().with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::ProgressBar>()
                            .expect("motion ProgressBar")
                            .config()
                            .status
                            == eui::ProgressStatus::Active
                    })
                })
                .unwrap_or(false);
            let reduced = ui.theme().motion.reduced_motion;
            ui.view_model_mut().insert(
                "progress.motion".into(),
                UiValue::Text(format!(
                    "活动高光：{} · 减少动态效果：{}",
                    if active { "开启" } else { "关闭" },
                    if reduced { "开启" } else { "关闭" },
                )),
            );
        }
        changed
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod progress_tests;

#[cfg(test)]
#[path = "border_beam_tests.rs"]
mod border_beam_tests;
