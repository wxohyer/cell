//! Independent discrete mid-surface geometry audit. Does not call the
//! self-contact solver's broad phase, feature witnesses, or normal history.
//! This detects mid-surface intersections at sampled ticks, not intersections between ticks
//! (CCD), and does not assert every point of the cloth clears its shell.
use cloth_lab::clock::STEP_SECONDS;
use cloth_lab::sim::{FOLD_SIDE, FOLD_THICKNESS, Fabric, Preset, Simulation};
use glam::{DVec2 as V2, DVec3 as V3, Vec3};
use std::ops::RangeInclusive;

type CrossingExample = ([usize; 2], [u32; 3], [u32; 3], V3);

const EPS: f64 = 1.0e-6; // metres; input vertices were stored in f32
type Tri = [V3; 3];
const EDGES: [(usize, usize); 3] = [(0, 1), (1, 2), (2, 0)];

struct Face {
    p: Tri,
    lo: V3,
    hi: V3,
    n: Option<V3>,
}

impl Face {
    fn new(p: Tri) -> Self {
        let u = p[1] - p[0];
        let v = p[2] - p[0];
        let cross = u.cross(v);
        // A triangle with altitude below the geometric tolerance is not
        // treated as an ordinary face (we count it separately in the audit).
        let n = (cross.length() > EPS * u.length().max(v.length()).max(u.distance(v)))
            .then(|| cross.normalize());
        Self {
            p,
            lo: p[0].min(p[1]).min(p[2]),
            hi: p[0].max(p[1]).max(p[2]),
            n,
        }
    }

    fn overlaps_bounds(&self, b: &Self, margin: f64) -> bool {
        (self.lo - margin).cmple(b.hi).all() && (b.lo - margin).cmple(self.hi).all()
    }
}

#[derive(Debug, PartialEq)]
enum Hit {
    Apart,
    Boundary,
    CoplanarArea,
    Crossing(V3),
    Degenerate,
}

fn section(p: Tri, d: [f64; 3], axis: V3) -> Option<(RangeInclusive<f64>, V3)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut witness = V3::ZERO;
    let mut add = |p: V3| {
        let t = axis.dot(p);
        if t < lo {
            lo = t;
            witness = p;
        }
        hi = hi.max(t);
    };
    for (i, j) in EDGES {
        if d[i].abs() <= EPS {
            add(p[i]);
        }
        if (d[i] > EPS && d[j] < -EPS) || (d[i] < -EPS && d[j] > EPS) {
            add(p[i].lerp(p[j], d[i] / (d[i] - d[j])));
        }
    }
    (lo <= hi).then_some((lo..=hi, witness))
}

fn coplanar(a: &Face, b: &Face, n: V3) -> Hit {
    let u = (a.p[1] - a.p[0]).normalize();
    let v = n.cross(u);
    let project = |p: V3| V2::new(u.dot(p - a.p[0]), v.dot(p - a.p[0]));
    let mut poly = a.p.map(project).to_vec();
    let clip = b.p.map(project);
    let orientation = (clip[1] - clip[0]).perp_dot(clip[2] - clip[0]).signum();
    for (i, j) in EDGES {
        let n2 = (clip[j] - clip[i]).normalize() * orientation;
        // Clip at an EPS-outward shifted line to retain endpoint touch.
        let distance = |p: V2| n2.perp_dot(p - clip[i]) + EPS;
        let mut output = Vec::with_capacity(7);
        let mut prev = *poly.last().expect("empty polygons return after clipping");
        for p in poly {
            let dp = distance(prev);
            let dq = distance(p);
            if (dp >= 0.0) != (dq >= 0.0) {
                output.push(prev.lerp(p, dp / (dp - dq)));
            }
            if dq >= 0.0 {
                output.push(p);
            }
            prev = p;
        }
        if output.is_empty() {
            return Hit::Apart;
        }
        poly = output;
    }
    let mut area2 = 0.0;
    let mut perimeter = 0.0;
    for i in 0..poly.len() {
        let a = poly[i] - poly[0];
        let b = poly[(i + 1) % poly.len()] - poly[0];
        area2 += a.perp_dot(b);
        perimeter += a.distance(b);
    }
    if area2.abs() > 4.0 * EPS * perimeter {
        Hit::CoplanarArea
    } else {
        Hit::Boundary
    }
}

