use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, ColorPicker, Divider, DividerOrientation, Icon, InputNumber,
    InputNumberEvent, Label, Message, MessageEvent, MessageKind, Panel, Popconfirm,
    PopconfirmEvent, Popover, PopoverEvent, Select, SelectEvent, Switch, SwitchEvent, Text,
    TextStyle, UiFrame, UiRuntime, VBox, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, CornerRadii, UiMesh, Vec2};

const PANEL_PADDING: f32 = 24.0;
const PANEL_SPACING: f32 = 18.0;
const SECTION_SPACING: f32 = 12.0;
const MESSAGE_TICK_INTERVAL: f32 = 1.0 / 60.0;

pub struct AntdWidgetsUi {
    runtime: UiRuntime,
    switch_id: WidgetId,
    switch_status_label_id: WidgetId,
    switch_checked: bool,
    input_number_id: WidgetId,
    input_number_status_label_id: WidgetId,
    input_number_value: f64,
    select_id: WidgetId,
    select_status_label_id: WidgetId,
    select_index: Option<usize>,
    color_picker_id: WidgetId,
    color_status_label_id: WidgetId,
    color_value: Color32,
    popover_id: WidgetId,
    popover_button_id: WidgetId,
    popconfirm_id: WidgetId,
    popconfirm_button_id: WidgetId,
    popconfirm_status_label_id: WidgetId,
    message_id: WidgetId,
    message_button_id: WidgetId,
    message_status_label_id: WidgetId,
    message_visible: bool,
}

