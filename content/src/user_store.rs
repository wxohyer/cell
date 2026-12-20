//! User Content 可写层与原子校验安装器。
//!
//! 职责：
//! - 管理用户可写内容目录（`starter_packs/`、`templates/`、`samples/`、`.staging/`），绝不修改只读 Bundled 根目录；
//! - 所有安装均走「临时暂存 -> 体积预算 + SHA-256 校验 -> 原子重命名发布」流程，失败不留半成品；
//! - 通过 `ContentByteFetcher` 抽象支持远程按需下载与进度回调，同时保持 `cell_content` 零重型网络依赖。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::ContentError;
use crate::manifest::{
    CatalogIndex, ContentAvailability, MANIFEST_SCHEMA_V1, PackManifest, SampleManifest,
    TemplateManifest,
};
use crate::security::{
    MAX_MANIFEST_BYTES, MAX_PACK_BYTES, MAX_PROJECT_BYTES, read_bounded_file, verify_sha256,
};

static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

fn io_err(path: impl Into<PathBuf>, source: std::io::Error) -> ContentError {
    ContentError::Io {
        path: path.into(),
        source,
    }
}

fn next_unique_suffix() -> String {
    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{}-{seq}", std::process::id())
}

fn check_manifest_schema(actual: u32) -> Result<(), ContentError> {
    if actual != MANIFEST_SCHEMA_V1 {
        return Err(ContentError::UnsupportedSchema {
            expected: MANIFEST_SCHEMA_V1,
            actual,
        });
    }
    Ok(())
}

/// 远程按需下载与安装过程中的实时状态。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteInstallStatus {
    NotInstalled,
    Downloading { downloaded_bytes: u64, total_bytes: u64 },
    Verifying,
    Installed { local_path: PathBuf },
    Failed(String),
}

/// 可插拔字节拉取器抽象（桌面端/Web 宿主可接入 HTTP 客户端，测试可接入内存/本地替身）。
pub trait ContentByteFetcher {
    fn fetch(
        &self,
        url: &str,
        max_bytes: u64,
        on_progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Vec<u8>, ContentError>;
}

/// 用户可写内容层管理器。
#[derive(Clone, Debug)]
pub struct UserContentStore {
    root: PathBuf,
}

impl UserContentStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn staging_dir(&self) -> PathBuf {
        self.root.join(".staging")
    }

