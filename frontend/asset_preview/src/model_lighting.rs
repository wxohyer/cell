//! Disposable lighting inputs for a model viewport. The original linear panorama
//! and its raster convolution stay together so both renderers see the same light.
use cell_3d::render_recipe::{StudioLight, StudioPreset, StudioRecipe};
use render::three_d::{EnvironmentPrepareLimits, PreparedEnvironment};
use std::sync::Arc;

pub struct ModelEnvironment {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 3]>,
    prepared: Arc<PreparedEnvironment>,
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
        let limits = EnvironmentPrepareLimits::default();
        if (pixels.capacity() as u64) > limits.max_source_bytes / 12 {
            return Err("HDR 全景图像素内存超出预览上限".into());
        }
        let prepared = PreparedEnvironment::prepare(width, height, &pixels, limits, cancelled)
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(Self {
            width,
            height,
            pixels,
            prepared: Arc::new(prepared),
        }))
    }

    pub fn procedural(index: usize, cancelled: &dyn Fn() -> bool) -> Result<Arc<Self>, String> {
        if !(3..=5).contains(&index) {
            return Err("未知程序化 HDR 环境".into());
        }
        let (width, height) = (256, 128);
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
                pixels.push(panorama_radiance(index, [ring * x, up, ring * z]));
            }
        }
        Self::prepare(width, height, pixels, cancelled)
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
            let room = 0.11 + 0.09 * sky + 0.035 * x;
            [
                room + 5.5 * window,
                room + 6.3 * window,
                room + 7.8 * window,
            ]
        }
    }
}

/// Uses the same normalized area-light recipes in both raster and path tracing.
pub fn studio_recipe(index: usize, rotation: f32, intensity: f32) -> Option<StudioRecipe> {
    let preset = *[
        StudioPreset::Softbox,
        StudioPreset::Clamshell,
        StudioPreset::Dramatic,
    ]
    .get(index)?;
    let mut recipe = StudioRecipe::from_preset(preset);
    recipe.include_source_lights = false;
    recipe.intensity = intensity;
    let (s, c) = f64::from(rotation).sin_cos();
    let rotate = |v: &mut [f64; 3]| {
        let [x, y, z] = *v;
        *v = [c * x - s * z, y, s * x + c * z];
    };
    for light in &mut recipe.lights {
        match light {
            StudioLight::Rectangle {
                position, target, ..
            } => {
                rotate(position);
                rotate(target);
            }
            StudioLight::Directional { direction, .. } => rotate(direction),
        }
    }
    Some(recipe)
}
