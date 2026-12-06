//! 有界稀疏烟火求解器。砖块槽位由 GPU 分配，压力使用多重网格。

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Weak},
};

use anyhow::{Context, Result, ensure};

use super::{
    curl_noise::create_curl_noise,
    flame::{FlameSettings, pack_flame_step},
    kernel_layouts::{FLUID_KERNELS, fluid_binding_layout},
    pool_layout::{GridDivisor, PoolLayout, PoolLimits},
    pressure_solver::{PressureBricks, PressureSolver},
    scene_geometry::{Bounds, MeshRasterizer, UploadedTileLists, tile_lists},
    shader_sources::{FLUID_SOURCE, fluid_first_order_source},
    tile_directory::{BRICKS_PER_TILE, HASH_ROW, RECORD_WORDS, TILE_BRICK_COUNT, TileDirectory},
    volume_lighting::{BrickBox, RenderSource},
};
use crate::gpu_timing::GpuTiming;
use crate::library::{
    fire_simulation::{SimulationBackend, SimulationFrame, SolverStats},
    handles::{ColliderFrame, Source, SourceShape, SurfaceSample},
    options::{DebugField, Emission, ForceField, SimulationGrid, Vec3},
};

const TILE_WORDS: u64 = 28;
const SPLIT: u32 = 65535;
const VELOCITY: u64 = 0;
const VELOCITY_TALL: u64 = 12;
const FIELD: u64 = 24;
const ZERO_VELOCITY: u64 = 36;
const ZERO_FIELD: u64 = 48;
const ACTIVE: u64 = 60;
const ZEROED: u64 = 72;
const OCTETS: u64 = 84;
const SMOKE_RENDER: u64 = 144;
const SCENE_BUFFER_SIZES: [(u32, u64); 8] = [
    (9, 80),
    (10, 112),
    (25, 4),
    (26, 4),
    (27, 48),
    (30, 80),
    (31, 4),
    (70, 4),
];

#[derive(Clone, Copy)]
enum Work {
    Indirect(u64),
    Direct(u32, u32),
}

struct Texture {
    raw: wgpu::Texture,
    view: wgpu::TextureView,
}

impl Texture {
    fn new(
        device: &wgpu::Device,
        label: &str,
        size: wgpu::Extent3d,
        dimension: wgpu::TextureDimension,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> Self {
        let raw = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension,
            format,
            usage,
            view_formats: &[],
        });
        let view = raw.create_view(&Default::default());
        Self { raw, view }
    }
}

struct SceneBuffer {
    buffer: wgpu::Buffer,
    contents: Vec<u8>,
}

struct GridTextures {
    velocity: Texture,
    velocity_back: Texture,
    curl: Texture,
    field: Texture,
    field_forward: Texture,
    field_corrected: Texture,
    expansion: Texture,
    donors: Texture,
    smoke: Option<[Texture; 3]>,
}

struct TileResources {
    pages: wgpu::Buffer,
    activity: wgpu::Buffer,
    state: wgpu::Buffer,
    active: wgpu::Buffer,
    zeroed: wgpu::Buffer,
    ranks: wgpu::Buffer,
    records: Texture,
    hash: Texture,
    entries: Texture,
    brick_records: Texture,
}

struct ActivityReadback {
    receiver: std::sync::mpsc::Receiver<bool>,
    coordinates: Vec<Option<[i32; 3]>>,
}

struct PackedMesh {
    directory_version: u64,
    sources: Vec<MeshPayload>,
    records: u32,
}

struct MeshPayload {
    samples: Weak<[SurfaceSample]>,
    area: f32,
    emission: Emission,
    velocity: Vec3,
    response: f32,
}

impl MeshPayload {
    fn new(source: &Source) -> Self {
        let SourceShape::Mesh {
            area, ref samples, ..
        } = source.shape
        else {
            unreachable!("网格发射载荷需要表面样本");
        };
        Self {
            samples: Arc::downgrade(samples),
            area,
            emission: source.emission,
            velocity: source.velocity,
            response: source.velocity_response,
        }
    }

    fn matches(&self, source: &Source) -> bool {
        let SourceShape::Mesh {
            area, ref samples, ..
        } = source.shape
        else {
            return false;
        };
        std::ptr::addr_eq(self.samples.as_ptr(), Arc::as_ptr(samples))
            && self.area == area
            && self.emission == source.emission
            && self.velocity == source.velocity
            && self.response == source.velocity_response
    }
}

pub struct SparseFluid {
    device: wgpu::Device,
    queue: wgpu::Queue,
    grid: SimulationGrid,
    slots: u32,
    tiles: u32,
    side: u32,
    directory: TileDirectory,
    rasterizer: MeshRasterizer,
    packed_mesh: Option<PackedMesh>,
    uploaded_tile_lists: Option<UploadedTileLists>,
    version: u64,
    clusters: Vec<BrickBox>,
    cluster_tiles: Vec<[i32; 4]>,
    tables: Vec<[i32; 4]>,
    boxes: Vec<BrickBox>,
    content: Vec<([i32; 3], BrickBox)>,
    tile: TileResources,
    textures: GridTextures,
    field_params: wgpu::Buffer,
    growth_params: wgpu::Buffer,
    velocity_params: wgpu::Buffer,
    smoke_params: wgpu::Buffer,
    flame_params: wgpu::Buffer,
    flame_knots: wgpu::Buffer,
    flame_settings: Option<[f32; 5]>,
    dispatch: wgpu::Buffer,
    free: wgpu::Buffer,
    pool_state: wgpu::Buffer,
    pressure: [wgpu::Buffer; 2],
    latest_pressure: wgpu::Buffer,
    divergence: wgpu::Buffer,
    solids: wgpu::Buffer,
    sampler: wgpu::Sampler,
    noise: wgpu::TextureView,
    noise_sampler: wgpu::Sampler,
    scene: HashMap<u32, SceneBuffer>,
    pipelines: HashMap<&'static str, wgpu::ComputePipeline>,
    // 两组绑定对应场和速度纹理的两种读写顺序。
    groups: RefCell<[HashMap<&'static str, wgpu::BindGroup>; 2]>,
    pressure_solver: PressureSolver,
    steps: u64,
    time: f64,
    may_have_flame: bool,
    source_ids: BTreeSet<u64>,
    debug: DebugField,
    geometry_dirty: bool,
    active_voxels: u64,
    limited: bool,
    pool_exhausted: bool,
    activity_read: wgpu::Buffer,
    activity_readback: Option<ActivityReadback>,
    timing: Option<GpuTiming>,
}

fn buffer(device: &wgpu::Device, name: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(name),
        size: size.max(4).next_multiple_of(4),
        usage,
        mapped_at_creation: false,
    })
}

impl SparseFluid {
    pub fn grid(&self) -> SimulationGrid {
        self.grid
    }

