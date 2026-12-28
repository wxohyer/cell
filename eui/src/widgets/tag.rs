//! 紧凑胶囊标签控件（`Tag`）：支持色调变体、可选边框、点击选择与关闭动作。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind,
    visual::{lerp_color, multiply_alpha},
    widget::{
        BoundedSemanticsWidget, EventContext, PointerButton, PointerEventKind, SemanticsRole,
        UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
        WidgetSemantics, WidgetSurface, WidgetVisibility,
    },
};
use crate::{
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    semantics::SemanticsActionKind,
    style::Theme,
};

/// `Tag` 视觉色调。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TagTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// `Tag` 视觉样式快照，默认跟随主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub text_color: Color32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub padding: Vec2,
    pub font_size: f32,
}

impl TagStyle {
    pub fn from_theme(theme: &Theme, tone: TagTone, selected: bool) -> Self {
        let p = theme.palette;
        let accent_ink = theme.accent_ink();
        let accent = match tone {
            TagTone::Neutral => p.muted,
            TagTone::Accent => p.accent,
            TagTone::Success => p.success,
            TagTone::Warning => p.warning,
            TagTone::Danger => p.danger,
        };
        let text_ink = match tone {
            TagTone::Accent => accent_ink,
            _ => accent,
        };
        let (bg, border, text) = if selected {
            (accent, accent, p.on_accent)
        } else if tone == TagTone::Neutral {
            (
                lerp_color(p.surface, p.elevated, 0.7),
                p.border,
                p.text,
            )
        } else {
            let is_dark = theme.mode == crate::ThemeMode::Dark;
            (
                Color32::from_rgba_unmultiplied(
                    accent.r(),
                    accent.g(),
                    accent.b(),
                    if is_dark { 28 } else { 24 },
                ),
                Color32::from_rgba_unmultiplied(
                    text_ink.r(),
                    text_ink.g(),
                    text_ink.b(),
                    if is_dark { 72 } else { 88 },
                ),
                text_ink,
            )
        };
        Self {
            background: bg,
            border_color: border,
            text_color: text,
            border_width: 1.0,
            corner_radius: 10.0,
            padding: Vec2::new(8.0, 2.0),
            font_size: 11.0,
        }
    }
}

impl Default for TagStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default(), TagTone::Neutral, false)
    }
}

