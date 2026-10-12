//! Raw f64 validation for generic glTF material extension payloads.
use super::{array, integer, number};
use crate::types::*;
use cell_3d::asset::*;
use serde_json::{Map, Value};

const IOR: &str = "KHR_materials_ior";
const SPECULAR: &str = "KHR_materials_specular";
const SHEEN: &str = "KHR_materials_sheen";
const EMISSIVE_STRENGTH: &str = "KHR_materials_emissive_strength";

/// Fold the unitless source strength into the existing linear HDR emission.
/// Source factor and strength remain separately preserved by the source snapshot.
/// No renderer range or display clamp belongs to this pure source conversion.
pub(crate) fn emissive(raw: &Value) -> ImportResult<[f64; 3]> {
    let factor = array(raw.get("emissiveFactor"), [0.; 3])?;
    let Some(payload) = raw["extensions"].get(EMISSIVE_STRENGTH) else {
        // Preserve the pre-existing HDR factor path, including exact signed zero.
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
pub(crate) fn specular_infos(raw: &Value) -> [TextureInfo<'_>; 2] {
    let specular = &raw["extensions"][SPECULAR];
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
pub(crate) fn pbr_extensions(raw: &Value) -> ImportResult<PbrExtensions> {
    let extensions = &raw["extensions"];
    let ior = extensions.get(IOR);
    let specular = extensions.get(SPECULAR);
    if ior.is_some() || specular.is_some() {
        require(
            extensions.get("KHR_materials_unlit").is_none()
                && extensions
                    .get("KHR_materials_pbrSpecularGlossiness")
                    .is_none(),
            "IOR/specular extensions are incompatible with unlit or specular-glossiness",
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
    // KHR sheen allows renderer-specific BRDFs, but its Charlie reference is
    // different from Cell's volume LTC. Optional scalar conversion is explicitly
    // Approximate; required sheen and textured payloads remain unsupported.
    let sheen = match extensions.get(SHEEN) {
        Some(value)
            if value.get("sheenColorTexture").is_none()
                && value.get("sheenRoughnessTexture").is_none() =>
        {
            require(
                extensions.get("KHR_materials_unlit").is_none()
                    && extensions
                        .get("KHR_materials_pbrSpecularGlossiness")
                        .is_none(),
                "sheen extension incompatible with unlit or specular-glossiness",
            )?;
            object(
                value,
                &["sheenColorFactor", "sheenRoughnessFactor"],
                &[],
                SHEEN,
            )?;
            PbrSheen {
                weight: 1.,
                tint: array(value.get("sheenColorFactor"), [0.; 3])?,
                roughness: number(value.get("sheenRoughnessFactor"), 0.)?,
            }
        }
        _ => PbrSheen::NEUTRAL,
    };
    let result = PbrExtensions {
        ior: number(ior.and_then(|v| v.get("ior")), 1.5)?,
        specular_weight: number(specular.and_then(|v| v.get("specularFactor")), 1.)?,
        specular_color: array(specular.and_then(|v| v.get("specularColorFactor")), [1.; 3])?,
        // KHR transmission/volume do not have the thin_sheet semantics.
        transmission: PbrTransmission::NEUTRAL,
        clearcoat: PbrClearcoat::NEUTRAL,
        volume: Default::default(),
        anisotropy: Default::default(),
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
fn validate_texture(info: &Value, texture_count: usize) -> ImportResult<()> {
    object(
        info,
        &["index", "texCoord"],
        &["KHR_texture_transform"],
        "specular texture info",
    )?;
    let texture = integer(info.get("index"), None)?;
    require(
        texture < texture_count,
        "specular texture index out of bounds",
    )?;
    // Validate the base texCoord even when a transform overrides it.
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
            "specular texture transform",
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
            // Validate before the third-party f32 document can narrow numbers
            // and before any identity or Sink output is created.
            emissive(material)?;
        }
        for (_, info, ..) in specular_infos(material) {
            if let Some(info) = info {
                validate_texture(info, texture_count)?;
            }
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
    names.into_iter().map(|feature| {
        let description = if feature == SHEEN {
            "Optional scalar sheen is converted to Cell's LTC microfiber model, which differs from the glTF Charlie reference. Textured sheen is retained only in the source snapshot; no partial texture conversion."
        } else {
            "Optional material extension is retained in the source snapshot; its semantics are not represented by the imported material."
        };
        cell_3d::provenance::ImportLoss {feature,description:description.into()}
    }).collect()
}
