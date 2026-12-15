//! Persistent tiled geometry for the matched CPU workloads. It is a report
//! view, not a physical combined scene: one camera and no cross-cell shadows.
use super::*;
use crate::stress::StressComparison;
use glam::{Quat, Vec2};
use std::ops::Range;

const PITCH: Vec2 = Vec2::new(3.10, 3.10);
const GAP: f32 = 0.28;
const PIVOT: Vec3 = Vec3::new(0.0, 1.38, -0.16);
const PANEL_Z: f32 = -3.0;

struct Tile {
    center: Vec3,
    cloth: Range<usize>,
    capsule: Range<usize>,
}

pub(super) struct StressGrid {
    pub(super) mesh: DrawMesh,
    count: usize,
    vertices: Vec<Vertex>,
    tiles: Vec<Tile>,
    capsule_source: Vec<Vertex>,
    normals: Vec<Vec3>,
    rotation: Quat,
    last_tick: Option<u64>,
}

fn tile_center(lane: usize, index: usize, side: usize) -> Vec3 {
    let n = side as f32;
    let panel_x = (n * PITCH.x + GAP) * if lane == 0 { -0.5 } else { 0.5 };
    Vec3::new(
        panel_x + ((index % side) as f32 + 0.5 - n * 0.5) * PITCH.x,
        (n * 0.5 - (index / side) as f32 - 0.5) * PITCH.y,
        0.0,
    )
}

fn transformed(p: Vec3, center: Vec3, rotation: Quat) -> [f32; 3] {
    (rotation * (p - PIVOT) + center).to_array()
}

impl StressGrid {
    pub(super) fn matches(&self, stress: &StressComparison) -> bool {
        self.count == stress.config().instances
    }

