//! 桌面端 `wgpu::PipelineCache` 磁盘持久化与安全降级。
//!
//! - 以 `(adapter_name, vendor, device, backend, driver, driver_info, schema_version)` 生成唯一缓存键；
//! - 使用带魔数、键哈希与 FNV-1a 校验和的自校验信封包装 `PipelineCache::get_data()`；
//! - 遇到损坏、截断或驱动/适配器不匹配的缓存文件时自动删除并静默回退为空缓存重建；
//! - 在 `wasm32`、WebGPU/GL 或不支持 `Features::PIPELINE_CACHE` 的设备上静默退化为 `None`。

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};

const CACHE_MAGIC: &[u8; 8] = b"CELLPSO1";
const CACHE_SCHEMA_VERSION: u32 = 1;
/// 信封头长度：8B magic + 8B key_hash + 4B payload_len + 8B checksum = 28 字节。
const ENVELOPE_HEADER_LEN: usize = 28;

/// 唯一标识一台桌面 GPU 适配器与驱动版本的缓存键。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineCacheKey {
    pub adapter_name: String,
    pub vendor: u32,
    pub device: u32,
    pub backend: String,
    pub driver: String,
    pub driver_info: String,
}

impl PipelineCacheKey {
    pub fn from_adapter_info(info: &wgpu::AdapterInfo) -> Self {
        Self {
            adapter_name: info.name.clone(),
            vendor: info.vendor,
            device: info.device,
            backend: format!("{:?}", info.backend),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
        }
    }

    /// 稳定的 64 位 FNV-1a 哈希，用于文件名与信封头校验。
    pub fn stable_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x100000001b3);
            }
            h ^= 0xff;
            h = h.wrapping_mul(0x100000001b3);
        };
        feed(&CACHE_SCHEMA_VERSION.to_le_bytes());
        feed(self.adapter_name.as_bytes());
        feed(&self.vendor.to_le_bytes());
        feed(&self.device.to_le_bytes());
        feed(self.backend.as_bytes());
        feed(self.driver.as_bytes());
        feed(self.driver_info.as_bytes());
        h
    }

    pub fn filename(&self) -> String {
        format!("pso_{:016x}.bin", self.stable_hash())
    }
}

fn fnv1a_64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 将原始 PSO 二进制数据封装为自校验信封。
pub fn encode_cache_envelope(key_hash: u64, payload: &[u8]) -> Option<Vec<u8>> {
    let payload_len = u32::try_from(payload.len()).ok()?;
    let checksum = fnv1a_64(payload);
    let mut out = Vec::with_capacity(ENVELOPE_HEADER_LEN + payload.len());
    out.extend_from_slice(CACHE_MAGIC);
    out.extend_from_slice(&key_hash.to_le_bytes());
    out.extend_from_slice(&payload_len.to_le_bytes());
    out.extend_from_slice(&checksum.to_le_bytes());
    out.extend_from_slice(payload);
    Some(out)
}

/// 解析并校验信封；任意字段不匹配或校验和失败均返回 `None`。
pub fn decode_cache_envelope(bytes: &[u8], expected_key_hash: u64) -> Option<Vec<u8>> {
    if bytes.len() < ENVELOPE_HEADER_LEN {
        return None;
    }
    if &bytes[0..8] != CACHE_MAGIC {
        return None;
    }
    let key_hash = u64::from_le_bytes(bytes[8..16].try_into().ok()?);
    if key_hash != expected_key_hash {
        return None;
    }
    let payload_len = u32::from_le_bytes(bytes[16..20].try_into().ok()?) as usize;
    let expected_checksum = u64::from_le_bytes(bytes[20..28].try_into().ok()?);
    let payload = &bytes[ENVELOPE_HEADER_LEN..];
    if payload.len() != payload_len {
        return None;
    }
    if fnv1a_64(payload) != expected_checksum {
        return None;
    }
    Some(payload.to_vec())
}

/// 磁盘缓存加载结果状态，用于诊断和回归测试。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheLoadStatus {
    /// 缓存文件不存在（首次冷启动）。
    Miss,
    /// 命中并校验通过（热启动）。
    Hit,
    /// 文件损坏、截断或适配器/驱动不匹配，已自动删除并安全回退。
    CorruptDiscarded,
}

