//! Intrinsic source preflight for the scalar Lambert/rough layer.
//! These checks are renderer material facts, not source authorization or a Host token.
use super::input::{TraceMaterial, TraceScene};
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
        && base_color[..3]
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        && base_color[3] == 1.
        && metallic == 0.
        && extensions.specular_weight == 0.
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
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
        && material.base_color[3] == 1.
        && material.metallic == 0.
        && material.extensions.specular_weight == 0.
        && material.extensions.transmission.factor == 0.
        && material.emissive == [0.; 3]
        && material.alpha_cutoff.is_none()
        && !material.alpha_blend
        && material.texture_bindings().next().is_none()
}

pub(super) fn validate_candidate_vertex_colors(
    scene: &TraceScene<impl std::borrow::Borrow<cell_3d::asset::DecodedPrimitive>>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    for instance in &scene.instances {
        if cancelled() {
            return Err("preparation cancelled".into());
        }
        let material = scene
            .materials
            .get(instance.material)
            .ok_or("Invalid material index")?;
        if !material_candidate(material) && !super::rough_pbr::material_candidate(material) {
            continue;
        }
        let mesh = scene
            .meshes
            .get(instance.mesh)
            .ok_or("Invalid mesh index")?;
        // Scalar factor admission alone does not bound an effective HDR vertex
        // color. No source clamp/copy or replacement material is permitted.
        if let Some(colors) = &std::borrow::Borrow::borrow(&mesh.geometry).colors {
            for color in colors {
                if cancelled() {
                    return Err("preparation cancelled".into());
                }
                if color[..3]
                    .iter()
                    .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
                {
                    return Err("Rough coat vertex color exceeds effective unit-albedo profile; source retained".into());
                }
                if super::rough_pbr::material_candidate(material)
                    && color[..3].iter().enumerate().any(|(c, v)| {
                        let effective = f64::from(*v) * f64::from(material.base_color[c]);
                        (*v != 0. && !v.is_normal())
                            || (effective != 0. && effective < f64::from(f32::MIN_POSITIVE))
                    })
                {
                    return Err("Rough PBR effective vertex color is outside the normal-or-zero numeric domain; source retained".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathtrace::input::*;
    use cell_3d::asset::PbrClearcoat;

    fn material() -> TraceMaterial {
        TraceMaterial {
            base_color: [0.2, 0.3, 0.5, 1.],
            metallic: 0.,
            extensions: cell_3d::asset::PbrExtensions {
                specular_weight: 0.,
                clearcoat: PbrClearcoat {
                    weight: 0.25,
                    roughness: 0.5,
                    ior: 1.5,
                    tint: [1.; 3],
                },
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn scalar_source_preflight_does_not_modify_source() {
        let valid = material();
        let before = format!("{valid:?}");
        assert!(material_candidate(&valid));
        assert!(super::super::material_input::controlled_coat_material(&valid).unwrap());
        assert_eq!(format!("{valid:?}"), before);
        for mode in 0..8 {
            let mut changed = valid.clone();
            match mode {
                0 => changed.base_color[0] = f32::from_bits(1f32.to_bits() + 1),
                1 => changed.extensions.specular_weight = 1.,
                2 => changed.metallic = 0.1,
                3 => changed.extensions.clearcoat.roughness = 0.125,
                4 => changed.extensions.clearcoat.ior = 1.,
                5 => changed.alpha_blend = true,
                6 => changed.alpha_cutoff = Some(0.5),
                7 => changed.emissive[0] = 1.,
                _ => unreachable!(),
            }
            assert!(!material_candidate(&changed), "mode{mode}");
        }
    }
    #[test]
    fn vertex_colors_are_bounded_only_for_candidate_instances() {
        let mut scene = super::super::controlled_rough::tests::scene();
        scene.materials[0] = material();
        scene.meshes[0].geometry.colors = Some(vec![[1., 0.5, 0., 1.]; 4]);
        validate_candidate_vertex_colors(&scene, &|| false).unwrap();
        scene.meshes[0].geometry.colors.as_mut().unwrap()[0][0] =
            f32::from_bits(1f32.to_bits() + 1);
        let before = format!("{scene:?}");
        assert!(validate_candidate_vertex_colors(&scene, &|| false).is_err());
        assert_eq!(format!("{scene:?}"), before);
        scene.materials[0].extensions.clearcoat.weight = 0.;
        validate_candidate_vertex_colors(&scene, &|| false).unwrap();
    }
}
