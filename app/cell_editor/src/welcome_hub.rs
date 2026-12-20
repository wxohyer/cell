//! Welcome Hub（项目启动中心）状态模型与操作服务。
//!
//! 统一承载三个标签页的数据与无损项目操作：
//! - 最近项目（Recent）
//! - 新建项目（Templates，按分类筛选并从 `.cell.zip` 无损创建新工程）
//! - 示例工程（Samples，隔离创建临时试玩副本并支持随时另存为个人工程）

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cell_content::{
    ContentAvailability, ContentByteFetcher, ContentError, ContentLayer, ContentRegistry,
    LoadedSample, LoadedTemplate, MAX_PROJECT_BYTES, RemoteInstallStatus, SampleManifest,
    TemplateManifest, UserContentStore, read_verified_file, resolve_confined_path,
};

#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{
    ProjectDocumentProjectHandle, ProjectDomainAdapter, ProjectStoreError,
    create_project_from_template_bytes, open_sample_scratch_copy_from_bytes,
};

/// Welcome Hub 当前激活的标签页。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WelcomeHubTab {
    #[default]
    Recent,
    Templates,
    Samples,
}

/// 模板或示例卡片的本地可用性状态。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HubItemAvailability {
    /// 已随安装包或用户目录本地就绪，立即可用。
    LocalReady {
        project_file: PathBuf,
        bytes: u64,
        sha256: String,
    },
    /// 远程按需下载项（尚未缓存到本地用户目录）。
    RemoteAvailable {
        download_url: String,
        bytes: u64,
        sha256: String,
    },
}

/// Welcome Hub 展示的模板卡片条目。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WelcomeTemplateItem {
    pub id: String,
    pub layer: ContentLayer,
    pub category: String,
    pub title: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub cover_path: Option<PathBuf>,
    pub availability: HubItemAvailability,
}

/// Welcome Hub 展示的演示工程卡片条目。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WelcomeSampleItem {
    pub id: String,
    pub layer: ContentLayer,
    pub category: String,
    pub title: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub cover_path: Option<PathBuf>,
    pub availability: HubItemAvailability,
}

/// Welcome Hub 操作错误。
#[derive(Debug, thiserror::Error)]
pub enum WelcomeHubError {
    #[error("内容清单或校验错误: {0}")]
    Content(#[from] ContentError),
    #[cfg(not(target_arch = "wasm32"))]
    #[error("项目存储或无损创建错误: {0}")]
    Project(#[from] ProjectStoreError),
    #[error("未找到指定的模板或示例: {0}")]
    ItemNotFound(String),
    #[error("该条目需要先下载到本地后再使用: {0}")]
    RequiresDownload(String),
}

/// Welcome Hub 状态与控制器。
#[derive(Clone, Debug)]
pub struct WelcomeHubState {
    pub active_tab: WelcomeHubTab,
    pub selected_category: Option<String>,
    pub search_query: String,
    pub templates: Vec<WelcomeTemplateItem>,
    pub samples: Vec<WelcomeSampleItem>,
    pub last_error: Option<String>,
}

impl Default for WelcomeHubState {
    fn default() -> Self {
        Self::from_registry(ContentRegistry::global())
    }
}

impl WelcomeHubState {
    /// 从给定的 `ContentRegistry` 加载模板与示例索引（容错降级并记录告警信息）。
    pub fn from_registry(registry: &ContentRegistry) -> Self {
        let mut last_error: Option<String> = None;
        let templates = match registry.load_templates() {
            Ok(list) => list.into_iter().map(map_template).collect(),
            Err(err) => {
                log::warn!("WelcomeHub failed to load templates: {err}");
                last_error = Some(err.to_string());
                Vec::new()
            }
        };
        let samples = match registry.load_samples() {
            Ok(list) => list.into_iter().map(map_sample).collect(),
            Err(err) => {
                log::warn!("WelcomeHub failed to load samples: {err}");
                last_error = Some(err.to_string());
                Vec::new()
            }
        };
        Self {
            active_tab: WelcomeHubTab::Recent,
            selected_category: None,
            search_query: String::new(),
            templates,
            samples,
            last_error,
        }
    }

    /// 刷新模板与示例索引（例如安装新的远程包或用户模板后调用）。
    pub fn refresh(&mut self, registry: &ContentRegistry) {
        let fresh = Self::from_registry(registry);
        self.templates = fresh.templates;
        self.samples = fresh.samples;
        self.last_error = fresh.last_error;
    }

    /// 返回当前所有模板分类（按字母序去重）。
    pub fn template_categories(&self) -> Vec<String> {
        let set: BTreeSet<String> = self.templates.iter().map(|t| t.category.clone()).collect();
        set.into_iter().collect()
    }

    /// 返回匹配当前分类与搜索关键字的模板列表。
    pub fn filtered_templates(&self) -> Vec<&WelcomeTemplateItem> {
        let query = self.search_query.trim().to_ascii_lowercase();
        self.templates
            .iter()
            .filter(|item| {
                if let Some(cat) = self.selected_category.as_deref()
                    && item.category != cat
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                item.title.to_ascii_lowercase().contains(&query)
                    || item.summary.to_ascii_lowercase().contains(&query)
                    || item.id.to_ascii_lowercase().contains(&query)
                    || item
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&query))
            })
            .collect()
    }

