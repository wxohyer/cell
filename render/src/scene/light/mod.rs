pub mod ambient;
pub mod directional;
pub mod point;
pub mod spot;

use ambient::AmbientLightRaw;
use directional::DirectionalLightRaw;
use point::PointLightRaw;
use spot::SpotLightRaw;

pub use ambient::{AmbientLight, HdrEnvironment};
pub use directional::DirectionalLight;
pub use point::PointLight;
pub use spot::SpotLight;

use math::Vec3;

pub const MAX_DIRECTIONAL_LIGHTS: usize = 4;
pub const MAX_POINT_LIGHTS: usize = 16;
pub const MAX_SPOT_LIGHTS: usize = 8;

/// High level collection of the lights present in a scene.
#[derive(Clone, Debug)]
pub struct SceneLights {
    pub ambient: AmbientLight,
    pub directional: Vec<DirectionalLight>,
    pub point: Vec<PointLight>,
    pub spot: Vec<SpotLight>,
}

impl SceneLights {
    pub fn new() -> Self {
        Self {
            ambient: AmbientLight::default(),
            directional: Vec::new(),
            point: Vec::new(),
            spot: Vec::new(),
        }
    }

    pub fn with_basic_directional() -> Self {
        let mut lights = Self::new();
        lights.directional.push(DirectionalLight::default());
        lights
    }

    pub fn set_ambient_color(&mut self, color: Vec3, intensity: f32) {
        self.ambient.color = color;
        self.ambient.intensity = intensity;
    }

    pub fn clear_directional(&mut self) {
        self.directional.clear();
    }

    pub fn clear_point(&mut self) {
        self.point.clear();
    }

    pub fn clear_spot(&mut self) {
        self.spot.clear();
    }

    pub fn add_directional(&mut self, light: DirectionalLight) {
        if self.directional.len() < MAX_DIRECTIONAL_LIGHTS {
            self.directional.push(light);
        }
    }

    pub fn add_point(&mut self, light: PointLight) {
        if self.point.len() < MAX_POINT_LIGHTS {
            self.point.push(light);
        }
    }

    pub fn add_spot(&mut self, light: SpotLight) {
        if self.spot.len() < MAX_SPOT_LIGHTS {
            self.spot.push(light);
        }
    }

    pub fn to_uniform(&self) -> LightUniform {
        let mut uniform = LightUniform::default();
        uniform.ambient = AmbientLightRaw::from(&self.ambient);

        for (dst, src) in uniform
            .directional
            .iter_mut()
            .zip(self.directional.iter().take(MAX_DIRECTIONAL_LIGHTS))
        {
            *dst = DirectionalLightRaw::from(src);
        }
        for (dst, src) in uniform
            .point
            .iter_mut()
            .zip(self.point.iter().take(MAX_POINT_LIGHTS))
        {
            *dst = PointLightRaw::from(src);
        }
        for (dst, src) in uniform
            .spot
            .iter_mut()
            .zip(self.spot.iter().take(MAX_SPOT_LIGHTS))
        {
            *dst = SpotLightRaw::from(src);
        }

        uniform.counts = [
            self.directional.len().min(MAX_DIRECTIONAL_LIGHTS) as u32,
            self.point.len().min(MAX_POINT_LIGHTS) as u32,
            self.spot.len().min(MAX_SPOT_LIGHTS) as u32,
            0,
        ];

        uniform
    }
}

impl Default for SceneLights {
    fn default() -> Self {
        let mut lights = Self::with_basic_directional();
        lights.set_ambient_color(Vec3::splat(0.2), 1.0);
        lights
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightUniform {
    pub ambient: AmbientLightRaw,
    pub directional: [DirectionalLightRaw; MAX_DIRECTIONAL_LIGHTS],
    pub point: [PointLightRaw; MAX_POINT_LIGHTS],
    pub spot: [SpotLightRaw; MAX_SPOT_LIGHTS],
    /// x: directional count, y: point count, z: spot count, w reserved.
    pub counts: [u32; 4],
}

impl LightUniform {
    pub fn empty() -> Self {
        Self::default()
    }
}

impl Default for LightUniform {
    fn default() -> Self {
        Self {
            ambient: AmbientLightRaw::default(),
            directional: [DirectionalLightRaw::default(); MAX_DIRECTIONAL_LIGHTS],
            point: [PointLightRaw::default(); MAX_POINT_LIGHTS],
            spot: [SpotLightRaw::default(); MAX_SPOT_LIGHTS],
            counts: [0; 4],
        }
    }
}
