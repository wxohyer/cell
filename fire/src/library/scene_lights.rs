//! 从稀疏火焰接收 GPU 光照归约，为场景生成点光源。

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use anyhow::{Context, Result, ensure};

use crate::engine::{
    kernel_layouts::{SCENE_LIGHT_KERNELS, render_pipeline},
    volume_lighting::{LIGHTING_COMMON, RenderSource, VolumeLighting},
};

/// 网页的固定点光源槽位数，按相机位置的照度排名。
pub const FIXED_LIGHTS: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct LightAnchor {
    pub id: u64,
    pub position: [f32; 3],
    pub transient: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ScenePointLight {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub intensity: f32,
    pub distance: f32,
}

/// 同一帧后续 GPU 计算可直接读取的场景灯归约结果。
/// 缓冲按容量复用，只有前 `count` 盏有效。下次归约会重写同一批存储。
#[derive(Clone)]
pub struct LightSums {
    /// vec4<f32> 数组。首项 x 为灯数，后续各项 xyz 为局部锚点。
    pub anchors: wgpu::Buffer,
    /// 每盏两个 vec4<f32>。第一项为亮度和及亮度加权的相对位置和，
    /// 第二项为线性发光 RGB 和及零。未乘场景照明强度、实例颜色或体积。
    pub sums: wgpu::Buffer,
    pub count: u32,
    /// 每个样本在求解器局部空间代表的体积。
    pub sample_volume: f32,
}

struct Measured {
    light: ScenePointLight,
    transient: bool,
    peak: f32,
    readings: u32,
}

struct Buffers {
    anchors: wgpu::Buffer,
    sums: wgpu::Buffer,
}

struct LightGroup {
    textures: [wgpu::Texture; 3],
    buffers: [wgpu::Buffer; 4],
    sampler: wgpu::Sampler,
    group: wgpu::BindGroup,
}

struct Pending {
    anchors: Vec<LightAnchor>,
    sample_volume: f32,
    intensity: f32,
    generation: u64,
    receiver: Receiver<Result<(), wgpu::BufferAsyncError>>,
}

pub struct SceneLights {
    device: wgpu::Device,
    pipeline: wgpu::ComputePipeline,
    buffers: Option<Buffers>,
    readback: Option<wgpu::Buffer>,
    groups: VecDeque<LightGroup>,
    pending: Option<Pending>,
    measured: HashMap<u64, Measured>,
    generation: u64,
}

impl SceneLights {
    pub fn new(device: &wgpu::Device) -> Result<Self> {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("场景点光源归约"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    LIGHTING_COMMON,
                    include_str!("../engine/shaders/scene-lights.wgsl"),
                ]
                .join("\n")
                .into(),
            ),
        });
        let (name, bindings) = SCENE_LIGHT_KERNELS[0];
        let pipeline = render_pipeline(device, &shader, name, bindings)?;
        Ok(Self {
            device: device.clone(),
            pipeline,
            buffers: None,
            readback: None,
            groups: VecDeque::new(),
            pending: None,
            measured: HashMap::new(),
            generation: 0,
        })
    }

    pub fn memory_bytes(&self) -> u64 {
        self.buffers
            .as_ref()
            .map_or(0, |buffers| buffers.anchors.size() + buffers.sums.size())
            + self.readback.as_ref().map_or(0, wgpu::Buffer::size)
    }

    pub fn finished(&self, id: u64) -> bool {
        self.measured.get(&id).is_some_and(|sample| {
            sample.transient
                && sample.readings >= 10
                && sample.light.intensity <= sample.peak * 0.01
        })
    }

    /// 回收已完成的读取。设备丢失或重置后，过期归约不会覆盖当前灯光。
    pub fn poll(&mut self) {
        let Some(pending) = &self.pending else { return };
        let success = match pending.receiver.try_recv() {
            Ok(result) => result.is_ok(),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => false,
        };
        let pending = self.pending.take().expect("正在读取灯光");
        if !success {
            self.measured.clear();
            return;
        }
        let readback = self.readback.as_ref().expect("已分配回读缓冲");
        let sums = {
            let range = readback
                .slice(..(pending.anchors.len() as u64 * 32))
                .get_mapped_range();
            match range {
                Ok(range) => bytemuck::cast_slice::<u8, [f32; 8]>(&range).to_vec(),
                Err(_) => {
                    readback.unmap();
                    self.measured.clear();
                    return;
                }
            }
        };
        readback.unmap();
        if pending.generation == self.generation {
            self.apply(
                &pending.anchors,
                &sums,
                pending.sample_volume,
                pending.intensity,
            );
        }
    }

    /// 在已提交的模拟和体积光照之后采样。回读未结束时由下一帧重新尝试。
    pub fn sample(
        &mut self,
        queue: &wgpu::Queue,
        source: &RenderSource<'_>,
        lighting: &VolumeLighting,
        anchors: &[LightAnchor],
        voxel_size: f32,
        intensity: f32,
    ) -> Result<bool> {
        self.poll();
        if self.pending.is_some() {
            return Ok(false);
        }
        ensure!(
            intensity.is_finite() && intensity >= 0.0,
            "场景光照强度无效"
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let Some(result) =
            self.encode_sums(queue, &mut encoder, source, lighting, anchors, voxel_size)?
        else {
            self.apply(anchors, &vec![[0.0; 8]; anchors.len()], 0.0, intensity);
            return Ok(false);
        };
        let sum_bytes = u64::from(result.count) * 32;
        if self.readback.as_ref().is_none_or(|b| b.size() < sum_bytes) {
            self.readback = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("光源回读"),
                size: result.sums.size(),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }
        let readback = self.readback.as_ref().expect("已分配回读缓冲");
        encoder.copy_buffer_to_buffer(&result.sums, 0, readback, 0, sum_bytes);
        queue.submit([encoder.finish()]);
        let (sender, receiver) = mpsc::channel();
        readback
            .slice(..sum_bytes)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.pending = Some(Pending {
            anchors: anchors.to_vec(),
            sample_volume: result.sample_volume,
            intensity,
            generation: self.generation,
            receiver,
        });
        Ok(true)
    }

    /// 只向宿主编码器追加归约。GPU 消费者无需分配或等待回读缓冲。
    pub(super) fn encode_sums(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &RenderSource<'_>,
        lighting: &VolumeLighting,
        anchors: &[LightAnchor],
        voxel_size: f32,
    ) -> Result<Option<LightSums>> {
        ensure!(
            voxel_size.is_finite() && voxel_size > 0.0,
            "场景光照体素尺寸无效"
        );
        let ids = anchors
            .iter()
            .map(|anchor| anchor.id)
            .collect::<BTreeSet<_>>();
        ensure!(
            ids.len() == anchors.len()
                && anchors
                    .iter()
                    .flat_map(|anchor| anchor.position)
                    .all(f32::is_finite),
            "场景光源坐标或标识无效"
        );
        if anchors.is_empty() || source.boxes.is_empty() {
            return Ok(None);
        }
        let count = u32::try_from(anchors.len())?;
        let sample_volume = (source.brick_cells as f32 * 0.25 * voxel_size).powi(3);
        let offset = source.dispatch_offsets[2];
        ensure!(
            offset.is_multiple_of(4)
                && offset
                    .checked_add(12)
                    .is_some_and(|end| end <= source.dispatch.size()),
            "场景光照间接派发参数越界"
        );
        let sum_bytes = u64::from(count) * 32;
        let anchor_bytes = (u64::from(count) + 1) * 16;
        let limits = self.device.limits();
        let cap = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        ensure!(
            sum_bytes <= cap && anchor_bytes <= cap,
            "光源数量超过设备缓冲上限"
        );
        if self
            .buffers
            .as_ref()
            .is_none_or(|b| b.sums.size() < sum_bytes || b.anchors.size() < anchor_bytes)
        {
            let make = |label, size: u64, usage| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: size.saturating_mul(2).min(cap),
                    usage,
                    mapped_at_creation: false,
                })
            };
            use wgpu::BufferUsages as U;
            self.buffers = Some(Buffers {
                anchors: make("光源锚点", anchor_bytes, U::STORAGE | U::COPY_DST),
                sums: make(
                    "光源归约",
                    sum_bytes,
                    U::STORAGE | U::COPY_DST | U::COPY_SRC,
                ),
            });
            self.groups.clear();
        }
        let buffers = self.buffers.as_ref().expect("已分配光源缓冲");
        let tiles = lighting.tiles().context("光照瓦片目录尚未初始化")?;
        let data = std::iter::once([anchors.len() as f32, 0.0, 0.0, 0.0])
            .chain(anchors.iter().map(|anchor| {
                let [x, y, z] = anchor.position;
                [x, y, z, 0.0]
            }))
            .collect::<Vec<_>>();
        queue.write_buffer(&buffers.anchors, 0, bytemuck::cast_slice(&data));
        let textures = [source.field, source.smoke, &lighting.spectrum];
        let input_buffers = [
            &lighting.parameters,
            source.brick_pages,
            tiles,
            source.active,
        ];
        let sampler = &lighting.sampler;
        // 标量场在两套纹理之间交替。按实际资源复用绑定，扩容或重建时重新匹配。
        let cached = self.groups.iter().position(|group| {
            group.textures.each_ref() == textures
                && group.buffers.each_ref() == input_buffers
                && &group.sampler == sampler
        });
        let group = if let Some(index) = cached {
            self.groups.remove(index).expect("场景光照绑定存在")
        } else {
            let [field, smoke, spectrum] =
                textures.map(|texture| texture.create_view(&Default::default()));
            let resources = [
                (0, lighting.parameters.as_entire_binding()),
                (1, wgpu::BindingResource::TextureView(&field)),
                (2, wgpu::BindingResource::Sampler(sampler)),
                (8, wgpu::BindingResource::TextureView(&smoke)),
                (11, wgpu::BindingResource::TextureView(&spectrum)),
                (12, source.brick_pages.as_entire_binding()),
                (13, tiles.as_entire_binding()),
                (14, source.active.as_entire_binding()),
                (15, buffers.anchors.as_entire_binding()),
                (16, buffers.sums.as_entire_binding()),
            ];
            let entries =
                resources.map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource });
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("场景光照绑定"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            self.groups.truncate(1);
            LightGroup {
                textures: textures.map(Clone::clone),
                buffers: input_buffers.map(Clone::clone),
                sampler: sampler.clone(),
                group,
            }
        };
        self.groups.push_front(group);
        encoder.clear_buffer(&buffers.sums, 0, Some(sum_bytes));
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.groups[0].group, &[]);
            pass.dispatch_workgroups_indirect(source.dispatch, offset);
        }
        Ok(Some(LightSums {
            anchors: buffers.anchors.clone(),
            sums: buffers.sums.clone(),
            count,
            sample_volume,
        }))
    }

    fn apply(
        &mut self,
        anchors: &[LightAnchor],
        sums: &[[f32; 8]],
        sample_volume: f32,
        intensity: f32,
    ) {
        let live: BTreeSet<_> = anchors.iter().map(|anchor| anchor.id).collect();
        self.measured.retain(|id, _| live.contains(id));
        for (anchor, &[mass, x, y, z, r, g, b, _]) in anchors.iter().zip(sums) {
            let [px, py, pz] = anchor.position;
            let position = if mass > 0.0 {
                [px + x / mass, py + y / mass, pz + z / mass]
            } else {
                anchor.position
            };
            let peak = r.max(g).max(b).max(1e-8);
            let intensity = (mass.max(0.0) * sample_volume * 2.0 * intensity).min(400.0);
            let light = ScenePointLight {
                position,
                color: [r / peak, g / peak, b / peak],
                intensity,
                distance: (intensity / 0.01).sqrt(),
            };
            let sample = self.measured.entry(anchor.id).or_insert(Measured {
                light,
                transient: anchor.transient,
                peak: 0.0,
                readings: 0,
            });
            sample.light = light;
            sample.peak = sample.peak.max(intensity);
            sample.readings = sample.readings.saturating_add(1);
        }
    }

    /// 返回每个活跃锚点的灯光，或按相机处照度选出最亮的四盏。
    pub fn point_lights(&self, viewer: [f32; 3], clustered: bool) -> Vec<ScenePointLight> {
        let mut result: Vec<_> = self
            .measured
            .iter()
            .filter(|(_, sample)| sample.light.intensity > 0.0)
            .map(|(&id, sample)| (id, sample.light))
            .collect();
        let score = |light: ScenePointLight| {
            light.intensity
                / light
                    .position
                    .into_iter()
                    .zip(viewer)
                    .map(|(value, eye)| (value - eye).powi(2))
                    .sum::<f32>()
                    .max(1e-6)
        };
        result.sort_unstable_by(|a, b| {
            score(b.1)
                .total_cmp(&score(a.1))
                .then_with(|| a.0.cmp(&b.0))
        });
        if !clustered {
            result.truncate(FIXED_LIGHTS);
        }
        result.into_iter().map(|(_, light)| light).collect()
    }

    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.measured.clear();
        self.groups.clear();
    }
}