    /// 返回匹配当前搜索关键字的演示工程列表。
    pub fn filtered_samples(&self) -> Vec<&WelcomeSampleItem> {
        let query = self.search_query.trim().to_ascii_lowercase();
        self.samples
            .iter()
            .filter(|item| {
                if query.is_empty() {
                    return true;
                }
                item.title.to_ascii_lowercase().contains(&query)
                    || item.summary.to_ascii_lowercase().contains(&query)
                    || item.id.to_ascii_lowercase().contains(&query)
                    || item
                        .tags
                        .iter()
                        .any(|tag| tag.to_ascii_lowercase().contains(&query))
            })
            .collect()
    }

    /// 从指定模板无损创建新项目：单次读取并校验模板归档 SHA-256，再调用 V3 无损快照写入目标路径。
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn create_project_from_template(
        &self,
        template_id: &str,
        target_dir: PathBuf,
        new_name: String,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<ProjectDocumentProjectHandle, WelcomeHubError> {
        let item = self
            .templates
            .iter()
            .find(|t| t.id == template_id)
            .ok_or_else(|| WelcomeHubError::ItemNotFound(template_id.to_owned()))?;
        let (project_file, sha256) = match &item.availability {
            HubItemAvailability::LocalReady {
                project_file,
                sha256,
                ..
            } => (project_file, sha256),
            HubItemAvailability::RemoteAvailable { .. } => {
                return Err(WelcomeHubError::RequiresDownload(item.id.clone()));
            }
        };
        let archive_bytes = read_verified_archive(project_file, sha256)?;
        let handle = create_project_from_template_bytes(
            &archive_bytes,
            target_dir,
            new_name,
            domains,
            SystemIdGenerator.generate(),
        )
        .await?;
        Ok(handle)
    }

    /// 在隔离临时目录中打开演示工程的试玩副本（单次校验读取，不修改只读内置示例）。
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn open_sample_for_play(
        &self,
        sample_id: &str,
        scratch_parent: &Path,
        domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    ) -> Result<(PathBuf, ProjectDocumentProjectHandle), WelcomeHubError> {
        let item = self
            .samples
            .iter()
            .find(|s| s.id == sample_id)
            .ok_or_else(|| WelcomeHubError::ItemNotFound(sample_id.to_owned()))?;
        let (project_file, sha256) = match &item.availability {
            HubItemAvailability::LocalReady {
                project_file,
                sha256,
                ..
            } => (project_file, sha256),
            HubItemAvailability::RemoteAvailable { .. } => {
                return Err(WelcomeHubError::RequiresDownload(item.id.clone()));
            }
        };
        let archive_bytes = read_verified_archive(project_file, sha256)?;
        let result = open_sample_scratch_copy_from_bytes(
            &archive_bytes,
            scratch_parent,
            &item.id,
            format!("{}（试玩）", item.title),
            domains,
        )
        .await?;
        Ok(result)
    }

    /// 通过 User Content 可写层按需下载并原子安装远程演示工程，安装成功后自动刷新 Hub 状态。
    pub fn install_remote_sample(
        &mut self,
        store: &UserContentStore,
        registry: &ContentRegistry,
        manifest: &SampleManifest,
        fetcher: &dyn ContentByteFetcher,
        on_status: &mut dyn FnMut(RemoteInstallStatus),
    ) -> Result<PathBuf, WelcomeHubError> {
        let installed = store.install_remote_sample_with_fetcher(manifest, fetcher, on_status)?;
        self.refresh(registry);
        Ok(installed)
    }

    /// 通过 User Content 可写层按需下载并原子安装远程项目模板，安装成功后自动刷新 Hub 状态。
    pub fn install_remote_template(
        &mut self,
        store: &UserContentStore,
        registry: &ContentRegistry,
        manifest: &TemplateManifest,
        fetcher: &dyn ContentByteFetcher,
        on_status: &mut dyn FnMut(RemoteInstallStatus),
    ) -> Result<PathBuf, WelcomeHubError> {
        let installed = store.install_remote_template_with_fetcher(manifest, fetcher, on_status)?;
        self.refresh(registry);
        Ok(installed)
    }
}

fn read_verified_archive(
    project_file: &Path,
    expected_sha256: &str,
) -> Result<Vec<u8>, ContentError> {
    let parent = project_file
        .parent()
        .ok_or_else(|| ContentError::NotFound(project_file.display().to_string()))?;
    let name = project_file
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| ContentError::NotFound(project_file.display().to_string()))?;
    read_verified_file(parent, name, MAX_PROJECT_BYTES, Some(expected_sha256))
}

