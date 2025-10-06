use eui::{
    Button, ButtonEvent, ContextMenu, Label, MenuItem, MenuItemId, Panel, PanelStyle, ProgressBar,
    Slider, Text, TextInput, TextStyle, UiFrame, UiRuntime, WidgetId,
};
use log::info;
use math::{Color32, Vec2};
use winit::{
    event::{ElementState, MouseButton, WindowEvent},
    keyboard::{Key, NamedKey},
};

/// 测试界面：封装控件树与交互逻辑，模拟 UE5 UMG 式的保留模式 UI。
pub struct TestUi {
    runtime: UiRuntime,
    button_id: WidgetId,
    button_status_label_id: WidgetId,
    slider_id: WidgetId,
    slider_status_label_id: WidgetId,
    slider_value: f32,
    progress_bar_id: WidgetId,
    progress_status_label_id: WidgetId,
    text_input_id: WidgetId,
    text_input_status_label_id: WidgetId,
    context_menu_id: WidgetId,
    context_menu_status_label_id: WidgetId,
    context_menu_items: Vec<(MenuItemId, String)>,
    context_menu_visible: bool,
}

impl TestUi {
    pub fn new() -> Self {
        let font = eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/simsun.ttf"));
        let mut panel = Panel::new(PanelStyle::default());
        panel.set_padding(24.0);
        panel.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        panel.push(Text::new("EUI 控件测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(200, 200, 210);
        panel.push(Text::new(
            "使用鼠标和键盘尝试下面的控件交互。按钮可切换菜单显示，文本框支持键盘输入。",
            info_style,
        ));

        let button_status_label_id = panel.push(Label::new("按钮事件：尚未发"));
        let button_id = panel.push(Button::new("点击切换上下文菜单"));

        let slider_value = 50.0;
        let slider_status_label_id = panel.push(Label::new(format!("滑杆数值：{slider_value:.0}")));
        let mut slider = Slider::new(0.0, 100.0);
        slider.set_value(slider_value);
        slider.set_step(Some(5.0));
        let slider_id = panel.push(slider);

        let progress_status_label_id =
            panel.push(Label::new(format!("进度条：{slider_value:.0}%")));
        let mut progress_bar = ProgressBar::new(0.0, 1.0);
        progress_bar.set_value(slider_value / 100.0);
        let progress_bar_id = panel.push(progress_bar);

        let text_input_status_label_id = panel.push(Label::new("输入内容：<空>（回车提交）"));
        let mut text_input = TextInput::new();
        text_input.set_placeholder("点击这里输入文本");
        let text_input_id = panel.push(text_input);

        let context_menu_status_label_id =
            panel.push(Label::new("上下文菜单：已打开（点击条目或点击面板外关闭）"));
        let mut context_menu = ContextMenu::new(eui::ContextMenuStyle::default());
        let mut context_menu_items = Vec::new();
        for (label, enabled) in [
            ("新建项目", true),
            ("保存更改", true),
            ("删除项目（禁用）", false),
        ] {
            let mut item = MenuItem::new(label);
            item.enabled = enabled;
            let item_id = item.id;
            context_menu_items.push((item_id, label.to_string()));
            context_menu.add_item(item);
        }
        context_menu.set_visible(true);
        let context_menu_id = panel.push(context_menu);

        let scene = eui::UiScene::with_font(panel, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            button_id,
            button_status_label_id,
            slider_id,
            slider_status_label_id,
            slider_value,
            progress_bar_id,
            progress_status_label_id,
            text_input_id,
            text_input_status_label_id,
            context_menu_id,
            context_menu_status_label_id,
            context_menu_items,
            context_menu_visible: true,
        }
    }

    pub fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    pub fn handle_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.runtime
                    .pointer_moved(Vec2::new(position.x as f32, position.y as f32));
                true
            }
            WindowEvent::CursorLeft { .. } => {
                self.runtime.pointer_left();
                true
            }
            WindowEvent::MouseInput { state, button, .. } if *button == MouseButton::Left => {
                match state {
                    ElementState::Pressed => self.runtime.pointer_pressed(),
                    ElementState::Released => self.runtime.pointer_released(),
                }
                true
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let Some(text) = &event.text {
                        self.runtime.insert_text(text);
                    }

                    if let Key::Named(named) = &event.logical_key {
                        match named {
                            NamedKey::Space => {
                                self.runtime.activate();
                                return true;
                            }
                            NamedKey::Enter => {
                                self.runtime.activate();
                                self.runtime.submit_text();
                                return true;
                            }
                            NamedKey::Backspace => {
                                self.runtime.backspace();
                                return true;
                            }
                            NamedKey::Delete => {
                                self.runtime.delete();
                                return true;
                            }
                            NamedKey::ArrowLeft => {
                                self.runtime.move_left();
                                return true;
                            }
                            NamedKey::ArrowRight => {
                                self.runtime.move_right();
                                return true;
                            }
                            NamedKey::Home => {
                                self.runtime.move_to_start();
                                return true;
                            }
                            NamedKey::End => {
                                self.runtime.move_to_end();
                                return true;
                            }
                            _ => {}
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    pub fn render(&mut self, size: Vec2) -> math::UiMesh {
        self.runtime.render(size)
    }

    pub fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.button_id {
                match event {
                    ButtonEvent::Pressed => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：按下");
                        info!("Button pressed");
                    }
                    ButtonEvent::Released => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：释放");
                        info!("Button released");
                    }
                    ButtonEvent::Clicked => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：点击");
                        self.context_menu_visible = !self.context_menu_visible;
                        let status = if self.context_menu_visible {
                            "上下文菜单：已打开（点击条目或点击外部关闭）"
                        } else {
                            "上下文菜单：已关闭（点击按钮重新打开）"
                        };
                        ui_changed |=
                            self.set_label_text(self.context_menu_status_label_id, status);
                        info!(
                            "Button clicked, context menu visible: {}",
                            self.context_menu_visible
                        );
                    }
                    ButtonEvent::None => {}
                }
            }
        }

