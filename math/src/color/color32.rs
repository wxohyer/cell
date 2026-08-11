use std::{char, fmt, string::String};

use super::rgba::{
    Rgba, gamma_u8_from_linear_f32, linear_f32_from_gamma_u8, linear_f32_from_linear_u8,
    linear_u8_from_linear_f32,
};

/// 表示一个 32 位 RGBA 颜色值，按 A-R-G-B 顺序存储在 `u32` 中。
///
/// ## 数据布局
/// 内部使用 `0xAARRGGBB` 布局存储到单个 `u32` 字中，便于与图形 API 交互，
/// 同时保持对单独通道的快速访问。
///
/// ## 构建方式
/// - [`Color32::from_rgba_unmultiplied`] 和 [`Color32::from_rgb`] 用于从通道值创建颜色。
/// - [`Color32::from_hex_str`] / [`Color32::from_hex_literal`] 接受十六进制字符串或常量字面量，
///   支持 `#RGB`、`#RGBA`、`#RRGGBB` 与 `#RRGGBBAA` 等写法。
/// - [`Color32::from_argb`] 可直接从 `0xAARRGGBB` 数值构建颜色，适用于 shader 常量等场景。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color32(
    /// 原始的 32 位颜色数据，依次为 alpha、red、green、blue 通道。
    pub u32,
);

impl Color32 {
    /// 使用未预乘的 RGBA 通道构建颜色。
    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    /// 使用 `0xAARRGGBB` 布局的整数构建颜色。
    ///
    /// 该方法与许多渲染 API 的颜色常量布局一致，可用于从运行时配置或外部资源中
    /// 快速载入颜色值。
    ///
    /// # Examples
    ///
    /// ```
    /// use math::color::Color32;
    ///
    /// let brand = Color32::from_argb(0xFF112233);
    /// assert_eq!(brand.r(), 0x11);
    /// ```
    pub const fn from_argb(argb: u32) -> Self {
        Self(argb)
    }

    /// 使用 RGB 通道构建不透明颜色。
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self::from_rgba_unmultiplied(r, g, b, 255)
    }

    /// 使用预乘的 RGBA 通道构建颜色。
    ///
    /// 传入的通道位于 gamma 空间，alpha 通道仍使用 `0-255` 范围。
    #[inline]
    pub fn from_rgba_premultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        let rgba = Rgba::from([
            linear_f32_from_gamma_u8(r),
            linear_f32_from_gamma_u8(g),
            linear_f32_from_gamma_u8(b),
            linear_f32_from_linear_u8(a),
        ]);
        Self::from(rgba)
    }

    /// 从十六进制字符串创建颜色。支持 `#rgb`、`#rgba`、`#rrggbb`、`#rrggbbaa` 以及不带 `#` 的写法。
    ///
    /// 调用者可以在运行时使用该方法，并结合 [`HexColorError`] 处理错误。
    ///
    /// # Examples
    ///
    /// ```
    /// use math::color::{Color32, HexColorError};
    ///
    /// fn try_parse(hex: &str) -> Result<[u8; 4], HexColorError> {
    ///     Ok(Color32::from_hex_str(hex)?.to_rgba())
    /// }
    ///
    /// assert_eq!(try_parse("#09f")?, [0x00, 0x99, 0xFF, 0xFF]);
    /// # Ok::<_, HexColorError>(())
    /// ```
    pub fn from_hex_str(hex: &str) -> Result<Self, HexColorError> {
        let rgba = parse_hex_color(hex.as_bytes())?;
        Ok(Self::from_rgba_unmultiplied(
            rgba[0], rgba[1], rgba[2], rgba[3],
        ))
    }

    /// 与 [`Self::from_hex_str`] 相同，但可在常量上下文中使用。
    ///
    /// # Examples
    ///
    /// ```
    /// use math::color::Color32;
    ///
    /// const SKY: Color32 = match Color32::from_hex_literal("#87CEEB") {
    ///     Ok(color) => color,
    ///     Err(_) => panic!("invalid color literal"),
    /// };
    /// assert_eq!(SKY.to_rgba(), [0x87, 0xCE, 0xEB, 0xFF]);
    /// ```
    pub const fn from_hex_literal(hex: &str) -> Result<Self, HexColorError> {
        match parse_hex_color(hex.as_bytes()) {
            Ok(rgba) => Ok(Self::from_rgba_unmultiplied(
                rgba[0], rgba[1], rgba[2], rgba[3],
            )),
            Err(err) => Err(err),
        }
    }

    /// 返回透明颜色。
    pub const fn transparent() -> Self {
        Self::from_rgba_unmultiplied(0, 0, 0, 0)
    }

    /// 返回纯白色。
    pub const fn white() -> Self {
        Self::from_rgb(255, 255, 255)
    }

    /// 返回纯黑色。
    pub const fn black() -> Self {
        Self::from_rgb(0, 0, 0)
    }

    /// 返回红色通道的值。
    pub const fn r(self) -> u8 {
        ((self.0 >> 16) & 0xff) as u8
    }

    /// 返回绿色通道的值。
    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xff) as u8
    }

    /// 返回蓝色通道的值。
    pub const fn b(self) -> u8 {
        (self.0 & 0xff) as u8
    }

    /// 返回 alpha 通道的值。
    pub const fn a(self) -> u8 {
        ((self.0 >> 24) & 0xff) as u8
    }

    /// 使用新的 alpha 通道返回颜色。
    pub const fn with_alpha(self, alpha: u8) -> Self {
        let rgb = self.0 & 0x00ff_ffff;
        Self(((alpha as u32) << 24) | rgb)
    }

    /// 将颜色转换为 `[r, g, b, a]` 数组。
    pub const fn to_rgba(self) -> [u8; 4] {
        [self.r(), self.g(), self.b(), self.a()]
    }

    /// 以预乘形式返回颜色的 sRGBA 通道。
    #[inline]
    pub fn to_rgba_premultiplied(self) -> [u8; 4] {
        let rgba = Rgba::from(self);
        let [r, g, b, a] = rgba.to_array();
        [
            gamma_u8_from_linear_f32(r),
            gamma_u8_from_linear_f32(g),
            gamma_u8_from_linear_f32(b),
            linear_u8_from_linear_f32(a.abs()),
        ]
    }

    /// 以 `0xAARRGGBB` 布局返回颜色的原始数值。
    pub const fn to_argb(self) -> u32 {
        self.0
    }

    /// 以 `#RRGGBB` 格式返回颜色的十六进制字符串表示。
    ///
    /// 结果总是使用大写字母，便于复制粘贴到支持十六进制颜色的编辑器中。
    pub fn to_hex_rgb(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r(), self.g(), self.b())
    }

    /// 以 `#RRGGBBAA` 格式返回颜色的十六进制字符串表示。
    ///
    /// 当需要序列化透明度信息时（例如导出到 UI 描述文件），该方法可以提供直观的颜色展示。
    pub fn to_hex_rgba(self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            self.r(),
            self.g(),
            self.b(),
            self.a()
        )
    }
}