fn map_availability(dir: &Path, availability: ContentAvailability) -> HubItemAvailability {
    match availability {
        ContentAvailability::Bundled {
            project_file,
            sha256,
            bytes,
        } => {
            let resolved = resolve_confined_path(dir, &project_file)
                .unwrap_or_else(|_| dir.join(&project_file));
            HubItemAvailability::LocalReady {
                project_file: resolved,
                bytes,
                sha256,
            }
        }
        ContentAvailability::Remote {
            download_url,
            sha256,
            bytes,
        } => HubItemAvailability::RemoteAvailable {
            download_url,
            bytes,
            sha256,
        },
    }
}

fn map_template(loaded: LoadedTemplate) -> WelcomeTemplateItem {
    let cover_path = loaded
        .manifest
        .cover
        .as_deref()
        .and_then(|rel| resolve_confined_path(&loaded.template_dir, rel).ok());
    let availability = map_availability(&loaded.template_dir, loaded.manifest.availability);
    WelcomeTemplateItem {
        id: loaded.manifest.id,
        layer: loaded.layer,
        category: loaded.manifest.category,
        title: loaded.manifest.title,
        summary: loaded.manifest.summary,
        tags: loaded.manifest.tags,
        cover_path,
        availability,
    }
}

fn map_sample(loaded: LoadedSample) -> WelcomeSampleItem {
    let cover_path = loaded
        .manifest
        .cover
        .as_deref()
        .and_then(|rel| resolve_confined_path(&loaded.sample_dir, rel).ok());
    let availability = map_availability(&loaded.sample_dir, loaded.manifest.availability);
    WelcomeSampleItem {
        id: loaded.manifest.id,
        layer: loaded.layer,
        category: loaded.manifest.category,
        title: loaded.manifest.title,
        summary: loaded.manifest.summary,
        tags: loaded.manifest.tags,
        cover_path,
        availability,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_project::ProjectDocumentSource;

    fn repo_content_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("cell_content")
    }

    #[test]
    fn loads_repo_templates_and_samples_and_creates_lossless_projects() {
        pollster::block_on(async {
            let registry = ContentRegistry::with_roots(Some(repo_content_root()), None);
            let mut hub = WelcomeHubState::from_registry(&registry);

            assert!(hub.last_error.is_none());
            assert_eq!(hub.templates.len(), 4);
            assert_eq!(hub.samples.len(), 2);
            assert_eq!(
                hub.template_categories(),
                vec!["3D", "Blank", "Effects", "UI & Blueprint"]
            );

            hub.selected_category = Some("3D".to_owned());
            let filtered = hub.filtered_templates();
            assert_eq!(filtered.len(), 1);
            assert_eq!(filtered[0].id, "3d-material-stage");
            assert!(filtered[0].cover_path.as_ref().is_some_and(|p| p.is_file()));

            let temp = tempfile::tempdir().unwrap();
            let target_dir = temp.path().join("MyStage.cell");
            let handle = hub
                .create_project_from_template(
                    "3d-material-stage",
                    target_dir.clone(),
                    "我的材质展示台".to_owned(),
                    Vec::new(),
                )
                .await
                .unwrap();
            let manifest = handle
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap();
            assert_eq!(manifest.name, "我的材质展示台");
            let page = handle
                .list_project_documents(ProjectDocumentSource::Author, None, 32)
                .await
                .unwrap();
            assert_eq!(page.assets.len(), 1);
            assert_eq!(page.assets[0].path.as_str(), "Textures/uv_checker.png");
            drop(handle);

            let scratch_parent = temp.path().join("sample_scratch");
            let (scratch_dir, sample_handle) = hub
                .open_sample_for_play("sample-vfx-campfire", &scratch_parent, Vec::new())
                .await
                .unwrap();
            assert!(scratch_dir.starts_with(&scratch_parent));
            let sample_page = sample_handle
                .list_project_documents(ProjectDocumentSource::Author, None, 32)
                .await
                .unwrap();
            assert_eq!(sample_page.assets.len(), 2);
        });
    }
}
