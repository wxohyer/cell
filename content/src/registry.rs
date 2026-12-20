use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::de::DeserializeOwned;

use crate::error::ContentError;
use crate::locator::{ContentLayer, ContentRootLocator, ResolvedContentRoots};
use crate::manifest::{
    CatalogIndex, EnvironmentEntry, EnvironmentManifest, FontEntry, FontManifest,
    MANIFEST_SCHEMA_V1, PackManifest, RootManifest, SampleManifest, TemplateManifest,
};
use crate::security::{
    MAX_ENVIRONMENT_BYTES, MAX_MANIFEST_BYTES, read_bounded_file, read_verified_file,
    resolve_confined_path,
};

/// 已加载的字体清单及其物理根目录。
#[derive(Clone, Debug)]
pub struct LoadedFontManifest {
    pub fonts_dir: PathBuf,
    pub manifest: FontManifest,
}

impl LoadedFontManifest {
    /// 解析清单中单个字体条目的受限绝对路径（不读取字节）。
    pub fn resolve_font_path(&self, entry: &FontEntry) -> Result<PathBuf, ContentError> {
        resolve_confined_path(&self.fonts_dir, &entry.path)
    }
}

/// 已加载的环境贴图清单及其物理根目录。
#[derive(Clone, Debug)]
pub struct LoadedEnvironmentManifest {
    pub environments_dir: PathBuf,
    pub manifest: EnvironmentManifest,
}

impl LoadedEnvironmentManifest {
    pub fn find_by_preset_index(&self, preset_index: usize) -> Option<&EnvironmentEntry> {
        self.manifest
            .environments
            .iter()
            .find(|entry| entry.preset_index == preset_index)
    }

    pub fn read_hdr_bytes(&self, entry: &EnvironmentEntry) -> Result<Vec<u8>, ContentError> {
        read_verified_file(
            &self.environments_dir,
            &entry.hdr_path,
            MAX_ENVIRONMENT_BYTES,
            Some(&entry.sha256),
        )
    }
}

/// 已加载的只读内容包元数据（不解压 `.cellpack`）。
#[derive(Clone, Debug)]
pub struct LoadedPack {
    pub layer: ContentLayer,
    pub pack_dir: PathBuf,
    pub manifest: PackManifest,
}

/// 已加载的项目模板元数据。
#[derive(Clone, Debug)]
pub struct LoadedTemplate {
    pub layer: ContentLayer,
    pub template_dir: PathBuf,
    pub manifest: TemplateManifest,
}

/// 已加载的演示工程元数据。
#[derive(Clone, Debug)]
pub struct LoadedSample {
    pub layer: ContentLayer,
    pub sample_dir: PathBuf,
    pub manifest: SampleManifest,
}

/// 统一外部内容注册中心：负责读取 Bundled 与 User 两层清单并提供按需校验读取。
#[derive(Clone, Debug)]
pub struct ContentRegistry {
    roots: ResolvedContentRoots,
}

