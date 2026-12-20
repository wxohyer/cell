//! Disposable lighting inputs for a model viewport. The original linear panorama
//! and its raster convolution stay together so both renderers see the same light.
use cell_3d::render_recipe::{StudioLight, StudioPreset, StudioRecipe};
use render::three_d::{EnvironmentPrepareLimits, PreparedEnvironment};
use std::sync::Arc;
mod sky;
pub use sky::{
    DEFAULT_SKY_TIME_HOURS, SKY_PRESET, SKY_TIME_MAX_HOURS, SKY_TIME_MIN_HOURS, SkyField,
    SkySettings, format_sky_time, sky_time_to_elevation_and_rotation_deg,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EnvResolution {
    #[default]
    K1,
    K2,
    K4,
}

impl EnvResolution {
    pub const ALL: [Self; 3] = [Self::K1, Self::K2, Self::K4];

    pub fn label(self) -> &'static str {
        match self {
            Self::K1 => "1K",
            Self::K2 => "2K",
            Self::K4 => "4K",
        }
    }

    pub fn sky_width(self) -> u32 {
        match self {
            Self::K1 => 512,
            Self::K2 => 1024,
            Self::K4 => 2048,
        }
    }

    pub fn backdrop_max_width(self) -> u32 {
        match self {
            Self::K1 => 1024,
            Self::K2 => 2048,
            Self::K4 => 4096,
        }
    }
}

pub fn is_builtin_panorama(index: usize) -> bool {
    matches!(index, 3..=5 | 10..=12 | SKY_PRESET)
}

pub struct ModelEnvironment {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
    prepared: Arc<PreparedEnvironment>,
    pub(crate) sky_settings: Option<SkySettings>,
}

impl std::fmt::Debug for ModelEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelEnvironment")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("digest", &self.prepared.digest())
            .finish()
    }
}

impl PartialEq for ModelEnvironment {
    fn eq(&self, other: &Self) -> bool {
        self.prepared.digest() == other.prepared.digest()
    }
}

