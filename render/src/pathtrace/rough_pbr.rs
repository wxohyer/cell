//! Intrinsic source preflight for the scalar full-reflective-PBR/rough layer.
//! These checks are renderer material facts, not source authorization or a Host token.
use super::input::TraceMaterial;
use cell_3d::asset::{AlphaMode, MaterialAsset, MaterialModel};

pub(super) fn author_candidate(material: &MaterialAsset) -> bool {
    let MaterialModel::Pbr {
        base_color,
        metallic,
        emissive,
        extensions,
        ..
    } = material.model
    else {
        return false;
    };
    let coat = extensions.clearcoat;
    let mut smooth = coat;
    smooth.roughness = 0.;
    coat.weight != 0.
        && coat.ior == 1.5
        && coat.roughness.is_finite()
        && (0.25..=1.).contains(&coat.roughness)
        && super::material_input::coat_cap(&smooth).is_ok_and(|v| v)
        && base_color[..3].iter().all(|v| unit_normal_or_zero(*v))
        && base_color[3] == 1.
        && unit_normal_or_zero(metallic)
        && unit_normal_or_zero(extensions.specular_weight)
        && extensions
            .specular_color
            .into_iter()
            .all(unit_normal_or_zero)
        && (metallic != 0. || extensions.specular_weight != 0.)
        && extensions.transmission.factor == 0.
        && emissive == [0.; 3]
        && matches!(material.alpha, AlphaMode::Opaque)
        && material.textures.is_empty()
}

pub(super) fn material_candidate(material: &TraceMaterial) -> bool {
    let coat = material.extensions.clearcoat;
    let mut smooth = coat;
    smooth.roughness = 0.;
    coat.weight != 0.
        && coat.ior == 1.5
        && coat.roughness.is_finite()
        && (0.25..=1.).contains(&coat.roughness)
        && super::material_input::coat_cap(&smooth).is_ok_and(|active| active)
        && material.base_color[..3]
            .iter()
            .all(|v| unit_normal_or_zero(f64::from(*v)))
        && material.base_color[3] == 1.
        && unit_normal_or_zero(f64::from(material.metallic))
        && unit_normal_or_zero(material.extensions.specular_weight)
        && material
            .extensions
            .specular_color
            .into_iter()
            .all(unit_normal_or_zero)
        && (material.metallic != 0. || material.extensions.specular_weight != 0.)
        && material.extensions.transmission.factor == 0.
        && material.emissive == [0.; 3]
        && material.alpha_cutoff.is_none()
        && !material.alpha_blend
        && material.texture_bindings().next().is_none()
}

fn unit_normal_or_zero(value: f64) -> bool {
    value.is_finite() && (0. ..=1.).contains(&value) && (value == 0. || (value as f32).is_normal())
}
