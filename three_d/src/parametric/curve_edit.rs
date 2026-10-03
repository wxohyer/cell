//! Shared deterministic point solvers used by Inspector, gizmos and no-window commands.
use super::validation::{position, require};
use super::*;
fn length(v: [f64; 3]) -> f64 {
    v.into_iter().map(|x| x * x).sum::<f64>().sqrt()
}
impl BezierPoint {
    pub fn validate_handles(&self) -> Result<(), ParametricError> {
        let a = length(self.handle_left);
        let b = length(self.handle_right);
        if self.handle_mode == BezierHandleMode::Free || a == 0. || b == 0. {
            return Ok(());
        }
        let dot = self
            .handle_left
            .iter()
            .zip(self.handle_right)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / (a * b);
        require((dot + 1.).abs() < 1e-10, "aligned bezier handles")?;
        if self.handle_mode == BezierHandleMode::Mirrored {
            require(
                (a - b).abs() <= 1e-10 * a.max(b).max(1.),
                "mirrored bezier handles",
            )?
        }
        Ok(())
    }
    pub fn set_handle(
        &mut self,
        side: HandleSide,
        offset: [f64; 3],
    ) -> Result<(), ParametricError> {
        require(position(offset), "bezier handle")?;
        let mut candidate = self.clone();
        let (active, opposite) = match side {
            HandleSide::Left => (&mut candidate.handle_left, &mut candidate.handle_right),
            HandleSide::Right => (&mut candidate.handle_right, &mut candidate.handle_left),
        };
        *active = offset;
        let size = length(offset);
        if size > 0. && candidate.handle_mode != BezierHandleMode::Free {
            let other_size = if candidate.handle_mode == BezierHandleMode::Mirrored {
                size
            } else {
                length(*opposite)
            };
            *opposite = offset.map(|x| -x * other_size / size);
        }
        // A zero active handle keeps the opposite direction; its zero vector has no inferred tangent.
        require(
            position(candidate.handle_left) && position(candidate.handle_right),
            "bezier handles",
        )?;
        candidate.validate_handles()?;
        *self = candidate;
        Ok(())
    }
    pub fn set_handle_mode(
        &mut self,
        mode: BezierHandleMode,
        primary: HandleSide,
    ) -> Result<(), ParametricError> {
        let mut candidate = self.clone();
        candidate.handle_mode = mode;
        let offset = match primary {
            HandleSide::Left => candidate.handle_left,
            HandleSide::Right => candidate.handle_right,
        };
        candidate.set_handle(primary, offset)?;
        *self = candidate;
        Ok(())
    }
}
pub fn clamped_nurbs_knots(control_count: usize, degree: u32) -> Result<Vec<f64>, ParametricError> {
    require(
        (1..=5).contains(&degree) && (degree as usize) < control_count,
        "nurbs degree",
    )?;
    let degree = degree as usize;
    let spans = control_count - degree;
    let mut knots = vec![0.; degree + 1];
    for i in 1..spans {
        knots.push(i as f64 / spans as f64)
    }
    knots.extend(std::iter::repeat_n(1., degree + 1));
    Ok(knots)
}
impl NurbsCurve {
    pub fn set_degree(&mut self, degree: u32) -> Result<(), ParametricError> {
        let mut candidate = self.clone();
        let NurbsShape::Free {
            control_sequence,
            degree: stored,
            knots,
            ..
        } = &mut candidate.shape
        else {
            return Err(ParametricError::Invalid("circle degree is fixed"));
        };
        if *stored == degree {
            return Ok(());
        }
        let next = clamped_nurbs_knots(control_sequence.len(), degree)?;
        *stored = degree;
        *knots = next;
        ParametricCurve::Nurbs(candidate.clone()).validate_metadata()?;
        *self = candidate;
        Ok(())
    }
}
impl ParametricCurve {
    /// Explicit conversion; every other parameter (sampling, surface and output) is retained.
    pub fn make_editable<G: cell_id::IdGenerator>(
        &self,
        ids: &mut G,
    ) -> Result<Self, ParametricError> {
        use cell_id::IdGeneratorExt;
        self.validate_parameters()?;
        let mut result = self.clone();
        match &mut result {
            Self::Bezier(v) => {
                if let BezierShape::Circle { radius } = v.shape {
                    let r = radius;
                    let k = 4. * (2f64.sqrt() - 1.) / 3. * r;
                    let anchors = [[r, 0., 0.], [0., 0., r], [-r, 0., 0.], [0., 0., -r]];
                    let tangents = [[0., 0., k], [-k, 0., 0.], [0., 0., -k], [k, 0., 0.]];
                    v.shape = BezierShape::Free {
                        points: anchors
                            .into_iter()
                            .zip(tangents)
                            .map(|(position, t)| BezierPoint {
                                id: ids.generate(),
                                position,
                                handle_left: t.map(|x| -x),
                                handle_right: t,
                                handle_mode: BezierHandleMode::Mirrored,
                            })
                            .collect(),
                        closed: true,
                    };
                } else {
                    return Err(ParametricError::Invalid("already editable"));
                }
            }
            Self::Nurbs(v) => {
                if let NurbsShape::Circle { radius } = v.shape {
                    let r = radius;
                    let p = [
                        [r, 0., 0.],
                        [r, 0., r],
                        [0., 0., r],
                        [-r, 0., r],
                        [-r, 0., 0.],
                        [-r, 0., -r],
                        [0., 0., -r],
                        [r, 0., -r],
                    ];
                    let points: Vec<_> = p
                        .into_iter()
                        .enumerate()
                        .map(|(i, position)| NurbsPoint {
                            id: ids.generate(),
                            position,
                            weight: if i % 2 == 0 {
                                1.
                            } else {
                                std::f64::consts::FRAC_1_SQRT_2
                            },
                        })
                        .collect();
                    let mut control_sequence: Vec<_> = points.iter().map(|p| p.id).collect();
                    control_sequence.push(points[0].id);
                    v.shape = NurbsShape::Free {
                        points,
                        control_sequence,
                        degree: 2,
                        knots: vec![0., 0., 0., 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1., 1., 1.],
                        closed: true,
                    };
                } else {
                    return Err(ParametricError::Invalid("already editable"));
                }
            }
        }
        result.validate_metadata()?;
        Ok(result)
    }
    pub fn set_closed<G: cell_id::IdGenerator>(
        &mut self,
        closed: bool,
        ids: &mut G,
    ) -> Result<(), ParametricError> {
        use cell_id::IdGeneratorExt;
        let mut candidate = self.clone();
        match &mut candidate {
            Self::Bezier(v) => match &mut v.shape {
                BezierShape::Free { closed: stored, .. } => *stored = closed,
                _ => return Err(ParametricError::Invalid("circle is always closed")),
            },
            Self::Nurbs(v) => match &mut v.shape {
                NurbsShape::Free {
                    points,
                    control_sequence,
                    closed: stored,
                    ..
                } => {
                    if *stored == closed {
                        return Ok(());
                    }
                    if closed {
                        // Weld the last endpoint explicitly, retaining the current knot sequence.
                        let last = *control_sequence
                            .last()
                            .ok_or(ParametricError::PointIdentity)?;
                        let first = *control_sequence
                            .first()
                            .ok_or(ParametricError::PointIdentity)?;
                        let final_slot = control_sequence.last_mut().unwrap();
                        *final_slot = first;
                        points.retain(|p| p.id != last);
                    } else {
                        let first_id = *control_sequence
                            .first()
                            .ok_or(ParametricError::PointIdentity)?;
                        let mut endpoint = points
                            .iter()
                            .find(|p| p.id == first_id)
                            .ok_or(ParametricError::PointIdentity)?
                            .clone();
                        endpoint.id = ids.generate();
                        *control_sequence.last_mut().unwrap() = endpoint.id;
                        points.push(endpoint);
                    }
                    *stored = closed;
                }
                _ => return Err(ParametricError::Invalid("circle is always closed")),
            },
        }
        candidate.validate_metadata()?;
        *self = candidate;
        Ok(())
    }
}
