//! Pure Domain Material -> immutable `TraceMaterial` mapping.
//! Supports the complete glTF PBR closure composition (Base + Specular/IOR + Clearcoat + Sheen +
//! Anisotropy + Thin/Solid Transmission + Beer-Lambert Volume + Random-Walk Subsurface + Alpha
//! Mask/Blend + Unlit) and all 13 sampled texture roles without artificial mutual exclusions.
use super::input::*;
use cell_3d::asset::{
    AlphaMode, MaterialAsset, MaterialModel, PbrExtensions, TextureBinding, TextureUsage,
};

fn unsupported(field: &str) -> String {
    format!("Unsupported pathtrace material {field}")
}

fn narrow(value: f64, field: &str) -> TraceResult<f32> {
    if !value.is_finite() || value.abs() > f64::from(f32::MAX) {
        return Err(unsupported(&format!(
            "{field}: outside finite f32 range; author value retained"
        )));
    }
    let narrowed = value as f32;
    if !narrowed.is_finite() {
        return Err(unsupported(&format!(
            "{field}: outside finite f32 range; author value retained"
        )));
    }
    Ok(narrowed)
}

fn narrow_array<const N: usize>(values: [f64; N], field: &str) -> TraceResult<[f32; N]> {
    let mut out = [0.; N];
    for (dst, src) in out.iter_mut().zip(values) {
        *dst = narrow(src, field)?;
    }
    Ok(out)
}

pub(crate) fn validate_trace_extensions(ext: &PbrExtensions) -> TraceResult<()> {
    ext.validate().map_err(|e| e.to_string())?;
    let _ = narrow(ext.ior, "ior")?;
    let _ = narrow(ext.specular_weight, "specular_weight")?;
    let _ = narrow_array(ext.specular_color, "specular_color")?;
    let _ = narrow(ext.transmission.factor, "transmission.factor")?;
    let _ = narrow(ext.clearcoat.weight, "clearcoat.weight")?;
    let _ = narrow(ext.clearcoat.roughness, "clearcoat.roughness")?;
    let _ = narrow(ext.clearcoat.ior, "clearcoat.ior")?;
    let _ = narrow_array(ext.clearcoat.tint, "clearcoat.tint")?;
    let _ = narrow(ext.sheen.weight, "sheen.weight")?;
    let _ = narrow(ext.sheen.roughness, "sheen.roughness")?;
    let _ = narrow_array(ext.sheen.tint, "sheen.tint")?;
    let _ = narrow(ext.anisotropy.strength, "anisotropy.strength")?;
    let _ = narrow(ext.anisotropy.rotation, "anisotropy.rotation")?;
    if !ext.volume.attenuation_distance.is_infinite() {
        let _ = narrow(
            ext.volume.attenuation_distance,
            "volume.attenuation_distance",
        )?;
    }
    let _ = narrow_array(ext.volume.attenuation_color, "volume.attenuation_color")?;
    let _ = narrow(ext.subsurface.weight, "subsurface.weight")?;
    let _ = narrow_array(ext.subsurface.radius, "subsurface.radius")?;
    let _ = narrow(ext.subsurface.scale, "subsurface.scale")?;
    let _ = narrow(ext.subsurface.anisotropy, "subsurface.anisotropy")?;
    Ok(())
}

