//! 用于分隔面板区域的细线控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DividerOrientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug)]
pub struct Divider {
    id: WidgetId,
    bounds: Rect,
    style: DividerStyle,
    orientation: DividerOrientation,
    dirty: bool,
    theme_managed: bool,
}

impl Divider {
    pub fn new(orientation: DividerOrientation) -> Self {
        let mut divider = Self::with_style(orientation, DividerStyle::default());
        divider.theme_managed = true;
        divider
    }

    pub fn with_style(orientation: DividerOrientation, style: DividerStyle) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style,
            orientation,
            dirty: true,
            theme_managed: false,
        }
    }

    pub fn orientation(&self) -> DividerOrientation {
        self.orientation
    }

    pub fn set_orientation(&mut self, orientation: DividerOrientation) {
        if self.orientation != orientation {
            self.orientation = orientation;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &DividerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut DividerStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }
}

impl Widget for Divider {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Separator)
    }

    fn preferred_size(&self) -> Vec2 {
        match self.orientation {
            DividerOrientation::Horizontal => Vec2::new(self.style.length, self.style.thickness),
            DividerOrientation::Vertical => Vec2::new(self.style.thickness, self.style.length),
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = match self.orientation {
            DividerOrientation::Horizontal => Vec2::new(
                self.style.length.min(max_size.x),
                self.style.thickness.min(max_size.y),
            ),
            DividerOrientation::Vertical => Vec2::new(
                self.style.thickness.min(max_size.x),
                self.style.length.min(max_size.y),
            ),
        };
        let new_bounds = Rect::from_min_max(origin, origin + size);
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(color) = self.style.color {
            let rect = Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x + self.style.padding.x,
                    self.bounds.min.y + self.style.padding.y,
                ),
                Vec2::new(
                    self.bounds.max.x - self.style.padding.x,
                    self.bounds.max.y - self.style.padding.y,
                ),
            );
            renderer.draw_rect(rect, Some(color), None);
        }
        if let Some(border) = self.style.border_color {
            renderer.draw_rect(
                self.bounds,
                None,
                Some(StrokeStyle::new(border, self.style.border_width)),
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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = DividerStyle::from_theme(theme);
            self.dirty = true;
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DividerStyle {
    pub thickness: f32,
    pub length: f32,
    pub color: Option<Color32>,
    pub padding: Vec2,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for DividerStyle {
    fn default() -> Self {
        Self {
            thickness: 1.0,
            length: 120.0,
            color: Some(Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
            padding: Vec2::new(0.0, 0.0),
            border_color: None,
            border_width: 1.0,
        }
    }
}

impl DividerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            thickness: 1.0,
            length: 120.0,
            color: Some(theme.palette.border),
            padding: Vec2::ZERO,
            border_color: None,
            border_width: 1.0,
        }
    }
}
