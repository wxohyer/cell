//! 内联提示横幅控件（`Alert`）：展示 info / success / warning / error 提示、可选描述与关闭按钮。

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

/// `Alert` 语义严重度。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AlertKind {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// `Alert` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlertStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub accent_color: Color32,
    pub title_color: Color32,
    pub description_color: Color32,
    pub close_color: Color32,
    pub close_hover_color: Color32,
    pub border_width: f32,
    pub corner_radius: f32,
    pub padding: Vec2,
    pub gap: f32,
    pub title_font_size: f32,
    pub description_font_size: f32,
}

impl AlertStyle {
    pub fn from_theme(theme: &Theme, kind: AlertKind) -> Self {
        let p = theme.palette;
        let accent = match kind {
            AlertKind::Info => p.accent,
            AlertKind::Success => p.success,
            AlertKind::Warning => p.warning,
            AlertKind::Error => p.danger,
        };
        let border_ink = match kind {
            AlertKind::Info => theme.accent_ink(),
            _ => accent,
        };
        let bg_mix = if theme.mode == crate::style::ThemeMode::Dark {
            0.16
        } else {
            0.12
        };
        Self {
            background: lerp_color(p.surface, accent, bg_mix),
            border_color: multiply_alpha(border_ink, 0.48),
            accent_color: accent,
            title_color: p.text,
            description_color: p.muted,
            close_color: p.muted,
            close_hover_color: p.text,
            border_width: 1.0,
            corner_radius: 6.0,
            padding: Vec2::new(14.0, 10.0),
            gap: 4.0,
            title_font_size: 13.5,
            description_font_size: 12.5,
        }
    }
}

impl Default for AlertStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default(), AlertKind::Info)
    }
}

