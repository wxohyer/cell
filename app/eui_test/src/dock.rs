use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, DockItem, DockPanel, DockRegion, DockSize, Frame, FrameContainer, HBox,
    Label, LabelStyle, Panel, SegmentedControl, SegmentedEvent, SizeBox, TabEvent, TabId, TabView,
    Text, TextStyle, UiFrame, UiRuntime, VBox, Widget, WidgetId,
};
use input::UiInputFrame;
use log::info;
use math::{Color32, CornerRadii, Stroke, UiMesh, Vec2};
use render::UiDebugMode;
use std::collections::HashMap;

const ROOT_PADDING: f32 = 20.0;
const MIN_DOCK_HEIGHT: f32 = 320.0;
const MIN_DOCK_WIDTH: f32 = 320.0;
const SIZE_EPSILON: f32 = 0.5;
const UI_RENDER_PIPELINE_OPTIONS: [(UiDebugMode, &str); 3] = [
    (UiDebugMode::Normal, "标准填充"),
    (UiDebugMode::Wireframe, "线框调试"),
    (UiDebugMode::Overlay, "填充 + 线框"),
];

pub struct DockTabUi {
    runtime: UiRuntime,
    dock_panel_id: WidgetId,
    dock_container_id: WidgetId,
    tab_view_id: WidgetId,
    add_tab_button_id: WidgetId,
    cycle_tab_button_id: WidgetId,
    toggle_sidebar_button_id: WidgetId,
    status_label_id: WidgetId,
    render_mode_segmented_id: WidgetId,
    render_mode_status_label_id: WidgetId,
    frame_render_toggle_button_id: WidgetId,
    frame_render_status_label_id: WidgetId,
    render_mode_selected: UiDebugMode,
    tab_titles: HashMap<TabId, String>,
    next_tab_index: usize,
    sidebar_visible: bool,
    nine_patch_enabled: bool,
}

