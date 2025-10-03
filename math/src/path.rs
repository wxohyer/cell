use std::f32::consts::PI;

/// Represents a 2D position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point2 {
    pub x: f32,
    pub y: f32,
}

impl Point2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Represents a 2D size (width x height).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size2 {
    pub width: f32,
    pub height: f32,
}

impl Size2 {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// Represents a 3D position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Point3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

/// Basic vector utilities for 2D.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vector2 {
    pub x: f32,
    pub y: f32,
}

impl Vector2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Commands used to describe a drawable path.
#[derive(Debug, Clone, PartialEq)]
pub enum PathCommand {
    MoveTo(Point2),
    LineTo(Point2),
    QuadraticTo {
        control: Point2,
        to: Point2,
    },
    CubicTo {
        control1: Point2,
        control2: Point2,
        to: Point2,
    },
    ArcTo {
        radius: Vector2,
        x_axis_rotation: f32,
        large_arc: bool,
        sweep: bool,
        to: Point2,
    },
    Close,
}

/// A path is a list of commands that can be stroked or filled.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub commands: Vec<PathCommand>,
}

impl Path {
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
        }
    }

    pub fn move_to(mut self, to: Point2) -> Self {
        self.commands.push(PathCommand::MoveTo(to));
        self
    }

    pub fn line_to(mut self, to: Point2) -> Self {
        self.commands.push(PathCommand::LineTo(to));
        self
    }

    pub fn quadratic_to(mut self, control: Point2, to: Point2) -> Self {
        self.commands.push(PathCommand::QuadraticTo { control, to });
        self
    }

    pub fn cubic_to(mut self, control1: Point2, control2: Point2, to: Point2) -> Self {
        self.commands.push(PathCommand::CubicTo {
            control1,
            control2,
            to,
        });
        self
    }

    pub fn arc_to(
        mut self,
        radius: Vector2,
        x_axis_rotation: f32,
        large_arc: bool,
        sweep: bool,
        to: Point2,
    ) -> Self {
        self.commands.push(PathCommand::ArcTo {
            radius,
            x_axis_rotation,
            large_arc,
            sweep,
            to,
        });
        self
    }

    pub fn close(mut self) -> Self {
        self.commands.push(PathCommand::Close);
        self
    }

    pub fn extend<I>(&mut self, commands: I)
    where
        I: IntoIterator<Item = PathCommand>,
    {
        self.commands.extend(commands);
    }

    /// Helper for approximating a circle/ellipse using four cubic bezier curves.
    pub fn circle(center: Point2, radius: f32) -> Self {
        Self::ellipse(center, Vector2::new(radius, radius), 0.0)
    }

    /// Helper for approximating an ellipse using cubic bezier curves.
    pub fn ellipse(center: Point2, radius: Vector2, rotation: f32) -> Self {
        let mut path = Self::new();
        let kappa = 4.0 * (PI / 8.0).tan() / 3.0;

        let (sin_r, cos_r) = rotation.sin_cos();
        let transform = |dx: f32, dy: f32| -> Point2 {
            let x = dx * radius.x;
            let y = dy * radius.y;
            Point2 {
                x: center.x + x * cos_r - y * sin_r,
                y: center.y + x * sin_r + y * cos_r,
            }
        };

        let points = [
            transform(1.0, 0.0),
            transform(0.0, 1.0),
            transform(-1.0, 0.0),
            transform(0.0, -1.0),
        ];

        path = path.move_to(points[0]);

        let controls = [
            (transform(1.0, kappa), transform(kappa, 1.0), points[1]),
            (transform(-kappa, 1.0), transform(-1.0, kappa), points[2]),
            (transform(-1.0, -kappa), transform(-kappa, -1.0), points[3]),
            (transform(kappa, -1.0), transform(1.0, -kappa), points[0]),
        ];

        for (c1, c2, to) in controls {
            path = path.cubic_to(c1, c2, to);
        }

        path.close()
    }
}