impl AntdWidgetsUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let mut root = Panel::new();
        root.set_padding(PANEL_PADDING);
        root.set_spacing(PANEL_SPACING);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        title_style.color = Color32::from_rgb(228, 236, 255);
        root.push(Text::new("Ant Design 风格控件演示", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(198, 204, 224);
        root.push(Text::new(
            "包含 Popover、Popconfirm、Select、Switch 等控件，可用于截图 UI 测试。",
            info_style,
        ));

        // 图标演示
        let mut icon_section = VBox::new();
        icon_section.set_spacing(SECTION_SPACING);
        icon_section.push(Label::new("Icon 图标"));
        let mut icon_row = eui::HBox::new();
        icon_row.set_spacing(12.0);
        let mut icon_style = eui::IconStyle::default();
        icon_style.background_color = Some(Color32::from_rgb(34, 38, 50));
        icon_style.border_color = Some(Color32::from_rgba_unmultiplied(120, 150, 220, 120));
        icon_style.border_width = 1.0;
        icon_style.corner_radii = CornerRadii::same(10.0);
        icon_style.size = 44.0;
        icon_style.font_size = 28.0;
        for symbol in ["★", "♫", "☀", "⚙"] {
            let icon = Icon::with_style(symbol, icon_style);
            icon_row.push(icon);
        }
        icon_section.add_child(Box::new(icon_row));
        root.add_child(Box::new(icon_section));

        root.push(Divider::new(DividerOrientation::Horizontal));

        // Switch & InputNumber
        let mut switch_row = eui::HBox::new();
        switch_row.set_spacing(SECTION_SPACING);
        switch_row.push(Label::new("Switch 开关"));
        let mut switch_widget = Switch::new();
        switch_widget.style_mut().size = Vec2::new(72.0, 32.0);
        let switch_id = switch_row.push(switch_widget);
        let switch_status_label_id = switch_row.push(Label::new("当前：关闭"));
        root.add_child(Box::new(switch_row));

        let mut input_row = eui::HBox::new();
        input_row.set_spacing(SECTION_SPACING);
        input_row.push(Label::new("InputNumber 数值"));
        let mut input_widget = InputNumber::new();
        input_widget.set_bounds(Some(0.0), Some(10.0));
        input_widget.set_value(2.0);
        let input_number_id = input_row.push(input_widget);
        let input_number_status_label_id = input_row.push(Label::new("当前值：2"));
        root.add_child(Box::new(input_row));

        // Select & ColorPicker
        let mut select_row = eui::HBox::new();
        select_row.set_spacing(SECTION_SPACING);
        select_row.push(Label::new("Select 选择"));
        let mut select_widget = Select::new(vec![
            "日常任务".to_string(),
            "Bug 修复".to_string(),
            "性能优化".to_string(),
        ]);
        select_widget.set_selected(Some(0));
        let select_id = select_row.push(select_widget);
        let select_status_label_id = select_row.push(Label::new("当前：日常任务"));
        root.add_child(Box::new(select_row));

        let mut color_row = eui::HBox::new();
        color_row.set_spacing(SECTION_SPACING);
        color_row.push(Label::new("ColorPicker 颜色"));
        let mut picker = ColorPicker::new();
        picker.set_color(Color32::from_rgb(24, 144, 255));
        picker.set_presets(vec![
            Color32::from_rgb(24, 144, 255),
            Color32::from_rgb(245, 34, 45),
            Color32::from_rgb(47, 194, 91),
        ]);
        let color_picker_id = color_row.push(picker);
        let color_status_label_id = color_row.push(Label::new("当前颜色：#1890FF"));
        root.add_child(Box::new(color_row));

        root.push(Divider::new(DividerOrientation::Horizontal));

        // Popover & Popconfirm
        let mut pop_row = eui::HBox::new();
        pop_row.set_spacing(SECTION_SPACING);
        let mut popover_button = Button::new("切换 Popover");
        popover_button.style_mut().padding = Vec2::new(12.0, 8.0);
        let popover_button_id = pop_row.push(popover_button);
        let mut popover = Popover::new("这里是 Popover 的内容，可以放提示信息。");
        popover.style_mut().size = Vec2::new(260.0, 120.0);
        popover.style_mut().background_color = Color32::from_rgb(35, 39, 52);
        popover.style_mut().text_color = Color32::from_rgb(215, 222, 245);
        popover.style_mut().corner_radii = CornerRadii::same(12.0);
        let popover_id = pop_row.push(popover);

        let mut popconfirm_button = Button::new("显示 Popconfirm");
        popconfirm_button.style_mut().padding = Vec2::new(12.0, 8.0);
        let popconfirm_button_id = pop_row.push(popconfirm_button);
        let mut popconfirm = Popconfirm::new("确定要执行该操作吗？");
        popconfirm.set_button_labels("确定", "取消");
        popconfirm.style_mut().size = Vec2::new(300.0, 160.0);
        let popconfirm_id = pop_row.push(popconfirm);
        root.add_child(Box::new(pop_row));

        let popconfirm_status_label_id = root.push(Label::new("Popconfirm：等待用户选择"));

        root.push(Divider::new(DividerOrientation::Horizontal));

        // Message
        let mut message_row = eui::HBox::new();
        message_row.set_spacing(SECTION_SPACING);
        let mut message_button = Button::new("重新显示 Message");
        message_button.style_mut().padding = Vec2::new(12.0, 8.0);
        let message_button_id = message_row.push(message_button);
        let mut message = Message::with_style(
            "数据已保存",
            MessageKind::Success,
            eui::MessageStyle::default(),
        );
        message.set_duration(Some(4.0));
        let message_id = message_row.push(message);
        let message_status_label_id = message_row.push(Label::new("Message：显示中"));
        root.add_child(Box::new(message_row));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            switch_id,
            switch_status_label_id,
            switch_checked: false,
            input_number_id,
            input_number_status_label_id,
            input_number_value: 2.0,
            select_id,
            select_status_label_id,
            select_index: Some(0),
            color_picker_id,
            color_status_label_id,
            color_value: Color32::from_rgb(24, 144, 255),
            popover_id,
            popover_button_id,
            popconfirm_id,
            popconfirm_button_id,
            popconfirm_status_label_id,
            message_id,
            message_button_id,
            message_status_label_id,
            message_visible: true,
        }
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let widget = self.runtime.scene_mut().widget_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let text = text.into();
        if let Some(label) = self.widget_mut::<Label>(id) {
            if label.text() != text {
                label.set_text(text);
                return true;
            }
        }
        false
    }

    fn update_switch_label(&mut self, checked: bool) -> bool {
        let status = if checked {
            "当前：开启"
        } else {
            "当前：关闭"
        };
        self.set_label_text(self.switch_status_label_id, status)
    }

    fn update_input_label(&mut self, value: f64) -> bool {
        self.set_label_text(
            self.input_number_status_label_id,
            format!("当前值：{value:.0}"),
        )
    }

    fn update_select_label(&mut self, index: Option<usize>) -> bool {
        let label = match index {
            Some(0) => "当前：日常任务".to_string(),
            Some(1) => "当前：Bug 修复".to_string(),
            Some(2) => "当前：性能优化".to_string(),
            _ => "当前：未选择".to_string(),
        };
        self.set_label_text(self.select_status_label_id, label)
    }

    fn update_color_label(&mut self, color: Color32) -> bool {
        self.set_label_text(
            self.color_status_label_id,
            format!(
                "当前颜色：#{:02X}{:02X}{:02X}",
                color.r(),
                color.g(),
                color.b()
            ),
        )
    }

    fn update_popconfirm_status(&mut self, status: &str) -> bool {
        self.set_label_text(
            self.popconfirm_status_label_id,
            format!("Popconfirm：{status}"),
        )
    }

    fn update_message_status(&mut self, status: &str) -> bool {
        self.set_label_text(self.message_status_label_id, format!("Message：{status}"))
    }
}

