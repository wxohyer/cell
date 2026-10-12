//! Native-only, read-only source preprocessing for derived GLB previews.
//! The canonical importer remains responsible for semantic validation afterwards.
use crate::source_observation::{SourceEvent, SourceOutcome, SourcePhase, emit};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

/// Source/output may coexist. Direct Host buffers, bounded diagnostics and log
/// conversion fit within this phase. Child Node RSS and OS/allocator overhead
/// are separate; this is not a process-memory cap.
pub(crate) const MANAGED_PHASE_BYTES: usize = 144 * 1024 * 1024;
const MAX_DIAGNOSTICS: usize = 4096;
const MAX_DIAGNOSTIC_BYTES: usize = 4096;
const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(120);
pub const MODEL_PREPARATION_PROFILE: &str = "gltf-prep-v4;usage-box=linear-color-data-ior-specular;raw-pbr=strict-f64;resize=rgba8-only;maxtri=200000;full-mip-texels=6291456;decoded=134217728";
static REQUEST_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparationReceipt {
    pub source_sha256: db::BlobId,
    pub source_bytes: u64,
    pub prepared_sha256: db::BlobId,
    pub profile: &'static str,
    pub texture_edge: u32,
    /// convert.mjs, package-lock.json, package.json, in that fixed order.
    pub tools: [db::BlobId; 3],
}
impl PreparationReceipt {
    #[cfg(test)]
    pub(crate) fn fixture(bytes: &[u8]) -> Self {
        let digest = db::BlobId::for_bytes(bytes);
        Self {
            source_sha256: digest,
            source_bytes: bytes.len() as u64,
            prepared_sha256: digest,
            profile: MODEL_PREPARATION_PROFILE,
            texture_edge: 512,
            tools: [digest; 3],
        }
    }
}

