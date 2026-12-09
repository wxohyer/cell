//! Blender-aligned curve edit operations, handle solvers, and NURBS knot calculation.
use super::validation::{position, require};
use super::*;
use cell_id::{IdGenerator, IdGeneratorExt};
use std::collections::BTreeSet;

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn len3(v: [f64; 3]) -> f64 {
    dot3(v, v).sqrt()
}

fn rotate_around_axis(v: [f64; 3], axis: [f64; 3], angle: f64) -> [f64; 3] {
    let axis_len = len3(axis);
    if axis_len <= 1e-12 {
        return v;
    }
    let k = scale3(axis, 1.0 / axis_len);
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    add3(
        add3(scale3(v, cos_a), scale3(cross3(k, v), sin_a)),
        scale3(k, dot3(k, v) * (1.0 - cos_a)),
    )
}

/// Blender `BKE_nurb_knot_calc_u`: deterministically computes expanded control points,
/// weights, tilts, radii, degree, and knot vector from a NURBS spline's flags.
pub struct NurbsEvalData {
    pub positions: Vec<[f64; 3]>,
    pub weights: Vec<f64>,
    pub tilts: Vec<f64>,
    pub radii: Vec<f64>,
    pub degree: usize,
    pub knots: Vec<f64>,
}

pub fn compute_nurbs_eval_data(spline: &Spline) -> Result<NurbsEvalData, ParametricError> {
    require(spline.spline_type == SplineType::Nurbs, "nurbs spline")?;
    let n = spline.points.len();
    require((2..=MAX_CURVE_POINTS).contains(&n), "nurbs point count")?;
    let order = spline.effective_order_u() as usize;
    let degree = order - 1;
    require((1..=5).contains(&degree) && degree < n, "nurbs order")?;

    let mut positions = Vec::new();
    let mut weights = Vec::new();
    let mut tilts = Vec::new();
    let mut radii = Vec::new();
    let knots: Vec<f64>;

    if spline.use_cyclic_u {
        if spline.use_bezier_u && order == 3 && n >= 4 && n.is_multiple_of(2) {
            // Exact piecewise quadratic rational Bézier loop (Blender NURBS Circle).
            for p in &spline.points {
                positions.push(p.xyz());
                weights.push(p.co[3]);
                tilts.push(p.tilt);
                radii.push(p.radius);
            }
            let first = &spline.points[0];
            positions.push(first.xyz());
            weights.push(first.co[3]);
            tilts.push(first.tilt);
            radii.push(first.radius);
            let arcs = n / 2;
            let mut k = Vec::with_capacity(positions.len() + degree + 1);
            k.extend([0.0, 0.0, 0.0]);
            for i in 1..arcs {
                let u = i as f64 / arcs as f64;
                k.push(u);
                k.push(u);
            }
            k.extend([1.0, 1.0, 1.0]);
            knots = k;
        } else {
            // General cyclic periodic NURBS: wrap first `degree` points with uniform knots.
            require(n + degree <= 257, "cyclic nurbs point limit")?;
            for p in &spline.points {
                positions.push(p.xyz());
                weights.push(p.co[3]);
                tilts.push(p.tilt);
                radii.push(p.radius);
            }
            for p in spline.points.iter().take(degree) {
                positions.push(p.xyz());
                weights.push(p.co[3]);
                tilts.push(p.tilt);
                radii.push(p.radius);
            }
            let knot_count = positions.len() + degree + 1;
            knots = (0..knot_count).map(|i| i as f64).collect();
        }
    } else {
        for p in &spline.points {
            positions.push(p.xyz());
            weights.push(p.co[3]);
            tilts.push(p.tilt);
            radii.push(p.radius);
        }
        if spline.use_bezier_u && (n - 1).is_multiple_of(degree) {
            // Piecewise Bézier clamped knots.
            let segs = (n - 1) / degree;
            let mut k = Vec::with_capacity(n + degree + 1);
            k.extend(std::iter::repeat_n(0.0, order));
            for s in 1..segs {
                let u = s as f64 / segs as f64;
                k.extend(std::iter::repeat_n(u, degree));
            }
            k.extend(std::iter::repeat_n(1.0, order));
            knots = k;
        } else if spline.use_endpoint_u {
            // Clamped uniform knots (Blender Path default).
            let spans = n - degree;
            let mut k = Vec::with_capacity(n + degree + 1);
            k.extend(std::iter::repeat_n(0.0, order));
            for i in 1..spans {
                k.push(i as f64 / spans as f64);
            }
            k.extend(std::iter::repeat_n(1.0, order));
            knots = k;
        } else {
            // Unclamped uniform knots (Blender NurbsCurve default).
            let knot_count = n + degree + 1;
            knots = (0..knot_count).map(|i| i as f64).collect();
        }
    }

    Ok(NurbsEvalData {
        positions,
        weights,
        tilts,
        radii,
        degree,
        knots,
    })
}

