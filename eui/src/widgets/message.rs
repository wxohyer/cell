use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::widget::{Widget, WidgetId, WidgetInteraction, estimate_text_size};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
};

/// 全局提示的唯一标识。
pub type MessageId = Uuid;

/// 消息类型，决定使用的颜色样式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Success,
    Warning,
    Error,
}

/// 消息条目的数据结构。
#[derive(Clone, Debug)]
pub struct MessageEntry {
    pub id: MessageId,
    pub text: String,
    pub kind: MessageKind,
    pub remaining: Option<f32>,
    pub closable: bool,
}

impl MessageEntry {
    pub fn new(text: impl Into<String>, kind: MessageKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            text: text.into(),
            kind,
            remaining: Some(2.5),
            closable: true,
        }
    }
}

/// 控制消息列表渲染的外观参数。
#[derive(Clone, Copy, Debug)]
pub struct MessageStyle {
    pub margin: Vec2,
    pub padding: Vec2,
    pub spacing: f32,
    pub max_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub border_width: f32,
    pub info_colors: (Color32, Color32, Option<Color32>),
    pub success_colors: (Color32, Color32, Option<Color32>),
    pub warning_colors: (Color32, Color32, Option<Color32>),
    pub error_colors: (Color32, Color32, Option<Color32>),
    pub close_glyph: &'static str,
    pub close_color: Color32,
    pub close_hover_color: Color32,
    pub close_size: Vec2,
    pub font_size: f32,
}

impl Default for MessageStyle {
    fn default() -> Self {
        Self {
            margin: Vec2::new(24.0, 20.0),
            padding: Vec2::new(16.0, 12.0),
            spacing: 12.0,
            max_width: 320.0,
            corner_radii: CornerRadii::same(8.0),
            shadow: Some(Shadow {
                offset: Vec2::new(0.0, 4.0),
                spread: 0.0,
                blur: 16.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
            }),
            border_width: 1.0,
            info_colors: (
                Color32::from_rgb(38, 44, 60),
                Color32::from_rgb(200, 220, 255),
                Some(Color32::from_rgb(64, 86, 140)),
            ),
            success_colors: (
                Color32::from_rgb(32, 62, 48),
                Color32::from_rgb(200, 245, 220),
                Some(Color32::from_rgb(54, 118, 80)),
            ),
            warning_colors: (
                Color32::from_rgb(74, 62, 32),
                Color32::from_rgb(255, 235, 200),
                Some(Color32::from_rgb(140, 108, 46)),
            ),
            error_colors: (
                Color32::from_rgb(78, 32, 32),
                Color32::from_rgb(255, 214, 214),
                Some(Color32::from_rgb(140, 52, 52)),
            ),
            close_glyph: "×",
            close_color: Color32::from_rgb(220, 230, 240),
            close_hover_color: Color32::from_rgb(255, 255, 255),
            close_size: Vec2::new(18.0, 18.0),
            font_size: 18.0,
        }
    }
}

/// 点击关闭按钮时产生的事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageEvent {
    None,
    Closed(MessageId),
}

impl Default for MessageEvent {
    fn default() -> Self {
        MessageEvent::None
    }
}

/// 全局提示控件，按照 Ant Design 风格堆叠展示消息。
#[derive(Clone, Debug)]
pub struct MessageCenter {
    id: WidgetId,
    messages: Vec<MessageEntry>,
    style: MessageStyle,
    bounds: Rect,
    item_bounds: Vec<Rect>,
    close_bounds: Vec<Rect>,
    dirty: bool,
}

impl MessageCenter {
    pub fn new() -> Self {
        Self::with_style(MessageStyle::default())
    }

