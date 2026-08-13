// Demo themes intentionally build related style variants incrementally so the
// visual differences stay readable next to each other.
#![allow(clippy::field_reassign_with_default)]

use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, ColorPicker, ColorPickerEvent, Divider, DividerOrientation, FontId, HBox,
    Icon, IconStyle, InputNumber, InputNumberEvent, Label, Message, MessageEvent, MessageKind,
    MessageStyle, Panel, Popconfirm, PopconfirmEvent, Popover, PopoverEvent, Select, SelectEvent,
    Switch, SwitchEvent, Text, TextStyle, UiFrame, UiRuntime, VBox, Widget, WidgetId, WrapBox,
};
#[cfg(not(test))]
use image::ImageFormat;
use input::UiInputFrame;
use math::{Color32, CornerRadii, SvgIcon, UiMesh, Vec2};
use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Instant};

const SECTION_SPACING: f32 = 18.0;
const ROW_SPACING: f32 = 12.0;

pub struct AntdWidgetsUi {
    runtime: UiRuntime,
    popover_id: WidgetId,
    popover_toggle_button_id: WidgetId,
    popover_status_label_id: WidgetId,
    popconfirm_id: WidgetId,
    popconfirm_trigger_button_id: WidgetId,
    popconfirm_status_label_id: WidgetId,
    message_id: WidgetId,
    message_trigger_button_id: WidgetId,
    message_status_label_id: WidgetId,
    switch_id: WidgetId,
    switch_status_label_id: WidgetId,
    select_id: WidgetId,
    select_status_label_id: WidgetId,
    input_number_id: WidgetId,
    input_number_status_label_id: WidgetId,
    color_picker_id: WidgetId,
    color_picker_status_label_id: WidgetId,
    select_options: Vec<String>,
    pointer_position: Option<Vec2>,
    last_tick: Instant,
}

impl Default for AntdWidgetsUi {
    fn default() -> Self {
        Self::new()
    }
}

