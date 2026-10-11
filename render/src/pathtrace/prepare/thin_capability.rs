//! Shared controlled first-profile material and geometry checks.
//! These borrowed O(1) checks are not Source authorization or a GPU certificate.
//! The caller still runs canonical validation/packing and preserves exact owners.
use super::{GpuInstance, GpuTriangle};
use crate::pathtrace::input::{Matrix4, TraceMaterial};

const MIN_FACTOR: f64 = 1. / 65_536.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ThinCapRejection {
    FactorRange,
    IorRange,
    NonNeutralSpecular,
    NonSmoothOrMetal,
    AlphaOrSidedness,
    Emission,
    DisallowedMap,
    InvalidBaseFactor,
    SourceNormals,
    NonFiniteTriangle,
    NonUnitAxisPlane,
    PackedNormal,
    NonControlledWorld,
    PackedTransformMismatch,
}
impl ThinCapRejection {
    pub(super) const fn reason(self) -> &'static str {
        match self {
            Self::FactorRange => "thin factor outside the controlled first-profile range",
            Self::IorRange => "thin IOR outside 0, 1, or [1.01, 4]",
            Self::NonNeutralSpecular => "thin requires neutral specular factors",
            Self::NonSmoothOrMetal => "thin requires exactly smooth nonmetal material",
            Self::AlphaOrSidedness => "thin requires opaque double-sided material",
            Self::Emission => "thin requires zero emission factor",
            Self::DisallowedMap => "thin does not support normal, MR, or specular maps",
            Self::InvalidBaseFactor => "thin base factor must be finite and within [0, 1]",
            Self::SourceNormals => "controlled thin requires source normals to be absent",
            Self::NonFiniteTriangle => "controlled thin packed triangle must be finite",
            Self::NonUnitAxisPlane => "thin requires the controlled unit-axis plane",
            Self::PackedNormal => "thin packed normals do not match the controlled face",
            Self::NonControlledWorld => "thin effective world is outside the finite scale set",
            Self::PackedTransformMismatch => {
                "thin packed transform does not match its effective world"
            }
        }
    }
}
impl std::fmt::Display for ThinCapRejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.reason())
    }
}

/// Only this check constructs the copyable inputs. No persistent/render capability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ThinMaterialInputs {
    factor: f32,
    eta: f32,
}
impl ThinMaterialInputs {
    /// None means *no thin restriction*, not that the old material validator passed.
    /// Host/mapper remains responsible for the entire authorized texture closure.
    /// Resolved tint, mu, numeric products and whole-scene Blend are later checks.
    pub(super) fn from_trace_material(
        material: &TraceMaterial,
    ) -> Result<Option<Self>, ThinCapRejection> {
        if crate::pathtrace::solid::active(&material.extensions) {
            return Ok(None);
        }
        let t = material.extensions.transmission.factor;
        if t == 0. {
            return Ok(None);
        }
        if !t.is_finite() || !(t == 1. || (MIN_FACTOR..=1. - MIN_FACTOR).contains(&t)) {
            return Err(ThinCapRejection::FactorRange);
        }
        let factor = t as f32;
        if !factor.is_finite() || factor == 0. || (t != 1. && factor == 1.) {
            return Err(ThinCapRejection::FactorRange);
        }
        let eta = material.extensions.ior;
        if !eta.is_finite() || !(eta == 0. || eta == 1. || (1.01..=4.).contains(&eta)) {
            return Err(ThinCapRejection::IorRange);
        }
        if material.extensions.specular_weight != 1.
            || material.extensions.specular_color != [1.; 3]
        {
            return Err(ThinCapRejection::NonNeutralSpecular);
        }
        if material.roughness != 0. || material.metallic != 0. {
            return Err(ThinCapRejection::NonSmoothOrMetal);
        }
        if !material.double_sided || material.alpha_blend || material.alpha_cutoff.is_some() {
            return Err(ThinCapRejection::AlphaOrSidedness);
        }
        if material.emissive != [0.; 3] {
            return Err(ThinCapRejection::Emission);
        }
        if material.maps[1].is_some()
            || material.maps[2].is_some()
            || material.specular_maps.iter().any(Option::is_some)
        {
            return Err(ThinCapRejection::DisallowedMap);
        }
        if material
            .base_color
            .iter()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        {
            return Err(ThinCapRejection::InvalidBaseFactor);
        }
        Ok(Some(Self {
            factor,
            eta: eta as f32,
        }))
    }
    pub(super) const fn factor(self) -> f32 {
        self.factor
    }
    pub(super) const fn eta(self) -> f32 {
        self.eta
    }
}