impl BezTriple {
    pub fn translate(&mut self, delta: [f64; 3]) {
        self.co = add3(self.co, delta);
        self.handle_left = add3(self.handle_left, delta);
        self.handle_right = add3(self.handle_right, delta);
    }

    /// Move one handle to an absolute local coordinate, following Blender's handle-type rules:
    /// - Moving an `Auto` handle promotes it to `Aligned`.
    /// - Moving a `Vector` handle promotes it to `Free`.
    /// - If the opposite handle is `Aligned` (or `Auto`), it rotates to stay collinear.
    pub fn set_handle(
        &mut self,
        side: HandleSide,
        absolute_pos: [f64; 3],
    ) -> Result<(), ParametricError> {
        require(position(absolute_pos), "bezier handle")?;
        let mut candidate = self.clone();
        let (active_pos, active_type, opp_pos, opp_type) = match side {
            HandleSide::Left => (
                &mut candidate.handle_left,
                &mut candidate.handle_left_type,
                &mut candidate.handle_right,
                &mut candidate.handle_right_type,
            ),
            HandleSide::Right => (
                &mut candidate.handle_right,
                &mut candidate.handle_right_type,
                &mut candidate.handle_left,
                &mut candidate.handle_left_type,
            ),
        };
        if *active_type == HandleType::Auto {
            *active_type = HandleType::Aligned;
        } else if *active_type == HandleType::Vector {
            *active_type = HandleType::Free;
        }
        *active_pos = absolute_pos;
        if matches!(*active_type, HandleType::Aligned)
            && matches!(*opp_type, HandleType::Aligned | HandleType::Auto)
        {
            if *opp_type == HandleType::Auto {
                *opp_type = HandleType::Aligned;
            }
            let dir = sub3(*active_pos, candidate.co);
            let dir_len = len3(dir);
            if dir_len > 1e-12 {
                let opp_len = len3(sub3(*opp_pos, candidate.co));
                *opp_pos = add3(candidate.co, scale3(dir, -opp_len / dir_len));
            }
        }
        require(
            position(candidate.handle_left) && position(candidate.handle_right),
            "bezier handles",
        )?;
        *self = candidate;
        Ok(())
    }
}

