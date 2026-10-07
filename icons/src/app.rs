//! Reviewed Cell application branding, separate from symbolic interface icons.
//! Raw SVGs and offline generated platform assets live in `assets/app`.
use crate::IconError;

pub const DARK_PNG: &[u8] = include_bytes!("../assets/app/generated/cell-icon-app-dark-256.png");
pub const LIGHT_PNG: &[u8] = include_bytes!("../assets/app/generated/cell-icon-app-light-256.png");

/// Decode the fixed, embedded application icon to straight RGBA8 for window hosts.
pub fn window_icon_rgba() -> Result<(Vec<u8>, u32, u32), IconError> {
    let pixels = image::load_from_memory_with_format(DARK_PNG, image::ImageFormat::Png)
        .map_err(|error| IconError::Invalid(format!("embedded app icon: {error}")))?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    Ok((pixels.into_raw(), width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_icon_has_color_and_transparency() {
        let (pixels, width, height) = window_icon_rgba().unwrap();
        assert_eq!((width, height), (256, 256));
        assert_eq!(pixels.len(), 256 * 256 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 200 && p[2] > p[0])
        );
        assert_ne!(DARK_PNG, LIGHT_PNG);
    }
}
