//! 稀疏流体、多级压力和体积渲染着色器的绑定约定。

pub const FLUID_KERNELS: &[(&str, &[u32])] = &[
    (
        "advectVelocityWithBounds",
        &[0, 1, 6, 8, 13, 19, 29, 37, 63, 64, 65, 66, 71],
    ),
    (
        "correctVelocity",
        &[0, 1, 3, 5, 6, 8, 20, 21, 37, 63, 64, 65, 66, 71],
    ),
    ("computeCurl", &[0, 1, 6, 37, 63, 64, 65, 66]),
    (
        "applyForces",
        &[
            0, 1, 2, 3, 6, 8, 9, 11, 12, 26, 27, 30, 31, 37, 63, 64, 65, 66, 70, 71, 73,
        ],
    ),
    (
        "computeDivergence",
        &[0, 1, 7, 8, 10, 15, 25, 37, 63, 64, 65, 66, 71],
    ),
    ("project", &[0, 1, 4, 6, 10, 25, 37, 63, 64, 65, 66, 71]),
    (
        "evolveFields",
        &[
            0, 1, 2, 3, 5, 6, 8, 9, 16, 22, 23, 26, 27, 36, 37, 63, 64, 65, 66, 70, 71,
        ],
    ),
    ("advectScalars", &[0, 1, 2, 6, 8, 13, 37, 63, 64, 65, 66, 71]),
    ("exportScalars", &[0, 4, 6, 37, 63, 64, 65, 66]),
    (
        "advectSmoke",
        &[0, 1, 8, 13, 16, 37, 63, 64, 65, 66, 71, 73],
    ),
    (
        "evolveSmoke",
        &[0, 1, 2, 3, 5, 8, 16, 36, 37, 63, 64, 65, 66, 71, 73],
    ),
    ("zeroSmokeBricks", &[0, 16, 49, 63, 64, 65, 66, 74, 75]),
    ("buildBricks", &[0, 9, 26, 36, 39, 45, 57, 63, 64, 70]),
    ("scanBlockRanks", &[0, 57]),
    ("freeBricks", &[0, 39, 45, 46, 47, 48, 57]),
    ("allocateBricks", &[0, 36, 39, 41, 45, 46, 47, 48, 57, 69]),
    ("linkBricks", &[0, 63, 64, 65, 67]),
    ("buildSolids", &[0, 10, 25, 49, 63, 65, 70, 72]),
    ("finishBricks", &[0, 41, 43, 47, 48, 57]),
    (
        "zeroVelocityBricks",
        &[0, 6, 7, 49, 58, 59, 60, 61, 63, 64, 65, 66],
    ),
    ("zeroFieldBricks", &[0, 6, 16, 49, 58, 59, 63, 64, 65, 66]),
    ("growFreeList", &[46, 47, 51]),
    (
        "advectParticles",
        &[0, 1, 8, 63, 64, 65, 66, 76, 77, 78, 79],
    ),
    (
        "seedTrailFields",
        &[0, 6, 11, 12, 36, 37, 63, 64, 65, 66, 71, 80, 81],
    ),
    (
        "seedTrailVelocity",
        &[0, 6, 11, 12, 37, 63, 64, 65, 66, 71, 80, 81],
    ),
    (
        "seedTrailSmoke",
        &[0, 11, 12, 16, 36, 37, 63, 64, 65, 66, 71, 80, 81],
    ),
];
pub const PRESSURE_KERNELS: &[(&str, &[u32])] = &[
    ("initializePressure", &[0, 2, 4, 6, 8, 12, 63, 64, 65, 66]),
    ("warmStartPressure", &[0, 1, 2, 4, 6, 8, 12, 63, 64, 65, 66]),
    ("relaxBricks", &[0, 1, 2, 4, 6, 8, 12, 63, 64, 65, 66]),
    ("relaxCoarseBricks", &[0, 1, 2, 4, 6, 8, 12, 63, 64, 65, 66]),
    ("relaxTiles", &[0, 1, 2, 4, 6, 8, 63, 64, 65, 66]),
    ("relaxCoarse", &[0, 1, 2, 4, 6, 8, 63, 64, 65, 66]),
    (
        "restrictBricks",
        &[0, 1, 2, 4, 6, 8, 9, 11, 12, 63, 64, 65, 66],
    ),
    ("restrictTiles", &[0, 1, 2, 4, 6, 8, 9, 11, 63, 64, 65, 66]),
    (
        "prolongateBricks",
        &[0, 1, 3, 4, 6, 8, 9, 12, 63, 64, 65, 66],
    ),
    (
        "prolongateCoarseBricks",
        &[0, 1, 3, 4, 6, 8, 9, 12, 63, 64, 65, 66],
    ),
    ("prolongateTiles", &[0, 1, 3, 4, 6, 8, 9, 63, 64, 65, 66]),
    ("buildBrickTopology", &[0, 6, 10, 12, 63, 64, 65, 66, 71]),
    ("buildTileTopology", &[0, 6, 10, 63, 64, 65, 66, 71]),
];
pub const LIGHTING_KERNELS: &[(&str, &[u32])] = &[
    ("exportPages", &[5, 10, 12, 13]),
    ("smoothSmoke", &[0, 1, 2, 7, 8, 9, 10, 12, 13, 14, 31, 32]),
    (
        "smoothCoarseSmoke",
        &[0, 1, 2, 8, 9, 10, 12, 13, 14, 17, 31, 32],
    ),
    ("buildOccupancy", &[0, 1, 4, 8, 9, 10, 12, 13, 14]),
    (
        "buildLighting",
        &[
            0, 1, 2, 3, 8, 9, 10, 11, 12, 13, 14, 18, 19, 20, 21, 22, 23, 24,
        ],
    ),
    (
        "lightFresh",
        &[
            0, 1, 2, 3, 6, 8, 9, 10, 11, 12, 13, 18, 19, 20, 21, 22, 23, 24,
        ],
    ),
];
pub const SCENE_LIGHT_KERNELS: &[(&str, &[u32])] =
    &[("collectLights", &[0, 1, 2, 8, 11, 12, 13, 14, 15, 16])];

