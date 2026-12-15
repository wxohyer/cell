//! Independent capsule / cloth mid-surface geometry audit at the simulation's
//! fixed output ticks. The production projection is not used to measure depth.
//! Capsule ends are finite: distance is to a segment rather than a line.
//! These checks do not establish continuous collision detection.
use cloth_lab::clock::STEP_SECONDS;
use cloth_lab::sim::{Fabric, Preset, Simulation};
use glam::DVec3 as V3;

const EDGES: [(usize, usize); 3] = [(0, 1), (1, 2), (2, 0)];
type Tri = [V3; 3];

fn point_segment_dist2(p: V3, a: V3, b: V3) -> f64 {
    let v = b - a;
    let norm2 = v.length_squared();
    let t = if norm2 > 0.0 {
        ((p - a).dot(v) / norm2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance_squared(a + t * v)
}

fn is_inside_triangle(p: V3, tri: Tri, n: V3) -> bool {
    EDGES.into_iter().all(|(i, j)| {
        let edge = tri[j] - tri[i];
        n.dot(edge.cross(p - tri[i])) >= -1e-12 * edge.length()
    })
}

fn point_face_dist2(p: V3, tri: Tri, unit_n: Option<V3>) -> f64 {
    if let Some(n) = unit_n {
        let d = n.dot(p - tri[0]);
        if is_inside_triangle(p - d * n, tri, n) {
            return d * d;
        }
    }
    EDGES
        .into_iter()
        .map(|(i, j)| point_segment_dist2(p, tri[i], tri[j]))
        .fold(f64::INFINITY, f64::min)
}

// Interior nearest points of two nonparallel segments. Callers separately
// evaluate endpoint/segment distances, which also cover parallel segments.
fn edge_interior_dist2(a: V3, b: V3, c: V3, d: V3) -> f64 {
    let u = b - a;
    let v = d - c;
    let cross = u.cross(v);
    let denom = cross.length_squared();
    if denom <= 1e-22 * u.length_squared() * v.length_squared() {
        return f64::INFINITY;
    }
    let w = c - a;
    let s = w.cross(v).dot(cross) / denom;
    let t = w.cross(u).dot(cross) / denom;
    if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
        (a + s * u).distance_squared(c + t * v)
    } else {
        f64::INFINITY
    }
}

fn axis_triangle_dist2(a: V3, b: V3, tri: Tri) -> f64 {
    let unit_n = (tri[1] - tri[0]).cross(tri[2] - tri[0]).try_normalize();
    if let Some(n) = unit_n {
        let da = n.dot(a - tri[0]);
        let db = n.dot(b - tri[0]);
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            let p = a.lerp(b, da / (da - db));
            if is_inside_triangle(p, tri, n) {
                return 0.0;
            }
        }
    }
    let mut best = point_face_dist2(a, tri, unit_n).min(point_face_dist2(b, tri, unit_n));
    for (i, j) in EDGES {
        best = best
            .min(point_segment_dist2(tri[i], a, b))
            .min(edge_interior_dist2(a, b, tri[i], tri[j]));
    }
    best
}

#[test]
fn recognizes_surface_penetration_even_with_clear_cloth_vertices() {
    let a = -0.5 * V3::Y;
    let b = 0.5 * V3::Y;
    let radius = 0.3_f64;
    let face = [
        V3::new(0.25, -1.0, -1.0),
        V3::new(0.25, 1.0, -1.0),
        V3::new(0.25, 0.0, 1.0),
    ];
    assert!(
        face.iter()
            .all(|&p| point_segment_dist2(p, a, b) > radius * radius)
    );
    assert!((radius - axis_triangle_dist2(a, b, face).sqrt() - 0.05).abs() < 1e-12);

    // An interior pierce is exactly zero distance, even though neither
    // axis endpoint and no triangle vertex lies at the witness.
    let pierce = [
        V3::new(-1.0, 0.0, -1.0),
        V3::new(1.0, 0.0, -1.0),
        V3::new(0.0, 0.0, 1.0),
    ];
    assert_eq!(axis_triangle_dist2(a, b, pierce), 0.0);

    // Above the segment end the nearest part is the spherical cap.
    let cap = pierce.map(|p| p + 0.75 * V3::Y);
    assert!((axis_triangle_dist2(a, b, cap).sqrt() - 0.25).abs() < 1e-12);
    let clear = pierce.map(|p| p + 0.9 * V3::Y);
    assert!(axis_triangle_dist2(a, b, clear) > radius * radius);
}

