//! 高层统一物理仿真编排器（整合 Fluid / Softbody / Cloth / Gas / SDF / Primitives / Renderers）。

use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use render::ui::external_image::ExternalImageTarget;

use crate::gpu::camera::OrbitCamera;
use crate::gpu::viewport_renderer::{
    GpuMesh, GpuSoftbodyMesh, ParticleRenderParams, StageUniform, ViewportRenderer,
};
use crate::render::{
    fluid_surface::{FluidAppearance, FluidSurfaceRenderer},
    gas_volume::GasVolumeRenderer,
    surface_field::SurfaceField,
};
use crate::sim::{
    cloth::ClothSystem,
    core::{
        accumulator::Accumulator,
        hash_grid::{HashGrid, NeighborList},
        particles::{ParticleRange, ParticleSystem},
        primitives::{IntegratorAndColliders, PrimitiveCollider, StepUniform},
    },
    fluid::FluidSolver,
    gas::GasSystem,
    sdf::SdfCollider,
    softbody::SoftbodySystem,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    Surface,
    Particles,
    Velocity,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ImpulseUniform {
    count: u32,
    mode: u32,
    _pad0: u32,
    _pad1: u32,
    origin: [f32; 4],
    dir: [f32; 4],
}

pub struct ImpulsePass {
    uniform_buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
    pipe: wgpu::ComputePipeline,
}

impl ImpulsePass {
    pub fn new(particles: &ParticleSystem) -> Self {
        let device = &particles.device;
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("impulse.uniform"),
            size: std::mem::size_of::<ImpulseUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("impulse.bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("impulse.bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.inv_mass.as_entire_binding() },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("impulse.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/pick_impulse.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("impulse.pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("impulse.pipe"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("apply_impulse"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { uniform_buf, bg, pipe }
    }

    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        capacity: u32,
        mode: u32,
        origin: [f32; 3],
        radius: f32,
        dir: [f32; 3],
        strength: f32,
    ) {
        let u = ImpulseUniform {
            count: capacity,
            mode,
            _pad0: 0,
            _pad1: 0,
            origin: [origin[0], origin[1], origin[2], radius],
            dir: [dir[0], dir[1], dir[2], strength],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("impulse.apply"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &self.bg, &[]);
        pass.dispatch_workgroups(capacity.div_ceil(64), 1, 1);
    }
}

pub struct Simulation {
    pub particles: ParticleSystem,
    pub grid: HashGrid,
    pub neighbors: NeighborList,
    pub integrator: IntegratorAndColliders,
    pub reaction_accum: Accumulator,
    pub reaction_bg: wgpu::BindGroup,
    pub impulse: ImpulsePass,

    pub fluid: Option<FluidSolver>,
    pub softbody: Option<SoftbodySystem>,
    pub cloth: Option<ClothSystem>,
    pub gas: Option<GasSystem>,
    pub sdf_colliders: Vec<SdfCollider>,
    pub colliders: Vec<PrimitiveCollider>,

    pub surface_field: Option<SurfaceField>,
    pub fluid_surface: Option<FluidSurfaceRenderer>,
    pub gas_volume: Option<GasVolumeRenderer>,

    pub meshes: Vec<GpuMesh>,
    pub softbody_meshes: Vec<GpuSoftbodyMesh>,
    pub cloth_mesh_idx: Option<usize>,
    pub cloth_mesh_bg: Option<wgpu::BindGroup>,
    pub particle_bg: wgpu::BindGroup,

    pub step_uniform: StepUniform,
    pub stage_uniform: StageUniform,
    pub fluid_appearance: FluidAppearance,
    pub fluid_color: [f32; 4],
    pub softbody_color: [f32; 4],
    pub substeps: u32,
    pub iterations: u32,
    pub sim_time: f32,
    pub step_count: u64,
    pub custom_phase: f32,
    pub container_wireframe: Option<([f32; 3], [f32; 3])>,
}

impl Simulation {
    pub fn step(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        dt: f32,
        render_mode: RenderMode,
    ) {
        let substeps = self.substeps.max(1);
        let sub_dt = (dt / substeps as f32).clamp(1e-4, 1.0 / 60.0);
        let cap = self.particles.capacity;

        self.step_uniform.dt = sub_dt;
        self.step_uniform.count = cap;
        self.step_uniform.collider_count = self.colliders.len().min(64) as u32;
        self.integrator
            .upload(queue, &self.step_uniform, &self.colliders);

        if let Some(fluid) = &self.fluid {
            fluid.upload_uniforms(queue, cap, sub_dt, self.reaction_accum.scale);
        }
        if let Some(sb) = &self.softbody {
            sb.upload_uniform(queue, &self.particles, sub_dt);
        }
        if let Some(cloth) = &self.cloth {
            cloth.upload_uniform(queue, sub_dt);
        }

        let boundary_range = self
            .fluid
            .as_ref()
            .map(|f| f.boundary_range)
            .unwrap_or_default();

        self.grid.upload_uniform(queue);
        self.grid.upload_neighbor_uniform(queue, &self.neighbors);

        for _ in 0..substeps {
            // 1. 预测位置（重力 / 向心重力 / 旋涡）
            self.integrator.encode_predict(encoder);

            // 2. 重建空间哈希网格与邻域列表
            self.grid.encode_rebuild(encoder);
            self.grid.encode_build_neighbors(encoder, &self.neighbors);

            // 3. 若存在软体或耦合边界，重建 Akinci 动态边界体积
            if let Some(sb) = &self.softbody {
                sb.encode_boundary_volume(encoder, cap);
            }

            // 4. 布料空气动力学外力
            if let Some(cloth) = &self.cloth {
                cloth.encode_pre_solve(encoder, queue);
            }

            // 5. XPBD 约束迭代（流体 + 双向反作用力 + 软体 + 布料 + 碰撞体 + SDF）
            for _ in 0..self.iterations.max(1) {
                if !boundary_range.is_empty() {
                    self.reaction_accum
                        .encode_reset(encoder, queue, &self.reaction_bg, false);
                }
                if let Some(fluid) = &self.fluid {
                    fluid.encode_solve_iteration(encoder, cap);
                }
                if !boundary_range.is_empty() {
                    self.reaction_accum.encode_apply(
                        encoder,
                        queue,
                        &self.reaction_bg,
                        boundary_range,
                        1.0,
                    );
                }
                if let Some(sb) = &self.softbody {
                    sb.encode_solve_iteration(encoder, cap);
                }
                if let Some(cloth) = &self.cloth {
                    cloth.encode_solve_iteration(encoder, queue);
                }
                self.integrator.encode_colliders(encoder);
                for sdf in &self.sdf_colliders {
                    sdf.encode_solve(encoder, queue, &self.particles, sub_dt);
                }
            }

            // 6. 速度更新与位置写回
            self.integrator.encode_advect(encoder);

            // 7. 后处理（表面张力、XSPH、涡量、隐式粘性、布料阻尼、气体浮力与示踪平流）
            if let Some(fluid) = &self.fluid {
                fluid.encode_post_solve(encoder, &self.particles);
            }
            if let Some(cloth) = &self.cloth {
                cloth.encode_post_solve(encoder);
            }
        }

        // 气体与烟雾示踪粒子每帧只调用一次，避免 substep 循环内 queue.write_buffer 覆盖 spawn_count = 0
        if let Some(gas) = &mut self.gas {
            gas.encode_step(encoder, queue, &self.grid, dt);
        }

        // 更新布料网格顶点与法线
        if let (Some(cloth), Some(bg)) = (&self.cloth, &self.cloth_mesh_bg) {
            cloth.encode_update_mesh(encoder, bg);
        }

        // 更新 3D 液面隐式场
        if render_mode == RenderMode::Surface {
            if let Some(sf) = &self.surface_field {
                sf.encode_build(encoder, queue, dt, &self.step_uniform);
            }
        }

        // 更新 3D 体积烟雾场
        if let (Some(gv), Some(gas)) = (&self.gas_volume, &self.gas) {
            gv.encode_update(encoder, queue, gas);
        }

        self.sim_time += dt;
        self.step_count += 1;
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        viewport: &mut ViewportRenderer,
        target: &ExternalImageTarget,
        camera: &OrbitCamera,
        render_mode: RenderMode,
    ) {
        let (w, h) = target.size();
        viewport.ensure_attachments(w, h);
        if let Some((cmin, cmax)) = self.container_wireframe {
            viewport.set_container_wireframe(queue, cmin, cmax);
        } else {
            viewport.clear_container_wireframe();
        }
        viewport.update_camera_and_stage(queue, camera, w, h, self.stage_uniform);

        // 0. 2048x2048 实时方向光阴影贴图（所有不透明网格 + GPU 软体网格投射阴影）
        let mesh_refs: Vec<&GpuMesh> = self.meshes.iter().collect();
        viewport.render_shadow_pass(encoder, queue, &mesh_refs, &self.softbody_meshes);

        // 1. 不透明阶段：天空盒 + 影棚地面 + 底座/障碍物/布料网格
        viewport.render_stage_and_opaque(encoder, target, &mesh_refs);

        // 2. 软体渲染（在 Surface 模式下使用 GPU 驱动的真实 3D 模型；粒子/速度视图回退球体）
        if let Some(sb) = &self.softbody {
            if !self.softbody_meshes.is_empty() && render_mode == RenderMode::Surface {
                viewport.render_softbody_meshes(encoder, target, &self.softbody_meshes);
            } else if !sb.span.is_empty() {
                viewport.render_particles(
                    encoder,
                    queue,
                    target,
                    &self.particle_bg,
                    ParticleRenderParams {
                        radius: self.particles.particle_radius * 1.18,
                        start_index: sb.span.start,
                        color_mode: if render_mode == RenderMode::Velocity { 1 } else { 0 },
                        _pad: 0,
                        base_color: self.softbody_color,
                    },
                    sb.span.count,
                );
            }
        }

        // 3. 液体渲染（3D 液面光线步进 OR 粒子调试视图）
        if let Some(fluid) = &self.fluid {
            // 气体预设不渲染不可见空气粒子为液面，除非切到粒子/速度视图
            let is_gas_only = self.gas.is_some();
            if !is_gas_only && render_mode == RenderMode::Surface {
                if let (Some(sf), Some(fsr)) = (&self.surface_field, &self.fluid_surface) {
                    viewport.copy_background_color_and_depth(encoder);
                    fsr.render(encoder, queue, viewport, target, sf, self.fluid_appearance);
                }
            } else if !is_gas_only || render_mode != RenderMode::Surface {
                viewport.render_particles(
                    encoder,
                    queue,
                    target,
                    &self.particle_bg,
                    ParticleRenderParams {
                        radius: self.particles.particle_radius * 1.05,
                        start_index: fluid.range.start,
                        color_mode: if render_mode == RenderMode::Velocity { 1 } else { 0 },
                        _pad: 0,
                        base_color: self.fluid_color,
                    },
                    fluid.range.count,
                );
            }
        }

        // 4. 透明玻璃容器壁（深度只读 + Fresnel 边缘高光）
        viewport.render_transparent_meshes(encoder, target, &mesh_refs);

        // 5. 3D 体积烟雾渲染
        if let Some(gv) = &self.gas_volume {
            gv.render(encoder, viewport, target);
        }

        // 6. 全屏后处理合成（深度重建边缘感知 SSAO + FXAA 抗锯齿 + 微弱影棚暗角）
        viewport.render_post_fx(encoder, target);
    }

    pub fn attach_surface_renderer(
        &mut self,
        device: &Arc<wgpu::Device>,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        appearance: FluidAppearance,
    ) {
        self.attach_surface_renderer_with_budget(device, bounds_min, bounds_max, appearance, 1.0);
    }

    pub fn attach_surface_renderer_with_budget(
        &mut self,
        device: &Arc<wgpu::Device>,
        bounds_min: [f32; 3],
        bounds_max: [f32; 3],
        appearance: FluidAppearance,
        budget_multiplier: f32,
    ) {
        let range = self.fluid_range();
        let sf = SurfaceField::new(
            device,
            &self.particles,
            &self.integrator.collider_buf,
            range,
            bounds_min,
            bounds_max,
            budget_multiplier,
        );
        let fsr = FluidSurfaceRenderer::new(device.clone());
        self.surface_field = Some(sf);
        self.fluid_surface = Some(fsr);
        self.fluid_appearance = appearance;
    }

    pub fn fluid_range(&self) -> ParticleRange {
        self.fluid.as_ref().map(|f| f.range).unwrap_or_default()
    }
}