impl DemoUi for AntdWidgetsUi {
    fn init() -> Self
    where
        Self: Sized,
    {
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
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.popover_button_id && matches!(event, ButtonEvent::Clicked) {
                if let Some(popover) = self.widget_mut::<Popover>(self.popover_id) {
                    let visible = !popover.is_visible();
                    let result = popover.set_visible(visible);
                    if !matches!(result, PopoverEvent::None) {
                        ui_changed = true;
                    }
                }
            } else if *id == self.popconfirm_button_id && matches!(event, ButtonEvent::Clicked) {
                if let Some(popconfirm) = self.widget_mut::<Popconfirm>(self.popconfirm_id) {
                    let result = popconfirm.set_visible(true);
                    if !matches!(result, PopconfirmEvent::None) {
                        ui_changed = true;
                    }
                    ui_changed |= self.update_popconfirm_status("等待确认");
                }
            } else if *id == self.message_button_id && matches!(event, ButtonEvent::Clicked) {
                if let Some(message) = self.widget_mut::<Message>(self.message_id) {
                    message.reopen();
                    self.message_visible = true;
                    let _ = self.update_message_status("显示中");
                    ui_changed = true;
                }
            }
        }

        for (id, event) in &frame.switch_events {
            if *id == self.switch_id {
                if let SwitchEvent::Toggled(value) = event {
                    if self.switch_checked != *value {
                        self.switch_checked = *value;
                        ui_changed |= self.update_switch_label(*value);
                    }
                }
            }
        }

        if let Some(switch) = self.widget_mut::<Switch>(self.switch_id) {
            let checked = switch.checked();
            if checked != self.switch_checked {
                self.switch_checked = checked;
                ui_changed |= self.update_switch_label(checked);
            }
        }

        for (id, event) in &frame.input_number_events {
            if *id == self.input_number_id {
                match event {
                    InputNumberEvent::Changed(value)
                    | InputNumberEvent::Incremented(value)
                    | InputNumberEvent::Decremented(value) => {
                        self.input_number_value = *value;
                        ui_changed |= self.update_input_label(*value);
                    }
                    InputNumberEvent::None => {}
                }
            }
        }

        for (id, event) in &frame.select_events {
            if *id == self.select_id {
                if let SelectEvent::Changed(index) = event {
                    self.select_index = Some(*index);
                    ui_changed |= self.update_select_label(Some(*index));
                }
            }
        }

        for (id, event) in &frame.color_picker_events {
            if *id == self.color_picker_id {
                if event.changed {
                    self.color_value = event.color;
                    ui_changed |= self.update_color_label(event.color);
                }
            }
        }

        for (id, event) in &frame.popover_events {
            if *id == self.popover_id {
                if matches!(event, PopoverEvent::Closed) {
                    ui_changed = true;
                }
            }
        }

        for (id, event) in &frame.popconfirm_events {
            if *id == self.popconfirm_id {
                match event {
                    PopconfirmEvent::Confirmed => {
                        ui_changed |= self.update_popconfirm_status("用户已确认");
                    }
                    PopconfirmEvent::Cancelled => {
                        ui_changed |= self.update_popconfirm_status("用户已取消");
                    }
                    PopconfirmEvent::Closed => {
                        ui_changed |= self.update_popconfirm_status("已关闭");
                    }
                    PopconfirmEvent::Opened | PopconfirmEvent::None => {}
                }
            }
        }

        for (id, event) in &frame.message_events {
            if *id == self.message_id {
                if matches!(event, MessageEvent::Closed) {
                    self.message_visible = false;
                    ui_changed |= self.update_message_status("已关闭");
                }
            }
        }

        if let Some(message) = self.widget_mut::<Message>(self.message_id) {
            if let Some(event) = message.tick(MESSAGE_TICK_INTERVAL) {
                if matches!(event, MessageEvent::Closed) && self.message_visible {
                    self.message_visible = false;
                    let _ = self.update_message_status("自动关闭");
                }
                ui_changed = true;
            }
        }

        if let Some(select) = self.widget_mut::<Select>(self.select_id) {
            let selected = select.selected();
            if selected != self.select_index {
                self.select_index = selected;
                ui_changed |= self.update_select_label(selected);
            }
        }

        if let Some(picker) = self.widget_mut::<ColorPicker>(self.color_picker_id) {
            let color = picker.color();
            if color != self.color_value {
                self.color_value = color;
                ui_changed |= self.update_color_label(color);
            }
        }

        if let Some(input) = self.widget_mut::<InputNumber>(self.input_number_id) {
            let value = input.value();
            if (value - self.input_number_value).abs() > f64::EPSILON {
                self.input_number_value = value;
                ui_changed |= self.update_input_label(value);
            }
        }

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }
}
