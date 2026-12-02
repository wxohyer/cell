//! Bounded Radiance RGBE/OpenEXR conversion to canonical linear RGBA16F Texture drafts.
//! Hosts own source authorization, stable SourceIdentity and staging cancellation/publication.
mod half;
mod preflight;
mod source_record;

use crate::{source, types::*};
use cell_3d::{asset::*, provenance::*};
use db::BlobId;
use image::ImageDecoder;
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Cursor, Read, Seek, SeekFrom},
};

/// Stored scene-linear Rec.709/D65 RGB; nearest-even binary16, A=1, one top-left mip.
/// Missing primaries are interpreted by this explicit profile and reported, never inferred.
pub const HDR_TEXTURE_PROFILE: &str = cell_3d::import_record::HDR_TEXTURE_IMPORT_PROFILE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HdrSourceFormat {
    RadianceRgbe,
    OpenExr,
}

#[derive(Clone, Debug)]
pub struct HdrTextureOptions {
    /// A Host-maintained persistent source identity. Names and array positions are not identities.
    pub source: SourceIdentity,
    /// Canonical package-relative source name, retained verbatim with the original SHA-256.
    pub source_name: String,
    pub limits: ImportLimits,
}
impl HdrTextureOptions {
    pub fn new(source: SourceIdentity, source_name: impl Into<String>) -> Self {
        Self {
            source,
            source_name: source_name.into(),
            limits: ImportLimits {
                max_root_bytes: 64 * 1024 * 1024,
                max_input_bytes: 64 * 1024 * 1024,
                max_image_dimension: 8192,
                max_image_pixels: 4_194_304,
                max_assets: 1,
                max_objects: 1,
                ..ImportLimits::default()
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HdrTextureEstimate {
    pub format: HdrSourceFormat,
    pub width: u32,
    pub height: u32,
    pub source_bytes: u64,
    pub rgb32_bytes: u64,
    pub canonical_bytes: u64,
    /// Cumulative RGB32 decoder output plus canonical half pixel bytes.
    pub decoded_bytes: u64,
    /// Conservative peak admission, including source, decoder internals and Sink overlap.
    /// This does not install a hard allocator inside the third-party decoder.
    pub working_bytes: u64,
    /// Canonical pixel bytes plus exact retained source bytes.
    pub output_bytes: u64,
    pub output_blocks: u64,
}

#[derive(Clone, Debug)]
pub struct HdrTextureImport {
    pub asset: ImportedAsset,
    pub file: SourceFile,
    pub outcome: GeneratedOutcome,
    pub warnings: Vec<ImportWarning>,
    pub importer: ImporterIdentity,
    pub statistics: ImportStatistics,
    pub budget: cell_3d::provenance::ImportBudget,
    pub estimate: HdrTextureEstimate,
    /// RGB components whose f32 bit pattern differs after nearest-even half conversion.
    pub quantized_components: u64,
}
impl HdrTextureImport {
    /// Finalize provenance only after Project supplies the real target identity/version.
    /// This neither allocates an AssetId nor publishes anything.
    pub fn report(&self, target: SourceTarget) -> ImportResult<ImportReport> {
        let mut report = ImportReport::new(self.importer.clone());
        report.dependencies.push(SourceDependencyDigest {
            source: self.file.source.clone(),
            digest: self.file.digest,
            byte_length: self.file.len,
        });
        report.outcomes.push(ImportOutcome {
            source: self.outcome.source.clone(),
            target: Some(target),
            fidelity: self.outcome.fidelity,
            losses: self.outcome.losses.clone(),
            required_action: self.outcome.required_action.clone(),
        });
        report.warnings = self.warnings.clone();
        report.statistics = self.statistics;
        report.budget = self.budget;
        report.validate().map_err(|e| invalid(e.to_string()))?;
        Ok(report)
    }
}

/// Parse all allocation-controlling source headers and admit the entire conversion before pixels.
/// This validates headers/budgets only; it is not a decoded-pixel or blob integrity proof.
pub fn estimate_hdr_texture(
    bytes: &[u8],
    limits: &ImportLimits,
    control: &ImportControl<'_>,
) -> ImportResult<HdrTextureEstimate> {
    control.check()?;
    Meter::new(limits, bytes.len())?;
    Ok(preflight::inspect(bytes, limits, control)?.estimate)
}

/// Convert immutable borrowed bytes through the existing bounded Sink, retaining exact originals.
/// All radiance validation happens before the first Sink call. Error/cancellation returns no draft;
/// a Host must cancel its staging run to discard blocks accepted before a later Sink failure.
pub async fn import_hdr_texture<S: BlobSink>(
    bytes: &[u8],
    options: &HdrTextureOptions,
    sink: &mut S,
    control: &ImportControl<'_>,
) -> ImportResult<HdrTextureImport> {
    control.check()?;
    options
        .source
        .validate()
        .map_err(|e| invalid(e.to_string()))?;
    let path = source::dependency_path("", &options.source_name)?;
    require(
        path == options.source_name,
        "HDR source name must be canonical",
    )?;
    let mut meter = Meter::new(&options.limits, bytes.len())?;
    meter.input(bytes.len())?;
    let header = preflight::inspect(bytes, &options.limits, control)?;
    let estimate = header.estimate;
    meter.reserve(estimate.working_bytes - bytes.len() as u64)?;
    meter.decoded(estimate.decoded_bytes)?;
    let rgb = decode_source(bytes, estimate, control)?;
    require(
        rgb.as_raw().len() as u64 * 4 == estimate.rgb32_bytes,
        "HDR decoded RGB32 length mismatch",
    )?;
    // Validate the entire decoded image before retaining sources or emitting any output block.
    // A second pass packs one bounded block; there is no full-sized duplicate RGB/half Vec.
    let mut quantized_components = 0;
    for (index, &value) in rgb.as_raw().iter().enumerate() {
        if index % 4096 == 0 {
            control.check()?;
        }
        let encoded = half::encode(value)?;
        quantized_components += u64::from(half::decode(encoded).to_bits() != value.to_bits());
    }
    control.check()?;
    let source_digest = BlobId::for_bytes(bytes);
    let mut losses = Vec::new();
    if quantized_components != 0 {
        losses.push(ImportLoss { feature: "binary16_quantization".into(), description: format!("{quantized_components} RGB components rounded from f32 to IEEE binary16 using nearest-even; subnormals and signed zero preserved; no clamp, gamma transform or tone mapping.") });
    }
    if header.alpha_discarded {
        losses.push(ImportLoss { feature: "environment_alpha".into(), description: "EXR alpha channel is intentionally excluded by the opaque environment-radiance profile; canonical alpha is exactly 1. Original alpha remains in retained source bytes.".into() });
    }
    let outcome = GeneratedOutcome {
        source: options.source.clone(),
        target: Some(GeneratedTarget {
            key: "hdr-texture".into(),
            local_id: None,
        }),
        fidelity: if losses.is_empty() {
            ImportFidelity::Exact
        } else {
            ImportFidelity::Approximate
        },
        losses,
        required_action: None,
    };
    let mut warnings = Vec::new();
    if header.assumed_primaries {
        warnings.push(ImportWarning { code: "hdr_profile_primaries".into(), message: "Source omits chromaticities; this explicit environment profile interprets its stored linear RGB as Rec.709/D65. No color-space inference or conversion was performed.".into(), source: Some(options.source.clone()) });
    }
    let pixel_block = (options.limits.block_bytes / 8) * 8;
    let packed_len = usize::try_from(estimate.canonical_bytes.min(pixel_block as u64))
        .map_err(|_| ImportError::Budget("HDR block capacity"))?;
    let mut packed = Vec::new();
    packed
        .try_reserve_exact(packed_len)
        .map_err(|_| ImportError::Budget("HDR block allocation"))?;
    let mut blocks = Vec::new();
    let mut chunks = Vec::new();
    for samples in rgb.as_raw().chunks((pixel_block / 8) * 3) {
        control.check()?;
        packed.clear();
        for (index, pixel) in samples.as_chunks::<3>().0.iter().enumerate() {
            if index % 4096 == 0 {
                control.check()?;
            }
            for &value in pixel {
                packed.extend_from_slice(&half::encode(value)?.to_le_bytes());
            }
            packed.extend_from_slice(&0x3c00u16.to_le_bytes());
        }
        let blob = meter.emit(sink, &packed, control).await?;
        let len = packed.len() as u64;
        let role = format!("pixels/{}", blocks.len());
        chunks.push(BlobSpan {
            role: role.clone(),
            offset: 0,
            len,
        });
        blocks.push(DataBlock { role, blob, len });
    }
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks,
        mips: vec![TextureMip {
            width: estimate.width,
            height: estimate.height,
            chunks,
        }],
    };
    texture.validate()?;
    let document = ResourceImportDraft::new(ResourceDraftData::Texture(texture));
    document.encode()?;
    let source_chunks = source::retain_bytes(bytes, sink, &mut meter, control).await?;
    control.check()?;
    meter.stats.input_objects = 1;
    meter.stats.output_assets = 1;
    require(
        meter.stats.output_bytes == estimate.output_bytes
            && meter.stats.output_blobs == estimate.output_blocks,
        "HDR output accounting differs from admitted estimate",
    )?;
    Ok(HdrTextureImport {
        asset: ImportedAsset {
            key: "hdr-texture".into(),
            name: crate::transform::name(options.source_name.rsplit('/').next(), "HDR Texture"),
            document,
            bindings: BTreeMap::new(),
        },
        file: SourceFile {
            source: options.source.clone(),
            path: options.source_name.clone(),
            kind: SourceFileKind::Root,
            digest: source_digest,
            len: bytes.len() as u64,
            chunks: source_chunks,
        },
        outcome,
        warnings,
        importer: ImporterIdentity {
            name: "cell_3d_tools".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            profile: HDR_TEXTURE_PROFILE.into(),
        },
        statistics: meter.stats,
        budget: cell_3d::provenance::ImportBudget {
            max_input_bytes: options.limits.max_input_bytes,
            max_decoded_bytes: options.limits.max_decoded_bytes,
            max_output_bytes: options.limits.max_output_bytes,
            max_input_objects: options.limits.max_objects as u64,
            max_output_assets: options.limits.max_assets as u64,
            max_output_blobs: options.limits.max_output_blocks as u64,
        },
        estimate,
        quantized_components,
    })
}
/// Decode a selected HDR environment as linear RGB32F after the same source
/// validation and memory admission used for project texture import.
pub fn decode_hdr_environment(
    bytes: &[u8],
    limits: &ImportLimits,
    control: &ImportControl<'_>,
) -> ImportResult<image::Rgb32FImage> {
    control.check()?;
    Meter::new(limits, bytes.len())?;
    let estimate = preflight::inspect_environment(bytes, limits, control)?.estimate;
    let rgb = decode_source(bytes, estimate, control)?;
    for values in rgb.as_raw().chunks(4096) {
        control.check()?;
        require(
            values.iter().all(|v| v.is_finite() && *v >= 0.),
            "HDR environment radiance must be finite and nonnegative",
        )?;
    }
    Ok(rgb)
}
fn decode_source(
    bytes: &[u8],
    estimate: HdrTextureEstimate,
    control: &ImportControl<'_>,
) -> ImportResult<image::Rgb32FImage> {
    let reader = ControlledReader {
        cursor: Cursor::new(bytes),
        control,
    };
    match estimate.format {
        HdrSourceFormat::RadianceRgbe => {
            let decoder = image::codecs::hdr::HdrDecoder::new(reader)
                .map_err(|e| decode_error(e, control))?;
            decode(decoder, estimate, control)
        }
        HdrSourceFormat::OpenExr => {
            let decoder =
                image::codecs::openexr::OpenExrDecoder::with_alpha_preference(reader, Some(false))
                    .map_err(|e| decode_error(e, control))?;
            decode(decoder, estimate, control)
        }
    }
}
fn decode(
    decoder: impl ImageDecoder,
    estimate: HdrTextureEstimate,
    control: &ImportControl<'_>,
) -> ImportResult<image::Rgb32FImage> {
    control.check()?;
    require(
        decoder.dimensions() == (estimate.width, estimate.height)
            && decoder.color_type() == image::ColorType::Rgb32F
            && decoder.total_bytes() == estimate.rgb32_bytes,
        "HDR decoder layout differs from bounded preflight",
    )?;
    let image = image::DynamicImage::from_decoder(decoder).map_err(|e| decode_error(e, control))?;
    control.check()?;
    // Both admitted decoders produce RGB32F, so this transfers the existing allocation.
    Ok(image.into_rgb32f())
}
fn decode_error(error: image::ImageError, control: &ImportControl<'_>) -> ImportError {
    match control.check() {
        Err(error) => error,
        Ok(()) => invalid(format!("HDR source decode: {error}")),
    }
}
struct ControlledReader<'a, 'b> {
    cursor: Cursor<&'a [u8]>,
    control: &'a ImportControl<'b>,
}
impl ControlledReader<'_, '_> {
    fn check(&self) -> io::Result<()> {
        self.control
            .check()
            .map_err(|_| io::Error::other("import cancelled"))
    }
}
impl Read for ControlledReader<'_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.cursor.read(buffer)
    }
}
impl BufRead for ControlledReader<'_, '_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.check()?;
        self.cursor.fill_buf()
    }
    fn consume(&mut self, amount: usize) {
        self.cursor.consume(amount);
    }
}
impl Seek for ControlledReader<'_, '_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.check()?;
        self.cursor.seek(position)
    }
}