/// 内联提示横幅控件；关闭动作发出 `UiActionKind::Dismissed` 并折叠自身。
#[derive(Clone, Debug)]
pub struct Alert {
    id: WidgetId,
    bounds: Rect,
    kind: AlertKind,
    title: String,
    description: Option<String>,
    show_icon: bool,
    closable: bool,
    open: bool,
    close_hovered: bool,
    style: AlertStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Alert {
    pub fn new(title: impl Into<String>) -> Self {
        Self::with_kind(AlertKind::Info, title)
    }

    pub fn with_kind(kind: AlertKind, title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            kind,
            title: title.into(),
            description: None,
            show_icon: true,
            closable: false,
            open: true,
            close_hovered: false,
            style: AlertStyle::from_theme(&Theme::default(), kind),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn kind(&self) -> AlertKind {
        self.kind
    }

    pub fn set_kind(&mut self, kind: AlertKind) {
        if self.kind != kind {
            self.kind = kind;
            if self.theme_managed {
                self.style = AlertStyle::from_theme(&Theme::default(), kind);
            }
            self.dirty = true;
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title != title {
            self.title = title;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn set_description(&mut self, description: Option<String>) {
        if self.description != description {
            self.description = description;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_show_icon(&mut self, show_icon: bool) {
        if self.show_icon != show_icon {
            self.show_icon = show_icon;
            self.dirty = true;
            self.layout_dirty = true;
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

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            self.close_hovered = false;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &AlertStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut AlertStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn close_rect(&self) -> Option<Rect> {
        if !self.closable {
            return None;
        }
        let size = 20.0;
        let x = self.bounds.max.x - self.style.padding.x - size;
        let y = self.bounds.min.y + self.style.padding.y;
        Some(Rect::from_min_max(
            Vec2::new(x, y),
            Vec2::new(x + size, y + size),
        ))
    }

    fn intrinsic_size(&self, max_width: Option<f32>) -> Vec2 {
        if !self.open {
            return Vec2::ZERO;
        }
        let icon_reserve = if self.show_icon { 26.0 } else { 0.0 };
        let close_reserve = if self.closable { 26.0 } else { 0.0 };
        let est = |text: &str, fs: f32| -> f32 {
            text.chars()
                .map(|ch| if ch.is_ascii() { 0.62 } else { 1.05 })
                .sum::<f32>()
                * fs
        };
        let text_width = est(&self.title, self.style.title_font_size).max(
            self.description
                .as_deref()
                .map_or(0.0, |d| est(d, self.style.description_font_size)),
        );
        let width = (text_width + icon_reserve + close_reserve + self.style.padding.x * 2.0)
            .max(160.0);
        let final_width = max_width.map_or(width, |max| max.max(0.0).min(width).max(if max >= 80.0 { max } else { 0.0 }));
        let mut height = self.style.padding.y * 2.0 + self.style.title_font_size * 1.4;
        if self.description.as_deref().is_some_and(|d| !d.is_empty()) {
            height += self.style.gap + self.style.description_font_size * 1.45;
        }
        Vec2::new(final_width, height.ceil())
    }
}

impl Widget for Alert {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.intrinsic_size(None)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = if !self.open {
            Vec2::ZERO
        } else {
            let intrinsic = self.intrinsic_size(Some(max_size.x));
            Vec2::new(
                max_size.x.max(0.0).min(intrinsic.x.max(max_size.x.max(0.0))),
                intrinsic.y.min(max_size.y.max(0.0)),
            )
        };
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
        let stroke = (self.style.border_width > 0.0)
            .then(|| StrokeStyle::new(self.style.border_color, self.style.border_width));
        renderer.draw_rounded_rect_aa(
            self.bounds,
            CornerRadii::same(self.style.corner_radius),
            Some(self.style.background),
            stroke,
        );

        let mut text_x = self.bounds.min.x + self.style.padding.x;
        let title_y = self.bounds.min.y + self.style.padding.y;
        if self.show_icon {
            let icon_center = Vec2::new(text_x + 8.0, title_y + self.style.title_font_size * 0.7);
            let badge = Rect::from_center_size(icon_center, Vec2::splat(16.0));
            renderer.draw_rounded_rect_aa(
                badge,
                CornerRadii::same(8.0),
                Some(self.style.accent_color),
                None,
            );
            let glyph = match self.kind {
                AlertKind::Info => "i",
                AlertKind::Success => "✓",
                AlertKind::Warning => "!",
                AlertKind::Error => "×",
            };
            let (dx, dy) = match self.kind {
                AlertKind::Info => (-1.8, -5.8),
                AlertKind::Success => (-4.0, -6.0),
                AlertKind::Warning => (-2.0, -5.8),
                AlertKind::Error => (-3.8, -6.2),
            };
            renderer.draw_text(
                Vec2::new(icon_center.x + dx, icon_center.y + dy),
                glyph,
                Color32::from_rgb(255, 255, 255),
                11.0,
                None,
            );
            text_x += 26.0;
        }

        let max_text_w = (self.bounds.max.x
            - self.style.padding.x
            - if self.closable { 26.0 } else { 0.0 }
            - text_x)
            .max(0.0);
        if max_text_w > 0.0 {
            renderer.draw_text(
                Vec2::new(text_x, title_y),
                &self.title,
                self.style.title_color,
                self.style.title_font_size,
                None,
            );
            if let Some(desc) = self.description.as_deref().filter(|d| !d.is_empty()) {
                renderer.draw_text(
                    Vec2::new(
                        text_x,
                        title_y + self.style.title_font_size * 1.4 + self.style.gap,
                    ),
                    desc,
                    self.style.description_color,
                    self.style.description_font_size,
                    None,
                );
            }
        }

        if let Some(close) = self.close_rect() {
            if self.close_hovered {
                renderer.draw_rounded_rect_aa(
                    close,
                    CornerRadii::same(4.0),
                    Some(multiply_alpha(self.style.accent_color, 0.16)),
                    None,
                );
            }
            let color = if self.close_hovered {
                self.style.close_hover_color
            } else {
                self.style.close_color
            };
            renderer.draw_text(
                Vec2::new(close.min.x + 5.5, close.min.y + 3.0),
                "×",
                color,
                13.0,
                None,
            );
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.open {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let hovered = self
                .close_rect()
                .is_some_and(|rect| rect_contains(rect, pointer.position));
            match pointer.kind {
                PointerEventKind::Move | PointerEventKind::Enter => {
                    if self.close_hovered != hovered {
                        self.close_hovered = hovered;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                PointerEventKind::Leave | PointerEventKind::Cancel => {
                    if self.close_hovered {
                        self.close_hovered = false;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                }
                PointerEventKind::Down if pointer.button == PointerButton::Primary && hovered => {
                    self.open = false;
                    self.close_hovered = false;
                    self.dirty = true;
                    self.layout_dirty = true;
                    ctx.emit_action(UiActionKind::Dismissed);
                    ctx.request_layout();
                    ctx.request_paint();
                    ctx.stop_propagation();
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
            let next = AlertStyle::from_theme(theme, self.kind);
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

impl WidgetSurface for Alert {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let max_w = if input.constraints.max.x.is_finite() {
            Some(input.constraints.max.x)
        } else {
            None
        };
        let size = self.intrinsic_size(max_w);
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
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Alert {
    fn semantics(&self) -> WidgetSemantics {
        let mut sem = WidgetSemantics::with_role(SemanticsRole::Alert).with_label(&self.title);
        sem.description = self.description.clone();
        if self.closable {
            sem.actions.push(SemanticsActionKind::Dismiss);
        }
        sem
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiScene, UiInput};

    #[test]
    fn alert_close_button_dismisses_and_collapses() {
        let mut alert = Alert::with_kind(AlertKind::Warning, "注意");
        alert.set_description(Some("存在未保存的修改".into()));
        alert.set_closable(true);
        let id = alert.id();
        let mut scene = UiScene::new(alert);
        scene.update(Vec2::new(360.0, 120.0), UiInput::default());

        let close_center = scene
            .with_widget(id, |w| {
                let r = w.as_any().downcast_ref::<Alert>().unwrap().close_rect().unwrap();
                (r.min + r.max) * 0.5
            })
            .unwrap();
        let input = UiInput {
            pointer: Some(crate::PointerState {
                position: close_center,
                pressed: true,
                ..Default::default()
            }),
            pointer_pressed: true,
            ..UiInput::default()
        };
        let frame = scene.update(Vec2::new(360.0, 120.0), input);
        assert!(
            frame
                .actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Dismissed)
        );
        scene.with_widget(id, |w| {
            assert!(!w.as_any().downcast_ref::<Alert>().unwrap().is_open());
            assert_eq!(w.visibility(), WidgetVisibility::Collapsed);
        });
    }
}
