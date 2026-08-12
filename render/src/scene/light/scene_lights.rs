use super::{
    AmbientLightRaw, DirectionalLightRaw, MAX_DIRECTIONAL_LIGHTS, MAX_POINT_LIGHTS,
    MAX_SPOT_LIGHTS, PointLightRaw, SpotLightRaw, ambient::AmbientLight,
    directional::DirectionalLight, light_uniform::LightUniform, point::PointLight, spot::SpotLight,
};
use math::Vec3;

/// 管理场景中所有灯光的集合。
#[derive(Clone, Debug)]
pub struct SceneLights {
    /// 环境光数据。
    pub ambient: AmbientLight,
    /// 平行光集合。
    pub directional: Vec<DirectionalLight>,
    /// 点光源集合。
    pub point: Vec<PointLight>,
    /// 聚光灯集合。
    pub spot: Vec<SpotLight>,
}

impl SceneLights {
    /// 创建空灯光集合。
    pub fn new() -> Self {
        Self {
            ambient: AmbientLight::default(),
            directional: Vec::new(),
            point: Vec::new(),
            spot: Vec::new(),
        }
    }

    /// 创建带一盏基础平行光的集合。
    pub fn with_basic_directional() -> Self {
        let mut lights = Self::new();
        lights.directional.push(DirectionalLight::default());
        lights
    }

    /// 设置环境光颜色与强度。
    pub fn set_ambient_color(&mut self, color: Vec3, intensity: f32) {
        self.ambient.color = color;
        self.ambient.intensity = intensity;
    }

    /// 清空所有平行光。
    pub fn clear_directional(&mut self) {
        self.directional.clear();
    }

    /// 清空所有点光源。
    pub fn clear_point(&mut self) {
        self.point.clear();
    }

    /// 清空所有聚光灯。
    pub fn clear_spot(&mut self) {
        self.spot.clear();
    }

    /// 添加新的平行光，受最大数量限制。
    pub fn add_directional(&mut self, light: DirectionalLight) {
        if self.directional.len() < MAX_DIRECTIONAL_LIGHTS {
            self.directional.push(light);
        }
    }

    /// 添加新的点光源，受最大数量限制。
    pub fn add_point(&mut self, light: PointLight) {
        if self.point.len() < MAX_POINT_LIGHTS {
            self.point.push(light);
        }
    }

    /// 添加新的聚光灯，受最大数量限制。
    pub fn add_spot(&mut self, light: SpotLight) {
        if self.spot.len() < MAX_SPOT_LIGHTS {
            self.spot.push(light);
        }
    }

    /// 转换为 GPU Uniform 结构。
    pub fn to_uniform(&self) -> LightUniform {
        let mut uniform = LightUniform {
            ambient: AmbientLightRaw::from(&self.ambient),
            ..LightUniform::default()
        };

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
