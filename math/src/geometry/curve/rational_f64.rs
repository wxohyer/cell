//! Bounded f64 cubic Bézier and rational B-spline evaluation, without implicit author state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveEvaluationError {
    NonFinite,
    ControlCount,
    Degree,
    Knots,
    Weight,
    Parameter,
    Denominator,
}
pub fn cubic_bezier_f64(control: [[f64; 3]; 4], t: f64) -> Result<[f64; 3], CurveEvaluationError> {
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err(CurveEvaluationError::Parameter);
    }
    if !control.iter().flatten().all(|v| v.is_finite()) {
        return Err(CurveEvaluationError::NonFinite);
    }
    let mut p = control;
    for n in (1..4).rev() {
        for i in 0..n {
            let next = p[i + 1];
            for (value, next) in p[i].iter_mut().zip(next) {
                *value = (1. - t) * *value + t * next;
            }
        }
    }
    if p[0].iter().all(|v| v.is_finite()) {
        Ok(p[0])
    } else {
        Err(CurveEvaluationError::NonFinite)
    }
}
/// Validates clamped rational curves, including every knot multiplicity and a nonempty domain.
/// Endpoint-linked closed curves use a repeated first control value and the same clamped contract.
pub fn validate_rational_bspline_f64(
    positions: &[[f64; 3]],
    weights: &[f64],
    degree: usize,
    knots: &[f64],
) -> Result<(), CurveEvaluationError> {
    let n = positions.len();
    if !(2..=257).contains(&n) || weights.len() != n {
        return Err(CurveEvaluationError::ControlCount);
    }
    if !(1..=5).contains(&degree) || degree >= n {
        return Err(CurveEvaluationError::Degree);
    }
    if !positions.iter().flatten().all(|v| v.is_finite()) {
        return Err(CurveEvaluationError::NonFinite);
    }
    if !weights.iter().all(|v| v.is_finite() && *v > 0.) {
        return Err(CurveEvaluationError::Weight);
    }
    if knots.len() != n + degree + 1
        || !knots.iter().all(|v| v.is_finite())
        || knots.windows(2).any(|w| w[0] > w[1])
        || knots[degree] >= knots[n]
    {
        return Err(CurveEvaluationError::Knots);
    }
    if knots[..=degree].iter().any(|u| *u != knots[degree])
        || knots[n..].iter().any(|u| *u != knots[n])
    {
        return Err(CurveEvaluationError::Knots);
    }
    let mut i = degree + 1;
    while i < n {
        let start = i;
        while i < n && knots[i] == knots[start] {
            i += 1
        }
        if i - start > degree || knots[start] <= knots[degree] || knots[start] >= knots[n] {
            return Err(CurveEvaluationError::Knots);
        }
    }
    Ok(())
}
pub fn rational_bspline_f64(
    positions: &[[f64; 3]],
    weights: &[f64],
    degree: usize,
    knots: &[f64],
    t: f64,
) -> Result<[f64; 3], CurveEvaluationError> {
    validate_rational_bspline_f64(positions, weights, degree, knots)?;
    rational_bspline_f64_validated(positions, weights, degree, knots, t)
}
/// Use after validating an immutable sequence once; this still bounds all indexes and arithmetic.
pub fn rational_bspline_f64_validated(
    positions: &[[f64; 3]],
    weights: &[f64],
    degree: usize,
    knots: &[f64],
    t: f64,
) -> Result<[f64; 3], CurveEvaluationError> {
    let n = positions.len();
    if !(2..=257).contains(&n)
        || degree == 0
        || degree > 5
        || degree >= n
        || weights.len() != n
        || knots.len() != n + degree + 1
    {
        return Err(CurveEvaluationError::ControlCount);
    }
    if !t.is_finite() || t < knots[degree] || t > knots[n] {
        return Err(CurveEvaluationError::Parameter);
    }
    let span = if t == knots[n] {
        n - 1
    } else {
        (degree..n)
            .find(|&i| knots[i] <= t && t < knots[i + 1])
            .ok_or(CurveEvaluationError::Knots)?
    };
    let mut d = [[0.; 4]; 6];
    for (j, point) in d.iter_mut().enumerate().take(degree + 1) {
        let i = span - degree + j;
        let w = weights[i];
        for (value, position) in point[..3].iter_mut().zip(positions[i]) {
            *value = position * w;
        }
        point[3] = w;
    }
    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let i = span - degree + j;
            let den = knots[i + degree + 1 - r] - knots[i];
            let alpha = if den > 0. { (t - knots[i]) / den } else { 0. };
            let previous = d[j - 1];
            for (value, previous) in d[j].iter_mut().zip(previous) {
                *value = (1. - alpha) * previous + alpha * *value;
            }
        }
    }
    if !d[degree][3].is_finite() || d[degree][3] <= 0. {
        return Err(CurveEvaluationError::Denominator);
    }
    let result = std::array::from_fn(|i| d[degree][i] / d[degree][3]);
    if result.iter().all(|v| v.is_finite()) {
        Ok(result)
    } else {
        Err(CurveEvaluationError::NonFinite)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weighted_quarter_circle_is_exact() {
        let p = [[1., 0., 0.], [1., 0., 1.], [0., 0., 1.]];
        let w = [1., std::f64::consts::FRAC_1_SQRT_2, 1.];
        let k = [0., 0., 0., 1., 1., 1.];
        for i in 0..=100 {
            let p = rational_bspline_f64(&p, &w, 2, &k, i as f64 / 100.).unwrap();
            assert!((p[0] * p[0] + p[2] * p[2] - 1.).abs() < 1e-13)
        }
    }
    #[test]
    fn degree_three_weight_one_matches_bezier() {
        let p = [
            [-1., 0., 0.],
            [-0.5, 0., 0.75],
            [0.5, 0., -0.75],
            [1., 0., 0.],
        ];
        for i in 0..=20 {
            let t = i as f64 / 20.;
            let a = cubic_bezier_f64(p, t).unwrap();
            let b = rational_bspline_f64(&p, &[1.; 4], 3, &[0., 0., 0., 0., 1., 1., 1., 1.], t)
                .unwrap();
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-13)
            }
        }
    }
    #[test]
    fn invalid_knots_are_error_not_panic() {
        assert_eq!(
            rational_bspline_f64(&[[0.; 3]; 4], &[1.; 4], 3, &[0.; 8], 0.),
            Err(CurveEvaluationError::Knots)
        );
        assert_eq!(
            rational_bspline_f64(&[[0.; 3]; 4], &[1.; 4], 8, &[0.; 8], 0.),
            Err(CurveEvaluationError::Degree)
        );
    }
}
