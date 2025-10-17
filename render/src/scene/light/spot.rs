use math::Vec3;

/// Conical light source with angle falloff.
#[derive(Clone, Debug)]
pub struct SpotLight {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub inner_angle: f32,
    pub outer_angle: f32,
}

impl SpotLight {
    pub fn new(position: Vec3, direction: Vec3, color: Vec3, intensity: f32) -> Self {
        Self {
            position,
            direction,
            color,
            intensity,
            range: 20.0,
            inner_angle: 0.35,
            outer_angle: 0.6,
        }
    }

    pub fn with_angles(mut self, inner: f32, outer: f32) -> Self {
        self.inner_angle = inner;
        self.outer_angle = outer.max(inner + 0.001);
        self
    }

    pub fn with_range(mut self, range: f32) -> Self {
        self.range = range.max(0.001);
        self
    }
}

impl Default for SpotLight {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 4.0, 0.0),
            direction: Vec3::new(0.0, -1.0, 0.0),
            color: Vec3::new(1.0, 0.95, 0.85),
            intensity: 80.0,
            range: 25.0,
            inner_angle: 0.25,
            outer_angle: 0.55,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpotLightRaw {
    pub position: [f32; 4],
    pub direction: [f32; 4],
    pub color_intensity: [f32; 4],
    /// x: cos(inner), y: cos(outer), z: range, w: inverse range
    pub angles: [f32; 4],
}

impl From<&SpotLight> for SpotLightRaw {
    fn from(light: &SpotLight) -> Self {
        let cos_inner = (light.inner_angle * 0.5).cos();
        let cos_outer = (light.outer_angle * 0.5).cos();
        let inv_range = if light.range <= 0.001 {
            0.0
        } else {
            1.0 / light.range
        };
        Self {
            position: [light.position.x, light.position.y, light.position.z, 1.0],
            direction: [light.direction.x, light.direction.y, light.direction.z, 1.0],
            color_intensity: [light.color.x, light.color.y, light.color.z, light.intensity],
            angles: [cos_inner, cos_outer, light.range, inv_range],
        }
    }
}
