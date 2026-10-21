//! Bounded analytical volume integration. Frozen domain samples only; no simulation or clock.
use super::*;
use cell_3d::effects::{
    MAX_VOLUME_FLOW_NODES, MAX_VOLUME_FLOWS, MAX_VOLUME_OCCLUDERS, MAX_VOLUME_PROFILE_POINTS,
    VolumeDraw,
};
use math::core::{Mat4, Vec4};
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Occluder {
    center: [f32; 4],
    parameters: [f32; 4],
    profile: [[f32; 4]; MAX_VOLUME_PROFILE_POINTS],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FlowNode {
    position_radius: [f32; 4],
    travel_arc: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Flow {
    parameters: [f32; 4],
    fade_concentration: [f32; 4],
    density: [f32; 4],
    nodes: [FlowNode; 64],
}
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Uniform {
    inverse_view_projection: [[f32; 4]; 4],
    relative_world_to_local: [[f32; 4]; 4],
    screen_rect: [f32; 4],
    bounds_min: [f32; 4],
    bounds_max: [f32; 4],
    mask_min: [f32; 4],
    mask_max: [f32; 4],
    mask_layout: [f32; 4],
    chamber: [f32; 4],
    chamber_top: [f32; 4],
    chamber_feather: [f32; 4],
    head_min: [f32; 4],
    head_max: [f32; 4],
    head_feather: [f32; 4],
    time: [f32; 4],
    tint: [f32; 4],
    optics: [f32; 4],
    optics_more: [f32; 4],
    noise: [f32; 4],
    advection: [f32; 4],
    detail_advection: [f32; 4],
    lighting: [f32; 4],
    cold_color: [f32; 4],
    soot_color: [f32; 4],
    ignition_position: [f32; 4],
    ignition: [f32; 4],
    warm_color: [f32; 4],
    hot_color: [f32; 4],
    counts: [f32; 4],
    occluders: [Occluder; MAX_VOLUME_OCCLUDERS],
    flows: [Flow; MAX_VOLUME_FLOWS],
}
pub(super) const UNIFORM_BYTES: u64 = std::mem::size_of::<Uniform>() as u64;

pub(super) struct CpuVolume {
    pub texture: PhysicalKey,
    pub key: PhysicalKey,
    uniform: Uniform,
    pub depth: f64,
    pub id: (u64, LocalId),
}
pub(super) struct PreparedVolume {
    binding: wgpu::BindGroup,
    _buffer: wgpu::Buffer,
    _texture: Arc<ManagedTexture>,
}
pub(super) struct Support {
    pipeline: wgpu::RenderPipeline,
    uniform_layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}
/// A bounded per-pass binding, prepared before opening the no-depth-attachment volume pass.
/// The caller retains/pins the owning scene depth snapshot through submission.
pub struct PreparedVolumeDepth {
    binding: wgpu::BindGroup,
    _support: Arc<SharedGpuResource<Support>>,
}

pub(super) fn support_key() -> PhysicalKey {
    static KEY: OnceLock<PhysicalKey> = OnceLock::new();
    *KEY.get_or_init(|| {
        let mut hash = Sha256::new();
        hash.update(include_bytes!("volume.wgsl"));
        hash.update(b"cell.volume.v1:uniform-linear-atlas-depth:rgba16f:1x:rgb-premultiplied");
        hash.update(UNIFORM_BYTES.to_le_bytes());
        physical_key(b"cell.fx.volume.abi.v1", hash.finalize().into())
    })
}
impl Support {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.volume.sample.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(UNIFORM_BYTES),
                    },
                    count: None,
                },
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
            ],
        });
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("effects.volume.depth.layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("effects.volume.mask.linear-lod-zero"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            lod_min_clamp: 0.,
            lod_max_clamp: 0.,
            ..Default::default()
        });
        let pipeline = pipeline_for_source(
            device,
            &uniform_layout,
            &depth_layout,
            include_str!("volume.wgsl"),
        );
        Self {
            pipeline,
            uniform_layout,
            depth_layout,
            sampler,
        }
    }
}
// Shared pipeline construction keeps the original reference shader's ABI and render state
// identical in real GPU parity tests; production always supplies the current embedded shader.
fn pipeline_for_source(
    device: &wgpu::Device,
    uniform_layout: &wgpu::BindGroupLayout,
    depth_layout: &wgpu::BindGroupLayout,
    source: &str,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("effects.volume.analytical-raymarch"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("effects.volume.pipeline.layout"),
        bind_group_layouts: &[Some(uniform_layout), Some(depth_layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("effects.volume.linear-hdr-premultiplied"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::RED
                    | wgpu::ColorWrites::GREEN
                    | wgpu::ColorWrites::BLUE,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
impl PreparedEffects {
    pub fn has_volumes(&self) -> bool {
        self.managed.as_ref().is_some_and(|m| !m.volumes.is_empty())
    }
}
impl EffectRenderer {
    pub fn prepare_volume_depth(
        &self,
        prepared: &PreparedEffects,
        depth_snapshot: &wgpu::TextureView,
    ) -> Result<Option<PreparedVolumeDepth>, EffectRenderError> {
        let Some(managed) = &prepared.managed else {
            return Ok(None);
        };
        let Some(support) = &managed.volume_support else {
            return Ok(None);
        };
        let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("effects.volume.opaque-depth.binding"),
            layout: &support.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth_snapshot),
            }],
        });
        Ok(Some(PreparedVolumeDepth {
            binding,
            _support: support.clone(),
        }))
    }
    /// Zero-allocation volume encoding. The pass has only an Rgba16Float color attachment;
    /// the depth binding is a distinct, host-pinned opaque-depth snapshot.
    pub fn encode_volumes(
        &self,
        prepared: &PreparedEffects,
        depth: &PreparedVolumeDepth,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        self.encode_volumes_pipeline(prepared, depth, pass, None);
    }
    fn encode_volumes_pipeline(
        &self,
        prepared: &PreparedEffects,
        depth: &PreparedVolumeDepth,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline_override: Option<&wgpu::RenderPipeline>,
    ) {
        let Some(managed) = &prepared.managed else {
            return;
        };
        let Some(support) = &managed.volume_support else {
            return;
        };
        pass.set_pipeline(pipeline_override.unwrap_or(&support.pipeline));
        pass.set_bind_group(1, &depth.binding, &[]);
        for volume in &managed.volumes {
            pass.set_bind_group(0, &volume.binding, &[]);
            pass.draw(0..6, 0..1);
        }
    }
    /// Formal scene bridge: prepares one depth binding, then records separate volume and
    /// billboard/proxy passes. No queue writes, queue submit, device poll or persistent mutation.
    /// `depth_snapshot` needs TEXTURE_BINDING and RENDER_ATTACHMENT, single-sample Depth32Float.
    pub fn encode_with_depth(
        &self,
        prepared: &PreparedEffects,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth_snapshot: &wgpu::TextureView,
    ) -> Result<(), EffectRenderError> {
        self.encode_with_depth_pipeline(prepared, encoder, hdr, depth_snapshot, None)
    }
    fn encode_with_depth_pipeline(
        &self,
        prepared: &PreparedEffects,
        encoder: &mut wgpu::CommandEncoder,
        hdr: &wgpu::TextureView,
        depth_snapshot: &wgpu::TextureView,
        pipeline_override: Option<&wgpu::RenderPipeline>,
    ) -> Result<(), EffectRenderError> {
        if let Some(depth) = self.prepare_volume_depth(prepared, depth_snapshot)? {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("effects.volume.hdr-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.encode_volumes_pipeline(prepared, &depth, &mut pass, pipeline_override);
        }
        if prepared.stats.particles != 0 || prepared.stats.surfaces != 0 {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("effects.surface.hdr-overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_snapshot,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.encode(prepared, &mut pass);
        }
        Ok(())
    }
}

pub(super) fn prepare(
    device: &wgpu::Device,
    cpu: CpuVolume,
    texture: Arc<ManagedTexture>,
    support: &Support,
    mut reservation: Reservation,
) -> Result<(PreparedVolume, ResourceLease), EffectRenderError> {
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("effects.volume.frozen.uniform"),
        contents: bytemuck::bytes_of(&cpu.uniform),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("effects.volume.frozen.binding"),
        layout: &support.uniform_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                // Mask data are linear, even though ordinary effect color uses the sRGB view.
                resource: wgpu::BindingResource::TextureView(&texture._allocation.linear_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&support.sampler),
            },
        ],
    });
    let lease = reservation.try_commit()?;
    Ok((
        PreparedVolume {
            binding,
            _buffer: buffer,
            _texture: texture,
        },
        lease,
    ))
}
fn v4(p: [f64; 3], w: f64) -> [f32; 4] {
    [p[0] as f32, p[1] as f32, p[2] as f32, w as f32]
}
fn mat4(m: [[f32; 4]; 4]) -> Mat4 {
    let c = m.map(|c| Vec4::new(c[0], c[1], c[2], c[3]));
    Mat4::from_cols(c[0], c[1], c[2], c[3])
}
fn transform(m: [[f64; 4]; 4], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| m[3][i] + (0..3).map(|j| m[j][i] * p[j]).sum::<f64>())
}
fn rect(draw: &VolumeDraw, camera: EffectCamera) -> [f32; 4] {
    let vp = mat4(camera.scene.view_projection);
    let mut result = [1_f32, 1., -1., -1.];
    for x in [draw.bounds_min[0], draw.bounds_max[0]] {
        for y in [draw.bounds_min[1], draw.bounds_max[1]] {
            for z in [draw.bounds_min[2], draw.bounds_max[2]] {
                let p = transform(draw.local_to_world, [x, y, z]);
                let p: [f32; 3] = std::array::from_fn(|i| (p[i] - camera.scene.origin[i]) as f32);
                let q = vp.mul_vec4(Vec4::new(p[0], p[1], p[2], 1.));
                if q.w <= 1e-6 {
                    return [-1., -1., 1., 1.];
                }
                result[0] = result[0].min(q.x / q.w);
                result[1] = result[1].min(q.y / q.w);
                result[2] = result[2].max(q.x / q.w);
                result[3] = result[3].max(q.y / q.w);
            }
        }
    }
    result.map(|v| v.clamp(-1., 1.))
}
pub(super) fn collect(
    draw: &VolumeDraw,
    texture: PhysicalKey,
    instance: u64,
    camera: EffectCamera,
    source: &TexturePlan,
) -> Result<CpuVolume, EffectRenderError> {
    draw.validate()
        .map_err(|_| EffectRenderError::Invalid("invalid frozen volume sample"))?;
    if draw.occluders.len() > MAX_VOLUME_OCCLUDERS
        || draw.flows.len() > MAX_VOLUME_FLOWS
        || !(16..=128).contains(&draw.ray_steps)
        || draw
            .occluders
            .iter()
            .any(|o| !(2..=MAX_VOLUME_PROFILE_POINTS).contains(&o.profile.len()))
        || draw
            .flows
            .iter()
            .any(|f| !(2..=MAX_VOLUME_FLOW_NODES).contains(&f.nodes.len()))
    {
        return Err(EffectRenderError::Invalid("volume counts or ray steps"));
    }
    let dims = draw.mask.dimensions;
    let expected = (
        dims[0].checked_mul(draw.mask.columns),
        dims[1].checked_mul(draw.mask.rows),
    );
    if dims.contains(&0)
        || draw.mask.columns == 0
        || draw.mask.rows == 0
        || draw
            .mask
            .columns
            .checked_mul(draw.mask.rows)
            .is_none_or(|v| v < dims[2])
        || expected != (Some(source.base.width), Some(source.base.height))
        || source.verified.as_ref().is_some_and(|v| v.len() != 1)
    {
        return Err(EffectRenderError::Invalid(
            "volume mask atlas requires exact single-mip dimensions",
        ));
    }
    if (0..3).any(|i| {
        !draw.bounds_min[i].is_finite()
            || !draw.bounds_max[i].is_finite()
            || draw.bounds_min[i] >= draw.bounds_max[i]
            || draw.mask.bounds_min[i] >= draw.mask.bounds_max[i]
    }) || draw.chamber.radius <= 0.
        || draw.chamber.minimum_height <= 0.
        || draw.chamber.reference_height <= 0.
        || draw.chamber.feather.iter().any(|v| *v <= 0.)
        || draw.optics.extinction < 0.
        || draw.optics.density < 0.
    {
        return Err(EffectRenderError::Invalid(
            "volume metric or optical bounds",
        ));
    }
    // Preserve the floating origin in f64 before reducing to the GPU representation.
    let mut relative = draw.world_to_local;
    let shift = transform(relative, camera.scene.origin);
    relative[3][..3].copy_from_slice(&shift);
    let inverse = mat4(camera.scene.view_projection)
        .try_inverse()
        .ok_or(EffectRenderError::Invalid("volume inverse camera"))?;
    let mut u = Uniform::zeroed();
    u.inverse_view_projection = inverse.to_cols_array_2d();
    u.relative_world_to_local = relative.map(|c| c.map(|v| v as f32));
    u.screen_rect = rect(draw, camera);
    u.bounds_min = v4(draw.bounds_min, 0.);
    u.bounds_max = v4(draw.bounds_max, 0.);
    u.mask_min = v4(draw.mask.bounds_min, f64::from(dims[0]));
    u.mask_max = v4(draw.mask.bounds_max, f64::from(dims[1]));
    u.mask_layout = [
        dims[2] as f32,
        draw.mask.columns as f32,
        draw.mask.rows as f32,
        0.,
    ];
    let c = &draw.chamber;
    u.chamber = [
        c.center_xz[0] as f32,
        c.center_xz[1] as f32,
        c.radius as f32,
        c.floor as f32,
    ];
    u.chamber_top = [
        c.ceiling as f32,
        c.reference_height as f32,
        c.minimum_height as f32,
        c.fill as f32,
    ];
    u.chamber_feather = v4(c.feather, c.compression);
    if let Some(head) = c.head_box {
        u.head_min = v4(head.min, 1.);
        u.head_max = v4(head.max, 0.);
        u.head_feather = v4(head.feather, 0.);
    }
    u.time = [
        draw.phase_seconds as f32,
        draw.intensity as f32,
        draw.tint[3] as f32,
        draw.smoke as f32,
    ];
    u.tint = draw.tint.map(|v| v as f32);
    let o = draw.optics;
    let n = draw.noise;
    u.optics = [
        o.extinction as f32,
        o.density as f32,
        o.smoke_density as f32,
        o.soot as f32,
    ];
    u.optics_more = [
        o.billow as f32,
        n.flow_frequency as f32,
        n.flow_twist as f32,
        n.rotation_speed as f32,
    ];
    u.noise = [
        n.scale as f32,
        n.distortion_scale as f32,
        n.distortion_strength as f32,
        n.detail_scale as f32,
    ];
    u.advection = v4(n.advection, n.fill_threshold);
    u.detail_advection = v4(n.detail_advection, n.fill_gain);
    u.lighting = v4(o.lighting, o.lighting_noise_scale);
    u.cold_color = v4(draw.cold_color, 0.);
    u.soot_color = v4(o.soot_color, 0.);
    if let Some(i) = draw.ignition {
        u.ignition_position = v4(i.point, i.elapsed_seconds);
        u.ignition = [
            i.front_rate as f32,
            i.distance_scale as f32,
            i.turbulence as f32,
            i.bias as f32,
        ];
        u.warm_color = v4(i.warm_color, i.heat);
        u.hot_color = v4(i.hot_color, 0.);
    }
    // Integer seed is range-reduced before f32 conversion; deterministic on every seek.
    u.counts = [
        draw.ray_steps as f32,
        draw.occluders.len() as f32,
        draw.flows.len() as f32,
        (draw.seed % 16_777_216) as f32,
    ];
    for (target, o) in u.occluders.iter_mut().zip(&draw.occluders) {
        target.center = v4(o.center, 0.);
        let outer_radius = o.profile.iter().map(|point| point[1]).fold(0_f64, f64::max) + o.feather;
        target.parameters = [
            o.profile.len() as f32,
            o.feather as f32,
            outer_radius as f32,
            0.,
        ];
        for (p, value) in target.profile.iter_mut().zip(&o.profile) {
            *p = [value[0] as f32, value[1] as f32, 0., 0.];
        }
    }
    for (target, f) in u.flows.iter_mut().zip(&draw.flows) {
        target.parameters = [
            f.nodes.len() as f32,
            f.envelope as f32,
            f.clock as f32,
            u32::from(f.reversed) as f32,
        ];
        target.fade_concentration = [
            f.entrance_fade[0] as f32,
            f.entrance_fade[1] as f32,
            f.concentration[0] as f32,
            f.concentration[1] as f32,
        ];
        target.density[0] = f.density as f32;
        for (p, value) in target.nodes.iter_mut().zip(&f.nodes) {
            p.position_radius = v4(value.position, value.radius);
            p.travel_arc = [
                value.travel as f32,
                value.arc as f32,
                value.speed as f32,
                0.,
            ];
        }
    }
    if bytemuck::cast_slice::<_, f32>(std::slice::from_ref(&u))
        .iter()
        .any(|v| !v.is_finite())
    {
        return Err(EffectRenderError::Invalid(
            "non-finite or overflowing volume sample",
        ));
    }
    let center = std::array::from_fn(|i| (draw.bounds_min[i] + draw.bounds_max[i]) * 0.5);
    Ok(CpuVolume {
        texture,
        key: private_frame_key(b"cell.fx.volume.frame.v1")?,
        uniform: u,
        depth: geometry_depth(draw.local_to_world, center, camera.scene),
        id: (instance, draw.id.clone()),
    })
}
use bytemuck::Zeroable;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "volume_optimization_tests.rs"]
mod optimization_tests;