const CLEARANCE_BAND_M: f64 = 0.10;

#[derive(Clone, Copy, Debug, Default)]
struct Depth {
    vertex: f64,
    face: f64,
    penetrating_vertices: usize,
    penetrating_faces: usize,
    worst_face: usize,
    nearest_surface: Option<(usize, f64)>,
}

fn capsule_depth(sim: &Simulation, center: V3, radius: f64, half: f64) -> Depth {
    let lo = center - half * V3::Y;
    let hi = center + half * V3::Y;
    // Include a neighbourhood outside the capsule to report positive
    // clearance, not just absence of a negative distance.
    let measure_radius = radius + CLEARANCE_BAND_M;
    let capsule_lo = lo - measure_radius;
    let capsule_hi = hi + measure_radius;
    let mut depth = Depth::default();
    let verts: Vec<_> = sim.positions.iter().map(|p| p.as_dvec3()).collect();
    for &p in &verts {
        let d = radius - point_segment_dist2(p, lo, hi).sqrt();
        depth.vertex = depth.vertex.max(d);
        depth.penetrating_vertices += usize::from(d > 1e-6);
    }
    for (i, ids) in sim.triangles.iter().enumerate() {
        let tri = ids.map(|id| verts[id as usize]);
        let face_lo = tri[0].min(tri[1]).min(tri[2]);
        let face_hi = tri[0].max(tri[1]).max(tri[2]);
        if !face_lo.cmple(capsule_hi).all() || !capsule_lo.cmple(face_hi).all() {
            continue;
        }
        let gap = axis_triangle_dist2(lo, hi, tri).sqrt() - radius;
        if gap <= CLEARANCE_BAND_M && depth.nearest_surface.is_none_or(|(_, other)| gap < other) {
            depth.nearest_surface = Some((i, gap));
        }
        let d = -gap;
        if d > depth.face {
            depth.face = d;
            depth.worst_face = i;
        }
        depth.penetrating_faces += usize::from(d > 1e-6);
    }
    depth
}

#[derive(Debug, Default)]
struct Audit {
    max_vertex_m: f64,
    max_face_m: f64,
    max_face_tick: u32,
    worst_face: usize,
    face_ticks: u32,
    vertex_ticks: u32,
    chord_only_ticks: u32,
    max_seam_error_m: f32,
    max_seam_tick: u32,
    nearest_surface: Option<(u32, usize, f64)>,
}

impl Audit {
    fn update(&mut self, tick: u32, depth: Depth, seam_error: f32) {
        self.max_vertex_m = self.max_vertex_m.max(depth.vertex);
        if let Some((face, gap)) = depth
            .nearest_surface
            .filter(|&(_, gap)| self.nearest_surface.is_none_or(|(_, _, other)| gap < other))
        {
            self.nearest_surface = Some((tick, face, gap));
        }
        if depth.face > self.max_face_m {
            self.max_face_m = depth.face;
            self.max_face_tick = tick;
            self.worst_face = depth.worst_face;
        }
        self.face_ticks += u32::from(depth.penetrating_faces > 0);
        self.vertex_ticks += u32::from(depth.penetrating_vertices > 0);
        self.chord_only_ticks +=
            u32::from(depth.penetrating_vertices == 0 && depth.penetrating_faces > 0);
        if seam_error > self.max_seam_error_m {
            self.max_seam_error_m = seam_error;
            self.max_seam_tick = tick;
        }
    }
}

