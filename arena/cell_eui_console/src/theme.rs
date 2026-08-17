use math::{Color32, linear_f32_from_gamma_u8, linear_u8_from_linear_f32};

/// Console design tokens are authored as familiar sRGB bytes. The current UI
/// mesh uploads vertex bytes directly to an sRGB surface, so convert them to
/// linear bytes locally to preserve the intended on-screen colors.
pub(crate) struct SrgbColor;

impl SrgbColor {
    pub(crate) fn from_rgb(r: u8, g: u8, b: u8) -> Color32 {
        Color32::from_rgb(linear_byte(r), linear_byte(g), linear_byte(b))
    }

    pub(crate) fn from_rgba_unmultiplied(r: u8, g: u8, b: u8, a: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(linear_byte(r), linear_byte(g), linear_byte(b), a)
    }
}

fn linear_byte(value: u8) -> u8 {
    linear_u8_from_linear_f32(linear_f32_from_gamma_u8(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_srgb_tokens_are_converted_before_mesh_upload() {
        assert_eq!(SrgbColor::from_rgb(18, 18, 18).r(), 2);
        assert_eq!(SrgbColor::from_rgb(210, 210, 210).r(), 164);
    }
}