    /// 在给定容量内创建完整的砖块分配、对流、压力投影及渲染读出资源。
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        grid: SimulationGrid,
        slots: u32,
        tiles: u32,
    ) -> Result<Self> {
        grid.validate()?;
        ensure!(
            device.features().contains(wgpu::Features::SHADER_F16),
            "稀疏求解需要设备启用 SHADER_F16"
        );
        let layout = PoolLayout::new(
            grid.brick_size,
            grid.velocity_divisor,
            PoolLimits::from(&device.limits()),
        )
        .context("设备无法容纳稀疏砖块池")?;
        let brick = grid.brick_size as u32;
        let velocity = brick / grid.velocity_divisor as u32;
        let smoke = brick / grid.smoke_divisor as u32;
        ensure!(
            slots > 0
                && slots <= (layout.max_voxels() / u64::from(brick.pow(3))) as u32
                && slots <= 1 << 20,
            "稀疏砖块容量超过设备或索引上限"
        );
        ensure!(
            (1..=device.limits().max_texture_dimension_2d.min(4096)).contains(&tiles),
            "瓦片容量超过设备上限"
        );
        let field_extent = layout
            .field_extent(u64::from(slots))
            .context("无效标量砖块尺寸")?;
        let side = field_extent.width / (brick + 1);
        ensure!(
            side <= 256 && field_extent.depth_or_array_layers / (brick + 1) <= 65536,
            "砖块纹理的槽位坐标无法压入页表"
        );
        let shape = |edge: u32| wgpu::Extent3d {
            width: side * edge,
            height: field_extent.height / (brick + 1) * edge,
            depth_or_array_layers: field_extent.depth_or_array_layers / (brick + 1) * edge,
        };
        let field_usage = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::STORAGE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST;
        use wgpu::{TextureDimension::D3, TextureFormat as F};
        let texture =
            |label, edge, format| Texture::new(device, label, shape(edge), D3, format, field_usage);
        let solid_bytes = u64::from(slots) * u64::from(brick.pow(3)) / 8;
        let pressure_bytes = u64::from(slots) * u64::from(velocity.pow(3)) * 2;
        let limits = device.limits();
        ensure!(
            solid_bytes.max(pressure_bytes)
                <= limits
                    .max_buffer_size
                    .min(limits.max_storage_buffer_binding_size),
            "稀疏缓冲区超过设备限制"
        );
        let mut donor_extent = shape(brick);
        if grid.velocity_divisor == GridDivisor::Full {
            donor_extent.width *= 2;
        }
        ensure!(
            donor_extent.width <= limits.max_texture_dimension_3d,
            "供体纹理超出设备限制"
        );
        let textures = GridTextures {
            velocity: texture("速度 A", velocity + 1, F::Rgba16Float),
            velocity_back: texture("速度 B", velocity + 1, F::Rgba16Float),
            curl: texture("速度旋度与修正", velocity + 1, F::Rgba16Float),
            field: texture("标量场", brick + 1, F::Rgba16Float),
            field_forward: texture("标量预测", brick + 1, F::Rgba16Float),
            field_corrected: texture("标量修正", brick + 1, F::Rgba16Float),
            expansion: texture("火焰目标散度", brick + 1, F::R16Float),
            donors: Texture::new(
                device,
                "对流供体",
                donor_extent,
                D3,
                if grid.scalar_correction {
                    F::Rgba32Uint
                } else {
                    F::R32Uint
                },
                field_usage,
            ),
            smoke: (grid.smoke_divisor != GridDivisor::Full).then(|| {
                ["烟雾 A", "烟雾预测", "烟雾 B"].map(|name| texture(name, smoke + 1, F::R16Float))
            }),
        };
        use wgpu::BufferUsages as U;
        let storage = U::STORAGE | U::COPY_DST | U::COPY_SRC;
        let uniform = |name, size| buffer(device, name, size, U::UNIFORM | U::COPY_DST);
        let dispatch = buffer(device, "砖块间接派发", 156, storage | U::INDIRECT);
        let tile = Self::create_tile_resources(device, tiles);
        let velocity_params = uniform("速度网格参数", 192);
        let solids = buffer(device, "固体体素", solid_bytes, storage);
        let bricks = PressureBricks {
            list: tile.active.clone(),
            zeroed: tile.zeroed.clone(),
            dispatch: dispatch.clone(),
            solids: solids.clone(),
            directory: [
                &tile.records,
                &tile.hash,
                &tile.entries,
                &tile.brick_records,
            ]
            .map(|texture| texture.view.clone()),
            tile_count: tiles,
            slots,
            fine_offset: VELOCITY,
            octets_offset: OCTETS,
            zeroed_offset: ZEROED,
            coarse_offsets: vec![96, 108, 120, 132],
        };
        let pressure_solver =
            PressureSolver::new(device, velocity_params.clone(), velocity, bricks)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("稀疏烟火求解"),
            source: wgpu::ShaderSource::Wgsl(if grid.scalar_correction {
                FLUID_SOURCE.into()
            } else {
                fluid_first_order_source().into()
            }),
        });
        let pipelines = FLUID_KERNELS
            .iter()
            .map(|&(name, bindings)| {
                let entries = bindings
                    .iter()
                    .map(|&binding| fluid_binding_layout(binding, grid.scalar_correction))
                    .collect::<Vec<_>>();
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some(name),
                    entries: &entries,
                });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(name),
                    bind_group_layouts: &[Some(&layout)],
                    immediate_size: 0,
                });
                let constants = [("SCALAR_MACCORMACK", f64::from(grid.scalar_correction))];
                let specialization = matches!(
                    name,
                    "advectScalars" | "evolveFields" | "advectSmoke" | "evolveSmoke"
                );
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    module: &module,
                    layout: Some(&layout),
                    entry_point: Some(name),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: if specialization { &constants } else { &[] },
                        ..Default::default()
                    },
                    cache: None,
                });
                (name, pipeline)
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let (noise, noise_sampler) = create_curl_noise(device, queue);
        let scene = SCENE_BUFFER_SIZES
            .into_iter()
            .map(|(binding, size)| {
                (
                    binding,
                    SceneBuffer {
                        buffer: buffer(device, "场景参数存储", size, storage),
                        contents: Vec::new(),
                    },
                )
            })
            .collect();
        let pressure =
            ["细层压力 A", "细层压力 B"].map(|name| buffer(device, name, pressure_bytes, storage));
        let latest_pressure = pressure[0].clone();
        let mut result = Self {
            device: device.clone(),
            queue: queue.clone(),
            grid,
            slots,
            tiles,
            side,
            directory: TileDirectory::new(true),
            rasterizer: MeshRasterizer::default(),
            packed_mesh: None,
            uploaded_tile_lists: None,
            version: 0,
            clusters: Vec::new(),
            cluster_tiles: Vec::new(),
            boxes: Vec::new(),
            tables: Vec::new(),
            content: Vec::new(),
            field_params: uniform("标量网格参数", 192),
            growth_params: uniform("砖块池扩容参数", 16),
            velocity_params,
            smoke_params: uniform("烟雾网格参数", 192),
            flame_params: uniform("火焰演化参数", 48),
            flame_knots: buffer(device, "火焰响应曲线", 192, storage),
            flame_settings: None,
            dispatch,
            textures,
            tile,
            free: buffer(device, "砖块空闲栈", u64::from(slots) * 4, storage),
            pool_state: buffer(device, "稀疏池状态", 16, storage),
            pressure,
            latest_pressure,
            divergence: buffer(device, "速度散度", pressure_bytes, storage),
            solids,
            sampler,
            noise: noise.create_view(&Default::default()),
            noise_sampler,
            scene,
            pipelines,
            groups: RefCell::default(),
            pressure_solver,
            steps: 0,
            time: 0.0,
            may_have_flame: false,
            source_ids: BTreeSet::new(),
            debug: DebugField::Beauty,
            geometry_dirty: true,
            active_voxels: 0,
            limited: false,
            pool_exhausted: false,
            activity_read: buffer(
                device,
                "稀疏瓦片活动回读",
                16 + u64::from(tiles) * 4,
                U::MAP_READ | U::COPY_DST,
            ),
            activity_readback: None,
            timing: GpuTiming::new(device, queue, &["分配", "对流", "压力", "投影与回读"]),
        };
        result.reset()?;
        Ok(result)
    }

    fn create_tile_resources(device: &wgpu::Device, tiles: u32) -> TileResources {
        let bricks = u64::from(tiles) * u64::from(TILE_BRICK_COUNT);
        let usage = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST;
        let make = |name, size| buffer(device, name, size, usage);
        let make_texture = |name, width, height, format| {
            Texture::new(
                device,
                name,
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                wgpu::TextureDimension::D2,
                format,
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::STORAGE_BINDING
                    | wgpu::TextureUsages::COPY_DST,
            )
        };
        use wgpu::TextureFormat::{R32Sint, Rgba32Sint};
        TileResources {
            pages: make("砖块页索引", bricks * 4),
            activity: make("砖块与瓦片内容", (bricks + u64::from(tiles)) * 4),
            state: make("砖块状态", bricks * 4),
            active: make("活跃砖块列表", (bricks + 1) * 4),
            zeroed: make("清零砖块列表", (bricks * 4 + 1) * 4),
            ranks: make("砖块分配顺序", bricks.div_ceil(256) * 8),
            records: make_texture("瓦片记录", RECORD_WORDS as u32 / 4, tiles, Rgba32Sint),
            hash: make_texture(
                "瓦片哈希",
                HASH_ROW as u32,
                (tiles * 2)
                    .max(HASH_ROW as u32)
                    .next_power_of_two()
                    .div_ceil(HASH_ROW as u32),
                Rgba32Sint,
            ),
            entries: make_texture("砖块条目", TILE_BRICK_COUNT, tiles, R32Sint),
            brick_records: make_texture(
                "砖块邻接记录",
                (u64::from(TILE_BRICK_COUNT) * TILE_WORDS / 4) as u32,
                tiles,
                Rgba32Sint,
            ),
        }
    }

    fn write_texture(
        &self,
        texture: &Texture,
        first: u32,
        rows: u32,
        row_bytes: u32,
        bytes: &[u8],
    ) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture.raw,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: first,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row_bytes),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: texture.raw.width(),
                height: rows,
                depth_or_array_layers: 1,
            },
        );
    }

    fn clear_slots(&self, first: u32, count: u32) {
        let words = (count * TILE_BRICK_COUNT) as usize;
        let offset = u64::from(first) * u64::from(TILE_BRICK_COUNT) * 4;
        let minus_one = vec![-1_i32; words];
        let zero = vec![0_u32; words];
        self.queue
            .write_buffer(&self.tile.pages, offset, bytemuck::cast_slice(&minus_one));
        self.queue
            .write_buffer(&self.tile.state, offset, bytemuck::cast_slice(&zero));
        self.queue
            .write_buffer(&self.tile.activity, offset, bytemuck::cast_slice(&zero));
        self.write_texture(
            &self.tile.entries,
            first,
            count,
            TILE_BRICK_COUNT * 4,
            bytemuck::cast_slice(&minus_one),
        );
    }

    fn update_tiles(&mut self, frame: &SimulationFrame) -> Result<()> {
        self.limited = self.pool_exhausted;
        self.poll_activity();
        self.directory.retire(self.steps);
        self.directory.set_ground(frame.options.grid.ground);
        let brick_width = self.grid.voxel_size * self.grid.brick_size as u32 as f32;
        let tile_width = brick_width * BRICKS_PER_TILE as f32;
        let mut source_boxes = Vec::with_capacity(frame.sources.len());
        for source in &frame.sources {
            let margin = if matches!(source.shape, SourceShape::Mesh { .. }) {
                self.grid.voxel_size
            } else {
                source.outward_speed.abs() * 0.25
            };
            let bounds = self.rasterizer.bounds(source)?.grow(margin);
            let tiles = bounds
                .grow(tile_width + 2.0 * brick_width)
                .lattice(tile_width);
            let capacity = self.tiles as usize;
            if !self
                .directory
                .try_need(tiles.min, tiles.max, self.steps, capacity)?
            {
                self.limited = true;
                // 先缩掉传播外圈。预算仍不足时，只保留能容纳的发射中心。
                let region = bounds.lattice(tile_width);
                if !self
                    .directory
                    .try_need(region.min, region.max, self.steps, capacity)?
                {
                    let mut center = Bounds::centered(source.position, [0.0; 3])
                        .lattice(tile_width)
                        .min;
                    if frame.options.grid.ground {
                        center[1] = center[1].max(0);
                    }
                    let _ = self
                        .directory
                        .try_need(center, center, self.steps, capacity)?;
                }
            }
            source_boxes.push(bounds.lattice(brick_width));
        }
        let changed = self.directory.changed();
        if changed {
            self.upload_directory()?;
        }
        self.update_render_bounds(&source_boxes, frame.options.grid.ground, changed);
        Ok(())
    }

    fn upload_directory(&mut self) -> Result<()> {
        let table = self.directory.tables(self.tiles as usize)?;
        self.cluster_tiles = table.tiles;
        self.clusters = table.boxes;
        self.write_texture(
            &self.tile.records,
            0,
            self.tiles,
            RECORD_WORDS as u32 * 4,
            bytemuck::cast_slice(&table.records),
        );
        // 着色器使用哈希纹理的实际尺寸作为掩码，表必须按同一容量建立。
        let hash_capacity = self.tile.hash.raw.height() as usize * HASH_ROW;
        let mut hash = vec![[-1_i32; 4]; hash_capacity];
        for [x, y, z, slot] in table.hash.into_iter().filter(|slot| slot[3] >= 0) {
            let address = x.wrapping_mul(73_856_093)
                ^ y.wrapping_mul(19_349_663)
                ^ z.wrapping_mul(83_492_791);
            let mut i = address as usize & (hash_capacity - 1);
            while hash[i][3] >= 0 {
                i = (i + 1) & (hash_capacity - 1);
            }
            hash[i] = [x, y, z, slot];
        }
        self.write_texture(
            &self.tile.hash,
            0,
            self.tile.hash.raw.height(),
            HASH_ROW as u32 * 16,
            bytemuck::cast_slice(&hash),
        );
        let created = self.directory.take_created().collect::<Vec<_>>();
        for slot in created {
            self.clear_slots(slot as u32, 1);
        }
        self.geometry_dirty = true;
        self.pressure_solver.invalidate_geometry();
        Ok(())
    }

    /// 从发射范围和异步回读的内部占用裁剪渲染域，保留插值和传播需要的外圈。
    fn update_render_bounds(
        &mut self,
        sources: &[BrickBox],
        ground: bool,
        directory_changed: bool,
    ) {
        let mut bounds = vec![None::<BrickBox>; self.clusters.len()];
        let mut include = |tile: [i32; 3], region: BrickBox| {
            if let Some(slot) = self.directory.slot(tile) {
                let index = self.cluster_tiles[slot][3] as usize;
                if let Some(bounds) = bounds.get_mut(index) {
                    *bounds = Some(bounds.map_or(region, |old| old.union(region)));
                }
            }
        };
        for &(tile, region) in &self.content {
            include(tile, region);
        }
        for &region in sources {
            let mut center: [i32; 3] = std::array::from_fn(|axis| {
                ((i64::from(region.min[axis]) + i64::from(region.max[axis])).div_euclid(2)) as i32
            });
            if ground {
                center[1] = center[1].max(0);
            }
            include(
                center.map(|value| value.div_euclid(BRICKS_PER_TILE)),
                region,
            );
        }
        let mut indices = vec![-1; bounds.len()];
        let mut boxes = Vec::with_capacity(bounds.len());
        for (index, (region, parent)) in bounds.into_iter().zip(&self.clusters).enumerate() {
            if let Some(region) = region.and_then(|region| region.padded_in(2, *parent)) {
                indices[index] = boxes.len() as i32;
                boxes.push(region);
            }
        }
        if directory_changed || boxes != self.boxes {
            self.version = self.version.wrapping_add(1);
            self.tables.clone_from(&self.cluster_tiles);
            for tile in &mut self.tables {
                if tile[3] >= 0 {
                    tile[3] = indices[tile[3] as usize];
                }
            }
            self.boxes = boxes;
        }
    }

    fn poll_activity(&mut self) {
        let Some(readback) = &self.activity_readback else {
            return;
        };
        let status = match readback.receiver.try_recv() {
            Ok(status) => status,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        };
        let readback = self.activity_readback.take().expect("回读请求已存在");
        if !status {
            return;
        }
        if let Ok(data) = self.activity_read.slice(..).get_mapped_range() {
            let data = bytemuck::cast_slice::<u8, u32>(&data);
            self.active_voxels =
                u64::from(data[0]) * u64::from((self.grid.brick_size as u32).pow(3));
            self.pool_exhausted = data[2] > 0;
            self.limited = self.pool_exhausted;
            self.content.clear();
            // 回读数据按照提交时的槽位排列，已回收的槽位可能绑定了别的坐标。
            for (slot, (&value, coord)) in data[4..].iter().zip(readback.coordinates).enumerate() {
                let Some(tile @ [x, y, z]) = coord else {
                    continue;
                };
                if value == 0 || self.directory.slot(tile) != Some(slot) {
                    continue;
                }
                let used = [0, 4, 8].map(|shift| (value >> shift) & 15);
                if used.contains(&0) {
                    continue;
                }
                self.content.push((
                    tile,
                    BrickBox {
                        min: std::array::from_fn(|axis| {
                            tile[axis] * BRICKS_PER_TILE + used[axis].trailing_zeros() as i32
                        }),
                        max: std::array::from_fn(|axis| {
                            tile[axis] * BRICKS_PER_TILE + used[axis].ilog2() as i32
                        }),
                    },
                ));
                if !matches!(
                    self.directory.try_need(
                        [x - 1, y - 1, z - 1],
                        [x + 1, y + 1, z + 1],
                        self.steps,
                        self.tiles as usize,
                    ),
                    Ok(true)
                ) {
                    self.limited = true;
                    let _ = self
                        .directory
                        .try_need(tile, tile, self.steps, self.tiles as usize);
                }
            }
        }
        self.activity_read.unmap();
    }

    fn scene_upload<T: bytemuck::Pod>(&mut self, binding: u32, values: &[T]) -> Result<bool> {
        let bytes = bytemuck::cast_slice(values);
        let target = self.scene.get_mut(&binding).context("未知场景缓冲绑定")?;
        if target.contents == bytes {
            return Ok(false);
        }
        let size = bytes.len() as u64;
        let limits = self.device.limits();
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        ensure!(size <= max, "场景缓冲超过设备限制");
        if size > target.buffer.size() {
            let padding = size.saturating_add(size / 2).min(max);
            target.buffer = buffer(
                &self.device,
                "扩容场景缓冲",
                padding,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            );
            self.groups.get_mut().iter_mut().for_each(HashMap::clear);
        }
        if size != 0 {
            self.queue.write_buffer(&target.buffer, 0, bytes);
        }
        target.contents.clear();
        target.contents.extend_from_slice(bytes);
        Ok(true)
    }

    fn pack_scene(&mut self, frame: &SimulationFrame) -> Result<u32> {
        let brick_cells = self.grid.brick_size as i32;
        let velocity_cells = brick_cells / self.grid.velocity_divisor as i32;
        let cell = self.grid.voxel_size;
        let brick_width = cell * brick_cells as f32;
        let tile_width = brick_width * 4.0;
        let mut emitter_bins = Vec::new();
        let mut collider_bins = Vec::new();
        let mut force_bins = Vec::new();
        let mut emitters = Vec::new();
        let mesh_records = self.pack_mesh_sources(frame)?;
        for source in &frame.sources {
            if let SourceShape::Sphere { radius } = source.shape {
                let bounds = self.rasterizer.bounds(source)?.grow(2.0 * brick_width);
                emitter_bins.push((
                    u32::try_from(emitters.len())?,
                    Some(bounds.lattice(tile_width)),
                ));
                let [x, y, z] = source.position;
                let [vx, vy, vz] = source.velocity;
                let [period, variation] = source.variation.unwrap_or([0.5, 0.0]);
                let rate = source.emission;
                emitters.push([
                    x,
                    y,
                    z,
                    1.0,
                    radius,
                    radius,
                    radius,
                    0.0,
                    rate.flame,
                    rate.heat,
                    rate.smoke,
                    source.velocity_response,
                    vx,
                    vy,
                    vz,
                    source.outward_speed,
                    period,
                    variation,
                    rate.fuel,
                    0.0,
                ]);
            }
        }
        let mut colliders = Vec::new();
        let mut occupancy = Vec::<u32>::new();
        for collider in &frame.colliders {
            collider_bins.push((
                u32::try_from(colliders.len())?,
                Some(Bounds::collider(collider, cell).lattice(tile_width)),
            ));
            let mut data = [0_u32; 28];
            let mut analytic = |center: Vec3, extent: Vec3, axes: [Vec3; 3], shape: f32| {
                data[..4]
                    .copy_from_slice(&[center[0], center[1], center[2], shape].map(f32::to_bits));
                data[4..7].copy_from_slice(&extent.map(f32::to_bits));
                for (i, axis) in axes.into_iter().enumerate() {
                    data[8 + i * 4..11 + i * 4].copy_from_slice(&axis.map(f32::to_bits));
                }
            };
            let unit = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            match collider {
                ColliderFrame::Sphere { center, radius } => {
                    analytic(*center, [*radius; 3], unit, 0.0)
                }
                ColliderFrame::Box {
                    center,
                    half_extents,
                    axes,
                } => analytic(*center, *half_extents, *axes, 1.0),
                ColliderFrame::Mesh {
                    origin,
                    shape,
                    occupancy_words,
                } => {
                    analytic([0.0; 3], [1.0; 3], unit, 2.0);
                    data[20..23].copy_from_slice(&origin.map(|value| value as u32));
                    data[23] = u32::try_from(occupancy.len())?;
                    for (axis, size) in shape.iter().enumerate() {
                        data[24 + axis] = u32::try_from(*size)?;
                    }
                    occupancy.extend_from_slice(occupancy_words);
                }
            };
            colliders.push(data);
        }
        let mut forces = vec![[0.0; 4]; frame.forces.len() * 5];
        let mut has_mesh_targets = false;
        let mut coverage_by_brick = BTreeMap::<usize, BTreeMap<u32, Vec<u32>>>::new();
        for (index, force) in frame.forces.iter().enumerate() {
            let (axis, strength, center, kind, scale, lift, inward) = match force.options.field {
                ForceField::Wind {
                    direction,
                    strength,
                } => (direction, strength, [0.0; 3], 0.0, 1.0, 0.0, 0.0),
                ForceField::Turbulence { strength, scale } => {
                    ([0.0, 1.0, 0.0], strength, [0.0; 3], 1.0, scale, 0.0, 0.0)
                }
                ForceField::Vortex {
                    center,
                    axis,
                    strength,
                    radius,
                    lift,
                    inward,
                } => (axis, strength, center, 2.0, radius, lift, inward),
                ForceField::Radial {
                    center,
                    strength,
                    radius,
                } => ([0.0, 1.0, 0.0], strength, center, 3.0, radius, 0.0, 0.0),
            };
            let offset = forces.len();
            let mut regions = 0_u32;
            let mut mesh = false;
            let mut reach: Option<Bounds> = None;
            for target in force.targets.iter().flatten() {
                let bounds = self.rasterizer.bounds(target)?;
                let bounds = if matches!(target.shape, SourceShape::Mesh { .. }) {
                    bounds.grow(cell * self.grid.velocity_divisor as u32 as f32)
                } else {
                    bounds
                };
                reach = Some(reach.map_or(bounds, |previous| previous.union(bounds)));
                match target.shape {
                    SourceShape::Sphere { radius } => {
                        let [x, y, z] = target.position;
                        forces.extend([[x, y, z, 1.0], [radius, radius, radius, 0.0]]);
                        regions += 1;
                    }
                    SourceShape::Mesh { .. } => {
                        mesh = true;
                        has_mesh_targets = true;
                        for &cell in self
                            .rasterizer
                            .coverage(target, cell * self.grid.velocity_divisor as u32 as f32)?
                            .keys()
                        {
                            let Some(id) = self
                                .directory
                                .brick_id(cell.map(|axis| axis.div_euclid(velocity_cells)))
                            else {
                                continue;
                            };
                            let [x, y, z] =
                                cell.map(|axis| axis.rem_euclid(velocity_cells) as usize);
                            let bit =
                                (z * velocity_cells as usize + y) * velocity_cells as usize + x;
                            let words = coverage_by_brick
                                .entry(id)
                                .or_default()
                                .entry(index as u32)
                                .or_insert_with(|| {
                                    vec![0; (velocity_cells.pow(3) as usize).div_ceil(32)]
                                });
                            words[bit / 32] |= 1 << (bit % 32);
                        }
                    }
                }
            }
            let row = index * 5;
            forces[row] = [axis[0], axis[1], axis[2], strength];
            forces[row + 1] = [center[0], center[1], center[2], kind];
            forces[row + 2] = [scale, lift, inward, 0.0];
            forces[row + 3] = [
                offset as f32,
                regions as f32,
                f32::from(mesh),
                f32::from(force.targets.is_some()),
            ];
            if let Some(bounds) = reach {
                force_bins.push((
                    u32::try_from(index)?,
                    Some(bounds.grow(brick_width).lattice(tile_width)),
                ));
            } else if force.targets.is_none() {
                force_bins.push((u32::try_from(index)?, None));
            }
        }
        // 纯解析力场不会读取网格覆盖表，跳过整片砖块目录容量的清填和比较。
        if has_mesh_targets {
            let bricks = (self.tiles * TILE_BRICK_COUNT) as usize;
            let mut force_coverage = vec![u32::MAX; bricks];
            for (id, entries) in coverage_by_brick {
                force_coverage[id] = u32::try_from(force_coverage.len())?;
                force_coverage.push(u32::try_from(entries.len())?);
                for (index, coverage) in entries {
                    force_coverage.push(index);
                    force_coverage.extend(coverage);
                }
            }
            self.scene_upload(31, &force_coverage)?;
        }
        let bins = [emitter_bins, force_bins, collider_bins];
        let directory_version = self.directory.version();
        // 发射强度等场景参数独立上传，索引与瓦片范围相同可以复用分箱。
        if !self
            .uploaded_tile_lists
            .as_ref()
            .is_some_and(|cached| cached.matches(directory_version, &bins))
        {
            let lists = tile_lists(
                self.directory.coordinates(),
                self.tiles as usize,
                bins.each_ref().map(Vec::as_slice),
            )?;
            self.scene_upload(70, &lists)?;
            self.uploaded_tile_lists = Some(UploadedTileLists {
                directory_version,
                bins,
            });
        }
        let colliders_changed =
            self.scene_upload(10, &colliders)? | self.scene_upload(25, &occupancy)?;
        if colliders_changed {
            self.geometry_dirty = true;
            self.pressure_solver.invalidate_geometry();
        }
        self.scene_upload(9, &emitters)?;
        self.scene_upload(30, &forces)?;
        Ok(mesh_records)
    }

    fn pack_mesh_sources(&mut self, frame: &SimulationFrame) -> Result<u32> {
        let sources = || {
            frame
                .sources
                .iter()
                .filter(|source| matches!(source.shape, SourceShape::Mesh { .. }))
        };
        let directory_version = self.directory.version();
        let count = sources().count();
        let cell = self.grid.voxel_size;
        // 按瓦片槽位和发射载荷复用已经上传的网格页表，保留静态表面原有精度。
        if let Some(cached) = &self.packed_mesh
            && (count == 0 || cached.directory_version == directory_version)
            && cached.sources.len() == count
            && cached
                .sources
                .iter()
                .zip(sources())
                .all(|(payload, source)| payload.matches(source))
        {
            for source in sources() {
                self.rasterizer.coverage(source, cell)?;
            }
            return Ok(cached.records);
        }
        let bricks = (self.tiles * TILE_BRICK_COUNT) as usize;
        let brick_cells = self.grid.brick_size as i32;
        let mut mesh_cells = BTreeMap::<[i32; 3], ([f32; 4], [f32; 4])>::new();
        for source in sources() {
            for (&position, &coverage) in self.rasterizer.coverage(source, cell)? {
                let (scalar, motion) = mesh_cells.entry(position).or_default();
                scalar[0] = scalar[0].max(source.emission.flame * coverage);
                scalar[1] += source.emission.heat * coverage;
                scalar[2] += source.emission.smoke * coverage;
                scalar[3] += source.emission.fuel * coverage;
                let response = source.velocity_response * coverage;
                for (axis, value) in motion.iter_mut().take(3).enumerate() {
                    *value += source.velocity[axis] * response;
                }
                motion[3] += response;
            }
        }
        let mut mesh_table = vec![-1_i32; bricks];
        let mut mesh_records = vec![[0_u32; 12]];
        for (pos, (scalar, motion)) in mesh_cells {
            let Some(id) = self
                .directory
                .brick_id(pos.map(|axis| axis.div_euclid(brick_cells)))
            else {
                continue;
            };
            let entry = if mesh_table[id] == -1 {
                let table = (mesh_table.len() - bricks) / brick_cells.pow(3) as usize;
                mesh_table[id] = i32::try_from(table)?;
                ensure!(
                    mesh_table.len().saturating_add(brick_cells.pow(3) as usize) <= 16_777_216,
                    "网格发射页表超出预算"
                );
                mesh_table.resize(mesh_table.len() + brick_cells.pow(3) as usize, 0);
                table
            } else {
                mesh_table[id] as usize
            };
            let [x, y, z] = pos.map(|axis| axis.rem_euclid(brick_cells) as usize);
            let local = x + y * brick_cells as usize + z * brick_cells.pow(2) as usize;
            mesh_table[bricks + entry * brick_cells.pow(3) as usize + local] =
                i32::try_from(mesh_records.len())?;
            let [x, y, z] = pos;
            let mut record = [0; 12];
            record[..3].copy_from_slice(&[x as u32, y as u32, z as u32]);
            record[4..8].copy_from_slice(&scalar.map(f32::to_bits));
            record[8..].copy_from_slice(&motion.map(f32::to_bits));
            mesh_records.push(record);
        }
        self.scene_upload(26, &mesh_table)?;
        self.scene_upload(27, &mesh_records)?;
        let records = u32::try_from(mesh_records.len() - 1)?;
        self.packed_mesh = Some(PackedMesh {
            directory_version,
            sources: sources().map(MeshPayload::new).collect(),
            records,
        });
        Ok(records)
    }

    fn parameters(&mut self, frame: &SimulationFrame, dt: f32, mesh_records: u32) -> Result<()> {
        let options = frame.options;
        let cell = self.grid.voxel_size;
        let brick = self.grid.brick_size as u32;
        let velocity = cell * self.grid.velocity_divisor as u32 as f32;
        let smoke = cell * self.grid.smoke_divisor as u32 as f32;
        let mut data = [0.0_f32; 48];
        data[..16].copy_from_slice(&[
            cell,
            cell,
            cell,
            dt,
            options.motion.buoyancy,
            options.flame.cooling,
            options.motion.smoke_weight,
            options.motion.damping,
            options.smoke.dissipation,
            options.motion.vorticity,
            options.grid.cutoff,
            f32::from(!self.may_have_flame),
            self.time as f32,
            self.grid.seed as f32,
            self.grid.smoke_divisor as u32 as f32,
            (brick / self.grid.smoke_divisor as u32).ilog2() as f32,
        ]);
        data[16..20].copy_from_slice(&[
            f32::from(self.geometry_dirty),
            frame.colliders.len() as f32,
            mesh_records as f32,
            f32::from(options.grid.ground),
        ]);
        data[20..28].copy_from_slice(&[
            velocity,
            velocity,
            velocity,
            (brick / self.grid.velocity_divisor as u32).ilog2() as f32,
            cell,
            cell,
            cell,
            0.0,
        ]);
        let held = self
            .slots
            .saturating_sub(options.grid.max_voxels / brick.pow(3));
        data[28..34].copy_from_slice(&[
            self.side as f32,
            self.side as f32,
            held as f32,
            brick.ilog2() as f32,
            (self.tiles * TILE_BRICK_COUNT) as f32,
            self.brick_dispatch_count() as f32,
        ]);
        data[36..40].copy_from_slice(&[
            options.fuel.ignition_heat,
            options.fuel.burn_rate,
            f32::from(options.fuel.enabled),
            1.0,
        ]);
        self.queue
            .write_buffer(&self.field_params, 0, bytemuck::cast_slice(&data));
        data[..3].fill(velocity);
        self.queue
            .write_buffer(&self.velocity_params, 0, bytemuck::cast_slice(&data));
        if self.textures.smoke.is_some() {
            data[..3].fill(smoke);
            self.queue
                .write_buffer(&self.smoke_params, 0, bytemuck::cast_slice(&data));
        }
        let flame_settings = [
            dt,
            options.flame.lifespan,
            options.flame.heat_rate,
            options.flame.smoke_rate,
            options.flame.expansion_rate,
        ];
        // 固定步长下，火焰曲线和燃烧速率只在参数改变时上传。
        if self.flame_settings != Some(flame_settings) {
            let flame = pack_flame_step(
                &FlameSettings {
                    lifespan: options.flame.lifespan,
                    heat_rate: options.flame.heat_rate,
                    smoke_rate: options.flame.smoke_rate,
                    expansion_rate: options.flame.expansion_rate,
                    ..FlameSettings::default()
                },
                dt,
            )?;
            self.queue
                .write_buffer(&self.flame_params, 0, bytemuck::bytes_of(&flame.uniform));
            self.queue
                .write_buffer(&self.flame_knots, 0, bytemuck::cast_slice(&flame.ramps));
            self.flame_settings = Some(flame_settings);
        }
        Ok(())
    }

    fn pass(
        &self,
        pass: &mut wgpu::ComputePass<'_>,
        name: &'static str,
        work: Work,
        params: &wgpu::Buffer,
        overrides: &[(u32, wgpu::BindingResource<'_>)],
    ) -> Result<()> {
        let mut groups = self.groups.borrow_mut();
        let groups = &mut groups[(self.steps & 1) as usize];
        let pipeline = &self.pipelines[name];
        let group = if let Some(group) = groups.get(name) {
            group
        } else {
            groups
                .entry(name)
                .or_insert(self.prepare_group(name, pipeline, params, overrides)?)
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        match work {
            Work::Indirect(offset) => pass.dispatch_workgroups_indirect(&self.dispatch, offset),
            Work::Direct(x, y) => pass.dispatch_workgroups(x, y, 1),
        }
        Ok(())
    }

    fn prepare_group(
        &self,
        name: &'static str,
        pipeline: &wgpu::ComputePipeline,
        params: &wgpu::Buffer,
        overrides: &[(u32, wgpu::BindingResource<'_>)],
    ) -> Result<wgpu::BindGroup> {
        use wgpu::BindingResource::{Sampler as S, TextureView as T};
        let v = &self.textures;
        let tile = &self.tile;
        let default = |binding| match binding {
            0 => Some(params.as_entire_binding()),
            1 => Some(T(&v.velocity.view)),
            2 => Some(T(&v.field.view)),
            3 => Some(T(&v.curl.view)),
            4 => Some(self.latest_pressure.as_entire_binding()),
            8 => Some(S(&self.sampler)),
            11 => Some(T(&self.noise)),
            12 => Some(S(&self.noise_sampler)),
            15 => Some(T(&v.expansion.view)),
            22 => Some(self.flame_params.as_entire_binding()),
            23 => Some(self.flame_knots.as_entire_binding()),
            36 => Some(tile.activity.as_entire_binding()),
            37 | 41 => Some(tile.active.as_entire_binding()),
            39 => Some(tile.state.as_entire_binding()),
            43 => Some(self.dispatch.as_entire_binding()),
            45 => Some(tile.pages.as_entire_binding()),
            46 => Some(self.free.as_entire_binding()),
            47 => Some(self.pool_state.as_entire_binding()),
            48 | 49 => Some(tile.zeroed.as_entire_binding()),
            51 => Some(self.growth_params.as_entire_binding()),
            57 => Some(tile.ranks.as_entire_binding()),
            63 => Some(T(&tile.records.view)),
            64 => Some(T(&tile.hash.view)),
            65 | 69 => Some(T(&tile.entries.view)),
            66 | 67 => Some(T(&tile.brick_records.view)),
            71 | 72 => Some(self.solids.as_entire_binding()),
            73 => Some(T(v
                .smoke
                .as_ref()
                .map_or(&v.field.view, |smoke| &smoke[0].view))),
            _ => self
                .scene
                .get(&binding)
                .map(|buffer| buffer.buffer.as_entire_binding()),
        };
        let (_, bindings) = FLUID_KERNELS
            .iter()
            .find(|&&(entry, _)| entry == name)
            .context("缺少流体绑定定义")?;
        let entries = bindings
            .iter()
            .map(|&binding| {
                let resource = overrides
                    .iter()
                    .find(|(k, _)| *k == binding)
                    .map(|(_, value)| value.clone())
                    .or_else(|| default(binding))
                    .with_context(|| format!("流体管线 {name} 缺少绑定 {binding}"))?;
                Ok(wgpu::BindGroupEntry { binding, resource })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(name),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        }))
    }

    // 按当前槽位的排列扩容。复制仍然存活的场和固体位图，预测纹理由后续步骤重建。
    fn grow_pool(&mut self, budget: u32, target: u64) -> Result<()> {
        let edge = self.grid.brick_size as u32;
        let velocity = edge / self.grid.velocity_divisor as u32;
        let layout = PoolLayout::new(
            self.grid.brick_size,
            self.grid.velocity_divisor,
            PoolLimits::from(&self.device.limits()),
        )
        .context("设备无法扩容砖块池")?;
        let limit = (layout.max_voxels() / u64::from(edge.pow(3)))
            .min(u64::from(budget / edge.pow(3)))
            .min(1 << 20);
        let next = target
            .min(limit)
            .next_multiple_of(u64::from(self.side))
            .min(limit) as u32;
        if next <= self.slots {
            return Ok(());
        }
        let field = layout
            .field_extent(u64::from(next))
            .context("扩容后标量纹理超出设备限制")?;
        let shape = |edge_size| wgpu::Extent3d {
            width: self.side * edge_size,
            height: field.height / (edge + 1) * edge_size,
            depth_or_array_layers: field.depth_or_array_layers / (edge + 1) * edge_size,
        };
        let added = next - self.slots;
        use wgpu::BufferUsages as U;
        let storage = U::STORAGE | U::COPY_DST | U::COPY_SRC;
        let free = buffer(
            &self.device,
            "扩容后的空闲砖块栈",
            u64::from(next) * 4,
            storage,
        );
        let scalars = u64::from(next) * u64::from(velocity.pow(3)) * 2;
        let pressure = ["扩容细层压力 A", "扩容细层压力 B"]
            .map(|name| buffer(&self.device, name, scalars, storage));
        let divergence = buffer(&self.device, "扩容速度散度", scalars, storage);
        let solids = buffer(
            &self.device,
            "扩容固体体素",
            u64::from(next) * u64::from(edge.pow(3)) / 8,
            storage,
        );
        self.pressure_solver.set_bricks(PressureBricks {
            list: self.tile.active.clone(),
            zeroed: self.tile.zeroed.clone(),
            dispatch: self.dispatch.clone(),
            solids: solids.clone(),
            directory: [
                &self.tile.records,
                &self.tile.hash,
                &self.tile.entries,
                &self.tile.brick_records,
            ]
            .map(|texture| texture.view.clone()),
            tile_count: self.tiles,
            slots: next,
            fine_offset: VELOCITY,
            octets_offset: OCTETS,
            zeroed_offset: ZEROED,
            coarse_offsets: vec![96, 108, 120, 132],
        })?;
        self.groups.get_mut().iter_mut().for_each(HashMap::clear);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("扩容稀疏砖块池"),
            });
        let mut resize = |old: &Texture, extent, preserve| {
            let texture = Texture::new(
                &self.device,
                "扩容稀疏体积",
                extent,
                wgpu::TextureDimension::D3,
                old.raw.format(),
                old.raw.usage(),
            );
            if preserve {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &old.raw,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture.raw,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    old.raw.size(),
                );
            }
            texture
        };
        let v = &mut self.textures;
        v.velocity = resize(&v.velocity, shape(velocity + 1), true);
        v.velocity_back = resize(&v.velocity_back, shape(velocity + 1), false);
        v.curl = resize(&v.curl, shape(velocity + 1), false);
        v.field = resize(&v.field, field, true);
        v.field_forward = resize(&v.field_forward, field, false);
        v.field_corrected = resize(&v.field_corrected, field, false);
        v.expansion = resize(&v.expansion, field, true);
        if let Some(smoke) = &mut v.smoke {
            let extent = shape(edge / self.grid.smoke_divisor as u32 + 1);
            for (index, texture) in smoke.iter_mut().enumerate() {
                *texture = resize(texture, extent, index == 0);
            }
        }
        let mut donor_extent = shape(edge);
        if self.grid.velocity_divisor == GridDivisor::Full {
            donor_extent.width *= 2;
        }
        v.donors = resize(&v.donors, donor_extent, false);
        encoder.copy_buffer_to_buffer(&self.free, 0, &free, u64::from(added) * 4, self.free.size());
        encoder.copy_buffer_to_buffer(&self.solids, 0, &solids, 0, self.solids.size());
        self.queue.write_buffer(
            &self.growth_params,
            0,
            bytemuck::cast_slice(&[self.slots, added, 0, 0]),
        );
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            self.pass(
                &mut pass,
                "growFreeList",
                Work::Direct(added.div_ceil(64), 1),
                &self.field_params,
                &[(46, free.as_entire_binding())],
            )?;
        }
        self.queue.submit([encoder.finish()]);
        self.free = free;
        self.solids = solids;
        self.divergence = divergence;
        self.latest_pressure = pressure[0].clone();
        self.pressure = pressure;
        self.slots = next;
        self.pool_exhausted = false;
        Ok(())
    }

    fn requested_slots(&self, frame: &SimulationFrame, dt: f32) -> u64 {
        let edge = self.grid.brick_size as u32;
        let brick = self.grid.voxel_size * edge as f32;
        let velocity = self.grid.voxel_size * self.grid.velocity_divisor as u32 as f32;
        let occupied = self.active_voxels / u64::from(edge.pow(3));
        let mut reserve = 0_u64;
        // 一次性爆发在本步需要槽位，等到统计回读再扩容会漏掉这次注入。
        for source in &frame.sources {
            if let SourceShape::Sphere { radius } = source.shape
                && !self.source_ids.contains(&source.id)
            {
                let count = source.velocity.into_iter().fold(1_u64, |count, direction| {
                    let pad = brick
                        .min(2.0 * velocity + (direction.abs() + source.outward_speed.abs()) * dt);
                    let width = 2.0 * (radius.max(0.03) + pad) / brick;
                    count.saturating_mul((width.ceil() as u64).saturating_add(1))
                });
                reserve = reserve.saturating_add(count);
            }
        }
        let proactive = if reserve == 0 {
            0
        } else {
            occupied
                .saturating_add(reserve)
                .saturating_mul(3)
                .div_ceil(2)
        };
        let reactive = if self.pool_exhausted {
            (u64::from(self.slots) * 3 / 2).max(u64::from(self.slots) + 1)
        } else {
            0
        };
        proactive.max(reactive)
    }

    fn run_step(&mut self, frame: &SimulationFrame, dt: f32) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        let cpu_start =
            (self.timing.is_some() && self.steps % 60 == 59).then(web_time::Instant::now);
        ensure!(
            dt.is_finite() && dt > 0.0 && dt <= 1.0 / 30.0,
            "稀疏仿真步长越界"
        );
        frame.options.validate()?;
        self.rasterizer.begin_step();
        self.update_tiles(frame)?;
        let requested = self.requested_slots(frame, dt);
        if requested > u64::from(self.slots) {
            self.grow_pool(frame.options.grid.max_voxels, requested)?;
        }
        let mesh_records = self.pack_scene(frame)?;
        self.may_have_flame |= frame.options.fuel.enabled
            || frame
                .sources
                .iter()
                .any(|source| source.emission.flame > 0.0);
        self.parameters(frame, dt, mesh_records)?;
        let bricks = self.tiles * TILE_BRICK_COUNT;
        let dispatch_bricks = self.brick_dispatch_count();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("稀疏流体固定步"),
            });
        if let Some(timing) = &mut self.timing {
            timing.begin();
        }
        encoder.clear_buffer(&self.tile.active, 0, Some(4));
        encoder.clear_buffer(&self.tile.zeroed, 0, Some(4));
        encoder.clear_buffer(
            &self.tile.activity,
            u64::from(bricks) * 4,
            Some(u64::from(self.tiles) * 4),
        );
        let v = &self.textures;
        use wgpu::BindingResource::TextureView as T;
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("分配和初始化活跃砖块"),
                timestamp_writes: self.timing.as_ref().and_then(|timer| timer.compute(0)),
            });
            let params = &self.field_params;
            for (name, work) in [
                (
                    "buildBricks",
                    Work::Direct(dispatch_bricks.div_ceil(256), 1),
                ),
                ("freeBricks", Work::Direct(dispatch_bricks.div_ceil(64), 1)),
                (
                    "allocateBricks",
                    Work::Direct(dispatch_bricks.div_ceil(64), 1),
                ),
                ("linkBricks", Work::Direct(dispatch_bricks.div_ceil(64), 1)),
                ("finishBricks", Work::Direct(1, 1)),
            ] {
                self.pass(&mut pass, name, work, params, &[])?;
            }
            let solid = if self.geometry_dirty {
                Work::Direct(dispatch_bricks.min(SPLIT), dispatch_bricks.div_ceil(SPLIT))
            } else {
                Work::Indirect(ZEROED)
            };
            self.pass(&mut pass, "buildSolids", solid, params, &[])?;
        }
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("稀疏对流与外力"),
                timestamp_writes: self.timing.as_ref().and_then(|timer| timer.compute(1)),
            });
            let vel = &self.velocity_params;
            let field = &self.field_params;
            self.pass(
                &mut pass,
                "zeroVelocityBricks",
                Work::Indirect(ZERO_VELOCITY),
                vel,
                &[
                    (6, T(&v.velocity.view)),
                    (58, T(&v.velocity_back.view)),
                    (59, T(&v.curl.view)),
                    (7, self.pressure[0].as_entire_binding()),
                    (60, self.pressure[1].as_entire_binding()),
                    (61, self.divergence.as_entire_binding()),
                ],
            )?;
            self.pass(
                &mut pass,
                "zeroFieldBricks",
                Work::Indirect(ZERO_FIELD),
                field,
                &[
                    (6, T(&v.field.view)),
                    (58, T(&v.field_forward.view)),
                    (59, T(&v.field_corrected.view)),
                    (16, T(&v.expansion.view)),
                ],
            )?;
            if let Some(smoke) = &v.smoke {
                self.pass(
                    &mut pass,
                    "zeroSmokeBricks",
                    Work::Indirect(ZEROED),
                    &self.smoke_params,
                    &[
                        (16, T(&smoke[0].view)),
                        (74, T(&smoke[1].view)),
                        (75, T(&smoke[2].view)),
                    ],
                )?;
            }
            self.pass(
                &mut pass,
                "advectVelocityWithBounds",
                Work::Indirect(VELOCITY_TALL),
                vel,
                &[
                    (6, T(&v.velocity_back.view)),
                    (13, T(&v.donors.view)),
                    (19, T(&v.field_corrected.view)),
                    (29, T(&v.field_forward.view)),
                ],
            )?;
            self.pass(
                &mut pass,
                "correctVelocity",
                Work::Indirect(VELOCITY_TALL),
                vel,
                &[
                    (3, T(&v.velocity_back.view)),
                    (5, T(&v.donors.view)),
                    (6, T(&v.curl.view)),
                    (20, T(&v.field_forward.view)),
                    (21, T(&v.field_corrected.view)),
                ],
            )?;
            self.pass(
                &mut pass,
                "advectScalars",
                Work::Indirect(FIELD),
                field,
                &[(6, T(&v.field_forward.view)), (13, T(&v.donors.view))],
            )?;
            self.pass(
                &mut pass,
                "evolveFields",
                Work::Indirect(FIELD),
                field,
                &[
                    (3, T(&v.field_forward.view)),
                    (5, T(&v.donors.view)),
                    (6, T(&v.field_corrected.view)),
                    (16, T(&v.expansion.view)),
                ],
            )?;
            if let Some(smoke) = &v.smoke {
                self.pass(
                    &mut pass,
                    "advectSmoke",
                    Work::Indirect(ACTIVE),
                    &self.smoke_params,
                    &[(13, T(&v.donors.view)), (16, T(&smoke[1].view))],
                )?;
                self.pass(
                    &mut pass,
                    "evolveSmoke",
                    Work::Indirect(ACTIVE),
                    &self.smoke_params,
                    &[
                        (2, T(&v.field_corrected.view)),
                        (3, T(&smoke[1].view)),
                        (5, T(&v.donors.view)),
                        (16, T(&smoke[2].view)),
                    ],
                )?;
            }
            if frame.options.motion.vorticity > 0.0 {
                self.pass(
                    &mut pass,
                    "computeCurl",
                    Work::Indirect(VELOCITY),
                    vel,
                    &[(1, T(&v.curl.view)), (6, T(&v.velocity.view))],
                )?;
            }
            let smoke = v
                .smoke
                .as_ref()
                .map_or(&v.field_corrected.view, |smoke| &smoke[2].view);
            self.pass(
                &mut pass,
                "applyForces",
                Work::Indirect(VELOCITY),
                vel,
                &[
                    (1, T(&v.curl.view)),
                    (2, T(&v.field_corrected.view)),
                    (3, T(&v.velocity.view)),
                    (6, T(&v.velocity_back.view)),
                    (73, T(smoke)),
                ],
            )?;
            self.pass(
                &mut pass,
                "computeDivergence",
                Work::Indirect(VELOCITY),
                vel,
                &[
                    (1, T(&v.velocity_back.view)),
                    (7, self.divergence.as_entire_binding()),
                ],
            )?;
        }
        self.latest_pressure = self.pressure_solver.encode(
            &mut encoder,
            &self.pressure,
            &self.divergence,
            1,
            self.timing.as_ref().and_then(|timer| timer.compute(2)),
        )?;
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("稀疏速度压力投影"),
                timestamp_writes: self.timing.as_ref().and_then(|timer| timer.compute(3)),
            });
            self.pass(
                &mut pass,
                "project",
                Work::Indirect(VELOCITY),
                &self.velocity_params,
                &[
                    (1, T(&v.velocity_back.view)),
                    (4, self.latest_pressure.as_entire_binding()),
                    (6, T(&v.curl.view)),
                ],
            )?;
            if matches!(self.debug, DebugField::Pressure | DebugField::Divergence) {
                let field = if self.debug == DebugField::Pressure {
                    &self.latest_pressure
                } else {
                    &self.divergence
                };
                self.pass(
                    &mut pass,
                    "exportScalars",
                    Work::Indirect(VELOCITY),
                    &self.velocity_params,
                    &[(4, field.as_entire_binding()), (6, T(&v.field.view))],
                )?;
            }
        }
        let capture = self.activity_readback.is_none();
        if capture {
            encoder.copy_buffer_to_buffer(&self.tile.active, 0, &self.activity_read, 0, 4);
            encoder.copy_buffer_to_buffer(&self.pool_state, 0, &self.activity_read, 4, 8);
            encoder.copy_buffer_to_buffer(
                &self.tile.activity,
                u64::from(bricks) * 4,
                &self.activity_read,
                16,
                u64::from(self.tiles) * 4,
            );
            encoder.clear_buffer(&self.pool_state, 4, Some(4));
        }
        if let Some(timing) = &mut self.timing {
            timing.finish(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        if let Some(timing) = &mut self.timing {
            timing.submitted();
        }
        if capture {
            let (sender, receiver) = std::sync::mpsc::channel();
            self.activity_read
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = sender.send(result.is_ok());
                });
            self.activity_readback = Some(ActivityReadback {
                receiver,
                coordinates: self.directory.coordinates().collect(),
            });
        }
        let v = &mut self.textures;
        std::mem::swap(&mut v.field, &mut v.field_corrected);
        std::mem::swap(&mut v.velocity, &mut v.curl);
        if let Some(smoke) = &mut v.smoke {
            smoke.swap(0, 2);
        }
        self.steps += 1;
        self.time += f64::from(dt);
        self.source_ids.clear();
        self.source_ids
            .extend(frame.sources.iter().map(|source| source.id));
        self.geometry_dirty = false;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(started) = cpu_start {
            crate::gpu_timing::report(&format!(
                "CPU {} · 求解 {:.3} ms · 活跃体素 {} · 瓦片 {}",
                self.steps,
                started.elapsed().as_secs_f64() * 1e3,
                self.active_voxels,
                self.directory.slots_used(),
            ));
        }
        Ok(())
    }

    fn brick_dispatch_count(&self) -> u32 {
        // 跳过目录中从未分配的尾部。已回收的中间槽位仍保留原索引。
        self.directory.slots_used().max(1) as u32 * TILE_BRICK_COUNT
    }
}

