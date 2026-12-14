//! 烟火场景使用的几何数据和适配接口。

use anyhow::{Result, ensure};

mod emitter_geometry;
pub mod fire_simulation;
pub mod handles;

pub mod mesh_collider;
pub mod mesh_surface;
pub mod options;
pub mod scene_lights;
pub mod scene_volume_renderer;
pub mod smoke_shadow;

type Point = [f64; 3];
type Triangle = [Point; 3];

// 构造时复制刚性几何快照。修改源几何后，由调用方重新构造采样或碰撞对象。
fn triangles(positions: &[Point], indices: Option<&[u32]>) -> Result<Vec<Triangle>> {
    let count = indices.map_or(positions.len(), <[u32]>::len);
    ensure!(
        count > 0 && count.is_multiple_of(3),
        "网格必须包含完整三角形"
    );
    let mut result = Vec::with_capacity(count / 3);
    for offset in (0..count).step_by(3) {
        let mut triangle = [[0.0; 3]; 3];
        for (corner, point) in triangle.iter_mut().enumerate() {
            let vertex = indices.map_or(offset + corner, |ids| ids[offset + corner] as usize);
            *point = *positions
                .get(vertex)
                .ok_or_else(|| anyhow::anyhow!("三角形索引越界"))?;
            ensure!(
                point.iter().all(|value| value.is_finite()),
                "顶点坐标必须有限"
            );
        }
        result.push(triangle);
    }
    Ok(result)
}

fn normal([a, b, c]: Triangle) -> Point {
    let [x, y, z] = std::array::from_fn(|i| b[i] - a[i]);
    let [u, v, w] = std::array::from_fn(|i| c[i] - a[i]);
    [y * w - z * v, z * u - x * w, x * v - y * u]
}