impl ModelEnvironment {
    pub fn prepare(
        width: u32,
        height: u32,
        pixels: Vec<[f32; 3]>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<Self>, String> {
        Self::prepare_map(width, height, pixels, None, None, cancelled)
    }

    pub fn prepare_with_backdrop(
        width: u32,
        height: u32,
        pixels: Vec<[f32; 3]>,
        backdrop: (u32, u32, &[[f32; 3]]),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<Self>, String> {
        Self::prepare_map(width, height, pixels, None, Some(backdrop), cancelled)
    }

    fn prepare_map(
        width: u32,
        height: u32,
        pixels: Vec<[f32; 3]>,
        sky_settings: Option<SkySettings>,
        backdrop: Option<(u32, u32, &[[f32; 3]])>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<Self>, String> {
        let limits = EnvironmentPrepareLimits::default();
        if (pixels.capacity() as u64) > limits.max_source_bytes / 12 {
            return Err("HDR 全景图像素内存超出预览上限".into());
        }
        let prepared = PreparedEnvironment::prepare(width, height, &pixels, limits, cancelled)
            .map_err(|e| e.to_string())?;
        let prepared = match backdrop {
            Some((w, h, rgb)) => prepared
                .with_backdrop(w, h, rgb, cancelled)
                .map_err(|e| e.to_string())?,
            None => prepared,
        };
        Ok(Arc::new(Self {
            width,
            height,
            pixels,
            prepared: Arc::new(prepared),
            sky_settings,
        }))
    }

    pub fn procedural(index: usize, cancelled: &dyn Fn() -> bool) -> Result<Arc<Self>, String> {
        if !(3..=5).contains(&index) {
            return Err("未知程序化 HDR 环境".into());
        }
        Self::panorama(256, None, |dir| panorama_radiance(index, dir), cancelled)
    }

    pub fn sky(settings: SkySettings, cancelled: &dyn Fn() -> bool) -> Result<Arc<Self>, String> {
        Self::sky_with_resolution(settings, EnvResolution::K1, cancelled)
    }

    pub fn sky_with_resolution(
        settings: SkySettings,
        resolution: EnvResolution,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<Self>, String> {
        let width = resolution.sky_width();
        Self::panorama(
            width,
            Some(settings),
            settings.sampler(std::f32::consts::TAU / width as f32),
            cancelled,
        )
    }

    fn panorama(
        width: u32,
        sky_settings: Option<SkySettings>,
        sample: impl Fn([f32; 3]) -> [f32; 3],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<Self>, String> {
        let height = width / 2;
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            if cancelled() {
                return Err("已取消环境准备".into());
            }
            let polar = std::f32::consts::PI * (y as f32 + 0.5) / height as f32;
            let (ring, up) = polar.sin_cos();
            for x in 0..width {
                let angle = std::f32::consts::TAU * ((x as f32 + 0.5) / width as f32 - 0.5);
                let (z, x) = angle.sin_cos();
                pixels.push(sample([ring * x, up, ring * z]));
            }
        }
        Self::prepare_map(width, height, pixels, sky_settings, None, cancelled)
    }
    pub fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.pixels.capacity() * std::mem::size_of::<[f32; 3]>()
            + self.prepared.retained_layout_bytes()
            + 4 * std::mem::size_of::<usize>()
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }
    pub fn prepared(&self) -> &Arc<PreparedEnvironment> {
        &self.prepared
    }
}

fn panorama_radiance(index: usize, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let sky = y.max(0.);
    match index {
        3 => {
            // Broad cloud bank and cool northern sky above a dim ground hemisphere.
            let cloud = (0.14 * x + 0.85 * y - 0.51 * z).max(0.).powf(5.);
            let luminance = 0.22 + 0.17 * y + 1.6 * sky + 2.7 * cloud;
            [0.87 * luminance, 0.95 * luminance, luminance]
        }
        4 => {
            let align = (0.54 * x + 0.13 * y - 0.832 * z).clamp(0., 1.);
            let horizon = (-7. * y.abs()).exp();
            let glow = align.powf(22.);
            let sun = align.powf(800.);
            [
                0.11 + 0.30 * sky + 0.8 * horizon + 3. * glow + 38. * sun,
                0.10 + 0.43 * sky + 0.33 * horizon + 1.1 * glow + 17. * sun,
                0.13 + 0.82 * sky + 0.13 * horizon + 0.3 * glow + 5. * sun,
            ]
        }
        _ => {
            // Project an offset rectangular roof window onto the upper hemisphere.
            let plane = y.max(0.001);
            let edge = (1. - ((x / plane + 0.42) / 0.68).abs())
                .min(1. - ((z / plane + 0.20) / 1.35).abs());
            let window = if y > 0. {
                (edge * 15.).clamp(0., 1.)
            } else {
                0.
            };
            // Indirect wall bounce keeps vertical surfaces legible under the roof.
            let room = 0.24 + 0.12 * sky + 0.045 * x;
            [
                room + 5.5 * window,
                room + 6.3 * window,
                room + 7.8 * window,
            ]
        }
    }
}

/// Model-only calibration. Raster has a directional studio cube, while Trace
/// uses a constant neutral environment. Neither changes authored recipe presets.
#[derive(Clone, Copy)]
pub(crate) struct StudioProfile {
    preset: StudioPreset,
    pub raster_gain: f32,
    pub ambient: f32,
}

pub(crate) fn studio_profile(index: usize) -> Option<StudioProfile> {
    use StudioPreset::*;
    // 3..=5 remain panoramas and 6 remains the tab's imported HDR.
    let (preset, raster_gain, ambient) = match index {
        0 => (Softbox, 0.72, 0.16),
        1 => (Clamshell, 0.58, 0.14),
        2 => (Dramatic, 0.23, 0.055),
        7 => (Product, 0.44, 0.095),
        8 => (HighKey, 0.95, 0.28),
        9 => (Rembrandt, 0.32, 0.075),
        _ => return None,
    };
    Some(StudioProfile {
        preset,
        raster_gain,
        ambient,
    })
}

pub fn studio_recipe(index: usize, rotation: f32, intensity: f32) -> Option<StudioRecipe> {
    studio_recipe_with_fill(index, rotation, intensity, 1.)
}

pub(crate) fn studio_recipe_with_fill(
    index: usize,
    rotation: f32,
    intensity: f32,
    fill: f32,
) -> Option<StudioRecipe> {
    let preset = studio_profile(index)?.preset;
    let rectangle = |position, size, radiance| StudioLight::Rectangle {
        position,
        target: [0.; 3],
        size,
        radiance,
    };
    // All rigs use the second panel as fill, independent of master power.
    let (lights, gain) = match preset {
        StudioPreset::Softbox => (
            vec![
                rectangle([1.4, 1.55, 1.65], [2., 1.75], [8., 7.55, 7.]),
                rectangle([-1.55, 0.38, 1.35], [1.55, 1.8], [3.3, 4., 5.]),
                rectangle([0.1, 1.45, -1.7], [1.65, 0.65], [6.5, 7.2, 8.5]),
            ],
            1.,
        ),
        StudioPreset::Clamshell => (
            vec![
                rectangle([0., 1.5, 1.6], [1.8, 1.2], [10., 7.2, 4.8]),
                rectangle([0., -0.36, 1.4], [1.5, 0.58], [3.6, 2.7, 2.]),
                rectangle([0.8, 1., -1.5], [0.7, 1.2], [6., 5.4, 4.6]),
            ],
            1.,
        ),
        StudioPreset::Dramatic => (
            vec![
                rectangle([1.5, 1.1, -1.2], [0.46, 1.8], [22., 10., 4.]),
                rectangle([0., 0.5, 1.8], [1.2, 1.2], [0.7, 1., 1.5]),
                rectangle([-1.5, 0.8, -1.], [0.44, 1.7], [3., 9., 25.]),
            ],
            1.,
        ),
        StudioPreset::Product => (StudioRecipe::from_preset(preset).lights, 3.4),
        StudioPreset::HighKey => (StudioRecipe::from_preset(preset).lights, 0.92),
        StudioPreset::Rembrandt => (StudioRecipe::from_preset(preset).lights, 2.7),
        _ => return None,
    };
    let mut recipe = StudioRecipe {
        preset: None,
        enabled: true,
        include_source_lights: false,
        intensity,
        lights,
    };
    let (s, c) = f64::from(rotation).sin_cos();
    let rotate = |v: &mut [f64; 3]| {
        let [x, y, z] = *v;
        *v = [c * x - s * z, y, s * x + c * z];
    };
    for (i, light) in recipe.lights.iter_mut().enumerate() {
        let StudioLight::Rectangle {
            position,
            target,
            radiance,
            ..
        } = light
        else {
            return None;
        };
        rotate(position);
        rotate(target);
        let scale = if i == 1 { gain * fill } else { gain };
        *radiance = radiance.map(|v| v * scale);
    }
    Some(recipe)
}
