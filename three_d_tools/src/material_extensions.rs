//! Raw f64 validation and conversion for glTF PBR material extensions.
use super::{array, integer, number};
use crate::types::*;
use cell_3d::asset::*;
use serde_json::{Map, Value};

const IOR: &str = "KHR_materials_ior";
const SPECULAR: &str = "KHR_materials_specular";
const SHEEN: &str = "KHR_materials_sheen";
const EMISSIVE_STRENGTH: &str = "KHR_materials_emissive_strength";
const TRANSMISSION: &str = "KHR_materials_transmission";
const VOLUME: &str = "KHR_materials_volume";
const CLEARCOAT: &str = "KHR_materials_clearcoat";
const ANISOTROPY: &str = "KHR_materials_anisotropy";

/// Fold the unitless source strength into the existing linear HDR emission.
/// Source factor and strength remain separately preserved by the source snapshot.
pub(crate) fn emissive(raw: &Value) -> ImportResult<[f64; 3]> {
    let factor = array(raw.get("emissiveFactor"), [0.; 3])?;
    let Some(payload) = raw["extensions"].get(EMISSIVE_STRENGTH) else {
        return Ok(factor);
    };
    require(
        raw["extensions"].get("KHR_materials_unlit").is_none(),
        "emissive strength extension is incompatible with unlit",
    )?;
    object(payload, &["emissiveStrength"], &[], EMISSIVE_STRENGTH)?;
    let strength = number(payload.get("emissiveStrength"), 1.)?;
    require(strength >= 0., "emissive strength must be nonnegative")?;
    require(
        factor.iter().all(|value| *value >= 0.),
        "emissive factor must be nonnegative",
    )?;
    let emission = factor.map(|value| value * strength);
    require(
        emission.iter().all(|value| value.is_finite()),
        "emissive factor and strength product overflow",
    )?;
    require(
        strength == 0.
            || emission
                .iter()
                .zip(factor)
                .all(|(scaled, base)| base == 0. || *scaled != 0.),
        "emissive factor and strength positive product underflow",
    )?;
    Ok(emission)
}

type TextureInfo<'a> = (
    &'static str,
    Option<&'a Value>,
    TextureUsage,
    ColorSpace,
    TextureChannels,
);

