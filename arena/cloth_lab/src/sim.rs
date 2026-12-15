//! Fixed-step CPU reference, y-up in metres, SI mass and time.
use crate::self_contact::{Contact, ContactStats};
use glam::Vec3;

mod airbag;
mod coupled;
mod crumple;
mod floor_drop;
mod jelly_press;
mod sewn;
pub use coupled::{COUPLED_HALF_EXTENT, COUPLED_RAIL_Y, COUPLED_SIDE};
pub use crumple::{CRUMPLE_SIDE, CrumpleJaw};
pub use floor_drop::FLOOR_DROP_SIDE;
pub use jelly_press::{JELLY_PLATEN_HALF_EXTENT, JELLY_PLATEN_THICKNESS};
pub use sewn::{
    CapsulePose, SEWN_CAPSULE_HALF_SEGMENT, SEWN_CAPSULE_RADIUS, SEWN_HALF_WIDTH, SEWN_RAIL_Y,
    SEWN_SHEET_HEIGHT, SEWN_SIDE, SewnSeamMetrics,
};
pub const AIRBAG_MIN_TARGET: f32 = 0.60;
pub const AIRBAG_MAX_TARGET: f32 = 1.45;

pub const FLOOR_Y: f32 = 0.0;
pub const SPHERE_CENTER: Vec3 = Vec3::new(0.0, 0.94, 0.0);
pub const SPHERE_RADIUS: f32 = 0.77;
pub const CLOTH_SIDE: usize = 33;
pub const FOLD_SIDE: usize = 17;
pub const FOLD_THICKNESS: f32 = 0.018;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    Drape,
    Jelly,
    Fold,
    Airbag,
    Coupled,
    Sewn,
    Crumple,
    FloorDrop,
}

impl Preset {
    pub(crate) fn sheet_side(self) -> Option<usize> {
        match self {
            Self::Drape => Some(CLOTH_SIDE),
            Self::Fold => Some(FOLD_SIDE),
            Self::Coupled => Some(COUPLED_SIDE),
            Self::Sewn => Some(SEWN_SIDE),
            Self::Crumple => Some(CRUMPLE_SIDE),
            Self::FloorDrop => Some(FLOOR_DROP_SIDE),
            Self::Jelly | Self::Airbag => None,
        }
    }
}

/// Illustrative material presets with distinct stiffness and friction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fabric {
    #[default]
    Satin,
    Cotton,
}

struct FabricParams {
    density: f32,
    warp: f32,
    weft: f32,
    shear: f32,
    bend_proxy: f32,
    friction: f32,
}

impl Fabric {
    fn params(self) -> FabricParams {
        match self {
            Self::Satin => FabricParams {
                density: 0.26,
                warp: 950.0,
                weft: 760.0,
                shear: 115.0,
                bend_proxy: 22.0,
                friction: 0.58,
            },
            Self::Cotton => FabricParams {
                density: 0.32,
                warp: 1250.0,
                weft: 1100.0,
                shear: 175.0,
                bend_proxy: 125.0,
                friction: 0.72,
            },
        }
    }
}

// The shell has a 9 mm collision margin (also covers triangle chord error on
// the 33x33 test grid). The sphere projection does not claim CCD.
pub(crate) const SHELL: f32 = 0.009;
const MAX_SUBSTEP: f32 = 1.0 / 240.0;

/// One scalar XPBD constraint. Lambda is accumulated only inside a substep.
#[derive(Clone)]
struct Edge {
    i: usize,
    j: usize,
    rest: f32,
    compliance: f32,
    lambda: f32,
}

impl Edge {
    fn solve(&mut self, x: &mut [Vec3], w: &[f32], inv_h2: f32) {
        let diff = x[self.i] - x[self.j];
        let len = diff.length();
        if len < 1e-8 {
            return;
        }
        let alpha = self.compliance * inv_h2;
        let dl = (self.rest - len - alpha * self.lambda) / (w[self.i] + w[self.j] + alpha);
        self.lambda += dl;
        let correction = diff * (dl / len);
        x[self.i] += w[self.i] * correction;
        x[self.j] -= w[self.j] * correction;
    }
}

