//! Pure Domain Material -> immutable trace input mapping. Hosts own all resource reads/proofs.
use super::input::*;
use cell_3d::asset::{
    AlphaMode, MaterialAsset, MaterialModel, PbrClearcoat, PbrExtensions, TextureBinding,
    TextureUsage,
};

fn unsupported(field: &str) -> String {
    format!("Unsupported pathtrace material {field}")
}
fn gpu_range(value: f64, field: &str) -> TraceResult<()> {
    // CPU conversion admission stays in f64; extension factors narrow only when packed.
    // Nonzero subnormals can pass here. This does not qualify GPU FTZ behavior
    // or guarantee every arithmetic product retains positive support.
    let smallest_rounding_boundary = f64::from(f32::from_bits(1)) * 0.5;
    if !value.is_finite()
        || value.abs() > f64::from(f32::MAX)
        || (value != 0. && value.abs() <= smallest_rounding_boundary)
    {
        return Err(unsupported(&format!(
            "{field}: outside finite nonzero f32 range; author value retained"
        )));
    }
    Ok(())
}
fn narrow(value: f64, field: &str) -> TraceResult<f32> {
    gpu_range(value, field)?;
    Ok(value as f32)
}
fn narrow_array<const N: usize>(values: [f64; N], field: &str) -> TraceResult<[f32; N]> {
    let mut out = [0.; N];
    for (out, value) in out.iter_mut().zip(values) {
        *out = narrow(value, field)?;
    }
    Ok(out)
}
/// A raw TraceMaterial must pass the same finite scalar capability as Domain input.
pub(super) fn anisotropy_material_cap(value: &TraceMaterial) -> TraceResult<()> {
    let a = value.extensions.anisotropy;
    if a.strength == 0. {
        return Ok(());
    }
    if !(a.strength as f32).is_normal() || (a.rotation != 0. && !(a.rotation as f32).is_normal()) {
        return Err(unsupported(
            "anisotropy scalar outside normal f32 range; author value retained",
        ));
    }
    if value.metallic != 1.
        || !(0.1..=1.).contains(&value.roughness)
        || value.alpha_blend
        || value.alpha_cutoff.is_some()
        || value.texture_bindings().next().is_some()
        || value.extensions.clearcoat.weight != 0.
        || value.extensions.transmission.factor != 0.
    {
        return Err(unsupported(crate::anisotropy::PROFILE));
    }
    gpu_range(a.strength, "anisotropy strength")?;
    gpu_range(a.rotation, "anisotropy rotation")?;
    Ok(())
}

/// Scalar surface-layer capability: smooth, exact matched IOR, or the
/// IOR1.5 rough interval. The latter also needs the complete unit-albedo
/// Lambert material predicate; scalar coat parameters alone do not admit it.
/// This is not authority,
/// texture loading, a renderer selection flag, or an authored-value mutation.
/// Callers validating a Domain material still validate its complete author block.
/// Dormant weight0 takes the legacy path before any coat narrowing or cap math.
pub(super) fn coat_cap(value: &PbrClearcoat) -> TraceResult<bool> {
    if value.weight == 0. {
        return Ok(false);
    }
    const MIN: f64 = 1. / 65536.;
    if !value.weight.is_finite()
        || !(value.weight == 1. || (MIN..=1. - MIN).contains(&value.weight))
        || !value.roughness.is_finite()
        || !(0. ..=1.).contains(&value.roughness)
        || (value.roughness != 0.
            && value.ior != 1.
            && !(value.ior == 1.5 && (0.25..=1.).contains(&value.roughness)))
        || !value.ior.is_finite()
        || !(value.ior == 0. || value.ior == 1. || (1.01..=4.).contains(&value.ior))
        || value
            .tint
            .iter()
            .any(|x| !x.is_finite() || *x < 0. || *x > 1. || (*x > 0. && *x < MIN))
    {
        return Err(unsupported(
            "clearcoat outside the smooth, exact matched-IOR or IOR1.5 rough scalar profile; author value retained",
        ));
    }
    gpu_range(value.roughness, "clearcoat roughness")?;
    Ok(true)
}
/// Additional factors for an already-frozen trace material. Full scene
/// Thin+Coat mutual exclusion remains the preparation owner's responsibility.
pub(super) fn controlled_coat_material(value: &TraceMaterial) -> TraceResult<bool> {
    if !coat_cap(&value.extensions.clearcoat)? {
        return Ok(false);
    }
    if value.extensions.transmission.factor != 0. || value.emissive != [0.; 3] || value.alpha_blend
    {
        return Err(unsupported(
            "clearcoat requires no thin transmission, zero emission and non-Blend alpha; author value retained",
        ));
    }
    if value.extensions.clearcoat.roughness != 0.
        && value.extensions.clearcoat.ior != 1.
        && !super::rough_lambert::material_candidate(value)
        && !super::rough_pbr::material_candidate(value)
    {
        return Err(unsupported(
            "rough clearcoat requires scalar opaque reflective PBR base with effective albedo <=1; author value retained",
        ));
    }
    Ok(true)
}
/// Independent ABI32 tail, keeping raw coating IOR distinct from base derivedF0.
/// Inactive author parameters are preserved but neither cast nor packed.
pub(super) fn coat_records(value: &PbrExtensions) -> TraceResult<([f32; 4], [f32; 4])> {
    coat_records_with_qualification(value, None)
}
pub(super) fn coat_records_with_qualification(
    value: &PbrExtensions,
    qualification: Option<&super::controlled_rough::R1SourceQualification<'_>>,
) -> TraceResult<([f32; 4], [f32; 4])> {
    extension_range_with_qualification(value, qualification)?;
    if let Some(owner) = qualification {
        owner.validate_extensions(value)?;
        let coat = &value.clearcoat;
        if coat.weight == 0. {
            return Ok(([0.; 4], [0.; 4]));
        }
        return Ok((
            [
                coat.weight as f32,
                coat.roughness as f32,
                coat.ior as f32,
                0.,
            ],
            [
                coat.tint[0] as f32,
                coat.tint[1] as f32,
                coat.tint[2] as f32,
                0.,
            ],
        ));
    }
    let coat = &value.clearcoat;
    if !coat_cap(coat)? {
        return Ok(([0.; 4], [0.; 4]));
    }
    Ok((
        [
            coat.weight as f32,
            coat.roughness as f32,
            coat.ior as f32,
            0.,
        ],
        [
            coat.tint[0] as f32,
            coat.tint[1] as f32,
            coat.tint[2] as f32,
            0.,
        ],
    ))
}

