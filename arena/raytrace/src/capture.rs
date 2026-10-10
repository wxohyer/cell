//! Host-only numeric QA captures in the standard NumPy .npy interchange format.
//! These derived buffers are not Cell author documents or project resources.
//! metadata.json is published last; a directory without it is not a complete
//! metadata-qualified capture. Failed directories are retained for diagnosis.
use crate::{cpu_budget::host_cpu_budget, snapshot::RenderJobSnapshot, tracer::TraceImage};
use cell_3d::render_recipe::{RecipeBackground, RecipeDenoise, RecipeDiagnostic};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{BufWriter, Read, Write},
    path::Path,
};

const CAPTURE_WORK_BYTES: usize = 64 * 1024;
const FILE_BUFFER_BYTES: usize = 8 * 1024;
const MAX_METADATA_BYTES: usize = 16 * 1024;
const MAX_PATH_BYTES: usize = 4096;
const MAX_FILES: usize = 6;
const METADATA_SCHEMA: &str = "cell.render_numeric_capture";

/// Describes the supplied payload; this function does not run or attest OIDN.
/// The caller must pass the output of the actual requested Native filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    Raw,
    Oidn,
}

#[derive(Clone, Copy)]
struct SampleStats {
    min: u32,
    max: u32,
    mean: f64,
}

/// Small numeric fixture writer for byte-format and validation regressions.
/// Production exports always require the qualified metadata API below.
#[cfg(test)]
fn capture_snapshot(directory: &Path, image: &TraceImage) -> std::io::Result<()> {
    let _phase = host_cpu_budget()
        .reserve(CAPTURE_WORK_BYTES)
        .map_err(|e| invalid(&e.to_string()))?;
    validate_path(directory)?;
    validate_image(image)?;
    create_directory(directory)?;
    write_arrays(directory, image)
}

pub fn capture_snapshot_with_metadata(
    directory: &Path,
    image: &TraceImage,
    snapshot: &RenderJobSnapshot,
    kind: CaptureKind,
) -> std::io::Result<()> {
    capture_with_metadata(directory, image, snapshot, kind, |_| Ok(()))
}

