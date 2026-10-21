//! Lightweight math, geometry, color, and path utilities, including f64 affine transforms.
//!
//! The crate is organized in layers: [`core`] contains dependency-free numeric
//! primitives, [`geometry`] and [`shape2d`] model geometry, [`algorithm`]
//! operates on those types. Asset formats belong to domain-specific tools.

pub mod algorithm;
pub mod camera_navigation;
pub mod color;
pub mod core;
pub mod geometry;
pub mod path;
pub mod plot;
pub mod shape2d;
pub mod stroke;

pub use color::{
    Color32, HexColorError, Hsva, HsvaGamma, Rgba, gamma_from_linear, gamma_u8_from_linear_f32,
    hsv_from_rgb, linear_f32_from_gamma_u8, linear_f32_from_linear_u8, linear_from_gamma,
    linear_u8_from_linear_f32, rgb_from_hsv,
};
pub use core::{Box2d, Box3d, PanInertia, Point2, Point3, Vec2, Vec3, Vec4};
pub use geometry::{Line2, Line3, Loop, Polygon2d, Polygon3d};
pub use path::{Path, PathBuilder, PathCommand};
pub use shape2d::{Circle, CornerRadii, Ellipse, Rect, RoundedRect};
pub use stroke::{LineCap, Stroke};

pub mod polynomial;
