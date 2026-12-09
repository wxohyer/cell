use super::*;
pub(crate) fn require(b: bool, field: &'static str) -> Result<(), ParametricError> {
    if b {
        Ok(())
    } else {
        Err(ParametricError::Invalid(field))
    }
}
pub(crate) fn dimension(v: f64) -> bool {
    v.is_finite() && (0.0001..=100_000.).contains(&v)
}
pub(crate) fn version_uv(version: u32, uv: [f64; 2]) -> Result<(), ParametricError> {
    if version != PARAMETRIC_GENERATOR_VERSION {
        return Err(ParametricError::Version);
    }
    require(
        uv.into_iter()
            .all(|v| v.is_finite() && (0.0001..=10_000.).contains(&v)),
        "uv_scale",
    )
}
pub(crate) fn segment(n: u32, min: u32, max: u32) -> bool {
    (min..=max).contains(&n)
}
impl ParametricMesh {
    pub(crate) fn validate_parameters(&self) -> Result<(), ParametricError> {
        match self {
            Self::Plane(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.length) && dimension(v.width),
                    "plane dimensions",
                )
            }
            Self::Cube(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.length) && dimension(v.width) && dimension(v.height),
                    "cube dimensions",
                )
            }
            Self::Circle(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.radius) && segment(v.segments, 3, 512),
                    "circle parameters",
                )
            }
            Self::UvSphere(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.radius)
                        && segment(v.longitude_segments, 3, 512)
                        && segment(v.latitude_segments, 2, 256),
                    "sphere parameters",
                )
            }
            Self::Cylinder(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.radius)
                        && dimension(v.height)
                        && segment(v.radial_segments, 3, 512)
                        && segment(v.height_segments, 1, 256),
                    "cylinder parameters",
                )
            }
            Self::Cone(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    [v.bottom_radius, v.top_radius]
                        .into_iter()
                        .all(|r| r.is_finite() && (0.0..=100_000.).contains(&r))
                        && (dimension(v.bottom_radius) || dimension(v.top_radius))
                        && dimension(v.height)
                        && segment(v.radial_segments, 3, 512)
                        && segment(v.height_segments, 1, 256),
                    "cone parameters",
                )
            }
            Self::Torus(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.major_radius)
                        && dimension(v.minor_radius)
                        && v.major_radius > v.minor_radius
                        && segment(v.major_segments, 3, 512)
                        && segment(v.minor_segments, 3, 512),
                    "torus parameters",
                )
            }
            Self::Grid(v) => {
                version_uv(v.generator_version, v.uv_scale)?;
                require(
                    dimension(v.length)
                        && dimension(v.width)
                        && segment(v.x_segments, 1, 512)
                        && segment(v.z_segments, 1, 512),
                    "grid parameters",
                )
            }
        }
    }
    /// Validate author fields and the actual f32 renderer result, including extreme aspect ratios.
    pub fn validate(&self) -> Result<(), ParametricError> {
        generate_mesh(self).map(|_| ())
    }
}
pub(crate) fn position(v: [f64; 3]) -> bool {
    v.into_iter().all(|v| v.is_finite() && v.abs() <= 100_000.)
}
pub(crate) fn output(v: &CurveOutput) -> Result<(), ParametricError> {
    match v {
        CurveOutput::Line {
            width_pixels,
            color_linear,
        } => require(
            width_pixels.is_finite()
                && (1.0..=16.0).contains(width_pixels)
                && color_linear
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            "line output",
        ),
        CurveOutput::Tube {
            radius,
            radial_segments,
            ..
        } => require(
            dimension(*radius) && segment(*radial_segments, 3, 64),
            "tube output",
        ),
    }
}
impl Curve {
    pub(crate) fn validate_parameters(&self) -> Result<(), ParametricError> {
        output(&self.output)?;
        require(segment(self.resolution_u, 1, 256), "resolution_u")?;
        require(self.path_duration >= 1, "path_duration")?;
        require(self.eval_time.is_finite(), "eval_time")?;
        require(!self.splines.is_empty(), "curve splines")?;
        let mut seen_ids = std::collections::BTreeSet::new();
        let mut total_points = 0usize;
        let mut total_segments = 0usize;
        for spline in &self.splines {
            require(segment(spline.resolution_u, 1, 256), "spline resolution_u")?;
            match spline.spline_type {
                SplineType::Bezier => {
                    require(spline.points.is_empty(), "bezier spline bpoints")?;
                    let count = spline.bezier_points.len();
                    require((2..=MAX_CURVE_POINTS).contains(&count), "bezier point count")?;
                    total_points += count;
                    for p in &spline.bezier_points {
                        if !seen_ids.insert(p.id) {
                            return Err(ParametricError::PointIdentity);
                        }
                        require(
                            position(p.co)
                                && position(p.handle_left)
                                && position(p.handle_right)
                                && p.tilt.is_finite()
                                && p.radius.is_finite()
                                && (0.0001..=10_000.0).contains(&p.radius)
                                && p.weight.is_finite()
                                && (0.0..=10_000.0).contains(&p.weight),
                            "bezier point attributes",
                        )?;
                    }
                    if spline.use_cyclic_u {
                        require(count >= 3, "closed bezier point count")?;
                    }
                    let spans = if spline.use_cyclic_u { count } else { count - 1 };
                    total_segments = total_segments
                        .checked_add(spans * spline.resolution_u as usize)
                        .ok_or(ParametricError::Budget)?;
                }
                SplineType::Poly => {
                    require(spline.bezier_points.is_empty(), "poly spline bezier points")?;
                    let count = spline.points.len();
                    require((2..=MAX_CURVE_POINTS).contains(&count), "poly point count")?;
                    total_points += count;
                    for p in &spline.points {
                        if !seen_ids.insert(p.id) {
                            return Err(ParametricError::PointIdentity);
                        }
                        require(
                            position(p.xyz())
                                && p.co[3].is_finite()
                                && (0.0001..=10_000.0).contains(&p.co[3])
                                && p.tilt.is_finite()
                                && p.radius.is_finite()
                                && (0.0001..=10_000.0).contains(&p.radius)
                                && p.weight.is_finite()
                                && (0.0..=10_000.0).contains(&p.weight),
                            "poly point attributes",
                        )?;
                    }
                    if spline.use_cyclic_u {
                        require(count >= 3, "closed poly point count")?;
                    }
                    let spans = if spline.use_cyclic_u { count } else { count - 1 };
                    total_segments = total_segments
                        .checked_add(spans)
                        .ok_or(ParametricError::Budget)?;
                }
                SplineType::Nurbs => {
                    require(spline.bezier_points.is_empty(), "nurbs spline bezier points")?;
                    let count = spline.points.len();
                    require((2..=MAX_CURVE_POINTS).contains(&count), "nurbs point count")?;
                    require(segment(spline.order_u, 2, 6), "nurbs order_u")?;
                    total_points += count;
                    for p in &spline.points {
                        if !seen_ids.insert(p.id) {
                            return Err(ParametricError::PointIdentity);
                        }
                        require(
                            position(p.xyz())
                                && p.co[3].is_finite()
                                && (0.0001..=10_000.0).contains(&p.co[3])
                                && p.tilt.is_finite()
                                && p.radius.is_finite()
                                && (0.0001..=10_000.0).contains(&p.radius)
                                && p.weight.is_finite()
                                && (0.0..=10_000.0).contains(&p.weight),
                            "nurbs point attributes",
                        )?;
                    }
                    if spline.use_cyclic_u {
                        require(count >= 3, "closed nurbs point count")?;
                    }
                    let eval = curve_edit::compute_nurbs_eval_data(spline)?;
                    let spans = (eval.degree..eval.positions.len())
                        .filter(|&i| eval.knots[i] < eval.knots[i + 1])
                        .count();
                    let samples = spans * spline.resolution_u as usize;
                    total_segments = total_segments
                        .checked_add(samples)
                        .ok_or(ParametricError::Budget)?;
                    let degree = eval.degree as u64;
                    if (samples as u64 + 1) * (degree + 1) * (degree + 2) / 2 > MAX_NURBS_WORK {
                        return Err(ParametricError::Budget);
                    }
                }
            }
        }
        require(total_points <= MAX_CURVE_POINTS * 4, "curve total point budget")?;
        require(total_segments <= MAX_CURVE_SEGMENTS, "curve sample budget")?;
        Ok(())
    }
    pub fn validate(&self) -> Result<(), ParametricError> {
        generate_curve(self).map(|_| ())
    }
}