fn run_scripted_ab(fabric: Fabric) -> [Audit; 2] {
    use cloth_lab::sim::SEWN_SIDE;
    let mut on = Simulation::with_fabric(Preset::Sewn, fabric);
    let mut off = Simulation::with_fabric(Preset::Sewn, fabric);
    assert!(off.set_collider_enabled(false));
    assert!(on.collider_enabled() && !off.collider_enabled());
    assert_eq!(on.self_contact_enabled(), off.self_contact_enabled());
    let initial = on.positions.clone();
    assert_eq!(initial, off.positions);
    assert_eq!(on.triangles, off.triangles);
    let side = SEWN_SIDE;
    let n = side * side;
    assert_eq!(initial.len(), 2 * n);
    let pinned: Vec<_> = (0..initial.len()).filter(|&i| on.is_pinned(i)).collect();
    assert_eq!(pinned.len(), 2 * side);
    let seam: Vec<_> = (0..n)
        .filter(|&i| {
            let (x, y) = (i % side, i / side);
            x == 0 || x == side - 1 || y == 0 || y == side - 1
        })
        .map(|i| (i, i + n, initial[i].distance(initial[i + n])))
        .collect();
    assert_eq!(seam.len(), 4 * side - 4);
    let mut audits = [Audit::default(), Audit::default()];
    let mut max_rms_response = 0.0_f32;
    let initial_pose = on.capsule_pose();
    for tick in 0..=240 {
        if tick > 0 {
            on.step(STEP_SECONDS);
            off.step(STEP_SECONDS);
        }
        if tick <= 24 {
            // Identical until the moving obstacle approaches the two layers.
            assert_eq!(on.positions, off.positions);
        }
        let rms_response = (on
            .positions
            .iter()
            .zip(&off.positions)
            .map(|(a, b)| a.distance_squared(*b))
            .sum::<f32>()
            / on.positions.len() as f32)
            .sqrt();
        max_rms_response = max_rms_response.max(rms_response);
        let pose = on.capsule_pose().expect("fixture capsule");
        let off_pose = off
            .capsule_pose()
            .expect("disabled fixture still supplies reference pose");
        assert_eq!(pose.center, off_pose.center);
        assert_eq!(pose.half_segment, off_pose.half_segment);
        assert_eq!(pose.radius, off_pose.radius);
        for (k, sim) in [&on, &off].into_iter().enumerate() {
            assert_eq!(sim.rollbacks(), 0, "run {k}, tick {tick}");
            assert_eq!(sim.self_contact_metrics().2, 0, "run {k}, tick {tick}");
            assert!(sim.positions.iter().all(|p| p.is_finite()));
            assert!(pinned.iter().all(|&i| sim.positions[i] == initial[i]));
            let error = seam
                .iter()
                .map(|&(i, j, target)| (sim.positions[i].distance(sim.positions[j]) - target).abs())
                .fold(0.0_f32, f32::max);
            let metrics = sim.sewn_seam_metrics().expect("fixture stitches");
            assert_eq!(metrics.pairs, seam.len());
            assert!((metrics.max_length_error - error).abs() < 1e-6);
            let depth = capsule_depth(
                sim,
                pose.center.as_dvec3(),
                f64::from(pose.radius),
                f64::from(pose.half_segment),
            );
            assert!(depth.vertex <= depth.face + 1e-9);
            audits[k].update(tick, depth, error);
            if matches!(tick, 84 | 120 | 160 | 240) {
                println!(
                    "{fabric:?} collider={} tick={tick} depth={depth:?} stitch_error_m={error:.6} rms_on_off_m={rms_response:.6}",
                    sim.collider_enabled()
                );
            }
        }
    }
    assert!(
        max_rms_response > 0.1,
        "{fabric:?}: capsule never displaced the cloth"
    );
    assert!(on.self_contact_metrics().1 > 0);
    on.reset();
    off.reset();
    assert_eq!(on.capsule_pose(), initial_pose);
    assert_eq!(off.capsule_pose(), initial_pose);
    assert!(on.collider_enabled() && !off.collider_enabled());
    assert_eq!(on.positions, initial);
    assert_eq!(off.positions, initial);
    println!(
        "{fabric:?} on={:?}\noff={:?} max_rms_response_m={max_rms_response:.6}",
        audits[0], audits[1]
    );
    audits
}

#[test]
fn scripted_capsule_surface_and_seam_audit_ab() {
    for fabric in [Fabric::Satin, Fabric::Cotton] {
        let [on, off] = run_scripted_ab(fabric);
        assert_eq!(
            (on.vertex_ticks, on.face_ticks),
            (0, 0),
            "{fabric:?}: sampled penetration: {on:?}"
        );
        assert!(
            on.nearest_surface.is_none_or(|(_, _, gap)| gap > 0.001),
            "{fabric:?}: insufficient sampled clearance: {on:?}"
        );
        assert!(
            off.max_face_m > 0.20 && off.face_ticks > 60,
            "{fabric:?}: invalid negative control"
        );
        assert!(
            on.max_seam_error_m < 0.005,
            "{fabric:?}: excessive stitch stretch: {on:?}"
        );
    }
}
