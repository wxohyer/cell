use super::{Color32, Hsva, Rgba, gamma_from_linear, linear_from_gamma};

/// 在 HSV 的基础上对明度通道进行 gamma 校正，使其变化更符合感知。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HsvaGamma {
    /// 色相，范围 `[0, 1]`。
    pub h: f32,
    /// 饱和度，范围 `[0, 1]`。
    pub s: f32,
    /// 经过 gamma 校正的明度，范围 `[0, 1]`。
    pub v: f32,
    /// 透明度，范围 `[0, 1]`，小于零表示加色。
    pub a: f32,
}

impl From<HsvaGamma> for Rgba {
    #[inline]
    fn from(value: HsvaGamma) -> Self {
        Hsva::from(value).into()
    }
}

impl From<HsvaGamma> for Color32 {
    #[inline]
    fn from(value: HsvaGamma) -> Self {
        Rgba::from(value).into()
    }
}

impl From<HsvaGamma> for Hsva {
    #[inline]
    fn from(value: HsvaGamma) -> Self {
        let HsvaGamma { h, s, v, a } = value;
        Self {
            h,
            s,
            v: linear_from_gamma(v),
            a,
        }
    }
}

impl From<Rgba> for HsvaGamma {
    #[inline]
    fn from(value: Rgba) -> Self {
        Hsva::from(value).into()
    }
}

impl From<Color32> for HsvaGamma {
    #[inline]
    fn from(value: Color32) -> Self {
        Hsva::from(value).into()
    }
}

impl From<Hsva> for HsvaGamma {
    #[inline]
    fn from(value: Hsva) -> Self {
        let Hsva { h, s, v, a } = value;
        Self {
            h,
            s,
            v: gamma_from_linear(v),
            a,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamma_conversions_are_inverse() {
        let hsva = Hsva::new(0.35, 0.4, 0.6, 0.7);
        let gamma = HsvaGamma::from(hsva);
        let roundtrip = Hsva::from(gamma);
        assert!((hsva.h - roundtrip.h).abs() < 1e-6);
        assert!((hsva.s - roundtrip.s).abs() < 1e-6);
        assert!((hsva.v - roundtrip.v).abs() < 1e-6);
        assert!((hsva.a - roundtrip.a).abs() < 1e-6);
    }
}