use wgpu::{
    BindGroupLayoutEntry, BindingType, BufferBindingType, SamplerBindingType, ShaderStages,
    StorageTextureAccess, TextureFormat, TextureSampleType, TextureViewDimension,
};

fn buffer(ty: BufferBindingType) -> BindingType {
    BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn texture(sample_type: TextureSampleType, view_dimension: TextureViewDimension) -> BindingType {
    BindingType::Texture {
        sample_type,
        view_dimension,
        multisampled: false,
    }
}

fn storage_texture(format: TextureFormat, view_dimension: TextureViewDimension) -> BindingType {
    BindingType::StorageTexture {
        access: StorageTextureAccess::WriteOnly,
        format,
        view_dimension,
    }
}

fn entry(binding: u32, ty: BindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

/// 一阶标量对流使用单通道供体纹理，其他格式与 WGSL 声明一致。
pub fn fluid_binding_layout(
    binding: u32,
    scalar_correction: bool,
    narrow_float_storage: bool,
) -> BindGroupLayoutEntry {
    use TextureFormat::*;
    use TextureViewDimension::{D2, D3};
    let ty = match binding {
        0 | 22 | 51 | 79 | 81 => buffer(BufferBindingType::Uniform),
        4 | 9 | 10 | 23 | 25 | 26 | 27 | 30 | 31 | 37 | 49 | 70 | 71 | 76 | 77 | 80 => {
            buffer(BufferBindingType::Storage { read_only: true })
        }
        7 | 36 | 39 | 41 | 43 | 45 | 46 | 47 | 48 | 57 | 60 | 61 | 72 | 78 => {
            buffer(BufferBindingType::Storage { read_only: false })
        }
        8 | 12 => BindingType::Sampler(SamplerBindingType::Filtering),
        6 | 19 | 29 | 58 | 59 => storage_texture(Rgba16Float, D3),
        13 => storage_texture(
            if scalar_correction {
                Rgba32Uint
            } else {
                R32Uint
            },
            D3,
        ),
        16 | 74 | 75 => storage_texture(
            if narrow_float_storage {
                R16Float
            } else {
                Rgba16Float
            },
            D3,
        ),
        67 => storage_texture(Rgba32Sint, D2),
        69 => storage_texture(R32Sint, D2),
        63..=66 => texture(TextureSampleType::Sint, D2),
        5 => texture(TextureSampleType::Uint, D3),
        _ => texture(TextureSampleType::Float { filterable: true }, D3),
    };
    entry(binding, ty)
}

/// 压力层与砖块目录共享整型索引纹理。
pub fn pressure_binding_layout(binding: u32) -> BindGroupLayoutEntry {
    let ty = match binding {
        0 | 6 => buffer(BufferBindingType::Uniform),
        4 | 10 | 11 => buffer(BufferBindingType::Storage { read_only: false }),
        63..=66 => texture(TextureSampleType::Sint, TextureViewDimension::D2),
        _ => buffer(BufferBindingType::Storage { read_only: true }),
    };
    entry(binding, ty)
}

/// 页表和包围盒使用非过滤的浮点纹理。
pub fn render_binding_layout(
    binding: u32,
    narrow_float_storage: bool,
) -> Option<BindGroupLayoutEntry> {
    use TextureFormat::*;
    use TextureViewDimension::{D2, D3};
    let ty = match binding {
        22 => texture(TextureSampleType::Depth, D2),
        23 => texture(TextureSampleType::Depth, TextureViewDimension::D2Array),
        24 => BindingType::Sampler(SamplerBindingType::Comparison),
        0 | 18 | 19 => buffer(BufferBindingType::Uniform),
        16 => buffer(BufferBindingType::Storage { read_only: false }),
        6 | 12 | 13 | 14 | 15 => buffer(BufferBindingType::Storage { read_only: true }),
        2 => BindingType::Sampler(SamplerBindingType::Filtering),
        3 | 7 => storage_texture(Rgba16Float, D3),
        4 => storage_texture(
            if narrow_float_storage {
                Rg16Float
            } else {
                Rgba16Float
            },
            D3,
        ),
        5 => storage_texture(R32Float, D2),
        17 => storage_texture(
            if narrow_float_storage {
                R16Float
            } else {
                Rgba16Float
            },
            D3,
        ),
        32 => buffer(BufferBindingType::Uniform),
        1 | 8 | 20 | 21 | 31 => texture(TextureSampleType::Float { filterable: true }, D3),
        9 | 10 => texture(TextureSampleType::Float { filterable: false }, D2),
        11 => texture(TextureSampleType::Float { filterable: true }, D2),
        _ => return None,
    };
    Some(entry(binding, ty))
}

/// 为体积渲染计算阶段创建显式布局，保留着色器原有的绑定编号。
pub fn render_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    entry_point: &str,
    bindings: &[u32],
) -> anyhow::Result<wgpu::ComputePipeline> {
    let narrow_float_storage = super::shader_sources::supports_narrow_float_storage(device);
    let entries = bindings
        .iter()
        .map(|&binding| {
            render_binding_layout(binding, narrow_float_storage)
                .ok_or_else(|| anyhow::anyhow!("未知体积渲染绑定 {binding}"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(entry_point),
        entries: &entries,
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(entry_point),
        bind_group_layouts: &[Some(&group_layout)],
        immediate_size: 0,
    });
    Ok(
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry_point),
            layout: Some(&layout),
            module: shader,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache: None,
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_fall_back_to_rgba16float_without_narrow_storage_feature() {
        for binding in [16, 74, 75] {
            assert_eq!(
                fluid_binding_layout(binding, true, false).ty,
                storage_texture(TextureFormat::Rgba16Float, TextureViewDimension::D3)
            );
            assert_eq!(
                fluid_binding_layout(binding, true, true).ty,
                storage_texture(TextureFormat::R16Float, TextureViewDimension::D3)
            );
        }
        assert_eq!(
            render_binding_layout(4, false).unwrap().ty,
            storage_texture(TextureFormat::Rgba16Float, TextureViewDimension::D3)
        );
        assert_eq!(
            render_binding_layout(4, true).unwrap().ty,
            storage_texture(TextureFormat::Rg16Float, TextureViewDimension::D3)
        );
        assert_eq!(
            render_binding_layout(17, false).unwrap().ty,
            storage_texture(TextureFormat::Rgba16Float, TextureViewDimension::D3)
        );
        assert_eq!(
            render_binding_layout(17, true).unwrap().ty,
            storage_texture(TextureFormat::R16Float, TextureViewDimension::D3)
        );
    }
}