/// The private hook permits deterministic IO failure regression without relying
/// on platform permissions. The public path supplies a no-op.
fn capture_with_metadata(
    directory: &Path,
    image: &TraceImage,
    snapshot: &RenderJobSnapshot,
    kind: CaptureKind,
    after_directory_created: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    // This fixed phase covers at most six tiny file records, the bounded JSON
    // tree, one 8 KiB BufWriter, short paths/headers and SHA hex strings. The
    // caller retains image/recipe owners; recipe encoding has its own lease.
    let _phase = host_cpu_budget()
        .reserve(CAPTURE_WORK_BYTES)
        .map_err(|e| invalid(&e.to_string()))?;
    validate_path(directory)?;
    let stats = validate_image(image)?;
    snapshot.validate().map_err(|e| invalid(&e))?;
    let requested = &snapshot.parameters;
    if requested.output.size != [image.width, image.height] {
        return Err(invalid("capture dimensions differ from frozen recipe"));
    }
    let expected_debug = match requested.trace.diagnostic {
        RecipeDiagnostic::Beauty => 0,
        RecipeDiagnostic::Normals => 1,
        RecipeDiagnostic::Depth => 2,
    };
    let expected_background = match requested.trace.background {
        RecipeBackground::Environment => 0,
        RecipeBackground::White => 1,
        RecipeBackground::Gray => 2,
        RecipeBackground::Black => 3,
        RecipeBackground::Transparent => 4,
    };
    if image.debug_mode != expected_debug || image.background_mode != expected_background {
        return Err(invalid("capture modes differ from frozen recipe"));
    }
    if kind == CaptureKind::Oidn {
        if requested.output.denoise == RecipeDenoise::Off {
            return Err(invalid(
                "OIDN capture requires a recipe with denoise enabled",
            ));
        }
        if image.debug_mode != 0 {
            return Err(invalid(
                "diagnostic bypass cannot be labelled an OIDN capture",
            ));
        }
    }
    // Validate and encode before creating anything. Do not assert that actual
    // per-pixel samples equal the requested target: paused snapshots can differ.
    let encoded_recipe = snapshot
        .encode(host_cpu_budget())
        .map_err(|e| invalid(&e))?;
    create_directory(directory)?;
    after_directory_created(directory)?;
    write_arrays(directory, image)?;
    let recipe_name = "render-job-snapshot.json";
    let mut recipe_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(recipe_name))?;
    recipe_file.write_all(&encoded_recipe)?;
    recipe_file.flush()?;
    recipe_file.sync_all()?;
    drop(recipe_file);
    drop(encoded_recipe);

    let mut files = Vec::with_capacity(MAX_FILES);
    add_file(
        &mut files,
        directory,
        "beauty-rgba.npy",
        Some("<f4"),
        Some([image.height, image.width, 4]),
    )?;
    add_file(
        &mut files,
        directory,
        "samples.npy",
        Some("<u4"),
        Some([image.height, image.width, 1]),
    )?;
    if image.albedo.is_some() {
        add_file(
            &mut files,
            directory,
            "albedo-rgb.npy",
            Some("<f4"),
            Some([image.height, image.width, 3]),
        )?;
    }
    if image.normals.is_some() {
        add_file(
            &mut files,
            directory,
            "normal-rgb.npy",
            Some("<f4"),
            Some([image.height, image.width, 3]),
        )?;
    }
    if image.shadow_catcher.is_some() {
        add_file(
            &mut files,
            directory,
            "shadow-catcher-udc.npy",
            Some("<f4"),
            Some([image.height, image.width, 3]),
        )?;
    }
    add_file(&mut files, directory, recipe_name, None, None)?;
    let denoise_requested = match requested.output.denoise {
        RecipeDenoise::Off => "off",
        RecipeDenoise::Oidn => "native-oidn-rt-cpu-high-conditional-coverage-aux-off-v1",
        RecipeDenoise::OidnPrefiltered => {
            "native-oidn-rt-cpu-high-conditional-coverage-aux-prefilter-v1"
        }
    };
    let capture_profile = match kind {
        CaptureKind::Raw => "cell-raw-primary-means-v1",
        CaptureKind::Oidn => denoise_requested,
    };
    let signal = match image.debug_mode {
        0 => "linear HDR RGB premultiplied by independent camera coverage",
        1 => "diagnostic world-normal RGB; not radiance; alpha is diagnostic coverage",
        2 => "diagnostic scene-relative depth RGB; not radiance; alpha is diagnostic coverage",
        _ => unreachable!("validated diagnostic mode"),
    };
    let metadata = json!({
        "schema_id": METADATA_SCHEMA,
        "schema_version": 2,
        "complete": true,
        "working_rgb": "linear-srgb-assumed-no-icc-adaptation",
        "image": {
            "width": image.width, "height": image.height, "epoch": image.epoch,
            "debug_mode": image.debug_mode, "background_mode": image.background_mode,
            "signal": signal, "layout": "top-left row-major; no row padding",
            "invalid_samples": image.invalid_samples,
            "camera_coverage_is_independent_of_shadow_receiver": true
        },
        "actual_spp": {"min": stats.min, "max": stats.max, "mean": stats.mean},
        "requested_target_spp": requested.output.samples_per_pixel,
        "capture": {
            "kind": if kind == CaptureKind::Raw { "raw" } else { "oidn" },
            "profile": capture_profile, "requested_denoise_profile": denoise_requested,
            "oidn_library_version": null,
            "library_note": "No runtime SDK version attestation; no claim of DropMesh profile parity"
        },
        "guides": {
            "profile": "raw-actual-primary-sample-box-means-v1",
            "albedo_present": image.albedo.is_some(), "normal_present": image.normals.is_some(),
            "filtering": "Stored guides remain raw means, including when OIDN filters auxiliary copies",
            "normal": "signed XYZ; mean is not renormalized; zero background"
        },
        "shadow_receiver": {
            "present": image.shadow_catcher.is_some(),
            "channels": ["unoccluded_lambert_luma_mean", "blocked_lambert_luma_mean", "receiver_coverage_mean"],
            "quantity": "U and D are Rec.709 weighted scalars of unit-albedo Lambert outgoing radiance, Y(E)/pi; not irradiance or lux",
            "rgb_weights": [0.2126, 0.7152, 0.0722],
            "normalization": "U, D and C are divided by all primary samples N, including non-receiver samples; U and D are not divided by receiver coverage",
            "processing": "raw means retained unchanged by OIDN; separate from camera alpha"
        },
        "requested_display": {
            "exposure_ev": requested.output.exposure_ev,
            "profile": requested.output.display_profile.key(),
            "applied_to_npy": false
        },
        "processing_order": "HDR -> OIDN conditional coverage -> EV -> display curve -> sRGB PNG",
        "processing_note": "OIDN is skipped when disabled; diagnostic RGB bypasses radiance filtering/display mapping",
        "recipe_file": recipe_name,
        "files": files,
        "hash_scope": "SHA-256 of every listed payload, including the recipe; this final manifest cannot contain its own digest"
    });
    // No image or recipe file is written after the completion manifest. A
    // failed serialization/write/rename leaves metadata.json unpublished.
    let partial = directory.join(".metadata.json.partial");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    let mut output = LimitedWriter {
        inner: BufWriter::with_capacity(FILE_BUFFER_BYTES, file),
        remaining: MAX_METADATA_BYTES,
    };
    serde_json::to_writer_pretty(&mut output, &metadata)
        .map_err(|e| invalid(&format!("capture metadata: {e}")))?;
    output.write_all(b"\n")?;
    output.flush()?;
    output.inner.get_ref().sync_all()?;
    drop(output);
    std::fs::rename(partial, directory.join("metadata.json"))
}

