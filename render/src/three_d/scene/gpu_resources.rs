//! 3D 场景 GPU 资源上传、绑定组布局、内置占位资源与采样器构建。

use super::*;

pub(super) fn wrap(mode: WrapMode) -> wgpu::AddressMode {
    match mode {
        WrapMode::Repeat => wgpu::AddressMode::Repeat,
        WrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    }
}
pub(super) fn filter(mode: FilterMode) -> wgpu::FilterMode {
    match mode {
        FilterMode::Nearest => wgpu::FilterMode::Nearest,
        FilterMode::Linear => wgpu::FilterMode::Linear,
    }
}
pub(super) fn uniform_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    size: u64,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(size),
        },
        count: None,
    }
}
pub(super) fn decoded_max_joint(decoded: &DecodedPrimitive) -> Option<u16> {
    decoded
        .joints
        .as_ref()
        .and_then(|joints| joints.iter().flatten().copied().max())
}
pub(super) fn validate_joint_context(
    model: &ModelAsset,
    max_joint: Option<u16>,
) -> Result<(), StaticRenderError> {
    if max_joint.is_some_and(|joint| {
        usize::from(joint)
            >= model
                .skinning
                .as_ref()
                .map_or(0, |skin| skin.skeleton.joints.len())
    }) {
        return Err(AssetError::Invalid("joint index in current model context").into());
    }
    Ok(())
}
impl Vertex {
    pub(in crate::three_d) fn from_decoded(decoded: &DecodedPrimitive, i: usize) -> Self {
        let position = decoded.positions[i];
        Self {
            position,
            normal: decoded.normals.as_ref().map_or([0.; 3], |v| v[i]),
            tangent: decoded.tangents.as_ref().map_or([0.; 4], |v| v[i]),
            color: decoded.colors.as_ref().map_or([1.; 4], |colors| colors[i]),
            uv: std::array::from_fn(|set| decoded.texcoords.get(set).map_or([0.; 2], |uv| uv[i])),
        }
    }
}
pub(super) fn upload_geometry(
    device: &wgpu::Device,
    decoded: &DecodedPrimitive,
    center: [f64; 3],
    bytes: u64,
) -> Geometry {
    let vertices: Vec<_> = decoded
        .positions
        .iter()
        .enumerate()
        .map(|(i, _)| Vertex::from_decoded(decoded, i))
        .collect();
    let skin_vertices: Vec<_> = decoded
        .positions
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let joints = decoded.joints.as_ref().map_or([0; 4], |v| v[i]);
            let weights = decoded.weights.as_ref().map_or([1., 0., 0., 0.], |v| v[i]);
            SkinVertex {
                influences: std::array::from_fn(|lane| {
                    let joint = u32::from(joints[lane]);
                    let weight = (weights[lane].clamp(0., 1.) * 65535.).round() as u32;
                    joint | (weight << 16)
                }),
            }
        })
        .collect();
    Geometry {
        vertices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.vertices"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        )),
        skin_vertices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.skin-vertices"),
                contents: bytemuck::cast_slice(&skin_vertices),
                usage: wgpu::BufferUsages::VERTEX,
            },
        )),
        indices: GeometryBuffer::whole(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("render.three_d.geometry.indices"),
                contents: bytemuck::cast_slice(&decoded.indices),
                usage: wgpu::BufferUsages::INDEX,
            },
        )),
        wire_indices: None,
        index_count: decoded.indices.len() as u32,
        uv_sets: decoded.texcoords.len(),
        center,
        max_joint_index: decoded_max_joint(decoded),
        bounds: Bounds {
            min: std::array::from_fn(|i| {
                decoded
                    .positions
                    .iter()
                    .map(|p| f64::from(p[i]))
                    .fold(f64::INFINITY, f64::min)
            }),
            max: std::array::from_fn(|i| {
                decoded
                    .positions
                    .iter()
                    .map(|p| f64::from(p[i]))
                    .fold(f64::NEG_INFINITY, f64::max)
            }),
        },
        bytes,
    }
}

