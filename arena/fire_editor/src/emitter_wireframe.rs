//! 生成发射面的世界空间线框，几何分段与网页版一致。

use std::{
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

use cell_fire::library::handles::{EmitterPreview, EmitterShape, RigidTransform};

struct Mesh {
    vertices: Vec<[f32; 3]>,
    edges: Vec<[usize; 2]>,
}

impl Mesh {
    fn surface(
        columns: usize,
        rows: usize,
        sphere: bool,
        point: impl Fn(f32, f32) -> [f32; 3],
    ) -> Self {
        let vertices = (0..=rows)
            .flat_map(|row| {
                let point = &point;
                (0..columns).map(move |column| {
                    point(column as f32 / columns as f32, row as f32 / rows as f32)
                })
            })
            .collect();
        let mut edges = Vec::new();
        for row in 0..=rows {
            for col in 0..columns {
                let a = row * columns + col;
                let b = row * columns + (col + 1) % columns;
                if !(sphere && (row == 0 || row == rows)) && row != rows {
                    edges.push([a, b]);
                }
                if row < rows {
                    edges.push([a, a + columns]);
                    // 极点的对角边与相邻经线重合。
                    if !sphere || (row != 0 && row + 1 != rows) {
                        edges.push([b, a + columns]);
                    }
                }
            }
        }
        Self { vertices, edges }
    }
}

fn geometry(shape: EmitterShape) -> &'static Mesh {
    static SPHERE: OnceLock<Mesh> = OnceLock::new();
    static BOX: OnceLock<Mesh> = OnceLock::new();
    static DISK: OnceLock<Mesh> = OnceLock::new();
    static TORUS: OnceLock<Mesh> = OnceLock::new();
    match shape {
        EmitterShape::Sphere => SPHERE.get_or_init(|| {
            Mesh::surface(20, 12, true, |u, v| {
                let (x, z) = (u * TAU).sin_cos();
                let (r, y) = (v * PI).sin_cos();
                [-r * z, y, r * x]
            })
        }),
        EmitterShape::Box | EmitterShape::Mesh => BOX.get_or_init(|| Mesh {
            vertices: (0..8)
                .map(|i| [0, 1, 2].map(|axis| if i & (1 << axis) == 0 { -0.5 } else { 0.5 }))
                .collect(),
            edges: vec![
                [0, 1],
                [2, 3],
                [4, 5],
                [6, 7],
                [0, 2],
                [1, 3],
                [4, 6],
                [5, 7],
                [0, 4],
                [1, 5],
                [2, 6],
                [3, 7],
                [1, 2],
                [4, 7],
                [0, 5],
                [3, 6],
                [2, 4],
                [1, 7],
            ],
        }),
        EmitterShape::Disk => DISK.get_or_init(|| {
            let mut vertices = vec![[0.; 3]];
            vertices.extend((0..40).map(|i| {
                let (z, x) = (i as f32 * TAU / 40.0).sin_cos();
                [x, 0.0, -z]
            }));
            let edges = (1..=40).flat_map(|i| [[0, i], [i, i % 40 + 1]]).collect();
            Mesh { vertices, edges }
        }),
        EmitterShape::Torus => TORUS.get_or_init(|| {
            Mesh::surface(40, 12, false, |u, v| {
                let (z, x) = (u * TAU).sin_cos();
                let (y, r) = (v * TAU).sin_cos();
                let radius = 1.0 + r * 0.4;
                [x * radius, y * 0.4, -z * radius]
            })
        }),
    }
}

/// 只保留会改变线框几何的字段，发射量与速度等变化无需重传顶点。
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct WireframeGeometry {
    shape: EmitterShape,
    scale: [f32; 3],
    position: [f32; 3],
    rotation: [f32; 3],
}

impl WireframeGeometry {
    pub(crate) fn from_emitter(emitter: EmitterPreview) -> Self {
        let shape = if emitter.burst_mode {
            EmitterShape::Sphere
        } else {
            emitter.shape
        };
        let scale = match shape {
            EmitterShape::Box | EmitterShape::Mesh => emitter.size,
            _ if emitter.burst_mode => [emitter.burst.radius; 3],
            _ => [emitter.options.radius; 3],
        };
        Self {
            shape,
            scale,
            position: emitter.position,
            rotation: emitter.rotation,
        }
    }

    pub(crate) fn append_vertices(self, vertices: &mut Vec<[f32; 3]>, points: &mut Vec<[f32; 3]>) {
        let mesh = geometry(self.shape);
        let Ok(transform) = RigidTransform::euler_xyz(self.position, self.rotation) else {
            return;
        };
        points.clear();
        points.extend(mesh.vertices.iter().map(|point| {
            let point = std::array::from_fn(|axis| point[axis] * self.scale[axis]);
            transform.transform_point(point)
        }));
        vertices.extend(mesh.edges.iter().flat_map(|&[a, b]| [points[a], points[b]]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireframes_follow_reference_shape_topologies() {
        assert_eq!(geometry(EmitterShape::Disk).edges.len(), 80);
        assert_eq!(geometry(EmitterShape::Box).edges.len(), 18);
        assert!(std::ptr::eq(
            geometry(EmitterShape::Mesh),
            geometry(EmitterShape::Box)
        ));
        for shape in [EmitterShape::Sphere, EmitterShape::Torus] {
            let mesh = geometry(shape);
            assert!(mesh.edges.len() > mesh.vertices.len());
            assert!(
                mesh.edges
                    .iter()
                    .flatten()
                    .all(|&index| index < mesh.vertices.len())
            );
        }
    }
}
