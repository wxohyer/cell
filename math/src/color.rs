pub mod color32;

pub use color32::Color32;

// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
// pub struct Color32(pub u32);

// impl Color32 {
//     pub const fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Self {
//         Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
//     }

//     pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
//         Self::from_rgba_unmultiplied(r, g, b, 255)
//     }

//     pub const fn transparent() -> Self {
//         Self::from_rgba_unmultiplied(0, 0, 0, 0)
//     }

//     pub const fn white() -> Self {
//         Self::from_rgb(255, 255, 255)
//     }

//     pub const fn black() -> Self {
//         Self::from_rgb(0, 0, 0)
//     }

//     pub fn to_rgba(self) -> [u8; 4] {
//         [
//             ((self.0 >> 16) & 0xff) as u8,
//             ((self.0 >> 8) & 0xff) as u8,
//             (self.0 & 0xff) as u8,
//             ((self.0 >> 24) & 0xff) as u8,
//         ]
//     }
// }

// #[cfg(test)]
// mod tests {
//     use super::*;

//     #[test]
//     fn rgba_roundtrip() {
//         let color = Color32::from_rgba_unmultiplied(10, 20, 30, 40);
//         assert_eq!(color.to_rgba(), [10, 20, 30, 40]);
//     }
// }
