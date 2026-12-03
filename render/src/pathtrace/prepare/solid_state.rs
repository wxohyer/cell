//! Frozen, connected, outward, watertight shells. Concavity is supported. Exact
//! packed-position welding is followed by edge/vertex manifold and bounded
//! triangle intersection checks. Body pairs are disjoint or strictly nested.
//! Numerically ambiguous touching geometry is conservatively rejected.
use super::*;

const MAX_BODIES: usize = 8;
const MAX_FACES: usize = 16384;
const MAX_PLANE_TESTS: usize = 256_000_000;
const MAX_SCRATCH_BYTES: usize = 64 * 1024 * 1024;

#[cfg(test)]
#[path = "solid_state_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug)]
pub(super) struct PreparedSolidState {
    pub(super) count: usize,
    bounds: [[f64; 6]; MAX_BODIES],
}
impl PreparedSolidState {
    pub(super) const fn empty() -> Self {
        Self {
            count: 0,
            bounds: [[0.; 6]; MAX_BODIES],
        }
    }
    pub(super) fn has_solid(&self) -> bool {
        self.count != 0
    }
    pub(super) fn validate_camera(&self, c: TraceCamera, _origin: [f64; 3]) -> TraceResult<()> {
        let position = [0, 1, 2].map(|i| f64::from(c.position[i]));
        let axis = sub(c.target.map(f64::from), position);
        let length = dot(axis, axis).sqrt();
        if !length.is_finite() || length <= 0. {
            return Err("invalid solid camera".into());
        }
        let forward = axis.map(|v| v / length);
        for b in &self.bounds[..self.count] {
            if (0..3).all(|i| position[i] >= b[i] && position[i] <= b[i + 3]) {
                return Err("Unsupported solid glass camera must begin outside every solid bounding box; internal cameras need explicit initial medium".into());
            }
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for bits in 0..8 {
                let corner = [0, 1, 2].map(|i| b[i + if bits & (1 << i) == 0 { 0 } else { 3 }]);
                let d = dot(sub(corner, position), forward);
                min = min.min(d);
                max = max.max(d);
            }
            if max > 0. && min <= f64::from(c.near) {
                return Err(
                    "Unsupported solid camera near plane crosses a solid bounding box".into(),
                );
            }
        }
        Ok(())
    }
    pub(super) fn build(
        scene: &TraceScene<impl Sized>,
        mesh_ranges: &[(u32, usize, usize, Bounds)],
        triangles: &[GpuTriangle],
        instances: &[GpuInstance],
        materials: &[GpuMaterial],
        cancelled: &impl Fn() -> TraceResult<()>,
    ) -> TraceResult<Self> {
        let mut out = Self::empty();
        let mut bodies: Vec<Body> = Vec::with_capacity(MAX_BODIES);
        let mut work = Work::new(cancelled);
        let mut any_solid = false;
        for inst in instances {
            work.step()?;
            any_solid |= materials
                .get(inst.meta[1] as usize)
                .ok_or("solid packed material missing")?
                .flags[2]
                != 0;
        }
        if !any_solid {
            cancelled()?;
            return Ok(out);
        }
        if instances.len() != scene.instances.len() || materials.len() != scene.materials.len() {
            return Err("solid qualification requires complete frozen source membership".into());
        }
        // Reproduce the canonical scene origin from the same borrowed ranges
        // and source worlds, then require the complete packed transform bytes.
        let mut minimum = [f64::INFINITY; 3];
        let mut maximum = [f64::NEG_INFINITY; 3];
        for source in &scene.instances {
            work.step()?;
            let (_, _, _, local) = mesh_ranges
                .get(source.mesh)
                .ok_or("solid frozen source mesh missing")?;
            for corner in local.corners() {
                let position = point64(source.world, corner);
                for i in 0..3 {
                    minimum[i] = minimum[i].min(position[i]);
                    maximum[i] = maximum[i].max(position[i]);
                }
            }
        }
        let origin = [0, 1, 2].map(|i| (minimum[i] + maximum[i]) * 0.5);
        if !origin.iter().all(|v| v.is_finite()) {
            return Err("solid frozen source origin invalid".into());
        }
        let scene_minimum = [0, 1, 2].map(|i| (minimum[i] - origin[i]) as f32);
        let scene_maximum = [0, 1, 2].map(|i| (maximum[i] - origin[i]) as f32);
        let mut retained_faces = 0usize;
        for inst in instances {
            work.step()?;
            let material = materials
                .get(inst.meta[1] as usize)
                .ok_or("solid packed material missing")?;
            if material.flags[2] == 0 {
                continue;
            }
            if out.count == MAX_BODIES {
                return Err("solid medium nesting/body budget exceeded (8)".into());
            }
            let ordinal = inst.meta[3] as usize;
            let source = scene
                .instances
                .get(ordinal)
                .ok_or("solid source instance missing")?;
            let (root, first, end, _) = mesh_ranges
                .get(source.mesh)
                .ok_or("solid source mesh missing")?;
            let mut occurrences = 0;
            for candidate in instances {
                work.step()?;
                occurrences += usize::from(candidate.meta[3] == inst.meta[3]);
            }
            if source.material != inst.meta[1] as usize || *root != inst.meta[0] || occurrences != 1
            {
                return Err("solid packed/source instance membership mismatch".into());
            }
            let (_, expected) = pack_instance_transform(
                source.world,
                origin,
                [*root, source.material as u32, 0, inst.meta[3]],
            )?;
            if bytemuck::bytes_of(inst) != bytemuck::bytes_of(&expected) {
                return Err("solid packed transform differs from its frozen source owner".into());
            }
            let packed = triangles
                .get(*first..*end)
                .ok_or("solid packed mesh range invalid")?;
            validate_white_vertices(packed, &mut work)?;
            // Conservative managed Vec layout envelope: all retained bodies,
            // plus the current welding/edge/link/DFS vectors. Allocator metadata
            // and stack temporaries are excluded, as elsewhere in prepare.
            let scratch = retained_faces
                .checked_mul(384)
                .and_then(|v| packed.len().checked_mul(768).and_then(|n| v.checked_add(n)))
                .ok_or("solid scratch byte overflow")?;
            if scratch > MAX_SCRATCH_BYTES {
                return Err("solid shell scratch exceeds 64 MiB".into());
            }
            let body = Body::build(packed, inst, &mut work)?;
            let epsilon = maximum_ray_epsilon(scene_minimum, scene_maximum, &body.bounds)?;
            validate_absorption_offset(material.coat_tint[..3].try_into().unwrap(), epsilon)?;
            for old in &bodies {
                pair_relation(&body, old, &mut work)?;
            }
            retained_faces += packed.len();
            out.bounds[out.count] = body.bounds;
            out.count += 1;
            bodies.push(body);
        }
        cancelled()?;
        Ok(out)
    }
}

