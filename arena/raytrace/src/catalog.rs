//! Native, read-only asset discovery. Metadata preflight is not a full import guarantee.
//! No texture payloads are decoded and no source files are changed by catalog scanning.
use crate::input::TraceResult;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

fn check_cancel(cancel: &AtomicBool) -> TraceResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err("资源发现已取消".into())
    } else {
        Ok(())
    }
}

pub const DEFAULT_ASSET_ROOT: &str = "/Volumes/App/Github/3d-demo-data";
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 100_000;

#[derive(Clone, Debug)]
pub struct AssetEntry {
    /// Portable, unique catalog-relative path; never a displayed name used as identity.
    pub key: String,
    pub label: String,
    pub path: PathBuf,
    pub byte_len: u64,
}
#[derive(Clone, Debug)]
pub struct UnavailableAsset {
    pub asset: AssetEntry,
    pub reason: String,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct CatalogCounts {
    pub glb: usize,
    pub gltf: usize,
    pub hdr: usize,
    pub exr: usize,
}
#[derive(Clone, Debug)]
pub struct AssetCatalog {
    pub root: PathBuf,
    /// GLB files passing bounded metadata preflight. Full validation still runs on selection.
    pub models: Vec<AssetEntry>,
    pub environments: Vec<AssetEntry>,
    pub unavailable_models: Vec<UnavailableAsset>,
    pub counts: CatalogCounts,
    pub diagnostics: Vec<String>,
}
pub fn default_root() -> PathBuf {
    std::env::var_os("RAYTRACE_ASSETS_OVERRIDE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_ASSET_ROOT))
}
impl AssetCatalog {
    /// A fetched, optional Host cache. Only exact manifest bytes enter this list.
    /// Missing files are skipped; source directories are never populated or changed.
    pub fn append_downloaded_environments(&mut self, directory: &Path) -> TraceResult<()> {
        self.append_downloaded_environments_with_cancel(directory, &AtomicBool::new(false))
    }
    pub fn append_downloaded_environments_with_cancel(
        &mut self,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> TraceResult<()> {
        check_cancel(cancel)?;
        let manifest: Value =
            serde_json::from_str(include_str!("../assets/environment-manifest.json"))
                .map_err(|e| e.to_string())?;
        let files = manifest["files"]
            .as_array()
            .ok_or("environment manifest files missing")?;
        if files.len() > 32 {
            return Err("downloaded environment manifest budget exceeded".into());
        }
        for record in files {
            check_cancel(cancel)?;
            let file = record["file"]
                .as_str()
                .ok_or("environment filename missing")?;
            if file.is_empty() || file.contains(['/', '\\']) || file == "." || file == ".." {
                return Err("invalid downloaded environment filename".into());
            }
            let path = directory.join(file);
            if !path.is_file() {
                continue;
            }
            let bytes = read_limited_with_cancel(&path, MAX_SOURCE_BYTES, cancel)?;
            if Some(bytes.len() as u64) != record["bytes"].as_u64()
                || Some(db::BlobId::for_bytes(&bytes).hex().as_str()) != record["sha256"].as_str()
            {
                self.diagnostics
                    .push(format!("{}：下载缓存摘要不匹配，未加入环境列表", file));
                continue;
            }
            let format = record["format"]
                .as_str()
                .ok_or("environment format missing")?;
            match format {
                "exr" => {
                    crate::environment_decode::preflight_exr(&bytes)?;
                    self.counts.exr += 1;
                }
                "hdr" => {
                    preflight_hdr(&path, bytes.len() as u64)?;
                    self.counts.hdr += 1;
                }
                _ => return Err("unsupported downloaded environment format".into()),
            }
            let key = format!("official/polyhaven/{file}");
            if self.environments.iter().any(|e| e.key == key) {
                continue;
            }
            self.environments.push(AssetEntry {
                key,
                label: format!("Poly Haven · Studio Small 09 · {}", format.to_uppercase()),
                path,
                byte_len: bytes.len() as u64,
            });
        }
        self.environments.sort_by(|a, b| a.key.cmp(&b.key));
        check_cancel(cancel)?;
        Ok(())
    }
    pub fn scan(root: impl AsRef<Path>) -> TraceResult<Self> {
        Self::scan_with_cancel(root, &AtomicBool::new(false))
    }
    pub fn scan_with_cancel(root: impl AsRef<Path>, cancel: &AtomicBool) -> TraceResult<Self> {
        check_cancel(cancel)?;
        let root = fs::canonicalize(root.as_ref()).map_err(|e| format!("资源目录不可读：{e}"))?;
        check_cancel(cancel)?;
        if !root.is_dir() {
            return Err("资源路径不是目录".into());
        }
        let mut out = Self {
            root: root.clone(),
            models: vec![],
            environments: vec![],
            unavailable_models: vec![],
            counts: Default::default(),
            diagnostics: vec![],
        };
        let mut pending = vec![(root.clone(), 0usize)];
        let mut seen = 0;
        while let Some((dir, depth)) = pending.pop() {
            check_cancel(cancel)?;
            let entries = fs::read_dir(&dir).map_err(|e| format!("读取资源目录失败：{e}"))?;
            for entry in entries {
                check_cancel(cancel)?;
                let entry = entry.map_err(|e| e.to_string())?;
                seen += 1;
                if seen > MAX_FILES {
                    return Err("资源目录超过十万个条目的扫描预算".into());
                }
                let kind = entry.file_type().map_err(|e| e.to_string())?;
                if kind.is_symlink() {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() {
                    if entry.file_name().to_string_lossy().starts_with('.') {
                        continue;
                    }
                    if depth >= 16 {
                        return Err("资源目录深度超过16层".into());
                    }
                    pending.push((path, depth + 1));
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let extension = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !matches!(extension.as_str(), "glb" | "gltf" | "hdr" | "exr") {
                    continue;
                }
                let byte_len = entry.metadata().map_err(|e| e.to_string())?.len();
                let relative = path.strip_prefix(&root).map_err(|e| e.to_string())?;
                let key = relative.to_string_lossy().replace('\\', "/");
                let label = friendly_label(relative);
                let asset = AssetEntry {
                    key,
                    label,
                    path,
                    byte_len,
                };
                match extension.as_str() {
                    "glb" => {
                        out.counts.glb += 1;
                        match preflight_glb_with_cancel(&asset.path, cancel) {
                            Ok(()) => out.models.push(asset),
                            Err(reason) => out
                                .unavailable_models
                                .push(UnavailableAsset { asset, reason }),
                        }
                    }
                    "gltf" => {
                        out.counts.gltf += 1;
                        out.unavailable_models.push(UnavailableAsset {
                            asset,
                            reason: "当前只读导入器仅接入自包含 GLB；尚未接入外部 glTF 来源包"
                                .into(),
                        });
                    }
                    "hdr" => {
                        out.counts.hdr += 1;
                        match preflight_hdr(&asset.path, byte_len) {
                            Ok(()) => out.environments.push(asset),
                            Err(e) => out.diagnostics.push(format!("{}：{}", asset.label, e)),
                        }
                    }
                    "exr" => {
                        out.counts.exr += 1;
                        match read_limited_with_cancel(&asset.path, MAX_SOURCE_BYTES, cancel)
                            .and_then(|bytes| crate::environment_decode::preflight_exr(&bytes))
                        {
                            Ok(()) => out.environments.push(asset),
                            Err(e) => out.diagnostics.push(format!("{}：{}", asset.label, e)),
                        }
                    }
                    _ => unreachable!(),
                }
                check_cancel(cancel)?;
            }
        }
        check_cancel(cancel)?;
        out.models.sort_by(|a, b| a.key.cmp(&b.key));
        out.environments.sort_by(|a, b| a.key.cmp(&b.key));
        out.unavailable_models
            .sort_by(|a, b| a.asset.key.cmp(&b.asset.key));
        out.diagnostics.push(format!("目录包含 {} GLB、{} glTF、{} HDR、{} EXR；当前元数据预检可选 {} 模型、{} 环境。预检不代替完整资源校验。",out.counts.glb,out.counts.gltf,out.counts.hdr,out.counts.exr,out.models.len(),out.environments.len()));
        out.diagnostics.push("选择 GLB 后，Native 预览转换缓存可解压 Draco/meshopt、转换 WebP 并生成缺失切线；纹理最长边512像素，属于预览降采样，源文件不变。".into());
        Ok(out)
    }
}

/// Host workers may use this helper before import; cap is enforced during reading too.
pub fn read_limited(path: &Path, max_bytes: u64) -> TraceResult<Vec<u8>> {
    read_limited_with_cancel(path, max_bytes, &AtomicBool::new(false))
}
fn read_limited_with_cancel(
    path: &Path,
    max_bytes: u64,
    cancel: &AtomicBool,
) -> TraceResult<Vec<u8>> {
    check_cancel(cancel)?;
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let declared = file.metadata().map_err(|e| e.to_string())?.len();
    if declared > max_bytes {
        return Err(format!("文件超过 {} MiB 读取预算", max_bytes / 1024 / 1024));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(declared as usize)
        .map_err(|_| "无法分配文件读取缓冲")?;
    let mut input = (&mut file).take(max_bytes.saturating_add(1));
    let mut chunk = [0u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let count = input.read(&mut chunk).map_err(|e| e.to_string())?;
        check_cancel(cancel)?;
        if count == 0 {
            break;
        }
        bytes
            .try_reserve_exact(count)
            .map_err(|_| "无法增长文件读取缓冲")?;
        bytes.extend_from_slice(&chunk[..count]);
    }
    if bytes.len() as u64 > max_bytes {
        return Err("读取期间文件超过字节预算".into());
    }
    Ok(bytes)
}
/// Reads only a GLB header and bounded JSON chunk. Buffer/texture data remain untouched.
pub fn glb_metadata(path: &Path) -> TraceResult<Value> {
    glb_metadata_with_cancel(path, &AtomicBool::new(false))
}
fn glb_metadata_with_cancel(path: &Path, cancel: &AtomicBool) -> TraceResult<Value> {
    check_cancel(cancel)?;
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if !(20..=MAX_SOURCE_BYTES).contains(&size) {
        return Err("GLB 大小不在 20 B–64 MiB 支持范围".into());
    }
    let mut header = [0; 20];
    file.read_exact(&mut header).map_err(|e| e.to_string())?;
    let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
    if &header[..4] != b"glTF" || word(4) != 2 || word(8) as u64 != size || word(16) != 0x4e4f534a {
        return Err("无效 GLB v2 容器或 JSON 块".into());
    }
    let len = word(12) as usize;
    if len == 0 || len > MAX_JSON_BYTES || len as u64 > size - 20 {
        return Err("GLB JSON 超出4 MiB预算或容器范围".into());
    }
    let mut bytes = vec![0; len];
    for chunk in bytes.chunks_mut(64 * 1024) {
        check_cancel(cancel)?;
        file.read_exact(chunk).map_err(|e| e.to_string())?;
    }
    check_cancel(cancel)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("GLB JSON 解析失败：{e}"))
}
fn preflight_glb_with_cancel(path: &Path, cancel: &AtomicBool) -> TraceResult<()> {
    let j = glb_metadata_with_cancel(path, cancel)?;
    let array = |key: &str| j[key].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let supported = |s: &str| {
        matches!(
            s,
            "KHR_materials_unlit"
                | "KHR_texture_transform"
                | "KHR_lights_punctual"
                | "KHR_draco_mesh_compression"
                | "EXT_meshopt_compression"
                | "EXT_texture_webp"
                | "KHR_mesh_quantization"
        )
    };
    let mut reasons = Vec::new();
    for e in array("extensionsRequired") {
        if let Some(name) = e.as_str() {
            if !supported(name) {
                reasons.push(format!("不支持必需扩展 {name}"));
            }
        }
    }
    for e in array("extensionsUsed") {
        if let Some(name) = e.as_str() {
            if (name.starts_with("KHR_") || name.starts_with("EXT_"))
                && !supported(name)
                && !array("extensionsRequired").iter().any(|r| r == e)
            {
                reasons.push(format!("不能保真转换扩展 {name}"));
            }
        }
    }
    if !array("animations").is_empty() {
        reasons.push("尚不支持动画导入".into());
    }
    if !array("skins").is_empty() {
        reasons.push("尚不支持蒙皮导入".into());
    }
    if array("buffers")
        .iter()
        .chain(array("images").iter())
        .any(|x| {
            x.get("uri")
                .and_then(Value::as_str)
                .is_some_and(|u| !u.starts_with("data:"))
        })
    {
        reasons.push("含外部来源依赖".into());
    }
    for image in array("images") {
        if let Some(mime) = image["mimeType"].as_str() {
            if !matches!(mime, "image/png" | "image/jpeg" | "image/webp") {
                reasons.push(format!("未接入图像格式 {mime}"));
                break;
            }
        }
    }
    let materials = array("materials");
    if materials
        .iter()
        .any(|m| m["extensions"].get("KHR_materials_unlit").is_some())
    {
        reasons.push("含不能自动当作 PBR 的 Unlit 材质".into());
    }
    let accessors = array("accessors");
    let mut triangles = 0u64;
    for mesh in array("meshes") {
        for primitive in mesh["primitives"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if primitive["mode"].as_u64().unwrap_or(4) != 4 {
                reasons.push("含非三角形 primitive".into());
                continue;
            }
            if primitive["targets"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
            {
                reasons.push("含 morph targets".into());
            }
            let index = primitive["indices"]
                .as_u64()
                .or_else(|| primitive["attributes"]["POSITION"].as_u64());
            if let Some(count) = index
                .and_then(|i| accessors.get(i as usize))
                .and_then(|a| a["count"].as_u64())
            {
                triangles = triangles.saturating_add(count / 3);
            }
        }
    }
    if triangles > 200_000 {
        reasons.push(format!("约 {triangles} 三角形，超过20万预算"));
    }
    reasons.sort();
    reasons.dedup();
    if reasons.is_empty() {
        Ok(())
    } else {
        Err(reasons.join("；"))
    }
}
fn preflight_hdr(path: &Path, size: u64) -> TraceResult<()> {
    if size == 0 || size > MAX_SOURCE_BYTES {
        return Err("HDR 超过64 MiB或为空".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut header = Vec::new();
    file.take(8192)
        .read_to_end(&mut header)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&header);
    for line in text.lines() {
        let p: Vec<_> = line.split_whitespace().collect();
        if p.len() == 4 && p[0] == "-Y" && p[2] == "+X" {
            let h = p[1].parse::<u64>().map_err(|_| "无效HDR高度")?;
            let w = p[3].parse::<u64>().map_err(|_| "无效HDR宽度")?;
            return if w > 0 && h > 0 && w.checked_mul(h).is_some_and(|n| n <= 4_194_304) {
                Ok(())
            } else {
                Err("HDR 超过4194304像素预算".into())
            };
        }
    }
    Err("未找到受支持的 Radiance HDR -Y/+X 分辨率头".into())
}

fn friendly_label(relative: &Path) -> String {
    let stem = relative
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    let nasa = relative.components().any(|c| c.as_os_str() == "nasa-m2020");
    if nasa {
        return match stem {
            "Perseverance" => "NASA Perseverance Rover".into(),
            "Ingenuity" => "NASA Ingenuity Helicopter".into(),
            "MER_static" => "NASA Mars Exploration Rover".into(),
            other => format!("NASA {other}"),
        };
    }
    let pretty = |s: &str| s.replace(['_', '-'], " ");
    let parent = relative
        .parent()
        .and_then(Path::file_name)
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if parent.is_empty() || parent == "hdri" {
        pretty(stem)
    } else {
        format!("{} · {}", pretty(parent), pretty(stem))
    }
}