impl Spline {
    /// Blender `BKE_nurb_handle_calc`: recalculates `Auto`, `Vector`, and `Aligned` handles
    /// across all control points in a Bézier spline.
    pub fn recalc_handles(&mut self) {
        if self.spline_type != SplineType::Bezier || self.bezier_points.is_empty() {
            return;
        }
        let n = self.bezier_points.len();
        if n == 1 {
            return;
        }
        let coords: Vec<[f64; 3]> = self.bezier_points.iter().map(|p| p.co).collect();
        for i in 0..n {
            let prev_co = if i > 0 {
                Some(coords[i - 1])
            } else if self.use_cyclic_u {
                Some(coords[n - 1])
            } else {
                None
            };
            let next_co = if i + 1 < n {
                Some(coords[i + 1])
            } else if self.use_cyclic_u {
                Some(coords[0])
            } else {
                None
            };
            let p = &mut self.bezier_points[i];
            let co = p.co;

            // 1. Vector handles point 1/3 toward the adjacent anchor.
            if p.handle_left_type == HandleType::Vector {
                if let Some(prev) = prev_co {
                    p.handle_left = lerp3(co, prev, 1.0 / 3.0);
                } else if let Some(next) = next_co {
                    p.handle_left = sub3(co, scale3(sub3(next, co), 1.0 / 3.0));
                }
            }
            if p.handle_right_type == HandleType::Vector {
                if let Some(next) = next_co {
                    p.handle_right = lerp3(co, next, 1.0 / 3.0);
                } else if let Some(prev) = prev_co {
                    p.handle_right = sub3(co, scale3(sub3(prev, co), 1.0 / 3.0));
                }
            }

            // 2. Auto handles use Blender's smooth tangent formula (divisor 2.5614).
            if p.handle_left_type == HandleType::Auto || p.handle_right_type == HandleType::Auto {
                let d1 = prev_co.map(|prev| sub3(prev, co));
                let d2 = next_co.map(|next| sub3(co, next));
                let (v1, l1) = match d1 {
                    Some(v) => (v, len3(v)),
                    None => match d2 {
                        Some(v) => (v, len3(v)),
                        None => ([1.0, 0.0, 0.0], 1.0),
                    },
                };
                let (v2, l2) = match d2 {
                    Some(v) => (v, len3(v)),
                    None => match d1 {
                        Some(v) => (v, len3(v)),
                        None => ([1.0, 0.0, 0.0], 1.0),
                    },
                };
                let dir1 = if l1 > 1e-12 {
                    scale3(v1, 1.0 / l1)
                } else {
                    [0.0; 3]
                };
                let dir2 = if l2 > 1e-12 {
                    scale3(v2, 1.0 / l2)
                } else {
                    [0.0; 3]
                };
                let tangent = add3(dir1, dir2);
                let t_len = len3(tangent);
                let unit = if t_len > 1e-12 {
                    scale3(tangent, 1.0 / t_len)
                } else {
                    [1.0, 0.0, 0.0]
                };
                const BLENDER_AUTO_DIV: f64 = 2.5614;
                if p.handle_left_type == HandleType::Auto {
                    p.handle_left = add3(co, scale3(unit, l1 / BLENDER_AUTO_DIV));
                }
                if p.handle_right_type == HandleType::Auto {
                    p.handle_right = sub3(co, scale3(unit, l2 / BLENDER_AUTO_DIV));
                }
            }

            // 3. Aligned handles enforce collinearity while preserving lengths.
            if p.handle_left_type == HandleType::Aligned
                && p.handle_right_type == HandleType::Aligned
            {
                let vl = sub3(p.handle_left, co);
                let vr = sub3(p.handle_right, co);
                let ll = len3(vl);
                let lr = len3(vr);
                if ll > 1e-12 && lr > 1e-12 {
                    let avg = sub3(scale3(vl, 1.0 / ll), scale3(vr, 1.0 / lr));
                    let avg_len = len3(avg);
                    if avg_len > 1e-12 {
                        let u = scale3(avg, 1.0 / avg_len);
                        p.handle_left = add3(co, scale3(u, ll));
                        p.handle_right = sub3(co, scale3(u, lr));
                    }
                }
            }
        }
    }

    pub fn convert_type(&mut self, target: SplineType) {
        if self.spline_type == target {
            return;
        }
        match (self.spline_type, target) {
            (SplineType::Bezier, SplineType::Poly | SplineType::Nurbs) => {
                self.points = self
                    .bezier_points
                    .drain(..)
                    .map(|bp| BPoint {
                        id: bp.id,
                        co: [bp.co[0], bp.co[1], bp.co[2], 1.0],
                        tilt: bp.tilt,
                        radius: bp.radius,
                        weight: bp.weight,
                    })
                    .collect();
                self.spline_type = target;
                self.order_u = self.order_u.clamp(2, (self.points.len().max(2) as u32).min(6));
            }
            (SplineType::Poly | SplineType::Nurbs, SplineType::Bezier) => {
                self.bezier_points = self
                    .points
                    .drain(..)
                    .map(|bp| BezTriple {
                        id: bp.id,
                        co: bp.xyz(),
                        handle_left: bp.xyz(),
                        handle_right: bp.xyz(),
                        handle_left_type: HandleType::Auto,
                        handle_right_type: HandleType::Auto,
                        tilt: bp.tilt,
                        radius: bp.radius,
                        weight: bp.weight,
                    })
                    .collect();
                self.spline_type = SplineType::Bezier;
                self.recalc_handles();
            }
            (SplineType::Poly, SplineType::Nurbs) | (SplineType::Nurbs, SplineType::Poly) => {
                self.spline_type = target;
                if target == SplineType::Nurbs {
                    self.order_u = self.order_u.clamp(2, (self.points.len().max(2) as u32).min(6));
                }
            }
            _ => {}
        }
    }

    pub fn switch_direction(&mut self) {
        match self.spline_type {
            SplineType::Bezier => {
                self.bezier_points.reverse();
                for p in &mut self.bezier_points {
                    std::mem::swap(&mut p.handle_left, &mut p.handle_right);
                    std::mem::swap(&mut p.handle_left_type, &mut p.handle_right_type);
                }
            }
            SplineType::Nurbs | SplineType::Poly => {
                self.points.reverse();
            }
        }
    }
}