fn volume([a, b, c, d]: [Vec3; 4]) -> f32 {
    (b - a).dot((c - a).cross(d - a)) / 6.0
}

/// Closed gas pressure would preserve only total volume. Each cell here has
/// a signed local constraint with energy K * V0 * (V / V0 - 1)^2 / 2.
struct Tet {
    ids: [usize; 4],
    rest: f32,
    lambda: f32,
}

impl Tet {
    fn solve(&mut self, x: &mut [Vec3], w: &[f32], inv_h2: f32) {
        const BULK_MODULUS: f32 = 120_000.0;
        let [a, b, c, d] = self.ids.map(|i| x[i]);
        let (ab, ac, ad) = (b - a, c - a, d - a);
        let gb = ac.cross(ad) / 6.0;
        let gc = ad.cross(ab) / 6.0;
        let gd = ab.cross(ac) / 6.0;
        let grads = [-(gb + gc + gd), gb, gc, gd];
        // C = V - V0. Use V0 / K, not a resolution-dependent global alpha.
        let alpha = self.rest * inv_h2 / BULK_MODULUS;
        let mut denom = alpha;
        for (i, g) in self.ids.into_iter().zip(grads) {
            denom += w[i] * g.length_squared();
        }
        let dl = (self.rest - ab.dot(gb) - alpha * self.lambda) / denom;
        self.lambda += dl;
        for (i, g) in self.ids.into_iter().zip(grads) {
            x[i] += (dl * w[i]) * g;
        }
    }
}

pub struct Simulation {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    preset: Preset,
    fabric: Fabric,
    velocity: Vec<Vec3>,
    prev: Vec<Vec3>,
    accepted: Vec<Vec3>,
    inv_mass: Vec<f32>,
    edges: Vec<Edge>,
    tets: Vec<Tet>,
    grab: Option<(usize, Vec3)>,
    rollbacks: u32,
    self_contact: Option<Contact>,
    airbag: Option<airbag::Airbag>,
    time: f64,
    collider_enabled: bool,
    jelly_press_enabled: bool,
    peak_candidates: usize,
    contact_projections: u64,
}

impl Simulation {
    pub fn new(preset: Preset) -> Self {
        Self::with_fabric(preset, Fabric::default())
    }

    pub fn with_fabric(preset: Preset, fabric: Fabric) -> Self {
        Self::with_self_contact(preset, fabric, true)
    }

    pub fn with_self_contact(preset: Preset, fabric: Fabric, enable_contact: bool) -> Self {
        let mut sim = Self {
            preset,
            fabric,
            positions: Vec::new(),
            triangles: Vec::new(),
            velocity: Vec::new(),
            prev: Vec::new(),
            accepted: Vec::new(),
            inv_mass: Vec::new(),
            edges: Vec::new(),
            tets: Vec::new(),
            grab: None,
            rollbacks: 0,
            self_contact: None,
            airbag: None,
            time: 0.0,
            collider_enabled: preset == Preset::Sewn,
            jelly_press_enabled: false,
            peak_candidates: 0,
            contact_projections: 0,
        };
        match preset {
            Preset::Drape => sim.sheet(CLOTH_SIDE),
            Preset::Jelly => sim.jelly(),
            Preset::Airbag => sim.airbag(),
            Preset::Coupled => sim.coupled(enable_contact),
            Preset::Sewn => sim.sewn(enable_contact),
            Preset::Crumple => sim.crumple(enable_contact),
            Preset::FloorDrop => sim.floor_drop(enable_contact),
            Preset::Fold => {
                sim.sheet(FOLD_SIDE);
                if enable_contact {
                    sim.self_contact =
                        Some(Contact::new(&sim.triangles, &sim.positions, FOLD_THICKNESS));
                }
                sim.fold_sheet();
            }
        }
        sim.velocity.resize(sim.positions.len(), Vec3::ZERO);
        sim.prev.clone_from(&sim.positions);
        sim.accepted.clone_from(&sim.positions);
        sim
    }

