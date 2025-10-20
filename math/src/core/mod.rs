//! Core math primitives shared across the project.

mod box2d;
mod box3d;
mod euler;
mod mat3;
mod mat4;
mod plane;
mod point2;
mod point3;
mod quaternion;
mod ray3;
mod consts;
mod util;
mod size;
mod transform;
mod vec2;
mod vec3;
mod vec4;

pub use box2d::Box2d;
pub use box3d::Box3d;
pub use euler::{Euler, RotationOrder};
pub use mat3::Mat3;
pub use mat4::Mat4;
pub use plane::Plane;
pub use point2::Point2;
pub use point3::Point3;
pub use quaternion::Quat;
pub use ray3::Ray3;
pub use consts::*;
pub use util::*;
pub use size::Size;
pub use transform::Transform3;
pub use vec2::Vec2;
pub use vec3::Vec3;
pub use vec4::Vec4;

pub use crate::geometry::curve::{Loop, Polygon2d, Polygon3d};
