//! High level math primitives for vector and surface drawing.
//!
//! This module provides a planning-oriented toolkit that mirrors features
//! commonly found in professional vector graphics libraries.  It offers
//! reusable building blocks for grid generation, analytic shapes, and style
//! descriptions that higher level renderers can consume.

pub mod mesh;
pub mod path;
pub mod shapes;
pub mod style;
pub mod text;

pub use mesh::{Grid, Mesh, ParametricGrid};
pub use path::{Path, PathCommand, Point2, Point3, Size2, Vector2};
pub use shapes::{
    Arc, Circle, CubicBezier, LineSegment, PathShape, QuadraticBezier, Rect, RoundedRect, Shape,
};
pub use style::{Color, FillStyle, LineCap, LineJoin, StrokeStyle, Style};
pub use text::TextSpan;

/// Convenience helpers for creating shapes with styles in a single value.
#[derive(Debug, Clone, PartialEq)]
pub struct StyledShape<S: shapes::Shape> {
    pub shape: S,
    pub style: Style,
}

impl<S: shapes::Shape> StyledShape<S> {
    pub fn new(shape: S, style: Style) -> Self {
        Self { shape, style }
    }

    pub fn to_path(&self) -> Path {
        self.shape.to_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_path_has_commands() {
        let circle = Circle::new(Point2::new(0.0, 0.0), 10.0);
        let path = circle.to_path();
        assert_eq!(
            path.commands.first(),
            Some(&PathCommand::MoveTo(Point2::new(10.0, 0.0)))
        );
    }

    #[test]
    fn grid_generates_lines() {
        let grid = Grid::new(Point2::new(0.0, 0.0), Size2::new(100.0, 100.0), 2, 2);
        let lines = grid.lines();
        assert_eq!(lines.len(), 6);
    }

    #[test]
    fn parametric_grid_sampling() {
        let grid = ParametricGrid::new(1, 1);
        let mesh = grid.sample(|u, v| Point3::new(u, v, 0.0));
        assert_eq!(mesh.positions.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
    }
}
