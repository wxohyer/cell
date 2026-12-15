//! Native first-slice viewer. CPU deformation and area-weighted normals are
//! streamed into one persistent indexed mesh shared by the two GPU passes.
//! The optional live GPU path shares those passes but fills the same geometry
//! layout in compute directly from the solver's resident particles.
mod crumple_rig;
mod stress_grid;
use self::stress_grid::StressGrid;
use crate::gpu_solver::{GpuCloth, PARTICLE_STRIDE};
use crate::sim::{
    COUPLED_HALF_EXTENT, COUPLED_RAIL_Y, CapsulePose, CrumpleJaw, FLOOR_Y, Fabric,
    JELLY_PLATEN_HALF_EXTENT, JELLY_PLATEN_THICKNESS, Preset, SEWN_HALF_WIDTH, SEWN_RAIL_Y,
    SEWN_SIDE, SPHERE_CENTER, SPHERE_RADIUS, Simulation,
};
use crate::stress::StressComparison;
use glam::{
    Mat4, Vec3,
    camera::rh::{proj::directx, view::look_at_mat4},
};
use std::sync::Arc;
use wgpu::util::DeviceExt;
use winit::{dpi::PhysicalSize, window::Window};

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const SUN_RES: u32 = 1024;
const QUALITY_SAMPLES: u32 = 4;
// Prevent four-sample color/depth from quietly multiplying a large HiDPI
// viewport's attachment budget. High-DPI coverage stays native resolution.
const MAX_QUALITY_PIXELS: u64 = 2_200_000;
const LIVE_LANES: u32 = 64;
const LIVE_FRAME_TICKS: u32 = 4;
const BACKDROP: wgpu::Color = wgpu::Color {
    r: 0.027,
    g: 0.040,
    b: 0.063,
    a: 1.0,
};
type Size = PhysicalSize<u32>;