impl Curve {
    /// Returns all control point IDs belonging to the spline containing `seed` (`L` shortcut).
    pub fn linked_spline_points(&self, seed: CurvePointId) -> BTreeSet<CurvePointId> {
        for spline in &self.splines {
            let ids = spline.point_ids();
            if ids.contains(&seed) {
                return ids.into_iter().collect();
            }
        }
        BTreeSet::new()
    }

    /// Median pivot of selected control points in curve-local coordinates.
    pub fn selection_pivot(&self, selected: &BTreeSet<CurvePointId>) -> Option<[f64; 3]> {
        let mut sum = [0.0; 3];
        let mut count = 0usize;
        for spline in &self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &spline.bezier_points {
                        if selected.contains(&p.id) {
                            sum = add3(sum, p.co);
                            count += 1;
                        }
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &spline.points {
                        if selected.contains(&p.id) {
                            sum = add3(sum, p.xyz());
                            count += 1;
                        }
                    }
                }
            }
        }
        (count > 0).then(|| scale3(sum, 1.0 / count as f64))
    }

    /// `V` — Set Handle Type on all selected Bézier points and recalculate handles.
    pub fn set_handle_type(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        handle_type: HandleType,
    ) {
        for spline in &mut self.splines {
            if spline.spline_type != SplineType::Bezier {
                continue;
            }
            let mut touched = false;
            for p in &mut spline.bezier_points {
                if selected.is_empty() || selected.contains(&p.id) {
                    p.handle_left_type = handle_type;
                    p.handle_right_type = handle_type;
                    touched = true;
                }
            }
            if touched {
                spline.recalc_handles();
            }
        }
    }

    /// Right-click -> Set Spline Type (Poly / Bezier / NURBS) on splines touching `selected` (or all).
    pub fn set_spline_type(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        target: SplineType,
    ) {
        for spline in &mut self.splines {
            let matches = selected.is_empty()
                || spline.point_ids().iter().any(|id| selected.contains(id));
            if matches {
                spline.convert_type(target);
            }
        }
    }

    /// `Alt+C` — Toggle Cyclic on splines touching `selected` (or all if empty).
    pub fn toggle_cyclic(&mut self, selected: &BTreeSet<CurvePointId>) {
        for spline in &mut self.splines {
            let matches = selected.is_empty()
                || spline.point_ids().iter().any(|id| selected.contains(id));
            if matches && spline.point_count() >= 3 {
                spline.use_cyclic_u = !spline.use_cyclic_u;
                if spline.spline_type == SplineType::Bezier {
                    spline.recalc_handles();
                }
            }
        }
    }

    /// Right-click -> Switch Direction on splines touching `selected` (or all).
    pub fn switch_direction(&mut self, selected: &BTreeSet<CurvePointId>) {
        for spline in &mut self.splines {
            let matches = selected.is_empty()
                || spline.point_ids().iter().any(|id| selected.contains(id));
            if matches {
                spline.switch_direction();
            }
        }
    }

    /// Right-click -> Subdivide selected segments (de Casteljau midpoint split for Bézier).
    pub fn subdivide<G: IdGenerator>(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        ids: &mut G,
    ) -> Result<Vec<CurvePointId>, ParametricError> {
        let mut created = Vec::new();
        for spline in &mut self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    let n = spline.bezier_points.len();
                    if n < 2 {
                        continue;
                    }
                    let mut next_pts = Vec::with_capacity(n * 2);
                    let spans = if spline.use_cyclic_u { n } else { n - 1 };
                    let mut working = spline.bezier_points.clone();
                    let mut inserted_after: Vec<Option<BezTriple>> = vec![None; n];
                    for i in 0..spans {
                        let j = (i + 1) % n;
                        let a_sel = selected.contains(&working[i].id);
                        let b_sel = selected.contains(&working[j].id);
                        if !(a_sel && b_sel) {
                            continue;
                        }
                        // Exact de Casteljau subdivision at t = 0.5.
                        let p0 = working[i].co;
                        let p1 = working[i].handle_right;
                        let p2 = working[j].handle_left;
                        let p3 = working[j].co;
                        let q0 = lerp3(p0, p1, 0.5);
                        let q1 = lerp3(p1, p2, 0.5);
                        let q2 = lerp3(p2, p3, 0.5);
                        let r0 = lerp3(q0, q1, 0.5);
                        let r1 = lerp3(q1, q2, 0.5);
                        let mid = lerp3(r0, r1, 0.5);
                        working[i].handle_right = q0;
                        if working[i].handle_right_type == HandleType::Vector {
                            working[i].handle_right_type = HandleType::Free;
                        }
                        working[j].handle_left = q2;
                        if working[j].handle_left_type == HandleType::Vector {
                            working[j].handle_left_type = HandleType::Free;
                        }
                        let new_id = ids.generate();
                        created.push(new_id);
                        inserted_after[i] = Some(BezTriple {
                            id: new_id,
                            co: mid,
                            handle_left: r0,
                            handle_right: r1,
                            handle_left_type: HandleType::Aligned,
                            handle_right_type: HandleType::Aligned,
                            tilt: 0.5 * (working[i].tilt + working[j].tilt),
                            radius: 0.5 * (working[i].radius + working[j].radius),
                            weight: 0.5 * (working[i].weight + working[j].weight),
                        });
                    }
                    for i in 0..n {
                        next_pts.push(working[i].clone());
                        if let Some(mid) = inserted_after[i].take() {
                            next_pts.push(mid);
                        }
                    }
                    require(next_pts.len() <= MAX_CURVE_POINTS, "curve point budget")?;
                    spline.bezier_points = next_pts;
                }
                SplineType::Nurbs | SplineType::Poly => {
                    let n = spline.points.len();
                    if n < 2 {
                        continue;
                    }
                    let spans = if spline.use_cyclic_u { n } else { n - 1 };
                    let mut next_pts = Vec::with_capacity(n * 2);
                    for i in 0..n {
                        next_pts.push(spline.points[i].clone());
                        if i < spans {
                            let j = (i + 1) % n;
                            if selected.contains(&spline.points[i].id)
                                && selected.contains(&spline.points[j].id)
                            {
                                let a = &spline.points[i];
                                let b = &spline.points[j];
                                let new_id = ids.generate();
                                created.push(new_id);
                                next_pts.push(BPoint {
                                    id: new_id,
                                    co: [
                                        0.5 * (a.co[0] + b.co[0]),
                                        0.5 * (a.co[1] + b.co[1]),
                                        0.5 * (a.co[2] + b.co[2]),
                                        0.5 * (a.co[3] + b.co[3]),
                                    ],
                                    tilt: 0.5 * (a.tilt + b.tilt),
                                    radius: 0.5 * (a.radius + b.radius),
                                    weight: 0.5 * (a.weight + b.weight),
                                });
                            }
                        }
                    }
                    require(next_pts.len() <= MAX_CURVE_POINTS, "curve point budget")?;
                    spline.points = next_pts;
                }
            }
        }
        Ok(created)
    }

    /// `E` — Extrude selected endpoints (Blender `CURVE_OT_extrude_move`).
    /// Returns the newly created point IDs so the caller can select them and enter Grab mode.
    pub fn extrude<G: IdGenerator>(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        ids: &mut G,
    ) -> Result<Vec<CurvePointId>, ParametricError> {
        let mut new_ids = Vec::new();
        for spline in &mut self.splines {
            if spline.use_cyclic_u {
                continue;
            }
            match spline.spline_type {
                SplineType::Bezier => {
                    let n = spline.bezier_points.len();
                    if n == 0 {
                        continue;
                    }
                    let first_sel = selected.contains(&spline.bezier_points[0].id);
                    let last_sel = selected.contains(&spline.bezier_points[n - 1].id);
                    if last_sel {
                        let mut pt = spline.bezier_points[n - 1].clone();
                        let new_id = ids.generate();
                        pt.id = new_id;
                        // Offset slightly so zero-length segment doesn't immediately degenerate before drag.
                        let dir = sub3(pt.handle_right, pt.co);
                        let delta = if len3(dir) > 1e-6 {
                            scale3(dir, 0.25 / len3(dir))
                        } else {
                            [0.25, 0.0, 0.0]
                        };
                        pt.translate(delta);
                        spline.bezier_points.push(pt);
                        new_ids.push(new_id);
                    }
                    if first_sel && n > 1 {
                        let mut pt = spline.bezier_points[0].clone();
                        let new_id = ids.generate();
                        pt.id = new_id;
                        let dir = sub3(pt.handle_left, pt.co);
                        let delta = if len3(dir) > 1e-6 {
                            scale3(dir, 0.25 / len3(dir))
                        } else {
                            [-0.25, 0.0, 0.0]
                        };
                        pt.translate(delta);
                        spline.bezier_points.insert(0, pt);
                        new_ids.push(new_id);
                    }
                    require(
                        spline.bezier_points.len() <= MAX_CURVE_POINTS,
                        "curve point budget",
                    )?;
                    spline.recalc_handles();
                }
                SplineType::Nurbs | SplineType::Poly => {
                    let n = spline.points.len();
                    if n == 0 {
                        continue;
                    }
                    let first_sel = selected.contains(&spline.points[0].id);
                    let last_sel = selected.contains(&spline.points[n - 1].id);
                    if last_sel {
                        let mut pt = spline.points[n - 1].clone();
                        let new_id = ids.generate();
                        pt.id = new_id;
                        let delta = if n >= 2 {
                            let d = sub3(spline.points[n - 1].xyz(), spline.points[n - 2].xyz());
                            let l = len3(d);
                            if l > 1e-6 {
                                scale3(d, 0.25 / l)
                            } else {
                                [0.25, 0.0, 0.0]
                            }
                        } else {
                            [0.25, 0.0, 0.0]
                        };
                        pt.set_xyz(add3(pt.xyz(), delta));
                        spline.points.push(pt);
                        new_ids.push(new_id);
                    }
                    if first_sel && n > 1 {
                        let mut pt = spline.points[0].clone();
                        let new_id = ids.generate();
                        pt.id = new_id;
                        let delta = {
                            let d = sub3(spline.points[0].xyz(), spline.points[1].xyz());
                            let l = len3(d);
                            if l > 1e-6 {
                                scale3(d, 0.25 / l)
                            } else {
                                [-0.25, 0.0, 0.0]
                            }
                        };
                        pt.set_xyz(add3(pt.xyz(), delta));
                        spline.points.insert(0, pt);
                        new_ids.push(new_id);
                    }
                    require(
                        spline.points.len() <= MAX_CURVE_POINTS,
                        "curve point budget",
                    )?;
                }
            }
        }
        Ok(new_ids)
    }

    /// `Shift+D` — Duplicate selected control points into new splines.
    pub fn duplicate<G: IdGenerator>(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        ids: &mut G,
    ) -> Result<Vec<CurvePointId>, ParametricError> {
        let mut new_splines = Vec::new();
        let mut new_ids = Vec::new();
        for spline in &self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    let copied: Vec<BezTriple> = spline
                        .bezier_points
                        .iter()
                        .filter(|p| selected.contains(&p.id))
                        .map(|p| {
                            let mut c = p.clone();
                            c.id = ids.generate();
                            new_ids.push(c.id);
                            c
                        })
                        .collect();
                    if copied.len() >= 2 {
                        let all_selected = copied.len() == spline.bezier_points.len();
                        new_splines.push(Spline {
                            spline_type: SplineType::Bezier,
                            use_cyclic_u: spline.use_cyclic_u && all_selected,
                            use_endpoint_u: spline.use_endpoint_u,
                            use_bezier_u: spline.use_bezier_u,
                            order_u: spline.order_u,
                            resolution_u: spline.resolution_u,
                            bezier_points: copied,
                            points: Vec::new(),
                        });
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    let copied: Vec<BPoint> = spline
                        .points
                        .iter()
                        .filter(|p| selected.contains(&p.id))
                        .map(|p| {
                            let mut c = p.clone();
                            c.id = ids.generate();
                            new_ids.push(c.id);
                            c
                        })
                        .collect();
                    if copied.len() >= 2 {
                        let all_selected = copied.len() == spline.points.len();
                        new_splines.push(Spline {
                            spline_type: spline.spline_type,
                            use_cyclic_u: spline.use_cyclic_u && all_selected,
                            use_endpoint_u: spline.use_endpoint_u,
                            use_bezier_u: spline.use_bezier_u,
                            order_u: spline.order_u.min(copied.len() as u32),
                            resolution_u: spline.resolution_u,
                            bezier_points: Vec::new(),
                            points: copied,
                        });
                    }
                }
            }
        }
        self.splines.extend(new_splines);
        Ok(new_ids)
    }

    /// `F` — Make Segment: closes an open spline if both endpoints are selected,
    /// or joins two open splines of the same type when one endpoint of each is selected.
    pub fn make_segment(&mut self, selected: &BTreeSet<CurvePointId>) -> Result<bool, ParametricError> {
        let mut endpoint_hits: Vec<(usize, bool)> = Vec::new(); // (spline_idx, is_start)
        for (idx, spline) in self.splines.iter().enumerate() {
            if spline.use_cyclic_u {
                continue;
            }
            let ids = spline.point_ids();
            if ids.len() < 2 {
                continue;
            }
            if selected.contains(&ids[0]) {
                endpoint_hits.push((idx, true));
            }
            if selected.contains(&ids[ids.len() - 1]) {
                endpoint_hits.push((idx, false));
            }
        }
        if endpoint_hits.len() != 2 {
            return Ok(false);
        }
        let (s1, start1) = endpoint_hits[0];
        let (s2, start2) = endpoint_hits[1];
        if s1 == s2 {
            if self.splines[s1].point_count() >= 3 {
                self.splines[s1].use_cyclic_u = true;
                if self.splines[s1].spline_type == SplineType::Bezier {
                    self.splines[s1].recalc_handles();
                }
                return Ok(true);
            }
            return Ok(false);
        }
        if self.splines[s1].spline_type != self.splines[s2].spline_type {
            return Ok(false);
        }
        let (first_idx, first_start, second_idx, second_start) = if s1 < s2 {
            (s1, start1, s2, start2)
        } else {
            (s2, start2, s1, start1)
        };
        let mut second = self.splines.remove(second_idx);
        let first = &mut self.splines[first_idx];
        // Orient `first` so the selected endpoint is at its tail, and `second` so its selected endpoint is at its head.
        if first_start {
            first.switch_direction();
        }
        if !second_start {
            second.switch_direction();
        }
        match first.spline_type {
            SplineType::Bezier => {
                first.bezier_points.extend(second.bezier_points);
                first.recalc_handles();
            }
            SplineType::Nurbs | SplineType::Poly => {
                first.points.extend(second.points);
            }
        }
        Ok(true)
    }

    /// `X` / `Delete` — Delete selected vertices, splitting splines where interior points are removed.
    pub fn delete_vertices(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
    ) -> Result<(), ParametricError> {
        let mut next_splines = Vec::new();
        for spline in &self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    let mut run = Vec::new();
                    for p in &spline.bezier_points {
                        if selected.contains(&p.id) {
                            if run.len() >= 2 {
                                next_splines.push(Spline {
                                    use_cyclic_u: false,
                                    bezier_points: std::mem::take(&mut run),
                                    points: Vec::new(),
                                    ..spline.clone()
                                });
                            } else {
                                run.clear();
                            }
                        } else {
                            run.push(p.clone());
                        }
                    }
                    let untouched = run.len() == spline.bezier_points.len();
                    if run.len() >= 2 {
                        next_splines.push(Spline {
                            use_cyclic_u: spline.use_cyclic_u && untouched,
                            bezier_points: run,
                            points: Vec::new(),
                            ..spline.clone()
                        });
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    let mut run = Vec::new();
                    for p in &spline.points {
                        if selected.contains(&p.id) {
                            if run.len() >= 2 {
                                let len = run.len() as u32;
                                next_splines.push(Spline {
                                    use_cyclic_u: false,
                                    order_u: spline.order_u.min(len).max(2),
                                    bezier_points: Vec::new(),
                                    points: std::mem::take(&mut run),
                                    ..spline.clone()
                                });
                            } else {
                                run.clear();
                            }
                        } else {
                            run.push(p.clone());
                        }
                    }
                    let untouched = run.len() == spline.points.len();
                    if run.len() >= 2 {
                        let len = run.len() as u32;
                        next_splines.push(Spline {
                            use_cyclic_u: spline.use_cyclic_u && untouched,
                            order_u: spline.order_u.min(len).max(2),
                            bezier_points: Vec::new(),
                            points: run,
                            ..spline.clone()
                        });
                    }
                }
            }
        }
        require(!next_splines.is_empty(), "curve must retain at least one spline")?;
        for s in &mut next_splines {
            if s.spline_type == SplineType::Bezier {
                s.recalc_handles();
            }
        }
        self.splines = next_splines;
        Ok(())
    }

    /// `Ctrl+X` — Dissolve selected vertices while keeping splines connected.
    pub fn dissolve_vertices(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
    ) -> Result<(), ParametricError> {
        let mut next_splines = Vec::new();
        for spline in &self.splines {
            let mut copy = spline.clone();
            match copy.spline_type {
                SplineType::Bezier => {
                    copy.bezier_points.retain(|p| !selected.contains(&p.id));
                    if copy.bezier_points.len() >= 2 {
                        if copy.bezier_points.len() < 3 {
                            copy.use_cyclic_u = false;
                        }
                        copy.recalc_handles();
                        next_splines.push(copy);
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    copy.points.retain(|p| !selected.contains(&p.id));
                    if copy.points.len() >= 2 {
                        if copy.points.len() < 3 {
                            copy.use_cyclic_u = false;
                        }
                        copy.order_u = copy.order_u.min(copy.points.len() as u32).max(2);
                        next_splines.push(copy);
                    }
                }
            }
        }
        require(!next_splines.is_empty(), "curve must retain at least one spline")?;
        self.splines = next_splines;
        Ok(())
    }

    /// `G` — Translate selected points by `delta` in local space.
    pub fn translate_points(&mut self, selected: &BTreeSet<CurvePointId>, delta: [f64; 3]) {
        for spline in &mut self.splines {
            let mut touched = false;
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.contains(&p.id) {
                            p.translate(delta);
                            touched = true;
                        }
                    }
                    if touched {
                        spline.recalc_handles();
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.contains(&p.id) {
                            p.set_xyz(add3(p.xyz(), delta));
                        }
                    }
                }
            }
        }
    }

    /// `R` — Rotate selected points (and their Bézier handles) around `pivot` and `axis`.
    pub fn rotate_points(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        pivot: [f64; 3],
        axis: [f64; 3],
        angle: f64,
    ) {
        let rot = |pt: [f64; 3]| add3(pivot, rotate_around_axis(sub3(pt, pivot), axis, angle));
        for spline in &mut self.splines {
            let mut touched = false;
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.contains(&p.id) {
                            p.co = rot(p.co);
                            p.handle_left = rot(p.handle_left);
                            p.handle_right = rot(p.handle_right);
                            touched = true;
                        }
                    }
                    if touched {
                        spline.recalc_handles();
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.contains(&p.id) {
                            p.set_xyz(rot(p.xyz()));
                        }
                    }
                }
            }
        }
    }

    /// `S` — Scale selected points (and their Bézier handles) around `pivot`.
    pub fn scale_points(
        &mut self,
        selected: &BTreeSet<CurvePointId>,
        pivot: [f64; 3],
        scale: [f64; 3],
    ) {
        let scl = |pt: [f64; 3]| {
            [
                pivot[0] + (pt[0] - pivot[0]) * scale[0],
                pivot[1] + (pt[1] - pivot[1]) * scale[1],
                pivot[2] + (pt[2] - pivot[2]) * scale[2],
            ]
        };
        for spline in &mut self.splines {
            let mut touched = false;
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.contains(&p.id) {
                            p.co = scl(p.co);
                            p.handle_left = scl(p.handle_left);
                            p.handle_right = scl(p.handle_right);
                            touched = true;
                        }
                    }
                    if touched {
                        spline.recalc_handles();
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.contains(&p.id) {
                            p.set_xyz(scl(p.xyz()));
                        }
                    }
                }
            }
        }
    }

    /// `Ctrl+T` — Adjust tilt (radians) on selected points.
    pub fn adjust_tilt(&mut self, selected: &BTreeSet<CurvePointId>, delta_rad: f64) {
        for spline in &mut self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.contains(&p.id) {
                            p.tilt += delta_rad;
                        }
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.contains(&p.id) {
                            p.tilt += delta_rad;
                        }
                    }
                }
            }
        }
    }

    /// `Alt+T` — Clear tilt to `0.0` on selected points.
    pub fn clear_tilt(&mut self, selected: &BTreeSet<CurvePointId>) {
        for spline in &mut self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.is_empty() || selected.contains(&p.id) {
                            p.tilt = 0.0;
                        }
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.is_empty() || selected.contains(&p.id) {
                            p.tilt = 0.0;
                        }
                    }
                }
            }
        }
    }

    /// `Alt+S` — Scale per-point radius multiplier on selected points.
    pub fn scale_radius(&mut self, selected: &BTreeSet<CurvePointId>, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        for spline in &mut self.splines {
            match spline.spline_type {
                SplineType::Bezier => {
                    for p in &mut spline.bezier_points {
                        if selected.contains(&p.id) {
                            p.radius = (p.radius * factor).clamp(0.001, 1000.0);
                        }
                    }
                }
                SplineType::Nurbs | SplineType::Poly => {
                    for p in &mut spline.points {
                        if selected.contains(&p.id) {
                            p.radius = (p.radius * factor).clamp(0.001, 1000.0);
                        }
                    }
                }
            }
        }
    }
}