fn intersect(a: &Face, b: &Face) -> Hit {
    if !a.overlaps_bounds(b, EPS) {
        return Hit::Apart;
    }
    let (Some(an), Some(bn)) = (a.n, b.n) else {
        return Hit::Degenerate;
    };
    let da = a.p.map(|p| bn.dot(p - b.p[0]));
    let db = b.p.map(|p| an.dot(p - a.p[0]));
    let axis = an.cross(bn);
    // The vertices came from f32, so very slightly tilted configurations
    // lying inside the EPS plane slab are treated as near-coplanar.
    if an.dot(bn).abs() > 1.0 - 1e-8 && da.into_iter().chain(db).all(|d| d.abs() <= EPS) {
        return coplanar(a, b, an);
    }
    if axis.length_squared() < 1e-20 {
        return Hit::Apart;
    }
    let axis = axis.normalize();
    let Some((s0, p0)) = section(a.p, da, axis) else {
        return Hit::Apart;
    };
    let Some((s1, _)) = section(b.p, db, axis) else {
        return Hit::Apart;
    };
    let lo = s0.start().max(*s1.start());
    let hi = s0.end().min(*s1.end());
    if hi < lo - EPS {
        return Hit::Apart;
    }
    let straddles = |d: [f64; 3]| d.into_iter().any(|d| d < -EPS) && d.into_iter().any(|d| d > EPS);
    if hi > lo + EPS && straddles(da) && straddles(db) {
        let t = 0.5 * (lo + hi);
        Hit::Crossing(p0 + axis * (t - p0.dot(axis)))
    } else {
        Hit::Boundary
    }
}

