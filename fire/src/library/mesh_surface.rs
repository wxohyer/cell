use anyhow::{Result, ensure};

use super::{Point, normal, triangles};

#[derive(Clone, Copy, Debug)]
pub struct MeshSurfaceSample {
    pub position: Point,
    pub weight: f64,
}

/// 按三角形面积分配样本，固定种子生成可重复的局部坐标。
#[derive(Clone)]
pub struct MeshSurface {
    pub samples: Vec<MeshSurfaceSample>,
    pub surface_area: f64,
}

impl MeshSurface {
    pub fn new(
        positions: &[Point],
        indices: Option<&[u32]>,
        cell_size: f64,
        seed: u32,
    ) -> Result<Self> {
        ensure!(
            cell_size.is_finite() && cell_size > 0.0,
            "体素边长必须有限且为正"
        );
        let mut surface_area = 0.0;
        let mut faces = Vec::new();
        for triangle in triangles(positions, indices)? {
            let vector = normal(triangle);
            let length = vector
                .into_iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            ensure!(length.is_finite(), "三角形面积超出数值范围");
            if length * 0.5 > 1e-12 {
                surface_area += length * 0.5;
                faces.push((surface_area, triangle, vector.map(|value| value / length)));
            }
        }
        ensure!(
            surface_area.is_finite() && surface_area > 0.0,
            "网格必须具有有限的非零面积"
        );
        let count = (8.0 * (surface_area / cell_size.powi(2)))
            .ceil()
            .clamp(256.0, 8192.0) as usize;
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(state) / 4_294_967_296.0
        };
        let mut face = 0;
        let weight = 1.0 / count as f64;
        let samples = (0..count)
            .map(|index| {
                let target = (index as f64 + 0.5) * weight * surface_area;
                while faces[face].0 < target {
                    face += 1;
                }
                let (_, [a, b, c], unit_normal) = faces[face];
                let root = next().sqrt();
                let along = next();
                let position = std::array::from_fn(|axis| {
                    a[axis] * (1.0 - root)
                        + b[axis] * root * (1.0 - along)
                        + c[axis] * root * along
                        + unit_normal[axis] * (cell_size * 0.75)
                });
                MeshSurfaceSample { position, weight }
            })
            .collect();
        Ok(Self {
            samples,
            surface_area,
        })
    }
}