/// 从指定路径加载并验证缓存；损坏或键不匹配时自动删除文件并返回 `CorruptDiscarded`。
#[cfg(not(target_arch = "wasm32"))]
pub fn load_validated_cache_file(
    path: &Path,
    expected_key_hash: u64,
) -> (Option<Vec<u8>>, CacheLoadStatus) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return (None, CacheLoadStatus::Miss);
        }
        Err(_) => {
            let _ = std::fs::remove_file(path);
            return (None, CacheLoadStatus::CorruptDiscarded);
        }
    };
    match decode_cache_envelope(&bytes, expected_key_hash) {
        Some(payload) => (Some(payload), CacheLoadStatus::Hit),
        None => {
            let _ = std::fs::remove_file(path);
            (None, CacheLoadStatus::CorruptDiscarded)
        }
    }
}

/// 原子持久化信封到磁盘（先写临时文件再 rename，避免半截文件）。
#[cfg(not(target_arch = "wasm32"))]
pub fn save_validated_cache_file(
    path: &Path,
    key_hash: u64,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.is_empty() {
        return Ok(());
    }
    let Some(envelope) = encode_cache_envelope(key_hash, payload) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_name = format!(
        "{}.{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("cache"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    if let Err(err) = std::fs::write(&tmp_path, &envelope) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// 返回桌面端默认管线缓存目录。
#[cfg(not(target_arch = "wasm32"))]
pub fn default_cache_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("cell_eui").join("pipeline_cache");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.trim().is_empty() {
            #[cfg(target_os = "macos")]
            {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Caches")
                    .join("cell_eui")
                    .join("pipeline_cache");
            }
            #[cfg(not(target_os = "macos"))]
            {
                return PathBuf::from(home)
                    .join(".cache")
                    .join("cell_eui")
                    .join("pipeline_cache");
            }
        }
    }
    std::env::temp_dir()
        .join("cell_eui")
        .join("pipeline_cache")
}

/// 管理单个设备的持久化 `wgpu::PipelineCache` 句柄。
#[derive(Debug)]
pub struct PersistentPipelineCache {
    cache: Arc<wgpu::PipelineCache>,
    #[cfg(not(target_arch = "wasm32"))]
    path: PathBuf,
    #[cfg(not(target_arch = "wasm32"))]
    key_hash: u64,
    #[cfg(not(target_arch = "wasm32"))]
    last_saved_checksum: AtomicU64,
    load_status: CacheLoadStatus,
}