/// Current converter receipt, checked before snapshot replay. Each bounded file
/// buffer has its own phase; source data is never copied here.
pub(crate) fn tool_digests_with_budget(
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<[db::BlobId; 3], String> {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/gltf-prep");
    let mut output = [db::BlobId::for_bytes(&[]); 3];
    for (slot, name) in output
        .iter_mut()
        .zip(["convert.mjs", "package-lock.json", "package.json"])
    {
        let mut phase = budget
            .reserve(MAX_LOG_BYTES as usize + std::mem::size_of::<Vec<u8>>())
            .map_err(|e| e.to_string())?;
        let bytes = read_bounded(&tool.join(name), MAX_LOG_BYTES, cancelled)?;
        let retained = std::mem::size_of::<Vec<u8>>() + bytes.capacity();
        let bytes = phase.own(bytes, retained).map_err(|e| e.to_string())?;
        *slot = db::BlobId::for_bytes(&bytes);
    }
    Ok(output)
}

pub struct PreparedModel {
    pub bytes: Vec<u8>,
    pub diagnostics: Vec<String>,
    pub receipt: PreparationReceipt,
}

/// Prepares a static self-contained GLB at the 512-pixel preview texture policy.
/// Runs on the CPU loading worker. `cancelled` is checked during reads and while
/// the subprocess is running; cancellation terminates and reaps that process.
pub fn prepare_model(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<PreparedModel, String> {
    prepare_model_with_texture_limit(path, cancelled, 512)
}

pub fn valid_texture_edge(edge: u32) -> bool {
    matches!(edge, 0 | 512 | 1024 | 2048)
}

/// `max_texture_edge == 0` preserves original resolution, subject to the same
/// aggregate texture budget. A nonzero edge must be 512, 1024 or 2048.
pub fn prepare_model_with_texture_limit(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    max_texture_edge: u32,
) -> Result<PreparedModel, String> {
    prepare_model_with_texture_limit_and_observer(path, cancelled, max_texture_edge, None)
}
/// Same preparation/cache transaction; observer is borrowed and must not alter inputs.
pub fn prepare_model_with_texture_limit_and_observer(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    max_texture_edge: u32,
    observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<PreparedModel, String> {
    emit(observer, SourceEvent::Begin(SourcePhase::ModelPreparation));
    let prepared = prepare_model_impl(path, cancelled, max_texture_edge, observer)?;
    emit(
        observer,
        SourceEvent::End(SourcePhase::ModelPreparation, SourceOutcome::Success),
    );
    Ok(prepared)
}
fn prepare_model_impl(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    max_texture_edge: u32,
    observer: Option<&dyn Fn(SourceEvent)>,
) -> Result<PreparedModel, String> {
    check_cancel(cancelled)?;
    if !valid_texture_edge(max_texture_edge) {
        return Err("texture edge must be 512, 1024, 2048 or 0 (original)".into());
    }
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cache = asset_cache_directory(
        base,
        std::env::var_os("RAYTRACE_ASSET_CACHE_DIR").as_deref(),
    )?;
    // Bound path/key/temp-name metadata separately from the two GLB buffers.
    // Current control flow holds fewer than 64 such strings at once.
    let _path_metadata_upper = path
        .as_os_str()
        .as_encoded_bytes()
        .len()
        .checked_add(base.as_os_str().as_encoded_bytes().len())
        .and_then(|n| n.checked_add(cache.as_os_str().as_encoded_bytes().len()))
        .and_then(|n| n.checked_add(512))
        .and_then(|n| n.checked_mul(64))
        .filter(|n| *n <= 1024 * 1024)
        .ok_or("GLB Host path metadata exceeds 1 MiB")?;
    emit(observer, SourceEvent::Begin(SourcePhase::BoundedSourceRead));
    let source = read_bounded(&path, MAX_BYTES, cancelled)?;
    emit(
        observer,
        SourceEvent::End(SourcePhase::BoundedSourceRead, SourceOutcome::Success),
    );
    emit(
        observer,
        SourceEvent::Begin(SourcePhase::ToolHashAndProfile),
    );
    let tool = base.join("tools/gltf-prep");
    let script = tool.join("convert.mjs");
    let lock = tool.join("package-lock.json");
    let package = tool.join("package.json");
    let source_digest = db::BlobId::for_bytes(&source);
    let source_bytes = source.len() as u64;
    let key_bytes = MODEL_PREPARATION_PROFILE
        .len()
        .checked_add(4 + 1 + 4 * 32)
        .and_then(|n| n.checked_add(path.as_os_str().as_encoded_bytes().len()))
        .ok_or("GLB cache key layout overflow")?;
    let mut key = crate::cpu_scene::reserve(key_bytes)?;
    key.extend_from_slice(MODEL_PREPARATION_PROFILE.as_bytes());
    key.extend_from_slice(&max_texture_edge.to_le_bytes());
    key.extend_from_slice(path.as_os_str().as_encoded_bytes());
    key.push(0);
    key.extend_from_slice(source_digest.as_bytes());
    let mut tools = [source_digest; 3];
    for (slot, file) in tools.iter_mut().zip([&script, &lock, &package]) {
        *slot = db::BlobId::for_bytes(&read_bounded(file, MAX_LOG_BYTES, cancelled)?);
        key.extend_from_slice(slot.as_bytes());
    }
    let receipt = |bytes: &[u8]| PreparationReceipt {
        source_sha256: source_digest,
        source_bytes,
        prepared_sha256: db::BlobId::for_bytes(bytes),
        profile: MODEL_PREPARATION_PROFILE,
        texture_edge: max_texture_edge,
        tools,
    };
    fs::create_dir_all(&cache).map_err(|e| format!("create asset cache: {e}"))?;
    let key = db::BlobId::for_bytes(&key).hex();
    let cached = cache.join(format!("{key}.glb"));
    let digest = cache.join(format!("{key}.sha256"));
    let diagnostic = cache.join(format!("{key}.diagnostics"));
    emit(
        observer,
        SourceEvent::End(SourcePhase::ToolHashAndProfile, SourceOutcome::Success),
    );
    emit(observer, SourceEvent::Begin(SourcePhase::CacheCheck));
    if cached.is_file() && digest.is_file() && diagnostic.is_file() {
        let bytes = read_bounded(&cached, MAX_BYTES, cancelled)?;
        let expected = read_bounded(&digest, 128, cancelled)?;
        if db::BlobId::for_bytes(&bytes).hex().as_bytes() == expected {
            let mut diagnostics = read_diagnostics(&diagnostic, cancelled)?;
            diagnostics
                .push("Derived preview cache hit; original source remains unchanged.".into());
            emit(
                observer,
                SourceEvent::End(SourcePhase::CacheCheck, SourceOutcome::Success),
            );
            return Ok(PreparedModel {
                receipt: receipt(&bytes),
                bytes,
                diagnostics,
            });
        }
    }
    emit(
        observer,
        SourceEvent::End(SourcePhase::CacheCheck, SourceOutcome::Success),
    );
    if !tool
        .join("node_modules/@gltf-transform/core/package.json")
        .is_file()
    {
        return Err(format!(
            "GLB preview converter dependencies are missing. Run: npm ci --prefix {} --no-audit --no-fund",
            tool.display()
        ));
    }
    check_cache_budget(&cache)?;
    let request = format!(
        "{key}-{}-{}",
        std::process::id(),
        REQUEST_ID.fetch_add(1, Ordering::Relaxed)
    );
    let staged = cache.join(format!("{request}.source.glb"));
    let output = cache.join(format!("{request}.output.glb"));
    let output_diagnostics = PathBuf::from(format!("{}.diagnostics", output.display()));
    let log_path = cache.join(format!("{request}.log"));
    // The converter reads the exact bytes hashed above, never reopening the source.
    let _temporary = TemporaryFiles(vec![
        staged.clone(),
        output.clone(),
        output_diagnostics.clone(),
        PathBuf::from(format!("{}.tmp", output.display())),
    ]);
    write_new(&staged, &source)?;
    check_cancel(cancelled)?;
    let log = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&log_path)
        .map_err(|e| format!("create converter log: {e}"))?;
    let stderr = log
        .try_clone()
        .map_err(|e| format!("clone converter log handle: {e}"))?;
    let node = std::env::var_os("RAYTRACE_NODE").unwrap_or_else(|| {
        ["/usr/local/bin/node", "/opt/homebrew/bin/node"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
            .map(std::ffi::OsString::from)
            .unwrap_or_else(|| "node".into())
    });
    emit(observer, SourceEvent::Begin(SourcePhase::NodeChild));
    let child = Command::new(node)
        .arg("--max-old-space-size=1024")
        .arg(&script)
        .arg(&staged)
        .arg(&output)
        .arg(max_texture_edge.to_string())
        .current_dir(&tool)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr))
        .spawn()
        .map_err(|e| {
            format!("start GLB converter (Node.js >=22 required, RAYTRACE_NODE may select it): {e}")
        })?;
    let mut process = ProcessGuard(Some(child));
    let started = Instant::now();
    loop {
        let failure = if cancelled() {
            Some("asset preparation cancelled")
        } else if started.elapsed() >= TIME_LIMIT {
            Some("GLB conversion exceeded 120-second budget")
        } else if fs::metadata(&log_path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
            Some("GLB converter log exceeded 1 MiB budget")
        } else {
            None
        };
        if let Some(reason) = failure {
            process.stop();
            return Err(format!("{reason}; log: {}", log_path.display()));
        }
        let status = process
            .0
            .as_mut()
            .expect("live process")
            .try_wait()
            .map_err(|e| format!("poll GLB converter: {e}; log: {}", log_path.display()))?;
        if let Some(status) = status {
            process.0.take(); // try_wait reaped the process.
            if !status.success() {
                let tail = read_bounded(&log_path, MAX_LOG_BYTES, &|| false)
                    .map(|b| error_tail(&b))
                    .unwrap_or_else(|e| e);
                return Err(format!(
                    "GLB converter exited {status}; log: {}\n{tail}",
                    log_path.display()
                ));
            }
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    emit(
        observer,
        SourceEvent::End(SourcePhase::NodeChild, SourceOutcome::Success),
    );
    emit(observer, SourceEvent::Begin(SourcePhase::ConvertedRead));
    let bytes = read_bounded(&output, MAX_BYTES, cancelled)?;
    let mut diagnostics = read_diagnostics(&output_diagnostics, cancelled)?;
    check_cancel(cancelled)?;
    emit(
        observer,
        SourceEvent::End(SourcePhase::ConvertedRead, SourceOutcome::Success),
    );
    emit(observer, SourceEvent::Begin(SourcePhase::CachePublish));
    // Publish complete output only. Concurrent jobs use different staging names.
    fs::rename(&output, &cached).map_err(|e| format!("publish derived GLB cache: {e}"))?;
    fs::rename(&output_diagnostics, &diagnostic)
        .map_err(|e| format!("publish GLB diagnostics: {e}"))?;
    fs::write(&digest, db::BlobId::for_bytes(&bytes).hex())
        .map_err(|e| format!("write GLB cache checksum: {e}"))?;
    emit(
        observer,
        SourceEvent::End(SourcePhase::CachePublish, SourceOutcome::Success),
    );
    diagnostics.push(format!(
        "Local preview prepared in {:.2}s; source unchanged; log: {}",
        started.elapsed().as_secs_f64(),
        log_path.display()
    ));
    Ok(PreparedModel {
        receipt: receipt(&bytes),
        bytes,
        diagnostics,
    })
}

/// Native derived-cache location only; receipts, cache keys, source bytes and
/// preparation profile are independent of this Host output path. A dedicated
/// empty QA cache exercises real cold conversion without moving shared caches.
fn asset_cache_directory(
    base: &Path,
    selected: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, String> {
    let Some(selected) = selected else {
        return Ok(base.join("target/asset-cache"));
    };
    if selected.is_empty() || selected.as_encoded_bytes().len() > 512 {
        return Err(
            "RAYTRACE_ASSET_CACHE_DIR must be a nonempty absolute path up to 512 bytes".into(),
        );
    }
    let path = Path::new(selected);
    if !path.is_absolute() {
        return Err("RAYTRACE_ASSET_CACHE_DIR must be absolute".into());
    }
    Ok(path.to_owned())
}

fn error_tail(bytes: &[u8]) -> String {
    // A Unicode scalar occupies at most four bytes. Three additional bytes
    // preserve the first scalar even when the start falls inside its encoding.
    let start = bytes.len().saturating_sub(6000 * 4 + 3);
    let bounded = String::from_utf8_lossy(&bytes[start..]);
    bounded
        .chars()
        .rev()
        .take(6000)
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

fn check_cancel(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("asset preparation cancelled".into())
    } else {
        Ok(())
    }
}
fn read_bounded(path: &Path, limit: u64, cancelled: &dyn Fn() -> bool) -> Result<Vec<u8>, String> {
    check_cancel(cancelled)?;
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(format!(
            "{} is not a regular file within {limit} bytes",
            path.display()
        ));
    }
    let mut result = crate::cpu_scene::reserve(metadata.len() as usize)?;
    let mut chunk = [0u8; 65536];
    loop {
        check_cancel(cancelled)?;
        let count = file
            .read(&mut chunk)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if count == 0 {
            break;
        }
        if result.len() as u64 + count as u64 > metadata.len() {
            return Err(format!(
                "{} grew while freezing its declared file size",
                path.display()
            ));
        }
        result.extend_from_slice(&chunk[..count]);
    }
    Ok(result)
}
fn read_diagnostics(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Vec<String>, String> {
    let bytes = read_bounded(path, MAX_LOG_BYTES, cancelled)?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let count = text.lines().count();
    if count > MAX_DIAGNOSTICS {
        return Err("GLB diagnostics exceed 4096 entries".into());
    }
    // The caller appends exactly one cache/conversion summary after parsing.
    let mut diagnostics = crate::cpu_scene::reserve(count + 1)?;
    for (index, line) in text.lines().enumerate() {
        if index % 64 == 0 {
            check_cancel(cancelled)?;
        }
        if line.len() > MAX_DIAGNOSTIC_BYTES {
            return Err("GLB diagnostic exceeds 4096 bytes".into());
        }
        let mut encoded = crate::cpu_scene::reserve(line.len())?;
        encoded.extend_from_slice(line.as_bytes());
        diagnostics.push(String::from_utf8(encoded).map_err(|e| e.to_string())?);
    }
    Ok(diagnostics)
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}
fn check_cache_budget(cache: &Path) -> Result<(), String> {
    let mut bytes = 0u64;
    for entry in fs::read_dir(cache).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        bytes = bytes.saturating_add(entry.metadata().map_err(|e| e.to_string())?.len());
        if bytes > MAX_CACHE_BYTES - 3 * MAX_BYTES {
            return Err(format!(
                "Derived asset cache approaches 2 GiB; remove unneeded generated files in {}",
                cache.display()
            ));
        }
    }
    Ok(())
}
struct TemporaryFiles(Vec<PathBuf>);
impl Drop for TemporaryFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}
struct ProcessGuard(Option<Child>);
impl ProcessGuard {
    fn stop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(bytes: &[u8]) -> (PathBuf, TemporaryFiles) {
        let path = std::env::temp_dir().join(format!(
            "cell-frozen-read-{}-{}.bin",
            std::process::id(),
            REQUEST_ID.fetch_add(1, Ordering::Relaxed)
        ));
        write_new(&path, bytes).unwrap();
        let cleanup = TemporaryFiles(vec![path.clone()]);
        (path, cleanup)
    }
    #[test]
    fn bounded_read_uses_declared_capacity_and_rejects_growth_before_extend() {
        let (path, _cleanup) = file(&[1u8; 17]);
        let bytes = read_bounded(&path, 1024, &|| false).unwrap();
        assert_eq!(bytes.len(), 17);
        assert_eq!(bytes.capacity(), 17);
        let checks = AtomicU64::new(0);
        let error = read_bounded(&path, 1024, &|| {
            if checks.fetch_add(1, Ordering::Relaxed) == 1 {
                OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .unwrap()
                    .write_all(&[2u8; 32])
                    .unwrap();
            }
            false
        })
        .unwrap_err();
        assert!(error.contains("grew while freezing"), "{error}");
    }
    #[test]
    fn diagnostic_lists_and_each_string_have_bounded_exact_append_capacity() {
        let (path, _cleanup) = file("第一条\nsecond\n".as_bytes());
        let mut lines = read_diagnostics(&path, &|| false).unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.capacity(), 3);
        for line in &lines {
            assert_eq!(line.capacity(), line.len());
        }
        lines.push("summary".into());
        assert_eq!(lines.capacity(), 3);
        let (many, _cleanup_many) = file(&vec![b'\n'; MAX_DIAGNOSTICS + 1]);
        assert!(
            read_diagnostics(&many, &|| false)
                .unwrap_err()
                .contains("4096 entries")
        );
        let (long, _cleanup_long) = file(&vec![b'x'; MAX_DIAGNOSTIC_BYTES + 1]);
        assert!(
            read_diagnostics(&long, &|| false)
                .unwrap_err()
                .contains("4096 bytes")
        );
        assert!(read_diagnostics(&path, &|| true).is_err());
    }
    #[test]
    fn cache_location_default_and_explicit_absolute_path_leave_profile_unchanged() {
        let base = Path::new("/Volumes/App/codex/cache-location-fixture");
        assert_eq!(
            asset_cache_directory(base, None).unwrap(),
            base.join("target/asset-cache")
        );
        let selected = Path::new("/Volumes/App/codex/dedicated-cold-cache");
        assert_eq!(
            asset_cache_directory(base, Some(selected.as_os_str())).unwrap(),
            selected
        );
    }
    #[test]
    fn cache_location_rejects_empty_relative_and_unbounded_paths() {
        let base = Path::new("/Volumes/App/codex/cache-location-fixture");
        for selected in [
            "".to_owned(),
            "relative-cache".to_owned(),
            format!("/{}", "x".repeat(512)),
        ] {
            assert!(asset_cache_directory(base, Some(std::ffi::OsStr::new(&selected))).is_err());
        }
    }
    #[test]
    fn error_tail_preserves_last_scalars_without_converting_the_entire_log() {
        for bytes in [
            vec![255u8; MAX_LOG_BYTES as usize],
            "😀中文xyz".repeat(20_000).into_bytes(),
        ] {
            let full = String::from_utf8_lossy(&bytes);
            let expected = full
                .chars()
                .rev()
                .take(6000)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>();
            let tail = error_tail(&bytes);
            assert_eq!(tail, expected);
            assert_eq!(tail.chars().count(), 6000);
            assert!(tail.len() <= 6000 * 4);
        }
    }
}
