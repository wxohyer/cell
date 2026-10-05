//! Bounded stage geometry. Existing parametric generators own the standard primitives;
//! the three specialized shapes below add only recipe-specific surfaces.
use super::{StagePart, StagePartKind};
use crate::{asset::DecodedPrimitive, parametric::*};
use std::f64::consts::{FRAC_PI_2, PI};

pub fn generate_stage_geometry(
    part: &StagePart,
    cancelled: &dyn Fn() -> bool,
) -> Result<DecodedPrimitive, ParametricError> {
    part.validate().map_err(ParametricError::Invalid)?;
    if cancelled() {
        return Err(ParametricError::Cancelled);
    }
    let [x, y, z] = part.size;
    let primitive = match part.kind {
        StagePartKind::Floor => Some(ParametricMesh::Plane(PlaneMesh {
            length: x,
            width: z,
            ..Default::default()
        })),
        StagePartKind::Wall => Some(ParametricMesh::Cube(CubeMesh {
            length: x,
            height: y,
            width: z,
            ..Default::default()
        })),
        StagePartKind::RoundPedestal => Some(ParametricMesh::Cylinder(CylinderMesh {
            radius: 0.5,
            height: y,
            radial_segments: 64,
            ..Default::default()
        })),
        StagePartKind::Halo => Some(ParametricMesh::Torus(TorusMesh {
            major_radius: x * 0.5,
            minor_radius: part.radius,
            major_segments: 64,
            minor_segments: 12,
            ..Default::default()
        })),
        _ => None,
    };
    if let Some(primitive) = primitive {
        let mut g = generate_mesh_with_cancel(&primitive, cancelled)?
            .decoded()
            .clone();
        if part.kind == StagePartKind::RoundPedestal {
            for p in &mut g.positions {
                p[0] *= x as f32;
                p[2] *= z as f32;
            }
            if let Some(normals) = &mut g.normals {
                for n in normals {
                    *n = normalized([n[0] as f64 / x, n[1] as f64, n[2] as f64 / z]);
                }
            }
            g.tangents = None;
        }
        if part.kind == StagePartKind::Halo {
            // The canonical torus lies in XZ. Rotate to XY and scale its aperture.
            for p in &mut g.positions {
                *p = [
                    p[0],
                    -p[2] * (y / x) as f32,
                    p[1] * (z / (2. * part.radius)) as f32,
                ];
            }
            if let Some(normals) = &mut g.normals {
                for n in normals {
                    *n = normalized([
                        n[0] as f64,
                        -n[2] as f64 * x / y,
                        n[1] as f64 * 2. * part.radius / z,
                    ]);
                }
            }
            g.tangents = None;
        }
        return Ok(g);
    }
    let mut b = Builder::new();
    match part.kind {
        StagePartKind::Cyclorama => {
            // Floor reaches z=-depth/2, then a tangent quarter circle rises into the wall.
            let r = part.radius;
            let mut section = vec![
                (z * 0.5, 0., [0., 1., 0.]),
                (-z * 0.5 + r, 0., [0., 1., 0.]),
            ];
            for i in 1..=24 {
                let a = FRAC_PI_2 * i as f64 / 24.;
                section.push((
                    -z * 0.5 + r - r * a.sin(),
                    r - r * a.cos(),
                    [0., a.cos(), a.sin()],
                ));
            }
            if y > r {
                section.push((-z * 0.5, y, [0., 0., 1.]));
            }
            for rows in section.windows(2) {
                check(cancelled)?;
                let [(z0, y0, n0), (z1, y1, n1)] = [rows[0], rows[1]];
                b.quad(
                    [
                        [-x * 0.5, y0, z0],
                        [x * 0.5, y0, z0],
                        [x * 0.5, y1, z1],
                        [-x * 0.5, y1, z1],
                    ],
                    [n0, n0, n1, n1],
                );
            }
        }
        StagePartKind::SquarePedestal => {
            let r = part.radius;
            let mut ring = vec![];
            for corner in 0..4 {
                let a0 = FRAC_PI_2 * corner as f64;
                let center = [
                    (x * 0.5 - r) * if corner == 0 || corner == 3 { 1. } else { -1. },
                    (z * 0.5 - r) * if corner < 2 { 1. } else { -1. },
                ];
                for i in 0..=8 {
                    let a = a0 + FRAC_PI_2 * i as f64 / 8.;
                    ring.push((
                        [center[0] + r * a.cos(), center[1] + r * a.sin()],
                        [a.cos(), 0., a.sin()],
                    ));
                }
            }
            for i in 0..ring.len() {
                check(cancelled)?;
                let (p, n) = ring[i];
                let (q, m) = ring[(i + 1) % ring.len()];
                let lo = [p[0], -y * 0.5, p[1]];
                let hi = [p[0], y * 0.5, p[1]];
                let qlo = [q[0], -y * 0.5, q[1]];
                let qhi = [q[0], y * 0.5, q[1]];
                b.quad([lo, hi, qhi, qlo], [n, n, m, m]);
                b.triangle([[0., y * 0.5, 0.], qhi, hi], [[0., 1., 0.]; 3]);
                b.triangle([[0., -y * 0.5, 0.], lo, qlo], [[0., -1., 0.]; 3]);
            }
        }
        StagePartKind::Arch => {
            // Elliptical annular extrusion with two straight legs; empty aperture is real geometry.
            let r = part.radius;
            let rx = x * 0.5;
            let ry = x.min(y) * 0.5;
            let spring = y * 0.5 - ry;
            let ring = |a: f64, inside: bool| {
                let t = if inside { r } else { 0. };
                [(rx - t) * a.cos(), spring + (ry - t) * a.sin()]
            };
            for i in 0..32 {
                check(cancelled)?;
                let a = PI * i as f64 / 32.;
                let c = PI * (i + 1) as f64 / 32.;
                let o = ring(a, false);
                let p = ring(c, false);
                let j = ring(a, true);
                let k = ring(c, true);
                extrude_quad(&mut b, [o, p, k, j], z);
            }
            for sign in [-1., 1.] {
                let outer = sign * rx;
                let inner = sign * (rx - r);
                extrude_quad(
                    &mut b,
                    [
                        [outer, -y * 0.5],
                        [outer, spring],
                        [inner, spring],
                        [inner, -y * 0.5],
                    ],
                    z,
                );
            }
        }
        _ => unreachable!(),
    }
    check(cancelled)?;
    Ok(b.finish())
}
fn extrude_quad(b: &mut Builder, mut points: [[f64; 2]; 4], depth: f64) {
    let area = (0..4)
        .map(|i| {
            let p = points[i];
            let q = points[(i + 1) % 4];
            p[0] * q[1] - q[0] * p[1]
        })
        .sum::<f64>();
    if area < 0. {
        points.reverse();
    }
    for (sign, reverse) in [(-1., true), (1., false)] {
        let mut v = points.map(|p| [p[0], p[1], sign * depth * 0.5]);
        if reverse {
            v.reverse();
        }
        b.flat_quad(v);
    }
    // Internal segment seams also have caps; they are bounded coplanar interiors, with no gaps.
    for i in 0..4 {
        let p = points[i];
        let q = points[(i + 1) % 4];
        b.flat_quad([
            [p[0], p[1], -depth * 0.5],
            [q[0], q[1], -depth * 0.5],
            [q[0], q[1], depth * 0.5],
            [p[0], p[1], depth * 0.5],
        ]);
    }
}
fn check(c: &dyn Fn() -> bool) -> Result<(), ParametricError> {
    if c() {
        Err(ParametricError::Cancelled)
    } else {
        Ok(())
    }
}
fn normalized(n: [f64; 3]) -> [f32; 3] {
    let l = n.iter().map(|v| v * v).sum::<f64>().sqrt();
    n.map(|v| (v / l) as f32)
}
struct Builder {
    g: DecodedPrimitive,
}
impl Builder {
    fn new() -> Self {
        Self {
            g: DecodedPrimitive {
                positions: vec![],
                normals: Some(vec![]),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![],
            },
        }
    }
    fn triangle(&mut self, p: [[f64; 3]; 3], n: [[f64; 3]; 3]) {
        let first = self.g.positions.len() as u32;
        self.g.positions.extend(p.map(|v| v.map(|x| x as f32)));
        self.g.normals.as_mut().unwrap().extend(n.map(normalized));
        self.g.indices.extend([first, first + 1, first + 2]);
    }
    fn quad(&mut self, p: [[f64; 3]; 4], n: [[f64; 3]; 4]) {
        self.triangle([p[0], p[1], p[2]], [n[0], n[1], n[2]]);
        self.triangle([p[0], p[2], p[3]], [n[0], n[2], n[3]]);
    }
    fn flat_quad(&mut self, p: [[f64; 3]; 4]) {
        let a = std::array::from_fn::<_, 3, _>(|i| p[1][i] - p[0][i]);
        let c = std::array::from_fn::<_, 3, _>(|i| p[2][i] - p[0][i]);
        let n = [
            a[1] * c[2] - a[2] * c[1],
            a[2] * c[0] - a[0] * c[2],
            a[0] * c[1] - a[1] * c[0],
        ];
        self.quad(p, [n; 4]);
    }
    fn finish(self) -> DecodedPrimitive {
        self.g
    }
}
