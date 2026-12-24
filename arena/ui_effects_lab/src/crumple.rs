//! 揉纸删除：原样移植草稿 paper-crumple-webgpu.html。
//!
//! demo 是 WebGPU compute 布料：64 列网格（ny 按 1.44:2 卡面推导为 89）、
//! Verlet 积分 + 噪声褶皱力 + 扭转、12 邻居约束迭代（拉伸/剪切/弯曲）、
//! 球半径收拢、空间哈希自碰撞（摩擦 + 位移钳制），固定 1/60 步进、
//! 子步 4、迭代 10。绘制为绕 z/y 旋转 + 透视缩放 + 导数法线明暗 +
//! 背面纸色，MSAA4 + 深度，CSS drop-shadow。
//!
//! 与 demo 的差异仅在宿主集成：
//! - 卡面纹理改为等价程序化绘制（日落/文档两版同 demo art()），
//!   拖放图片走纹理采样；完成一轮后日落/文档自动交替（同 demo doc^=1）。
//! - 进度可拖动：布料是状态模拟，拖回/复位时从平整网格按固定步长
//!   确定性重放到目标时刻（seed 在一次触发内不变）。
//! - 面板暴露 demo 的 radius/amp/pull/twist 四个参数（默认值/范围同 demo），
//!   其余参数取 demo 默认值常量。

use wgpu::util::DeviceExt;

use crate::sim::{CRUMPLE_TOTAL, Effect, State, crumple_dissolve_phase};

// demo DEF 默认值（未上滑杆的全部取此）
const COLS: u32 = 64;
const SUB: u32 = 4;
const ITER: u32 = 10;
const THICK: f32 = 1.1;
const FRIC: f32 = 0.1;
const STRETCH: f32 = 0.85;
const SHEAR: f32 = 0.5;
const BEND: f32 = 0.12;
const DAMP: f32 = 0.96;
const FREQ: f32 = 3.5;
const CRUMPLE_SECS: f32 = 0.85;
const FLY_SECS: f32 = 0.55;
const ARC: f32 = 150.0;
const SPIN: f32 = 6.0;
const CARD_W: f32 = 1.44; // demo 平整网格 x ∈ [-0.72, 0.72], y ∈ [-1, 1]

fn rows() -> u32 {
    // demo: ny = round((nx-1)*2/1.44)+1
    (((COLS - 1) as f32 * 2.0 / CARD_W).round() as u32) + 1
}

fn flat_positions() -> Vec<f32> {
    let (nx, ny) = (COLS, rows());
    let mut flat = Vec::with_capacity((nx * ny * 4) as usize);
    for j in 0..ny {
        for i in 0..nx {
            flat.extend_from_slice(&[
                (i as f32 / (nx - 1) as f32 - 0.5) * CARD_W,
                1.0 - j as f32 / (ny - 1) as f32 * 2.0,
                0.0,
                1.0,
            ]);
        }
    }
    flat
}

fn indices() -> Vec<u32> {
    let (nx, ny) = (COLS, rows());
    let mut idx = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = j * nx + i;
            idx.extend_from_slice(&[a, a + nx, a + 1, a + 1, a + nx, a + nx + 1]);
        }
    }
    idx
}

/// demo step() 的 uniform 数组（顺序同 SIM struct U，末尾补 pad）。
fn step_uniform(step: u32, state: &State) -> [f32; 20] {
    let t = step as f32 / 60.0;
    let k = (t / CRUMPLE_SECS).min(1.0);
    let e = k * k * (3.0 - 2.0 * k);
    let (nx, ny) = (COLS as f32, rows() as f32);
    [
        nx,
        ny,
        1.0 / 60.0 / SUB as f32,
        DAMP.powf(1.0 / SUB as f32),
        STRETCH,
        SHEAR,
        BEND,
        1.3 + (state.params[0] - 1.3) * e, // radius
        state.params[2],                   // pull
        state.params[1],                   // amp
        FREQ,
        state.crumple_seed,
        state.params[3], // twist
        k,
        CARD_W / (nx - 1.0),
        2.0 / (ny - 1.0),
        THICK * CARD_W / (nx - 1.0),
        FRIC,
        1.0, // self-collision on（demo 默认勾选）
        0.0,
    ]
}