impl AntdWidgetsUi {
    pub fn new() -> Self {
        let mut font_atlas =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));
        let icon_font_id = load_icon_font(&mut font_atlas);
        let font = Rc::new(RefCell::new(font_atlas));
        let images = eui::UiTextureAtlas::default_shared();
        #[cfg(test)]
        let icon_image_handle = {
            let mut atlas = images.borrow_mut();
            let pixels = [255u8, 255, 255, 255];
            atlas.insert_rgba8(1, 1, &pixels)
        };
        #[cfg(not(test))]
        let icon_image_handle = {
            let mut atlas = images.borrow_mut();
            let bytes = include_bytes!("../../eui_test/assets/test_image.png");
            let image = image::load_from_memory_with_format(bytes, ImageFormat::Png)
                .expect("load embedded test image")
                .to_rgba8();
            let (w, h) = image.dimensions();
            let pixels = image.into_raw();
            atlas.insert_rgba8(w, h, &pixels)
        };

        let svg_icon = Arc::new(
            SvgIcon::parse(include_str!("../assets/icons/rocket.svg"))
                .expect("load embedded svg icon"),
        );

        let mut root = Panel::new();
        root.set_padding(24.0);
        root.set_spacing(SECTION_SPACING);

        let mut title_style = TextStyle::default();
        title_style.font_size = 30.0;
        title_style.color = Color32::from_rgb(236, 240, 255);
        root.push(Text::new("Ant Design 风格组件演示", title_style));

        let mut subtitle_style = TextStyle::default();
        subtitle_style.font_size = 16.0;
        subtitle_style.color = Color32::from_rgb(190, 198, 220);
        root.push(Text::new(
            "展示 Popover、Popconfirm、Message、Select、Switch、InputNumber、ColorPicker 等控件。",
            subtitle_style,
        ));

        let mut icon_section = VBox::new();
        icon_section.set_spacing(ROW_SPACING);
        let icon_heading = if icon_font_id.is_some() {
            "Icon 图标（多字体 + 图片）"
        } else {
            "Icon 图标（多字体 + 图片：未找到附加字体）"
        };
        icon_section.push(Text::new(icon_heading, TextStyle::default()));
        if icon_font_id.is_none() {
            let mut hint_style = TextStyle::default();
            hint_style.font_size = 14.0;
            hint_style.color = Color32::from_rgb(180, 186, 204);
            icon_section.push(Text::new(
                "请将图标字体放置到 app/eui_test/assets/fonts/antd_icons.ttf 以完整展示。",
                hint_style,
            ));
        }

        let mut icon_wrap = WrapBox::new();
        icon_wrap.set_spacing(Vec2::new(12.0, 12.0));
        icon_wrap.set_padding(Vec2::new(6.0, 6.0));
        let mut accent = IconStyle::default();
        accent.background_color = Some(Color32::from_rgb(32, 42, 64));
        accent.border_color = Some(Color32::from_rgba_unmultiplied(120, 150, 220, 160));
        accent.size = 44.0;
        accent.font_size = 28.0;
        let icon_font = icon_font_id.unwrap_or_default();
        accent.font = icon_font;
        accent.corner_radii = CornerRadii::same(12.0);
        icon_wrap.push(Icon::with_style("★", accent));

        let mut heart_style = IconStyle::default();
        heart_style.font_size = 26.0;
        heart_style.background_color = Some(Color32::from_rgb(40, 44, 58));
        heart_style.font = icon_font;
        icon_wrap.push(Icon::with_style("❤", heart_style));

        let mut note_style = IconStyle::default();
        note_style.font = icon_font;
        note_style.font_size = 26.0;
        note_style.background_color = Some(Color32::from_rgb(30, 36, 52));
        icon_wrap.push(Icon::with_style("♫", note_style));

        let mut recycle_style = IconStyle::default();
        recycle_style.font_size = 26.0;
        recycle_style.background_color = Some(Color32::from_rgb(28, 46, 40));
        recycle_style.border_color = Some(Color32::from_rgba_unmultiplied(80, 160, 120, 150));
        icon_wrap.push(Icon::with_style("♻", recycle_style));

        let mut image_style = IconStyle::default();
        image_style.size = 48.0;
        image_style.font_size = 0.0;
        image_style.background_color = Some(Color32::from_rgb(34, 40, 52));
        image_style.border_color = Some(Color32::from_rgba_unmultiplied(120, 150, 220, 100));
        image_style.image_tint = Color32::white();
        image_style.stretch_image = false;
        icon_wrap.push(Icon::image_with_style(icon_image_handle, image_style));

        let mut svg_style = IconStyle::default();
        svg_style.size = 48.0;
        svg_style.font_size = 0.0;
        svg_style.background_color = Some(Color32::from_rgb(28, 36, 50));
        svg_style.border_color = Some(Color32::from_rgba_unmultiplied(108, 184, 255, 120));
        svg_style.corner_radii = CornerRadii::same(12.0);
        let mut svg_widget = Icon::svg_with_style(svg_icon.clone(), svg_style);
        let mut svg_options = svg_widget.svg_options();
        svg_options.fill = Some(Color32::from_rgb(134, 196, 255));
        svg_options.stroke_color = Some(Color32::from_rgb(16, 84, 148));
        svg_options.stroke_width = Some(1.5);
        svg_widget.set_svg_options(svg_options);
        icon_wrap.push(svg_widget);

        icon_section.add_child(Box::new(icon_wrap));
        root.add_child(Box::new(icon_section));

        root.add_child(Box::new(Divider::new(DividerOrientation::Horizontal)));

        let mut controls_section = VBox::new();
        controls_section.set_spacing(ROW_SPACING);
        controls_section.push(Text::new("基础交互控件", TextStyle::default()));

        let mut switch_row = HBox::new();
        switch_row.set_spacing(16.0);
        let switch = Switch::new();
        let switch_id = switch.id();
        switch_row.push(switch);
        let switch_status_label_id = switch_row.push(Label::new("开关：关闭"));
        controls_section.add_child(Box::new(switch_row));

        let mut select_row = HBox::new();
        select_row.set_spacing(16.0);
        let select_options = vec![
            "复选框".to_string(),
            "输入框".to_string(),
            "按钮".to_string(),
            "表格".to_string(),
        ];
        let select = Select::new(select_options.clone());
        let select_id = select.id();
        select_row.push(select);
        let select_status_label_id = select_row.push(Label::new("选择：未选择"));
        controls_section.add_child(Box::new(select_row));

        let mut input_row = HBox::new();
        input_row.set_spacing(16.0);
        let mut input_number = InputNumber::new();
        input_number.set_bounds(Some(0.0), Some(10.0));
        input_number.set_step(1.0);
        let input_number_id = input_number.id();
        input_row.push(input_number);
        let input_number_status_label_id =
            input_row.push(Label::new("数值：0（聚焦后可用上下箭头调整）"));
        controls_section.add_child(Box::new(input_row));

        root.add_child(Box::new(controls_section));

        root.add_child(Box::new(Divider::new(DividerOrientation::Horizontal)));

        let mut overlay_section = VBox::new();
        overlay_section.set_spacing(ROW_SPACING);
        overlay_section.push(Text::new("浮层与确认", TextStyle::default()));

        let mut popover_row = HBox::new();
        popover_row.set_spacing(16.0);

        let mut popover_column = VBox::new();
        popover_column.set_spacing(12.0);

        let popover = Popover::new("Title\nContent\nContent\nContent");
        let popover_id = popover.id();
        popover_column.push(popover);

        let popover_button = Button::new("Hover me");
        let popover_toggle_button_id = popover_button.id();
        popover_column.push(popover_button);

        popover_row.add_child(Box::new(popover_column));
        let popover_status_label_id = popover_row.push(Label::new("Popover：已关闭"));
        overlay_section.add_child(Box::new(popover_row));

        let mut popconfirm_row = HBox::new();
        popconfirm_row.set_spacing(16.0);
        let popconfirm_button = Button::new("删除项目");
        let popconfirm_trigger_button_id = popconfirm_button.id();
        popconfirm_row.push(popconfirm_button);
        let popconfirm = Popconfirm::new("确定要删除该条目吗？");
        let popconfirm_id = popconfirm.id();
        popconfirm_row.push(popconfirm);
        let popconfirm_status_label_id = popconfirm_row.push(Label::new("Popconfirm：待触发"));
        overlay_section.add_child(Box::new(popconfirm_row));

        root.add_child(Box::new(overlay_section));

        root.add_child(Box::new(Divider::new(DividerOrientation::Horizontal)));

        let mut message_section = VBox::new();
        message_section.set_spacing(ROW_SPACING);
        message_section.push(Text::new("消息提示", TextStyle::default()));

        let mut message_row = HBox::new();
        message_row.set_spacing(16.0);
        let message_button = Button::new("显示成功提示");
        let message_trigger_button_id = message_button.id();
        message_row.push(message_button);
        let mut message = Message::with_style(
            "操作成功，3 秒后自动关闭。",
            MessageKind::Success,
            MessageStyle::default(),
        );
        message.set_duration(Some(3.0));
        let message_id = message.id();
        message_row.push(message);
        let message_status_label_id = message_row.push(Label::new("消息：显示中"));
        message_section.add_child(Box::new(message_row));

        root.add_child(Box::new(message_section));

        root.add_child(Box::new(Divider::new(DividerOrientation::Horizontal)));

        let mut color_section = VBox::new();
        color_section.set_spacing(ROW_SPACING);
        color_section.push(Text::new("颜色选择器", TextStyle::default()));

        let mut color_row = HBox::new();
        color_row.set_spacing(16.0);
        let mut color_picker = ColorPicker::new();
        color_picker.set_presets(vec![
            Color32::from_rgb(24, 144, 255),
            Color32::from_rgb(82, 196, 26),
            Color32::from_rgb(250, 84, 28),
            Color32::from_rgb(47, 84, 235),
        ]);
        let color_picker_id = color_picker.id();
        color_row.push(color_picker);
        let color_picker_status_label_id = color_row.push(Label::new("颜色：#1890FF (预设 0)"));
        color_section.add_child(Box::new(color_row));

        root.add_child(Box::new(color_section));

        let scene = eui::UiScene::with_shared_resources(root, font.clone(), images.clone());
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            popover_id,
            popover_toggle_button_id,
            popover_status_label_id,
            popconfirm_id,
            popconfirm_trigger_button_id,
            popconfirm_status_label_id,
            message_id,
            message_trigger_button_id,
            message_status_label_id,
            switch_id,
            switch_status_label_id,
            select_id,
            select_status_label_id,
            input_number_id,
            input_number_status_label_id,
            color_picker_id,
            color_picker_status_label_id,
            select_options,
            pointer_position: None,
            last_tick: Instant::now(),
        }
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let text = text.into();
        let Some(widget) = self.runtime.scene_mut().widget_mut(id) else {
            return false;
        };
        let Some(label) = widget.as_any_mut().downcast_mut::<Label>() else {
            return false;
        };
        if label.text() == text {
            return false;
        }
        label.set_text(text);
        true
    }

    fn sync_popover_with_hover(&mut self) -> bool {
        let button_hovered = {
            let scene = self.runtime.scene_mut();
            let Some(widget) = scene.widget_mut(self.popover_toggle_button_id) else {
                return false;
            };
            let button = widget.as_any_mut().downcast_mut::<Button>().unwrap();
            button.is_hovered()
        };

        let pointer = self.pointer_position;

        let event = {
            let scene = self.runtime.scene_mut();
            let Some(widget) = scene.widget_mut(self.popover_id) else {
                return false;
            };
            let popover = widget.as_any_mut().downcast_mut::<Popover>().unwrap();
            let hovered_popover = pointer
                .map(|position| popover.contains_point(position))
                .unwrap_or(false);
            popover.set_visible(button_hovered || hovered_popover)
        };

        let mut changed = !matches!(event, PopoverEvent::None);
        changed |= self.handle_popover_event(event);
        changed
    }

    fn open_popconfirm(&mut self) -> bool {
        let Some(widget) = self.runtime.scene_mut().widget_mut(self.popconfirm_id) else {
            return false;
        };
        let popconfirm = widget.as_any_mut().downcast_mut::<Popconfirm>().unwrap();
        let event = popconfirm.set_visible(true);
        let mut changed = !matches!(event, PopconfirmEvent::None);
        changed |= self.handle_popconfirm_event(event);
        changed
    }

    fn reopen_message(&mut self) -> bool {
        let Some(widget) = self.runtime.scene_mut().widget_mut(self.message_id) else {
            return false;
        };
        let message = widget.as_any_mut().downcast_mut::<Message>().unwrap();
        message.reopen();
        self.set_label_text(self.message_status_label_id, "消息：显示中")
    }

    fn tick_message(&mut self, delta_seconds: f32) -> bool {
        let Some(widget) = self.runtime.scene_mut().widget_mut(self.message_id) else {
            return false;
        };
        let message = widget.as_any_mut().downcast_mut::<Message>().unwrap();
        if let Some(event) = message.tick(delta_seconds) {
            return self.handle_message_event(event);
        }
        false
    }

    fn handle_popover_event(&mut self, event: PopoverEvent) -> bool {
        match event {
            PopoverEvent::Opened => {
                self.set_label_text(self.popover_status_label_id, "Popover：已打开")
            }
            PopoverEvent::Closed => {
                self.set_label_text(self.popover_status_label_id, "Popover：已关闭")
            }
            PopoverEvent::None => false,
        }
    }

    fn handle_popconfirm_event(&mut self, event: PopconfirmEvent) -> bool {
        match event {
            PopconfirmEvent::Opened => {
                self.set_label_text(self.popconfirm_status_label_id, "Popconfirm：等待选择")
            }
            PopconfirmEvent::Confirmed => {
                self.set_label_text(self.popconfirm_status_label_id, "Popconfirm：已确认")
            }
            PopconfirmEvent::Cancelled => {
                self.set_label_text(self.popconfirm_status_label_id, "Popconfirm：已取消")
            }
            PopconfirmEvent::Closed => {
                self.set_label_text(self.popconfirm_status_label_id, "Popconfirm：已关闭")
            }
            PopconfirmEvent::None => false,
        }
    }

    fn handle_message_event(&mut self, event: MessageEvent) -> bool {
        match event {
            MessageEvent::Closed => {
                self.set_label_text(self.message_status_label_id, "消息：已关闭")
            }
            MessageEvent::None => false,
        }
    }

    fn handle_switch_event(&mut self, state: bool) -> bool {
        let status = if state {
            "开关：打开"
        } else {
            "开关：关闭"
        };
        self.set_label_text(self.switch_status_label_id, status)
    }

    fn current_select_value(&mut self) -> Option<String> {
        let widget = self.runtime.scene_mut().widget_mut(self.select_id)?;
        let select = widget.as_any_mut().downcast_mut::<Select>().unwrap();
        select
            .selected()
            .and_then(|index| self.select_options.get(index).cloned())
    }

    fn handle_select_event(&mut self, event: SelectEvent) -> bool {
        match event {
            SelectEvent::Changed(index) => {
                let label = self
                    .select_options
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| format!("选项 {index}"));
                self.set_label_text(
                    self.select_status_label_id,
                    format!("选择：{label} (#{index})"),
                )
            }
            SelectEvent::Opened => self.set_label_text(self.select_status_label_id, "选择：展开中"),
            SelectEvent::Closed => {
                let label = self
                    .current_select_value()
                    .unwrap_or_else(|| "未选择".to_string());
                self.set_label_text(self.select_status_label_id, format!("选择：{label}"))
            }
            SelectEvent::None => false,
        }
    }

    fn handle_input_number_event(&mut self, event: InputNumberEvent) -> bool {
        let value = match event {
            InputNumberEvent::Changed(v)
            | InputNumberEvent::Incremented(v)
            | InputNumberEvent::Decremented(v) => v,
            InputNumberEvent::None => return false,
        };
        self.set_label_text(
            self.input_number_status_label_id,
            format!("数值：{value:.0}"),
        )
    }

    fn handle_color_picker_event(&mut self, event: &ColorPickerEvent) -> bool {
        if !event.changed {
            return false;
        }
        let Some(widget) = self.runtime.scene_mut().widget_mut(self.color_picker_id) else {
            return false;
        };
        let picker = widget.as_any_mut().downcast_mut::<ColorPicker>().unwrap();
        let color = picker.color();
        let hex = format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b());
        let preset = picker
            .selected_preset()
            .map(|index| format!(" (预设 {index})"))
            .unwrap_or_else(String::new);
        self.set_label_text(
            self.color_picker_status_label_id,
            format!("颜色：{hex}{preset}"),
        )
    }
}

