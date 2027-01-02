//! Fluids Studio — 基于 EUI Workbench 的流体模拟与可视化工作台。

mod inspect_tool;

use std::collections::BTreeMap;

use eui::{
    AutoComplete, AutoCompleteOption, Button, DeclarativeUi, Drawer, FontAtlas, Message,
    MessageConfig, MessageKind, SharedFontAtlas, SharedUiMesh, SizeBox, ThemeDefinition,
    UiActionKind, UiActionValue, UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, UiValue, Widget,
    WidgetFactoryRegistry, WidgetId,
};
use eui_components::{
    ImageViewport, Workbench, WorkbenchPanelPosition, WorkbenchRegion, WorkbenchSide,
    WorkbenchStylePatch,
};
use eui_winit::{
    EuiApplication, FrameOutput, NativeMenuGroup, NativeMenuItem, PlatformCapabilities,
    UiDebugMode, WindowChromeHitTest, WindowSpec,
};
use input::{InputConfig, InputFrame, UiInputEventKind, UiInputKey};
use math::{Rect, Vec2};

const STUDIO_XML: &str = include_str!("../ui/studio.eui.xml");
const STUDIO_CSS: &str = include_str!("../ui/studio.eui.css");

fn main() -> anyhow::Result<()> {
    let mut spec = WindowSpec::new("Cell · Fluids Studio", (1360, 840)).with_min_size(960, 600);
    if PlatformCapabilities::current().supports_title_bar_overlay() {
        spec = spec.with_title_bar_overlay();
    }
    eui_winit::run_app::<FluidsStudio>(spec)
}

struct FluidsStudio {
    ui: DeclarativeUi,
    font_atlas: SharedFontAtlas,
    workbench: WidgetId,
    command_input: WidgetId,
    view_grid: WidgetId,
    panel_tabs: WidgetId,
    viewport: WidgetId,
    platform: PlatformCapabilities,
    last_size: Option<Vec2>,
    clipboard_pending: Option<String>,
    suppress_shortcut_text: bool,
    mesh_wireframe: bool,
    inspect_picking: bool,
    inspect_drawer_open: bool,
    inspect_hovered: Option<inspect_tool::WidgetInspectInfo>,
    inspect_selected: Option<inspect_tool::WidgetInspectInfo>,
    inspect_overlay_key: Option<(WidgetId, Rect, bool, Vec2)>,
    inspect_overlay_mesh: Option<SharedUiMesh>,
}

