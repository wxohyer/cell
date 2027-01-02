//! 砖块和瓦片上的几何多重网格压力求解。

use std::collections::HashMap;

use anyhow::{Context, Result, ensure};
use wgpu::util::DeviceExt;

use super::kernel_layouts::{PRESSURE_KERNELS, pressure_binding_layout};

// 与共享 WGSL 的 BRICK_LIST_SPLIT 保持一致。
const BRICK_DISPATCH_SPLIT: u32 = 65_535;
const SOURCE: &str = concat!(
    include_str!("shaders/pressure.wgsl"),
    "\n",
    include_str!("shaders/bricks.wgsl"),
    "\n",
    include_str!("shaders/pool.wgsl"),
    "\n",
    include_str!("shaders/tiles.wgsl"),
    "\n",
    include_str!("shaders/solids.wgsl"),
);

/// 由稀疏池提供的砖块目录和计算列表。间接派发的偏移量以字节计。
pub struct PressureBricks {
    pub list: wgpu::Buffer,
    pub zeroed: wgpu::Buffer,
    pub dispatch: wgpu::Buffer,
    pub solids: wgpu::Buffer,
    /// 顺序为瓦片记录、哈希表、砖块条目和砖块记录。
    pub directory: [wgpu::TextureView; 4],
    pub tile_count: u32,
    pub slots: u32,
    pub fine_offset: u64,
    pub octets_offset: u64,
    pub zeroed_offset: u64,
    pub coarse_offsets: Vec<u64>,
}

#[derive(Clone, Copy)]
enum Workgroups {
    Direct([u32; 3]),
    Indirect(u64),
}

struct Dispatch {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    workgroups: Workgroups,
}

struct Level {
    pressure: [wgpu::Buffer; 2],
    rhs: wgpu::Buffer,
    topology: wgpu::Buffer,
}

struct Plan {
    fine_pressure: [wgpu::Buffer; 2],
    fine_rhs: wgpu::Buffer,
    cycles: u32,
    commands: Vec<Dispatch>,
    output: usize,
}

pub struct PressureSolver {
    device: wgpu::Device,
    parameters: wgpu::Buffer,
    pipelines: HashMap<&'static str, wgpu::ComputePipeline>,
    bricks: PressureBricks,
    brick_levels: usize,
    cells: Vec<u32>,
    fine_topology: wgpu::Buffer,
    levels: Vec<Level>,
    dimensions: HashMap<[u32; 12], wgpu::Buffer>,
    plans: [Option<Plan>; 2],
    warm_slot: usize,
    rebuild_topology: bool,
}