impl SimulationBackend for SparseFluid {
    fn step(&mut self, frame: &SimulationFrame, dt: f32) -> Result<()> {
        self.run_step(frame, dt)
    }

    fn reset(&mut self) -> Result<()> {
        self.directory = TileDirectory::new(true);
        self.packed_mesh = None;
        self.uploaded_tile_lists = None;
        self.boxes.clear();
        self.tables.clear();
        self.clusters.clear();
        self.cluster_tiles.clear();
        self.content.clear();
        self.version = self.version.wrapping_add(1);
        self.clear_slots(0, self.tiles);
        let free: Vec<_> = (0..self.slots).rev().collect();
        self.queue
            .write_buffer(&self.free, 0, bytemuck::cast_slice(&free));
        self.queue.write_buffer(
            &self.pool_state,
            0,
            bytemuck::cast_slice(&[self.slots, 0, 0, 0]),
        );
        if self.activity_readback.take().is_some() {
            self.activity_read = buffer(
                &self.device,
                "重置后的稀疏活动回读",
                16 + u64::from(self.tiles) * 4,
                wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            );
        }
        self.steps = 0;
        self.time = 0.0;
        self.may_have_flame = false;
        self.source_ids.clear();
        self.groups.get_mut().iter_mut().for_each(HashMap::clear);
        self.active_voxels = 0;
        self.limited = false;
        self.pool_exhausted = false;
        self.geometry_dirty = true;
        self.pressure_solver.invalidate_geometry();
        Ok(())
    }

