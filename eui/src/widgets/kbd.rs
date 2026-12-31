//! 键盘按键徽标控件（`Kbd`）：以带轻微键帽底边的视觉形态展示快捷键（如 `⌘` `⇧` `K`）。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::visual::{lerp_color, multiply_alpha};
use super::widget::{
    BoundedSemanticsWidget, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
    WidgetSemantics, WidgetSurface, estimate_text_size,
};
use crate::{
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `Kbd` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KbdStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub bottom_edge_color: Color32,
    pub text_color: Color32,
    pub separator_color: Color32,
    pub font_size: f32,
    pub key_padding_x: f32,
    pub key_min_width: f32,
    pub key_height: f32,
    pub gap: f32,
    pub corner_radius: f32,
}

impl KbdStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        let is_dark = p.canvas.r() < 128;
        let bg = if is_dark {
            lerp_color(p.elevated, Color32::white(), 0.05)
        } else {
            Color32::from_rgb(248, 250, 252)
        };
        let edge = if is_dark {
            multiply_alpha(Color32::black(), 0.55)
        } else {
            lerp_color(p.border, Color32::black(), 0.16)
        };
        Self {
            background: bg,
            border_color: p.border,
            bottom_edge_color: edge,
            text_color: p.text,
            separator_color: p.muted,
            font_size: 11.5,
            key_padding_x: 6.0,
            key_min_width: 22.0,
            key_height: 22.0,
            gap: 4.0,
            corner_radius: 4.0,
        }
    }

    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.key_padding_x == other.key_padding_x
            && self.key_min_width == other.key_min_width
            && self.key_height == other.key_height
            && self.gap == other.gap
    }
}

impl Default for KbdStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 快捷键键帽徽标控件。
pub struct Kbd {
    id: WidgetId,
    keys: Vec<String>,
    show_plus: bool,
    style: KbdStyle,
    theme_managed: bool,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl Kbd {
    pub fn new<I, S>(keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            id: Uuid::new_v4(),
            keys: keys.into_iter().map(Into::into).collect(),
            show_plus: false,
            style: KbdStyle::default(),
            theme_managed: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn single(key: impl Into<String>) -> Self {
        Self::new([key])
    }

    pub fn with_plus(mut self, show_plus: bool) -> Self {
        self.show_plus = show_plus;
        self.layout_dirty = true;
        self.dirty = true;
        self
    }

    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    pub fn set_keys(&mut self, keys: Vec<String>) {
        if self.keys != keys {
            self.keys = keys;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &KbdStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut KbdStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn key_width(&self, label: &str) -> f32 {
        (estimate_text_size(label, self.style.font_size).x + self.style.key_padding_x * 2.0)
            .max(self.style.key_min_width)
    }

    fn plus_width(&self) -> f32 {
        if self.show_plus {
            estimate_text_size("+", self.style.font_size).x + self.style.gap * 1.5
        } else {
            self.style.gap
        }
    }
}

/// 在任意控件内部复用单枚键帽绘制（供 `KeyBindingEditor` / `CommandPalette` 共享）。
pub(crate) fn draw_keycap(renderer: &mut Renderer, rect: Rect, label: &str, style: &KbdStyle) {
    let radii = CornerRadii::same(style.corner_radius);
    // 底层轻微键帽厚度阴影
    let edge_rect = Rect::from_min_max(
        Vec2::new(rect.min.x, rect.min.y + 1.5),
        Vec2::new(rect.max.x, rect.max.y + 1.5),
    );
    renderer.draw_rounded_rect_aa(edge_rect, radii, Some(style.bottom_edge_color), None);
    renderer.draw_rounded_rect_aa(
        rect,
        radii,
        Some(style.background),
        Some(StrokeStyle::new(style.border_color, 1.0)),
    );
    let mut layout = renderer.layout_text(label, style.font_size, Vec2::ZERO, None);
    let cx = (rect.min.x + rect.max.x) * 0.5;
    let cy = (rect.min.y + rect.max.y) * 0.5;
    let dx = cx - (layout.bounds.min.x + layout.bounds.max.x) * 0.5;
    layout.origin.x += dx;
    layout.bounds.min.x += dx;
    layout.bounds.max.x += dx;
    for g in &mut layout.glyphs {
        g.rect.min.x += dx;
        g.rect.max.x += dx;
    }
    super::text_helpers::center_text_layout_vertically(&mut layout, cy);
    let _ = renderer.draw_text_layout(&layout, style.text_color);
}

impl Widget for Kbd {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.keys.is_empty() {
            return Vec2::ZERO;
        }
        let keys_w: f32 = self.keys.iter().map(|k| self.key_width(k)).sum();
        let gaps_w = self.keys.len().saturating_sub(1) as f32 * self.plus_width();
        Vec2::new(keys_w + gaps_w, self.style.key_height + 2.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = pref.x.min(if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        });
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 || self.keys.is_empty() {
            return;
        }
        let mut x = self.bounds.min.x;
        let y = self.bounds.min.y + ((self.bounds.height() - self.style.key_height) * 0.5).max(0.0);
        for (idx, key) in self.keys.iter().enumerate() {
            if idx > 0 {
                let sep_w = self.plus_width();
                if self.show_plus {
                    let mut layout =
                        renderer.layout_text("+", self.style.font_size, Vec2::ZERO, None);
                    let cx = x + sep_w * 0.5;
                    let cy = y + self.style.key_height * 0.5;
                    let dx = cx - (layout.bounds.min.x + layout.bounds.max.x) * 0.5;
                    layout.origin.x += dx;
                    layout.bounds.min.x += dx;
                    layout.bounds.max.x += dx;
                    for g in &mut layout.glyphs {
                        g.rect.min.x += dx;
                        g.rect.max.x += dx;
                    }
                    super::text_helpers::center_text_layout_vertically(&mut layout, cy);
                    let _ = renderer.draw_text_layout(&layout, self.style.separator_color);
                }
                x += sep_w;
            }
            let kw = self.key_width(key);
            let rect = Rect::from_min_max(
                Vec2::new(x, y),
                Vec2::new(x + kw, y + self.style.key_height),
            );
            draw_keycap(renderer, rect, key, &self.style);
            x += kw;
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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = KbdStyle::from_theme(theme);
            if self.style != next {
                self.layout_dirty |= !self.style.same_layout(&next);
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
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

impl WidgetSurface for Kbd {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            pref.x.min(if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            }),
            pref.y.min(if input.constraints.max.y.is_finite() {
                input.constraints.max.y.max(0.0)
            } else {
                pref.y
            }),
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect || self.layout_dirty {
            self.bounds = rect;
            self.layout_dirty = false;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Kbd {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Text,
            label: Some(self.keys.join("+")),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Text,
            label: Some(budget.copy_text(&self.keys.join("+"))?),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiScene;

    #[test]
    fn kbd_renders_and_handles_zero_size() {
        let kbd = Kbd::new(["⌘", "⇧", "K"]).with_plus(true);
        assert!(kbd.preferred_size().x > 40.0);
        let mut scene = UiScene::new(kbd);
        let mesh = scene.render(Vec2::new(200.0, 40.0));
        assert!(!mesh.vertices.is_empty());
        assert!(scene.render(Vec2::ZERO).vertices.is_empty());
    }
}