fn validate_path(directory: &Path) -> std::io::Result<()> {
    if directory.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES {
        return Err(invalid("capture directory path exceeds metadata budget"));
    }
    Ok(())
}

fn validate_image(image: &TraceImage) -> std::io::Result<SampleStats> {
    if image.invalid_samples != 0 {
        return Err(invalid("capture contains invalid shader samples"));
    }
    let count = (image.width as usize)
        .checked_mul(image.height as usize)
        .ok_or_else(|| invalid("capture dimensions overflow"))?;
    if count == 0 || image.pixels.len() != count || image.samples.len() != count {
        return Err(invalid("capture pixel/sample count"));
    }
    if image.debug_mode > 2 || image.background_mode > 4 {
        return Err(invalid("capture mode is unsupported"));
    }
    let mut min = u32::MAX;
    let mut max = 0;
    let mut total = 0u64;
    for sample in &image.samples {
        if *sample == 0 {
            return Err(invalid("capture contains zero-sample pixels"));
        }
        min = min.min(*sample);
        max = max.max(*sample);
        total = total
            .checked_add(u64::from(*sample))
            .ok_or_else(|| invalid("capture sample sum overflow"))?;
    }
    for channel in [&image.albedo, &image.normals].into_iter().flatten() {
        if channel.len() != count || channel.iter().flatten().any(|value| !value.is_finite()) {
            return Err(invalid("capture guide count or non-finite value"));
        }
    }
    if image
        .pixels
        .iter()
        .flatten()
        .any(|value| !value.is_finite())
    {
        return Err(invalid("capture non-finite radiance"));
    }
    if let Some(catcher) = &image.shadow_catcher {
        if catcher.len() != count || image.background_mode == 0 || image.debug_mode != 0 {
            return Err(invalid("capture shadow receiver layout or mode"));
        }
        for (c, p) in catcher.iter().zip(&image.pixels) {
            render::pathtrace::tracer::validate_catcher_mean(*c, p[3]).map_err(invalid)?;
        }
    }
    Ok(SampleStats {
        min,
        max,
        mean: total as f64 / count as f64,
    })
}

fn create_directory(directory: &Path) -> std::io::Result<()> {
    if let Some(parent) = directory.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    // Never merge generations, including into an existing empty directory.
    std::fs::create_dir(directory)
}

fn write_arrays(directory: &Path, image: &TraceImage) -> std::io::Result<()> {
    write_npy(
        &directory.join("beauty-rgba.npy"),
        image.width,
        image.height,
        4,
        image.pixels.iter().flatten().copied(),
    )?;
    write_npy_words(
        &directory.join("samples.npy"),
        image.width,
        image.height,
        1,
        "<u4",
        image.samples.iter().map(|v| v.to_le_bytes()),
    )?;
    if let Some(albedo) = &image.albedo {
        write_npy(
            &directory.join("albedo-rgb.npy"),
            image.width,
            image.height,
            3,
            albedo.iter().flatten().copied(),
        )?;
    }
    if let Some(normals) = &image.normals {
        write_npy(
            &directory.join("normal-rgb.npy"),
            image.width,
            image.height,
            3,
            normals.iter().flatten().copied(),
        )?;
    }
    if let Some(catcher) = &image.shadow_catcher {
        write_npy(
            &directory.join("shadow-catcher-udc.npy"),
            image.width,
            image.height,
            3,
            catcher.iter().flatten().copied(),
        )?;
    }
    Ok(())
}