    fn set_debug(&mut self, field: DebugField) {
        if self.debug != field {
            // 压力和散度共用调试管线，但从不同的缓冲区读取。
            for groups in self.groups.get_mut() {
                groups.remove("exportScalars");
            }
        }
        self.debug = field;
    }

    fn stats(&self) -> SolverStats {
        let v = &self.textures;
        let tile = &self.tile;
        let texels = |texture: &Texture| {
            let size = texture.raw.size();
            u64::from(size.width) * u64::from(size.height) * u64::from(size.depth_or_array_layers)
        };
        let dense_bytes = [
            &v.velocity,
            &v.velocity_back,
            &v.curl,
            &v.field,
            &v.field_forward,
            &v.field_corrected,
        ]
        .into_iter()
        .map(|texture| texels(texture) * 8)
        .sum::<u64>()
            + texels(&v.expansion) * 2
            + texels(&v.donors) * if self.grid.scalar_correction { 16 } else { 4 }
            + v.smoke.as_ref().map_or(0, |smoke| {
                smoke.iter().map(|texture| texels(texture) * 2).sum()
            });
        let directories = [&tile.records, &tile.hash, &tile.brick_records]
            .into_iter()
            .map(|texture| texels(texture) * 16)
            .sum::<u64>()
            + texels(&tile.entries) * 4;
        let buffers = [
            &tile.pages,
            &tile.activity,
            &tile.state,
            &tile.active,
            &tile.zeroed,
            &tile.ranks,
            &self.field_params,
            &self.growth_params,
            &self.velocity_params,
            &self.smoke_params,
            &self.flame_params,
            &self.flame_knots,
            &self.dispatch,
            &self.free,
            &self.pool_state,
            &self.pressure[0],
            &self.pressure[1],
            &self.divergence,
            &self.solids,
            &self.activity_read,
        ]
        .into_iter()
        .map(wgpu::Buffer::size)
        .sum::<u64>();
        SolverStats {
            memory_bytes: dense_bytes
                + directories
                + buffers
                + 64_u64.pow(3) * 8
                + self.pressure_solver.memory_bytes()
                + self
                    .scene
                    .values()
                    .map(|buffer| buffer.buffer.size())
                    .sum::<u64>(),
            grid_limited: self.limited,
            active_voxels: self.active_voxels,
        }
    }

