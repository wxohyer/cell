use math::Vec3;

/// Localized light source with attenuation over distance.
#[derive(Clone, Debug)]
pub struct PointLight {
    pub position: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub radius: f32,
}

impl PointLight {
    pub fn new(position: Vec3, color: Vec3, intensity: f32) -> Self {
        Self {
            position,
            color,
            intensity,
            range: 10.0,
            radius: 0.0,
        }
    }

    pub fn with_range(mut self, range: f32) -> Self {
        self.range = range.max(0.001);
        self
    }

    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.5, 0.0),
            color: Vec3::splat(1.0),
            intensity: 50.0,
            range: 15.0,
            radius: 0.0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PointLightRaw {
    pub position: [f32; 4],
    pub color_intensity: [f32; 4],
    /// x: range, y: inverse range, z: radius, w reserved.
    pub falloff: [f32; 4],
}

impl From<&PointLight> for PointLightRaw {
    fn from(light: &PointLight) -> Self {
        let inverse_range = if light.range <= 0.001 {
            0.0
        } else {
            1.0 / light.range
        };
        Self {
            position: [light.position.x, light.position.y, light.position.z, 1.0],
            color_intensity: [light.color.x, light.color.y, light.color.z, light.intensity],
            falloff: [light.range, inverse_range, light.radius, 0.0],
        }
    }
}
