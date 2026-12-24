//! 独立加载旋转指示器控件（`Spinner`）：跟随主题与 `reduced_motion` 设置。

use std::f32::consts::TAU;

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    visual::multiply_alpha,
    widget::{
        BoundedSemanticsWidget, EventContext, SemanticsRole, UiEvent, UiEventKind, UiEventPhase,
        Widget, WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
    },
};
use crate::{
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// `Spinner` 预设尺寸。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpinnerSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl SpinnerSize {
    pub fn diameter(self) -> f32 {
        match self {
            Self::Small => 16.0,
            Self::Medium => 24.0,
            Self::Large => 36.0,
        }
    }

    pub fn stroke_width(self) -> f32 {
        match self {
            Self::Small => 2.0,
            Self::Medium => 2.5,
            Self::Large => 3.0,
        }
    }
}

/// `Spinner` 样式快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpinnerStyle {
    pub diameter: f32,
    pub stroke_width: f32,
    pub color: Color32,
    pub track_color: Color32,
    pub label_color: Color32,
    pub label_font_size: f32,
    pub gap: f32,
}

impl SpinnerStyle {
    pub fn from_theme(theme: &Theme, size: SpinnerSize) -> Self {
        let p = theme.palette;
        Self {
            diameter: size.diameter(),
            stroke_width: size.stroke_width(),
            color: p.accent,
            track_color: multiply_alpha(p.border, 0.45),
            label_color: p.muted,
            label_font_size: 12.0,
            gap: 8.0,
        }
    }
}

impl Default for SpinnerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default(), SpinnerSize::Medium)
    }
}

/// 独立旋转加载指示器；支持可选说明文案与 `spinning` 开关。
#[derive(Clone, Debug)]
pub struct Spinner {
    id: WidgetId,
    bounds: Rect,
    size: SpinnerSize,
    label: Option<String>,
    spinning: bool,
    angle: f32,
    style: SpinnerStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Spinner {
    pub fn new() -> Self {
        Self::with_size(SpinnerSize::Medium)
    }

    pub fn with_size(size: SpinnerSize) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            size,
            label: None,
            spinning: true,
            angle: 0.0,
            style: SpinnerStyle::from_theme(&Theme::default(), size),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn size(&self) -> SpinnerSize {
        self.size
    }

    pub fn set_size(&mut self, size: SpinnerSize) {
        if self.size != size {
            self.size = size;
            if self.theme_managed {
                self.style = SpinnerStyle::from_theme(&Theme::default(), size);
            } else {
                self.style.diameter = size.diameter();
                self.style.stroke_width = size.stroke_width();
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    pub fn set_label(&mut self, label: Option<String>) {
        if self.label != label {
            self.label = label;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_spinning(&self) -> bool {
        self.spinning
    }

    pub fn set_spinning(&mut self, spinning: bool) {
        if self.spinning != spinning {
            self.spinning = spinning;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &SpinnerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SpinnerStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn intrinsic_size(&self) -> Vec2 {
        let mut width = self.style.diameter;
        let height = self.style.diameter.max(
            self.label
                .as_deref()
                .map_or(0.0, |_| self.style.label_font_size * 1.3),
        );
        if let Some(label) = self.label.as_deref().filter(|l| !l.is_empty()) {
            let text_w: f32 = label
                .chars()
                .map(|ch| if ch.is_ascii() { 0.62 } else { 1.05 })
                .sum::<f32>()
                * self.style.label_font_size;
            width += self.style.gap + text_w;
        }
        Vec2::new(width.ceil(), height.ceil())
    }
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Spinner {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.intrinsic_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.intrinsic_size();
        let next = Rect::from_min_max(
            origin,
            origin + Vec2::new(size.x.min(max_size.x.max(0.0)), size.y.min(max_size.y.max(0.0))),
        );
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let radius = (self.style.diameter - self.style.stroke_width).max(2.0) * 0.5;
        let center = Vec2::new(
            self.bounds.min.x + self.style.diameter * 0.5,
            (self.bounds.min.y + self.bounds.max.y) * 0.5,
        );

        let segments = 28usize;
        let mut track = Vec::with_capacity(segments + 1);
        for idx in 0..=segments {
            let theta = TAU * (idx as f32 / segments as f32);
            track.push(center + Vec2::new(theta.cos(), theta.sin()) * radius);
        }
        renderer.draw_polyline_aa(
            &track,
            StrokeStyle::new(self.style.track_color, self.style.stroke_width),
        );

        let arc_segments = 18usize;
        let sweep = TAU * 0.72;
        let mut arc = Vec::with_capacity(arc_segments + 1);
        for idx in 0..=arc_segments {
            let theta = self.angle + sweep * (idx as f32 / arc_segments as f32);
            arc.push(center + Vec2::new(theta.cos(), theta.sin()) * radius);
        }
        renderer.draw_polyline_aa(
            &arc,
            StrokeStyle::new(self.style.color, self.style.stroke_width),
        );

        if let Some(label) = self.label.as_deref().filter(|l| !l.is_empty()) {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + self.style.diameter + self.style.gap,
                    center.y - self.style.label_font_size * 0.65,
                ),
                label,
                self.style.label_color,
                self.style.label_font_size,
                None,
            );
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.spinning {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind
            && *delta_seconds > 0.0
        {
            let speed = if ctx.motion_theme().reduced_motion {
                TAU * 0.35
            } else {
                TAU * 1.1
            };
            self.angle = (self.angle + speed * (*delta_seconds)).rem_euclid(TAU);
            self.dirty = true;
            ctx.request_paint();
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
            let next = SpinnerStyle::from_theme(theme, self.size);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            needs_frame: self.spinning,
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

impl WidgetSurface for Spinner {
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
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Spinner {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::ProgressIndicator)
            .with_label(self.label.as_deref().unwrap_or("Loading"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiInput, UiScene};

    #[test]
    fn spinner_renders_and_advances_angle_on_frame_tick() {
        let mut spinner = Spinner::with_size(SpinnerSize::Large);
        spinner.set_label(Some("加载中…".into()));
        let id = spinner.id();
        let mut scene = UiScene::new(spinner);
        let first = scene.update(Vec2::new(160.0, 48.0), UiInput::default());
        assert!(!first.mesh.vertices.is_empty());

        let input = UiInput {
            delta_seconds: 0.25,
            ..UiInput::default()
        };
        let _ = scene.update(Vec2::new(160.0, 48.0), input);
        let angle = scene
            .with_widget(id, |w| w.as_any().downcast_ref::<Spinner>().unwrap().angle)
            .unwrap();
        assert!(angle > 0.0, "expected spinner angle to advance");
    }
}
