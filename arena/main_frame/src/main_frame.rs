use std::collections::BTreeMap;

use crate::preview::PlanPreview;
use crate::runtime::MainFrameApplication;
use eui::{
    BuildOutput, ButtonEvent, Canvas, CanvasTransform, DeclarativeError, Panel, SegmentedEvent,
    SizeBox, StyleSheet, UiDocument, UiFrame, UiRuntime, UiScene, UiValue, WidgetFactoryRegistry,
    WidgetId, WidgetRef,
};
use input::UiInputFrame;
use math::{Color32, UiMesh, Vec2};

const INITIAL_SIZE: Vec2 = Vec2::new(1280.0, 800.0);
#[cfg(test)]
const HEADER_HEIGHT: f32 = 56.0;
#[cfg(test)]
const NAVIGATION_WIDTH: f32 = 68.0;

const UI_XML: &str = include_str!("../ui/main_frame.eui.xml");
const LIGHT_CSS: &str = include_str!("../ui/light.eui.css");
const DARK_CSS: &str = include_str!("../ui/dark.eui.css");

#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))]
struct LayoutIds {
    root_size_box: WidgetId,
    header: WidgetId,
    body_dock: WidgetId,
    left_tabs: WidgetId,
    navigation: WidgetId,
    library: WidgetId,
    library_panel: WidgetId,
    canvas: WidgetId,
    plan_preview: WidgetId,
    view_mode: WidgetId,
    minimap: WidgetId,
    inspector: WidgetId,
}

pub struct MainFrameLayout {
    runtime: UiRuntime,
    document: BuildOutput,
    model: BTreeMap<String, UiValue>,
    ids: LayoutIds,
    last_root_size: Vec2,
}

impl MainFrameLayout {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let (runtime, document, model, ids) =
            build_runtime(size).expect("failed to build MainFrame declarative UI");
        Self {
            runtime,
            document,
            model,
            ids,
            last_root_size: size,
        }
    }

    fn sync_root_size(&mut self, size: Vec2) -> bool {
        if (size - self.last_root_size).length_squared() <= f32::EPSILON {
            return false;
        }
        self.last_root_size = size;
        let Some(size_box) = self
            .runtime
            .scene_mut()
            .widget_mut(self.ids.root_size_box)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<SizeBox>())
        else {
            return false;
        };
        size_box.set_width(Some(size.x));
        size_box.set_height(Some(size.y));
        true
    }

    fn set_status(&mut self, text: impl Into<String>) -> bool {
        let value = UiValue::Text(text.into());
        if self.model.get("ui.status") == Some(&value) {
            return false;
        }
        self.model.insert("ui.status".into(), value);
        true
    }

    fn execute_command(&mut self, command: &str) -> bool {
        let status = match command {
            "document.file" => "文件菜单：XML on-click 命令路由工作正常",
            "document.save" => "保存命令：ViewModel 与界面已解耦",
            "document.undo" => "撤销命令已触发",
            "document.redo" => "恢复命令已触发",
            "tools.open" => "工具入口：顶部 HBox 布局工作正常",
            "ai.open" => "AI 入口：顶部 HBox 布局工作正常",
            "render.open" => "渲染入口：顶部 HBox 布局工作正常",
            "help.search" => "搜索帮助入口可用",
            "collaboration.open" => "协作入口可用",
            "messages.open" => "消息入口可用",
            "nav.plan" => "一级导航：画户型",
            "nav.assets" => "一级导航：素材库",
            "nav.detail" => "一级导航：做深化",
            "nav.market" => "一级导航：应用市场",
            "nav.resources" => "一级导航：资源管理",
            "inspiration.create" => "Dropdown：已触发新建灵感项目",
            "inspiration.import" => "Dropdown：已触发导入灵感图",
            "inspiration.clear" => "Dropdown：已清除最近记录",
            "inspiration.share-link" => "Dropdown：分享链接已复制",
            "inspiration.export-image" => "Dropdown：已选择导出 PNG 图片",
            "inspiration.export-pdf" => "Dropdown：已选择导出 PDF 文档",
            "floor.add-above" => "已请求新建上层",
            "floor.add-below" => "已请求新建下层",
            _ => return false,
        };
        self.set_status(status)
    }

    fn update_plan_mode(&mut self, index: usize) -> bool {
        let Some(preview) = self
            .runtime
            .scene_mut()
            .widget_mut(self.ids.plan_preview)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<PlanPreview>())
        else {
            return false;
        };
        preview.set_mode(index);
        true
    }

    fn canvas_transform(&self) -> Option<CanvasTransform> {
        self.runtime
            .scene()
            .widget(self.ids.canvas)
            .and_then(|widget| widget.as_any().downcast_ref::<Canvas>())
            .map(Canvas::view_transform)
    }

    fn zoom_canvas(&mut self, delta: f32, cursor: Vec2) -> bool {
        let Some(transform) = self.canvas_transform() else {
            return false;
        };
        if !contains(transform.viewport, cursor) {
            return false;
        }

        let old_zoom = transform.zoom;
        let new_zoom = (old_zoom * 2.0_f32.powf(delta * 0.12)).clamp(0.35, 2.5);
        if (new_zoom - old_zoom).abs() <= 0.001 {
            return true;
        }
        let focus = transform.screen_to_canvas(cursor);
        let new_origin = Vec2::new(
            focus.x - (cursor.x - transform.viewport.min.x) / new_zoom,
            focus.y - (cursor.y - transform.viewport.min.y) / new_zoom,
        );
        if let Some(canvas) = self
            .runtime
            .scene_mut()
            .widget_mut(self.ids.canvas)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Canvas>())
        {
            canvas.set_view_zoom(new_zoom);
            canvas.set_view_origin(new_origin);
        }
        self.set_status(format!(
            "画布缩放 {:>3.0}% · 拖动画布平移 · 拖动左右分割线调整面板",
            new_zoom * 100.0
        ));
        true
    }
}