#[derive(Clone, Copy)]
struct Camera {
    azimuth: f32,
    elevation: f32,
    distance: f32,
    target: Vec3,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            azimuth: 0.54,
            elevation: 0.34,
            distance: 5.4,
            target: Vec3::Y,
        }
    }
}
impl Camera {
    fn for_preset(preset: Preset) -> Self {
        match preset {
            Preset::Fold => Self {
                azimuth: -0.92,
                elevation: 0.27,
                distance: 4.4,
                target: Vec3::new(-0.70, 0.27, 0.0),
            },
            Preset::Airbag => Self {
                azimuth: 0.55,
                elevation: 0.40,
                distance: 4.35,
                target: Vec3::new(0.0, 0.62, 0.0),
            },
            Preset::Coupled => Self {
                azimuth: 0.34,
                elevation: 0.28,
                distance: 7.12,
                target: Vec3::new(0.0, 1.13, 0.0),
            },
            Preset::Sewn => Self {
                // View from the probe side so material and cause are both visible.
                azimuth: 2.52,
                elevation: 0.22,
                distance: 5.93,
                target: Vec3::new(0.0, 1.34, -0.10),
            },
            Preset::Crumple => Self {
                azimuth: 0.62,
                elevation: 0.57,
                distance: 6.13,
                target: Vec3::new(0.0, 0.34, 0.0),
            },
            Preset::FloorDrop => Self {
                azimuth: -0.48,
                elevation: 0.32,
                distance: 6.90,
                target: Vec3::new(0.0, 1.31, 0.0),
            },
            _ => Self::default(),
        }
    }
    fn matrices(self, size: Size) -> (Vec3, Mat4) {
        let aspect = size.width as f32 / size.height as f32;
        let center = self.target;
        let (sin, cos) = self.elevation.sin_cos();
        let radial = Vec3::new(self.azimuth.sin() * cos, sin, self.azimuth.cos() * cos);
        let eye = center + radial * self.distance / aspect.clamp(0.3, 1.0);
        let vp = directx::perspective(38.0_f32.to_radians(), aspect, 0.03, 100.0)
            * look_at_mat4(eye, center, Vec3::Y);
        (eye, vp)
    }
    fn ray(self, size: Size, x: f32, y: f32) -> (Vec3, Vec3) {
        let (eye, vp) = self.matrices(size);
        let ndc = Vec3::new(
            2.0 * x / size.width as f32 - 1.0,
            1.0 - 2.0 * y / size.height as f32,
            0.95,
        );
        let hit = vp.inverse().project_point3(ndc);
        (eye, (hit - eye).normalize_or_zero())
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Frame {
    camera_vp: [[f32; 4]; 4],
    light_vp: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    capsule: [f32; 4],
    capsule_shape: [f32; 4],
}

impl Frame {
    fn new(camera: Camera, size: Size, srgb: bool, capsule: Option<CapsulePose>) -> Self {
        let (eye, camera_vp) = camera.matrices(size);
        let (light, target, half) = if capsule.is_some() {
            (Vec3::new(-0.77, 0.98, -0.64), Vec3::Y * 0.95, 3.15)
        } else {
            (Vec3::new(-0.64, 1.0, 0.38), Vec3::Y * 0.8, 3.7)
        };
        let light = light.normalize();
        let light_vp = directx::orthographic(-half, half, -half, half, 0.1, 15.0)
            * look_at_mat4(target + light * 7.5, target, Vec3::Y);
        let (capsule, capsule_shape) = capsule.map_or(([0.0; 4], [0.0; 4]), |pose| {
            (
                pose.center.extend(pose.radius).to_array(),
                [pose.half_segment, 0.0, 1.0, 0.0],
            )
        });
        Self {
            camera_vp: camera_vp.to_cols_array_2d(),
            light_vp: light_vp.to_cols_array_2d(),
            eye: eye.extend(if srgb { 0.0 } else { 1.0 }).to_array(),
            light: light.extend(2.0 * half / 14.9).to_array(),
            capsule,
            capsule_shape,
        }
    }

    fn capsule_shadow_key(&self) -> [f32; 5] {
        let [x, y, z, r] = self.capsule;
        [x, y, z, r, self.capsule_shape[0]]
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv_material: [f32; 3],
}

fn stage(preset: Preset) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = vec![0, 2, 1, 0, 3, 2];
    for (x, z) in [(-40., -40.), (40., -40.), (40., 40.), (-40., 40.)] {
        vertices.push(Vertex {
            position: [x, FLOOR_Y, z],
            normal: Vec3::Y.to_array(),
            uv_material: [0.0; 3],
        });
    }
    if preset == Preset::Drape {
        let first = vertices.len() as u32;
        const LAT: u32 = 36;
        const LON: u32 = 64;
        for row in 0..=LAT {
            let theta = std::f32::consts::PI * row as f32 / LAT as f32;
            for col in 0..LON {
                let phi = std::f32::consts::TAU * col as f32 / LON as f32;
                let dir = Vec3::new(
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                );
                vertices.push(Vertex {
                    position: (SPHERE_CENTER + dir * SPHERE_RADIUS).to_array(),
                    normal: dir.to_array(),
                    uv_material: [0.0, 0.0, 1.0],
                });
                if row < LAT {
                    let a = first + row * LON + col;
                    let b = first + row * LON + (col + 1) % LON;
                    if row != 0 {
                        indices.extend([a, b, a + LON]);
                    }
                    if row + 1 < LAT {
                        indices.extend([b, b + LON, a + LON]);
                    }
                }
            }
        }
    }
    if preset == Preset::Coupled {
        // Visualization of the kinematic pin lines, not additional colliders.
        // The top of each rail touches its fixed cloth edge from below.
        let rail_center_y = COUPLED_RAIL_Y - 0.033;
        for x in [-COUPLED_HALF_EXTENT, COUPLED_HALF_EXTENT] {
            tube_along_z(
                &mut vertices,
                &mut indices,
                x,
                rail_center_y,
                0.032,
                COUPLED_HALF_EXTENT + 0.068,
            );
            let post_height = rail_center_y - FLOOR_Y;
            for z in [-COUPLED_HALF_EXTENT, COUPLED_HALF_EXTENT] {
                fixture_box(
                    &mut vertices,
                    &mut indices,
                    Vec3::new(x, FLOOR_Y + 0.5 * post_height, z),
                    Vec3::new(0.042, 0.5 * post_height, 0.042),
                    1.0,
                );
                fixture_box(
                    &mut vertices,
                    &mut indices,
                    Vec3::new(x, FLOOR_Y + 0.032, z),
                    Vec3::new(0.12, 0.032, 0.12),
                    1.0,
                );
                // A little bronze collar gives the pin line visible endpoints.
                fixture_box(
                    &mut vertices,
                    &mut indices,
                    Vec3::new(x, rail_center_y - 0.052, z),
                    Vec3::new(0.052, 0.018, 0.052),
                    1.25,
                );
            }
        }
    }
    if preset == Preset::Sewn {
        // A common rail surrounds the two pinned top edges at z=+/-19 mm.
        // The posts are non-colliding visualization of the fixed supports.
        let first = vertices.len();
        tube_along_z(
            &mut vertices,
            &mut indices,
            0.0,
            SEWN_RAIL_Y,
            0.027,
            SEWN_HALF_WIDTH + 0.12,
        );
        for v in &mut vertices[first..] {
            let [x, y, z] = v.position;
            let [nx, ny, nz] = v.normal;
            v.position = [z, y, -x];
            v.normal = [nz, ny, -nx];
        }
        let post = Vec3::new(0.033, (SEWN_RAIL_Y - FLOOR_Y) * 0.5, 0.033);
        for x in [-(SEWN_HALF_WIDTH + 0.078), SEWN_HALF_WIDTH + 0.078] {
            fixture_box(
                &mut vertices,
                &mut indices,
                Vec3::new(x, FLOOR_Y + post.y, -0.035),
                post,
                1.0,
            );
            fixture_box(
                &mut vertices,
                &mut indices,
                Vec3::new(x, FLOOR_Y + 0.028, -0.035),
                Vec3::new(0.12, 0.028, 0.12),
                1.0,
            );
        }
        capsule_mesh(&mut vertices, &mut indices);
    }
    (vertices, indices)
}

/// Rounded, fixed studio plinth. It exists only in the single view, not in
/// the tiled performance comparison or simulation collision geometry.
fn sewn_plinth(v: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    const PER_CORNER: u32 = 7;
    const RING: u32 = 4 * PER_CORNER;
    let start = v.len() as u32;
    let top = FLOOR_Y + 0.062;
    for (y, inset, vertical, material) in [
        (FLOOR_Y + 0.003, 0.018, -0.55, 9.15),
        (FLOOR_Y + 0.018, 0.0, 0.0, 9.18),
        (FLOOR_Y + 0.043, 0.0, 0.0, 9.22),
        (top, 0.019, 0.90, 9.55),
        (top, 0.019, 1.0, 9.55),
    ] {
        for c in 0..4 {
            let angle = std::f32::consts::FRAC_PI_2 * c as f32;
            let (cz, cx) = (angle + std::f32::consts::FRAC_PI_4).sin_cos();
            let center = Vec3::new(cx.signum() * 1.53, y, cz.signum() * 0.55 - 0.07);
            for sample in 0..PER_CORNER {
                let a =
                    angle + std::f32::consts::FRAC_PI_2 * sample as f32 / (PER_CORNER - 1) as f32;
                let (z, x) = a.sin_cos();
                let radial = Vec3::new(x, 0.0, z);
                let n = (radial * (1.0_f32 - vertical * vertical).sqrt() + Vec3::Y * vertical)
                    .to_array();
                v.push(Vertex {
                    position: (center + radial * (0.12 - inset)).to_array(),
                    normal: n,
                    uv_material: [0.0, 0.0, material],
                });
            }
        }
    }
    for row in 0..3 {
        for u in 0..RING {
            let a = start + row * RING + u;
            let b = start + row * RING + (u + 1) % RING;
            indices.extend([a, b, b + RING, a, b + RING, a + RING]);
        }
    }
    let cap = v.len() as u32;
    v.push(Vertex {
        position: [0.0, top, -0.07],
        normal: Vec3::Y.to_array(),
        uv_material: [0.0, 0.0, 9.55],
    });
    for u in 0..RING {
        indices.extend([cap, start + 4 * RING + (u + 1) % RING, start + 4 * RING + u]);
    }
}

/// Capsule vertices encode the hemisphere normal and endpoint sign. Both
/// render passes reconstruct world position from the solver pose in WGSL.
fn capsule_mesh(v: &mut Vec<Vertex>, indices: &mut Vec<u32>) {
    const SIDES: u32 = 36;
    const HEMISPHERE: u32 = 10;
    const ROWS: u32 = 2 * (HEMISPHERE + 1);
    let first = v.len() as u32;
    for row in 0..ROWS {
        let upper = row <= HEMISPHERE;
        let hemi = if upper { row } else { row - HEMISPHERE - 1 };
        let theta = std::f32::consts::FRAC_PI_2
            * (hemi as f32 / HEMISPHERE as f32 + if upper { 0.0 } else { 1.0 });
        let (side, y) = theta.sin_cos();
        for column in 0..SIDES {
            let angle = std::f32::consts::TAU * column as f32 / SIDES as f32;
            let (z, x) = angle.sin_cos();
            v.push(Vertex {
                position: [0.0, if upper { 1.0 } else { -1.0 }, 0.0],
                normal: [side * x, y, side * z],
                uv_material: [0.0, 0.0, 6.0],
            });
            if row + 1 < ROWS {
                let a = first + row * SIDES + column;
                let b = first + row * SIDES + (column + 1) % SIDES;
                if row > 0 {
                    indices.extend([a, b, a + SIDES]);
                }
                if row + 2 < ROWS {
                    indices.extend([b, b + SIDES, a + SIDES]);
                }
            }
        }
    }
}

fn fixture_box(
    v: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    half: Vec3,
    material: f32,
) {
    for (normal, right, up) in [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::X, Vec3::Y),
    ] {
        for sign in [-1.0, 1.0] {
            let n = normal * sign;
            let first = v.len() as u32;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = center + half * (n + a * sign * right + b * up);
                v.push(Vertex {
                    position: p.to_array(),
                    normal: n.to_array(),
                    uv_material: [0.0, 0.0, material],
                });
            }
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
        }
    }
}

