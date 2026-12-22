//! 屏幕级轻量消息提示：顶部居中队列、自动消失、按 key 更新与手动关闭。

use std::collections::VecDeque;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiCloseReason,
    widget::{
        EventContext, EventState, SemanticsRole, UiEvent, UiEventKind, UiEventPhase, Widget,
        WidgetId, WidgetSemantics, WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 选择消息的语义等级及对应提示图标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Info,
    Success,
    Warning,
    Error,
    Loading,
}

/// 标识消息队列中的单个保留条目，供更新、关闭与动作关联使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MessageId(u64);

impl MessageId {
    /// 返回消息标识的原始整数。
    pub const fn get(self) -> u64 {
        self.0
    }

    /// 包装原始消息标识，不验证其是否仍在队列中。
    pub const fn from_raw(value: u64) -> Self {
        Self(value)
    }
}

/// 区分消息超时、用户关闭、容量淘汰与显式销毁。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageCloseReason {
    Expired,
    Dismissed,
    Evicted,
    Destroyed,
}

/// 按消息身份报告打开、点击和关闭回执。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum MessageEvent {
    #[default]
    None,
    Opened {
        id: MessageId,
        key: Option<String>,
    },
    Clicked {
        id: MessageId,
        key: Option<String>,
    },
    Closed {
        id: MessageId,
        key: Option<String>,
        reason: MessageCloseReason,
    },
}

/// 描述消息内容、持续时间、稳定 key 及关闭和悬停策略。
#[derive(Clone, Debug, PartialEq)]
pub struct MessageConfig {
    pub content: String,
    pub kind: MessageKind,
    /// `None` 表示持续显示，直到调用 `destroy` 或用户关闭。
    pub duration: Option<f32>,
    pub key: Option<String>,
    pub closable: bool,
    pub pause_on_hover: bool,
    /// Blueprint PrintString 等调用方可覆盖消息文字颜色。
    pub text_color: Option<Color32>,
}

impl MessageConfig {
    /// 创建指定语义类型的消息配置，默认显示三秒且不提供关闭按钮。
    pub fn new(content: impl Into<String>, kind: MessageKind) -> Self {
        Self {
            content: content.into(),
            kind,
            duration: Some(3.0),
            key: None,
            closable: false,
            pause_on_hover: true,
            text_color: None,
        }
    }

    /// 仅有限正秒数启用超时；其他值配置为持续显示。
    pub fn with_duration(mut self, seconds: f32) -> Self {
        self.duration = (seconds > 0.0 && seconds.is_finite()).then_some(seconds);
        self
    }

    /// 取消自动超时，消息持续到显式销毁或用户关闭。
    pub fn persistent(mut self) -> Self {
        self.duration = None;
        self
    }

    /// 设置可用于原地更新的应用 key。
    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// 设置消息是否显示用户关闭入口。
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// 设置悬停期间是否暂停该消息的存活倒计时。
    pub fn pause_on_hover(mut self, pause: bool) -> Self {
        self.pause_on_hover = pause;
        self
    }

    /// 覆盖此消息文字颜色，不改变宿主其他消息的样式。
    pub fn with_text_color(mut self, color: Color32) -> Self {
        self.text_color = Some(color);
        self
    }
}

/// 保留单条消息的内容、剩余显示时间及绘制与关闭按钮几何。
#[derive(Clone, Debug)]
pub struct MessageItem {
    id: MessageId,
    content: String,
    kind: MessageKind,
    remaining: Option<f32>,
    key: Option<String>,
    closable: bool,
    pause_on_hover: bool,
    text_color: Option<Color32>,
    bounds: Rect,
    close_bounds: Rect,
}

impl MessageItem {
    /// 返回消息条目的稳定 ID。
    pub const fn id(&self) -> MessageId {
        self.id
    }

    /// 返回消息文字内容。
    pub fn content(&self) -> &str {
        &self.content
    }

    /// 显式文字颜色；None 使用 Message 宿主解析后的样式。
    pub const fn text_color(&self) -> Option<Color32> {
        self.text_color
    }

