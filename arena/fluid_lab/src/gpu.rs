//! A cell-centred CPU field becomes a watertight surface and four cutaway faces.
//! The host owns the colour target. The renderer retains no simulation state.
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use cell_fluid::{DRY, INLET, OUTLET, Simulation, WIDTH};
use eui_components::ViewportIntent;
use math::{Vec2, Vec3};
use wgpu::util::DeviceExt;

pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const HALF_FOV_TAN: f32 = 0.255;

#[derive(Clone, Copy)]
pub struct Camera {
    yaw: f32,
    pitch: f32,
    distance_scale: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.53,
            pitch: 0.76,
            distance_scale: 1.0,
        }
    }
}

impl Camera {
    pub fn navigate(&mut self, intent: ViewportIntent) {
        match intent {
            ViewportIntent::Orbit(delta) => {
                self.yaw = (self.yaw - delta.x * 0.007).rem_euclid(std::f32::consts::TAU);
                self.pitch = (self.pitch + delta.y * 0.007).clamp(0.20, 1.569);
            }
            ViewportIntent::Zoom(delta) => {
                self.distance_scale =
                    (self.distance_scale * (delta.y * 0.0025).clamp(-1., 1.).exp()).clamp(0.46, 2.);
            }
            _ => {}
        }
    }

    // Use one perspective frustum for both rendering and pointer rays. Fit
    // all eight tank corners so portrait and landscape have the same margin.
    fn pose(self, aspect: f32) -> [Vec3; 4] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let forward = -Vec3::new(sy * cp, sp, cy * cp);
        let right = Vec3::new(cy, 0., -sy);
        let up = right.cross(forward);
        let center = Vec3::new(WIDTH * 0.5, 0.3 - 1.4 * sp, WIDTH * 0.5);
        let half = WIDTH * 0.5 + 0.13;
        let mut distance = 0.0_f32;
        for x in [-half, half] {
            for z in [-half, half] {
                for y in [-0.31, 1.10] {
                    let corner = Vec3::new(x, y - center.y, z);
                    let span = (right.dot(corner).abs() / aspect).max(up.dot(corner).abs());
                    distance = distance.max(span / (HALF_FOV_TAN * 0.90) - forward.dot(corner));
                }
            }
        }
        [
            center - forward * (distance * self.distance_scale),
            forward,
            right,
            up,
        ]
    }

    /// Normalized viewport coordinates, top left origin. Intersect the first
    /// wet cell on the ray, so picking still works across a broken dam front.
    pub fn pick(&self, uv: Vec2, aspect: f32, sim: &Simulation) -> Option<[f32; 2]> {
        if !(aspect.is_finite()
            && aspect > 0.
            && (0.0..=1.).contains(&uv.x)
            && (0.0..=1.).contains(&uv.y))
        {
            return None;
        }
        let [eye, f, r, u] = self.pose(aspect);
        let ray = f + (r * ((2. * uv.x - 1.) * aspect) + u * (1. - 2. * uv.y)) * HALF_FOV_TAN;
        if ray.y >= 0. {
            return None;
        }
        let n = sim.n();
        let dx = WIDTH / n as f32;
        let mut t = ((sim.stats().max_depth.max(1.2) - eye.y) / ray.y).max(0.);
        let exit = -eye.y / ray.y;
        // Only a click performs this bounded search. Sampling at half a cell
        // also catches narrow walls at low grazing angles.
        for _ in 0..n * 4 {
            if t > exit {
                break;
            }
            let p = eye + ray * t;
            if (0.0..WIDTH).contains(&p.x) && (0.0..WIDTH).contains(&p.z) {
                let idx = (p.z / dx) as usize * n + (p.x / dx) as usize;
                let c = sim.cells().get(idx)?;
                if c.solid {
                    return None;
                }
                if c.h > DRY && p.y <= c.h + dx * 0.25 {
                    return Some([p.x, p.z]);
                }
            }
            t += dx * 0.5;
        }
        None
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniform {
    eye: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    // Width, cell spacing, aspect, tan(fov/2).
    optics: [f32; 4],
    // Grid size, view mode, inflow rate, outflow rate.
    controls: [f32; 4],
    // Number of baffles, wall height, dry threshold.
    domain: [f32; 4],
    ports: [[f32; 4]; 2],
    baffles: [[f32; 4]; 32],
}

pub fn upload_bytes(sim: &Simulation) -> u64 {
    (size_of::<Uniform>() + sim.cells().len() * size_of::<[f32; 4]>()) as u64
}

struct Grid {
    n: u32,
    samples: Vec<[f32; 4]>,
    field: wgpu::Texture,
    group: wgpu::BindGroup,
    indices: wgpu::Buffer,
    count: u32,
}

impl Grid {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        n: u32,
    ) -> Self {
        let field = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("fluid samples"),
            size: wgpu::Extent3d {
                width: n,
                height: n,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fluid field and camera"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &field.create_view(&Default::default()),
                    ),
                },
            ],
        });
        // One extra ring projects down to the bottom to close the cutaway.
        let stride = n + 3;
        let mut triangles = Vec::with_capacity((6 * (stride - 1).pow(2)) as usize);
        for z in 0..stride - 1 {
            for x in 0..stride - 1 {
                let a = x + z * stride;
                triangles.extend([a, a + stride, a + 1, a + 1, a + stride, a + stride + 1]);
            }
        }
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("fluid surface topology"),
            contents: bytemuck::cast_slice(&triangles),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            n,
            samples: Vec::with_capacity((n * n) as usize),
            field,
            group,
            indices,
            count: triangles.len() as u32,
        }
    }

    fn upload(&mut self, sim: &Simulation, queue: &wgpu::Queue) {
        self.samples.clear();
        self.samples.extend(
            sim.cells()
                .iter()
                .map(|c| [c.h, c.u, c.v, u8::from(c.solid) as f32]),
        );
        queue.write_texture(
            self.field.as_image_copy(),
            bytemuck::cast_slice(&self.samples),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.n * 16),
                rows_per_image: Some(self.n),
            },
            self.field.size(),
        );
    }
}