impl ContentRegistry {
    /// 返回进程级共享注册中心（按标准目录定位器发现）。
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<ContentRegistry> = OnceLock::new();
        GLOBAL.get_or_init(Self::discover)
    }

    /// 执行一次目录发现并构造注册中心。
    pub fn discover() -> Self {
        Self {
            roots: ContentRootLocator::discover(),
        }
    }

    /// 使用显式指定的目录构造注册中心（便于测试与定制宿主）。
    pub fn with_roots(bundled: Option<PathBuf>, user: Option<PathBuf>) -> Self {
        Self {
            roots: ResolvedContentRoots { bundled, user },
        }
    }

    pub fn roots(&self) -> &ResolvedContentRoots {
        &self.roots
    }

    pub fn bundled_root(&self) -> Result<&Path, ContentError> {
        self.roots
            .bundled
            .as_deref()
            .ok_or(ContentError::RootNotFound)
    }

    pub fn load_root_manifest(&self) -> Result<RootManifest, ContentError> {
        let root = self.bundled_root()?;
        let manifest: RootManifest = read_json_manifest(root, "manifest.json")?;
        check_schema(manifest.schema)?;
        Ok(manifest)
    }

    /// 加载外部兜底字体清单（仅解析元数据，不读取任何 TTF/OTF 字节）。
    pub fn load_font_manifest(&self) -> Result<LoadedFontManifest, ContentError> {
        let root = self.bundled_root()?;
        let root_manifest = self.load_root_manifest()?;
        let manifest_path = resolve_confined_path(root, &root_manifest.runtime_fonts)?;
        let fonts_dir = manifest_path
            .parent()
            .ok_or_else(|| ContentError::InvalidRelativePath(root_manifest.runtime_fonts.clone()))?
            .to_path_buf();
        let manifest: FontManifest = read_json_manifest_path(&manifest_path)?;
        check_schema(manifest.schema)?;
        Ok(LoadedFontManifest {
            fonts_dir,
            manifest,
        })
    }

    /// 加载运行时 HDRI 环境贴图清单。
    pub fn load_environment_manifest(&self) -> Result<LoadedEnvironmentManifest, ContentError> {
        let root = self.bundled_root()?;
        let root_manifest = self.load_root_manifest()?;
        let manifest_path = resolve_confined_path(root, &root_manifest.runtime_environments)?;
        let environments_dir = manifest_path
            .parent()
            .ok_or_else(|| {
                ContentError::InvalidRelativePath(root_manifest.runtime_environments.clone())
            })?
            .to_path_buf();
        let manifest: EnvironmentManifest = read_json_manifest_path(&manifest_path)?;
        check_schema(manifest.schema)?;
        Ok(LoadedEnvironmentManifest {
            environments_dir,
            manifest,
        })
    }

    /// 按预设编号读取并校验对应 HDRI 环境贴图字节。
    pub fn read_environment_hdr(&self, preset_index: usize) -> Result<Vec<u8>, ContentError> {
        let loaded = self.load_environment_manifest()?;
        let entry = loaded
            .find_by_preset_index(preset_index)
            .ok_or_else(|| ContentError::NotFound(format!("environment preset {preset_index}")))?;
        loaded.read_hdr_bytes(entry)
    }

    /// 加载引擎内置内容包索引（若尚未部署则返回 `Ok(None)`，路径越界或清单损坏则返回错误）。
    pub fn load_engine_pack(&self) -> Result<Option<LoadedPack>, ContentError> {
        let root = self.bundled_root()?;
        let root_manifest = self.load_root_manifest()?;
        let Some(rel) = root_manifest.engine_content.as_deref() else {
            return Ok(None);
        };
        let manifest_path = match resolve_confined_path(root, rel) {
            Ok(path) => path,
            Err(err) if is_not_found(&err) => return Ok(None),
            Err(err) => return Err(err),
        };
        let pack_dir = manifest_path
            .parent()
            .ok_or_else(|| ContentError::InvalidRelativePath(rel.to_owned()))?
            .to_path_buf();
        let manifest: PackManifest = read_json_manifest_path(&manifest_path)?;
        check_schema(manifest.schema)?;
        Ok(Some(LoadedPack {
            layer: ContentLayer::Bundled,
            pack_dir,
            manifest,
        }))
    }

    /// 扫描 Bundled 与 User 两层的所有 Starter / 扩展内容包索引。
    ///
    /// 单个损坏包仅记录警告并跳过，不会连累其余健康包加载。
    pub fn load_starter_packs(&self) -> Result<Vec<LoadedPack>, ContentError> {
        let mut packs = Vec::new();
        if let Ok(root) = self.bundled_root() {
            match self.load_root_manifest() {
                Ok(root_manifest) => {
                    if let Some(rel) = root_manifest.starter_packs_dir.as_deref() {
                        match resolve_confined_path(root, rel) {
                            Ok(dir) => scan_packs_dir(&dir, ContentLayer::Bundled, &mut packs)?,
                            Err(err) if is_not_found(&err) => {}
                            Err(err) => return Err(err),
                        }
                    }
                }
                Err(err) if is_not_found(&err) => {}
                Err(err) => {
                    log::warn!("failed to load bundled root manifest for starter packs: {err}");
                }
            }
        }
        if let Some(user_root) = self.roots.user.as_deref() {
            let user_packs_dir = user_root.join("starter_packs");
            if user_packs_dir.is_dir() {
                let mut user_packs = Vec::new();
                scan_packs_dir(&user_packs_dir, ContentLayer::User, &mut user_packs)?;
                for up in user_packs {
                    packs.retain(|existing| existing.manifest.pack_id != up.manifest.pack_id);
                    packs.push(up);
                }
            }
        }
        Ok(packs)
    }

    /// 加载 Bundled 与 User 两层的全部项目模板清单。
    ///
    /// 单个损坏条目仅记录警告并跳过，不会连累其余健康模板加载。
    pub fn load_templates(&self) -> Result<Vec<LoadedTemplate>, ContentError> {
        let mut templates = Vec::new();
        if let Ok(root) = self.bundled_root() {
            match self.load_root_manifest() {
                Ok(root_manifest) => {
                    if let Some(rel) = root_manifest.templates_index.as_deref() {
                        match resolve_confined_path(root, rel) {
                            Ok(index_path) => load_templates_from_index(
                                &index_path,
                                ContentLayer::Bundled,
                                &mut templates,
                            )?,
                            Err(err) if is_not_found(&err) => {}
                            Err(err) => return Err(err),
                        }
                    }
                }
                Err(err) if is_not_found(&err) => {}
                Err(err) => {
                    log::warn!("failed to load bundled root manifest for templates: {err}");
                }
            }
        }
        if let Some(user_root) = self.roots.user.as_deref() {
            let user_index = user_root.join("templates/index.json");
            if user_index.is_file() {
                let mut user_templates = Vec::new();
                if let Err(err) =
                    load_templates_from_index(&user_index, ContentLayer::User, &mut user_templates)
                {
                    log::warn!("failed to load user templates index {}: {err}", user_index.display());
                } else {
                    for ut in user_templates {
                        templates.retain(|existing| existing.manifest.id != ut.manifest.id);
                        templates.push(ut);
                    }
                }
            }
        }
        Ok(templates)
    }

    /// 加载 Bundled 与 User 两层的全部演示工程清单。
    ///
    /// 单个损坏条目仅记录警告并跳过，不会连累其余健康演示工程加载。
    pub fn load_samples(&self) -> Result<Vec<LoadedSample>, ContentError> {
        let mut samples = Vec::new();
        if let Ok(root) = self.bundled_root() {
            match self.load_root_manifest() {
                Ok(root_manifest) => {
                    if let Some(rel) = root_manifest.samples_index.as_deref() {
                        match resolve_confined_path(root, rel) {
                            Ok(index_path) => load_samples_from_index(
                                &index_path,
                                ContentLayer::Bundled,
                                &mut samples,
                            )?,
                            Err(err) if is_not_found(&err) => {}
                            Err(err) => return Err(err),
                        }
                    }
                }
                Err(err) if is_not_found(&err) => {}
                Err(err) => {
                    log::warn!("failed to load bundled root manifest for samples: {err}");
                }
            }
        }
        if let Some(user_root) = self.roots.user.as_deref() {
            let user_index = user_root.join("samples/index.json");
            if user_index.is_file() {
                let mut user_samples = Vec::new();
                if let Err(err) =
                    load_samples_from_index(&user_index, ContentLayer::User, &mut user_samples)
                {
                    log::warn!("failed to load user samples index {}: {err}", user_index.display());
                } else {
                    for us in user_samples {
                        samples.retain(|existing| existing.manifest.id != us.manifest.id);
                        samples.push(us);
                    }
                }
            }
        }
        Ok(samples)
    }
}

