#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::{
    asset::*,
    provenance::{ImportFidelity, SourceIdentity, SourceObjectIdentity, SourceTarget},
};
use cell_3d_tools::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use image::ImageEncoder;
use std::{cell::Cell, collections::BTreeMap, io::Cursor, rc::Rc};

#[derive(Default)]
struct Sink {
    blobs: BTreeMap<BlobId, Vec<u8>>,
    calls: usize,
    fail: Option<usize>,
    wrong_hash: bool,
    cancel: Option<Rc<Cell<bool>>>,
    sizes: Vec<usize>,
}
impl BlobSink for Sink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            self.calls += 1;
            if self.fail == Some(self.calls) {
                return Err(ImportError::Sink("injected failure".into()));
            }
            let hash = BlobId::for_bytes(bytes);
            self.blobs.insert(hash, bytes.to_vec());
            self.sizes.push(bytes.len());
            if let Some(cancel) = &self.cancel {
                cancel.set(true);
            }
            Ok(if self.wrong_hash {
                BlobId::for_bytes(b"wrong")
            } else {
                hash
            })
        })
    }
}
fn options() -> HdrTextureOptions {
    HdrTextureOptions::new(
        SourceIdentity {
            project_namespace: "hdr-tests".into(),
            object: SourceObjectIdentity::Persistent {
                id: "host-maintained-source".into(),
            },
        },
        "Studio/source.exr",
    )
}
fn import(bytes: &[u8], options: &HdrTextureOptions) -> (ImportResult<HdrTextureImport>, Sink) {
    let mut sink = Sink::default();
    let result = pollster::block_on(import_hdr_texture(
        bytes,
        options,
        &mut sink,
        &ImportControl::default(),
    ));
    (result, sink)
}
fn float_exr(values: &[f32], width: u32, alpha: bool) -> Vec<u8> {
    let channels = if alpha { 4 } else { 3 };
    let height = values.len() as u32 / channels / width;
    let raw: Vec<_> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let mut output = Cursor::new(Vec::new());
    image::codecs::openexr::OpenExrEncoder::new(&mut output)
        .write_image(
            &raw,
            width,
            height,
            if alpha {
                image::ExtendedColorType::Rgba32F
            } else {
                image::ExtendedColorType::Rgb32F
            },
        )
        .unwrap();
    output.into_inner()
}
fn hdr(values: &[[f32; 3]], width: usize) -> Vec<u8> {
    let mut output = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut output)
        .encode(
            &values.iter().copied().map(image::Rgb).collect::<Vec<_>>(),
            width,
            values.len() / width,
        )
        .unwrap();
    output
}
fn attribute(out: &mut Vec<u8>, name: &str, kind: &str, value: &[u8]) {
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(kind.as_bytes());
    out.push(0);
    out.extend_from_slice(&(value.len() as u32).to_le_bytes());
    out.extend_from_slice(value);
}
/// Real single-scanline uncompressed OpenEXR with HALF channels; no exr/half direct dependency.
fn half_exr(values: &[[u16; 3]]) -> Vec<u8> {
    let mut out = vec![0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0];
    let mut channels = Vec::new();
    for name in *b"BGR" {
        channels.extend_from_slice(&[name, 0]);
        channels.extend_from_slice(&1u32.to_le_bytes());
        channels.extend_from_slice(&[0; 4]);
        channels.extend_from_slice(&1u32.to_le_bytes());
        channels.extend_from_slice(&1u32.to_le_bytes());
    }
    channels.push(0);
    attribute(&mut out, "channels", "chlist", &channels);
    attribute(&mut out, "compression", "compression", &[0]);
    let window: Vec<_> = [0i32, 0, values.len() as i32 - 1, 0]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    attribute(&mut out, "dataWindow", "box2i", &window);
    attribute(&mut out, "displayWindow", "box2i", &window);
    attribute(&mut out, "lineOrder", "lineOrder", &[0]);
    attribute(&mut out, "pixelAspectRatio", "float", &1f32.to_le_bytes());
    attribute(&mut out, "screenWindowCenter", "v2f", &[0; 8]);
    attribute(&mut out, "screenWindowWidth", "float", &1f32.to_le_bytes());
    out.push(0);
    let offset = out.len() as u64 + 8;
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&(values.len() as u32 * 6).to_le_bytes());
    for channel in [2, 1, 0] {
        for pixel in values {
            out.extend_from_slice(&pixel[channel].to_le_bytes());
        }
    }
    out
}
fn attr_range(bytes: &[u8], name: &[u8]) -> std::ops::Range<usize> {
    let mut cursor = 8;
    loop {
        let end = bytes[cursor..].iter().position(|b| *b == 0).unwrap() + cursor;
        let key = &bytes[cursor..end];
        cursor = end + 1;
        assert!(!key.is_empty(), "attribute not found");
        cursor += bytes[cursor..].iter().position(|b| *b == 0).unwrap() + 1;
        let len = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        if key == name {
            return cursor..cursor + len;
        }
        cursor += len;
    }
}
fn output(import: &HdrTextureImport, sink: &Sink) -> Vec<u8> {
    let ResourceDraftData::Texture(texture) = &import.asset.document.data else {
        panic!("texture")
    };
    assert_eq!(texture.format, PixelFormat::Rgba16Float);
    assert_eq!(texture.origin, PixelOrigin::TopLeft);
    assert_eq!(texture.mips.len(), 1);
    texture.validate().unwrap();
    texture.mips[0]
        .chunks
        .iter()
        .flat_map(|span| {
            let block = texture.blocks.iter().find(|b| b.role == span.role).unwrap();
            assert_eq!(block.len % 8, 0);
            sink.blobs[&block.blob][span.offset as usize..(span.offset + span.len) as usize]
                .to_vec()
        })
        .collect()
}
fn words(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| u16::from_le_bytes(*v))
        .collect()
}
fn assert_source(bytes: &[u8], result: &HdrTextureImport, sink: &Sink) {
    assert_eq!(result.file.digest, BlobId::for_bytes(bytes));
    assert_eq!(result.file.len, bytes.len() as u64);
    let retained: Vec<_> = result
        .file
        .chunks
        .iter()
        .flat_map(|chunk| sink.blobs[&chunk.blob].iter().copied())
        .collect();
    assert_eq!(retained, bytes);
    assert_eq!(result.statistics.input_bytes, bytes.len() as u64);
    assert_eq!(result.statistics.output_bytes, result.estimate.output_bytes);
    assert_eq!(result.statistics.output_blobs, sink.calls as u64);
    let ResourceDraftData::Texture(texture) = &result.asset.document.data else {
        panic!("texture")
    };
    let canonical = AssetDocument::new(AssetData::Texture(texture.clone()));
    let reopened = AssetDocument::decode(&canonical.encode().unwrap()).unwrap();
    for block in &texture.blocks {
        reopened
            .validate_blob(&block.role, &sink.blobs[&block.blob])
            .unwrap();
    }
    let proof = texture
        .decode_verified_mips(result.estimate.canonical_bytes, |block| {
            sink.blobs.get(&block.blob).map(Vec::as_slice)
        })
        .unwrap();
    assert_eq!(proof[0].format(), PixelFormat::Rgba16Float);
    assert!(matches!(&proof[0].pixels, TexturePixels::Rgba16Float(_)));
    assert_eq!(proof[0].bytes(), output(result, sink));
    let target = SourceTarget {
        asset: SequenceIdGenerator::new(94420).generate(),
        local_id: None,
        baseline_revision: None,
    };
    let report = result.report(target).unwrap();
    assert_eq!(report.importer.profile, HDR_TEXTURE_PROFILE);
    assert!(report.encode().is_ok());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_rgbe_and_float_exr_preserve_hdr_values_linear_le_and_original_sources() {
    for source in [
        hdr(&[[0.25, 1., 16.], [0., 4., 2.]], 2),
        float_exr(&[0.25, 1., 16., 0., 4., 2.], 2, false),
    ] {
        let original = source.clone();
        let (result, sink) = import(&source, &options());
        let result = result.unwrap();
        assert_eq!((result.estimate.width, result.estimate.height), (2, 1));
        assert_eq!(
            words(&output(&result, &sink)),
            [0x3400, 0x3c00, 0x4c00, 0x3c00, 0, 0x4400, 0x4000, 0x3c00]
        );
        assert_eq!(result.quantized_components, 0);
        assert_eq!(result.outcome.fidelity, ImportFidelity::Exact);
        assert_source(&source, &result, &sink);
        assert_eq!(source, original);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_half_exr_preserves_subnormal_signed_zero_and_65504() {
    let source = half_exr(&[[1, 0x8000, 0x7bff], [0x400, 0x3c00, 0x4400]]);
    let (result, sink) = import(&source, &options());
    let result = result.unwrap();
    assert_eq!(
        words(&output(&result, &sink)),
        [1, 0x8000, 0x7bff, 0x3c00, 0x400, 0x3c00, 0x4400, 0x3c00]
    );
    assert_eq!(result.quantized_components, 0);
    assert_source(&source, &result, &sink);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn quantization_and_opaque_environment_alpha_are_explicit_provenance_losses() {
    let source = float_exr(
        &[1. + 2f32.powi(-11), 1. + 3. * 2f32.powi(-11), 16., 0.25],
        1,
        true,
    );
    let (result, sink) = import(&source, &options());
    let result = result.unwrap();
    assert_eq!(
        words(&output(&result, &sink)),
        [0x3c00, 0x3c02, 0x4c00, 0x3c00]
    );
    assert_eq!(result.quantized_components, 2);
    assert_eq!(result.outcome.fidelity, ImportFidelity::Approximate);
    assert_eq!(
        result
            .outcome
            .losses
            .iter()
            .map(|v| v.feature.as_str())
            .collect::<Vec<_>>(),
        ["binary16_quantization", "environment_alpha"]
    );
    assert_source(&source, &result, &sink);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_radiance_is_rejected_before_any_sink_output() {
    for value in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.,
        -f32::from_bits(1),
        65505.,
        f32::MAX,
    ] {
        let source = float_exr(&[1., 2., value], 1, false);
        let (result, sink) = import(&source, &options());
        assert!(result.is_err(), "{value}");
        assert_eq!(sink.calls, 0);
    }
    for bits in [0x7c00, 0xfc00, 0x7c01, 0xfe00, 0x8001] {
        let source = half_exr(&[[0, 0, bits]]);
        let (result, sink) = import(&source, &options());
        assert!(result.is_err(), "{bits:x}");
        assert_eq!(sink.calls, 0);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn admission_checks_all_limits_before_decode_or_sink_and_splits_only_complete_pixels() {
    let source = half_exr(&[[0x4000, 0x3c00, 0]; 5]);
    let mut base = options();
    base.limits.block_bytes = 17;
    let estimate = estimate_hdr_texture(&source, &base.limits, &ImportControl::default()).unwrap();
    for field in 0..11 {
        let mut limited = base.clone();
        let l = &mut limited.limits;
        match field {
            0 => l.max_root_bytes = source.len() as u64 - 1,
            1 => l.max_input_bytes = source.len() as u64 - 1,
            2 => l.max_image_dimension = 4,
            3 => l.max_image_pixels = 4,
            4 => l.max_decoded_bytes = estimate.decoded_bytes - 1,
            5 => l.max_working_bytes = estimate.working_bytes - 1,
            6 => l.max_output_bytes = estimate.output_bytes - 1,
            7 => l.max_output_blocks = estimate.output_blocks as usize - 1,
            8 => l.max_assets = 0,
            9 => l.max_objects = 0,
            _ => l.max_json_bytes = 1,
        }
        let (result, sink) = import(&source, &limited);
        assert!(
            matches!(result, Err(ImportError::Budget(_))),
            "limit {field}: {result:?}"
        );
        assert_eq!(sink.calls, 0);
    }
    base.limits.max_decoded_bytes = estimate.decoded_bytes;
    base.limits.max_working_bytes = estimate.working_bytes;
    base.limits.max_output_bytes = estimate.output_bytes;
    base.limits.max_output_blocks = estimate.output_blocks as usize;
    let (result, sink) = import(&source, &base);
    let result = result.unwrap();
    assert_eq!(output(&result, &sink).len(), 40);
    assert_eq!(&sink.sizes[..3], [16, 16, 8]);
    assert!(sink.sizes.iter().all(|n| *n <= 17));
    assert_source(&source, &result, &sink);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exr_preflight_rejects_bombs_unsupported_layouts_and_malformed_headers_before_output() {
    let base = half_exr(&[[0x4000, 0x3c00, 0]; 2]);
    let mut cases = vec![base[..7].to_vec(), base[..base.len() - 1].to_vec()];
    for flag in [0x0800u32, 0x1000, 0x200] {
        let mut bytes = base.clone();
        bytes[4..8].copy_from_slice(&(2 | flag).to_le_bytes());
        cases.push(bytes);
    }
    for code in [8, 9, 10, 255] {
        let mut bytes = base.clone();
        let at = attr_range(&bytes, b"compression").start;
        bytes[at] = code;
        cases.push(bytes);
    }
    let mut huge = base.clone();
    let at = attr_range(&huge, b"dataWindow").start;
    huge[at + 8..at + 12].copy_from_slice(&i32::MAX.to_le_bytes());
    cases.push(huge);
    let mut crop = base.clone();
    let at = attr_range(&crop, b"displayWindow").start;
    crop[at + 8..at + 12].copy_from_slice(&2i32.to_le_bytes());
    cases.push(crop);
    for (relative, value) in [(2usize, 0u32), (10, 2)] {
        let mut bytes = base.clone();
        let at = attr_range(&bytes, b"channels").start;
        bytes[at + relative..at + relative + 4].copy_from_slice(&value.to_le_bytes());
        cases.push(bytes);
    }
    for (name, kind, value) in [
        (
            "tiles",
            "tiledesc",
            [100_000u32.to_le_bytes(), 100_000u32.to_le_bytes()].concat(),
        ),
        ("chromaticities", "chromaticities", vec![0; 32]),
        ("chunkCount", "int", i32::MAX.to_le_bytes().to_vec()),
    ] {
        let mut bytes = base.clone();
        let mut extra = Vec::new();
        let mut value = value;
        if name == "tiles" {
            bytes[5] |= 2;
            value.push(0);
        }
        attribute(&mut extra, name, kind, &value);
        bytes.splice(8..8, extra);
        cases.push(bytes);
    }
    let mut oversized_attribute = base.clone();
    let at = attr_range(&oversized_attribute, b"channels").start;
    oversized_attribute[at - 4..at].copy_from_slice(&u32::MAX.to_le_bytes());
    cases.push(oversized_attribute);
    let table = attr_range(&base, b"screenWindowWidth").end + 1;
    for value in [0, u64::MAX] {
        let mut bytes = base.clone();
        bytes[table..table + 8].copy_from_slice(&value.to_le_bytes());
        cases.push(bytes);
    }
    let chunk = u64::from_le_bytes(base[table..table + 8].try_into().unwrap()) as usize;
    for (at, value) in [(chunk, 1u32), (chunk + 4, 0), (chunk + 4, u32::MAX)] {
        let mut bytes = base.clone();
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        cases.push(bytes);
    }
    let mut duplicate = base.clone();
    let mut extra = Vec::new();
    attribute(&mut extra, "compression", "compression", &[0]);
    duplicate.splice(8..8, extra);
    cases.push(duplicate);
    for (index, bytes) in cases.iter().enumerate() {
        let (result, sink) = import(bytes, &options());
        assert!(result.is_err(), "case {index}");
        assert_eq!(sink.calls, 0, "case {index}");
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn rgbe_profile_rejects_nonstandard_color_and_orientation_without_tonemapping() {
    let base = hdr(&[[1., 2., 4.]], 1);
    for line in [
        "EXPOSURE=2",
        "COLORCORR=1 2 1",
        "GAMMA=2.2",
        "PIXASPECT=2",
        "PRIMARIES=0.64 0.33 0.29 0.6 0.15 0.06 0.333 0.333",
        "FORMAT=32-bit_rle_xyze",
    ] {
        let mut bytes = base.clone();
        let at = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
        bytes.splice(at..at, format!("{line}\n").bytes());
        let (result, sink) = import(&bytes, &options());
        assert!(result.is_err(), "{line}");
        assert_eq!(sink.calls, 0);
    }
    let mut bytes = base.clone();
    let at = bytes.windows(2).position(|b| b == b"-Y").unwrap();
    bytes[at] = b'+';
    let (result, sink) = import(&bytes, &options());
    assert!(result.is_err());
    assert_eq!(sink.calls, 0);
    let mut bytes = base.clone();
    let at = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    bytes.splice(
        at..at,
        b"PRIMARIES=0.64 0.33 0.30 0.60 0.15 0.06 0.3127 0.3290\n"
            .iter()
            .copied(),
    );
    let (result, _) = import(&bytes, &options());
    assert!(result.unwrap().warnings.is_empty());
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_and_sink_failures_return_no_partial_candidate() {
    let source = half_exr(&[[0x4000, 0, 0]; 16]);
    let mut options = options();
    options.limits.block_bytes = 16;
    let mut sink = Sink::default();
    let cancelled = || true;
    assert!(matches!(
        pollster::block_on(import_hdr_texture(
            &source,
            &options,
            &mut sink,
            &ImportControl::new(&cancelled)
        )),
        Err(ImportError::Cancelled)
    ));
    assert_eq!(sink.calls, 0);
    for at in [1, 2] {
        let mut sink = Sink {
            fail: Some(at),
            ..Default::default()
        };
        assert!(matches!(
            pollster::block_on(import_hdr_texture(
                &source,
                &options,
                &mut sink,
                &ImportControl::default()
            )),
            Err(ImportError::Sink(_))
        ));
        assert_eq!(sink.calls, at);
    }
    let flag = Rc::new(Cell::new(false));
    let cancelled = || flag.get();
    let mut sink = Sink {
        cancel: Some(flag.clone()),
        ..Default::default()
    };
    assert!(matches!(
        pollster::block_on(import_hdr_texture(
            &source,
            &options,
            &mut sink,
            &ImportControl::new(&cancelled)
        )),
        Err(ImportError::Cancelled)
    ));
    assert_eq!(sink.calls, 1);
    let mut sink = Sink {
        wrong_hash: true,
        ..Default::default()
    };
    assert!(
        pollster::block_on(import_hdr_texture(
            &source,
            &options,
            &mut sink,
            &ImportControl::default()
        ))
        .is_err()
    );
    assert_eq!(sink.calls, 1);
    for stop in [5, 20, 50] {
        let checks = Cell::new(0);
        let cancelled = || {
            let n = checks.get() + 1;
            checks.set(n);
            n >= stop
        };
        let mut sink = Sink::default();
        let result = pollster::block_on(import_hdr_texture(
            &source,
            &options,
            &mut sink,
            &ImportControl::new(&cancelled),
        ));
        assert!(
            matches!(result, Err(ImportError::Cancelled)),
            "stop {stop}: {result:?}"
        );
        assert_eq!(sink.calls, 0);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn multi_block_hdr_emits_at_most_four_mib_with_no_pixel_split() {
    let source = hdr(&vec![[2., 4., 8.]; 1024 * 513], 1024);
    let (result, sink) = import(&source, &options());
    let result = result.unwrap();
    assert_eq!(&sink.sizes[..2], [4 * 1024 * 1024, 8192]);
    assert!(sink.sizes.iter().all(|n| *n <= 4 * 1024 * 1024));
    let pixels = output(&result, &sink);
    assert_eq!(pixels.len(), 1024 * 513 * 8);
    assert!(
        pixels
            .as_chunks::<8>()
            .0
            .iter()
            .all(|p| *p == [0, 0x40, 0, 0x44, 0, 0x48, 0, 0x3c])
    );
    assert_source(&source, &result, &sink);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exr_scanline_compression_profiles_accept_the_specified_raw_fallback() {
    // EXR stores an uncompressed block whenever compression would be larger.
    for compression in 0..=7 {
        let mut source = half_exr(&[[0x4000, 1, 0x7bff]; 2]);
        let at = attr_range(&source, b"compression").start;
        source[at] = compression;
        let (result, sink) = import(&source, &options());
        let result = result.unwrap_or_else(|e| panic!("compression {compression}: {e}"));
        assert_eq!(
            words(&output(&result, &sink)),
            [0x4000, 1, 0x7bff, 0x3c00, 0x4000, 1, 0x7bff, 0x3c00]
        );
    }
    let source = float_exr(&vec![16.; 129 * 129 * 3], 129, false);
    let (result, sink) = import(&source, &options());
    let result = result.unwrap();
    assert_eq!((result.estimate.width, result.estimate.height), (129, 129));
    assert!(
        output(&result, &sink)
            .as_chunks::<8>()
            .0
            .iter()
            .all(|p| *p == [0, 0x4c, 0, 0x4c, 0, 0x4c, 0, 0x3c])
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_optional_metadata_cannot_expand_beyond_header_admission() {
    let base = half_exr(&[[0x4000, 0, 0]]);
    for (kind, value, diagnostic) in [
        (
            "preview",
            [u32::MAX.to_le_bytes(), u32::MAX.to_le_bytes()].concat(),
            "preview dimensions",
        ),
        ("stringvector", vec![0; 4097 * 4], "metadata string items"),
        ("stringvector", i32::MAX.to_le_bytes().to_vec(), "truncated"),
        ("chlist", vec![0], "additional EXR channel-list"),
    ] {
        let mut source = base.clone();
        let mut extra = Vec::new();
        attribute(&mut extra, "optional", kind, &value);
        source.splice(8..8, extra);
        let error = estimate_hdr_texture(&source, &options().limits, &ImportControl::default())
            .unwrap_err();
        assert!(error.to_string().contains(diagnostic), "{error}");
        let (result, sink) = import(&source, &options());
        assert!(result.is_err());
        assert_eq!(sink.calls, 0);
    }
    let source = hdr(&[[1., 2., 4.]], 1);
    let mut crlf = source.clone();
    let at = crlf.iter().position(|v| *v == b'\n').unwrap();
    crlf.insert(at, b'\r');
    let error =
        estimate_hdr_texture(&crlf, &options().limits, &ImportControl::default()).unwrap_err();
    assert!(error.to_string().contains("LF header"));
}

fn rle_float_scanline(width: usize, payload: &[u8]) -> Vec<u8> {
    let mut source = half_exr(&vec![[0; 3]; width]);
    let channels = attr_range(&source, b"channels").start;
    for channel in 0..3 {
        source[channels + channel * 18 + 2..channels + channel * 18 + 6]
            .copy_from_slice(&2u32.to_le_bytes());
    }
    let compression = attr_range(&source, b"compression").start;
    source[compression] = 1;
    let table = attr_range(&source, b"screenWindowWidth").end + 1;
    let chunk = u64::from_le_bytes(source[table..table + 8].try_into().unwrap()) as usize;
    source[chunk + 4..chunk + 8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    source.truncate(chunk + 8);
    source.extend_from_slice(payload);
    source
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn malformed_rle_cannot_overshoot_declared_pixels_before_decoder_allocation() {
    // Declared 98304 output bytes. After 127, every +128 stays ==127 mod128,
    // so the locked decoder's equality-only stop would otherwise be skipped.
    // Never invoke that decoder directly with this fixture: preflight must stop it.
    let mut payload = vec![126, 0];
    payload.extend(std::iter::repeat_n([127, 0], 49_150).flatten());
    assert_eq!(payload.len(), 98_302);
    let source = rle_float_scanline(8192, &payload);
    let error =
        estimate_hdr_texture(&source, &options().limits, &ImportControl::default()).unwrap_err();
    assert!(matches!(
        error,
        ImportError::Budget("EXR RLE expanded bytes")
    ));
    let (result, sink) = import(&source, &options());
    assert!(matches!(
        result,
        Err(ImportError::Budget("EXR RLE expanded bytes"))
    ));
    assert_eq!(sink.calls, 0);
    for bad in [
        vec![128, 0],
        vec![127],
        vec![255, 0],
        vec![127, 0, 127, 0],
        vec![255, 0, 46, 128, 0, 128],
    ] {
        let source = rle_float_scanline(4, &bad);
        let (result, sink) = import(&source, &options());
        assert!(result.is_err());
        assert_eq!(sink.calls, 0);
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_rle_positive_negative_tokens_and_raw_fallback_decode_without_expansion() {
    // EXR's delta preprocessing: first byte zero, then +128 preserves zero samples.
    for payload in [vec![255, 0, 46, 128], vec![0; 48]] {
        let source = rle_float_scanline(4, &payload);
        let (result, sink) = import(&source, &options());
        let result = result.unwrap();
        assert_eq!(words(&output(&result, &sink)), [0, 0, 0, 0x3c00].repeat(4));
        assert_source(&source, &result, &sink);
    }
    let mut payload = vec![128, 0];
    payload.extend(std::iter::repeat_n(128, 127));
    payload.extend_from_slice(&[63, 128]);
    let source = rle_float_scanline(16, &payload);
    let (result, sink) = import(&source, &options());
    let result = result.unwrap();
    assert_eq!(words(&output(&result, &sink)), [0, 0, 0, 0x3c00].repeat(16));
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn real_piz_reserves_fixed_huffman_tables_before_decoder_and_preserves_hdr() {
    let source = PIZ_RGB32_16X16;
    assert_eq!(source[attr_range(source, b"compression").start], 4);
    // This is genuine PIZ compressed data, not the format's raw fallback.
    let mut at = 8;
    while source[at] != 0 {
        at += source[at..].iter().position(|v| *v == 0).unwrap() + 1;
        at += source[at..].iter().position(|v| *v == 0).unwrap() + 1;
        let len = u32::from_le_bytes(source[at..at + 4].try_into().unwrap()) as usize;
        at += 4 + len;
    }
    at += 1;
    let offset = u64::from_le_bytes(source[at..at + 8].try_into().unwrap()) as usize;
    let compressed = u32::from_le_bytes(source[offset + 4..offset + 8].try_into().unwrap());
    assert!(compressed > 0 && compressed < 16 * 16 * 12);
    let mut limited = options();
    let estimate =
        estimate_hdr_texture(source, &limited.limits, &ImportControl::default()).unwrap();
    assert!(estimate.working_bytes > 2 * 1024 * 1024);
    // Reproduce the former one-MiB fixed allowance: admission must fail predecode.
    limited.limits.max_working_bytes = estimate.working_bytes - 1024 * 1024;
    assert!(matches!(
        estimate_hdr_texture(source, &limited.limits, &ImportControl::default()),
        Err(ImportError::Budget("HDR working bytes"))
    ));
    let (result, sink) = import(source, &limited);
    assert!(matches!(
        result,
        Err(ImportError::Budget("HDR working bytes"))
    ));
    assert_eq!(sink.calls, 0);
    limited.limits.max_working_bytes = estimate.working_bytes;
    let (result, sink) = import(source, &limited);
    let result = result.unwrap();
    assert_eq!(
        words(&output(&result, &sink)),
        [0x4c00, 0x4000, 0x3400, 0x3c00].repeat(16 * 16)
    );
    assert_source(source, &result, &sink);
}

// Generated with locked exr 1.74.2: PIZ scanlines, 16x16 RGB32=(16,2,0.25).
const PIZ_RGB32_16X16: &[u8] = &[
    118, 47, 49, 1, 2, 0, 0, 0, 99, 104, 117, 110, 107, 67, 111, 117, 110, 116, 0, 105, 110, 116,
    0, 4, 0, 0, 0, 1, 0, 0, 0, 99, 104, 97, 110, 110, 101, 108, 115, 0, 99, 104, 108, 105, 115,
    116, 0, 55, 0, 0, 0, 66, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 71, 0, 2, 0, 0, 0,
    0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 82, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0,
    99, 111, 109, 112, 114, 101, 115, 115, 105, 111, 110, 0, 99, 111, 109, 112, 114, 101, 115, 115,
    105, 111, 110, 0, 1, 0, 0, 0, 4, 108, 105, 110, 101, 79, 114, 100, 101, 114, 0, 108, 105, 110,
    101, 79, 114, 100, 101, 114, 0, 1, 0, 0, 0, 0, 100, 105, 115, 112, 108, 97, 121, 87, 105, 110,
    100, 111, 119, 0, 98, 111, 120, 50, 105, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 0,
    15, 0, 0, 0, 112, 105, 120, 101, 108, 65, 115, 112, 101, 99, 116, 82, 97, 116, 105, 111, 0,
    102, 108, 111, 97, 116, 0, 4, 0, 0, 0, 0, 0, 128, 63, 115, 99, 114, 101, 101, 110, 87, 105,
    110, 100, 111, 119, 67, 101, 110, 116, 101, 114, 0, 118, 50, 102, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 115, 99, 114, 101, 101, 110, 87, 105, 110, 100, 111, 119, 87, 105, 100, 116, 104, 0,
    102, 108, 111, 97, 116, 0, 4, 0, 0, 0, 0, 0, 128, 63, 100, 97, 116, 97, 87, 105, 110, 100, 111,
    119, 0, 98, 111, 120, 50, 105, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 0, 0, 15, 0, 0,
    0, 116, 121, 112, 101, 0, 115, 116, 114, 105, 110, 103, 0, 13, 0, 0, 0, 115, 99, 97, 110, 108,
    105, 110, 101, 105, 109, 97, 103, 101, 0, 117, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 140, 0, 0, 0,
    208, 7, 48, 8, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 1, 35, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 4, 0, 0, 0, 82, 0, 0, 0, 0, 0, 0, 0, 4,
    48, 195, 12, 139, 255, 191, 227, 127, 247, 252, 175, 254, 255, 64,
];

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_record_draft_preserves_real_file_chunks_and_resolves_one_exact_texture_slot() {
    use cell_3d::import_record::{HDR_TEXTURE_RECIPE, ImportRecordDraft};
    let bytes = half_exr(&[[0, 0, 0]; 32]);
    let mut options = options();
    options.limits.block_bytes = 16;
    let (result, sink) = import(&bytes, &options);
    let result = result.unwrap();
    let draft = result.source_record_draft().unwrap();
    assert_eq!(draft.recipe.format, HDR_TEXTURE_RECIPE);
    assert_eq!(draft.recipe.selected_scene, None);
    assert_eq!(draft.recipe.sidecar.len(), 1);
    assert_eq!(
        draft.recipe.sidecar[0].locator,
        format!("file/{}", result.file.path)
    );
    assert_eq!(draft.recipe.sidecar[0].source, result.file.source);
    assert_eq!(draft.sources.len(), 1);
    assert_eq!(draft.objects.len(), 1);
    assert_eq!(
        draft.objects[0].target_slot.as_deref(),
        Some(result.asset.key.as_str())
    );
    assert!(
        draft.blocks.len() < draft.sources[0].chunks.len(),
        "repeated source bytes must share a real DataBlock"
    );
    assert!(draft.blocks.iter().all(|b| b.role.starts_with("source-")));
    let mut ids = SequenceIdGenerator::new(388100);
    let target = AssetRef {
        asset: ids.generate(),
        revision: Some(ids.generate()),
    };
    let record = draft
        .resolve(&BTreeMap::from([(result.asset.key.clone(), target)]))
        .unwrap();
    let reassembled: Vec<_> = record.sources[0]
        .chunks
        .iter()
        .flat_map(|span| {
            let block = record.blocks.iter().find(|b| b.role == span.role).unwrap();
            let raw = &sink.blobs[&block.blob];
            record.validate_blob(&block.role, raw).unwrap();
            raw[span.offset as usize..(span.offset + span.len) as usize].to_vec()
        })
        .collect();
    assert_eq!(reassembled, bytes);
    assert_eq!(record.sources[0].digest, BlobId::for_bytes(&bytes));
    assert_eq!(record.references(), vec![target]);
    assert_eq!(record.report.statistics, result.statistics);
    assert_eq!(record.source_map.mappings[0].target.local_id, None);
    assert_eq!(
        ImportRecordDraft::decode(&draft.encode().unwrap()).unwrap(),
        draft
    );
    let mut unpinned = target;
    unpinned.revision = None;
    assert!(
        draft
            .resolve(&BTreeMap::from([(result.asset.key.clone(), unpinned)]))
            .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn source_record_helper_rejects_mismatched_source_target_profile_and_chunk_metadata() {
    let bytes = half_exr(&[[0x4000, 0, 0]; 3]);
    let mut options = options();
    options.limits.block_bytes = 16;
    let (result, _) = import(&bytes, &options);
    let good = result.unwrap();
    for case in 0..9 {
        let mut bad = good.clone();
        match case {
            0 => bad.importer.profile = "cell.static-gltf-v2".into(),
            1 => bad.file.kind = cell_3d_tools::SourceFileKind::Dependency,
            2 => bad.outcome.source.project_namespace = "foreign-source".into(),
            3 => bad.outcome.target.as_mut().unwrap().key = "other-candidate".into(),
            4 => bad.outcome.target.as_mut().unwrap().local_id = Some("not-root".into()),
            5 => bad.statistics.output_assets = 2,
            6 => bad.file.len += 1,
            7 => bad.file.chunks[0].len = 0,
            _ => {
                bad.file.chunks[1].blob = bad.file.chunks[0].blob;
                bad.file.chunks[1].len = bad.file.chunks[0].len - 1;
            }
        }
        assert!(bad.source_record_draft().is_err(), "case {case}");
    }
}