fn validate_white_vertices<F: Fn() -> TraceResult<()>>(
    triangles: &[GpuTriangle],
    work: &mut Work<'_, F>,
) -> TraceResult<()> {
    for triangle in triangles {
        work.step()?;
        if triangle.colors.iter().any(|color| *color != [1.; 4]) {
            return Err(
                "Unsupported solid glass requires white vertex RGBA; source values retained".into(),
            );
        }
    }
    Ok(())
}

fn maximum_ray_epsilon(
    minimum: [f32; 3],
    maximum: [f32; 3],
    packed_bounds: &[f64; 6],
) -> TraceResult<f32> {
    // Exact same f32 extent/floor as TraceUniform.environment.w. The position
    // term uses actual packed geometry as well as the source-relative bounds;
    // one upward ULP avoids rounding this coordinate upper bound downward.
    let extent = maximum
        .iter()
        .zip(minimum)
        .map(|(a, b)| (a - b).abs())
        .fold(0f32, f32::max);
    let coordinate = packed_bounds
        .iter()
        .copied()
        .map(f64::abs)
        .chain(
            minimum
                .into_iter()
                .chain(maximum)
                .map(|v| f64::from(v.abs())),
        )
        .fold(0f64, f64::max);
    let coordinate = (coordinate as f32).next_up();
    let epsilon = (extent * 1e-6).max(1e-20).max(coordinate * 2e-6);
    if !epsilon.is_finite() || epsilon <= 0. {
        return Err("solid ray offset bound invalid".into());
    }
    Ok(epsilon)
}

