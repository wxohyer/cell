//! 只读内置资源库浏览器（`/Engine` 与 `/Library/<pack_id>` 虚拟命名空间）与拖入自动物化控制器。
//!
//! 浏览阶段仅解析 `pack.json` 索引与缩略图路径，不解压 `.cellpack` 本体；
//! 仅在用户将库资产拖入或应用到当前项目时，按需校验并提取最小依赖闭包，
//! 自动物化至 `Imported/Library/<pack_id>/...` 并按内容哈希去重。

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cell_content::{
    ContentError, ContentLayer, ContentRegistry, LoadedPack, MAX_PACK_BYTES, PackManifest,
    PackMount, UserContentStore, read_verified_file, resolve_confined_path,
};
use cell_project::{
    MaterializedLibraryAsset, ProjectRevision, ProjectSessionPort, ProjectSessionPortError,
    materialize_library_asset_dedup,
};
use cell_storage::OperationContext;
use db::AssetId;

/// 资源浏览器顶层虚拟命名空间。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LibraryMountRoot {
    /// 当前可写项目（`/Project`）。
    Project,
    /// 只读引擎内置基础资源（`/Engine`）。
    Engine,
    /// 只读入门包或用户扩展包（`/Library/<pack_id>`）。
    Library(String),
}

/// 单个只读库资产的浏览视图项（零拷贝、不解压 `.cellpack`）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryAssetView {
    pub pack_id: String,
    pub mount: PackMount,
    pub layer: ContentLayer,
    pub asset_id: String,
    pub virtual_path: String,
    pub kind: String,
    pub display_name: String,
    pub category: String,
    pub tags: Vec<String>,
    pub thumbnail_path: Option<PathBuf>,
    pub dependency_count: usize,
}

/// 已挂载的只读内容包摘要。
#[derive(Clone, Debug)]
pub struct MountedLibraryPack {
    pub pack_id: String,
    pub mount: PackMount,
    pub layer: ContentLayer,
    pub display_name: String,
    pub version: String,
    pub pack_dir: PathBuf,
    pub package_file: String,
    pub package_sha256: String,
    pub package_bytes: u64,
    pub assets: Vec<LibraryAssetView>,
}