fn tube_along_z(
    v: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    x: f32,
    y: f32,
    radius: f32,
    end: f32,
) {
    const SIDES: u32 = 16;
    let first = v.len() as u32;
    for face in 0..SIDES {
        let (ny, nx) = (std::f32::consts::TAU * face as f32 / SIDES as f32).sin_cos();
        for z in [-end, end] {
            v.push(Vertex {
                position: [x + radius * nx, y + radius * ny, z],
                normal: [nx, ny, 0.0],
                uv_material: [0.0, 0.0, 1.0],
            });
        }
        let a = first + 2 * face;
        let b = first + 2 * ((face + 1) % SIDES);
        indices.extend([a, b, b + 1, a, b + 1, a + 1]);
    }
    for sign in [-1.0, 1.0] {
        let base = v.len() as u32;
        v.push(Vertex {
            position: [x, y, sign * end],
            normal: [0., 0., sign],
            uv_material: [0.0, 0.0, 1.25],
        });
        for side in 0..SIDES {
            let (ny, nx) = (std::f32::consts::TAU * side as f32 / SIDES as f32).sin_cos();
            v.push(Vertex {
                position: [x + radius * nx, y + radius * ny, sign * end],
                normal: [0., 0., sign],
                uv_material: [0.0, 0.0, 1.25],
            });
            let a = base + 1 + side;
            let b = base + 1 + (side + 1) % SIDES;
            if sign > 0.0 {
                indices.extend([base, a, b]);
            } else {
                indices.extend([base, b, a]);
            }
        }
    }
}

fn update_normals(sim: &Simulation, accum: &mut [Vec3]) {
    accum.fill(Vec3::ZERO);
    for &[a, b, c] in &sim.triangles {
        let p = sim.positions[a as usize];
        let face = (sim.positions[b as usize] - p).cross(sim.positions[c as usize] - p);
        for i in [a, b, c] {
            accum[i as usize] += face;
        }
    }
    for n in accum {
        *n = n.normalize_or_zero();
    }
}

const _: () = assert!(
    PARTICLE_STRIDE == 48
        && size_of::<Vertex>() == 36
        && std::mem::offset_of!(Vertex, position) == 0
        && std::mem::offset_of!(Vertex, normal) == 12
        && std::mem::offset_of!(Vertex, uv_material) == 24
);

fn sheet_coordinates(sim: &Simulation, node: usize) -> Option<(usize, usize, bool)> {
    if sim.preset() == Preset::Sewn {
        let layer_size = SEWN_SIDE * SEWN_SIDE;
        return (node < 2 * layer_size).then_some((
            SEWN_SIDE,
            node % layer_size,
            node >= layer_size,
        ));
    }
    sim.preset()
        .sheet_side()
        .filter(|side| node < side * side)
        .map(|side| (side, node, false))
}

fn display_material(sim: &Simulation, node: usize) -> f32 {
    if sim.preset() == Preset::FloorDrop {
        if sim.fabric() == Fabric::Cotton {
            11.2
        } else {
            11.0
        }
    } else if sim.preset() == Preset::Airbag {
        4.0
    } else if let Some((_, _, rear)) = sheet_coordinates(sim, node) {
        if sim.preset() == Preset::Sewn {
            5.0 + if rear { 0.5 } else { 0.0 }
                + if sim.fabric() == Fabric::Cotton {
                    0.2
                } else {
                    0.0
                }
        } else {
            match sim.fabric() {
                Fabric::Satin => 2.0,
                Fabric::Cotton => 2.25,
            }
        }
    } else {
        3.0
    }
}

fn rest_vertices(sim: &Simulation) -> Vec<Vertex> {
    (0..sim.positions.len())
        .map(|i| {
            let [u, v] = if let Some((side, i, _)) = sheet_coordinates(sim, i) {
                [
                    (i % side) as f32 / (side - 1) as f32,
                    (i / side) as f32 / (side - 1) as f32,
                ]
            } else {
                // Airbag uses a rest-topology seam mask instead of world UV.
                [
                    u8::from(sim.preset() == Preset::Airbag && sim.airbag_seam(i)) as f32,
                    0.0,
                ]
            };
            Vertex {
                position: [0.0; 3],
                normal: [0.0; 3],
                uv_material: [u, v, display_material(sim, i)],
            }
        })
        .collect()
}

struct DrawMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    first: u32,
}

