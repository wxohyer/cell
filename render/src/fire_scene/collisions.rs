//! View-local rigid bodies for an accepted scene projection. The two clocks meet only
//! in Layer::presented. No camera, author handles or writable document crosses here.
use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Context, Result, ensure};
use cell_3d::{
    asset::DecodedPrimitive,
    projection::{DrawIdentity, GeometrySourceKey},
};
use cell_fire::library::{
    fire_simulation::{FIXED_DT, SceneBoundary},
    handles::{AnalyticCollider, Collider, ColliderFrame, RigidTransform},
    options::SimulationGrid,
};
use math::core::Affine3d;

pub const MAX_SCENE_BODIES: usize = 32;
pub const MAX_COLLISION_TRIANGLES: usize = 8192;
const MAX_CELLS: usize = 524_288;
const MAX_RASTER_VISITS: usize = 1_048_576;

#[derive(Copy, Clone, PartialEq)]
pub enum SceneShape {
    Sphere(f64),
    Box([f64; 3]),
    Mesh,
}

/// Geometry is shared with the verified snapshot. A non-uniformly scaled sphere
/// or sheared analytic box can fall back to its real closed triangles.
pub struct SceneBody {
    pub id: DrawIdentity,
    pub geometry: GeometrySourceKey,
    pub shape: SceneShape,
    pub world: Affine3d,
    pub mesh: Option<Arc<DecodedPrimitive>>,
}

#[derive(Default)]
pub struct SceneBodies {
    pub bodies: Vec<SceneBody>,
    pub skipped: usize,
}

struct CachedBody {
    geometry: GeometrySourceKey,
    shape: SceneShape,
    local: Affine3d,
    mesh_available: bool,
    // Never cache velocities. When a body stops, its boundary flux must vanish.
    boundary: Result<SceneBoundary, String>,
}

#[derive(Default)]
pub(super) struct CollisionHistory {
    previous: BTreeMap<DrawIdentity, CachedBody>,
    warning: Option<String>,
}

#[derive(Default)]
struct MeshBudget {
    cells: usize,
    visits: usize,
    retry: bool,
}

type Point = [f64; 3];
type Velocity = [f32; 3];

fn length([x, y, z]: Point) -> f64 {
    x.hypot(y).hypot(z)
}

fn rigid(matrix: Affine3d) -> Result<RigidTransform> {
    let mut cols = matrix.columns().map(|[x, y, z]| [x, y, z, 0.]);
    cols[3][3] = 1.;
    RigidTransform::new(cols)
}

