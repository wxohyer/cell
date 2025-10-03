use crate::path::{Point2, Size2};
use crate::style::Style;

/// Represents a block of styled text to be laid out by a renderer.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSpan {
    pub content: String,
    pub position: Point2,
    pub bounds: Option<Size2>,
    pub style: Style,
}

impl TextSpan {
    pub fn new(content: impl Into<String>, position: Point2, style: Style) -> Self {
        Self {
            content: content.into(),
            position,
            bounds: None,
            style,
        }
    }

    pub fn with_bounds(mut self, bounds: Size2) -> Self {
        self.bounds = Some(bounds);
        self
    }
}