impl DrawMesh {
    fn new(
        device: &wgpu::Device,
        sim: &Simulation,
        dynamic: &[Vertex],
        update: wgpu::BufferUsages,
    ) -> Self {
        let (mut vertices, mut indices) = stage(sim.preset());
        if sim.preset() == Preset::Sewn {
            sewn_plinth(&mut vertices, &mut indices);
        }
        if sim.jelly_platen_y().is_some() {
            let plate_extent = JELLY_PLATEN_HALF_EXTENT;
            fixture_box(
                &mut vertices,
                &mut indices,
                Vec3::new(0.0, JELLY_PLATEN_THICKNESS * 0.5, 0.0),
                Vec3::new(plate_extent, JELLY_PLATEN_THICKNESS * 0.5, plate_extent),
                7.45,
            );
            for x in [-plate_extent - 0.06, plate_extent + 0.06] {
                fixture_box(
                    &mut vertices,
                    &mut indices,
                    Vec3::new(x, 1.12, -0.87),
                    Vec3::new(0.035, 1.12, 0.055),
                    1.0,
                );
                fixture_box(
                    &mut vertices,
                    &mut indices,
                    Vec3::new(x, 0.025, -0.76),
                    Vec3::new(0.13, 0.025, 0.21),
                    1.0,
                );
            }
        }
        let first = vertices.len() as u32;
        vertices.extend_from_slice(dynamic);
        indices.extend(sim.triangles.iter().flatten().map(|&i| first + i));
        if let Some((jaws, roof)) = sim.crumple_jaws().zip(sim.crumple_cap_y()) {
            let (rig, rig_indices) = crumple_rig::geometry(jaws, roof);
            let offset = vertices.len() as u32;
            vertices.extend_from_slice(&rig);
            indices.extend(rig_indices.iter().map(|i| offset + i));
        }
        Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cloth lab vertex stream"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX | update,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cloth lab topology"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            count: indices.len() as u32,
            first,
        }
    }
}

struct Mesh {
    preset: Preset,
    platen: bool,
    draw: DrawMesh,
    dynamic: Vec<Vertex>,
    normals: Vec<Vec3>,
    rig_pose: Option<([CrumpleJaw; 4], f32)>,
    uploaded: bool,
}
impl Mesh {
    // The fixed-topology fixtures change connectivity only on preset switch.
    fn new(device: &wgpu::Device, sim: &Simulation) -> Self {
        let dynamic = rest_vertices(sim);
        let draw = DrawMesh::new(device, sim, &dynamic, wgpu::BufferUsages::COPY_DST);
        Self {
            preset: sim.preset(),
            platen: sim.jelly_platen_y().is_some(),
            draw,
            dynamic,
            normals: vec![Vec3::ZERO; sim.positions.len()],
            rig_pose: sim.crumple_jaws().zip(sim.crumple_cap_y()),
            uploaded: false,
        }
    }
    fn upload(&mut self, queue: &wgpu::Queue, sim: &Simulation) -> bool {
        let first_material = display_material(sim, 0);
        let rig_pose = sim.crumple_jaws().zip(sim.crumple_cap_y());
        // A camera-only redraw reuses the world-space lighting pass. A
        // fabric switch is still a change, even before the first solver tick.
        if self.uploaded
            && self.rig_pose == rig_pose
            && self
                .dynamic
                .first()
                .is_some_and(|v| v.uv_material[2] == first_material)
            && self
                .dynamic
                .iter()
                .zip(&sim.positions)
                .all(|(v, p)| v.position == p.to_array())
        {
            return false;
        }
        update_normals(sim, &mut self.normals);
        for (i, ((vertex, normal), pos)) in self
            .dynamic
            .iter_mut()
            .zip(&self.normals)
            .zip(&sim.positions)
            .enumerate()
        {
            vertex.uv_material[2] = display_material(sim, i);
            vertex.position = pos.to_array();
            vertex.normal = normal.to_array();
        }
        queue.write_buffer(
            &self.draw.vertices,
            u64::from(self.draw.first) * size_of::<Vertex>() as u64,
            bytemuck::cast_slice(&self.dynamic),
        );
        if self.rig_pose != rig_pose
            && let Some((jaws, roof)) = rig_pose
        {
            let (rig, _) = crumple_rig::geometry(jaws, roof);
            let offset = u64::from(self.draw.first) + self.dynamic.len() as u64;
            queue.write_buffer(
                &self.draw.vertices,
                offset * size_of::<Vertex>() as u64,
                bytemuck::cast_slice(&rig),
            );
        }
        self.rig_pose = rig_pose;
        self.uploaded = true;
        true
    }
}

fn attachment(
    device: &wgpu::Device,
    size: Size,
    format: wgpu::TextureFormat,
    extra: wgpu::TextureUsages,
) -> wgpu::Texture {
    attachment_samples(device, size, format, extra, 1)
}

fn attachment_samples(
    device: &wgpu::Device,
    size: Size,
    format: wgpu::TextureFormat,
    extra: wgpu::TextureUsages,
    samples: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("cloth lab attachment"),
        size: wgpu::Extent3d {
            width: size.width,
            height: size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | extra,
        view_formats: &[],
    })
}

fn depth_target(device: &wgpu::Device, size: Size) -> wgpu::TextureView {
    attachment(device, size, DEPTH, wgpu::TextureUsages::empty()).create_view(&Default::default())
}

struct Pass {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl Pass {
    fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        frame: &wgpu::Buffer,
        color: Option<(wgpu::TextureFormat, &wgpu::TextureView)>,
        samples: u32,
    ) -> Self {
        let targets = [color.map(|(format, _)| wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if color.is_some() {"cloth lab shading"} else {"cloth lab shadow"}),
            layout: None,
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(if color.is_some() { "surface_vertex" } else { "shadow_vertex" }),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count:samples, ..Default::default() },
            fragment: color.map(|_| wgpu::FragmentState {
                module: shader, entry_point: Some("shade"), compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = wgpu::BindGroupEntry {
            binding: 0,
            resource: frame.as_entire_binding(),
        };
        let group = if let Some((_, shadow)) = color {
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                compare: Some(wgpu::CompareFunction::LessEqual),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cloth lab lighting"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    uniform,
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(shadow),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        } else {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cloth lab sun"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[uniform],
            })
        };
        Self { pipeline, group }
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &DrawMesh,
        depth: &wgpu::TextureView,
        color: Option<&wgpu::TextureView>,
    ) {
        self.encode_target(encoder, mesh, depth, color, None);
    }

