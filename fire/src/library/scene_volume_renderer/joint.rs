//! A joint camera march for up to four independently simulated volumes.
//! Only page indices are copied. Field, smoke and incident-light pools keep
//! their native resolution, filtering, addressing and lifetime.
use super::{DEFAULT_MATERIAL, MARCH, SceneVolumeRenderer, SliceUniform, VolumeView};
use crate::engine::{scattering::transport::MAX_MEDIA, volume_lighting::BrickBox};
use crate::library::fire_simulation::{FireSimulation, SimulationBackend};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};

const _: () = assert!(MAX_MEDIA == 4);
const PAGE_WIDTH: u32 = 4096;
const MAX_ROWS: u32 = 4096; // 64 MiB, including unused tail entries.
const MAX_BOXES: usize = 512; // 128 tiles per Scene solver, at most one cluster per tile.

mod budget;
pub use budget::JointCameraStats;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Domain {
    // The camera ray is reconstructed once, in the joint frame. Here the
    // first matrix maps camera-relative positions to local solver metres.
    slice: SliceUniform,
    tint: [f32; 4],
    indices: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    clip_to_scene: [[f32; 4]; 4],
    viewport: [f32; 4],
    info: [u32; 4],
    domains: [Domain; MAX_MEDIA],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Region {
    origin: [i32; 3],
    first: i32,
    extent: [i32; 3],
    pad: i32,
}

// Same contiguous order as VolumeLighting::update_directory. Each domain
// starts on a row boundary so no tile or sparse slot numbers need remapping.
fn append_regions(out: &mut Vec<Region>, boxes: &[BrickBox], row: u32) -> Result<u32> {
    ensure!(
        !boxes.is_empty() && out.len() + boxes.len() <= MAX_BOXES,
        "联合烟域包围盒超限"
    );
    let base = row.checked_mul(PAGE_WIDTH).context("联合页表起点越界")?;
    let mut first = base;
    for b in boxes {
        let mut extent = [0; 3];
        let mut pages = 1u32;
        for (i, side) in extent.iter_mut().enumerate() {
            *side = i32::try_from(i64::from(b.max[i]) - i64::from(b.min[i]) + 1)?;
            ensure!(*side > 0, "联合烟域包围盒无效");
            pages = pages.checked_mul(*side as u32).context("联合页数溢出")?;
        }
        out.push(Region {
            origin: b.min,
            first: i32::try_from(first)?,
            extent,
            pad: 0,
        });
        first = first.checked_add(pages).context("联合页数溢出")?;
        ensure!(first <= MAX_ROWS * PAGE_WIDTH, "联合烟域页表超过 64 MiB");
    }
    Ok((first - base).div_ceil(PAGE_WIDTH))
}

/// Owns references only for the duration of the current command encoding.
/// Never retain this object as a simulation or presentation snapshot.
pub struct JointMedium {
    domain: Domain,
    divisor: u32,
    boxes: Vec<BrickBox>,
    pages: wgpu::Texture,
    pools: [wgpu::TextureView; 3],
    spectrum: wgpu::TextureView,
}

impl JointMedium {
    /// One-shot, per-encoder camera limits. Call on the exact slice passed to
    /// encode, with coverage in the same order. No change to the simulation,
    /// light pools, motion or the full-resolution depth target.
    pub fn plan_camera(
        media: &mut [Self],
        size: [u32; 2],
        coverage: &[f32],
        target: Option<u64>,
        previous: Option<u32>,
    ) -> Result<JointCameraStats> {
        ensure!(
            !media.is_empty()
                && media.len() <= MAX_MEDIA
                && media.len() == coverage.len()
                && !size.contains(&0),
            "联合烟域采样计划参数无效"
        );
        let mut inputs = [budget::Demand::default(); MAX_MEDIA];
        let inputs = &mut inputs[..media.len()];
        let mut base = u32::MAX;
        for ((input, m), &pixels) in inputs.iter_mut().zip(&*media).zip(coverage) {
            input.limit = m.ray_limit();
            input.pixels = pixels;
            base = base.min(m.divisor);
        }
        let stats = budget::plan(size, base, inputs, target, previous);
        for (m, input) in media.iter_mut().zip(inputs) {
            m.domain.slice.sampling[0] = input.limit as f32;
            m.divisor = m.divisor.max(stats.requested_divisor);
        }
        Ok(stats)
    }

    pub fn ray_limit(&self) -> u32 {
        self.domain.slice.sampling[0] as u32
    }
}

impl SceneVolumeRenderer {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_joint(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        simulation: &FireSimulation,
        solver: &impl SimulationBackend,
        view: &VolumeView<'_>,
        to_local: [[f32; 4]; 4],
        tint: [f32; 4],
        ray_limit: Option<u32>,
    ) -> Result<Option<JointMedium>> {
        let source = solver.render_source();
        if source.boxes.is_empty() {
            self.lighting.invalidate();
            return Ok(None);
        }
        ensure!(
            to_local.iter().flatten().all(|v| v.is_finite()),
            "联合烟域坐标越界"
        );
        let options = simulation.options();
        let mut slice = self.prepare_camera(
            queue,
            encoder,
            &source,
            simulation.grid(),
            options,
            view,
            ray_limit,
            false,
        )?;
        slice.inverse_view_projection = to_local;
        let (pages, _, _, incident) = self
            .lighting
            .render_textures()
            .context("联合烟域光照不可用")?;
        let (field, smoke) = if source.field == source.smoke {
            (source.field_scratch, source.field_scratch)
        } else {
            (source.field, source.smoke_scratch)
        };
        Ok(Some(JointMedium {
            domain: Domain {
                slice,
                tint,
                indices: [0; 4],
            },
            divisor: if options.rendering.half_resolution || self.scene_orders < 3 {
                5 - self.scene_orders
            } else {
                1
            },
            boxes: source.boxes.to_vec(),
            pages: pages.clone(),
            pools: [field, smoke, incident].map(|texture| texture.create_view(&Default::default())),
            spectrum: self.lighting.spectrum.create_view(&Default::default()),
        }))
    }
}

pub struct JointVolumeRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    uniform: wgpu::Buffer,
    regions: wgpu::Buffer,
    sampler: wgpu::Sampler,
    atlas: Option<wgpu::Texture>,
    reduced: Option<wgpu::Texture>,
    composite: wgpu::RenderPipeline,
    coarse: wgpu::RenderPipeline,
    history: Option<wgpu::RenderPipeline>,
    use_history: bool,
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    coarse: bool,
    write_alpha: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("联合烟域布局"),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("联合烟域积分"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("jointVertex"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if coarse {
                "jointReduced"
            } else {
                "jointComposite"
            }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: (!coarse).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: if write_alpha {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::COLOR
                },
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn shader(device: &wgpu::Device) -> wgpu::ShaderModule {
    let source = [
        MARCH,
        DEFAULT_MATERIAL,
        include_str!("../../engine/shaders/volume-joint.wgsl"),
    ]
    .join("\n");
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("多域相机射线"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

impl JointVolumeRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        use wgpu::{BindingType as B, TextureSampleType as S, TextureViewDimension as D};
        // 4 * (field, smoke, incident), shared pages and spectrum, depth
        // and the reduced image. No binding arrays or optional features.
        let limits = device.limits();
        ensure!(
            limits.max_sampled_textures_per_shader_stage >= 16
                && limits.max_bindings_per_bind_group >= 17
                && limits.max_bind_groups >= 2
                && limits.max_storage_buffers_per_shader_stage >= 1
                && limits.max_storage_buffer_binding_size
                    >= (MAX_BOXES * size_of::<Region>()) as u64
                && limits.max_uniform_buffer_binding_size >= size_of::<Frame>() as u64
                && limits.max_texture_dimension_2d >= PAGE_WIDTH,
            "设备不支持联合烟域采样布局"
        );
        let layout = |types: Vec<B>| {
            let entries: Vec<_> = types
                .into_iter()
                .enumerate()
                .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
                    binding: binding as u32,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty,
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("联合烟域绑定"),
                entries: &entries,
            })
        };
        let tex = |sample_type, view_dimension| B::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let buffer = |ty| B::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let filterable = S::Float { filterable: true };
        let mut types = vec![
            buffer(wgpu::BufferBindingType::Uniform),
            buffer(wgpu::BufferBindingType::Storage { read_only: true }),
            B::Sampler(wgpu::SamplerBindingType::Filtering),
            tex(S::Float { filterable: false }, D::D2),
            tex(filterable, D::D2),
        ];
        types.extend(std::iter::repeat_n(tex(filterable, D::D3), 12));
        let fields = layout(types);
        let target = layout(vec![tex(S::Depth, D::D2), tex(filterable, D::D2)]);
        let make = |size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("联合烟域参数"),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let shader = shader(device);
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            uniform: make(size_of::<Frame>() as u64, wgpu::BufferUsages::UNIFORM),
            regions: make(
                (size_of::<Region>() * MAX_BOXES) as u64,
                wgpu::BufferUsages::STORAGE,
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            atlas: None,
            reduced: None,
            composite: pipeline(
                device,
                &shader,
                &[Some(&fields), Some(&target)],
                false,
                false,
            ),
            coarse: pipeline(device, &shader, &[Some(&fields)], true, true),
            history: None,
            use_history: false,
        })
    }

    /// Only a dedicated, transparent intermediate target may opt into alpha writes.
    pub fn set_history_target(&mut self, enabled: bool) {
        self.use_history = enabled;
        if enabled && self.history.is_none() {
            self.history = Some(pipeline(
                &self.device,
                &shader(&self.device),
                &[
                    Some(&self.composite.get_bind_group_layout(0)),
                    Some(&self.composite.get_bind_group_layout(1)),
                ],
                false,
                true,
            ));
        }
    }

    pub fn memory_bytes(&self) -> u64 {
        let pixels = |t: &wgpu::Texture| u64::from(t.width()) * u64::from(t.height());
        self.uniform.size()
            + self.regions.size()
            + 4 * self.atlas.as_ref().map_or(0, pixels)
            + 8 * self.reduced.as_ref().map_or(0, pixels)
    }

    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        clip_to_scene: [[f32; 4]; 4],
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        media: &[JointMedium],
    ) -> Result<()> {
        use wgpu::BindingResource::{Sampler, TextureView};
        if media.is_empty() {
            return Ok(());
        }
        ensure!(media.len() <= MAX_MEDIA, "联合烟域数超限");
        let [w, h] = [color.texture().width(), color.texture().height()];
        ensure!(
            color.texture().format() == wgpu::TextureFormat::Rgba16Float
                && depth.texture().format() == wgpu::TextureFormat::Depth32Float
                && depth.texture().size() == color.texture().size()
                && [color, depth]
                    .iter()
                    .all(|v| v.texture().sample_count() == 1),
            "联合烟域需要匹配的线性 HDR 与深度目标"
        );
        let requested = media.iter().map(|m| m.divisor).min().unwrap_or(1);
        let (divisor, extent) = budget::resolution([w, h], requested);
        // The direct path still needs a valid, unused texture binding.
        let [rw, rh] = if divisor == 1 { [1, 1] } else { extent };
        let mut frame = Frame {
            clip_to_scene,
            viewport: [w, h, rw, rh].map(|v| v as f32),
            info: [media.len() as u32, divisor, 0, 0],
            domains: [Domain::zeroed(); MAX_MEDIA],
        };
        let mut regions = Vec::new();
        let mut rows = 0;
        let mut copies = Vec::with_capacity(media.len());
        for (domain, m) in frame.domains.iter_mut().zip(media) {
            *domain = m.domain;
            domain.indices = [regions.len() as u32, m.boxes.len() as u32, 0, 0];
            let height = append_regions(&mut regions, &m.boxes, rows)?;
            ensure!(
                m.pages.width() == PAGE_WIDTH && m.pages.height() >= height,
                "联合页表行数无效"
            );
            copies.push((rows, height));
            rows += height;
        }
        if self.atlas.as_ref().is_none_or(|t| t.height() < rows) {
            self.atlas = Some(texture(
                &self.device,
                "联合稀疏页表",
                PAGE_WIDTH,
                rows.next_power_of_two(),
                wgpu::TextureFormat::R32Float,
                wgpu::TextureUsages::COPY_DST,
            ));
        }
        let atlas = self.atlas.as_ref().context("联合页表尚未准备")?;
        for (m, (row, height)) in media.iter().zip(copies) {
            let mut dest = atlas.as_image_copy();
            dest.origin.y = row;
            encoder.copy_texture_to_texture(
                m.pages.as_image_copy(),
                dest,
                wgpu::Extent3d {
                    width: PAGE_WIDTH,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.queue
            .write_buffer(&self.regions, 0, bytemuck::cast_slice(&regions));
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame));
        if self
            .reduced
            .as_ref()
            .is_none_or(|t| t.width() != rw || t.height() != rh)
        {
            self.reduced = Some(texture(
                &self.device,
                "联合低分辨率烟火",
                rw,
                rh,
                wgpu::TextureFormat::Rgba16Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            ));
        }
        let reduced = self
            .reduced
            .as_ref()
            .context("联合烟域中间图尚未准备")?
            .create_view(&Default::default());
        let pages = atlas.create_view(&Default::default());
        let mut resources = vec![
            self.uniform.as_entire_binding(),
            self.regions.as_entire_binding(),
            Sampler(&self.sampler),
            TextureView(&pages),
            TextureView(&media[0].spectrum),
        ];
        for slot in 0..MAX_MEDIA {
            let m = media.get(slot).unwrap_or(&media[0]);
            resources.extend(m.pools.iter().map(TextureView));
        }
        let group = |index, bindings: Vec<wgpu::BindingResource<'_>>| {
            let entries: Vec<_> = bindings
                .into_iter()
                .enumerate()
                .map(|(binding, resource)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource,
                })
                .collect();
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("联合烟域资源"),
                layout: &self.composite.get_bind_group_layout(index),
                entries: &entries,
            })
        };
        let fields = group(0, resources);
        let target = group(1, vec![TextureView(depth), TextureView(&reduced)]);
        let mut draw = |pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView, coarse: bool| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if coarse {
                    "联合烟域低分辨率积分"
                } else {
                    "联合烟域深度合成"
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: if coarse {
                            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &fields, &[]);
            if !coarse {
                pass.set_bind_group(1, &target, &[]);
            }
            pass.draw(0..3, 0..1);
        };
        if divisor > 1 {
            draw(&self.coarse, &reduced, true);
        }
        let pipeline = if self.use_history {
            self.history.as_ref().context("联合烟域历史目标尚未准备")?
        } else {
            &self.composite
        };
        draw(pipeline, color, false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joint_pages_keep_sparse_local_offsets_and_reject_bad_boxes() {
        let mut out = vec![];
        let b = BrickBox {
            min: [-1, 1, 0],
            max: [0, 1, 1],
        };
        let first_rows = append_regions(&mut out, &[b, b], 0).unwrap();
        assert_eq!(first_rows, 1);
        assert_eq!(out[1].first, 4);
        assert_eq!(out[1].extent, [2, 1, 2]);
        append_regions(&mut out, &[b], first_rows).unwrap();
        assert_eq!(out[2].first, PAGE_WIDTH as i32);
        assert!(append_regions(&mut out, &[b], MAX_ROWS).is_err());
        assert!(
            append_regions(
                &mut out,
                &[BrickBox {
                    max: [-2, 1, 0],
                    ..b
                }],
                0
            )
            .is_err()
        );
        assert_eq!(size_of::<Region>(), 32);
        assert_eq!(size_of::<Domain>(), 240);
        assert_eq!(size_of::<Frame>(), 1056);
    }
}
