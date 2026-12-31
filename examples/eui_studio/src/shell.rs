//! EUI Studio 应用运行时与外壳状态机（三区 DockPanel：Top + Left + Center）。

use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use eui::{
    Button, Checkbox, Collapse, DeclarativeUi, DeclarativeUiResources, Drawer, FontAtlas,
    FontWeight, Icon, Inspector, Message, MessageConfig, MessageKind, MotionPreset, Popconfirm, Popover,
    SegmentedControl, SizeBox, SrgbColor, TabView, TextInput, ThemeDefinition, ThemeDensity, ThemeMetrics,
    ThemeMode, ThemePaletteDefinition, UiActionKind, UiActionValue, UiFrame, UiRuntime,
    UiTextureAtlas, UiValue, UniformGridPanel, Visibility, Widget, WidgetFactoryRegistry, WidgetId,
    WidgetVisibility,
};
use eui_components::{
    ImageViewport, LogEntry, LogKind, LogView, ProjectBrowser, ProjectBrowserViewMode,
    StatusBarAlignment, StatusBarItem, ViewportGuide, Workbench, WorkbenchKeyChord,
    WorkbenchKeymap, WorkbenchPanelPosition, WorkbenchRegion, WorkbenchShortcut, WorkbenchSide,
    WorkbenchSplitterStyle, WorkbenchStylePatch,
};
use eui_winit::{EuiApplication, FrameOutput, UiDebugMode, WindowChromeHitTest};
use input::{InputConfig, InputFrame, UiInputEventKind, UiInputKey};
use math::Vec2;

use crate::{
    declarative_assemble::{
        STUDIO_CSS, assemble_document, builtin_icon_count, route_slug, snippet_for_key,
    },
    pages::{apply_plot_preset, apply_quadratic_plot, sync_demo_readouts, sync_theme_tokens},
    registry::{
        ENTRIES, PageStatus, category_spec, entry_by_route, resolve_legacy_showcase_page,
        search_entries,
    },
};

#[cfg(not(target_arch = "wasm32"))]
const PLATFORM_LABEL: &str = "Desktop";
#[cfg(target_arch = "wasm32")]
const PLATFORM_LABEL: &str = "Web";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeChoice {
    Light,
    Dark,
    System,
}

impl ThemeChoice {
    pub fn resolved_mode(self, system_mode: ThemeMode) -> ThemeMode {
        match self {
            ThemeChoice::Light => ThemeMode::Light,
            ThemeChoice::Dark => ThemeMode::Dark,
            ThemeChoice::System => system_mode,
        }
    }