    /// 返回消息的语义等级。
    pub const fn kind(&self) -> MessageKind {
        self.kind
    }

    /// 返回消息的可选应用 key。
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// 返回该消息剩余秒数；None 表示持续显示。
    pub const fn remaining(&self) -> Option<f32> {
        self.remaining
    }

    fn apply_config(&mut self, config: MessageConfig) {
        self.content = config.content;
        self.kind = config.kind;
        self.remaining = config.duration;
        self.key = config.key;
        self.closable = config.closable;
        self.pause_on_hover = config.pause_on_hover;
        self.text_color = config.text_color;
    }
}

/// 管理屏幕级消息队列、按 key 更新、超时退场与用户关闭。
#[derive(Clone, Debug)]
pub struct Message {
    id: WidgetId,
    viewport: Rect,
    items: VecDeque<MessageItem>,
    style: MessageStyle,
    default_duration: f32,
    max_count: usize,
    top: f32,
    next_id: u64,
    hovered: Option<MessageId>,
    pointer_down: Option<MessageId>,
    spinner_phase: f32,
    pending_events: Vec<MessageEvent>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}

impl Message {
    /// 按默认主题创建空消息队列，默认三秒超时且最多保留五条。
    pub fn new() -> Self {
        Self::themed(MessageStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式消息样式创建空队列，不自动跟随主题。
    pub fn with_style(style: MessageStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: MessageStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            viewport: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            items: VecDeque::new(),
            style,
            default_duration: 3.0,
            max_count: 5,
            top: 24.0,
            next_id: 1,
            hovered: None,
            pointer_down: None,
            spinner_phase: 0.0,
            pending_events: Vec::new(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn items(&self) -> &VecDeque<MessageItem> {
        &self.items
    }

    /// 返回当前是否没有保留条目。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 只接受有限非负秒数；零表示后续采用默认时长的消息持续显示。
    pub fn set_default_duration(&mut self, seconds: f32) {
        if seconds.is_finite() && seconds >= 0.0 {
            self.default_duration = seconds;
        }
    }

    /// 返回后续新消息采用的默认持续秒数。
    pub fn default_duration(&self) -> f32 {
        self.default_duration
    }

    /// 将容量至少设为一，立即淘汰超额旧消息并排队 Evicted 回执。
    pub fn set_max_count(&mut self, max_count: usize) {
        self.max_count = max_count.max(1);
        while self.items.len() > self.max_count {
            self.remove_front(MessageCloseReason::Evicted);
        }
        self.relayout_items();
    }

    /// 返回消息队列当前容量上限。
    pub fn max_count(&self) -> usize {
        self.max_count
    }

    /// 仅接受有限非负顶部间距，实际变化时重新排列消息。
    pub fn set_top(&mut self, top: f32) {
        if top.is_finite() && top >= 0.0 && (self.top - top).abs() > f32::EPSILON {
            self.top = top;
            self.relayout_items();
        }
    }

    /// 返回消息队列相对视口顶部的间距。
    pub fn top(&self) -> f32 {
        self.top
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &MessageStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut MessageStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 更新消息队列的场景可用矩形，变化时重新排列条目。
    pub fn set_available_bounds(&mut self, viewport: Rect) {
        if self.viewport != viewport {
            self.viewport = viewport;
            self.relayout_items();
        }
    }

    /// 同 key 消息原地更新并保留 ID；新消息排队 Opened，超额时淘汰队首并更新布局。
    pub fn open(&mut self, mut config: MessageConfig) -> MessageId {
        if config.duration == Some(3.0) && (self.default_duration - 3.0).abs() > f32::EPSILON {
            config.duration = (self.default_duration > 0.0).then_some(self.default_duration);
        }
        if let Some(key) = config.key.as_deref()
            && let Some(item) = self.items.iter_mut().find(|item| item.key() == Some(key))
        {
            let id = item.id;
            item.apply_config(config);
            self.dirty = true;
            self.layout_dirty = true;
            self.relayout_items();
            return id;
        }

        let id = MessageId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        self.items.push_back(MessageItem {
            id,
            content: config.content,
            kind: config.kind,
            remaining: config.duration,
            key: config.key,
            closable: config.closable,
            pause_on_hover: config.pause_on_hover,
            text_color: config.text_color,
            bounds: zero,
            close_bounds: zero,
        });
        let key = self.items.back().and_then(|item| item.key.clone());
        self.pending_events.push(MessageEvent::Opened { id, key });
        while self.items.len() > self.max_count {
            self.remove_front(MessageCloseReason::Evicted);
        }
        self.relayout_items();
        id
    }

    /// 以默认超时打开普通信息消息，返回其 ID。
    pub fn info(&mut self, content: impl Into<String>) -> MessageId {
        self.open(MessageConfig::new(content, MessageKind::Info))
    }

    /// 以默认超时打开成功消息，返回其 ID。
    pub fn success(&mut self, content: impl Into<String>) -> MessageId {
        self.open(MessageConfig::new(content, MessageKind::Success))
    }

    /// 以默认超时打开警告消息，返回其 ID。
    pub fn warning(&mut self, content: impl Into<String>) -> MessageId {
        self.open(MessageConfig::new(content, MessageKind::Warning))
    }

    /// 以默认超时打开错误消息，返回其 ID。
    pub fn error(&mut self, content: impl Into<String>) -> MessageId {
        self.open(MessageConfig::new(content, MessageKind::Error))
    }

    /// 打开持续显示的加载消息，调用方负责结束或替换。
    pub fn loading(&mut self, content: impl Into<String>) -> MessageId {
        self.open(MessageConfig::new(content, MessageKind::Loading).persistent())
    }

    /// 移除指定 ID 的消息并排队 Dismissed 回执，返回是否找到。
    pub fn close_id(&mut self, id: MessageId) -> bool {
        self.remove_where(|item| item.id == id, MessageCloseReason::Dismissed)
    }

    /// 销毁指定 key 的消息；None 销毁全部，排队 Destroyed 回执并返回移除数。
    pub fn destroy(&mut self, key: Option<&str>) -> usize {
        let before = self.items.len();
        if let Some(key) = key {
            self.remove_where(
                |item| item.key() == Some(key),
                MessageCloseReason::Destroyed,
            );
        } else {
            while !self.items.is_empty() {
                self.remove_front(MessageCloseReason::Destroyed);
            }
        }
        before - self.items.len()
    }

    /// 推进存活计时与加载图标；仅消息增删改变布局，旋转动画只更新绘制。
    pub fn advance(&mut self, delta_seconds: f32) -> Vec<MessageEvent> {
        let delta = if delta_seconds.is_finite() {
            delta_seconds.max(0.0)
        } else {
            0.0
        };
        let mut expired = Vec::new();
        for item in &mut self.items {
            if item.pause_on_hover && self.hovered == Some(item.id) {
                continue;
            }
            if let Some(remaining) = &mut item.remaining {
                *remaining -= delta;
                if *remaining <= 0.0 {
                    expired.push(item.id);
                }
            }
        }
        for id in expired {
            self.remove_where(|item| item.id == id, MessageCloseReason::Expired);
        }
        if self
            .items
            .iter()
            .any(|item| item.kind == MessageKind::Loading)
        {
            self.spinner_phase = (self.spinner_phase + delta * 4.0) % std::f32::consts::TAU;
            self.dirty = true;
        }
        self.take_events()
    }

    /// 处理消息悬停、点击与关闭；悬停只影响绘制及暂停计时。
    pub fn update_interaction(&mut self, interaction: EventState) -> Vec<MessageEvent> {
        let Some(pointer) = interaction.pointer else {
            self.hovered = None;
            self.pointer_down = None;
            return self.take_events();
        };
        let hit = self
            .items
            .iter()
            .rev()
            .find(|item| rect_contains(item.bounds, pointer.position))
            .map(|item| item.id);
        if self.hovered != hit {
            self.hovered = hit;
            self.dirty = true;
        }
        if pointer.pressed && self.pointer_down.is_none() {
            self.pointer_down = hit;
            if let Some(id) = hit
                && self
                    .items
                    .iter()
                    .find(|item| item.id == id)
                    .is_some_and(|item| {
                        item.closable && rect_contains(item.close_bounds, pointer.position)
                    })
            {
                self.close_id(id);
                self.pointer_down = None;
            }
        }
        if pointer.released
            && let Some(id) = self.pointer_down.take()
            && hit == Some(id)
            && let Some(item) = self.items.iter().find(|item| item.id == id)
        {
            self.pending_events.push(MessageEvent::Clicked {
                id,
                key: item.key.clone(),
            });
        }
        self.take_events()
    }

    /// 按当前消息矩形绘制文本、装饰与加载指示器，不推进计时。
    pub fn render_overlay(&self, renderer: &mut Renderer) {
        for item in &self.items {
            renderer.draw_rounded_rect_with_shadow(
                item.bounds,
                self.style.corner_radii,
                Some(self.style.background),
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width,
                )),
                Some(self.style.shadow),
            );
            let icon_center = Vec2::new(
                item.bounds.min.x + self.style.horizontal_padding + self.style.icon_size * 0.5,
                item.bounds.min.y + item.bounds.height() * 0.5,
            );
            self.render_icon(renderer, item.kind, icon_center);
            let text_color = item.text_color.unwrap_or(self.style.text_color);
            let text_size = estimate_text_size(&item.content, self.style.font_size);
            let controls = if item.closable {
                self.style.close_size + self.style.close_gap
            } else {
                0.0
            };
            renderer.draw_text(
                Vec2::new(
                    icon_center.x + self.style.icon_size * 0.5 + self.style.icon_gap,
                    item.bounds.min.y + (item.bounds.height() - text_size.y) * 0.5,
                ),
                &item.content,
                text_color,
                self.style.font_size,
                Some(
                    item.bounds.width()
                        - self.style.horizontal_padding * 2.0
                        - self.style.icon_size
                        - self.style.icon_gap
                        - controls,
                ),
            );
            if item.closable {
                self.render_close(renderer, item.close_bounds);
            }
        }
    }

    /// 返回当前消息条目联合边界；空队列返回 None。
    pub fn overlay_bounds(&self) -> Option<Rect> {
        let first = self.items.front()?.bounds;
        Some(self.items.iter().skip(1).fold(first, |bounds, item| {
            Rect::from_min_max(
                Vec2::new(
                    bounds.min.x.min(item.bounds.min.x),
                    bounds.min.y.min(item.bounds.min.y),
                ),
                Vec2::new(
                    bounds.max.x.max(item.bounds.max.x),
                    bounds.max.y.max(item.bounds.max.y),
                ),
            )
        }))
    }

    /// 仅命中实际消息矩形，不把条目之间的空白视为消息。
    pub fn hit_test(&self, position: Vec2) -> bool {
        self.items
            .iter()
            .any(|item| rect_contains(item.bounds, position))
    }

    fn remove_front(&mut self, reason: MessageCloseReason) {
        if let Some(item) = self.items.pop_front() {
            self.closed_event(item, reason);
        }
    }

    fn remove_where(
        &mut self,
        predicate: impl Fn(&MessageItem) -> bool,
        reason: MessageCloseReason,
    ) -> bool {
        let Some(index) = self.items.iter().position(predicate) else {
            return false;
        };
        let item = self.items.remove(index).expect("message index exists");
        self.closed_event(item, reason);
        self.relayout_items();
        true
    }

    fn closed_event(&mut self, item: MessageItem, reason: MessageCloseReason) {
        if self.hovered == Some(item.id) {
            self.hovered = None;
        }
        if self.pointer_down == Some(item.id) {
            self.pointer_down = None;
        }
        self.pending_events.push(MessageEvent::Closed {
            id: item.id,
            key: item.key,
            reason,
        });
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn take_events(&mut self) -> Vec<MessageEvent> {
        std::mem::take(&mut self.pending_events)
    }

    fn relayout_items(&mut self) {
        let available_width = self.viewport.width().max(0.0);
        let mut y = self.viewport.min.y + self.top;
        for item in &mut self.items {
            let text_width = estimate_text_size(&item.content, self.style.font_size).x;
            let controls = if item.closable {
                self.style.close_size + self.style.close_gap
            } else {
                0.0
            };
            let desired_width = self.style.horizontal_padding * 2.0
                + self.style.icon_size
                + self.style.icon_gap
                + text_width
                + controls;
            let min_width = self.style.min_width.min(available_width);
            let max_width = self.style.max_width.min(available_width);
            let width = if max_width >= min_width {
                desired_width.clamp(min_width, max_width)
            } else {
                available_width
            };
            let x = self.viewport.min.x + (available_width - width) * 0.5;
            item.bounds = Rect::from_min_max(
                Vec2::new(x, y),
                Vec2::new(x + width, y + self.style.item_height),
            );
            item.close_bounds = Rect::from_min_max(
                Vec2::new(
                    item.bounds.max.x - self.style.horizontal_padding - self.style.close_size,
                    item.bounds.min.y + (item.bounds.height() - self.style.close_size) * 0.5,
                ),
                Vec2::new(
                    item.bounds.max.x - self.style.horizontal_padding,
                    item.bounds.min.y + (item.bounds.height() + self.style.close_size) * 0.5,
                ),
            );
            y += self.style.item_height + self.style.gap;
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn kind_color(&self, kind: MessageKind) -> Color32 {
        match kind {
            MessageKind::Info | MessageKind::Loading => self.style.info_color,
            MessageKind::Success => self.style.success_color,
            MessageKind::Warning => self.style.warning_color,
            MessageKind::Error => self.style.error_color,
        }
    }

    fn render_icon(&self, renderer: &mut Renderer, kind: MessageKind, center: Vec2) {
        let color = self.kind_color(kind);
        if kind == MessageKind::Loading {
            let radius = self.style.icon_size * 0.42;
            let mut points = Vec::with_capacity(7);
            for index in 0..7 {
                let angle = self.spinner_phase + index as f32 * std::f32::consts::TAU / 8.0;
                points.push(center + Vec2::new(angle.cos(), angle.sin()) * radius);
            }
            renderer.draw_polyline_aa(&points, StrokeStyle::new(color, 2.0));
            return;
        }
        renderer.draw_circle(center, self.style.icon_size * 0.5, Some(color), None);
        let glyph = match kind {
            MessageKind::Info => "i",
            MessageKind::Success => "✓",
            MessageKind::Warning => "!",
            MessageKind::Error => "×",
            MessageKind::Loading => unreachable!(),
        };
        let glyph_size = estimate_text_size(glyph, self.style.icon_font_size);
        renderer.draw_text(
            center - glyph_size * 0.5,
            glyph,
            self.style.icon_text_color,
            self.style.icon_font_size,
            None,
        );
    }

    fn render_close(&self, renderer: &mut Renderer, bounds: Rect) {
        let inset = 4.0;
        renderer.draw_polyline_aa(
            &[
                bounds.min + Vec2::splat(inset),
                bounds.max - Vec2::splat(inset),
            ],
            StrokeStyle::new(self.style.close_color, 1.3),
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(bounds.max.x - inset, bounds.min.y + inset),
                Vec2::new(bounds.min.x + inset, bounds.max.y - inset),
            ],
            StrokeStyle::new(self.style.close_color, 1.3),
        );
    }
}

impl Widget for Message {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let actions = self
                .advance(*delta_seconds)
                .into_iter()
                .filter_map(|event| message_action(self.id, event))
                .collect();
            ctx.apply_widget_update(WidgetUpdate {
                actions,
                ..WidgetUpdate::default()
            });
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let output = self.apply_event_state_impl(interaction, 0.0);
            ctx.apply_widget_update(output);
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }

    fn layout(&mut self, _origin: Vec2, _max_size: Vec2) {}

    fn bounds(&self) -> Rect {
        self.overlay_bounds()
            .unwrap_or_else(|| Rect::from_min_max(self.viewport.min, self.viewport.min))
    }

    fn render(&self, _renderer: &mut Renderer) {}

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = MessageStyle::from_theme(theme);
            self.relayout_items();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            needs_frame: {
                self.items
                    .iter()
                    .any(|item| item.remaining.is_some() || item.kind == MessageKind::Loading)
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Message {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.overlay_bounds()
            .map(|bounds| super::overlay::OverlayDescriptor {
                kind: super::overlay::OverlayKind::Message,
                bounds,
                pointer_policy: super::overlay::OverlayPointerPolicy::BlockWithin,
                dismiss_policy: super::overlay::OverlayDismissPolicy::TIMEOUT,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    /// 按当前消息矩形绘制文本、装饰与加载指示器，不推进计时。
    fn render_overlay(&self, renderer: &mut Renderer) {
        Message::render_overlay(self, renderer);
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Message {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Alert,
            label: self.items.back().map(|item| item.content.clone()),
            ..WidgetSemantics::default()
        }
    }
}

fn message_action(source: WidgetId, event: MessageEvent) -> Option<UiAction> {
    let (kind, id, key, reason) = match event {
        MessageEvent::None => return None,
        MessageEvent::Opened { id, key } => (UiActionKind::Opened, id, key, None),
        MessageEvent::Clicked { id, key } => (UiActionKind::Activated, id, key, None),
        MessageEvent::Closed { id, key, reason } => (
            UiActionKind::Closed,
            id,
            key,
            Some(match reason {
                MessageCloseReason::Expired => UiCloseReason::Expired,
                MessageCloseReason::Dismissed => UiCloseReason::Dismissed,
                MessageCloseReason::Evicted => UiCloseReason::Evicted,
                MessageCloseReason::Destroyed => UiCloseReason::Destroyed,
            }),
        ),
    };
    Some(
        UiAction::new(source, kind).with_value(UiActionValue::Message {
            id: id.get(),
            key,
            reason,
        }),
    )
}

/// 配置消息队列布局、各语义等级的颜色及消息装饰。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MessageStyle {
    pub min_width: f32,
    pub max_width: f32,
    pub item_height: f32,
    pub gap: f32,
    pub horizontal_padding: f32,
    pub background: Color32,
    pub text_color: Color32,
    pub font_size: f32,
    pub border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Shadow,
    pub icon_size: f32,
    pub icon_font_size: f32,
    pub icon_gap: f32,
    pub icon_text_color: Color32,
    pub info_color: Color32,
    pub success_color: Color32,
    pub warning_color: Color32,
    pub error_color: Color32,
    pub close_size: f32,
    pub close_gap: f32,
    pub close_color: Color32,
}

impl MessageStyle {
    /// 从主题解析消息队列的默认视觉参数。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            min_width: 180.0,
            max_width: 480.0,
            item_height: 44.0,
            gap: 10.0,
            horizontal_padding: 14.0,
            background: palette.elevated,
            text_color: palette.text,
            font_size: 13.0,
            border_color: palette.border,
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            shadow: Shadow {
                offset: Vec2::new(0.0, 6.0),
                spread: 0.0,
                blur: 18.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 96),
            },
            icon_size: 18.0,
            icon_font_size: 12.0,
            icon_gap: 10.0,
            icon_text_color: palette.surface,
            info_color: palette.accent,
            success_color: palette.success,
            warning_color: palette.warning,
            error_color: palette.danger,
            close_size: 16.0,
            close_gap: 8.0,
            close_color: palette.muted,
        }
    }
}

impl Default for MessageStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl Message {
    fn apply_resolved_style(&mut self, style: MessageStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: MessageStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl MessageStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.min_width == other.min_width
            && self.max_width == other.max_width
            && self.item_height == other.item_height
            && self.gap == other.gap
            && self.horizontal_padding == other.horizontal_padding
            && self.font_size == other.font_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.icon_size == other.icon_size
            && self.icon_font_size == other.icon_font_size
            && self.icon_gap == other.icon_gap
            && self.close_size == other.close_size
            && self.close_gap == other.close_gap
    }
}

impl Message {
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
    ) -> WidgetUpdate {
        let mut events = self.advance(delta_seconds);
        events.extend(Message::update_interaction(self, interaction));
        let actions = events
            .into_iter()
            .filter_map(|event| message_action(self.id, event))
            .collect();
        WidgetUpdate {
            actions,
            ..WidgetUpdate::default()
        }
    }

    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{UiActionKind, UiActionValue, UiCloseReason, widget::PointerState};

    fn host() -> Message {
        let mut host = Message::new();
        host.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(800.0, 600.0)));
        host
    }

    #[test]
    fn key_updates_existing_message_and_resets_duration() {
        let mut host = host();
        let first = host.open(
            MessageConfig::new("Loading", MessageKind::Loading)
                .persistent()
                .with_key("job"),
        );
        host.advance(2.0);
        let updated = host.open(MessageConfig::new("Done", MessageKind::Success).with_key("job"));
        assert_eq!(first, updated);
        assert_eq!(host.items().len(), 1);
        assert_eq!(host.items()[0].content(), "Done");
        assert_eq!(host.items()[0].remaining(), Some(3.0));
    }

    #[test]
    fn max_count_evicts_oldest_and_reports_reason() {
        let mut host = host();
        host.set_max_count(2);
        host.info("one");
        host.success("two");
        host.warning("three");
        let events = host.advance(0.0);
        assert_eq!(host.items().len(), 2);
        assert!(events.iter().any(|event| matches!(
            event,
            MessageEvent::Closed {
                reason: MessageCloseReason::Evicted,
                ..
            }
        )));
    }

    #[test]
    fn timed_messages_expire_but_hover_can_pause() {
        let mut host = host();
        host.open(MessageConfig::new("hover", MessageKind::Info).with_duration(1.0));
        let bounds = host.items()[0].bounds;
        host.update_interaction(EventState {
            pointer: Some(PointerState {
                position: bounds.min + Vec2::splat(4.0),
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        host.advance(2.0);
        assert_eq!(host.items().len(), 1);
        host.update_interaction(EventState::default());
        let events = host.advance(1.0);
        assert!(host.is_empty());
        assert!(events.iter().any(|event| matches!(
            event,
            MessageEvent::Closed {
                reason: MessageCloseReason::Expired,
                ..
            }
        )));
    }

    #[test]
    fn destroy_by_key_only_removes_matching_message() {
        let mut host = host();
        host.open(MessageConfig::new("one", MessageKind::Info).with_key("one"));
        host.open(MessageConfig::new("two", MessageKind::Info).with_key("two"));
        assert_eq!(host.destroy(Some("one")), 1);
        assert_eq!(host.items().len(), 1);
        assert_eq!(host.items()[0].key(), Some("two"));
    }

    #[test]
    fn runtime_actions_preserve_message_identity_and_expiry_reason() {
        let mut host = host();
        let id = host.open(
            MessageConfig::new("saved", MessageKind::Success)
                .with_key("save")
                .with_duration(0.25),
        );

        let opened = host.apply_event_state_impl(EventState::default(), 0.0);
        assert_eq!(opened.actions.len(), 1);
        assert_eq!(opened.actions[0].kind, UiActionKind::Opened);
        assert_eq!(
            opened.actions[0].value,
            UiActionValue::Message {
                id: id.get(),
                key: Some("save".to_owned()),
                reason: None,
            }
        );

        let closed = host.apply_event_state_impl(EventState::default(), 0.3);
        assert_eq!(closed.actions.len(), 1);
        assert_eq!(closed.actions[0].kind, UiActionKind::Closed);
        assert_eq!(
            closed.actions[0].value,
            UiActionValue::Message {
                id: id.get(),
                key: Some("save".to_owned()),
                reason: Some(UiCloseReason::Expired),
            }
        );
    }
}