    pub fn with_style(style: MessageStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            messages: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            close_bounds: Vec::new(),
            dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn push(&mut self, entry: MessageEntry) -> MessageId {
        let id = entry.id;
        self.messages.push(entry);
        self.dirty = true;
        id
    }

    pub fn clear(&mut self) {
        if !self.messages.is_empty() {
            self.messages.clear();
            self.item_bounds.clear();
            self.close_bounds.clear();
            self.dirty = true;
        }
    }

    pub fn advance_time(&mut self, delta: f32) {
        if delta <= 0.0 {
            return;
        }
        let mut changed = false;
        for message in &mut self.messages {
            if let Some(time) = message.remaining.as_mut() {
                *time -= delta;
                if *time <= 0.0 {
                    message.remaining = Some(0.0);
                }
            }
        }
        let original = self.messages.len();
        self.messages
            .retain(|msg| msg.remaining.map(|t| t > 0.0).unwrap_or(true));
        if self.messages.len() != original {
            changed = true;
        }
        if changed {
            self.dirty = true;
        }
    }

    fn colors_for(&self, kind: MessageKind) -> (Color32, Color32, Option<Color32>) {
        match kind {
            MessageKind::Info => self.style.info_colors,
            MessageKind::Success => self.style.success_colors,
            MessageKind::Warning => self.style.warning_colors,
            MessageKind::Error => self.style.error_colors,
        }
    }

    fn recompute_layout(&mut self) {
        self.item_bounds.clear();
        self.close_bounds.clear();

        if self.messages.is_empty() {
            return;
        }

        let mut cursor = Vec2::new(
            self.bounds.min.x + self.style.margin.x,
            self.bounds.min.y + self.style.margin.y,
        );
        for message in &self.messages {
            let text_size = estimate_text_size(&message.text, self.style.font_size);
            let width = self.style.max_width;
            let height = text_size.y + self.style.padding.y * 2.0;
            let rect = Rect::from_min_max(cursor, Vec2::new(cursor.x + width, cursor.y + height));
            self.item_bounds.push(rect);

            let close_min = Vec2::new(
                rect.max.x - self.style.padding.x - self.style.close_size.x,
                rect.min.y + self.style.padding.y,
            );
            let close_rect = Rect::from_min_max(
                close_min,
                Vec2::new(
                    close_min.x + self.style.close_size.x,
                    close_min.y + self.style.close_size.y,
                ),
            );
            self.close_bounds.push(close_rect);

            cursor.y = rect.max.y + self.style.spacing;
        }
    }

    pub fn messages(&self) -> &[MessageEntry] {
        &self.messages
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> MessageEvent {
        if self.messages.is_empty() {
            return MessageEvent::None;
        }

        if let Some(pointer) = interaction.pointer {
            if pointer.pressed {
                for (index, rect) in self.close_bounds.iter().enumerate() {
                    if rect_contains(*rect, pointer.position) {
                        if let Some(entry) = self.messages.get(index) {
                            let id = entry.id;
                            self.messages.remove(index);
                            self.item_bounds.remove(index);
                            self.close_bounds.remove(index);
                            self.dirty = true;
                            return MessageEvent::Closed(id);
                        }
                    }
                }
            }
        }

        MessageEvent::None
    }
}

impl Widget for MessageCenter {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.style.max_width + self.style.margin.x * 2.0,
            if self.messages.is_empty() {
                0.0
            } else {
                let mut total = self.style.margin.y * 2.0;
                for message in &self.messages {
                    let text_size = estimate_text_size(&message.text, self.style.font_size);
                    total += text_size.y + self.style.padding.y * 2.0;
                }
                total + self.style.spacing * (self.messages.len() as f32 - 1.0)
            },
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = self.style.max_width.min(max_size.x);
        let height = max_size.y;
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.recompute_layout();
        self.dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.messages.is_empty() {
            return;
        }

        for ((message, rect), close_rect) in self
            .messages
            .iter()
            .zip(self.item_bounds.iter())
            .zip(self.close_bounds.iter())
        {
            let (background, text_color, border) = self.colors_for(message.kind);
            renderer.draw_rounded_rect_with_shadow(
                *rect,
                self.style.corner_radii,
                Some(background),
                border.map(|color| StrokeStyle::new(color, self.style.border_width)),
                self.style.shadow,
            );

            let text_origin = Vec2::new(
                rect.min.x + self.style.padding.x,
                rect.min.y + self.style.padding.y,
            );
            renderer.draw_text(
                text_origin,
                &message.text,
                text_color,
                self.style.font_size,
                None,
            );

            if message.closable {
                renderer.draw_text(
                    Vec2::new(close_rect.min.x, close_rect.min.y),
                    self.style.close_glyph,
                    self.style.close_color,
                    self.style.font_size,
                    None,
                );
            }
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(
        &mut self,
        _: &mut super::widget::EventContext<'_>,
        _: &super::widget::UiEvent,
    ) {
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}