impl MainFrameApplication for MainFrameLayout {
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
        self.sync_root_size(size);
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut changed =
            self.document
                .capture_bindings(self.runtime.scene(), &frame, &mut self.model);

        for (id, event) in &frame.button_events {
            if !matches!(event, ButtonEvent::Clicked) {
                continue;
            }
            if let Some(command) = self.document.commands().command_for(*id).map(str::to_owned) {
                changed |= self.execute_command(&command);
            }
        }

        for (_, event) in &frame.menu_events {
            if let Some(command) = event.clicked.as_deref() {
                changed |= self.execute_command(command);
            }
        }

        for (_, event) in &frame.dropdown_events {
            if let Some(command) = event.menu.clicked.as_deref() {
                changed |= self.execute_command(command);
            } else if let Some((open, _)) = event.open_changed {
                changed |= self.set_status(if open {
                    "Dropdown：弹出菜单已打开"
                } else {
                    "Dropdown：弹出菜单已关闭"
                });
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id != self.ids.view_mode {
                continue;
            }
            if let SegmentedEvent::SelectionChanged { index, .. } = event {
                changed |= self.update_plan_mode(*index);
                changed |= self.set_status(if *index == 0 {
                    "已切换到 2D 平面视图"
                } else {
                    "已切换到 3D 框架视图"
                });
            }
        }

        for (_, event) in &frame.switch_events {
            changed |= self.set_status(format!(
                "底图显示：{}",
                if matches!(event, eui::SwitchEvent::Toggled(true)) {
                    "开启"
                } else {
                    "关闭"
                }
            ));
        }

        changed |= self
            .document
            .apply_bindings(self.runtime.scene_mut(), &self.model);
        if changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn set_scale_factor(&mut self, scale_factor: f32) {
        self.runtime.set_scale_factor(scale_factor);
    }

    fn handle_wheel_input(&mut self, delta: f32, cursor: Option<Vec2>) {
        if let Some(cursor) = cursor
            && self.zoom_canvas(delta, cursor)
        {
            return;
        }
        self.runtime.scroll(Vec2::new(0.0, -delta * 42.0));
    }
}

fn build_runtime(
    size: Vec2,
) -> Result<(UiRuntime, BuildOutput, BTreeMap<String, UiValue>, LayoutIds), DeclarativeError> {
    let document = UiDocument::parse(UI_XML)?;
    // 默认使用深色主题；设置 EUI_THEME=light 可切回浅色主题。
    let css = if std::env::var("EUI_THEME").as_deref() == Ok("light") {
        LIGHT_CSS
    } else {
        DARK_CSS
    };
    let styles = StyleSheet::parse(css)?;
    let mut factories = WidgetFactoryRegistry::new();
    factories.register("PlanPreview", |element, _| {
        let preview = if element.attribute("kind") == Some("minimap") {
            PlanPreview::minimap()
        } else {
            PlanPreview::workspace()
        };
        Ok::<WidgetRef, DeclarativeError>(Box::new(preview))
    });
    let mut output = document.build(&styles, &factories)?;
    let ids = LayoutIds::from_output(&output)?;

    let model = BTreeMap::from([
        ("asset.query".into(), UiValue::Text(String::new())),
        ("floor.area".into(), UiValue::Number(83.57)),
        ("floor.height".into(), UiValue::Number(2800.0)),
        ("floor.slab-thickness".into(), UiValue::Number(120.0)),
        ("view.wall-opacity".into(), UiValue::Number(0.0)),
        ("view.slab-opacity".into(), UiValue::Number(0.0)),
        ("view.background-visible".into(), UiValue::Bool(true)),
        ("viewport.mode".into(), UiValue::Number(1.0)),
        (
            "ui.status".into(),
            UiValue::Text("画布缩放 68% · 拖动画布平移 · 拖动左右分割线调整面板".into()),
        ),
    ]);

    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.style_mut().background = Some(Color32::from_rgb(241, 243, 247));
    root.add_child(output.take_root());
    let font = eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));
    let mut scene = UiScene::with_font(root, font);
    output.apply_bindings(&mut scene, &model);

    if let Some(size_box) = scene
        .widget_mut(ids.root_size_box)
        .and_then(|widget| widget.as_any_mut().downcast_mut::<SizeBox>())
    {
        size_box.set_width(Some(size.x));
        size_box.set_height(Some(size.y));
    }
    Ok((UiRuntime::new(scene), output, model, ids))
}