impl PressureSolver {
    pub fn new(
        device: &wgpu::Device,
        parameters: wgpu::Buffer,
        velocity_edge: u32,
        bricks: PressureBricks,
    ) -> Result<Self> {
        ensure!(
            matches!(velocity_edge, 2 | 4 | 8 | 16 | 32),
            "砖块速度网格边长无效"
        );
        ensure!(
            device.features().contains(wgpu::Features::SHADER_F16),
            "压力求解需要启用 SHADER_F16"
        );
        let brick_levels = velocity_edge.ilog2() as usize;
        let cells = (0..brick_levels)
            .map(|index| (velocity_edge >> index).pow(3))
            .chain([64, 8, 1])
            .collect::<Vec<_>>();
        let (fine_topology, levels) = Self::allocate_levels(device, &bricks, brick_levels, &cells)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("多重网格压力求解"),
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let pipelines = PRESSURE_KERNELS
            .iter()
            .map(|&(name, bindings)| {
                let entries: Vec<_> = bindings
                    .iter()
                    .copied()
                    .map(pressure_binding_layout)
                    .collect();
                let group_layout =
                    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some(name),
                        entries: &entries,
                    });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(name),
                    bind_group_layouts: &[Some(&group_layout)],
                    immediate_size: 0,
                });
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: Some(&layout),
                    module: &module,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                });
                (name, pipeline)
            })
            .collect();
        Ok(Self {
            device: device.clone(),
            parameters,
            pipelines,
            bricks,
            brick_levels,
            cells,
            fine_topology,
            levels,
            dimensions: HashMap::new(),
            plans: [None, None],
            warm_slot: 0,
            rebuild_topology: true,
        })
    }

    /// 池扩容后更新资源。只有容量变化时才重建压力缓冲。
    pub fn set_bricks(&mut self, bricks: PressureBricks) -> Result<()> {
        Self::validate_bricks(&self.device, &bricks, self.brick_levels)?;
        if self.bricks.slots != bricks.slots || self.bricks.tile_count != bricks.tile_count {
            let (fine, levels) =
                Self::allocate_levels(&self.device, &bricks, self.brick_levels, &self.cells)?;
            self.fine_topology = fine;
            self.levels = levels;
        }
        self.bricks = bricks;
        self.dimensions.clear();
        self.plans = [None, None];
        self.warm_slot = 0;
        self.invalidate_geometry();
        Ok(())
    }

    pub fn invalidate_geometry(&mut self) {
        self.rebuild_topology = true;
    }

    fn validate_bricks(
        device: &wgpu::Device,
        bricks: &PressureBricks,
        levels: usize,
    ) -> Result<()> {
        ensure!(
            bricks.slots > 0 && bricks.tile_count > 0,
            "压力求解需要非空稀疏池"
        );
        let limit = device.limits().max_compute_workgroups_per_dimension;
        let count = bricks.tile_count.saturating_mul(64);
        ensure!(
            bricks.tile_count <= limit
                && count.min(BRICK_DISPATCH_SPLIT) <= limit
                && count.div_ceil(BRICK_DISPATCH_SPLIT) <= limit,
            "砖块拓扑超出派发上限"
        );
        ensure!(
            bricks.coarse_offsets.len() >= levels.saturating_sub(2),
            "粗粒度派发参数缺失"
        );
        for offset in [
            bricks.fine_offset,
            bricks.octets_offset,
            bricks.zeroed_offset,
        ]
        .into_iter()
        .chain(bricks.coarse_offsets.iter().copied())
        {
            ensure!(
                offset.is_multiple_of(4)
                    && offset
                        .checked_add(12)
                        .is_some_and(|end| end <= bricks.dispatch.size()),
                "压力间接派发参数越界"
            );
        }
        Ok(())
    }

    fn allocate_levels(
        device: &wgpu::Device,
        bricks: &PressureBricks,
        brick_levels: usize,
        cells: &[u32],
    ) -> Result<(wgpu::Buffer, Vec<Level>)> {
        Self::validate_bricks(device, bricks, brick_levels)?;
        let limits = device.limits();
        let count = |index: usize| {
            let owners = if index < brick_levels {
                bricks.slots
            } else {
                bricks.tile_count
            };
            u64::from(owners) * u64::from(cells[index])
        };
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let storage = |size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("多重网格压力存储"),
                size: size.next_multiple_of(4),
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        };
        ensure!(
            cells
                .iter()
                .enumerate()
                .all(|(index, _)| (count(index) * 2).next_multiple_of(4) <= max),
            "压力缓冲超出设备限制"
        );
        let fine_topology = storage(count(0));
        let levels = (1..cells.len())
            .map(|index| {
                let cells = count(index);
                Level {
                    pressure: [storage(cells * 2), storage(cells * 2)],
                    rhs: storage(cells * 2),
                    topology: storage(cells),
                }
            })
            .collect();
        Ok((fine_topology, levels))
    }

    pub fn memory_bytes(&self) -> u64 {
        self.fine_topology.size()
            + self
                .levels
                .iter()
                .map(|level| {
                    level.pressure[0].size()
                        + level.pressure[1].size()
                        + level.rhs.size()
                        + level.topology.size()
                })
                .sum::<u64>()
            + self
                .dimensions
                .values()
                .map(wgpu::Buffer::size)
                .sum::<u64>()
    }

    fn prepare(
        &mut self,
        name: &'static str,
        levels: [usize; 4],
        stride: u32,
        buffers: &[(u32, &wgpu::Buffer)],
        workgroups: Workgroups,
    ) -> Result<Dispatch> {
        let [input, output, coarse, iterations] = levels.map(|value| value as u32);
        let tile_count = self.bricks.tile_count;
        let dimensions = [
            input,
            output,
            coarse,
            iterations,
            tile_count * 64,
            0,
            0,
            stride,
            tile_count,
            0,
            0,
            0,
        ];
        let uniform = self.dimensions.entry(dimensions).or_insert_with(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("多重网格派发参数"),
                    contents: bytemuck::cast_slice(&dimensions),
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        });
        let pipeline = self.pipelines.get(name).context("找不到压力管线")?;
        let (_, bindings) = PRESSURE_KERNELS
            .iter()
            .find(|&&(key, _)| key == name)
            .context("找不到压力绑定布局")?;
        let bricks = &self.bricks;
        let entries = bindings
            .iter()
            .map(|&binding| {
                let resource = match binding {
                    0 => self.parameters.as_entire_binding(),
                    6 => uniform.as_entire_binding(),
                    12 => if stride == 2 {
                        &bricks.zeroed
                    } else {
                        &bricks.list
                    }
                    .as_entire_binding(),
                    71 => bricks.solids.as_entire_binding(),
                    63..=66 => wgpu::BindingResource::TextureView(
                        &bricks.directory[(binding - 63) as usize],
                    ),
                    _ => buffers
                        .iter()
                        .find(|&&(key, _)| key == binding)
                        .with_context(|| format!("压力管线 {name} 缺少绑定 {binding}"))?
                        .1
                        .as_entire_binding(),
                };
                Ok(wgpu::BindGroupEntry { binding, resource })
            })
            .collect::<Result<Vec<_>>>()?;
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(name),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Dispatch {
            pipeline: pipeline.clone(),
            group,
            workgroups,
        })
    }

    fn dispatch_size(&self, name: &str, level: usize) -> Workgroups {
        match name {
            "initializePressure" | "warmStartPressure" | "relaxBricks" | "prolongateBricks" => {
                Workgroups::Indirect(self.bricks.fine_offset)
            }
            "relaxCoarse" => Workgroups::Direct([1, 1, 1]),
            _ if name.ends_with("Bricks") => Workgroups::Indirect(if self.cells[level] == 8 {
                self.bricks.octets_offset
            } else {
                self.bricks.coarse_offsets[level - 1]
            }),
            _ => Workgroups::Direct([self.bricks.tile_count, 1, 1]),
        }
    }

    fn topology_commands(&mut self, levels: &[Level], zeroed: bool) -> Result<Vec<Dispatch>> {
        let count = self.bricks.tile_count * 64;
        let level_count = if zeroed {
            self.brick_levels
        } else {
            levels.len()
        };
        (0..level_count)
            .map(|index| {
                let (name, work, stride) = if zeroed {
                    (
                        "buildBrickTopology",
                        Workgroups::Indirect(self.bricks.zeroed_offset),
                        2,
                    )
                } else if index < self.brick_levels {
                    (
                        "buildBrickTopology",
                        Workgroups::Direct([
                            count.min(BRICK_DISPATCH_SPLIT),
                            count.div_ceil(BRICK_DISPATCH_SPLIT),
                            1,
                        ]),
                        0,
                    )
                } else {
                    (
                        "buildTileTopology",
                        Workgroups::Direct([
                            (self.bricks.tile_count * self.cells[index]).div_ceil(1024),
                            1,
                            1,
                        ]),
                        0,
                    )
                };
                self.prepare(
                    name,
                    [index, index, index, 0],
                    stride,
                    &[(10, &levels[index].topology)],
                    work,
                )
            })
            .collect()
    }

    /// 编码 V 循环并返回细网格压力。每轮先从散度构造细层初值，再限制残差和延拓修正。
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        pressure: &[wgpu::Buffer; 2],
        rhs: &wgpu::Buffer,
        cycles: u32,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) -> Result<wgpu::Buffer> {
        ensure!(
            (1..=16).contains(&cycles),
            "压力 V 循环数必须在 1 到 16 之间"
        );
        let fine_bytes =
            (u64::from(self.bricks.slots) * u64::from(self.cells[0]) * 2).next_multiple_of(4);
        ensure!(
            pressure[0] != pressure[1]
                && pressure
                    .iter()
                    .chain([rhs])
                    .all(|buffer| buffer.size() >= fine_bytes
                        && buffer.usage().contains(wgpu::BufferUsages::STORAGE))
                && pressure.iter().all(|buffer| buffer != rhs),
            "细层压力和散度缓冲无效"
        );
        let start_slot = self.warm_slot & 1;
        let needs_plan = self.plans[start_slot].as_ref().is_none_or(|plan| {
            plan.fine_pressure != *pressure || plan.fine_rhs != *rhs || plan.cycles != cycles
        });
        let levels = if needs_plan || self.rebuild_topology {
            let fine = Level {
                pressure: pressure.clone(),
                rhs: rhs.clone(),
                topology: self.fine_topology.clone(),
            };
            Some(
                std::iter::once(fine)
                    .chain(self.levels.iter().map(|level| Level {
                        pressure: level.pressure.clone(),
                        rhs: level.rhs.clone(),
                        topology: level.topology.clone(),
                    }))
                    .collect::<Vec<_>>(),
            )
        } else {
            None
        };
        if needs_plan {
            let levels = levels.as_ref().context("需要构建压力计划")?;
            let mut current = vec![0; levels.len()];
            current[0] = start_slot;
            let mut builder = Cycle {
                solver: self,
                levels,
                current,
                commands: Vec::new(),
                initialize: true,
            };
            builder.commands = builder.solver.topology_commands(levels, true)?;
            for _ in 0..cycles {
                builder.run(0)?;
            }
            let output = builder.current[0];
            self.plans[start_slot] = Some(Plan {
                fine_pressure: pressure.clone(),
                fine_rhs: rhs.clone(),
                cycles,
                commands: builder.commands,
                output,
            });
        }
        let topology = if self.rebuild_topology {
            self.topology_commands(levels.as_ref().context("需要重建压力拓扑")?, false)?
        } else {
            Vec::new()
        };
        let plan = self.plans[start_slot].as_ref().context("压力计划已建立")?;
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("压力多重网格 V 循环"),
            timestamp_writes,
        });
        let skip_zeroed = if self.rebuild_topology {
            self.brick_levels
        } else {
            0
        };
        for command in topology.iter().chain(plan.commands.iter().skip(skip_zeroed)) {
            pass.set_pipeline(&command.pipeline);
            pass.set_bind_group(0, &command.group, &[]);
            match command.workgroups {
                Workgroups::Direct([x, y, z]) => pass.dispatch_workgroups(x, y, z),
                Workgroups::Indirect(offset) => {
                    pass.dispatch_workgroups_indirect(&self.bricks.dispatch, offset)
                }
            }
        }
        let output_slot = plan.output;
        self.warm_slot = output_slot;
        self.rebuild_topology = false;
        Ok(pressure[output_slot].clone())
    }
}

