use std::collections::HashMap;

use crate::runtime::UiExample;
use eui::{
    Button, ButtonEvent, DockItem, DockPanel, DockRegion, DockSize, Frame, FrameContainer, HBox,
    Label, Panel, TabEvent, TabId, TabView, Text, TextStyle, UiFrame, UiRuntime, VBox, Widget,
    WidgetId, WidgetRef,
};
use input::UiInputFrame;
use log::info;
use math::{Color32, CornerRadii, Vec2};

pub struct DockUi {
    runtime: UiRuntime,
    dock_panel_id: WidgetId,
    tab_view_id: WidgetId,
    tab_status_label_id: WidgetId,
    dock_status_label_id: WidgetId,
    add_tab_button_id: WidgetId,
    toggle_left_button_id: WidgetId,
    toggle_bottom_button_id: WidgetId,
    left_cache: Option<WidgetRef>,
    bottom_cache: Option<WidgetRef>,
    tab_titles: HashMap<TabId, String>,
    next_tab_index: usize,
}

impl DockUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        root.push(Text::new("DockPanel 与 TabView 布局测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(200, 208, 224);
        root.push(Text::new(
            "拖动分割条调整布局，点击按钮以切换面板或新增、关闭标签页。",
            info_style,
        ));

        let tab_status_label_id = root.push(Label::new("标签状态：初始化中"));
        let dock_status_label_id = root.push(Label::new(
            "Dock 面板：左侧内容浏览器 显示，底部输出日志 显示",
        ));

        let mut dock_panel = DockPanel::new();
        {
            let style = dock_panel.style_mut();
            style.padding = Vec2::new(12.0, 12.0);
            style.splitter_color = Color32::from_rgba_unmultiplied(255, 255, 255, 30);
            style.splitter_hover_color = Color32::from_rgba_unmultiplied(120, 180, 255, 120);
            style.splitter_active_color = Color32::from_rgba_unmultiplied(120, 180, 255, 200);
        }

        let (add_tab_button_id, toggle_left_button_id, toggle_bottom_button_id) = {
            let mut toolbar = HBox::new();
            toolbar.set_spacing(12.0);
            toolbar.set_padding(Vec2::new(14.0, 10.0));

            let add_tab_button_id = toolbar.push(Button::new("新建标签页"));
            let toggle_left_button_id = toolbar.push(Button::new("隐藏内容浏览器"));
            let toggle_bottom_button_id = toolbar.push(Button::new("隐藏输出日志"));
            toolbar.push(Label::new("提示：拖拽拆分条或标签即可预览交互"));

            let toolbar_frame = Frame::none()
                .with_fill(Some(Color32::from_rgb(33, 39, 55)))
                .with_rounding(CornerRadii::same(12.0));
            let framed_toolbar = FrameContainer::new(toolbar_frame, Box::new(toolbar));

            let _ = dock_panel.set_top(DockItem::new(framed_toolbar, DockSize::Pixels(64.0)));
            (
                add_tab_button_id,
                toggle_left_button_id,
                toggle_bottom_button_id,
            )
        };

        let mut tab_titles = HashMap::new();
        let mut tab_view = TabView::new();
        let mut first_tab = None;
        for (title, description, closable) in [
            ("关卡视口", "在中央查看当前关卡的实时画面。", false),
            ("材质编辑器", "调整材质参数，并在此处预览最终效果。", true),
            ("蓝图脚本", "编辑游戏逻辑蓝图，支持热重载与调试。", true),
        ] {
            let content = Self::make_tab_content(title, description);
            let tab_id = tab_view.push(title, content);
            if closable {
                if let Some(page) = tab_view.tab_mut(tab_id) {
                    page.set_closable(true);
                }
            }
            if first_tab.is_none() {
                first_tab = Some(tab_id);
            }
            tab_titles.insert(tab_id, title.to_string());
        }
        if let Some(id) = first_tab {
            tab_view.set_active(id);
        }

        let mut left_panel = Self::make_side_panel(
            "内容浏览器",
            &["关卡", "材质", "蓝图", "动画", "音频", "UI"],
        );
        left_panel.set_spacing(12.0);
        let left_item = DockItem::with_widget(Box::new(left_panel), DockSize::Pixels(260.0))
            .min_size(180.0)
            .resizable(true);
        let _ = dock_panel.set_left(left_item);

        let bottom_panel = Self::make_log_panel();
        let bottom_item = DockItem::with_widget(bottom_panel, DockSize::Pixels(180.0))
            .min_size(120.0)
            .resizable(true);
        let _ = dock_panel.set_bottom(bottom_item);

        let tab_view_id = dock_panel.set_center(tab_view);
        let dock_panel_id = root.add_child(Box::new(dock_panel));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        let mut ui = Self {
            runtime,
            dock_panel_id,
            tab_view_id,
            tab_status_label_id,
            dock_status_label_id,
            add_tab_button_id,
            toggle_left_button_id,
            toggle_bottom_button_id,
            left_cache: None,
            bottom_cache: None,
            tab_titles,
            next_tab_index: 4,
        };

        ui.update_dock_status_label();
        ui.refresh_active_tab_label();

        ui
    }

    fn handle_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.add_tab_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.add_document_tab();
            } else if *id == self.toggle_left_button_id && matches!(event, ButtonEvent::Clicked) {
                if self.toggle_left_panel() {
                    ui_changed = true;
                    ui_changed |= self.update_dock_status_label();
                }
            } else if *id == self.toggle_bottom_button_id && matches!(event, ButtonEvent::Clicked) {
                if self.toggle_bottom_panel() {
                    ui_changed = true;
                    ui_changed |= self.update_dock_status_label();
                }
            }
        }

        for (widget_id, event) in &frame.tab_events {
            if *widget_id == self.tab_view_id {
                match event {
                    TabEvent::Selected(tab_id) => {
                        let title = self
                            .tab_titles
                            .get(tab_id)
                            .cloned()
                            .unwrap_or_else(|| "未知标签".to_string());
                        ui_changed |= self.set_label_text(
                            self.tab_status_label_id,
                            format!("标签状态：当前选中 {title}"),
                        );
                        info!("Tab selected: {}", title);
                    }
                    TabEvent::CloseRequested(tab_id) => {
                        ui_changed |= self.handle_tab_close(*tab_id);
                    }
                    TabEvent::None => {}
                }
            }
        }

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn add_document_tab(&mut self) -> bool {
        let title = format!("临时文档 {}", self.next_tab_index);
        self.next_tab_index += 1;
        let content = Self::make_tab_content(&title, "用于测试的新建文档，可以自由关闭。");

        let tab_id = {
            let tab_id = if let Some(tab_view) = self.widget_mut::<TabView>(self.tab_view_id) {
                let tab_id = tab_view.push(title.clone(), content);
                if let Some(page) = tab_view.tab_mut(tab_id) {
                    page.set_closable(true);
                }
                tab_view.set_active(tab_id);
                Some(tab_id)
            } else {
                None
            };
            tab_id
        };

        if let Some(tab_id) = tab_id {
            self.tab_titles.insert(tab_id, title.clone());
            info!("Tab created: {}", title);
            let _ = self.set_label_text(
                self.tab_status_label_id,
                format!("标签状态：新增并选中 {title}"),
            );
            true
        } else {
            false
        }
    }

    fn handle_tab_close(&mut self, id: TabId) -> bool {
        let closed_title = self.tab_titles.get(&id).cloned();
        let (removed, active_after) = {
            if let Some(tab_view) = self.widget_mut::<TabView>(self.tab_view_id) {
                let removed = tab_view.remove(id).is_some();
                let active = tab_view.active();
                (removed, active)
            } else {
                (false, None)
            }
        };

        if !removed {
            return false;
        }

        self.tab_titles.remove(&id);
        let active_title = active_after
            .and_then(|tab| self.tab_titles.get(&tab))
            .cloned();

        let status = match (closed_title.clone(), active_title.clone()) {
            (Some(closed), Some(active)) => {
                format!("标签状态：关闭 {closed}，当前选中 {active}")
            }
            (Some(closed), None) => format!("标签状态：关闭 {closed}，当前无活动标签"),
            (None, Some(active)) => format!("标签状态：关闭未知标签，当前选中 {active}"),
            (None, None) => "标签状态：当前无活动标签".to_string(),
        };

        if let Some(title) = closed_title {
            info!("Tab closed: {}", title);
        } else {
            info!("Tab closed: <unknown>");
        }

        let mut changed = true;
        changed |= self.set_label_text(self.tab_status_label_id, status);
        changed
    }

    fn toggle_left_panel(&mut self) -> bool {
        if self.left_cache.is_none() {
            let removed = if let Some(dock) = self.widget_mut::<DockPanel>(self.dock_panel_id) {
                dock.remove(DockRegion::Left)
            } else {
                None
            };

            if let Some(widget) = removed {
                self.left_cache = Some(widget);
                let _ = self.update_toggle_button(self.toggle_left_button_id, "显示内容浏览器");
                info!("隐藏左侧内容浏览器");
                true
            } else {
                false
            }
        } else {
            let widget = self.left_cache.take();
            if let Some(widget) = widget {
                let mut restored = false;
                if let Some(dock) = self.widget_mut::<DockPanel>(self.dock_panel_id) {
                    dock.set_left(
                        DockItem::with_widget(widget, DockSize::Pixels(260.0))
                            .min_size(180.0)
                            .resizable(true),
                    );
                    restored = true;
                } else {
                    self.left_cache = Some(widget);
                }

                if restored {
                    let _ = self.update_toggle_button(self.toggle_left_button_id, "隐藏内容浏览器");
                    info!("显示左侧内容浏览器");
                    true
                } else {
                    false
                }
            } else {
                false
            }
        }
    }

    fn toggle_bottom_panel(&mut self) -> bool {
        if self.bottom_cache.is_none() {
            let removed = if let Some(dock) = self.widget_mut::<DockPanel>(self.dock_panel_id) {
                dock.remove(DockRegion::Bottom)
            } else {
                None
            };

            if let Some(widget) = removed {
                self.bottom_cache = Some(widget);
                let _ = self.update_toggle_button(self.toggle_bottom_button_id, "显示输出日志");
                info!("隐藏底部输出日志");
                true
            } else {
                false
            }
        } else {
            let widget = self.bottom_cache.take();
            if let Some(widget) = widget {
                let mut restored = false;
                if let Some(dock) = self.widget_mut::<DockPanel>(self.dock_panel_id) {
                    dock.set_bottom(
                        DockItem::with_widget(widget, DockSize::Pixels(180.0))
                            .min_size(120.0)
                            .resizable(true),
                    );
                    restored = true;
                } else {
                    self.bottom_cache = Some(widget);
                }

                if restored {
                    let _ = self.update_toggle_button(self.toggle_bottom_button_id, "隐藏输出日志");
                    info!("显示底部输出日志");
                    true
                } else {
                    false
                }
            } else {
                false
            }
        }
    }

    fn refresh_active_tab_label(&mut self) -> bool {
        let active_id = {
            if let Some(tab_view) = self.widget_mut::<TabView>(self.tab_view_id) {
                tab_view.active()
            } else {
                None
            }
        };

        let text = match active_id.and_then(|id| self.tab_titles.get(&id).cloned()) {
            Some(title) => format!("标签状态：当前选中 {title}"),
            None => "标签状态：当前无活动标签".to_string(),
        };
        self.set_label_text(self.tab_status_label_id, text)
    }

    fn update_dock_status_label(&mut self) -> bool {
        let left = if self.left_cache.is_none() {
            "显示"
        } else {
            "隐藏"
        };
        let bottom = if self.bottom_cache.is_none() {
            "显示"
        } else {
            "隐藏"
        };
        let text = format!("Dock 面板：左侧内容浏览器 {left}，底部输出日志 {bottom}",);
        self.set_label_text(self.dock_status_label_id, text)
    }

    fn update_toggle_button(&mut self, id: WidgetId, label: &str) -> bool {
        if let Some(button) = self.widget_mut::<Button>(id) {
            if button.label() != label {
                button.set_label(label);
                return true;
            }
        }
        false
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let new_text = text.into();
        if let Some(label) = self.widget_mut::<Label>(id) {
            if label.text() != new_text {
                label.set_text(new_text);
                return true;
            }
        }
        false
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let root = self.runtime.scene_mut().root_mut();
        let widget = find_widget_mut(root as &mut dyn Widget, id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }

    fn make_tab_content(title: &str, description: &str) -> WidgetRef {
        let mut header_style = TextStyle::default();
        header_style.font_size = 20.0;
        header_style.color = Color32::from_rgb(235, 242, 255);

        let mut body_style = TextStyle::default();
        body_style.font_size = 15.0;
        body_style.color = Color32::from_rgb(196, 206, 224);

        let mut layout = VBox::new();
        layout.set_padding(Vec2::new(20.0, 18.0));
        layout.set_spacing(12.0);
        layout.push(Text::new(title, header_style));
        layout.push(Text::new(description, body_style));

        Box::new(FrameContainer::new(
            Frame::none()
                .with_fill(Some(Color32::from_rgb(28, 34, 48)))
                .with_rounding(CornerRadii::same(12.0)),
            Box::new(layout),
        ))
    }

    fn make_side_panel(title: &str, entries: &[&str]) -> VBox {
        let mut header_style = TextStyle::default();
        header_style.font_size = 18.0;
        header_style.color = Color32::from_rgb(230, 236, 255);

        let mut layout = VBox::new();
        layout.set_padding(Vec2::new(18.0, 18.0));
        layout.set_spacing(10.0);
        layout.push(Text::new(title, header_style));
        for entry in entries {
            layout.push(Label::new(format!("• {entry}")));
        }

        layout
    }

    fn make_log_panel() -> WidgetRef {
        let mut layout = VBox::new();
        layout.set_padding(Vec2::new(18.0, 16.0));
        layout.set_spacing(8.0);
        layout.push(Label::new("输出日志"));
        for line in [
            "[Info] 编译成功，耗时 1.4s",
            "[Info] 热重载完成，重新链接蓝图模块",
            "[Warning] 材质节点缺少法线贴图，已使用默认值",
            "[Info] 自动保存场景 S_Map.uasset",
        ] {
            layout.push(Label::new(line));
        }

        Box::new(FrameContainer::new(
            Frame::none()
                .with_fill(Some(Color32::from_rgb(31, 36, 52)))
                .with_rounding(CornerRadii::same(12.0)),
            Box::new(layout),
        ))
    }
}