    fn encode_target(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &DrawMesh,
        depth: &wgpu::TextureView,
        color: Option<&wgpu::TextureView>,
        resolve: Option<&wgpu::TextureView>,
    ) {
        let target = [color.map(|view| wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: resolve,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(BACKDROP),
                store: if resolve.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cloth lab pass"),
            color_attachments: if color.is_some() { &target } else { &[] },
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: if color.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, mesh.vertices.slice(..));
        pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
        // Floor receives shadows, but cannot cast one into the scene.
        let start = if color.is_some() { 0 } else { 6 };
        pass.draw_indexed(start..mesh.count, 0, 0..1);
    }
}

// Pair each vertex with its incident oriented triangles, keeping the same
// accumulation order as the CPU normals. Absolute offsets into the packed
// CSR avoid another storage binding and a dynamic triangulation upload.
fn adjacency(n: usize, triangles: &[[u32; 3]], first: u32) -> Result<Vec<u32>, String> {
    if n == 0 || n > 65_536 || triangles.len() > 262_144 {
        return Err("GPU live drape topology is outside the preview budget".into());
    }
    let header = n + 3;
    let mut counts = vec![0usize; n];
    for tri in triangles {
        for &v in tri {
            *counts
                .get_mut(v as usize)
                .ok_or("GPU live drape index out of range")? += 3;
        }
    }
    let mut packed = Vec::with_capacity(header + 9 * triangles.len());
    packed.extend([n as u32, first, header as u32]);
    let mut next = header;
    for count in counts {
        next += count;
        packed.push(next as u32);
    }
    debug_assert_eq!(packed.len(), header);
    packed.resize(next, 0);
    let mut cursor = packed[2..n + 2].to_vec();
    for tri in triangles {
        for &v in tri {
            let pos = &mut cursor[v as usize];
            packed[*pos as usize..*pos as usize + 3].copy_from_slice(tri);
            *pos += 3;
        }
    }
    Ok(packed)
}

struct LiveGpu {
    solver: GpuCloth,
    mesh: DrawMesh,
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    groups: u32,
    fabric: Fabric,
    mesh_submitted: bool,
}

impl LiveGpu {
    fn new(studio: &Studio, sim: &Simulation) -> Result<Self, String> {
        if sim.preset() != Preset::Drape {
            return Err("GPU live preview only supports the drape fixture".into());
        }
        if !studio.live_capable {
            return Err("GPU live drape requires a compute-capable wgpu adapter".into());
        }
        let device = &studio.device;
        let solver = GpuCloth::new(device, &studio.queue, sim)?;
        let count = solver.n_particles();
        if count != sim.positions.len() {
            return Err("GPU drape topology and particle lengths disagree".into());
        }
        let groups = (count as u32).div_ceil(LIVE_LANES);
        let (stage_vertices, _) = stage(sim.preset());
        let data = adjacency(count, &sim.triangles, stage_vertices.len() as u32)?;
        let max_bytes = (count + stage_vertices.len()) * size_of::<Vertex>();
        let limits = device.limits();
        if max_bytes.max(size_of_val(data.as_slice())) as u64
            > limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size)
            || groups > limits.max_compute_workgroups_per_dimension
        {
            return Err("GPU live drape buffers exceed device limits".into());
        }
        let mesh = DrawMesh::new(
            device,
            sim,
            &rest_vertices(sim),
            wgpu::BufferUsages::STORAGE,
        );
        let links = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("cloth drape rest triangle adjacency"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/deform.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cloth drape resident normals and vertex stream"),
            layout: None,
            module: &shader,
            entry_point: Some("deform"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cloth drape resident buffers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: solver.particles_buffer().as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: links.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: mesh.vertices.as_entire_binding(),
                },
            ],
        });
        Ok(Self {
            solver,
            mesh,
            pipeline,
            bind_group,
            groups,
            fabric: sim.fabric(),
            mesh_submitted: false,
        })
    }

    fn encode_ticks(&self, encoder: &mut wgpu::CommandEncoder, ticks: u32) {
        for _ in 0..ticks {
            self.solver.encode_tick(encoder);
        }
    }

    fn encode_mesh(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("cloth drape GPU normals"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.dispatch_workgroups(self.groups, 1, 1);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ShadowContents {
    Empty,
    Cpu,
    Live,
}

struct QualityTarget {
    size: Size,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl QualityTarget {
    fn new(device: &wgpu::Device, size: Size, format: wgpu::TextureFormat) -> Self {
        let make = |format| {
            attachment_samples(
                device,
                size,
                format,
                wgpu::TextureUsages::empty(),
                QUALITY_SAMPLES,
            )
            .create_view(&Default::default())
        };
        Self {
            size,
            color: make(format),
            depth: make(DEPTH),
        }
    }
}

struct Studio {
    shadow: Pass,
    material: Pass,
    software_raster: bool,
    quality_format: Option<wgpu::TextureFormat>,
    quality_material: Option<Pass>,
    quality_target: Option<QualityTarget>,
    mesh: Option<Mesh>,
    stress: Option<StressGrid>,
    live: Option<LiveGpu>,
    live_capable: bool,
    shadow_contents: ShadowContents,
    shadow_capsule: [f32; 5],
    frame: wgpu::Buffer,
    srgb: bool,
    light_depth: wgpu::TextureView,
    depth: wgpu::TextureView,
    size: Size,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Studio {
    async fn new(
        adapter: &wgpu::Adapter,
        size: Size,
        format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        let info = adapter.get_info();
        eprintln!(
            "cloth_lab: adapter={} backend={:?} type={:?}",
            info.name, info.backend, info.device_type
        );
        let supported = adapter.limits();
        let base_limits = wgpu::Limits::downlevel_webgl2_defaults()
            .using_resolution(supported.clone())
            .using_alignment(supported.clone());
        let live_limits = wgpu::Limits {
            max_storage_buffers_per_shader_stage: 3,
            max_storage_buffer_binding_size: 1 << 20,
            max_dynamic_uniform_buffers_per_pipeline_layout: 1,
            max_compute_invocations_per_workgroup: LIVE_LANES,
            max_compute_workgroup_size_x: LIVE_LANES,
            max_compute_workgroup_size_y: 1,
            max_compute_workgroup_size_z: 1,
            max_compute_workgroups_per_dimension: 256,
            ..base_limits.clone()
        };
        let live_capable = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
            && live_limits.check_limits(&supported);
        let limits = if live_capable {
            live_limits
        } else {
            base_limits
        };
        if size.width.max(size.height) > limits.max_texture_dimension_2d {
            return Err("requested viewport exceeds adapter limits".into());
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let shader = device.create_shader_module(wgpu::include_wgsl!("shaders/studio.wgsl"));
        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cloth lab frame"),
            size: size_of::<Frame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let light_depth = attachment(
            &device,
            Size::new(SUN_RES, SUN_RES),
            DEPTH,
            wgpu::TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let depth = depth_target(&device, size);
        let shadow = Pass::new(&device, &shader, &frame, None, 1);
        let material = Pass::new(&device, &shader, &frame, Some((format, &light_depth)), 1);
        let color_caps = adapter.get_texture_format_features(format).flags;
        let depth_caps = adapter.get_texture_format_features(DEPTH).flags;
        let quality_format = (color_caps.sample_count_supported(QUALITY_SAMPLES)
            && color_caps.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE)
            && depth_caps.sample_count_supported(QUALITY_SAMPLES))
        .then_some(format);
        Ok(Self {
            shadow,
            material,
            software_raster: info.device_type == wgpu::DeviceType::Cpu,
            quality_format,
            quality_material: None,
            quality_target: None,
            mesh: None,
            stress: None,
            live: None,
            live_capable,
            shadow_contents: ShadowContents::Empty,
            shadow_capsule: [0.0; 5],
            frame,
            srgb: format.is_srgb(),
            light_depth,
            depth,
            size,
            device,
            queue,
        })
    }

    fn prepare_quality(&mut self, requested: bool) {
        let pixels = u64::from(self.size.width) * u64::from(self.size.height);
        let Some(format) = self
            .quality_format
            .filter(|_| requested && pixels <= MAX_QUALITY_PIXELS)
        else {
            self.quality_target = None;
            return;
        };
        self.quality_material.get_or_insert_with(|| {
            let shader = self
                .device
                .create_shader_module(wgpu::include_wgsl!("shaders/studio.wgsl"));
            Pass::new(
                &self.device,
                &shader,
                &self.frame,
                Some((format, &self.light_depth)),
                QUALITY_SAMPLES,
            )
        });
        if self
            .quality_target
            .as_ref()
            .is_none_or(|t| t.size != self.size)
        {
            self.quality_target = Some(QualityTarget::new(&self.device, self.size, format));
        }
    }

    fn encode_color(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        mesh: &DrawMesh,
        output: &wgpu::TextureView,
    ) {
        if let (Some(pass), Some(target)) = (&self.quality_material, &self.quality_target) {
            pass.encode_target(
                encoder,
                mesh,
                &target.depth,
                Some(&target.color),
                Some(output),
            );
        } else {
            self.material
                .encode(encoder, mesh, &self.depth, Some(output));
        }
    }

    fn encode(
        &mut self,
        sim: &Simulation,
        camera: Camera,
        color: &wgpu::TextureView,
        export: bool,
    ) -> wgpu::CommandEncoder {
        self.prepare_quality(
            matches!(
                sim.preset(),
                Preset::Sewn | Preset::Crumple | Preset::FloorDrop
            ) && (export || !self.software_raster),
        );
        if self
            .mesh
            .as_ref()
            .is_some_and(|m| m.preset != sim.preset() || m.platen != sim.jelly_platen_y().is_some())
        {
            self.mesh = None;
        }
        let mesh = self
            .mesh
            .get_or_insert_with(|| Mesh::new(&self.device, sim));
        let changed = mesh.upload(&self.queue, sim);
        let mut frame = Frame::new(camera, self.size, self.srgb, sim.capsule_pose());
        if sim.preset() == Preset::Crumple {
            frame.capsule_shape[2] = 2.0;
        } else if sim.preset() == Preset::FloorDrop {
            frame.capsule_shape[2] = 3.0;
        }
        if let Some(y) = sim.jelly_platen_y() {
            // A platen and capsule are mutually exclusive. Reuse the
            // already tracked Y uniform, including the shadow cache key.
            frame.capsule[1] = y;
        }
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let capsule = frame.capsule_shadow_key();
        if changed || self.shadow_contents != ShadowContents::Cpu || self.shadow_capsule != capsule
        {
            self.shadow
                .encode(&mut encoder, &mesh.draw, &self.light_depth, None);
            self.shadow_contents = ShadowContents::Cpu;
            self.shadow_capsule = capsule;
        }
        let draw = &self.mesh.as_ref().expect("uploaded CPU mesh").draw;
        self.encode_color(&mut encoder, draw, color);
        encoder
    }

    fn encode_stress(
        &mut self,
        stress: &StressComparison,
        color: &wgpu::TextureView,
        export: bool,
    ) -> wgpu::CommandEncoder {
        // The 32-tile live workload must not also carry four-sample color
        // and depth everywhere. Export can pay once for coverage quality.
        self.prepare_quality(export);
        if self
            .stress
            .as_ref()
            .is_some_and(|mesh| !mesh.matches(stress))
        {
            self.stress = None;
        }
        let grid = self
            .stress
            .get_or_insert_with(|| StressGrid::new(&self.device, stress));
        grid.upload(&self.queue, stress);
        let frame = Frame::for_stress(self.size, self.srgb, stress.config().instances);
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let draw = &self.stress.as_ref().expect("uploaded stress grid").mesh;
        self.encode_color(&mut encoder, draw, color);
        encoder
    }

    fn clear_live(&mut self) {
        self.live = None;
        self.shadow_contents = ShadowContents::Empty;
    }

    fn begin_live(&mut self, sim: &Simulation) -> Result<(), String> {
        self.clear_live();
        self.quality_target = None;
        self.live = Some(LiveGpu::new(self, sim)?);
        Ok(())
    }

    fn live_for(&self, sim: &Simulation) -> Result<&LiveGpu, String> {
        self.live
            .as_ref()
            .filter(|live| sim.preset() == Preset::Drape && sim.fabric() == live.fabric)
            .ok_or_else(|| "GPU live drape must be initialized for the current fixture".to_owned())
    }

    fn encode_live(
        &self,
        sim: &Simulation,
        ticks: u32,
        camera: Camera,
        color: &wgpu::TextureView,
    ) -> Result<wgpu::CommandEncoder, String> {
        let live = self.live_for(sim)?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        live.encode_ticks(&mut encoder, ticks);
        let changed = ticks != 0 || !live.mesh_submitted;
        if changed {
            live.encode_mesh(&mut encoder);
        }
        let frame = Frame::new(camera, self.size, self.srgb, None);
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        if changed || self.shadow_contents != ShadowContents::Live {
            self.shadow
                .encode(&mut encoder, &live.mesh, &self.light_depth, None);
        }
        self.material
            .encode(&mut encoder, &live.mesh, &self.depth, Some(color));
        Ok(encoder)
    }

    fn submit_live(&mut self, encoder: wgpu::CommandEncoder) {
        self.queue.submit([encoder.finish()]);
        self.live
            .as_mut()
            .expect("encoded a live mesh")
            .mesh_submitted = true;
        self.shadow_contents = ShadowContents::Live;
    }
}

fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
}

async fn adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let mut request = wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        ..Default::default()
    };
    match instance.request_adapter(&request).await {
        Ok(a) => Ok(a),
        Err(first) => {
            request.force_fallback_adapter = true;
            instance
                .request_adapter(&request)
                .await
                .map_err(|e| format!("{first}; fallback: {e}"))
        }
    }
}

/// Minimal winit host. Dropped and occluded surface frames do not change the solver.
pub struct View {
    instance: wgpu::Instance,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    studio: Studio,
    camera: Camera,
    suspended: bool,
}

impl View {
    pub async fn new(window: Arc<Window>) -> Result<Self, String> {
        let instance = instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = adapter(&instance, Some(&surface)).await?;
        let initial = window.inner_size();
        let size = Size::new(initial.width.max(1), initial.height.max(1));
        let mut config = surface
            .get_default_config(&adapter, size.width, size.height)
            .ok_or("adapter cannot present on this surface")?;
        if let Some(srgb) = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| f.is_srgb())
        {
            config.format = srgb;
        }
        let studio = Studio::new(&adapter, size, config.format).await?;
        surface.configure(&studio.device, &config);
        Ok(Self {
            instance,
            window,
            surface,
            config,
            studio,
            camera: Camera::default(),
            suspended: size != initial,
        })
    }

    pub fn resize(&mut self, size: Size) {
        self.suspended = size.width == 0 || size.height == 0;
        if self.suspended {
            return;
        }
        let max = self.studio.device.limits().max_texture_dimension_2d;
        let size = Size::new(size.width.min(max), size.height.min(max));
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.studio.device, &self.config);
        if size != self.studio.size {
            self.studio.depth = depth_target(&self.studio.device, size);
            self.studio.size = size;
        }
    }

    pub fn screen_ray(&self, x: f32, y: f32) -> (Vec3, Vec3) {
        self.camera.ray(self.studio.size, x, y)
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.camera.azimuth -= dx * 0.007;
        self.camera.elevation = (self.camera.elevation + dy * 0.007).clamp(0.045, 1.52);
    }

    pub fn zoom(&mut self, lines: f32) {
        self.camera.distance = (self.camera.distance * (-lines * 0.1).exp()).clamp(2.0, 14.0);
    }

    pub fn reset_camera(&mut self, preset: Preset) {
        self.camera = Camera::for_preset(preset);
    }

    fn acquire(&mut self) -> Result<Option<(wgpu::SurfaceTexture, bool)>, String> {
        if self.suspended {
            return Ok(None);
        }
        use wgpu::CurrentSurfaceTexture::*;
        let (output, reconfigure) = match self.surface.get_current_texture() {
            Success(t) => (t, false),
            Suboptimal(t) => (t, true),
            Timeout | Occluded => return Ok(None),
            Lost => {
                self.surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .map_err(|e| e.to_string())?;
                self.resize(self.window.inner_size());
                return Ok(None);
            }
            Outdated => {
                self.resize(self.window.inner_size());
                return Ok(None);
            }
            Validation => return Err("surface acquisition failed validation".into()),
        };
        Ok(Some((output, reconfigure)))
    }

    pub fn begin_live_gpu(&mut self, sim: &Simulation) -> Result<(), String> {
        self.studio.begin_live(sim)
    }

    pub fn clear_live_gpu(&mut self) {
        self.studio.clear_live();
    }

    /// Returns only ticks submitted to the queue, not ticks merely requested.
    pub fn draw_live_gpu(&mut self, sim: &Simulation, ticks: u32) -> Result<u32, String> {
        if ticks > LIVE_FRAME_TICKS {
            return Err("too many live GPU ticks for a single frame".into());
        }
        let Some((output, reconfigure)) = self.acquire()? else {
            return Ok(0);
        };
        let view = output.texture.create_view(&Default::default());
        let encoder = self.studio.encode_live(sim, ticks, self.camera, &view)?;
        self.studio.submit_live(encoder);
        self.present(output, reconfigure);
        Ok(ticks)
    }

    pub fn draw(&mut self, sim: &Simulation) -> Result<(), String> {
        let Some((output, reconfigure)) = self.acquire()? else {
            return Ok(());
        };
        let view = output.texture.create_view(&Default::default());
        let encoder = self.studio.encode(sim, self.camera, &view, false);
        self.studio.queue.submit([encoder.finish()]);
        self.present(output, reconfigure);
        Ok(())
    }

    /// A fixed-layout report view; no live GPU solver or per-cell submissions.
    pub fn draw_stress(&mut self, stress: &StressComparison) -> Result<bool, String> {
        let Some((output, reconfigure)) = self.acquire()? else {
            return Ok(false);
        };
        let color = output.texture.create_view(&Default::default());
        let encoder = self.studio.encode_stress(stress, &color, false);
        self.studio.queue.submit([encoder.finish()]);
        self.present(output, reconfigure);
        Ok(true)
    }

    fn present(&mut self, output: wgpu::SurfaceTexture, reconfigure: bool) {
        self.window.pre_present_notify();
        self.studio.queue.present(output);
        if reconfigure {
            self.resize(self.window.inner_size());
        }
    }
}