pub(super) fn upload_skin_palette(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    values: &[[[f32; 4]; 4]],
) -> SkinPalette {
    let matrices = std::array::from_fn(|index| values.get(index).copied().unwrap_or([[0.; 4]; 4]));
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.three_d.skin.palette"),
        contents: bytemuck::bytes_of(&SkinPaletteUniform { matrices }),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("render.three_d.skin.palette.binding"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    SkinPalette {
        _uniform: uniform,
        bind_group,
        allocation: None,
    }
}

pub(super) fn upload_managed_skin_palette(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    values: &[[[f32; 4]; 4]],
    mut reservation: Reservation,
) -> Result<SkinPalette, StaticRenderError> {
    let mut palette = upload_skin_palette(device, layout, values);
    match reservation.try_commit() {
        Ok(lease) => palette.allocation = Some(lease),
        Err(error) => {
            drop(palette);
            return Err(error.into());
        }
    }
    Ok(palette)
}

pub(in super::super) fn vertex_bytes() -> usize {
    std::mem::size_of::<Vertex>()
}
pub(in super::super) fn skin_vertex_bytes() -> usize {
    std::mem::size_of::<SkinVertex>()
}

pub(in super::super) struct StaticLayouts {
    pub view: wgpu::BindGroupLayout,
    pub material: wgpu::BindGroupLayout,
    pub hdr: wgpu::BindGroupLayout,
    pub skin: wgpu::BindGroupLayout,
    pub environment: wgpu::BindGroupLayout,
}
pub(in super::super) fn create_layouts(device: &wgpu::Device) -> StaticLayouts {
    let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.camera.layout"),
        entries: &[
            uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                super::super::lighting::CAMERA_BYTES,
            ),
            super::super::studio_environment::layout_entries()[0],
            super::super::studio_environment::layout_entries()[1],
            super::super::studio_environment::layout_entries()[2],
            super::super::studio_environment::layout_entries()[3],
            super::super::studio_environment::layout_entries()[4],
        ],
    });
    let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.material.layout"),
        entries: &[
            uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                std::mem::size_of::<MaterialUniform>() as u64,
            ),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 9,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 10,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 11,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 12,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 13,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 14,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let hdr_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.hdr.layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    });
    let skin_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("render.three_d.skin.layout"),
        entries: &[uniform_entry(
            0,
            wgpu::ShaderStages::VERTEX,
            std::mem::size_of::<SkinPaletteUniform>() as u64,
        )],
    });
    StaticLayouts {
        view: view_layout,
        material: material_layout,
        hdr: hdr_layout,
        skin: skin_layout,
        environment: super::super::environment::layout(device),
    }
}
pub(in super::super) struct Builtins {
    pub white: Texture,
    pub black_studio: super::super::studio_environment::StudioTextures,
    pub identity_skin: Arc<SkinPalette>,
}
pub(in super::super) const BUILTIN_BYTES: u64 =
    100 + std::mem::size_of::<SkinPaletteUniform>() as u64;
pub(in super::super) fn create_builtins(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    skin_layout: &wgpu::BindGroupLayout,
) -> Builtins {
    let white = upload_texture(
        device,
        queue,
        &[DecodedTextureMip {
            width: 1,
            height: 1,
            pixels: cell_3d::asset::TexturePixels::Rgba8Unorm(vec![255; 4]),
        }],
    );
    let identity = SkinPaletteUniform {
        matrices: std::array::from_fn(|index| {
            if index == 0 {
                [
                    [1., 0., 0., 0.],
                    [0., 1., 0., 0.],
                    [0., 0., 1., 0.],
                    [0., 0., 0., 1.],
                ]
            } else {
                [[0.; 4]; 4]
            }
        }),
    };
    let identity_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("render.three_d.skin.identity"),
        contents: bytemuck::bytes_of(&identity),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let identity_skin = Arc::new(SkinPalette {
        allocation: None,
        bind_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.skin.identity.binding"),
            layout: skin_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: identity_uniform.as_entire_binding(),
            }],
        }),
        _uniform: identity_uniform,
    });
    Builtins {
        white,
        identity_skin,
        black_studio: super::super::studio_environment::StudioTextures::new(device, queue, false),
    }
}

pub(super) fn sampler_signature(
    sampler: Option<Sampler>,
    mips: u32,
) -> (PhysicalKey, Sampler, u32) {
    let sampler = sampler.unwrap_or(Sampler {
        wrap_u: WrapMode::Repeat,
        wrap_v: WrapMode::Repeat,
        min: FilterMode::Linear,
        mag: FilterMode::Linear,
        mip: None,
    });
    let wrap_key = |m| match m {
        WrapMode::Repeat => 0,
        WrapMode::ClampToEdge => 1,
        WrapMode::MirroredRepeat => 2,
    };
    let filter_key = |m| match m {
        FilterMode::Nearest => 0,
        FilterMode::Linear => 1,
    };
    let lod = if sampler.mip.is_some() { mips - 1 } else { 0 };
    let signature = wrap_key(sampler.wrap_u)
        | (wrap_key(sampler.wrap_v) << 2)
        | (filter_key(sampler.min) << 4)
        | (filter_key(sampler.mag) << 5)
        | (u64::from(matches!(sampler.mip, Some(FilterMode::Linear))) << 6)
        | (u64::from(lod) << 8);
    (super::super::auxiliary::key(11, signature), sampler, lod)
}
pub(super) fn create_sampler(
    device: &wgpu::Device,
    sampler: Sampler,
    lod: u32,
) -> super::super::auxiliary::StaticSampler {
    super::super::auxiliary::StaticSampler(device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("render.three_d.shared-sampler"),
        address_mode_u: wrap(sampler.wrap_u),
        address_mode_v: wrap(sampler.wrap_v),
        min_filter: filter(sampler.min),
        mag_filter: filter(sampler.mag),
        mipmap_filter: match sampler.mip {
            Some(FilterMode::Linear) => wgpu::MipmapFilterMode::Linear,
            _ => wgpu::MipmapFilterMode::Nearest,
        },
        lod_max_clamp: lod as f32,
        ..Default::default()
    }))
}

