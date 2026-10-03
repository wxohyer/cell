//! Allocation and resident forecasts, checked before geometry work starts.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeneratedEstimate {
    pub vertices: usize,
    pub triangles: usize,
    pub line_segments: usize,
    pub resident_bytes: u64,
}
fn mesh_estimate(vertices: usize, triangles: usize) -> Result<GeneratedEstimate, ParametricError> {
    let bytes = (vertices as u64)
        .checked_mul(48)
        .and_then(|v| {
            (triangles as u64)
                .checked_mul(12)
                .and_then(|i| v.checked_add(i))
        })
        .and_then(|v| {
            v.checked_add(
                std::mem::size_of::<GeneratedMesh>() as u64
                    + std::mem::size_of::<crate::asset::DecodedPrimitive>() as u64
                    + std::mem::size_of::<Vec<[f32; 2]>>() as u64,
            )
        })
        .ok_or(ParametricError::Budget)?;
    if vertices > MAX_GENERATED_VERTICES
        || triangles > MAX_GENERATED_TRIANGLES
        || bytes > MAX_GENERATED_BYTES
    {
        return Err(ParametricError::Budget);
    }
    Ok(GeneratedEstimate {
        vertices,
        triangles,
        line_segments: 0,
        resident_bytes: bytes,
    })
}
impl ParametricMesh {
    pub fn estimate(&self) -> Result<GeneratedEstimate, ParametricError> {
        self.validate_parameters()?;
        let (vertices, triangles, flat) = match self {
            Self::Plane(_) => (4, 2, false),
            Self::Cube(_) => (24, 12, false),
            Self::Circle(v) => (v.segments as usize + 2, v.segments as usize, false),
            Self::Grid(v) => (
                ((v.x_segments as usize) + 1) * ((v.z_segments as usize) + 1),
                2 * v.x_segments as usize * v.z_segments as usize,
                false,
            ),
            Self::UvSphere(v) => (
                ((v.longitude_segments as usize) + 1) * ((v.latitude_segments as usize) + 1),
                2 * v.longitude_segments as usize * (v.latitude_segments as usize - 1),
                v.normal_mode == NormalMode::Flat,
            ),
            Self::Cylinder(v) => {
                let n = v.radial_segments as usize;
                let h = v.height_segments as usize;
                let caps = usize::from(v.cap_bottom) + usize::from(v.cap_top);
                (
                    (n + 1) * (h + 1) + (n + 2) * caps,
                    2 * n * h + n * caps,
                    v.normal_mode == NormalMode::Flat,
                )
            }
            Self::Cone(v) => {
                let n = v.radial_segments as usize;
                let h = v.height_segments as usize;
                let caps = usize::from(v.cap_bottom && v.bottom_radius > 0.)
                    + usize::from(v.cap_top && v.top_radius > 0.);
                (
                    (n + 1) * (h + 1) + (n + 2) * caps,
                    n * (2 * h
                        - usize::from(v.bottom_radius == 0.)
                        - usize::from(v.top_radius == 0.))
                        + n * caps,
                    v.normal_mode == NormalMode::Flat,
                )
            }
            Self::Torus(v) => (
                ((v.major_segments as usize) + 1) * ((v.minor_segments as usize) + 1),
                2 * v.major_segments as usize * v.minor_segments as usize,
                v.normal_mode == NormalMode::Flat,
            ),
        };
        mesh_estimate(if flat { triangles * 3 } else { vertices }, triangles)
    }
    /// Structure and complete allocation estimate; final geometry still requires `validate`.
    pub fn validate_metadata(&self) -> Result<(), ParametricError> {
        self.estimate().map(|_| ())
    }
}
impl ParametricCurve {
    pub fn sampled_segment_count(&self) -> Result<usize, ParametricError> {
        self.validate_parameters()?;
        let (spans, samples) = match self {
            Self::Bezier(v) => (
                match &v.shape {
                    BezierShape::Circle { .. } => 4,
                    BezierShape::Free { points, closed } => points.len() - usize::from(!*closed),
                },
                v.samples_per_segment as usize,
            ),
            Self::Nurbs(v) => (
                match &v.shape {
                    NurbsShape::Circle { .. } => 4,
                    NurbsShape::Free { knots, .. } => {
                        knots.windows(2).filter(|p| p[0] < p[1]).count()
                    }
                },
                v.samples_per_segment as usize,
            ),
        };
        let count = spans.checked_mul(samples).ok_or(ParametricError::Budget)?;
        if count > MAX_CURVE_SEGMENTS {
            return Err(ParametricError::Budget);
        }
        Ok(count)
    }
    pub fn estimate(&self) -> Result<GeneratedEstimate, ParametricError> {
        let segments = self.sampled_segment_count()?;
        match self.output() {
            CurveOutput::Line { .. } => Ok(GeneratedEstimate {
                vertices: segments + usize::from(!self.is_closed()),
                triangles: 0,
                line_segments: segments,
                resident_bytes: (segments as u64 + 1) * 24
                    + std::mem::size_of::<GeneratedLine>() as u64,
            }),
            CurveOutput::Tube {
                radial_segments,
                cap_ends,
                ..
            } => {
                let n = *radial_segments as usize;
                let caps = 2 * usize::from(!self.is_closed() && *cap_ends);
                mesh_estimate(
                    (segments + 1) * (n + 1) + caps * (n + 2),
                    2 * segments * n + caps * n,
                )
            }
        }
    }
    pub fn validate_metadata(&self) -> Result<(), ParametricError> {
        self.estimate().map(|_| ())
    }
}
pub fn component_estimate(
    kind: &crate::document::SceneComponentKind,
) -> Result<Option<GeneratedEstimate>, ParametricError> {
    if let Some(v) = ParametricMesh::from_component(kind) {
        return v.estimate().map(Some);
    }
    if let Some(v) = ParametricCurve::from_component(kind) {
        return v.estimate().map(Some);
    }
    Ok(None)
}