pub struct FluidGpu {
    pub device: Arc<wgpu::Device>,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    depth: Option<wgpu::TextureView>,
    grid: Option<Grid>,
}

impl FluidGpu {
    pub fn new(device: Arc<wgpu::Device>) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shallow water tank"),
            source: wgpu::ShaderSource::Wgsl(include_str!("gpu/surface.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shallow water tank"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                targets: &[Some(TARGET_FORMAT.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fluid frame"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            device,
            pipeline,
            uniform,
            depth: None,
            grid: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target: &wgpu::TextureView,
        size_px: (u32, u32),
        sim: &Simulation,
        camera: Camera,
        mode: u32,
    ) {
        let (width, height) = size_px;
        let n = sim.n() as u32;
        if self.grid.as_ref().is_none_or(|g| g.n != n) {
            self.grid = Some(Grid::new(
                &self.device,
                &self.pipeline.get_bind_group_layout(0),
                &self.uniform,
                n,
            ));
        }
        let grid = self.grid.as_mut().unwrap();
        grid.upload(sim, queue);
        let rect = |r: cell_fluid::Rect| [r.min[0], r.min[1], r.max[0], r.max[1]];
        let mut baffles = [[0.; 4]; 32];
        for (dest, &area) in baffles.iter_mut().zip(sim.baffles()) {
            *dest = rect(area);
        }
        let count = sim.baffles().len() as u32;

        let aspect = width as f32 / height as f32;
        let [eye, forward, right, up] = camera.pose(aspect).map(|p| [p.x, p.y, p.z, 0.]);
        let uniform = Uniform {
            eye,
            forward,
            right,
            up,
            optics: [WIDTH, WIDTH / n as f32, aspect, HALF_FOV_TAN],
            controls: [
                n as f32,
                mode as f32,
                sim.controls.inflow,
                sim.controls.outflow,
            ],
            domain: [
                count as f32,
                (sim.stats().max_depth + 0.12).max(1.2),
                DRY,
                0.,
            ],
            ports: [rect(INLET), rect(OUTLET)],
            baffles,
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        if self
            .depth
            .as_ref()
            .is_none_or(|d| d.texture().size() != extent)
        {
            self.depth = Some(
                self.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("fluid tank depth"),
                        size: extent,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: DEPTH,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                    })
                    .create_view(&Default::default()),
            );
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("fluid lab surface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: self.depth.as_ref().unwrap(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &grid.group, &[]);
        pass.draw(0..3, 0..1);
        pass.draw(0..36, 1..2);
        pass.draw(0..36, 3..3 + count);
        pass.set_index_buffer(grid.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..grid.count, 0, 2..3);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