/// demo frame() 的舞台几何：A 卡片位、B 垃圾桶位、size、飞行贝塞尔。
/// 揉团消解（第 10 项）复用同一布料：原地（舞台中心）揉团、不飞行，
/// 末位 pad 传消解阶段进度给 fs 做阈值消解 + 余烬前沿。
fn draw_uniform(state: &State, width: f32, height: f32) -> [f32; 12] {
    if state.effect == Effect::CrumpleDissolve {
        let dp = crumple_dissolve_phase(state.progress);
        let e = dp * dp * (3.0 - 2.0 * dp);
        return [
            state.home[0],
            state.home[1] - e * 26.0, // 消解时缓缓上浮（灰飞感）
            width,
            height,
            (width * 0.24).min(height * 0.29),
            1.0 - e * 0.16, // 消解中微微收缩
            e * 0.9,        // 缓慢翻转，露出不同折面被啃食
            state.art,
            COLS as f32,
            rows() as f32,
            state.image_aspect,
            dp,
        ];
    }
    let size = (width * 0.14).min(height * 0.17);
    let a = [width * 0.22, height * 0.5];
    let b = [width * 0.82, height * 0.52];
    let t = state.progress * CRUMPLE_TOTAL;
    let mut org = a;
    let mut scale = 1.0f32;
    let mut rot = 0.0f32;
    let u = (t - CRUMPLE_SECS - 0.25) / FLY_SECS;
    if u > 0.0 {
        let v = u.min(1.0);
        let c = [(a[0] + b[0]) / 2.0, a[1].min(b[1]) - ARC * 2.0];
        for i in 0..2 {
            org[i] = (1.0 - v).powi(2) * a[i] + 2.0 * v * (1.0 - v) * c[i] + v * v * b[i];
        }
        org[1] += (44.0f32).min(((u - 1.0) * FLY_SECS * 220.0).max(0.0));
        scale = 1.0 + ((28.0 / (state.params[0] * size)).min(1.0) - 1.0) * v;
        rot = SPIN * v;
    }
    [
        org[0],
        org[1],
        width,
        height,
        size,
        scale,
        rot,
        state.art,
        COLS as f32,
        rows() as f32,
        state.image_aspect,
        0.0,
    ]
}

struct Target {
    width: u32,
    height: u32,
    msaa_view: wgpu::TextureView,
    resolve_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    composite_group: wgpu::BindGroup,
}

pub struct Crumple {
    integrate: wgpu::ComputePipeline,
    insert: wgpu::ComputePipeline,
    solve: wgpu::ComputePipeline,
    draw: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    compute_groups: [wgpu::BindGroup; 2],
    draw_layout: wgpu::BindGroupLayout,
    composite_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    draw_groups: [wgpu::BindGroup; 2],
    uniform_slots: wgpu::Buffer,
    draw_uniform: wgpu::Buffer,
    pos_bufs: [wgpu::Buffer; 3],
    /// 空间哈希：前 65536 个 i32 桶头 + 其后每粒子一个链槽（合并以满足
    /// 宿主 max_storage_buffers_per_shader_stage = 4，见 crumple.wgsl）。
    hash: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    flat: Vec<f32>,
    cur: usize,
    simulated_steps: u32,
    generation: u32,
    target: Option<Target>,
}

const SLOT: u64 = 256;
const SLOTS: u64 = 256;

