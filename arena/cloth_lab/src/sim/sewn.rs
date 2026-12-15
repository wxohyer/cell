//! Two separately meshed cloth layers, perimeter stitches, and one prescribed
//! translating capsule. Bounded fast vertex sweeps; no capsule dynamics,
//! cloth-triangle CCD or sewing-topology edits.

use super::{Contact, Preset, Simulation};
use glam::{DVec3, Vec3};

pub const SEWN_SIDE: usize = 15;
pub const SEWN_LAYER_NODES: usize = SEWN_SIDE * SEWN_SIDE;
pub const SEWN_HALF_WIDTH: f32 = 1.30;
pub const SEWN_RAIL_Y: f32 = 2.68;
pub const SEWN_SHEET_HEIGHT: f32 = 1.98;
pub const SEWN_STITCH_LENGTH: f32 = 0.038;
pub const SEWN_CAPSULE_RADIUS: f32 = 0.36;
pub const SEWN_CAPSULE_HALF_SEGMENT: f32 = 0.43;

// Contact thickness and obstacle projection margin are independent. The
// obstacle margin covers sample-mesh chord error at modest edge stretch.
// It does not make per-vertex contact a primitive-level collision guarantee.
const LAYER_THICKNESS: f32 = 0.023;
const CAPSULE_MARGIN: f32 = 0.026;
const CAPSULE_FRICTION: f32 = 0.44;
const STITCH_STIFFNESS: f32 = 4_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapsulePose {
    pub center: Vec3,
    pub radius: f32,
    pub half_segment: f32,
}