    pub(super) fn new(device: &wgpu::Device, stress: &StressComparison) -> Self {
        let count = stress.config().instances;
        let side = count.isqrt();
        debug_assert_eq!(side * side, count);
        let rotation = Quat::from_rotation_x(0.10) * Quat::from_rotation_y(-0.65);
        let (stage, props_indices) = stage(Preset::Sewn);
        let first_capsule = stage.iter().position(|v| v.uv_material[2] == 6.0).unwrap();
        let capsule_source = stage[first_capsule..].to_vec();
        let mut vertices = Vec::with_capacity(2 * count * (stage.len() + 450 + 4) + 8);
        let mut indices = Vec::new();
        let mut tiles = Vec::with_capacity(2 * count);
        let mut max_nodes = 0;
        for lane in 0..2 {
            let panel_half = PITCH * side as f32 * 0.5;
            let panel_center = (PITCH.x * side as f32 + GAP) * if lane == 0 { -0.5 } else { 0.5 };
            let material = if lane == 0 { 8.0 } else { 8.25 };
            let first = vertices.len() as u32;
            for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                vertices.push(Vertex {
                    position: [
                        panel_center + (2.0 * u - 1.0) * panel_half.x,
                        (2.0 * v - 1.0) * panel_half.y,
                        PANEL_Z,
                    ],
                    normal: Vec3::Z.to_array(),
                    uv_material: [u, v, material],
                });
            }
            indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
            for (i, sim) in stress.sims(lane).enumerate() {
                let center = tile_center(lane, i, side);
                // A small backdrop plate under each rail, not collision
                // geometry. Its UV aligns the two contact hints with the feet.
                let slab = vertices.len() as u32;
                for (u, v) in [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)] {
                    let p = Vec3::new((2.0 * u - 1.0) * 1.55, FLOOR_Y - 0.004, -0.44 + v * 0.8);
                    vertices.push(Vertex {
                        position: transformed(p, center, rotation),
                        normal: (rotation * Vec3::Y).to_array(),
                        uv_material: [u, v, 9.0],
                    });
                }
                indices.extend([slab, slab + 1, slab + 2, slab, slab + 2, slab + 3]);
                let first = vertices.len();
                // The tiled report uses its own flat backdrop, not each
                // fixture's 80 m floor. The small support stage stays.
                for v in &stage[4..first_capsule] {
                    vertices.push(Vertex {
                        position: transformed(Vec3::from_array(v.position), center, rotation),
                        normal: (rotation * Vec3::from_array(v.normal)).to_array(),
                        uv_material: v.uv_material,
                    });
                }
                let cap_first = vertices.len();
                vertices.extend(capsule_source.iter().map(|v| Vertex {
                    uv_material: [0., 0., 7.0],
                    ..*v
                }));
                let start = vertices.len();
                indices.extend(props_indices[6..].iter().map(|&i| first as u32 + i - 4));
                vertices.extend(rest_vertices(sim));
                indices.extend(sim.triangles.iter().flatten().map(|&i| start as u32 + i));
                tiles.push(Tile {
                    center,
                    cloth: start..vertices.len(),
                    capsule: cap_first..start,
                });
                max_nodes = max_nodes.max(sim.positions.len());
            }
        }
        let mesh = DrawMesh {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cloth stress actual scene geometry"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cloth stress tiles"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            count: indices.len() as u32,
            first: 0,
        };
        Self {
            mesh,
            vertices,
            tiles,
            count,
            capsule_source,
            normals: vec![Vec3::ZERO; max_nodes],
            rotation,
            last_tick: None,
        }
    }

    pub(super) fn upload(&mut self, queue: &wgpu::Queue, stress: &StressComparison) {
        // Recreating the same-size seeded lane with a different worker count
        // intentionally produces the same geometry at the same logical tick.
        if self.last_tick == Some(stress.ticks()) {
            return;
        }
        for (tile, sim) in self.tiles.iter().zip(stress.sims(0).chain(stress.sims(1))) {
            let normals = &mut self.normals[..sim.positions.len()];
            update_normals(sim, normals);
            for ((v, p), n) in self.vertices[tile.cloth.clone()]
                .iter_mut()
                .zip(&sim.positions)
                .zip(normals)
            {
                v.position = transformed(*p, tile.center, self.rotation);
                v.normal = (self.rotation * *n).to_array();
            }
            let pose = sim
                .capsule_pose()
                .expect("Sewn has a probe even when disabled");
            for (v, source) in self.vertices[tile.capsule.clone()]
                .iter_mut()
                .zip(&self.capsule_source)
            {
                let n = Vec3::from_array(source.normal);
                let p = pose.center
                    + n * pose.radius
                    + Vec3::Y * (pose.half_segment * source.position[1]);
                v.position = transformed(p, tile.center, self.rotation);
                v.normal = (self.rotation * n).to_array();
            }
        }
        queue.write_buffer(&self.mesh.vertices, 0, bytemuck::cast_slice(&self.vertices));
        self.last_tick = Some(stress.ticks());
    }
}

impl Frame {
    pub(super) fn for_stress(size: Size, srgb: bool, instances: usize) -> Self {
        let n = instances.isqrt() as f32;
        let aspect = size.width as f32 / size.height as f32;
        let needed_width = n * PITCH.x + GAP * 0.5;
        let needed_height = n * PITCH.y * 0.5;
        let half_height = needed_height.max(needed_width / aspect) * 1.06;
        let half_width = half_height * aspect;
        let mut out = Self::new(Camera::default(), size, srgb, None);
        let eye = Vec3::Z * 16.0;
        out.camera_vp = (directx::orthographic(
            -half_width,
            half_width,
            -half_height,
            half_height,
            0.1,
            40.0,
        ) * look_at_mat4(eye, Vec3::ZERO, Vec3::Y))
        .to_cols_array_2d();
        out.eye = eye.extend(out.eye[3]).to_array();
        // Tag an orthographic report frame, and transmit its grid density.
        out.capsule_shape[1] = n;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_tiles_are_separated_and_aligned() {
        for side in [1, 2, 4] {
            for i in 0..side * side {
                let a = tile_center(0, i, side);
                let b = tile_center(1, i, side);
                assert_eq!(a.y, b.y);
                assert!(a.x < -PITCH.x * 0.5);
                assert!(b.x > PITCH.x * 0.5);
                assert!(((b.x - a.x) - (PITCH.x * side as f32 + GAP)).abs() < 2e-6);
            }
        }
    }
}