    fn render_source(&self) -> RenderSource<'_> {
        self.volume_source(false)
    }

    fn render_source_with_bricks(&self) -> RenderSource<'_> {
        self.volume_source(true)
    }

    fn velocity(&self) -> &wgpu::Texture {
        &self.textures.velocity.raw
    }

    fn solver_field(&self) -> &wgpu::Texture {
        if matches!(self.debug, DebugField::Pressure | DebugField::Divergence) {
            &self.textures.field_corrected.raw
        } else {
            &self.textures.expansion.raw
        }
    }
}

impl SparseFluid {
    fn volume_source(&self, show_bricks: bool) -> RenderSource<'_> {
        let v = &self.textures;
        // 调试边线也显示求解器预留的砖块，正常合成只遍历实际有烟火的区域。
        let (boxes, tiles) = if show_bricks {
            (&self.clusters, &self.cluster_tiles)
        } else {
            (&self.boxes, &self.tables)
        };
        RenderSource {
            field: &v.field.raw,
            smoke: v.smoke.as_ref().map_or(&v.field.raw, |smoke| &smoke[0].raw),
            field_scratch: &v.field_forward.raw,
            smoke_scratch: v
                .smoke
                .as_ref()
                .map_or(&v.field_forward.raw, |smoke| &smoke[1].raw),
            brick_cells: self.grid.brick_size as u32,
            step: self.steps,
            directory_version: self.version.wrapping_mul(2) | u64::from(show_bricks),
            boxes,
            tiles,
            brick_pages: &self.tile.pages,
            active: &self.tile.active,
            zeroed: &self.tile.zeroed,
            dispatch: &self.dispatch,
            dispatch_offsets: [FIELD, SMOKE_RENDER, ACTIVE, ZEROED],
        }
    }
}