        for (id, response) in &frame.slider_events {
            if *id == self.slider_id {
                if response.drag_started {
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆事件：开始拖动（当前 {:.0}）", self.slider_value),
                    );
                    info!("Slider drag started");
                }

                if response.changed {
                    self.slider_value = response.value;
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆数值：{:.0}", self.slider_value),
                    );

                    let progress = (self.slider_value / 100.0).clamp(0.0, 1.0);
                    if let Some(bar) = self.widget_mut::<ProgressBar>(self.progress_bar_id) {
                        let current = bar.value();
                        if (current - progress).abs() > f32::EPSILON {
                            bar.set_value(progress);
                            ui_changed = true;
                        }
                    }

                    ui_changed |= self.set_label_text(
                        self.progress_status_label_id,
                        format!("进度条：{:.0}%", self.slider_value),
                    );

                    info!("Slider changed to {:.1}", self.slider_value);
                }

                if response.drag_ended {
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆事件：拖动结束（当前 {:.0}）", self.slider_value),
                    );
                    info!("Slider drag ended at {:.1}", self.slider_value);
                }
            }
        }

        for (id, event) in &frame.text_input_events {
            if *id == self.text_input_id {
                if event.changed {
                    let text = self.text_input_content().unwrap_or_default();
                    let message = if text.is_empty() {
                        "输入内容：<空>".to_string()
                    } else {
                        format!("输入内容：{text}")
                    };
                    ui_changed |= self.set_label_text(self.text_input_status_label_id, message);
                    info!("Text input changed to: {}", text);
                }

                if event.submitted {
                    let text = self.text_input_content().unwrap_or_default();
                    let message = if text.is_empty() {
                        "输入内容：<空>（已提交）".to_string()
                    } else {
                        format!("输入内容：{text}（已提交）")
                    };
                    ui_changed |= self.set_label_text(self.text_input_status_label_id, message);
                    info!("Text input submitted: {}", text);
                }

                if event.focus_requested {
                    info!("Text input requested focus");
                }
            }
        }

        for (id, event) in &frame.context_menu_events {
            if *id == self.context_menu_id {
                if let Some(highlighted) = event.highlighted {
                    if let Some(label) = self
                        .context_menu_label(highlighted)
                        .map(|label| label.to_string())
                    {
                        ui_changed |= self.set_label_text(
                            self.context_menu_status_label_id,
                            format!("上下文菜单：悬停 {label}"),
                        );
                        info!("Context menu highlight: {}", label);
                    }
                }

                if let Some(selected) = event.selected {
                    if let Some(label) = self
                        .context_menu_label(selected)
                        .map(|label| label.to_string())
                    {
                        ui_changed |= self.set_label_text(
                            self.context_menu_status_label_id,
                            format!("上下文菜单：选择了 {label}"),
                        );
                        info!("Context menu selected: {}", label);
                    }
                }

                if event.dismissed {
                    self.context_menu_visible = false;
                    ui_changed |= self.set_label_text(
                        self.context_menu_status_label_id,
                        "上下文菜单：已关闭（点击按钮重新打开）",
                    );
                    info!("Context menu dismissed");
                }
            }
        }

        ui_changed |= self.apply_context_menu_visibility();

        if ui_changed {
            self.render(size)
        } else {
            frame.mesh
        }
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        self.runtime
            .scene_mut()
            .root_mut()
            .child_mut(id)?
            .as_any_mut()
            .downcast_mut::<T>()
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

    fn apply_context_menu_visibility(&mut self) -> bool {
        let desired = self.context_menu_visible;
        if let Some(menu) = self.widget_mut::<ContextMenu>(self.context_menu_id) {
            if menu.is_visible() != desired {
                menu.set_visible(desired);
                return true;
            }
        }
        false
    }

    fn context_menu_label(&self, id: MenuItemId) -> Option<&str> {
        self.context_menu_items
            .iter()
            .find(|(item_id, _)| *item_id == id)
            .map(|(_, label)| label.as_str())
    }

    fn text_input_content(&mut self) -> Option<String> {
        self.widget_mut::<TextInput>(self.text_input_id)
            .map(|input| input.text().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use eui::{
        Checkbox, CheckboxEvent, Panel, PanelStyle, RadioButton, RadioButtonEvent, UiRuntime,
        UiScene, Widget, WidgetId, Window,
    };
    use math::Vec2;

    fn rect_center(rect: math::Rect) -> Vec2 {
        Vec2::new(
            (rect.min.x + rect.max.x) * 0.5,
            (rect.min.y + rect.max.y) * 0.5,
        )
    }

    fn find_window<'a>(panel: &'a Panel, id: WidgetId) -> &'a Window {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<Window>())
            .expect("window not found")
    }

    fn find_checkbox<'a>(panel: &'a Panel, id: WidgetId) -> &'a Checkbox {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<Checkbox>())
            .expect("checkbox not found")
    }

    fn find_radio_button<'a>(panel: &'a Panel, id: WidgetId) -> &'a RadioButton {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<RadioButton>())
            .expect("radio button not found")
    }

    #[test]
    fn window_drag_produces_move_event() {
        let mut root = Panel::new(PanelStyle::default());
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let mut window = Window::new("Drag Window");
        window.set_position(Vec2::new(40.0, 40.0));
        window.set_size(Vec2::new(200.0, 160.0));
        let window_id = root.push(window);

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let initial_position = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).position()
        };
        let title_bar = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).title_bar_bounds()
        };
        let start = rect_center(title_bar);

        runtime.pointer_moved(start);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        runtime.pointer_moved(start + Vec2::new(120.0, 80.0));
        let frame = runtime.update(Vec2::new(800.0, 600.0));
        assert!(
            frame
                .window_events
                .iter()
                .any(|(id, event)| *id == window_id && event.moved)
        );

        runtime.pointer_released();
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let final_position = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).position()
        };
        assert!(final_position.x > initial_position.x + 100.0);
        assert!(final_position.y > initial_position.y + 60.0);
    }

    #[test]
    fn window_collapse_emits_event() {
        let mut root = Panel::new(PanelStyle::default());
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let window_id = root.push(Window::new("Collapsible"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let collapse_rect = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).collapse_button_bounds()
        };
        assert!(collapse_rect.width() > 0.0);
        let press_point = rect_center(collapse_rect);

        runtime.pointer_moved(press_point);
        runtime.pointer_pressed();
        let frame_press = runtime.update(Vec2::new(800.0, 600.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(800.0, 600.0));

        let mut events = frame_press.window_events;
        events.extend(frame_release.window_events);

        let collapsed_state = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).is_collapsed()
        };

        assert!(
            events
                .iter()
                .any(|(id, event)| *id == window_id && event.collapsed == Some(true))
        );
        assert!(collapsed_state);
    }

    #[test]
    fn window_close_hides_window() {
        let mut root = Panel::new(PanelStyle::default());
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let window_id = root.push(Window::new("Closable"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let close_rect = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).close_button_bounds()
        };
        assert!(close_rect.width() > 0.0);
        let click_point = rect_center(close_rect);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let frame_press = runtime.update(Vec2::new(800.0, 600.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(800.0, 600.0));

        let mut events = frame_press.window_events;
        events.extend(frame_release.window_events);

        let open_state = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).is_open()
        };

        assert!(
            events
                .iter()
                .any(|(id, event)| *id == window_id && event.closed)
        );
        assert!(!open_state);
    }

    #[test]
    fn checkbox_click_emits_changed_event() {
        let mut root = Panel::new(PanelStyle::default());
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let checkbox_id = root.push(Checkbox::new("Accept"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(400.0, 200.0));

        let click_point = {
            let scene = runtime.scene();
            rect_center(find_checkbox(scene.root(), checkbox_id).bounds())
        };

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_release
                .checkbox_events
                .iter()
                .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(true))
        );

        let checked_state = {
            let scene = runtime.scene();
            find_checkbox(scene.root(), checkbox_id).is_checked()
        };
        assert!(checked_state);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_second_release
                .checkbox_events
                .iter()
                .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(false))
        );

        let unchecked_state = {
            let scene = runtime.scene();
            find_checkbox(scene.root(), checkbox_id).is_checked()
        };
        assert!(!unchecked_state);
    }

    #[test]
    fn radio_button_selection_emits_event_once() {
        let mut root = Panel::new(PanelStyle::default());
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let radio_id = root.push(RadioButton::new("Option"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(400.0, 200.0));

        let click_point = {
            let scene = runtime.scene();
            rect_center(find_radio_button(scene.root(), radio_id).bounds())
        };

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_release
                .radio_button_events
                .iter()
                .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
        );

        let selected_state = {
            let scene = runtime.scene();
            find_radio_button(scene.root(), radio_id).is_selected()
        };
        assert!(selected_state);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            !frame_second_release
                .radio_button_events
                .iter()
                .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
        );
    }
}
