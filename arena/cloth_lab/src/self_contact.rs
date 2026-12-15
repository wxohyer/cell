//! Two-sided CPU shell contact for small, fixed-topology deformable fixtures.
//!
//! A spatial hash covers swept AABBs, not only end positions. Movement across
//! an interior feature gets a signed-side test with interpolated witnesses;
//! this is NOT conservative continuous collision detection for rotating or
//! degenerate geometry. Limit speed with substeps. One-ring neighbours are
//! excluded by connectivity, not by proximity in the (possibly folded) rest
//! pose. Thickness here is the *full* minimum separation of two mid-surfaces.
//!
//! All capacities below are per solve. Exceeding any returns an error without
//! moving a vertex, so callers can roll back the whole substep rather than
//! accidentally solving only part of a dense fold.
use glam::{IVec3, Vec3};

const MAX_CELL_VISITS: usize = 256;
const MAX_GRID_ENTRIES: usize = 262_144;
const MAX_BUCKET_PROBES: usize = 2_000_000;
const MAX_PAIRS: usize = 131_072;
const EMPTY: u32 = u32::MAX;
const LOCAL_MASK_WORDS: usize = 8;
const WORD_BITS: usize = u64::BITS as usize;
const LOCAL_MASK_LIMIT: usize = LOCAL_MASK_WORDS * WORD_BITS;
type LocalMaskRow = [u64; LOCAL_MASK_WORDS];

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct ContactStats {
    /// Unique nonlocal swept-AABB pairs passed to the narrow phase.
    pub candidates: usize,
    /// Count of vertex-face pairs that required a projection.
    pub vertex_face: usize,
    /// Count of edge-edge pairs that required a projection.
    pub edge_edge: usize,
    /// Largest displacement applied to one vertex by one projection in metres.
    pub max_correction: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactError {
    InvalidInput,
    BudgetExceeded,
}

#[derive(Clone, Copy)]
struct Bounds {
    lo: Vec3,
    hi: Vec3,
}

impl Bounds {
    fn swept<const N: usize>(ids: [usize; N], x: &[Vec3], prev: &[Vec3]) -> Self {
        let mut lo = x[ids[0]];
        let mut hi = lo;
        for i in ids {
            lo = lo.min(prev[i]).min(x[i]);
            hi = hi.max(prev[i]).max(x[i]);
        }
        Self { lo, hi }
    }

    fn expand(self, delta: f32) -> Self {
        Self {
            lo: self.lo - Vec3::splat(delta),
            hi: self.hi + Vec3::splat(delta),
        }
    }

    fn overlaps(self, rhs: Self) -> bool {
        self.lo.cmple(rhs.hi).all() && rhs.lo.cmple(self.hi).all()
    }

    fn cells(self, inv_cell: f32) -> Result<(IVec3, IVec3), ContactError> {
        let lo = (self.lo * inv_cell).floor();
        let hi = (self.hi * inv_cell).floor();
        // Leave headroom for inclusive integer ranges and bound adversarial
        // displacement before multiplying span components.
        if lo.abs().max(hi.abs()).max_element() > 10_000_000.0 {
            return Err(ContactError::BudgetExceeded);
        }
        let (lo, hi) = (lo.as_ivec3(), hi.as_ivec3());
        let span = hi - lo + IVec3::ONE;
        if span.max_element() > MAX_CELL_VISITS as i32
            || span.x * span.y * span.z > MAX_CELL_VISITS as i32
        {
            return Err(ContactError::BudgetExceeded);
        }
        Ok((lo, hi))
    }
}

struct Entry {
    next: u32,
    id: u32,
    cell: IVec3,
}

struct Grid {
    inv_cell: f32,
    heads: Vec<u32>,
    entries: Vec<Entry>,
    objects: Vec<(Bounds, IVec3)>,
    probes: usize,
}

impl Grid {
    fn hash(&self, c: IVec3) -> usize {
        let h = (c.x as u32).wrapping_mul(73_856_093)
            ^ (c.y as u32).wrapping_mul(19_349_663)
            ^ (c.z as u32).wrapping_mul(83_492_791);
        h as usize & (self.heads.len() - 1)
    }

    fn clear(&mut self) {
        self.heads.fill(EMPTY);
        self.entries.clear();
        self.objects.clear();
    }

    fn add(&mut self, b: Bounds) -> Result<(), ContactError> {
        let (lo, hi) = b.cells(self.inv_cell)?;
        let id = self.objects.len() as u32;
        self.objects.push((b, lo));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    if self.entries.len() >= MAX_GRID_ENTRIES {
                        return Err(ContactError::BudgetExceeded);
                    }
                    let cell = IVec3::new(x, y, z);
                    let bucket = self.hash(cell);
                    let next =
                        std::mem::replace(&mut self.heads[bucket], self.entries.len() as u32);
                    self.entries.push(Entry { next, id, cell });
                }
            }
        }
        Ok(())
    }

    fn query(
        &mut self,
        b: Bounds,
        mut visit: impl FnMut(usize) -> Result<(), ContactError>,
    ) -> Result<(), ContactError> {
        let (lo, hi) = b.cells(self.inv_cell)?;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let cell = IVec3::new(x, y, z);
                    let mut head = self.heads[self.hash(cell)];
                    while head != EMPTY {
                        self.probes += 1;
                        if self.probes > MAX_BUCKET_PROBES {
                            return Err(ContactError::BudgetExceeded);
                        }
                        let entry = &self.entries[head as usize];
                        head = entry.next;
                        if entry.cell != cell {
                            continue;
                        }
                        let id = entry.id as usize;
                        let (bounds, other_lo) = self.objects[id];
                        // Both boxes can cover many cells: visit a pair exactly
                        // once, in the first cell of their common range.
                        if cell == lo.max(other_lo) && bounds.overlaps(b) {
                            visit(id)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Bucket {
    heads: [u32; 2],
    // Count both bodies and hash aliases, exactly as the original bucket
    // traversal did. This logical cost is independent of scanned entries.
    entries: u32,
}

impl Bucket {
    const EMPTY: Self = Self {
        heads: [EMPTY; 2],
        entries: 0,
    };
}

struct CrossGrid {
    inv_cell: f32,
    buckets: Vec<Bucket>,
    entries: Vec<Entry>,
    objects: Vec<(Bounds, IVec3)>,
    probes: usize,
}

impl CrossGrid {
    fn hash(&self, c: IVec3) -> usize {
        let h = (c.x as u32).wrapping_mul(73_856_093)
            ^ (c.y as u32).wrapping_mul(19_349_663)
            ^ (c.z as u32).wrapping_mul(83_492_791);
        h as usize & (self.buckets.len() - 1)
    }

    fn clear(&mut self) {
        self.buckets.fill(Bucket::EMPTY);
        self.entries.clear();
        self.objects.clear();
    }

    fn add(&mut self, b: Bounds, body: usize) -> Result<(), ContactError> {
        let (lo, hi) = b.cells(self.inv_cell)?;
        let id = self.objects.len() as u32;
        self.objects.push((b, lo));
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    if self.entries.len() >= MAX_GRID_ENTRIES {
                        return Err(ContactError::BudgetExceeded);
                    }
                    let cell = IVec3::new(x, y, z);
                    let bucket_id = self.hash(cell);
                    let bucket = &mut self.buckets[bucket_id];
                    let next =
                        std::mem::replace(&mut bucket.heads[body], self.entries.len() as u32);
                    bucket.entries += 1;
                    self.entries.push(Entry { next, id, cell });
                }
            }
        }
        Ok(())
    }

    fn query(
        &mut self,
        b: Bounds,
        body: usize,
        mut visit: impl FnMut(usize) -> Result<(), ContactError>,
    ) -> Result<(), ContactError> {
        let (lo, hi) = b.cells(self.inv_cell)?;
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    let cell = IVec3::new(x, y, z);
                    let bucket = self.buckets[self.hash(cell)];
                    self.probes += bucket.entries as usize;
                    if self.probes > MAX_BUCKET_PROBES {
                        return Err(ContactError::BudgetExceeded);
                    }
                    // Reverse insertion order within the selected body is
                    // exactly the original order with same-body hits removed.
                    let mut head = bucket.heads[body];
                    while head != EMPTY {
                        let entry = &self.entries[head as usize];
                        head = entry.next;
                        if entry.cell != cell {
                            continue;
                        }
                        let id = entry.id as usize;
                        let (bounds, other_lo) = self.objects[id];
                        // Both boxes can cover many cells: visit a pair exactly
                        // once, in the first cell of their common range.
                        if cell == lo.max(other_lo) && bounds.overlaps(b) {
                            visit(id)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

// Fold keeps the original compact grid and per-entry traversal. A second
// body is reserved only for cross-surface datasets; it never bloats Fold.
enum GridMode {
    Single(Grid),
    Cross { grid: CrossGrid, split: usize },
}

#[derive(Clone, Copy)]
enum Pair {
    VertexFace(usize, usize),
    EdgeEdge(usize, usize),
}

fn one_ring_mask(neighbours: &[Vec<usize>]) -> Vec<LocalMaskRow> {
    if neighbours.len() > LOCAL_MASK_LIMIT {
        return Vec::new();
    }
    neighbours
        .iter()
        .enumerate()
        .map(|(i, near)| {
            let mut row = [0; LOCAL_MASK_WORDS];
            for j in std::iter::once(i).chain(near.iter().copied()) {
                row[j / WORD_BITS] |= 1 << (j % WORD_BITS);
            }
            row
        })
        .collect()
}

#[inline]
fn one_ring_local(mask: &[LocalMaskRow], neighbours: &[Vec<usize>], i: usize, j: usize) -> bool {
    if mask.is_empty() {
        i == j || neighbours[i].contains(&j)
    } else {
        mask[i][j / WORD_BITS] & (1 << (j % WORD_BITS)) != 0
    }
}

pub struct Contact {
    faces: Vec<[usize; 3]>,
    edges: Vec<[usize; 2]>,
    neighbours: Vec<Vec<usize>>,
    // Small single-surface meshes query one-ring membership repeatedly in
    // broadphase. Cache only that predicate, not pairs or traversal order.
    local_mask: Vec<LocalMaskRow>,
    vertices: Vec<usize>,
    gap: f32,
    grid: GridMode,
    pairs: Vec<Pair>,
    overflows: u32,
}

impl Contact {
    /// Accepts an indexed triangle sheet in metres. Invalid mesh indices or
    /// a nonpositive gap are reported by solve, without indexing bad data.
    pub fn new(triangles: &[[u32; 3]], rest: &[Vec3], thickness: f32) -> Self {
        Self::build(triangles, rest, thickness, true)
    }

    fn build(triangles: &[[u32; 3]], rest: &[Vec3], thickness: f32, cache_one_ring: bool) -> Self {
        let mut neighbours = vec![Vec::new(); rest.len()];
        let mut edges = Vec::with_capacity(triangles.len() * 3);
        let mut faces = Vec::with_capacity(triangles.len());
        let mut valid = rest.iter().all(|p| p.is_finite());
        for t in triangles {
            let [a, b, c] = t.map(|v| v as usize);
            if a.max(b).max(c) >= rest.len() || a == b || b == c || c == a {
                valid = false;
                break;
            }
            faces.push([a, b, c]);
            for (i, j) in [(a, b), (b, c), (c, a)] {
                edges.push([i.min(j), i.max(j)]);
            }
        }
        edges.sort_unstable();
        edges.dedup();
        let mut lengths = Vec::with_capacity(edges.len());
        for &[a, b] in &edges {
            neighbours[a].push(b);
            neighbours[b].push(a);
            lengths.push(rest[a].distance(rest[b]));
        }
        lengths.sort_unstable_by(f32::total_cmp);
        let size = lengths.get(lengths.len() / 2).copied().unwrap_or(0.0);
        let cell = (1.25 * size).max(2.0 * thickness).max(1e-5);
        let buckets = (4 * edges.len().min(MAX_GRID_ENTRIES))
            .max(64)
            .next_power_of_two();
        let local_mask = if cache_one_ring {
            one_ring_mask(&neighbours)
        } else {
            Vec::new()
        };
        Self {
            faces,
            edges,
            neighbours,
            local_mask,
            vertices: (0..rest.len()).collect(),
            gap: if valid { thickness } else { 0.0 },
            grid: GridMode::Single(Grid {
                inv_cell: cell.recip(),
                heads: vec![EMPTY; buckets],
                entries: Vec::new(),
                objects: Vec::new(),
                probes: 0,
            }),
            pairs: Vec::new(),
            overflows: 0,
        }
    }

    /// Collect only pairs between two distinct surfaces of a combined mesh.
    /// Each face must have all three vertices in the same body. Particles
    /// absent from the surface triangles (e.g. tetrahedral interior) do not
    /// generate vertex-face candidates. A bad partition fails before solving.
    pub(crate) fn between_bodies(
        triangles: &[[u32; 3]],
        rest: &[Vec3],
        split: usize,
        thickness: f32,
    ) -> Self {
        let mut contact = Self::build(triangles, rest, thickness, false);
        if split == 0
            || split >= rest.len()
            || contact
                .faces
                .iter()
                .any(|&[a, b, c]| (a < split) != (b < split) || (a < split) != (c < split))
            || !contact.faces.iter().any(|face| face[0] < split)
            || !contact.faces.iter().any(|face| face[0] >= split)
        {
            contact.gap = 0.0;
        }
        let mut on_surface = vec![false; rest.len()];
        for face in &contact.faces {
            for &i in face {
                on_surface[i] = true;
            }
        }
        contact.vertices.retain(|&i| on_surface[i]);
        let GridMode::Single(original) = &contact.grid else {
            unreachable!("build constructs the single-body grid first");
        };
        contact.grid = GridMode::Cross {
            grid: CrossGrid {
                inv_cell: original.inv_cell,
                buckets: vec![Bucket::EMPTY; original.heads.len()],
                entries: Vec::new(),
                objects: Vec::new(),
                probes: 0,
            },
            split,
        };
        contact
    }

    pub fn overflows(&self) -> u32 {
        self.overflows
    }

    fn gather(&mut self, x: &[Vec3], prev: &[Vec3]) -> Result<(), ContactError> {
        let pairs = &mut self.pairs;
        pairs.clear();
        let mut push = |pair| {
            if pairs.len() >= MAX_PAIRS {
                return Err(ContactError::BudgetExceeded);
            }
            pairs.push(pair);
            Ok(())
        };
        let gap = self.gap;
        match &mut self.grid {
            GridMode::Single(grid) => {
                let neighbours = &self.neighbours;
                let mask = &self.local_mask;
                let local = |i: usize, j: usize| one_ring_local(mask, neighbours, i, j);
                grid.probes = 0;
                grid.clear();
                for &i in &self.vertices {
                    grid.add(Bounds::swept([i], x, prev))?;
                }
                for (f, &face) in self.faces.iter().enumerate() {
                    grid.query(Bounds::swept(face, x, prev).expand(gap), |vertex| {
                        let i = self.vertices[vertex];
                        if !face.iter().any(|&j| local(i, j)) {
                            push(Pair::VertexFace(i, f))?;
                        }
                        Ok(())
                    })?;
                }
                grid.clear();
                let edges = &self.edges;
                for (i, &edge) in edges.iter().enumerate() {
                    let b = Bounds::swept(edge, x, prev);
                    grid.query(b.expand(gap), |j| {
                        if !edge.iter().any(|&a| edges[j].iter().any(|&b| local(a, b))) {
                            push(Pair::EdgeEdge(j, i))?;
                        }
                        Ok(())
                    })?;
                    // Query before inserting to generate each pair once.
                    grid.add(b)?;
                }
            }
            GridMode::Cross { grid, split } => {
                let body = |i: usize| usize::from(i >= *split);
                grid.probes = 0;
                grid.clear();
                for &i in &self.vertices {
                    grid.add(Bounds::swept([i], x, prev), body(i))?;
                }
                for (f, &face) in self.faces.iter().enumerate() {
                    grid.query(
                        Bounds::swept(face, x, prev).expand(gap),
                        1 ^ body(face[0]),
                        |vertex| push(Pair::VertexFace(self.vertices[vertex], f)),
                    )?;
                }
                grid.clear();
                for (i, &edge) in self.edges.iter().enumerate() {
                    let b = Bounds::swept(edge, x, prev);
                    grid.query(b.expand(gap), 1 ^ body(edge[0]), |j| {
                        push(Pair::EdgeEdge(j, i))
                    })?;
                    grid.add(b, body(edge[0]))?;
                }
            }
        }
        Ok(())
    }

    /// Project one deterministic Gauss-Seidel pass. A zero inverse mass
    /// keeps the corresponding particle pinned.
    pub fn solve(
        &mut self,
        x: &mut [Vec3],
        prev: &[Vec3],
        inv_mass: &[f32],
    ) -> Result<ContactStats, ContactError> {
        if x.len() != self.neighbours.len()
            || x.len() != prev.len()
            || x.len() != inv_mass.len()
            || !self.gap.is_finite()
            || self.gap <= 0.0
            || !x.iter().chain(prev).all(|p| p.is_finite())
            || !inv_mass.iter().all(|&m| m.is_finite() && m >= 0.0)
        {
            return Err(ContactError::InvalidInput);
        }
        if let Err(error) = self.gather(x, prev) {
            self.overflows = self.overflows.saturating_add(1);
            return Err(error);
        }
        let mut stats = ContactStats {
            candidates: self.pairs.len(),
            ..ContactStats::default()
        };
        for &pair in &self.pairs {
            let (ids, weights, fallback) = match pair {
                Pair::VertexFace(i, f) => {
                    let [a, b, c] = self.faces[f];
                    let Some(bary) = barycentric(x[i], x[a], x[b], x[c]) else {
                        continue;
                    };
                    let normal = (x[b] - x[a]).cross(x[c] - x[a]).normalize_or_zero();
                    ([i, a, b, c], [1.0, -bary.x, -bary.y, -bary.z], normal)
                }
                Pair::EdgeEdge(i, j) => {
                    let [a, b] = self.edges[i];
                    let [c, d] = self.edges[j];
                    let Some((s, t)) = segment_parameters(x[a], x[b], x[c], x[d]) else {
                        continue;
                    };
                    let normal = (x[b] - x[a]).cross(x[d] - x[c]).normalize_or_zero();
                    ([a, b, c, d], [1.0 - s, s, t - 1.0, -t], normal)
                }
            };
            let delta = weighted(ids, weights, x);
            let old = weighted(ids, weights, prev);
            let mut dir = delta.try_normalize().unwrap_or(fallback);
            let mut gap_now = delta.length();
            // Keep the original side only when the swept witness goes
            // through zero. A grazing slide around a free edge must be able
            // to change sides without being glued back onto the old face.
            if old.dot(delta) < 0.0 {
                let v = old - delta;
                let time = (old.dot(v) / v.length_squared()).clamp(0.0, 1.0);
                if (old - v * time).length_squared() <= (0.25 * self.gap).powi(2) {
                    dir = -dir;
                    gap_now = -gap_now;
                }
            } else if gap_now <= 1e-7 {
                dir = old.try_normalize().unwrap_or(fallback);
            }
            if gap_now >= self.gap || dir == Vec3::ZERO {
                continue;
            }
            let mut denominator = 0.0;
            for k in 0..4 {
                denominator += inv_mass[ids[k]] * weights[k] * weights[k];
            }
            if denominator <= f32::MIN_POSITIVE {
                continue;
            }
            let correction = dir * ((self.gap - gap_now) / denominator);
            for k in 0..4 {
                let displacement = correction * (inv_mass[ids[k]] * weights[k]);
                x[ids[k]] += displacement;
                stats.max_correction = stats.max_correction.max(displacement.length());
            }
            match pair {
                Pair::VertexFace(..) => stats.vertex_face += 1,
                Pair::EdgeEdge(..) => stats.edge_edge += 1,
            }
        }
        Ok(stats)
    }
}

fn weighted(ids: [usize; 4], weights: [f32; 4], x: &[Vec3]) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for k in 0..4 {
        sum += weights[k] * x[ids[k]];
    }
    sum
}

/// Closest point on a nondegenerate triangle; includes boundary features.
fn barycentric(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<Vec3> {
    let ab = b - a;
    let ac = c - a;
    if ab.cross(ac).length_squared() <= 1e-18 {
        return None;
    }
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return Some(Vec3::X);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return Some(Vec3::Y);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return Some(Vec3::new(1.0 - v, v, 0.0));
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return Some(Vec3::Z);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return Some(Vec3::new(1.0 - w, 0.0, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return Some(Vec3::new(0.0, 1.0 - w, w));
    }
    let inv = (va + vb + vc).recip();
    Some(Vec3::new(va, vb, vc) * inv)
}

/// Closest interior witnesses of two nonparallel segments. Endpoint-region
/// contacts are represented by vertex-face pairs, avoiding double penalties.
fn segment_parameters(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> Option<(f32, f32)> {
    let u = b - a;
    let v = d - c;
    let w = a - c;
    let uu = u.dot(u);
    let uv = u.dot(v);
    let vv = v.dot(v);
    let det = uu * vv - uv * uv;
    if det <= 1e-7 * uu * vv || det <= 1e-20 {
        return None;
    }
    let s = (uv * v.dot(w) - vv * u.dot(w)) / det;
    let t = (uu * v.dot(w) - uv * u.dot(w)) / det;
    (s > 0.0 && s < 1.0 && t > 0.0 && t < 1.0).then_some((s, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_one_ring_bits_match_vec_membership_including_fallback() {
        for size in [WORD_BITS + 1, LOCAL_MASK_LIMIT, LOCAL_MASK_LIMIT + 1] {
            let neighbours: Vec<Vec<_>> = (0..size)
                .map(|i| {
                    [(i + 1) % size, (i + size - 1) % size, (i + 64) % size]
                        .into_iter()
                        .collect()
                })
                .collect();
            let mask = one_ring_mask(&neighbours);
            assert_eq!(mask.len(), if size <= LOCAL_MASK_LIMIT { size } else { 0 });
            for i in 0..size {
                for j in 0..size {
                    assert_eq!(
                        one_ring_local(&mask, &neighbours, i, j),
                        i == j || neighbours[i].contains(&j),
                        "size={size} i={i} j={j}",
                    );
                }
            }
        }
    }

    const GAP: f32 = 0.018;

    fn fixture() -> [Vec3; 4] {
        [Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::new(0.25, 0.002, 0.25)]
    }

    #[test]
    fn swept_point_preserves_the_previous_side_even_beyond_the_margin() {
        for side in [-1.0, 1.0] {
            let mut prev = fixture();
            prev[3].y = 0.04 * side;
            let mut x = prev;
            x[3].y = -0.05 * side;
            let mut contact = Contact::new(&[[0, 1, 2]], &prev, GAP);
            let stats = contact.solve(&mut x, &prev, &[0.0, 0.0, 0.0, 1.0]).unwrap();
            assert_eq!(stats.vertex_face, 1);
            assert_eq!(stats.candidates, 1);
            assert_eq!(stats.edge_edge, 0);
            assert!((x[3].y - side * GAP).abs() < 1e-6);
            assert_eq!(&x[..3], &prev[..3]);
        }
    }

    #[test]
    fn opposite_layers_share_correction_without_moving_the_mass_center() {
        let mut x = fixture();
        let prev = x;
        let mut contact = Contact::new(&[[0, 1, 2]], &x, GAP);
        let stats = contact.solve(&mut x, &prev, &[1.0; 4]).unwrap();
        let witness = x[0] * 0.5 + (x[1] + x[2]) * 0.25;
        assert!((x[3].distance(witness) - GAP).abs() < 1e-6);
        assert!(x[0].y < 0.0 && x[3].y > prev[3].y);
        let displacement: Vec3 = (0..4).map(|i| x[i] - prev[i]).sum();
        assert!(displacement.length() < 1e-6);
        assert!(stats.max_correction > 0.0);
    }

    #[test]
    fn topology_excludes_one_ring_but_not_other_close_parts() {
        let mut x = fixture();
        let prev = x;
        let mut contact = Contact::new(&[[0, 1, 2], [1, 2, 3]], &x, GAP);
        let stats = contact.solve(&mut x, &prev, &[1.0; 4]).unwrap();
        assert_eq!(stats.candidates, 0);
        assert_eq!(x, prev);
    }

    #[test]
    fn interior_edges_repel_when_no_endpoint_lies_near_a_face() {
        // The thin triangles form a + in projection. All endpoints are far
        // from the opposite primitive, so vertex-face alone is insufficient.
        let prev = [
            -Vec3::X,
            Vec3::X,
            Vec3::new(1.0, 0.0, 0.1),
            Vec3::new(0.0, 0.006, -1.0),
            Vec3::new(0.0, 0.006, 1.0),
            Vec3::new(0.1, 0.006, 1.0),
        ];
        let mut x = prev;
        let mut contact = Contact::new(&[[0, 1, 2], [3, 4, 5]], &x, GAP);
        let stats = contact.solve(&mut x, &prev, &[1.0; 6]).unwrap();
        assert_eq!(stats.vertex_face, 0);
        assert!(stats.edge_edge >= 1);
        assert!((x[3].y + x[4].y - x[0].y - x[1].y) * 0.5 >= GAP - 1e-6);
    }

    #[test]
    fn broadphase_fails_atomically_and_can_recover() {
        let prev = fixture();
        let mut x = prev;
        x[3].x = 2000.0;
        let mut contact = Contact::new(&[[0, 1, 2]], &x, GAP);
        let before = x;
        assert_eq!(
            contact.solve(&mut x, &prev, &[1.0; 4]),
            Err(ContactError::BudgetExceeded)
        );
        assert_eq!(x, before);
        assert_eq!(contact.overflows(), 1);
        x = prev;
        assert_eq!(
            contact.solve(&mut x, &prev, &[1.0; 4]).unwrap().vertex_face,
            1
        );
        assert_eq!(contact.overflows(), 1);
    }

    #[test]
    fn dense_coincident_faces_never_silently_truncate_the_buffer() {
        let mut x = Vec::new();
        let mut faces = Vec::new();
        for i in 0..240 {
            x.extend([Vec3::ZERO, Vec3::X, Vec3::Z]);
            faces.push([i * 3, i * 3 + 1, i * 3 + 2]);
        }
        let prev = x.clone();
        let weights = vec![1.0; x.len()];
        let mut contact = Contact::new(&faces, &x, GAP);
        assert_eq!(
            contact.solve(&mut x, &prev, &weights),
            Err(ContactError::BudgetExceeded)
        );
        assert_eq!(x, prev);
        assert_eq!(contact.overflows(), 1);
    }

    #[test]
    fn cross_body_resolves_surface_and_leaves_interior_particles_out() {
        let prev = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Z,
            Vec3::new(0.2, GAP * 0.25, 0.2),
            Vec3::new(0.8, GAP * 0.25, 0.2),
            Vec3::new(0.2, GAP * 0.25, 0.8),
            Vec3::new(0.3, GAP * 0.1, 0.3),
        ];
        let mut x = prev;
        let mut contact = Contact::between_bodies(&[[0, 1, 2], [3, 4, 5]], &prev, 3, GAP);
        let stats = contact.solve(&mut x, &prev, &[1.0; 7]).unwrap();
        assert!(stats.vertex_face > 0);
        assert_ne!(x[..3], prev[..3]);
        assert_ne!(x[3..6], prev[3..6]);
        assert_eq!(x[6], prev[6]);
    }

    #[test]
    fn cross_body_ignores_same_body_proximity_and_rejects_mixed_faces() {
        let prev = [
            Vec3::ZERO,
            Vec3::X,
            Vec3::Z,
            Vec3::new(0.2, GAP * 0.25, 0.2),
            Vec3::new(0.8, GAP * 0.25, 0.2),
            Vec3::new(0.2, GAP * 0.25, 0.8),
            Vec3::Y,
            Vec3::Y + Vec3::X,
            Vec3::Y + Vec3::Z,
        ];
        let mut x = prev;
        let tris = [[0, 1, 2], [3, 4, 5], [6, 7, 8]];
        let mut contact = Contact::between_bodies(&tris, &prev, 6, GAP);
        assert_eq!(
            contact.solve(&mut x, &prev, &[1.0; 9]).unwrap().candidates,
            0
        );
        assert_eq!(x, prev);
        let mut bad = Contact::between_bodies(&[[0, 1, 6], [6, 7, 8]], &prev, 6, GAP);
        assert_eq!(
            bad.solve(&mut x, &prev, &[1.0; 9]),
            Err(ContactError::InvalidInput)
        );
        assert_eq!(x, prev);
    }

    #[test]
    fn body_filters_keep_lifo_pair_order_and_charge_original_bucket_probes() {
        let mut grid = CrossGrid {
            inv_cell: 1.0,
            buckets: vec![Bucket::EMPTY; 64],
            entries: Vec::new(),
            objects: Vec::new(),
            probes: 0,
        };
        let bounds = |a: f32, b: f32| Bounds {
            lo: a * Vec3::X,
            hi: b * Vec3::X,
        };
        assert_eq!(grid.hash(IVec3::ZERO), grid.hash(IVec3::new(64, 0, 0)));
        let sweep = bounds(-1.0, 1.1);
        // id 2 hashes into cell x=0's bucket but is outside the query.
        // id 3 is never visited before ids 0/1 (earlier overlap cell).
        for (body, object) in [
            (0, sweep),
            (1, sweep),
            (1, bounds(64.0, 64.0)),
            (1, bounds(0.4, 1.0)),
            (1, bounds(-0.9, 1.0)),
        ] {
            grid.add(object, body).unwrap();
        }
        let mut hits = vec![];
        grid.query(sweep, 1, |i| {
            hits.push(i);
            Ok(())
        })
        .unwrap();
        assert_eq!(hits, [4, 1, 3]); // same-cell LIFO; no duplicate, no alias
        assert_eq!(grid.probes, 12); // original bucket populations 3 + 5 + 4
        hits.clear();
        grid.query(sweep, 0, |i| {
            hits.push(i);
            Ok(())
        })
        .unwrap();
        assert_eq!(hits, [0]);
        assert_eq!(grid.probes, 24); // the omitted body still costs probes

        grid.clear();
        grid.add(bounds(0.0, 0.0), 0).unwrap();
        grid.probes = MAX_BUCKET_PROBES - 1;
        let never = |_| panic!("opposite body chain is empty");
        grid.query(bounds(0.0, 0.0), 1, never).unwrap();
        assert_eq!(grid.probes, MAX_BUCKET_PROBES);
        assert_eq!(
            grid.query(bounds(0.0, 0.0), 1, never),
            Err(ContactError::BudgetExceeded)
        );
    }

    #[test]
    fn invalid_mesh_or_nonfinite_input_is_not_a_budget_overflow() {
        let mut x = fixture();
        let prev = x;
        let mut contact = Contact::new(&[[0, 1, 99]], &x, GAP);
        assert_eq!(
            contact.solve(&mut x, &prev, &[1.0; 4]),
            Err(ContactError::InvalidInput)
        );
        let mut contact = Contact::new(&[[0, 1, 2]], &x, GAP);
        x[3].y = f32::NAN;
        assert_eq!(
            contact.solve(&mut x, &prev, &[1.0; 4]),
            Err(ContactError::InvalidInput)
        );
        assert_eq!(contact.overflows(), 0);
    }
}
