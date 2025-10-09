#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 表示一个 32 位 RGBA 颜色值，按 A-R-G-B 顺序存储在 `u32` 中。
pub struct Color32(
    /// 原始的 32 位颜色数据，依次为 alpha、red、green、blue 通道。
    pub u32,
);

impl Color32 {
    pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self::from_rgba_unmultiplied(r, g, b, 255)
    }

    pub const fn transparent() -> Self {
        Self::from_rgba_unmultiplied(0, 0, 0, 0)
    }

    pub const fn white() -> Self {
        Self::from_rgb(255, 255, 255)
    }

    pub const fn black() -> Self {
        Self::from_rgb(0, 0, 0)
    }

    pub fn to_rgba(self) -> [u8; 4] {
        [
            ((self.0 >> 16) & 0xff) as u8,
            ((self.0 >> 8) & 0xff) as u8,
            (self.0 & 0xff) as u8,
            ((self.0 >> 24) & 0xff) as u8,
        ]
    }

    pub fn a(self) -> u8 {
        ((self.0 >> 24) & 0xff) as u8
    }

    pub fn with_alpha(self, alpha: u8) -> Self {
        let rgb = self.0 & 0x00ff_ffff;
        Self(((alpha as u32) << 24) | rgb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_roundtrip() {
        let color = Color32::from_rgba_unmultiplied(10, 20, 30, 40);
        assert_eq!(color.to_rgba(), [10, 20, 30, 40]);
    }

    #[test]
    fn with_alpha_updates_alpha_channel() {
        let color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);
        let updated = color.with_alpha(40);
        assert_eq!(updated.to_rgba(), [10, 20, 30, 40]);
        assert_eq!(updated.a(), 40);
    }
}