#[cfg(test)]
mod packed_mesh_tests {
    use super::*;

    #[test]
    fn static_mesh_payload_reuses_samples_and_invalidates_on_edits() {
        let samples: Arc<[SurfaceSample]> = vec![SurfaceSample {
            position: [0.0, 1.0, 0.0],
            weight: 1.0,
        }]
        .into();
        let source = Source {
            id: 1,
            shape: SourceShape::Mesh {
                area: 1.0,
                cell_size: 0.05,
                samples: samples.clone(),
            },
            position: [0.0, 1.0, 0.0],
            emission: Emission {
                flame: 1.0,
                heat: 2.0,
                ..Default::default()
            },
            velocity: [0.0; 3],
            velocity_response: 0.0,
            outward_speed: 0.0,
            variation: None,
        };
        let packed = MeshPayload::new(&source);
        assert!(packed.matches(&source.clone()));
        let mut edited = source.clone();
        edited.emission.heat = 0.5;
        assert!(!packed.matches(&edited));
        let mut moved = source;
        moved.shape = SourceShape::Mesh {
            area: 1.0,
            cell_size: 0.05,
            samples: vec![SurfaceSample {
                position: [0.2, 1.0, 0.0],
                weight: 1.0,
            }]
            .into(),
        };
        assert!(!packed.matches(&moved));
    }
}
