//! Native CPU face picking. Visibility is separate from vertex mobility.
use cloth_lab::sim::{CapsulePose, FLOOR_Y, Preset, SPHERE_CENTER, SPHERE_RADIUS, Simulation};
use glam::Vec3;

const DEPTH_EPS: f32 = 1e-5;

pub(super) fn closest_vertex(sim: &Simulation, origin: Vec3, dir: Vec3) -> Option<(usize, Vec3)> {
    pick_visible(
        &sim.positions,
        &sim.triangles,
        |vertex| sim.is_pinned(vertex),
        |origin, dir| occluder_depth(sim, origin, dir),
        origin,
        dir,
    )
}

fn pick_visible(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    pinned: impl Fn(usize) -> bool,
    blocker_depth: impl Fn(Vec3, Vec3) -> f32,
    origin: Vec3,
    dir: Vec3,
) -> Option<(usize, Vec3)> {
    let dir = dir.normalize_or_zero();
    if !origin.is_finite() || dir == Vec3::ZERO {
        return None;
    }

    // The first face owns the click even if all of its corners are pinned.
    // In particular, do not search for a movable vertex on the layer behind it.
    let mut depth = blocker_depth(origin, dir);
    let mut face = None;
    for &tri in triangles {
        let ids = tri.map(|id| id as usize);
        let [a, b, c] = ids.map(|id| positions[id]);
        if let Some(t) = ray_triangle(origin, dir, a, b, c)
            && t < depth
        {
            depth = t;
            face = Some(ids);
        }
    }
    let hit = origin + dir * depth;
    let mut ids = face?;
    ids.sort_unstable_by(|&a, &b| {
        positions[a]
            .distance_squared(hit)
            .total_cmp(&positions[b].distance_squared(hit))
            .then(a.cmp(&b))
    });

    // A corner of the visible triangle can itself lie behind an overlapping
    // fold. Check its own perspective ray, not its distance on the cursor ray.
    for vertex in ids.into_iter().filter(|&id| !pinned(id)) {
        let to_corner = positions[vertex] - origin;
        let corner_dist = to_corner.length();
        if !corner_dist.is_finite() || corner_dist <= DEPTH_EPS {
            continue;
        }
        let corner_dir = to_corner / corner_dist;
        let cutoff = corner_dist - DEPTH_EPS;
        if blocker_depth(origin, corner_dir) < cutoff {
            continue;
        }
        if !triangles.iter().any(|&tri| {
            if tri.contains(&(vertex as u32)) {
                // A triangle incident to this corner cannot strictly occlude it.
                return false;
            }
            let [a, b, c] = tri.map(|id| positions[id as usize]);
            ray_triangle(origin, corner_dir, a, b, c).is_some_and(|t| t < cutoff)
        }) {
            return Some((vertex, hit));
        }
    }
    None
}

fn occluder_depth(sim: &Simulation, origin: Vec3, dir: Vec3) -> f32 {
    let mut nearest = if sim.preset() == Preset::Drape {
        ray_sphere(origin - SPHERE_CENTER, dir, SPHERE_RADIUS).unwrap_or(f32::INFINITY)
    } else {
        f32::INFINITY
    };
    // The capsule is drawn even if collision is disabled.
    if let Some(t) = sim
        .capsule_pose()
        .and_then(|pose| ray_capsule(origin, dir, pose))
    {
        nearest = nearest.min(t);
    }
    if dir.y.abs() > 1e-5 {
        let t = (FLOOR_Y - origin.y) / dir.y;
        if t > DEPTH_EPS {
            let p = origin + t * dir;
            if p.x.abs().max(p.z.abs()) <= 40.0 {
                nearest = nearest.min(t);
            }
        }
    }
    if let Some(y) = sim.jelly_platen_y() {
        use cloth_lab::sim::{JELLY_PLATEN_HALF_EXTENT as W, JELLY_PLATEN_THICKNESS as H};
        if let Some(t) = ray_aabb(origin, dir, Vec3::new(-W, y, -W), Vec3::new(W, y + H, W)) {
            nearest = nearest.min(t);
        }
    }
    nearest
}