/// Capture both actual batches at their current common tick. The image is
/// deterministic by design: variable timings live in the window title/CLI.
pub async fn capture_stress(
    stress: &StressComparison,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let (mut studio, image) = capture_target(width, height).await?;
    let color = image.create_view(&Default::default());
    let encoder = studio.encode_stress(stress, &color, true);
    finish_capture(&studio, &image, encoder, width, height)
}

/// Native, offscreen capture using exactly the window's render passes. Returns
/// tightly packed RGBA8 in sRGB; no row padding leaks into the image.
pub async fn capture(sim: &Simulation, width: u32, height: u32) -> Result<Vec<u8>, String> {
    capture_impl(sim, None, width, height).await
}

/// Offscreen verification of the resident pipeline. The sole readback is the
/// final RGBA image; the evolving particle and render meshes never leave GPU.
pub async fn capture_live_gpu(
    sim: &Simulation,
    ticks: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    if ticks > 240 {
        return Err("GPU live capture supports 0..=240 ticks".into());
    }
    capture_impl(sim, Some(ticks), width, height).await
}

async fn capture_impl(
    sim: &Simulation,
    live_ticks: Option<u32>,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let (mut studio, image) = capture_target(width, height).await?;
    let view = image.create_view(&Default::default());
    let camera = Camera::for_preset(sim.preset());
    let encoder = if let Some(count) = live_ticks {
        studio.begin_live(sim)?;
        let mut left = count;
        // Exercise the same resident dynamics, deformation and draw sequence
        // as the window. Only the last draw is copied back.
        while left > LIVE_FRAME_TICKS {
            let batch = studio.encode_live(sim, LIVE_FRAME_TICKS, camera, &view)?;
            studio.submit_live(batch);
            left -= LIVE_FRAME_TICKS;
        }
        studio.encode_live(sim, left, camera, &view)?
    } else {
        studio.encode(sim, camera, &view, true)
    };
    finish_capture(&studio, &image, encoder, width, height)
}