impl LayoutIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "MainFrame".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        let _status_label = id("status-label")?;
        Ok(Self {
            root_size_box: id("root-shell")?,
            header: id("header")?,
            body_dock: id("body-dock")?,
            left_tabs: id("left-tabs")?,
            navigation: id("navigation")?,
            library: id("library")?,
            library_panel: id("library-panel")?,
            canvas: id("canvas")?,
            plan_preview: id("plan-preview")?,
            view_mode: id("view-mode")?,
            minimap: id("minimap")?,
            inspector: id("inspector")?,
        })
    }
}

fn contains(rect: math::Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{
        DockPanel, Dropdown, DropdownEvent, DropdownPlacement, DropdownTrigger, Menu, MenuEntry,
        MenuEvent, MenuMode, Panel, TabView, Widget,
    };

    fn layout(size: Vec2) -> MainFrameLayout {
        let mut ui = MainFrameLayout::new_with_size(size);
        let mesh = ui.runtime.render(size);
        assert!(!mesh.vertices.is_empty() || !mesh.glyphs.is_empty());
        ui
    }

    fn bounds(ui: &MainFrameLayout, id: WidgetId) -> math::Rect {
        ui.runtime
            .scene()
            .widget(id)
            .unwrap_or_else(|| panic!("missing widget {id}"))
            .bounds()
    }

    #[test]
    fn xml_document_contains_commands_and_bindings() {
        let ui = layout(INITIAL_SIZE);
        assert!(ui.document.commands().len() >= 7);
        assert!(ui.document.bindings().len() >= 8);
        assert_eq!(ui.model["floor.height"], UiValue::Number(2800.0));
        let main_menu = ui
            .runtime
            .scene()
            .widget(ui.document.id("main-menu").expect("main menu id"))
            .and_then(|widget| widget.as_any().downcast_ref::<Menu>())
            .expect("top toolbar should be a Menu");
        assert_eq!(main_menu.mode(), MenuMode::Horizontal);
        assert!(!main_menu.selectable());
        assert_eq!(main_menu.entries().len(), 7);
    }

    #[test]
    fn menu_click_routes_through_command_and_bound_status() {
        let mut ui = layout(INITIAL_SIZE);
        let menu = ui.document.id("main-menu").expect("main menu id");
        let mut frame = UiFrame::default();
        frame.menu_events.push((
            menu,
            MenuEvent {
                clicked: Some("document.save".into()),
                ..Default::default()
            },
        ));

        ui.process_frame(frame, INITIAL_SIZE);

        assert_eq!(
            ui.model["ui.status"],
            UiValue::Text("保存命令：ViewModel 与界面已解耦".into())
        );
        let status = ui
            .runtime
            .scene()
            .widget(ui.document.id("status-label").unwrap())
            .and_then(|widget| widget.as_any().downcast_ref::<eui::Label>())
            .expect("bound status label");
        assert_eq!(status.text(), "保存命令：ViewModel 与界面已解耦");
    }

    #[test]
    fn inspiration_tab_builds_dropdown_feature_samples() {
        let mut ui = layout(INITIAL_SIZE);
        let actions = ui
            .runtime
            .scene()
            .widget(
                ui.document
                    .id("inspiration-actions")
                    .expect("actions dropdown id"),
            )
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .expect("inspiration actions should be a Dropdown");
        assert_eq!(actions.trigger(), DropdownTrigger::Click);
        assert_eq!(actions.placement(), DropdownPlacement::BottomLeft);
        assert_eq!(actions.menu().entries().len(), 4);
        assert!(matches!(actions.menu().entries()[0], MenuEntry::Group(_)));

        let share = ui
            .runtime
            .scene()
            .widget(
                ui.document
                    .id("inspiration-share")
                    .expect("share dropdown id"),
            )
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .expect("inspiration share should be a Dropdown");
        assert_eq!(share.trigger(), DropdownTrigger::Hover);
        assert_eq!(share.placement(), DropdownPlacement::RightTop);
        assert!(matches!(share.menu().entries()[1], MenuEntry::SubMenu(_)));

        let disabled = ui
            .runtime
            .scene()
            .widget(
                ui.document
                    .id("inspiration-disabled")
                    .expect("disabled dropdown id"),
            )
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .expect("disabled sample should be a Dropdown");
        assert!(disabled.is_disabled());

        let inspiration_tab = ui
            .runtime
            .scene()
            .widget(ui.ids.left_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .map(|tabs| tabs.pages()[1].id())
            .expect("inspiration tab id");
        ui.runtime
            .scene_mut()
            .widget_mut(ui.ids.left_tabs)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<TabView>())
            .expect("left tabs")
            .set_active(inspiration_tab);
        ui.runtime.render(INITIAL_SIZE);

        let actions_id = ui
            .document
            .id("inspiration-actions")
            .expect("actions dropdown id");
        let trigger_bounds = bounds(&ui, actions_id);
        assert!(trigger_bounds.width() > 200.0);
        assert!(trigger_bounds.height() >= 34.0);

        ui.runtime
            .scene_mut()
            .widget_mut(actions_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Dropdown>())
            .expect("actions dropdown")
            .set_open(true);
        ui.runtime.render(INITIAL_SIZE);
        let popup = ui
            .runtime
            .scene()
            .widget(actions_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Dropdown>())
            .and_then(Dropdown::popup_bounds)
            .expect("open dropdown popup bounds");
        assert!(popup.width() >= 196.0);
        assert!(popup.min.y > trigger_bounds.max.y);
        assert!(popup.min.x >= 0.0 && popup.max.x <= INITIAL_SIZE.x);
        assert!(popup.min.y >= 0.0 && popup.max.y <= INITIAL_SIZE.y);
    }

    #[test]
    fn dropdown_selection_routes_through_command_and_bound_status() {
        let mut ui = layout(INITIAL_SIZE);
        let dropdown = ui
            .document
            .id("inspiration-share")
            .expect("share dropdown id");
        let mut frame = UiFrame::default();
        frame.dropdown_events.push((
            dropdown,
            DropdownEvent {
                menu: MenuEvent {
                    clicked: Some("inspiration.export-pdf".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        ));

        ui.process_frame(frame, INITIAL_SIZE);

        assert_eq!(
            ui.model["ui.status"],
            UiValue::Text("Dropdown：已选择导出 PDF 文档".into())
        );
    }

    #[test]
    fn top_menus_fit_the_header_without_overlapping() {
        let ui = layout(INITIAL_SIZE);
        let header = bounds(&ui, ui.ids.header);
        let main_id = ui.document.id("main-menu").expect("main menu id");
        let actions_id = ui
            .document
            .id("header-actions-menu")
            .expect("header actions menu id");
        let main_bounds = bounds(&ui, main_id);
        let actions_bounds = bounds(&ui, actions_id);

        assert!(main_bounds.min.y >= header.min.y && main_bounds.max.y <= header.max.y);
        assert!(actions_bounds.min.y >= header.min.y && actions_bounds.max.y <= header.max.y);
        assert!(main_bounds.max.x <= actions_bounds.min.x + f32::EPSILON);

        let main_menu = ui
            .runtime
            .scene()
            .widget(main_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Menu>())
            .expect("main menu widget");
        assert_eq!(main_menu.style().background.a(), 0);
    }

    #[test]
    fn main_regions_follow_editor_shell_relationships() {
        let ui = layout(INITIAL_SIZE);
        let tabs = ui
            .runtime
            .scene()
            .widget(ui.ids.left_tabs)
            .and_then(|widget| widget.as_any().downcast_ref::<TabView>())
            .expect("left region should be a TabView");
        assert_eq!(tabs.pages().len(), 2);
        let header = bounds(&ui, ui.ids.header);
        let navigation = bounds(&ui, ui.ids.navigation);
        let library = bounds(&ui, ui.ids.library);
        let canvas = bounds(&ui, ui.ids.canvas);
        let minimap = bounds(&ui, ui.ids.minimap);
        let inspector = bounds(&ui, ui.ids.inspector);

        assert!((header.min.x - 0.0).abs() < 0.1);
        assert!((header.width() - INITIAL_SIZE.x).abs() < 0.1);
        assert!((header.height() - HEADER_HEIGHT).abs() < 0.1);
        assert!(navigation.min.y >= header.max.y - 0.1);
        assert!((navigation.width() - NAVIGATION_WIDTH).abs() < 0.1);
        assert!(library.min.x >= navigation.max.x - 0.1);
        assert!(canvas.min.x > library.min.x);
        assert!(minimap.min.x > canvas.min.x);
        assert!(inspector.min.x >= minimap.min.x - 0.1);
        assert!(inspector.min.y >= minimap.max.y - 0.1);
        assert!(canvas.width() > 300.0);
        assert!(canvas.height() > 400.0);
    }

    #[test]
    fn root_and_canvas_absorb_window_resize() {
        let mut ui = layout(INITIAL_SIZE);
        let initial_canvas = bounds(&ui, ui.ids.canvas);
        let compact = Vec2::new(1000.0, 640.0);
        ui.sync_root_size(compact);
        ui.runtime.render(compact);

        let header = bounds(&ui, ui.ids.header);
        let resized_canvas = bounds(&ui, ui.ids.canvas);
        assert!((header.width() - compact.x).abs() < 0.1);
        assert!((header.height() - HEADER_HEIGHT).abs() < 0.1);
        assert!(resized_canvas.width() < initial_canvas.width());
        assert!(resized_canvas.height() < initial_canvas.height());
        assert!(resized_canvas.width() > 100.0);
        assert!(resized_canvas.height() > 100.0);
    }

    #[test]
    fn canvas_is_clipped_to_the_center_viewport() {
        let ui = layout(INITIAL_SIZE);
        let canvas = ui
            .runtime
            .scene()
            .widget(ui.ids.canvas)
            .and_then(|widget| widget.as_any().downcast_ref::<Canvas>())
            .expect("canvas should remain discoverable through nested DockPanels");
        let transform = canvas.view_transform();
        assert_eq!(transform.viewport, canvas.bounds());
        assert!(transform.zoom >= 0.35 && transform.zoom <= 2.5);
        assert!(canvas.content_rect().width() > canvas.viewport_rect().width());
    }

    #[test]
    fn constrained_side_panels_expose_scroll_ranges() {
        let ui = layout(Vec2::new(1000.0, 600.0));
        let library = ui
            .runtime
            .scene()
            .widget(ui.ids.library_panel)
            .and_then(|widget| widget.as_any().downcast_ref::<Panel>())
            .expect("library panel should be reachable");
        assert!(library.vertical_scroll_range() > 0.0);
    }

    #[test]
    fn body_dock_keeps_a_non_empty_center_region() {
        let ui = layout(Vec2::new(900.0, 600.0));
        let body = ui
            .runtime
            .scene()
            .widget(ui.ids.body_dock)
            .and_then(|widget| widget.as_any().downcast_ref::<DockPanel>())
            .expect("body dock should be reachable");
        assert!(body.content_bounds().width() > 100.0);
        assert!(body.content_bounds().height() > 300.0);
    }
}
