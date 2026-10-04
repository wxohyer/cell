//! Native-only, read-only source preprocessing for derived GLB previews.
//! The canonical importer remains responsible for semantic validation afterwards.
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(120);
const POLICY: &str = "gltf-prep-v1;maxtri=200000;texture-budget=6291456;decoded=134217728";
static REQUEST_ID: AtomicU64 = AtomicU64::new(0);

pub struct PreparedModel {
    pub bytes: Vec<u8>,
    pub diagnostics: Vec<String>,
}

/// Prepares a static self-contained GLB at the 512-pixel preview texture policy.
/// Runs on the CPU loading worker. `cancelled` is checked during reads and while
/// the subprocess is running; cancellation terminates and reaps that process.
pub fn prepare_model(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<PreparedModel, String> {
    prepare_model_with_texture_limit(path, cancelled, 512)
}

/// `max_texture_edge == 0` preserves original resolution, subject to the same
/// aggregate texture budget. A nonzero edge must be in 64..=2048.
pub fn prepare_model_with_texture_limit(
    path: &Path,
    cancelled: &dyn Fn() -> bool,
    max_texture_edge: u32,
) -> Result<PreparedModel, String> {
    check_cancel(cancelled)?;
    if max_texture_edge != 0 && !(64..=2048).contains(&max_texture_edge) {
        return Err("texture edge must be 0 (original), or 64..=2048".into());
    }
    let path = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let source = read_bounded(&path, MAX_BYTES, cancelled)?;
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tool = base.join("tools/gltf-prep");
    let script = tool.join("convert.mjs");
    let lock = tool.join("package-lock.json");
    let package = tool.join("package.json");
    let mut key = Vec::new();
    key.extend_from_slice(POLICY.as_bytes());
    key.extend_from_slice(&max_texture_edge.to_le_bytes());
    key.extend_from_slice(path.as_os_str().as_encoded_bytes());
    key.push(0);
    key.extend_from_slice(db::BlobId::for_bytes(&source).as_bytes());
    for file in [&script, &lock, &package] {
        key.extend_from_slice(
            db::BlobId::for_bytes(&read_bounded(file, MAX_LOG_BYTES, cancelled)?).as_bytes(),
        );
    }
    let cache = base.join("target/asset-cache");
    fs::create_dir_all(&cache).map_err(|e| format!("create asset cache: {e}"))?;
    let key = db::BlobId::for_bytes(&key).hex();
    let cached = cache.join(format!("{key}.glb"));
    let digest = cache.join(format!("{key}.sha256"));
    let diagnostic = cache.join(format!("{key}.diagnostics"));
    if cached.is_file() && digest.is_file() && diagnostic.is_file() {
        let bytes = read_bounded(&cached, MAX_BYTES, cancelled)?;
        let expected = read_bounded(&digest, 128, cancelled)?;
        if db::BlobId::for_bytes(&bytes).hex().as_bytes() == expected {
            let mut diagnostics = read_diagnostics(&diagnostic, cancelled)?;
            diagnostics
                .push("Derived preview cache hit; original source remains unchanged.".into());
            return Ok(PreparedModel { bytes, diagnostics });
        }
    }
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
                let log = read_bounded(&log_path, MAX_LOG_BYTES, &|| false)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_else(|e| e);
                let tail: String = log
                    .chars()
                    .rev()
                    .take(6000)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                return Err(format!(
                    "GLB converter exited {status}; log: {}\n{tail}",
                    log_path.display()
                ));
            }
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let bytes = read_bounded(&output, MAX_BYTES, cancelled)?;
    let mut diagnostics = read_diagnostics(&output_diagnostics, cancelled)?;
    check_cancel(cancelled)?;
    // Publish complete output only. Concurrent jobs use different staging names.
    fs::rename(&output, &cached).map_err(|e| format!("publish derived GLB cache: {e}"))?;
    fs::rename(&output_diagnostics, &diagnostic)
        .map_err(|e| format!("publish GLB diagnostics: {e}"))?;
    fs::write(&digest, db::BlobId::for_bytes(&bytes).hex())
        .map_err(|e| format!("write GLB cache checksum: {e}"))?;
    diagnostics.push(format!(
        "Local preview prepared in {:.2}s; source unchanged; log: {}",
        started.elapsed().as_secs_f64(),
        log_path.display()
    ));
    Ok(PreparedModel { bytes, diagnostics })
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
    let mut result = Vec::with_capacity(metadata.len() as usize);
    let mut chunk = [0u8; 65536];
    loop {
        check_cancel(cancelled)?;
        let count = file
            .read(&mut chunk)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if count == 0 {
            break;
        }
        if result.len() as u64 + count as u64 > limit {
            return Err(format!("{} grew beyond {limit} bytes", path.display()));
        }
        result.extend_from_slice(&chunk[..count]);
    }
    Ok(result)
}
fn read_diagnostics(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Vec<String>, String> {
    let bytes = read_bounded(path, MAX_LOG_BYTES, cancelled)?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    Ok(text.lines().map(str::to_owned).collect())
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