fn invalid(message: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}
fn write_npy(
    path: &Path,
    width: u32,
    height: u32,
    channels: usize,
    values: impl Iterator<Item = f32>,
) -> std::io::Result<()> {
    write_npy_words(
        path,
        width,
        height,
        channels,
        "<f4",
        values.map(f32::to_le_bytes),
    )
}
fn write_npy_words(
    path: &Path,
    width: u32,
    height: u32,
    channels: usize,
    dtype: &str,
    values: impl Iterator<Item = [u8; 4]>,
) -> std::io::Result<()> {
    let description = format!(
        "{{'descr': '{dtype}', 'fortran_order': False, 'shape': ({height}, {width}, {channels}), }}"
    );
    let padding = (64 - (10 + description.len() + 1) % 64) % 64;
    let header = format!("{description}{}\n", " ".repeat(padding));
    let length = u16::try_from(header.len()).map_err(|_| invalid("capture header too large"))?;
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut output = BufWriter::with_capacity(FILE_BUFFER_BYTES, file);
    output.write_all(b"\x93NUMPY\x01\x00")?;
    output.write_all(&length.to_le_bytes())?;
    output.write_all(header.as_bytes())?;
    for value in values {
        output.write_all(&value)?;
    }
    output.flush()?;
    output.get_ref().sync_all()
}

fn add_file(
    files: &mut Vec<Value>,
    directory: &Path,
    name: &str,
    dtype: Option<&str>,
    shape: Option<[u32; 3]>,
) -> std::io::Result<()> {
    if files.len() >= MAX_FILES {
        return Err(invalid("capture file manifest budget exceeded"));
    }
    let (bytes, sha256) = hash_file(&directory.join(name))?;
    files.push(json!({"path": name, "bytes": bytes, "sha256": sha256,
        "dtype": dtype, "shape": shape}));
    Ok(())
}

fn hash_file(path: &Path) -> std::io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut buffer = [0u8; 4096];
    let mut digest = Sha256::new();
    let mut bytes = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        bytes = bytes
            .checked_add(count as u64)
            .ok_or_else(|| invalid("capture file size overflow"))?;
    }
    const HEX: &[u8] = b"0123456789abcdef";
    let mut result = String::with_capacity(64);
    for byte in digest.finalize() {
        result.push(HEX[(byte >> 4) as usize] as char);
        result.push(HEX[(byte & 15) as usize] as char);
    }
    Ok((bytes, result))
}

