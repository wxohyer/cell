//! 进度条控件，用于显示一个范围值的完成比例。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics, estimate_text_size};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 简单进度条控件，仅负责展示当前进度
#[derive(Clone, Debug)]
pub struct ProgressBar {
    id: WidgetId,
    value: f32,
    min: f32,
    max: f32,
    style: ProgressBarStyle,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
    theme_managed: bool,
    declarative_managed: bool,
}

impl ProgressBar {
    pub fn new(min: f32, max: f32) -> Self {
        let mut progress = Self::with_style(min, max, ProgressBarStyle::default());
        progress.theme_managed = true;
        progress
    }

    pub fn with_style(min: f32, max: f32, style: ProgressBarStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            value: min,
            min,
            max,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
            theme_managed: false,
            declarative_managed: false,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    /// Normalize a host value using the same constraints as set_value, without mutation.
    pub fn normalize_value(&self, value: f32) -> f32 {
        value.clamp(self.min, self.max)
    }

    pub fn set_value(&mut self, value: f32) {
        let clamped = self.normalize_value(value);
        if (self.value - clamped).abs() > f32::EPSILON {
            self.value = clamped;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn range(&self) -> (f32, f32) {
        (self.min, self.max)
    }

    pub fn set_range(&mut self, min: f32, max: f32) {
        let new_min = min;
        let new_max = max.max(min + f32::EPSILON);
        if (self.min - new_min).abs() > f32::EPSILON || (self.max - new_max).abs() > f32::EPSILON {
            self.min = new_min;
            self.max = new_max;
            let clamped = self.value.clamp(self.min, self.max);
            if (self.value - clamped).abs() > f32::EPSILON {
                self.value = clamped;
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &ProgressBarStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut ProgressBarStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn progress(&self) -> f32 {
        if self.max <= self.min {
            0.0
        } else {
            ((self.value - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
        }
    }
}

impl Widget for ProgressBar {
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

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ProgressIndicator,
            value: Some(format!("{:.0}%", self.progress() * 100.0)),
            ..WidgetSemantics::default()
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.preferred_size().x.min(max_size.x),
            self.preferred_size().y.min(max_size.y),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let style = self.style;
        let stroke = style
            .border_color
            .map(|color| StrokeStyle::new(color, style.border_width));
        renderer.draw_rect(self.bounds, Some(style.background), stroke);

        let progress = self.progress();
        if progress > 0.0 {
            let fill_width = self.bounds.width() * progress;
            let fill_rect = Rect::from_min_max(
                self.bounds.min,
                Vec2::new(self.bounds.min.x + fill_width, self.bounds.max.y),
            );
            renderer.draw_rect(fill_rect, Some(style.fill_color), None);
        }

        if style.show_value {
            let percentage = format!("{:.0}%", progress * 100.0);
            let text_size = estimate_text_size(&percentage, style.font_size);
            let text_origin = Vec2::new(
                self.bounds.min.x + (self.bounds.width() - text_size.x) * 0.5,
                self.bounds.min.y + (self.bounds.height() - text_size.y) * 0.5,
            );
            renderer.draw_text(
                text_origin,
                &percentage,
                style.text_color,
                style.font_size,
                None,
            );
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ProgressBarStyle::from_theme(theme));
        }
    }
}

/// 进度条控件的外观配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressBarStyle {
    pub background: Color32,
    pub fill_color: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub text_color: Color32,
    pub font_size: f32,
    pub preferred_size: Vec2,
    pub show_value: bool,
}

impl Default for ProgressBarStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(64, 64, 72),
            fill_color: Color32::from_rgb(80, 160, 250),
            border_color: Some(Color32::from_rgb(100, 100, 110)),
            border_width: 1.0,
            text_color: Color32::white(),
            font_size: 16.0,
            preferred_size: Vec2::new(200.0, 20.0),
            show_value: true,
        }
    }
}

impl ProgressBarStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: theme.palette.field,
            fill_color: theme.palette.accent,
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            text_color: theme.palette.text,
            font_size: 16.0,
            preferred_size: Vec2::new(200.0, 20.0),
            show_value: true,
        }
    }
}

impl ProgressBar {
    fn apply_resolved_style(&mut self, style: ProgressBarStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: ProgressBarStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ProgressBarStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.preferred_size == other.preferred_size
            && self.show_value == other.show_value
    }
}

impl ProgressBar {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation() {
        let mut progress = ProgressBar::new(-2., 10.);
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = progress.value();
            let normalized = progress.normalize_value(requested);
            assert_eq!(progress.value(), before);
            progress.set_value(requested);
            assert_eq!(progress.value(), normalized);
        }
    }
}
