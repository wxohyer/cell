//! 字形发射器的默认几何。

type Point = [f64; 3];

// FIRE 使用独立的无字体字形笔划，舞台使用相同的世界空间边界。
const LETTERS: [[&str; 5]; 4] = [
    ["111", "100", "110", "100", "100"],
    ["111", "010", "010", "010", "111"],
    ["110", "101", "110", "101", "101"],
    ["111", "100", "110", "100", "111"],
];

pub fn default_emitter_mesh() -> cell_fire::library::handles::EmitterMesh {
    cell_fire::library::handles::EmitterMesh {
        triangles: triangles(),
        collides: false,
    }
}

fn triangles() -> Vec<Point> {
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
                        .map(move |point| std::array::from_fn(|axis| point[axis] + center[axis]))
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