impl Crumple {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, image: &wgpu::Texture) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paper crumple (demo port)"),
            source: wgpu::ShaderSource::Wgsl(include_str!("crumple.wgsl").into()),
        });
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: if read_only {
                    wgpu::BufferBindingType::Storage { read_only: true }
                } else {
                    wgpu::BufferBindingType::Storage { read_only: false }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crumple compute layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(80),
                    },
                    count: None,
                },
                storage(1, true),
                storage(2, false),
                storage(3, false),
                storage(4, false),
            ],
        });
        let compute_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("crumple compute pipeline layout"),
                bind_group_layouts: &[Some(&compute_layout)],
                immediate_size: 0,
            });
        let make_compute = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&compute_pipeline_layout),
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let integrate = make_compute("integrate");
        let insert = make_compute("insert");
        let solve = make_compute("solve");

        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crumple draw layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
            ],
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("crumple composite layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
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
        let draw_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("crumple draw pipeline layout"),
            bind_group_layouts: &[Some(&draw_layout)],
            immediate_size: 0,
        });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("crumple composite pipeline layout"),
                bind_group_layouts: &[Some(&composite_layout)],
                immediate_size: 0,
            });
        // demo: multisample 4 + depth24plus less/write
        let draw = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("crumple draw"),
            layout: Some(&draw_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: 4,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("crumple composite"),
            layout: Some(&composite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_composite"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_composite"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let flat = flat_positions();
        let mk = |size: u64, usage: wgpu::BufferUsages| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("crumple buffer"),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let pos_bufs = [
            mk(flat.len() as u64 * 4, wgpu::BufferUsages::STORAGE),
            mk(flat.len() as u64 * 4, wgpu::BufferUsages::STORAGE),
            mk(flat.len() as u64 * 4, wgpu::BufferUsages::STORAGE),
        ];
        let hash = mk(
            (65536 + COLS * rows()) as u64 * 4,
            wgpu::BufferUsages::STORAGE,
        );
        let uniform_slots = mk(SLOT * SLOTS, wgpu::BufferUsages::UNIFORM);
        let draw_uniform = mk(48, wgpu::BufferUsages::UNIFORM);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("crumple sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let compute_groups = [0usize, 1].map(|c| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("crumple compute group"),
                layout: &compute_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &uniform_slots,
                            offset: 0,
                            size: wgpu::BufferSize::new(80),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: pos_bufs[c].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: pos_bufs[1 - c].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: pos_bufs[2].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: hash.as_entire_binding(),
                    },
                ],
            })
        });
        let idx = indices();
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("crumple indices"),
            contents: bytemuck::cast_slice(&idx),
            usage: wgpu::BufferUsages::INDEX,
        });
        let draw_groups = Self::make_draw_groups(
            device,
            &draw_layout,
            &draw_uniform,
            &pos_bufs,
            &sampler,
            image,
        );
        Self {
            integrate,
            insert,
            solve,
            draw,
            composite,
            compute_groups,
            draw_layout,
            composite_layout,
            sampler,
            draw_groups,
            uniform_slots,
            draw_uniform,
            pos_bufs,
            hash,
            index_buffer,
            index_count: idx.len() as u32,
            flat,
            cur: 0,
            simulated_steps: 0,
            generation: u32::MAX,
            target: None,
        }
    }

    fn make_draw_groups(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        draw_uniform: &wgpu::Buffer,
        pos_bufs: &[wgpu::Buffer; 3],
        sampler: &wgpu::Sampler,
        image: &wgpu::Texture,
    ) -> [wgpu::BindGroup; 2] {
        let view = image.create_view(&Default::default());
        [0usize, 1].map(|c| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("crumple draw group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: draw_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: pos_bufs[c].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            })
        })
    }

    /// 拖放图片替换卡面后重建绘制 bind group（pos 双缓冲各一份）。
    pub fn set_image(&mut self, device: &wgpu::Device, image: &wgpu::Texture) {
        self.draw_groups = Self::make_draw_groups(
            device,
            &self.draw_layout,
            &self.draw_uniform,
            &self.pos_bufs,
            &self.sampler,
            image,
        );
    }

    fn dispatch(
        pass: &mut wgpu::ComputePass<'_>,
        pipeline: &wgpu::ComputePipeline,
        groups: &[wgpu::BindGroup; 2],
        cur: &mut usize,
        slot: u64,
        dispatch: u32,
        swap: bool,
    ) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &groups[*cur], &[slot as u32]);
        pass.dispatch_workgroups(dispatch, 1, 1);
        if swap {
            *cur ^= 1;
        }
    }

    fn ensure_target(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height)
        {
            return;
        }
        let make = |sample_count: u32, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("crumple offscreen"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let msaa = make(4, wgpu::TextureFormat::Rgba8UnormSrgb);
        let resolve = make(1, wgpu::TextureFormat::Rgba8UnormSrgb);
        let depth = make(4, wgpu::TextureFormat::Depth24Plus);
        let composite_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("crumple composite group"),
            layout: &self.composite_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.draw_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &resolve.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        self.target = Some(Target {
            width,
            height,
            msaa_view: msaa.create_view(&Default::default()),
            resolve_view: resolve.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            composite_group,
        });
    }

    /// 编码进宿主 encoder：布料步进（至 progress 对应时刻）+ 离屏绘制 + 合成。
    /// 背景（桶盖）须已画入 host_view，桶身在调用方于本函数后叠加，
    /// 复刻 demo 的 z 序 lid < canvas < can。
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        host_view: &wgpu::TextureView,
        state: &State,
        width: f32,
        height: f32,
        target_width: u32,
        target_height: u32,
    ) {
        self.ensure_target(device, target_width.max(1), target_height.max(1));
        let target_steps = (state.progress * CRUMPLE_TOTAL * 60.0).round() as u32;
        if state.crumple_generation != self.generation || target_steps < self.simulated_steps {
            // demo reset()：三份位置缓冲全写平整网格
            for buf in &self.pos_bufs {
                queue.write_buffer(buf, 0, bytemuck::cast_slice(&self.flat));
            }
            self.cur = 0;
            self.simulated_steps = 0;
            self.generation = state.crumple_generation;
        }
        let dispatch = (COLS * rows()).div_ceil(64);
        while self.simulated_steps < target_steps {
            let step = self.simulated_steps + 1;
            let slot = ((step - 1) as u64 % SLOTS) * SLOT;
            queue.write_buffer(
                &self.uniform_slots,
                slot,
                bytemuck::cast_slice(&step_uniform(step, state)),
            );
            for _ in 0..SUB {
                // 只清桶头区（前 65536 个 i32）；链槽每子步 insert 全量覆写
                encoder.clear_buffer(&self.hash, 0, Some(65536 * 4));
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("crumple cloth"),
                    timestamp_writes: None,
                });
                // demo 顺序：integrate(换) -> insert(不换) -> solve×iter(换)
                Self::dispatch(
                    &mut pass,
                    &self.integrate,
                    &self.compute_groups,
                    &mut self.cur,
                    slot,
                    dispatch,
                    true,
                );
                Self::dispatch(
                    &mut pass,
                    &self.insert,
                    &self.compute_groups,
                    &mut self.cur,
                    slot,
                    dispatch,
                    false,
                );
                for _ in 0..ITER {
                    Self::dispatch(
                        &mut pass,
                        &self.solve,
                        &self.compute_groups,
                        &mut self.cur,
                        slot,
                        dispatch,
                        true,
                    );
                }
            }
            self.simulated_steps = step;
        }
        queue.write_buffer(
            &self.draw_uniform,
            0,
            bytemuck::cast_slice(&draw_uniform(state, width, height)),
        );
        let target = self.target.as_ref().expect("target");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("crumple draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.msaa_view,
                    resolve_target: Some(&target.resolve_view),
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.draw);
            pass.set_bind_group(0, &self.draw_groups[self.cur], &[]);
            pass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("crumple composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: host_view,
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
            pass.set_pipeline(&self.composite);
            pass.set_bind_group(0, &target.composite_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