fn ray_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    for axis in 0..3 {
        if dir[axis].abs() < 1e-8 {
            if !(min[axis]..=max[axis]).contains(&origin[axis]) {
                return None;
            }
        } else {
            let a = (min[axis] - origin[axis]) / dir[axis];
            let b = (max[axis] - origin[axis]) / dir[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    if far < near || far <= DEPTH_EPS {
        None
    } else {
        Some(if near > DEPTH_EPS { near } else { far })
    }
}

#[test]
fn press_box_depth_hits_panel_but_misses_parallel_ray_outside() {
    let min = Vec3::new(-1.0, 1.0, -1.0);
    let max = Vec3::new(1.0, 1.1, 1.0);
    assert!((ray_aabb(Vec3::Y * 3.0, -Vec3::Y, min, max).unwrap() - 1.9).abs() < 1e-6);
    assert!(ray_aabb(Vec3::new(1.1, 3.0, 0.0), -Vec3::Y, min, max).is_none());
}

fn ray_sphere(offset: Vec3, dir: Vec3, radius: f32) -> Option<f32> {
    let b = offset.dot(dir);
    let q = b * b - offset.length_squared() + radius * radius;
    if q < 0.0 {
        return None;
    }
    let root = q.sqrt();
    [-b - root, -b + root].into_iter().find(|&t| t > DEPTH_EPS)
}

fn ray_capsule(origin: Vec3, dir: Vec3, pose: CapsulePose) -> Option<f32> {
    let o = origin - pose.center;
    let r2 = pose.radius * pose.radius;
    let a = dir.x * dir.x + dir.z * dir.z;
    let b = o.x * dir.x + o.z * dir.z;
    let c = o.x * o.x + o.z * o.z - r2;
    let disc = b * b - a * c;
    let mut nearest = f32::INFINITY;
    if a > 1e-10 && disc >= 0.0 {
        let root = disc.sqrt();
        for t in [(-b - root) / a, (-b + root) / a] {
            if t > DEPTH_EPS && (o.y + t * dir.y).abs() <= pose.half_segment {
                nearest = nearest.min(t);
            }
        }
    }
    for y in [-pose.half_segment, pose.half_segment] {
        let cap = o - Vec3::Y * y;
        let b = cap.dot(dir);
        let q = b * b - cap.length_squared() + r2;
        if q >= 0.0 {
            let root = q.sqrt();
            for t in [-b - root, -b + root] {
                if t > DEPTH_EPS && (o.y + t * dir.y - y) * y >= 0.0 {
                    nearest = nearest.min(t);
                }
            }
        }
    }
    nearest.is_finite().then_some(nearest)
}

fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    // Double precision and a dimensionless edge tolerance avoid losing thin
    // triangles or seams to tiny determinants without expanding the silhouette.
    let a = a.as_dvec3();
    let ab = b.as_dvec3() - a;
    let ac = c.as_dvec3() - a;
    let dir = dir.as_dvec3();
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() <= (ab.length() * ac.length() * 1e-12).max(1e-30) {
        return None;
    }
    let q = origin.as_dvec3() - a;
    let u = q.dot(p) / det;
    let r = q.cross(ab);
    let v = dir.dot(r) / det;
    let t = (ac.dot(r) / det) as f32;
    const EDGE_EPS: f64 = 1e-10;
    (t.is_finite() && t > DEPTH_EPS && u >= -EDGE_EPS && v >= -EDGE_EPS && u + v <= 1.0 + EDGE_EPS)
        .then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    const NO_BLOCKER: fn(Vec3, Vec3) -> f32 = |_, _| f32::INFINITY;

    #[test]
    fn ray_capsule_checks_visible_cylinder_and_cap() {
        let p = CapsulePose {
            center: Vec3::ZERO,
            radius: 0.5,
            half_segment: 1.0,
        };
        assert_eq!(ray_capsule(Vec3::Z * 2.0, Vec3::NEG_Z, p), Some(1.5));
        assert_eq!(ray_capsule(Vec3::Y * 3.0, Vec3::NEG_Y, p), Some(1.5));
        assert_eq!(ray_capsule(Vec3::new(0.6, 0.0, 3.0), Vec3::NEG_Z, p), None);
    }

    #[test]
    fn ray_picks_either_face_but_rejects_misses_and_behind() {
        let [a, b, c] = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let p = Vec3::new(0.2, 0.25, 1.0);
        assert_eq!(ray_triangle(p, Vec3::NEG_Z, a, b, c), Some(1.0));
        assert_eq!(ray_triangle(p, Vec3::NEG_Z, a, c, b), Some(1.0));
        assert_eq!(ray_triangle(Vec3::Z, Vec3::NEG_Z, a, b, c), Some(1.0));
        assert!(ray_triangle(p, Vec3::Z, a, b, c).is_none());
        assert!(ray_triangle(p + Vec3::X, Vec3::NEG_Z, a, b, c).is_none());
    }

    #[test]
    fn thin_near_layer_owns_click_even_if_every_corner_is_pinned() {
        let back = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let front = back.map(|p| p + Vec3::Z * 0.0003);
        let points = [back, front].concat();
        let faces = [[0, 1, 2], [3, 5, 4]];
        let from = Vec3::new(0.2, 0.2, 2.0);
        let pick = |pinned| pick_visible(&points, &faces, pinned, NO_BLOCKER, from, Vec3::NEG_Z);
        assert_eq!(pick((|_| false) as fn(usize) -> bool).unwrap().0, 3);
        assert_eq!(pick((|i| i == 3) as fn(usize) -> bool).unwrap().0, 4);
        assert_eq!(pick((|i| i >= 3) as fn(usize) -> bool), None);
    }

    #[test]
    fn visible_face_does_not_grab_one_of_its_occluded_corners() {
        let points = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Y,
            Vec3::new(-0.02, -0.02, 0.4),
            Vec3::new(0.10, -0.02, 0.4),
            Vec3::new(-0.02, 0.10, 0.4),
        ];
        let faces = [[0, 1, 2], [3, 4, 5]];
        let from = Vec3::new(0.12, 0.11, 2.0);
        let hit = pick_visible(&points, &faces, |_| false, NO_BLOCKER, from, Vec3::NEG_Z);
        assert_eq!(hit.unwrap().0, 1);
        assert!(pick_visible(&points, &faces, |i| i != 0, NO_BLOCKER, from, Vec3::NEG_Z).is_none());
    }

    #[test]
    fn dead_space_and_blockers_never_pick_through() {
        let points = [Vec3::ZERO, Vec3::X * 1e-4, Vec3::Y * 2e-4];
        let faces = [[0, 1, 2]];
        let from = Vec3::new(1e-5, 1e-5, 2.0);
        assert!(pick_visible(&points, &faces, |_| false, NO_BLOCKER, from, Vec3::NEG_Z).is_some());
        assert!(pick_visible(&points, &faces, |_| false, |_, _| 1.0, from, Vec3::NEG_Z).is_none());
        assert!(
            pick_visible(
                &points,
                &faces,
                |_| false,
                NO_BLOCKER,
                from + 0.001 * Vec3::X,
                Vec3::NEG_Z,
            )
            .is_none()
        );
    }

    #[test]
    fn sewn_front_and_rear_are_selected_only_from_their_visible_side() {
        let sim = Simulation::with_fabric(Preset::Sewn, cloth_lab::sim::Fabric::Satin);
        let layer = cloth_lab::sim::SEWN_SIDE.pow(2);
        for (z, is_rear) in [(3.0, false), (-3.0, true)] {
            let (id, _) =
                closest_vertex(&sim, Vec3::new(0.73, 1.61, z), Vec3::Z * -z.signum()).unwrap();
            assert_eq!(id >= layer, is_rear);
            assert!(!sim.is_pinned(id));
        }
    }
}
