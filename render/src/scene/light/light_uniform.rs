use super::{
    AmbientLightRaw, DirectionalLightRaw, MAX_DIRECTIONAL_LIGHTS, MAX_POINT_LIGHTS,
    MAX_SPOT_LIGHTS, PointLightRaw, SpotLightRaw,
};

/// 与 shader 对接的灯光 Uniform 结构体。
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightUniform {
    /// 环境光数据。
    pub ambient: AmbientLightRaw,
    /// 平行光 Uniform 数组。
    pub directional: [DirectionalLightRaw; MAX_DIRECTIONAL_LIGHTS],
    /// 点光源 Uniform 数组。
    pub point: [PointLightRaw; MAX_POINT_LIGHTS],
    /// 聚光灯 Uniform 数组。
    pub spot: [SpotLightRaw; MAX_SPOT_LIGHTS],
    /// x: 平行光数量, y: 点光数量, z: 聚光数量, w 保留。
    pub counts: [u32; 4],
}

impl LightUniform {
    /// 创建一个空的灯光 Uniform。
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