/// Take one equally spaced rigid step. Reject changes of scale/shear, teleports,
/// large seeks and ambiguous half turns. The relative rotation is in solver space.
fn next_pose(
    previous: Affine3d,
    goal: Affine3d,
    remaining: u32,
    pitch: f64,
) -> Option<(Affine3d, Velocity, Velocity)> {
    if !(1..=3).contains(&remaining) || previous == goal {
        return None;
    }
    let n = f64::from(remaining);
    let from = previous.columns()[3];
    let to = goal.columns()[3];
    let shift: Point = std::array::from_fn(|i| (to[i] - from[i]) / n);
    if length(shift) > 2. * pitch {
        return None;
    }
    let [x, y, z, _] = (goal * previous.try_inverse()?).columns();
    rigid(Affine3d::from_columns([x, y, z, [0.; 3]])).ok()?;
    let cosine = (x[0] + y[1] + z[2] - 1.) * 0.5;
    if cosine < -1e-8 {
        return None;
    }
    let skew = [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
    let norm = length(skew);
    let axis = skew.map(|v| v / norm.max(1e-12));
    let angle = (0.5 * norm).atan2(cosine) / n;
    let pose = if remaining == 1 {
        goal
    } else {
        let (s, c) = (0.5 * angle).sin_cos();
        let rotation = Affine3d::from_scale_rotation_translation(
            [1.; 3],
            [axis[0] * s, axis[1] * s, axis[2] * s, c],
            [0.; 3],
        );
        let mut cols = (rotation * previous).columns();
        cols[3] = std::array::from_fn(|i| from[i] + shift[i]);
        Affine3d::from_columns(cols)
    };
    Some((
        pose,
        shift.map(|v| (v / FIXED_DT) as f32),
        axis.map(|v| (v * angle / FIXED_DT) as f32),
    ))
}

fn analytic(
    shape: SceneShape,
    local: Affine3d,
    pitch: f64,
) -> Option<(AnalyticCollider, RigidTransform)> {
    let [x, y, z, t] = local.columns();
    let scale = [x, y, z].map(length);
    let mut columns = [x, y, z, t];
    for i in 0..3 {
        columns[i] = columns[i].map(|v| v / scale[i]);
    }
    // Both primitives are symmetric about Z. Absorb reflection before the rigid check.
    if local.determinant() < 0. {
        columns[2] = columns[2].map(|v| -v);
    }
    let pose = rigid(Affine3d::from_columns(columns)).ok()?;
    let shape = match shape {
        SceneShape::Sphere(radius) if scale.iter().all(|v| (v / scale[0] - 1.).abs() < 1e-6) => {
            AnalyticCollider::Sphere {
                radius: (radius * scale[0]) as f32,
            }
        }
        SceneShape::Box(size) => AnalyticCollider::Box {
            // One velocity cell plus a margin avoids zero samples on a lattice plane.
            size: std::array::from_fn(|i| (size[i] * scale[i]).max(1.01 * pitch) as f32),
        },
        _ => return None,
    };
    Some((shape, pose))
}

fn mesh_collider(
    mesh: &DecodedPrimitive,
    local: Affine3d,
    voxel_size: f32,
    budget: &mut MeshBudget,
) -> Result<Collider> {
    ensure!(
        mesh.indices.len() <= MAX_COLLISION_TRIANGLES * 3
            && mesh.positions.len() <= MAX_COLLISION_TRIANGLES * 3,
        "刚体网格超过三角形或顶点预算"
    );
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let cell = f64::from(voxel_size);
    let positions: Vec<_> = mesh
        .positions
        .iter()
        .map(|v| {
            let p = local.transform_vector(v.map(f64::from));
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
            p
        })
        .collect();
    // Include the extra cells used by Collider::frame. Bound both the occupancy
    // volume and the XY traversal of the winding scan (including projected slivers).
    let cells = (0..3)
        .try_fold(1usize, |count, i| {
            count.checked_mul(((hi[i] - lo[i]) / cell + 4.).ceil() as usize)
        })
        .context("刚体体素范围溢出")?;
    ensure!(cells <= MAX_CELLS, "刚体碰撞体素超过预算");
    if budget.cells + cells > 4 * MAX_CELLS {
        budget.retry = true;
        anyhow::bail!("本步体素化预算耗尽");
    }
    let mut visits = 0usize;
    for triangle in mesh.indices.chunks_exact(3) {
        let mut xy = [f64::INFINITY; 2];
        let mut end = [f64::NEG_INFINITY; 2];
        for &i in triangle {
            let point = positions.get(i as usize).context("刚体索引越界")?;
            for axis in 0..2 {
                xy[axis] = xy[axis].min(point[axis]);
                end[axis] = end[axis].max(point[axis]);
            }
        }
        visits += ((end[0] - xy[0]) / cell + 1.).ceil() as usize
            * ((end[1] - xy[1]) / cell + 1.).ceil() as usize;
        ensure!(visits <= MAX_RASTER_VISITS, "刚体网格扫描超过预算");
        if budget.visits + visits > 4 * MAX_RASTER_VISITS {
            budget.retry = true;
            anyhow::bail!("本步网格扫描预算耗尽");
        }
    }
    budget.cells += cells;
    budget.visits += visits;
    let translation =
        Affine3d::from_scale_rotation_translation([1.; 3], [0., 0., 0., 1.], local.columns()[3]);
    Collider::mesh(&positions, Some(&mesh.indices), rigid(translation)?)
}

fn boundary(
    body: &SceneBody,
    local: Affine3d,
    grid: SimulationGrid,
    budget: &mut MeshBudget,
) -> Result<SceneBoundary> {
    ensure!(
        local.is_finite() && local.try_inverse().is_some(),
        "刚体变换不可逆"
    );
    let pitch = f64::from(grid.voxel_size) * (grid.velocity_divisor as u32) as f64;
    let mut collider = if let Some((shape, pose)) = analytic(body.shape, local, pitch) {
        Collider::analytic(shape, pose)?
    } else {
        mesh_collider(
            body.mesh.as_deref().context("缺少闭合刚体网格")?,
            local,
            grid.voxel_size,
            budget,
        )?
    };
    let out = SceneBoundary::new(&mut collider, grid.voxel_size)?;
    if let ColliderFrame::Mesh {
        occupancy_words, ..
    } = out.shape()
    {
        ensure!(
            occupancy_words.iter().any(|v| *v != 0),
            "刚体过薄，没有覆盖体素中心"
        );
    }
    Ok(out)
}

impl CollisionHistory {
    pub(super) fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub(super) fn step(
        &mut self,
        bodies: &SceneBodies,
        anchor: [[f64; 4]; 4],
        grid: SimulationGrid,
        remaining: u32,
    ) -> Vec<SceneBoundary> {
        let anchor = Affine3d::from_columns(anchor.map(|[x, y, z, _]| [x, y, z]));
        let Some(inverse) = anchor.try_inverse() else {
            self.previous.clear();
            return Vec::new();
        };
        let pitch = f64::from(grid.voxel_size) * (grid.velocity_divisor as u32) as f64;
        let mut budget = MeshBudget::default();
        let mut next = BTreeMap::new();
        let mut output = Vec::new();
        let mut skipped = bodies.skipped;
        let mut reused = 0;
        let mut reason = "资源未就绪、骨骼变形或数量超限";
        let mut last_error = None;
        for body in bodies.bodies.iter().take(MAX_SCENE_BODIES) {
            budget.retry = false;
            let goal = inverse * body.world;
            let prior = self.previous.remove(&body.id).filter(|p| {
                p.geometry == body.geometry
                    && p.shape == body.shape
                    && p.mesh_available == body.mesh.is_some()
            });
            let (local, linear, angular) = prior
                .as_ref()
                .and_then(|p| p.boundary.is_ok().then_some(p.local))
                .and_then(|prev| next_pose(prev, goal, remaining, pitch))
                .unwrap_or((goal, [0.; 3], [0.; 3]));
            let cached = if let Some(previous) = prior.filter(|p| p.local == local) {
                reused += 1;
                previous
            } else {
                CachedBody {
                    geometry: body.geometry.clone(),
                    shape: body.shape,
                    mesh_available: body.mesh.is_some(),
                    local,
                    boundary: boundary(body, local, grid, &mut budget).map_err(|e| e.to_string()),
                }
            };
            match &cached.boundary {
                Ok(shape) => {
                    if let Ok(moving) = shape.clone().with_velocity(linear, angular) {
                        output.push(moving);
                    }
                }
                Err(e) => {
                    skipped += 1;
                    last_error = Some(e.clone());
                }
            }
            if !budget.retry {
                next.insert(body.id.clone(), cached);
            }
        }
        log::debug!(target: "cell_fire_collision",
            "bodies={} reused={reused} skipped={skipped} cells={} visits={} remaining={remaining}",
            output.len(), budget.cells, budget.visits);
        self.previous = next;
        if let Some(message) = &last_error {
            reason = message;
        }
        let warning = (skipped > 0).then(|| format!("跳过 {skipped} 个场景烟火碰撞体，{reason}"));
        if warning != self.warning {
            if let Some(message) = &warning {
                log::warn!(target: "cell_fire_collision", "{message}");
            }
            self.warning = warning;
        }
        output
    }
}

#[cfg(test)]
#[path = "collision_tests.rs"]
mod tests;