/// 库浏览器操作错误。
#[derive(Debug, thiserror::Error)]
pub enum LibraryBrowserError {
    #[error("内容包读取或校验失败: {0}")]
    Content(#[from] ContentError),
    #[error("项目物化导入失败: {0}")]
    Project(#[from] ProjectSessionPortError),
    #[error("未找到指定的内容包: {0}")]
    PackNotFound(String),
    #[error("无效的资产 ID: {0}")]
    InvalidAssetId(String),
}

/// 只读内容库浏览器状态与控制器。
#[derive(Clone, Debug)]
pub struct ContentLibraryBrowserState {
    pub active_mount: LibraryMountRoot,
    pub selected_category: Option<String>,
    pub search_query: String,
    pub packs: Vec<MountedLibraryPack>,
    pub last_error: Option<String>,
    /// 按 `(pack_id, package_sha256)` 缓存已通过 SHA-256 校验的 `.cellpack` 字节，
    /// 连续从同一内容包拖入多个资产时避免重复读盘与重复整包哈希校验。
    verified_pack_cache: Arc<Mutex<BTreeMap<(String, String), Arc<[u8]>>>>,
}

impl Default for ContentLibraryBrowserState {
    fn default() -> Self {
        Self::from_registry(ContentRegistry::global())
    }
}

impl ContentLibraryBrowserState {
    /// 从 `ContentRegistry` 扫描并挂载 Engine Content 与所有 Starter/User 内容包索引。
    pub fn from_registry(registry: &ContentRegistry) -> Self {
        let mut packs = Vec::new();
        let mut last_error: Option<String> = None;
        match registry.load_engine_pack() {
            Ok(Some(engine)) => packs.push(map_pack(engine)),
            Ok(None) => {}
            Err(err) => {
                log::warn!("ContentLibraryBrowser failed to load engine pack: {err}");
                last_error = Some(err.to_string());
            }
        }
        match registry.load_starter_packs() {
            Ok(starters) => {
                for pack in starters {
                    packs.push(map_pack(pack));
                }
            }
            Err(err) => {
                log::warn!("ContentLibraryBrowser failed to load starter packs: {err}");
                last_error = Some(err.to_string());
            }
        }
        Self {
            active_mount: LibraryMountRoot::Project,
            selected_category: None,
            search_query: String::new(),
            packs,
            last_error,
            verified_pack_cache: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// 重新扫描内容包目录（例如安装或卸载扩展包后调用），并清理已失效缓存。
    pub fn refresh(&mut self, registry: &ContentRegistry) {
        let fresh = Self::from_registry(registry);
        self.packs = fresh.packs;
        self.last_error = fresh.last_error;
        if let Ok(mut cache) = self.verified_pack_cache.lock() {
            let valid_keys: BTreeSet<(String, String)> = self
                .packs
                .iter()
                .map(|p| (p.pack_id.clone(), p.package_sha256.clone()))
                .collect();
            cache.retain(|key, _| valid_keys.contains(key));
        }
    }

    /// 返回当前 `active_mount` 下的资产分类集合（按字母序去重）。
    pub fn categories(&self) -> Vec<String> {
        let set: BTreeSet<String> = self
            .packs
            .iter()
            .filter(|pack| pack_matches_mount(pack, &self.active_mount))
            .flat_map(|p| p.assets.iter().map(|a| a.category.clone()))
            .collect();
        set.into_iter().collect()
    }

    /// 返回全部已挂载只读内容包的全局资产分类集合。
    pub fn all_categories(&self) -> Vec<String> {
        let set: BTreeSet<String> = self
            .packs
            .iter()
            .flat_map(|p| p.assets.iter().map(|a| a.category.clone()))
            .collect();
        set.into_iter().collect()
    }

    /// 返回当前选中挂载域 + 分类 + 搜索词过滤后的只读资产列表。
    pub fn visible_assets(&self) -> Vec<&LibraryAssetView> {
        let query = self.search_query.trim().to_ascii_lowercase();
        self.packs
            .iter()
            .filter(|pack| pack_matches_mount(pack, &self.active_mount))
            .flat_map(|pack| pack.assets.iter())
            .filter(|asset| {
                if let Some(cat) = self.selected_category.as_deref()
                    && asset.category != cat
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                asset.display_name.to_ascii_lowercase().contains(&query)
                    || asset.virtual_path.to_ascii_lowercase().contains(&query)
                    || asset
                        .tags
                        .iter()
                        .any(|t| t.to_ascii_lowercase().contains(&query))
            })
            .collect()
    }

    fn load_verified_pack_bytes(&self, pack: &MountedLibraryPack) -> Result<Arc<[u8]>, ContentError> {
        let key = (pack.pack_id.clone(), pack.package_sha256.clone());
        if let Ok(cache) = self.verified_pack_cache.lock()
            && let Some(cached) = cache.get(&key)
        {
            return Ok(Arc::clone(cached));
        }
        let raw = read_verified_file(
            &pack.pack_dir,
            &pack.package_file,
            MAX_PACK_BYTES,
            Some(&pack.package_sha256),
        )?;
        let shared: Arc<[u8]> = Arc::from(raw);
        if let Ok(mut cache) = self.verified_pack_cache.lock() {
            cache.insert(key, Arc::clone(&shared));
        }
        Ok(shared)
    }

    /// 将只读库中的指定资产及其依赖闭包物化到当前可写项目（重复拖入自动去重复用）。
    pub async fn materialize_into_project(
        &self,
        session: &dyn ProjectSessionPort,
        pack_id: &str,
        asset_id_str: &str,
        expected_revision: ProjectRevision,
    ) -> Result<MaterializedLibraryAsset, LibraryBrowserError> {
        let pack = self
            .packs
            .iter()
            .find(|p| p.pack_id == pack_id)
            .ok_or_else(|| LibraryBrowserError::PackNotFound(pack_id.to_owned()))?;
        let asset_id: AssetId = asset_id_str
            .parse()
            .map_err(|_| LibraryBrowserError::InvalidAssetId(asset_id_str.to_owned()))?;
        let package_bytes = self.load_verified_pack_bytes(pack)?;
        let result = materialize_library_asset_dedup(
            session,
            &pack.pack_id,
            &package_bytes,
            asset_id,
            expected_revision,
            OperationContext::default(),
        )
        .await?;
        Ok(result)
    }

    /// 将新的只读扩展包原子安装到 User Content 层并立即刷新挂载列表。
    pub fn install_user_pack(
        &mut self,
        store: &UserContentStore,
        registry: &ContentRegistry,
        manifest: &PackManifest,
        package_bytes: &[u8],
    ) -> Result<PathBuf, LibraryBrowserError> {
        let installed = store.install_starter_pack(manifest, package_bytes)?;
        self.refresh(registry);
        Ok(installed)
    }

    /// 卸载 User Content 层中的指定扩展包并刷新挂载列表。
    pub fn uninstall_user_pack(
        &mut self,
        store: &UserContentStore,
        registry: &ContentRegistry,
        pack_id: &str,
    ) -> Result<bool, LibraryBrowserError> {
        let removed = store.uninstall_starter_pack(pack_id)?;
        self.refresh(registry);
        Ok(removed)
    }
}

fn pack_matches_mount(pack: &MountedLibraryPack, mount: &LibraryMountRoot) -> bool {
    match mount {
        LibraryMountRoot::Project => false,
        LibraryMountRoot::Engine => pack.mount == PackMount::Engine,
        LibraryMountRoot::Library(id) => pack.pack_id == *id,
    }
}

fn map_pack(loaded: LoadedPack) -> MountedLibraryPack {
    let pack_id = loaded.manifest.pack_id.clone();
    let mount = loaded.manifest.mount;
    let layer = loaded.layer;
    let assets = loaded
        .manifest
        .entries
        .into_iter()
        .map(|entry| {
            let thumbnail_path = entry
                .thumbnail
                .as_deref()
                .and_then(|rel| resolve_confined_path(&loaded.pack_dir, rel).ok());
            LibraryAssetView {
                pack_id: pack_id.clone(),
                mount,
                layer,
                asset_id: entry.asset_id,
                virtual_path: entry.virtual_path,
                kind: entry.kind,
                display_name: entry.display_name,
                category: entry.category,
                tags: entry.tags,
                thumbnail_path,
                dependency_count: entry.dependency_count,
            }
        })
        .collect();
    MountedLibraryPack {
        pack_id,
        mount,
        layer,
        display_name: loaded.manifest.display_name,
        version: loaded.manifest.version,
        pack_dir: loaded.pack_dir,
        package_file: loaded.manifest.package_file,
        package_sha256: loaded.manifest.package_sha256,
        package_bytes: loaded.manifest.package_bytes,
        assets,
    }
}
