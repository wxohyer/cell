//! Display-referred editor colors. These belong to one view, never to a scene or a recipe.
use super::{ShadingMode, ShadingSettings};
use cell_3d::render_recipe::RecipeDisplayProfile;
use math::{Color32, Rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportPalette {
    pub background: Color32,
    pub sky_top: Color32,
    pub horizon: Color32,
    pub ground: Color32,
    pub grid: Color32,
    /// Coverage of minor and major lines, in that order.
    pub grid_opacity: [u8; 2],
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub axis_z: Color32,
    pub selection: Color32,
    pub hover: Color32,
    pub guide: Color32,
    pub muted: Color32,
    pub outline: Color32,
    pub wire: Color32,
    pub studio: Color32,
    pub particle: Color32,
}

const fn rgb(value: u32) -> Color32 {
    Color32::from_argb(0xff000000 | value)
}

impl Default for ViewportPalette {
    fn default() -> Self {
        Self::dark()
    }
}

impl ViewportPalette {
    pub const fn light() -> Self {
        Self {
            background: rgb(0xe8edf4),
            sky_top: rgb(0xbccfe5),
            horizon: rgb(0xeff3f8),
            ground: rgb(0xd9e1ec),
            grid: rgb(0x53677e),
            grid_opacity: [50, 103],
            axis_x: rgb(0xc64656),
            axis_y: rgb(0x158454),
            axis_z: rgb(0x346cd2),
            selection: rgb(0xbe5a08),
            hover: rgb(0x1765d5),
            guide: rgb(0x334861),
            muted: rgb(0x60758d),
            outline: rgb(0xfafcff),
            wire: rgb(0x116680),
            studio: rgb(0xdce3ec),
            particle: rgb(0xbac8d9),
        }
    }

    pub const fn dark() -> Self {
        Self {
            background: rgb(0x232c38),
            sky_top: rgb(0x192536),
            horizon: rgb(0x384759),
            ground: rgb(0x1d2531),
            grid: rgb(0x8091a7),
            grid_opacity: [45, 99],
            axis_x: rgb(0xf47b82),
            axis_y: rgb(0x62c598),
            axis_z: rgb(0x78abff),
            selection: rgb(0xffb24c),
            hover: rgb(0x7bc9ff),
            guide: rgb(0xd5e3f2),
            muted: rgb(0x94a8c0),
            outline: rgb(0x111a26),
            wire: rgb(0x64dbe6),
            studio: rgb(0x303946),
            particle: rgb(0x202835),
        }
    }

    pub fn linear(color: Color32) -> [f32; 4] {
        Rgba::from(color).to_array()
    }
}

// Positive root of display::map_channel(x, NarkowiczFit) = y.
fn inverse_fit(y: f32) -> f32 {
    let a = 2.51 - 2.43 * y;
    let b = 0.03 - 0.59 * y;
    ((b * b + 0.56 * a * y).sqrt() - b) / (2. * a)
}

/// Blending a dark line into HDR before tone mapping otherwise washes it out.
/// Fit the coverage curve at 25% opacity, preserving transparent and solid ends.
/// One luminance weight keeps the three channels on the same silhouette.
pub(super) fn grid_blend_weight(sky: Color32, ink: Color32) -> f32 {
    let luminance = |color| {
        let [r, g, b, _] = ViewportPalette::linear(color);
        r * 0.2126 + g * 0.7152 + b * 0.0722
    };
    let (bg, fg) = (luminance(sky), luminance(ink));
    let mid = inverse_fit(bg * 0.75 + fg * 0.25);
    let delta = inverse_fit(bg) - mid;
    if delta.abs() < 1e-5 {
        return 1.;
    }
    ((mid - inverse_fit(fg)) / (3. * delta)).clamp(0.1, 2.)
}

/// The sky, grid and mesh wires are drawn before the common display pass.
/// Undo its exposure and curve for editor ink only, leaving scene lighting alone.
pub(super) fn scene_ink(
    color: Color32,
    settings: ShadingSettings,
    profile: RecipeDisplayProfile,
) -> [f32; 4] {
    let mut rgba = ViewportPalette::linear(color);
    if matches!(
        settings.mode,
        ShadingMode::Scene | ShadingMode::MaterialPreview
    ) {
        for channel in &mut rgba[..3] {
            let y = *channel;
            let x = if settings.tone_mapping && profile == RecipeDisplayProfile::NarkowiczFit {
                inverse_fit(y)
            } else {
                y
            };
            *channel = (x / settings.exposure).min(65504.); // RGBA16Float
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_ink_survives_display_mapping_and_exposure() {
        for palette in [ViewportPalette::dark(), ViewportPalette::light()] {
            for color in [
                palette.sky_top,
                palette.horizon,
                palette.axis_x,
                palette.grid,
                palette.wire,
            ] {
                for exposure in [0.25, 1., 8.] {
                    for profile in [
                        RecipeDisplayProfile::NarkowiczFit,
                        RecipeDisplayProfile::LinearClamp,
                    ] {
                        let settings = ShadingSettings {
                            mode: ShadingMode::Scene,
                            exposure,
                            tone_mapping: true,
                        };
                        let ink = scene_ink(color, settings, profile);
                        let expected = ViewportPalette::linear(color);
                        for i in 0..3 {
                            assert!(
                                (crate::display::map_channel(ink[i] * exposure, profile)
                                    - expected[i])
                                    .abs()
                                    < 1e-5
                            );
                        }
                        assert_eq!(ink[3], 1.);
                        assert_eq!(
                            scene_ink(color, ShadingSettings::default(), profile),
                            expected
                        );
                    }
                }
            }
        }
    }
}
