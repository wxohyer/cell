use eui::{color_from_srgb, color_from_srgb_rgba};
use math::Color32;

pub(crate) fn srgb(r: u8, g: u8, b: u8) -> Color32 {
    color_from_srgb(r, g, b)
}

pub(crate) fn srgb_alpha(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    color_from_srgb_rgba(r, g, b, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_srgb_tokens_remain_semantic_until_ui_mesh_upload() {
        assert_eq!(srgb(18, 18, 18).r(), 18);
        assert_eq!(srgb(210, 210, 210).r(), 210);
    }
}
