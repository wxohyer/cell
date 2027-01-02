/// 按求解顺序拼接 WGSL，压力缓冲片段的 f16 声明放在最前。
pub const FLUID_SOURCE: &str = concat!(
    include_str!("shaders/fluid-pressure-buffers.wgsl"),
    "\n",
    include_str!("shaders/bricks.wgsl"),
    "\n",
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/tiles.wgsl"),
    "\n",
    include_str!("shaders/solids.wgsl"),
    "\n",
    include_str!("shaders/flame-common.wgsl"),
    "\n",
    include_str!("shaders/fluid-common.wgsl"),
    "\n",
    include_str!("shaders/fluid-sampling.wgsl"),
    "\n",
    include_str!("shaders/fluid-sources.wgsl"),
    "\n",
    include_str!("shaders/fluid-advection.wgsl"),
    "\n",
    include_str!("shaders/fluid-velocity-transport.wgsl"),
    "\n",
    include_str!("shaders/fluid-forces.wgsl"),
    "\n",
    include_str!("shaders/fluid-scalar-transport.wgsl"),
    "\n",
    include_str!("shaders/fluid-field-evolution.wgsl"),
    "\n",
    include_str!("shaders/fluid-content.wgsl"),
    "\n",
    include_str!("shaders/fluid-allocation.wgsl"),
    "\n",
    include_str!("shaders/fluid-zeroing.wgsl"),
    "\n",
    include_str!("shaders/fluid-pool-growth.wgsl"),
    "\n",
    include_str!("shaders/smoke.wgsl"),
    "\n",
    include_str!("shaders/particle-advection.wgsl"),
    "\n",
    include_str!("shaders/force-fields.wgsl"),
    "\n",
    include_str!("shaders/fluid-trail-seed.wgsl"),
    "\n",
);

/// 关闭标量修正时，仅速度对流使用供体缓冲。
pub fn fluid_first_order_source() -> String {
    FLUID_SOURCE.replacen(
        "var outputScalarDonors: texture_storage_3d<rgba32uint, write>",
        "var outputScalarDonors: texture_storage_3d<r32uint, write>",
        1,
    )
}

/// Shared sparse addresses for consumers of the encoded camera volume.
pub const VOLUME_ADDRESSES: &str = concat!(
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/volume-bricks.wgsl"),
);

use std::borrow::Cow;

/// 原生适配器支持 `r16float`/`rg16float` 存储纹理；WebGPU 仅保证核心格式 `rgba16float`。
pub fn supports_narrow_float_storage(device: &wgpu::Device) -> bool {
    device
        .features()
        .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
}

pub fn r16_storage_format(device: &wgpu::Device) -> wgpu::TextureFormat {
    if supports_narrow_float_storage(device) {
        wgpu::TextureFormat::R16Float
    } else {
        wgpu::TextureFormat::Rgba16Float
    }
}

pub fn rg16_storage_format(device: &wgpu::Device) -> wgpu::TextureFormat {
    if supports_narrow_float_storage(device) {
        wgpu::TextureFormat::Rg16Float
    } else {
        wgpu::TextureFormat::Rgba16Float
    }
}

/// 当设备不支持窄半精度存储纹理时，将 WGSL 中的 `r16float`/`rg16float` 存储纹理声明回退为 `rgba16float`。
pub fn adapt_storage_formats_wgsl(source: &str, narrow_float_storage: bool) -> Cow<'_, str> {
    if narrow_float_storage {
        return Cow::Borrowed(source);
    }
    Cow::Owned(
        source
            .replace(
                "texture_storage_3d<r16float, write>",
                "texture_storage_3d<rgba16float, write>",
            )
            .replace(
                "texture_storage_3d<r16float,write>",
                "texture_storage_3d<rgba16float, write>",
            )
            .replace(
                "texture_storage_3d<rg16float, write>",
                "texture_storage_3d<rgba16float, write>",
            )
            .replace(
                "texture_storage_3d<rg16float,write>",
                "texture_storage_3d<rgba16float, write>",
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webgpu_fallback_replaces_narrow_float_storage_textures() {
        let fluid = adapt_storage_formats_wgsl(FLUID_SOURCE, false);
        assert!(!fluid.contains("texture_storage_3d<r16float"));
        assert!(!fluid.contains("texture_storage_3d<rg16float"));
        assert!(fluid.contains("var outputExpansion: texture_storage_3d<rgba16float, write>"));
        assert!(fluid.contains("var secondSmoke: texture_storage_3d<rgba16float, write>"));
        assert!(fluid.contains("var thirdSmoke: texture_storage_3d<rgba16float, write>"));

        let lighting = adapt_storage_formats_wgsl(include_str!("shaders/lighting.wgsl"), false);
        assert!(!lighting.contains("texture_storage_3d<r16float"));
        assert!(!lighting.contains("texture_storage_3d<rg16float"));
        assert!(lighting.contains("var occupancyOutput: texture_storage_3d<rgba16float, write>"));
        assert!(lighting.contains("var renderSmokeOutput: texture_storage_3d<rgba16float, write>"));

        let shadow = adapt_storage_formats_wgsl(include_str!("shaders/smoke-shadow.wgsl"), false);
        assert!(!shadow.contains("texture_storage_3d<r16float"));
        assert!(shadow.contains("var atlas: texture_storage_3d<rgba16float, write>"));

        assert!(matches!(
            adapt_storage_formats_wgsl(FLUID_SOURCE, true),
            Cow::Borrowed(_)
        ));
    }
}
