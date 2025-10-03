use crate::path::{Path, PathCommand, Point2, Size2, Vector2};

/// Trait implemented by shapes that can produce vector paths.
pub trait Shape {
    fn to_path(&self) -> Path;
}

/// Axis aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub origin: Point2,
    pub size: Size2,
}

impl Rect {
    pub fn new(origin: Point2, size: Size2) -> Self {
        Self { origin, size }
    }
}

impl Shape for Rect {
    fn to_path(&self) -> Path {
        let Point2 { x, y } = self.origin;
        let Size2 { width, height } = self.size;
        Path::new()
            .move_to(Point2::new(x, y))
            .line_to(Point2::new(x + width, y))
            .line_to(Point2::new(x + width, y + height))
            .line_to(Point2::new(x, y + height))
            .close()
    }
}

/// Rectangle with independent corner radii.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundedRect {
    pub origin: Point2,
    pub size: Size2,
    pub radii: [Vector2; 4],
}

impl RoundedRect {
    pub fn new(origin: Point2, size: Size2, radii: [Vector2; 4]) -> Self {
        Self {
            origin,
            size,
            radii,
        }
    }
}

impl Shape for RoundedRect {
    fn to_path(&self) -> Path {
        let Point2 { x, y } = self.origin;
        let Size2 { width, height } = self.size;
        let [r0, r1, r2, r3] = self.radii;

        let mut path = Path::new();
        path = path.move_to(Point2::new(x + r0.x, y));
        path = path.line_to(Point2::new(x + width - r1.x, y));
        path = path.arc_to(r1, 0.0, false, true, Point2::new(x + width, y + r1.y));
        path = path.line_to(Point2::new(x + width, y + height - r2.y));
        path = path.arc_to(
            r2,
            0.0,
            false,
            true,
            Point2::new(x + width - r2.x, y + height),
        );
        path = path.line_to(Point2::new(x + r3.x, y + height));
        path = path.arc_to(r3, 0.0, false, true, Point2::new(x, y + height - r3.y));
        path = path.line_to(Point2::new(x, y + r0.y));
        path = path.arc_to(r0, 0.0, false, true, Point2::new(x + r0.x, y));
        path.close()
    }
}

/// Circle shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub center: Point2,
    pub radius: f32,
}

impl Circle {
    pub fn new(center: Point2, radius: f32) -> Self {
        Self { center, radius }
    }
}

impl Shape for Circle {
    fn to_path(&self) -> Path {
        Path::circle(self.center, self.radius)
    }
}

/// Ellipse shape with optional rotation (radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    pub center: Point2,
    pub radius: Vector2,
    pub rotation: f32,
}

impl Ellipse {
    pub fn new(center: Point2, radius: Vector2, rotation: f32) -> Self {
        Self {
            center,
            radius,
            rotation,
        }
    }
}

impl Shape for Ellipse {
    fn to_path(&self) -> Path {
        Path::ellipse(self.center, self.radius, self.rotation)
    }
}

/// Circular arc defined by angles in radians.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    pub center: Point2,
    pub radius: Vector2,
    pub start_angle: f32,
    pub sweep_angle: f32,
}

impl Arc {
    pub fn new(center: Point2, radius: Vector2, start_angle: f32, sweep_angle: f32) -> Self {
        Self {
            center,
            radius,
            start_angle,
            sweep_angle,
        }
    }
}

impl Shape for Arc {
    fn to_path(&self) -> Path {
        let start = Point2::new(
            self.center.x + self.radius.x * self.start_angle.cos(),
            self.center.y + self.radius.y * self.start_angle.sin(),
        );
        Path::new().move_to(start).arc_to(
            self.radius,
            0.0,
            self.sweep_angle.abs() > std::f32::consts::PI,
            self.sweep_angle >= 0.0,
            Point2::new(
                self.center.x + self.radius.x * (self.start_angle + self.sweep_angle).cos(),
                self.center.y + self.radius.y * (self.start_angle + self.sweep_angle).sin(),
            ),
        )
    }
}

/// Straight line segment between two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSegment {
    pub from: Point2,
    pub to: Point2,
}

impl LineSegment {
    pub fn new(from: Point2, to: Point2) -> Self {
        Self { from, to }
    }
}

impl Shape for LineSegment {
    fn to_path(&self) -> Path {
        Path::new().move_to(self.from).line_to(self.to)
    }
}

/// Quadratic bezier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuadraticBezier {
    pub from: Point2,
    pub control: Point2,
    pub to: Point2,
}

impl QuadraticBezier {
    pub fn new(from: Point2, control: Point2, to: Point2) -> Self {
        Self { from, control, to }
    }
}

impl Shape for QuadraticBezier {
    fn to_path(&self) -> Path {
        Path::new()
            .move_to(self.from)
            .quadratic_to(self.control, self.to)
    }
}

/// Cubic bezier curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    pub from: Point2,
    pub control1: Point2,
    pub control2: Point2,
    pub to: Point2,
}

impl CubicBezier {
    pub fn new(from: Point2, control1: Point2, control2: Point2, to: Point2) -> Self {
        Self {
            from,
            control1,
            control2,
            to,
        }
    }
}

impl Shape for CubicBezier {
    fn to_path(&self) -> Path {
        Path::new()
            .move_to(self.from)
            .cubic_to(self.control1, self.control2, self.to)
    }
}

/// Path builder from explicit commands, preserving them as-is.
#[derive(Debug, Clone, PartialEq)]
pub struct PathShape {
    pub commands: Vec<PathCommand>,
}

impl PathShape {
    pub fn new(commands: Vec<PathCommand>) -> Self {
        Self { commands }
    }
}

impl Shape for PathShape {
    fn to_path(&self) -> Path {
        let mut path = Path::new();
        path.extend(self.commands.clone());
        path
    }
}
