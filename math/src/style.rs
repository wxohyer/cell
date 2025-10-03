/// Represents an RGBA color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }
}

/// Stroke join behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

/// Stroke cap behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

/// Properties for stroking a path.
#[derive(Debug, Clone, PartialEq)]
pub struct StrokeStyle {
    pub width: f32,
    pub line_join: LineJoin,
    pub line_cap: LineCap,
    pub miter_limit: f32,
    pub dash_pattern: Option<Vec<f32>>,
    pub dash_offset: f32,
}

impl StrokeStyle {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            line_join: LineJoin::Miter,
            line_cap: LineCap::Butt,
            miter_limit: 4.0,
            dash_pattern: None,
            dash_offset: 0.0,
        }
    }
}

/// Properties for filling a path.
#[derive(Debug, Clone, PartialEq)]
pub struct FillStyle {
    pub color: Color,
    pub even_odd: bool,
}

impl FillStyle {
    pub fn new(color: Color) -> Self {
        Self {
            color,
            even_odd: false,
        }
    }
}

/// Complete style definition for a drawable element.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub stroke: Option<StrokeStyle>,
    pub fill: Option<FillStyle>,
}

impl Style {
    pub fn stroke(stroke: StrokeStyle) -> Self {
        Self {
            stroke: Some(stroke),
            fill: None,
        }
    }

    pub fn fill(fill: FillStyle) -> Self {
        Self {
            stroke: None,
            fill: Some(fill),
        }
    }

    pub fn stroke_and_fill(stroke: StrokeStyle, fill: FillStyle) -> Self {
        Self {
            stroke: Some(stroke),
            fill: Some(fill),
        }
    }
}