impl StaticSceneRenderer {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_generated_geometry(
        &self,
        key: &cell_3d::projection::GeneratedGeometryKey,
        source_key: &GeometrySourceKey,
        source: &dyn SceneRenderSource,
        physical_geometry: &mut GeometryKeys,
        candidate_geometry: &mut BTreeMap<GeometrySourceKey, Arc<SharedGpuResource<Geometry>>>,
        counted_geometry: &mut BTreeSet<PhysicalKey>,
        new_geometry: &mut BTreeMap<GeometrySourceKey, (Arc<VerifiedPrimitive>, [f64; 3], u64)>,
        cpu_geometry: &mut BTreeMap<PhysicalKey, Arc<VerifiedPrimitive>>,
        decode_bytes: &mut u64,
        stats: &mut StaticSceneStats,
    ) -> Result<(), StaticRenderError> {
        if key.generator_version != cell_3d::parametric::PARAMETRIC_GENERATOR_VERSION {
            return Err(StaticRenderError::Unsupported(
                "parametric generator version",
            ));
        }
        // Presence in the newly authorized frozen source is required even on a GPU cache hit.
        let decoded = source
            .generated_primitive(key)
            .ok_or(StaticRenderError::Missing("generated primitive"))?;
        if decoded.fingerprint() != key.fingerprint {
            return Err(StaticRenderError::Missing("generated fingerprint"));
        }
        if decoded.generated_mesh().is_none_or(|(version, mesh)| {
            version != key.generator_version || mesh.fingerprint() != key.fingerprint
        }) {
            return Err(StaticRenderError::Missing("generated primitive proof"));
        }
        let physical = generated_geometry_key(key);
        physical_geometry.insert(source_key.clone(), physical);
        let cached = self
            .geometries
            .get(source_key)
            .filter(|g| g.key() == physical)
            .cloned()
            .or_else(|| self.geometry_pool.peek(physical));
        let bytes = if let Some(old) = cached {
            if self.geometries.contains_key(source_key) {
                stats.geometry_cache_hits += 1;
            }
            candidate_geometry.insert(source_key.clone(), old.clone());
            old.bytes
        } else {
            if cpu_geometry.insert(physical, decoded.clone()).is_none() {
                add_bytes(
                    decode_bytes,
                    decoded.retained_bytes(),
                    self.limits.max_decode_bytes,
                    "CPU generated resources",
                )?;
            }
            let bytes = (decoded.positions.len() as u64)
                .checked_mul(
                    (std::mem::size_of::<Vertex>() + std::mem::size_of::<SkinVertex>()) as u64,
                )
                .and_then(|v| v.checked_add(decoded.indices.len() as u64 * 4))
                .ok_or(StaticRenderError::Budget("generated geometry bytes"))?;
            let mut min = [f64::INFINITY; 3];
            let mut max = [f64::NEG_INFINITY; 3];
            for p in &decoded.positions {
                for axis in 0..3 {
                    min[axis] = min[axis].min(f64::from(p[axis]));
                    max[axis] = max[axis].max(f64::from(p[axis]));
                }
            }
            let center = std::array::from_fn(|i| min[i] * 0.5 + max[i] * 0.5);
            new_geometry.insert(source_key.clone(), (decoded, center, bytes));
            stats.geometry_cpu_cache_hits += 1;
            bytes
        };
        if bytes > self.device.limits().max_buffer_size {
            return Err(StaticRenderError::Budget("device generated buffer"));
        }
        if counted_geometry.insert(physical) {
            add_bytes(
                &mut stats.geometry_bytes,
                bytes,
                self.limits.max_geometry_bytes,
                "geometry bytes",
            )?;
        }
        // Generated geometry is a sub-budget of the existing frame/resource domain.
        let generated_bytes: u64 = candidate_geometry
            .iter()
            .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
            .map(|(_, v)| v.bytes)
            .sum::<u64>()
            + new_geometry
                .iter()
                .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
                .map(|(_, v)| v.2)
                .sum::<u64>();
        if generated_bytes > 128 * 1024 * 1024 {
            return Err(StaticRenderError::Budget("generated GPU residency"));
        }
        let candidate_bytes = new_geometry
            .iter()
            .filter(|(key, _)| matches!(key, GeometrySourceKey::Generated(_)))
            .map(|(_, value)| value.2)
            .sum::<u64>();
        if candidate_bytes > 64 * 1024 * 1024 {
            return Err(StaticRenderError::Budget(
                "generated candidate GPU residency",
            ));
        }
        let current_keys: BTreeSet<_> = candidate_geometry
            .values()
            .map(|value| value.key())
            .chain(
                new_geometry
                    .keys()
                    .filter_map(|key| physical_geometry.get(key).copied()),
            )
            .collect();
        let previous_extra = self
            .geometries
            .iter()
            .filter(|(key, value)| {
                matches!(key, GeometrySourceKey::Generated(_))
                    && !current_keys.contains(&value.key())
            })
            .map(|(_, value)| value.bytes)
            .sum::<u64>();
        if generated_bytes + previous_extra > 128 * 1024 * 1024 {
            return Err(StaticRenderError::Budget(
                "generated replacement GPU residency",
            ));
        }
        Ok(())
    }
}
