#[path = "material_extensions.rs"]
mod extensions;
pub(crate) use extensions::{extension_texture_infos, pbr_extensions, validate_pbr_extensions};

use crate::{
    source::{IdentityTable, Inventory, Parsed},
    types::*,
};
use cell_3d::asset::*;
use image::{ImageDecoder, ImageFormat, ImageReader};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};

pub(crate) struct MaterialConversion {
    pub asset: ImportedAsset,
    pub images: BTreeSet<usize>,
    pub binding_locators: Vec<(String, Vec<cell_3d::provenance::ImportLoss>)>,
    pub uv_sets: Vec<u8>,
    pub losses: Vec<cell_3d::provenance::ImportLoss>,
}
pub(crate) fn convert_material(
    parsed: &Parsed,
    index: usize,
    table: &IdentityTable,
) -> ImportResult<MaterialConversion> {
    let material = parsed
        .document
        .materials()
        .nth(index)
        .ok_or_else(|| invalid("missing material"))?;
    let raw = &parsed.raw["materials"][index];
    let pbr = &raw["pbrMetallicRoughness"];
    let base_color = array(pbr.get("baseColorFactor"), [1.; 4])?;
    let alpha = match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
        gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        gltf::material::AlphaMode::Mask => AlphaMode::Mask {
            cutoff: number(raw.get("alphaCutoff"), 0.5)?,
        },
    };
    let model = if material.unlit() {
        MaterialModel::Unlit { color: base_color }
    } else {
        MaterialModel::Pbr {
            base_color,
            metallic: number(pbr.get("metallicFactor"), 1.)?,
            roughness: number(pbr.get("roughnessFactor"), 1.)?,
            emissive: extensions::emissive(raw)?,
            normal_scale: number(raw["normalTexture"].get("scale"), 1.)?,
            occlusion_strength: number(raw["occlusionTexture"].get("strength"), 1.)?,
            extensions: pbr_extensions(raw)?,
        }
    };
    // Validate shared parameter contracts without allocating placeholder project identities.
    MaterialAsset {
        model: model.clone(),
        alpha: alpha.clone(),
        double_sided: material.double_sided(),
        textures: Vec::new(),
    }
    .validate()?;
    let mut draft = MaterialDraft {
        model,
        alpha,
        double_sided: material.double_sided(),
        textures: Vec::new(),
    };
    let mut bindings = BTreeMap::new();
    let mut images = BTreeSet::new();
    let mut binding_locators = Vec::new();
    let mut uv_sets = Vec::new();
    let infos = [
        (
            "base_color",
            pbr.get("baseColorTexture"),
            TextureUsage::BaseColor,
            ColorSpace::Srgb,
            TextureChannels::Rgba,
        ),
        (
            "metallic_roughness",
            pbr.get("metallicRoughnessTexture"),
            TextureUsage::MetallicRoughness,
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        (
            "normal",
            raw.get("normalTexture"),
            TextureUsage::Normal,
            ColorSpace::Linear,
            TextureChannels::NormalRgbPositiveY,
        ),
        (
            "occlusion",
            raw.get("occlusionTexture"),
            TextureUsage::Occlusion,
            ColorSpace::Linear,
            TextureChannels::Red,
        ),
        (
            "emissive",
            raw.get("emissiveTexture"),
            TextureUsage::Emissive,
            ColorSpace::Srgb,
            TextureChannels::Rgb,
        ),
    ];
    for (name, info, usage, color_space, channels) in
        infos.into_iter().chain(extension_texture_infos(raw))
    {
        if material.unlit() && usage != TextureUsage::BaseColor {
            continue;
        }
        let Some(info) = info else {
            continue;
        };
        let texture_index = integer(info.get("index"), None)?;
        let texture = parsed
            .document
            .textures()
            .nth(texture_index)
            .ok_or_else(|| invalid("missing texture"))?;
        let image = texture.source().index();
        images.insert(image);
        let transform = &info["extensions"]["KHR_texture_transform"];
        let uv_set = integer(
            transform.get("texCoord").or_else(|| info.get("texCoord")),
            Some(0),
        )?;
        require(uv_set < 4, "texture coordinate set outside static profile")?;
        let transform = TextureTransform {
            offset: array(transform.get("offset"), [0.; 2])?,
            scale: array(transform.get("scale"), [1.; 2])?,
            rotation: number(transform.get("rotation"), 0.)?,
        };
        let sampler = sampler(texture.sampler());
        let locator = format!("binding/{index}/{name}");
        let id = table.local(&locator)?;
        bindings.insert(
            id.as_str().to_owned(),
            table.key(&format!("image/{image}"))?,
        );
        binding_locators.push((locator, extensions::unsupported_losses(info)));
        uv_sets.push(uv_set as u8);
        draft.textures.push(TextureBindingDraft {
            id,
            usage,
            color_space,
            channels,
            uv_set: uv_set as u8,
            transform,
            sampler,
        });
    }
    let document = ResourceImportDraft::new(ResourceDraftData::Material(draft));
    document.encode()?;
    Ok(MaterialConversion {
        asset: ImportedAsset {
            key: table.key(&format!("material/{index}"))?,
            name: crate::transform::name(material.name(), &format!("Material {}", index + 1)),
            document,
            bindings,
        },
        images,
        binding_locators,
        uv_sets,
        losses: extensions::unsupported_losses(raw),
    })
}
fn sampler(value: gltf::texture::Sampler<'_>) -> Sampler {
    use gltf::texture::{MagFilter, MinFilter, WrappingMode};
    let wrap = |v| match v {
        WrappingMode::ClampToEdge => WrapMode::ClampToEdge,
        WrappingMode::MirroredRepeat => WrapMode::MirroredRepeat,
        WrappingMode::Repeat => WrapMode::Repeat,
    };
    let (min, mip) = match value.min_filter() {
        Some(MinFilter::Nearest) => (FilterMode::Nearest, None),
        Some(MinFilter::Linear) => (FilterMode::Linear, None),
        Some(MinFilter::NearestMipmapNearest) => (FilterMode::Nearest, Some(FilterMode::Nearest)),
        Some(MinFilter::LinearMipmapNearest) => (FilterMode::Linear, Some(FilterMode::Nearest)),
        Some(MinFilter::NearestMipmapLinear) => (FilterMode::Nearest, Some(FilterMode::Linear)),
        Some(MinFilter::LinearMipmapLinear) => (FilterMode::Linear, Some(FilterMode::Linear)),
        None => (FilterMode::Linear, None),
    };
    Sampler {
        wrap_u: wrap(value.wrap_s()),
        wrap_v: wrap(value.wrap_t()),
        min,
        mip,
        mag: match value.mag_filter() {
            Some(MagFilter::Nearest) => FilterMode::Nearest,
            _ => FilterMode::Linear,
        },
    }
}
fn number(value: Option<&Value>, fallback: f64) -> ImportResult<f64> {
    let number = match value {
        Some(v) => v
            .as_f64()
            .ok_or_else(|| invalid("expected numeric material parameter"))?,
        None => fallback,
    };
    require(number.is_finite(), "non-finite material parameter")?;
    Ok(number)
}
fn array<const N: usize>(value: Option<&Value>, fallback: [f64; N]) -> ImportResult<[f64; N]> {
    let Some(value) = value else {
        return Ok(fallback);
    };
    let values = value
        .as_array()
        .ok_or_else(|| invalid("expected material vector"))?;
    require(values.len() == N, "material vector length")?;
    let mut result = [0.; N];
    for (index, value) in values.iter().enumerate() {
        result[index] = number(Some(value), 0.)?;
    }
    Ok(result)
}
fn integer(value: Option<&Value>, fallback: Option<usize>) -> ImportResult<usize> {
    match value {
        Some(v) => usize::try_from(
            v.as_u64()
                .ok_or_else(|| invalid("expected unsigned texture index"))?,
        )
        .map_err(|_| invalid("texture index overflow")),
        None => fallback.ok_or_else(|| invalid("missing texture index")),
    }
}

