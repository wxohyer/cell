//! 将当前步的稀疏烟密度重采样到宿主提供的三维纹理。每个系统占一段 Z，
//! 局部边界与页表来自同一步，阴影和相机体积共用平滑结果。

use super::options::SimulationGrid;
use crate::engine::volume_lighting::{RenderSource, VolumeLighting};
use wgpu::util::DeviceExt;

/// 每个系统使用一个立方体，沿 Z 紧密排列。
pub const SMOKE_EDGE: u32 = 64;

/// 烟雾阴影/散射图集的存储纹理格式：原生支持窄格式时使用 `R16Float`，WebGPU 回退到 `Rgba16Float`。
pub fn smoke_atlas_format(device: &wgpu::Device) -> wgpu::TextureFormat {
    crate::engine::shader_sources::r16_storage_format(device)
}

/// 纹理边界或槽位变化时更换缓冲，已经编码但尚未提交的帧仍引用原参数。
pub(super) struct SmokeParams {
    region: [[i32; 4]; 3],
    pub buffer: wgpu::Buffer,
}

pub struct SmokeGrid {
    pub min: [f64; 3],
    pub size: [f64; 3],
    region: [[i32; 4]; 3],
    params: wgpu::Buffer,
    field: wgpu::Texture,
    pages: wgpu::Texture,
    boxes: wgpu::Texture,
}

impl SmokeGrid {
    pub(super) fn prepare(
        device: &wgpu::Device,
        cached: &mut Option<SmokeParams>,
        source: &RenderSource<'_>,
        lighting: &VolumeLighting,
        grid: SimulationGrid,
        slot: u32,
    ) -> Option<Self> {
        let (pages, boxes, ..) = lighting.render_textures()?;
        let bounds = source.boxes.iter().copied().reduce(|a, b| a.union(b))?;
        // BrickBox.max 包含末砖。粗烟与细场共用砖号和物理边界。
        let extent: [i32; 3] = std::array::from_fn(|i| bounds.max[i] - bounds.min[i] + 1);
        let brick = f64::from(grid.voxel_size) * f64::from(source.brick_cells);
        let shift = (source.brick_cells / grid.smoke_divisor as u32).ilog2();
        let [x, y, z] = bounds.min;
        let [w, h, d] = extent;
        let region = [
            [x, y, z, source.boxes.len() as i32],
            [w, h, d, shift as i32],
            [slot as i32, 0, 0, 0],
        ];
        if cached
            .as_ref()
            .is_none_or(|previous| previous.region != region)
        {
            *cached = Some(SmokeParams {
                region,
                buffer: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("烟影稀疏采样参数"),
                    usage: wgpu::BufferUsages::UNIFORM,
                    contents: bytemuck::cast_slice(&region),
                }),
            });
        }
        Some(Self {
            min: bounds.min.map(|x| f64::from(x) * brick),
            size: extent.map(|x| f64::from(x) * brick),
            region,
            params: cached.as_ref()?.buffer.clone(),
            field: if source.smoke == source.field {
                source.field_scratch
            } else {
                source.smoke_scratch
            }
            .clone(),
            pages: pages.clone(),
            boxes: boxes.clone(),
        })
    }
}

pub struct SmokePacker(wgpu::ComputePipeline);

impl SmokePacker {
    pub fn new(device: &wgpu::Device) -> Self {
        let raw_source = concat!(
            include_str!("../engine/shaders/pool.wgsl"),
            "\n",
            include_str!("../engine/shaders/volume-bricks.wgsl"),
            "\n",
            include_str!("../engine/shaders/smoke-shadow.wgsl")
        );
        let source = crate::engine::shader_sources::adapt_storage_formats_wgsl(
            raw_source,
            crate::engine::shader_sources::supports_narrow_float_storage(device),
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("稀疏烟影"),
            source: wgpu::ShaderSource::Wgsl(source),
        });
        Self(
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("稀疏烟影"),
                layout: None,
                module: &shader,
                entry_point: Some("packSmoke"),
                compilation_options: Default::default(),
                cache: None,
            }),
        )
    }

    /// 将所有体素（包括空白区域）覆盖写入 R16Float，避免退去的烟雾留下旧阴影。
    pub fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        grid: &SmokeGrid,
        sampler: &wgpu::Sampler,
        destination: &wgpu::TextureView,
    ) {
        self.encode_slab(
            device,
            encoder,
            grid,
            sampler,
            destination,
            grid.region[2][0] as u32,
            SMOKE_EDGE,
        );
    }

    // The transport atlas also includes non-shadow-casting receivers.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode_slab(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        grid: &SmokeGrid,
        sampler: &wgpu::Sampler,
        destination: &wgpu::TextureView,
        slot: u32,
        edge: u32,
    ) {
        use wgpu::BindingResource as R;
        let mut region = grid.region;
        region[2][0] = slot as i32;
        let params = (region != grid.region).then(|| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("散射烟域采样参数"),
                usage: wgpu::BufferUsages::UNIFORM,
                contents: bytemuck::cast_slice(&region),
            })
        });
        let [smoke, pages, boxes] =
            [&grid.field, &grid.pages, &grid.boxes].map(|t| t.create_view(&Default::default()));
        let resources = [
            params.as_ref().unwrap_or(&grid.params).as_entire_binding(),
            R::TextureView(&smoke),
            R::TextureView(&pages),
            R::TextureView(&boxes),
            R::Sampler(sampler),
            R::TextureView(destination),
        ];
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("稀疏烟影"),
            layout: &self.0.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 6, _>(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: resources[i].clone(),
            }),
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("烟密度重采样"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.0);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(edge / 4, edge / 4, edge / 4);
    }
}
