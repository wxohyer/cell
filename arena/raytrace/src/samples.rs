//! Procedural frozen fixtures; their material and light values are experiment inputs.
use crate::input::*;
use cell_3d::asset::DecodedPrimitive;
const SPHERE_SLICES: usize = 48;
const SPHERE_RINGS: usize = 24;
const SPHERE_VERTICES: usize = (SPHERE_SLICES + 1) * (SPHERE_RINGS + 1);
const SPHERE_INDICES: usize = (SPHERE_RINGS - 1) * SPHERE_SLICES * 6;

fn geometry() -> DecodedPrimitive {
    DecodedPrimitive {
        positions: vec![],
        normals: Some(vec![]),
        tangents: Some(vec![]),
        texcoords: vec![vec![]],
        colors: None,
        joints: None,
        weights: None,
        indices: vec![],
    }
}
fn quad(scene: &mut TraceScene, name: &str, p: [[f32; 3]; 4], material: usize) {
    let n = unit(cross(sub(p[1], p[0]), sub(p[2], p[0])));
    let t = unit(sub(p[1], p[0]));
    let mut g = geometry();
    g.positions = p.to_vec();
    g.normals = Some(vec![n; 4]);
    g.tangents = Some(vec![[t[0], t[1], t[2], 1.]; 4]);
    g.texcoords = vec![vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]]];
    g.indices = vec![0, 1, 2, 0, 2, 3];
    let mesh = scene.meshes.len();
    scene.meshes.push(TraceMesh {
        name: name.into(),
        geometry: g,
    });
    scene.instances.push(TraceInstance {
        mesh,
        material,
        world: IDENTITY,
    });
}
fn sphere_mesh() -> TraceMesh {
    let slices = SPHERE_SLICES as u32;
    let rings = SPHERE_RINGS as u32;
    let mut g = geometry();
    g.positions.reserve_exact(SPHERE_VERTICES);
    g.normals.as_mut().unwrap().reserve_exact(SPHERE_VERTICES);
    g.tangents.as_mut().unwrap().reserve_exact(SPHERE_VERTICES);
    g.texcoords[0].reserve_exact(SPHERE_VERTICES);
    g.indices.reserve_exact(SPHERE_INDICES);
    for y in 0..=rings {
        let theta = std::f32::consts::PI * y as f32 / rings as f32;
        for x in 0..=slices {
            let phi = std::f32::consts::TAU * x as f32 / slices as f32;
            let p = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            g.positions.push(p);
            g.normals.as_mut().unwrap().push(p);
            g.tangents
                .as_mut()
                .unwrap()
                .push([-phi.sin(), 0., phi.cos(), 1.]);
            g.texcoords[0].push([x as f32 / slices as f32, y as f32 / rings as f32]);
        }
    }
    for y in 0..rings {
        for x in 0..slices {
            let a = y * (slices + 1) + x;
            let b = a + slices + 1;
            if y > 0 {
                g.indices.extend([a, a + 1, b]);
            }
            if y + 1 < rings {
                g.indices.extend([a + 1, b + 1, b]);
            }
        }
    }
    TraceMesh {
        name: "UV sphere".into(),
        geometry: g,
    }
}
fn placed(mesh: usize, material: usize, p: [f64; 3], scale: f64) -> TraceInstance {
    let mut world = IDENTITY;
    for i in 0..3 {
        world[i][i] = scale;
        world[3][i] = p[i];
    }
    TraceInstance {
        mesh,
        material,
        world,
    }
}
pub(super) fn cornell_box() -> TraceScene {
    let mut s = TraceScene {
        name: "Cornell Box".into(),
        environment: TraceEnvironment {
            pixels: vec![[0.; 3]],
            ..Default::default()
        },
        default_camera: TraceCamera {
            position: [0., 1., 3.4],
            target: [0., 1., 0.],
            fov_y: 40.,
            ..Default::default()
        },
        ..Default::default()
    };
    s.meshes.reserve_exact(7);
    s.instances.reserve_exact(8);
    s.materials = vec![
        TraceMaterial {
            name: "Neutral walls".into(),
            base_color: [0.73, 0.73, 0.73, 1.],
            roughness: 0.8,
            ..Default::default()
        },
        TraceMaterial {
            name: "Red wall".into(),
            base_color: [0.65, 0.045, 0.025, 1.],
            roughness: 0.8,
            ..Default::default()
        },
        TraceMaterial {
            name: "Green wall".into(),
            base_color: [0.05, 0.45, 0.09, 1.],
            roughness: 0.8,
            ..Default::default()
        },
        TraceMaterial {
            name: "Ceiling emitter".into(),
            base_color: [1.; 4],
            emissive: [14., 12., 10.],
            ..Default::default()
        },
        TraceMaterial {
            name: "Brushed gold".into(),
            base_color: [0.95, 0.64, 0.22, 1.],
            metallic: 1.,
            roughness: 0.2,
            ..Default::default()
        },
        TraceMaterial {
            name: "Diffuse ceramic".into(),
            base_color: [0.78, 0.8, 0.86, 1.],
            roughness: 0.55,
            ..Default::default()
        },
    ];
    quad(
        &mut s,
        "floor",
        [[-1., 0., 1.], [1., 0., 1.], [1., 0., -1.], [-1., 0., -1.]],
        0,
    );
    quad(
        &mut s,
        "ceiling",
        [[-1., 2., -1.], [1., 2., -1.], [1., 2., 1.], [-1., 2., 1.]],
        0,
    );
    quad(
        &mut s,
        "back",
        [[-1., 0., -1.], [1., 0., -1.], [1., 2., -1.], [-1., 2., -1.]],
        0,
    );
    quad(
        &mut s,
        "left",
        [[-1., 0., -1.], [-1., 2., -1.], [-1., 2., 1.], [-1., 0., 1.]],
        1,
    );
    quad(
        &mut s,
        "right",
        [[1., 0., 1.], [1., 2., 1.], [1., 2., -1.], [1., 0., -1.]],
        2,
    );
    quad(
        &mut s,
        "emitter",
        [
            [-0.35, 1.985, -0.45],
            [0.35, 1.985, -0.45],
            [0.35, 1.985, 0.25],
            [-0.35, 1.985, 0.25],
        ],
        3,
    );
    let mesh = s.meshes.len();
    s.meshes.push(sphere_mesh());
    s.instances.push(placed(mesh, 4, [-0.43, 0.4, -0.22], 0.4));
    s.instances.push(placed(mesh, 5, [0.43, 0.33, 0.34], 0.33));
    s
}
pub(super) fn material_spheres() -> TraceScene {
    let mut s = TraceScene {
        name: "材质球 · Metallic / roughness".into(),
        default_camera: TraceCamera {
            position: [0., 2.4, 5.8],
            target: [0., 0.65, 0.],
            fov_y: 40.,
            ..Default::default()
        },
        ..Default::default()
    };
    s.meshes.reserve_exact(2);
    s.instances.reserve_exact(7);
    s.materials.reserve_exact(7);
    s.environment = studio_environment();
    s.materials.push(TraceMaterial {
        name: "Ground".into(),
        base_color: [0.18, 0.19, 0.22, 1.],
        roughness: 0.85,
        ..Default::default()
    });
    quad(
        &mut s,
        "ground",
        [[-6., 0., 6.], [6., 0., 6.], [6., 0., -6.], [-6., 0., -6.]],
        0,
    );
    let mesh = s.meshes.len();
    s.meshes.push(sphere_mesh());
    for row in 0..2 {
        for col in 0..3 {
            let material = s.materials.len();
            s.materials.push(TraceMaterial {
                name: format!("sphere Metal {row}, roughness {}", [0.08, 0.3, 0.65][col]),
                base_color: [0.8, 0.43, 0.15, 1.],
                metallic: row as f32,
                roughness: [0.08, 0.3, 0.65][col],
                ..Default::default()
            });
            s.instances.push(placed(
                mesh,
                material,
                [(col as f64 - 1.) * 1.15, 0.48, (row as f64 - 0.5) * 1.2],
                0.48,
            ));
        }
    }
    s
}
/// Fixed reviewed factories: one 48x24 sphere, at most six quads/eight instances,
/// seven materials and a 128x64 environment. Double layout also covers replaced
/// default fields and short formatting/quad temporaries during construction.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn managed_peak_upper() -> TraceResult<usize> {
    use crate::cpu_resources::{ARC_HEADER, add, multiply};
    use std::mem::size_of;
    let geometry = SPHERE_VERTICES * 48
        + SPHERE_INDICES * 4
        + size_of::<Vec<[f32; 2]>>()
        + 6 * (4 * 48 + 6 * 4 + size_of::<Vec<[f32; 2]>>());
    let slots = 7 * size_of::<TraceMesh>()
        + 8 * size_of::<TraceInstance>()
        + 7 * size_of::<TraceMaterial>();
    multiply(
        add(
            size_of::<TraceScene>() + ARC_HEADER + slots + 128 * 64 * 12 + 4096,
            geometry,
        )?,
        2,
    )
}
fn studio_environment() -> TraceEnvironment {
    let width = 128;
    let height = 64;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let theta = std::f32::consts::PI * (y as f32 + 0.5) / height as f32;
            let phi = std::f32::consts::TAU * (x as f32 + 0.5) / width as f32;
            let d = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            let mut c = [
                0.06 + 0.13 * d[1].max(0.),
                0.07 + 0.14 * d[1].max(0.),
                0.1 + 0.17 * d[1].max(0.),
            ];
            for (axis, radius, color) in [
                ([0.5, 0.65, 0.55], 0.94, [8., 7., 6.]),
                ([-0.7, 0.5, -0.5], 0.96, [3., 4., 6.]),
            ] {
                let axis = unit(axis);
                if (0..3).map(|i| d[i] * axis[i]).sum::<f32>() > radius {
                    for i in 0..3 {
                        c[i] += color[i];
                    }
                }
            }
            pixels.push(c);
        }
    }
    TraceEnvironment {
        width: width as u32,
        height: height as u32,
        pixels,
        intensity: 1.,
        rotation: 0.,
    }
}

// Fixture-local vector arithmetic preserves the reviewed sample geometry.
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(v: [f32; 3]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}
fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = len(v);
    v.map(|x| x / n)
}