pub(crate) async fn convert_texture<S: BlobSink>(
    parsed: &Parsed,
    inventory: &Inventory<'_>,
    index: usize,
    table: &IdentityTable,
    sink: &mut S,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<ImportedAsset> {
    control.check()?;
    let source = inventory
        .images
        .get(index)
        .ok_or_else(|| invalid("missing encoded image"))?;
    let bytes = inventory.bytes(source.location);
    let format = image::guess_format(bytes).map_err(|e| invalid(e.to_string()))?;
    let expected = match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        _ => {
            return Err(ImportError::Unsupported(
                "only PNG and JPEG images are supported".into(),
            ));
        }
    };
    if let Some(mime) = &source.mime {
        require(mime == expected, "image MIME differs from encoded bytes")?;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(meter.limits.max_image_dimension);
    limits.max_image_height = Some(meter.limits.max_image_dimension);
    limits.max_alloc = Some(
        meter
            .limits
            .max_working_bytes
            .saturating_sub(meter.working_bytes),
    );
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| invalid(e.to_string()))?;
    let (width, height) = decoder.dimensions();
    require(width > 0 && height > 0, "empty image")?;
    if width > meter.limits.max_image_dimension || height > meter.limits.max_image_dimension {
        return Err(ImportError::Budget("image dimensions"));
    }
    let pixels = (width as u64)
        .checked_mul(height as u64)
        .ok_or(ImportError::Budget("image pixels"))?;
    if pixels > meter.limits.max_image_pixels {
        return Err(ImportError::Budget("image pixels"));
    }
    let rgba_bytes = pixels
        .checked_mul(4)
        .ok_or(ImportError::Budget("RGBA bytes"))?;
    if !matches!(
        decoder.color_type(),
        image::ColorType::L8
            | image::ColorType::La8
            | image::ColorType::Rgb8
            | image::ColorType::Rgba8
    ) {
        return Err(ImportError::Unsupported(
            "16-bit or HDR images require an explicit precision conversion policy".into(),
        ));
    }
    let peak = decoder
        .total_bytes()
        .checked_add(rgba_bytes)
        .ok_or(ImportError::Budget("image working bytes"))?;
    meter.reserve(peak)?;
    meter.decoded(rgba_bytes)?;
    control.check()?;
    let source_bytes = bytes;
    let rgba = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| invalid(e.to_string()))?
        .into_rgba8();
    control.check()?;
    let raw_pixels = rgba.as_raw();
    require(
        raw_pixels.len() as u64 == rgba_bytes,
        "decoded pixel length",
    )?;
    let (encoding, payload, chunk_step) = if (source_bytes.len() as u64) < rgba_bytes {
        let enc = match format {
            ImageFormat::Png => TextureEncoding::Png,
            ImageFormat::Jpeg => TextureEncoding::Jpeg,
            _ => unreachable!(),
        };
        (enc, source_bytes, meter.limits.block_bytes.max(1))
    } else {
        (
            TextureEncoding::Raw,
            raw_pixels.as_slice(),
            (meter.limits.block_bytes / 4).max(1) * 4,
        )
    };
    let mut blocks = Vec::new();
    let mut chunks = Vec::new();
    for slice in payload.chunks(chunk_step) {
        let blob = meter.emit(sink, slice, control).await?;
        let len = slice.len() as u64;
        let role = format!("pixels/{}", blocks.len());
        chunks.push(BlobSpan {
            role: role.clone(),
            offset: 0,
            len,
        });
        blocks.push(DataBlock { role, blob, len });
    }
    meter.release(peak);
    let texture = TextureAsset {
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        encoding,
        blocks,
        mips: vec![TextureMip {
            width,
            height,
            chunks,
        }],
    };
    texture.validate()?;
    let image = parsed.document.images().nth(index).unwrap();
    let document = ResourceImportDraft::new(ResourceDraftData::Texture(texture));
    document.encode()?;
    Ok(ImportedAsset {
        key: table.key(&format!("image/{index}"))?,
        name: crate::transform::name(image.name(), &format!("Image {}", index + 1)),
        document,
        bindings: BTreeMap::new(),
    })
}