impl From<[u8; 4]> for Color32 {
    fn from(rgba: [u8; 4]) -> Self {
        Self::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
    }
}

impl From<Color32> for [u8; 4] {
    fn from(color: Color32) -> Self {
        color.to_rgba()
    }
}

impl From<u32> for Color32 {
    fn from(value: u32) -> Self {
        Self::from_argb(value)
    }
}

impl From<Color32> for u32 {
    fn from(color: Color32) -> Self {
        color.to_argb()
    }
}

impl From<Rgba> for Color32 {
    fn from(rgba: Rgba) -> Self {
        let [r, g, b, a] = rgba.to_srgba_unmultiplied();
        Self::from_rgba_unmultiplied(r, g, b, a)
    }
}

/// 表示解析十六进制颜色字符串失败的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HexColorError {
    /// 字符串为空或仅包含 `#` 前缀。
    Empty,
    /// 字符串长度不是 3、4、6 或 8。
    InvalidLength { len: usize },
    /// 包含非法的十六进制字符。
    InvalidDigit { index: usize, byte: u8 },
}

impl HexColorError {
    /// 构建一个表示十六进制字符非法的错误。
    const fn invalid_digit(index: usize, byte: u8) -> Self {
        Self::InvalidDigit { index, byte }
    }
}

impl fmt::Display for HexColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HexColorError::Empty => f.write_str("hex color string is empty"),
            HexColorError::InvalidLength { len } => {
                write!(f, "unsupported hex color length: {}", len)
            }
            HexColorError::InvalidDigit { index, byte } => {
                let ch = char_from_byte(*byte);
                write!(f, "invalid hex digit '{}' at position {}", ch, index)
            }
        }
    }
}

impl std::error::Error for HexColorError {}

const fn parse_hex_color(hex: &[u8]) -> Result<[u8; 4], HexColorError> {
    if hex.is_empty() {
        return Err(HexColorError::Empty);
    }

    let mut start = 0usize;
    if hex[start] == b'#' {
        start += 1;
        if start >= hex.len() {
            return Err(HexColorError::Empty);
        }
    }

    let len = hex.len() - start;
    match len {
        3 | 4 => parse_shorthand(hex, start, len),
        6 | 8 => parse_full(hex, start, len),
        _ => Err(HexColorError::InvalidLength { len }),
    }
}