impl DockTabUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(20.0);
        root.set_spacing(14.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        title_style.color = Color32::from_rgb(232, 240, 255);
        root.push(Text::new("Dock Panel & TabView 演示", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(198, 206, 224);
        root.push(Text::new(
            "展示 DockPanel 分割布局与 TabView 标签页的交互，用于模拟编辑器工作区。",
            info_style,
        ));

        let mut dock = DockPanel::new();
        {
            let style = dock.style_mut();
            style.container.background = Some(Color32::from_rgb(24, 32, 48));
            style.container.border_color = Some(Color32::from_rgba_unmultiplied(20, 32, 56, 200));
            style.container.border_width = 1.0;
            style.container.corner_radii = CornerRadii::same(18.0);
            style.padding = Vec2::splat(12.0);
            style.splitter_size = 6.0;
            style.splitter_color = Color32::from_rgba_unmultiplied(90, 115, 168, 120);
            style.splitter_hover_color = Color32::from_rgba_unmultiplied(120, 160, 220, 160);
            style.splitter_active_color = Color32::from_rgba_unmultiplied(142, 190, 255, 220);
        }
        let dock_panel_id = dock.id();

        let (top_item, add_tab_button_id, cycle_tab_button_id, toggle_sidebar_button_id) =
            Self::build_top_bar();
        dock.set_top(top_item);

        dock.set_left(Self::build_sidebar_item());
        let (
            bottom_item,
            status_label_id,
            render_mode_segmented_id,
            render_mode_status_label_id,
            frame_render_toggle_button_id,
            frame_render_status_label_id,
        ) = Self::build_bottom_panel();
        dock.set_bottom(bottom_item);

        let (tab_view, tab_titles, next_tab_index) = Self::build_tab_view();
        let tab_view_id = tab_view.id();
        dock.set_center(tab_view);

        let dock_widget = FrameContainer::new(
            Frame::none()
                .with_fill(Some(Color32::from_rgb(18, 26, 38)))
                .with_rounding(CornerRadii::same(16.0))
                .with_stroke(Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(60, 88, 142, 160),
                ))),
            Box::new(dock),
        );
        let mut dock_container = SizeBox::new();
        dock_container.set_padding(Vec2::ZERO);
        let dock_container_id = dock_container.id();
        dock_container.set_child(Box::new(dock_widget));
        root.add_child(Box::new(dock_container));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        let mut ui = Self {
            runtime,
            dock_panel_id,
            tab_view_id,
            add_tab_button_id,
            cycle_tab_button_id,
            toggle_sidebar_button_id,
            status_label_id,
            render_mode_segmented_id,
            render_mode_status_label_id,
            frame_render_toggle_button_id,
            frame_render_status_label_id,
            render_mode_selected: UiDebugMode::Normal,
            tab_titles,
            next_tab_index,
            sidebar_visible: true,
            dock_container_id,
            nine_patch_enabled: true,
        };

        ui.update_sidebar_button_label();
        let _ = ui.update_status_label("准备就绪");
        ui.update_render_mode_status_label();
        ui.runtime.set_nine_patch_enabled(ui.nine_patch_enabled);
        ui.update_frame_render_status_label();
        ui.update_frame_render_button_label();
        ui
    }

    pub fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    pub fn ui_atlas(&self) -> eui::SharedUiAtlas {
        self.runtime.ui_atlas()
    }

    pub fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    pub fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    pub fn render(&mut self, size: Vec2) -> UiMesh {
        self.runtime.render(size)
    }

    pub fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.add_tab_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.add_tab();
            } else if *id == self.cycle_tab_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.cycle_active_tab();
            } else if *id == self.toggle_sidebar_button_id && matches!(event, ButtonEvent::Clicked)
            {
                ui_changed |= self.toggle_sidebar();
            } else if *id == self.frame_render_toggle_button_id
                && matches!(event, ButtonEvent::Clicked)
            {
                self.nine_patch_enabled = !self.nine_patch_enabled;
                self.runtime.set_nine_patch_enabled(self.nine_patch_enabled);
                ui_changed = true;
                ui_changed |= self.update_frame_render_status_label();
                ui_changed |= self.update_frame_render_button_label();
                let mode = if self.nine_patch_enabled {
                    "九宫格渲染"
                } else {
                    "常规渲染"
                };
                info!("Dock frame render mode toggled to {mode}");
            }
        }

        for (id, event) in &frame.tab_events {
            if *id == self.tab_view_id {
                match event {
                    TabEvent::Selected(tab_id) => {
                        let title = self.tab_title(*tab_id);
                        ui_changed |= self.update_status_label(format!("切换到标签页：{title}"));
                        info!("Tab selected: {title}");
                    }
                    TabEvent::CloseRequested(tab_id) => {
                        ui_changed |= self.close_tab(*tab_id);
                    }
                    TabEvent::None => {}
                }
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id == self.render_mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    if let Some(mode) = Self::render_mode_from_index(*index) {
                        if self.render_mode_selected != mode {
                            self.render_mode_selected = mode;
                            ui_changed |= self.update_render_mode_status_label();
                            let label = Self::render_mode_label(mode);
                            info!("UI render mode changed: {label}");
                        }
                    }
                }
            }
        }

        ui_changed |= self.ensure_dock_fills_view(size);

        if ui_changed {
            self.render(size)
        } else {
            frame.mesh
        }
    }

    fn add_tab(&mut self) -> bool {
        let title = format!("临时标签 {}", self.next_tab_index);
        let ordinal = self.next_tab_index;
        self.next_tab_index += 1;
        let Some(tab_view) = self.tab_view_mut() else {
            return false;
        };
        let content = Self::make_dynamic_tab_page(&title, ordinal);
        let tab_id = tab_view.push_with_widget(title.clone(), content);
        tab_view.set_active(tab_id);
        let _ = tab_view;
        self.tab_titles.insert(tab_id, title.clone());
        info!("Added tab: {title}");
        self.update_status_label(format!("新建标签页：{title}"))
    }

    fn cycle_active_tab(&mut self) -> bool {
        let Some(tab_view) = self.tab_view_mut() else {
            return false;
        };
        let len = tab_view.pages().len();
        let active = tab_view.active();
        if len <= 1 {
            let active_id = active;
            let _ = tab_view;
            let message = active_id
                .map(|id| format!("当前仅有一个标签页：{}", self.tab_title(id)))
                .unwrap_or_else(|| "当前没有标签页".to_string());
            return self.update_status_label(message);
        }

        let next_id = {
            let pages = tab_view.pages();
            let current_index = active
                .and_then(|id| pages.iter().position(|page| page.id() == id))
                .unwrap_or(0);
            pages[(current_index + 1) % len].id()
        };
        tab_view.set_active(next_id);
        let _ = tab_view;
        let title = self.tab_title(next_id);
        info!("Switched tab via cycle button: {title}");
        self.update_status_label(format!("切换到标签页：{title}"))
    }

    fn toggle_sidebar(&mut self) -> bool {
        let currently_visible = self.sidebar_visible;
        let mut modified = false;
        if let Some(dock) = self.dock_panel_mut() {
            if currently_visible {
                dock.remove(DockRegion::Left);
            } else {
                dock.set_left(Self::build_sidebar_item());
            }
            modified = true;
        }

        if modified {
            self.sidebar_visible = !currently_visible;
            let mut ui_changed = true;
            ui_changed |= self.update_sidebar_button_label();
            let status = if self.sidebar_visible {
                "侧边栏已显示"
            } else {
                "侧边栏已隐藏"
            };
            ui_changed |= self.update_status_label(status);
            info!("Sidebar visibility changed: {}", self.sidebar_visible);
            return ui_changed;
        }

        false
    }

    fn close_tab(&mut self, tab_id: TabId) -> bool {
        let Some(tab_view) = self.tab_view_mut() else {
            return false;
        };
        let removed = tab_view.remove(tab_id);
        let pages_empty = tab_view.pages().is_empty();
        let _ = tab_view;
        if removed.is_none() {
            return false;
        }
        let title = self
            .tab_titles
            .remove(&tab_id)
            .unwrap_or_else(|| "未知标签".to_string());
        info!("Closed tab: {title}");
        let message = if pages_empty {
            "所有标签页均已关闭".to_string()
        } else {
            format!("关闭标签页：{title}")
        };
        self.update_status_label(message)
    }

    fn build_top_bar() -> (DockItem, WidgetId, WidgetId, WidgetId) {
        let mut bar = HBox::new();
        bar.set_padding(Vec2::new(16.0, 12.0));
        bar.set_spacing(12.0);

        let mut heading_style = TextStyle::default();
        heading_style.font_size = 18.0;
        heading_style.color = Color32::from_rgb(214, 226, 246);
        bar.push(Text::new("工作区控制", heading_style));

        let add_tab_button_id = bar.push(Button::new("新建标签页"));
        let cycle_tab_button_id = bar.push(Button::new("切换下一个标签"));
        let toggle_sidebar_button_id = bar.push(Button::new("隐藏侧边栏"));

        let frame = Frame::none()
            .with_fill(Some(Color32::from_rgb(34, 46, 68)))
            .with_rounding(CornerRadii::same(14.0))
            .with_stroke(Some(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(72, 98, 154, 180),
            )));

        (
            DockItem::new(
                FrameContainer::new(frame, Box::new(bar)),
                DockSize::Pixels(72.0),
            ),
            add_tab_button_id,
            cycle_tab_button_id,
            toggle_sidebar_button_id,
        )
    }

    fn build_sidebar_item() -> DockItem {
        let mut sidebar = VBox::new();
        sidebar.set_padding(Vec2::new(16.0, 16.0));
        sidebar.set_spacing(10.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 18.0;
        title_style.color = Color32::from_rgb(214, 224, 242);
        sidebar.push(Text::new("资源浏览器", title_style));

        let mut info_style = LabelStyle::default();
        info_style.text_color = Color32::from_rgb(176, 192, 220);
        info_style.background = None;
        info_style.border_width = 0.0;

        for line in [
            "• 浏览关卡、材质与蓝图资源。",
            "• 拖拽资源到视口创建实例。",
            "• 右键资源可打开上下文菜单。",
            "• 使用顶部按钮可以重新打开该面板。",
        ] {
            sidebar.push(Label::with_style(line, info_style));
        }

        let frame = Frame::none()
            .with_fill(Some(Color32::from_rgb(30, 42, 60)))
            .with_rounding(CornerRadii::same(14.0))
            .with_stroke(Some(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(60, 86, 132, 140),
            )));

        DockItem::new(
            FrameContainer::new(frame, Box::new(sidebar)),
            DockSize::Fraction(0.24),
        )
        .min_size(180.0)
        .resizable(true)
    }

    fn build_bottom_panel() -> (DockItem, WidgetId, WidgetId, WidgetId, WidgetId, WidgetId) {
        let mut container = VBox::new();
        container.set_padding(Vec2::new(16.0, 14.0));
        container.set_spacing(8.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 16.0;
        title_style.color = Color32::from_rgb(214, 224, 242);
        container.push(Text::new("事件记录", title_style));

        let mut status_style = LabelStyle::default();
        status_style.text_color = Color32::from_rgb(180, 198, 224);
        status_style.background = None;
        status_style.border_width = 0.0;
        let status_label_id =
            container.push(Label::with_style("Dock 状态：准备就绪", status_style));

        container.push(Label::new("渲染调试：切换 UI 渲染管线模式"));
        let render_mode_segmented =
            SegmentedControl::new(UI_RENDER_PIPELINE_OPTIONS.iter().map(|(_, label)| *label));
        let render_mode_segmented_id = container.push(render_mode_segmented);
        let initial_label = UI_RENDER_PIPELINE_OPTIONS
            .first()
            .map(|(_, label)| *label)
            .unwrap_or("标准填充");
        let render_mode_status_label_id =
            container.push(Label::new(format!("UI 渲染模式：{initial_label}")));

        container.push(Label::new("Frame 渲染：切换九宫格与常规模式"));
        let frame_render_status_label_id = container.push(Label::new("Frame 渲染：九宫格渲染"));
        let frame_render_toggle_button_id = container.push(Button::new("切换常规/九宫格渲染"));

        let frame = Frame::none()
            .with_fill(Some(Color32::from_rgb(26, 36, 54)))
            .with_rounding(CornerRadii::same(14.0))
            .with_stroke(Some(Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(58, 84, 132, 150),
            )));

        (
            DockItem::new(
                FrameContainer::new(frame, Box::new(container)),
                DockSize::Pixels(160.0),
            )
            .min_size(120.0)
            .resizable(true),
            status_label_id,
            render_mode_segmented_id,
            render_mode_status_label_id,
            frame_render_toggle_button_id,
            frame_render_status_label_id,
        )
    }

    fn build_tab_view() -> (TabView, HashMap<TabId, String>, usize) {
        let mut tab_view = TabView::new();
        {
            let style = tab_view.style_mut();
            style.bar_background = Color32::from_rgb(26, 34, 52);
            style.active_tab_color = Color32::from_rgb(70, 110, 220);
            style.inactive_tab_color = Color32::from_rgb(48, 58, 82);
            style.hover_tab_color = Color32::from_rgb(86, 100, 132);
            style.active_text_color = Color32::from_rgb(240, 246, 255);
            style.inactive_text_color = Color32::from_rgb(204, 212, 232);
            style.hover_text_color = Color32::from_rgb(255, 255, 255);
            style.container.background = Some(Color32::from_rgb(32, 42, 60));
            style.container.border_color = Some(Color32::from_rgba_unmultiplied(40, 60, 100, 140));
            style.container.border_width = 1.0;
            style.container.corner_radii = CornerRadii::same(14.0);
            style.content_padding = Vec2::new(18.0, 18.0);
        }

        let mut titles = HashMap::new();
        for (title, summary, accent) in [
            (
                "世界总览",
                "集中展示场景统计、光照与性能指标，便于监控整体状态。",
                Color32::from_rgb(122, 191, 255),
            ),
            (
                "关卡蓝图",
                "编辑事件图、变量与调试节点，构建世界交互逻辑。",
                Color32::from_rgb(147, 167, 255),
            ),
            (
                "材质编辑器",
                "组合节点与参数以调节材质效果，支持实时预览。",
                Color32::from_rgb(124, 214, 255),
            ),
        ] {
            let content = Self::make_tab_page(title, summary, accent);
            let tab_id = tab_view.push_with_widget(title, content);
            titles.insert(tab_id, title.to_string());
        }

        let next_tab_index = titles.len() + 1;
        (tab_view, titles, next_tab_index)
    }

    fn make_tab_page(title: &str, summary: &str, accent: Color32) -> FrameContainer {
        let mut column = VBox::new();
        column.set_padding(Vec2::new(18.0, 18.0));
        column.set_spacing(12.0);

        let mut heading = TextStyle::default();
        heading.font_size = 24.0;
        heading.color = accent;
        column.push(Text::new(title, heading));

        let mut body = TextStyle::default();
        body.font_size = 16.0;
        body.color = Color32::from_rgb(208, 216, 232);
        column.push(Text::new(summary, body));

        let mut tip_style = LabelStyle::default();
        tip_style.text_color = Color32::from_rgb(170, 188, 218);
        tip_style.background = None;
        tip_style.border_width = 0.0;
        column.push(Label::with_style(
            "提示：拖动分割线可调整布局，点击标签右侧按钮可关闭页面。",
            tip_style,
        ));

        FrameContainer::new(
            Frame::none()
                .with_fill(Some(Color32::from_rgb(36, 48, 68)))
                .with_rounding(CornerRadii::same(14.0))
                .with_stroke(Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(80, 110, 160, 160),
                ))),
            Box::new(column),
        )
    }

    fn make_dynamic_tab_page(title: &str, ordinal: usize) -> FrameContainer {
        let summary =
            format!("临时工作区 #{ordinal}，用于测试 DockPanel 与 TabView 的动态增删与刷新。");
        Self::make_tab_page(title, &summary, Color32::from_rgb(132, 206, 255))
    }

    fn update_status_label(&mut self, message: impl Into<String>) -> bool {
        let text = format!("Dock 状态：{}", message.into());
        self.set_label_text(self.status_label_id, text)
    }

    fn update_sidebar_button_label(&mut self) -> bool {
        let label = if self.sidebar_visible {
            "隐藏侧边栏"
        } else {
            "显示侧边栏"
        };
        if let Some(button) = self.sidebar_button_mut() {
            if button.label() != label {
                button.set_label(label);
                return true;
            }
        }
        false
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let new_text = text.into();
        if let Some(label) = self
            .runtime
            .scene_mut()
            .widget_mut(id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Label>())
        {
            if label.text() != new_text {
                label.set_text(new_text);
                return true;
            }
        }
        false
    }

    fn update_render_mode_status_label(&mut self) -> bool {
        let label = Self::render_mode_label(self.render_mode_selected);
        self.set_label_text(
            self.render_mode_status_label_id,
            format!("UI 渲染模式：{label}"),
        )
    }

    fn update_frame_render_status_label(&mut self) -> bool {
        let label = Self::frame_render_label(self.nine_patch_enabled);
        self.set_label_text(
            self.frame_render_status_label_id,
            format!("Frame 渲染：{label}"),
        )
    }

    fn update_frame_render_button_label(&mut self) -> bool {
        let label = if self.nine_patch_enabled {
            "切换为常规渲染"
        } else {
            "切换为九宫格渲染"
        };
        if let Some(button) = self.frame_render_button_mut() {
            if button.label() != label {
                button.set_label(label);
                return true;
            }
        }
        false
    }

    fn render_mode_from_index(index: usize) -> Option<UiDebugMode> {
        UI_RENDER_PIPELINE_OPTIONS.get(index).map(|(mode, _)| *mode)
    }

    fn render_mode_label(mode: UiDebugMode) -> &'static str {
        UI_RENDER_PIPELINE_OPTIONS
            .iter()
            .find(|(candidate, _)| *candidate == mode)
            .map(|(_, label)| *label)
            .unwrap_or("标准填充")
    }

    fn frame_render_label(enabled: bool) -> &'static str {
        if enabled {
            "九宫格渲染"
        } else {
            "常规渲染"
        }
    }

    fn tab_title(&self, id: TabId) -> String {
        self.tab_titles
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "临时标签".to_string())
    }

    fn dock_panel_mut(&mut self) -> Option<&mut DockPanel> {
        let widget = self.runtime.scene_mut().widget_mut(self.dock_panel_id)?;
        widget.as_any_mut().downcast_mut::<DockPanel>()
    }

    fn tab_view_mut(&mut self) -> Option<&mut TabView> {
        let dock = self.dock_panel_mut()?;
        let center = dock.center_mut()?;
        center.as_mut().as_any_mut().downcast_mut::<TabView>()
    }

    fn sidebar_button_mut(&mut self) -> Option<&mut Button> {
        let widget = self
            .runtime
            .scene_mut()
            .widget_mut(self.toggle_sidebar_button_id)?;
        widget.as_any_mut().downcast_mut::<Button>()
    }

    fn frame_render_button_mut(&mut self) -> Option<&mut Button> {
        let widget = self
            .runtime
            .scene_mut()
            .widget_mut(self.frame_render_toggle_button_id)?;
        widget.as_any_mut().downcast_mut::<Button>()
    }

    fn ensure_dock_fills_view(&mut self, size: Vec2) -> bool {
        let Some(bounds) = self
            .runtime
            .scene()
            .widget(self.dock_container_id)
            .map(|widget| widget.bounds())
        else {
            return false;
        };

        let dock_top = bounds.min.y;
        let dock_left = bounds.min.x;
        let current_size = bounds.size();

        let max_height = (size.y - dock_top).max(0.0);
        let desired_height = (size.y - ROOT_PADDING - dock_top).max(0.0);
        let min_height = MIN_DOCK_HEIGHT.min(max_height);
        let target_height = desired_height.min(max_height).max(min_height);

        let max_width = (size.x - dock_left).max(0.0);
        let desired_width = (size.x - ROOT_PADDING - dock_left).max(0.0);
        let min_width = MIN_DOCK_WIDTH.min(max_width);
        let target_width = desired_width.min(max_width).max(min_width);

        let height_changed = (current_size.y - target_height).abs() > SIZE_EPSILON;
        let width_changed = (current_size.x - target_width).abs() > SIZE_EPSILON;

        if !height_changed && !width_changed {
            return false;
        }

        let scene = self.runtime.scene_mut();
        if let Some(size_box) = scene
            .widget_mut(self.dock_container_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<SizeBox>())
        {
            size_box.set_height(Some(target_height));
            size_box.set_min_height(Some(target_height));
            size_box.set_max_height(Some(target_height));
            size_box.set_width(Some(target_width));
            size_box.set_min_width(Some(target_width));
            size_box.set_max_width(Some(target_width));
            return true;
        }

        false
    }
}

impl DemoUi for DockTabUi {
    fn init() -> Self {
        DockTabUi::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        DockTabUi::font_atlas(self)
    }

    fn ui_atlas(&self) -> eui::SharedUiAtlas {
        DockTabUi::ui_atlas(self)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        DockTabUi::apply_input(self, input);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        DockTabUi::update(self, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        DockTabUi::process_frame(self, frame, size)
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        self.render_mode_selected
    }
}
