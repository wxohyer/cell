//! Derived scalar closed-dielectric capability. No author or Source permission.
use super::input::{TraceMaterial, TraceResult};
use cell_3d::asset::{PbrExtensions, PbrTransmissionProfile};

pub(super) fn closed_medium(e: &PbrExtensions) -> bool {
    active(e) || crate::subsurface::active(e)
}
pub(super) fn active(e: &PbrExtensions) -> bool {
    e.transmission.profile == PbrTransmissionProfile::Solid && e.transmission.factor != 0.
}
pub(super) fn extension_cap(e: &PbrExtensions) -> TraceResult<()> {
    if !active(e) {
        return Ok(());
    }
    if e.transmission.factor != 1.
        || !(1. ..=4.).contains(&e.ior)
        || e.specular_weight != 1.
        || e.specular_color != [1.; 3]
        || !e.clearcoat.is_neutral()
        || crate::subsurface::active(e)
    {
        return Err("Unsupported solid glass requires full transmission, IOR [1,4], neutral specular and clearcoat; author values retained".into());
    }
    let eta = e.ior as f32;
    if !eta.is_finite() || (e.ior != 1. && eta == 1.) {
        return Err("Unsupported solid IOR loses its interface when narrowed".into());
    }
    for c in e.volume.attenuation_color {
        if !(1. / 65536. ..=1.).contains(&c) {
            return Err("Unsupported solid attenuation color must be in [1/65536,1]; zero/extreme author values retained".into());
        }
    }
    if !(1e-6..=1e6).contains(&e.volume.attenuation_distance) {
        return Err(
            "Unsupported solid attenuation distance outside finite world-unit range".into(),
        );
    }
    absorption(e)?;
    Ok(())
}
pub(super) fn absorption(e: &PbrExtensions) -> TraceResult<[f32; 3]> {
    let mut out = [0.; 3];
    for (i, c) in e.volume.attenuation_color.into_iter().enumerate() {
        let value = -c.ln() / e.volume.attenuation_distance;
        out[i] = value as f32;
        if !value.is_finite() || value < 0. || (value > 0. && !out[i].is_normal()) {
            return Err(
                "Unsupported solid absorption coefficient outside normal finite f32".into(),
            );
        }
    }
    Ok(out)
}
pub(super) fn material_cap(m: &TraceMaterial) -> TraceResult<()> {
    if !active(&m.extensions) {
        return Ok(());
    }
    extension_cap(&m.extensions)?;
    if m.metallic != 0.
        || m.base_color != [1.; 4]
        || m.emissive != [0.; 3]
        || m.alpha_blend
        || m.alpha_cutoff.is_some()
        || !m.double_sided
        || m.texture_bindings().next().is_some()
        || m.normal_scale != 1.
        || !m.roughness.is_finite()
        || !(0. ..=1.).contains(&m.roughness)
    {
        return Err("Unsupported solid glass requires scalar white nonmetal opaque double-sided material with no emission/maps; use volume color for absorption".into());
    }
    Ok(())
}