pub(super) fn extension_range(value: &PbrExtensions) -> TraceResult<()> {
    extension_range_with_qualification(value, None)
}
pub(super) fn extension_range_with_qualification(
    value: &PbrExtensions,
    qualification: Option<&super::controlled_rough::R1SourceQualification<'_>>,
) -> TraceResult<()> {
    crate::material_layers::validate_extensions(value).map_err(unsupported)?;
    if let Some(owner) = qualification {
        return owner.validate_extensions(value);
    }
    value.validate().map_err(|e| e.to_string())?;
    crate::sheen::record(value).map_err(unsupported)?;
    if crate::subsurface::active(value) {
        return crate::subsurface::extension_cap(value);
    }
    if super::solid::active(value) {
        return super::solid::extension_cap(value);
    }
    let active_coat = coat_cap(&value.clearcoat)?;
    let t = value.transmission.factor;
    if active_coat && t != 0. {
        return Err(unsupported(
            "clearcoat and thin transmission cannot be combined in this first rendering profile; author value retained",
        ));
    }
    if t != 0.
        && (!(t == 1. || (1. / 65536. ..=1. - 1. / 65536.).contains(&t))
            || !(value.ior == 0. || value.ior == 1. || (1.01..=4.).contains(&value.ior))
            || value.specular_weight != 1.
            || value.specular_color != [1.; 3])
    {
        return Err(unsupported(
            "thin transmission outside the controlled first profile; author value retained",
        ));
    }
    gpu_range(value.specular_weight, "specular weight")?;
    for component in value.specular_color {
        gpu_range(component, "specular color")?;
    }
    Ok(())
}

