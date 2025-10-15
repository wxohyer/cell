//! 颜色工具集，提供 [`Color32`]、[`Rgba`]、[`Hsva`] 等类型以及方便的编译期宏，帮助在编辑器中快捷地书写颜色值。
//!
//! ## 快速上手
//! - 使用 [`Color32`] 在运行时或常量上下文中表示 32 位 RGBA 颜色，或通过 [`Rgba`] 在
//!   0-1 线性空间中执行高级颜色运算。
//! - 借助 [`Hsva`] 与 [`HsvaGamma`] 以更贴合人类直觉的方式调整颜色，并在需要时转换回
//!   [`Color32`]。
//! - 通过 [`crate::color_hex!`], [`crate::color_rgb!`] 和 [`crate::color_rgba!`] 宏，在代码中直接写出
//!   VS Code 等编辑器可以识别的颜色字面量，并在编译期得到类型安全的颜色值。
//! - 借助 [`HexColorError`] 了解并处理十六进制颜色解析失败的原因。

pub mod color32;
pub mod hsva;
pub mod hsva_gamma;
pub mod macros;
pub mod rgba;

pub use color32::{Color32, HexColorError};
pub use hsva::{Hsva, hsv_from_rgb, rgb_from_hsv};
pub use hsva_gamma::HsvaGamma;
pub use rgba::{
    Rgba, gamma_from_linear, gamma_u8_from_linear_f32, linear_f32_from_gamma_u8,
    linear_f32_from_linear_u8, linear_from_gamma, linear_u8_from_linear_f32,
};