    pub fn label(self, system_mode: ThemeMode) -> &'static str {
        match self {
            ThemeChoice::Light => "Light",
            ThemeChoice::Dark => "Dark",
            ThemeChoice::System => match system_mode {
                ThemeMode::Light => "跟随系统 (Light)",
                ThemeMode::Dark => "跟随系统 (Dark)",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionChoice {
    #[default]
    FollowSystem,
    Tool,
    Expressive,
    Reduced,
}

impl MotionChoice {
    pub fn resolved_preset(self, system_reduced_motion: bool) -> MotionPreset {
        match self {
            MotionChoice::FollowSystem => {
                if system_reduced_motion {
                    MotionPreset::Reduced
                } else {
                    MotionPreset::Tool
                }
            }
            MotionChoice::Tool => MotionPreset::Tool,
            MotionChoice::Expressive => MotionPreset::Expressive,
            MotionChoice::Reduced => MotionPreset::Reduced,
        }
    }

    pub fn index(self) -> usize {
        match self {
            MotionChoice::FollowSystem => 0,
            MotionChoice::Tool => 1,
            MotionChoice::Expressive => 2,
            MotionChoice::Reduced => 3,
        }
    }

    pub fn from_index(index: usize) -> Self {
        match index {
            0 => MotionChoice::FollowSystem,
            1 => MotionChoice::Tool,
            2 => MotionChoice::Expressive,
            _ => MotionChoice::Reduced,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "follow_system" => Some(MotionChoice::FollowSystem),
            "tool" => Some(MotionChoice::Tool),
            "expressive" => Some(MotionChoice::Expressive),
            "reduced" => Some(MotionChoice::Reduced),
            _ => None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct HotReloadWatcher {
    ui_dir: std::path::PathBuf,
    last_stamp: Option<u64>,
    last_check: std::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl HotReloadWatcher {
    fn from_env() -> Option<Self> {
        let explicit_dir = std::env::var("EUI_STUDIO_UI_DIR")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let enabled = explicit_dir.is_some()
            || std::env::var("EUI_STUDIO_HOT_RELOAD")
                .ok()
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"));
        if !enabled {
            return None;
        }
        let ui_dir = explicit_dir
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui"));
        let last_stamp = crate::declarative_assemble::ui_dir_stamp(&ui_dir);
        Some(Self {
            ui_dir,
            last_stamp,
            last_check: std::time::Instant::now(),
        })
    }
}

pub struct EuiStudio {
    declarative: DeclarativeUi,
    active_route: &'static str,
    active_nav_btn_id: Option<WidgetId>,
    icon_count: usize,
    theme_choice: ThemeChoice,
    system_mode: ThemeMode,
    density: ThemeDensity,
    motion_choice: MotionChoice,
    system_reduced_motion: bool,
    last_size: Option<Vec2>,
    last_search_query: String,
    clipboard_pending: Option<String>,
    button_loading: bool,
    plot_preset: &'static str,
    plot_freq: f64,
    plot_a: f64,
    plot_b: f64,
    plot_c: f64,
    plot_show_ref: bool,
    plot_show_kp: bool,
    plot_tick_axes: bool,
    cb_all_prev: bool,
    msg_count: usize,
    modal_count: usize,
    wb_primary_visible: bool,
    wb_secondary_visible: bool,
    wb_panel_visible: bool,
    log_seq: u64,
    fx_state: crate::frame_effects_lab::FrameEffectsState,
    surface_state: crate::surface_lab::SurfaceLabState,
    font_atlas: Rc<RefCell<FontAtlas>>,
    suppress_shortcut_text: bool,
    vp_active_tool: &'static str,
    vp_render_frames: u32,
    mesh_wireframe: bool,
    inspect_picking: bool,
    inspect_drawer_open: bool,
    inspect_hovered: Option<crate::inspect_tool::WidgetInspectInfo>,
    inspect_selected: Option<crate::inspect_tool::WidgetInspectInfo>,
    inspect_overlay_key: Option<(WidgetId, math::Rect, bool, Vec2)>,
    inspect_overlay_mesh: Option<eui::SharedUiMesh>,
    #[cfg(not(target_arch = "wasm32"))]
    hot_reload: Option<HotReloadWatcher>,
}

impl EuiStudio {
    pub fn new() -> Self {
        Self::build(ThemeChoice::Dark, ThemeDensity::Comfortable)
    }

    pub fn build(theme_choice: ThemeChoice, density: ThemeDensity) -> Self {
        let (factories, resources, font_atlas) = build_factories_and_resources();
        let icon_count = builtin_icon_count();
        let system_mode = ThemeMode::Dark;
        let motion_choice = MotionChoice::FollowSystem;
        let system_reduced_motion = eui_winit::system_prefers_reduced_motion();
        let theme = resolve_theme(
            theme_choice.resolved_mode(system_mode),
            density,
            motion_choice.resolved_preset(system_reduced_motion),
        );
        let document = assemble_document();
        let mut vm = default_view_model();
        let initial_fx = crate::frame_effects_lab::FrameEffectsState::default();
        initial_fx.sync_view_model(&mut vm);
        crate::surface_lab::SurfaceLabState::default().push_to_view_model(&mut vm);
        vm.insert("stats.icon_count".into(), UiValue::Text(format!("{icon_count}")));
        let mut declarative = DeclarativeUi::with_document_and_resources_and_theme(
            document,
            STUDIO_CSS,
            &factories,
            vm,
            theme,
            resources,
        )
        .expect("EUI Studio declarative document must build cleanly");

        sync_theme_tokens(
            &mut declarative,
            theme_choice.label(system_mode),
            density_label(density),
        );
        apply_plot_preset(&mut declarative, "hero-plot", "harmonic", 1.2, true, true);
        apply_quadratic_plot(&mut declarative, 0.5, 0.0, -2.0, true, true, true, true);
        configure_demo_images(&mut declarative);
        sync_demo_readouts(&mut declarative);
        declarative.apply_bindings();

        let mut studio = Self {
            declarative,
            active_route: "overview/components",
            active_nav_btn_id: None,
            icon_count,
            theme_choice,
            system_mode,
            density,
            motion_choice,
            system_reduced_motion,
            last_size: None,
            last_search_query: String::new(),
            clipboard_pending: None,
            button_loading: false,
            plot_preset: "harmonic",
            plot_freq: 1.2,
            plot_a: 0.5,
            plot_b: 0.0,
            plot_c: -2.0,
            plot_show_ref: true,
            plot_show_kp: true,
            plot_tick_axes: true,
            cb_all_prev: false,
            msg_count: 0,
            modal_count: 0,
            wb_primary_visible: true,
            wb_secondary_visible: true,
            wb_panel_visible: true,
            log_seq: 0,
            fx_state: crate::frame_effects_lab::FrameEffectsState::default(),
            surface_state: crate::surface_lab::SurfaceLabState::default(),
            font_atlas,
            suppress_shortcut_text: false,
            vp_active_tool: "平移 Gizmo (W)",
            vp_render_frames: 0,
            mesh_wireframe: false,
            inspect_picking: false,
            inspect_drawer_open: false,
            inspect_hovered: None,
            inspect_selected: None,
            inspect_overlay_key: None,
            inspect_overlay_mesh: None,
            #[cfg(not(target_arch = "wasm32"))]
            hot_reload: HotReloadWatcher::from_env(),
        };
        studio.sync_fx_stage();
        studio.sync_surface_stage();
        studio.configure_demo_viewport();
        studio.seed_demo_logs();
        studio.sync_checkbox_group_visual();
        studio.expand_sidebar_for_route("overview/components");
        studio.sync_active_nav_highlight();
        studio.sync_macos_titlebar_spacer();
        studio.sync_top_controls();
        studio.declarative.apply_bindings();
        studio
    }

    fn pointer_inside_widget(&self, id: Option<WidgetId>, pos: Vec2) -> bool {
        let Some(id) = id else {
            return false;
        };
        self.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                let b = w.bounds();
                b.width() > 0.0
                    && b.height() > 0.0
                    && pos.x >= b.min.x
                    && pos.x <= b.max.x
                    && pos.y >= b.min.y
                    && pos.y <= b.max.y
            })
            .unwrap_or(false)
    }

    pub fn mesh_wireframe(&self) -> bool {
        self.mesh_wireframe
    }

    pub fn set_mesh_wireframe(&mut self, enabled: bool) {
        if self.mesh_wireframe == enabled {
            return;
        }
        self.mesh_wireframe = enabled;
        self.sync_wireframe_toggle_button();
        if enabled {
            self.push_message("网格渲染已开启：已叠加绘制 UI 网格线", MessageKind::Info);
        } else {
            self.push_message("网格渲染已关闭", MessageKind::Info);
        }
    }

    fn sync_wireframe_toggle_button(&mut self) {
        let Some(btn_id) = self.declarative.output().id("wireframe-toggle-btn") else {
            return;
        };
        let enabled = self.mesh_wireframe;
        let palette = self.declarative.theme().palette;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(btn_id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    let style = btn.style_mut();
                    if enabled {
                        style.normal.background = palette.accent;
                        style.normal.text_color = palette.on_accent;
                        style.normal.border_color = Some(palette.accent);
                        style.hover.background = palette.accent;
                        style.hover.text_color = palette.on_accent;
                        style.hover.border_color = Some(palette.accent);
                    } else {
                        style.normal.background = [0, 0, 0, 0].into();
                        style.normal.text_color = palette.muted;
                        style.normal.border_color = None;
                        style.hover.background = palette.field;
                        style.hover.text_color = palette.text;
                        style.hover.border_color = None;
                    }
                }
            });
    }

    fn set_inspect_picking(&mut self, picking: bool) {
        if self.inspect_picking == picking {
            return;
        }
        self.inspect_picking = picking;
        if !picking {
            self.inspect_hovered = None;
        }
        self.sync_inspect_toggle_button();
        if picking {
            self.push_message("Inspect 模式已开启：悬停预览，单击检查，Esc 取消", MessageKind::Info);
        }
    }

    fn sync_inspect_toggle_button(&mut self) {
        let Some(btn_id) = self.declarative.output().id("inspect-toggle-btn") else {
            return;
        };
        let picking = self.inspect_picking;
        let palette = self.declarative.theme().palette;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(btn_id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    btn.set_label(if picking { "拾取中…" } else { "检查" });
                    if picking {
                        let style = btn.style_mut();
                        style.normal.background = palette.accent;
                        style.normal.text_color = palette.on_accent;
                        style.normal.border_color = Some(palette.accent);
                    } else {
                        let style = btn.style_mut();
                        style.normal.background = palette.elevated;
                        style.normal.text_color = palette.text;
                        style.normal.border_color = Some(palette.border);
                    }
                }
            });
    }

    fn set_inspector_drawer_open(&mut self, open: bool) {
        self.inspect_drawer_open = open;
        if let Some(id) = self.declarative.output().id("studio-inspector-drawer") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(drawer) = w.as_any_mut().downcast_mut::<Drawer>() {
                        drawer.set_open(open);
                    }
                });
        }
    }

    pub fn select_inspected_widget(&mut self, info: crate::inspect_tool::WidgetInspectInfo) {
        let vm = self.declarative.view_model_mut();
        vm.insert("inspect.selector".into(), UiValue::Text(info.selector()));
        vm.insert("inspect.uuid".into(), UiValue::Text(info.id.to_string()));
        vm.insert(
            "inspect.bounds".into(),
            UiValue::Text(format!(
                "x={:.1} y={:.1} · {:.1}×{:.1}",
                info.bounds.min.x,
                info.bounds.min.y,
                info.bounds.width(),
                info.bounds.height()
            )),
        );
        vm.insert(
            "inspect.layout".into(),
            UiValue::Text(format!("{} · {}", info.layout_support, info.visibility)),
        );
        vm.insert(
            "inspect.focus".into(),
            UiValue::Text(format!("{} · {}", info.focus_policy, info.invalidation)),
        );
        vm.insert("inspect.path".into(), UiValue::Text(info.path_string()));
        vm.insert(
            "inspect.sem_role".into(),
            UiValue::Text(info.role.clone().unwrap_or_else(|| "—".into())),
        );
        vm.insert(
            "inspect.sem_label".into(),
            UiValue::Text(info.label.clone().unwrap_or_else(|| "—".into())),
        );
        vm.insert(
            "inspect.sem_value".into(),
            UiValue::Text(info.value.clone().unwrap_or_else(|| "—".into())),
        );
        let mut states = Vec::new();
        states.push(if info.enabled { "enabled" } else { "disabled" }.to_owned());
        if info.focused {
            states.push("focused".to_owned());
        }
        if let Some(exp) = info.expanded {
            states.push(if exp { "expanded" } else { "collapsed" }.to_owned());
        }
        if let Some(chk) = &info.checked {
            states.push(format!("checked={chk}"));
        }
        vm.insert("inspect.sem_state".into(), UiValue::Text(states.join(" · ")));
        vm.insert(
            "inspect.sem_actions".into(),
            UiValue::Text(if info.actions.is_empty() {
                "—".into()
            } else {
                info.actions.join(", ")
            }),
        );
        self.inspect_selected = Some(info);
        self.set_inspector_drawer_open(true);
        self.declarative.apply_bindings();
    }

    fn handle_inspect_command(&mut self, sub: &str) -> bool {
        match sub {
            "toggle" => {
                self.set_inspect_picking(!self.inspect_picking);
                true
            }
            "pick" => {
                self.set_inspect_picking(true);
                true
            }
            "close" => {
                self.set_inspect_picking(false);
                self.inspect_selected = None;
                self.set_inspector_drawer_open(false);
                true
            }
            "copy-id" => {
                if let Some(info) = &self.inspect_selected {
                    let text = info
                        .test_id
                        .clone()
                        .unwrap_or_else(|| info.id.to_string());
                    self.clipboard_pending = Some(text.clone());
                    self.push_message(format!("已复制节点 ID：{text}"), MessageKind::Success);
                } else {
                    self.push_message("请先拾取一个节点", MessageKind::Warning);
                }
                true
            }
            "copy-json" => {
                if let Some(info) = &self.inspect_selected {
                    self.clipboard_pending = Some(info.to_json_pretty());
                    self.push_message("已复制节点诊断 JSON", MessageKind::Success);
                } else {
                    self.push_message("请先拾取一个节点", MessageKind::Warning);
                }
                true
            }
            _ => false,
        }
    }

    #[cfg(test)]
    pub fn inspect_picking_for_test(&self) -> bool {
        self.inspect_picking
    }

    #[cfg(test)]
    pub fn inspect_selected_for_test(&self) -> Option<&crate::inspect_tool::WidgetInspectInfo> {
        self.inspect_selected.as_ref()
    }

    #[cfg(test)]
    pub fn font_atlas_for_test(&self) -> &Rc<RefCell<FontAtlas>> {
        &self.font_atlas
    }

    pub fn clipboard_pending_for_test(&self) -> Option<&str> {
        self.clipboard_pending.as_deref()
    }

    /// 原子性从磁盘重载 `ui/` 下的 XML 与 CSS，保留当前路由、主题、密度与特效状态；
    /// 任何读取/解析/构建错误都会保留旧界面并返回错误文本。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn try_reload_from_disk(&mut self, ui_dir: &std::path::Path) -> Result<(), String> {
        let (document, css) = crate::declarative_assemble::try_assemble_document_from_disk(ui_dir)?;
        let (factories, resources, font_atlas) = build_factories_and_resources();
        let theme = resolve_theme(
            self.theme_choice.resolved_mode(self.system_mode),
            self.density,
            self.motion_choice.resolved_preset(self.system_reduced_motion),
        );
        let mut vm = default_view_model();
        self.fx_state.sync_view_model(&mut vm);
        self.surface_state.push_to_view_model(&mut vm);
        vm.insert(
            "stats.icon_count".into(),
            UiValue::Text(format!("{}", self.icon_count)),
        );
        let mut next = DeclarativeUi::with_document_and_resources_and_theme(
            document,
            &css,
            &factories,
            vm,
            theme,
            resources,
        )
        .map_err(|err| format!("构建声明式界面失败：{err}"))?;

        sync_theme_tokens(
            &mut next,
            self.theme_choice.label(self.system_mode),
            density_label(self.density),
        );
        apply_plot_preset(&mut next, "hero-plot", self.plot_preset, self.plot_freq, self.plot_show_ref, self.plot_show_kp);
        apply_quadratic_plot(&mut next, self.plot_a, self.plot_b, self.plot_c, self.plot_show_ref, self.plot_show_kp, self.plot_tick_axes, true);
        configure_demo_images(&mut next);
        sync_demo_readouts(&mut next);
        next.apply_bindings();

        self.declarative = next;
        self.font_atlas = font_atlas;
        self.active_nav_btn_id = None;
        self.inspect_hovered = None;
        self.inspect_selected = None;
        self.inspect_drawer_open = false;
        if let Some(size) = self.last_size
            && let Some(root_id) = self.declarative.output().id("studio-root")
        {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(root_id, |w| {
                    if let Some(root) = w.as_any_mut().downcast_mut::<SizeBox>() {
                        root.set_width(Some(size.x));
                        root.set_height(Some(size.y));
                    }
                });
        }
        let route = self.active_route;
        self.sync_fx_stage();
        self.sync_surface_stage();
        self.configure_demo_viewport();
        self.seed_demo_logs();
        self.sync_checkbox_group_visual();
        self.navigate_to_route(route);
        self.sync_macos_titlebar_spacer();
        self.sync_top_controls();
        self.declarative.apply_bindings();
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn poll_hot_reload(&mut self) {
        let Some(watcher) = self.hot_reload.as_mut() else {
            return;
        };
        if watcher.last_check.elapsed() < std::time::Duration::from_millis(500) {
            return;
        }
        watcher.last_check = std::time::Instant::now();
        let next_stamp = crate::declarative_assemble::ui_dir_stamp(&watcher.ui_dir);
        if next_stamp == watcher.last_stamp {
            return;
        }
        watcher.last_stamp = next_stamp;
        let ui_dir = watcher.ui_dir.clone();
        match self.try_reload_from_disk(&ui_dir) {
            Ok(()) => self.push_message("XML/CSS 热重载成功", MessageKind::Success),
            Err(err) => {
                eprintln!("EUI Studio hot reload failed: {err}");
                self.push_message(format!("热重载失败（已保留旧界面）：{err}"), MessageKind::Error);
            }
        }
    }

    pub fn active_route(&self) -> &'static str {
        self.active_route
    }

    pub fn theme_choice(&self) -> ThemeChoice {
        self.theme_choice
    }

    pub fn density(&self) -> ThemeDensity {
        self.density
    }

    pub fn declarative(&self) -> &DeclarativeUi {
        &self.declarative
    }

    pub fn navigate_to_route(&mut self, route: &str) -> bool {
        let Some(entry) = entry_by_route(route) else {
            return false;
        };
        let Some(tab_index) = entry.tab_index else {
            // 规划中页面不进入空页，弹出轻提示
            self.push_message(
                format!("「{}」规划中，敬请期待", entry.title_zh),
                MessageKind::Info,
            );
            return false;
        };
        let Some(tabs_id) = self.declarative.output().id("page-tabs") else {
            return false;
        };
        let page_id = self
            .declarative
            .runtime()
            .scene()
            .with_widget(tabs_id, |w| {
                w.as_any()
                    .downcast_ref::<TabView>()
                    .and_then(|tabs| tabs.pages().get(tab_index))
                    .map(|p| p.id())
            })
            .flatten();
        let Some(page_id) = page_id else {
            return false;
        };
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(tabs_id, |w| {
                if let Some(tabs) = w.as_any_mut().downcast_mut::<TabView>() {
                    tabs.set_active(page_id);
                }
            });
        let prev_route = self.active_route;
        self.active_route = entry.route;
        if prev_route != entry.route {
            self.close_transient_overlays();
            if prev_route == "general/button" && self.button_loading {
                self.reset_button_loading();
            }
        }
        self.expand_sidebar_for_route(entry.route);
        self.sync_active_nav_highlight();
        if entry.route == "editor-components/viewport-tools" {
            self.configure_demo_viewport();
        }
        if entry.route == "labs/frame-effects" {
            self.sync_fx_stage();
        }
        if entry.route == "labs/surface" {
            self.sync_surface_stage();
        }
        self.declarative.apply_bindings();
        true
    }

    pub fn motion_choice(&self) -> MotionChoice {
        self.motion_choice
    }

    /// 实时热切换动效手感预设，不重建 GPU 管线，保留当前路由与交互状态。
    pub fn set_motion_choice(&mut self, choice: MotionChoice) -> bool {
        if self.motion_choice == choice {
            return false;
        }
        self.motion_choice = choice;
        let theme = resolve_theme(
            self.theme_choice.resolved_mode(self.system_mode),
            self.density,
            self.motion_choice.resolved_preset(self.system_reduced_motion),
        );
        self.declarative
            .set_theme(theme)
            .expect("EUI Studio motion theme must remain valid");
        self.sync_top_controls();
        self.declarative.apply_bindings();
        true
    }

    /// 切换主题或密度：保留当前页面路由与所有表单交互状态。
    pub fn set_appearance(&mut self, theme_choice: ThemeChoice, density: ThemeDensity) -> bool {
        if self.theme_choice == theme_choice && self.density == density {
            return false;
        }
        let theme = resolve_theme(
            theme_choice.resolved_mode(self.system_mode),
            density,
            self.motion_choice.resolved_preset(self.system_reduced_motion),
        );
        self.declarative
            .set_theme(theme)
            .expect("EUI Studio theme tokens must remain valid");
        self.theme_choice = theme_choice;
        self.density = density;
        sync_theme_tokens(
            &mut self.declarative,
            theme_choice.label(self.system_mode),
            density_label(density),
        );
        self.sync_active_nav_highlight();
        self.sync_icon_gallery_colors();
        self.sync_fx_stage();
        self.configure_demo_viewport();
        self.sync_top_controls();
        self.declarative.apply_bindings();
        true
    }

    fn sync_icon_gallery_colors(&mut self) {
        let color = self.declarative.theme().palette.text;
        let count = self.icon_count;
        for idx in 0..count {
            let id_name = format!("gallery-icon-{idx}");
            if let Some(id) = self.declarative.output().id(&id_name) {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(icon) = w.as_any_mut().downcast_mut::<Icon>() {
                            icon.style_mut().color = color;
                        }
                    });
            }
        }
    }

    /// 动态调整图标画廊中全部 `<Icon>` 控件的像素尺寸（使用 `Icon::set_size`）。
    pub fn set_icon_gallery_size(&mut self, size_px: f32) -> bool {
        let mut updated = false;
        let count = self.icon_count;
        for idx in 0..count {
            let id_name = format!("gallery-icon-{idx}");
            if let Some(id) = self.declarative.output().id(&id_name) {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        if let Some(icon) = w.as_any_mut().downcast_mut::<Icon>() {
                            icon.set_size(size_px);
                            updated = true;
                        }
                    });
            }
        }
        if updated {
            self.declarative.view_model_mut().insert(
                "demo.icon.selected".into(),
                UiValue::Text(format!(
                    "当前预览尺寸：{} px（共 {count} 个图标，点击名称复制 path）",
                    size_px as u32
                )),
            );
        }
        updated
    }

    fn sync_active_nav_highlight(&mut self) {
        let theme = self.declarative.theme();
        let palette = theme.palette;
        // shell 外壳上的选中底块：accent 16% 混入 shell；hover 为 text 7%。
        let active_bg = eui::ThemePalette::blend(palette.shell, palette.accent, 0.16);
        let hover_bg = eui::ThemePalette::blend(palette.shell, palette.text, 0.07);
        let next_id = self
            .declarative
            .output()
            .id(&format!("nav-btn-{}", route_slug(self.active_route)));

        for entry in ENTRIES {
            if entry.status != PageStatus::Ready {
                continue;
            }
            let nav_id_name = format!("nav-btn-{}", route_slug(entry.route));
            let Some(id) = self.declarative.output().id(&nav_id_name) else {
                continue;
            };
            let is_active = Some(id) == next_id;
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                        let s = btn.style_mut();
                        if is_active {
                            s.normal.background = active_bg;
                            s.normal.text_color = palette.accent;
                            s.hover.background = active_bg;
                            s.hover.text_color = palette.accent;
                            s.focus.background = active_bg;
                            s.focus.text_color = palette.accent;
                            s.pressed.background = active_bg;
                            s.pressed.text_color = palette.accent;
                            s.font_weight = FontWeight::SEMIBOLD;
                        } else {
                            s.normal.background = palette.shell;
                            s.normal.text_color = palette.muted;
                            s.hover.background = hover_bg;
                            s.hover.text_color = palette.text;
                            s.focus.background = hover_bg;
                            s.focus.text_color = palette.text;
                            s.pressed.background = active_bg;
                            s.pressed.text_color = palette.accent;
                            s.font_weight = FontWeight::REGULAR;
                        }
                    }
                });
        }
        self.active_nav_btn_id = next_id;
    }

    fn sync_top_controls(&mut self) {
        let theme_idx = match self.theme_choice {
            ThemeChoice::Light => 0,
            ThemeChoice::Dark => 1,
            ThemeChoice::System => 2,
        };
        if let Some(id) = self.declarative.output().id("theme-selector") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                        && let Some(item) = seg.segments().get(theme_idx)
                    {
                        seg.set_selected(item.id);
                    }
                });
        }
        let motion_idx = self.motion_choice.index();
        if let Some(id) = self.declarative.output().id("motion-selector") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                        && let Some(item) = seg.segments().get(motion_idx)
                    {
                        seg.set_selected(item.id);
                    }
                });
        }
        let density_idx = usize::from(self.density == ThemeDensity::Compact);
        if let Some(id) = self.declarative.output().id("density-selector") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                        && let Some(item) = seg.segments().get(density_idx)
                    {
                        seg.set_selected(item.id);
                    }
                });
        }
        self.sync_wireframe_toggle_button();
    }

    fn expand_sidebar_for_route(&mut self, route: &str) {
        let Some(entry) = entry_by_route(route) else {
            return;
        };
        let cat_key = category_spec(entry.category).key;
        if let Some(nav_id) = self.declarative.output().id("sidebar-navigation") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(nav_id, |w| {
                    if let Some(collapse) = w.as_any_mut().downcast_mut::<Collapse>() {
                        let mut keys: Vec<String> = collapse
                            .active_keys()
                            .into_iter()
                            .map(str::to_owned)
                            .collect();
                        if !keys.iter().any(|k| k == cat_key) {
                            keys.push(cat_key.to_owned());
                            collapse.set_active_keys(keys.iter().map(String::as_str));
                        }
                    }
                });
        }
    }

    fn push_message(&mut self, text: impl Into<String>, kind: MessageKind) {
        let text = text.into();
        if let Some(msg_id) = self.declarative.output().id("studio-message") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(msg_id, |w| {
                    if let Some(messages) = w.as_any_mut().downcast_mut::<Message>() {
                        messages.open(MessageConfig::new(text.clone(), kind).closable(true));
                    }
                });
        }
    }

    fn set_modal_open(&mut self, which: &str, open: bool) -> bool {
        let key = match which {
            "basic" => "modal.basic.open",
            "confirm" => "modal.confirm.open",
            "locked" => "modal.locked.open",
            _ => return false,
        };
        self.declarative
            .view_model_mut()
            .insert(key.into(), UiValue::Bool(open));
        true
    }

    /// 动态切换「弹性与网格」页 UniformGridPanel 列数（调用 `UniformGridPanel::set_columns`）。
    pub fn set_demo_grid_columns(&mut self, columns: usize) -> bool {
        let Some(grid_id) = self.declarative.output().id("demo-uniform-grid") else {
            return false;
        };
        let mut ok = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(grid_id, |w| {
                if let Some(grid) = w.as_any_mut().downcast_mut::<UniformGridPanel>() {
                    ok = grid.set_columns(columns).is_ok();
                }
            });
        if ok {
            self.declarative.view_model_mut().insert(
                "demo.grid.readout".into(),
                UiValue::Text(format!("当前网格列数：{columns} 列（UniformGridPanel::set_columns）")),
            );
        }
        ok
    }

    pub fn set_drawer_open(&mut self, which: &str, open: bool) -> bool {
        let id_name = match which {
            "right" => "demo-drawer-right",
            "left" => "demo-drawer-left",
            _ => return false,
        };
        let Some(id) = self.declarative.output().id(id_name) else {
            return false;
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(drawer) = w.as_any_mut().downcast_mut::<Drawer>() {
                    drawer.set_open(open);
                    updated = true;
                }
            });
        if updated {
            self.declarative.view_model_mut().insert(
                "demo.drawer.readout".into(),
                UiValue::Text(if open {
                    format!("已打开 {which} 侧抽屉")
                } else {
                    format!("已关闭 {which} 侧抽屉")
                }),
            );
        }
        updated
    }

    fn widget_screen_bounds(&self, dom_id: &str) -> Option<math::Rect> {
        fn walk(widget: &dyn Widget, target: WidgetId, offset: Vec2) -> Option<math::Rect> {
            if widget.id() == target {
                let b = widget.bounds();
                if b.width() > 0.0 && b.height() > 0.0 {
                    return Some(math::Rect::from_min_max(b.min + offset, b.max + offset));
                }
                return None;
            }
            let child_offset = offset + widget.children_translation();
            let mut found = None;
            widget.visit_children(&mut |child| {
                if found.is_none() {
                    found = walk(child, target, child_offset);
                }
            });
            found
        }
        let target = self.declarative.output().id(dom_id)?;
        walk(self.declarative.runtime().scene().root(), target, Vec2::ZERO)
    }

    fn is_popover_visible(&self) -> bool {
        let Some(id) = self.declarative.output().id("demo-popover") else {
            return false;
        };
        self.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<Popover>()
                    .is_some_and(Popover::is_visible)
            })
            .unwrap_or(false)
    }

    fn is_popconfirm_visible(&self) -> bool {
        let Some(id) = self.declarative.output().id("demo-popconfirm") else {
            return false;
        };
        self.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<Popconfirm>()
                    .is_some_and(Popconfirm::is_visible)
            })
            .unwrap_or(false)
    }

    fn set_popover_open(&mut self, open: bool) -> bool {
        let Some(id) = self.declarative.output().id("demo-popover") else {
            return false;
        };
        let anchor = if open {
            self.widget_screen_bounds("demo-popover-trigger")
        } else {
            None
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(pop) = w.as_any_mut().downcast_mut::<Popover>() {
                    if open {
                        pop.set_anchor_rect(anchor);
                    }
                    pop.set_visible(open);
                    updated = true;
                }
            });
        updated
    }

    pub fn close_transient_overlays(&mut self) {
        let mut closed = false;
        if self.is_popover_visible() {
            closed |= self.set_popover_open(false);
        }
        if self.is_popconfirm_visible() {
            closed |= self.set_popconfirm_open(false);
        }
        if closed {
            self.declarative.view_model_mut().insert(
                "demo.popover.readout".into(),
                UiValue::Text("等待触发 Popover / Popconfirm".into()),
            );
        }
    }

    fn refresh_anchored_overlays(&mut self) {
        if self.is_popover_visible() {
            let anchor = self.widget_screen_bounds("demo-popover-trigger");
            if let Some(id) = self.declarative.output().id("demo-popover") {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        if let Some(pop) = w.as_any_mut().downcast_mut::<Popover>() {
                            pop.set_anchor_rect(anchor);
                        }
                    });
            }
        }
        if self.is_popconfirm_visible() {
            let anchor = self.widget_screen_bounds("demo-popconfirm-trigger");
            if let Some(id) = self.declarative.output().id("demo-popconfirm") {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        if let Some(pc) = w.as_any_mut().downcast_mut::<Popconfirm>() {
                            pc.set_anchor_rect(anchor);
                        }
                    });
            }
        }
    }

    fn reset_button_loading(&mut self) {
        self.button_loading = false;
        if let Some(btn_id) = self.declarative.output().id("demo-loading-btn") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(btn_id, |w| {
                    if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                        btn.set_loading(false);
                    }
                });
        }
        self.declarative.view_model_mut().insert(
            "demo.button.loading_text".into(),
            UiValue::Text("加载状态：空闲".into()),
        );
    }

    fn configure_demo_viewport(&mut self) {
        let Some(vp_id) = self.declarative.output().id("demo-image-viewport") else {
            return;
        };
        let accent = self.declarative.theme().palette.accent;
        let border = self.declarative.theme().palette.border;
        let guide_line = math::Color32::from_rgba_unmultiplied(border.r(), border.g(), border.b(), 140);
        let cross_line = math::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150);
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(vp_id, |w| {
                if let Some(vp) = w.as_any_mut().downcast_mut::<ImageViewport>() {
                    vp.set_checkerboard(true);
                    vp.set_theme_background(Some(|theme| theme.palette.field));
                    let b = vp.bounds();
                    let width = if b.width() > 32.0 { b.width() } else { 960.0 };
                    let height = if b.height() > 32.0 { b.height() } else { 320.0 };
                    let cx = width * 0.5;
                    let cy = height * 0.5;
                    vp.set_guides(vec![
                        ViewportGuide {
                            points: vec![Vec2::new(width / 3.0, 0.0), Vec2::new(width / 3.0, height)],
                            color: guide_line,
                            width: 1.0,
                        },
                        ViewportGuide {
                            points: vec![
                                Vec2::new(width * 2.0 / 3.0, 0.0),
                                Vec2::new(width * 2.0 / 3.0, height),
                            ],
                            color: guide_line,
                            width: 1.0,
                        },
                        ViewportGuide {
                            points: vec![Vec2::new(0.0, height / 3.0), Vec2::new(width, height / 3.0)],
                            color: guide_line,
                            width: 1.0,
                        },
                        ViewportGuide {
                            points: vec![
                                Vec2::new(0.0, height * 2.0 / 3.0),
                                Vec2::new(width, height * 2.0 / 3.0),
                            ],
                            color: guide_line,
                            width: 1.0,
                        },
                        ViewportGuide {
                            points: vec![Vec2::new(cx - 14.0, cy), Vec2::new(cx + 14.0, cy)],
                            color: cross_line,
                            width: 1.25,
                        },
                        ViewportGuide {
                            points: vec![Vec2::new(cx, cy - 14.0), Vec2::new(cx, cy + 14.0)],
                            color: cross_line,
                            width: 1.25,
                        },
                    ]);
                }
            });
    }

    fn toggle_popover(&mut self) -> bool {
        let next = !self.is_popover_visible();
        if next && self.is_popconfirm_visible() {
            self.set_popconfirm_open(false);
        }
        if !self.set_popover_open(next) {
            return false;
        }
        self.declarative.view_model_mut().insert(
            "demo.popover.readout".into(),
            UiValue::Text(if next {
                "Popover 气泡已展开".into()
            } else {
                "Popover 气泡已收起".into()
            }),
        );
        true
    }

    pub fn set_popconfirm_open(&mut self, open: bool) -> bool {
        if open && self.is_popover_visible() {
            self.set_popover_open(false);
        }
        let Some(id) = self.declarative.output().id("demo-popconfirm") else {
            return false;
        };
        let anchor = if open {
            self.widget_screen_bounds("demo-popconfirm-trigger")
        } else {
            None
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(pc) = w.as_any_mut().downcast_mut::<Popconfirm>() {
                    if open {
                        pc.set_anchor_rect(anchor);
                    }
                    pc.set_visible(open);
                    updated = true;
                }
            });
        if updated && open {
            self.declarative.view_model_mut().insert(
                "demo.popover.readout".into(),
                UiValue::Text("等待 Popconfirm 二次确认...".into()),
            );
        }
        updated
    }

    fn seed_demo_logs(&mut self) {
        let _ = self.append_demo_log(LogKind::Info, "EUI Studio Phase 3 控制台已就绪");
        let _ = self.append_demo_log(LogKind::Success, "eui_components 声明式工厂注册完成");
        let _ = self.append_demo_log(LogKind::Pending, "shader.compile: pbr_standard.wgsl (12ms)");
    }

    /// 切换示例 Workbench 区域显隐（调用 `Workbench::set_region_visible`）。
    pub fn toggle_workbench_region(&mut self, which: &str) -> bool {
        let (region, next, label) = match which {
            "primary" => {
                self.wb_primary_visible = !self.wb_primary_visible;
                (WorkbenchRegion::PrimarySideBar, self.wb_primary_visible, "主侧栏")
            }
            "secondary" => {
                self.wb_secondary_visible = !self.wb_secondary_visible;
                (WorkbenchRegion::SecondarySideBar, self.wb_secondary_visible, "次侧栏")
            }
            "panel" => {
                self.wb_panel_visible = !self.wb_panel_visible;
                (WorkbenchRegion::Panel, self.wb_panel_visible, "底部面板")
            }
            _ => return false,
        };
        let Some(wb_id) = self.declarative.output().id("demo-workbench") else {
            return false;
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(wb_id, |w| {
                if let Some(wb) = w.as_any_mut().downcast_mut::<Workbench>() {
                    wb.set_region_visible(region, next);
                    updated = true;
                }
            });
        if updated {
            self.declarative.view_model_mut().insert(
                "demo.workbench.readout".into(),
                UiValue::Text(format!(
                    "{label}：{}（主={} · 次={} · 底={}）",
                    if next { "已展开" } else { "已折叠" },
                    if self.wb_primary_visible { "开" } else { "关" },
                    if self.wb_secondary_visible { "开" } else { "关" },
                    if self.wb_panel_visible { "开" } else { "关" },
                )),
            );
        }
        updated
    }

    /// 处理 `demo:wb:*` 全部交互演练命令并同步状态读数。
    pub fn handle_workbench_demo(&mut self, action: &str) -> bool {
        if let Some(which) = action.strip_prefix("toggle-") {
            match which {
                "primary" | "secondary" | "panel" => return self.toggle_workbench_region(which),
                "activity" | "title" | "status" => {
                    let region = match which {
                        "activity" => WorkbenchRegion::ActivityBar,
                        "title" => WorkbenchRegion::TitleBar,
                        _ => WorkbenchRegion::StatusBar,
                    };
                    let label = match which {
                        "activity" => "活动栏",
                        "title" => "标题栏",
                        _ => "状态栏",
                    };
                    return self.mutate_demo_workbench(|wb| {
                        let state = wb.layout_state();
                        let visible = match region {
                            WorkbenchRegion::ActivityBar => state.activity_bar_visible,
                            WorkbenchRegion::TitleBar => state.title_bar_visible,
                            WorkbenchRegion::StatusBar => state.status_bar_visible,
                            WorkbenchRegion::PrimarySideBar => state.primary_side_bar_visible,
                            WorkbenchRegion::SecondarySideBar => state.secondary_side_bar_visible,
                            WorkbenchRegion::Panel => state.panel_visible,
                            WorkbenchRegion::Editor => true,
                        };
                        wb.set_region_visible(region, !visible);
                        format!("{label}：{}", if !visible { "已显示" } else { "已隐藏" })
                    });
                }
                "centered" => {
                    return self.mutate_demo_workbench(|wb| {
                        let next = !wb.layout_state().centered_layout;
                        wb.set_centered_layout(next);
                        format!("居中编辑区：{}", if next { "开启" } else { "关闭" })
                    });
                }
                "max-secondary" => {
                    return self.mutate_demo_workbench(|wb| {
                        let next = !wb.layout_state().secondary_side_bar_maximized;
                        wb.set_secondary_side_bar_maximized(next);
                        format!("副侧栏最大化：{}", if next { "开启" } else { "退出" })
                    });
                }
                "max-panel" => {
                    return self.mutate_demo_workbench(|wb| {
                        let next = !wb.layout_state().panel_maximized;
                        wb.set_panel_maximized(next);
                        format!("底部面板最大化：{}", if next { "开启" } else { "退出" })
                    });
                }
                "splitter-style" => {
                    return self.mutate_demo_workbench(|wb| {
                        let next = match wb.style().splitter_style {
                            WorkbenchSplitterStyle::Dots => WorkbenchSplitterStyle::Line,
                            WorkbenchSplitterStyle::Line => WorkbenchSplitterStyle::Dots,
                        };
                        wb.apply_style_patch(WorkbenchStylePatch {
                            splitter_style: Some(next),
                            ..Default::default()
                        });
                        format!(
                            "分隔条风格：{}",
                            match next {
                                WorkbenchSplitterStyle::Dots => "Dots（3 点抓手）",
                                WorkbenchSplitterStyle::Line => "Line（极简 1px 细线）",
                            }
                        )
                    });
                }
                "keymap" => {
                    return self.mutate_demo_workbench(|wb| {
                        if wb.keymap().enabled {
                            wb.set_keymap(WorkbenchKeymap::disabled());
                            "内建 Keymap：已禁用".into()
                        } else {
                            wb.set_keymap(WorkbenchKeymap::default());
                            "内建 Keymap：已启用（Cmd/Ctrl+B, J, Alt+B, Esc）".into()
                        }
                    });
                }
                "status-items" => {
                    return self.mutate_demo_workbench(|wb| {
                        let bar = wb.bottom_bar_mut();
                        if bar.items().is_empty() {
                            bar.set_items(vec![
                                StatusBarItem::new("branch", "rvm1230", StatusBarAlignment::Left)
                                    .with_priority(100)
                                    .with_tooltip("当前分支"),
                                StatusBarItem::new("diag", "0 Errors · 0 Warnings", StatusBarAlignment::Left)
                                    .with_priority(40)
                                    .with_action("diag.open"),
                                StatusBarItem::new("pos", "Ln 1, Col 1", StatusBarAlignment::Right)
                                    .with_priority(60),
                                StatusBarItem::new("enc", "UTF-8", StatusBarAlignment::Right)
                                    .with_priority(80)
                                    .with_tooltip("选择文件编码")
                                    .with_action("encoding.pick"),
                            ]);
                            "状态栏模式：结构化 StatusBarItem（优先级自动折叠）".into()
                        } else {
                            bar.clear_items();
                            "状态栏模式：旧字符串 / 自定义 Slot".into()
                        }
                    });
                }
                _ => return false,
            }
        }
        match action {
            "flip-side" => self.mutate_demo_workbench(|wb| {
                let next = match wb.layout_state().primary_side {
                    WorkbenchSide::Left => WorkbenchSide::Right,
                    WorkbenchSide::Right => WorkbenchSide::Left,
                };
                wb.set_primary_side(next);
                format!(
                    "主侧栏位置：{}",
                    match next {
                        WorkbenchSide::Left => "左侧",
                        WorkbenchSide::Right => "右侧",
                    }
                )
            }),
            "cycle-panel-pos" => self.mutate_demo_workbench(|wb| {
                let next = match wb.layout_state().panel_position {
                    WorkbenchPanelPosition::Bottom => WorkbenchPanelPosition::Left,
                    WorkbenchPanelPosition::Left => WorkbenchPanelPosition::Right,
                    WorkbenchPanelPosition::Right => WorkbenchPanelPosition::Bottom,
                };
                wb.set_panel_position(next);
                format!(
                    "面板停靠方向：{}",
                    match next {
                        WorkbenchPanelPosition::Bottom => "底部",
                        WorkbenchPanelPosition::Left => "左侧",
                        WorkbenchPanelPosition::Right => "右侧",
                    }
                )
            }),
            "key-b" => self.mutate_demo_workbench(|wb| {
                let update = wb.handle_key_chord(WorkbenchKeyChord::primary('b'));
                if update.actions.is_empty() {
                    "Keymap 已禁用，忽略 Cmd/Ctrl+B".into()
                } else {
                    "触发 Cmd/Ctrl+B → 切换主侧栏".into()
                }
            }),
            "key-j" => self.mutate_demo_workbench(|wb| {
                let update = wb.handle_key_chord(WorkbenchKeyChord::primary('j'));
                if update.actions.is_empty() {
                    "Keymap 已禁用，忽略 Cmd/Ctrl+J".into()
                } else {
                    "触发 Cmd/Ctrl+J → 切换底部面板".into()
                }
            }),
            "key-alt-b" => self.mutate_demo_workbench(|wb| {
                let update = wb.handle_key_chord(WorkbenchKeyChord::primary_alt('b'));
                if update.actions.is_empty() {
                    "Keymap 已禁用，忽略 Cmd/Ctrl+Alt+B".into()
                } else {
                    "触发 Cmd/Ctrl+Alt+B → 切换副侧栏".into()
                }
            }),
            "key-esc" => self.mutate_demo_workbench(|wb| {
                let update = wb.handle_shortcut(WorkbenchShortcut::Escape);
                if update.layout_requested {
                    "触发 Escape → 已按级联顺序退出当前模式".into()
                } else {
                    "触发 Escape（当前无拖拽/最大化可退出）".into()
                }
            }),
            "reset" => self.mutate_demo_workbench(|wb| {
                wb.set_primary_side(WorkbenchSide::Left);
                wb.set_panel_position(WorkbenchPanelPosition::Bottom);
                wb.set_centered_layout(false);
                wb.set_panel_maximized(false);
                wb.set_secondary_side_bar_maximized(false);
                wb.set_region_visible(WorkbenchRegion::TitleBar, true);
                wb.set_region_visible(WorkbenchRegion::ActivityBar, true);
                wb.set_region_visible(WorkbenchRegion::PrimarySideBar, true);
                wb.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
                wb.set_region_visible(WorkbenchRegion::Panel, true);
                wb.set_region_visible(WorkbenchRegion::StatusBar, true);
                wb.set_keymap(WorkbenchKeymap::default());
                wb.apply_style_patch(WorkbenchStylePatch {
                    splitter_style: Some(WorkbenchSplitterStyle::Dots),
                    ..Default::default()
                });
                "工作台已还原默认布局与样式".into()
            }),
            _ => false,
        }
    }

    fn mutate_demo_workbench(&mut self, f: impl FnOnce(&mut Workbench) -> String) -> bool {
        let Some(wb_id) = self.declarative.output().id("demo-workbench") else {
            return false;
        };
        let mut msg = None;
        let mut state_sync = None;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(wb_id, |w| {
                if let Some(wb) = w.as_any_mut().downcast_mut::<Workbench>() {
                    msg = Some(f(wb));
                    let s = wb.layout_state();
                    state_sync = Some((
                        s.primary_side_bar_visible,
                        s.secondary_side_bar_visible,
                        s.panel_visible,
                        s.panel_maximized,
                        s.secondary_side_bar_maximized,
                        wb.style().splitter_style,
                    ));
                }
            });
        if let (Some(msg), Some((p, sec, pan, pmax, smax, sstyle))) = (msg, state_sync) {
            self.wb_primary_visible = p;
            self.wb_secondary_visible = sec;
            self.wb_panel_visible = pan;
            let style_label = match sstyle {
                WorkbenchSplitterStyle::Dots => "Dots",
                WorkbenchSplitterStyle::Line => "Line",
            };
            self.declarative.view_model_mut().insert(
                "demo.workbench.readout".into(),
                UiValue::Text(format!(
                    "{msg}（主={} · 次={} · 底={} · 面板Max={} · 副Max={} · 分隔条={style_label}）",
                    if p { "开" } else { "关" },
                    if sec { "开" } else { "关" },
                    if pan { "开" } else { "关" },
                    if pmax { "开" } else { "关" },
                    if smax { "开" } else { "关" },
                )),
            );
            return true;
        }
        false
    }

    /// 切换示例 Inspector 只读锁定状态（调用 `Inspector::set_locked`）。
    pub fn toggle_inspector_lock(&mut self) -> bool {
        let Some(id) = self.declarative.output().id("demo-inspector") else {
            return false;
        };
        let mut locked = false;
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(insp) = w.as_any_mut().downcast_mut::<Inspector>() {
                    locked = !insp.is_locked();
                    insp.set_locked(locked);
                    updated = true;
                }
            });
        if updated {
            self.declarative.view_model_mut().insert(
                "demo.inspector.readout".into(),
                UiValue::Text(if locked {
                    "Inspector 已锁定（只读保护模式）".into()
                } else {
                    "Inspector 已解锁（可编辑属性）".into()
                }),
            );
        }
        updated
    }

    /// 向控制台示例 LogView 追加一条日志记录。
    pub fn append_demo_log(&mut self, kind: LogKind, message: impl Into<String>) -> bool {
        let Some(id) = self.declarative.output().id("demo-log-view") else {
            return false;
        };
        self.log_seq += 1;
        let seq = self.log_seq;
        let text = message.into();
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(lv) = w.as_any_mut().downcast_mut::<LogView>() {
                    lv.append(LogEntry::new(seq, kind, text.clone()));
                    updated = true;
                }
            });
        if updated {
            self.declarative.view_model_mut().insert(
                "demo.console.readout".into(),
                UiValue::Text(format!("日志总数：{seq} · 最新：{text}")),
            );
        }
        updated
    }

    /// 切换 ProjectBrowser 的 Tiles / List 视图模式。
    pub fn set_project_view_mode(&mut self, mode: ProjectBrowserViewMode) -> bool {
        let Some(id) = self.declarative.output().id("demo-project-browser") else {
            return false;
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                if let Some(pb) = w.as_any_mut().downcast_mut::<ProjectBrowser>() {
                    pb.set_view_mode(mode);
                    updated = true;
                }
            });
        if updated {
            let label = match mode {
                ProjectBrowserViewMode::Tiles => "网格视图 (Tiles)",
                ProjectBrowserViewMode::List => "列表视图 (List)",
            };
            self.declarative.view_model_mut().insert(
                "demo.project.readout".into(),
                UiValue::Text(format!("当前视图模式：{label}")),
            );
        }
        updated
    }

    /// 切换实验室页 MathFormula 绑定的 LaTeX 公式预设。
    pub fn set_lab_formula(&mut self, preset: &str) -> bool {
        let tex = match preset {
            "gaussian" => r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}",
            "euler" => r"e^{i\pi} + 1 = 0",
            "quadratic" => r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
            "aligned" => r"\begin{aligned}y&=x^2-2x-3\\&=(x-1)^2-4\\&=(x+1)(x-3)\end{aligned}",
            "cases" => r"f(x)=\begin{cases}x^2&x\geq0\\-x&x<0\end{cases}",
            "error" => r"x=\frac{1}{",
            _ => return false,
        };
        self.declarative
            .view_model_mut()
            .insert("demo.lab.formula".into(), UiValue::Text(tex.into()));
        true
    }

    pub fn set_svg_gallery_zoom(&mut self, zoom: f32) -> bool {
        let Some(id) = self.declarative.output().id("demo-svg-gallery") else {
            return false;
        };
        let mut updated = false;
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(gallery) = w
                    .as_any_mut()
                    .downcast_mut::<crate::studio_widgets::StudioSvgGallery>()
                {
                    gallery.set_zoom(zoom);
                    updated = true;
                }
            });
        updated
    }

    fn sync_checkbox_group_visual(&mut self) -> bool {
        let vm = self.declarative.view_model();
        let all_now = matches!(vm.get("demo.checkbox.all"), Some(UiValue::Bool(true)));
        let mut macos = matches!(vm.get("demo.checkbox.macos"), Some(UiValue::Bool(true)));
        let mut web = matches!(vm.get("demo.checkbox.web"), Some(UiValue::Bool(true)));
        let mut linux = matches!(vm.get("demo.checkbox.linux"), Some(UiValue::Bool(true)));
        let mut dirty = false;

        if all_now != self.cb_all_prev {
            macos = all_now;
            web = all_now;
            linux = all_now;
            let vm_mut = self.declarative.view_model_mut();
            vm_mut.insert("demo.checkbox.macos".into(), UiValue::Bool(macos));
            vm_mut.insert("demo.checkbox.web".into(), UiValue::Bool(web));
            vm_mut.insert("demo.checkbox.linux".into(), UiValue::Bool(linux));
            dirty = true;
        }

        let count = usize::from(macos) + usize::from(web) + usize::from(linux);
        let checked = count == 3;
        let indeterminate = count > 0 && count < 3;
        self.cb_all_prev = checked;

        let readout = format!("已选平台：{count} / 3");
        let vm_mut = self.declarative.view_model_mut();
        if !matches!(vm_mut.get("demo.checkbox.all"), Some(UiValue::Bool(v)) if *v == checked) {
            vm_mut.insert("demo.checkbox.all".into(), UiValue::Bool(checked));
            dirty = true;
        }
        if !matches!(vm_mut.get("demo.checkbox.group_readout"), Some(UiValue::Text(v)) if v == &readout)
        {
            vm_mut.insert("demo.checkbox.group_readout".into(), UiValue::Text(readout));
            dirty = true;
        }

        if let Some(cb_id) = self.declarative.output().id("demo-cb-all") {
            let current = self
                .declarative
                .runtime()
                .scene()
                .with_widget_as::<Checkbox, _>(cb_id, |cb| {
                    (cb.is_checked(), cb.is_indeterminate())
                });
            if let Some((cur_checked, cur_indet)) = current
                && (cur_checked != checked || cur_indet != indeterminate)
            {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure_as::<Checkbox, _>(cb_id, |cb| {
                        if cur_checked != checked {
                            cb.set_checked(checked);
                        }
                        if cur_indet != indeterminate {
                            cb.set_indeterminate(indeterminate);
                        }
                    });
                dirty = true;
            }
        }
        dirty
    }

    pub(crate) fn handle_command(&mut self, command: &str) -> bool {
        if command == "debug:wireframe-toggle" {
            self.set_mesh_wireframe(!self.mesh_wireframe);
            return true;
        }
        if let Some(insp_cmd) = command.strip_prefix("inspect:") {
            return self.handle_inspect_command(insp_cmd);
        }
        if let Some(route) = command.strip_prefix("nav:") {
            return self.navigate_to_route(route);
        }
        if let Some(snippet_key) = command.strip_prefix("copy:") {
            if let Some(snippet) = snippet_for_key(snippet_key) {
                self.clipboard_pending = Some(snippet.to_owned());
                self.push_message("代码片段已复制到剪贴板", MessageKind::Success);
                return true;
            }
            return false;
        }
        if let Some(icon_ref) = command.strip_prefix("copy-icon:") {
            self.clipboard_pending = Some(icon_ref.to_owned());
            self.declarative.view_model_mut().insert(
                "demo.icon.selected".into(),
                UiValue::Text(format!("已复制路径：{icon_ref}")),
            );
            self.push_message(format!("已复制图标路径：{icon_ref}"), MessageKind::Success);
            return true;
        }
        if let Some(btn_label) = command.strip_prefix("demo:button:") {
            if btn_label == "toggle-loading" {
                self.button_loading = !self.button_loading;
                if let Some(btn_id) = self.declarative.output().id("demo-loading-btn") {
                    let loading = self.button_loading;
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(btn_id, |w| {
                            if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                                btn.set_loading(loading);
                            }
                        });
                }
                self.declarative.view_model_mut().insert(
                    "demo.button.loading_text".into(),
                    UiValue::Text(if self.button_loading {
                        "加载中（点击「重置加载态」或切换页面重置）".into()
                    } else {
                        "加载状态：空闲".into()
                    }),
                );
                return true;
            }
            if btn_label == "reset-loading" {
                self.reset_button_loading();
                return true;
            }
            if btn_label == "form-validate" {
                if let Some(form_id) = self.declarative.output().id("demo-validation-form") {
                    let valid = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(form_id, |w| {
                            w.as_any_mut()
                                .downcast_mut::<eui::Form>()
                                .map(|form| {
                                    form.validate_with(|key, child| {
                                        let text = child
                                            .as_any()
                                            .downcast_ref::<eui::TextInput>()
                                            .map(|input| input.text().trim())
                                            .unwrap_or("");
                                        match key {
                                            "username" if text.chars().count() < 3 => {
                                                Some("用户名至少需要 3 个字符".into())
                                            }
                                            "email" if !text.contains('@') || !text.contains('.') => {
                                                Some("请输入有效邮箱地址".into())
                                            }
                                            _ => None,
                                        }
                                    })
                                })
                                .unwrap_or(true)
                        })
                        .unwrap_or(true);
                    self.push_message(
                        if valid {
                            "表单校验通过"
                        } else {
                            "请修正标红的表单字段"
                        },
                        if valid {
                            MessageKind::Success
                        } else {
                            MessageKind::Warning
                        },
                    );
                }
                return true;
            }
            if btn_label == "form-clear" {
                if let Some(form_id) = self.declarative.output().id("demo-validation-form") {
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(form_id, |w| {
                            if let Some(form) = w.as_any_mut().downcast_mut::<eui::Form>() {
                                form.clear_errors();
                            }
                        });
                }
                return true;
            }
            if btn_label == "tg-sort-name" || btn_label == "tg-sort-type" || btn_label == "tg-sort-reset" {
                if let Some(grid_id) = self.declarative.output().id("demo-tree-grid") {
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(grid_id, |w| {
                            if let Some(grid) = w.as_any_mut().downcast_mut::<eui::TreeGrid>() {
                                match btn_label {
                                    "tg-sort-name" => {
                                        grid.toggle_sort(0);
                                    }
                                    "tg-sort-type" => {
                                        grid.toggle_sort(1);
                                    }
                                    _ => {
                                        grid.set_sort(0, eui::TreeGridSortOrder::None);
                                    }
                                }
                            }
                        });
                }
                return true;
            }
            if btn_label == "tg-filter-glass" || btn_label == "tg-filter-clear" {
                if let Some(grid_id) = self.declarative.output().id("demo-tree-grid") {
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(grid_id, |w| {
                            if let Some(grid) = w.as_any_mut().downcast_mut::<eui::TreeGrid>() {
                                if btn_label == "tg-filter-glass" {
                                    grid.set_filter("Glass");
                                } else {
                                    grid.clear_filter();
                                }
                            }
                        });
                }
                return true;
            }
            if btn_label == "toggle-window" {
                if let Some(win_id) = self.declarative.output().id("demo-floating-window") {
                    let viewport = self.last_size;
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(win_id, |w| {
                            if let Some(win) = w.as_any_mut().downcast_mut::<eui::Window>() {
                                let next_open = !win.is_open();
                                if next_open {
                                    if let Some(vp) = viewport {
                                        let size = win.size();
                                        let pos = win.position();
                                        let margin = 16.0;
                                        let max_x = (vp.x - size.x - margin).max(margin);
                                        let max_y = (vp.y - size.y - margin).max(margin);
                                        let clamped = Vec2::new(
                                            pos.x.clamp(margin, max_x),
                                            pos.y.clamp(margin, max_y),
                                        );
                                        if clamped != pos {
                                            win.set_position(clamped);
                                        }
                                    }
                                }
                                win.set_open(next_open);
                            }
                        });
                }
                return true;
            }
            if btn_label == "toggle-ctx-menu" {
                if let Some(menu_id) = self.declarative.output().id("demo-standalone-ctx-menu") {
                    let vp_size = self.last_size.unwrap_or(Vec2::new(1600.0, 1000.0));
                    let viewport = math::Rect::from_min_max(Vec2::ZERO, vp_size);
                    let pos = Vec2::new(
                        (vp_size.x * 0.55).clamp(24.0, (vp_size.x - 24.0).max(24.0)),
                        (vp_size.y * 0.45).clamp(24.0, (vp_size.y - 24.0).max(24.0)),
                    );
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(menu_id, |w| {
                            if let Some(menu) = w.as_any_mut().downcast_mut::<eui::ContextMenu>() {
                                if menu.is_visible() {
                                    menu.set_visible(false);
                                } else {
                                    menu.open_at(pos, viewport);
                                }
                            }
                        });
                }
                return true;
            }
            match btn_label {
                "DividerEdit" => self.push_message("已触发行内操作：编辑", MessageKind::Info),
                "DividerCopy" => self.push_message("已触发行内操作：复制", MessageKind::Success),
                "DividerDelete" => self.push_message("已触发行内操作：删除", MessageKind::Warning),
                "EmptyCreate" => self.push_message("已触发空状态操作：新建资源", MessageKind::Success),
                _ => {}
            }
            self.declarative.view_model_mut().insert(
                "demo.button.state".into(),
                UiValue::Text(format!("最近点击：{btn_label}")),
            );
            return true;
        }
        if let Some(hero_cmd) = command.strip_prefix("plot:hero:") {
            let preset = if hero_cmd == "reset" {
                "classic"
            } else {
                hero_cmd
            };
            apply_plot_preset(&mut self.declarative, "hero-plot", preset, 1.0, true, true);
            return true;
        }
        if let Some(quad_cmd) = command.strip_prefix("plot:quad:") {
            let (a, b, c) = match quad_cmd {
                "up" => (0.5, 0.0, -2.0),
                "down" => (-0.5, 0.0, 3.0),
                "tangent" => (0.5, -2.0, 2.0),
                "none" => (0.5, 0.0, 1.5),
                "linear" => (0.0, 1.0, -1.0),
                "reset" => (self.plot_a, self.plot_b, self.plot_c),
                _ => (self.plot_a, self.plot_b, self.plot_c),
            };
            self.plot_a = a;
            self.plot_b = b;
            self.plot_c = c;
            let vm = self.declarative.view_model_mut();
            vm.insert("demo.plot.a".into(), UiValue::Number(a));
            vm.insert("demo.plot.b".into(), UiValue::Number(b));
            vm.insert("demo.plot.c".into(), UiValue::Number(c));
            apply_quadratic_plot(
                &mut self.declarative,
                self.plot_a,
                self.plot_b,
                self.plot_c,
                self.plot_show_ref,
                self.plot_show_kp,
                self.plot_tick_axes,
                quad_cmd == "reset",
            );
            return true;
        }
        if let Some(main_cmd) = command.strip_prefix("plot:main:") {
            let reset = main_cmd == "reset";
            if !reset {
                self.plot_preset = match main_cmd {
                    "damped" => "damped",
                    "gaussian" => "gaussian",
                    _ => "harmonic",
                };
            }
            apply_plot_preset(
                &mut self.declarative,
                "demo-main-plot",
                self.plot_preset,
                self.plot_freq,
                self.plot_tick_axes,
                true,
            );
            self.declarative.view_model_mut().insert(
                "demo.plot.readout".into(),
                UiValue::Text(format!(
                    "预设：{} · ω = {:.1}",
                    self.plot_preset, self.plot_freq
                )),
            );
            return true;
        }
        if let Some(prog_cmd) = command.strip_prefix("demo:progress:") {
            let current = match self.declarative.view_model().get("demo.progress.value") {
                Some(UiValue::Number(v)) => *v,
                _ => 64.0,
            };
            let next = match prog_cmd {
                "dec" => (current - 10.0).clamp(0.0, 100.0),
                "inc" => (current + 10.0).clamp(0.0, 100.0),
                "full" => 100.0,
                _ => current,
            };
            self.declarative
                .view_model_mut()
                .insert("demo.progress.value".into(), UiValue::Number(next));
            sync_demo_readouts(&mut self.declarative);
            return true;
        }
        if let Some(msg_cmd) = command.strip_prefix("demo:msg:") {
            self.msg_count += 1;
            let n = self.msg_count;
            match msg_cmd {
                "info" => self.push_message(format!("Info #{n} · 声明式通知已送达"), MessageKind::Info),
                "success" => self.push_message(format!("Success #{n} · 配置已保存"), MessageKind::Success),
                "warning" => self.push_message(format!("Warning #{n} · 检测到未提交修改"), MessageKind::Warning),
                "error" => self.push_message(format!("Error #{n} · 模拟网络请求超时"), MessageKind::Error),
                "burst" => {
                    self.push_message("队列通知 1/3 · 正在校验 XML 节点", MessageKind::Info);
                    self.push_message("队列通知 2/3 · Theme Token 解析完成", MessageKind::Warning);
                    self.push_message("队列通知 3/3 · 渲染管线就绪", MessageKind::Success);
                }
                _ => {}
            }
            self.declarative.view_model_mut().insert(
                "demo.message.readout".into(),
                UiValue::Text(format!("累计触发提示：{} 次", self.msg_count)),
            );
            return true;
        }
        if let Some(modal_cmd) = command.strip_prefix("modal:") {
            let mut parts = modal_cmd.split(':');
            let verb = parts.next().unwrap_or("");
            let which = parts.next().unwrap_or("");
            match verb {
                "open" => {
                    if !self.set_modal_open(which, true) {
                        return false;
                    }
                    self.modal_count += 1;
                    self.declarative.view_model_mut().insert(
                        "demo.modal.readout".into(),
                        UiValue::Text(format!("已打开 {which} 对话框（累计 {} 次）", self.modal_count)),
                    );
                    return true;
                }
                "close" => {
                    return self.set_modal_open(which, false);
                }
                "confirm" => {
                    if !self.set_modal_open(which, false) {
                        return false;
                    }
                    self.push_message(format!("已确认 {which} 对话框操作"), MessageKind::Success);
                    return true;
                }
                _ => {}
            }
        }
        if let Some(bc_node) = command.strip_prefix("demo:bc:") {
            self.declarative.view_model_mut().insert(
                "demo.breadcrumb.readout".into(),
                UiValue::Text(format!("最近点击面包屑节点：{bc_node}")),
            );
            return true;
        }
        if let Some(collapse_cmd) = command.strip_prefix("demo:collapse:") {
            match collapse_cmd {
                "default" => self.push_message("已触发折叠面板内「默认操作按钮」", MessageKind::Info),
                "primary" => self.push_message("已触发折叠面板内「主要操作按钮」", MessageKind::Success),
                _ => return false,
            }
            return true;
        }
        if let Some(ux_cmd) = command.strip_prefix("demo:ux:") {
            match ux_cmd {
                "restore-alerts" => {
                    for id_name in ["demo-alert-warn", "demo-alert-err"] {
                        if let Some(id) = self.declarative.output().id(id_name) {
                            let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                                if let Some(alert) = w.as_any_mut().downcast_mut::<eui::Alert>() {
                                    alert.set_open(true);
                                }
                            });
                        }
                    }
                    self.push_message("已恢复可关闭提示横幅", MessageKind::Info);
                    return true;
                }
                "restore-tags" => {
                    if let Some(id) = self.declarative.output().id("demo-tag-closable") {
                        let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                            if let Some(tag) = w.as_any_mut().downcast_mut::<eui::Tag>() {
                                tag.set_open(true);
                            }
                        });
                    }
                    if let Some(id) = self.declarative.output().id("demo-tag-selected") {
                        let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                            if let Some(tag) = w.as_any_mut().downcast_mut::<eui::Tag>() {
                                tag.set_selected(true);
                            }
                        });
                    }
                    if let Some(id) = self.declarative.output().id("demo-tag-clickable") {
                        let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                            if let Some(tag) = w.as_any_mut().downcast_mut::<eui::Tag>() {
                                tag.set_selected(false);
                            }
                        });
                    }
                    self.push_message("已恢复标签默认状态", MessageKind::Info);
                    return true;
                }
                _ => return false,
            }
        }
        if let Some(badge_cmd) = command.strip_prefix("demo:badge:") {
            if badge_cmd == "static42" {
                self.push_message("静态计数徽标：固定显示 42 条", MessageKind::Info);
                return true;
            }
            if badge_cmd == "overflow99" {
                self.push_message("上限封顶徽标：实际 120 条，overflow-count=99 显示为 99+", MessageKind::Info);
                return true;
            }
            let current = match self.declarative.view_model().get("demo.badge.count") {
                Some(UiValue::Number(v)) => *v,
                _ => 5.0,
            };
            let next = match badge_cmd {
                "inc" => (current + 1.0).min(99.0),
                "dec" => (current - 1.0).max(0.0),
                "zero" => 0.0,
                _ => current,
            };
            self.declarative
                .view_model_mut()
                .insert("demo.badge.count".into(), UiValue::Number(next));
            sync_demo_readouts(&mut self.declarative);
            return true;
        }
        if let Some(drawer_cmd) = command.strip_prefix("drawer:") {
            let mut parts = drawer_cmd.split(':');
            let verb = parts.next().unwrap_or("");
            let which = parts.next().unwrap_or("");
            return match verb {
                "open" => self.set_drawer_open(which, true),
                "close" => self.set_drawer_open(which, false),
                _ => false,
            };
        }
        if command == "overlay:toggle:popover" {
            return self.toggle_popover();
        }
        if command == "overlay:open:popconfirm" {
            return self.set_popconfirm_open(true);
        }
        if let Some(wb_cmd) = command.strip_prefix("demo:wb:") {
            return self.handle_workbench_demo(wb_cmd);
        }
        if command == "demo:inspector:toggle-lock" {
            return self.toggle_inspector_lock();
        }
        if let Some(vp_cmd) = command.strip_prefix("demo:vp:") {
            let desc = match vp_cmd {
                "move" => {
                    self.vp_active_tool = "平移 Gizmo (W)";
                    "当前工具：平移 Gizmo (W)".to_owned()
                }
                "rotate" => {
                    self.vp_active_tool = "旋转 Gizmo (E)";
                    "当前工具：旋转 Gizmo (E)".to_owned()
                }
                "scale" => {
                    self.vp_active_tool = "缩放 Gizmo (R)";
                    "当前工具：缩放 Gizmo (R)".to_owned()
                }
                "reset" => "视口相机已重置至默认视角".to_owned(),
                "render" => {
                    self.vp_render_frames += 1;
                    format!("已触发视口单帧渲染快照（累计 {} 帧）", self.vp_render_frames)
                }
                _ => return false,
            };
            let hud = format!(
                "当前工具：{} · 已渲染 {} 帧",
                self.vp_active_tool, self.vp_render_frames
            );
            let vm = self.declarative.view_model_mut();
            vm.insert("demo.viewport.readout".into(), UiValue::Text(desc));
            vm.insert("demo.viewport.hud_status".into(), UiValue::Text(hud));
            return true;
        }
        if let Some(log_cmd) = command.strip_prefix("demo:log:") {
            return match log_cmd {
                "info" => self.append_demo_log(LogKind::Info, "scene.sync: 节点树同步完成"),
                "warn" => self.append_demo_log(LogKind::Pending, "texture.mip: 正在后台生成 Mipmap"),
                "error" => self.append_demo_log(LogKind::Error, "asset.load: 未找到 material_fallback.mat"),
                _ => false,
            };
        }
        if let Some(proj_cmd) = command.strip_prefix("demo:project:") {
            return match proj_cmd {
                "tiles" => self.set_project_view_mode(ProjectBrowserViewMode::Tiles),
                "list" => self.set_project_view_mode(ProjectBrowserViewMode::List),
                _ => false,
            };
        }
        if let Some(formula_cmd) = command.strip_prefix("demo:formula:") {
            return self.set_lab_formula(formula_cmd);
        }
        if let Some(zoom_str) = command.strip_prefix("demo:svg:zoom:")
            && let Ok(zoom) = zoom_str.parse::<f32>()
        {
            return self.set_svg_gallery_zoom(zoom);
        }
        if let Some(beam_cmd) = command.strip_prefix("demo:beam:") {
            return self.handle_beam_command(beam_cmd);
        }
        if let Some(fx_cmd) = command.strip_prefix("demo:fx:") {
            return self.handle_fx_command(fx_cmd);
        }
        if let Some(sf_cmd) = command.strip_prefix("demo:surface:") {
            return self.handle_surface_command(sf_cmd);
        }
        false
    }

    fn sync_surface_stage(&mut self) {
        let state = self.surface_state.clone();
        state.push_to_view_model(self.declarative.view_model_mut());

        for (seg_id, idx) in [
            ("surface-seg-mode", state.stage_mode.index()),
            ("surface-seg-bg", state.background.index()),
            ("surface-seg-state", state.forced_state_index()),
            ("surface-seg-backdrop", state.backdrop_mode.index()),
            ("surface-seg-stroke-align", state.stroke_align_index()),
        ] {
            if let Some(id) = self.declarative.output().id(seg_id) {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(seg) = w.as_any_mut().downcast_mut::<eui::SegmentedControl>() {
                            seg.set_selected_index(idx);
                        }
                    });
            }
        }

        if let Some(id) = self.declarative.output().id("studio-surface-stage") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(stage) = w
                        .as_any_mut()
                        .downcast_mut::<crate::surface_lab::StudioSurfaceStage>()
                    {
                        stage.set_state(state);
                    }
                });
        }
    }

    fn handle_surface_command(&mut self, cmd: &str) -> bool {
        if cmd == "copy-rust" {
            self.clipboard_pending = Some(self.surface_state.to_rust_snippet());
            self.push_message("已复制 SurfaceStyle + NodeDecorations Rust 代码片段", MessageKind::Success);
            return true;
        }
        if cmd == "copy-xml" {
            self.clipboard_pending = Some(self.surface_state.to_xml_snippet());
            self.push_message("已复制 XML 声明式属性糖代码片段", MessageKind::Success);
            return true;
        }
        if let Some(mode_key) = cmd.strip_prefix("mode:") {
            if let Some(parsed) = crate::surface_lab::SurfaceStageMode::from_key(mode_key) {
                self.surface_state.stage_mode = parsed;
                self.sync_surface_stage();
                self.declarative.apply_bindings();
                return true;
            }
            return false;
        }
        if cmd == "copy-json" {
            self.clipboard_pending = Some(self.surface_state.to_json_string());
            self.push_message("已复制 SurfaceStyle JSON 配置", MessageKind::Success);
            return true;
        }
        if let Some(preset) = cmd.strip_prefix("preset:") {
            if !self.surface_state.apply_preset(preset) {
                return false;
            }
            if preset == "reset"
                && let Some(id) = self.declarative.output().id("studio-surface-stage")
            {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(stage) = w
                            .as_any_mut()
                            .downcast_mut::<crate::surface_lab::StudioSurfaceStage>()
                        {
                            stage.recenter();
                        }
                    });
            }
            self.sync_surface_stage();
            self.declarative.apply_bindings();
            let msg = if preset == "reset" {
                "已重置 Surface 实验室默认参数".to_owned()
            } else {
                format!("已应用 Surface 预设「{}」", self.surface_state.active_preset_title)
            };
            self.push_message(msg, MessageKind::Success);
            return true;
        }
        if let Some(bg) = cmd.strip_prefix("bg:") {
            let Some(parsed) = crate::surface_lab::SurfaceLabBackground::from_key(bg) else {
                return false;
            };
            self.surface_state.background = parsed;
            self.surface_state.sync_ambient_color();
            self.sync_surface_stage();
            self.declarative.apply_bindings();
            return true;
        }
        false
    }

    fn sync_fx_stage(&mut self) {
        use crate::frame_effects_lab::{EFFECT_ORDER, LabShape, LabView};
        let state = self.fx_state.clone();
        state.sync_view_model(self.declarative.view_model_mut());

        // 同步右侧 7 套独立参数面板 TabView
        if let Some(id) = self.declarative.output().id("fx-insp-tabs") {
            let target_idx = state.selected.index();
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(tabs) = w.as_any_mut().downcast_mut::<TabView>()
                        && let Some(page_id) = tabs.pages().get(target_idx).map(|p| p.id())
                    {
                        tabs.set_active(page_id);
                    }
                });
        }

        // 同步顶部与右侧 SegmentedControl 选中状态
        let seg_syncs: [(&str, usize); 8] = [
            ("fx-seg-view", usize::from(state.view == LabView::Overview)),
            (
                "fx-seg-shape",
                match state.shape {
                    LabShape::Card => 0,
                    LabShape::Circle => 1,
                    LabShape::Pill => 2,
                },
            ),
            (
                "fx-seg-ds-color",
                match state.drop_shadow.color {
                    [255, 255, 255] => 1,
                    [0, 0, 0] => 0,
                    _ => 2,
                },
            ),
            (
                "fx-seg-is-color",
                match state.inner_shadow.color {
                    [255, 255, 255] => 1,
                    [0, 0, 0] => 0,
                    _ => 2,
                },
            ),
            ("fx-seg-lb-mode", usize::from(state.layer_blur.progressive)),
            ("fx-seg-bb-mode", usize::from(state.background_blur.progressive)),
            (
                "fx-seg-noise-mode",
                match state.noise.mode {
                    eui::NoiseMode::Mono => 0,
                    eui::NoiseMode::Duo => 1,
                    eui::NoiseMode::MultiColor => 2,
                },
            ),
            (
                "fx-seg-tex-kind",
                match state.texture.kind {
                    eui::TextureKind::Paper => 0,
                    eui::TextureKind::Linen => 1,
                    eui::TextureKind::Dots => 2,
                },
            ),
        ];
        for (dom_id, idx) in seg_syncs {
            if let Some(id) = self.declarative.output().id(dom_id) {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        if let Some(seg) = w.as_any_mut().downcast_mut::<SegmentedControl>()
                            && let Some(item) = seg.segments().get(idx)
                        {
                            seg.set_selected(item.id);
                        }
                    });
            }
        }

        // 同步左侧 7 行选中高亮（跟随当前主题 palette）
        let pal = self.declarative.theme().palette;
        for effect_id in EFFECT_ORDER {
            let row_id_str = format!("fx-row-{}", effect_id.key());
            if let Some(id) = self.declarative.output().id(&row_id_str) {
                let is_sel = state.selected == effect_id;
                let fill = if is_sel {
                    math::Color32::from_rgba_unmultiplied(
                        pal.accent.r(),
                        pal.accent.g(),
                        pal.accent.b(),
                        40,
                    )
                } else {
                    pal.surface
                };
                let border = if is_sel {
                    math::Color32::from_rgba_unmultiplied(
                        pal.accent.r(),
                        pal.accent.g(),
                        pal.accent.b(),
                        128,
                    )
                } else {
                    pal.surface
                };
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(frame) = w.as_any_mut().downcast_mut::<eui::FrameContainer>() {
                            let updated = frame
                                .frame()
                                .with_fill(fill)
                                .with_stroke(math::Stroke::new(1.0, border));
                            frame.set_frame(updated);
                        }
                    });
            }
        }

        // 同步右侧语法着色 XML 代码块（复用 StudioCodeBlock）
        let xml_code = state.to_xml_snippet();
        if let Some(id) = self.declarative.output().id("fx-xml-code") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(cb) = w
                        .as_any_mut()
                        .downcast_mut::<crate::code_block::StudioCodeBlock>()
                    {
                        cb.set_code(&xml_code);
                    }
                });
        }

        if let Some(id) = self.declarative.output().id("studio-frame-effects-stage") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(stage) = w
                        .as_any_mut()
                        .downcast_mut::<crate::frame_effects_lab::StudioFrameEffectsStage>()
                    {
                        stage.set_state(state);
                    }
                });
        }
    }

    fn handle_fx_command(&mut self, cmd: &str) -> bool {
        use crate::frame_effects_lab::{
            BG_SOLID_SWATCHES, EffectId, FILL_SWATCHES, LabScene, LabShape, LabView,
        };
        if cmd == "copy-xml" {
            self.clipboard_pending = Some(self.fx_state.to_xml_snippet());
            self.push_message("已复制 <Frame> 特效 XML 代码", MessageKind::Success);
            return true;
        }
        if let Some(v) = cmd.strip_prefix("view:") {
            self.fx_state.view = match v {
                "overview" => LabView::Overview,
                _ => LabView::Single,
            };
        } else if let Some(sh) = cmd.strip_prefix("shape:") {
            self.fx_state.shape = match sh {
                "circle" => LabShape::Circle,
                "pill" => LabShape::Pill,
                _ => LabShape::Card,
            };
            self.fx_state.view = LabView::Single;
        } else if let Some(sc) = cmd.strip_prefix("scene:") {
            self.fx_state.scene = match sc {
                "aurora" => LabScene::Aurora,
                "optics" => LabScene::Optics,
                "solid" => LabScene::Solid,
                _ => LabScene::Prism,
            };
        } else if let Some(idx_str) = cmd.strip_prefix("bg-solid:") {
            if let Ok(idx) = idx_str.parse::<usize>()
                && let Some((_, rgb)) = BG_SOLID_SWATCHES.get(idx)
            {
                self.fx_state.scene = LabScene::Solid;
                self.fx_state.bg_solid_rgb = *rgb;
            }
        } else if cmd == "center" {
            self.fx_state.dx = 0.0;
            self.fx_state.dy = 0.0;
        } else if cmd == "reset-one" {
            if let Some(msg) = self.fx_state.reset_current() {
                self.push_message(msg, MessageKind::Warning);
            } else {
                self.push_message(
                    format!("已重置「{}」参数", self.fx_state.selected.name_zh()),
                    MessageKind::Info,
                );
            }
        } else if cmd == "reset-all" {
            let scene = self.fx_state.scene;
            let bg_solid_rgb = self.fx_state.bg_solid_rgb;
            self.fx_state = crate::frame_effects_lab::FrameEffectsState {
                scene,
                bg_solid_rgb,
                ..Default::default()
            };
            self.push_message("已一键重置所有特效与卡片位置", MessageKind::Info);
        } else if let Some(sel) = cmd.strip_prefix("select:") {
            let Some(id) = EffectId::from_key(sel) else {
                return false;
            };
            self.fx_state.selected = id;
            self.fx_state.view = LabView::Single;
        } else if let Some(preset) = cmd.strip_prefix("preset:") {
            if !self.fx_state.apply_preset(preset) {
                return false;
            }
            self.push_message(format!("已应用预设「{preset}」"), MessageKind::Success);
        } else if let Some(mode) = cmd.strip_prefix("mode:") {
            let progressive = mode == "progressive";
            match self.fx_state.selected {
                EffectId::LayerBlur => self.fx_state.layer_blur.progressive = progressive,
                EffectId::BackgroundBlur => self.fx_state.background_blur.progressive = progressive,
                _ => {
                    self.fx_state.background_blur.progressive = progressive;
                    self.fx_state.layer_blur.progressive = progressive;
                }
            }
        } else if let Some(nmode) = cmd.strip_prefix("noise:") {
            self.fx_state.noise.mode = match nmode {
                "duo" => eui::NoiseMode::Duo,
                "multi" => eui::NoiseMode::MultiColor,
                _ => eui::NoiseMode::Mono,
            };
            self.fx_state.noise.enabled = true;
            self.fx_state.selected = EffectId::Noise;
            self.fx_state.view = LabView::Single;
        } else if let Some(tkind) = cmd.strip_prefix("tex:") {
            self.fx_state.texture.kind = match tkind {
                "linen" => eui::TextureKind::Linen,
                "dots" => eui::TextureKind::Dots,
                _ => eui::TextureKind::Paper,
            };
            self.fx_state.texture.enabled = true;
            self.fx_state.selected = EffectId::Texture;
            self.fx_state.view = LabView::Single;
        } else if let Some(idx_str) = cmd.strip_prefix("fill:") {
            if let Ok(idx) = idx_str.parse::<usize>()
                && let Some((_, rgb)) = FILL_SWATCHES.get(idx)
            {
                self.fx_state.fill_rgb = *rgb;
            }
        } else {
            return false;
        }
        self.sync_fx_stage();
        self.declarative.apply_bindings();
        true
    }

    fn handle_beam_command(&mut self, cmd: &str) -> bool {
        const SAMPLES: [&str; 16] = [
            "main",
            "hover",
            "count-one",
            "count-two",
            "count-three",
            "ocean",
            "sunset",
            "fast",
            "slow",
            "compact",
            "extended",
            "width-two",
            "width-four",
            "radius",
            "clipped",
            "square",
        ];
        if cmd == "click" {
            self.modal_count += 1;
            self.declarative.view_model_mut().insert(
                "demo.beam.clicks".into(),
                UiValue::Text(format!("内部按钮点击 {} 次", self.modal_count)),
            );
            return true;
        }
        let set_beam = |ui: &mut DeclarativeUi, name: &str, effect: Option<eui::UiEffect>| {
            if let Some(inner_id) = ui.output().id(&format!("studio-beam-{name}")) {
                let outer_id = ui.output().attachment_widget(inner_id);
                let _ = ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(outer_id, |w| {
                        if let Some(dec) = w
                            .as_any_mut()
                            .downcast_mut::<eui::DecoratedWidget<eui::WidgetRef>>()
                        {
                            dec.decorations_mut().set_border_beam(effect);
                        }
                    });
            }
        };
        let default_beam = eui::UiEffect::BorderBeam {
            color_from: math::Color32::from_rgb(0x16, 0x77, 0xff),
            color_to: math::Color32::from_rgb(0x58, 0xa6, 0xff),
            speed_rps: 0.17,
            width_px: 2.0,
            tail_ratio: 0.35,
        };
        let ocean_beam = eui::UiEffect::BorderBeam {
            color_from: math::Color32::from_rgb(0x16, 0x77, 0xff),
            color_to: math::Color32::from_rgb(0x95, 0xde, 0x64),
            speed_rps: 0.25,
            width_px: 2.0,
            tail_ratio: 0.35,
        };
        let read_main_beam = |ui: &DeclarativeUi| -> Option<eui::UiEffect> {
            let inner_id = ui.output().id("studio-beam-main")?;
            let outer_id = ui.output().attachment_widget(inner_id);
            ui.runtime()
                .scene()
                .with_widget(outer_id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::DecoratedWidget<eui::WidgetRef>>()
                        .and_then(|dec| dec.decorations().border_beam())
                })
                .flatten()
        };
        let state = match cmd {
            "all-start" => {
                for s in SAMPLES {
                    set_beam(&mut self.declarative, s, Some(default_beam));
                }
                "全部 16 组样本运行中（稀疏 GPU 流光）"
            }
            "all-stop" => {
                for s in SAMPLES {
                    set_beam(&mut self.declarative, s, None);
                }
                "全部样本已停止"
            }
            "default" => {
                for s in SAMPLES {
                    set_beam(&mut self.declarative, s, Some(default_beam));
                }
                "默认状态：全部样本运行默认 GPU 流光"
            }
            "color" => {
                let is_ocean = matches!(
                    read_main_beam(&self.declarative),
                    Some(eui::UiEffect::BorderBeam { color_to, .. })
                        if color_to == math::Color32::from_rgb(0x95, 0xde, 0x64)
                );
                set_beam(
                    &mut self.declarative,
                    "main",
                    Some(if is_ocean { default_beam } else { ocean_beam }),
                );
                "主样本已切换 主题色 / 海洋渐变"
            }
            "hover-toggle" => {
                let enabled = read_main_beam(&self.declarative).is_some();
                set_beam(
                    &mut self.declarative,
                    "main",
                    if enabled { None } else { Some(default_beam) },
                );
                "主样本已切换 流光开关"
            }
            _ => return false,
        };
        self.declarative
            .view_model_mut()
            .insert("demo.beam.state".into(), UiValue::Text(state.into()));
        true
    }

    fn sync_macos_titlebar_spacer(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(id) = self.declarative.output().id("macos-traffic-light-spacer") {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(sb) = w.as_any_mut().downcast_mut::<SizeBox>() {
                        sb.set_width(Some(72.0));
                    }
                });
        }
    }

    fn topbar_interactive_rects(&self) -> Vec<math::Rect> {
        const IDS: [&str; 6] = [
            "global-search",
            "theme-selector",
            "motion-selector",
            "density-selector",
            "wireframe-toggle-btn",
            "inspect-toggle-btn",
        ];
        IDS.iter()
            .filter_map(|dom_id| self.widget_screen_bounds(dom_id))
            .collect()
    }

    fn sync_search_suffix(&mut self) {
        let Some(search_id) = self.declarative.output().id("global-search") else {
            return;
        };
        let is_focused = self.declarative.runtime().scene().focused_widget() == Some(search_id);
        let has_text = matches!(
            self.declarative.view_model().get("search.query"),
            Some(UiValue::Text(q)) if !q.is_empty()
        );
        let target_suffix = if is_focused || has_text { "" } else { "⌘K" };
        let _ = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(search_id, |w| {
                if let Some(input) = w.as_any_mut().downcast_mut::<TextInput>() {
                    input.set_suffix(target_suffix);
                }
            });
    }

    fn sync_search_query(&mut self, jump_on_match: bool) -> bool {
        let current = match self.declarative.view_model().get("search.query") {
            Some(UiValue::Text(q)) => q.as_str(),
            _ => "",
        };
        if !jump_on_match && current == self.last_search_query {
            return false;
        }
        let query = current.to_owned();
        self.last_search_query.clone_from(&query);
        let trimmed = query.trim();
        if trimmed.is_empty() {
            let mut vis_changed = false;
            for entry in ENTRIES {
                let vis_id_name = format!("nav-vis-{}", route_slug(entry.route));
                if let Some(id) = self.declarative.output().id(&vis_id_name) {
                    let current = self
                        .declarative
                        .runtime()
                        .scene()
                        .with_widget(id, |w| w.visibility());
                    if current != Some(WidgetVisibility::Visible) {
                        let _ = self
                            .declarative
                            .runtime_mut()
                            .scene_mut()
                            .with_widget_mut(id, |w| {
                                if let Some(vis) = w.as_any_mut().downcast_mut::<Visibility>() {
                                    vis.set_visibility(WidgetVisibility::Visible);
                                }
                            });
                        vis_changed = true;
                    }
                }
            }
            return vis_changed;
        }
        let matches = search_entries(trimmed);
        let mut matched_cats: Vec<&'static str> = Vec::new();
        for entry in ENTRIES {
            let is_match = matches.iter().any(|m| m.route == entry.route);
            if is_match {
                let cat_key = category_spec(entry.category).key;
                if !matched_cats.contains(&cat_key) {
                    matched_cats.push(cat_key);
                }
            }
            let vis_id_name = format!("nav-vis-{}", route_slug(entry.route));
            if let Some(id) = self.declarative.output().id(&vis_id_name) {
                let state = if is_match {
                    WidgetVisibility::Visible
                } else {
                    WidgetVisibility::Collapsed
                };
                let current = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |w| w.visibility());
                if current != Some(state) {
                    let _ = self
                        .declarative
                        .runtime_mut()
                        .scene_mut()
                        .with_widget_mut(id, |w| {
                            if let Some(vis) = w.as_any_mut().downcast_mut::<Visibility>() {
                                vis.set_visibility(state);
                            }
                        });
                }
            }
        }
        if !matched_cats.is_empty()
            && let Some(nav_id) = self.declarative.output().id("sidebar-navigation")
        {
            let _ = self
                .declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(nav_id, |w| {
                    if let Some(collapse) = w.as_any_mut().downcast_mut::<Collapse>() {
                        collapse.set_active_keys(matched_cats.iter().copied());
                    }
                });
        }
        if let Some(ready) = matches
            .iter()
            .copied()
            .find(|entry| entry.status == PageStatus::Ready)
            && (jump_on_match || matches.len() == 1)
        {
            self.navigate_to_route(ready.route);
        }
        true
    }

    pub(crate) fn process_ui_input(&mut self, ui_input: &eui::UiInputFrame) {
        let mods = ui_input.modifiers();
        let search_id = self.declarative.output().id("global-search");

        // ⌘K / Ctrl+K 聚焦顶部搜索框，兼容事件级修饰键与帧级修饰键，防止快速松键漏触发
        let cmd_k = ui_input.events().iter().any(|ev| {
            let has_cmd = ev.modifiers.command || ev.modifiers.control || mods.command || mods.control;
            has_cmd
                && matches!(
                    ev.kind,
                    UiInputEventKind::Key {
                        key: UiInputKey::Character(ref c),
                        pressed: true,
                        ..
                    } if c.eq_ignore_ascii_case("k")
                )
        });
        if cmd_k {
            self.suppress_shortcut_text = true;
            if let Some(id) = search_id {
                self.declarative.runtime_mut().focus_widget(id);
            }
        }

        // ⌘⇧C / Ctrl+Shift+C 切换 DevTools Inspect It 元素拾取模式
        let cmd_shift_c = ui_input.events().iter().any(|ev| {
            let has_cmd = ev.modifiers.command || ev.modifiers.control || mods.command || mods.control;
            let has_shift = ev.modifiers.shift || mods.shift;
            has_cmd
                && has_shift
                && matches!(
                    ev.kind,
                    UiInputEventKind::Key {
                        key: UiInputKey::Character(ref c),
                        pressed: true,
                        ..
                    } if c.eq_ignore_ascii_case("c")
                )
        });
        if cmd_shift_c {
            self.suppress_shortcut_text = true;
            self.set_inspect_picking(!self.inspect_picking);
        }

        // Esc 优先退出 Inspect 拾取模式，其次按层级关闭瞬态浮层，最后在搜索框聚焦时清空搜索词
        if ui_input.cancel_requested() {
            if self.inspect_picking {
                self.set_inspect_picking(false);
            } else if self.is_popconfirm_visible() {
                self.set_popconfirm_open(false);
                self.declarative.view_model_mut().insert(
                    "demo.popover.readout".into(),
                    UiValue::Text("Popconfirm：已按 Escape 关闭".into()),
                );
                self.declarative.apply_bindings();
            } else if self.is_popover_visible() {
                self.set_popover_open(false);
                self.declarative.view_model_mut().insert(
                    "demo.popover.readout".into(),
                    UiValue::Text("Popover 气泡已收起".into()),
                );
                self.declarative.apply_bindings();
            } else if self.declarative.runtime().scene().focused_widget() == search_id {
                self.declarative
                    .view_model_mut()
                    .insert("search.query".into(), UiValue::Text(String::new()));
                self.sync_search_query(false);
                self.declarative.apply_bindings();
            }
        }
    }
}