impl CapsulePose {
    fn axis_point(self, p: Vec3) -> Vec3 {
        self.center + Vec3::Y * (p.y - self.center.y).clamp(-self.half_segment, self.half_segment)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SewnSeamMetrics {
    /// Absolute error of the longest-deviating stitch, in metres.
    pub max_length_error: f32,
    /// Absolute length error averaged across all stitches, in metres.
    pub mean_length_error: f32,
    pub pairs: usize,
}

fn smoothstep(start: f64, end: f64, t: f64) -> f32 {
    let s = ((t - start) / (end - start)).clamp(0.0, 1.0);
    (s * s * (3.0 - 2.0 * s)) as f32
}

/// Starts behind the cloth, presses into it, sweeps right, then retracts.
/// C1 translation with maximum per-axis speeds 1.29 m/s (z) and 1.29 m/s
/// (x). It holds the final pose until the experiment is reset.
pub(super) fn capsule_pose_at(t: f64) -> CapsulePose {
    let push = smoothstep(0.40, 1.40, t) * (1.0 - smoothstep(2.80, 3.80, t));
    let slide = smoothstep(1.20, 2.65, t);
    CapsulePose {
        center: Vec3::new(-0.62 + 1.24 * slide, 1.53, -0.90 + 0.86 * push),
        radius: SEWN_CAPSULE_RADIUS,
        half_segment: SEWN_CAPSULE_HALF_SEGMENT,
    }
}

/// First inward crossing of a sphere (or a circle with Y masked to zero).
/// The stable root avoids subtracting nearly equal values at entry.
fn inward_root(start: DVec3, delta: DVec3, radius2: f64) -> Option<f64> {
    let c = start.length_squared() - radius2;
    let b = start.dot(delta);
    let a = delta.length_squared();
    let discriminant = b * b - a * c;
    if c < 0.0 || b >= 0.0 || discriminant <= 0.0 {
        return None; // starts inside, moving away, or touches only tangentially
    }
    let t = c / (-b + discriminant.sqrt());
    (0.0..=1.0).contains(&t).then_some(t)
}

/// Analytic vertex sweep against a fixed-Y-axis capsule in its translating
/// frame. Both the predicted cloth vertex and capsule centre move linearly
/// within this one substep. Not cloth-triangle CCD or a rotating obstacle.
#[cold]
fn project_fast_capsule(
    p: &mut Vec3,
    old: Vec3,
    pose: CapsulePose,
    previous: CapsulePose,
    radius: f32,
) -> bool {
    if pose.half_segment != previous.half_segment || pose.radius != previous.radius {
        return false;
    }
    let center = pose.center.as_dvec3();
    let start = old.as_dvec3() - previous.center.as_dvec3();
    let end = p.as_dvec3() - center;
    let half = f64::from(pose.half_segment);
    let radius2 = f64::from(radius).powi(2);
    let axis_point = |q: DVec3| DVec3::Y * q.y.clamp(-half, half);
    if start.distance_squared(axis_point(start)) < radius2 {
        return false; // leave existing overlap to discrete depenetration
    }
    let delta = end - start;
    let radial = |q: DVec3| DVec3::new(q.x, 0.0, q.z);
    let mut entry = inward_root(radial(start), radial(delta), radius2)
        .filter(|&t| (start.y + t * delta.y).abs() <= half);
    for side in [-1.0, 1.0] {
        let cap = DVec3::Y * (side * half);
        if let Some(t) = inward_root(start - cap, delta, radius2)
            .filter(|&t| side * (start.y + t * delta.y) >= half)
            .filter(|&t| entry.is_none_or(|first| t < first))
        {
            entry = Some(t);
        }
    }
    let Some(t) = entry else {
        return false;
    };
    let hit = start + t * delta;
    let Some(normal) = (hit - axis_point(hit)).try_normalize() else {
        return false;
    };
    // Keep the endpoint on the incoming side of the support plane, preserving
    // tangential displacement. The micron offset covers f64 -> f32 rounding.
    let correction = (hit - end).dot(normal).max(0.0) + 1.0e-6;
    *p = (center + end + correction * normal).as_vec3();
    true
}

/// Move an interior point to the inflated capsule surface, then apply a
/// Coulomb-limited tangential correction in the obstacle's moving frame.
/// Collider pose/previous are fixed for all iterations within one substep.
pub(super) fn project_capsule(p: &mut Vec3, old: Vec3, pose: CapsulePose, previous: CapsulePose) {
    let radius = pose.radius + CAPSULE_MARGIN;
    let center_delta = pose.center - previous.center;
    // Keep the established solver path for ordinary displacements. Fast
    // movement exceeding half the inflated radius can miss both endpoints.
    let fast = 0.5 * radius;
    if ((*p - old) - center_delta).length_squared() > fast * fast
        && project_fast_capsule(p, old, pose, previous, radius)
    {
        return;
    }
    let d = *p - pose.axis_point(*p);
    if d.length_squared() >= radius * radius {
        return;
    }
    // On the centre line the old nearest direction removes ambiguity. The
    // fixed +z fallback is deterministic for a point that was on both axes.
    let normal = d
        .try_normalize()
        .or_else(|| (old - previous.axis_point(old)).try_normalize())
        .unwrap_or(Vec3::Z);
    let depth = radius - d.length();
    *p += depth * normal;
    let relative = (*p - old) - center_delta;
    let tangent = relative - normal.dot(relative) * normal;
    *p -= tangent.clamp_length_max(CAPSULE_FRICTION * depth);
}

fn on_rim(i: usize, j: usize) -> bool {
    i == 0 || i + 1 == SEWN_SIDE || j == 0 || j + 1 == SEWN_SIDE
}

fn stitch_vertices() -> impl Iterator<Item = usize> {
    (0..SEWN_LAYER_NODES).filter(|&id| on_rim(id % SEWN_SIDE, id / SEWN_SIDE))
}

impl Simulation {
    pub(super) fn sewn(&mut self, enable_contact: bool) {
        let mat = self.fabric.params();
        let n = SEWN_SIDE;
        let dx = 2.0 * SEWN_HALF_WIDTH / (n - 1) as f32;
        let dy = SEWN_SHEET_HEIGHT / (n - 1) as f32;
        let weight = |k| if k == 0 || k == n - 1 { 0.5 } else { 1.0 };

        for panel in 0..2 {
            let split = panel * SEWN_LAYER_NODES;
            let layer = if panel == 0 { 1.0 } else { -1.0 };
            for j in 0..n {
                let v = j as f32 / (n - 1) as f32;
                for i in 0..n {
                    let u = i as f32 / (n - 1) as f32;
                    let id = split + i + j * n;
                    let x = -SEWN_HALF_WIDTH + (i as f32) * dx;
                    let y = SEWN_RAIL_Y - (j as f32) * dy;
                    let belly = if on_rim(i, j) {
                        0.0
                    } else {
                        (std::f32::consts::PI * u).sin() * (std::f32::consts::PI * v).sin()
                    };
                    // The two layers gently diverge inside their stitched rim.
                    // Small common relief grows inward to seed fold direction
                    // without introducing random forces or displaced rail pins.
                    let offset = 0.016 * v * (10.4 * u + 2.2 * v).sin();
                    let z = offset + layer * (0.5 * SEWN_STITCH_LENGTH + 0.034 * belly);
                    self.positions.push(Vec3::new(x, y, z));
                    let inv_mass = if j == 0 {
                        0.0
                    } else {
                        1.0 / (mat.density * dx * dy * weight(i) * weight(j))
                    };
                    self.inv_mass.push(inv_mass);
                    // Use the relaxed geometry's actual rest lengths, not the
                    // flat-grid lengths, so gap relief is not pre-stressed.
                    for (other, stiffness) in [
                        (i > 0, 1, mat.warp),
                        (j > 0, n, mat.weft),
                        (i >= 2, 2, mat.bend_proxy),
                        (j >= 2, 2 * n, mat.bend_proxy),
                        (i > 0 && j > 0, n + 1, mat.shear),
                    ]
                    .into_iter()
                    .filter_map(|(enabled, delta, stiffness)| enabled.then_some((delta, stiffness)))
                    {
                        let a = id - other;
                        self.add_edge(
                            a,
                            id,
                            self.positions[a].distance(self.positions[id]),
                            stiffness,
                        );
                    }
                    if i > 0 && j > 0 {
                        let a = id - n;
                        let b = id - 1;
                        self.add_edge(
                            a,
                            b,
                            self.positions[a].distance(self.positions[b]),
                            mat.shear,
                        );
                        let [a, b, c, d] = [id - n - 1, id - n, id - 1, id].map(|id| id as u32);
                        let faces = if (i + j) % 2 == 0 {
                            [[a, c, d], [a, d, b]]
                        } else {
                            [[a, c, b], [b, c, d]]
                        };
                        self.triangles.extend(
                            faces.map(|[a, b, c]| if panel == 0 { [a, b, c] } else { [a, c, b] }),
                        );
                    }
                }
            }
        }
        for a in stitch_vertices() {
            self.add_edge(
                a,
                a + SEWN_LAYER_NODES,
                SEWN_STITCH_LENGTH,
                STITCH_STIFFNESS,
            );
        }
        if enable_contact {
            self.self_contact = Some(Contact::between_bodies(
                &self.triangles,
                &self.positions,
                SEWN_LAYER_NODES,
                LAYER_THICKNESS,
            ));
        }
    }

    pub fn sewn_seam_metrics(&self) -> Option<SewnSeamMetrics> {
        if self.preset != Preset::Sewn || self.positions.len() != 2 * SEWN_LAYER_NODES {
            return None;
        }
        let mut max = 0.0_f32;
        let mut sum = 0.0;
        let mut pairs = 0;
        for a in stitch_vertices() {
            let length = self.positions[a].distance(self.positions[a + SEWN_LAYER_NODES]);
            let error = (length - SEWN_STITCH_LENGTH).abs();
            max = max.max(error);
            sum += error;
            pairs += 1;
        }
        Some(SewnSeamMetrics {
            max_length_error: max,
            mean_length_error: sum / pairs as f32,
            pairs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::STEP_SECONDS;
    use crate::sim::Fabric;

    #[test]
    fn sewn_layers_are_distinct_with_opposed_normals_and_perimeter_stitches() {
        let sim = Simulation::new(Preset::Sewn);
        assert_eq!(sim.positions.len(), 450);
        assert_eq!(sim.triangles.len(), 784);
        assert!(sim.tets.is_empty());
        let stats = sim.sewn_seam_metrics().unwrap();
        assert_eq!(stats.pairs, 56);
        assert!(stats.max_length_error < 1e-6);
        for (face, tri) in sim.triangles.iter().enumerate() {
            let panel = usize::from(face >= 392);
            assert!(tri.iter().all(|&i| i as usize / SEWN_LAYER_NODES == panel));
            let [a, b, c] = tri.map(|i| sim.positions[i as usize]);
            let sign = if panel == 0 { 1.0 } else { -1.0 };
            assert!((b - a).cross(c - a).z * sign > 0.0);
        }
        for i in 0..2 * SEWN_LAYER_NODES {
            assert_eq!(sim.is_pinned(i), i % SEWN_LAYER_NODES < SEWN_SIDE);
        }
    }

    #[test]
    fn moving_capsule_projects_cylinder_and_caps_and_stays_speed_bounded() {
        let initial = capsule_pose_at(0.0);
        assert_eq!(capsule_pose_at(4.0), capsule_pose_at(40.0));
        assert_eq!(initial.center.z, -0.90);
        for i in 1..=1_000 {
            let t = f64::from(i) / 240.0;
            let now = capsule_pose_at(t);
            let prev = capsule_pose_at(t - 1.0 / 240.0);
            assert!(now.center.distance(prev.center) < 2.0 / 240.0);
        }
        let previous = capsule_pose_at(1.0);
        let now = capsule_pose_at(1.0 + 1.0 / 240.0);
        for dir in [Vec3::Z, Vec3::Y, Vec3::NEG_Y, Vec3::new(0.2, 0.91, 0.4)] {
            let old = previous.center + 0.65 * dir;
            let mut p = now.center + 0.65 * dir;
            if p.distance(now.axis_point(p)) >= now.radius {
                p = now.center + 0.1 * dir;
            }
            project_capsule(&mut p, old, now, previous);
            assert!(p.distance(now.axis_point(p)) + 1e-5 >= now.radius + CAPSULE_MARGIN);
        }
    }

    #[test]
    fn fast_capsule_translation_and_both_caps_keep_the_incoming_side() {
        let pose = CapsulePose {
            center: Vec3::ZERO,
            radius: SEWN_CAPSULE_RADIUS,
            half_segment: SEWN_CAPSULE_HALF_SEGMENT,
        };
        let r = pose.radius + CAPSULE_MARGIN;
        // World-space vertex is stationary; in the capsule frame it crosses
        // from +z to -z in one substep.
        let prev = CapsulePose {
            center: -0.70 * Vec3::Z,
            ..pose
        };
        let now = CapsulePose {
            center: 0.70 * Vec3::Z,
            ..pose
        };
        let mut p = Vec3::ZERO;
        project_capsule(&mut p, Vec3::ZERO, now, prev);
        assert!((p.z - now.center.z - r).abs() < 2e-6);
        assert_eq!(p.x, 0.0);
        assert_eq!(p.y, 0.0);

        for side in [-1.0, 1.0] {
            // Bypass the infinite-cylinder side entirely: only this sphere
            // hemisphere can supply the first contact.
            let dy = 0.20;
            let y = side * (pose.half_segment + dy);
            let old = Vec3::new(-0.75, y, 0.0);
            let mut p = Vec3::new(0.75, y, 0.0);
            let hit = Vec3::new(-(r * r - dy * dy).sqrt(), y, 0.0);
            let normal = (hit - pose.axis_point(hit)).normalize();
            project_capsule(&mut p, old, pose, pose);
            assert!(p.distance(pose.axis_point(p)) >= r - 1e-6);
            assert!((p - hit).dot(normal).abs() < 2e-6);
            assert!(side * p.y > side * old.y + 0.25); // tangent not clamped away
        }
    }

    #[test]
    fn capsule_sweep_does_not_catch_parallel_near_misses_or_slow_grazing_chords() {
        let pose = CapsulePose {
            center: Vec3::ZERO,
            radius: SEWN_CAPSULE_RADIUS,
            half_segment: SEWN_CAPSULE_HALF_SEGMENT,
        };
        let r = pose.radius + CAPSULE_MARGIN;
        // Near-parallel path passes both cylinder rims but misses the capsule.
        let old = Vec3::new(r + 0.0001, -2.0, 0.0);
        let end = Vec3::new(r + 0.00011, 2.0, 0.0);
        let mut p = end;
        project_capsule(&mut p, old, pose, pose);
        assert_eq!(p, end);
        // An infinite-cylinder test would report a hit well above the cap.
        let high = pose.half_segment + r + 0.01;
        let old = Vec3::new(-0.75, high, 0.0);
        let end = Vec3::new(0.75, high, 0.0);
        let mut p = end;
        project_capsule(&mut p, old, pose, pose);
        assert_eq!(p, end);
        // Both endpoints clear the margin. This short chord can graze the
        // inflated surface, but deliberately retains the legacy slow path.
        let old = Vec3::new(r - 0.001, 0.0, -0.04);
        let end = Vec3::new(r - 0.001, 0.0, 0.04);
        let mut p = end;
        project_capsule(&mut p, old, pose, pose);
        assert_eq!(p, end);
    }

    #[test]
    fn severe_point_motion_in_sewn_fixture_does_not_tunnel() {
        for enabled in [false, true] {
            let mut sim = Simulation::new(Preset::Sewn);
            assert!(sim.set_collider_enabled(enabled));
            let vertex = 8 * SEWN_SIDE + 4;
            let pose = sim.capsule_pose().unwrap();
            let relative_z = sim.positions[vertex].z - pose.center.z;
            let radius = pose.radius + CAPSULE_MARGIN;
            let rest = sim.positions.clone();
            assert!(relative_z > radius);
            // Move matching interior patches in both plies together. The
            // shock reaches the obstacle without launching the entire seam.
            for layer in 0..2 {
                for row in 5..=11 {
                    for col in 2..=8 {
                        let i = layer * SEWN_LAYER_NODES + row * SEWN_SIDE + col;
                        sim.velocity[i] = -480.0 * Vec3::Z;
                    }
                }
            }
            sim.step(1.0 / 240.0);
            let p = sim.positions[vertex];
            let end_z = p.z - sim.capsule_pose().unwrap().center.z;
            println!(
                "enabled={enabled} vertex={vertex} old_rel_z_m={relative_z:.6} new_rel_z_m={end_z:.6} corrected_axis_dist_m={:.6}",
                p.distance(pose.axis_point(p))
            );
            assert_eq!(sim.rollbacks(), 0);
            assert_eq!(sim.self_contact_metrics().2, 0);
            assert!(sim.positions.iter().all(|p| p.is_finite()));
            for (i, p) in sim.positions.iter().enumerate() {
                if sim.is_pinned(i) {
                    assert_eq!(*p, rest[i]);
                }
            }
            let min_area2 = sim
                .triangles
                .iter()
                .map(|tri| {
                    let [a, b, c] = tri.map(|i| sim.positions[i as usize]);
                    (b - a).cross(c - a).length()
                })
                .fold(f32::INFINITY, f32::min);
            let seam = sim.sewn_seam_metrics().unwrap();
            println!(
                "min_twice_triangle_area_m2={min_area2:.7} max_stitch_error_m={:.7}",
                seam.max_length_error
            );
            assert!(min_area2 > 1e-5, "collapsed triangles in fast fixture");
            assert!(
                seam.max_length_error < SEWN_STITCH_LENGTH,
                "loss of seam constraint: {seam:?}"
            );
            if enabled {
                assert!(end_z > 0.25, "tunnelled onto the opposite side: {end_z}");
                assert!(p.distance(pose.axis_point(p)) + 1e-5 >= radius);
            } else {
                assert!(
                    end_z < -radius,
                    "control did not skip across the capsule: {end_z}"
                );
            }
        }
    }

    #[test]
    fn prescribed_obstacle_changes_shape_without_moving_pins_or_breaking_stitches() {
        let mut on = Simulation::with_self_contact(Preset::Sewn, Fabric::Cotton, true);
        let mut off = Simulation::with_self_contact(Preset::Sewn, Fabric::Cotton, true);
        assert!(off.set_collider_enabled(false));
        let rest = on.positions.clone();
        let mut biggest_push = 0.0_f32;
        let mut largest_seam_error = 0.0_f32;
        for tick in 0..192 {
            on.step(STEP_SECONDS);
            off.step(STEP_SECONDS);
            assert_eq!(on.rollbacks(), 0, "enabled scene rollback at tick {tick}");
            assert_eq!(off.rollbacks(), 0, "control rollback at tick {tick}");
            let seam = on.sewn_seam_metrics().unwrap();
            largest_seam_error = largest_seam_error.max(seam.max_length_error);
            for (i, (a, b)) in on.positions.iter().zip(&off.positions).enumerate() {
                if on.is_pinned(i) {
                    assert_eq!(*a, rest[i]);
                    assert_eq!(*b, rest[i]);
                } else if i < SEWN_LAYER_NODES {
                    biggest_push = biggest_push.max(a.z - b.z);
                }
            }
        }
        println!(
            "sewn on/off max front push={biggest_push:.6} max seam error={largest_seam_error:.6}"
        );
        assert!(biggest_push > 0.15);
        assert!(largest_seam_error < 0.021);
        assert_eq!(on.self_contact_metrics().2, 0);
        on.reset();
        off.reset();
        assert!(on.collider_enabled());
        assert!(!off.collider_enabled());
        assert_eq!(on.capsule_pose(), Some(capsule_pose_at(0.0)));
        assert_eq!(on.positions, rest);
        assert_eq!(off.positions, rest);
    }
}