impl DemoUi for AntdWidgetsUi {
    fn init() -> Self {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }

    fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        self.runtime.set_scale_factor(scale_factor)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        self.pointer_position = input.pointer_position;
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let now = Instant::now();
        let delta = now - self.last_tick;
        self.last_tick = now;

        let mut ui_changed = self.tick_message(delta.as_secs_f32());

        for (id, event) in &frame.button_events {
            if *id == self.popconfirm_trigger_button_id && matches!(event, ButtonEvent::Clicked) {
                ui_changed |= self.open_popconfirm();
            } else if *id == self.message_trigger_button_id && matches!(event, ButtonEvent::Clicked)
            {
                ui_changed |= self.reopen_message();
            }
        }

        for (id, event) in &frame.switch_events {
            if *id == self.switch_id
                && let SwitchEvent::Toggled(state) = event
            {
                ui_changed |= self.handle_switch_event(*state);
            }
        }

        for (id, event) in &frame.select_events {
            if *id == self.select_id {
                ui_changed |= self.handle_select_event(*event);
            }
        }

        for (id, event) in &frame.input_number_events {
            if *id == self.input_number_id {
                ui_changed |= self.handle_input_number_event(*event);
            }
        }

        for (id, event) in &frame.popover_events {
            if *id == self.popover_id {
                ui_changed |= self.handle_popover_event(*event);
            }
        }

        ui_changed |= self.sync_popover_with_hover();

        for (id, event) in &frame.popconfirm_events {
            if *id == self.popconfirm_id {
                ui_changed |= self.handle_popconfirm_event(*event);
            }
        }

        for (id, event) in &frame.message_events {
            if *id == self.message_id {
                ui_changed |= self.handle_message_event(*event);
            }
        }

        for (id, event) in &frame.color_picker_events {
            if *id == self.color_picker_id {
                ui_changed |= self.handle_color_picker_event(event);
            }
        }

        if ui_changed {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }
}

fn load_icon_font(atlas: &mut eui::FontAtlas) -> Option<FontId> {
    let font_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/Simple-Line-Icons.ttf");
    match std::fs::read(&font_path) {
        Ok(bytes) => match atlas.add_font_from_bytes(bytes.as_slice()) {
            Ok(id) => Some(id),
            Err(err) => {
                eprintln!("加载图标字体失败（{}）：{err}", font_path.display());
                None
            }
        },
        Err(err) => {
            eprintln!("未找到图标字体：{}（{err}）", font_path.display());
            None
        }
    }
}
