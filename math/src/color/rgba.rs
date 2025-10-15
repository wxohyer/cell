use super::color32::Color32;

/// 表示线性空间下的预乘 RGBA 颜色值。
///
/// 每个通道的取值范围均为 `0.0..=1.0`。当 `a <= 0.0` 且任一颜色通道大于零时，
/// 该颜色被视为「加色」效果，此时 alpha 通道会在转换为 [`Color32`] 时被忽略。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba(pub [f32; 4]);

impl Rgba {
    /// 构建一个新的 RGBA 颜色，输入值会按需要进行截断。
    #[inline]
    pub fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        let r = r.max(0.0);
        let g = g.max(0.0);
        let b = b.max(0.0);
        let a = a;
        Self([r, g, b, a])
    }

    /// 返回 `[r, g, b, a]` 数组。
    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        self.0
    }

    /// 返回 `(r, g, b, a)` 元组。
    #[inline]
    pub const fn to_tuple(self) -> (f32, f32, f32, f32) {
        let [r, g, b, a] = self.0;
        (r, g, b, a)
    }

    /// 在保持预乘的前提下按比例缩放颜色。
    #[inline]
    pub fn multiply(self, factor: f32) -> Self {
        debug_assert!(factor.is_finite(), "factor must be finite");
        let [r, g, b, a] = self.0;
        Self([r * factor, g * factor, b * factor, a * factor])
    }

    /// 将颜色转换为未预乘、gamma 空间的 `u8` 数组。
    #[inline]
    pub fn to_srgba_unmultiplied(self) -> [u8; 4] {
        let [r, g, b, a] = self.0;
        if a <= 0.0 {
            [
                gamma_u8_from_linear_f32(r),
                gamma_u8_from_linear_f32(g),
                gamma_u8_from_linear_f32(b),
                0,
            ]
        } else {
            let inv_a = 1.0 / a;
            [
                gamma_u8_from_linear_f32((r * inv_a).clamp(0.0, 1.0)),
                gamma_u8_from_linear_f32((g * inv_a).clamp(0.0, 1.0)),
                gamma_u8_from_linear_f32((b * inv_a).clamp(0.0, 1.0)),
                linear_u8_from_linear_f32(a),
            ]
        }
    }
}

impl From<Color32> for Rgba {
    #[inline]
    fn from(color: Color32) -> Self {
        let [r, g, b, a] = color.to_rgba();
        if a == 0 {
            // 完全透明或加色。
            if r == 0 && g == 0 && b == 0 {
                Self::default()
            } else {
                Self([
                    linear_f32_from_gamma_u8(r),
                    linear_f32_from_gamma_u8(g),
                    linear_f32_from_gamma_u8(b),
                    0.0,
                ])
            }
        } else {
            let alpha = linear_f32_from_linear_u8(a);
            Self([
                linear_f32_from_gamma_u8(r) * alpha,
                linear_f32_from_gamma_u8(g) * alpha,
                linear_f32_from_gamma_u8(b) * alpha,
                alpha,
            ])
        }
    }
}

impl From<[f32; 4]> for Rgba {
    #[inline]
    fn from(value: [f32; 4]) -> Self {
        Self(value)
    }
}

impl From<Rgba> for [f32; 4] {
    #[inline]
    fn from(rgba: Rgba) -> Self {
        rgba.0
    }
}

/// gamma [0, 255] -> linear [0, 1]。
pub fn linear_f32_from_gamma_u8(s: u8) -> f32 {
    if s <= 10 {
        s as f32 / 3294.6
    } else {
        ((s as f32 + 14.025) / 269.025).powf(2.4)
    }
}

/// linear [0, 255] -> linear [0, 1]。常用于 alpha 通道。
#[inline(always)]
pub const fn linear_f32_from_linear_u8(a: u8) -> f32 {
    a as f32 / 255.0
}

/// linear [0, 1] -> gamma [0, 255] (clamped)。
pub fn gamma_u8_from_linear_f32(l: f32) -> u8 {
    if l <= 0.0 {
        0
    } else if l <= 0.0031308 {
        fast_round(3294.6 * l)
    } else if l <= 1.0 {
        fast_round(269.025 * l.powf(1.0 / 2.4) - 14.025)
    } else {
        255
    }
}

/// linear [0, 1] -> linear [0, 255] (clamped)。
#[inline(always)]
pub fn linear_u8_from_linear_f32(a: f32) -> u8 {
    fast_round((a * 255.0).clamp(0.0, 255.0))
}

/// gamma [0, 1] -> linear [0, 1] (不做截断)。
pub fn linear_from_gamma(gamma: f32) -> f32 {
    if gamma < 0.0 {
        -linear_from_gamma(-gamma)
    } else if gamma <= 0.04045 {
        gamma / 12.92
    } else {
        ((gamma + 0.055) / 1.055).powf(2.4)
    }
}

/// linear [0, 1] -> gamma [0, 1] (不做截断)。
pub fn gamma_from_linear(linear: f32) -> f32 {
    if linear < 0.0 {
        -gamma_from_linear(-linear)
    } else if linear <= 0.0031308 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

#[inline(always)]
fn fast_round(value: f32) -> u8 {
    (value + 0.5) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_between_color32_and_rgba() {
        let color = Color32::from_rgba_unmultiplied(120, 140, 200, 180);
        let rgba = Rgba::from(color);
        let roundtrip = Color32::from(rgba);
        assert_eq!(roundtrip.to_rgba(), color.to_rgba());
    }

    #[test]
    fn additive_color_preserved() {
        let additive = Color32::from_rgba_unmultiplied(10, 20, 30, 0);
        let rgba = Rgba::from(additive);
        assert_eq!(rgba.to_srgba_unmultiplied(), [10, 20, 30, 0]);
        let back = Color32::from(rgba);
        assert_eq!(back.to_rgba(), [10, 20, 30, 0]);
    }
}
