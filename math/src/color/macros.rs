/// 将 `0xRRGGBB` 形式的数值转换为 [`Color32`](crate::Color32)。
///
/// # Examples
///
/// ```
/// use math::color::Color32;
///
/// const BRAND: Color32 = math::color_rgb!(0x0055FF);
/// assert_eq!(BRAND.to_rgba(), [0x00, 0x55, 0xFF, 0xFF]);
/// ```
#[macro_export]
macro_rules! color_rgb {
    ($value:expr) => {{
        const VALUE: u32 = $value;
        if VALUE > 0x00FF_FFFF {
            panic!("rgb literal is out of range (expected 0xRRGGBB)");
        }
        $crate::color::Color32::from_rgb(
            ((VALUE >> 16) & 0xFF) as u8,
            ((VALUE >> 8) & 0xFF) as u8,
            (VALUE & 0xFF) as u8,
        )
    }};
}

/// 将 `0xRRGGBBAA` 形式的数值转换为 [`Color32`](crate::Color32)。
///
/// # Examples
///
/// ```
/// use math::color::Color32;
///
/// const SHADOW: Color32 = math::color_rgba!(0x00000066);
/// assert_eq!(SHADOW.a(), 0x66);
/// ```
#[macro_export]
macro_rules! color_rgba {
    ($value:expr) => {{
        const VALUE: u32 = $value;
        $crate::color::Color32::from_rgba_unmultiplied(
            ((VALUE >> 24) & 0xFF) as u8,
            ((VALUE >> 16) & 0xFF) as u8,
            ((VALUE >> 8) & 0xFF) as u8,
            (VALUE & 0xFF) as u8,
        )
    }};
}

/// 解析形如 `"#rrggbb"` 的字面量，并在编译期生成 [`Color32`](crate::Color32)。
///
/// # Examples
///
/// ```
/// use math::color::Color32;
///
/// const SKY: Color32 = math::color_hex!("#87CEEB");
/// assert_eq!(SKY.to_hex_rgb(), "#87CEEB");
/// ```
#[macro_export]
macro_rules! color_hex {
    ($hex:literal) => {{
        match $crate::color::Color32::from_hex_literal($hex) {
            ::core::result::Result::Ok(color) => color,
            ::core::result::Result::Err(_) => {
                panic!(concat!("invalid hex color literal: ", $hex))
            }
        }
    }};
}
