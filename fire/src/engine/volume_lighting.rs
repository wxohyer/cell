//! 稀疏体积的渲染页表、占用标志和入射光缓存。

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};

use super::{
    kernel_layouts::{LIGHTING_KERNELS, render_pipeline},
    pool_layout::GridDivisor,
    scattering::{
        ScatteringTarget,
        transport::{self, SmokeTransport, TransportInput},
    },
};

pub(crate) const LIGHTING_COMMON: &str = concat!(
    include_str!("shaders/fire-emission.wgsl"),
    "\n",
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/volume-bricks.wgsl"),
    "\n",
    include_str!("shaders/bricks.wgsl"),
    "\n",
    include_str!("shaders/volume-common.wgsl"),
);

const BOX_COLUMNS: u32 = 512;
const PAGE_COLUMNS: u32 = 4096;
const DISPATCH_ROW: u32 = 65535;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrickBox {
    pub min: [i32; 3],
    pub max: [i32; 3],
}

impl BrickBox {
    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    pub(super) fn padded_in(self, margin: i32, parent: Self) -> Option<Self> {
        let min =
            std::array::from_fn(|axis| self.min[axis].saturating_sub(margin).max(parent.min[axis]));
        let max =
            std::array::from_fn(|axis| self.max[axis].saturating_add(margin).min(parent.max[axis]));
        (0..3)
            .all(|axis| min[axis] <= max[axis])
            .then_some(Self { min, max })
    }
}

/// 由模拟提供的稀疏纹理和目录。页表版本在盒子或目录位置变化时递增。
pub struct RenderSource<'a> {
    pub field: &'a wgpu::Texture,
    pub smoke: &'a wgpu::Texture,
    pub field_scratch: &'a wgpu::Texture,
    pub smoke_scratch: &'a wgpu::Texture,
    pub brick_cells: u32,
    pub step: u64,
    pub directory_version: u64,
    pub boxes: &'a [BrickBox],
    pub tiles: &'a [[i32; 4]],
    pub brick_pages: &'a wgpu::Buffer,
    pub active: &'a wgpu::Buffer,
    pub zeroed: &'a wgpu::Buffer,
    pub dispatch: &'a wgpu::Buffer,
    /// 顺序为细标量、粗烟雾、活跃砖块和新清零砖块。
    pub dispatch_offsets: [u64; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct OpticalParameters {
    pub grid: [f32; 4],
    pub optical: [f32; 4],
    pub light: [f32; 4],
    pub smoke: [f32; 4],
    pub fire: [f32; 4],
}

struct Directory {
    version: u64,
    source_pages: wgpu::Buffer,
    pages: wgpu::Texture,
    boxes: wgpu::Texture,
    tiles: wgpu::Buffer,
}

struct Pools {
    occupancy: wgpu::Texture,
    incident: wgpu::Texture,
}

struct Groups {
    maps: super::scattering::DepthViews,
    field: wgpu::Texture,
    smoke: wgpu::Texture,
    field_scratch: wgpu::Texture,
    smoke_scratch: wgpu::Texture,
    pages: wgpu::Buffer,
    active: wgpu::Buffer,
    zeroed: wgpu::Buffer,
    detail_velocity: Option<wgpu::Texture>,
    groups: HashMap<&'static str, wgpu::BindGroup>,
}

pub struct VolumeLighting {
    device: wgpu::Device,
    pub(crate) parameters: wgpu::Buffer,
    scattering: ScatteringTarget,
    pending_scattering: bool,
    transport: Option<TransportInput>,
    empty_transport: TransportInput,
    pub(crate) sampler: wgpu::Sampler,
    pub(crate) spectrum: wgpu::Texture,
    pipelines: HashMap<&'static str, wgpu::ComputePipeline>,
    directory: Option<Directory>,
    pools: Option<Pools>,
    groups: Vec<Groups>,
    detail_params: wgpu::Buffer,
    detail_velocity: Option<wgpu::Texture>,
    detail_strength: f32,
    box_scratch: Vec<[f32; 4]>,
    vacant_scratch: Vec<f32>,
    last_step: Option<u64>,
    last_lit: Option<u64>,
    last_params: Option<OpticalParameters>,
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    [width, height, depth]: [u32; 3],
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: depth,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format,
        usage,
        view_formats: &[],
    })
}