pub fn validate_trace_material(material: &TraceMaterial) -> TraceResult<()> {
    if material
        .base_color
        .iter()
        .any(|c| !c.is_finite() || *c < 0.)
        || !material.base_color[3].is_finite()
        || !(0. ..=1.).contains(&material.base_color[3])
    {
        return Err(unsupported("base_color"));
    }
    if !material.metallic.is_finite()
        || !(0. ..=1.).contains(&material.metallic)
        || !material.roughness.is_finite()
        || !(0. ..=1.).contains(&material.roughness)
        || material.emissive.iter().any(|c| !c.is_finite() || *c < 0.)
        || !material.normal_scale.is_finite()
        || material.normal_scale < 0.
    {
        return Err(unsupported("base scalar parameters"));
    }
    if let Some(cutoff) = material.alpha_cutoff {
        if material.alpha_blend || !cutoff.is_finite() || !(0. ..=1.).contains(&cutoff) {
            return Err(unsupported("alpha_cutoff"));
        }
    }
    for (_, binding) in material.texture_bindings() {
        if binding.uv_set > 3 {
            return Err(unsupported("texture uv_set > 3"));
        }
        let _ = narrow_array(binding.transform.offset, "texture.offset")?;
        let _ = narrow_array(binding.transform.scale, "texture.scale")?;
        let _ = narrow(binding.transform.rotation, "texture.rotation")?;
    }
    validate_trace_extensions(&material.extensions)
}

/// Map a validated `MaterialAsset` into `TraceMaterial`.
/// `resolve` is called for all sampled roles (excluding `Occlusion`, which is ray-traced).
pub fn map_material(
    material: &MaterialAsset,
    mut resolve: impl FnMut(&TextureBinding) -> TraceResult<usize>,
) -> TraceResult<TraceMaterial> {
    material.validate().map_err(|e| e.to_string())?;
    let (alpha_cutoff, alpha_blend) = match material.alpha {
        AlphaMode::Opaque => (None, false),
        AlphaMode::Mask { cutoff } => (Some(narrow(cutoff, "alpha cutoff")?), false),
        AlphaMode::Blend => (None, true),
    };
    let mut out = match material.model {
        MaterialModel::Pbr {
            base_color,
            metallic,
            roughness,
            emissive,
            normal_scale,
            occlusion_strength: _,
            extensions,
        } => {
            validate_trace_extensions(&extensions)?;
            TraceMaterial {
                name: "PBR".into(),
                base_color: narrow_array(base_color, "base_color")?,
                metallic: narrow(metallic, "metallic")?,
                roughness: narrow(roughness, "roughness")?,
                emissive: narrow_array(emissive, "emissive")?,
                normal_scale: narrow(normal_scale, "normal_scale")?,
                double_sided: material.double_sided,
                unlit: false,
                alpha_cutoff,
                alpha_blend,
                maps: std::array::from_fn(|_| None),
                extensions,
                specular_maps: std::array::from_fn(|_| None),
                extension_maps: std::array::from_fn(|_| None),
            }
        }
        MaterialModel::Unlit { color } => {
            let rgba = narrow_array(color, "unlit.color")?;
            TraceMaterial {
                name: "Unlit".into(),
                base_color: rgba,
                metallic: 0.,
                roughness: 1.,
                emissive: [0.; 3],
                normal_scale: 1.,
                double_sided: material.double_sided,
                unlit: true,
                alpha_cutoff,
                alpha_blend,
                ..TraceMaterial::default()
            }
        }
        MaterialModel::MatCap { .. } => {
            return Err(unsupported("MatCap shading model"));
        }
    };

    for binding in &material.textures {
        if binding.usage == TextureUsage::Occlusion {
            continue;
        }
        let Some(slot) = TraceMaterial::slot_for_usage(binding.usage) else {
            return Err(unsupported("MatCap texture"));
        };
        let _ = narrow_array(binding.transform.offset, "texture.offset")?;
        let _ = narrow_array(binding.transform.scale, "texture.scale")?;
        let _ = narrow(binding.transform.rotation, "texture.rotation")?;
        let texture = resolve(binding)?;
        out.set_binding(
            slot,
            Some(TraceTextureBinding {
                texture,
                uv_set: binding.uv_set,
                transform: binding.transform,
                sampler: binding.sampler,
            }),
        );
    }
    Ok(out)
}

pub(in crate::pathtrace) fn map_recipe_material(
    material: &MaterialAsset,
    resolve: impl FnMut(&TextureBinding) -> TraceResult<usize>,
) -> TraceResult<TraceMaterial> {
    map_material(material, resolve)
}