struct LimitedWriter<W> {
    inner: W,
    remaining: usize,
}
impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.remaining {
            return Err(invalid("capture metadata exceeds 16 KiB"));
        }
        let count = self.inner.write(bytes)?;
        self.remaining -= count;
        Ok(count)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn image() -> TraceImage {
        TraceImage {
            shadow_catcher: None,
            width: 1,
            height: 1,
            epoch: 1,
            pixels: vec![[0.25, 0.5, 1., 1.]],
            albedo: Some(vec![[1., 1., 1.]]),
            normals: Some(vec![[0., 1., 0.]]),
            samples: vec![16],
            invalid_samples: 0,
            diagnostics: Default::default(),
            debug_mode: 0,
            background_mode: 4,
        }
    }

    fn directory() -> std::path::PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "cell-raytrace-capture-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn recipe(
        size: (u32, u32),
        denoise: RecipeDenoise,
    ) -> crate::cpu_budget::CpuOwned<RenderJobSnapshot> {
        use crate::snapshot::{
            CameraSelection, SnapshotCapture, SnapshotEnvironment, SnapshotModel,
        };
        use cell_3d::render_recipe::RecipeDisplayProfile;
        use std::sync::Arc;
        let budget = host_cpu_budget();
        let prepared = Arc::new(crate::prepare::prepare(&crate::samples::cornell_box()).unwrap());
        let capture = SnapshotCapture::new(budget, || {
            let parameters = crate::snapshot::parameters(
                prepared.default_camera(),
                prepared.origin(),
                crate::tracer::TraceSettings {
                    background_mode: 4,
                    ..Default::default()
                },
                size,
                64,
                1024,
                0.75,
                RecipeDisplayProfile::NarkowiczFit,
                denoise,
                &crate::stage::StageOptions::default(),
                &[],
            )?;
            Ok((
                SnapshotModel::Cornell,
                SnapshotEnvironment::Original,
                CameraSelection::Custom,
                parameters,
                prepared,
            ))
        })
        .unwrap();
        capture.freeze(budget).unwrap()
    }

    #[test]
    fn metadata_links_full_recipe_and_actual_uint_samples_without_target_equality() {
        let path = directory();
        let mut frame = image();
        frame.width = 2;
        frame.pixels.push(frame.pixels[0]);
        frame.albedo.as_mut().unwrap().push([1.; 3]);
        frame.normals.as_mut().unwrap().push([0., 1., 0.]);
        frame.samples = vec![8, 16];
        let snapshot = recipe((2, 1), RecipeDenoise::Off);
        capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Raw).unwrap();
        let metadata: Value =
            serde_json::from_reader(File::open(path.join("metadata.json")).unwrap()).unwrap();
        assert_eq!(metadata["schema_id"], METADATA_SCHEMA);
        assert_eq!(metadata["schema_version"], 2);
        assert_eq!(metadata["complete"], true);
        assert_eq!(
            metadata["working_rgb"],
            "linear-srgb-assumed-no-icc-adaptation"
        );
        assert_eq!(metadata["actual_spp"], json!({"min":8,"max":16,"mean":12.}));
        assert_eq!(metadata["requested_target_spp"], 64);
        assert_eq!(metadata["requested_display"]["exposure_ev"], 0.75);
        assert_eq!(
            metadata["requested_display"]["profile"],
            "narkowicz-fit-srgb-v1"
        );
        assert_eq!(metadata["capture"]["kind"], "raw");
        assert!(metadata["capture"]["oidn_library_version"].is_null());
        assert_eq!(metadata["files"].as_array().unwrap().len(), 5);
        for file in metadata["files"].as_array().unwrap() {
            let (bytes, hash) = hash_file(&path.join(file["path"].as_str().unwrap())).unwrap();
            assert_eq!(file["bytes"].as_u64(), Some(bytes));
            assert_eq!(file["sha256"].as_str(), Some(hash.as_str()));
        }
        let bytes = std::fs::read(path.join("samples.npy")).unwrap();
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let header_len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        let header = std::str::from_utf8(&bytes[10..10 + header_len]).unwrap();
        assert!(header.contains("'descr': '<u4'"));
        assert!(header.contains("'shape': (1, 2, 1)"));
        assert_eq!(
            &bytes[10 + header_len..14 + header_len],
            &8u32.to_le_bytes()
        );
        assert_eq!(
            &bytes[14 + header_len..18 + header_len],
            &16u32.to_le_bytes()
        );
        let reopened = crate::snapshot::read_snapshot(
            &path.join("render-job-snapshot.json"),
            host_cpu_budget(),
            &|| false,
        )
        .unwrap();
        assert_eq!(reopened.parameters, snapshot.parameters);
        assert!(!path.join(".metadata.json.partial").exists());
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn invalid_sample_layout_zero_or_metadata_creates_no_directory() {
        let snapshot = recipe((1, 1), RecipeDenoise::Off);
        for samples in [vec![], vec![0], vec![16, 16]] {
            let parent = directory();
            let path = parent.join("capture");
            let mut frame = image();
            frame.samples = samples;
            assert!(
                capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Raw).is_err()
            );
            assert!(!parent.exists());
            assert!(capture_snapshot(&path, &frame).is_err());
            assert!(!parent.exists());
        }
        let path = directory();
        let wrong_size = recipe((2, 1), RecipeDenoise::Off);
        assert!(
            capture_snapshot_with_metadata(&path, &image(), &wrong_size, CaptureKind::Raw).is_err()
        );
        assert!(!path.exists());
        let mut invalid_snapshot = recipe((1, 1), RecipeDenoise::Off);
        invalid_snapshot.parameters.output.samples_per_pixel = 0;
        assert!(
            capture_snapshot_with_metadata(&path, &image(), &invalid_snapshot, CaptureKind::Raw)
                .is_err()
        );
        assert!(!path.exists());
    }

    #[test]
    fn filtered_metadata_requires_enabled_beauty_and_guides_stay_raw() {
        let raw_path = directory();
        let filtered_path = directory();
        let mut snapshot = recipe((1, 1), RecipeDenoise::Off);
        let frame = image();
        assert!(
            capture_snapshot_with_metadata(&filtered_path, &frame, &snapshot, CaptureKind::Oidn)
                .is_err()
        );
        assert!(!filtered_path.exists());
        snapshot.parameters.output.denoise = RecipeDenoise::OidnPrefiltered;
        capture_snapshot_with_metadata(&raw_path, &frame, &snapshot, CaptureKind::Raw).unwrap();
        // This tests capture labelling, not execution or attestation of OIDN.
        capture_snapshot_with_metadata(&filtered_path, &frame, &snapshot, CaptureKind::Oidn)
            .unwrap();
        let metadata: Value =
            serde_json::from_reader(File::open(filtered_path.join("metadata.json")).unwrap())
                .unwrap();
        assert_eq!(metadata["capture"]["kind"], "oidn");
        assert!(
            metadata["capture"]["profile"]
                .as_str()
                .unwrap()
                .contains("aux-prefilter")
        );
        assert_eq!(
            hash_file(&raw_path.join("albedo-rgb.npy")).unwrap(),
            hash_file(&filtered_path.join("albedo-rgb.npy")).unwrap()
        );
        assert_eq!(
            hash_file(&raw_path.join("normal-rgb.npy")).unwrap(),
            hash_file(&filtered_path.join("normal-rgb.npy")).unwrap()
        );
        std::fs::remove_dir_all(raw_path).unwrap();
        std::fs::remove_dir_all(filtered_path).unwrap();
    }

    #[test]
    fn raw_diagnostic_is_explicitly_not_hdr_radiance() {
        let path = directory();
        let mut snapshot = recipe((1, 1), RecipeDenoise::Oidn);
        snapshot.parameters.trace.diagnostic = RecipeDiagnostic::Normals;
        let mut frame = image();
        frame.debug_mode = 1;
        frame.albedo = None;
        frame.normals = None;
        assert!(
            capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Oidn).is_err()
        );
        assert!(!path.exists());
        capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Raw).unwrap();
        let metadata: Value =
            serde_json::from_reader(File::open(path.join("metadata.json")).unwrap()).unwrap();
        assert!(
            metadata["image"]["signal"]
                .as_str()
                .unwrap()
                .contains("diagnostic")
        );
        assert!(
            metadata["image"]["signal"]
                .as_str()
                .unwrap()
                .contains("not radiance")
        );
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn complete_capture_refuses_reuse_without_replacing_its_manifest() {
        let path = directory();
        let snapshot = recipe((1, 1), RecipeDenoise::Off);
        capture_snapshot_with_metadata(&path, &image(), &snapshot, CaptureKind::Raw).unwrap();
        let original = hash_file(&path.join("metadata.json")).unwrap();
        let error = capture_snapshot_with_metadata(&path, &image(), &snapshot, CaptureKind::Raw)
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(hash_file(&path.join("metadata.json")).unwrap(), original);
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn io_failure_never_publishes_a_completed_metadata_file() {
        let snapshot = recipe((1, 1), RecipeDenoise::Off);
        let path = directory();
        let error = capture_with_metadata(&path, &image(), &snapshot, CaptureKind::Raw, |path| {
            std::fs::create_dir(path.join("normal-rgb.npy"))
        });
        assert!(error.is_err());
        assert!(path.join("beauty-rgba.npy").is_file());
        assert!(path.join("samples.npy").is_file());
        assert!(!path.join("metadata.json").exists());
        std::fs::remove_dir_all(path).unwrap();

        let path = directory();
        let error = capture_with_metadata(&path, &image(), &snapshot, CaptureKind::Raw, |path| {
            std::fs::create_dir(path.join("metadata.json"))
        });
        assert!(error.is_err());
        assert!(path.join("render-job-snapshot.json").is_file());
        assert!(path.join("normal-rgb.npy").is_file());
        assert!(path.join(".metadata.json.partial").is_file());
        assert!(!path.join("metadata.json").is_file());
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn numpy_header_and_little_endian_values_match_the_interchange_format() {
        let directory = directory();
        capture_snapshot(&directory, &image()).unwrap();
        let bytes = std::fs::read(directory.join("beauty-rgba.npy")).unwrap();
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let header_len = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        assert_eq!((10 + header_len) % 64, 0);
        let header = std::str::from_utf8(&bytes[10..10 + header_len]).unwrap();
        assert!(header.contains("'descr': '<f4'"));
        assert!(header.contains("'shape': (1, 1, 4)"));
        assert_eq!(
            &bytes[10 + header_len..14 + header_len],
            &0.25f32.to_le_bytes()
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn receiver_statistics_are_linear_named_data_and_invalid_stats_create_nothing() {
        let path = directory();
        let mut frame = image();
        frame.pixels[0][3] = 0.25;
        frame.shadow_catcher = Some(vec![[2., 1., 0.75]]);
        let mut snapshot = recipe((1, 1), RecipeDenoise::Off);
        snapshot.parameters.stage = cell_3d::render_recipe::RecipeStage::None;
        snapshot.parameters.trace.shadow_catcher =
            Some(cell_3d::render_recipe::ShadowCatcher { ground_height: 0. });
        capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Raw).unwrap();
        let metadata_bytes = std::fs::read(path.join("metadata.json")).unwrap();
        assert!(metadata_bytes.len() <= MAX_METADATA_BYTES);
        let metadata: Value = serde_json::from_slice(&metadata_bytes).unwrap();
        assert_eq!(metadata["schema_id"], "cell.render_numeric_capture");
        assert_eq!(metadata["schema_version"], 2);
        assert_eq!(
            metadata["shadow_receiver"],
            json!({
                "present": true,
                "channels": [
                    "unoccluded_lambert_luma_mean",
                    "blocked_lambert_luma_mean",
                    "receiver_coverage_mean"
                ],
                "quantity": "U and D are Rec.709 weighted scalars of unit-albedo Lambert outgoing radiance, Y(E)/pi; not irradiance or lux",
                "rgb_weights": [0.2126, 0.7152, 0.0722],
                "normalization": "U, D and C are divided by all primary samples N, including non-receiver samples; U and D are not divided by receiver coverage",
                "processing": "raw means retained unchanged by OIDN; separate from camera alpha"
            })
        );
        let bytes = std::fs::read(path.join("shadow-catcher-udc.npy")).unwrap();
        assert_eq!(&bytes[..8], b"\x93NUMPY\x01\x00");
        let n = u16::from_le_bytes([bytes[8], bytes[9]]) as usize;
        let header = std::str::from_utf8(&bytes[10..10 + n]).unwrap();
        assert!(header.contains("'descr': '<f4'"));
        assert!(header.contains("'shape': (1, 1, 3)"));
        // Metadata v2 corrects the units only. These are still the original
        // U/N, D/N, C/N bytes: no multiplication by pi or division by C/N.
        let expected: Vec<u8> = [2f32, 1., 0.75]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        assert_eq!(&bytes[10 + n..], expected);
        let record = metadata["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["path"] == "shadow-catcher-udc.npy")
            .unwrap();
        assert_eq!(record["dtype"], "<f4");
        assert_eq!(record["shape"], json!([1, 1, 3]));
        assert_eq!(record["bytes"], bytes.len() as u64);
        assert_eq!(
            record["sha256"].as_str().unwrap(),
            hash_file(&path.join("shadow-catcher-udc.npy")).unwrap().1
        );
        std::fs::remove_dir_all(&path).unwrap();
        frame.shadow_catcher.as_mut().unwrap()[0][1] = 3.;
        assert!(
            capture_snapshot_with_metadata(&path, &frame, &snapshot, CaptureKind::Raw).is_err()
        );
        assert!(!path.exists());
    }
    #[test]
    fn reuse_is_rejected_so_absent_guides_cannot_mix_generations() {
        let directory = directory();
        let mut frame = image();
        capture_snapshot(&directory, &frame).unwrap();
        frame.albedo = None;
        frame.normals = None;
        let error = capture_snapshot(&directory, &frame).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn invalid_samples_do_not_create_a_capture() {
        let directory = directory();
        let mut frame = image();
        frame.invalid_samples = 1;
        assert!(capture_snapshot(&directory, &frame).is_err());
        assert!(!directory.exists());
    }
}