/// 紧凑胶囊标签控件；支持可关闭（`Dismissed`）与可点击（`Activated`）。
#[derive(Clone, Debug)]
pub struct Tag {
    id: WidgetId,
    bounds: Rect,
    text: String,
    tone: TagTone,
    bordered: bool,
    closable: bool,
    clickable: bool,
    selected: bool,
    open: bool,
    hovered: bool,
    close_hovered: bool,
    style: TagStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Tag {
    pub fn new(text: impl Into<String>) -> Self {
        Self::with_tone(TagTone::Neutral, text)
    }

    pub fn with_tone(tone: TagTone, text: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text: text.into(),
            tone,
            bordered: true,
            closable: false,
            clickable: false,
            selected: false,
            open: true,
            hovered: false,
            close_hovered: false,
            style: TagStyle::from_theme(&Theme::default(), tone, false),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text != text {
            self.text = text;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn tone(&self) -> TagTone {
        self.tone
    }

    pub fn set_tone(&mut self, tone: TagTone) {
        if self.tone != tone {
            self.tone = tone;
            if self.theme_managed {
                self.style = TagStyle::from_theme(&Theme::default(), tone, self.selected);
            }
            self.dirty = true;
        }
    }

    pub fn set_bordered(&mut self, bordered: bool) {
        if self.bordered != bordered {
            self.bordered = bordered;
            self.dirty = true;
        }
    }

    pub fn is_closable(&self) -> bool {
        self.closable
    }

    pub fn set_closable(&mut self, closable: bool) {
        if self.closable != closable {
            self.closable = closable;
            self.close_hovered = false;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_clickable(&self) -> bool {
        self.clickable
    }

    pub fn set_clickable(&mut self, clickable: bool) {
        if self.clickable != clickable {
            self.clickable = clickable;
            self.dirty = true;
        }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    pub fn set_selected(&mut self, selected: bool) {
        if self.selected != selected {
            self.selected = selected;
            if self.theme_managed {
                self.style = TagStyle::from_theme(&Theme::default(), self.tone, selected);
            }
            self.dirty = true;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &TagStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TagStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn close_rect(&self) -> Option<Rect> {
        if !self.closable {
            return None;
        }
        let size = 14.0;
        let x = self.bounds.max.x - self.style.padding.x * 0.6 - size;
        let y = (self.bounds.min.y + self.bounds.max.y) * 0.5 - size * 0.5;
        Some(Rect::from_min_max(
            Vec2::new(x, y),
            Vec2::new(x + size, y + size),
        ))
    }

    fn intrinsic_size(&self) -> Vec2 {
        if !self.open {
            return Vec2::ZERO;
        }
        let text_size = crate::widgets::widget::estimate_text_size_with_options(
            &self.text,
            self.style.font_size,
            &crate::FontRequest::default(),
            crate::TextLayoutOptions::default(),
        );
        let close_w = if self.closable { 20.0 } else { 0.0 };
        let w = (text_size.x + close_w + self.style.padding.x * 2.0).max(32.0);
        let h = (text_size.y.max(self.style.font_size * 1.35) + self.style.padding.y * 2.0).ceil();
        Vec2::new(w.ceil(), h)
    }
}

impl Widget for Tag {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.intrinsic_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let intrinsic = self.intrinsic_size();
        let size = Vec2::new(
            intrinsic.x.min(max_size.x.max(0.0)),
            intrinsic.y.min(max_size.y.max(0.0)),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.open || self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let bg = if self.clickable && self.hovered && !self.close_hovered {
            lerp_color(self.style.background, self.style.border_color, 0.16)
        } else {
            self.style.background
        };
        let stroke = (self.bordered && self.style.border_width > 0.0)
            .then(|| StrokeStyle::new(self.style.border_color, self.style.border_width));
        renderer.draw_rounded_rect_aa(
            self.bounds,
            CornerRadii::same(self.style.corner_radius.min(self.bounds.height() * 0.5)),
            Some(bg),
            stroke,
        );
        let text_size = crate::widgets::widget::estimate_text_size_with_options(
            &self.text,
            self.style.font_size,
            &crate::FontRequest::default(),
            crate::TextLayoutOptions::default(),
        );
        let close_w = if self.closable { 18.0 } else { 0.0 };
        let avail_w = (self.bounds.width() - close_w).max(0.0);
        let text_x = if self.closable {
            self.bounds.min.x + self.style.padding.x
        } else {
            self.bounds.min.x + ((avail_w - text_size.x) * 0.5).max(self.style.padding.x * 0.5)
        };
        let text_y = (self.bounds.min.y + self.bounds.max.y - text_size.y) * 0.5;
        renderer.draw_text(
            Vec2::new(text_x, text_y),
            &self.text,
            self.style.text_color,
            self.style.font_size,
            None,
        );
        if let Some(close) = self.close_rect() {
            if self.close_hovered {
                renderer.draw_rounded_rect_aa(
                    close,
                    CornerRadii::same(7.0),
                    Some(multiply_alpha(self.style.text_color, 0.18)),
                    None,
                );
            }
            renderer.draw_text(
                Vec2::new(close.min.x + 3.0, close.min.y + 0.5),
                "×",
                self.style.text_color,
                11.0,
                None,
            );
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.open {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let close_hit = self
                .close_rect()
                .is_some_and(|rect| rect_contains(rect, pointer.position));
            match pointer.kind {
                PointerEventKind::Move | PointerEventKind::Enter => {
                    let hovered = rect_contains(self.bounds, pointer.position);
                    if self.hovered != hovered || self.close_hovered != close_hit {
                        self.hovered = hovered;
                        self.close_hovered = close_hit;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                PointerEventKind::Leave | PointerEventKind::Cancel => {
                    if self.hovered || self.close_hovered {
                        self.hovered = false;
                        self.close_hovered = false;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                    if close_hit {
                        self.open = false;
                        self.dirty = true;
                        self.layout_dirty = true;
                        ctx.emit_action(UiActionKind::Dismissed);
                        ctx.request_layout();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    } else if self.clickable && rect_contains(self.bounds, pointer.position) {
                        ctx.emit_action(UiActionKind::Activated);
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
                _ => {}
            }
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = TagStyle::from_theme(theme, self.tone, self.selected);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            visibility: if self.open {
                WidgetVisibility::Visible
            } else {
                WidgetVisibility::Collapsed
            },
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for Tag {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let size = self.intrinsic_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                size.x.min(input.constraints.max.x.max(0.0))
            } else {
                size.x
            },
            if input.constraints.max.y.is_finite() {
                size.y.min(input.constraints.max.y.max(0.0))
            } else {
                size.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        let intrinsic = self.intrinsic_size();
        let h = if intrinsic.y > 0.0 && rect.height() > intrinsic.y {
            intrinsic.y
        } else {
            rect.height()
        };
        let y = rect.min.y + (rect.height() - h).max(0.0) * 0.5;
        let target = Rect::from_min_max(Vec2::new(rect.min.x, y), Vec2::new(rect.max.x, y + h));
        if self.bounds != target {
            self.bounds = target;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Tag {
    fn semantics(&self) -> WidgetSemantics {
        let role = if self.clickable {
            SemanticsRole::Button
        } else {
            SemanticsRole::Text
        };
        let mut sem = WidgetSemantics::with_role(role).with_label(&self.text);
        sem.selected = self.clickable.then_some(self.selected);
        if self.clickable {
            sem.actions.push(SemanticsActionKind::Activate);
        }
        if self.closable {
            sem.actions.push(SemanticsActionKind::Dismiss);
        }
        sem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiInput, UiScene};

    #[test]
    fn tag_click_and_close_emit_expected_actions() {
        let mut tag = Tag::with_tone(TagTone::Accent, "GPU");
        tag.set_clickable(true);
        tag.set_closable(true);
        let id = tag.id();
        let mut scene = UiScene::new(tag);
        scene.update(Vec2::new(160.0, 48.0), UiInput::default());

        let body_pos = scene
            .with_widget(id, |w| {
                let r = w.bounds();
                Vec2::new(r.min.x + 12.0, (r.min.y + r.max.y) * 0.5)
            })
            .unwrap();
        let click = UiInput {
            pointer: Some(crate::PointerState {
                position: body_pos,
                pressed: true,
                ..Default::default()
            }),
            pointer_pressed: true,
            ..UiInput::default()
        };
        let frame = scene.update(Vec2::new(160.0, 48.0), click);
        assert!(
            frame
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Activated)
        );

        let close_pos = scene
            .with_widget(id, |w| {
                let r = w.as_any().downcast_ref::<Tag>().unwrap().close_rect().unwrap();
                (r.min + r.max) * 0.5
            })
            .unwrap();
        let close = UiInput {
            pointer: Some(crate::PointerState {
                position: close_pos,
                pressed: true,
                ..Default::default()
            }),
            pointer_pressed: true,
            ..UiInput::default()
        };
        let frame = scene.update(Vec2::new(160.0, 48.0), close);
        assert!(
            frame
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Dismissed)
        );
    }
}