pub(crate) fn extension_texture_infos(raw: &Value) -> [TextureInfo<'_>; 9] {
    let ext = &raw["extensions"];
    let specular = &ext[SPECULAR];
    let transmission = &ext[TRANSMISSION];
    let clearcoat = &ext[CLEARCOAT];
    let sheen = &ext[SHEEN];
    let anisotropy = &ext[ANISOTROPY];
    [
        (
            "specular_weight",
            specular.get("specularTexture"),
            TextureUsage::SpecularWeight,
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        (
            "specular_color",
            specular.get("specularColorTexture"),
            TextureUsage::SpecularColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
        (
            "transmission",
            transmission.get("transmissionTexture"),
            TextureUsage::Transmission,
            ColorSpace::Linear,
            TextureChannels::Red,
        ),
        (
            "clearcoat",
            clearcoat.get("clearcoatTexture"),
            TextureUsage::Clearcoat,
            ColorSpace::Linear,
            TextureChannels::Red,
        ),
        (
            "clearcoat_roughness",
            clearcoat.get("clearcoatRoughnessTexture"),
            TextureUsage::ClearcoatRoughness,
            ColorSpace::Linear,
            TextureChannels::Green,
        ),
        (
            "clearcoat_normal",
            clearcoat.get("clearcoatNormalTexture"),
            TextureUsage::ClearcoatNormal,
            ColorSpace::Linear,
            TextureChannels::NormalRgbPositiveY,
        ),
        (
            "sheen_color",
            sheen.get("sheenColorTexture"),
            TextureUsage::SheenColor,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
        (
            "sheen_roughness",
            sheen.get("sheenRoughnessTexture"),
            TextureUsage::SheenRoughness,
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        (
            "anisotropy",
            anisotropy.get("anisotropyTexture"),
            TextureUsage::Anisotropy,
            ColorSpace::Linear,
            TextureChannels::Rgb,
        ),
    ]
}

fn object<'a>(
    value: &'a Value,
    fields: &[&str],
    allowed_extensions: &[&str],
    label: &str,
) -> ImportResult<&'a Map<String, Value>> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid(format!("{label} must be an object")))?;
    for key in object.keys() {
        if !fields.contains(&key.as_str()) && key != "extensions" && key != "extras" {
            return Err(ImportError::Unsupported(format!(
                "unrepresented {label} field {key}"
            )));
        }
    }
    if let Some(extensions) = object.get("extensions").and_then(Value::as_object) {
        for name in extensions.keys() {
            require(
                !crate::source::supported_extension(name)
                    || allowed_extensions.contains(&name.as_str()),
                "known extension is not supported at this material payload location",
            )?;
        }
    }
    Ok(object)
}

fn wrap_radians_signed_pi(angle: f64) -> f64 {
    use std::f64::consts::{PI, TAU};
    if (-PI..=PI).contains(&angle) {
        angle
    } else {
        (angle + PI).rem_euclid(TAU) - PI
    }
}

pub(crate) fn pbr_extensions(raw: &Value) -> ImportResult<PbrExtensions> {
    let extensions = &raw["extensions"];
    let ior = extensions.get(IOR);
    let specular = extensions.get(SPECULAR);
    let transmission_ext = extensions.get(TRANSMISSION);
    let volume_ext = extensions.get(VOLUME);
    let clearcoat_ext = extensions.get(CLEARCOAT);
    let sheen_ext = extensions.get(SHEEN);
    let anisotropy_ext = extensions.get(ANISOTROPY);

    if ior.is_some()
        || specular.is_some()
        || transmission_ext.is_some()
        || volume_ext.is_some()
        || clearcoat_ext.is_some()
        || sheen_ext.is_some()
        || anisotropy_ext.is_some()
    {
        require(
            extensions.get("KHR_materials_unlit").is_none()
                && extensions
                    .get("KHR_materials_pbrSpecularGlossiness")
                    .is_none(),
            "PBR extensions are incompatible with unlit or specular-glossiness",
        )?;
    }

    if let Some(value) = ior {
        object(value, &["ior"], &[], IOR)?;
    }
    if let Some(value) = specular {
        object(
            value,
            &[
                "specularFactor",
                "specularColorFactor",
                "specularTexture",
                "specularColorTexture",
            ],
            &[],
            SPECULAR,
        )?;
    }
    if let Some(value) = transmission_ext {
        object(
            value,
            &["transmissionFactor", "transmissionTexture"],
            &[],
            TRANSMISSION,
        )?;
    }
    if let Some(value) = volume_ext {
        object(
            value,
            &[
                "thicknessFactor",
                "thicknessTexture",
                "attenuationDistance",
                "attenuationColor",
            ],
            &[],
            VOLUME,
        )?;
    }
    if let Some(value) = clearcoat_ext {
        object(
            value,
            &[
                "clearcoatFactor",
                "clearcoatTexture",
                "clearcoatRoughnessFactor",
                "clearcoatRoughnessTexture",
                "clearcoatNormalTexture",
            ],
            &[],
            CLEARCOAT,
        )?;
    }
    if let Some(value) = sheen_ext {
        object(
            value,
            &[
                "sheenColorFactor",
                "sheenColorTexture",
                "sheenRoughnessFactor",
                "sheenRoughnessTexture",
            ],
            &[],
            SHEEN,
        )?;
    }
    if let Some(value) = anisotropy_ext {
        object(
            value,
            &[
                "anisotropyStrength",
                "anisotropyRotation",
                "anisotropyTexture",
            ],
            &[],
            ANISOTROPY,
        )?;
    }

    let thickness = match volume_ext {
        Some(v) => {
            let t = number(v.get("thicknessFactor"), 0.)?;
            require(t >= 0., "volume thicknessFactor must be nonnegative")?;
            t
        }
        None => 0.,
    };
    let has_volume_thickness =
        thickness > 0. || volume_ext.and_then(|v| v.get("thicknessTexture")).is_some();

    let transmission = match transmission_ext {
        Some(v) => {
            let factor = number(v.get("transmissionFactor"), 0.)?;
            let has_tex = v.get("transmissionTexture").is_some();
            if factor == 0. && !has_tex {
                PbrTransmission::NEUTRAL
            } else {
                PbrTransmission {
                    profile: if has_volume_thickness {
                        PbrTransmissionProfile::Solid
                    } else {
                        PbrTransmissionProfile::ThinSheet
                    },
                    factor,
                }
            }
        }
        None => PbrTransmission::NEUTRAL,
    };

    let volume = match volume_ext {
        Some(v) => {
            let attenuation_color = array(v.get("attenuationColor"), [1.; 3])?;
            let attenuation_distance = match v.get("attenuationDistance") {
                Some(dist) => {
                    let d = number(Some(dist), 1.)?;
                    require(d > 0., "volume attenuationDistance must be positive")?;
                    d
                }
                None => 1.,
            };
            // In glTF, omitted attenuationDistance means +infinity (no absorption),
            // which is identically PbrVolume::NEUTRAL (white attenuation_color).
            if v.get("attenuationDistance").is_none() {
                PbrVolume::NEUTRAL
            } else {
                PbrVolume {
                    attenuation_color,
                    attenuation_distance,
                }
            }
        }
        None => PbrVolume::NEUTRAL,
    };

    let clearcoat = match clearcoat_ext {
        Some(v) => {
            let weight = number(v.get("clearcoatFactor"), 0.)?;
            let roughness = number(v.get("clearcoatRoughnessFactor"), 0.)?;
            if weight == 0. && roughness == 0. && v.get("clearcoatTexture").is_none() {
                PbrClearcoat::NEUTRAL
            } else {
                PbrClearcoat {
                    weight,
                    roughness,
                    ior: 1.5,
                    tint: [1.; 3],
                }
            }
        }
        None => PbrClearcoat::NEUTRAL,
    };

    let sheen = match sheen_ext {
        Some(value) => PbrSheen {
            weight: 1.,
            tint: array(value.get("sheenColorFactor"), [0.; 3])?,
            roughness: number(value.get("sheenRoughnessFactor"), 0.)?,
        },
        None => PbrSheen::NEUTRAL,
    };

    let anisotropy = match anisotropy_ext {
        Some(value) => {
            let strength = number(value.get("anisotropyStrength"), 0.)?;
            let rotation = wrap_radians_signed_pi(number(value.get("anisotropyRotation"), 0.)?);
            PbrAnisotropy { strength, rotation }
        }
        None => PbrAnisotropy::NEUTRAL,
    };

    let result = PbrExtensions {
        ior: number(ior.and_then(|v| v.get("ior")), 1.5)?,
        specular_weight: number(specular.and_then(|v| v.get("specularFactor")), 1.)?,
        specular_color: array(specular.and_then(|v| v.get("specularColorFactor")), [1.; 3])?,
        transmission,
        clearcoat,
        volume,
        anisotropy,
        sheen,
        subsurface: Default::default(),
    };
    result.validate()?;
    Ok(result)
}

fn tex_coord(value: Option<&Value>) -> ImportResult<usize> {
    let index = integer(value, Some(0))?;
    require(
        index <= u32::MAX as usize,
        "texture coordinate index overflow",
    )?;
    Ok(index)
}

fn validate_texture(
    info: &Value,
    texture_count: usize,
    allow_normal_scale: bool,
) -> ImportResult<()> {
    let allowed: &[&str] = if allow_normal_scale {
        &["index", "texCoord", "scale"]
    } else {
        &["index", "texCoord"]
    };
    object(
        info,
        allowed,
        &["KHR_texture_transform"],
        "extension texture info",
    )?;
    if allow_normal_scale && info.get("scale").is_some() {
        let scale = number(info.get("scale"), 1.)?;
        require(scale >= 0., "clearcoat normal scale must be nonnegative")?;
    }
    let texture = integer(info.get("index"), None)?;
    require(
        texture < texture_count,
        "extension texture index out of bounds",
    )?;
    let base_uv = tex_coord(info.get("texCoord"))?;
    let transform = info
        .get("extensions")
        .and_then(|v| v.get("KHR_texture_transform"));
    let mut effective_uv = base_uv;
    if let Some(transform) = transform {
        object(
            transform,
            &["offset", "scale", "rotation", "texCoord"],
            &[],
            "extension texture transform",
        )?;
        array(transform.get("offset"), [0.; 2])?;
        array(transform.get("scale"), [1.; 2])?;
        number(transform.get("rotation"), 0.)?;
        if transform.get("texCoord").is_some() {
            effective_uv = tex_coord(transform.get("texCoord"))?;
        }
    }
    require(
        effective_uv < 4,
        "texture coordinate set outside static profile",
    )
}

/// Called before constructing the third-party document or allocating identities/output.
pub(crate) fn validate_pbr_extensions(raw: &Value) -> ImportResult<()> {
    let texture_count = raw
        .get("textures")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    for material in raw
        .get("materials")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        pbr_extensions(material)?;
        if material["extensions"].get(EMISSIVE_STRENGTH).is_some() {
            emissive(material)?;
        }
        for (_, info, usage, ..) in extension_texture_infos(material) {
            if let Some(info) = info {
                validate_texture(info, texture_count, usage == TextureUsage::ClearcoatNormal)?;
            }
        }
        if let Some(thickness_tex) = material["extensions"][VOLUME].get("thicknessTexture") {
            validate_texture(thickness_tex, texture_count, false)?;
        }
    }
    Ok(())
}

/// Per-material fidelity excludes unsupported optional payloads even when other fields map exactly.
pub(super) fn unsupported_losses(raw: &Value) -> Vec<cell_3d::provenance::ImportLoss> {
    let mut names = std::collections::BTreeSet::new();
    let mut stack = vec![raw];
    while let Some(value) = stack.pop() {
        match value {
            Value::Object(object) => {
                if let Some(extensions) = object.get("extensions").and_then(Value::as_object) {
                    for (name, payload) in extensions {
                        if crate::source::supported_extension(name) {
                            stack.push(payload);
                        } else {
                            names.insert(name.clone());
                        }
                    }
                }
                stack.extend(
                    object
                        .iter()
                        .filter(|(key, _)| key.as_str() != "extensions" && key.as_str() != "extras")
                        .map(|(_, value)| value),
                );
            }
            Value::Array(values) => stack.extend(values),
            _ => {}
        }
    }
    let mut losses: Vec<cell_3d::provenance::ImportLoss> = names
        .into_iter()
        .map(|feature| cell_3d::provenance::ImportLoss {
            feature,
            description: "Optional material extension is retained in the source snapshot; its semantics are not represented by the imported material.".into(),
        })
        .collect();

    if raw["extensions"].get(SHEEN).is_some() {
        losses.push(cell_3d::provenance::ImportLoss {
            feature: SHEEN.into(),
            description: "glTF sheen is rendered with Cell's LTC microfiber layer, an energy-conserving approximation of the Charlie reference.".into(),
        });
    }
    if raw["extensions"][VOLUME].get("thicknessTexture").is_some() {
        losses.push(cell_3d::provenance::ImportLoss {
            feature: VOLUME.into(),
            description: "Volume thicknessTexture is retained in the source snapshot; path tracing evaluates exact geometric ray distance.".into(),
        });
    }
    if raw["extensions"][CLEARCOAT]["clearcoatNormalTexture"]
        .get("scale")
        .and_then(Value::as_f64)
        .is_some_and(|scale| scale != 1.)
    {
        losses.push(cell_3d::provenance::ImportLoss {
            feature: CLEARCOAT.into(),
            description: "Non-unit clearcoatNormalTexture.scale is retained in the source snapshot; clearcoat normal map uses unit scale.".into(),
        });
    }
    losses
}
