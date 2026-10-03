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
impl ParametricCurve {
    pub(crate) fn validate_parameters(&self) -> Result<(), ParametricError> {
        output(self.output())?;
        match self {
            Self::Bezier(v) => {
                if v.generator_version != 1 {
                    return Err(ParametricError::Version);
                }
                require(
                    segment(v.samples_per_segment, 1, 256),
                    "samples_per_segment",
                )?;
                match &v.shape {
                    BezierShape::Circle { radius } => require(dimension(*radius), "radius"),
                    BezierShape::Free { points, closed } => {
                        require(
                            (2..=MAX_CURVE_POINTS).contains(&points.len()),
                            "bezier point count",
                        )?;
                        let ids: std::collections::BTreeSet<_> =
                            points.iter().map(|p| p.id).collect();
                        if ids.len() != points.len() {
                            return Err(ParametricError::PointIdentity);
                        }
                        for p in points {
                            require(
                                position(p.position)
                                    && position(p.handle_left)
                                    && position(p.handle_right),
                                "bezier coordinates",
                            )?;
                            p.validate_handles()?;
                        }
                        if *closed {
                            require(points.len() >= 3, "closed bezier point count")?;
                            let distinct: std::collections::BTreeSet<_> = points
                                .iter()
                                .map(|p| p.position.map(|v| if v == 0. { 0 } else { v.to_bits() }))
                                .collect();
                            require(distinct.len() >= 3, "closed bezier distinct anchors")?;
                        }
                        let spans = if *closed {
                            points.len()
                        } else {
                            points.len() - 1
                        };
                        require(
                            spans * v.samples_per_segment as usize <= MAX_CURVE_SEGMENTS,
                            "curve sample budget",
                        )
                    }
                }
            }
            Self::Nurbs(v) => {
                if v.generator_version != 1 {
                    return Err(ParametricError::Version);
                }
                require(
                    segment(v.samples_per_segment, 1, 256),
                    "samples_per_segment",
                )?;
                match &v.shape {
                    NurbsShape::Circle { radius } => require(dimension(*radius), "radius"),
                    NurbsShape::Free {
                        points,
                        control_sequence,
                        degree,
                        knots,
                        closed,
                    } => {
                        require(
                            (2..=MAX_CURVE_POINTS).contains(&points.len()),
                            "nurbs point count",
                        )?;
                        let mut map = std::collections::BTreeMap::new();
                        for p in points {
                            if map.insert(p.id, p).is_some() {
                                return Err(ParametricError::PointIdentity);
                            }
                            require(
                                position(p.position)
                                    && p.weight.is_finite()
                                    && (0.0001..=10_000.).contains(&p.weight),
                                "nurbs coordinates or weight",
                            )?;
                        }
                        require(
                            control_sequence.len() == points.len() + usize::from(*closed),
                            "nurbs control sequence",
                        )?;
                        let referenced: std::collections::BTreeSet<_> =
                            control_sequence.iter().copied().collect();
                        if referenced != map.keys().copied().collect() {
                            return Err(ParametricError::PointIdentity);
                        }
                        if *closed {
                            require(
                                control_sequence.first() == control_sequence.last(),
                                "closed nurbs endpoints",
                            )?;
                        }
                        let inner = &control_sequence[..points.len()];
                        if inner
                            .iter()
                            .copied()
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            != points.len()
                        {
                            return Err(ParametricError::PointIdentity);
                        }
                        let positions: Vec<_> =
                            control_sequence.iter().map(|id| map[id].position).collect();
                        let weights: Vec<_> =
                            control_sequence.iter().map(|id| map[id].weight).collect();
                        math::geometry::curve::validate_rational_bspline_f64(
                            &positions,
                            &weights,
                            *degree as usize,
                            knots,
                        )
                        .map_err(|_| ParametricError::Invalid("nurbs knot/degree contract"))?;
                        let spans = knots.windows(2).filter(|k| k[0] < k[1]).count();
                        let samples = spans * v.samples_per_segment as usize;
                        require(samples <= MAX_CURVE_SEGMENTS, "curve sample budget")?;
                        if (samples as u64 + 1) * (*degree as u64 + 1) * (*degree as u64 + 2) / 2
                            > MAX_NURBS_WORK
                        {
                            return Err(ParametricError::Budget);
                        }
                        Ok(())
                    }
                }
            }
        }
    }
    pub fn validate(&self) -> Result<(), ParametricError> {
        generate_curve(self).map(|_| ())
    }
}