/// Map one validated author material without I/O or Project/Arena dependencies.
/// `resolve` returns its already authorized frozen TraceTexture index. It is called
/// for the six sampled roles; Hosts must still authorize the complete seven-role
/// author closure, including AO (not multiplied into the physical path integrator).
/// Missing/invalid resources must be returned as errors, never default indices.
/// Recipe-only CPU staging preserves a controlled rough author candidate.
/// This is not renderer capability: the whole Scene/config plan must qualify it
/// before estimate/prepare/Job creation. Ordinary material mapping stays strict.
pub(in crate::pathtrace) fn map_recipe_material(
    material: &MaterialAsset,
    resolve: impl FnMut(&TextureBinding) -> TraceResult<usize>,
) -> TraceResult<TraceMaterial> {
    material.validate().map_err(|e| e.to_string())?;
    if let MaterialModel::Pbr { extensions, .. } = material.model {
        crate::material_layers::validate_extensions(&extensions).map_err(unsupported)?;
    }
    crate::anisotropy::validate_material(material).map_err(unsupported)?;
    crate::subsurface::author_cap(material)?;
    if let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        extensions,
        ..
    } = material.model
    {
        if extensions.clearcoat.weight != 0.
            && extensions.clearcoat.roughness != 0.
            && extensions.clearcoat.ior != 1.
            && !super::rough_lambert::author_candidate(material)
            && !super::rough_pbr::author_candidate(material)
        {
            let coat = extensions.clearcoat;
            let mut rest = extensions;
            rest.clearcoat = Default::default();
            if coat.weight != 1.
                || coat.roughness != 1.
                || coat.ior != 1.5
                || coat.tint != [0.; 3]
                || rest != PbrExtensions::NEUTRAL
                || base_color != [1.; 4]
                || metallic != 0.
                || roughness != 0.5
                || emissive != [0.; 3]
                || normal_scale != 1.
                || material.double_sided
                || !matches!(material.alpha, AlphaMode::Opaque)
                || !material.textures.is_empty()
            {
                return Err(unsupported(
                    "Recipe candidate outside first controlled r1 factors; author value retained",
                ));
            }
            return Ok(TraceMaterial {
                name: String::new(),
                base_color: narrow_array(base_color, "base color")?,
                metallic: narrow(metallic, "metallic")?,
                roughness: narrow(roughness, "roughness")?,
                emissive: narrow_array(emissive, "emissive")?,
                normal_scale: narrow(normal_scale, "normal scale")?,
                double_sided: false,
                extensions,
                ..Default::default()
            });
        }
    }
    map_material(material, resolve)
}

pub fn map_material(
    material: &MaterialAsset,
    mut resolve: impl FnMut(&TextureBinding) -> TraceResult<usize>,
) -> TraceResult<TraceMaterial> {
    material.validate().map_err(|e| e.to_string())?;
    if let MaterialModel::Pbr { extensions, .. } = material.model {
        crate::material_layers::validate_extensions(&extensions).map_err(unsupported)?;
    }
    crate::anisotropy::validate_material(material).map_err(unsupported)?;
    crate::subsurface::author_cap(material)?;
    if let MaterialModel::Pbr { extensions, .. } = material.model {
        if extensions.clearcoat.weight != 0.
            && extensions.clearcoat.roughness != 0.
            && extensions.clearcoat.ior != 1.
            && !super::rough_lambert::author_candidate(material)
            && !super::rough_pbr::author_candidate(material)
        {
            return Err(unsupported(
                "rough clearcoat scalar reflective PBR base/albedo/texture profile; author value retained",
            ));
        }
    }
    let MaterialModel::Pbr {
        base_color,
        metallic,
        roughness,
        emissive,
        normal_scale,
        extensions,
        ..
    } = material.model
    else {
        return Err(unsupported(
            "model: Unlit and MatCap are not physical BSDFs",
        ));
    };
    extension_range(&extensions)?;
    if super::solid::active(&extensions) {
        if base_color != [1.; 4] || metallic != 0. || emissive != [0.; 3] || normal_scale != 1. {
            return Err(unsupported(
                "solid glass requires authored white base, zero metallic/emission and unit normal scale; author values retained",
            ));
        }
        let candidate = TraceMaterial {
            base_color: narrow_array(base_color, "base color")?,
            metallic: narrow(metallic, "metallic")?,
            roughness: narrow(roughness, "roughness")?,
            emissive: narrow_array(emissive, "emissive")?,
            normal_scale: narrow(normal_scale, "normal scale")?,
            extensions,
            double_sided: material.double_sided,
            alpha_blend: matches!(material.alpha, AlphaMode::Blend),
            alpha_cutoff: if matches!(material.alpha, AlphaMode::Mask { .. }) {
                Some(0.5)
            } else {
                None
            },
            ..Default::default()
        };
        if !material.textures.is_empty() {
            return Err(unsupported(
                "solid glass has no texture maps in this profile",
            ));
        }
        super::solid::material_cap(&candidate)?;
    }

    // Reject positive authored emission in f64 before narrowing, including
    // values which could otherwise round to zero, and before resource reads.
    if coat_cap(&extensions.clearcoat)?
        && (emissive != [0.; 3] || matches!(material.alpha, AlphaMode::Blend))
    {
        return Err(unsupported(
            "clearcoat requires zero emission and non-Blend alpha; author value retained",
        ));
    }
    if extensions.transmission.factor != 0.
        && !super::solid::active(&extensions)
        && (metallic != 0.
            || roughness != 0.
            || emissive != [0.; 3]
            || !material.double_sided
            || !matches!(material.alpha, AlphaMode::Opaque))
    {
        return Err(unsupported(
            "thin transmission requires authored smooth nonmetal, zero emission, opaque double-sided factors; author value retained",
        ));
    }
    if emissive.iter().any(|v| *v > 1e8) {
        return Err(unsupported("emissive exceeds this rendering profile"));
    }
    for binding in &material.textures {
        if binding.usage == TextureUsage::Occlusion {
            continue;
        }
        if binding
            .transform
            .offset
            .iter()
            .chain(binding.transform.scale.iter())
            .chain(std::iter::once(&binding.transform.rotation))
            .any(|v| !v.is_finite() || v.abs() >= 1e8)
        {
            return Err(unsupported(
                "texture transform exceeds this rendering profile",
            ));
        }
    }
    let mut result = TraceMaterial {
        base_color: narrow_array(base_color, "base color")?,
        metallic: narrow(metallic, "metallic")?,
        roughness: narrow(roughness, "roughness")?,
        emissive: narrow_array(emissive, "emissive")?,
        normal_scale: narrow(normal_scale, "normal scale")?,
        double_sided: material.double_sided,
        alpha_cutoff: match material.alpha {
            AlphaMode::Mask { cutoff } => Some(narrow(cutoff, "alpha cutoff")?),
            _ => None,
        },
        alpha_blend: matches!(material.alpha, AlphaMode::Blend),
        extensions,
        ..Default::default()
    };
    // Check static material capability before any authorized resource resolver.
    // Presence-only bindings carry no second identity or texture contents.
    if extensions.transmission.factor != 0. && !super::solid::active(&extensions) {
        let mut presence = TraceMaterial {
            name: String::new(),
            base_color: result.base_color,
            metallic: result.metallic,
            roughness: result.roughness,
            emissive: result.emissive,
            normal_scale: result.normal_scale,
            double_sided: result.double_sided,
            alpha_cutoff: result.alpha_cutoff,
            alpha_blend: result.alpha_blend,
            extensions: result.extensions,
            maps: [const { None }; 4],
            specular_maps: [const { None }; 2],
        };
        for binding in &material.textures {
            let slot = match binding.usage {
                TextureUsage::BaseColor => 0,
                TextureUsage::MetallicRoughness => 1,
                TextureUsage::Normal => 2,
                TextureUsage::Emissive => 3,
                TextureUsage::SpecularWeight => 4,
                TextureUsage::SpecularColor => 5,
                TextureUsage::Occlusion => continue,
                TextureUsage::MatCap => return Err(unsupported("MatCap texture")),
            };
            let placeholder = TraceTextureBinding {
                texture: 0,
                uv_set: binding.uv_set,
                transform: binding.transform,
                sampler: binding.sampler,
            };
            if slot < 4 {
                presence.maps[slot] = Some(placeholder);
            } else {
                presence.specular_maps[slot - 4] = Some(placeholder);
            }
        }
        super::prepare::controlled_thin_material_inputs(&presence)?;
    }
    for binding in &material.textures {
        let slot = match binding.usage {
            TextureUsage::BaseColor => 0,
            TextureUsage::MetallicRoughness => 1,
            TextureUsage::Normal => 2,
            TextureUsage::Emissive => 3,
            TextureUsage::SpecularWeight => 4,
            TextureUsage::SpecularColor => 5,
            TextureUsage::Occlusion => continue,
            TextureUsage::MatCap => return Err(unsupported("MatCap texture")),
        };
        let value = TraceTextureBinding {
            texture: resolve(binding)?,
            uv_set: binding.uv_set,
            transform: binding.transform,
            sampler: binding.sampler,
        };
        if slot < 4 {
            result.maps[slot] = Some(value);
        } else {
            result.specular_maps[slot - 4] = Some(value);
        }
    }
    Ok(result)
}

