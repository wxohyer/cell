//! Shared scalar subsurface capability and world-unit conversion.
use cell_3d::asset::{AlphaMode, MaterialAsset, MaterialModel, PbrExtensions};
pub(crate) fn active(e: &PbrExtensions) -> bool {
    e.subsurface.is_enabled()
}
pub(crate) fn coefficients(e: &PbrExtensions) -> Result<[f32; 3], String> {
    let mut result = [0.; 3];
    for (i, r) in e.subsurface.radius.into_iter().enumerate() {
        let path = r * e.subsurface.scale;
        if !path.is_finite() || !(1e-6..=1e6).contains(&path) {
            return Err("Unsupported subsurface mean free path outside [1e-6,1e6] world units; author value retained".into());
        }
        result[i] = (1. / path) as f32;
    }
    Ok(result)
}
pub(crate) fn extension_cap(e: &PbrExtensions) -> Result<(), String> {
    if !active(e) {
        return Ok(());
    }
    e.validate().map_err(|e| e.to_string())?;
    let w = e.subsurface.weight;
    if !(w == 1. || (1. / 65536. ..=1. - 1. / 65536.).contains(&w))
        || !(1. ..=4.).contains(&e.ior)
        || (e.ior != 1. && e.ior as f32 == 1.)
        || e.specular_weight != 1.
        || e.specular_color != [1.; 3]
        || e.clearcoat.is_enabled()
        || e.transmission.factor != 0.
        || !e.volume.is_neutral()
    {
        return Err("Unsupported subsurface requires weight 1 or [1/65536,1-1/65536], IOR [1,4], neutral specular/volume, no active clearcoat/transmission; author values retained".into());
    }
    coefficients(e)?;
    Ok(())
}
pub(crate) fn author_cap(m: &MaterialAsset) -> Result<(), String> {
    let MaterialModel::Pbr {
        base_color,
        metallic,
        emissive,
        normal_scale,
        extensions,
        ..
    } = m.model
    else {
        return Ok(());
    };
    if !active(&extensions) {
        return Ok(());
    }
    extension_cap(&extensions)?;
    if metallic != 0.
        || emissive != [0.; 3]
        || normal_scale != 1.
        || base_color[3] != 1.
        || base_color[..3]
            .iter()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
        || !m.double_sided
        || !matches!(m.alpha, AlphaMode::Opaque)
        || !m.textures.is_empty()
    {
        return Err("Unsupported subsurface requires scalar opaque double-sided nonmetal, unit alpha/normal scale, no maps or emission; base RGB is single-scattering albedo".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subsurface_coefficients_have_world_units_and_inactive_values_do_not_gate() {
        let mut e = PbrExtensions::default();
        e.subsurface.radius = [0.5, 1., 2.];
        e.subsurface.scale = 2.;
        e.subsurface.weight = 1.;
        assert_eq!(coefficients(&e).unwrap(), [1., 0.5, 0.25]);
        e.subsurface.radius = [f64::MAX; 3];
        assert!(extension_cap(&e).is_err());
        e.subsurface.weight = 0.;
        assert!(extension_cap(&e).is_ok());
    }
    #[test]
    fn subsurface_wrapped_diffuse_conserves_the_full_sphere_irradiance_budget() {
        // Independently integrate the documented local raster kernel over the
        // complete sphere. Its cosine-weighted integral must remain PI.
        for wrap in [0., 0.1, 0.5, 1.] {
            let n = 100000;
            let sum = (0..n)
                .map(|i| {
                    let mu = -1. + 2. * (i as f64 + 0.5) / n as f64;
                    (mu + wrap).max(0.) / (1. + wrap).powi(2)
                })
                .sum::<f64>()
                * 2.
                / n as f64;
            assert!((2. * sum - 1.).abs() < 1e-8);
        }
    }
}
