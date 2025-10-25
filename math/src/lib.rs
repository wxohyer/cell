pub mod algorithm;
pub mod color;
pub mod core;
pub mod geometry;
pub mod io;
pub mod mesh3d;
pub mod path;
pub mod shape2d;
pub mod stroke;
pub mod uimesh;

pub use color::{
    Color32, HexColorError, Hsva, HsvaGamma, Rgba, gamma_from_linear, gamma_u8_from_linear_f32,
    hsv_from_rgb, linear_f32_from_gamma_u8, linear_f32_from_linear_u8, linear_from_gamma,
    linear_u8_from_linear_f32, rgb_from_hsv,
};
pub use core::{Box2d, Box3d, Loop, Point2, Point3, Polygon2d, Polygon3d, Vec2, Vec3, Vec4};
pub use geometry::{Line2, Line3};
pub use io::svg_icon::{SvgIcon, SvgIconError};
pub use mesh3d::{Material, Mesh3d, SubMesh, Texture, Vertex3d};
pub use path::{Path, PathBuilder, PathCommand};
pub use shape2d::{Circle, CornerRadii, Ellipse, Rect, RoundedRect};
pub use stroke::{LineCap, Stroke};
pub use uimesh::{
    GlyphQuad, SvgIconOptions, UiMesh, UiMeshBuilder, UiPrimitiveKind, UiPrimitiveRange, Vertex,
};
