//! 稀疏流体仿真引擎门面：定义资源常量、GPU 资源结构与 SparseFluid 主体，并拆分场景打包、仿真步进与单元测试子模块。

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
    shader_sources::{
        FLUID_SOURCE, adapt_storage_formats_wgsl, fluid_first_order_source, r16_storage_format,
        supports_narrow_float_storage,
    },
    tile_directory::{
        BRICKS_PER_TILE, HASH_ROW, RECORD_WORDS, TILE_BRICK_COUNT, TileDirectory, hash_capacity,
    },
    volume_lighting::{BrickBox, RenderSource},
};
use crate::gpu_timing::GpuTiming;
use crate::library::{
    fire_simulation::{SimulationBackend, SimulationFrame, SolverStats},
    handles::{ColliderFrame, Source, SourceShape, SurfaceSample, TrailSegment},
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
const SCENE_BUFFER_SIZES: [(u32, u64); 9] = [
    (9, 96),
    (10, 144),
    (25, 4),
    (26, 4),
    (27, 48),
    (30, 80),
    (31, 4),
    (70, 4),
    (80, 96),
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
    fn new(source: &Source) -> Option<Self> {
        let SourceShape::Mesh {
            area, ref samples, ..
        } = source.shape
        else {
            return None;
        };
        Some(Self {
            samples: Arc::downgrade(samples),
            area,
            emission: source.emission,
            velocity: source.velocity,
            response: source.velocity_response,
        })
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
    trail_params: wgpu::Buffer,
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

pub mod particle_advection;
mod setup_and_scene;
mod simulation;

#[cfg(test)]
mod packed_mesh_tests;
