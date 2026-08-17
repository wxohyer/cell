use math::{Color32, linear_f32_from_gamma_u8, linear_u8_from_linear_f32};

pub(crate) fn srgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(linear_byte(r), linear_byte(g), linear_byte(b))
}

pub(crate) fn srgb_alpha(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(linear_byte(r), linear_byte(g), linear_byte(b), a)
}

fn linear_byte(value: u8) -> u8 {
    linear_u8_from_linear_f32(linear_f32_from_gamma_u8(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_srgb_tokens_are_converted_for_ui_mesh_upload() {
        assert_eq!(srgb(18, 18, 18).r(), 2);
        assert_eq!(srgb(210, 210, 210).r(), 164);
    }
}