fn upload_rows(queue: &wgpu::Queue, texture: &wgpu::Texture, row_bytes: u32, data: &[u8]) {
    let mut extent = texture.size();
    extent.height = (data.len() / row_bytes as usize) as u32;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row_bytes),
            rows_per_image: None,
        },
        extent,
    );
}

impl VolumeLighting {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<Self> {
        let source = [
            LIGHTING_COMMON,
            transport::COMMON,
            include_str!("shaders/scattering.wgsl"),
            include_str!("shaders/lighting.wgsl"),
        ]
        .join("\n");
        let narrow_float_storage =
            super::shader_sources::supports_narrow_float_storage(device);
        let source = super::shader_sources::adapt_storage_formats_wgsl(&source, narrow_float_storage);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("稀疏体积光照"),
            source: wgpu::ShaderSource::Wgsl(source),
        });
        let pipelines = LIGHTING_KERNELS
            .iter()
            .map(|&(name, bindings)| Ok((name, render_pipeline(device, &module, name, bindings)?)))
            .collect::<Result<_>>()?;
        let parameters = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("体积光学参数"),
            size: size_of::<OpticalParameters>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let spectrum = super::blackbody_lut::create_blackbody_texture(device, queue);
        Ok(Self {
            device: device.clone(),
            parameters,
            scattering: ScatteringTarget::new(device),
            pending_scattering: false,
            transport: None,
            empty_transport: TransportInput::new(device, 0),
            sampler,
            spectrum,
            pipelines,
            directory: None,
            pools: None,
            groups: Vec::new(),
            detail_params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("烟雾重建参数"),
                size: 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            detail_velocity: None,
            detail_strength: 0.,
            box_scratch: Vec::new(),
            vacant_scratch: Vec::new(),
            last_step: None,
            last_lit: None,
            last_params: None,
        })
    }

    fn update_directory(&mut self, queue: &wgpu::Queue, source: &RenderSource<'_>) -> Result<bool> {
        if self.directory.as_ref().is_some_and(|directory| {
            directory.version == source.directory_version
                && &directory.source_pages == source.brick_pages
        }) {
            return Ok(false);
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(limit >= PAGE_COLUMNS, "设备的二维纹理无法容纳稀疏渲染页表");
        let max_entries = u64::from(limit) * u64::from(PAGE_COLUMNS);
        let rows = u32::try_from(source.boxes.len())?
            .div_ceil(BOX_COLUMNS / 2)
            .max(1);
        ensure!(rows <= limit, "渲染包围盒数超出纹理上限");
        let box_len = (BOX_COLUMNS * rows) as usize;
        self.box_scratch.clear();
        self.box_scratch.resize(box_len, [0.0_f32; 4]);
        let mut entries = 0_u64;
        for (index, bounds) in source.boxes.iter().enumerate() {
            let edges: [i64; 3] = std::array::from_fn(|axis| {
                i64::from(bounds.max[axis]) - i64::from(bounds.min[axis]) + 1
            });
            ensure!(edges.iter().all(|&edge| edge > 0), "稀疏渲染包围盒无效");
            let [x, y, z] = bounds.min;
            self.box_scratch[index * 2] = [x as f32, y as f32, z as f32, entries as f32];
            let [x, y, z] = edges;
            self.box_scratch[index * 2 + 1] = [x as f32, y as f32, z as f32, 0.0];
            let size = (x as u64)
                .checked_mul(y as u64)
                .and_then(|value| value.checked_mul(z as u64))
                .context("包围盒页数溢出")?;
            entries = entries.checked_add(size).context("总页数溢出")?;
            ensure!(
                entries <= max_entries.min(1 << 24),
                "渲染页表超出设备或浮点索引范围"
            );
        }
        let page_rows = (entries as u32).div_ceil(PAGE_COLUMNS).max(1);
        let tile_data = bytemuck::cast_slice(source.tiles);
        let tile_size = (tile_data.len() as u64).max(16);
        let limits = self.device.limits();
        ensure!(
            tile_size
                <= limits
                    .max_buffer_size
                    .min(limits.max_storage_buffer_binding_size),
            "渲染瓦片缓冲超出设备限制"
        );
        // 烟羽移动会频繁改变页表内容，只在容量不足时重建 GPU 资源和绑定。
        if self.directory.as_ref().is_none_or(|directory| {
            directory.pages.height() < page_rows
                || directory.boxes.height() < rows
                || directory.tiles.size() != tile_size
        }) {
            let box_usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
            let pages = texture(
                &self.device,
                "渲染页表",
                [PAGE_COLUMNS, page_rows.next_power_of_two().min(limit), 1],
                wgpu::TextureDimension::D2,
                wgpu::TextureFormat::R32Float,
                box_usage | wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            );
            let boxes = texture(
                &self.device,
                "渲染包围盒",
                [BOX_COLUMNS, rows.next_power_of_two().min(limit), 1],
                wgpu::TextureDimension::D2,
                wgpu::TextureFormat::Rgba32Float,
                box_usage,
            );
            let tiles = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("渲染瓦片目录"),
                size: tile_size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.directory = Some(Directory {
                version: source.directory_version,
                source_pages: source.brick_pages.clone(),
                pages,
                boxes,
                tiles,
            });
            self.groups.clear();
        }
        let vacant_len = (PAGE_COLUMNS * page_rows) as usize;
        if self.vacant_scratch.len() < vacant_len {
            self.vacant_scratch.resize(vacant_len, -1.0_f32);
        }
        let directory = self.directory.as_mut().context("渲染页表尚未初始化")?;
        upload_rows(
            queue,
            &directory.boxes,
            BOX_COLUMNS * 16,
            bytemuck::cast_slice(&self.box_scratch),
        );
        upload_rows(
            queue,
            &directory.pages,
            PAGE_COLUMNS * 4,
            bytemuck::cast_slice(&self.vacant_scratch[..vacant_len]),
        );
        if !tile_data.is_empty() {
            queue.write_buffer(&directory.tiles, 0, tile_data);
        }
        directory.version = source.directory_version;
        directory.source_pages = source.brick_pages.clone();
        Ok(true)
    }

    fn update_pools(&mut self, source: &RenderSource<'_>, divisor: GridDivisor) -> Result<bool> {
        let cells = source.brick_cells;
        ensure!(matches!(cells, 8 | 16 | 32), "体积光照砖块边长无效");
        let dimensions = [
            source.field.width(),
            source.field.height(),
            source.field.depth_or_array_layers(),
        ];
        ensure!(
            dimensions
                .into_iter()
                .all(|axis| axis.is_multiple_of(cells + 1)),
            "标量纹理与砖块布局不一致"
        );
        let slots = dimensions.map(|axis| axis / (cells + 1));
        let occupancy_extent = slots.map(|axis| axis * (cells / 8));
        let incident_extent = slots.map(|axis| axis * (cells / divisor as u32 + 1));
        let extent = |texture: &wgpu::Texture| {
            [
                texture.width(),
                texture.height(),
                texture.depth_or_array_layers(),
            ]
        };
        if self.pools.as_ref().is_some_and(|pools| {
            extent(&pools.occupancy) == occupancy_extent
                && extent(&pools.incident) == incident_extent
        }) {
            return Ok(false);
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING;
        self.pools = Some(Pools {
            occupancy: texture(
                &self.device,
                "砖块占用标志",
                occupancy_extent,
                wgpu::TextureDimension::D3,
                super::shader_sources::rg16_storage_format(&self.device),
                usage,
            ),
            incident: texture(
                &self.device,
                "体积入射光",
                incident_extent,
                wgpu::TextureDimension::D3,
                wgpu::TextureFormat::Rgba16Float,
                usage,
            ),
        });
        self.groups.clear();
        Ok(true)
    }

    pub(crate) fn set_flow_detail(&mut self, velocity: &wgpu::Texture, strength: f32) {
        let strength = if strength.is_finite() {
            strength.clamp(0., 0.25)
        } else {
            0.
        };
        if self.detail_strength != strength {
            // Paused view: refresh the display copy and derived lighting, never the solver.
            self.invalidate();
            self.detail_strength = strength;
        }
        self.detail_velocity = (strength > 0.).then(|| velocity.clone());
    }

    fn prepare_groups(&self, source: &RenderSource<'_>) -> Result<Groups> {
        let directory = self.directory.as_ref().context("渲染页表尚未初始化")?;
        let pools = self.pools.as_ref().context("光照池尚未初始化")?;
        let coarse_smoke = source.field != source.smoke;
        let smooth_field = if coarse_smoke {
            source.field
        } else {
            source.field_scratch
        };
        let smooth_smoke = if coarse_smoke {
            source.smoke_scratch
        } else {
            smooth_field
        };
        let [
            raw_field,
            raw_smoke,
            field,
            smoke,
            incident,
            occupancy,
            pages,
            boxes,
            spectrum,
        ] = [
            source.field,
            source.smoke,
            smooth_field,
            smooth_smoke,
            &pools.incident,
            &pools.occupancy,
            &directory.pages,
            &directory.boxes,
            &self.spectrum,
        ]
        .map(|texture| texture.create_view(&Default::default()));
        let flow = self
            .detail_velocity
            .as_ref()
            .unwrap_or(source.field)
            .create_view(&Default::default());
        let transport = self.transport.as_ref().unwrap_or(&self.empty_transport);
        let maps = self.scattering.geometry();
        let groups = LIGHTING_KERNELS
            .iter()
            .filter(|&&(name, _)| {
                name != if coarse_smoke {
                    "smoothSmoke"
                } else {
                    "smoothCoarseSmoke"
                }
            })
            .map(|&(name, bindings)| {
                let smoothing = name.starts_with("smooth");
                let entries = bindings
                    .iter()
                    .map(|&binding| {
                        use wgpu::BindingResource::{Sampler, TextureView};
                        let resource = match binding {
                            0 => self.parameters.as_entire_binding(),
                            1 => TextureView(if smoothing { &raw_field } else { &field }),
                            2 => Sampler(&self.sampler),
                            3 => TextureView(&incident),
                            4 => TextureView(&occupancy),
                            5 | 9 => TextureView(&pages),
                            6 => source.zeroed.as_entire_binding(),
                            7 => TextureView(&field),
                            8 => TextureView(if smoothing { &raw_smoke } else { &smoke }),
                            10 => TextureView(&boxes),
                            11 => TextureView(&spectrum),
                            12 => source.brick_pages.as_entire_binding(),
                            13 => directory.tiles.as_entire_binding(),
                            14 => source.active.as_entire_binding(),
                            17 => TextureView(&smoke),
                            31 => TextureView(&flow),
                            32 => self.detail_params.as_entire_binding(),
                            18 => self.scattering.0.as_entire_binding(),
                            19 => transport.params.as_entire_binding(),
                            20 => TextureView(&transport.density),
                            21 => TextureView(&transport.indirect),
                            22 => TextureView(&maps.0),
                            23 => TextureView(&maps.1),
                            24 => Sampler(&self.scattering.3),
                            _ => anyhow::bail!("未知体积光照绑定 {binding}"),
                        };
                        Ok(wgpu::BindGroupEntry { binding, resource })
                    })
                    .collect::<Result<Vec<_>>>()?;
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(name),
                    layout: &self.pipelines[name].get_bind_group_layout(0),
                    entries: &entries,
                });
                Ok((name, group))
            })
            .collect::<Result<_>>()?;
        Ok(Groups {
            maps,
            field: source.field.clone(),
            smoke: source.smoke.clone(),
            field_scratch: source.field_scratch.clone(),
            smoke_scratch: source.smoke_scratch.clone(),
            pages: source.brick_pages.clone(),
            active: source.active.clone(),
            zeroed: source.zeroed.clone(),
            detail_velocity: self.detail_velocity.clone(),
            groups,
        })
    }

    /// 必须提交编码器。调用方丢弃编码器时应调用 invalidate，使页表和光照在下一帧重建。
    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        params: OpticalParameters,
        divisor: GridDivisor,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) -> Result<bool> {
        self.encode_pass(
            queue,
            encoder,
            source,
            params,
            divisor,
            timestamp_writes,
            false,
        )
    }

    /// The light reduction only needs smoothed densities and brick metadata.
    /// Defer incident lighting until this frame's emitters have been packed.
    pub(crate) fn prepare_fields(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        params: OpticalParameters,
        divisor: GridDivisor,
    ) -> Result<bool> {
        self.encode_pass(queue, encoder, source, params, divisor, None, true)
    }

    pub(crate) fn has_scene_lighting(&self) -> bool {
        self.pending_scattering
    }

    pub(crate) fn set_transport(&mut self, scene: Option<&SmokeTransport>) {
        let next = scene.map(|s| &s.input);
        if self.transport.as_ref().map(|t| &t.params) != next.map(|t| &t.params) {
            self.groups.clear();
            self.transport = next.cloned();
            self.last_lit = None;
        }
    }

    pub(crate) fn scattering_target(&mut self) -> ScatteringTarget {
        self.pending_scattering = true;
        self.scattering.clone()
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_pass(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        params: OpticalParameters,
        divisor: GridDivisor,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
        fields_only: bool,
    ) -> Result<bool> {
        let dynamic = !fields_only && std::mem::take(&mut self.pending_scattering);
        if !fields_only && !dynamic {
            self.set_transport(None);
        }
        for offset in source.dispatch_offsets {
            ensure!(
                offset.is_multiple_of(4)
                    && offset
                        .checked_add(12)
                        .is_some_and(|end| end <= source.dispatch.size()),
                "体积光照间接派发参数越界"
            );
        }
        let changed = self.update_directory(queue, source)?;
        let resized = self.update_pools(source, divisor)?;
        if source.boxes.is_empty() {
            return Ok(false);
        }
        let stepped = self.last_step != Some(source.step);
        // The camera or another system can move even on a paused solver step.
        let relight = dynamic
            || changed
            || resized
            || self.last_params != Some(params)
            || self
                .last_lit
                .is_none_or(|last| source.step < last || source.step - last >= 2);
        if !stepped && !relight {
            return Ok(false);
        }
        queue.write_buffer(&self.parameters, 0, bytemuck::bytes_of(&params));
        let maps = self.scattering.geometry();
        self.groups.retain(|g| g.maps == maps);
        let group_index = self.groups.iter().position(|group| {
            group.detail_velocity == self.detail_velocity
                && &group.field == source.field
                && &group.smoke == source.smoke
                && &group.field_scratch == source.field_scratch
                && &group.smoke_scratch == source.smoke_scratch
                && &group.pages == source.brick_pages
                && &group.active == source.active
                && &group.zeroed == source.zeroed
        });
        let group_index = match group_index {
            Some(index) => index,
            None => {
                if self.groups.len() == 4 {
                    self.groups.clear();
                }
                self.groups.push(self.prepare_groups(source)?);
                self.groups.len() - 1
            }
        };
        if !fields_only && !dynamic && self.last_lit.is_none() {
            encoder.clear_buffer(&self.scattering.0, 0, None);
        }
        let groups = &self.groups[group_index].groups;
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("体积光照与占用"),
            timestamp_writes,
        });
        let set_pipeline = |pass: &mut wgpu::ComputePass<'_>, name| {
            pass.set_pipeline(&self.pipelines[name]);
            pass.set_bind_group(0, &groups[name], &[]);
        };
        if stepped || changed {
            set_pipeline(&mut pass, "exportPages");
            let groups = (source.brick_pages.size() / 4).div_ceil(64);
            let groups = u32::try_from(groups)?;
            pass.dispatch_workgroups(groups.min(DISPATCH_ROW), groups.div_ceil(DISPATCH_ROW), 1);
        }
        if stepped || changed || resized {
            // Two overlapping 0.5 s advection windows. Keep the phase exact even for long runs.
            let phase = (source.step % 30) as f32 / 30.;
            queue.write_buffer(
                &self.detail_params,
                0,
                bytemuck::bytes_of(&[self.detail_strength, phase, 0., 0.]),
            );
            let coarse = source.field != source.smoke;
            set_pipeline(
                &mut pass,
                if coarse {
                    "smoothCoarseSmoke"
                } else {
                    "smoothSmoke"
                },
            );
            pass.dispatch_workgroups_indirect(
                source.dispatch,
                source.dispatch_offsets[usize::from(coarse)],
            );
            set_pipeline(&mut pass, "buildOccupancy");
            pass.dispatch_workgroups_indirect(source.dispatch, source.dispatch_offsets[2]);
        }
        if fields_only {
            // Do not invalidate self.last_lit here: keep the cached lighting step
            // valid so the subsequent camera pass only re-runs full buildLighting
            // when lighting is actually stale, changed, or dynamic.
        } else if relight {
            set_pipeline(&mut pass, "buildLighting");
            pass.dispatch_workgroups_indirect(source.dispatch, source.dispatch_offsets[2]);
            // Never reuse camera-dependent illumination as the standalone cache.
            self.last_lit = (!dynamic).then_some(source.step);
            self.last_params = Some(params);
        } else {
            set_pipeline(&mut pass, "lightFresh");
            pass.dispatch_workgroups_indirect(source.dispatch, source.dispatch_offsets[3]);
        }
        self.last_step = Some(source.step);
        Ok(true)
    }

    pub fn invalidate(&mut self) {
        self.scattering.set_geometry(None);
        self.set_transport(None);
        self.pending_scattering = false;
        self.last_step = None;
        self.last_lit = None;
        self.last_params = None;
    }

    pub fn render_textures(
        &self,
    ) -> Option<(
        &wgpu::Texture,
        &wgpu::Texture,
        &wgpu::Texture,
        &wgpu::Texture,
    )> {
        let directory = self.directory.as_ref()?;
        let pools = self.pools.as_ref()?;
        Some((
            &directory.pages,
            &directory.boxes,
            &pools.occupancy,
            &pools.incident,
        ))
    }

    pub fn memory_bytes(&self) -> u64 {
        let bpp = |format: wgpu::TextureFormat| -> u64 {
            match format {
                wgpu::TextureFormat::R16Float => 2,
                wgpu::TextureFormat::Rg16Float | wgpu::TextureFormat::R32Float => 4,
                wgpu::TextureFormat::Rgba16Float => 8,
                wgpu::TextureFormat::Rgba32Float => 16,
                _ => 4,
            }
        };
        let bytes = |texture: &wgpu::Texture| {
            u64::from(texture.width())
                * u64::from(texture.height())
                * u64::from(texture.depth_or_array_layers())
                * bpp(texture.format())
        };
        // Only the two 1³ fallback views belong to this solver. The host
        // owns one shared transport atlas set for the whole scene view.
        self.scattering.0.size()
            + self.detail_params.size()
            + self.empty_transport.params.size()
            + 2
            + 8
            + self
                .directory
                .as_ref()
                .map_or(0, |d| bytes(&d.pages) + bytes(&d.boxes) + d.tiles.size())
            + self
                .pools
                .as_ref()
                .map_or(0, |p| bytes(&p.occupancy) + bytes(&p.incident))
    }

    pub(crate) fn tiles(&self) -> Option<&wgpu::Buffer> {
        self.directory.as_ref().map(|directory| &directory.tiles)
    }
}