struct Cycle<'a> {
    solver: &'a mut PressureSolver,
    levels: &'a [Level],
    current: Vec<usize>,
    commands: Vec<Dispatch>,
    initialize: bool,
}

impl Cycle<'_> {
    fn run(&mut self, index: usize) -> Result<()> {
        let level = &self.levels[index];
        let next = index + 1;
        if next == self.levels.len() {
            if self.solver.bricks.tile_count <= 256 {
                self.relax(index, "relaxCoarse", 11)?;
            } else {
                self.smooth(index, 11)?;
            }
            return Ok(());
        }
        // Coarse levels already received their first Jacobi iterate (coarseFirst) inside
        // restrictBricks/restrictTiles; only level 0 needs an explicit pre-smooth dispatch.
        if index == 0 {
            self.smooth(index, 1)?;
        }
        let coarse = &self.levels[next];
        let restrict = if next < self.solver.brick_levels {
            "restrictBricks"
        } else {
            "restrictTiles"
        };
        self.dispatch(
            restrict,
            [index, next, next, 0],
            &[
                (1, &level.pressure[self.current[index]]),
                (2, &level.rhs),
                (4, &coarse.rhs),
                (8, &level.topology),
                (9, &coarse.topology),
                (11, &coarse.pressure[1]),
            ],
        )?;
        self.current[next] = 1;
        self.run(next)?;
        let prolongate = if index == 0 {
            "prolongateBricks"
        } else if index < self.solver.brick_levels {
            "prolongateCoarseBricks"
        } else {
            "prolongateTiles"
        };
        self.dispatch(
            prolongate,
            [index, index, next, 0],
            &[
                (1, &level.pressure[self.current[index]]),
                (3, &coarse.pressure[self.current[next]]),
                (4, &level.pressure[1 - self.current[index]]),
                (8, &level.topology),
                (9, &coarse.topology),
            ],
        )?;
        self.current[index] ^= 1;
        self.smooth(index, 1)
    }

    fn smooth(&mut self, index: usize, passes: usize) -> Result<()> {
        for _ in 0..passes {
            let name = if index == 0 && self.initialize {
                self.initialize = false;
                "warmStartPressure"
            } else if index == 0 {
                "relaxBricks"
            } else if index < self.solver.brick_levels {
                "relaxCoarseBricks"
            } else {
                "relaxTiles"
            };
            self.relax(index, name, 0)?;
        }
        Ok(())
    }

    fn relax(&mut self, index: usize, name: &'static str, iterations: usize) -> Result<()> {
        let level = &self.levels[index];
        let current = self.current[index];
        self.dispatch(
            name,
            [index, index, index, iterations],
            &[
                (1, &level.pressure[current]),
                (2, &level.rhs),
                (4, &level.pressure[1 - current]),
                (8, &level.topology),
            ],
        )?;
        self.current[index] ^= 1;
        Ok(())
    }

    fn dispatch(
        &mut self,
        name: &'static str,
        levels: [usize; 4],
        buffers: &[(u32, &wgpu::Buffer)],
    ) -> Result<()> {
        let workgroups = self.solver.dispatch_size(name, levels[1]);
        self.commands
            .push(self.solver.prepare(name, levels, 1, buffers, workgroups)?);
        Ok(())
    }
}
