use math::Vec3;

/// Describes a high dynamic range environment map set used for image based lighting.
#[derive(Clone, Debug, Default)]
pub struct HdrEnvironment {
    /// Path or identifier of the diffuse irradiance map.
    pub diffuse_map: Option<String>,
    /// Path or identifier of the specular pre-filtered map.
    pub specular_map: Option<String>,
    /// Path or identifier of the BRDF integration lookup texture.
    pub brdf_lut: Option<String>,
    /// Scalar multiplier applied to the diffuse irradiance contribution.
    pub diffuse_intensity: f32,
    /// Scalar multiplier applied to the specular radiance contribution.
    pub specular_intensity: f32,
}

impl HdrEnvironment {
    /// Returns true if at least one texture is provided.
    pub fn is_valid(&self) -> bool {
        self.diffuse_map.is_some() || self.specular_map.is_some() || self.brdf_lut.is_some()
    }
}

/// Simple constant ambient light with optional HDR image based lighting information.
#[derive(Clone, Debug)]
pub struct AmbientLight {
    pub color: Vec3,
    pub intensity: f32,
    pub environment: Option<HdrEnvironment>,
}

impl AmbientLight {
    pub fn new(color: Vec3, intensity: f32) -> Self {
        Self {
            color,
            intensity,
            environment: None,
        }
    }

    pub fn with_environment(mut self, environment: HdrEnvironment) -> Self {
        self.environment = Some(environment);
        self
    }
}

impl Default for AmbientLight {
    fn default() -> Self {
        Self {
            color: Vec3::splat(0.2),
            intensity: 1.0,
            environment: None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct AmbientLightRaw {
    /// xyz: color, w: scalar intensity.
    pub color_intensity: [f32; 4],
    /// x: diffuse ibl intensity, y: specular ibl intensity, z/w reserved.
    pub ibl: [f32; 4],
}

impl From<&AmbientLight> for AmbientLightRaw {
    fn from(light: &AmbientLight) -> Self {
        let mut raw = Self {
            color_intensity: [light.color.x, light.color.y, light.color.z, light.intensity],
            ibl: [0.0, 0.0, 0.0, 0.0],
        };

        if let Some(environment) = &light.environment {
            raw.ibl = [
                environment.diffuse_intensity,
                environment.specular_intensity,
                if environment.is_valid() { 1.0 } else { 0.0 },
                0.0,
            ];
        }

        raw
    }
}