impl PersistentPipelineCache {
    /// 若设备支持 `Features::PIPELINE_CACHE` 且非 wasm32，则加载/创建桌面端持久化管线缓存；
    /// 否则静默返回 `None`。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn try_new(
        device: &wgpu::Device,
        adapter_info: &wgpu::AdapterInfo,
        cache_dir: Option<PathBuf>,
    ) -> Option<Self> {
        if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
            return None;
        }
        // WebGPU / GL 后端不支持持久二进制缓存，静默降级。
        if matches!(
            adapter_info.backend,
            wgpu::Backend::BrowserWebGpu | wgpu::Backend::Gl | wgpu::Backend::Noop
        ) {
            return None;
        }
        let key = PipelineCacheKey::from_adapter_info(adapter_info);
        let key_hash = key.stable_hash();
        let dir = cache_dir.unwrap_or_else(default_cache_dir);
        let path = dir.join(key.filename());
        let (initial_data, load_status) = load_validated_cache_file(&path, key_hash);
        let initial_checksum = initial_data.as_deref().map(fnv1a_64).unwrap_or(0);
        // SAFETY: `initial_data` 已通过魔数、适配器/驱动键哈希与校验和验证，且 `fallback: true`
        // 保证即使底层驱动拒绝旧二进制也会安全回退到空缓存重建。
        let cache = unsafe {
            device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                label: Some("render.ui.pipeline_cache"),
                data: initial_data.as_deref(),
                fallback: true,
            })
        };
        Some(Self {
            cache: Arc::new(cache),
            path,
            key_hash,
            last_saved_checksum: AtomicU64::new(initial_checksum),
            load_status,
        })
    }

    #[cfg(target_arch = "wasm32")]
    pub fn try_new(
        _device: &wgpu::Device,
        _adapter_info: &wgpu::AdapterInfo,
        _cache_dir: Option<PathBuf>,
    ) -> Option<Self> {
        None
    }

    pub fn wgpu_cache(&self) -> &wgpu::PipelineCache {
        &self.cache
    }

    pub fn load_status(&self) -> CacheLoadStatus {
        self.load_status
    }

    /// 若缓存内容有更新，原子写回磁盘；Web/无权限时静默忽略错误。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn persist(&self) -> bool {
        let Some(data) = self.cache.get_data() else {
            return false;
        };
        if data.is_empty() {
            return false;
        }
        let checksum = fnv1a_64(&data);
        if self.last_saved_checksum.load(Ordering::Relaxed) == checksum {
            return false;
        }
        if save_validated_cache_file(&self.path, self.key_hash, &data).is_ok() {
            self.last_saved_checksum.store(checksum, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn persist(&self) -> bool {
        false
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn sample_key(driver: &str) -> PipelineCacheKey {
        PipelineCacheKey {
            adapter_name: "Apple M3 Max".into(),
            vendor: 0x106b,
            device: 0,
            backend: "Metal".into(),
            driver: driver.into(),
            driver_info: "macOS 15.2".into(),
        }
    }

    #[test]
    fn key_hash_changes_with_driver_or_backend_and_envelope_round_trips() {
        let k1 = sample_key("metal-3.2");
        let k2 = sample_key("metal-3.3");
        assert_ne!(k1.stable_hash(), k2.stable_hash());
        assert_ne!(k1.filename(), k2.filename());

        let payload = b"compiled-pso-binary-payload-0123456789";
        let env = encode_cache_envelope(k1.stable_hash(), payload).unwrap();
        assert_eq!(
            decode_cache_envelope(&env, k1.stable_hash()).as_deref(),
            Some(&payload[..])
        );
        // Driver mismatch must reject the envelope.
        assert!(decode_cache_envelope(&env, k2.stable_hash()).is_none());
    }

    #[test]
    fn corrupt_and_mismatched_cache_files_are_discarded_and_safely_rebuilt() {
        let dir = std::env::temp_dir().join(format!(
            "cell_pso_cache_test_{}_{}",
            std::process::id(),
            fnv1a_64(b"corrupt_test")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let key = sample_key("vulkan-1.3.290");
        let path = dir.join(key.filename());

        // 1. Cold miss
        let (data, status) = load_validated_cache_file(&path, key.stable_hash());
        assert!(data.is_none());
        assert_eq!(status, CacheLoadStatus::Miss);

        // 2. Corrupt file -> auto-deleted + CorruptDiscarded
        std::fs::write(&path, b"CORRUPTED_GARBAGE_BYTES").unwrap();
        assert!(path.exists());
        let (data, status) = load_validated_cache_file(&path, key.stable_hash());
        assert!(data.is_none());
        assert_eq!(status, CacheLoadStatus::CorruptDiscarded);
        assert!(!path.exists(), "corrupt cache file must be auto-removed");

        // 3. Bit-flipped valid envelope -> auto-deleted + CorruptDiscarded
        let payload = vec![0xABu8; 4096];
        let mut env = encode_cache_envelope(key.stable_hash(), &payload).unwrap();
        let last = env.len() - 1;
        env[last] ^= 0x01;
        std::fs::write(&path, &env).unwrap();
        let (data, status) = load_validated_cache_file(&path, key.stable_hash());
        assert!(data.is_none());
        assert_eq!(status, CacheLoadStatus::CorruptDiscarded);
        assert!(!path.exists(), "checksum-failed cache file must be auto-removed");

        // 4. Safe rebuild & warm hit
        save_validated_cache_file(&path, key.stable_hash(), &payload).unwrap();
        let (loaded, status) = load_validated_cache_file(&path, key.stable_hash());
        assert_eq!(status, CacheLoadStatus::Hit);
        assert_eq!(loaded.as_deref(), Some(&payload[..]));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