impl Default for EuiStudio {
    fn default() -> Self {
        Self::new()
    }
}

impl EuiApplication for EuiStudio {
    fn init() -> Self {
        let mut studio = Self::new();
        if let Ok(raw) = std::env::var("UI_SHOWCASE_PAGE")
            && let Some(entry) = resolve_legacy_showcase_page(&raw)
        {
            studio.navigate_to_route(entry.route);
            studio.declarative.apply_bindings();
        }
        studio
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_pending.take()
    }

    fn observe_host_frame(&mut self, stats: eui_winit::HostFrameStats) {
        let snap = crate::surface_lab::SurfaceTelemetrySnapshot {
            total_orders: stats.ui.early_z.total_orders,
            opaque_quad_count: stats.ui.early_z.opaque_quad_count,
            transparent_tris: stats.ui.early_z.transparent_index_count / 3,
            surface_count: stats.ui.early_z.surface_count,
            border_beam_count: stats.ui.early_z.border_beam_count,
            fully_clipped_opaque_quads: stats.ui.early_z.fully_clipped_opaque_quads,
            gpu_early_z_active: stats.ui.early_z.gpu_early_z_active,
            frame_ms: stats.cpu_frame_ms as f32,
        };
        if self.surface_state.telemetry.structural_eq(&snap) {
            self.surface_state.telemetry.frame_ms = snap.frame_ms;
            return;
        }
        self.surface_state.telemetry = snap;
        if self.active_route == "labs/surface" {
            self.surface_state
                .push_to_view_model(self.declarative.view_model_mut());
            if let Some(id) = self.declarative.output().id("studio-surface-stage") {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(stage) = w
                            .as_any_mut()
                            .downcast_mut::<crate::surface_lab::StudioSurfaceStage>()
                        {
                            stage.set_telemetry(snap);
                        }
                    });
            }
            self.declarative.apply_bindings();
        }
    }

    fn on_system_theme_changed(&mut self, mode: ThemeMode) -> bool {
        if self.system_mode == mode {
            return false;
        }
        self.system_mode = mode;
        if self.theme_choice != ThemeChoice::System {
            return false;
        }
        let theme = resolve_theme(
            self.theme_choice.resolved_mode(self.system_mode),
            self.density,
            self.motion_choice.resolved_preset(self.system_reduced_motion),
        );
        self.declarative
            .set_theme(theme)
            .expect("EUI Studio system theme tokens must remain valid");
        sync_theme_tokens(
            &mut self.declarative,
            self.theme_choice.label(self.system_mode),
            density_label(self.density),
        );
        self.sync_active_nav_highlight();
        self.configure_demo_viewport();
        self.sync_top_controls();
        self.declarative.apply_bindings();
        true
    }

    fn on_system_reduced_motion_changed(&mut self, reduced_motion: bool) -> bool {
        if self.system_reduced_motion == reduced_motion {
            return false;
        }
        self.system_reduced_motion = reduced_motion;
        if self.motion_choice != MotionChoice::FollowSystem {
            return false;
        }
        let theme = resolve_theme(
            self.theme_choice.resolved_mode(self.system_mode),
            self.density,
            self.motion_choice.resolved_preset(self.system_reduced_motion),
        );
        self.declarative
            .set_theme(theme)
            .expect("EUI Studio reduced motion theme must remain valid");
        self.declarative.apply_bindings();
        true
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        if self.mesh_wireframe {
            UiDebugMode::Overlay
        } else {
            UiDebugMode::Normal
        }
    }

    fn input_config() -> InputConfig {
        InputConfig::from_ron_str(
            r#"(
                schema_id: "cell.input_config",
                schema_version: 1,
                contexts: [],
            )"#,
        )
        .expect("eui studio input config")
    }

    fn window_chrome_hit_test(&self, position: Vec2, _window_size: Vec2) -> WindowChromeHitTest {
        let topbar_height = 52.0;
        if position.y > topbar_height {
            return WindowChromeHitTest::Client;
        }
        if self.topbar_interactive_rects().iter().any(|r| {
            position.x >= r.min.x
                && position.x <= r.max.x
                && position.y >= r.min.y
                && position.y <= r.max.y
        }) {
            return WindowChromeHitTest::InteractiveTitleBar;
        }
        WindowChromeHitTest::DragRegion
    }

    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<math::Rect> {
        self.topbar_interactive_rects()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn perf_autoplay_step(
        &mut self,
        scenario: &str,
        phase: eui_winit::PerfPhase,
        phase_frame: usize,
        logical_size: Vec2,
    ) -> Vec<eui_winit::PerfAutoplayEvent> {
        let mut events = Vec::new();
        let center_of = |studio: &Self, id: &str, fallback: Vec2| {
            studio
                .widget_screen_bounds(id)
                .map(|r| Vec2::new((r.min.x + r.max.x) * 0.5, (r.min.y + r.max.y) * 0.5))
                .unwrap_or(fallback)
        };
        let stage_fallback = Vec2::new(logical_size.x * 0.55, logical_size.y * 0.5);

        match scenario {
            "S1_SurfaceHero" => {
                if self.active_route != "labs/surface" {
                    self.navigate_to_route("labs/surface");
                }
                if self.surface_state.stage_mode != crate::surface_lab::SurfaceStageMode::Hero {
                    self.surface_state.stage_mode = crate::surface_lab::SurfaceStageMode::Hero;
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                }
                if phase == eui_winit::PerfPhase::Sample && phase_frame >= 60 {
                    let t = (phase_frame - 60) as f32 / 60.0;
                    let c = center_of(self, "studio-surface-stage", stage_fallback);
                    let pos = Vec2::new(
                        c.x + (t * std::f32::consts::TAU * 2.0).sin() * 140.0,
                        c.y + (t * std::f32::consts::TAU).cos() * 60.0,
                    );
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(pos));
                }
            }
            "S2_SurfaceGallery" => {
                if self.active_route != "labs/surface" {
                    self.navigate_to_route("labs/surface");
                }
                if self.surface_state.stage_mode != crate::surface_lab::SurfaceStageMode::Gallery {
                    self.surface_state.stage_mode = crate::surface_lab::SurfaceStageMode::Gallery;
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                }
                if phase == eui_winit::PerfPhase::Sample {
                    let t = phase_frame as f32 / 120.0;
                    let c = center_of(self, "studio-surface-stage", stage_fallback);
                    let pos = Vec2::new(
                        c.x + (t * std::f32::consts::TAU * 2.0).sin() * 240.0,
                        c.y + (t * std::f32::consts::TAU * 1.5).cos() * 120.0,
                    );
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(pos));
                    if phase_frame % 30 == 15 {
                        events.push(eui_winit::PerfAutoplayEvent::scroll(-24.0));
                    }
                    if phase_frame == 90 {
                        events.push(eui_winit::PerfAutoplayEvent::left_down(pos));
                        events.push(eui_winit::PerfAutoplayEvent::left_up(pos));
                    }
                }
            }
            "S3_Controls" => {
                if phase == eui_winit::PerfPhase::Warmup {
                    let target = if phase_frame < 5 {
                        "navigation/dropdown-menu"
                    } else if phase_frame < 10 {
                        "data-entry/switch"
                    } else {
                        "data-entry/slider"
                    };
                    if self.active_route != target {
                        self.navigate_to_route(target);
                    }
                } else if phase_frame < 60 {
                    if self.active_route != "data-entry/slider" {
                        self.navigate_to_route("data-entry/slider");
                    }
                    if phase == eui_winit::PerfPhase::Sample {
                        let base = Vec2::new(logical_size.x * 0.42, 310.0);
                        let t = phase_frame as f32 / 60.0;
                        let pos = Vec2::new(base.x + t * 220.0, base.y);
                        if phase_frame == 0 {
                            events.push(eui_winit::PerfAutoplayEvent::cursor_move(base));
                            events.push(eui_winit::PerfAutoplayEvent::left_down(base));
                        }
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(pos));
                        if phase_frame == 59 {
                            events.push(eui_winit::PerfAutoplayEvent::left_up(pos));
                        }
                    }
                } else if phase_frame < 100 {
                    if self.active_route != "navigation/dropdown-menu" {
                        self.navigate_to_route("navigation/dropdown-menu");
                    }
                    let dd = center_of(self, "demo-dropdown-click", Vec2::new(420.0, 290.0));
                    if phase_frame == 61 {
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(dd));
                        events.push(eui_winit::PerfAutoplayEvent::left_down(dd));
                        events.push(eui_winit::PerfAutoplayEvent::left_up(dd));
                    } else if phase_frame > 62 {
                        let step = (phase_frame - 62) as f32;
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(Vec2::new(
                            dd.x + 12.0,
                            dd.y + 38.0 + (step % 4.0) * 28.0,
                        )));
                    }
                } else {
                    if self.active_route != "data-entry/switch" {
                        self.navigate_to_route("data-entry/switch");
                    }
                    if phase_frame == 102 || phase_frame == 112 {
                        let sw = Vec2::new(logical_size.x * 0.36, 355.0);
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(sw));
                        events.push(eui_winit::PerfAutoplayEvent::left_down(sw));
                        events.push(eui_winit::PerfAutoplayEvent::left_up(sw));
                    }
                }
            }
            "S5_PureScroll" => {
                if self.active_route != "overview/components" {
                    self.navigate_to_route("overview/components");
                }
                let mid = Vec2::new(logical_size.x * 0.62, logical_size.y * 0.52);
                if phase == eui_winit::PerfPhase::Warmup && phase_frame == 0 {
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(mid));
                }
                if phase == eui_winit::PerfPhase::Sample {
                    // Oscillate gently within ±80px so the scroll stays strictly inside
                    // SCROLL_TRANSFORM_OVERSCAN (±128px) to exercise zero-recompile GPU slots.
                    let dir = if (phase_frame / 16) % 2 == 0 { -5.0 } else { 5.0 };
                    events.push(eui_winit::PerfAutoplayEvent::scroll(dir));
                }
            }
            "S6_ScrollCrossBoundary" => {
                if self.active_route != "data-display/list-tree" {
                    self.navigate_to_route("data-display/list-tree");
                }
                let mid = Vec2::new(logical_size.x * 0.62, logical_size.y * 0.52);
                if phase == eui_winit::PerfPhase::Warmup && phase_frame == 0 {
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(mid));
                }
                if phase == eui_winit::PerfPhase::Sample {
                    // Alternate small in-margin scrolls with large >128px jumps to verify
                    // overscan boundary fallback rebake and fast-path re-engagement.
                    let dy = match phase_frame % 20 {
                        0 => -180.0,
                        10 => 180.0,
                        _ if (phase_frame / 10) % 2 == 0 => -8.0,
                        _ => 8.0,
                    };
                    events.push(eui_winit::PerfAutoplayEvent::scroll(dy));
                }
            }
            "S7_IdleZeroRedraw" => {
                if self.active_route != "general/divider" {
                    self.navigate_to_route("general/divider");
                }
                // Intentionally emit zero events during Sample to measure idle zero-redraw
                // and RenderBundle cache hit stability.
            }
            "S8_LocalDamage" => {
                if self.active_route != "general/button" {
                    self.navigate_to_route("general/button");
                }
                if phase == eui_winit::PerfPhase::Sample && phase_frame % 10 == 0 {
                    let on_btn = (phase_frame / 10) % 2 == 0;
                    let pos = if on_btn {
                        Vec2::new(logical_size.x * 0.36, 260.0)
                    } else {
                        Vec2::new(logical_size.x * 0.36, 180.0)
                    };
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(pos));
                }
            }
            "S4_TextInput" => {
                if self.active_route != "data-entry/text-input" {
                    self.navigate_to_route("data-entry/text-input");
                }
                if phase == eui_winit::PerfPhase::Warmup && phase_frame == 0 {
                    let target_len = std::env::var("EUI_PERF_TEXT_LEN")
                        .ok()
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(10_000);
                    let unit = "EUI Studio real-hardware text selection benchmark line.\n";
                    let mut big = String::with_capacity(target_len + unit.len());
                    while big.len() < target_len {
                        big.push_str(unit);
                    }
                    big.truncate(target_len);
                    // Remove demo max-length cap during perf benchmark so the full payload loads.
                    if let Some(id) = self.declarative.output().id("demo-text-input-multiline") {
                        self.declarative
                            .runtime_mut()
                            .scene_mut()
                            .with_widget_mut(id, |w| {
                                if let Some(ti) = w.as_any_mut().downcast_mut::<eui::TextInput>() {
                                    ti.set_max_length(None);
                                }
                            });
                    }
                    self.declarative
                        .view_model_mut()
                        .insert("demo.input.notes".into(), UiValue::Text(big));
                    self.declarative.apply_bindings();
                }
                // Scroll the multiline TextInput into the visible viewport during Warmup.
                if phase == eui_winit::PerfPhase::Warmup && phase_frame >= 2 && phase_frame < 24 {
                    let needs_scroll = self
                        .widget_screen_bounds("demo-text-input-multiline")
                        .is_some_and(|r| r.max.y > logical_size.y - 40.0 || r.min.y < 80.0);
                    if needs_scroll {
                        let mid = Vec2::new(logical_size.x * 0.5, logical_size.y * 0.5);
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(mid));
                        events.push(eui_winit::PerfAutoplayEvent::scroll(-120.0));
                    }
                }
                if phase == eui_winit::PerfPhase::Sample {
                    let rect = self.widget_screen_bounds("demo-text-input-multiline");
                    let (start, span_x, span_y) = if let Some(r) = rect {
                        let pad_x = 12.0_f32.min(r.width() * 0.1);
                        let pad_y = 12.0_f32.min(r.height() * 0.15);
                        (
                            Vec2::new(r.min.x + pad_x, r.min.y + pad_y),
                            (r.width() - pad_x * 2.0).max(40.0),
                            (r.height() - pad_y * 2.0).max(30.0),
                        )
                    } else {
                        (Vec2::new(logical_size.x * 0.34, 420.0), 260.0, 90.0)
                    };
                    let t = phase_frame as f32 / 120.0;
                    let dx = (t * std::f32::consts::TAU * 2.0).sin().abs() * span_x;
                    let dy = t * span_y;
                    let pos = Vec2::new(start.x + dx, start.y + dy);
                    if phase_frame == 0 {
                        events.push(eui_winit::PerfAutoplayEvent::cursor_move(start));
                        events.push(eui_winit::PerfAutoplayEvent::left_down(start));
                    }
                    events.push(eui_winit::PerfAutoplayEvent::cursor_move(pos));
                    if phase_frame == 119 {
                        events.push(eui_winit::PerfAutoplayEvent::left_up(pos));
                    }
                }
            }
            _ => {}
        }
        events
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        self.process_ui_input(input.ui());
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_hot_reload();
        self.sync_search_suffix();
        if self.last_size != Some(size) {
            self.last_size = Some(size);
            if let Some(root_id) = self.declarative.output().id("studio-root") {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(root_id, |w| {
                        if let Some(root) = w.as_any_mut().downcast_mut::<SizeBox>() {
                            root.set_width(Some(size.x));
                            root.set_height(Some(size.y));
                        }
                    });
            }
            if self.active_route == "editor-components/viewport-tools" {
                self.configure_demo_viewport();
            }
        }
        self.refresh_anchored_overlays();
        if self.active_route == "editor-components/viewport-tools" {
            self.configure_demo_viewport();
        }
        let suppress_shortcut = std::mem::take(&mut self.suppress_shortcut_text);
        let mut suppress_pointer_click = false;
        if self.inspect_picking
            && let Some(pos) = input.pointer_position()
        {
            let toggle_id = self.declarative.output().id("inspect-toggle-btn");
            let drawer_id = self.declarative.output().id("studio-inspector-drawer");
            let msg_id = self.declarative.output().id("studio-message");
            let over_controls = self.pointer_inside_widget(toggle_id, pos)
                || (self.inspect_drawer_open && self.pointer_inside_widget(drawer_id, pos));
            if !over_controls {
                let mut exclude = Vec::with_capacity(3);
                if let Some(id) = toggle_id {
                    exclude.push(id);
                }
                if let Some(id) = drawer_id {
                    exclude.push(id);
                }
                if let Some(id) = msg_id {
                    exclude.push(id);
                }
                let hit = crate::inspect_tool::inspect_widget_at(
                    self.declarative.runtime().scene(),
                    pos,
                    &exclude,
                );
                self.inspect_hovered = hit.clone();
                if input.pointer_pressed() {
                    suppress_pointer_click = true;
                    if let Some(info) = hit {
                        self.select_inspected_widget(info);
                    }
                    self.set_inspect_picking(false);
                }
            } else {
                self.inspect_hovered = None;
            }
        }
        let neutral = eui::UiInputFrame::default();
        let effective_input = if suppress_pointer_click || suppress_shortcut {
            &neutral
        } else {
            input
        };
        self.declarative
            .runtime_mut()
            .update_with_input(size, effective_input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let bindings_captured = self.declarative.capture_bindings(&frame);
        let mut changed = false;
        let theme_seg_id = self.declarative.output().id("theme-selector");
        let motion_seg_id = self.declarative.output().id("motion-selector");
        let density_seg_id = self.declarative.output().id("density-selector");
        let icon_size_seg_id = self.declarative.output().id("icon-size-selector");
        let grid_cols_seg_id = self.declarative.output().id("demo-grid-cols");
        let dd_click_id = self.declarative.output().id("demo-dropdown-click");
        let dd_hover_id = self.declarative.output().id("demo-dropdown-hover");
        let horiz_menu_id = self.declarative.output().id("demo-horizontal-menu");
        let inline_menu_id = self.declarative.output().id("demo-inline-menu");
        let ctx_menu_id = self.declarative.output().id("demo-standalone-ctx-menu");
        let tag_selected_id = self.declarative.output().id("demo-tag-selected");
        let tag_clickable_id = self.declarative.output().id("demo-tag-clickable");
        let listview_main_id = self.declarative.output().id("demo-listview-main");
        let treeview_main_id = self.declarative.output().id("demo-treeview-main");
        let radio_default_id = self.declarative.output().id("demo-radio-default");
        let radio_button_id = self.declarative.output().id("demo-radio-button");
        let radio_single_a_id = self.declarative.output().id("demo-radio-single-a");
        let radio_single_b_id = self.declarative.output().id("demo-radio-single-b");
        let lab_tree_id = self.declarative.output().id("demo-lab-tree");
        let lab_list_id = self.declarative.output().id("demo-lab-list");
        let axis_x_id = self.declarative.output().id("demo-axis-x");
        let axis_y_id = self.declarative.output().id("demo-axis-y");
        let axis_z_id = self.declarative.output().id("demo-axis-z");
        let popover_id = self.declarative.output().id("demo-popover");
        let popconfirm_id = self.declarative.output().id("demo-popconfirm");
        let search_id = self.declarative.output().id("global-search");
        let cmd_input_id = self.declarative.output().id("demo-command-input");
        let align_h_id = self.declarative.output().id("demo-align-h");
        let align_v_id = self.declarative.output().id("demo-align-v");
        let anchor_id = self.declarative.output().id("demo-anchor-picker");
        let inspect_drawer_id = self.declarative.output().id("studio-inspector-drawer");
        let fx_stage_id = self.declarative.output().id("studio-frame-effects-stage");
        let fx_seg_view_id = self.declarative.output().id("fx-seg-view");
        let fx_seg_shape_id = self.declarative.output().id("fx-seg-shape");
        let fx_seg_ds_color_id = self.declarative.output().id("fx-seg-ds-color");
        let fx_seg_is_color_id = self.declarative.output().id("fx-seg-is-color");
        let fx_seg_lb_mode_id = self.declarative.output().id("fx-seg-lb-mode");
        let fx_seg_bb_mode_id = self.declarative.output().id("fx-seg-bb-mode");
        let fx_seg_noise_mode_id = self.declarative.output().id("fx-seg-noise-mode");
        let fx_seg_tex_kind_id = self.declarative.output().id("fx-seg-tex-kind");
        let surface_seg_mode_id = self.declarative.output().id("surface-seg-mode");
        let surface_seg_bg_id = self.declarative.output().id("surface-seg-bg");
        let surface_seg_state_id = self.declarative.output().id("surface-seg-state");
        let surface_seg_backdrop_id = self.declarative.output().id("surface-seg-backdrop");
        let surface_seg_stroke_align_id = self.declarative.output().id("surface-seg-stroke-align");
        let demo_split_ids: &[(&str, &str)] = &[
            ("demo-split-primary", "SplitButton「保存」"),
            ("demo-split-secondary", "SplitButton「运行」"),
            ("demo-split-danger", "SplitButton「删除」"),
            ("demo-split-small", "SplitButton「Small 导出」"),
            ("demo-split-medium", "SplitButton「Medium 操作」"),
            ("demo-split-large", "SplitButton「Large 构建」"),
        ];
        let demo_toolbar_ids: &[(&str, &str)] = &[
            ("demo-toolbar-full", "Toolbar（完整）"),
            ("demo-toolbar-narrow", "Toolbar（340px）"),
            ("demo-toolbar-compact", "Toolbar（210px）"),
        ];
        let resolved_split: Vec<_> = demo_split_ids
            .iter()
            .filter_map(|(id, label)| Some((self.declarative.output().id(id)?, *label)))
            .collect();
        let resolved_toolbar: Vec<_> = demo_toolbar_ids
            .iter()
            .filter_map(|(id, label)| Some((self.declarative.output().id(id)?, *label)))
            .collect();
        let resolved_new_eui: Vec<_> = [
            ("demo-btngroup-multi", "ButtonGroup(多选)"),
            ("demo-btngroup-single", "ButtonGroup(单选)"),
            ("demo-btngroup-action", "ButtonGroup(动作)"),
            ("demo-search-basic", "SearchBox"),
            ("demo-search-find", "FindBar"),
            ("demo-combobox", "ComboBox"),
            ("demo-tag-input", "TagInput"),
            ("demo-keybind", "KeyBindingEditor"),
            ("demo-keybind-conflict", "KeyBindingEditor(冲突)"),
            ("demo-statusbar", "StatusBar"),
        ]
        .iter()
        .filter_map(|(id, label)| Some((self.declarative.output().id(id)?, *label)))
        .collect();
        let resolved_new_comp: Vec<_> = [
            ("demo-command-palette", "CommandPalette"),
            ("demo-timeline", "Timeline"),
        ]
        .iter()
        .filter_map(|(id, label)| Some((self.declarative.output().id(id)?, *label)))
        .collect();

        for action in &frame.actions {
            if let Some((_, label)) = resolved_new_eui
                .iter()
                .find(|(id, _)| *id == action.source)
            {
                let text = format!("{label}：{:?} {:?}", action.kind, action.value);
                self.declarative
                    .view_model_mut()
                    .insert("demo.new_controls.last_event".into(), UiValue::Text(text.clone()));
                self.declarative.apply_bindings();
                if matches!(
                    action.kind,
                    UiActionKind::Activated
                        | UiActionKind::Submitted
                        | UiActionKind::EditConfirmed
                        | UiActionKind::Cleared
                ) {
                    self.push_message(text, MessageKind::Info);
                }
                changed = true;
                continue;
            }
            if let Some((_, label)) = resolved_new_comp
                .iter()
                .find(|(id, _)| *id == action.source)
            {
                let text = format!("{label}：{:?} {:?}", action.kind, action.value);
                self.declarative
                    .view_model_mut()
                    .insert("demo.new_comp.last_event".into(), UiValue::Text(text.clone()));
                self.declarative.apply_bindings();
                if matches!(
                    action.kind,
                    UiActionKind::Activated | UiActionKind::EditConfirmed
                ) {
                    self.push_message(text, MessageKind::Success);
                }
                changed = true;
                continue;
            }
            if let Some((_, label)) = resolved_split
                .iter()
                .find(|(id, _)| *id == action.source)
            {
                let msg = match (&action.kind, &action.value) {
                    (UiActionKind::Activated, UiActionValue::Item { key, index, .. }) => {
                        let k = key.as_deref().unwrap_or("item");
                        Some((format!("{label} 菜单项激活：key={k} (index={index})"), MessageKind::Success))
                    }
                    (UiActionKind::Activated, _) => {
                        Some((format!("{label} 主按钮触发 (Activated)"), MessageKind::Success))
                    }
                    (UiActionKind::Opened, _) => {
                        Some((format!("{label} 下拉菜单已展开"), MessageKind::Info))
                    }
                    (UiActionKind::Closed, _) => {
                        Some((format!("{label} 下拉菜单已收起"), MessageKind::Info))
                    }
                    _ => None,
                };
                if let Some((text, kind)) = msg {
                    self.declarative
                        .view_model_mut()
                        .insert("demo.toolbar_split.last_event".into(), UiValue::Text(text.clone()));
                    self.declarative.apply_bindings();
                    self.push_message(text, kind);
                    changed = true;
                }
                continue;
            }
            if let Some((_, label)) = resolved_toolbar
                .iter()
                .find(|(id, _)| *id == action.source)
            {
                let msg = match (&action.kind, &action.value) {
                    (UiActionKind::Activated, UiActionValue::Item { key, index, .. }) => {
                        let k = key.as_deref().unwrap_or("item");
                        Some((format!("{label} 项激活：key={k} (index={index})"), MessageKind::Success))
                    }
                    (UiActionKind::Opened, _) => {
                        Some((format!("{label} 溢出菜单已展开"), MessageKind::Info))
                    }
                    (UiActionKind::Closed, _) => {
                        Some((format!("{label} 溢出菜单已收起"), MessageKind::Info))
                    }
                    _ => None,
                };
                if let Some((text, kind)) = msg {
                    self.declarative
                        .view_model_mut()
                        .insert("demo.toolbar_split.last_event".into(), UiValue::Text(text.clone()));
                    self.declarative.apply_bindings();
                    self.push_message(text, kind);
                    changed = true;
                }
                continue;
            }
            if Some(action.source) == fx_stage_id {
                match (&action.kind, &action.value) {
                    (UiActionKind::Activated, UiActionValue::Text(key)) => {
                        if let Some(scene) = key.strip_prefix("scene:") {
                            let _ = self.handle_fx_command(&format!("scene:{scene}"));
                            changed = true;
                        } else if let Some(idx) = key.strip_prefix("bg-solid:") {
                            let _ = self.handle_fx_command(&format!("bg-solid:{idx}"));
                            changed = true;
                        } else if key == "center" {
                            let _ = self.handle_fx_command("center");
                            changed = true;
                        } else if let Some(id) = crate::frame_effects_lab::EffectId::from_key(key) {
                            self.fx_state.selected = id;
                            if let Some(msg) = self.fx_state.set_enabled(id, true) {
                                self.push_message(msg, MessageKind::Warning);
                            }
                            self.fx_state.view = crate::frame_effects_lab::LabView::Single;
                            self.sync_fx_stage();
                            self.declarative.apply_bindings();
                            changed = true;
                        }
                    }
                    (UiActionKind::ValueChanged, UiActionValue::Text(pos)) => {
                        if let Some((xs, ys)) = pos.split_once(',')
                            && let (Ok(dx), Ok(dy)) = (xs.parse::<f32>(), ys.parse::<f32>())
                        {
                            self.fx_state.dx = dx;
                            self.fx_state.dy = dy;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            if action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                if Some(action.source) == surface_seg_mode_id {
                    self.surface_state.stage_mode =
                        crate::surface_lab::SurfaceStageMode::from_index(index);
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == surface_seg_backdrop_id {
                    self.surface_state.backdrop_mode =
                        crate::surface_lab::SurfaceBackdropMode::from_index(index);
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == surface_seg_bg_id {
                    self.surface_state.background =
                        crate::surface_lab::SurfaceLabBackground::from_index(index);
                    self.surface_state.sync_ambient_color();
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == surface_seg_state_id {
                    self.surface_state.set_forced_state_index(index);
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == surface_seg_stroke_align_id {
                    self.surface_state.set_stroke_align_index(index);
                    self.sync_surface_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_view_id {
                    self.fx_state.view = if index == 1 {
                        crate::frame_effects_lab::LabView::Overview
                    } else {
                        crate::frame_effects_lab::LabView::Single
                    };
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_shape_id {
                    self.fx_state.shape = match index {
                        1 => crate::frame_effects_lab::LabShape::Circle,
                        2 => crate::frame_effects_lab::LabShape::Pill,
                        _ => crate::frame_effects_lab::LabShape::Card,
                    };
                    self.fx_state.view = crate::frame_effects_lab::LabView::Single;
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_ds_color_id {
                    self.fx_state.drop_shadow.color = match index {
                        1 => [255, 255, 255],
                        2 => [13, 153, 255],
                        _ => [0, 0, 0],
                    };
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_is_color_id {
                    self.fx_state.inner_shadow.color = match index {
                        1 => [255, 255, 255],
                        2 => [56, 189, 248],
                        _ => [0, 0, 0],
                    };
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_lb_mode_id {
                    self.fx_state.layer_blur.progressive = index == 1;
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_bb_mode_id {
                    self.fx_state.background_blur.progressive = index == 1;
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_noise_mode_id {
                    self.fx_state.noise.mode = match index {
                        1 => eui::NoiseMode::Duo,
                        2 => eui::NoiseMode::MultiColor,
                        _ => eui::NoiseMode::Mono,
                    };
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
                if Some(action.source) == fx_seg_tex_kind_id {
                    self.fx_state.texture.kind = match index {
                        1 => eui::TextureKind::Linen,
                        2 => eui::TextureKind::Dots,
                        _ => eui::TextureKind::Paper,
                    };
                    self.sync_fx_stage();
                    self.declarative.apply_bindings();
                    changed = true;
                    continue;
                }
            }
            // Inspect 抽屉被用户关闭（点 ×）时同步状态与高亮
            if Some(action.source) == inspect_drawer_id
                && matches!(action.kind, UiActionKind::Dismissed | UiActionKind::Closed)
            {
                self.inspect_drawer_open = false;
                self.inspect_selected = None;
                changed = true;
                continue;
            }
            // 顶部主题分段切换
            if Some(action.source) == theme_seg_id
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                let choice = match index {
                    0 => ThemeChoice::Light,
                    1 => ThemeChoice::Dark,
                    _ => ThemeChoice::System,
                };
                changed |= self.set_appearance(choice, self.density);
            }
            // 顶部动效手感分段切换
            if Some(action.source) == motion_seg_id
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, key } = &action.value
            {
                let choice = match key {
                    Some(eui::UiSelectionKey::Text(k)) => {
                        MotionChoice::from_key(k).unwrap_or_else(|| MotionChoice::from_index(*index))
                    }
                    _ => MotionChoice::from_index(*index),
                };
                changed |= self.set_motion_choice(choice);
            }
            // 顶部密度分段切换
            if Some(action.source) == density_seg_id
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                let density = if index == 1 {
                    ThemeDensity::Compact
                } else {
                    ThemeDensity::Comfortable
                };
                changed |= self.set_appearance(self.theme_choice, density);
            }
            // 图标画廊实时尺寸切换
            if Some(action.source) == icon_size_seg_id
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                let px = match index {
                    0 => 16.0,
                    1 => 20.0,
                    2 => 24.0,
                    _ => 32.0,
                };
                changed |= self.set_icon_gallery_size(px);
            }
            // 弹性与网格页 UniformGridPanel 列数切换
            if Some(action.source) == grid_cols_seg_id
                && action.kind == UiActionKind::SelectionChanged
                && let UiActionValue::Selection { index, .. } = action.value
            {
                changed |= self.set_demo_grid_columns((index + 1).clamp(1, 3));
            }
            // Dropdown 菜单选择反馈
            if (Some(action.source) == dd_click_id || Some(action.source) == dd_hover_id)
                && matches!(action.kind, UiActionKind::Activated | UiActionKind::SelectionChanged)
            {
                let selected = format_action_selection(&action.value, "item");
                self.declarative.view_model_mut().insert(
                    "demo.dropdown.readout".into(),
                    UiValue::Text(format!("已触发下拉命令：{selected}")),
                );
                changed = true;
            }
            // Inline Menu 选择反馈
            if Some(action.source) == inline_menu_id
                && matches!(action.kind, UiActionKind::SelectionChanged | UiActionKind::Activated)
            {
                let selected = format_action_selection(&action.value, "menu-item");
                self.declarative.view_model_mut().insert(
                    "demo.menu.readout".into(),
                    UiValue::Text(format!("当前选中菜单项：{selected}")),
                );
                changed = true;
            }
            // Popover 点击外部或 Esc 自动收起时同步状态文案
            if Some(action.source) == popover_id
                && matches!(action.kind, UiActionKind::Closed | UiActionKind::Dismissed)
            {
                self.declarative.view_model_mut().insert(
                    "demo.popover.readout".into(),
                    UiValue::Text("Popover 气泡已收起".into()),
                );
                changed = true;
            }
            // Popconfirm 确认 / 取消反馈
            if Some(action.source) == popconfirm_id {
                match action.kind {
                    UiActionKind::Confirmed => {
                        self.set_popconfirm_open(false);
                        self.declarative.view_model_mut().insert(
                            "demo.popover.readout".into(),
                            UiValue::Text("Popconfirm：用户已确认重置".into()),
                        );
                        self.push_message("已通过 Popconfirm 确认操作", MessageKind::Success);
                        changed = true;
                    }
                    UiActionKind::Cancelled => {
                        self.set_popconfirm_open(false);
                        self.declarative.view_model_mut().insert(
                            "demo.popover.readout".into(),
                            UiValue::Text("Popconfirm：用户已取消".into()),
                        );
                        changed = true;
                    }
                    _ => {}
                }
            }
            // 搜索框按 Enter 立即跳转首个匹配页
            if Some(action.source) == search_id && action.kind == UiActionKind::Submitted {
                changed |= self.sync_search_query(true);
            }
            // 控制台 CommandInput 提交命令并写入 LogView
            if Some(action.source) == cmd_input_id && action.kind == UiActionKind::Submitted {
                let submitted = match &action.value {
                    UiActionValue::Text(t) if !t.trim().is_empty() => t.trim().to_owned(),
                    _ => match self.declarative.view_model().get("demo.console.command") {
                        Some(UiValue::Text(t)) if !t.trim().is_empty() => t.trim().to_owned(),
                        _ => "help".into(),
                    },
                };
                changed |= self.append_demo_log(LogKind::Command, format!("> {submitted}"));
                self.declarative
                    .view_model_mut()
                    .insert("demo.console.command".into(), UiValue::Text(String::new()));
            }
            // 水平导航菜单反馈
            if Some(action.source) == horiz_menu_id
                && matches!(action.kind, UiActionKind::SelectionChanged | UiActionKind::Activated)
            {
                let selected = format_action_selection(&action.value, "menu-item");
                self.declarative.view_model_mut().insert(
                    "demo.menu.readout".into(),
                    UiValue::Text(format!("已触发水平菜单命令：{selected}")),
                );
                self.push_message(format!("水平菜单命令：{selected}"), MessageKind::Info);
                changed = true;
            }
            // 独立右键菜单 ContextMenu 反馈
            if Some(action.source) == ctx_menu_id
                && matches!(action.kind, UiActionKind::Activated | UiActionKind::SelectionChanged)
            {
                let selected = format_action_selection(&action.value, "action");
                self.push_message(format!("右键菜单已执行：{selected}"), MessageKind::Success);
                changed = true;
            }
            // 可点击 Tag 切换选中态
            if (Some(action.source) == tag_selected_id || Some(action.source) == tag_clickable_id)
                && action.kind == UiActionKind::Activated
            {
                let mut toggled = None;
                let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(action.source, |w| {
                    if let Some(tag) = w.as_any_mut().downcast_mut::<eui::Tag>() {
                        let next = !tag.is_selected();
                        tag.set_selected(next);
                        toggled = Some((tag.text().to_owned(), next));
                    }
                });
                if let Some((label, next)) = toggled {
                    self.push_message(
                        format!("标签「{label}」已{}", if next { "选中" } else { "取消选中" }),
                        MessageKind::Info,
                    );
                    changed = true;
                }
            }
            // 列表 / 树 / 单选 / 实验室树与列表选择反馈
            if (Some(action.source) == listview_main_id
                || Some(action.source) == treeview_main_id
                || Some(action.source) == lab_tree_id
                || Some(action.source) == lab_list_id)
                && matches!(action.kind, UiActionKind::SelectionChanged | UiActionKind::Activated)
            {
                let selected = format_action_selection(&action.value, "item");
                self.push_message(format!("已选择条目：{selected}"), MessageKind::Info);
                changed = true;
            }
            if (Some(action.source) == radio_default_id
                || Some(action.source) == radio_button_id
                || Some(action.source) == radio_single_a_id
                || Some(action.source) == radio_single_b_id)
                && matches!(action.kind, UiActionKind::SelectionChanged | UiActionKind::ValueChanged | UiActionKind::Activated)
            {
                let selected = format_action_selection(&action.value, "已切换");
                self.push_message(format!("单选项已切换：{selected}"), MessageKind::Info);
                changed = true;
            }
            // Inspector 坐标轴 InputNumber 反馈
            if (Some(action.source) == axis_x_id
                || Some(action.source) == axis_y_id
                || Some(action.source) == axis_z_id)
                && matches!(action.kind, UiActionKind::ValueChanged | UiActionKind::Submitted)
            {
                let axis = if Some(action.source) == axis_x_id {
                    "X"
                } else if Some(action.source) == axis_y_id {
                    "Y"
                } else {
                    "Z"
                };
                let val = match &action.value {
                    UiActionValue::Number(v) => format!("{v:.2}"),
                    UiActionValue::Text(s) => s.clone(),
                    _ => "已更新".to_owned(),
                };
                self.declarative.view_model_mut().insert(
                    "demo.anchor.readout".into(),
                    UiValue::Text(format!("已调整坐标轴 {axis} = {val}")),
                );
                changed = true;
            }
            // AlignmentStrip / AnchorPresetPicker 受控回写与选择反馈
            if (Some(action.source) == align_h_id
                || Some(action.source) == align_v_id
                || Some(action.source) == anchor_id)
                && matches!(action.kind, UiActionKind::SelectionChanged | UiActionKind::ValueChanged | UiActionKind::Activated)
            {
                let selected_text = match &action.value {
                    UiActionValue::Text(s) => Some(s.as_str()),
                    UiActionValue::Selection {
                        key: Some(eui::UiSelectionKey::Text(s)),
                        ..
                    } => Some(s.as_str()),
                    _ => None,
                };
                if Some(action.source) == anchor_id
                    && let Some(preset) = selected_text
                {
                    let preset_owned = preset.to_owned();
                    let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        action.source,
                        |w| {
                            if let Some(picker) =
                                w.as_any_mut().downcast_mut::<eui_components::AnchorPresetPickerWidget>()
                            {
                                picker.set_value(&preset_owned);
                            }
                        },
                    );
                } else if (Some(action.source) == align_h_id || Some(action.source) == align_v_id)
                    && let Some(choice) =
                        selected_text.and_then(eui_components::AlignmentChoice::parse)
                {
                    let _ = self.declarative.runtime_mut().scene_mut().with_widget_mut(
                        action.source,
                        |w| {
                            if let Some(strip) =
                                w.as_any_mut().downcast_mut::<eui_components::AlignmentStripWidget>()
                            {
                                strip.set_selected(Some(choice));
                            }
                        },
                    );
                }
                let label = format_action_selection(&action.value, "已更新");
                self.declarative.view_model_mut().insert(
                    "demo.anchor.readout".into(),
                    UiValue::Text(format!("当前对齐/锚点选择：{label}")),
                );
                changed = true;
            }
            // 面包屑点击导航或演练反馈（兼容 Text 与 Selection.key 两种载荷）
            if action.kind == UiActionKind::Activated {
                let bc_key = match &action.value {
                    UiActionValue::Text(key) => Some(key.as_str()),
                    UiActionValue::Selection {
                        key: Some(eui::UiSelectionKey::Text(key)),
                        ..
                    } => Some(key.as_str()),
                    _ => None,
                };
                if let Some(key) = bc_key
                    && (key.starts_with("nav:") || key.starts_with("demo:bc:"))
                {
                    let key_owned = key.to_owned();
                    changed |= self.handle_command(&key_owned);
                }
            }
            // 按钮命令
            if action.kind == UiActionKind::Activated
                && let Some(cmd) = self.declarative.command_for(action.source).map(str::to_owned)
            {
                changed |= self.handle_command(&cmd);
            }
        }

        let mut surface_gallery_picked = false;
        if self.active_route == "labs/surface" {
            let mut gallery_pick = None;
            if let Some(id) = self.declarative.output().id("studio-surface-stage") {
                let _ = self
                    .declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        if let Some(stage) = w
                            .as_any_mut()
                            .downcast_mut::<crate::surface_lab::StudioSurfaceStage>()
                        {
                            gallery_pick = stage.take_pending_gallery_preset();
                        }
                    });
            }
            if let Some(preset_key) = gallery_pick
                && self.surface_state.apply_preset(preset_key)
            {
                self.surface_state.stage_mode = crate::surface_lab::SurfaceStageMode::Hero;
                self.sync_surface_stage();
                self.push_message(
                    format!("已从三层矩阵载入「{}」", self.surface_state.active_preset_title),
                    MessageKind::Success,
                );
                surface_gallery_picked = true;
                changed = true;
            }
        }

        let (base, mut overlay, mut mesh_changed) = if bindings_captured || changed {
            let mut ui_dirty = changed;
            ui_dirty |= self.sync_search_query(false);
            ui_dirty |= self.sync_checkbox_group_visual();
            // 检查 Plot 二次函数参数滑块与图层开关是否变化
            let a = match self.declarative.view_model().get("demo.plot.a") {
                Some(UiValue::Number(v)) => *v,
                _ => self.plot_a,
            };
            let b = match self.declarative.view_model().get("demo.plot.b") {
                Some(UiValue::Number(v)) => *v,
                _ => self.plot_b,
            };
            let c = match self.declarative.view_model().get("demo.plot.c") {
                Some(UiValue::Number(v)) => *v,
                _ => self.plot_c,
            };
            let show_ref = match self.declarative.view_model().get("demo.plot.show_ref") {
                Some(UiValue::Bool(v)) => *v,
                _ => self.plot_show_ref,
            };
            let show_kp = match self.declarative.view_model().get("demo.plot.show_kp") {
                Some(UiValue::Bool(v)) => *v,
                _ => self.plot_show_kp,
            };
            let tick_axes = match self.declarative.view_model().get("demo.plot.tick_axes") {
                Some(UiValue::Bool(v)) => *v,
                _ => self.plot_tick_axes,
            };
            if (a - self.plot_a).abs() > 1e-4
                || (b - self.plot_b).abs() > 1e-4
                || (c - self.plot_c).abs() > 1e-4
                || show_ref != self.plot_show_ref
                || show_kp != self.plot_show_kp
                || tick_axes != self.plot_tick_axes
            {
                self.plot_a = a;
                self.plot_b = b;
                self.plot_c = c;
                self.plot_show_ref = show_ref;
                self.plot_show_kp = show_kp;
                self.plot_tick_axes = tick_axes;
                apply_quadratic_plot(
                    &mut self.declarative,
                    self.plot_a,
                    self.plot_b,
                    self.plot_c,
                    self.plot_show_ref,
                    self.plot_show_kp,
                    self.plot_tick_axes,
                    false,
                );
                ui_dirty = true;
            }
            if self.active_route == "labs/surface" && !surface_gallery_picked {
                let sf_dirty = {
                    let vm = self.declarative.view_model();
                    self.surface_state.pull_from_view_model(vm)
                };
                if sf_dirty {
                    self.sync_surface_stage();
                    ui_dirty = true;
                }
            }
            if self.active_route == "labs/frame-effects" {
                let (fx_dirty, warning) = {
                    let vm = self.declarative.view_model();
                    self.fx_state.pull_from_view_model(vm)
                };
                if let Some(msg) = warning {
                    self.push_message(msg, MessageKind::Warning);
                }
                if fx_dirty {
                    self.sync_fx_stage();
                    ui_dirty = true;
                }
            }
            ui_dirty |= sync_demo_readouts(&mut self.declarative);
            let bindings_changed = self.declarative.apply_bindings();
            if ui_dirty || bindings_changed {
                let (base, overlay) = self.declarative.runtime_mut().render_split(size);
                (base, overlay, true)
            } else {
                (frame.mesh, frame.overlay_mesh, frame.mesh_changed)
            }
        } else {
            (frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        };

        // DevTools Inspect It 蓝色高亮框与尺寸胶囊叠加到 overlay_mesh（关闭时零开销）
        let highlight_target = if self.inspect_picking {
            self.inspect_hovered.as_ref().map(|info| (info, true))
        } else if self.inspect_drawer_open {
            self.inspect_selected.as_ref().map(|info| (info, false))
        } else {
            None
        };
        if let Some((target, is_picking)) = highlight_target {
            let key = Some((target.id, target.bounds, is_picking, size));
            if mesh_changed || self.inspect_overlay_key != key || self.inspect_overlay_mesh.is_none() {
                let composed = crate::inspect_tool::compose_inspect_overlay(
                    overlay,
                    &self.font_atlas,
                    size,
                    target,
                    is_picking,
                );
                self.inspect_overlay_key = key;
                self.inspect_overlay_mesh = Some(composed.clone());
                overlay = Some(composed);
                mesh_changed = true;
            } else {
                overlay = self.inspect_overlay_mesh.clone();
            }
        } else if self.inspect_overlay_key.take().is_some() {
            self.inspect_overlay_mesh = None;
            mesh_changed = true;
        }
        FrameOutput::with_overlay(base, overlay, mesh_changed)
    }
}

fn format_action_selection(value: &UiActionValue, fallback: &str) -> String {
    match value {
        UiActionValue::Text(key) => key.clone(),
        UiActionValue::Selection {
            key: Some(eui::UiSelectionKey::Text(k)),
            ..
        } => k.clone(),
        UiActionValue::Selection { index, .. } => format!("#{index}"),
        UiActionValue::Item { key: Some(k), .. } => k.clone(),
        _ => fallback.to_owned(),
    }
}

/// 解析对齐 `eui-showcase-prototype.vercel.app` 的 Mica / Fluent 2 Light/Dark 主题令牌。
fn resolve_theme(mode: ThemeMode, density: ThemeDensity, motion_preset: MotionPreset) -> eui::Theme {
    let mut def = match mode {
        ThemeMode::Dark => {
            let mut d = ThemeDefinition::dark();
            d.palette = ThemePaletteDefinition {
                shell: SrgbColor::rgb(0x1d, 0x25, 0x34),
                canvas: SrgbColor::rgb(0x0d, 0x10, 0x17),
                surface: SrgbColor::rgb(0x17, 0x1e, 0x2a),
                elevated: SrgbColor::rgb(0x23, 0x2d, 0x40),
                field: SrgbColor::rgb(0x11, 0x17, 0x22),
                border: SrgbColor::rgb(0x31, 0x40, 0x5a),
                text: SrgbColor::rgb(0xe8, 0xed, 0xf6),
                muted: SrgbColor::rgb(0x94, 0xa3, 0xb8),
                accent: SrgbColor::rgb(0x25, 0x63, 0xeb),
                on_accent: SrgbColor::rgb(0xff, 0xff, 0xff),
                success: SrgbColor::rgb(0x4a, 0xde, 0x80),
                warning: SrgbColor::rgb(0xfb, 0xbf, 0x24),
                danger: SrgbColor::rgb(0xdc, 0x26, 0x26),
            };
            d
        }
        ThemeMode::Light => {
            let mut d = ThemeDefinition::light();
            d.palette = ThemePaletteDefinition {
                shell: SrgbColor::rgb(0xd9, 0xe2, 0xef),
                canvas: SrgbColor::rgb(0xe7, 0xed, 0xf5),
                surface: SrgbColor::rgb(0xff, 0xff, 0xff),
                elevated: SrgbColor::rgb(0xe3, 0xeb, 0xf5),
                field: SrgbColor::rgb(0xf2, 0xf5, 0xfa),
                border: SrgbColor::rgb(0xc3, 0xd0, 0xe2),
                text: SrgbColor::rgb(0x17, 0x23, 0x3a),
                muted: SrgbColor::rgb(0x51, 0x63, 0x7c),
                accent: SrgbColor::rgb(0x25, 0x63, 0xeb),
                on_accent: SrgbColor::rgb(0xff, 0xff, 0xff),
                success: SrgbColor::rgb(0x16, 0xa3, 0x4a),
                warning: SrgbColor::rgb(0xd9, 0x77, 0x06),
                danger: SrgbColor::rgb(0xdc, 0x26, 0x26),
            };
            d
        }
    };
    let base_metrics = ThemeMetrics::for_density(density);
    def.density = density;
    def.metrics = match density {
        ThemeDensity::Compact => ThemeMetrics {
            control_height: 30.0,
            corner_radius: 8.0,
            overlay_corner_radius: 12.0,
            spacing: 8.0,
            ..base_metrics
        },
        ThemeDensity::Comfortable => ThemeMetrics {
            control_height: 36.0,
            corner_radius: 8.0,
            overlay_corner_radius: 12.0,
            spacing: 12.0,
            ..base_metrics
        },
    };
    def.resolve().expect("resolved theme must remain valid").with_motion_preset(motion_preset)
}

fn density_label(density: ThemeDensity) -> &'static str {
    match density {
        ThemeDensity::Comfortable => "舒适 (Comfortable)",
        ThemeDensity::Compact => "紧凑 (Compact)",
    }
}

fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("runtime.platform".into(), UiValue::Text(PLATFORM_LABEL.into())),
        ("search.query".into(), UiValue::Text(String::new())),
        ("demo.button.state".into(), UiValue::Text("等待点击按钮".into())),
        (
            "demo.toolbar_split.last_event".into(),
            UiValue::Text("尚未触发操作 — 点击任意分裂按钮或工具栏项体验交互".into()),
        ),
        (
            "demo.new_controls.last_event".into(),
            UiValue::Text("尚未触发操作 — 点击任意新控件体验交互".into()),
        ),
        (
            "demo.new_comp.last_event".into(),
            UiValue::Text("尚未触发操作 — 检索命令或拖拽时间轴播放头".into()),
        ),
        ("demo.button.loading_text".into(), UiValue::Text("加载状态：空闲".into())),
        ("demo.icon.selected".into(), UiValue::Text("点击任意图标复制 icon-ref".into())),
        ("demo.input.basic".into(), UiValue::Text("EUI Studio".into())),
        ("demo.input.filename".into(), UiValue::Text("shell".into())),
        ("demo.input.secret".into(), UiValue::Text("cell-token-2026".into())),
        ("demo.input.readonly".into(), UiValue::Text("只读配置：eui_declarative v1".into())),
        (
            "demo.input.notes".into(),
            UiValue::Text("所有页面均由 .eui.xml + .eui.css 声明式描述。".into()),
        ),
        ("demo.select.backend".into(), UiValue::Text("metal".into())),
        ("demo.select.preset".into(), UiValue::Text("dock".into())),
        ("demo.checkbox.hotreload".into(), UiValue::Bool(true)),
        ("demo.checkbox.focus".into(), UiValue::Bool(false)),
        ("demo.checkbox.all".into(), UiValue::Bool(false)),
        ("demo.checkbox.macos".into(), UiValue::Bool(true)),
        ("demo.checkbox.web".into(), UiValue::Bool(true)),
        ("demo.checkbox.linux".into(), UiValue::Bool(false)),
        ("demo.switch.main".into(), UiValue::Bool(true)),
        ("demo.switch.compact".into(), UiValue::Bool(false)),
        ("demo.switch.labeled".into(), UiValue::Bool(true)),
        ("demo.slider.single".into(), UiValue::Number(72.0)),
        ("demo.slider.roughness".into(), UiValue::Number(0.35)),
        ("demo.slider.metallic".into(), UiValue::Number(0.90)),
        ("demo.slider.marks".into(), UiValue::Number(50.0)),
        (
            "demo.slider.range".into(),
            UiValue::Range {
                start: 20.0,
                end: 75.0,
            },
        ),
        ("demo.plot.freq".into(), UiValue::Number(1.2)),
        ("demo.plot.a".into(), UiValue::Number(0.5)),
        ("demo.plot.b".into(), UiValue::Number(0.0)),
        ("demo.plot.c".into(), UiValue::Number(-2.0)),
        ("demo.plot.show_ref".into(), UiValue::Bool(true)),
        ("demo.plot.show_kp".into(), UiValue::Bool(true)),
        ("demo.plot.tick_axes".into(), UiValue::Bool(true)),
        ("demo.plot.latex".into(), UiValue::Text("y = 0.50x^2 - 2.00".into())),
        ("demo.plot.a_val".into(), UiValue::Text("0.50".into())),
        ("demo.plot.b_val".into(), UiValue::Text("0.00".into())),
        ("demo.plot.c_val".into(), UiValue::Text("-2.00".into())),
        ("demo.plot.opening".into(), UiValue::Text("向上 ↑".into())),
        ("demo.plot.vertex".into(), UiValue::Text("(0.00, -2.00)".into())),
        ("demo.plot.disc".into(), UiValue::Text("4.00".into())),
        ("demo.plot.roots".into(), UiValue::Text("-2.00 , 2.00".into())),
        ("demo.plot.readout".into(), UiValue::Text("a=0.50 · b=0.00 · c=-2.00".into())),
        ("demo.progress.value".into(), UiValue::Number(64.0)),
        ("demo.message.readout".into(), UiValue::Text("累计触发提示：0 次".into())),
        ("demo.modal.readout".into(), UiValue::Text("等待打开对话框".into())),
        ("modal.basic.open".into(), UiValue::Bool(false)),
        ("modal.confirm.open".into(), UiValue::Bool(false)),
        ("modal.locked.open".into(), UiValue::Bool(false)),
        ("demo.typography.editable".into(), UiValue::Text("点击此处直接行内编辑文本".into())),
        ("demo.typography.readout".into(), UiValue::Text("当前可编辑文案：\"点击此处直接行内编辑文本\"".into())),
        ("demo.grid.readout".into(), UiValue::Text("当前网格列数：2 列（UniformGridPanel::set_columns）".into())),
        ("demo.breadcrumb.readout".into(), UiValue::Text("点击上方任意面包屑节点测试回调".into())),
        ("demo.segmented.view".into(), UiValue::Text("list".into())),
        ("demo.segmented.readout".into(), UiValue::Text("当前视图模式：list".into())),
        ("demo.dropdown.readout".into(), UiValue::Text("等待点击下拉菜单项".into())),
        ("demo.menu.readout".into(), UiValue::Text("当前选中菜单项：scene-graph".into())),
        ("demo.picker.date".into(), UiValue::Text("2026-12-23".into())),
        ("demo.picker.time".into(), UiValue::Text("09:30:00".into())),
        ("demo.picker.color".into(), UiValue::Text("#4C91FF".into())),
        ("demo.badge.count".into(), UiValue::Number(5.0)),
        ("demo.drawer.readout".into(), UiValue::Text("等待打开侧边抽屉".into())),
        ("demo.popover.readout".into(), UiValue::Text("等待触发 Popover / Popconfirm".into())),
        ("demo.workbench.readout".into(), UiValue::Text("工作台三区已展开（主=开 · 次=开 · 底=开）".into())),
        ("demo.inspector.readout".into(), UiValue::Text("Inspector 已解锁（可编辑属性）".into())),
        ("demo.anchor.readout".into(), UiValue::Text("当前对齐/锚点选择：左上".into())),
        ("demo.viewport.readout".into(), UiValue::Text("当前工具：平移 Gizmo (W)".into())),
        (
            "demo.viewport.hud_status".into(),
            UiValue::Text("当前工具：平移 Gizmo (W) · 已渲染 0 帧".into()),
        ),
        ("demo.console.command".into(), UiValue::Text(String::new())),
        ("demo.console.readout".into(), UiValue::Text("日志总数：3 · 控制台已就绪".into())),
        ("demo.project.readout".into(), UiValue::Text("当前视图模式：网格视图 (Tiles)".into())),
        (
            "demo.lab.formula".into(),
            UiValue::Text(r"\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}".into()),
        ),
        ("inspect.selector".into(), UiValue::Text("—".into())),
        ("inspect.uuid".into(), UiValue::Text("—".into())),
        ("inspect.bounds".into(), UiValue::Text("—".into())),
        ("inspect.layout".into(), UiValue::Text("—".into())),
        ("inspect.focus".into(), UiValue::Text("—".into())),
        ("inspect.path".into(), UiValue::Text("—".into())),
        ("inspect.sem_role".into(), UiValue::Text("—".into())),
        ("inspect.sem_label".into(), UiValue::Text("—".into())),
        ("inspect.sem_value".into(), UiValue::Text("—".into())),
        ("inspect.sem_state".into(), UiValue::Text("—".into())),
        ("inspect.sem_actions".into(), UiValue::Text("—".into())),
    ])
}

/// 辅助供测试验证：可变访问内部 DeclarativeUi。
#[cfg(test)]
impl EuiStudio {
    pub fn declarative_mut_for_test(&mut self) -> &mut DeclarativeUi {
        &mut self.declarative
    }
}

fn build_factories_and_resources() -> (
    WidgetFactoryRegistry,
    DeclarativeUiResources,
    Rc<RefCell<FontAtlas>>,
) {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories)
        .expect("register eui_components declarative factories");
    crate::studio_widgets::register_studio_factories(&mut factories)
        .expect("register eui_studio demo factories");

    let mut icon_registry = cell_icons::IconRegistry::default();
    icon_registry
        .register_pack(crate::load_builtin_icon_pack().expect("builtin icon pack"))
        .expect("register builtin icon pack");
    let icons = eui::IconResourceContext::shared(icon_registry);

    let image_atlas = Rc::new(RefCell::new(UiTextureAtlas::default()));
    {
        const W: u32 = 240;
        const H: u32 = 140;
        let pixels = build_sample_image_rgba(W, H);
        let handle = image_atlas.borrow_mut().insert_rgba8(W, H, &pixels);
        factories.set_image_resource(
            "studio/sample-artwork",
            eui::DeclarativeImageResource {
                handle,
                size: Vec2::new(W as f32, H as f32),
                sdf_distance_range: None,
            },
        );
    }

    let font_atlas = Rc::new(RefCell::new(build_studio_font_atlas()));
    let resources = DeclarativeUiResources::new(Rc::clone(&font_atlas), image_atlas)
        .with_icons(icons);
    (factories, resources, font_atlas)
}

#[cfg(not(target_arch = "wasm32"))]
fn build_studio_font_atlas() -> FontAtlas {
    FontAtlas::default()
}

/// Web (WASM) 端在启动阶段通过 HTTP 并行 fetch 静态字体资源（不内嵌进 `.wasm`），
/// 注册 Inter / JetBrains Mono / Noto Sans SC（无衬线现代黑体）。
#[cfg(target_arch = "wasm32")]
fn build_studio_font_atlas() -> FontAtlas {
    use eui::{FontFamily, FontFamilyList, FontManager, FontRole, FontStyle, FontWeight};

    let mut manager = FontManager::platform_default();
    if let Some(fonts) = crate::take_web_bundled_fonts() {
        let _ = manager.register_font_variant(
            "Inter",
            &fonts.inter_regular,
            FontWeight::REGULAR,
            FontStyle::Normal,
        );
        let _ = manager.register_font_variant(
            "Inter",
            &fonts.inter_semibold,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
        );
        let _ = manager.register_font_variant(
            "JetBrains Mono",
            &fonts.jb_mono_regular,
            FontWeight::REGULAR,
            FontStyle::Normal,
        );
        let _ = manager.register_font_variant(
            "JetBrains Mono",
            &fonts.jb_mono_semibold,
            FontWeight::SEMIBOLD,
            FontStyle::Normal,
        );
        let _ = manager.register_font("Noto Sans SC", &fonts.noto_sans_sc_regular);
    }
    let ui_families = FontFamilyList::new([
        FontFamily::named("Inter"),
        FontFamily::named("Noto Sans SC"),
    ]);
    let mono_families = FontFamilyList::new([
        FontFamily::named("JetBrains Mono"),
        FontFamily::named("Noto Sans SC"),
    ]);
    manager.set_default_family(FontRole::Ui, ui_families.clone());
    manager.set_default_family(FontRole::Body, ui_families.clone());
    manager.set_default_family(FontRole::Title, ui_families);
    manager.set_default_family(FontRole::Code, mono_families.clone());
    manager.set_default_family(FontRole::Monospace, mono_families);
    FontAtlas::with_manager(manager)
}

/// 生成用于 `Image` 控件演示的程序化 RGBA8 风景位图（黄昏渐变、太阳、远近山脉与水面反光）。
fn build_sample_image_rgba(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    let wf = width.max(1) as f32;
    let hf = height.max(1) as f32;
    let sun_x = wf * 0.68;
    let sun_y = hf * 0.34;
    let sun_r = hf * 0.16;
    let horizon = hf * 0.72;

    for y in 0..height {
        let yf = y as f32;
        let v = yf / hf;
        for x in 0..width {
            let xf = x as f32;
            let u = xf / wf;

            // 黄昏天空渐变
            let mut r = 24.0 + u * 58.0 + (1.0 - (v - 0.62).abs().min(0.62) / 0.62) * 140.0;
            let mut g = 34.0 + (1.0 - v) * 48.0 + (1.0 - (v - 0.68).abs().min(0.68) / 0.68) * 90.0;
            let mut b = 88.0 + (1.0 - u) * 70.0 + (1.0 - v) * 42.0;

            // 太阳光晕与圆盘
            let dx = xf - sun_x;
            let dy = yf - sun_y;
            let dist = (dx * dx + dy * dy).sqrt();
            let halo = (1.0 - dist / (sun_r * 3.4)).max(0.0).powi(2);
            r += halo * 120.0;
            g += halo * 86.0;
            b += halo * 34.0;
            if dist <= sun_r {
                let edge = ((sun_r - dist) / 2.0).clamp(0.0, 1.0);
                r = r * (1.0 - edge) + 255.0 * edge;
                g = g * (1.0 - edge) + 224.0 * edge;
                b = b * (1.0 - edge) + 148.0 * edge;
            }

            // 远山
            let far_ridge =
                hf * 0.56 - (u * 5.2).sin() * hf * 0.08 - (u * 11.7 + 0.8).cos() * hf * 0.04;
            if yf >= far_ridge && yf < horizon {
                r = 48.0 + u * 26.0;
                g = 52.0 + u * 18.0;
                b = 98.0 + (1.0 - v) * 28.0;
            }

            // 近山
            let near_ridge =
                hf * 0.64 - (u * 3.8 + 1.9).sin() * hf * 0.11 - (u * 9.3 + 2.1).sin() * hf * 0.035;
            if yf >= near_ridge && yf < horizon {
                r = 22.0 + u * 16.0;
                g = 30.0 + u * 18.0;
                b = 54.0 + (1.0 - u) * 18.0;
            }

            // 水面与波纹高光
            if yf >= horizon {
                let depth = ((yf - horizon) / (hf - horizon).max(1.0)).clamp(0.0, 1.0);
                let shimmer = ((yf * 0.7).sin() * 0.5 + 0.5)
                    * (1.0 - ((xf - sun_x).abs() / (sun_r * 1.9 + depth * 28.0))).max(0.0);
                r = 18.0 + (1.0 - depth) * 52.0 + shimmer * 195.0;
                g = 30.0 + (1.0 - depth) * 56.0 + shimmer * 145.0;
                b = 62.0 + (1.0 - depth) * 62.0 + shimmer * 78.0;
            }

            // 极细对角比例参照框，便于直观观察 Cover/Contain/Stretch
            if x < 2 || x + 2 >= width || y < 2 || y + 2 >= height {
                r = 255.0;
                g = 255.0;
                b = 255.0;
            }

            pixels.push(r.clamp(0.0, 255.0) as u8);
            pixels.push(g.clamp(0.0, 255.0) as u8);
            pixels.push(b.clamp(0.0, 255.0) as u8);
            pixels.push(255);
        }
    }
    pixels
}

/// 为 `Image` 展示页中的平铺样本设置 `Tiled` 绘制模式（`cover`/`contain`/`stretch` 已直接由 XML `fit` 属性声明）。
fn configure_demo_images(declarative: &mut DeclarativeUi) {
    use eui::widgets::image::{Image, ImageDrawType, ImageTiling};
    if let Some(id) = declarative.output().id("demo-image-tiled") {
        let _ = declarative.runtime_mut().scene_mut().with_widget_mut(id, |w| {
            if let Some(img) = w.as_any_mut().downcast_mut::<Image>() {
                img.style_mut().draw = ImageDrawType::Tiled(ImageTiling {
                    tile_size: Some(Vec2::new(48.0, 28.0)),
                    spacing: Vec2::new(3.0, 3.0),
                    offset: Vec2::ZERO,
                });
            }
        });
    }
}

/// 辅助供测试验证：当前 TabView 选中索引与 active_route 一致。
#[cfg(test)]
pub fn active_tab_route(studio: &EuiStudio) -> Option<&'static str> {
    let tabs_id = studio.declarative.output().id("page-tabs")?;
    let active_idx = studio
        .declarative
        .runtime()
        .scene()
        .with_widget(tabs_id, |w| {
            let tabs = w.as_any().downcast_ref::<TabView>()?;
            let active = tabs.active()?;
            tabs.pages().iter().position(|p| p.id() == active)
        })
        .flatten()?;
    crate::registry::entry_by_tab_index(active_idx).map(|e| e.route)
}
