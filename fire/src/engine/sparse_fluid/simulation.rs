//! SparseFluid 计算通道调度、砖块池扩容与 SimulationBackend 接口实现。

use super::*;

impl SparseFluid {
    pub(super) fn pass(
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

    pub(super) fn prepare_group(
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
            81 => Some(self.trail_params.as_entire_binding()),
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
    pub(super) fn grow_pool(&mut self, budget: u32, target: u64) -> Result<()> {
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

    pub(super) fn requested_slots(&self, frame: &SimulationFrame, dt: f32) -> u64 {
        let edge = self.grid.brick_size as u32;
        let brick = self.grid.voxel_size * edge as f32;
        let velocity = self.grid.voxel_size * self.grid.velocity_divisor as u32 as f32;
        let occupied = self.active_voxels / u64::from(edge.pow(3));
        let mut reserve = 0_u64;
        // 一次性爆发与高速扫掠在本步需要槽位，等到统计回读再扩容会漏掉这次注入。
        for source in &frame.sources {
            if let SourceShape::Sphere { radius } = source.shape
                && (!self.source_ids.contains(&source.id) || source.previous_position.is_some())
            {
                let max_radius = source
                    .previous_radius
                    .unwrap_or(radius)
                    .max(radius)
                    .max(0.03);
                let prev = source.previous_position.unwrap_or(source.position);
                let count = (0..3).fold(1_u64, |count, axis| {
                    let pad = brick.min(
                        2.0 * velocity
                            + (source.velocity[axis].abs() + source.outward_speed.abs()) * dt,
                    );
                    let span = (source.position[axis] - prev[axis]).abs();
                    let width = (span + 2.0 * (max_radius + pad)) / brick;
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

    pub(super) fn run_step(&mut self, frame: &SimulationFrame, dt: f32) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        let cpu_start = {
            let every = crate::gpu_timing::interval();
            (self.timing.is_some() && (self.steps + 1).is_multiple_of(every))
                .then(web_time::Instant::now)
        };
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
                ("scanBlockRanks", Work::Direct(1, 1)),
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
            let has_colliders =
                !frame.colliders.is_empty() || !frame.scene_boundaries.is_empty();
            if self.geometry_dirty || has_colliders {
                let solid = if self.geometry_dirty {
                    Work::Direct(dispatch_bricks.min(SPLIT), dispatch_bricks.div_ceil(SPLIT))
                } else {
                    Work::Indirect(ZEROED)
                };
                self.pass(&mut pass, "buildSolids", solid, params, &[])?;
            }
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

    pub(super) fn brick_dispatch_count(&self) -> u32 {
        // 跳过目录中从未分配的尾部。已回收的中间槽位仍保留原索引。
        self.directory.slots_used().max(1) as u32 * TILE_BRICK_COUNT
    }

    pub(super) fn run_seed_trail(
        &mut self,
        frame: &SimulationFrame,
        segments: &[TrailSegment],
        relax_steps: u32,
        dt: f32,
    ) -> Result<()> {
        if segments.is_empty() {
            return Ok(());
        }
        ensure!(
            dt.is_finite() && dt > 0.0 && dt <= 1.0 / 30.0,
            "稀疏仿真步长越界"
        );
        frame.options.validate()?;
        self.rasterizer.begin_step();
        self.directory.set_ground(frame.options.grid.ground);
        let brick_edge = self.grid.brick_size as u32;
        let brick_width = self.grid.voxel_size * brick_edge as f32;
        let tile_width = brick_width * BRICKS_PER_TILE as f32;
        let capacity = self.tiles as usize;
        let buoyancy = frame.options.motion.buoyancy;
        let cooling = frame.options.flame.cooling;
        let dissipation = frame.options.smoke.dissipation;
        let lifespan = frame.options.flame.lifespan;

        let mut segment_boxes = Vec::with_capacity(segments.len());
        let mut seed_sources = Vec::with_capacity(segments.len());
        let mut gpu_segments = Vec::with_capacity(segments.len());
        let mut estimated_bricks = 0_u64;

        for (index, seg) in segments.iter().enumerate() {
            let max_age = seg.start_age.max(seg.end_age);
            let r0 = seg.start_radius.max(0.03) + seg.spread_rate * seg.start_age;
            let r1 = seg.end_radius.max(0.03) + seg.spread_rate * seg.end_age;
            let drift0 = 0.08 * buoyancy * seg.start_age * seg.start_age
                / (1.0 + 0.5 * cooling * seg.start_age);
            let drift1 =
                0.08 * buoyancy * seg.end_age * seg.end_age / (1.0 + 0.5 * cooling * seg.end_age);
            let turb_pad = seg.turbulence * max_age.min(1.5) * r0.max(r1) * 0.4;
            let p0 = [seg.start[0], seg.start[1] + drift0, seg.start[2]];
            let p1 = [seg.end[0], seg.end[1] + drift1, seg.end[2]];
            let effective_r0 = r0 + turb_pad;
            let effective_r1 = r1 + turb_pad;

            let bounds = Bounds::centered(p0, [effective_r0; 3])
                .union(Bounds::centered(p1, [effective_r1; 3]));
            let padded_tiles = bounds.grow(brick_width).lattice(tile_width);
            if !self
                .directory
                .try_need(padded_tiles.min, padded_tiles.max, self.steps, capacity)?
            {
                self.limited = true;
                let tight_tiles = bounds.lattice(tile_width);
                let _ = self.directory.try_need(
                    tight_tiles.min,
                    tight_tiles.max,
                    self.steps,
                    capacity,
                )?;
            }
            let brick_box = bounds.grow(brick_width).lattice(brick_width);
            segment_boxes.push(brick_box);
            let span_bricks = (0..3).fold(1_u64, |acc, axis| {
                let len = (i64::from(brick_box.max[axis]) - i64::from(brick_box.min[axis]) + 1)
                    .max(1) as u64;
                acc.saturating_mul(len)
            });
            estimated_bricks = estimated_bricks.saturating_add(span_bricks);

            seed_sources.push(Source {
                id: u64::MAX - index as u64,
                shape: SourceShape::Sphere {
                    radius: effective_r1,
                },
                position: p1,
                previous_position: Some(p0),
                previous_radius: Some(effective_r0),
                emission: seg.emission,
                velocity: seg.velocity,
                velocity_response: 0.0,
                outward_speed: 0.0,
                variation: None,
            });
            gpu_segments.push([
                seg.start[0],
                seg.start[1],
                seg.start[2],
                seg.start_radius,
                seg.end[0],
                seg.end[1],
                seg.end[2],
                seg.end_radius,
                seg.start_age,
                seg.end_age,
                seg.spread_rate,
                seg.turbulence,
                seg.emission.flame,
                seg.emission.heat,
                seg.emission.smoke,
                seg.emission.fuel,
                seg.velocity[0],
                seg.velocity[1],
                seg.velocity[2],
                frame.options.flame.heat_rate.max(0.0),
                lifespan,
                cooling,
                dissipation,
                buoyancy,
            ]);
        }

        let changed = self.directory.changed();
        if changed {
            self.upload_directory()?;
        }
        let target_slots = estimated_bricks.saturating_mul(3).div_ceil(2);
        if target_slots > u64::from(self.slots) {
            self.grow_pool(frame.options.grid.max_voxels, target_slots)?;
        }

        let mut seed_frame = frame.clone();
        seed_frame.sources = seed_sources;
        let mesh_records = self.pack_scene(&seed_frame)?;
        self.scene_upload(80, &gpu_segments)?;
        let trail_uniform = [
            segments.len() as f32,
            self.grid.seed as f32,
            frame.options.flame.smoke_rate.max(0.0),
            0.0,
        ];
        self.queue
            .write_buffer(&self.trail_params, 0, bytemuck::cast_slice(&trail_uniform));

        self.may_have_flame |=
            frame.options.fuel.enabled || segments.iter().any(|seg| seg.emission.flame > 0.0);
        self.parameters(&seed_frame, dt, mesh_records)?;

        let bricks = self.tiles * TILE_BRICK_COUNT;
        let dispatch_bricks = self.brick_dispatch_count();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("稀疏拖尾初场注入"),
            });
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
                label: Some("分配并注入拖尾初场"),
                timestamp_writes: None,
            });
            let field = &self.field_params;
            let vel = &self.velocity_params;
            for (name, work) in [
                (
                    "buildBricks",
                    Work::Direct(dispatch_bricks.div_ceil(256), 1),
                ),
                ("scanBlockRanks", Work::Direct(1, 1)),
                ("freeBricks", Work::Direct(dispatch_bricks.div_ceil(64), 1)),
                (
                    "allocateBricks",
                    Work::Direct(dispatch_bricks.div_ceil(64), 1),
                ),
                ("linkBricks", Work::Direct(dispatch_bricks.div_ceil(64), 1)),
                ("finishBricks", Work::Direct(1, 1)),
            ] {
                self.pass(&mut pass, name, work, field, &[])?;
            }
            let solid = if self.geometry_dirty {
                Work::Direct(dispatch_bricks.min(SPLIT), dispatch_bricks.div_ceil(SPLIT))
            } else {
                Work::Indirect(ZEROED)
            };
            self.pass(&mut pass, "buildSolids", solid, field, &[])?;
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
                "seedTrailFields",
                Work::Indirect(FIELD),
                field,
                &[(6, T(&v.field.view))],
            )?;
            self.pass(
                &mut pass,
                "seedTrailVelocity",
                Work::Indirect(VELOCITY),
                vel,
                &[(6, T(&v.velocity.view))],
            )?;
            if let Some(smoke) = &v.smoke {
                self.pass(
                    &mut pass,
                    "seedTrailSmoke",
                    Work::Indirect(ACTIVE),
                    &self.smoke_params,
                    &[(16, T(&smoke[0].view))],
                )?;
            }
        }
        self.queue.submit([encoder.finish()]);
        self.geometry_dirty = false;
        self.steps += 1;
        self.groups.get_mut().iter_mut().for_each(HashMap::clear);
        self.content.clear();
        for &region in &segment_boxes {
            let mut tile_min = region.min.map(|value| value.div_euclid(BRICKS_PER_TILE));
            let mut tile_max = region.max.map(|value| value.div_euclid(BRICKS_PER_TILE));
            if frame.options.grid.ground {
                tile_min[1] = tile_min[1].max(0);
                tile_max[1] = tile_max[1].max(0);
            }
            for tz in tile_min[2]..=tile_max[2] {
                for ty in tile_min[1]..=tile_max[1] {
                    for tx in tile_min[0]..=tile_max[0] {
                        let tile = [tx, ty, tz];
                        let clamped = BrickBox {
                            min: std::array::from_fn(|axis| {
                                region.min[axis].max(tile[axis] * BRICKS_PER_TILE)
                            }),
                            max: std::array::from_fn(|axis| {
                                region.max[axis].min((tile[axis] + 1) * BRICKS_PER_TILE - 1)
                            }),
                        };
                        if (0..3).all(|axis| clamped.min[axis] <= clamped.max[axis]) {
                            self.content.push((tile, clamped));
                        }
                    }
                }
            }
        }
        self.update_render_bounds(&segment_boxes, frame.options.grid.ground, true);

        if relax_steps > 0 {
            let mut relax_frame = frame.clone();
            relax_frame.sources.clear();
            for _ in 0..relax_steps.min(6) {
                self.run_step(&relax_frame, dt)?;
            }
        }
        Ok(())
    }
}

impl SimulationBackend for SparseFluid {
    fn step(&mut self, frame: &SimulationFrame, dt: f32) -> Result<()> {
        self.run_step(frame, dt)
    }

    fn seed_trail(
        &mut self,
        frame: &SimulationFrame,
        segments: &[TrailSegment],
        relax_steps: u32,
        dt: f32,
    ) -> Result<()> {
        self.run_seed_trail(frame, segments, relax_steps, dt)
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
        let texel_bytes = |texture: &Texture| -> u64 {
            let bpp = match texture.raw.format() {
                wgpu::TextureFormat::R16Float => 2,
                wgpu::TextureFormat::Rg16Float
                | wgpu::TextureFormat::R32Float
                | wgpu::TextureFormat::R32Sint
                | wgpu::TextureFormat::R32Uint => 4,
                wgpu::TextureFormat::Rgba16Float => 8,
                wgpu::TextureFormat::Rgba32Float
                | wgpu::TextureFormat::Rgba32Sint
                | wgpu::TextureFormat::Rgba32Uint => 16,
                _ => 4,
            };
            texels(texture) * bpp
        };
        let dense_bytes = [
            &v.velocity,
            &v.velocity_back,
            &v.curl,
            &v.field,
            &v.field_forward,
            &v.field_corrected,
            &v.expansion,
            &v.donors,
        ]
        .into_iter()
        .map(texel_bytes)
        .sum::<u64>()
            + v.smoke.as_ref().map_or(0, |smoke| {
                smoke.iter().map(texel_bytes).sum()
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
    pub(super) fn volume_source(&self, show_bricks: bool) -> RenderSource<'_> {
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