    /// 清理 `.staging/` 下的残留临时文件或目录，返回清理条目数。
    pub fn cleanup_staging(&self) -> Result<usize, ContentError> {
        let staging = self.staging_dir();
        if !staging.exists() {
            return Ok(0);
        }
        let mut removed = 0usize;
        for entry in std::fs::read_dir(&staging).map_err(|e| io_err(&staging, e))? {
            let entry = entry.map_err(|e| io_err(&staging, e))?;
            let path = entry.path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path).map_err(|e| io_err(&path, e))?;
            } else {
                std::fs::remove_file(&path).map_err(|e| io_err(&path, e))?;
            }
            removed += 1;
        }
        Ok(removed)
    }

    /// 原子安装一个只读内容包（Starter / 扩展包）到 `user_root/starter_packs/<pack_id>/`。
    pub fn install_starter_pack(
        &self,
        manifest: &PackManifest,
        package_bytes: &[u8],
    ) -> Result<PathBuf, ContentError> {
        check_manifest_schema(manifest.schema)?;
        validate_safe_id(&manifest.pack_id)?;
        validate_safe_filename(&manifest.package_file)?;
        verify_payload(
            &manifest.package_file,
            package_bytes,
            manifest.package_bytes,
            &manifest.package_sha256,
            MAX_PACK_BYTES,
        )?;

        let stage = self.create_stage_dir(&manifest.pack_id)?;
        let res = (|| -> Result<PathBuf, ContentError> {
            let pkg_stage = stage.join(&manifest.package_file);
            std::fs::write(&pkg_stage, package_bytes).map_err(|e| io_err(&pkg_stage, e))?;
            let manifest_json = serde_json::to_string_pretty(manifest).map_err(|e| {
                ContentError::ManifestParse {
                    path: stage.join("pack.json"),
                    source: e,
                }
            })?;
            let mf_stage = stage.join("pack.json");
            std::fs::write(&mf_stage, format!("{manifest_json}\n"))
                .map_err(|e| io_err(&mf_stage, e))?;

            let packs_root = self.root.join("starter_packs");
            std::fs::create_dir_all(&packs_root).map_err(|e| io_err(&packs_root, e))?;
            let target = packs_root.join(&manifest.pack_id);
            atomic_replace_dir(&stage, &target)?;
            Ok(target)
        })();

        if res.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        }
        res
    }

    /// 原子安装项目模板归档到 `user_root/templates/<id>/` 并刷新 `templates/index.json`。
    pub fn install_template_archive(
        &self,
        manifest: &TemplateManifest,
        archive_bytes: &[u8],
    ) -> Result<PathBuf, ContentError> {
        check_manifest_schema(manifest.schema)?;
        validate_safe_id(&manifest.id)?;
        let (expected_bytes, expected_sha256) = availability_expectations(&manifest.availability);
        verify_payload(
            "project.cell.zip",
            archive_bytes,
            expected_bytes,
            expected_sha256,
            MAX_PROJECT_BYTES,
        )?;

        let mut local_manifest = manifest.clone();
        local_manifest.availability = ContentAvailability::Bundled {
            project_file: "project.cell.zip".to_owned(),
            sha256: expected_sha256.to_ascii_lowercase(),
            bytes: archive_bytes.len() as u64,
        };
        // 仅安装归档字节时，若未附带本地封面文件则清空悬空的 cover 引用。
        local_manifest.cover = None;

        let stage = self.create_stage_dir(&manifest.id)?;
        let res = (|| -> Result<PathBuf, ContentError> {
            let zip_stage = stage.join("project.cell.zip");
            std::fs::write(&zip_stage, archive_bytes).map_err(|e| io_err(&zip_stage, e))?;
            let manifest_json = serde_json::to_string_pretty(&local_manifest).map_err(|e| {
                ContentError::ManifestParse {
                    path: stage.join("template.json"),
                    source: e,
                }
            })?;
            let mf_stage = stage.join("template.json");
            std::fs::write(&mf_stage, format!("{manifest_json}\n"))
                .map_err(|e| io_err(&mf_stage, e))?;

            let templates_root = self.root.join("templates");
            std::fs::create_dir_all(&templates_root).map_err(|e| io_err(&templates_root, e))?;
            let target = templates_root.join(&manifest.id);
            atomic_replace_dir(&stage, &target)?;

            self.upsert_catalog_index(
                &templates_root.join("index.json"),
                &format!("{}/template.json", manifest.id),
            )?;
            Ok(target)
        })();

        if res.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        }
        res
    }

    /// 原子安装演示工程归档到 `user_root/samples/<id>/` 并刷新 `samples/index.json`。
    pub fn install_sample_archive(
        &self,
        manifest: &SampleManifest,
        archive_bytes: &[u8],
    ) -> Result<PathBuf, ContentError> {
        check_manifest_schema(manifest.schema)?;
        validate_safe_id(&manifest.id)?;
        let (expected_bytes, expected_sha256) = availability_expectations(&manifest.availability);
        verify_payload(
            "project.cell.zip",
            archive_bytes,
            expected_bytes,
            expected_sha256,
            MAX_PROJECT_BYTES,
        )?;

        let mut local_manifest = manifest.clone();
        local_manifest.availability = ContentAvailability::Bundled {
            project_file: "project.cell.zip".to_owned(),
            sha256: expected_sha256.to_ascii_lowercase(),
            bytes: archive_bytes.len() as u64,
        };
        // 仅安装归档字节时，若未附带本地封面文件则清空悬空的 cover 引用。
        local_manifest.cover = None;

        let stage = self.create_stage_dir(&manifest.id)?;
        let res = (|| -> Result<PathBuf, ContentError> {
            let zip_stage = stage.join("project.cell.zip");
            std::fs::write(&zip_stage, archive_bytes).map_err(|e| io_err(&zip_stage, e))?;
            let manifest_json = serde_json::to_string_pretty(&local_manifest).map_err(|e| {
                ContentError::ManifestParse {
                    path: stage.join("sample.json"),
                    source: e,
                }
            })?;
            let mf_stage = stage.join("sample.json");
            std::fs::write(&mf_stage, format!("{manifest_json}\n"))
                .map_err(|e| io_err(&mf_stage, e))?;

            let samples_root = self.root.join("samples");
            std::fs::create_dir_all(&samples_root).map_err(|e| io_err(&samples_root, e))?;
            let target = samples_root.join(&manifest.id);
            atomic_replace_dir(&stage, &target)?;

            self.upsert_catalog_index(
                &samples_root.join("index.json"),
                &format!("{}/sample.json", manifest.id),
            )?;
            Ok(target)
        })();

        if res.is_err() {
            let _ = std::fs::remove_dir_all(&stage);
        }
        res
    }

    /// 使用可插拔下载器按需拉取远程演示工程，完成 SHA-256 校验与原子安装。
    pub fn install_remote_sample_with_fetcher(
        &self,
        manifest: &SampleManifest,
        fetcher: &dyn ContentByteFetcher,
        on_status: &mut dyn FnMut(RemoteInstallStatus),
    ) -> Result<PathBuf, ContentError> {
        let archive_bytes = fetch_remote_archive(
            &manifest.availability,
            "sample is not remote",
            fetcher,
            on_status,
        )?;
        on_status(RemoteInstallStatus::Verifying);
        match self.install_sample_archive(manifest, &archive_bytes) {
            Ok(local_path) => {
                on_status(RemoteInstallStatus::Installed {
                    local_path: local_path.clone(),
                });
                Ok(local_path)
            }
            Err(err) => {
                on_status(RemoteInstallStatus::Failed(err.to_string()));
                Err(err)
            }
        }
    }

    /// 使用可插拔下载器按需拉取远程模板，完成 SHA-256 校验与原子安装。
    pub fn install_remote_template_with_fetcher(
        &self,
        manifest: &TemplateManifest,
        fetcher: &dyn ContentByteFetcher,
        on_status: &mut dyn FnMut(RemoteInstallStatus),
    ) -> Result<PathBuf, ContentError> {
        let archive_bytes = fetch_remote_archive(
            &manifest.availability,
            "template is not remote",
            fetcher,
            on_status,
        )?;
        on_status(RemoteInstallStatus::Verifying);
        match self.install_template_archive(manifest, &archive_bytes) {
            Ok(local_path) => {
                on_status(RemoteInstallStatus::Installed {
                    local_path: local_path.clone(),
                });
                Ok(local_path)
            }
            Err(err) => {
                on_status(RemoteInstallStatus::Failed(err.to_string()));
                Err(err)
            }
        }
    }

    /// 卸载用户层已安装的指定内容包。
    pub fn uninstall_starter_pack(&self, pack_id: &str) -> Result<bool, ContentError> {
        validate_safe_id(pack_id)?;
        let target = self.root.join("starter_packs").join(pack_id);
        if !target.exists() {
            return Ok(false);
        }
        std::fs::remove_dir_all(&target).map_err(|e| io_err(&target, e))?;
        Ok(true)
    }

    /// 卸载用户层已安装的指定演示工程并同步更新 `samples/index.json`。
    pub fn uninstall_sample(&self, sample_id: &str) -> Result<bool, ContentError> {
        validate_safe_id(sample_id)?;
        let samples_root = self.root.join("samples");
        let target = samples_root.join(sample_id);
        let existed = target.exists();
        if existed {
            std::fs::remove_dir_all(&target).map_err(|e| io_err(&target, e))?;
        }
        let rel = format!("{sample_id}/sample.json");
        self.remove_from_catalog_index(&samples_root.join("index.json"), &rel)?;
        Ok(existed)
    }

    /// 卸载用户层已安装的指定模板并同步更新 `templates/index.json`。
    pub fn uninstall_template(&self, template_id: &str) -> Result<bool, ContentError> {
        validate_safe_id(template_id)?;
        let templates_root = self.root.join("templates");
        let target = templates_root.join(template_id);
        let existed = target.exists();
        if existed {
            std::fs::remove_dir_all(&target).map_err(|e| io_err(&target, e))?;
        }
        let rel = format!("{template_id}/template.json");
        self.remove_from_catalog_index(&templates_root.join("index.json"), &rel)?;
        Ok(existed)
    }

    fn create_stage_dir(&self, prefix: &str) -> Result<PathBuf, ContentError> {
        let staging = self.staging_dir();
        std::fs::create_dir_all(&staging).map_err(|e| io_err(&staging, e))?;
        let dir = staging.join(format!("{prefix}-{}", next_unique_suffix()));
        std::fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
        Ok(dir)
    }

    fn upsert_catalog_index(&self, index_path: &Path, entry: &str) -> Result<(), ContentError> {
        let mut index = read_or_empty_index(index_path)?;
        if !index.items.iter().any(|item| item == entry) {
            index.items.push(entry.to_owned());
            index.items.sort();
        }
        write_index_atomic(index_path, &index)
    }

    fn remove_from_catalog_index(&self, index_path: &Path, entry: &str) -> Result<(), ContentError> {
        if !index_path.is_file() {
            return Ok(());
        }
        let mut index = read_or_empty_index(index_path)?;
        index.items.retain(|item| item != entry);
        write_index_atomic(index_path, &index)
    }
}

