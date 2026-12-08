//! EUI 组件展示应用门面：定义应用状态、常量与初始化构建，并聚合控件控制台、命令演示、运行时与测试子模块。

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
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, HostFrameStats, UiFrameControl};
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

    pub(super) fn build() -> Self {
        Self::build_with_appearance(ThemeMode::Dark, ThemeDensity::Compact)
    }

    pub(super) fn build_with_appearance(theme_mode: ThemeMode, density: ThemeDensity) -> Self {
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
}

mod app_runtime;
mod controls_and_console;
mod demos_and_commands;
mod progress_demo;

use app_runtime::{default_view_model, frame_policy_label, search_route};
use demos_and_commands::{frame_skin_pixels, sdf_frame_pixels};
use progress_demo::ProgressDemo;

#[cfg(test)]
mod tests;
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


#[cfg(test)]
#[path = "progress_tests.rs"]
mod progress_tests;

#[cfg(test)]
#[path = "border_beam_tests.rs"]
mod border_beam_tests;