impl FluidsStudio {
    fn with_workbench(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        let mut changed = false;
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.workbench, |widget| {
                if let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() {
                    apply(workbench);
                    changed = true;
                }
            });
        changed
    }

    fn set_status(&mut self, left: impl Into<String>) {
        let text = left.into();
        self.with_workbench(|workbench| {
            workbench.chrome_mut().status_left = text;
        });
    }

    fn configure_workbench(&mut self) {
        let leading_inset = self.platform.title_bar_leading_inset();
        self.with_workbench(|workbench| {
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(leading_inset),
                ..WorkbenchStylePatch::default()
            });
            let chrome = workbench.chrome_mut();
            chrome.application_name = "Fluids Studio".into();
            chrome.command_center_text = "Fluids Studio · 搜索或执行命令".into();
            chrome.status_left = "就绪 · Workbench".into();
            chrome.status_right = "3D Viewport · Idle".into();
        });

        let options = layout_command_groups()
            .into_iter()
            .flat_map(|group| {
                group.items.into_iter().map(move |item| {
                    AutoCompleteOption::new(format!("command:{}", item.command), item.title)
                        .with_secondary(group.title.clone())
                })
            })
            .collect::<Vec<_>>();
        self.ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.command_input, |widget| {
                if let Some(search) = widget.as_any_mut().downcast_mut::<AutoComplete>() {
                    search.set_options(options);
                }
            });
    }

    fn push_message(&mut self, text: impl Into<String>, kind: MessageKind) {
        let text = text.into();
        if let Some(msg_id) = self.ui.output().id("studio-message") {
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(msg_id, |w| {
                    if let Some(messages) = w.as_any_mut().downcast_mut::<Message>() {
                        messages.open(MessageConfig::new(text.clone(), kind).closable(true));
                    }
                });
        }
    }

    fn widget_screen_bounds(&self, dom_id: &str) -> Option<Rect> {
        fn walk(widget: &dyn Widget, target: WidgetId, offset: Vec2) -> Option<Rect> {
            if widget.id() == target {
                let b = widget.bounds();
                if b.width() > 0.0 && b.height() > 0.0 {
                    return Some(Rect::from_min_max(b.min + offset, b.max + offset));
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
        let target = self.ui.output().id(dom_id)?;
        walk(self.ui.runtime().scene().root(), target, Vec2::ZERO)
    }

    fn pointer_inside_widget(&self, dom_id: &str, pos: Vec2) -> bool {
        self.widget_screen_bounds(dom_id).is_some_and(|b| {
            pos.x >= b.min.x && pos.x <= b.max.x && pos.y >= b.min.y && pos.y <= b.max.y
        })
    }

    fn set_mesh_wireframe(&mut self, enabled: bool) {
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
        let Some(btn_id) = self.ui.output().id("wireframe-toggle-btn") else {
            return;
        };
        let enabled = self.mesh_wireframe;
        let palette = self.ui.theme().palette;
        let _ = self
            .ui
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
                        style.hover.background = palette.elevated;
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
            self.push_message(
                "Inspect 模式已开启：悬停预览，单击检查，Esc 取消",
                MessageKind::Info,
            );
        }
    }

    fn sync_inspect_toggle_button(&mut self) {
        let Some(btn_id) = self.ui.output().id("inspect-toggle-btn") else {
            return;
        };
        let picking = self.inspect_picking;
        let palette = self.ui.theme().palette;
        let _ = self
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(btn_id, |w| {
                if let Some(btn) = w.as_any_mut().downcast_mut::<Button>() {
                    btn.set_label(if picking { "拾取中…" } else { "检查" });
                    let style = btn.style_mut();
                    if picking {
                        style.normal.background = palette.accent;
                        style.normal.text_color = palette.on_accent;
                        style.normal.border_color = Some(palette.accent);
                    } else {
                        style.normal.background = [0, 0, 0, 0].into();
                        style.normal.text_color = palette.muted;
                        style.normal.border_color = None;
                    }
                }
            });
    }

    fn set_inspector_drawer_open(&mut self, open: bool) {
        self.inspect_drawer_open = open;
        if let Some(id) = self.ui.output().id("studio-inspector-drawer") {
            let _ = self
                .ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |w| {
                    if let Some(drawer) = w.as_any_mut().downcast_mut::<Drawer>() {
                        drawer.set_open(open);
                    }
                });
        }
    }

    fn select_inspected_widget(&mut self, info: inspect_tool::WidgetInspectInfo) {
        let vm = self.ui.view_model_mut();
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
        self.ui.apply_bindings();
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

    fn process_ui_input(&mut self, ui_input: &UiInputFrame) {
        let mods = ui_input.modifiers();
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

        if ui_input.cancel_requested() && self.inspect_picking {
            self.set_inspect_picking(false);
        }
    }

    fn execute(&mut self, command: &str) -> bool {
        if command == "debug:wireframe-toggle" {
            self.set_mesh_wireframe(!self.mesh_wireframe);
            return true;
        }
        if let Some(insp_cmd) = command.strip_prefix("inspect:") {
            return self.handle_inspect_command(insp_cmd);
        }
        let mut status = None;
        let changed = self.with_workbench(|workbench| match command {
            "toggle-primary" => {
                workbench.toggle_primary_side_bar();
                status = Some("已切换主侧栏".to_owned());
            }
            "toggle-secondary" => {
                workbench.toggle_secondary_side_bar();
                status = Some("已切换辅助侧栏".to_owned());
            }
            "toggle-panel" => {
                workbench.toggle_panel();
                status = Some("已切换底部面板".to_owned());
            }
            "toggle-activity" => {
                let visible = !workbench.layout_state().activity_bar_visible;
                workbench.set_region_visible(WorkbenchRegion::ActivityBar, visible);
                status = Some("已切换活动栏".to_owned());
            }
            "move-primary" => {
                let side = match workbench.layout_state().primary_side {
                    WorkbenchSide::Left => WorkbenchSide::Right,
                    WorkbenchSide::Right => WorkbenchSide::Left,
                };
                workbench.set_primary_side(side);
                status = Some(format!("主侧栏已移动到 {side:?}"));
            }
            "panel-bottom" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Bottom);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至底部".to_owned());
            }
            "panel-left" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Left);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至左侧".to_owned());
            }
            "panel-right" => {
                workbench.set_panel_position(WorkbenchPanelPosition::Right);
                workbench.set_region_visible(WorkbenchRegion::Panel, true);
                status = Some("面板已移至右侧".to_owned());
            }
            "maximize-panel" => {
                let maximized = !workbench.layout_state().panel_maximized;
                workbench.set_panel_maximized(maximized);
                status = Some(if maximized {
                    "面板已最大化".to_owned()
                } else {
                    "面板已还原".to_owned()
                });
            }
            "reset-layout" => {
                workbench.reset_layout();
                status = Some("工作台布局已重置".to_owned());
            }
            _ => {}
        });
        if let Some(status) = status {
            self.set_status(status);
        }
        changed
    }
}