fn fetch_remote_archive(
    availability: &ContentAvailability,
    not_remote_msg: &str,
    fetcher: &dyn ContentByteFetcher,
    on_status: &mut dyn FnMut(RemoteInstallStatus),
) -> Result<Vec<u8>, ContentError> {
    let ContentAvailability::Remote {
        download_url,
        bytes,
        ..
    } = availability
    else {
        return Err(ContentError::InvalidRelativePath(not_remote_msg.to_owned()));
    };
    let total = *bytes;
    on_status(RemoteInstallStatus::Downloading {
        downloaded_bytes: 0,
        total_bytes: total,
    });
    match fetcher.fetch(download_url, MAX_PROJECT_BYTES, &mut |done, tot| {
        on_status(RemoteInstallStatus::Downloading {
            downloaded_bytes: done,
            total_bytes: tot.max(total),
        });
    }) {
        Ok(data) => Ok(data),
        Err(err) => {
            on_status(RemoteInstallStatus::Failed(err.to_string()));
            Err(err)
        }
    }
}

fn availability_expectations(avail: &ContentAvailability) -> (u64, &str) {
    match avail {
        ContentAvailability::Bundled { sha256, bytes, .. } => (*bytes, sha256.as_str()),
        ContentAvailability::Remote { sha256, bytes, .. } => (*bytes, sha256.as_str()),
    }
}

