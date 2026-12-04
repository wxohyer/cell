//! 将编辑器的发射形状转换为与导入网格共用的三角形表面采样输入。

use std::f64::consts::TAU;

use super::{Point, handles::EmitterShape};

pub(super) fn triangles(shape: EmitterShape, size: [f32; 3], radius: f32) -> Vec<Point> {
    match shape {
        EmitterShape::Sphere => unreachable!("球体使用解析发射"),
        EmitterShape::Box => box_triangles(size.map(|side| f64::from(side) * 0.5)),
        EmitterShape::Disk => disk_triangles(f64::from(radius)),
        EmitterShape::Torus => torus_triangles(f64::from(radius)),
        EmitterShape::Letters => letter_triangles(size.map(f64::from)),
    }
}

// FIRE 使用独立的无字体字形笔划，舞台使用相同的世界空间边界。
const LETTERS: [[&str; 5]; 4] = [
    ["111", "100", "110", "100", "100"],
    ["111", "010", "010", "010", "111"],
    ["110", "101", "110", "101", "101"],
    ["111", "100", "110", "100", "111"],
];

fn letter_triangles(size: Point) -> Vec<Point> {
    LETTERS
        .iter()
        .flatten()
        .enumerate()
        .flat_map(|(line, pixels)| {
            pixels
                .bytes()
                .enumerate()
                .filter(|(_, pixel)| *pixel == b'1')
                .flat_map(move |(column, _)| {
                    let x = (4 * (line / 5) + column) as f64;
                    let y = (4 - line % 5) as f64;
                    let center = [(x - 7.0) * 0.255, (y + 0.51) * 0.255, 0.0];
                    box_triangles([0.128, 0.128, 0.13])
                        .into_iter()
                        .map(move |point| {
                            std::array::from_fn(|axis| (point[axis] + center[axis]) * size[axis])
                        })
                })
        })
        .collect()
}

fn box_triangles(half: Point) -> Vec<Point> {
    let mut result = Vec::with_capacity(36);
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        for sign in [-1.0, 1.0] {
            let vertex = |a: f64, b: f64| {
                let mut point = [0.0; 3];
                point[axis] = sign * half[axis];
                point[u] = a * half[u];
                point[v] = b * half[v];
                point
            };
            let [a, b, c, d] = [
                vertex(-1.0, -1.0),
                vertex(sign, -sign),
                vertex(1.0, 1.0),
                vertex(-sign, sign),
            ];
            result.extend([a, b, c, a, c, d]);
        }
    }
    result
}

const SEGMENTS: u32 = 40;

fn disk_triangles(radius: f64) -> Vec<Point> {
    let vertex = |index: u32| {
        let (sin, cos) = (TAU * f64::from(index) / f64::from(SEGMENTS)).sin_cos();
        [radius * cos, 0.0, -radius * sin]
    };
    (0..SEGMENTS)
        .flat_map(|index| [[0.0; 3], vertex(index), vertex(index + 1)])
        .collect()
}

fn torus_triangles(radius: f64) -> Vec<Point> {
    const TUBE_SEGMENTS: u32 = 12;
    let tube = radius * 0.4;
    let vertex = |ring: u32, section: u32| {
        let (ring_sin, ring_cos) = (TAU * f64::from(ring) / f64::from(SEGMENTS)).sin_cos();
        let (tube_sin, tube_cos) = (TAU * f64::from(section) / f64::from(TUBE_SEGMENTS)).sin_cos();
        let distance = radius + tube * tube_cos;
        [distance * ring_cos, tube * tube_sin, -distance * ring_sin]
    };
    let mut result = Vec::with_capacity((6 * SEGMENTS * TUBE_SEGMENTS) as usize);
    for ring in 0..SEGMENTS {
        for section in 0..TUBE_SEGMENTS {
            let a = vertex(ring, section);
            let b = vertex(ring + 1, section);
            let c = vertex(ring + 1, section + 1);
            let d = vertex(ring, section + 1);
            result.extend([a, b, c, a, c, d]);
        }
    }
    result
}