/// Private constructor, local orientation only, never a Source-owner proof.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FlatAxisSummary {
    axis: u8,
    local_sign: i8,
}

/// Inspect an already produced triangle; do not decode, generate/normalize normals,
/// skip degenerates, alter ordinal metadata or produce a second geometry array.
/// source_normals_none must come from the corresponding borrowed source primitive.
pub(super) fn check_packed_triangle(
    triangle: &GpuTriangle,
    source_normals_none: bool,
) -> Result<FlatAxisSummary, ThinCapRejection> {
    if !source_normals_none {
        return Err(ThinCapRejection::SourceNormals);
    }
    if triangle
        .positions
        .iter()
        .chain(&triangle.normals)
        .any(|v| v[..3].iter().any(|c| !c.is_finite()))
    {
        return Err(ThinCapRejection::NonFiniteTriangle);
    }
    for axis in 0..3 {
        if triangle.positions[0][axis] != triangle.positions[1][axis]
            || triangle.positions[0][axis] != triangle.positions[2][axis]
        {
            continue;
        }
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        let a = triangle.positions[1][u] - triangle.positions[0][u];
        let b = triangle.positions[1][v] - triangle.positions[0][v];
        let c = triangle.positions[2][u] - triangle.positions[0][u];
        let d = triangle.positions[2][v] - triangle.positions[0][v];
        // Finite first collection: all planar edge components are 0 or +/-1.
        // Unit rectangles' second triangle is included; no unrestricted shear.
        if [a, b, c, d].iter().any(|x| ![-1., 0., 1.].contains(x)) {
            continue;
        }
        let ad = a * d;
        let bc = b * c;
        if !((ad.abs() == 1. && bc == 0.) || (ad == 0. && bc.abs() == 1.)) {
            continue;
        }
        let sign = if ad - bc > 0. { 1 } else { -1 };
        for normal in &triangle.normals {
            for component in 0..3 {
                let expected = if component == axis { sign as f32 } else { 0. };
                if normal[component] != expected {
                    return Err(ThinCapRejection::PackedNormal);
                }
            }
        }
        return Ok(FlatAxisSummary {
            axis: axis as u8,
            local_sign: sign,
        });
    }
    Err(ThinCapRejection::NonUnitAxisPlane)
}

/// The actual canonical/pose-composed effective world is required, not its f32
/// surrogate. This rejects f64 micro-shear/nonuniform scale narrowed to the same
/// packed bits. Existing packing still owns translation/origin/bounds checks.
pub(super) fn check_packed_instance(
    _summary: FlatAxisSummary,
    actual_world: &Matrix4,
    instance: &GpuInstance,
) -> Result<(), ThinCapRejection> {
    if actual_world.iter().flatten().any(|v| !v.is_finite())
        || actual_world[3][3] != 1.
        || (0..3).any(|i| actual_world[i][3] != 0.)
        || (0..3).any(|col| (0..3).any(|row| col != row && actual_world[col][row] != 0.))
    {
        return Err(ThinCapRejection::NonControlledWorld);
    }
    let diagonal = std::array::from_fn::<_, 3, _>(|i| actual_world[i][i]);
    let unity = diagonal.iter().all(|v| v.abs() == 1.);
    let dyadic = [1. / 1024., 1024.]
        .iter()
        .any(|scale| diagonal == [*scale; 3]);
    if !unity && !dyadic {
        return Err(ThinCapRejection::NonControlledWorld);
    }
    if instance
        .world
        .iter()
        .chain(&instance.inverse)
        .chain(&instance.normal)
        .flatten()
        .any(|v| !v.is_finite())
    {
        return Err(ThinCapRejection::PackedTransformMismatch);
    }
    for row in 0..3 {
        for col in 0..3 {
            let expected_world = if row == col { diagonal[row] as f32 } else { 0. };
            let expected_inverse = if row == col {
                (1. / diagonal[row]) as f32
            } else {
                0.
            };
            if instance.world[row][col] != expected_world
                || instance.inverse[row][col] != expected_inverse
                || instance.normal[row][col] != expected_inverse
            {
                return Err(ThinCapRejection::PackedTransformMismatch);
            }
        }
        if instance.normal[row][3] != 0. {
            return Err(ThinCapRejection::PackedTransformMismatch);
        }
    }
    let negative = diagonal.iter().filter(|v| **v < 0.).count() % 2 != 0;
    if instance.meta[2] != u32::from(negative) {
        return Err(ThinCapRejection::PackedTransformMismatch);
    }
    Ok(())
}

#[cfg(test)]
#[path = "thin_capability_tests.rs"]
mod tests;