impl EuiApplication for FluidsStudio {
    fn init() -> Self {
        let platform = PlatformCapabilities::current();
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).expect("注册编辑器组件");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("读取 Cell 图标包"))
            .expect("注册 Cell 图标包");
        let font_atlas = FontAtlas::default_shared();
        let resources = eui::DeclarativeUiResources::new(
            font_atlas.clone(),
            eui::image::UiTextureAtlas::default_shared(),
        )
        .with_icons(eui::IconResourceContext::shared(icons));
        let view_model = BTreeMap::from([
            ("studio.command".into(), UiValue::Text(String::new())),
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
        ]);
        let ui = DeclarativeUi::with_shared_resources_and_theme(
            STUDIO_XML,
            STUDIO_CSS,
            &factories,
            view_model,
            ThemeDefinition::dark().resolve().expect("解析深色主题"),
            resources,
        )
        .expect("创建 Fluids Studio Workbench");
        let id = |name: &str| ui.output().id(name).expect("Fluids Studio 控件");
        let mut studio = Self {
            workbench: id("workbench"),
            command_input: id("studio-command"),
            view_grid: id("view-grid"),
            panel_tabs: id("panel-tabs"),
            viewport: id("viewport"),
            ui,
            font_atlas,
            platform,
            last_size: None,
            clipboard_pending: None,
            suppress_shortcut_text: false,
            mesh_wireframe: false,
            inspect_picking: false,
            inspect_drawer_open: false,
            inspect_hovered: None,
            inspect_selected: None,
            inspect_overlay_key: None,
            inspect_overlay_mesh: None,
        };
        let viewport = studio.viewport;
        studio
            .ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(viewport, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ImageViewport>()
                    .expect("流体视口")
                    .set_emit_gestures(true);
            });
        let _ = (studio.view_grid, studio.panel_tabs);
        studio.configure_workbench();
        studio
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_pending.take()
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
        .expect("fluids studio input config")
    }

    fn native_menu_groups(&self) -> Vec<NativeMenuGroup> {
        if self.platform.supports_native_menu() {
            layout_command_groups()
        } else {
            Vec::new()
        }
    }

    fn handle_native_menu_command(&mut self, command: &str) -> bool {
        self.execute(command)
    }

    fn process_input(&mut self, input: &InputFrame, _size: Vec2) {
        self.process_ui_input(input.ui());
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        if self.last_size != Some(size) {
            self.last_size = Some(size);
            if let Some(root_id) = self.ui.output().id("studio-root") {
                let _ = self
                    .ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(root_id, |w| {
                        if let Some(root) = w.as_any_mut().downcast_mut::<SizeBox>() {
                            root.set_width(Some(size.x));
                            root.set_height(Some(size.y));
                        }
                    });
            }
        }
        let suppress_shortcut = std::mem::take(&mut self.suppress_shortcut_text);
        let mut suppress_pointer_click = false;
        if self.inspect_picking
            && let Some(pos) = input.pointer_position()
        {
            let over_controls = self.pointer_inside_widget("inspect-toggle-btn", pos)
                || (self.inspect_drawer_open
                    && self.pointer_inside_widget("studio-inspector-drawer", pos));
            if !over_controls {
                let mut exclude = Vec::with_capacity(3);
                if let Some(id) = self.ui.output().id("inspect-toggle-btn") {
                    exclude.push(id);
                }
                if let Some(id) = self.ui.output().id("studio-inspector-drawer") {
                    exclude.push(id);
                }
                if let Some(id) = self.ui.output().id("studio-message") {
                    exclude.push(id);
                }
                let hit = inspect_tool::inspect_widget_at(
                    self.ui.runtime().scene(),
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
        let neutral = UiInputFrame::default();
        let effective_input = if suppress_pointer_click || suppress_shortcut {
            &neutral
        } else {
            input
        };
        self.ui
            .runtime_mut()
            .update_with_input(size, effective_input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let mut changed = self.ui.capture_bindings(&frame);
        let inspect_drawer_id = self.ui.output().id("studio-inspector-drawer");
        for action in &frame.actions {
            if Some(action.source) == inspect_drawer_id
                && matches!(action.kind, UiActionKind::Dismissed | UiActionKind::Closed)
            {
                self.inspect_drawer_open = false;
                self.inspect_selected = None;
                changed = true;
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(cmd) = self.ui.command_for(action.source).map(str::to_owned)
            {
                changed |= self.execute(&cmd);
                continue;
            }
            if action.source == self.command_input {
                match (&action.kind, &action.value) {
                    (UiActionKind::Submitted, UiActionValue::Text(value)) => {
                        if let Some(command) = value.strip_prefix("command:") {
                            changed |= self.execute(command);
                        }
                    }
                    (
                        UiActionKind::SelectionChanged,
                        UiActionValue::Selection {
                            key: Some(UiSelectionKey::Text(value)),
                            ..
                        },
                    ) => {
                        if let Some(command) = value.strip_prefix("command:") {
                            changed |= self.execute(command);
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut mesh_changed = changed || frame.mesh_changed;
        let (mesh, mut overlay_mesh) = if changed {
            self.ui.apply_bindings();
            self.ui.runtime_mut().render_split(size)
        } else {
            (frame.mesh, frame.overlay_mesh)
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
            if mesh_changed
                || self.inspect_overlay_key != key
                || self.inspect_overlay_mesh.is_none()
            {
                let composed = inspect_tool::compose_inspect_overlay(
                    overlay_mesh,
                    &self.font_atlas,
                    size,
                    target,
                    is_picking,
                );
                self.inspect_overlay_key = key;
                self.inspect_overlay_mesh = Some(composed.clone());
                overlay_mesh = Some(composed);
                mesh_changed = true;
            } else {
                overlay_mesh = self.inspect_overlay_mesh.clone();
            }
        } else if self.inspect_overlay_key.take().is_some() {
            self.inspect_overlay_mesh = None;
            mesh_changed = true;
        }

        FrameOutput::with_overlay(mesh, overlay_mesh, mesh_changed)
    }

    fn window_chrome_hit_test(&self, position: Vec2, window_size: Vec2) -> WindowChromeHitTest {
        if !self.platform.supports_title_bar_overlay() {
            return WindowChromeHitTest::Client;
        }
        if self
            .window_chrome_interactive_regions(window_size)
            .into_iter()
            .any(|bounds| {
                position.x >= bounds.min.x
                    && position.x <= bounds.max.x
                    && position.y >= bounds.min.y
                    && position.y <= bounds.max.y
            })
        {
            return WindowChromeHitTest::InteractiveTitleBar;
        }
        self.ui
            .runtime()
            .scene()
            .with_widget(self.workbench, |widget| {
                let Some(workbench) = widget.as_any().downcast_ref::<Workbench>() else {
                    return WindowChromeHitTest::Client;
                };
                if workbench.is_title_bar_drag_region(position) {
                    WindowChromeHitTest::DragRegion
                } else {
                    WindowChromeHitTest::Client
                }
            })
            .unwrap_or(WindowChromeHitTest::Client)
    }

    fn window_chrome_interactive_regions(&self, _window_size: Vec2) -> Vec<Rect> {
        if !self.platform.supports_title_bar_overlay() {
            return Vec::new();
        }
        let scene = self.ui.runtime().scene();
        let mut regions = scene
            .with_widget(self.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .map(|workbench| {
                        workbench
                            .title_bar_interactive_regions_with_overlays(scene.overlay_manager())
                    })
            })
            .flatten()
            .unwrap_or_default();
        for dom_id in ["wireframe-toggle-btn", "inspect-toggle-btn"] {
            if let Some(btn_bounds) = self.widget_screen_bounds(dom_id) {
                regions.push(btn_bounds);
            }
        }
        regions
    }
}

fn layout_command_groups() -> Vec<NativeMenuGroup> {
    vec![
        NativeMenuGroup::new(
            "Side Bars",
            [
                NativeMenuItem::new("toggle-primary", "Toggle Primary Side Bar"),
                NativeMenuItem::new("toggle-secondary", "Toggle Secondary Side Bar"),
                NativeMenuItem::new("move-primary", "Move Primary Side Bar"),
                NativeMenuItem::new("toggle-activity", "Toggle Activity Bar"),
            ],
        ),
        NativeMenuGroup::new(
            "Panel",
            [
                NativeMenuItem::new("toggle-panel", "Toggle Panel"),
                NativeMenuItem::new("panel-bottom", "Move Panel to Bottom"),
                NativeMenuItem::new("panel-left", "Move Panel to Left"),
                NativeMenuItem::new("panel-right", "Move Panel to Right"),
                NativeMenuItem::new("maximize-panel", "Maximize Panel"),
                NativeMenuItem::new("reset-layout", "Reset Workbench Layout"),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_components::{SideBarHost, WorkbenchViewGrid};
    use input::{UiInputCollector, UiModifiers};

    #[test]
    fn builds_full_workbench_topology_and_executes_layout_commands() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        let scene = studio.runtime().scene();
        assert!(
            scene
                .with_widget(studio.workbench, |w| w.as_any().is::<Workbench>())
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(studio.view_grid, |w| w.as_any().is::<WorkbenchViewGrid>())
                .unwrap_or(false)
        );
        assert!(
            scene
                .with_widget(studio.panel_tabs, |w| w.as_any().is::<SideBarHost>())
                .unwrap_or(false)
        );

        let bounds = scene
            .with_widget(studio.workbench, |w| w.bounds())
            .expect("工作台边界");
        assert_eq!(bounds.size(), size);
        let viewport_bounds = scene
            .with_widget(studio.viewport, |w| w.bounds())
            .expect("视口边界");
        assert!(viewport_bounds.size().x >= 360.0);
        assert!(viewport_bounds.size().y >= 200.0);

        assert!(studio.execute("toggle-primary"));
        assert!(studio.execute("toggle-secondary"));
        assert!(studio.execute("toggle-panel"));
        let snapshot = studio
            .runtime()
            .scene()
            .with_widget(studio.workbench, |w| {
                w.as_any().downcast_ref::<Workbench>().unwrap().snapshot()
            })
            .unwrap();
        assert!(!snapshot.primary_side_bar_visible);
        assert!(!snapshot.secondary_side_bar_visible);
        assert!(!snapshot.panel_visible);

        assert!(studio.execute("reset-layout"));
        let reset = studio
            .runtime()
            .scene()
            .with_widget(studio.workbench, |w| {
                w.as_any().downcast_ref::<Workbench>().unwrap().snapshot()
            })
            .unwrap();
        assert!(reset.primary_side_bar_visible);
        assert!(reset.secondary_side_bar_visible);
        assert!(reset.panel_visible);
    }

    #[test]
    fn inspect_tool_picks_widget_populates_drawer_and_copies_clipboard() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        // 顶部检查按钮位于标题栏右侧且注册为可交互区域
        let toggle_bounds = studio
            .widget_screen_bounds("inspect-toggle-btn")
            .expect("检查按钮应已布局");
        assert!(toggle_bounds.min.y < 35.0);
        assert!(toggle_bounds.max.x > size.x * 0.5);
        if studio.platform.supports_title_bar_overlay() {
            let center = Vec2::new(
                (toggle_bounds.min.x + toggle_bounds.max.x) * 0.5,
                (toggle_bounds.min.y + toggle_bounds.max.y) * 0.5,
            );
            assert_eq!(
                studio.window_chrome_hit_test(center, size),
                WindowChromeHitTest::InteractiveTitleBar
            );
        }

        // ⌘⇧C 开启拾取模式，Esc 退出拾取模式
        let mut collector = UiInputCollector::default();
        collector.modifiers_input(UiModifiers {
            command: true,
            shift: true,
            ..UiModifiers::default()
        });
        collector.key_input(UiInputKey::Character("c".into()), true, false);
        let cmd_shift_c = collector.next_frame_with_delta(None, 0.0);
        studio.process_ui_input(&cmd_shift_c);
        assert!(studio.inspect_picking);

        collector.modifiers_input(UiModifiers::default());
        collector.key_input(UiInputKey::Escape, true, false);
        let esc = collector.next_frame_with_delta(None, 0.0);
        studio.process_ui_input(&esc);
        assert!(!studio.inspect_picking);

        // 通过命令重新开启拾取并悬停 + 点击 3D 视口区域
        assert!(studio.execute("inspect:toggle"));
        assert!(studio.inspect_picking);

        let vp_bounds = studio
            .widget_screen_bounds("viewport")
            .expect("视口应已布局");
        let vp_center = Vec2::new(
            (vp_bounds.min.x + vp_bounds.max.x) * 0.5,
            (vp_bounds.min.y + vp_bounds.max.y) * 0.5,
        );

        collector.pointer_moved(vp_center);
        let hover_input = collector.next_frame_with_delta(Some(vp_center), 0.0);
        let hover_frame = studio.update(&hover_input, size);
        let hover_out = studio.process_frame(hover_frame, size);
        assert!(studio.inspect_hovered.is_some());
        assert!(hover_out.overlay_mesh.is_some());

        collector.primary_pressed();
        let click_input = collector.next_frame_with_delta(Some(vp_center), 0.0);
        let click_frame = studio.update(&click_input, size);
        let click_out = studio.process_frame(click_frame, size);
        assert!(!studio.inspect_picking);
        assert!(studio.inspect_drawer_open);
        assert!(studio.inspect_selected.is_some());
        assert!(click_out.overlay_mesh.is_some());
        assert!(matches!(
            studio.ui.view_model().get("inspect.selector"),
            Some(UiValue::Text(text)) if text.contains("viewport")
        ));

        // 复制 ID 与 JSON 到剪贴板
        assert!(studio.execute("inspect:copy-id"));
        assert_eq!(studio.take_clipboard_text().as_deref(), Some("viewport"));
        assert!(studio.execute("inspect:copy-json"));
        let json = studio.take_clipboard_text().expect("应输出 JSON");
        assert!(json.contains("\"test_id\": \"viewport\""));

        // 关闭检查器抽屉并清除高亮
        assert!(studio.execute("inspect:close"));
        assert!(!studio.inspect_drawer_open);
        assert!(studio.inspect_selected.is_none());
    }

    #[test]
    fn wireframe_toggle_switches_ui_debug_mode_and_registers_title_bar_hit_region() {
        let mut studio = FluidsStudio::init();
        let size = Vec2::new(1360.0, 840.0);
        let frame = studio.update(&UiInputFrame::default(), size);
        studio.process_frame(frame, size);

        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
        let btn_bounds = studio
            .widget_screen_bounds("wireframe-toggle-btn")
            .expect("网格渲染按钮应已布局");
        assert!(btn_bounds.min.y < 35.0);
        assert!(btn_bounds.max.x > size.x * 0.5);
        if studio.platform.supports_title_bar_overlay() {
            let center = Vec2::new(
                (btn_bounds.min.x + btn_bounds.max.x) * 0.5,
                (btn_bounds.min.y + btn_bounds.max.y) * 0.5,
            );
            assert_eq!(
                studio.window_chrome_hit_test(center, size),
                WindowChromeHitTest::InteractiveTitleBar
            );
        }

        assert!(studio.execute("debug:wireframe-toggle"));
        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Overlay);
        assert!(studio.execute("debug:wireframe-toggle"));
        assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
    }
}
