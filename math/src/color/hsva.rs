use super::{
    Rgba, color32::Color32, gamma_u8_from_linear_f32, linear_f32_from_gamma_u8,
    linear_u8_from_linear_f32,
};

/// HSV 颜色空间表示，所有通道均位于 `0.0..=1.0` 之间。
///
/// 当 alpha 为负值时表示加色，此时在转换为 [`Color32`] 或 [`Rgba`] 时会忽略透明度。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsva {
    /// 色相，范围 `[0, 1]`。
    pub h: f32,
    /// 饱和度，范围 `[0, 1]`。
    pub s: f32,
    /// 明度，范围 `[0, 1]`。
    pub v: f32,
    /// 透明度，范围 `[0, 1]`。小于零表示加色。
    pub a: f32,
}

impl Hsva {
    /// 构建一个新的 HSV 颜色。
    #[inline]
    pub const fn new(h: f32, s: f32, v: f32, a: f32) -> Self {
        Self { h, s, v, a }
    }

    /// 从预乘的 sRGBA 数组创建。
    #[inline]
    pub fn from_srgba_premultiplied([r, g, b, a]: [u8; 4]) -> Self {
        Self::from(Color32::from_rgba_premultiplied(r, g, b, a))
    }

    /// 从未预乘的 sRGBA 数组创建。
    #[inline]
    pub fn from_srgba_unmultiplied([r, g, b, a]: [u8; 4]) -> Self {
        Self::from(Color32::from_rgba_unmultiplied(r, g, b, a))
    }

    /// 从线性空间预乘 RGBA 创建。
    #[inline]
    pub fn from_rgba_premultiplied(r: f32, g: f32, b: f32, a: f32) -> Self {
        if a <= 0.0 {
            if r == 0.0 && g == 0.0 && b == 0.0 {
                Self::default()
            } else {
                Self::from_additive_rgb([r, g, b])
            }
        } else {
            let (h, s, v) = hsv_from_rgb([r / a, g / a, b / a]);
            Self { h, s, v, a }
        }
    }

    /// 从线性空间未预乘 RGBA 创建。
    #[inline]
    pub fn from_rgba_unmultiplied(r: f32, g: f32, b: f32, a: f32) -> Self {
        let (h, s, v) = hsv_from_rgb([r, g, b]);
        Self { h, s, v, a }
    }

    /// 从加色 RGB (线性空间) 创建。
    #[inline]
    pub fn from_additive_rgb(rgb: [f32; 3]) -> Self {
        let (h, s, v) = hsv_from_rgb(rgb);
        Self { h, s, v, a: -0.5 }
    }

    /// 从 gamma 空间的加色 RGB 创建。
    #[inline]
    pub fn from_additive_srgb([r, g, b]: [u8; 3]) -> Self {
        Self::from_additive_rgb([
            linear_f32_from_gamma_u8(r),
            linear_f32_from_gamma_u8(g),
            linear_f32_from_gamma_u8(b),
        ])
    }

    /// 将颜色视为不透明。
    #[inline]
    pub const fn to_opaque(self) -> Self {
        Self { a: 1.0, ..self }
    }

    /// 转换为线性空间 RGB。
    #[inline]
    pub fn to_rgb(&self) -> [f32; 3] {
        rgb_from_hsv((self.h, self.s, self.v))
    }

    /// 转换为 gamma 空间 RGB。
    #[inline]
    pub fn to_srgb(&self) -> [u8; 3] {
        let [r, g, b] = self.to_rgb();
        [
            gamma_u8_from_linear_f32(r),
            gamma_u8_from_linear_f32(g),
            gamma_u8_from_linear_f32(b),
        ]
    }

    /// 转换为线性空间预乘 RGBA。
    #[inline]
    pub fn to_rgba_premultiplied(&self) -> [f32; 4] {
        let [r, g, b, a] = self.to_rgba_unmultiplied();
        if a < 0.0 {
            [r, g, b, 0.0]
        } else {
            [a * r, a * g, a * b, a]
        }
    }

    /// 转换为线性空间未预乘 RGBA。
    #[inline]
    pub fn to_rgba_unmultiplied(&self) -> [f32; 4] {
        let [r, g, b] = rgb_from_hsv((self.h, self.s, self.v));
        [r, g, b, self.a]
    }

    /// 转换为 gamma 空间预乘 sRGBA。
    #[inline]
    pub fn to_srgba_premultiplied(&self) -> [u8; 4] {
        Color32::from(*self).to_rgba_premultiplied()
    }

    /// 转换为 gamma 空间未预乘 sRGBA。
    #[inline]
    pub fn to_srgba_unmultiplied(&self) -> [u8; 4] {
        let [r, g, b, a] = self.to_rgba_unmultiplied();
        [
            gamma_u8_from_linear_f32(r),
            gamma_u8_from_linear_f32(g),
            gamma_u8_from_linear_f32(b),
            linear_u8_from_linear_f32(a.abs()),
        ]
    }
}

impl From<Hsva> for Rgba {
    #[inline]
    fn from(hsva: Hsva) -> Self {
        Self(hsva.to_rgba_premultiplied())
    }
}

impl From<Rgba> for Hsva {
    #[inline]
    fn from(rgba: Rgba) -> Self {
        let [r, g, b, a] = rgba.to_array();
        Self::from_rgba_premultiplied(r, g, b, a)
    }
}

impl From<Hsva> for Color32 {
    #[inline]
    fn from(hsva: Hsva) -> Self {
        Self::from(Rgba::from(hsva))
    }
}

impl From<Color32> for Hsva {
    #[inline]
    fn from(color: Color32) -> Self {
        Self::from(Rgba::from(color))
    }
}

/// 根据线性空间 RGB 计算 HSV，所有通道均在 `0.0..=1.0` 范围内。
#[inline]
pub fn hsv_from_rgb([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let min = r.min(g.min(b));
    let max = r.max(g.max(b));
    let range = max - min;

    let mut h = if range == 0.0 {
        0.0
    } else if max == r {
        (g - b) / (6.0 * range)
    } else if max == g {
        (b - r) / (6.0 * range) + 1.0 / 3.0
    } else {
        (r - g) / (6.0 * range) + 2.0 / 3.0
    };
    h = (h + 1.0).fract();
    let s = if max == 0.0 { 0.0 } else { 1.0 - min / max };
    (h, s, max)
}

/// 将 HSV 转换为线性空间 RGB，所有通道位于 `0.0..=1.0`。
#[inline]
pub fn rgb_from_hsv((h, s, v): (f32, f32, f32)) -> [f32; 3] {
    let h = (h.fract() + 1.0).fract();
    let s = s.clamp(0.0, 1.0);

    let f = h * 6.0 - (h * 6.0).floor();
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);

    match (h * 6.0).floor() as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        5 => [v, p, q],
        _ => [v, p, q],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsva_roundtrip() {
        let color = Color32::from_rgba_unmultiplied(32, 128, 255, 180);
        let hsva = Hsva::from(color);
        let roundtrip = Color32::from(hsva);
        assert_eq!(roundtrip.to_rgba(), color.to_rgba());
    }

    #[test]
    fn additive_roundtrip() {
        let additive = Color32::from_rgba_unmultiplied(40, 60, 90, 0);
        let hsva = Hsva::from(additive);
        assert!(hsva.a <= 0.0);
        let back = Color32::from(hsva);
        assert_eq!(back.to_rgba(), additive.to_rgba());
    }
}