fn is_not_found(err: &ContentError) -> bool {
    matches!(err, ContentError::Io { source, .. } if source.kind() == ErrorKind::NotFound)
}

fn check_schema(actual: u32) -> Result<(), ContentError> {
    if actual != MANIFEST_SCHEMA_V1 {
        return Err(ContentError::UnsupportedSchema {
            expected: MANIFEST_SCHEMA_V1,
            actual,
        });
    }
    Ok(())
}

fn read_json_manifest<T: DeserializeOwned>(root: &Path, relative: &str) -> Result<T, ContentError> {
    let path = resolve_confined_path(root, relative)?;
    read_json_manifest_path(&path)
}

fn read_json_manifest_path<T: DeserializeOwned>(path: &Path) -> Result<T, ContentError> {
    let bytes = read_bounded_file(path, MAX_MANIFEST_BYTES)?;
    serde_json::from_slice(&bytes).map_err(|source| ContentError::ManifestParse {
        path: path.to_path_buf(),
        source,
    })
}

fn scan_packs_dir(
    dir: &Path,
    layer: ContentLayer,
    out: &mut Vec<LoadedPack>,
) -> Result<(), ContentError> {
    let mut entries = std::fs::read_dir(dir)
        .map_err(|source| ContentError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    entries.sort();
    for pack_dir in entries {
        let pack_json = pack_dir.join("pack.json");
        if !pack_json.is_file() {
            continue;
        }
        let manifest: PackManifest = match read_json_manifest_path(&pack_json) {
            Ok(m) => m,
            Err(err) => {
                log::warn!("skipping invalid pack manifest {}: {err}", pack_json.display());
                continue;
            }
        };
        if let Err(err) = check_schema(manifest.schema) {
            log::warn!("skipping unsupported pack schema {}: {err}", pack_json.display());
            continue;
        }
        out.push(LoadedPack {
            layer,
            pack_dir,
            manifest,
        });
    }
    Ok(())
}

fn load_templates_from_index(
    index_path: &Path,
    layer: ContentLayer,
    out: &mut Vec<LoadedTemplate>,
) -> Result<(), ContentError> {
    let index: CatalogIndex = read_json_manifest_path(index_path)?;
    check_schema(index.schema)?;
    let base_dir = index_path
        .parent()
        .ok_or_else(|| ContentError::InvalidRelativePath(index_path.display().to_string()))?;
    for item_rel in index.items {
        let manifest_path = match resolve_confined_path(base_dir, &item_rel) {
            Ok(p) => p,
            Err(err) => {
                log::warn!("skipping invalid template entry '{item_rel}': {err}");
                continue;
            }
        };
        let Some(template_dir) = manifest_path.parent().map(Path::to_path_buf) else {
            continue;
        };
        let manifest: TemplateManifest = match read_json_manifest_path(&manifest_path) {
            Ok(m) => m,
            Err(err) => {
                log::warn!(
                    "skipping corrupted template manifest {}: {err}",
                    manifest_path.display()
                );
                continue;
            }
        };
        if let Err(err) = check_schema(manifest.schema) {
            log::warn!(
                "skipping unsupported template schema {}: {err}",
                manifest_path.display()
            );
            continue;
        }
        out.push(LoadedTemplate {
            layer,
            template_dir,
            manifest,
        });
    }
    Ok(())
}

fn load_samples_from_index(
    index_path: &Path,
    layer: ContentLayer,
    out: &mut Vec<LoadedSample>,
) -> Result<(), ContentError> {
    let index: CatalogIndex = read_json_manifest_path(index_path)?;
    check_schema(index.schema)?;
    let base_dir = index_path
        .parent()
        .ok_or_else(|| ContentError::InvalidRelativePath(index_path.display().to_string()))?;
    for item_rel in index.items {
        let manifest_path = match resolve_confined_path(base_dir, &item_rel) {
            Ok(p) => p,
            Err(err) => {
                log::warn!("skipping invalid sample entry '{item_rel}': {err}");
                continue;
            }
        };
        let Some(sample_dir) = manifest_path.parent().map(Path::to_path_buf) else {
            continue;
        };
        let manifest: SampleManifest = match read_json_manifest_path(&manifest_path) {
            Ok(m) => m,
            Err(err) => {
                log::warn!(
                    "skipping corrupted sample manifest {}: {err}",
                    manifest_path.display()
                );
                continue;
            }
        };
        if let Err(err) = check_schema(manifest.schema) {
            log::warn!(
                "skipping unsupported sample schema {}: {err}",
                manifest_path.display()
            );
            continue;
        }
        out.push(LoadedSample {
            layer,
            sample_dir,
            manifest,
        });
    }
    Ok(())
}