async fn capture_target(width: u32, height: u32) -> Result<(Studio, wgpu::Texture), String> {
    if width == 0 || height == 0 || width > 8192 || height > 8192 {
        return Err("invalid capture dimensions".into());
    }
    let adapter = adapter(&instance(), None).await?;
    let size = Size::new(width, height);
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let studio = Studio::new(&adapter, size, format).await?;
    let image = attachment(&studio.device, size, format, wgpu::TextureUsages::COPY_SRC);
    Ok((studio, image))
}

fn finish_capture(
    studio: &Studio,
    image: &wgpu::Texture,
    mut encoder: wgpu::CommandEncoder,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let stride = (width * 4).div_ceil(alignment) * alignment;
    let size_bytes = u64::from(stride) * u64::from(height);
    if size_bytes > studio.device.limits().max_buffer_size {
        return Err("capture readback exceeds device buffer limit".into());
    }
    let staging = studio.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cloth lab capture"),
        size: size_bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        image.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        image.size(),
    );
    let submitted = studio.queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |outcome| {
        let _ = tx.send(outcome);
    });
    let timeout = std::time::Duration::from_secs(30);
    studio
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submitted),
            timeout: Some(timeout),
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(timeout)
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let padded = slice.get_mapped_range().map_err(|e| e.to_string())?;
    let mut result = Vec::with_capacity((width * height * 4) as usize);
    for row in padded.chunks_exact(stride as usize) {
        result.extend_from_slice(&row[..(width * 4) as usize]);
    }
    drop(padded);
    staging.unmap();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacency_preserves_order_and_covers_vertices() {
        let tris = [[0, 2, 1], [1, 2, 3]];
        let packed = adjacency(5, &tris, 17).unwrap();
        assert_eq!(&packed[..8], &[5, 17, 8, 11, 17, 23, 26, 26]);
        assert_eq!(
            &packed[8..],
            &[0, 2, 1, 0, 2, 1, 1, 2, 3, 0, 2, 1, 1, 2, 3, 1, 2, 3]
        );
        assert!(adjacency(3, &tris, 1).is_err());
    }

    #[test]
    fn sewn_layers_have_independent_uv_and_stable_material() {
        let sim = Simulation::new(Preset::Sewn);
        let n = SEWN_SIDE * SEWN_SIDE;
        let vertices = rest_vertices(&sim);
        assert_eq!(vertices.len(), 2 * n);
        assert_eq!(vertices[0].uv_material, [0., 0., 5.0]);
        assert_eq!(vertices[n - 1].uv_material, [1., 1., 5.0]);
        assert_eq!(vertices[n].uv_material, [0., 0., 5.5]);
        assert_eq!(vertices[2 * n - 1].uv_material, [1., 1., 5.5]);
        for [a, b, c] in &sim.triangles {
            let id = |i: &u32| vertices[*i as usize].uv_material[2];
            assert_eq!(id(a), id(b));
            assert_eq!(id(b), id(c));
        }
        let (stage, _) = stage(Preset::Sewn);
        assert!(stage.iter().filter(|v| v.uv_material[2] == 6.0).all(|v| {
            (v.position[1].abs() == 1.0) && Vec3::from_array(v.normal).is_normalized()
        }));
    }

    #[test]
    fn airbag_uses_rest_seam_not_world_coordinates() {
        let mut sim = Simulation::new(Preset::Airbag);
        let reference = rest_vertices(&sim);
        assert!(reference.iter().any(|v| v.uv_material[0] == 1.0));
        assert!(reference.iter().any(|v| v.uv_material[0] == 0.0));
        for p in &mut sim.positions {
            *p += Vec3::new(1.0, 0.3, -2.0);
        }
        assert!(
            rest_vertices(&sim)
                .iter()
                .zip(reference.iter())
                .all(|(a, b)| a.uv_material == b.uv_material && a.uv_material[2] == 4.0)
        );
    }

    #[test]
    fn coupled_uses_disjoint_cloth_and_gel_materials() {
        let sim = Simulation::with_fabric(Preset::Coupled, Fabric::Cotton);
        let side = sim.preset().sheet_side().expect("coupled sheet side");
        let n = side * side;
        let vertices = rest_vertices(&sim);
        assert_eq!(vertices[n - 1].uv_material, [1.0, 1.0, 2.25]);
        assert_eq!(vertices[n].uv_material, [0.0, 0.0, 3.0]);
        for &tri in &sim.triangles {
            let [a, b, c] = tri.map(|i| vertices[i as usize].uv_material[2]);
            assert_eq!(a, b, "triangle spans incompatible material regions");
            assert_eq!(a, c, "triangle spans incompatible material regions");
        }
    }

    #[test]
    fn center_ray_points_at_orbit_target() {
        for (w, h) in [(1120, 720), (480, 960)] {
            let (eye, ray) = Camera::default().ray(Size::new(w, h), w as f32 * 0.5, h as f32 * 0.5);
            assert!((eye - Vec3::Y).cross(ray).length() < 0.001);
            assert!(ray.is_normalized() && ray.dot(Vec3::Y - eye) > 0.0);
        }
    }

    #[test]
    fn normals_remain_finite_on_hidden_or_collapsed_nodes() {
        for preset in [Preset::Drape, Preset::Jelly] {
            let mut sim = Simulation::new(preset);
            let mut normals = vec![Vec3::ZERO; sim.positions.len()];
            update_normals(&sim, &mut normals);
            assert!(normals.iter().all(|n| n.is_finite()));
            assert!(normals.iter().any(|n| n.is_normalized()));
            sim.positions.fill(Vec3::ZERO);
            update_normals(&sim, &mut normals);
            assert!(normals.iter().all(|&n| n == Vec3::ZERO));
        }
    }
}