const fn parse_shorthand(hex: &[u8], start: usize, len: usize) -> Result<[u8; 4], HexColorError> {
    let mut rgba = [0u8, 0u8, 0u8, 255u8];
    let mut i = 0usize;
    while i < len {
        let byte = hex[start + i];
        let value = hex_digit(byte);
        if value > 0x0f {
            return Err(HexColorError::invalid_digit(start + i, byte));
        }
        rgba[i] = (value << 4) | value;
        i += 1;
    }
    Ok(rgba)
}

const fn parse_full(hex: &[u8], start: usize, len: usize) -> Result<[u8; 4], HexColorError> {
    let mut rgba = [0u8, 0u8, 0u8, 255u8];
    let mut i = 0usize;
    while i < len / 2 {
        let hi_idx = start + i * 2;
        let lo_idx = hi_idx + 1;
        let hi = hex_digit(hex[hi_idx]);
        if hi > 0x0f {
            return Err(HexColorError::invalid_digit(hi_idx, hex[hi_idx]));
        }
        let lo = hex_digit(hex[lo_idx]);
        if lo > 0x0f {
            return Err(HexColorError::invalid_digit(lo_idx, hex[lo_idx]));
        }
        rgba[i] = (hi << 4) | lo;
        i += 1;
    }
    Ok(rgba)
}

const fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        b'A'..=b'F' => byte - b'A' + 10,
        _ => 0xFF,
    }
}

const fn char_from_byte(byte: u8) -> char {
    match char::from_u32(byte as u32) {
        Some(ch) => ch,
        None => '\u{FFFD}',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_roundtrip() {
        let color = Color32::from_rgba_unmultiplied(10, 20, 30, 40);
        assert_eq!(color.to_rgba(), [10, 20, 30, 40]);
        assert_eq!(color.r(), 10);
        assert_eq!(color.g(), 20);
        assert_eq!(color.b(), 30);
        assert_eq!(color.a(), 40);
    }

    #[test]
    fn with_alpha_updates_alpha_channel() {
        let color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);
        let updated = color.with_alpha(40);
        assert_eq!(updated.to_rgba(), [10, 20, 30, 40]);
        assert_eq!(updated.a(), 40);
    }

    #[test]
    fn parse_hex_literal_variants() {
        assert_eq!(
            Color32::from_hex_str("#abc").unwrap().to_rgba(),
            [170, 187, 204, 255]
        );
        assert_eq!(
            Color32::from_hex_str("#abcd").unwrap().to_rgba(),
            [170, 187, 204, 221]
        );
        assert_eq!(
            Color32::from_hex_str("#A1B2C3").unwrap().to_rgba(),
            [161, 178, 195, 255]
        );
        assert_eq!(
            Color32::from_hex_str("A1B2C3D4").unwrap().to_rgba(),
            [161, 178, 195, 212]
        );
    }

    #[test]
    fn parse_hex_literal_rejects_invalid_values() {
        assert!(matches!(
            Color32::from_hex_str(""),
            Err(HexColorError::Empty)
        ));
        assert!(matches!(
            Color32::from_hex_str("#12"),
            Err(HexColorError::InvalidLength { .. })
        ));
        assert!(matches!(
            Color32::from_hex_str("#ggg"),
            Err(HexColorError::InvalidDigit { index: 1, .. })
        ));
    }

    #[test]
    fn color_macros_work_in_tests() {
        const COLOR: Color32 = crate::color_hex!("#3366FF");
        assert_eq!(COLOR.to_rgba(), [0x33, 0x66, 0xFF, 0xFF]);

        const SHORT: Color32 = crate::color_hex!("#0f08");
        assert_eq!(SHORT.to_rgba(), [0x00, 0xFF, 0x00, 0x88]);

        const RGB: Color32 = crate::color_rgb!(0x112233);
        assert_eq!(RGB.to_rgba(), [0x11, 0x22, 0x33, 0xFF]);

        const RGBA: Color32 = crate::color_rgba!(0x44556677);
        assert_eq!(RGBA.to_rgba(), [0x44, 0x55, 0x66, 0x77]);
    }

    #[test]
    fn argb_roundtrip_and_conversions() {
        let color = Color32::from_argb(0x8044_2211);
        assert_eq!(color.to_rgba(), [0x44, 0x22, 0x11, 0x80]);
        assert_eq!(color.to_argb(), 0x8044_2211);

        let array: [u8; 4] = color.into();
        assert_eq!(array, [0x44, 0x22, 0x11, 0x80]);

        let from_array = Color32::from(array);
        assert_eq!(from_array, color);

        let argb: u32 = color.into();
        assert_eq!(Color32::from(argb), color);
    }
}