fn point_segment_dist2(x: V3, a: V3, b: V3) -> f64 {
    let v = b - a;
    let denom = v.length_squared();
    let t = if denom > 0.0 {
        ((x - a).dot(v) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    x.distance_squared(a + t * v)
}

fn point_face_dist2(x: V3, face: &Face) -> f64 {
    let n = face.n.expect("nondegenerate face");
    let p = face.p;
    let d = (x - p[0]).dot(n);
    let q = x - d * n;
    if EDGES
        .into_iter()
        .all(|(i, j)| n.dot((p[j] - p[i]).cross(q - p[i])) >= 0.0)
    {
        d * d
    } else {
        EDGES
            .into_iter()
            .map(|(i, j)| point_segment_dist2(x, p[i], p[j]))
            .fold(f64::INFINITY, f64::min)
    }
}

fn interior_edge_dist2(a: V3, b: V3, c: V3, d: V3) -> f64 {
    let u = b - a;
    let v = d - c;
    let n = u.cross(v);
    let norm2 = n.length_squared();
    if norm2 <= 1e-20 {
        // Parallel edge minima are also covered by endpoint/edge distances.
        return f64::INFINITY;
    }
    let w = c - a;
    let s = w.cross(v).dot(n) / norm2;
    let t = w.cross(u).dot(n) / norm2;
    if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
        (a + u * s).distance_squared(c + v * t)
    } else {
        f64::INFINITY
    }
}

// For disjoint triangles, the minimum occurs at a vertex and the opposite
// triangle or at the interiors of two edges; these are all feature pairs.
fn disjoint_dist2(a: &Face, b: &Face) -> f64 {
    let mut best = f64::INFINITY;
    for i in 0..3 {
        best = best
            .min(point_face_dist2(a.p[i], b))
            .min(point_face_dist2(b.p[i], a));
    }
    for (i, j) in EDGES {
        for (k, l) in EDGES {
            best = best.min(interior_edge_dist2(a.p[i], a.p[j], b.p[k], b.p[l]));
        }
    }
    best
}

fn tri(coords: [[f64; 3]; 3]) -> Face {
    Face::new(coords.map(V3::from_array))
}

#[test]
fn classifies_crossing_coplanar_touch_and_degenerate_faces() {
    let a = tri([[0., 0., 0.], [1., 0., 0.], [0., 0., 1.]]);
    let crossing = tri([[0.2, -1., 0.2], [0.2, 1., 0.2], [0.2, 0., 1.1]]);
    let over = tri([[0.1, 0., 0.1], [0.1, 0., 0.8], [0.8, 0., 0.1]]);
    let near_over = tri([
        [0.1, 0.1 * EPS, 0.1],
        [0.1, -0.5 * EPS, 0.8],
        [0.8, 0.7 * EPS, 0.1],
    ]);
    let edge = tri([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]);
    let edge_planar = tri([[0., 0., 0.], [1., 0., 0.], [0., 0., -1.]]);
    let vertex = tri([[0., 0., 1.], [1., 0., 1.], [0., 0., 2.]]);
    let planar_disjoint = tri([[1., 0., 1.], [0.8, 0., 1.], [1., 0., 0.8]]);
    let degenerate = tri([[0., 0., 0.], [0.5, 0., 0.], [1., 0., 0.]]);
    for (b, expected) in [
        (&over, Hit::CoplanarArea),
        (&near_over, Hit::CoplanarArea),
        (&edge, Hit::Boundary),
        (&edge_planar, Hit::Boundary),
        (&vertex, Hit::Boundary),
        (&planar_disjoint, Hit::Apart),
        (&degenerate, Hit::Degenerate),
    ] {
        assert_eq!(intersect(&a, b), expected);
        assert_eq!(intersect(b, &a), expected);
    }
    // The triangles cross far from every vertex; a per-vertex-only
    // clearance checker cannot distinguish these mid-surfaces.
    let shell2 = f64::from(FOLD_THICKNESS).powi(2);
    assert!(a.p.iter().all(|&p| point_face_dist2(p, &crossing) > shell2));
    assert!(crossing.p.iter().all(|&p| point_face_dist2(p, &a) > shell2));
    for hit in [intersect(&a, &crossing), intersect(&crossing, &a)] {
        let Hit::Crossing(p) = hit else {
            panic!("missed deliberate crossing: {hit:?}");
        };
        assert!(p.distance(V3::new(0.2, 0., 0.5)) < EPS);
    }
}

#[test]
fn measures_clearance_for_parallel_faces_and_oblique_interior_edges() {
    let a = tri([[-1., 0., 0.], [1., 0., 0.], [0., 0., 0.1]]);
    let b = tri([[0., 0.01, -1.], [0., 0.01, 1.], [0.1, 0.01, 0.]]);
    assert_eq!(intersect(&a, &b), Hit::Apart);
    assert!((disjoint_dist2(&a, &b).sqrt() - 0.01).abs() < EPS);
    let shifted = Face::new(a.p.map(|p| p + 0.01 * V3::Y));
    assert_eq!(intersect(&a, &shifted), Hit::Apart);
    assert!((disjoint_dist2(&a, &shifted).sqrt() - 0.01).abs() < EPS);
    assert!((interior_edge_dist2(a.p[0], a.p[1], b.p[0], b.p[1]).sqrt() - 0.01).abs() < EPS);
}

#[derive(Default)]
struct Audit {
    crossing: usize,
    coplanar: usize,
    touching: usize,
    close_disjoint: usize,
    closest_disjoint: Option<([usize; 2], f64)>,
    degenerate_faces: usize,
    across_panels: [usize; 3],
    examples: Vec<CrossingExample>,
}

fn audit_mesh(positions: &[Vec3], triangles: &[[u32; 3]]) -> Audit {
    let faces: Vec<_> = triangles
        .iter()
        .map(|tri| Face::new(tri.map(|id| positions[id as usize].as_dvec3())))
        .collect();
    let mut stats = Audit {
        degenerate_faces: faces.iter().filter(|f| f.n.is_none()).count(),
        ..Audit::default()
    };
    let mut neighbours = vec![Vec::new(); positions.len()];
    for tri in triangles {
        for (i, j) in EDGES {
            neighbours[tri[i] as usize].push(tri[j]);
            neighbours[tri[j] as usize].push(tri[i]);
        }
    }
    // Separate the meaningful opposite panels from remote pairs near the fold.
    // All eligible nonadjacent pairs are audited regardless of this tag.
    let panel = |tri: [u32; 3]| {
        if tri
            .iter()
            .all(|&v| v as usize % FOLD_SIDE < FOLD_SIDE / 2 - 1)
        {
            -1
        } else if tri
            .iter()
            .all(|&v| v as usize % FOLD_SIDE > FOLD_SIDE / 2 + 1)
        {
            1
        } else {
            0
        }
    };
    let panels: Vec<_> = triangles.iter().copied().map(panel).collect();
    let margin = f64::from(FOLD_THICKNESS);
    for (i, a) in faces.iter().enumerate() {
        for j in 0..i {
            let b = &faces[j];
            if !a.overlaps_bounds(b, margin)
                || a.n.is_none()
                || b.n.is_none()
                || triangles[i].iter().any(|&u| {
                    triangles[j]
                        .iter()
                        .any(|&v| u == v || neighbours[u as usize].contains(&v))
                })
            {
                continue;
            }
            let across = usize::from(panels[i] * panels[j] == -1);
            match intersect(a, b) {
                Hit::Crossing(p) => {
                    stats.crossing += 1;
                    stats.across_panels[0] += across;
                    if stats.examples.len() < 3 {
                        stats.examples.push(([i, j], triangles[i], triangles[j], p));
                    }
                }
                Hit::CoplanarArea => {
                    stats.coplanar += 1;
                    stats.across_panels[1] += across;
                }
                Hit::Boundary => {
                    stats.touching += 1;
                    stats.across_panels[2] += across;
                }
                Hit::Apart => {
                    let q = disjoint_dist2(a, b);
                    if q < margin * margin {
                        stats.close_disjoint += 1;
                        let d = q.sqrt();
                        if stats.closest_disjoint.is_none_or(|(_, prev)| d < prev) {
                            stats.closest_disjoint = Some(([i, j], d));
                        }
                    }
                }
                Hit::Degenerate => unreachable!("pre-filtered above"),
            }
        }
    }
    stats
}

#[test]
fn fold_triangle_geometry_ab() {
    for enabled in [true, false] {
        let mut sim = Simulation::with_self_contact(Preset::Fold, Fabric::Satin, enabled);
        let mut collapsed_samples = 0;
        let mut boundary_samples = 0;
        let mut crossing_samples = 0;
        let mut minimum = None::<(u32, [usize; 2], f64)>;
        for tick in 0..=240 {
            if tick != 0 {
                sim.step(STEP_SECONDS);
            }
            assert!(sim.positions.iter().all(|p| p.is_finite()));
            let a = audit_mesh(&sim.positions, &sim.triangles);
            assert_eq!(a.degenerate_faces, 0);
            collapsed_samples += usize::from(a.across_panels[1] > 0);
            crossing_samples += usize::from(a.crossing > 0);
            boundary_samples += usize::from(a.touching > 0);
            if let Some((pair, d)) = a
                .closest_disjoint
                .filter(|&(_, d)| minimum.is_none_or(|(_, _, prev)| d < prev))
            {
                minimum = Some((tick, pair, d));
            }
            if matches!(tick, 0 | 20 | 90 | 240) || a.crossing > 0 {
                println!(
                    "tick={tick} self_contact={enabled} crossing={} coplanar={} boundary={} disjoint_under_shell={} closest_disjoint={:?} opposite_panel_hits={:?} crossing_examples={:?}",
                    a.crossing,
                    a.coplanar,
                    a.touching,
                    a.close_disjoint,
                    a.closest_disjoint,
                    a.across_panels,
                    a.examples
                );
            }
            if enabled {
                assert_eq!(
                    (a.crossing, a.coplanar, a.touching),
                    (0, 0, 0),
                    "self-contact left intersections at tick {tick}, examples: {:?}",
                    a.examples
                );
            }
        }
        println!(
            "self_contact={enabled} crossing_samples={crossing_samples} coplanar_opposite_panel_samples={collapsed_samples} boundary_samples={boundary_samples} closest_disjoint(tick, face_pair, distance_m)={minimum:?}"
        );
        assert_eq!(sim.rollbacks(), 0);
        assert_eq!(sim.self_contact_metrics().2, 0);
        if enabled {
            // Shell compression under load is not mid-surface penetration.
            // The observed transient is ~15 mm against 18 mm nominal.
            assert!(minimum.is_none_or(|(_, _, gap)| gap >= 0.8 * f64::from(FOLD_THICKNESS)));
        } else {
            assert!(
                collapsed_samples > 120,
                "negative control no longer produces sustained sheet overlap"
            );
        }
    }
}