impl UiExample for DockUi {
    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        self.handle_frame(frame, size)
    }
}

fn find_widget_mut<'a>(widget: &'a mut dyn Widget, id: WidgetId) -> Option<&'a mut dyn Widget> {
    if widget.id() == id {
        return Some(widget);
    }

    if widget.as_any().is::<Panel>() {
        let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
        for child in panel.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<VBox>() {
        let vbox = widget.as_any_mut().downcast_mut::<VBox>().unwrap();
        for child in vbox.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<HBox>() {
        let hbox = widget.as_any_mut().downcast_mut::<HBox>().unwrap();
        for child in hbox.children_mut() {
            if let Some(found) = find_widget_mut(child.as_mut(), id) {
                return Some(found);
            }
        }
        return None;
    } else if widget.as_any().is::<FrameContainer>() {
        let frame = widget
            .as_any_mut()
            .downcast_mut::<FrameContainer>()
            .unwrap();
        if let Some(found) = find_widget_mut(frame.content_mut().as_mut(), id) {
            return Some(found);
        }
        return None;
    } else if widget.as_any().is::<DockPanel>() {
        let dock = widget.as_any_mut().downcast_mut::<DockPanel>().unwrap();
        let dock_ptr: *mut DockPanel = dock;
        unsafe {
            if let Some(child) = (*dock_ptr).top_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
            if let Some(child) = (*dock_ptr).left_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
            if let Some(child) = (*dock_ptr).right_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
            if let Some(child) = (*dock_ptr).bottom_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
            if let Some(child) = (*dock_ptr).center_mut() {
                if let Some(found) = find_widget_mut(child.as_mut(), id) {
                    return Some(found);
                }
            }
        }
        return None;
    } else if widget.as_any().is::<TabView>() {
        let tab_view = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
        for page in tab_view.pages_mut() {
            if let Some(found) = find_widget_mut(page.content_mut(), id) {
                return Some(found);
            }
        }
        return None;
    }

    None
}