fn validate_absorption_offset(sigma: [f32; 3], epsilon: f32) -> TraceResult<()> {
    if sigma.iter().any(|v| !v.is_finite() || *v < 0.)
        || f64::from(sigma.into_iter().fold(0f32, f32::max)) * f64::from(epsilon) > 0.001
    {
        return Err("Unsupported solid absorption exceeds the finite ray-offset budget (sigma_max * epsilon_max <= 0.001); source values retained".into());
    }
    Ok(())
}

struct Work<'a, F: Fn() -> TraceResult<()>> {
    count: usize,
    cancelled: &'a F,
}
impl<'a, F: Fn() -> TraceResult<()>> Work<'a, F> {
    fn new(cancelled: &'a F) -> Self {
        Self {
            count: 0,
            cancelled,
        }
    }
    fn step(&mut self) -> TraceResult<()> {
        self.count = self
            .count
            .checked_add(1)
            .ok_or("solid geometry work overflow")?;
        if self.count > MAX_PLANE_TESTS {
            return Err("solid geometry work budget exceeded".into());
        }
        if self.count % 256 == 1 {
            (self.cancelled)()?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy)]
struct Face {
    ids: [usize; 3],
    points: [[f64; 3]; 3],
    normal: [f64; 3],
    bounds: [f64; 6],
}
struct Body {
    bounds: [f64; 6],
    vertices: Vec<[f64; 3]>,
    faces: Vec<Face>,
    tolerance: f64,
}
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
fn world(inst: &GpuInstance, v: [f32; 4]) -> [f64; 3] {
    [0, 1, 2].map(|i| {
        (0..3)
            .map(|j| f64::from(inst.world[i][j]) * f64::from(v[j]))
            .sum::<f64>()
            + f64::from(inst.world[i][3])
    })
}
fn bounds(points: &[[f64; 3]]) -> [f64; 6] {
    let mut out = [f64::INFINITY; 6];
    out[3..].fill(f64::NEG_INFINITY);
    for v in points {
        for i in 0..3 {
            out[i] = out[i].min(v[i]);
            out[i + 3] = out[i + 3].max(v[i]);
        }
    }
    out
}
fn disjoint(a: &[f64; 6], b: &[f64; 6], tolerance: f64) -> bool {
    (0..3).any(|i| a[i + 3] < b[i] - tolerance || b[i + 3] < a[i] - tolerance)
}
impl Body {
    fn build<F: Fn() -> TraceResult<()>>(
        triangles: &[GpuTriangle],
        inst: &GpuInstance,
        work: &mut Work<'_, F>,
    ) -> TraceResult<Self> {
        if triangles.is_empty() || triangles.len() > MAX_FACES {
            return Err("solid face budget invalid".into());
        }
        // Sorted vectors give explicit bounded capacity; no per-edge heap or
        // hash-map allocations. Signed zero welds exactly, other bits stay exact.
        let slots = triangles.len() * 3;
        let mut occurrences = Vec::with_capacity(slots);
        let mut indexed = vec![[0usize; 3]; triangles.len()];
        for (face, triangle) in triangles.iter().enumerate() {
            work.step()?;
            for corner in 0..3 {
                let point = world(inst, triangle.positions[corner]);
                if !point.iter().all(|x| x.is_finite()) {
                    return Err("solid world position nonfinite".into());
                }
                let key = point.map(|x| if x == 0. { 0 } else { x.to_bits() });
                occurrences.push((key, face, corner));
            }
        }
        occurrences.sort_unstable();
        let mut vertices = Vec::with_capacity(slots);
        let mut last = None;
        for (key, face, corner) in occurrences {
            work.step()?;
            if last != Some(key) {
                vertices.push(key.map(f64::from_bits));
                last = Some(key);
            }
            indexed[face][corner] = vertices.len() - 1;
        }
        if inst.meta[2] != 0 {
            for ids in &mut indexed {
                ids.swap(1, 2);
            }
        }
        let bb = bounds(&vertices);
        let size = (0..3).map(|i| bb[i + 3] - bb[i]).fold(0., f64::max);
        if !size.is_finite() || size <= 0. {
            return Err("solid size invalid".into());
        }
        let coordinate = bb.iter().map(|v| v.abs()).fold(size, f64::max);
        let tolerance = size * 2e-8 + coordinate * 64. * f64::EPSILON;
        if tolerance >= size * 1e-4 {
            return Err("solid coordinates lack separation precision".into());
        }
        let center = [0, 1, 2].map(|i| (bb[i] + bb[i + 3]) * 0.5);
        let mut faces = Vec::with_capacity(triangles.len());
        let mut edges = Vec::with_capacity(slots);
        let mut incidence = Vec::with_capacity(slots);
        let mut volume = 0.;
        let mut compensation = 0.;
        for (face, ids) in indexed.into_iter().enumerate() {
            work.step()?;
            let points = ids.map(|i| vertices[i]);
            let raw = cross(sub(points[1], points[0]), sub(points[2], points[0]));
            let area = norm(raw);
            if !area.is_finite() || area <= size * size * 1e-12 {
                return Err("solid degenerate triangle".into());
            }
            let normal = raw.map(|v| v / area);
            let term = dot(
                sub(points[0], center),
                cross(sub(points[1], center), sub(points[2], center)),
            ) / 6.;
            let adjusted = term - compensation;
            let next = volume + adjusted;
            compensation = (next - volume) - adjusted;
            volume = next;
            faces.push(Face {
                ids,
                points,
                normal,
                bounds: bounds(&points),
            });
            for corner in 0..3 {
                let a = ids[corner];
                let b = ids[(corner + 1) % 3];
                if a == b {
                    return Err("solid degenerate edge".into());
                }
                edges.push((a.min(b), a.max(b), face, a < b));
                incidence.push((a, face));
            }
        }
        edges.sort_unstable();
        let mut neighbors = vec![[usize::MAX; 3]; faces.len()];
        let mut degrees = vec![0usize; faces.len()];
        let mut cursor = 0;
        while cursor < edges.len() {
            work.step()?;
            let end = cursor + 2;
            if end > edges.len()
                || edges[cursor].0 != edges[cursor + 1].0
                || edges[cursor].1 != edges[cursor + 1].1
                || edges[cursor].3 == edges[cursor + 1].3
                || edges[cursor].2 == edges[cursor + 1].2
                || edges
                    .get(end)
                    .is_some_and(|edge| edge.0 == edges[cursor].0 && edge.1 == edges[cursor].1)
            {
                return Err(
                    "solid shell must be closed, manifold and consistently oriented".into(),
                );
            }
            let a = edges[cursor].2;
            let b = edges[cursor + 1].2;
            neighbors[a][degrees[a]] = b;
            degrees[a] += 1;
            neighbors[b][degrees[b]] = a;
            degrees[b] += 1;
            cursor = end;
        }
        let mut visited = vec![false; faces.len()];
        let mut todo = Vec::with_capacity(faces.len());
        todo.push(0);
        visited[0] = true;
        let mut connected = 0;
        while let Some(face) = todo.pop() {
            work.step()?;
            connected += 1;
            for &other in &neighbors[face] {
                if other == usize::MAX {
                    return Err("solid incomplete adjacency".into());
                }
                if !visited[other] {
                    visited[other] = true;
                    todo.push(other);
                }
            }
        }
        if connected != faces.len() {
            return Err("solid instance must contain one connected shell; separate nested shells require separate instances".into());
        }
        // Edge-manifold alone permits pinched vertices. Each vertex's incident
        // faces must form one connected degree-two link, not two separate fans.
        incidence.sort_unstable();
        let mut stamps = vec![usize::MAX; faces.len()];
        let mut begin = 0;
        while begin < incidence.len() {
            work.step()?;
            let vertex = incidence[begin].0;
            let end = incidence[begin..].partition_point(|item| item.0 == vertex) + begin;
            todo.clear();
            todo.push(incidence[begin].1);
            stamps[incidence[begin].1] = vertex;
            let mut seen = 0;
            while let Some(face) = todo.pop() {
                work.step()?;
                seen += 1;
                let mut link_degree = 0;
                for &other in &neighbors[face] {
                    if faces[other].ids.contains(&vertex) {
                        link_degree += 1;
                        if stamps[other] != vertex {
                            stamps[other] = vertex;
                            todo.push(other);
                        }
                    }
                }
                if link_degree != 2 {
                    return Err("solid vertex link must be one manifold ring".into());
                }
            }
            if seen != end - begin {
                return Err("solid pinched/nonmanifold vertex".into());
            }
            begin = end;
        }
        if !volume.is_finite() || volume <= size * size * size * 1e-10 {
            return Err("solid shell must have outward orientation and positive volume".into());
        }
        for i in 0..faces.len() {
            for j in i + 1..faces.len() {
                work.step()?;
                if disjoint(&faces[i].bounds, &faces[j].bounds, tolerance) {
                    continue;
                }
                let mut shared = [[0.; 3]; 2];
                let mut count = 0;
                for &id in &faces[i].ids {
                    if faces[j].ids.contains(&id) {
                        if count == 2 {
                            return Err("solid duplicated triangle".into());
                        }
                        shared[count] = vertices[id];
                        count += 1;
                    }
                }
                if forbidden_contact(&faces[i], &faces[j], &shared[..count], tolerance)? {
                    return Err("Unsupported solid shell self-intersects/touches away from its manifold adjacency".into());
                }
            }
        }
        Ok(Self {
            bounds: bb,
            vertices,
            faces,
            tolerance,
        })
    }
}

// True means contact outside the permitted exact topological shared edge/vertex.
// Clip points are fixed stack arrays. Near coplanarity and edge contact are
// conservatively treated as contact, never silently perturbed or repaired.
fn forbidden_contact(a: &Face, b: &Face, shared: &[[f64; 3]], eps: f64) -> TraceResult<bool> {
    let da = a.points.map(|p| dot(b.normal, sub(p, b.points[0])));
    let db = b.points.map(|p| dot(a.normal, sub(p, a.points[0])));
    if [da, db]
        .iter()
        .any(|distances| distances.iter().all(|v| *v > eps) || distances.iter().all(|v| *v < -eps))
    {
        return Ok(false);
    }
    if norm(cross(a.normal, b.normal)) < 1e-10 {
        if da.iter().any(|v| v.abs() > eps) || db.iter().any(|v| v.abs() > eps) {
            return Err("Unsupported numerically ambiguous nearly parallel solid faces".into());
        }
        let mut polygon = [[0.; 3]; 12];
        polygon[..3].copy_from_slice(&a.points);
        let mut count = 3;
        for edge in 0..3 {
            let start = b.points[edge];
            let vector = sub(b.points[(edge + 1) % 3], start);
            let inward = cross(b.normal, vector);
            let length = norm(inward);
            if length <= eps {
                return Err("solid ambiguous coplanar edge".into());
            }
            let axis = inward.map(|v| v / length);
            let mut clipped = [[0.; 3]; 12];
            let mut written = 0;
            if count == 0 {
                return Ok(false);
            }
            let mut prior = polygon[count - 1];
            let mut distance = dot(axis, sub(prior, start));
            for &point in &polygon[..count] {
                let current = dot(axis, sub(point, start));
                let inside = current >= -eps;
                let previous_inside = distance >= -eps;
                if inside != previous_inside {
                    let denominator = distance - current;
                    if denominator.abs() <= f64::MIN_POSITIVE {
                        return Err("solid coplanar clipping is ambiguous".into());
                    }
                    let t = (distance / denominator).clamp(0., 1.);
                    if written == clipped.len() {
                        return Err("solid clipping point budget exceeded".into());
                    }
                    clipped[written] = [0, 1, 2].map(|i| prior[i] + t * (point[i] - prior[i]));
                    written += 1;
                }
                if inside {
                    if written == clipped.len() {
                        return Err("solid clipping point budget exceeded".into());
                    }
                    clipped[written] = point;
                    written += 1;
                }
                prior = point;
                distance = current;
            }
            polygon = clipped;
            count = written;
        }
        return Ok(polygon[..count].iter().any(|p| !allowed(*p, shared, eps)));
    }
    for (source, target) in [(a, b), (b, a)] {
        for edge in 0..3 {
            let p = source.points[edge];
            let q = source.points[(edge + 1) % 3];
            let dp = dot(target.normal, sub(p, target.points[0]));
            let dq = dot(target.normal, sub(q, target.points[0]));
            if dp.abs() <= eps && inside(p, target, eps) && !allowed(p, shared, eps) {
                return Ok(true);
            }
            if dq.abs() <= eps && inside(q, target, eps) && !allowed(q, shared, eps) {
                return Ok(true);
            }
            if (dp < 0. && dq > 0.) || (dp > 0. && dq < 0.) {
                let t = dp / (dp - dq);
                let point = [0, 1, 2].map(|i| p[i] + t * (q[i] - p[i]));
                if inside(point, target, eps) && !allowed(point, shared, eps) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
fn inside(point: [f64; 3], face: &Face, eps: f64) -> bool {
    (0..3).all(|i| {
        let edge = sub(face.points[(i + 1) % 3], face.points[i]);
        dot(cross(edge, sub(point, face.points[i])), face.normal) >= -eps * norm(edge)
    })
}
fn allowed(point: [f64; 3], shared: &[[f64; 3]], eps: f64) -> bool {
    match shared {
        [] => false,
        [vertex] => norm(sub(point, *vertex)) <= 4. * eps,
        [a, b] => {
            let edge = sub(*b, *a);
            let length2 = dot(edge, edge);
            if length2 <= eps * eps {
                return false;
            }
            let t = dot(sub(point, *a), edge) / length2;
            t >= -eps / length2.sqrt()
                && t <= 1. + eps / length2.sqrt()
                && norm(sub(point, [0, 1, 2].map(|i| a[i] + t * edge[i]))) <= 4. * eps
        }
        _ => false,
    }
}
fn pair_relation<F: Fn() -> TraceResult<()>>(
    a: &Body,
    b: &Body,
    work: &mut Work<'_, F>,
) -> TraceResult<()> {
    let eps = a.tolerance.max(b.tolerance);
    if disjoint(&a.bounds, &b.bounds, eps) {
        return Ok(());
    }
    for fa in &a.faces {
        for fb in &b.faces {
            work.step()?;
            if disjoint(&fa.bounds, &fb.bounds, eps) {
                continue;
            }
            if forbidden_contact(fa, fb, &[], eps)? {
                return Err("Unsupported solid shells intersect or touch".into());
            }
        }
    }
    // With connected embedded closed boundaries and no intersections, one point
    // of each boundary classifies the complete connected boundary. Winding is
    // orientation-independent here; positive outward volume was checked earlier.
    let a_in_b = contains_point(b, a.vertices[0], work)?;
    let b_in_a = contains_point(a, b.vertices[0], work)?;
    if a_in_b && b_in_a {
        return Err("Unsupported inconsistent solid containment".into());
    }
    Ok(())
}
fn contains_point<F: Fn() -> TraceResult<()>>(
    body: &Body,
    point: [f64; 3],
    work: &mut Work<'_, F>,
) -> TraceResult<bool> {
    let mut angle = 0.;
    let mut compensation = 0.;
    for face in &body.faces {
        work.step()?;
        let vectors = face.points.map(|v| sub(v, point));
        let lengths = vectors.map(norm);
        if lengths
            .iter()
            .any(|v| !v.is_finite() || *v <= body.tolerance)
        {
            return Err("solid containment point touches a boundary".into());
        }
        let numerator = dot(vectors[0], cross(vectors[1], vectors[2]));
        let denominator = lengths[0] * lengths[1] * lengths[2]
            + dot(vectors[0], vectors[1]) * lengths[2]
            + dot(vectors[1], vectors[2]) * lengths[0]
            + dot(vectors[2], vectors[0]) * lengths[1];
        if !numerator.is_finite()
            || !denominator.is_finite()
            || (numerator == 0. && denominator <= 0.)
        {
            return Err("solid winding is numerically ambiguous".into());
        }
        let value = 2. * numerator.atan2(denominator) - compensation;
        let next = angle + value;
        compensation = (next - angle) - value;
        angle = next;
    }
    let winding = angle.abs() / (4. * std::f64::consts::PI);
    if winding <= 1e-6 {
        Ok(false)
    } else if (winding - 1.).abs() <= 1e-6 {
        Ok(true)
    } else {
        Err("Unsupported ambiguous solid winding/containment".into())
    }
}