    pub fn preset(&self) -> Preset {
        self.preset
    }

    pub fn fabric(&self) -> Fabric {
        self.fabric
    }

    pub fn reset(&mut self) {
        let pressure = self.pressure_target();
        let jelly_press_enabled = self.jelly_press_enabled;
        let collider_enabled = self.collider_enabled;
        *self = Self::with_self_contact(self.preset, self.fabric, self.self_contact.is_some());
        self.collider_enabled = collider_enabled;
        self.jelly_press_enabled = jelly_press_enabled;
        if let Some(target) = pressure {
            self.set_pressure_target(target);
        }
    }

    pub fn self_contact_enabled(&self) -> bool {
        matches!(
            self.preset,
            Preset::Fold | Preset::Sewn | Preset::Crumple | Preset::FloorDrop
        ) && self.self_contact.is_some()
    }

    pub fn capsule_pose(&self) -> Option<CapsulePose> {
        (self.preset == Preset::Sewn).then(|| sewn::capsule_pose_at(self.time))
    }

    pub fn collider_enabled(&self) -> bool {
        self.preset == Preset::Sewn && self.collider_enabled
    }

    pub fn set_collider_enabled(&mut self, enabled: bool) -> bool {
        if self.preset != Preset::Sewn {
            return false;
        }
        self.collider_enabled = enabled;
        true
    }

    pub fn coupling_enabled(&self) -> bool {
        self.preset == Preset::Coupled && self.self_contact.is_some()
    }

    /// Height of the centre cloth point and arithmetic mean of jelly node heights.
    pub fn coupled_heights(&self) -> Option<(f32, f32)> {
        if self.preset != Preset::Coupled {
            return None;
        }
        let cloth_nodes = COUPLED_SIDE * COUPLED_SIDE;
        let middle = COUPLED_SIDE / 2;
        let cloth_y = self.positions.get(middle * COUPLED_SIDE + middle)?.y;
        let jelly = self.positions.get(cloth_nodes..)?;
        (!jelly.is_empty()).then(|| {
            (
                cloth_y,
                jelly.iter().map(|p| p.y).sum::<f32>() / jelly.len() as f32,
            )
        })
    }

    pub fn pressure_target(&self) -> Option<f32> {
        self.airbag.as_ref().map(airbag::Airbag::target_ratio)
    }

    /// Dimensionless target volume / rest volume, not a pressure in pascals.
    pub fn set_pressure_target(&mut self, target: f32) -> bool {
        if let Some(shell) = &mut self.airbag
            && (AIRBAG_MIN_TARGET..=AIRBAG_MAX_TARGET).contains(&target)
        {
            shell.set_target_ratio(target);
            true
        } else {
            false
        }
    }

    pub fn is_pinned(&self, vertex: usize) -> bool {
        self.inv_mass.get(vertex) == Some(&0.0)
    }