pub(super) fn extension_records(value: &PbrExtensions) -> TraceResult<([f32; 4], [f32; 4])> {
    extension_records_with_qualification(value, None)
}
pub(super) fn extension_records_with_qualification(
    value: &PbrExtensions,
    qualification: Option<&super::controlled_rough::R1SourceQualification<'_>>,
) -> TraceResult<([f32; 4], [f32; 4])> {
    extension_range_with_qualification(value, qualification)?;
    // Keep the entire IOR computation in f64. In particular 1.5 narrows to the
    // same bits as the former shader 0.04, and finite MAX IOR never becomes inf.
    let infinite = value.ior == 0.;
    let f0 = if infinite {
        1.
    } else {
        let ratio = (value.ior - 1.) / (value.ior + 1.);
        ratio * ratio
    };
    Ok((
        [
            if value.transmission.factor == 0. {
                0.
            } else {
                value.transmission.factor as f32
            },
            f0 as f32,
            value.specular_weight as f32,
            if infinite { 1. } else { 0. },
        ],
        [
            value.specular_color[0] as f32,
            value.specular_color[1] as f32,
            value.specular_color[2] as f32,
            if value.transmission.factor == 0. {
                0.
            } else {
                value.ior as f32
            },
        ],
    ))
}

#[cfg(test)]
#[path = "material_input_tests.rs"]
mod tests;
