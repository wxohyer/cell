//! 曲线相关的数据结构与算法。

mod bezier;
mod bspline;
mod catmull_rom;
mod line2;
mod line3;
mod r#loop;
mod polygon2d;
mod polygon3d;
mod traits;

pub use bezier::{Bezier2D, Bezier3D, BezierCurve};
pub use bspline::{BSpline2D, BSpline3D, BSplineCurve};
pub use catmull_rom::{CatmullRom2D, CatmullRom3D, CatmullRomSpline};
pub use line2::Line2;
pub use line3::Line3;
pub use r#loop::Loop;
pub use polygon2d::Polygon2d;
pub use polygon3d::Polygon3d;
pub use traits::{Curve, CurvePoint, CurveVector};

mod rational_f64;
pub use rational_f64::*;