    pub fn self_contact_metrics(&self) -> (usize, u64, u32) {
        (
            self.peak_candidates,
            self.contact_projections,
            self.self_contact.as_ref().map_or(0, Contact::overflows),
        )
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_edges(&self) -> impl Iterator<Item = (usize, usize, f32, f32)> + '_ {
        self.edges.iter().map(|e| (e.i, e.j, e.rest, e.compliance))
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_inverse_masses(&self) -> &[f32] {
        &self.inv_mass
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_velocities(&self) -> &[Vec3] {
        &self.velocity
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_has_grab(&self) -> bool {
        self.grab.is_some()
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_friction(&self) -> f32 {
        self.fabric.params().friction
    }

    #[cfg(feature = "viewer")]
    pub(crate) fn gpu_reorder_edges(&mut self, order: &[usize]) {
        self.edges = order.iter().map(|&i| self.edges[i].clone()).collect();
    }

    pub fn set_grab(&mut self, grab: Option<(usize, Vec3)>) {
        self.grab = grab.filter(|&(i, target)| {
            i < self.positions.len() && !self.is_pinned(i) && target.is_finite()
        });
    }

    pub fn rollbacks(&self) -> u32 {
        self.rollbacks
    }

    pub fn volume_ratio(&self) -> Option<f32> {
        if let Some(shell) = &self.airbag {
            return Some(shell.volume_ratio(&self.positions));
        }
        if self.tets.is_empty() {
            return None;
        }
        let rest: f32 = self.tets.iter().map(|t| t.rest).sum();
        let current: f32 = self
            .tets
            .iter()
            .map(|t| volume(t.ids.map(|i| self.positions[i])))
            .sum();
        Some(current / rest)
    }

    /// Advance one fixed 1/60 s tick, or a bounded number of smaller steps.
    /// Bad time input is ignored. Bad numerical states roll back atomically to
    /// the previous accepted tick; velocity and the grab are discarded.
    pub fn step(&mut self, dt: f32) {
        if !(1e-6..=0.1).contains(&dt) {
            return;
        }
        let steps = (dt / MAX_SUBSTEP).ceil() as usize;
        let h = dt / steps as f32;
        let end = self.time + f64::from(dt);
        for i in 0..steps {
            let at = self.time + f64::from(h) * i as f64;
            let next = if i + 1 == steps {
                end
            } else {
                at + f64::from(h)
            };
            if self.positions.len() != self.accepted.len() || !self.advance(h, at, next) {
                self.positions.clone_from(&self.accepted);
                self.velocity.fill(Vec3::ZERO);
                self.grab = None;
                self.rollbacks = self.rollbacks.saturating_add(1);
                return;
            }
        }
        self.accepted.copy_from_slice(&self.positions);
        self.time = end;
    }

    fn advance(&mut self, h: f32, at: f64, next: f64) -> bool {
        let inv_h2 = 1.0 / (h * h);
        let cloth_count = self.preset.sheet_side().map_or(0, |side| side * side);
        let all_cloth = matches!(self.preset, Preset::Airbag | Preset::Sewn);
        let cloth_vertex = |i: usize| i < cloth_count || all_cloth;
        let capsule = self
            .collider_enabled()
            .then(|| (sewn::capsule_pose_at(next), sewn::capsule_pose_at(at)));
        let sphere = self.preset == Preset::Drape;
        let jaws = (self.preset == Preset::Crumple)
            .then(|| (crumple::jaws_at(next), crumple::pad_y_at(next)));
        let platen = self
            .jelly_press_enabled
            .then(|| jelly_press::platen_y(next));
        let fabric_friction = self.fabric.params().friction;
        let floor_friction = if self.preset == Preset::FloorDrop {
            floor_drop::FLOOR_DROP_FRICTION
        } else {
            0.32
        };
        let cloth_damping = 1.0 / (1.0 + h * 0.65);
        let solid_damping = 1.0 / (1.0 + h * 0.95);
        self.prev.copy_from_slice(&self.positions);
        for (i, (p, v)) in self
            .positions
            .iter_mut()
            .zip(&mut self.velocity)
            .enumerate()
        {
            if self.inv_mass[i] == 0.0 {
                *v = Vec3::ZERO;
                continue;
            }
            v.y -= 9.81 * h;
            if self.preset == Preset::FloorDrop {
                floor_drop::air_drag(&self.prev, i, v, h, self.fabric);
            }
            *v *= if cloth_vertex(i) {
                cloth_damping
            } else {
                solid_damping
            };
            *p += h * *v;
        }
        for edge in &mut self.edges {
            edge.lambda = 0.0;
        }
        for tet in &mut self.tets {
            tet.lambda = 0.0;
        }
        if let Some(shell) = &mut self.airbag {
            shell.begin_substep();
        }
        // Limit kinematic motion per substep, not per solver iteration.
        let grab = self.grab.map(|(i, target)| {
            (
                i,
                self.prev[i] + (target - self.prev[i]).clamp_length_max(3.0 * h),
            )
        });
        let iterations = if matches!(self.preset, Preset::Drape | Preset::Fold) {
            3
        } else {
            4
        };
        for _ in 0..iterations {
            for edge in &mut self.edges {
                edge.solve(&mut self.positions, &self.inv_mass, inv_h2);
            }
            for tet in &mut self.tets {
                tet.solve(&mut self.positions, &self.inv_mass, inv_h2);
            }
            if let Some(shell) = &mut self.airbag {
                shell.solve(&mut self.positions, &self.inv_mass, inv_h2);
            }
            if let Some((i, pos)) = grab {
                self.positions[i] = pos;
            }
            for (i, (p, &old)) in self.positions.iter_mut().zip(&self.prev).enumerate() {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                if sphere {
                    let d = *p - SPHERE_CENTER;
                    let radius = SPHERE_RADIUS + SHELL;
                    if d.length_squared() < radius * radius {
                        let normal = d.try_normalize().unwrap_or(Vec3::Y);
                        contact(p, old, normal, radius - d.length(), fabric_friction);
                    }
                }
                if let Some((pose, prev)) = capsule {
                    sewn::project_capsule(p, old, pose, prev);
                }
                if let Some(y) = platen {
                    jelly_press::project_platen(p, old, y);
                }
                if let Some((jaws, pad_y)) = &jaws {
                    crumple::project_jaws(p, old, jaws, *pad_y);
                }
                let depth = FLOOR_Y + if cloth_vertex(i) { SHELL } else { 0.0 } - p.y;
                if depth > 0.0 {
                    contact(p, old, Vec3::Y, depth, floor_friction);
                }
            }
        }
        if let Some(contact_solver) = &mut self.self_contact {
            let Ok(ContactStats {
                candidates,
                vertex_face,
                edge_edge,
                ..
            }) = contact_solver.solve(&mut self.positions, &self.prev, &self.inv_mass)
            else {
                return false;
            };
            self.peak_candidates = self.peak_candidates.max(candidates);
            self.contact_projections = self
                .contact_projections
                .saturating_add((vertex_face + edge_edge) as u64);
            // Restore the unilateral floor after an inter-layer correction.
            for (i, (p, &old)) in self.positions.iter_mut().zip(&self.prev).enumerate() {
                if self.inv_mass[i] == 0.0 {
                    continue;
                }
                if let Some((pose, prev)) = capsule {
                    sewn::project_capsule(p, old, pose, prev);
                }
                if let Some((jaws, pad_y)) = &jaws {
                    crumple::project_jaws(p, old, jaws, *pad_y);
                }
                let depth = FLOOR_Y + if cloth_vertex(i) { SHELL } else { 0.0 } - p.y;
                if depth > 0.0 {
                    contact(p, old, Vec3::Y, depth, floor_friction);
                }
            }
        }
        for ((&p, &old), v) in self
            .positions
            .iter()
            .zip(&self.prev)
            .zip(&mut self.velocity)
        {
            *v = (p - old) / h;
            if !p.is_finite() || !v.is_finite() {
                return false;
            }
        }
        // XPBD volume alone is not an inversion barrier. Refuse a step that
        // still has an inverted or collapsed element at the end of a substep.
        self.tets
            .iter()
            .all(|t| volume(t.ids.map(|i| self.positions[i])) > t.rest * 1e-4)
            && self
                .airbag
                .as_ref()
                .is_none_or(|shell| shell.is_valid(&self.positions))
    }

    fn add_edge(&mut self, i: usize, j: usize, rest: f32, stiffness: f32) {
        self.edges.push(Edge {
            i,
            j,
            rest,
            compliance: 1.0 / stiffness,
            lambda: 0.0,
        });
    }

    fn sheet(&mut self, n: usize) {
        let dx = 3.1 / (n - 1) as f32;
        let params = self.fabric.params();
        for z in 0..n {
            for x in 0..n {
                let i = x + z * n;
                let px = x as f32 * dx - 1.55;
                let pz = z as f32 * dx - 1.55;
                // Deterministic seed for folds; no random or frame-time forces.
                let y = 2.12 + 0.012 * (4.7 * px + 2.1 * pz).sin() + 0.008 * (5.3 * pz).cos();
                self.positions.push(Vec3::new(px, y, pz));
                let weight = |k| if k == 0 || k == n - 1 { 0.5 } else { 1.0 };
                self.inv_mass
                    .push(1.0 / (params.density * dx * dx * weight(x) * weight(z)));

                // Distinct warp, weft and shear stiffnesses, in N/m. The
                // two-hop chords are an inexpensive bend proxy, not dihedrals.
                if x > 0 {
                    self.add_edge(i - 1, i, dx, params.warp);
                }
                if z > 0 {
                    self.add_edge(i - n, i, dx, params.weft);
                }
                if x >= 2 {
                    self.add_edge(i - 2, i, 2.0 * dx, params.bend_proxy);
                }
                if z >= 2 {
                    self.add_edge(i - 2 * n, i, 2.0 * dx, params.bend_proxy);
                }
                if x > 0 && z > 0 {
                    let diag = dx * std::f32::consts::SQRT_2;
                    self.add_edge(i - n - 1, i, diag, params.shear);
                    self.add_edge(i - n, i - 1, diag, params.shear);
                    let [a, b, c, d] = [i - n - 1, i - n, i - 1, i].map(|id| id as u32);
                    if (x + z) % 2 == 0 {
                        self.triangles.extend([[a, c, d], [a, d, b]]);
                    } else {
                        self.triangles.extend([[a, c, b], [b, c, d]]);
                    }
                }
            }
        }
    }

    fn fold_sheet(&mut self) {
        use std::f32::consts::PI;
        let a = 3.1 / (FOLD_SIDE - 1) as f32;
        let r = (2.0 * a) / PI;
        for p in &mut self.positions {
            let px = p.x;
            let y0 = 0.035 + 0.002 * (5.3 * p.z).cos();
            if px < -a {
                p.y = y0;
            } else if px > a {
                p.x = -px;
                p.y = y0 + 2.0 * r;
            } else {
                let angle = PI * ((px + a) / (2.0 * a));
                p.x = -a + r * angle.sin();
                p.y = y0 + r * (1.0 - angle.cos());
            }
        }
    }

    fn jelly(&mut self) {
        use std::collections::{BTreeMap, BTreeSet};
        const N: usize = 6;
        const NN: usize = N * N;
        const DX: f32 = 1.1 / (N - 1) as f32;
        let mut mass = vec![0.0; N * NN];
        let mut boundary = BTreeMap::new();
        let mut edges = BTreeSet::new();
        for z in 0..N {
            for y in 0..N {
                for x in 0..N {
                    let p = Vec3::new(x as f32, y as f32, z as f32) * DX - Vec3::splat(0.55);
                    // Round only the outside corners of a solid rest lattice.
                    let core = p.clamp(Vec3::splat(-0.35), Vec3::splat(0.35));
                    self.positions
                        .push(core + (p - core).clamp_length_max(0.2) + 1.55 * Vec3::Y);
                }
            }
        }

        for z in 0..N - 1 {
            for y in 0..N - 1 {
                for x in 0..N - 1 {
                    let i = x + N * y + NN * z;
                    // Consistent Freudenthal split around each body diagonal.
                    let ring = [1, 1 + N, N, N + NN, NN, NN + 1, 1];
                    for pair in ring.windows(2) {
                        let ids = [i, i + pair[0], i + pair[1], i + 1 + N + NN];
                        let rest = volume(ids.map(|j| self.positions[j]));
                        assert!(rest > 0.0);
                        self.tets.push(Tet {
                            ids,
                            rest,
                            lambda: 0.0,
                        });
                        for (k, id) in ids.into_iter().enumerate() {
                            mass[id] += 40.0 * rest / 4.0;
                            for &other in &ids[k + 1..] {
                                edges.insert((id.min(other), id.max(other)));
                            }
                        }
                        let [a, b, c, d] = ids.map(|id| id as u32);
                        for face in [[b, c, d], [a, d, c], [a, b, d], [a, c, b]] {
                            let mut key = face;
                            key.sort_unstable();
                            if boundary.remove(&key).is_none() {
                                boundary.insert(key, face);
                            }
                        }
                    }
                }
            }
        }
        self.inv_mass = mass.into_iter().map(|m| 1.0 / m).collect();
        self.triangles = boundary.into_values().collect();
        // Edge network resists shear and deviatoric distortion. This is
        // mesh-dependent and not a continuum Neo-Hookean material model.
        for (i, j) in edges {
            let len = self.positions[i].distance(self.positions[j]);
            self.add_edge(i, j, len, 430.0 * DX / len);
        }
    }
}

/// Project along a unit normal, then apply a displacement-level Coulomb cap.
/// Friction on the sphere's tangent plane can only increase centre distance.
fn contact(p: &mut Vec3, old: Vec3, normal: Vec3, depth: f32, mu: f32) {
    *p += normal * depth;
    let delta = *p - old;
    let tangent = delta - normal * normal.dot(delta);
    *p -= tangent.clamp_length_max(mu * depth);
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn sewn_rejected_tick_does_not_move_capsule_and_reset_preserves_controls() {
        let mut sim = Simulation::with_self_contact(Preset::Sewn, Fabric::Satin, false);
        assert!(sim.set_collider_enabled(false));
        for _ in 0..55 {
            sim.step(DT);
        }
        let pose = sim.capsule_pose().unwrap().center;
        let time = sim.time;
        assert!(time > 0.9);
        let good = sim.positions.clone();
        let movable = sim.inv_mass.iter().position(|&w| w > 0.0).unwrap();
        sim.positions[movable].x = f32::NAN;
        sim.step(DT);
        assert_eq!(sim.rollbacks(), 1);
        assert_eq!(sim.positions, good);
        assert_eq!(sim.time, time);
        assert_eq!(sim.capsule_pose().unwrap().center, pose);
        sim.reset();
        assert_eq!(sim.time, 0.0);
        assert!(!sim.collider_enabled());
        assert!(!sim.self_contact_enabled());
        assert!(!Simulation::new(Preset::Jelly).set_collider_enabled(true));
    }

    #[test]
    fn same_drape_mesh_responds_differently_to_each_fabric() {
        let mut satin = Simulation::with_fabric(Preset::Drape, Fabric::Satin);
        let mut cotton = Simulation::with_fabric(Preset::Drape, Fabric::Cotton);
        assert_eq!(satin.positions, cotton.positions);
        assert_eq!(satin.triangles, cotton.triangles);
        for _ in 0..90 {
            satin.step(DT);
            cotton.step(DT);
        }
        let rms = (satin
            .positions
            .iter()
            .zip(&cotton.positions)
            .map(|(a, b)| a.distance_squared(*b))
            .sum::<f32>()
            / satin.positions.len() as f32)
            .sqrt();
        assert!(rms > 0.01, "{rms}");
        assert_eq!(cotton.rollbacks(), 0);
        cotton.reset();
        assert_eq!(cotton.fabric(), Fabric::Cotton);
        assert_eq!(cotton.positions, Simulation::new(Preset::Drape).positions);
    }

    #[test]
    fn drape_makes_contact_without_vertex_penetration() {
        let mut sim = Simulation::new(Preset::Drape);
        assert_eq!(sim.triangles.len(), 2 * (CLOTH_SIDE - 1).pow(2));
        assert_eq!(sim.volume_ratio(), None);
        let mut touched = false;
        for _ in 0..90 {
            sim.step(DT);
            for p in &sim.positions {
                let gap = p.distance(SPHERE_CENTER) - SPHERE_RADIUS;
                assert!(gap >= SHELL - 1e-5 && p.y >= FLOOR_Y);
                touched |= gap < SHELL + 1e-4;
            }
        }
        assert_eq!(sim.rollbacks(), 0);
        assert!(touched);
        assert!(sim.positions[0].y < 1.2);
        assert!(sim.positions[sim.positions.len() / 2].y > 1.4);
    }

    #[test]
    fn jelly_boundary_matches_tet_volume_and_is_outward() {
        let sim = Simulation::new(Preset::Jelly);
        assert_eq!(sim.triangles.len(), 300);
        assert_eq!(sim.tets.len(), 750);
        let centre = Vec3::Y * 1.55;
        let mut surface_volume = 0.0;
        for ids in sim.triangles {
            let [a, b, c] = ids.map(|i| sim.positions[i as usize]);
            let v = volume([centre, a, b, c]);
            assert!(v > 0.0);
            surface_volume += v;
        }
        let interior: f32 = sim.tets.iter().map(|t| t.rest).sum();
        assert!((interior - surface_volume).abs() < 1e-4);
    }

    #[test]
    fn jelly_deforms_then_recovers_without_inversion() {
        let mut sim = Simulation::new(Preset::Jelly);
        let mut minimum_height = f32::INFINITY;
        let mut height = 0.0;
        let mut minimum_local = 1.0f32;
        let mut landed = false;
        for _ in 0..150 {
            sim.step(DT);
            let mut bot = f32::INFINITY;
            let mut top = f32::NEG_INFINITY;
            for p in &sim.positions {
                bot = bot.min(p.y);
                top = top.max(p.y);
            }
            assert!(bot >= FLOOR_Y - 1e-6);
            landed |= bot < FLOOR_Y + 1e-4;
            height = top - bot;
            minimum_height = minimum_height.min(height);
            for tet in &sim.tets {
                let ratio = volume(tet.ids.map(|i| sim.positions[i])) / tet.rest;
                minimum_local = minimum_local.min(ratio);
                assert!(ratio > 0.0);
            }
        }
        let ratio = sim.volume_ratio().unwrap();
        eprintln!(
            "min_height={minimum_height}, final_height={height}, min_local={minimum_local}, volume={ratio}, rollbacks={}",
            sim.rollbacks()
        );
        assert!(landed);
        assert_eq!(sim.rollbacks(), 0);
        assert!(minimum_height < 1.05 && height > minimum_height + 0.03);
        assert!((ratio - 1.0).abs() < 0.03);
    }

    #[test]
    fn bad_state_restores_last_tick_and_reset_replays_exactly() {
        let mut sim = Simulation::new(Preset::Drape);
        let initial = sim.positions.clone();
        sim.set_grab(Some((0, initial[0] + Vec3::Y)));
        sim.step(DT);
        let moved = sim.positions.clone();
        assert!(moved[0].y > initial[0].y);
        sim.positions[4].y = f32::NAN;
        sim.step(DT);
        assert_eq!(sim.positions, moved);
        assert_eq!(sim.rollbacks(), 1);
        sim.reset();
        for bad_dt in [f32::NAN, f32::INFINITY, -1.0, 0.0, 3600.0] {
            sim.step(bad_dt);
        }
        assert_eq!(sim.positions, initial);
        assert_eq!(sim.rollbacks(), 0);
        sim.set_grab(Some((0, initial[0] + Vec3::Y)));
        sim.step(DT);
        assert_eq!(sim.positions, moved);
        sim.set_grab(None);
        assert!(sim.grab.is_none());
    }

    #[test]
    fn friction_clamps_dynamic_slip_and_sticks_for_small_displacements() {
        let mut slide = Vec3::new(1.0, -0.2, 0.0);
        contact(&mut slide, Vec3::ZERO, Vec3::Y, 0.2, 0.5);
        assert!((slide - 0.9 * Vec3::X).length() < 1e-6);
        let mut stick = Vec3::new(0.05, -0.2, 0.0);
        contact(&mut stick, Vec3::ZERO, Vec3::Y, 0.2, 0.5);
        assert!(stick.length() < 1e-6);
    }
}
