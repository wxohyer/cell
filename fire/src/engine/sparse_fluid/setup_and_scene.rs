//! SparseFluid 管线初始化、瓦片资源分配与场景网格打包上传实现。

use super::*;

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
            side <= 256 && field_extent.depth_or_array_layers / (brick + 1) <= 256,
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
            expansion: texture("火焰目标散度", brick + 1, r16_storage_format(device)),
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
                let smoke_format = r16_storage_format(device);
                ["烟雾 A", "烟雾预测", "烟雾 B"].map(|name| texture(name, smoke + 1, smoke_format))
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
        let narrow_float_storage = supports_narrow_float_storage(device);
        let raw_source = if grid.scalar_correction {
            std::borrow::Cow::Borrowed(FLUID_SOURCE)
        } else {
            std::borrow::Cow::Owned(fluid_first_order_source())
        };
        let adapted_source = adapt_storage_formats_wgsl(&raw_source, narrow_float_storage);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("稀疏烟火求解"),
            source: wgpu::ShaderSource::Wgsl(adapted_source),
        });
        let pipelines = FLUID_KERNELS
            .iter()
            .map(|&(name, bindings)| {
                let entries = bindings
                    .iter()
                    .map(|&binding| {
                        fluid_binding_layout(binding, grid.scalar_correction, narrow_float_storage)
                    })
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
            trail_params: uniform("拖尾初场参数", 16),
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

    pub(super) fn create_tile_resources(device: &wgpu::Device, tiles: u32) -> TileResources {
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
            ranks: make("砖块分配顺序", (bricks.div_ceil(256) + 1) * 8),
            records: make_texture("瓦片记录", RECORD_WORDS as u32 / 4, tiles, Rgba32Sint),
            hash: make_texture(
                "瓦片哈希",
                HASH_ROW as u32,
                (hash_capacity(tiles as usize) / HASH_ROW) as u32,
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

    pub(super) fn write_texture(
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

    pub(super) fn clear_slots(&self, first: u32, count: u32) {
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

    pub(super) fn update_tiles(&mut self, frame: &SimulationFrame) -> Result<()> {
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

    pub(super) fn upload_directory(&mut self) -> Result<()> {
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
        self.write_texture(
            &self.tile.hash,
            0,
            self.tile.hash.raw.height(),
            HASH_ROW as u32 * 16,
            bytemuck::cast_slice(&table.hash),
        );
        let created = self.directory.take_created_ranges();
        for (first, count) in created {
            self.clear_slots(first as u32, count as u32);
        }
        self.geometry_dirty = true;
        self.pressure_solver.invalidate_geometry();
        Ok(())
    }

    /// 从发射范围和异步回读的内部占用裁剪渲染域，保留插值和传播需要的外圈。
    pub(super) fn update_render_bounds(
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
            let mut tile_min = region.min.map(|value| value.div_euclid(BRICKS_PER_TILE));
            let mut tile_max = region.max.map(|value| value.div_euclid(BRICKS_PER_TILE));
            if ground {
                tile_min[1] = tile_min[1].max(0);
                tile_max[1] = tile_max[1].max(0);
            }
            for tz in tile_min[2]..=tile_max[2] {
                for ty in tile_min[1]..=tile_max[1] {
                    for tx in tile_min[0]..=tile_max[0] {
                        include([tx, ty, tz], region);
                    }
                }
            }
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

    pub(super) fn poll_activity(&mut self) {
        let Some(readback) = &self.activity_readback else {
            return;
        };
        let status = match readback.receiver.try_recv() {
            Ok(status) => status,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        };
        let Some(readback) = self.activity_readback.take() else {
            return;
        };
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

    pub(super) fn scene_upload<T: bytemuck::Pod>(
        &mut self,
        binding: u32,
        values: &[T],
    ) -> Result<bool> {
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

    pub(super) fn pack_scene(&mut self, frame: &SimulationFrame) -> Result<u32> {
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
                let [px, py, pz, pr] = match source.previous_position {
                    Some([px, py, pz]) => [
                        px,
                        py,
                        pz,
                        source.previous_radius.unwrap_or(radius).max(0.03),
                    ],
                    None => [0.0; 4],
                };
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
                    px,
                    py,
                    pz,
                    pr,
                ]);
            }
        }
        let mut colliders = Vec::new();
        let mut occupancy = Vec::<u32>::new();
        let shapes = frame.colliders.iter().map(|shape| (shape, None)).chain(
            frame
                .scene_boundaries
                .iter()
                .map(|body| (&body.shape, Some(body))),
        );
        for (collider, body) in shapes {
            collider_bins.push((
                u32::try_from(colliders.len())?,
                Some(Bounds::collider(collider, cell).lattice(tile_width)),
            ));
            let mut data = [0_u32; 36];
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
                // Kind zero already tests the normalized distance in the
                // collider's local basis in insideCollider.
                ColliderFrame::Ellipsoid {
                    center,
                    radii,
                    axes,
                } => analytic(*center, *radii, *axes, 0.0),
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
            if let Some(body) = body {
                // Mesh masks use lo/size for occupancy. The otherwise unused center
                // stores the same local pivot as the analytic primitives.
                data[..3].copy_from_slice(&body.pivot.map(f32::to_bits));
                data[28..31].copy_from_slice(&body.linear.map(f32::to_bits));
                data[32..35].copy_from_slice(&body.angular.map(f32::to_bits));
            }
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

    pub(super) fn pack_mesh_sources(&mut self, frame: &SimulationFrame) -> Result<u32> {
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
            sources: sources().filter_map(MeshPayload::new).collect(),
            records,
        });
        Ok(records)
    }

    pub(super) fn parameters(
        &mut self,
        frame: &SimulationFrame,
        dt: f32,
        mesh_records: u32,
    ) -> Result<()> {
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
            (frame.colliders.len() + frame.scene_boundaries.len()) as f32,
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
        data[34] = f32::from(
            frame
                .scene_boundaries
                .iter()
                .any(|body| body.linear != [0.; 3] || body.angular != [0.; 3]),
        );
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
}