fn verify_payload(
    label: &str,
    bytes: &[u8],
    expected_bytes: u64,
    expected_sha256: &str,
    max_bytes: u64,
) -> Result<(), ContentError> {
    let actual_len = bytes.len() as u64;
    if actual_len > max_bytes {
        return Err(ContentError::FileTooLarge {
            path: PathBuf::from(label),
            actual: actual_len,
            limit: max_bytes,
        });
    }
    if expected_bytes > 0 && actual_len != expected_bytes {
        return Err(ContentError::Sha256Mismatch {
            path: PathBuf::from(label),
            expected: format!("bytes={expected_bytes}"),
            actual: format!("bytes={actual_len}"),
        });
    }
    verify_sha256(Path::new(label), bytes, expected_sha256)
}

fn validate_safe_id(id: &str) -> Result<(), ContentError> {
    if id.is_empty()
        || id.len() > 128
        || id.starts_with('.')
        || id.contains("..")
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(ContentError::InvalidRelativePath(id.to_owned()));
    }
    Ok(())
}

fn validate_safe_filename(name: &str) -> Result<(), ContentError> {
    if name.is_empty()
        || name.starts_with('.')
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.chars().any(|c| c.is_control() || c == '\0')
    {
        return Err(ContentError::InvalidRelativePath(name.to_owned()));
    }
    Ok(())
}

fn sibling_with_suffix(target: &Path, suffix: &str) -> Result<PathBuf, ContentError> {
    let name = target
        .file_name()
        .ok_or_else(|| ContentError::InvalidRelativePath(target.display().to_string()))?;
    let mut os = OsString::from(name);
    os.push(suffix);
    Ok(target.with_file_name(os))
}

fn atomic_replace_dir(stage: &Path, target: &Path) -> Result<(), ContentError> {
    if target.exists() {
        let backup = sibling_with_suffix(target, &format!(".old-{}", next_unique_suffix()))?;
        if backup.exists() {
            let _ = std::fs::remove_dir_all(&backup);
        }
        std::fs::rename(target, &backup).map_err(|e| io_err(target, e))?;
        match std::fs::rename(stage, target) {
            Ok(()) => {
                let _ = std::fs::remove_dir_all(&backup);
                Ok(())
            }
            Err(err) => {
                let _ = std::fs::rename(&backup, target);
                Err(io_err(target, err))
            }
        }
    } else {
        std::fs::rename(stage, target).map_err(|e| io_err(target, e))?;
        Ok(())
    }
}

fn read_or_empty_index(index_path: &Path) -> Result<CatalogIndex, ContentError> {
    if !index_path.is_file() {
        return Ok(CatalogIndex {
            schema: MANIFEST_SCHEMA_V1,
            items: Vec::new(),
        });
    }
    let bytes = read_bounded_file(index_path, MAX_MANIFEST_BYTES)?;
    let index: CatalogIndex =
        serde_json::from_slice(&bytes).map_err(|e| ContentError::ManifestParse {
            path: index_path.to_path_buf(),
            source: e,
        })?;
    Ok(index)
}

fn write_index_atomic(index_path: &Path, index: &CatalogIndex) -> Result<(), ContentError> {
    if let Some(parent) = index_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let json = serde_json::to_string_pretty(index).map_err(|e| ContentError::ManifestParse {
        path: index_path.to_path_buf(),
        source: e,
    })?;
    let tmp = sibling_with_suffix(index_path, &format!(".tmp-{}", next_unique_suffix()))?;
    std::fs::write(&tmp, format!("{json}\n")).map_err(|e| io_err(&tmp, e))?;
    if let Err(err) = std::fs::rename(&tmp, index_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err(index_path, err));
    }
    Ok(())
}
