use std::collections::HashMap;

use anyhow::{Result, ensure};

use super::{Point, Triangle, normal, triangles};

#[derive(Clone, Copy, PartialEq)]
struct Grid {
    transform: [[f64; 4]; 4],
    domain: Point,
    resolution: [usize; 3],
}

/// 刚性闭合网格的碰撞体。缓存保留最近一次体素化的结果。
#[derive(Clone)]
pub struct MeshCollider {
    faces: Vec<Triangle>,
    cached: Option<(Grid, Vec<u32>)>,
}

impl MeshCollider {
    pub fn new(positions: &[Point], indices: Option<&[u32]>) -> Result<Self> {
        let faces: Vec<_> = triangles(positions, indices)?
            .into_iter()
            .filter(|triangle| normal(*triangle) != [0.0; 3])
            .collect();
        let mut edges = HashMap::new();
        for triangle in &faces {
            let ids = triangle
                .map(|point| point.map(|value| if value == 0.0 { 0 } else { value.to_bits() }));
            for i in 0..3 {
                let (a, b) = (ids[i], ids[(i + 1) % 3]);
                let (key, sign) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
                let (count, winding) = edges.entry(key).or_insert((0_u32, 0_i32));
                *count += 1;
                *winding += sign;
            }
        }
        ensure!(
            !faces.is_empty() && edges.values().all(|edge| *edge == (2, 0)),
            "碰撞网格必须闭合且三角形朝向一致"
        );
        Ok(Self {
            faces,
            cached: None,
        })
    }

    /// 变换矩阵按列存储，体素结果按 X、Y、Z 顺序线性排列。
    pub fn voxelize(
        &mut self,
        transform: [[f64; 4]; 4],
        domain: Point,
        resolution: [usize; 3],
    ) -> Result<&[u32]> {
        let grid = Grid {
            transform,
            domain,
            resolution,
        };
        if self
            .cached
            .as_ref()
            .is_none_or(|(previous, _)| *previous != grid)
        {
            self.cached = Some((grid, self.rasterize(grid)?));
        }
        Ok(&self.cached.as_ref().expect("已生成体素").1)
    }

    fn rasterize(&self, grid: Grid) -> Result<Vec<u32>> {
        let [nx, ny, nz] = grid.resolution;
        let slots = nx
            .checked_mul(ny)
            .and_then(|size| size.checked_mul(nz))
            .filter(|size| *size > 0 && *size <= 16_777_216)
            .ok_or_else(|| anyhow::anyhow!("碰撞体素网格超出容量"))?;
        ensure!(
            grid.domain
                .iter()
                .all(|value| value.is_finite() && *value > 0.0),
            "网格尺寸无效"
        );
        ensure!(
            grid.transform
                .iter()
                .flatten()
                .all(|value| value.is_finite()),
            "变换矩阵无效"
        );
        let cell: Point = std::array::from_fn(|i| grid.domain[i] / grid.resolution[i] as f64);
        let mut columns = vec![Vec::<(f64, i32)>::new(); nx * ny];
        let edge =
            |a: Point, b: Point, x: f64, y: f64| (a[0] - x) * (b[1] - y) - (a[1] - y) * (b[0] - x);
        for triangle in &self.faces {
            let [a, mut b, mut c] = triangle.map(|[x, y, z]| {
                let world: [f64; 4] = std::array::from_fn(|row| {
                    grid.transform[0][row] * x
                        + grid.transform[1][row] * y
                        + grid.transform[2][row] * z
                        + grid.transform[3][row]
                });
                [
                    (world[0] / world[3] + grid.domain[0] / 2.0) / cell[0],
                    world[1] / world[3] / cell[1],
                    (world[2] / world[3] + grid.domain[2] / 2.0) / cell[2],
                ]
            });
            ensure!(
                [a, b, c].iter().flatten().all(|value| value.is_finite()),
                "变换后的顶点必须有限"
            );
            let mut area = edge(a, b, c[0], c[1]);
            ensure!(area.is_finite(), "投影三角形面积超出数值范围");
            if area == 0.0 {
                continue;
            }
            let sign = if area > 0.0 { 1 } else { -1 };
            if sign < 0 {
                std::mem::swap(&mut b, &mut c);
                area = -area;
            }
            // 半开边界避免共边三角形重复记录同一个交点。
            let bounds = |axis: usize, limit: usize| {
                let low = (a[axis].min(b[axis]).min(c[axis]) - 0.5).ceil();
                let end = (a[axis].max(b[axis]).max(c[axis]) - 0.5).floor() + 1.0;
                (low.max(0.0) as usize)..(end.clamp(0.0, limit as f64) as usize)
            };
            let pairs = [(b, c), (c, a), (a, b)];
            for y in bounds(1, ny) {
                for x in bounds(0, nx) {
                    let weights = pairs.map(|(u, v)| edge(u, v, x as f64 + 0.5, y as f64 + 0.5));
                    if weights.into_iter().zip(pairs).any(|(value, (u, v))| {
                        value < 0.0
                            || (value == 0.0 && !(v[1] > u[1] || (v[1] == u[1] && v[0] < u[0])))
                    }) {
                        continue;
                    }
                    let z = (weights[0] * a[2] + weights[1] * b[2] + weights[2] * c[2]) / area;
                    ensure!(z.is_finite(), "体素射线交点必须有限");
                    columns[y * nx + x].push((z, sign));
                }
            }
        }
        let mut mask = vec![0; slots];
        for (column, crossings) in columns.iter_mut().enumerate() {
            crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let mut crossings = crossings.iter().peekable();
            let mut winding = 0_i64;
            for z in 0..nz {
                while let Some(&&(depth, sign)) = crossings.peek() {
                    if depth > z as f64 + 0.5 {
                        break;
                    }
                    winding += i64::from(sign);
                    crossings.next();
                }
                mask[z * nx * ny + column] = u32::from(winding != 0);
            }
        }
        Ok(mask)
    }
}
