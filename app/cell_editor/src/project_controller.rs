mod browser_port;
mod read_tasks;
mod resource_packages;
mod scene_edit_queue;
mod scene_loading;
mod scoped_invalidation;
#[cfg(feature = "memory-authoring-test")]
use cell_id::IdGeneratorExt;
use read_tasks::ReadTaskControl;
mod blueprint_author;
use blueprint_author::{BlueprintControllerState, BlueprintTaskEvent};
mod ui_author;
pub use ui_author::UiAuthorSnapshot;
use ui_author::{UiControllerState, UiTaskEvent};
pub(crate) use ui_editor_frontend::UiFontReceipt;

use eui_components::{
    FloatingToolPanelState, ProjectBrowserEntryRef, ProjectBrowserState, ProjectExplorerAction,
    ProjectExplorerModel, ProjectExplorerState,
};
use eui_project::{entry_key, explorer_model};

use cell_3d::document::SceneEntityId;
#[cfg(not(target_arch = "wasm32"))]
use cell_project::{DesktopProjectStartup, DesktopProjectStoreProvider};
use cell_project::{
    ProjectAccessMode, ProjectCommand, ProjectCommandStatus, ProjectCreateRequest,
    ProjectEntryKind, ProjectEntryRef, ProjectEntrySnapshot, ProjectErrorCode,
    ProjectExplorerSnapshot, ProjectImportFile, ProjectLocator, ProjectResourceBlobRequest,
    ProjectSessionErrorCode, ProjectSessionExternalState, ProjectSessionHandle, ProjectSessionPort,
    ProjectSessionPortError, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreProviderHandle,
    ProjectStoreRecord, ProjectUserStateKey, ProjectUserStateWriter,
};
#[cfg(target_arch = "wasm32")]
use cell_project::{WebProjectStoreProvider, web_provider_handle};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, ProjectId};
use scene_editor::{
    SceneEditRequest, SceneEditTarget, SceneMaterialTarget, SceneMaterialValue,
    SceneResourceSnapshot, SceneSnapshotLimits,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

use crate::command::ProjectSelection;
use crate::editor_registry::{EditorKind, EditorRegistry};
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use resource_browser::{BrowserProjection, decode_browser_state, encode_browser_state};

const SCENE_TOOL_STATE_KEY: &str = "scene-viewport-tools-v1";

const PROJECT_BROWSER_VIEW_STATE_KEY: &str = "project-browser-view-v2";
const PROJECT_BROWSER_SOURCE_ID: &str = "project";
const PROJECT_BROWSER_STATE_DEBOUNCE: Duration = Duration::from_millis(150);
mod asset_thumbnails;
mod effects;
mod images;
mod material_previews;
mod model_previews;
mod scene_execution_read;
pub use crate::image_decode::{ImagePreview, ImageRaster};
pub use asset_preview::material_data::MaterialPreviewData;
pub use asset_preview::model_data::{
    GaussianPreviewResource, ModelPreviewAnimation, ModelPreviewData,
};
use asset_thumbnails::AssetThumbnailState;
use images::ImageControllerState;
use material_previews::MaterialPreviewState;
use model_previews::ModelPreviewState;
pub(crate) use scene_execution_read::{SceneExecutionRead, SceneExecutionReadStep};

pub struct ProjectController {
    package_export: Option<Vec<u8>>,
    resource_cache: Arc<editor_resources::resource_cache::ResourceCache>,
    model: ProjectExplorerModel,
    session: Option<ProjectSessionHandle>,
    provider: Option<ProjectStoreProviderHandle>,
    tasks: ProjectTaskHost<ProjectTaskEvent>,
    images: ImageControllerState,
    asset_thumbnails: AssetThumbnailState,
    material_previews: MaterialPreviewState,
    model_previews: ModelPreviewState,
    browser_state_writer: ProjectUserStateWriter,
    browser_state_warnings: VecDeque<ProjectControllerOutcome>,
    browser_state_poll_pending: bool,
    restored_browser_state: Option<ProjectBrowserState>,
    restored_scene_tool_state: Option<FloatingToolPanelState>,
    browser_projection: BrowserProjection,
    #[cfg(target_arch = "wasm32")]
    web: WebProjectRuntime,
    editor_registry: EditorRegistry,
    active_editor: EditorKind,
    active_document: Option<(AssetId, EditorKind)>,
    document_metadata: Vec<(AssetId, String, EditorKind)>,
    document_revision: Option<cell_project::ProjectRevision>,
    clipboard: Option<ProjectClipboard>,
    clipboard_generation: u64,
    /// Bounded, ProjectSession-confirmed author Diff chain shared by retained
    /// Scene and UI views. It never supplies author bytes or a writable revision.
    verified_author_revisions: VecDeque<scoped_invalidation::VerifiedAuthorRevision>,
    scene: SceneControllerState,
    scene_import_cancel: Option<cell_storage::CancellationToken>,
    ui_author: UiControllerState,
    blueprint_author: BlueprintControllerState,
}

/// Transient editor selection and immutable display input. The project port owns all author data.
#[derive(Default)]
struct SceneControllerState {
    #[cfg(feature = "memory-authoring-test")]
    session_edits: bool,
    #[cfg(feature = "memory-authoring-test")]
    session_cursor: Option<cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    session_author_cursors: BTreeMap<AssetId, cell_project::ProjectEditCursor>,
    display_demand: Option<cell_3d::display::ResourceDemand>,
    asset: Option<AssetId>,
    browser_selection: Option<AssetId>,
    selected_entity: Option<SceneEntityId>,
    selected_entities: Vec<SceneEntityId>,
    selected_prefab: Option<AssetId>,
    snapshot: Option<Arc<SceneResourceSnapshot>>,
    /// One strong snapshot per open Scene document. These Arcs are the CPU-side
    /// resource reference counts; tab activation never changes them and close removes one.
    cached_snapshots: BTreeMap<AssetId, Arc<SceneResourceSnapshot>>,
    cached_load_plans: BTreeMap<AssetId, scene_editor::SceneLoadPlan>,
    error: Option<String>,
    generation: Arc<AtomicU64>,
    refresh_requested: bool,
    refresh_retry_at: Option<Instant>,
    refresh_retries: u8,
    pending: Option<SceneRequestKey>,
    pending_read: Option<(SceneRequestKey, ReadTaskControl)>,
    load_plan: Option<scene_editor::SceneLoadPlan>,
    load_context: Option<OperationContext>,
    load_batch_bytes: u64,
    loading_notice: Option<String>,
    payload_loading_suspended: bool,
    pending_payload: bool,
    presentation_write_access: bool,
    queued_edit: Option<scene_edit_queue::QueuedSceneEdit>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SceneRequestKey {
    project: ProjectId,
    scene: AssetId,
    generation: u64,
}

#[cfg(feature = "memory-authoring-test")]
enum SceneSessionPlan {
    Scalar(SceneEditRequest),
    History(ProjectCommand),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectAssetTemplate {
    Blueprint,
    Ui,
    Scene,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProjectClipboard {
    entries: Vec<ProjectBrowserEntryRef>,
    cut: bool,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct CommandCompletionEffects {
    finish_rename: bool,
    clear_clipboard_generation: Option<u64>,
    preserve_ui_snapshot: bool,
}

impl CommandCompletionEffects {
    const fn finish_rename() -> Self {
        Self {
            finish_rename: true,
            clear_clipboard_generation: None,
            preserve_ui_snapshot: false,
        }
    }

    const fn clear_clipboard(generation: u64) -> Self {
        Self {
            finish_rename: false,
            clear_clipboard_generation: Some(generation),
            preserve_ui_snapshot: false,
        }
    }

    const fn preserve_ui_snapshot() -> Self {
        Self {
            finish_rename: false,
            clear_clipboard_generation: None,
            preserve_ui_snapshot: true,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectControllerOutcome {
    pub status: String,
    /// Resource-only progress does not invalidate the editor input or toolbar.
    pub scene_residency_only: bool,
    /// The asynchronous 3D import reached a terminal ProjectSession result.
    pub scene_import_completed: bool,
    pub model_changed: bool,
    pub finish_rename: bool,
    pub project_list_changed: bool,
    pub restore_browser_state: bool,
    pub error_code: Option<ProjectControllerErrorCode>,
    /// Terminal author-edit rejection/no-op; unrelated status warnings leave previews alone.
    pub discard_submitted_edit: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectControllerErrorCode {
    Command(ProjectErrorCode),
    Session(ProjectSessionErrorCode),
    Store(ProjectStoreErrorCode),
    StaleSource,
    StaleEntry,
    StaleDestination,
    InvalidDestination,
    Import,
    Internal,
}

#[cfg(target_arch = "wasm32")]
struct WebProjectRuntime {
    projects: Vec<ProjectStoreRecord>,
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum ProjectTaskEvent {
    PackageExported(Result<cell_project::ResourcePackageExport, ProjectSessionPortError>),
    PackageImportCompleted {
        migration: cell_project::ProjectCommandResult,
        result: Option<Result<cell_project::ProjectCommandResult, ProjectSessionPortError>>,
    },
    Blueprint(BlueprintTaskEvent),
    Ui(UiTaskEvent),
    #[cfg(feature = "scene-demo")]
    SceneDemoReady {
        demo: crate::scene_demo::DemoScene,
        projects: Vec<ProjectStoreRecord>,
    },
    ProviderReady {
        provider: ProjectStoreProviderHandle,
        projects: Vec<ProjectStoreRecord>,
    },
    ProjectOpened {
        session: ProjectSessionHandle,
        projects: Vec<ProjectStoreRecord>,
        label: String,
        browser_state: Option<ProjectBrowserState>,
        scene_tool_state: Option<FloatingToolPanelState>,
        scene_tool_warning: Option<String>,
    },
    CommandCompleted {
        result: cell_project::ProjectCommandResult,
        label: String,
        effects: CommandCompletionEffects,
    },
    ExternalReloaded {
        changed_paths: usize,
    },
    SceneLoadAdvanced {
        key: SceneRequestKey,
        result: Result<
            (scene_editor::SceneLoadPlan, scene_editor::SceneLoadProgress),
            ProjectSessionPortError,
        >,
    },
    SceneSnapshotLoaded {
        key: SceneRequestKey,
        result: Result<Arc<SceneResourceSnapshot>, ProjectSessionPortError>,
    },
    SceneImportCompleted {
        project: ProjectId,
        result: Result<scene_editor::ImportedScenePrefab, scene_editor::GltfImportError>,
    },
    SceneEditCompleted {
        key: SceneRequestKey,
        label: String,
        select_created: bool,
        migration: Option<cell_project::ProjectCommandResult>,
        result: Result<Option<cell_project::ProjectCommandResult>, ProjectSessionPortError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionEditCompleted {
        key: SceneRequestKey,
        label: String,
        result: Result<Option<cell_project::ProjectSessionEditResult>, ProjectSessionPortError>,
        delivery: Option<Result<Arc<SceneResourceSnapshot>, ProjectSessionPortError>>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionSaved {
        key: SceneRequestKey,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    },
    Failed(ProjectTaskFailure),
}

enum ProjectTaskFailure {
    Session(ProjectSessionPortError),
    Store(ProjectStoreError),
    Internal(String),
}

impl ProjectController {
    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
            let mut controller = Self {
                package_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                provider: Some(provider),
                tasks: ProjectTaskHost::new(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
            };
            let _ = controller.apply_startup(DesktopProjectStartup::from_environment());
            controller
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut controller = Self {
                package_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                provider: None,
                tasks: ProjectTaskHost::new(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                web: WebProjectRuntime::new(),
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
            };
            controller.start_web_registry();
            controller
        }
    }

    pub fn model(&self) -> &ProjectExplorerModel {
        &self.model
    }

    pub fn update_browser_projection(&mut self, state: &ProjectBrowserState) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let Some(next) = BrowserProjection::from_state(state, session.manifest().project_id) else {
            return false;
        };
        if next == self.browser_projection {
            return false;
        }
        self.browser_projection = next;
        self.refresh();
        true
    }

    pub fn current_project_id(&self) -> Option<ProjectId> {
        self.session
            .as_ref()
            .map(|session| session.manifest().project_id)
    }

    pub fn has_open_project(&self) -> bool {
        self.session.is_some()
    }

    pub fn can_modify_project(&self) -> bool {
        !self.has_pending_operation() && self.has_project_write_access()
    }

    /// Access mode is independent of the temporary command-busy input gate.
    pub fn has_project_write_access(&self) -> bool {
        self.has_open_project()
            && self.session.as_ref().is_some_and(|session| {
                session
                    .access_mode()
                    .is_ok_and(|mode| mode == ProjectAccessMode::Writable)
            })
    }

    pub fn can_select_project(&self) -> bool {
        !self.tasks.is_pending()
    }

    pub fn can_open_project(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.can_select_project();
        #[cfg(target_arch = "wasm32")]
        return self.can_select_project() && !self.web.projects.is_empty();
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn project_service_ready(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return true;
        #[cfg(target_arch = "wasm32")]
        return self.provider.is_some();
    }

    pub fn has_pending_operation(&self) -> bool {
        self.tasks.is_pending() || self.author_read_requested() || self.scene.queued_edit.is_some()
    }

    /// Only the explicitly tagged Scene residency read is disposable here. Every other root
    /// task (including unknown command results) still blocks a new execution baseline.
    pub fn has_pending_author_operation(&self) -> bool {
        self.author_read_requested()
            || self.scene.queued_edit.is_some()
            || (self.tasks.is_pending() && !self.scene.pending_payload)
    }

    /// Runtime has its own task host, but shares the Session's exclusive resource-read gate.
    /// Let cancelled/previous editor readers drain before starting the next runtime batch.
    pub(crate) fn scene_execution_read_gate_busy(&self) -> bool {
        self.has_pending_operation()
            || self.images.is_pending()
            || self.asset_thumbnails.read_in_flight()
            || self.material_previews.is_pending()
            || self.model_previews.is_pending()
    }

    pub fn set_scene_payload_loading_suspended(&mut self, suspended: bool) {
        self.scene.payload_loading_suspended = suspended;
    }

    pub fn needs_background_poll(&self) -> bool {
        self.tasks.is_pending()
            || self.scene.queued_edit.is_some()
            || self.images.is_pending()
            || self.asset_thumbnails.needs_background_poll()
            || self.material_previews.is_pending()
            || self.model_previews.is_pending()
            || self.scene.refresh_requested
            || (self.scene.load_plan.is_some() && !self.scene.payload_loading_suspended)
            || self.ui_author.refresh_requested
            || self.blueprint_refresh_needed()
            || !self.browser_state_writer.is_idle()
            || !self.browser_state_warnings.is_empty()
            || self.browser_state_poll_pending
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_projects(&self) -> &[ProjectStoreRecord] {
        &self.web.projects
    }

    pub fn can_undo(&self) -> bool {
        self.model.can_undo
    }

    pub fn can_redo(&self) -> bool {
        self.model.can_redo
    }

    pub fn can_paste(&self) -> bool {
        self.clipboard.is_some()
            && self.session.as_ref().is_some_and(|session| {
                session
                    .access_mode()
                    .is_ok_and(|mode| mode == ProjectAccessMode::Writable)
            })
    }

    pub fn active_editor_status(&self) -> String {
        let descriptor = self.editor_registry.descriptor(self.active_editor);
        format!("{} · {}", descriptor.title, descriptor.summary)
    }

    pub fn activate_editor(&mut self, command: &str) -> ProjectControllerOutcome {
        let editor = match command {
            "editor-blueprint" => EditorKind::Blueprint,
            "editor-ui" => EditorKind::Ui,
            "editor-scene" => EditorKind::Scene,
            "editor-prefab" => EditorKind::Prefab,
            _ => return outcome(format!("未知编辑器命令 {command}")),
        };
        if self.active_editor != editor {
            self.invalidate_blueprint_work();
            self.active_editor = editor;
            self.active_document = match editor {
                EditorKind::Scene => self.scene.asset.map(|asset| (asset, editor)),
                EditorKind::Ui => self.ui_author.asset.map(|asset| (asset, editor)),
                _ => None,
            };
            if editor == EditorKind::Scene {
                let reusable = self.scene.asset.is_some_and(|asset| {
                    self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                        self.session
                            .as_ref()
                            .and_then(|session| session.current_explorer_snapshot().ok())
                            .is_some_and(|current| {
                                snapshot.project == current.project_id
                                    && snapshot.scene_asset == asset
                                    && snapshot.project_revision.value() == current.generation
                            })
                    })
                });
                if !reusable {
                    self.invalidate_scene_snapshot();
                    self.start_scene_refresh();
                }
            } else if editor == EditorKind::Ui {
                self.invalidate_ui_snapshot();
                self.start_ui_refresh();
            } else if editor == EditorKind::Blueprint {
                self.start_blueprint_refresh();
            }
        }
        outcome(self.active_editor_status())
    }

    pub fn scene_editor_active(&self) -> bool {
        self.active_editor == EditorKind::Scene
    }

    pub fn active_scene_asset(&self) -> Option<AssetId> {
        self.scene_editor_active()
            .then_some(self.scene.asset)
            .flatten()
    }

    /// Metadata for document tabs comes from the full authorized catalog, not Browser paging.
    pub fn document_catalog(&self) -> Result<Vec<(AssetId, String, EditorKind)>, String> {
        if self.session.is_none() {
            return Err("未打开项目".into());
        }
        Ok(self.document_metadata.clone())
    }

    pub fn open_document(
        &mut self,
        project: ProjectId,
        asset: AssetId,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project) {
            return outcome("项目已改变，忽略旧场景标签");
        }
        self.open_asset(
            &browser_entry(PROJECT_BROWSER_SOURCE_ID, asset.to_string()),
            self.document_metadata
                .iter()
                .find(|(id, _, _)| *id == asset)
                .is_none_or(|(_, _, kind)| {
                    !matches!(
                        kind,
                        EditorKind::Asset
                            | EditorKind::Model
                            | EditorKind::Effect
                            | EditorKind::Prefab
                    )
                })
                || self.image_document_is_pinned(asset),
        )
    }

    pub fn active_document(&self) -> Option<(AssetId, EditorKind)> {
        self.active_document
    }

    pub fn document_for_entry(&self, source: &str, key: &str) -> Option<(AssetId, EditorKind)> {
        let ProjectEntryRef::Asset { id } = self.resolve_entry(&browser_entry(source, key)).ok()?
        else {
            return None;
        };
        self.document_catalog()
            .ok()?
            .into_iter()
            .find(|(asset, _, _)| *asset == id)
            .map(|(id, _, kind)| (id, kind))
    }

    pub fn close_document(&mut self, asset: AssetId) {
        self.forget_image_document(asset);
        self.forget_material_preview(asset);
        self.forget_model_preview(asset);
        if self.active_document.is_some_and(|(id, _)| id == asset) {
            self.invalidate_blueprint_work();
            self.active_document = None;
        }
        if self.ui_author.asset == Some(asset) {
            self.reset_ui_state();
        }

        if self.scene.asset == Some(asset) {
            self.scene.asset = None;
            self.scene.selected_entity = None;
            self.scene.selected_entities.clear();
            self.scene.snapshot = None;
            self.invalidate_scene_snapshot();
        }
        self.scene.cached_snapshots.remove(&asset);
        self.scene.cached_load_plans.remove(&asset);
        self.resource_cache.clear_unused();
    }

    pub fn scene_selected_entity(&self) -> Option<SceneEntityId> {
        self.active_scene_asset().and(self.scene.selected_entity)
    }

    pub fn scene_selected_entities(&self) -> Vec<SceneEntityId> {
        if self.active_scene_asset().is_some() {
            self.scene.selected_entities.clone()
        } else {
            Vec::new()
        }
    }

    pub fn scene_selected_prefab(&self) -> Option<AssetId> {
        self.scene.selected_prefab
    }

    /// Last successful immutable input. If `scene_error` is set this may represent an older
    /// revision or previously opened Scene: retain its picture, but do not edit its properties.
    pub fn set_scene_resource_demand(&mut self, demand: cell_3d::display::ResourceDemand) -> bool {
        if self
            .scene
            .display_demand
            .unwrap_or(cell_3d::display::ResourceDemand::UNLIT)
            == demand
        {
            return false;
        }
        self.scene.display_demand = Some(demand);
        if self.scene.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.demand.covers(demand) && (!demand.studio_ibl || snapshot.demand.studio_ibl)
        }) {
            // Most preset/tab switches are already covered. Do not even clone the retained
            // author/projection maps just to discover that there is no residency work.
            return true;
        }
        // A display preference is not an author invalidation. A running batch will
        // consume the latest demand on completion; otherwise extend the retained plan.
        if !self.scene.refresh_requested
            && self.scene.pending.is_none()
            && let Some(asset) = self.active_scene_asset()
            && let Some(mut plan) = self
                .scene
                .load_plan
                .take()
                .or_else(|| self.scene.cached_load_plans.get(&asset).cloned())
        {
            match plan.request_demand(demand) {
                Ok(changed) => {
                    if changed {
                        let snapshot = Arc::new(plan.snapshot().clone());
                        self.scene.cached_snapshots.insert(asset, snapshot.clone());
                        self.scene.snapshot = Some(snapshot);
                        self.scene.cached_load_plans.insert(asset, plan.clone());
                    }
                    if !plan.is_complete() {
                        self.scene.load_plan = Some(plan);
                    }
                }
                Err(error) => {
                    self.scene.load_plan = (!plan.is_complete()).then_some(plan);
                    self.scene.loading_notice = Some(error.to_string());
                }
            }
        }
        true
    }

    pub fn scene_snapshot(&self) -> Option<&SceneResourceSnapshot> {
        self.scene.snapshot.as_deref()
    }

    pub fn scene_error(&self) -> Option<&str> {
        self.scene.error.as_deref()
    }

    /// Saved project Materials only. UI callers cache this projection per snapshot revision.
    pub fn scene_material_options(
        &self,
    ) -> Result<Vec<(AssetId, String, db::AssetRevisionId)>, String> {
        self.current_scene_snapshot()
            .map_err(|error| error.status)?;
        let catalog = self.current_catalog()?;
        let mut result = Vec::new();
        for asset in catalog
            .assets
            .values()
            .filter(|asset| asset.kind == AssetKind::Material)
        {
            let Some(revision) = asset.current_revision else {
                continue;
            };
            if result.len() >= 2048 {
                return Err("项目材质过多，超出属性列表预算".into());
            }
            let label = if asset.display_name.trim().is_empty() {
                asset.path.as_str().rsplit('/').next().unwrap().to_owned()
            } else {
                asset.display_name.clone()
            };
            result.push((asset.id, label, revision));
        }
        let mut counts = std::collections::BTreeMap::new();
        for (_, label, _) in &result {
            *counts.entry(label.clone()).or_insert(0usize) += 1;
        }
        for (id, label, _) in &mut result {
            if counts[label] > 1 {
                *label = format!("{label} · {}", catalog.assets[id].path.as_str());
            }
        }
        result.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        Ok(result)
    }

    pub fn scene_set_material_binding(
        &mut self,
        target: SceneMaterialTarget,
        value: SceneMaterialValue,
    ) -> ProjectControllerOutcome {
        if self.scene_selected_entity() != Some(target.entity()) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "材质编辑对象已改变，请重新选择槽位",
            );
        }
        self.execute_scene_edit(
            SceneEditRequest::SetMaterialBinding { target, value },
            "设置场景材质",
            false,
        )
    }

    pub fn scene_enable_effects(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目忙碌，请稍候");
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_scene_snapshot() {
            Ok(s) => s,
            Err(e) => return self.reject_stale_scene_input(e),
        };
        if snapshot.scene.schema_version >= cell_3d::document::SCENE_EFFECTS_SCHEMA_VERSION {
            return outcome("场景已支持特效绑定");
        }
        self.execute(
            ProjectCommand::MigrateDomains {
                assets: vec![snapshot.scene_asset],
            },
            "升级场景格式至特效版本（保留备份、归档旧历史）",
            CommandCompletionEffects::default(),
        )
    }
    pub fn scene_enable_material_bindings(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        match snapshot.scene.migrate_material_bindings() {
            Ok(Some(_)) => {}
            Ok(None) => return outcome("场景已启用材质覆盖"),
            Err(error) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidRequest,
                    error.to_string(),
                );
            }
        }
        // Explicit migration uses the existing saved+draft backup and history archive protocol.
        // The command captures this asset; an editor switch cannot migrate another Scene.
        self.execute(
            ProjectCommand::MigrateDomains {
                assets: vec![snapshot.scene_asset],
            },
            "启用场景材质覆盖",
            CommandCompletionEffects::default(),
        )
    }

    pub fn scene_status(&self) -> String {
        if !self.scene_editor_active() {
            return self.active_editor_status();
        }
        if let Some(error) = &self.scene.error {
            return if self.scene.snapshot.is_some() {
                format!("{error} · 画面保留上次成功结果，属性暂不可编辑")
            } else {
                error.clone()
            };
        }
        let Some(asset) = self.active_scene_asset() else {
            return "请在项目资源中打开一个 Scene".into();
        };
        let Some(snapshot) = self
            .scene
            .snapshot
            .as_ref()
            .filter(|s| s.scene_asset == asset)
        else {
            return "正在加载场景…".into();
        };
        let name = self
            .model
            .items
            .iter()
            .find(|item| item.key == asset.to_string())
            .map_or_else(|| "场景".into(), |item| item.label.clone());
        format!(
            "{name} · {} 实体 · {}{}",
            snapshot.scene.entities.len(),
            if snapshot.author_dirty {
                "未保存"
            } else {
                "已保存"
            },
            self.scene
                .loading_notice
                .as_ref()
                .map_or(String::new(), |notice| format!(" · {notice}"))
        )
    }

    pub fn select_scene_entity(&mut self, entity: SceneEntityId) -> ProjectControllerOutcome {
        self.select_scene_entities(vec![entity], Some(entity))
    }

    /// Selection belongs to the view session; it never prepares a Project command.
    pub fn select_scene_entities(
        &mut self,
        nodes: Vec<SceneEntityId>,
        primary: Option<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        if nodes
            .iter()
            .any(|id| !snapshot.scene.entities.contains_key(id))
            || primary.is_some_and(|id| !nodes.contains(&id))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "选择包含不属于当前 Scene 的实体，或主选择不在选择集合中",
            );
        }
        let mut unique = std::collections::BTreeSet::new();
        let nodes: Vec<_> = nodes.into_iter().filter(|id| unique.insert(*id)).collect();
        let primary = primary.or_else(|| nodes.last().copied());
        let status = primary.map_or_else(
            || "已清空场景选择".into(),
            |id| {
                if nodes.len() == 1 {
                    format!("选中场景对象 {}", snapshot.scene.entities[&id].name)
                } else {
                    format!("已选择 {} 个场景对象", nodes.len())
                }
            },
        );
        self.scene.selected_entity = primary;
        self.scene.selected_entities = nodes;
        outcome(status)
    }

    pub fn clear_scene_selection(&mut self) -> ProjectControllerOutcome {
        self.scene.selected_entity = None;
        self.scene.selected_entities.clear();
        outcome("已清空场景选择")
    }

    /// Capture immutable author content from the current authorized snapshot; read-only is valid.
    pub fn scene_copy_fragment(&self, nodes: &[SceneEntityId]) -> Result<String, String> {
        let snapshot = self
            .current_scene_snapshot()
            .map_err(|outcome| outcome.status)?;
        scene_editor::copy_scene_fragment(
            snapshot.project,
            snapshot.scene_asset,
            &snapshot.scene,
            nodes,
        )
        .map_err(|error| error.to_string())
    }

    pub fn scene_paste_fragment(
        &mut self,
        payload: String,
        parent: Option<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::PasteFragment { payload, parent },
            "粘贴场景对象",
            true,
        )
    }

    pub fn scene_delete_entities(&mut self, nodes: Vec<SceneEntityId>) -> ProjectControllerOutcome {
        if nodes.is_empty() {
            return outcome("没有选中的场景对象");
        }
        self.execute_scene_edit(
            SceneEditRequest::DeleteEntities { entities: nodes },
            "删除场景对象",
            false,
        )
    }

    pub fn scene_duplicate_entities(
        &mut self,
        nodes: Vec<SceneEntityId>,
    ) -> ProjectControllerOutcome {
        if nodes.is_empty() {
            return outcome("没有选中的场景对象");
        }
        self.execute_scene_edit(
            SceneEditRequest::CloneEntities { entities: nodes },
            "生成场景对象副本",
            true,
        )
    }

    #[cfg(test)]
    pub fn scene_set_translation_axis(
        &mut self,
        axis: usize,
        value: f64,
    ) -> ProjectControllerOutcome {
        if axis >= 3 || !value.is_finite() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "平移轴或数值无效",
            );
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTranslationAxis {
                entity,
                axis,
                value,
            },
            "设置实体平移",
            false,
        )
    }

    /// Complete local TRS for the selected Scene author entity (including placement roots).
    pub fn scene_set_transform(
        &mut self,
        transform: cell_3d::document::SceneTransform,
    ) -> ProjectControllerOutcome {
        if let Err(error) = transform.validate() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                format!("变换无效：{error}"),
            );
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTransform { entity, transform },
            "设置实体变换",
            false,
        )
    }

    #[allow(dead_code)]
    pub fn scene_set_translation(&mut self, translation: [f64; 3]) -> ProjectControllerOutcome {
        if !translation.iter().all(|value| value.is_finite()) {
            return scene_controller_error(ProjectSessionErrorCode::InvalidRequest, "平移数值无效");
        }
        let Some(entity) = self.scene_selected_entity() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择当前 Scene 的实体",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::SetTranslation {
                entity,
                translation,
            },
            "设置实体平移",
            false,
        )
    }

    pub fn scene_move_entity(
        &mut self,
        entity: SceneEntityId,
        parent: Option<SceneEntityId>,
        index: usize,
        same_parent: bool,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            if same_parent {
                SceneEditRequest::ReorderEntity { entity, index }
            } else {
                SceneEditRequest::ReparentEntity {
                    entity,
                    parent,
                    index,
                }
            },
            "调整场景层级",
            false,
        )
    }

    pub fn scene_create_entity(&mut self) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Entity".into(),
            },
            "创建场景实体",
            true,
        )
    }

    pub fn scene_instantiate_selected_prefab(&mut self) -> ProjectControllerOutcome {
        let Some(prefab) = self.scene.selected_prefab else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请在项目资源中明确选择 Prefab",
            );
        };
        self.execute_scene_edit(
            SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab,
                name: "Prefab Instance".into(),
            },
            "放置 Prefab",
            true,
        )
    }

    /// A display credential for one author snapshot. It is compared as an opaque value;
    /// possession does not bypass the session's live revision or resource authorization.
    pub fn scene_drop_target_id(&self) -> Option<String> {
        if !self.can_modify_project() || self.scene.error.is_some() {
            return None;
        }
        let key = self.scene_request_key()?;
        let snapshot = self.scene.snapshot.as_ref()?;
        if snapshot.project != key.project || snapshot.scene_asset != key.scene {
            return None;
        }
        Some(format!(
            "scene-drop:{}:{}:{}:{}:{}",
            key.project,
            key.scene,
            key.generation,
            snapshot.project_revision.value(),
            snapshot.author_revision,
        ))
    }

    /// Place the entry carried by the completed gesture, independent of Browser selection.
    pub fn scene_drop_resource(
        &mut self,
        target: &str,
        entry: ProjectBrowserEntryRef,
    ) -> ProjectControllerOutcome {
        if self.scene_drop_target_id().as_deref() != Some(target) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "放置目标已改变，请重新拖入当前场景",
            );
        }
        let resource =
            match self.resolve_entry_snapshot(&entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(resource) => resource,
                Err(error) => return error,
            };
        let name = resource.display_name.clone();
        let request = match (resource.key, resource.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                },
            ) => SceneEditRequest::InstantiatePrefab {
                parent: None,
                prefab: id,
                name: name.clone(),
            },
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Custom(kind),
                },
            ) if kind == "cell.effect" => SceneEditRequest::InstantiateEffect {
                parent: None,
                effect: id,
                name: name.clone(),
            },
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Custom(kind),
                },
            ) if kind == "gaussian-splat" => SceneEditRequest::InstantiateGaussian {
                parent: None,
                source: id,
                name: name.clone(),
            },
            _ => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "场景拖入只接受当前项目的单个 Prefab、特效或高斯模型",
                );
            }
        };
        // execute_scene_edit rechecks the live project revision, then prepares and applies
        // through the existing task host. A stale display credential never retargets itself.
        self.execute_scene_edit(request, "拖入场景资源", true)
    }

    pub fn scene_delete_entity(&mut self) -> ProjectControllerOutcome {
        self.scene_delete_entities(self.scene_selected_entities())
    }

    pub fn scene_rename_entity(
        &mut self,
        entity: SceneEntityId,
        name: impl Into<String>,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::RenameEntity {
                entity,
                name: name.into(),
            },
            "重命名场景实体",
            false,
        )
    }

    #[allow(dead_code)]
    pub fn scene_duplicate_entity(&mut self, entity: SceneEntityId) -> ProjectControllerOutcome {
        self.scene_duplicate_entities(vec![entity])
    }

    pub fn scene_save(&mut self) -> ProjectControllerOutcome {
        self.execute_scene_edit(
            SceneEditRequest::Save {
                message: "Cell Editor Scene save".into(),
            },
            "保存场景",
            false,
        )
    }

    #[cfg(test)]
    pub fn scene_import_glb(
        &mut self,
        bytes: Vec<u8>,
        source_name: String,
    ) -> ProjectControllerOutcome {
        self.scene_import_source_into(
            crate::gltf_source::GltfSource::self_contained(bytes, source_name),
            None,
        )
    }

    pub(crate) fn scene_import_target(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Result<(ProjectId, ProjectEntryRef), ProjectControllerOutcome> {
        if self.has_pending_operation() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍后导入",
            ));
        }
        if !self.can_modify_project() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "项目不可写",
            ));
        }
        let project = self.current_project_id().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "请先打开项目")
        })?;
        let destination = self.resolve_destination(Some(target))?;
        if !matches!(destination, ProjectEntryRef::Folder { .. }) {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请选择项目文件夹",
            ));
        }
        Ok((project, destination))
    }

    pub(crate) fn scene_import_source_into(
        &mut self,
        source: crate::gltf_source::GltfSource,
        destination: Option<ProjectEntryRef>,
    ) -> ProjectControllerOutcome {
        let crate::gltf_source::GltfSource {
            bytes,
            name: source_name,
            mut dependencies,
        } = source;
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再导入",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        if bytes.len() as u64 > scene_editor::MAX_SELF_CONTAINED_GLB_BYTES {
            return scene_controller_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "glTF 根文件超过 64 MiB 输入限制",
            );
        }
        let session = self.session.as_ref().unwrap().clone();
        let project = session.manifest().project_id;
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == project => current,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目身份不一致",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = cell_project::ProjectRevision::new(current.generation);
        let destination = if let Some(destination) = destination {
            let target = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
            match self.resolve_destination(Some(&target)) {
                Ok(current)
                    if current == destination
                        && (matches!(current, ProjectEntryRef::Folder { .. })
                            || current == (ProjectEntryRef::Project { id: project })) =>
                {
                    current
                }
                Ok(_) => {
                    return scene_controller_error(
                        ProjectSessionErrorCode::InvalidTarget,
                        "目标目录已改变，未导入模型",
                    );
                }
                Err(error) => return error,
            }
        } else {
            ProjectEntryRef::Project { id: project }
        };
        self.invalidate_scene_snapshot();
        let context = OperationContext::default();
        self.scene_import_cancel = Some(context.cancellation.clone());
        let dispatched = self.dispatch_task(
            move || async move {
                let result = scene_editor::import_gltf_source_auto_into(
                    session.as_ref(),
                    project,
                    revision,
                    &bytes,
                    &source_name,
                    &mut dependencies,
                    &mut cell_id::SystemIdGenerator,
                    context,
                    destination,
                    if cfg!(target_arch = "wasm32") {
                        scene_editor::GltfImportProfile::Standard
                    } else {
                        scene_editor::GltfImportProfile::Extended
                    },
                )
                .await;
                ProjectTaskEvent::SceneImportCompleted { project, result }
            },
            "正在导入 glTF…".into(),
        );
        if dispatched.error_code.is_some() {
            self.scene_import_cancel = None;
        }
        dispatched
    }

    pub fn scene_cancel_import(&mut self) -> ProjectControllerOutcome {
        if let Some(token) = &self.scene_import_cancel {
            token.cancel();
            outcome("已请求取消导入，正在等待结果与清理…")
        } else {
            outcome("当前没有正在进行的模型导入")
        }
    }

    pub fn scene_refresh(&mut self) -> ProjectControllerOutcome {
        if self.active_scene_asset().is_none() {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先打开一个 Scene",
            );
        }
        self.invalidate_scene_snapshot();
        self.start_scene_refresh()
            .unwrap_or_else(|| outcome("场景刷新已合并，将在当前项目操作完成后读取"))
    }

    #[cfg(feature = "scene-demo")]
    pub fn create_scene_demo(&mut self, request: ProjectCreateRequest) -> ProjectControllerOutcome {
        if self.has_open_project() || self.has_pending_operation() {
            return outcome("请在未打开项目且空闲的验收窗口创建新夹具");
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目服务尚未就绪");
        };
        self.dispatch_task(
            move || async move {
                match crate::scene_demo::create_demo(provider.as_ref(), request).await {
                    Ok(demo) => {
                        // The demo has already been saved. A discovery failure must not
                        // discard its session or turn the successful publication into failure.
                        let projects = provider.list_projects().await.unwrap_or_default();
                        ProjectTaskEvent::SceneDemoReady { demo, projects }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(error)),
                }
            },
            "正在创建独立三维验收工程…".into(),
        )
    }

    #[cfg(test)]
    pub fn close_project(&mut self) -> ProjectControllerOutcome {
        if self.tasks.is_pending() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再关闭项目",
            );
        }
        self.browser_state_writer.request_flush();
        self.reset_scene_state();
        self.session = None;
        self.model = ProjectExplorerModel::default();
        self.restored_browser_state = None;
        self.restored_scene_tool_state = None;
        self.browser_projection = BrowserProjection::Full;
        self.clear_clipboard();
        ProjectControllerOutcome {
            status: "已关闭项目".into(),
            model_changed: true,
            restore_browser_state: true,
            ..Default::default()
        }
    }

    fn current_scene_snapshot(&self) -> Result<&SceneResourceSnapshot, ProjectControllerOutcome> {
        let asset = self.active_scene_asset().ok_or_else(|| {
            scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前编辑器没有打开 Scene",
            )
        })?;
        let session = self.session.as_ref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "未打开项目")
        })?;
        if let Some(error) = &self.scene.error {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                format!("场景输入尚未就绪：{error}"),
            ));
        }
        let snapshot = self.scene.snapshot.as_deref().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::NotFound, "场景快照尚未加载")
        })?;
        let current = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if snapshot.project != session.manifest().project_id
            || snapshot.scene_asset != asset
            || current.project_id != snapshot.project
            || current.generation != snapshot.project_revision.value()
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "场景快照已过期，请刷新后编辑",
            ));
        }
        Ok(snapshot)
    }

    fn reject_stale_scene_input(
        &mut self,
        error: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if self.active_scene_asset().is_some() && self.scene.error.is_none() {
            self.invalidate_scene_snapshot();
            self.scene.error = Some(error.status.clone());
            self.start_scene_refresh();
        }
        error
    }

    fn scene_request_key(&self) -> Option<SceneRequestKey> {
        Some(SceneRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            scene: self.scene.asset?,
            generation: self.scene.generation.load(Ordering::Acquire),
        })
    }

    fn scene_request_is_current(&self, key: SceneRequestKey) -> bool {
        self.scene_request_key() == Some(key)
    }

    fn reset_scene_state(&mut self) {
        self.verified_author_revisions.clear();
        self.invalidate_blueprint_work();
        self.active_document = None;
        self.document_metadata.clear();
        self.document_revision = None;
        self.images.reset();
        self.asset_thumbnails.reset();
        self.material_previews.reset();
        self.model_previews.reset();
        self.blueprint_author = BlueprintControllerState::default();
        self.reset_ui_state();
        self.cancel_scene_load();
        // Keep the old token alive and invalidated for any completion still held by a caller.
        self.scene.generation.fetch_add(1, Ordering::AcqRel);
        self.scene = SceneControllerState {
            generation: self.scene.generation.clone(),
            ..Default::default()
        };
    }

    fn invalidate_scene_snapshot(&mut self) {
        self.invalidate_ui_snapshot();
        self.invalidate_scene_snapshot_only();
    }

    fn invalidate_scene_snapshot_only(&mut self) {
        self.cancel_scene_load();
        if let Some((_, read)) = &self.scene.pending_read {
            read.cancel();
        }
        self.scene.generation.fetch_add(1, Ordering::AcqRel);
        self.scene.refresh_retry_at = None;
        self.scene.refresh_retries = 0;
        self.scene.refresh_requested =
            self.active_scene_asset().is_some() && self.session.is_some();
        self.scene.error = self.scene.refresh_requested.then(|| "正在更新场景…".into());
    }

    fn select_browser_asset(&mut self, entry: &ProjectBrowserEntryRef) -> ProjectControllerOutcome {
        let snapshot =
            match self.resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    self.scene.browser_selection = None;
                    self.scene.selected_prefab = None;
                    return error;
                }
            };
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind } if is_raster_asset(asset_kind))
        {
            return self.open_asset(entry, false);
        }
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind }
            if self.editor_registry.route_asset(asset_kind, snapshot.relative_path.as_ref().map_or("", |path| path.as_str())).kind == EditorKind::Model)
        {
            return self.open_asset(entry, false);
        }
        if matches!(&snapshot.kind, ProjectEntryKind::Asset { asset_kind } if matches!(self.editor_registry.route(asset_kind).kind, EditorKind::Scene | EditorKind::Ui | EditorKind::Blueprint))
        {
            return self.open_asset(entry, true);
        }
        self.scene.browser_selection = match &snapshot.key {
            ProjectEntryRef::Asset { id } => Some(*id),
            _ => None,
        };
        self.scene.selected_prefab = match (snapshot.key, snapshot.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Prefab,
                },
            ) => Some(id),
            _ => None,
        };
        outcome(format!("已选择 {}", entry.entry_key))
    }

    /// Every edit is a separately prepared project transaction and one independent Undo step.
    /// A single revision-bound intent may wait for a disposable payload read to drain.
    /// Other busy requests are explicitly rejected; published writes are never replayed.
    #[cfg(all(feature = "memory-authoring-test", test))]
    pub fn enable_scene_session_edits_for_test(&mut self) -> Result<(), ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "Scene session mode",
                "no open project",
            )
        })?;
        self.scene.session_cursor = Some(session.edit_cursor()?);
        self.scene.session_edits = true;
        Ok(())
    }

    fn execute_scene_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.session_edits {
            return match request {
                SceneEditRequest::RenameEntity { .. }
                | SceneEditRequest::SetTranslationAxis { .. }
                | SceneEditRequest::SetTranslation { .. }
                | SceneEditRequest::SetTransform { .. } => {
                    self.execute_scene_session_author(SceneSessionPlan::Scalar(request), label)
                }
                SceneEditRequest::Save { .. } => self.save_scene_session_edits(label),
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此场景命令",
                ),
            };
        }
        if self.scene.pending_payload
            && self.tasks.is_pending()
            && !self.author_read_requested()
            && self.scene.queued_edit.is_none()
        {
            return self.queue_scene_edit(request, label, select_created);
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再编辑场景",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot.project_revision,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        let migrate_gaussian = matches!(&request, SceneEditRequest::InstantiateGaussian { .. })
            && self
                .scene
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.scene.schema_version < 5);
        let key = self.scene_request_key().expect("validated Scene identity");
        let session = self.session.as_ref().unwrap().clone();
        let generation = self.scene.generation.clone();
        let label = label.to_owned();
        let pending_label = label.clone();
        self.scene.pending = Some(key);
        self.scene.error = Some(format!("{pending_label}…"));
        let result = self.dispatch_task(
            move || async move {
                let migration = if migrate_gaussian {
                    match session
                        .execute_command(
                            ProjectCommand::MigrateDomains {
                                assets: vec![key.scene],
                            },
                            "升级场景格式以放置高斯模型（保留迁移备份）".into(),
                        )
                        .await
                    {
                        Ok(result) => Some(result),
                        Err(error) => {
                            return ProjectTaskEvent::SceneEditCompleted {
                                key,
                                label,
                                select_created,
                                migration: None,
                                result: Err(error),
                            };
                        }
                    }
                } else {
                    None
                };
                if migration.as_ref().is_some_and(|result| {
                    !matches!(
                        result.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
                    )
                }) {
                    return ProjectTaskEvent::SceneEditCompleted {
                        key,
                        label,
                        select_created,
                        migration,
                        result: Ok(None),
                    };
                }
                let revision = migration
                    .as_ref()
                    .map_or(revision, |result| result.revision);
                let result = async {
                    let cancelled = || {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            "Scene edit",
                            "Scene selection changed before the edit was published",
                        )
                    };
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    let prepared = scene_editor::prepare_scene_edit(
                        session.as_ref(),
                        SceneEditTarget {
                            project: key.project,
                            scene: key.scene,
                            expected_project_revision: revision,
                        },
                        request,
                        &label,
                        &mut cell_id::SystemIdGenerator,
                        OperationContext::default(),
                    )
                    .await?;
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    match prepared {
                        Some(prepared) => session.apply_prepared(prepared).await.map(Some),
                        None => Ok(None),
                    }
                }
                .await;
                ProjectTaskEvent::SceneEditCompleted {
                    key,
                    label,
                    select_created,
                    migration,
                    result,
                }
            },
            format!("{pending_label}…"),
        );
        if result.error_code.is_some() {
            self.scene.pending = None;
            self.scene.error = Some(result.status.clone());
        }
        result
    }

    #[cfg(feature = "memory-authoring-test")]
    fn execute_scene_session_author(
        &mut self,
        plan: SceneSessionPlan,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再编辑场景",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let snapshot = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        let revision = snapshot.project_revision;
        let Some(cursor) = self.scene.session_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "Scene 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let old = self.scene.snapshot.as_ref().unwrap().clone();
        let key = self.scene_request_key().expect("validated Scene identity");
        let generation = self.scene.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.scene.pending = Some(key);
        self.scene.error = Some(format!("{label}…"));
        let outcome = self.dispatch_task(
            move || async move {
                let result = async {
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            "Scene session edit",
                            "Scene selection changed before the edit was sent",
                        ));
                    }
                    let command = match plan {
                        SceneSessionPlan::Scalar(request) => {
                            let author = match session.session_author_image(
                                key.project,
                                key.scene,
                                revision,
                                cursor,
                                scene_editor::SceneSnapshotLimits::default().max_author_bytes,
                            ) {
                                Ok(image) => image.document,
                                Err(error)
                                    if error.code() == ProjectSessionErrorCode::Unsupported =>
                                {
                                    let saved = session
                                        .read_author_document(
                                            cell_project::ProjectAuthorDocumentRequest {
                                                project: key.project,
                                                asset: key.scene,
                                                expected_project_revision: revision,
                                                max_bytes:
                                                    scene_editor::SceneSnapshotLimits::default()
                                                        .max_author_bytes,
                                            },
                                            OperationContext::default(),
                                        )
                                        .await?;
                                    if saved.project != key.project
                                        || saved.asset != key.scene
                                        || saved.project_revision != revision
                                        || session.edit_cursor()? != cursor
                                    {
                                        return Err(ProjectSessionPortError::new(
                                            ProjectSessionErrorCode::RevisionConflict,
                                            "Scene session edit",
                                            "author baseline changed during read",
                                        ));
                                    }
                                    saved.document
                                }
                                Err(error) => return Err(error),
                            };
                            if author.domain != "cell.scene" {
                                return Err(ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::InvalidTarget,
                                    "Scene session edit",
                                    "author domain mismatch",
                                ));
                            }
                            let scene = scene_editor::SceneProjectAdapter::new()
                                .decode(&author.bytes)
                                .map_err(|error| {
                                    ProjectSessionPortError::new(
                                        ProjectSessionErrorCode::InvalidRequest,
                                        "Scene session edit",
                                        error.to_string(),
                                    )
                                })?;
                            scene_editor::plan_scene_scalar_edit(
                                key.scene,
                                &scene,
                                author.revision,
                                &request,
                                &mut cell_id::SystemIdGenerator,
                            )?
                        }
                        SceneSessionPlan::History(command) => Some(command),
                    };
                    let Some(command) = command else {
                        return Ok(None);
                    };
                    if generation.load(Ordering::Acquire) != key.generation {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            "Scene session edit",
                            "Scene selection changed before the edit was sent",
                        ));
                    }
                    session
                        .accept_session_edit(
                            cell_id::SystemIdGenerator.generate(),
                            command,
                            label.clone(),
                            revision,
                            cursor,
                        )
                        .await
                        .map(Some)
                }
                .await;
                let delivery = match &result {
                    Ok(Some(accepted))
                        if accepted.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        Some(
                            session
                                .session_author_image(
                                    key.project,
                                    key.scene,
                                    revision,
                                    accepted.to,
                                    scene_editor::SceneSnapshotLimits::default().max_author_bytes,
                                )
                                .and_then(|image| {
                                    if image.project != key.project
                                        || image.asset != key.scene
                                        || image.published_revision != revision
                                        || image.cursor != accepted.to
                                        || image.document.domain != "cell.scene"
                                    {
                                        return Err(ProjectSessionPortError::new(
                                            ProjectSessionErrorCode::InvalidTarget,
                                            "Scene session display",
                                            "author image identity mismatch",
                                        ));
                                    }
                                    old.with_scalar_author_body(
                                        &image.document.bytes,
                                        image.document.revision,
                                        image.document.dirty,
                                        cell_3d::projection::ProjectionLimits::default(),
                                    )
                                    .map(Arc::new)
                                }),
                        )
                    }
                    _ => None,
                };
                ProjectTaskEvent::SceneSessionEditCompleted {
                    key,
                    label,
                    result,
                    delivery,
                }
            },
            "正在接受 Scene 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.scene.pending = None;
            self.scene.error = Some(outcome.status.clone());
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    fn save_scene_session_edits(&mut self, label: &str) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        let Some(key) = self.scene_request_key() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前编辑器没有打开 Scene",
            );
        };
        let session = self.session.as_ref().unwrap().clone();
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == key.project => current,
            Ok(_) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "Scene 保存目标项目已切换",
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let revision = cell_project::ProjectRevision::new(current.generation);
        let Some(cursor) = self.scene.session_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "Scene 会话快照缺少冻结编辑序列，请重读",
            );
        };
        let label = label.to_owned();
        self.scene.pending = Some(key);
        self.scene.error = Some(format!("{label}…"));
        let outcome = self.dispatch_task(
            move || async move {
                let result = session
                    .save_all_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        label.clone(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::SceneSessionSaved { key, label, result }
            },
            "正在保存 Scene 会话…".into(),
        );
        if outcome.error_code.is_some() {
            self.scene.pending = None;
            self.scene.error = Some(outcome.status.clone());
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    fn resync_scene_session_scalar(
        &mut self,
        key: SceneRequestKey,
    ) -> Result<(), ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "Scene session resync",
                "no open project",
            )
        })?;
        let before = self.scene.snapshot.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "Scene session resync",
                "no retained scene",
            )
        })?;
        if before.project != key.project || before.scene_asset != key.scene {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "Scene session resync",
                "retained scene identity changed",
            ));
        }
        let cursor = session.edit_cursor()?;
        let image = session.session_author_image(
            key.project,
            key.scene,
            before.project_revision,
            cursor,
            scene_editor::SceneSnapshotLimits::default().max_author_bytes,
        )?;
        if image.project != key.project
            || image.asset != key.scene
            || image.published_revision != before.project_revision
            || image.cursor != cursor
            || image.document.domain != "cell.scene"
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "Scene session resync",
                "author image identity mismatch",
            ));
        }
        let updated = Arc::new(before.with_scalar_author_body(
            &image.document.bytes,
            image.document.revision,
            image.document.dirty,
            cell_3d::projection::ProjectionLimits::default(),
        )?);
        self.scene.session_cursor = Some(cursor);
        self.scene.session_author_cursors.insert(key.scene, cursor);
        self.scene.cached_load_plans.remove(&key.scene);
        self.scene
            .cached_snapshots
            .insert(key.scene, updated.clone());
        self.scene.snapshot = Some(updated);
        self.scene.error = None;
        Ok(())
    }

    /// At most one coalesced snapshot request waits behind the shared project task host.
    fn start_scene_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.scene.queued_edit.is_some() {
            return None;
        }
        if self.background_read_in_flight() {
            return None;
        }
        if let Some(result) = self.start_blueprint_refresh() {
            return Some(result);
        }
        if let Some(result) = self.start_ui_refresh() {
            return Some(result);
        }
        if (!self.scene.refresh_requested
            && (self.scene.load_plan.is_none() || self.scene.payload_loading_suspended))
            || self.tasks.is_pending()
        {
            return None;
        }
        if self
            .scene
            .refresh_retry_at
            .is_some_and(|time| Instant::now() < time)
        {
            return None;
        }
        self.scene.refresh_retry_at = None;
        let Some(key) = self.scene_request_key() else {
            self.cancel_scene_load();
            self.scene.refresh_requested = false;
            return None;
        };
        let session = self.session.as_ref().unwrap().clone();
        let current = match session.current_explorer_snapshot() {
            Ok(current) if current.project_id == key.project => current,
            Ok(_) => {
                self.scene.refresh_requested = false;
                self.scene.error = Some("项目快照身份不一致".into());
                return Some(scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "项目快照身份不一致",
                ));
            }
            Err(error) => {
                self.scene.refresh_requested = false;
                self.scene.error = Some(error.to_string());
                return Some(scene_port_outcome(error));
            }
        };
        // Validate against the authoritative full snapshot, never the paged Browser projection.
        let contains = |asset: AssetId, kind: AssetKind| {
            current.entries.iter().any(|entry| {
                entry.key == ProjectEntryRef::Asset { id: asset }
                    && entry.kind
                        == ProjectEntryKind::Asset {
                            asset_kind: kind.clone(),
                        }
            })
        };
        if self
            .scene
            .selected_prefab
            .is_some_and(|prefab| !contains(prefab, AssetKind::Prefab))
        {
            self.scene.selected_prefab = None;
        }
        if !contains(key.scene, AssetKind::Scene) {
            self.scene.refresh_requested = false;
            self.scene.asset = None;
            self.scene.selected_entity = None;
            self.scene.selected_entities.clear();
            self.scene.error = Some("打开的 Scene 已不存在，请明确打开另一个 Scene".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 Scene 已不存在",
            ));
        }
        let revision = cell_project::ProjectRevision::new(current.generation);
        let demand = self
            .scene
            .display_demand
            .unwrap_or(cell_3d::display::ResourceDemand::UNLIT);
        Some(self.dispatch_scene_load(key, session, revision, demand))
    }

    pub fn create_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 项目创建需要原生 .cell 路径");
            };
            let root = std::path::PathBuf::from(path);
            let name = root
                .file_stem()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
                .unwrap_or("Untitled")
                .to_owned();
            let Some(provider) = self.provider.clone() else {
                return outcome("项目存储服务未就绪");
            };
            self.dispatch_task(
                move || async move {
                    match cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                        .execute(cell_project::ProjectLifecycleRequest::create(
                            ProjectCreateRequest {
                                name,
                                locator: Some(ProjectLocator::DesktopPath(root)),
                            },
                        ))
                        .await
                        .into_session()
                    {
                        Ok(session) => ProjectTaskEvent::ProjectOpened {
                            label: format!("创建项目 · {}", session.manifest().name),
                            session,
                            projects: Vec::new(),
                            browser_state: None,
                            scene_tool_state: None,
                            scene_tool_warning: None,
                        },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                },
                "正在创建项目…".into(),
            )
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProjectName(name) = selection else {
                return outcome("Web 项目创建需要逻辑项目名称");
            };
            self.begin_web_create(name)
        }
    }

    pub fn open_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ProjectSelection::NativePath(path) = selection else {
                return outcome("Desktop 项目打开需要原生 .cell 路径");
            };
            self.open_project_path(std::path::Path::new(&path), "打开项目")
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ProjectSelection::WebProject(project) = selection else {
                return outcome("Web 项目打开需要逻辑 ProjectId");
            };
            self.begin_web_open(project)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn apply_startup(
        &mut self,
        startup: Result<DesktopProjectStartup, cell_project::DesktopProjectStartupError>,
    ) -> Option<ProjectControllerOutcome> {
        match startup {
            Ok(startup) => startup.path.map(|path| {
                self.open_project_path_with_access(&path, "打开项目", startup.access_mode)
            }),
            Err(error) => {
                self.model.state = ProjectExplorerState::Error;
                self.model.message = error.to_string();
                None
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_project_path(
        &mut self,
        path: &std::path::Path,
        label: &str,
    ) -> ProjectControllerOutcome {
        self.open_project_path_with_access(path, label, ProjectAccessMode::Writable)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_project_path_with_access(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
    ) -> ProjectControllerOutcome {
        if !self
            .browser_state_writer
            .flush_blocking(Duration::from_secs(2))
        {
            return controller_error(
                ProjectControllerErrorCode::Internal,
                "浏览器状态仍在保存，暂未切换项目，请稍后重试",
            );
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        let locator = ProjectLocator::DesktopPath(path.to_owned());
        let label = label.to_owned();
        let pending_status = format!("{label}…");
        self.dispatch_task(
            move || async move {
                match provider.open_project(locator, access_mode).await {
                    Ok(session) => {
                        let project = session.manifest().project_id;
                        let browser_state = provider
                            .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
                            .await
                            .ok()
                            .flatten()
                            .and_then(|bytes| decode_browser_state(&bytes));
                        let (scene_tool_state, scene_tool_warning) =
                            read_scene_tool_state(&provider, project).await;
                        ProjectTaskEvent::ProjectOpened {
                            label: format!("{label} · {}", session.manifest().name),
                            session,
                            projects: Vec::new(),
                            browser_state,
                            scene_tool_state,
                            scene_tool_warning,
                        }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                }
            },
            pending_status,
        )
    }

    pub fn save_project(&mut self) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits
            && self
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Blueprint)
        {
            return self.save_blueprint_session_edits("保存项目");
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits && self.active_ui_asset().is_some() {
            return self.save_ui_session_edits("保存项目");
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.session_edits && self.active_scene_asset().is_some() {
            return self.save_scene_session_edits("保存项目");
        }
        self.execute(
            ProjectCommand::CreateCheckpoint {
                message: "Cell Editor manual save".into(),
            },
            "保存项目",
            CommandCompletionEffects::default(),
        )
    }

    pub fn create_asset(
        &mut self,
        parent: Option<&ProjectBrowserEntryRef>,
        template: ProjectAssetTemplate,
    ) -> ProjectControllerOutcome {
        let parent = match self.resolve_destination(parent) {
            Ok(parent) => parent,
            Err(error) => return error,
        };
        let parent_key = entry_key(&parent);
        let (stem, extension, kind, label) = match template {
            ProjectAssetTemplate::Blueprint => (
                "New Blueprint",
                ".blueprint",
                AssetKind::Blueprint,
                "创建蓝图",
            ),
            ProjectAssetTemplate::Ui => {
                ("New UI", ".eui", AssetKind::Custom("ui".into()), "创建 UI")
            }
            ProjectAssetTemplate::Scene => ("New Scene", ".scene", AssetKind::Scene, "创建场景"),
        };
        let name = self.unique_child_name(&parent_key, stem, extension);
        self.execute(
            ProjectCommand::CreateAsset { parent, name, kind },
            label,
            CommandCompletionEffects::default(),
        )
    }

    pub fn copy_entries(
        &mut self,
        entries: Vec<ProjectBrowserEntryRef>,
        cut: bool,
    ) -> ProjectControllerOutcome {
        if entries.is_empty() {
            return outcome(if cut {
                "没有可剪切的项目资源"
            } else {
                "没有可复制的项目资源"
            });
        }
        let selected = match self.resolve_entry_snapshots(&entries) {
            Ok(selected) => selected,
            Err(error) => return error,
        };
        if selected
            .iter()
            .any(|item| item.kind == ProjectEntryKind::ProjectRoot)
        {
            return outcome("项目根目录不能放入项目剪贴板");
        }
        if !cut
            && selected
                .iter()
                .any(|item| item.kind == ProjectEntryKind::Folder)
        {
            return outcome("当前只支持复制资源；文件夹可使用剪切后粘贴移动");
        }
        let count = entries.len();
        let generation = self.next_clipboard_generation();
        self.clipboard = Some(ProjectClipboard {
            entries,
            cut,
            generation,
        });
        outcome(format!(
            "已{} {count} 个项目资源",
            if cut { "剪切" } else { "复制" }
        ))
    }

    pub fn paste_entries(
        &mut self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> ProjectControllerOutcome {
        let Some(clipboard) = self.clipboard.clone() else {
            return outcome("项目剪贴板为空");
        };
        let targets = match self.resolve_entries(&clipboard.entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "项目剪贴板中的资源已经变化".into();
                }
                return error;
            }
        };
        let destination = match self.resolve_destination(destination) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
        if clipboard.cut {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "粘贴移动",
                CommandCompletionEffects::clear_clipboard(clipboard.generation),
            )
        } else {
            let assets = targets
                .iter()
                .filter_map(|target| match target {
                    ProjectEntryRef::Asset { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if assets.len() != targets.len() {
                return outcome("当前只支持复制资源");
            }
            self.execute(
                ProjectCommand::DuplicateAssets {
                    assets,
                    destination,
                },
                "粘贴复制",
                CommandCompletionEffects::default(),
            )
        }
    }

    pub fn restored_browser_state(&self) -> Option<ProjectBrowserState> {
        self.restored_browser_state.clone()
    }

    /// Restored workspace preference; absent/invalid data uses the component default.
    pub fn restored_scene_tool_state(&self) -> Option<FloatingToolPanelState> {
        self.restored_scene_tool_state
    }

    /// Call only after a committed drag, reset, or explicit orientation change.
    /// Bind expected_project when restoring the view, so delayed actions cannot cross projects.
    /// Read-only author sessions may still save personal UI preferences, as with Browser state.
    pub fn persist_scene_tool_state(
        &mut self,
        expected_project: ProjectId,
        state: &FloatingToolPanelState,
    ) -> Option<ProjectControllerOutcome> {
        if self.current_project_id() != Some(expected_project) {
            return Some(controller_error(
                ProjectControllerErrorCode::StaleSource,
                "场景工具偏好所属项目已变化，未保存旧视图状态",
            ));
        }
        let Some(provider) = self.provider.clone() else {
            return Some(controller_error(
                ProjectControllerErrorCode::Internal,
                "项目存储服务未就绪，场景工具偏好未保存",
            ));
        };
        let bytes = match encode_scene_tool_state(state) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Some(controller_error(
                    ProjectControllerErrorCode::Internal,
                    format!("场景工具偏好无法编码：{error}"),
                ));
            }
        };
        let key = ProjectUserStateKey::new(expected_project, SCENE_TOOL_STATE_KEY);
        match self.browser_state_writer.queue(provider, key, bytes) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(scene_tool_write_warning(error)),
        }
    }

    pub fn save_browser_state(
        &mut self,
        state: &ProjectBrowserState,
    ) -> Option<ProjectControllerOutcome> {
        let (Some(provider), Some(session)) = (self.provider.clone(), self.session.as_ref()) else {
            return None;
        };
        let bytes = match encode_browser_state(state) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Some(controller_error(
                    ProjectControllerErrorCode::Internal,
                    format!("项目浏览器状态无法编码：{error}"),
                ));
            }
        };
        let key = ProjectUserStateKey::new(
            session.manifest().project_id,
            PROJECT_BROWSER_VIEW_STATE_KEY,
        );
        match self.browser_state_writer.queue(provider, key, bytes) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(browser_state_write_warning(None, error)),
        }
    }

    fn open_asset(
        &mut self,
        entry: &ProjectBrowserEntryRef,
        pinned: bool,
    ) -> ProjectControllerOutcome {
        let target = match self.resolve_entry(entry) {
            Ok(target) => target,
            Err(error) => return error,
        };
        let ProjectEntryRef::Asset { id } = target else {
            return outcome(format!("{} 不是可打开资源", entry.entry_key));
        };
        let catalog = match self.current_catalog() {
            Ok(catalog) => catalog,
            Err(error) => return outcome(error),
        };
        let Some(asset) = catalog.assets.get(&id) else {
            return outcome("资源已不存在");
        };
        let descriptor = self
            .editor_registry
            .route_asset(&asset.kind, asset.path.as_str());
        if (is_raster_asset(&asset.kind)
            || matches!(
                descriptor.kind,
                EditorKind::Model | EditorKind::Effect | EditorKind::Prefab
            ))
            && pinned
        {
            self.pin_image_document(id);
        }
        let name = asset.display_name.clone();
        self.scene.browser_selection = Some(id);
        self.scene.selected_prefab = (asset.kind == AssetKind::Prefab).then_some(id);
        if self.active_document == Some((id, descriptor.kind))
            && self.active_editor == descriptor.kind
        {
            return outcome(format!("已激活 {name}"));
        }
        let blueprint_had_error = self.blueprint_author_has_error();
        self.invalidate_blueprint_work();
        self.active_editor = descriptor.kind;
        self.active_document = Some((id, descriptor.kind));
        if descriptor.kind == EditorKind::Ui {
            if self.ui_author.asset != Some(id) {
                self.reset_ui_state();
            }
            self.ui_author.asset = Some(id);
            let reusable = self
                .session
                .as_ref()
                .and_then(|session| session.current_explorer_snapshot().ok())
                .as_ref()
                .is_some_and(|current| self.try_rebase_retained_ui(id, current));
            if !reusable {
                self.invalidate_ui_snapshot();
                self.start_ui_refresh();
            }
        } else if descriptor.kind == EditorKind::Blueprint {
            let reusable = !blueprint_had_error
                && self
                    .session
                    .as_ref()
                    .and_then(|session| session.current_explorer_snapshot().ok())
                    .as_ref()
                    .is_some_and(|current| self.try_rebase_retained_blueprint(id, current));
            if !reusable {
                self.start_blueprint_refresh();
            }
        }
        if descriptor.kind == EditorKind::Scene {
            let changed_scene = self.scene.asset != Some(id);
            if changed_scene {
                self.scene.selected_entity = None;
                self.scene.selected_entities.clear();
            }
            self.scene.asset = Some(id);
            if changed_scene {
                // Cancel only the previous Scene's unfinished reader. Completed immutable
                // snapshots remain retained by their open document entry below.
                self.invalidate_scene_snapshot();
                self.scene.snapshot = self.scene.cached_snapshots.get(&id).cloned();
                // The arriving document owns its demand, independent of the departed tab.
                self.scene.display_demand = self.scene.snapshot.as_ref().map(|s| s.demand);
            }
            let current = self
                .session
                .as_ref()
                .and_then(|session| session.current_explorer_snapshot().ok());
            if let Some(current) = current.as_ref() {
                self.try_rebase_retained_scene(id, current);
            }
            let reusable = self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                current.as_ref().is_some_and(|current| {
                    snapshot.project == current.project_id
                        && snapshot.scene_asset == id
                        && snapshot.project_revision.value() == current.generation
                })
            });
            if reusable {
                self.scene.refresh_requested = false;
                self.scene.error = None;
                if self.scene.load_plan.is_none()
                    && self.scene.pending.is_none_or(|pending| pending.scene != id)
                {
                    self.scene.load_plan = self
                        .scene
                        .cached_load_plans
                        .get(&id)
                        .filter(|plan| !plan.is_complete())
                        .cloned();
                }
            } else {
                if !changed_scene {
                    self.invalidate_scene_snapshot();
                }
                self.start_scene_refresh();
            }
        }
        if is_raster_asset(&asset.kind) {
            self.refresh_image_cache();
        }
        outcome(format!(
            "{} {} · {}",
            if pinned { "打开" } else { "Preview" },
            name,
            descriptor.title
        ))
    }

    pub fn handle(
        &mut self,
        source_id: &str,
        action: ProjectExplorerAction,
    ) -> ProjectControllerOutcome {
        if source_id != PROJECT_BROWSER_SOURCE_ID {
            return stale_source(source_id);
        }
        resource_browser::dispatch(self, source_id, action)
    }

    fn execute(
        &mut self,
        command: ProjectCommand,
        label: &str,
        effects: CommandCompletionEffects,
    ) -> ProjectControllerOutcome {
        if self.tasks.is_pending() {
            return outcome("项目操作正在进行，请稍候");
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits
            && self
                .active_document()
                .is_some_and(|(_, kind)| kind == EditorKind::Blueprint)
            && matches!(command, ProjectCommand::Undo | ProjectCommand::Redo)
        {
            return self.execute_blueprint_session_edit(command, label);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.session_edits
            && self.active_ui_asset().is_some()
            && matches!(command, ProjectCommand::Undo | ProjectCommand::Redo)
        {
            return self.execute_ui_session_edit(command, label);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.session_edits
            && self.active_scene_asset().is_some()
            && matches!(command, ProjectCommand::Undo | ProjectCommand::Redo)
        {
            return self.execute_scene_session_author(SceneSessionPlan::History(command), label);
        }
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let label = label.to_owned();
        let pending_label = label.clone();
        self.dispatch_task(
            move || async move {
                match session.execute_command(command, label.clone()).await {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            format!("{pending_label}…"),
        )
    }

    fn execute_drop(
        &mut self,
        source_id: &str,
        keys: Vec<String>,
        destination_key: String,
        copy: bool,
    ) -> ProjectControllerOutcome {
        let entries = keys
            .iter()
            .cloned()
            .map(|key| browser_entry(source_id, key))
            .collect::<Vec<_>>();
        let targets = match self.resolve_entries(&entries) {
            Ok(targets) => targets,
            Err(mut error) => {
                if error.error_code == Some(ProjectControllerErrorCode::StaleEntry) {
                    error.status = "拖放目标已变化，请刷新后重试".into();
                }
                return error;
            }
        };
        let destination = browser_entry(source_id, destination_key);
        let destination = match self.resolve_destination(Some(&destination)) {
            Ok(destination) => destination,
            Err(error) => return error,
        };
        if copy {
            let assets = targets
                .iter()
                .filter_map(|target| match target {
                    ProjectEntryRef::Asset { id } => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if assets.len() != targets.len() {
                return outcome("第一阶段只支持复制资源，文件夹请使用移动");
            }
            self.execute(
                ProjectCommand::DuplicateAssets {
                    assets,
                    destination,
                },
                "拖放复制",
                CommandCompletionEffects::default(),
            )
        } else {
            self.execute(
                ProjectCommand::MoveEntries {
                    targets,
                    destination,
                },
                "拖放移动",
                CommandCompletionEffects::default(),
            )
        }
    }

    fn refresh(&mut self) {
        if let Some(session) = self.session.clone() {
            if !self.tasks.is_pending() {
                if let Ok(snapshot) = session.current_explorer_snapshot() {
                    self.document_revision =
                        Some(cell_project::ProjectRevision::new(snapshot.generation));
                    self.document_metadata = document_metadata_from_snapshot(&snapshot);
                }
            }
            self.refresh_image_cache();
            self.refresh_asset_thumbnails();
            self.refresh_material_preview();
            self.refresh_model_preview();

            let mut snapshot =
                snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            if matches!(
                self.browser_projection,
                BrowserProjection::Directory(Some(_))
            ) && snapshot
                .as_ref()
                .is_err_and(|error| error.code() == ProjectSessionErrorCode::NotFound)
            {
                // Repair the view after its directory was deleted. Mutation
                // destinations continue to use the strict resolver.
                self.browser_projection = BrowserProjection::Directory(None);
                snapshot =
                    snapshot_from_session_projection(session.as_ref(), &self.browser_projection);
            }
            match snapshot
                .map_err(|error| error.to_string())
                .and_then(|snapshot| model_from_project_snapshot(session.as_ref(), &snapshot))
            {
                Ok(model) => self.model = model,
                Err(error) => {
                    self.model.state = ProjectExplorerState::Error;
                    self.model.message = error;
                }
            }
        }
    }

    fn refresh_external(&mut self) -> ProjectControllerOutcome {
        self.images.clear_failures();
        self.asset_thumbnails.clear_failures();
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        match session.poll_external_changes() {
            Ok(ProjectSessionExternalState::Unchanged) => {
                self.refresh();
                self.invalidate_scene_snapshot();
                self.start_scene_refresh();
                ProjectControllerOutcome {
                    status: "已从 ProjectSession 刷新项目树".into(),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            Ok(ProjectSessionExternalState::ReloadAvailable { paths }) => {
                let changed_paths = paths.len();
                self.dispatch_task(
                    move || async move {
                        match session.reload_external_changes().await {
                            Ok(()) => ProjectTaskEvent::ExternalReloaded { changed_paths },
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
                        }
                    },
                    "正在重新加载外部变化…".into(),
                )
            }
            Ok(ProjectSessionExternalState::Conflict { paths }) => {
                self.model.state = ProjectExplorerState::Conflict;
                self.model.message = format!("{} 个外部变化与本地历史冲突", paths.len());
                ProjectControllerOutcome {
                    status: self.model.message.clone(),
                    model_changed: true,
                    error_code: Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::ExternalConflict,
                    )),
                    ..ProjectControllerOutcome::default()
                }
            }
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
        }
    }

    fn resolve_entries(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntryRef>, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshots(entries)?
            .into_iter()
            .map(|entry| entry.key)
            .collect())
    }

    fn resolve_entry(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        Ok(self
            .resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry)?
            .key)
    }

    fn resolve_entry_snapshot(
        &self,
        entry: &ProjectBrowserEntryRef,
        missing_code: ProjectControllerErrorCode,
    ) -> Result<ProjectEntrySnapshot, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(std::slice::from_ref(entry), missing_code)
            .map(|mut entries| entries.remove(0))
    }

    fn resolve_entry_snapshots(
        &self,
        entries: &[ProjectBrowserEntryRef],
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        self.resolve_entry_snapshots_with_code(entries, ProjectControllerErrorCode::StaleEntry)
    }

    fn resolve_entry_snapshots_with_code(
        &self,
        entries: &[ProjectBrowserEntryRef],
        missing_code: ProjectControllerErrorCode,
    ) -> Result<Vec<ProjectEntrySnapshot>, ProjectControllerOutcome> {
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.source_id != PROJECT_BROWSER_SOURCE_ID)
        {
            return Err(stale_source(&entry.source_id));
        }
        let Some(session) = self.session.as_ref() else {
            return Err(controller_error(
                ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                "未打开项目",
            ));
        };
        let snapshot = session.current_explorer_snapshot().map_err(|error| {
            controller_error(
                ProjectControllerErrorCode::Session(error.code()),
                error.to_string(),
            )
        })?;
        let mut resolved = Vec::with_capacity(entries.len());
        for reference in entries {
            let Some(entry) = snapshot
                .entries
                .iter()
                .find(|entry| entry_key(&entry.key) == reference.entry_key)
            else {
                return Err(controller_error(
                    missing_code,
                    format!("项目条目 {} 已经变化，请刷新后重试", reference.entry_key),
                ));
            };
            resolved.push(entry.clone());
        }
        Ok(resolved)
    }

    fn resolve_destination(
        &self,
        destination: Option<&ProjectBrowserEntryRef>,
    ) -> Result<ProjectEntryRef, ProjectControllerOutcome> {
        let Some(destination) = destination else {
            let Some(session) = self.session.as_ref() else {
                return Err(controller_error(
                    ProjectControllerErrorCode::Session(ProjectSessionErrorCode::NotFound),
                    "未打开项目",
                ));
            };
            return Ok(ProjectEntryRef::Project {
                id: session.manifest().project_id,
            });
        };
        let entry =
            self.resolve_entry_snapshot(destination, ProjectControllerErrorCode::StaleDestination)?;
        match entry.kind {
            ProjectEntryKind::ProjectRoot | ProjectEntryKind::Folder => Ok(entry.key),
            _ => Err(controller_error(
                ProjectControllerErrorCode::InvalidDestination,
                format!("{} 不是有效的项目目标目录", destination.entry_key),
            )),
        }
    }

    fn next_clipboard_generation(&mut self) -> u64 {
        self.clipboard_generation = self.clipboard_generation.wrapping_add(1).max(1);
        self.clipboard_generation
    }

    fn clear_clipboard(&mut self) {
        self.next_clipboard_generation();
        self.clipboard = None;
    }

    fn clear_clipboard_if_generation(&mut self, generation: u64) {
        if self
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.generation == generation)
        {
            self.clear_clipboard();
        }
    }

    fn unique_child_name(&self, parent: &str, stem: &str, extension: &str) -> String {
        let labels = self
            .model
            .items
            .iter()
            .filter(|item| item.parent_key.as_deref() == Some(parent))
            .map(|item| item.label.as_str())
            .collect::<std::collections::BTreeSet<_>>();
        (1..=10_000)
            .map(|index| {
                if index == 1 {
                    format!("{stem}{extension}")
                } else {
                    format!("{stem} {index}{extension}")
                }
            })
            .find(|candidate| !labels.contains(candidate.as_str()))
            .unwrap_or_else(|| format!("{stem} 10001{extension}"))
    }

    fn current_catalog(&self) -> Result<db::ResourceCatalog, String> {
        self.session
            .as_ref()
            .ok_or_else(|| "未打开项目".to_owned())?
            .current_catalog()
            .map_err(|error| error.to_string())
    }

    #[cfg(test)]
    pub(crate) fn history_state_for_test(&self) -> cell_project::ProjectHistoryState {
        self.session.as_ref().unwrap().history_state().unwrap()
    }

    #[cfg(test)]
    pub(crate) fn current_catalog_for_test(&self) -> Result<db::ResourceCatalog, String> {
        self.current_catalog()
    }

    /// A deterministic first-writer barrier for real host interaction regressions.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn pause_writer_for_test(&mut self) -> std::sync::mpsc::Sender<()> {
        assert!(!self.tasks.is_pending());
        let (send, receive) = std::sync::mpsc::channel();
        let receive = Arc::new(std::sync::Mutex::new(Some(receive)));
        self.tasks = ProjectTaskHost::with_spawner(Arc::new(move |name, task| {
            let receive = receive.lock().unwrap().take();
            std::thread::Builder::new()
                .name(name.into())
                .spawn(move || {
                    if receive.is_none_or(|gate| gate.recv().is_ok()) {
                        task();
                    }
                })
                .map(|_| ())
        }));
        send
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_user_state_root_for_test(&mut self, root: std::path::PathBuf) {
        self.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            root,
        )));
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if !self.tasks.is_pending() {
            // Web temporarily lends its resource cell to reads and writes. Preserve the
            // last known access only for presentation while our own task owns that cell.
            self.scene.presentation_write_access = self.has_project_write_access();
        }
        self.cancel_background_reads();
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn dispatch_task<Factory, F>(
        &mut self,
        factory: Factory,
        pending_status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        if !self.tasks.is_pending() {
            // Web temporarily lends its resource cell to reads and writes. Preserve the
            // last known access only for presentation while our own task owns that cell.
            self.scene.presentation_write_access = self.has_project_write_access();
        }
        self.cancel_background_reads();
        match self.tasks.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(pending_status),
            Ok(ProjectTaskDispatch::Busy) => outcome("项目操作正在进行，请稍候"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }

    fn apply_task_event(&mut self, event: ProjectTaskEvent) -> ProjectControllerOutcome {
        match event {
            ProjectTaskEvent::PackageExported(result) => match result {
                Ok(export) => {
                    self.package_export = Some(export.bytes);
                    outcome(format!(
                        "已打包 {} 项资源及依赖，请选择项目外的保存位置",
                        export.asset_count
                    ))
                }
                Err(error) => scene_port_outcome(error),
            },
            ProjectTaskEvent::PackageImportCompleted { migration, result } => {
                let migration_applied = matches!(
                    migration.status,
                    ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
                );
                let migrated = self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                    result: migration,
                    label: "准备资源包项目格式".into(),
                    effects: CommandCompletionEffects::default(),
                });
                if !migration_applied {
                    return migrated;
                }
                match result {
                    Some(Ok(result)) => self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "导入资源包".into(),
                        effects: CommandCompletionEffects::default(),
                    }),
                    Some(Err(error)) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
                    None => migrated,
                }
            }
            ProjectTaskEvent::Blueprint(event) => self.apply_blueprint_event(event),
            ProjectTaskEvent::Ui(event) => self.apply_ui_event(event),
            #[cfg(feature = "scene-demo")]
            ProjectTaskEvent::SceneDemoReady { demo, projects } => {
                let scene = demo.scene;
                let mut result = self.apply_task_event(ProjectTaskEvent::ProjectOpened {
                    session: demo.session,
                    projects,
                    label: "已保存独立三维验收工程".into(),
                    browser_state: None,
                    scene_tool_state: None,
                    scene_tool_warning: None,
                });
                if result.error_code.is_none() {
                    let opened = self.handle(
                        PROJECT_BROWSER_SOURCE_ID,
                        ProjectExplorerAction::OpenPinned {
                            key: scene.to_string(),
                        },
                    );
                    result.status = opened.status;
                    result.error_code = opened.error_code;
                }
                result
            }
            ProjectTaskEvent::ProviderReady { provider, projects } => {
                self.provider = Some(provider);
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = projects;
                ProjectControllerOutcome {
                    status: "项目服务已就绪".into(),
                    project_list_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::ProjectOpened {
                session,
                projects,
                label,
                browser_state,
                scene_tool_state,
                scene_tool_warning,
            } => {
                let already_open = self.session.as_ref().is_some_and(|current| {
                    current.manifest().project_id == session.manifest().project_id
                });
                if self.session.is_some() {
                    self.browser_state_writer.request_flush();
                }
                if let Err(message) = register_session_adapters(session.as_ref()) {
                    return self.apply_task_failure(ProjectTaskFailure::Internal(message));
                }
                self.reset_scene_state();
                self.session = Some(session);
                #[cfg(target_arch = "wasm32")]
                {
                    self.web.projects = projects;
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let _ = projects;
                }
                self.restored_browser_state = browser_state;
                self.restored_scene_tool_state = scene_tool_state;
                if let Some(warning) = scene_tool_warning {
                    self.browser_state_warnings.push_back(controller_error(
                        ProjectControllerErrorCode::Internal,
                        warning,
                    ));
                }
                self.browser_projection = BrowserProjection::Full;
                self.clear_clipboard();
                self.refresh();
                ProjectControllerOutcome {
                    status: if already_open {
                        format!("{label}（已打开）")
                    } else {
                        label
                    },
                    model_changed: true,
                    project_list_changed: cfg!(target_arch = "wasm32"),
                    restore_browser_state: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::CommandCompleted {
                result,
                label,
                effects,
            } => {
                self.scene_import_cancel = None;
                let retained_scene_stale = self
                    .scene
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.project_revision != result.revision);
                if result.status == ProjectCommandStatus::Applied
                    && !effects.preserve_ui_snapshot
                    && result.diff.isolated_author_edit().is_some()
                {
                    // Catalog proof is deferred until an inactive document returns.
                    // An active editor still refreshes conservatively, but never
                    // invalidates another domain's inactive retained view.
                    if self.active_scene_asset().is_some() {
                        self.invalidate_scene_snapshot_only();
                    }
                    if self.active_ui_asset().is_some() {
                        self.invalidate_ui_snapshot();
                    }
                } else if (result.status == ProjectCommandStatus::Applied
                    && !effects.preserve_ui_snapshot)
                    || result.status == ProjectCommandStatus::Conflict
                    || (result.status != ProjectCommandStatus::Applied && retained_scene_stale)
                {
                    self.invalidate_scene_snapshot();
                }
                if result.status == ProjectCommandStatus::Applied {
                    self.record_verified_author_edit(&result);
                    if let Some(generation) = effects.clear_clipboard_generation {
                        self.clear_clipboard_if_generation(generation);
                    }
                    self.refresh();
                    ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", result.revision.value()),
                        model_changed: true,
                        finish_rename: effects.finish_rename,
                        ..ProjectControllerOutcome::default()
                    }
                } else {
                    let diagnostic = result.diagnostics.first();
                    let message = diagnostic
                        .map_or_else(|| format!("{label}失败"), |value| value.message.clone());
                    let conflict = result.status == ProjectCommandStatus::Conflict;
                    if conflict {
                        self.model.state = ProjectExplorerState::Conflict;
                        self.model.message = message.clone();
                    }
                    ProjectControllerOutcome {
                        status: message,
                        model_changed: conflict,
                        discard_submitted_edit: true,
                        error_code: diagnostic
                            .map(|value| ProjectControllerErrorCode::Command(value.code)),
                        ..ProjectControllerOutcome::default()
                    }
                }
            }
            ProjectTaskEvent::ExternalReloaded { changed_paths } => {
                self.refresh();
                self.invalidate_scene_snapshot();
                ProjectControllerOutcome {
                    status: format!("已重新加载 {changed_paths} 个外部变化"),
                    model_changed: true,
                    ..ProjectControllerOutcome::default()
                }
            }
            ProjectTaskEvent::SceneImportCompleted { project, result } => {
                self.scene_import_cancel = None;
                if self
                    .session
                    .as_ref()
                    .is_none_or(|session| session.manifest().project_id != project)
                {
                    return completed_scene_import(outcome("原项目导入已结束，当前项目保持不变"));
                }
                completed_scene_import(match result {
                    Ok(imported) => {
                        self.scene.browser_selection = Some(imported.prefab);
                        self.scene.selected_prefab = Some(imported.prefab);
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: imported.applied,
                            label: "导入 glTF".into(),
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Err(scene_editor::GltfImportError::NotApplied(result)) => self
                        .apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label: "导入 glTF".into(),
                            effects: CommandCompletionEffects::default(),
                        }),
                    Err(error) => {
                        self.invalidate_scene_snapshot();
                        if matches!(
                            &error,
                            scene_editor::GltfImportError::Import(
                                cell_3d_tools::ImportError::Cancelled
                            )
                        ) || matches!(&error, scene_editor::GltfImportError::Session(e) if e.code() == ProjectSessionErrorCode::Cancelled)
                        {
                            return completed_scene_import(outcome(
                                "模型导入已取消，项目保持此前状态",
                            ));
                        }
                        let code = match &error {
                            scene_editor::GltfImportError::Session(error) => {
                                ProjectControllerErrorCode::Session(error.code())
                            }
                            scene_editor::GltfImportError::InvalidInput(_) => {
                                ProjectControllerErrorCode::Session(
                                    ProjectSessionErrorCode::InvalidRequest,
                                )
                            }
                            scene_editor::GltfImportError::Cleanup { .. } => {
                                ProjectControllerErrorCode::Internal
                            }
                            _ => ProjectControllerErrorCode::Import,
                        };
                        controller_error(code, error.to_string())
                    }
                })
            }
            ProjectTaskEvent::SceneLoadAdvanced { key, result } => {
                self.apply_scene_load_batch(key, result)
            }
            ProjectTaskEvent::SceneSnapshotLoaded { key, result } => {
                let cancelled = if self
                    .scene
                    .pending_read
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == key)
                {
                    self.scene.pending_read.take().unwrap().1.finish()
                } else {
                    false
                };
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                    self.scene.pending_payload = false;
                }
                if !self.scene_request_is_current(key) {
                    return outcome(self.scene_status());
                }
                if cancelled
                    || result
                        .as_ref()
                        .err()
                        .is_some_and(|e| e.code() == ProjectSessionErrorCode::Cancelled)
                {
                    self.scene.refresh_requested = true;
                    return outcome("场景只读任务已取消，等待重新调度");
                }
                match result {
                    Ok(snapshot) => {
                        #[cfg(feature = "memory-authoring-test")]
                        if self.scene.session_edits
                            && self.scene.session_author_cursors.contains_key(&key.scene)
                            && self
                                .scene
                                .cached_snapshots
                                .get(&key.scene)
                                .is_some_and(|retained| {
                                    retained.project_revision == snapshot.project_revision
                                })
                        {
                            return outcome("已忽略旧 Head 的 Scene 读取回执；会话作者视图仍保留");
                        }
                        self.scene.refresh_retries = 0;
                        self.scene.refresh_retry_at = None;
                        if snapshot.project != key.project || snapshot.scene_asset != key.scene {
                            self.scene.error = Some("场景快照身份与请求不一致".into());
                            return scene_controller_error(
                                ProjectSessionErrorCode::InvalidTarget,
                                "场景快照身份与请求不一致",
                            );
                        }
                        let current =
                            match self.session.as_ref().unwrap().current_explorer_snapshot() {
                                Ok(current) => current,
                                Err(error) => {
                                    self.scene.error = Some(error.to_string());
                                    return scene_port_outcome(error);
                                }
                            };
                        if current.project_id != key.project
                            || current.generation != snapshot.project_revision.value()
                        {
                            self.invalidate_scene_snapshot();
                            return outcome("场景读取期间项目版本已变化，正在重新读取…");
                        }
                        self.scene
                            .selected_entities
                            .retain(|entity| snapshot.scene.entities.contains_key(entity));
                        if self
                            .scene
                            .selected_entity
                            .is_some_and(|entity| !self.scene.selected_entities.contains(&entity))
                        {
                            self.scene.selected_entity =
                                self.scene.selected_entities.last().copied();
                        }
                        self.scene
                            .cached_snapshots
                            .insert(snapshot.scene_asset, snapshot.clone());
                        #[cfg(feature = "memory-authoring-test")]
                        self.scene
                            .session_author_cursors
                            .remove(&snapshot.scene_asset);
                        self.scene.snapshot = Some(snapshot);
                        self.scene.error = None;
                        outcome(self.scene_status())
                    }
                    Err(error) => {
                        if error.code() == ProjectSessionErrorCode::Busy
                            && self.scene.refresh_retries < 16
                        {
                            self.scene.refresh_retries += 1;
                            self.scene.refresh_retry_at = Some(
                                Instant::now()
                                    + Duration::from_millis(
                                        200 * u64::from(self.scene.refresh_retries.min(5)),
                                    ),
                            );
                            self.scene.refresh_requested = true;
                            self.scene.error = Some("资源读取被占用，正在重试场景快照…".into());
                            return outcome("资源读取被占用，正在重试场景快照…");
                        }
                        self.scene.error = Some(error.to_string());
                        scene_port_outcome(error)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionEditCompleted {
                key,
                label,
                result,
                delivery,
            } => {
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                }
                let current = self.scene_request_is_current(key);
                let accepted = match result {
                    Ok(Some(result))
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(Some(result)) => {
                        if current {
                            if result.status == cell_project::ProjectSessionEditStatus::Conflict
                                && self.resync_scene_session_scalar(key).is_ok()
                            {
                                return scene_controller_error(
                                    ProjectSessionErrorCode::RevisionConflict,
                                    "Scene 会话基线已变化，已重新同步作者视图；旧操作未提交",
                                );
                            }
                            self.scene.error =
                                Some(format!("Scene 会话编辑被拒绝：{:?}", result.status,));
                        }
                        return scene_controller_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                    }
                    Ok(None) => {
                        self.scene.error = None;
                        return outcome(format!("{label}：没有需要提交的修改"));
                    }
                    Err(error) => {
                        if current {
                            if error.code() == ProjectSessionErrorCode::RevisionConflict
                                && self.resync_scene_session_scalar(key).is_ok()
                            {
                                return scene_port_outcome(error);
                            }
                            self.scene.error = Some(error.to_string());
                        }
                        return scene_port_outcome(error);
                    }
                };
                if self.current_project_id() != Some(key.project) {
                    return outcome("原项目 Scene 编辑已被会话接受");
                }
                self.scene.session_cursor = Some(accepted.to);
                self.scene
                    .session_author_cursors
                    .insert(key.scene, accepted.to);
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(item) = self
                    .model
                    .items
                    .iter_mut()
                    .find(|item| item.key == key.scene.to_string())
                {
                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                }
                if !current {
                    if let Some(Ok(snapshot)) = delivery.as_ref()
                        && snapshot.project == key.project
                        && snapshot.scene_asset == key.scene
                    {
                        self.scene.cached_load_plans.remove(&key.scene);
                        self.scene
                            .cached_snapshots
                            .insert(key.scene, snapshot.clone());
                    }
                    return outcome("Scene 编辑已接受；切回时重新投影");
                }
                return match delivery {
                    Some(Ok(snapshot))
                        if snapshot.project == key.project && snapshot.scene_asset == key.scene =>
                    {
                        self.scene.cached_load_plans.remove(&key.scene);
                        self.scene
                            .cached_snapshots
                            .insert(key.scene, snapshot.clone());
                        self.scene.snapshot = Some(snapshot);
                        self.scene.error = None;
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        self.scene.error = Some("Scene 已接受，回显等待保存后重新读取".into());
                        outcome("Scene 已接受，回显等待保存后重新读取")
                    }
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionSaved { key, label, result } => {
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                }
                return match result {
                    Ok(saved) if self.current_project_id() == Some(key.project) => {
                        self.scene.error = None;
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: saved.command,
                            label,
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Ok(_) => outcome("原项目 Scene 会话保存已完成"),
                    Err(error) => {
                        if self.scene_request_is_current(key) {
                            self.scene.error = Some(error.to_string());
                        }
                        scene_port_outcome(error)
                    }
                };
            }
            ProjectTaskEvent::SceneEditCompleted {
                key,
                label,
                select_created,
                migration,
                result,
            } => {
                if self.scene.pending == Some(key) {
                    self.scene.pending = None;
                }
                let same_project = self
                    .session
                    .as_ref()
                    .is_some_and(|session| session.manifest().project_id == key.project);
                let current = self.scene_request_is_current(key);
                let migration_outcome = migration.map(|migration| {
                    let applied = matches!(
                        migration.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
                    );
                    let outcome = self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result: migration,
                        label: "升级场景格式以放置高斯模型".into(),
                        effects: CommandCompletionEffects::default(),
                    });
                    (applied, outcome)
                });
                if migration_outcome
                    .as_ref()
                    .is_some_and(|(applied, _)| !*applied)
                {
                    return migration_outcome.unwrap().1;
                }
                let mut migration_outcome = migration_outcome.map(|(_, outcome)| outcome);
                match result {
                    Ok(Some(result)) if same_project => {
                        // A published edit must always update the one Browser/history projection,
                        // even if the user switched Scene or editor while application was pending.
                        if current && select_created {
                            let roots = scene_editor::created_scene_entities(&result, key.scene);
                            if !roots.is_empty() {
                                self.scene.selected_entity = roots.first().copied();
                                self.scene.selected_entities = roots;
                            }
                        }
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label,
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Ok(Some(_)) => outcome("原项目操作已完成，当前项目保持不变"),
                    Ok(None) => {
                        if let Some(outcome) = migration_outcome.take() {
                            return outcome;
                        }
                        if current {
                            self.invalidate_scene_snapshot();
                        }
                        ProjectControllerOutcome {
                            discard_submitted_edit: current,
                            ..outcome(format!("{label}：没有需要提交的修改"))
                        }
                    }
                    Err(error) => {
                        if current {
                            // Even a failed provider response may follow an externally advanced
                            // revision. Keep the old picture and re-read before allowing edits.
                            self.invalidate_scene_snapshot();
                            self.scene.error = Some(error.to_string());
                            ProjectControllerOutcome {
                                discard_submitted_edit: true,
                                ..scene_port_outcome(error)
                            }
                        } else {
                            outcome(self.scene_status())
                        }
                    }
                }
            }
            ProjectTaskEvent::Failed(failure) => {
                self.scene_import_cancel = None;
                self.apply_task_failure(failure)
            }
        }
    }

    fn apply_task_failure(&mut self, failure: ProjectTaskFailure) -> ProjectControllerOutcome {
        let (message, error_code) = match failure {
            ProjectTaskFailure::Session(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Session(error.code()),
            ),
            ProjectTaskFailure::Store(error) => (
                error.to_string(),
                ProjectControllerErrorCode::Store(error.code()),
            ),
            ProjectTaskFailure::Internal(message) => {
                (message, ProjectControllerErrorCode::Internal)
            }
        };
        let conflict = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
                    | ProjectSessionErrorCode::ExternalConflict
            )
        );
        let faulted = matches!(
            error_code,
            ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::FaultedSession | ProjectSessionErrorCode::RecoveryRequired
            )
        );
        let model_changed = self.session.is_none() || conflict || faulted;
        if model_changed {
            self.model.state = if conflict {
                ProjectExplorerState::Conflict
            } else {
                ProjectExplorerState::Error
            };
            self.model.message.clone_from(&message);
        }
        ProjectControllerOutcome {
            status: message,
            model_changed,
            error_code: Some(error_code),
            discard_submitted_edit: true,
            ..ProjectControllerOutcome::default()
        }
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        self.resource_cache.wake_cancelled_waiters();
        let cancelled_reads_drained = self.schedule_read_priority();
        self.collect_browser_state_completions();
        if let Some(event) = self.tasks.poll() {
            let mut result = match event {
                Ok(event) => self.apply_task_event(event),
                Err(error) => {
                    self.ui_task_failed();
                    self.blueprint_task_failed();
                    self.scene.pending_read = None;
                    self.scene.pending_payload = false;
                    if self.scene.pending.take().is_some() {
                        self.refresh();
                        self.invalidate_scene_snapshot();
                    }
                    self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string()))
                }
            };
            if let Some(queued) = self.start_queued_scene_edit(&result) {
                result = queued;
            }
            if self.author_read_requested()
                && let Some(refresh) = self.start_scene_refresh()
                && refresh.error_code.is_some()
            {
                result.status = format!("{} · {}", result.status, refresh.status);
                result.error_code = refresh.error_code;
                result.discard_submitted_edit = true;
            }
            return Some(result);
        }
        if let Some(result) = self.start_queued_scene_edit(&ProjectControllerOutcome::default()) {
            return Some(result);
        }
        if let Some(result) = self.start_scene_refresh() {
            return Some(result);
        }
        if !self.has_pending_operation() {
            if let Some(outcome) = self.poll_model_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_material_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_images() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_asset_thumbnails() {
                return Some(outcome);
            }
        }
        self.browser_state_warnings
            .pop_front()
            .or_else(|| cancelled_reads_drained.then(|| outcome("取消的后台读取已退出")))
    }

    fn collect_browser_state_completions(&mut self) {
        while let Some(completion) = self.browser_state_writer.poll_completed() {
            if let Err(error) = completion.result {
                let warning = if completion.key.state_key == SCENE_TOOL_STATE_KEY {
                    scene_tool_write_warning(error)
                } else {
                    browser_state_write_warning(Some(completion.generation), error)
                };
                self.browser_state_warnings.push_back(warning);
            }
        }
        if self.browser_state_writer.is_idle() {
            self.browser_state_poll_pending = false;
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn complete_pending_for_test(
        &mut self,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if !self.has_pending_operation() {
            return initial;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(outcome) = self.poll_async() {
                return outcome;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project task did not complete"
            );
            std::thread::yield_now();
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start_web_registry(&mut self) {
        let _ = self.tasks.dispatch(move || async move {
            let event = match WebProjectStoreProvider::open().await {
                Ok(provider) => {
                    let provider = web_provider_handle(provider);
                    match provider.list_projects().await {
                        Ok(projects) => ProjectTaskEvent::ProviderReady { provider, projects },
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                }
                Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
            };
            event
        });
    }

    #[cfg(target_arch = "wasm32")]
    pub fn import_local_project(
        &mut self,
        request: cell_project::ProjectImportRequest,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍后导入");
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let mut known_projects = self.web.projects.clone();
        self.dispatch_task(
            move || async move {
                match cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                    .execute(cell_project::ProjectLifecycleRequest::import(request))
                    .await
                    .into_session()
                {
                    Ok(session) => {
                        let manifest = session.manifest();
                        let label = format!("导入项目 · {}", manifest.name);
                        let projects = match provider.list_projects().await {
                            Ok(projects) => projects,
                            Err(_) => {
                                known_projects.retain(|p| p.project_id != manifest.project_id);
                                known_projects.push(ProjectStoreRecord {
                                    project_id: manifest.project_id,
                                    name: manifest.name.clone(),
                                    locator: ProjectLocator::BrowserProject(manifest.project_id),
                                });
                                known_projects
                            }
                        };
                        ProjectTaskEvent::ProjectOpened {
                            session,
                            projects,
                            label,
                            browser_state: None,
                            scene_tool_state: None,
                            scene_tool_warning: None,
                        }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                }
            },
            "正在校验并导入项目到浏览器…".into(),
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_create(&mut self, name: String) -> ProjectControllerOutcome {
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let pending_status = format!("正在创建 Web 项目“{}”…", name.trim());
        self.dispatch_task(
            move || async move {
                let event = match provider
                    .create_project(ProjectCreateRequest {
                        name,
                        locator: None,
                    })
                    .await
                {
                    Ok(session) => match provider.list_projects().await {
                        Ok(projects) => {
                            let label = format!("创建项目 · {}", session.manifest().name);
                            ProjectTaskEvent::ProjectOpened {
                                label,
                                browser_state: None,
                                scene_tool_state: None,
                                scene_tool_warning: None,
                                session,
                                projects,
                            }
                        }
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                };
                event
            },
            pending_status,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_open(&mut self, project: db::ProjectId) -> ProjectControllerOutcome {
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let flush = self.browser_state_writer.flush(Duration::from_secs(2));
        self.dispatch_task(
            move || async move {
                if !flush.await {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(
                        "浏览器状态仍在保存，暂未切换项目，请稍后重试".into(),
                    ));
                }
                let event = match provider
                    .open_project(
                        ProjectLocator::BrowserProject(project),
                        ProjectAccessMode::Writable,
                    )
                    .await
                {
                    Ok(session) => match provider.list_projects().await {
                        Ok(projects) => {
                            let browser_state = provider
                                .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
                                .await
                                .ok()
                                .flatten()
                                .and_then(|bytes| decode_browser_state(&bytes));
                            let (scene_tool_state, scene_tool_warning) =
                                read_scene_tool_state(&provider, project).await;
                            let label = format!("打开项目 · {}", session.manifest().name);
                            ProjectTaskEvent::ProjectOpened {
                                label,
                                session,
                                projects,
                                browser_state,
                                scene_tool_state,
                                scene_tool_warning,
                            }
                        }
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                };
                event
            },
            "正在打开 Web 项目…".into(),
        )
    }
}

#[cfg(target_arch = "wasm32")]
impl WebProjectRuntime {
    fn new() -> Self {
        Self {
            projects: Vec::new(),
        }
    }
}

impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
fn decode_image_preview(bytes: &[u8]) -> Result<ImagePreview, String> {
    crate::image_decode::decode_image_preview(bytes, "preview.png")
}

fn is_raster_asset(kind: &AssetKind) -> bool {
    matches!(kind, AssetKind::Image | AssetKind::Texture)
}

fn outcome(status: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        ..ProjectControllerOutcome::default()
    }
}

fn completed_scene_import(mut outcome: ProjectControllerOutcome) -> ProjectControllerOutcome {
    outcome.scene_import_completed = true;
    outcome
}

fn scene_controller_error(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectControllerOutcome {
    controller_error(ProjectControllerErrorCode::Session(code), message)
}

fn scene_port_outcome(error: ProjectSessionPortError) -> ProjectControllerOutcome {
    scene_controller_error(error.code(), error.to_string())
}

fn controller_error(
    code: ProjectControllerErrorCode,
    status: impl Into<String>,
) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        error_code: Some(code),
        ..ProjectControllerOutcome::default()
    }
}

fn browser_state_write_warning(
    generation: Option<u64>,
    error: ProjectStoreError,
) -> ProjectControllerOutcome {
    let generation = generation
        .map(|generation| format!("（generation {generation}）"))
        .unwrap_or_default();
    controller_error(
        ProjectControllerErrorCode::Store(error.code()),
        format!("项目浏览器状态保存失败{generation}：{error}"),
    )
}

fn stale_source(source_id: &str) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::StaleSource,
        format!("项目来源 {source_id} 已变化或尚未挂载"),
    )
}

fn browser_entry(source_id: &str, entry_key: impl Into<String>) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: source_id.to_owned(),
        entry_key: entry_key.into(),
    }
}

fn register_session_adapters(session: &dyn ProjectSessionPort) -> Result<(), String> {
    let registered = match session.registered_domain_names() {
        Ok(names) => names,
        Err(error)
            if error.code() == ProjectSessionErrorCode::Unsupported
                && session.access_mode().map_err(|e| e.to_string())?
                    == ProjectAccessMode::ReadOnly =>
        {
            return Ok(());
        }
        Err(error) => return Err(error.to_string()),
    };
    let adapters: Vec<Arc<dyn cell_project::ProjectDomainAdapter>> = vec![
        Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        Arc::new(ui_editor::UiProjectAdapter::layout_authoring()),
        Arc::new(scene_editor::SceneProjectAdapter::new_gaussian()),
        Arc::new(scene_editor::PrefabProjectAdapter::new_gaussian()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
        Arc::new(scene_editor::EffectAdapter::new()),
    ];
    for adapter in adapters {
        if !registered
            .iter()
            .any(|name| name == adapter.domain().as_str())
        {
            session
                .register_domain_adapter(adapter)
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[cfg(test)]
fn model_from_session(session: &dyn ProjectSessionPort) -> Result<ProjectExplorerModel, String> {
    model_from_session_projection(session, &BrowserProjection::Full)
}

#[cfg(test)]
fn model_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerModel, String> {
    let snapshot =
        snapshot_from_session_projection(session, projection).map_err(|error| error.to_string())?;
    model_from_project_snapshot(session, &snapshot)
}

fn document_metadata_from_snapshot(
    snapshot: &ProjectExplorerSnapshot,
) -> Vec<(AssetId, String, EditorKind)> {
    snapshot
        .entries
        .iter()
        .filter_map(|entry| {
            let ProjectEntryRef::Asset { id } = entry.key else {
                return None;
            };
            let ProjectEntryKind::Asset { asset_kind } = &entry.kind else {
                return None;
            };
            let kind = EditorRegistry::new()
                .route_asset(
                    asset_kind,
                    entry
                        .relative_path
                        .as_ref()
                        .map_or("", |path| path.as_str()),
                )
                .kind;
            (matches!(
                kind,
                EditorKind::Scene
                    | EditorKind::Prefab
                    | EditorKind::Ui
                    | EditorKind::Blueprint
                    | EditorKind::Material
                    | EditorKind::Model
                    | EditorKind::Effect
            ) || is_raster_asset(asset_kind))
            .then(|| (id, entry.display_name.clone(), kind))
        })
        .collect()
}

fn snapshot_from_session_projection(
    session: &dyn ProjectSessionPort,
    projection: &BrowserProjection,
) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
    match projection {
        BrowserProjection::Full => session.current_explorer_snapshot(),
        BrowserProjection::Directory(location) => {
            session.current_browser_snapshot(location.as_ref())
        }
    }
}

fn model_from_project_snapshot(
    session: &dyn ProjectSessionPort,
    snapshot: &ProjectExplorerSnapshot,
) -> Result<ProjectExplorerModel, String> {
    let mut model = explorer_model(
        snapshot,
        session.history_state().map_err(|error| error.to_string())?,
    );
    if session.access_mode().map_err(|error| error.to_string())? == ProjectAccessMode::ReadOnly {
        model.state = ProjectExplorerState::ReadOnly;
        model.can_undo = false;
        model.can_redo = false;
        for item in &mut model.items {
            item.capabilities.create = false;
            item.capabilities.rename = false;
            item.capabilities.duplicate = false;
            item.capabilities.delete = false;
        }
    }
    Ok(model)
}

#[derive(Serialize, Deserialize)]
struct StoredSceneToolState {
    schema_version: u32,
    state: FloatingToolPanelState,
}

fn encode_scene_tool_state(state: &FloatingToolPanelState) -> Result<Vec<u8>, String> {
    state.validate().map_err(|error| error.to_string())?;
    serde_json::to_vec(&StoredSceneToolState {
        schema_version: 1,
        state: *state,
    })
    .map_err(|error| error.to_string())
}

fn decode_scene_tool_state(bytes: &[u8]) -> Result<FloatingToolPanelState, String> {
    if bytes.len() > 16 * 1024 {
        return Err("偏好数据超过大小限制".into());
    }
    let stored: StoredSceneToolState =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if stored.schema_version != 1 {
        return Err("不支持的偏好版本".into());
    }
    stored.state.validate().map_err(|error| error.to_string())?;
    Ok(stored.state)
}

async fn read_scene_tool_state(
    provider: &ProjectStoreProviderHandle,
    project: ProjectId,
) -> (Option<FloatingToolPanelState>, Option<String>) {
    match provider
        .read_user_state(project, SCENE_TOOL_STATE_KEY)
        .await
    {
        Ok(None) => (None, None),
        Ok(Some(bytes)) => match decode_scene_tool_state(&bytes) {
            Ok(state) => (Some(state), None),
            Err(error) => (
                None,
                Some(format!("场景工具偏好无效，使用默认布局：{error}")),
            ),
        },
        Err(error) => (
            None,
            Some(format!("场景工具偏好读取失败，使用默认布局：{error}")),
        ),
    }
}

fn scene_tool_write_warning(error: ProjectStoreError) -> ProjectControllerOutcome {
    controller_error(
        ProjectControllerErrorCode::Store(error.code()),
        format!("场景工具偏好保存失败：{error}"),
    )
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    #[test]
    fn image_preview_decode_builds_rgba_thumbnail_and_preview() {
        let preview =
            decode_image_preview(include_bytes!("../fixtures/import-checker.png")).unwrap();
        assert_eq!(preview.source_size, (2, 2));
        assert_eq!((preview.thumbnail.width, preview.thumbnail.height), (2, 2));
        assert_eq!((preview.preview.width, preview.preview.height), (2, 2));
        assert_eq!(preview.thumbnail.pixels.len(), 16);
        assert_eq!(preview.preview.pixels.len(), 16);
    }

    #[test]
    fn imported_image_is_read_as_a_revisioned_preview_and_opens_a_document_tab() {
        let (_temporary, mut controller) = controller_fixture("ImagePreview");
        let project = controller.current_project_id().unwrap();
        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: "checker.png".into(),
                    bytes: include_bytes!("../fixtures/import-checker.png").to_vec(),
                }],
            },
        );
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| is_raster_asset(&asset.kind))
            .unwrap()
            .id;
        controller.set_visible_images(&[asset]);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while controller.image_preview(asset).is_none() {
            assert!(
                controller.image_preview_error(asset).is_none(),
                "image preview should decode: {:?}",
                controller.image_preview_error(asset)
            );
            let _ = controller.poll_async();
            assert!(
                std::time::Instant::now() < deadline,
                "image preview task did not complete"
            );
            std::thread::yield_now();
        }
        let preview = controller.image_preview(asset).unwrap();
        assert_eq!(preview.source_size, (2, 2));
        assert_eq!(preview.thumbnail.pixels.len(), 16);
        let opened = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        );
        assert!(opened.error_code.is_none(), "{}", opened.status);
        assert_eq!(
            controller.active_document(),
            Some((asset, EditorKind::Asset))
        );
        assert!(
            controller
                .document_catalog()
                .unwrap()
                .iter()
                .any(|(id, _, kind)| *id == asset && *kind == EditorKind::Asset)
        );
    }
    use cell_project::{ProjectStoreCapabilities, ProjectStoreFuture, ProjectStoreProvider};
    use eui_components::{ProjectExplorerItem, ProjectExplorerItemKind};

    struct FailingUserStateProvider;

    impl ProjectStoreProvider for FailingUserStateProvider {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            ProjectStoreCapabilities {
                persistent_user_state: true,
                ..ProjectStoreCapabilities::default()
            }
        }

        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn create_project(
            &self,
            _request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "create test project",
                })
            })
        }

        fn open_project(
            &self,
            _locator: ProjectLocator,
            _access_mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async {
                Err(ProjectStoreError::Unsupported {
                    operation: "open test project",
                })
            })
        }

        fn read_user_state(
            &self,
            _project: db::ProjectId,
            _key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            Box::pin(async { Ok(None) })
        }

        fn write_user_state(
            &self,
            _project: db::ProjectId,
            _key: &str,
            _bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            Box::pin(async {
                Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    "write browser state",
                    "injected user-state failure",
                ))
            })
        }
    }

    fn complete_task(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        if !controller.has_pending_operation() {
            return initial;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(outcome) = controller.poll_async() {
                return outcome;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "project task did not complete"
            );
            std::thread::yield_now();
        }
    }

    pub(super) fn controller_fixture(name: &str) -> (tempfile::TempDir, ProjectController) {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join(format!("{name}.cell"));
        let mut controller = ProjectController::new();
        let initial = controller.create_project(ProjectSelection::NativePath(
            root.to_string_lossy().into_owned(),
        ));
        let opened = complete_task(&mut controller, initial);
        assert!(opened.model_changed, "{}", opened.status);
        (temporary, controller)
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn actual_blueprint_adapter_accepts_in_memory_then_saves_and_reopens() {
        use blueprint_editor::{BlueprintProjectAdapter, author_commands::BlueprintAuthorPlan};
        use cell_id::IdGeneratorExt;
        use cell_project::ProjectSessionEditStatus;
        use cell_semantics::{SemanticActionRequest, SemanticValue};

        let (temporary, mut controller) = controller_fixture("MemoryBlueprintHost");
        let asset: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, asset);
        drain_scene_tasks(&mut controller, opened);
        let created =
            controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
                context: controller.blueprint_edit_context().unwrap(),
                kind: crate::blueprint_actions::BlueprintEditKind::Create {
                    template: blueprint_editor::NodeTemplate::Text,
                    position: math::Vec2::ZERO,
                },
            });
        drain_scene_tasks(&mut controller, created);
        let baseline = controller.blueprint_snapshot().unwrap().clone();
        let node = baseline.document.nodes[0].id;
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = session.edit_cursor().unwrap();
        let plan = BlueprintAuthorPlan::from_kind(
            asset,
            &baseline.document,
            crate::blueprint_actions::BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Accepted in session".into()),
            },
        )
        .unwrap()
        .unwrap();
        let accepted = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(baseline.document_revision),
                    dry_run: false,
                },
            },
            "Edit Blueprint in session".into(),
            baseline.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            baseline.project_revision.value(),
            "an accepted edit must not publish the project Head",
        );
        let image = session
            .session_author_image(
                project,
                asset,
                baseline.project_revision,
                accepted.to,
                8 * 1024 * 1024,
            )
            .unwrap();
        let graph = BlueprintProjectAdapter::new()
            .decode(&image.document.bytes)
            .unwrap();
        assert_eq!(graph.node(node).unwrap().title, "Accepted in session");

        let saved = pollster::block_on(session.save_all_session_edits(
            cell_id::SystemIdGenerator.generate(),
            "Save Blueprint session".into(),
            baseline.project_revision,
            accepted.to,
        ))
        .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, accepted.to);
        drop(session);
        drop(controller);

        let mut reopened = ProjectController::new();
        let root = temporary.path().join("MemoryBlueprintHost.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            root.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Accepted in session"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn blueprint_controller_session_edit_reprojects_before_explicit_save() {
        use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
        use cell_semantics::SemanticValue;

        let (temporary, mut controller) = controller_fixture("MemoryBlueprintGui");
        let asset: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        controller.enable_blueprint_session_edits_for_test();
        let opened = controller.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let baseline = controller.blueprint_snapshot().unwrap().project_revision;
        assert!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .edit_cursor
                .is_some()
        );

        let created = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::ZERO,
            },
        });
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
        let edited = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Immediate title".into()),
            },
        });
        assert!(
            drain_scene_tasks(&mut controller, edited)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let displayed = controller.blueprint_snapshot().unwrap();
        assert_eq!(
            displayed.document.node(node).unwrap().title,
            "Immediate title"
        );
        assert_eq!(displayed.project_revision, baseline);
        assert_eq!(displayed.edit_cursor.unwrap().seq, 2);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            baseline.value()
        );

        let undone = controller.execute(
            ProjectCommand::Undo,
            "撤销 Blueprint 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_ne!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Immediate title"
        );
        let redone = controller.execute(
            ProjectCommand::Redo,
            "重做 Blueprint 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, redone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Immediate title"
        );

        let saved = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Save,
        });
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        drop(controller);
        let mut reopened = ProjectController::new();
        let root = temporary.path().join("MemoryBlueprintGui.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            root.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Immediate title"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn blueprint_controller_rejects_stale_cursor_then_reads_accepted_authority() {
        use blueprint_editor::author_commands::BlueprintAuthorPlan;
        use cell_id::IdGeneratorExt;
        use cell_semantics::{SemanticActionRequest, SemanticValue};

        let (_temporary, mut controller) = controller_fixture("MemoryBlueprintStale");
        let asset: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        controller.enable_blueprint_session_edits_for_test();
        let opened = controller.open_document(project, asset);
        drain_scene_tasks(&mut controller, opened);
        let created =
            controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
                context: controller.blueprint_edit_context().unwrap(),
                kind: crate::blueprint_actions::BlueprintEditKind::Create {
                    template: blueprint_editor::NodeTemplate::Text,
                    position: math::Vec2::ZERO,
                },
            });
        drain_scene_tasks(&mut controller, created);
        let stale = controller.blueprint_snapshot().unwrap().clone();
        let node = stale.document.nodes[0].id;
        let plan = BlueprintAuthorPlan::from_kind(
            asset,
            &stale.document,
            crate::blueprint_actions::BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Outside".into()),
            },
        )
        .unwrap()
        .unwrap();
        let session = controller.session.as_ref().unwrap().clone();
        let external = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: plan.target,
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(stale.document_revision),
                    dry_run: false,
                },
            },
            "external accepted edit".into(),
            stale.project_revision,
            stale.edit_cursor.unwrap(),
        ))
        .unwrap();
        assert_eq!(
            external.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let attempted =
            controller.apply_blueprint_edit(crate::blueprint_actions::BlueprintEditAction {
                context: controller.blueprint_edit_context().unwrap(),
                kind: crate::blueprint_actions::BlueprintEditKind::SetProperty {
                    node,
                    name: "blueprint.title".into(),
                    value: SemanticValue::Text("Stale".into()),
                },
            });
        let outcomes = drain_scene_tasks(&mut controller, attempted);
        assert!(outcomes.iter().any(|outcome| outcome.error_code
            == Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
            ))));
        if let Some(refreshed) = controller.start_blueprint_refresh() {
            drain_scene_tasks(&mut controller, refreshed);
        }
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Outside"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn actual_ui_slot_adapter_accepts_in_memory_then_saves_and_reopens() {
        use cell_id::IdGeneratorExt;
        use cell_project::ProjectSessionEditStatus;
        use cell_semantics::{SemanticActionRequest, SemanticPath, SemanticRef, SemanticValue};
        use ui_editor::{author_commands::UiAuthorCommandPlan, layout_document::StoredSlot};

        let (temporary, mut controller) = controller_fixture("MemoryUiHost");
        let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, asset);
        drain_scene_tasks(&mut controller, opened);
        let root = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let created = controller.ui_create_widget("Button", Some(root));
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let baseline = controller.ui_snapshot().unwrap().clone();
        let child = baseline
            .document
            .as_ref()
            .unwrap()
            .nodes
            .keys()
            .copied()
            .find(|id| *id != root)
            .unwrap();
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = session.edit_cursor().unwrap();
        let accepted = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: SemanticRef::document_path(
                        "ui.widget".parse().unwrap(),
                        asset.into_raw(),
                        SemanticPath::new(format!("ui/widget/{root}")).unwrap(),
                    ),
                    operation: "ui.property_set".parse().unwrap(),
                    arguments: std::collections::BTreeMap::from([
                        (
                            "ui.property_name".parse().unwrap(),
                            SemanticValue::Text("name".into()),
                        ),
                        (
                            "ui.property_value".parse().unwrap(),
                            SemanticValue::Text("Session UI".into()),
                        ),
                    ]),
                    expected_revision: Some(baseline.document_revision),
                    dry_run: false,
                },
            },
            "Edit UI in session".into(),
            baseline.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            baseline.project_revision.value()
        );
        let image = session
            .session_author_image(
                project,
                asset,
                baseline.project_revision,
                accepted.to,
                8 * 1024 * 1024,
            )
            .unwrap();
        let layout = ui_editor::UiProjectAdapter::layout_authoring()
            .decode_layout(&image.document.bytes)
            .unwrap();
        assert_eq!(layout.nodes[&root].name, "Session UI");
        let slot = ui_editor::slot_inspector::parse_slot_field(
            *layout.layout(child).unwrap(),
            "item.margin.left",
            "42",
        )
        .unwrap();
        assert!(matches!(slot, StoredSlot::Overlay { .. }));
        let plan = UiAuthorCommandPlan::layout_set(Some(asset), vec![(child, slot)]).unwrap();
        let accepted_slot = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: SemanticRef::document_path(
                        "ui.widget".parse().unwrap(),
                        asset.into_raw(),
                        SemanticPath::new(format!("ui/widget/{child}")).unwrap(),
                    ),
                    operation: plan.operation.parse().unwrap(),
                    arguments: plan.arguments,
                    expected_revision: Some(image.document.revision),
                    dry_run: false,
                },
            },
            "Edit UI Slot in session".into(),
            baseline.project_revision,
            accepted.to,
        ))
        .unwrap();
        assert_eq!(
            accepted_slot.status,
            ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(accepted_slot.to.seq, accepted.to.seq + 1);
        let image = session
            .session_author_image(
                project,
                asset,
                baseline.project_revision,
                accepted_slot.to,
                8 * 1024 * 1024,
            )
            .unwrap();
        let layout = ui_editor::UiProjectAdapter::layout_authoring()
            .decode_layout(&image.document.bytes)
            .unwrap();
        assert_eq!(layout.nodes[&root].name, "Session UI");
        assert_eq!(layout.layout(child), Some(&slot));
        let saved = pollster::block_on(session.save_all_session_edits(
            cell_id::SystemIdGenerator.generate(),
            "Save UI session".into(),
            baseline.project_revision,
            accepted_slot.to,
        ))
        .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, accepted_slot.to);
        drop(session);
        drop(controller);

        let mut reopened = ProjectController::new();
        let root_path = temporary.path().join("MemoryUiHost.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            root_path.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&root]
                .name,
            "Session UI"
        );
        assert_eq!(
            reopened
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .layout(child),
            Some(&slot)
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn ui_controller_session_edits_reproject_undo_and_save_once() {
        use cell_semantics::SemanticValue;

        let (temporary, mut controller) = controller_fixture("MemoryUiGui");
        let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let project = controller.current_project_id().unwrap();
        controller.enable_ui_session_edits_for_test();
        let opened = controller.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let baseline = controller.ui_snapshot().unwrap().project_revision;
        assert!(controller.ui_snapshot().unwrap().edit_cursor.is_some());
        let root = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let created = controller.ui_create_widget("Button", Some(root));
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let child = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "Button")
            .unwrap()
            .id;
        let selected = controller.ui_select_node(child);
        assert!(selected.error_code.is_none());
        let edited =
            controller.ui_set_property("name", SemanticValue::Text("Session Button".into()));
        assert!(
            drain_scene_tasks(&mut controller, edited)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let snapshot = controller.ui_snapshot().unwrap();
        assert_eq!(
            snapshot.document.as_ref().unwrap().nodes[&child].name,
            "Session Button"
        );
        assert_eq!(snapshot.project_revision, baseline);
        assert_eq!(snapshot.edit_cursor.unwrap().seq, 2);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            baseline.value()
        );
        let undone = controller.execute(
            ProjectCommand::Undo,
            "撤销 UI 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_ne!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .name,
            "Session Button"
        );
        let redone = controller.execute(
            ProjectCommand::Redo,
            "重做 UI 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, redone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .name,
            "Session Button"
        );
        let slot = *controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .layout(child)
            .unwrap();
        let wider =
            ui_editor::slot_inspector::parse_slot_field(slot, "item.width", "120px").unwrap();
        let resized = controller.ui_set_layout(wider);
        assert!(
            drain_scene_tasks(&mut controller, resized)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .layout(child),
            Some(&wider)
        );
        let saved = controller.save_project();
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        drop(controller);

        let mut reopened = ProjectController::new();
        let path = temporary.path().join("MemoryUiGui.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, asset);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .name,
            "Session Button"
        );
        assert_eq!(
            reopened
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .layout(child),
            Some(&wider)
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn ui_session_duplicate_keeps_created_selection() {
        let (_temporary, mut controller) = controller_fixture("MemoryUiDuplicate");
        let asset: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let project = controller.current_project_id().unwrap();
        controller.enable_ui_session_edits_for_test();
        let opened = controller.open_document(project, asset);
        drain_scene_tasks(&mut controller, opened);
        let root = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let created = controller.ui_create_widget("Button", Some(root));
        drain_scene_tasks(&mut controller, created);
        let original = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "Button")
            .unwrap()
            .id;
        let selected = controller.ui_select_node(original);
        assert!(selected.error_code.is_none());
        let duplicated = controller.ui_duplicate_nodes(vec![original]);
        assert!(
            drain_scene_tasks(&mut controller, duplicated)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let selected = controller.ui_selected_node().unwrap();
        assert_ne!(selected, original);
        assert!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .contains_key(&selected)
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn three_editors_share_one_session_save_all_without_cross_tab_loss() {
        use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
        use cell_semantics::SemanticValue;

        let (temporary, mut controller) = controller_fixture("MemoryMixedEditors");
        let blueprint: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let ui: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let scene: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, scene);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let created = controller.scene_create_entity();
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let scene_entity = controller.scene_selected_entity().unwrap();
        controller.enable_blueprint_session_edits_for_test();
        controller.enable_ui_session_edits_for_test();
        let opened = controller.open_document(project, blueprint);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let created = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::ZERO,
            },
        });
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;
        let edited = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Shared save BP".into()),
            },
        });
        assert!(
            drain_scene_tasks(&mut controller, edited)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let published = controller.blueprint_snapshot().unwrap().project_revision;

        let opened = controller.open_document(project, ui);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let root = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let edited = controller.ui_select_node(root);
        assert!(edited.error_code.is_none());
        let edited =
            controller.ui_set_property("name", SemanticValue::Text("Shared save UI".into()));
        assert!(
            drain_scene_tasks(&mut controller, edited)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller.ui_snapshot().unwrap().project_revision,
            published
        );
        let opened = controller.open_document(project, scene);
        assert!(
            drain_scene_tasks(&mut controller, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        controller.enable_scene_session_edits_for_test().unwrap();
        let renamed = controller.scene_rename_entity(scene_entity, "Shared save Scene");
        assert!(
            drain_scene_tasks(&mut controller, renamed)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller.scene_snapshot().unwrap().project_revision,
            published
        );
        let saved = controller.save_project();
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        drop(controller);

        let mut reopened = ProjectController::new();
        let path = temporary.path().join("MemoryMixedEditors.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, blueprint);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Shared save BP"
        );
        let opened = reopened.open_document(project, ui);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&root]
                .name,
            "Shared save UI"
        );
        let opened = reopened.open_document(project, scene);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened.scene_snapshot().unwrap().scene.entities[&scene_entity].name,
            "Shared save Scene"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn actual_scene_adapter_accepts_in_memory_then_saves_and_reopens() {
        use cell_id::IdGeneratorExt;
        use cell_project::ProjectSessionEditStatus;
        use cell_semantics::{SemanticActionRequest, SemanticValue};

        let (temporary, mut controller, scene_asset, _) = scene_fixture("MemorySceneHost");
        open_scene_for_test(&mut controller, scene_asset);
        let created = controller.scene_create_entity();
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let entity = controller.scene_selected_entity().unwrap();
        let baseline = controller.scene_snapshot().unwrap().clone();
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = session.edit_cursor().unwrap();
        let accepted = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset: scene_asset,
                request: SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: scene_editor::entity_ref(scene_asset, entity),
                    operation: "scene.entity_rename".parse().unwrap(),
                    arguments: std::collections::BTreeMap::from([(
                        "scene.name".parse().unwrap(),
                        SemanticValue::Text("Session Engine".into()),
                    )]),
                    expected_revision: Some(baseline.author_revision),
                    dry_run: false,
                },
            },
            "Edit Scene in session".into(),
            baseline.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            baseline.project_revision.value()
        );
        let image = session
            .session_author_image(
                baseline.project,
                scene_asset,
                baseline.project_revision,
                accepted.to,
                8 * 1024 * 1024,
            )
            .unwrap();
        let scene = scene_editor::SceneProjectAdapter::new()
            .decode(&image.document.bytes)
            .unwrap();
        assert_eq!(scene.entities[&entity].name, "Session Engine");
        let saved = pollster::block_on(session.save_all_session_edits(
            cell_id::SystemIdGenerator.generate(),
            "Save Scene session".into(),
            baseline.project_revision,
            accepted.to,
        ))
        .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        drop(session);
        drop(controller);

        let mut reopened = ProjectController::new();
        let root_path = temporary.path().join("MemorySceneHost.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            root_path.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        open_scene_for_test(&mut reopened, scene_asset);
        assert_eq!(
            reopened.scene_snapshot().unwrap().scene.entities[&entity].name,
            "Session Engine"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn scene_controller_scalar_edits_reproject_and_save() {
        let (temporary, mut controller, scene_asset, _) = scene_fixture("MemorySceneGui");
        open_scene_for_test(&mut controller, scene_asset);
        let created = controller.scene_create_entity();
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let entity = controller.scene_selected_entity().unwrap();
        let before = controller.scene_snapshot().unwrap().clone();
        controller.enable_scene_session_edits_for_test().unwrap();
        let renamed = controller.scene_rename_entity(entity, "Session Engine");
        assert!(
            drain_scene_tasks(&mut controller, renamed)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let after_rename = controller.scene_snapshot().unwrap();
        assert_eq!(after_rename.scene.entities[&entity].name, "Session Engine");
        assert_eq!(after_rename.project_revision, before.project_revision);
        let mut transform = *after_rename.scene.transform(entity).unwrap();
        transform.translation[0] = 2.5;
        let moved = controller.scene_set_transform(transform);
        assert!(
            drain_scene_tasks(&mut controller, moved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation[0],
            2.5
        );
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            before.project_revision.value()
        );
        let undone = controller.execute(
            ProjectCommand::Undo,
            "撤销 Scene 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation[0],
            0.0
        );
        let redone = controller.execute(
            ProjectCommand::Redo,
            "重做 Scene 会话编辑",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, redone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation[0],
            2.5
        );
        let saved = controller.save_project();
        assert!(
            drain_scene_tasks(&mut controller, saved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let project = controller.current_project_id().unwrap();
        drop(controller);

        let mut reopened = ProjectController::new();
        let path = temporary.path().join("MemorySceneGui.cell");
        let opened = reopened.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = reopened.open_document(project, scene_asset);
        assert!(
            drain_scene_tasks(&mut reopened, opened)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            reopened.scene_snapshot().unwrap().scene.entities[&entity].name,
            "Session Engine"
        );
        assert_eq!(
            reopened
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation[0],
            2.5
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn scene_session_transform_retains_loaded_model_blocks() {
        let (_temporary, mut controller, scene_asset, other_scene) =
            scene_fixture("MemorySceneResourceReuse");
        open_scene_for_test(&mut controller, scene_asset);
        let imported = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        assert!(
            drain_scene_tasks(&mut controller, imported)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let prefab = controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Prefab)
            .unwrap()
            .id;
        let target = controller.scene_drop_target_id().unwrap();
        let dropped = controller.scene_drop_resource(
            &target,
            eui_components::ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: prefab.to_string(),
            },
        );
        assert!(
            drain_scene_tasks(&mut controller, dropped)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let before = controller.scene_snapshot().unwrap().clone();
        assert!(!before.blocks.is_empty());
        let entity = *before.scene.roots.first().unwrap();
        controller.enable_scene_session_edits_for_test().unwrap();
        let moved = controller.scene_rename_entity(entity, "Retained blocks");
        assert!(
            drain_scene_tasks(&mut controller, moved)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let after = controller.scene_snapshot().unwrap();
        assert_eq!(after.scene.entities[&entity].name, "Retained blocks");
        assert_eq!(after.blocks.len(), before.blocks.len());
        for (id, bytes) in &before.blocks {
            assert!(
                Arc::ptr_eq(bytes, &after.blocks[id]),
                "same model payload must remain resident"
            );
        }
        assert_eq!(after.project_revision, before.project_revision);
        let key = controller.scene_request_key().unwrap();
        controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key,
            result: Ok(Arc::new(before.clone())),
        });
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.entities[&entity].name,
            "Retained blocks",
            "a published-Head read cannot replace accepted session state"
        );
        let project = controller.current_project_id().unwrap();
        let switched = controller.open_document(project, other_scene);
        assert!(
            drain_scene_tasks(&mut controller, switched)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let returned = controller.open_document(project, scene_asset);
        assert!(
            drain_scene_tasks(&mut controller, returned)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let retained = controller.scene_snapshot().unwrap();
        assert_eq!(retained.scene.entities[&entity].name, "Retained blocks");
        for (id, bytes) in &before.blocks {
            assert!(Arc::ptr_eq(bytes, &retained.blocks[id]));
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn accepted_scene_receipt_after_tab_switch_updates_its_retained_view_only() {
        use cell_id::IdGeneratorExt;

        let (_temporary, mut controller, scene_asset, other_scene) =
            scene_fixture("MemorySceneLate");
        open_scene_for_test(&mut controller, scene_asset);
        let created = controller.scene_create_entity();
        drain_scene_tasks(&mut controller, created);
        let entity = controller.scene_selected_entity().unwrap();
        controller.enable_scene_session_edits_for_test().unwrap();
        let old = controller.scene_snapshot().unwrap().clone();
        let key = controller.scene_request_key().unwrap();
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = controller.scene.session_cursor.unwrap();
        let command = scene_editor::plan_scene_scalar_edit(
            scene_asset,
            &old.scene,
            old.author_revision,
            &SceneEditRequest::RenameEntity {
                entity,
                name: "Late accepted".into(),
            },
            &mut cell_id::SystemIdGenerator,
        )
        .unwrap()
        .unwrap();
        let accepted = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "late Scene edit".into(),
            old.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let image = session
            .session_author_image(
                key.project,
                key.scene,
                old.project_revision,
                accepted.to,
                scene_editor::SceneSnapshotLimits::default().max_author_bytes,
            )
            .unwrap();
        let delivered = Arc::new(
            old.with_scalar_author_body(
                &image.document.bytes,
                image.document.revision,
                image.document.dirty,
                cell_3d::projection::ProjectionLimits::default(),
            )
            .unwrap(),
        );
        let switched = controller.open_document(key.project, other_scene);
        drain_scene_tasks(&mut controller, switched);
        controller.apply_task_event(ProjectTaskEvent::SceneSessionEditCompleted {
            key,
            label: "late Scene edit".into(),
            result: Ok(Some(accepted)),
            delivery: Some(Ok(delivered)),
        });
        assert_eq!(controller.active_scene_asset(), Some(other_scene));
        let returned = controller.open_document(key.project, scene_asset);
        drain_scene_tasks(&mut controller, returned);
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.entities[&entity].name,
            "Late accepted"
        );
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn scene_stale_cursor_rejects_old_edit_and_resyncs_session_authority() {
        use cell_id::IdGeneratorExt;

        let (_temporary, mut controller, scene_asset, _) = scene_fixture("MemorySceneStale");
        open_scene_for_test(&mut controller, scene_asset);
        let created = controller.scene_create_entity();
        drain_scene_tasks(&mut controller, created);
        let entity = controller.scene_selected_entity().unwrap();
        controller.enable_scene_session_edits_for_test().unwrap();
        let before = controller.scene_snapshot().unwrap().clone();
        let session = controller.session.as_ref().unwrap().clone();
        let cursor = controller.scene.session_cursor.unwrap();
        let command = scene_editor::plan_scene_scalar_edit(
            scene_asset,
            &before.scene,
            before.author_revision,
            &SceneEditRequest::RenameEntity {
                entity,
                name: "Outside".into(),
            },
            &mut cell_id::SystemIdGenerator,
        )
        .unwrap()
        .unwrap();
        let external = pollster::block_on(session.accept_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "outside Scene edit".into(),
            before.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(
            external.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let attempted = controller.scene_rename_entity(entity, "Stale");
        let outcomes = drain_scene_tasks(&mut controller, attempted);
        assert!(outcomes.iter().any(|outcome| outcome.error_code
            == Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
            ))));
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.entities[&entity].name,
            "Outside"
        );
        assert!(controller.scene_error().is_none());
        let next = controller.scene_rename_entity(entity, "After resync");
        assert!(
            drain_scene_tasks(&mut controller, next)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.entities[&entity].name,
            "After resync"
        );
    }

    #[cfg(feature = "scene-demo")]
    #[test]
    fn demo_startup_adopts_saved_scene_without_replacing_an_open_project() {
        let temporary = tempfile::tempdir().unwrap();
        let mut controller = ProjectController::new();
        controller.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            temporary.path().join("state"),
        )));
        let initial = controller.create_scene_demo(ProjectCreateRequest {
            name: "Scene acceptance".into(),
            locator: Some(ProjectLocator::DesktopPath(
                temporary.path().join("demo.cell"),
            )),
        });
        let completed = drain_scene_tasks(&mut controller, initial);
        assert!(completed.iter().all(|result| result.error_code.is_none()));
        let snapshot = controller.scene_snapshot().unwrap();
        let project = snapshot.project;
        let scene = snapshot.scene_asset;
        assert_eq!(snapshot.scene.roots.len(), 2);
        assert_eq!(snapshot.projection.draws.len(), 4);
        assert!(!snapshot.author_dirty);
        assert_eq!(controller.current_project_id(), Some(project));
        assert_eq!(controller.active_scene_asset(), Some(scene));

        let other = temporary.path().join("other.cell");
        controller.create_scene_demo(ProjectCreateRequest {
            name: "must not replace".into(),
            locator: Some(ProjectLocator::DesktopPath(other.clone())),
        });
        assert!(!other.exists());
        assert!(!controller.has_pending_operation());
        assert_eq!(controller.current_project_id(), Some(project));
        assert_eq!(controller.active_scene_asset(), Some(scene));
    }

    #[cfg(feature = "scene-demo")]
    #[test]
    fn material_controller_migrates_explicitly_edits_one_instance_and_preserves_history() {
        let temporary = tempfile::tempdir().unwrap();
        let mut controller = ProjectController::new();
        controller.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            temporary.path().join("state"),
        )));
        let path = temporary.path().join("materials.cell");
        let initial = controller.create_scene_demo(ProjectCreateRequest {
            name: "Material controller".into(),
            locator: Some(ProjectLocator::DesktopPath(path.clone())),
        });
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        let snapshot = controller.scene_snapshot().unwrap();
        let asset = snapshot.scene_asset;
        let left = snapshot.scene.roots[0];
        let right = snapshot.scene.roots[1];
        let target = snapshot.material_slots(left, 1024).unwrap()[0]
            .target
            .clone();
        assert_eq!(snapshot.scene.schema_version, 1);
        controller.select_scene_entity(left);
        let initial =
            controller.scene_set_material_binding(target.clone(), SceneMaterialValue::None);
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(outcomes.iter().any(|o| o.error_code.is_some()));
        assert_eq!(scene_document(&controller, asset).schema_version, 1);
        open_scene_for_test(&mut controller, asset);
        let initial = controller.scene_enable_material_bindings();
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.schema_version,
            cell_3d::document::SCENE_EFFECTS_SCHEMA_VERSION
        );
        let revision = scene_revision(&controller);
        assert!(
            controller
                .scene_enable_material_bindings()
                .error_code
                .is_none()
        );
        assert_eq!(scene_revision(&controller), revision);
        let options = controller.scene_material_options().unwrap();
        assert_eq!(options.len(), 2);
        let value = SceneMaterialValue::Material(cell_3d::asset::AssetRef {
            asset: options[1].0,
            revision: Some(options[1].2),
        });
        controller.select_scene_entity(right);
        assert!(
            controller
                .scene_set_material_binding(target.clone(), value)
                .error_code
                .is_some()
        );
        assert_eq!(scene_revision(&controller), revision);
        controller.select_scene_entity(left);
        let initial = controller.scene_set_material_binding(target.clone(), value);
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        let snapshot = controller.scene_snapshot().unwrap();
        assert_eq!(snapshot.material_slots(left, 1024).unwrap()[0].value, value);
        assert!(
            snapshot
                .material_slots(right, 1024)
                .unwrap()
                .iter()
                .all(|row| row.value == SceneMaterialValue::Inherit)
        );
        let history = controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap();
        let initial = controller.scene_set_material_binding(target, value);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            history
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .material_slots(left, 1024)
                .unwrap()[0]
                .value,
            SceneMaterialValue::Inherit
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .material_slots(left, 1024)
                .unwrap()[0]
                .value,
            value
        );
        let initial = controller.scene_save();
        drain_scene_tasks(&mut controller, initial);
        assert!(controller.close_project().error_code.is_none());
        let initial = controller.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        complete_task(&mut controller, initial);
        open_scene_for_test(&mut controller, asset);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .material_slots(left, 1024)
                .unwrap()[0]
                .value,
            value
        );
        assert!(!controller.scene_snapshot().unwrap().author_dirty);
    }

    fn browser_state_controller(
        name: &str,
        debounce: Duration,
    ) -> (
        tempfile::TempDir,
        db::ProjectId,
        ProjectStoreProviderHandle,
        ProjectController,
    ) {
        let temporary = tempfile::tempdir().unwrap();
        let user_state_root = temporary.path().join("user-state");
        std::fs::create_dir_all(&user_state_root).unwrap();
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(user_state_root),
        );
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: name.into(),
            locator: Some(ProjectLocator::DesktopPath(
                temporary.path().join(format!("{name}.cell")),
            )),
        }))
        .unwrap();
        register_session_adapters(session.as_ref()).unwrap();
        let project = session.manifest().project_id;
        let controller = ProjectController {
            package_export: None,
            resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                Default::default(),
            )),
            model: model_from_session(session.as_ref()).unwrap(),
            session: Some(session),
            provider: Some(provider.clone()),
            tasks: ProjectTaskHost::new(),
            images: ImageControllerState::default(),
            asset_thumbnails: AssetThumbnailState::default(),
            material_previews: MaterialPreviewState::default(),
            model_previews: ModelPreviewState::default(),
            browser_state_writer: ProjectUserStateWriter::new(debounce),
            browser_state_warnings: VecDeque::new(),
            browser_state_poll_pending: false,
            restored_browser_state: None,
            restored_scene_tool_state: None,
            browser_projection: BrowserProjection::Full,
            editor_registry: EditorRegistry::new(),
            active_editor: EditorKind::Scene,
            active_document: None,
            document_metadata: Vec::new(),
            document_revision: None,
            clipboard: None,
            clipboard_generation: 0,
            verified_author_revisions: VecDeque::new(),
            scene: SceneControllerState::default(),
            scene_import_cancel: None,
            ui_author: UiControllerState::default(),
            blueprint_author: BlueprintControllerState::default(),
        };
        (temporary, project, provider, controller)
    }

    fn browser_state(marker: f32) -> ProjectBrowserState {
        ProjectBrowserState {
            source_scroll_offset: [marker, marker + 1.0],
            asset_scroll_offset: [marker + 2.0, marker + 3.0],
            ..ProjectBrowserState::default()
        }
    }

    #[test]
    fn scene_tool_preferences_restore_on_read_only_open_and_do_not_change_history() {
        let (temporary, project, provider, mut owner) =
            browser_state_controller("ToolsReadOnly", Duration::ZERO);
        let state = FloatingToolPanelState {
            offset: [64.0, 24.0],
            ..Default::default()
        };
        let history = owner.session.as_ref().unwrap().history_state().unwrap();
        assert!(owner.persist_scene_tool_state(project, &state).is_none());
        assert!(
            owner
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        assert_eq!(
            owner.session.as_ref().unwrap().history_state().unwrap(),
            history
        );
        drop(owner);
        let mut reader = ProjectController::new();
        reader.provider = Some(provider.clone());
        let initial = reader.open_project_path_with_access(
            &temporary.path().join("ToolsReadOnly.cell"),
            "打开",
            ProjectAccessMode::ReadOnly,
        );
        let completed = complete_task(&mut reader, initial);
        assert!(completed.error_code.is_none(), "{}", completed.status);
        assert_eq!(reader.restored_scene_tool_state(), Some(state));
        assert!(!reader.can_modify_project());
        let changed = FloatingToolPanelState {
            offset: [72.0, 36.0],
            ..state
        };
        assert!(reader.persist_scene_tool_state(project, &changed).is_none());
        assert!(
            reader
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        let bytes = pollster::block_on(provider.read_user_state(project, SCENE_TOOL_STATE_KEY))
            .unwrap()
            .unwrap();
        assert_eq!(decode_scene_tool_state(&bytes).unwrap(), changed);
    }

    #[test]
    fn scene_tool_old_project_action_cannot_write_new_project_and_browser_stream_survives() {
        let (temporary, old_project, provider, mut controller) =
            browser_state_controller("ToolsOld", Duration::from_secs(60));
        let state = FloatingToolPanelState {
            offset: [32.0, 20.0],
            ..Default::default()
        };
        assert!(
            controller
                .persist_scene_tool_state(old_project, &state)
                .is_none()
        );
        assert!(controller.save_browser_state(&browser_state(7.0)).is_none());
        let next = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "ToolsNew".into(),
            locator: Some(ProjectLocator::DesktopPath(
                temporary.path().join("ToolsNew.cell"),
            )),
        }))
        .unwrap();
        let new_project = next.manifest().project_id;
        controller.apply_task_event(ProjectTaskEvent::ProjectOpened {
            session: next,
            projects: Vec::new(),
            label: "new".into(),
            browser_state: None,
            scene_tool_state: None,
            scene_tool_warning: None,
        });
        let rejected = controller
            .persist_scene_tool_state(old_project, &state)
            .unwrap();
        assert_eq!(
            rejected.error_code,
            Some(ProjectControllerErrorCode::StaleSource)
        );
        assert!(
            controller
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        assert!(
            pollster::block_on(provider.read_user_state(new_project, SCENE_TOOL_STATE_KEY))
                .unwrap()
                .is_none()
        );
        let old = pollster::block_on(provider.read_user_state(old_project, SCENE_TOOL_STATE_KEY))
            .unwrap()
            .unwrap();
        assert_eq!(decode_scene_tool_state(&old).unwrap(), state);
        let browser = pollster::block_on(
            provider.read_user_state(old_project, PROJECT_BROWSER_VIEW_STATE_KEY),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            decode_browser_state(&browser).unwrap().source_scroll_offset,
            [7.0, 8.0]
        );
        assert_eq!(controller.restored_scene_tool_state(), None);
    }

    #[test]
    fn scene_tool_invalid_preferences_fall_back_and_write_failures_are_visible() {
        let (_temporary, project, provider, mut controller) =
            browser_state_controller("ToolsInvalid", Duration::ZERO);
        for bytes in [
            br#"{"schema_version":2,"state":{}}"#.to_vec(),
            br#"not json"#.to_vec(),
            vec![b' '; 16385],
        ] {
            pollster::block_on(provider.write_user_state(project, SCENE_TOOL_STATE_KEY, bytes))
                .unwrap();
            let (state, warning) = pollster::block_on(read_scene_tool_state(&provider, project));
            assert_eq!(state, None);
            assert!(warning.unwrap().contains("使用默认布局"));
        }
        let invalid = FloatingToolPanelState {
            offset: [f32::NAN, 0.0],
            ..Default::default()
        };
        assert!(
            controller
                .persist_scene_tool_state(project, &invalid)
                .unwrap()
                .error_code
                .is_some()
        );
        controller.provider = Some(Arc::new(FailingUserStateProvider));
        assert!(
            controller
                .persist_scene_tool_state(project, &FloatingToolPanelState::default())
                .is_none()
        );
        assert!(
            controller
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        let warning = controller.poll_async().unwrap();
        assert!(warning.status.contains("场景工具偏好保存失败"));
        assert!(!warning.model_changed);
        assert_eq!(controller.model.state, ProjectExplorerState::Ready);
    }

    #[test]
    fn browser_state_latest_generation_is_flushed_on_drop() {
        let (_temporary, project, provider, mut controller) =
            browser_state_controller("FlushState", Duration::from_secs(60));
        assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
        assert!(controller.save_browser_state(&browser_state(9.0)).is_none());
        drop(controller);
        let bytes =
            pollster::block_on(provider.read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY))
                .unwrap()
                .unwrap();
        assert_eq!(
            decode_browser_state(&bytes).unwrap().source_scroll_offset,
            [9.0, 10.0]
        );
    }

    #[test]
    fn directory_projection_tracks_navigation_and_full_tree_mode() {
        let (_temporary, mut controller) = controller_fixture("DirectoryQuery");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let folder = item_key(&controller, |item| item.label == "UI");
        let root_ref = browser_entry("project", root);
        let folder_ref = browser_entry("project", folder.clone());
        let root_asset = create_asset_for_test(
            &mut controller,
            Some(&root_ref),
            ProjectAssetTemplate::Blueprint,
        );
        let folder_asset =
            create_asset_for_test(&mut controller, Some(&folder_ref), ProjectAssetTemplate::Ui);
        let mut state = ProjectBrowserState {
            current_location: Some(eui_components::ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: folder,
            }),
            ..ProjectBrowserState::default()
        };
        assert!(controller.update_browser_projection(&state));
        assert!(
            controller
                .model
                .items
                .iter()
                .any(|item| item.key == folder_asset)
        );
        assert!(
            !controller
                .model
                .items
                .iter()
                .any(|item| item.key == root_asset)
        );
        assert!(!controller.update_browser_projection(&state));
        state.asset_view_visible = false;
        assert!(controller.update_browser_projection(&state));
        assert!(
            controller
                .model
                .items
                .iter()
                .any(|item| item.key == root_asset)
        );
    }

    #[test]
    fn only_conflict_command_status_changes_project_health() {
        let (_temporary, mut controller) = controller_fixture("CommandHealth");
        let root = ProjectEntryRef::Project {
            id: controller.session.as_ref().unwrap().manifest().project_id,
        };
        let result = pollster::block_on(controller.session.as_ref().unwrap().execute_command(
            ProjectCommand::CreateFolder {
                parent: root,
                name: "../invalid".into(),
            },
            "invalid".into(),
        ))
        .unwrap();
        for status in [
            ProjectCommandStatus::Rejected,
            ProjectCommandStatus::Unsupported,
            ProjectCommandStatus::Validated,
            ProjectCommandStatus::Conflict,
        ] {
            let mut result = result.clone();
            result.status = status;
            controller.model.state = ProjectExplorerState::Ready;
            let outcome = controller.apply_task_event(ProjectTaskEvent::CommandCompleted {
                result,
                label: "test".into(),
                effects: CommandCompletionEffects::default(),
            });
            let conflict = status == ProjectCommandStatus::Conflict;
            assert_eq!(outcome.model_changed, conflict);
            assert_eq!(
                controller.model.state,
                if conflict {
                    ProjectExplorerState::Conflict
                } else {
                    ProjectExplorerState::Ready
                }
            );
        }
    }

    #[test]
    fn rejected_browser_command_keeps_scene_resident_until_an_applied_change() {
        let (_dir, mut controller, scene, _) = scene_fixture("RejectedBrowserKeepsScene");
        open_scene_for_test(&mut controller, scene);
        let accepted = controller.scene.snapshot.as_ref().unwrap().clone();
        let generation = controller.scene.generation.load(Ordering::Acquire);
        let project = controller.current_project_id().unwrap();
        let rejected = controller.execute(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "../invalid".into(),
            },
            "无效目录",
            CommandCompletionEffects::default(),
        );
        drain_scene_tasks(&mut controller, rejected);
        assert!(Arc::ptr_eq(
            &accepted,
            controller.scene.snapshot.as_ref().unwrap()
        ));
        assert_eq!(
            controller.scene.generation.load(Ordering::Acquire),
            generation
        );
        assert!(!controller.scene.refresh_requested);
        assert!(controller.scene.error.is_none());

        let applied = controller.execute(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: project },
                name: "Valid".into(),
            },
            "创建目录",
            CommandCompletionEffects::default(),
        );
        drain_scene_tasks(&mut controller, applied);
        if controller.scene.refresh_requested {
            let refresh = controller.start_scene_refresh().unwrap_or_default();
            drain_scene_tasks(&mut controller, refresh);
        }
        assert!(controller.scene.generation.load(Ordering::Acquire) > generation);
        assert_eq!(
            controller
                .scene
                .snapshot
                .as_ref()
                .unwrap()
                .project_revision
                .value(),
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation
        );
    }

    #[test]
    fn browser_state_failure_is_visible_without_project_conflict() {
        let (_temporary, _, _, mut controller) =
            browser_state_controller("FailedState", Duration::ZERO);
        controller.provider = Some(Arc::new(FailingUserStateProvider));
        assert!(controller.save_browser_state(&browser_state(1.0)).is_none());
        assert!(
            controller
                .browser_state_writer
                .flush_blocking(Duration::from_secs(2))
        );
        let warning = controller.poll_async().unwrap();
        assert!(warning.status.contains("状态保存失败"));
        assert!(!warning.model_changed);
        assert_eq!(controller.model.state, ProjectExplorerState::Ready);
        assert!(!controller.needs_background_poll());
    }

    #[test]
    fn startup_read_only_session_opens_without_writable_adapter_registration() {
        let (temporary, owner) = controller_fixture("ReadOnly");
        let mut reader = ProjectController::new();
        let initial = reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(temporary.path().join("ReadOnly.cell").as_os_str()),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        let completed = complete_task(&mut reader, initial);
        assert!(completed.error_code.is_none(), "{}", completed.status);
        assert_eq!(reader.model.state, ProjectExplorerState::ReadOnly);
        assert!(!reader.model.can_undo && !reader.model.can_redo);
        for item in &reader.model.items {
            let caps = &item.capabilities;
            assert!(!caps.create && !caps.rename && !caps.duplicate && !caps.delete);
        }
        let result = pollster::block_on(
            reader
                .session
                .as_ref()
                .unwrap()
                .execute_command(ProjectCommand::Undo, "denied".into()),
        )
        .unwrap_err();
        assert_eq!(result.code(), ProjectSessionErrorCode::ReadOnly);
        drop(owner);
    }

    #[test]
    fn startup_invalid_access_reports_error_without_opening_project() {
        let (temporary, _owner) = controller_fixture("InvalidAccess");
        let mut reader = ProjectController::new();
        assert!(
            reader
                .apply_startup(DesktopProjectStartup::parse(
                    Some(temporary.path().join("InvalidAccess.cell").as_os_str()),
                    Some(std::ffi::OsStr::new("readonly")),
                ))
                .is_none()
        );
        assert!(reader.session.is_none());
        assert!(!reader.needs_background_poll());
        assert_eq!(reader.model.state, ProjectExplorerState::Error);
        assert!(reader.model.message.contains("CELL_PROJECT_ACCESS"));
    }

    fn item_key(
        controller: &ProjectController,
        predicate: impl Fn(&ProjectExplorerItem) -> bool,
    ) -> String {
        controller
            .model
            .items
            .iter()
            .find(|item| predicate(item))
            .expect("project fixture item must exist")
            .key
            .clone()
    }

    pub(super) fn create_asset_for_test(
        controller: &mut ProjectController,
        parent: Option<&ProjectBrowserEntryRef>,
        template: ProjectAssetTemplate,
    ) -> String {
        let before = controller
            .model
            .items
            .iter()
            .map(|item| item.key.clone())
            .collect::<std::collections::BTreeSet<_>>();
        let initial = controller.create_asset(parent, template);
        let completed = complete_task(controller, initial);
        assert!(completed.model_changed, "{}", completed.status);
        controller
            .model
            .items
            .iter()
            .find(|item| !before.contains(&item.key))
            .expect("created asset must appear in the refreshed model")
            .key
            .clone()
    }

    fn assert_editor_domains(session: &dyn ProjectSessionPort) {
        let names = session.registered_domain_names().unwrap();
        let actual: std::collections::BTreeSet<_> = names.iter().map(String::as_str).collect();
        let expected: std::collections::BTreeSet<_> = [
            "cell.blueprint",
            "cell.ui",
            "cell.scene",
            "cell.prefab",
            "cell.resource3d",
            "cell.import_record",
            "cell.effect",
        ]
        .into_iter()
        .collect();
        assert_eq!(actual, expected);
        assert_eq!(
            names.len(),
            expected.len(),
            "registration must stay idempotent"
        );
    }

    #[test]
    fn managed_readonly_session_registers_query_adapters() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Readonly.cell");
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
        drop(
            pollster::block_on(provider.create_project(ProjectCreateRequest {
                name: "Readonly".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            }))
            .unwrap(),
        );
        let session = pollster::block_on(cell_project::DesktopProjectSession::open(
            root,
            ProjectAccessMode::ReadOnly,
        ))
        .unwrap();
        register_session_adapters(&session).unwrap();
        register_session_adapters(&session).unwrap();
        assert_editor_domains(&session);
    }

    #[test]
    fn unified_controller_fills_partial_registry_idempotently_on_one_session() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("Unified.cell");
        let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
        let session = pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Unified".into(),
            locator: Some(ProjectLocator::DesktopPath(root)),
        }))
        .unwrap();
        session
            .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
            .unwrap();
        register_session_adapters(session.as_ref()).unwrap();
        register_session_adapters(session.as_ref()).unwrap();
        assert_editor_domains(session.as_ref());

        let mut controller = ProjectController {
            package_export: None,
            resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                Default::default(),
            )),
            model: model_from_session(session.as_ref()).unwrap(),
            session: Some(session),
            provider: Some(provider),
            tasks: ProjectTaskHost::new(),
            images: ImageControllerState::default(),
            asset_thumbnails: AssetThumbnailState::default(),
            material_previews: MaterialPreviewState::default(),
            model_previews: ModelPreviewState::default(),
            browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
            browser_state_warnings: VecDeque::new(),
            browser_state_poll_pending: false,
            restored_browser_state: None,
            restored_scene_tool_state: None,
            browser_projection: BrowserProjection::Full,
            editor_registry: EditorRegistry::new(),
            active_editor: EditorKind::Scene,
            active_document: None,
            document_metadata: Vec::new(),
            document_revision: None,
            clipboard: None,
            clipboard_generation: 0,
            verified_author_revisions: VecDeque::new(),
            scene: SceneControllerState::default(),
            scene_import_cancel: None,
            ui_author: UiControllerState::default(),
            blueprint_author: BlueprintControllerState::default(),
        };
        controller.activate_editor("editor-blueprint");
        assert_eq!(controller.active_editor, EditorKind::Blueprint);
        controller.activate_editor("editor-ui");
        assert_eq!(controller.active_editor, EditorKind::Ui);

        let root_key = controller
            .model
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
            .unwrap()
            .key
            .clone();
        for template in [
            ProjectAssetTemplate::Blueprint,
            ProjectAssetTemplate::Ui,
            ProjectAssetTemplate::Scene,
        ] {
            let parent = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key.clone());
            let initial = controller.create_asset(Some(&parent), template);
            assert!(complete_task(&mut controller, initial).model_changed);
        }
        let catalog = controller
            .session
            .as_ref()
            .unwrap()
            .current_catalog()
            .unwrap();
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Blueprint)
        );
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Custom("ui".into()))
        );
        assert!(
            catalog
                .assets
                .values()
                .any(|asset| asset.kind == AssetKind::Scene)
        );

        let blueprint_key = controller
            .model
            .items
            .iter()
            .find(|item| item.kind == ProjectExplorerItemKind::Blueprint)
            .unwrap()
            .key
            .clone();
        assert!(
            controller
                .copy_entries(
                    vec![browser_entry(PROJECT_BROWSER_SOURCE_ID, blueprint_key)],
                    false,
                )
                .status
                .contains("复制")
        );
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root_key);
        let initial = controller.paste_entries(Some(&root));
        assert!(complete_task(&mut controller, initial).model_changed);
        let initial = controller.save_project();
        let save = complete_task(&mut controller, initial);
        assert!(save.status.contains("保存项目"), "{}", save.status);
    }

    #[test]
    fn cut_paste_clears_clipboard_after_async_success() {
        let (_temporary, mut controller) = controller_fixture("CutPasteSuccess");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());

        controller.copy_entries(vec![asset.clone()], true);
        let initial = controller.paste_entries(Some(&destination));
        assert!(controller.can_paste());
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(!controller.can_paste());
        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset.entry_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui.as_str())
        );
    }

    #[test]
    fn cut_paste_preserves_clipboard_after_failure() {
        let (_temporary, mut controller) = controller_fixture("CutPasteFailure");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![ui.clone()], true);
        let initial = controller.paste_entries(Some(&ui));
        let completed = complete_task(&mut controller, initial);

        assert_eq!(
            completed.error_code,
            Some(ProjectControllerErrorCode::Command(
                ProjectErrorCode::InvalidRequest
            ))
        );
        assert!(controller.can_paste());
        assert_eq!(controller.model.state, ProjectExplorerState::Ready);
        assert!(!completed.model_changed);
        assert!(
            controller
                .clipboard
                .as_ref()
                .is_some_and(|clipboard| { clipboard.cut && clipboard.entries == vec![ui] })
        );
    }

    #[test]
    fn copy_paste_preserves_clipboard_after_success() {
        let (_temporary, mut controller) = controller_fixture("CopyPasteSuccess");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![asset.clone()], false);
        let generation = controller.clipboard.as_ref().unwrap().generation;
        let initial = controller.paste_entries(Some(&destination));
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(controller.can_paste());
        assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
            !clipboard.cut && clipboard.generation == generation && clipboard.entries == vec![asset]
        }));
    }

    #[test]
    fn stale_cut_paste_completion_does_not_clear_new_clipboard() {
        let (_temporary, mut controller) = controller_fixture("StaleCutPasteCompletion");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let cut_asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let copied_later =
            create_asset_for_test(&mut controller, Some(&root), ProjectAssetTemplate::Scene);
        let cut_asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, cut_asset);
        let copied_later = browser_entry(PROJECT_BROWSER_SOURCE_ID, copied_later);
        let destination = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui);

        controller.copy_entries(vec![cut_asset], true);
        let stale_generation = controller.clipboard.as_ref().unwrap().generation;
        let initial = controller.paste_entries(Some(&destination));
        controller.copy_entries(vec![copied_later.clone()], false);
        let current_generation = controller.clipboard.as_ref().unwrap().generation;
        assert_ne!(current_generation, stale_generation);
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        assert!(controller.clipboard.as_ref().is_some_and(|clipboard| {
            !clipboard.cut
                && clipboard.generation == current_generation
                && clipboard.entries == vec![copied_later]
        }));
    }

    #[test]
    fn invalid_destination_does_not_fallback_to_project_root() {
        let (_temporary, mut controller) = controller_fixture("StaleDestination");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
        let asset =
            create_asset_for_test(&mut controller, Some(&ui), ProjectAssetTemplate::Blueprint);
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        controller.copy_entries(vec![asset.clone()], true);
        let stale = browser_entry(PROJECT_BROWSER_SOURCE_ID, "folder:Missing");

        let result = controller.paste_entries(Some(&stale));

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::StaleDestination)
        );
        assert!(!controller.has_pending_operation());
        assert!(controller.can_paste());
        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset.entry_key)
                .and_then(|item| item.parent_key.as_deref()),
            Some(ui.entry_key.as_str())
        );
    }

    #[test]
    fn asset_destination_is_rejected_before_dispatch() {
        let (_temporary, mut controller) = controller_fixture("AssetDestination");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });
        let root = browser_entry(PROJECT_BROWSER_SOURCE_ID, root);
        let asset = create_asset_for_test(
            &mut controller,
            Some(&root),
            ProjectAssetTemplate::Blueprint,
        );
        let asset = browser_entry(PROJECT_BROWSER_SOURCE_ID, asset);
        controller.copy_entries(vec![asset.clone()], false);

        let result = controller.paste_entries(Some(&asset));

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::InvalidDestination)
        );
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn none_destination_uses_project_root() {
        let (_temporary, mut controller) = controller_fixture("ImplicitRoot");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });

        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint);

        assert_eq!(
            controller
                .model
                .items
                .iter()
                .find(|item| item.key == asset)
                .and_then(|item| item.parent_key.as_deref()),
            Some(root.as_str())
        );
    }

    #[test]
    fn foreign_source_does_not_resolve_as_project_entry() {
        let (_temporary, mut controller) = controller_fixture("ForeignSource");
        let root = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::ProjectRoot
        });

        let result = controller.handle(
            "library:system",
            ProjectExplorerAction::CreateFolder { parent_key: root },
        );

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::StaleSource)
        );
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn duplicate_with_stale_model_parent_does_not_fallback_to_root() {
        let (_temporary, mut controller) = controller_fixture("DuplicateParent");
        let ui = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let ui_ref = browser_entry(PROJECT_BROWSER_SOURCE_ID, ui.clone());
        let asset = create_asset_for_test(
            &mut controller,
            Some(&ui_ref),
            ProjectAssetTemplate::Blueprint,
        );
        controller
            .model
            .items
            .iter_mut()
            .find(|item| item.key == asset)
            .unwrap()
            .parent_key = Some("folder:Missing".into());

        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::Duplicate { key: asset },
        );
        let completed = complete_task(&mut controller, initial);

        assert!(completed.model_changed, "{}", completed.status);
        let duplicated = controller
            .model
            .items
            .iter()
            .filter(|item| item.kind == ProjectExplorerItemKind::Blueprint)
            .collect::<Vec<_>>();
        assert_eq!(duplicated.len(), 2);
        assert!(
            duplicated
                .iter()
                .all(|item| item.parent_key.as_deref() == Some(ui.as_str()))
        );
    }

    #[test]
    fn provider_failures_reach_ui_with_stable_codes() {
        let temporary = tempfile::tempdir().unwrap();
        let mut controller = ProjectController::new();
        let initial = controller.create_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("invalid-extension.zip")
                .to_string_lossy()
                .into_owned(),
        ));
        let result = complete_task(&mut controller, initial);
        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Store(
                ProjectStoreErrorCode::InvalidRequest
            ))
        );
    }

    #[test]
    fn panicking_task_reaches_ui_and_releases_busy_gate() {
        let mut controller = ProjectController::new();
        let initial = controller.dispatch_task(
            || async {
                panic!("injected controller task panic");
                #[allow(unreachable_code)]
                ProjectTaskEvent::ExternalReloaded { changed_paths: 0 }
            },
            "正在执行测试任务…".into(),
        );
        let result = complete_task(&mut controller, initial);

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Internal)
        );
        assert!(result.status.contains("injected controller task panic"));
        assert!(!controller.has_pending_operation());
    }

    #[test]
    fn task_spawn_failure_reaches_ui_and_releases_busy_gate() {
        let spawner: cell_project::task_host::NativeProjectTaskSpawner =
            Arc::new(|_, _| Err(std::io::Error::other("injected controller spawn failure")));
        let mut controller = ProjectController::new();
        controller.tasks = ProjectTaskHost::with_spawner(spawner);

        let result = controller.dispatch_task(
            || async { ProjectTaskEvent::ExternalReloaded { changed_paths: 0 } },
            "正在执行测试任务…".into(),
        );

        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Internal)
        );
        assert!(result.status.contains("injected controller spawn failure"));
        assert!(!controller.has_pending_operation());
    }
    pub(super) fn drain_scene_tasks(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> Vec<ProjectControllerOutcome> {
        let mut outcomes = vec![initial];
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation() || controller.scene.load_plan.is_some() {
            if let Some(outcome) = controller.poll_async() {
                outcomes.push(outcome);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Scene task did not settle"
            );
            std::thread::yield_now();
        }
        outcomes
    }

    fn scene_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId, AssetId) {
        let (temporary, mut controller) = controller_fixture(name);
        let first = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
            .parse()
            .unwrap();
        let second = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Scene)
            .parse()
            .unwrap();
        (temporary, controller, first, second)
    }

    #[test]
    fn prefab_preview_uses_saved_scene_projection_without_author_mutation() {
        let (_dir, mut controller) = controller_fixture("PrefabPreview");
        let project = controller.current_project_id().unwrap();
        let initial = controller.execute(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Preview.prefab".into(),
                kind: AssetKind::Prefab,
            },
            "创建预构建",
            CommandCompletionEffects::default(),
        );
        complete_task(&mut controller, initial);
        let session = controller.session.as_ref().unwrap().clone();
        let catalog = session.current_catalog().unwrap();
        let prefab = catalog
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Prefab)
            .unwrap()
            .id;
        let root = cell_3d::document::PrefabDocument::new(prefab, "Preview").root;
        let edited = controller.execute(
            ProjectCommand::ApplySemanticAction {
                asset: prefab,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target: cell_semantics::SemanticRef::document_path(
                        "prefab.entity".parse().unwrap(),
                        prefab.into_raw(),
                        cell_semantics::SemanticPath::new(format!("prefab/entity/{root}")).unwrap(),
                    ),
                    operation: "prefab.entity_create".parse().unwrap(),
                    arguments: [(
                        "prefab.name".parse().unwrap(),
                        cell_semantics::SemanticValue::Text("Child".into()),
                    )]
                    .into(),
                    expected_revision: Some(0),
                    dry_run: false,
                },
            },
            "编辑预构建",
            CommandCompletionEffects::default(),
        );
        complete_task(&mut controller, edited);
        let saved = controller.execute(
            ProjectCommand::CommitWorkingCopy {
                asset: prefab,
                message: "Save Prefab for preview".into(),
            },
            "保存预构建",
            CommandCompletionEffects::default(),
        );
        complete_task(&mut controller, saved);
        let revision = session.current_explorer_snapshot().unwrap().generation;
        let history = session.history_state();
        assert!(controller.request_model_preview(prefab));
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while controller.model_preview_data(prefab).is_none() {
            let _ = controller.poll_async();
            assert!(
                controller.model_preview_error(prefab).is_none(),
                "{:?}",
                controller.model_preview_error(prefab)
            );
            assert!(
                std::time::Instant::now() < deadline,
                "Prefab preview did not settle"
            );
            std::thread::yield_now();
        }
        let data = controller.model_preview_data(prefab).unwrap();
        let asset_preview::model_data::ModelPreviewData::Prefab(snapshot) = data.as_ref() else {
            panic!("Prefab must use a frozen SceneResourceSnapshot");
        };
        assert_eq!(snapshot.scene_asset, prefab);
        assert_eq!(snapshot.scene.roots.len(), 1);
        assert_eq!(snapshot.scene.entities.len(), 2);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision
        );
        assert_eq!(session.history_state(), history);
    }

    #[test]
    fn glb_file_menu_accepts_explicit_project_root_without_open_scene() {
        let (_dir, mut controller) = controller_fixture("FileMenuGlbRoot");
        let project = controller.current_project_id().unwrap();
        let initial = controller.scene_import_source_into(
            crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "menu.glb".into()),
            Some(ProjectEntryRef::Project { id: project }),
        );
        let results = drain_scene_tasks(&mut controller, initial);
        assert!(
            results.iter().all(|r| r.error_code.is_none()),
            "{results:?}"
        );
        assert!(controller.scene_selected_prefab().is_some());
        assert!(controller.active_scene_asset().is_none());
    }

    fn open_scene_for_test(controller: &mut ProjectController, asset: AssetId) {
        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPreview {
                key: asset.to_string(),
            },
        );
        let outcomes = drain_scene_tasks(controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(controller.active_scene_asset(), Some(asset));
        assert!(
            controller.scene_error().is_none(),
            "{}",
            controller.scene_status()
        );
        assert_eq!(controller.scene_snapshot().unwrap().scene_asset, asset);
    }

    #[test]
    fn open_scene_documents_retain_snapshots_until_close_and_switch_without_reload() {
        let (_temporary, mut controller, first, second) = scene_fixture("SceneDocumentResidency");
        open_scene_for_test(&mut controller, first);
        let first_snapshot = controller.scene.snapshot.clone().unwrap();
        assert_eq!(controller.scene.cached_snapshots.len(), 1);

        open_scene_for_test(&mut controller, second);
        assert_eq!(controller.scene.cached_snapshots.len(), 2);
        open_scene_for_test(&mut controller, first);
        assert!(Arc::ptr_eq(
            controller.scene.snapshot.as_ref().unwrap(),
            &first_snapshot
        ));
        assert!(!controller.has_pending_operation());
        assert!(controller.scene.load_plan.is_none());

        open_scene_for_test(&mut controller, second);
        controller.close_document(first);
        assert!(!controller.scene.cached_snapshots.contains_key(&first));
        assert!(controller.scene.cached_snapshots.contains_key(&second));
        assert_eq!(controller.active_scene_asset(), Some(second));
    }

    #[test]
    fn moving_loaded_entity_keeps_residency_and_presets_and_tabs_do_not_reload() {
        use cell_3d::display::ResourceDemand;
        let (_dir, mut controller, first, second) = scene_fixture("RetainedSceneResources");
        open_scene_for_test(&mut controller, first);
        let imported = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        drain_scene_tasks(&mut controller, imported);
        let placed = controller.scene_instantiate_selected_prefab();
        drain_scene_tasks(&mut controller, placed);
        let original = controller.scene.snapshot.clone().unwrap();
        assert!(!original.blocks.is_empty());
        let moved = controller.scene_set_translation([3., 4., 5.]);
        let deadline = Instant::now() + Duration::from_secs(10);
        assert!(moved.error_code.is_none(), "{moved:?}");
        while controller.has_pending_operation() || controller.scene.load_plan.is_some() {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
                let snapshot = controller.scene_snapshot().unwrap();
                assert_eq!(
                    snapshot.ready_projection().draws.len(),
                    original.ready_projection().draws.len()
                );
                for (id, bytes) in &original.blocks {
                    assert!(Arc::ptr_eq(bytes, &snapshot.blocks[id]));
                }
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .stats
                .resource_bytes_read,
            0
        );
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(controller.scene_selected_entity().unwrap())
                .unwrap()
                .translation,
            [3., 4., 5.]
        );
        let baseline = controller.image_authority_for_test();
        let generation = controller.scene.generation.load(Ordering::Acquire);
        controller.set_scene_resource_demand(ResourceDemand::FULL);
        drain_scene_tasks(&mut controller, ProjectControllerOutcome::default());
        let loaded = controller.scene.snapshot.clone().unwrap();
        for demand in [
            ResourceDemand::FLAT,
            ResourceDemand::UNLIT,
            ResourceDemand::FULL,
        ] {
            controller.set_scene_resource_demand(demand);
            assert!(!controller.has_pending_operation());
            assert!(controller.scene.load_plan.is_none());
            assert!(Arc::ptr_eq(
                &loaded,
                controller.scene.snapshot.as_ref().unwrap()
            ));
        }
        assert_eq!(
            controller.scene.generation.load(Ordering::Acquire),
            generation
        );
        open_scene_for_test(&mut controller, second);
        controller.set_scene_resource_demand(ResourceDemand::FLAT);
        open_scene_for_test(&mut controller, first);
        controller.set_scene_resource_demand(ResourceDemand::UNLIT);
        // Exercise delayed background polling after activation, not just the immediate frame.
        for _ in 0..120 {
            controller.poll_async();
            assert!(!controller.scene.refresh_requested);
            assert!(controller.scene.load_plan.is_none());
            assert!(Arc::ptr_eq(
                &loaded,
                controller.scene.snapshot.as_ref().unwrap()
            ));
        }
        assert_eq!(controller.image_authority_for_test(), baseline);
    }

    #[test]
    fn isolated_blueprint_property_preserves_unrelated_scene_and_display_plan_on_tab_return() {
        use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
        use cell_3d::display::ResourceDemand;
        use cell_semantics::SemanticValue;
        let (_dir, mut controller, scene_asset, _) = scene_fixture("BlueprintSceneScopedDiff");
        let blueprint: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let created = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::new(30., 40.),
            },
        });
        drain_scene_tasks(&mut controller, created);
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;

        open_scene_for_test(&mut controller, scene_asset);
        let imported = controller.scene_import_glb(scene_test_glb(), "scoped.glb".into());
        drain_scene_tasks(&mut controller, imported);
        let placed = controller.scene_instantiate_selected_prefab();
        drain_scene_tasks(&mut controller, placed);
        let before = controller.scene.snapshot.as_ref().unwrap().clone();
        assert_eq!(before.demand, ResourceDemand::UNLIT);
        assert!(!before.blocks.is_empty());
        assert!(controller.scene.load_plan.is_none());
        assert!(
            controller
                .scene
                .cached_load_plans
                .get(&scene_asset)
                .is_some_and(scene_editor::SceneLoadPlan::is_complete)
        );
        let scene_generation = controller.scene.generation.load(Ordering::Acquire);

        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let edited = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Unrelated graph title".into()),
            },
        });
        drain_scene_tasks(&mut controller, edited);
        let undo = controller.execute(
            ProjectCommand::Undo,
            "Undo unrelated Blueprint edit",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undo)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let current_revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        assert_eq!(
            controller
                .verified_changed_assets(project, before.project_revision, current_revision)
                .unwrap(),
            std::collections::BTreeSet::from([blueprint])
        );

        open_scene_for_test(&mut controller, scene_asset);
        let after = controller.scene.snapshot.as_ref().unwrap();
        assert_eq!(
            after.project_revision.value(),
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation
        );
        assert_eq!(
            controller.scene.generation.load(Ordering::Acquire),
            scene_generation
        );
        assert!(controller.scene.load_plan.is_none());
        assert_eq!(
            controller
                .scene
                .cached_load_plans
                .get(&scene_asset)
                .unwrap()
                .snapshot()
                .project_revision,
            after.project_revision
        );
        for (id, bytes) in &before.blocks {
            assert!(Arc::ptr_eq(bytes, &after.blocks[id]));
        }
        assert!(controller.set_scene_resource_demand(ResourceDemand::FULL));
        drain_scene_tasks(&mut controller, ProjectControllerOutcome::default());
        assert_eq!(
            controller.scene.generation.load(Ordering::Acquire),
            scene_generation
        );
        assert_eq!(
            controller.scene.snapshot.as_ref().unwrap().demand,
            ResourceDemand::FULL
        );
        let moved = controller.scene_set_translation([2., 3., 4.]);
        assert!(moved.error_code.is_none(), "{moved:?}");
        drain_scene_tasks(&mut controller, moved);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(controller.scene_selected_entity().unwrap())
                .unwrap()
                .translation,
            [2., 3., 4.]
        );
    }

    #[test]
    fn isolated_blueprint_property_preserves_unrelated_ui_author_view_on_tab_return() {
        use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
        use cell_semantics::SemanticValue;
        let (_dir, mut controller) = controller_fixture("BlueprintUiScopedDiff");
        let blueprint: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let ui_asset: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let created = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::new(30., 40.),
            },
        });
        drain_scene_tasks(&mut controller, created);
        let node = controller.blueprint_snapshot().unwrap().document.nodes[0].id;

        let opened = controller.open_document(project, ui_asset);
        drain_scene_tasks(&mut controller, opened);
        let before = controller.ui_snapshot().unwrap().clone();
        let view_generation = controller.ui_view_generation_for_test();
        let root = before.document.as_ref().unwrap().root;

        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let edited = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Unrelated title".into()),
            },
        });
        drain_scene_tasks(&mut controller, edited);
        let bridges = controller.verified_author_revisions.len();
        let undone = controller.execute(
            ProjectCommand::Undo,
            "Undo unrelated Blueprint title",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(controller.verified_author_revisions.len(), bridges + 1);
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            blueprint_editor::NodeTemplate::Text.title()
        );
        let opened = controller.open_document(project, ui_asset);
        drain_scene_tasks(&mut controller, opened);
        let after = controller.ui_snapshot().unwrap();
        assert_eq!(controller.ui_view_generation_for_test(), view_generation);
        assert_eq!(after.document_revision, before.document_revision);
        assert_eq!(after.document, before.document);
        assert_eq!(
            after.project_revision.value(),
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation
        );
        assert!(!controller.has_pending_operation());
        let created = controller.ui_create_widget("Button", Some(root));
        assert!(created.error_code.is_none(), "{created:?}");
        drain_scene_tasks(&mut controller, created);
        assert!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .len()
                > 1
        );
    }

    #[test]
    fn isolated_scene_edit_preserves_unrelated_blueprint_graph_on_tab_return() {
        use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
        use cell_semantics::SemanticValue;
        let (_dir, mut controller, scene_asset, _) = scene_fixture("SceneBlueprintScopedDiff");
        let blueprint: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Blueprint)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let created = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Text,
                position: math::Vec2::new(10., 20.),
            },
        });
        drain_scene_tasks(&mut controller, created);
        let before = controller.blueprint_snapshot().unwrap().document.clone();
        let node = before.nodes[0].id;
        let author_revision = controller.blueprint_snapshot().unwrap().document_revision;

        open_scene_for_test(&mut controller, scene_asset);
        let edited = controller.scene_create_entity();
        drain_scene_tasks(&mut controller, edited);
        assert!(!controller.verified_author_revisions.is_empty());
        let bridges = controller.verified_author_revisions.len();
        let undone = controller.execute(
            ProjectCommand::Undo,
            "Undo unrelated Scene entity",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(controller.verified_author_revisions.len(), bridges + 1);
        let opened = controller.open_document(project, blueprint);
        drain_scene_tasks(&mut controller, opened);
        let after = controller.blueprint_snapshot().unwrap();
        assert!(Arc::ptr_eq(&before, &after.document));
        assert_eq!(after.document_revision, author_revision);
        assert_eq!(
            after.project_revision.value(),
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation
        );
        let edited = controller.apply_blueprint_edit(BlueprintEditAction {
            context: controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.title".into(),
                value: SemanticValue::Text("Still editable".into()),
            },
        });
        assert!(edited.error_code.is_none(), "{edited:?}");
        drain_scene_tasks(&mut controller, edited);
        assert_eq!(
            controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .node(node)
                .unwrap()
                .title,
            "Still editable"
        );
    }

    #[test]
    fn scene_undo_keeps_inactive_ui_author_view_until_catalog_proof_on_return() {
        let (_dir, mut controller, scene_asset, _) = scene_fixture("SceneUndoUiScopedDiff");
        let ui_asset: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
                .parse()
                .unwrap();
        let project = controller.current_project_id().unwrap();
        open_scene_for_test(&mut controller, scene_asset);
        let created = controller.scene_create_entity();
        assert!(
            drain_scene_tasks(&mut controller, created)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        let opened = controller.open_document(project, ui_asset);
        drain_scene_tasks(&mut controller, opened);
        let before = controller.ui_snapshot().unwrap().clone();
        let generation = controller.ui_view_generation_for_test();
        open_scene_for_test(&mut controller, scene_asset);
        let undone = controller.execute(
            ProjectCommand::Undo,
            "Undo Scene without rebuilding UI",
            CommandCompletionEffects::default(),
        );
        assert!(
            drain_scene_tasks(&mut controller, undone)
                .iter()
                .all(|outcome| outcome.error_code.is_none())
        );
        assert_eq!(controller.ui_view_generation_for_test(), generation);

        let opened = controller.open_document(project, ui_asset);
        drain_scene_tasks(&mut controller, opened);
        let after = controller.ui_snapshot().unwrap();
        assert_eq!(controller.ui_view_generation_for_test(), generation);
        assert_eq!(after.document_revision, before.document_revision);
        assert_eq!(after.document, before.document);
    }

    fn create_scene_entity_for_test(controller: &mut ProjectController) -> SceneEntityId {
        let initial = controller.scene_create_entity();
        let outcomes = drain_scene_tasks(controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        controller
            .scene_selected_entity()
            .expect("created entity is selected from the applied Diff")
    }

    fn scene_revision(controller: &ProjectController) -> cell_project::ProjectRevision {
        cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        )
    }

    fn scene_document(
        controller: &ProjectController,
        asset: AssetId,
    ) -> cell_3d::document::SceneDocument {
        let session = controller.session.as_ref().unwrap();
        let document = pollster::block_on(session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: scene_revision(controller),
                max_bytes: 16 * 1024 * 1024,
            },
            OperationContext::default(),
        ))
        .unwrap();
        scene_editor::SceneProjectAdapter::new()
            .decode(&document.document.bytes)
            .unwrap()
    }

    #[test]
    fn scene_multi_selection_and_immutable_copy_are_view_only_and_do_not_cross_documents() {
        let (_temporary, mut controller, first, second) = scene_fixture("SceneBasicSelection");
        open_scene_for_test(&mut controller, first);
        let left = create_scene_entity_for_test(&mut controller);
        let right = create_scene_entity_for_test(&mut controller);
        let revision = scene_revision(&controller);
        let document = controller.scene_snapshot().unwrap().scene.clone();
        let selected = controller.select_scene_entities(vec![right, left, right], Some(left));
        assert!(selected.error_code.is_none());
        assert_eq!(controller.scene_selected_entities(), vec![right, left]);
        assert_eq!(controller.scene_selected_entity(), Some(left));
        assert_eq!(scene_revision(&controller), revision);
        assert_eq!(controller.scene_snapshot().unwrap().scene, document);
        let payload = controller.scene_copy_fragment(&[right, left]).unwrap();
        assert!(!payload.is_empty());
        assert_eq!(scene_revision(&controller), revision);
        controller.clear_scene_selection();
        assert!(controller.scene_selected_entities().is_empty());
        assert_eq!(controller.scene_selected_entity(), None);
        assert_eq!(scene_revision(&controller), revision);
        controller.select_scene_entities(vec![left, right], Some(right));
        let invalid = controller.select_scene_entities(vec![left], Some(right));
        assert!(invalid.error_code.is_some());
        assert_eq!(controller.scene_selected_entities(), vec![left, right]);
        open_scene_for_test(&mut controller, second);
        assert!(controller.scene_selected_entities().is_empty());
        assert_eq!(controller.scene_selected_entity(), None);
        let pasted = controller.scene_paste_fragment(payload, None);
        let outcomes = drain_scene_tasks(&mut controller, pasted);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(controller.scene_selected_entities().len(), 2);
        assert!(
            controller
                .scene_selected_entities()
                .iter()
                .all(|id| *id != left && *id != right)
        );
        let removed = controller.scene_delete_entity();
        let outcomes = drain_scene_tasks(&mut controller, removed);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities
                .is_empty()
        );
        assert!(controller.scene_selected_entities().is_empty());
    }

    fn gate_next_project_worker(controller: &mut ProjectController) -> Arc<std::sync::Barrier> {
        assert!(!controller.has_pending_operation());
        let gate = Arc::new(std::sync::Barrier::new(2));
        let worker_gate = gate.clone();
        controller.tasks = ProjectTaskHost::with_spawner(Arc::new(move |_, task| {
            let gate = worker_gate.clone();
            std::thread::spawn(move || {
                gate.wait();
                task();
            });
            Ok(())
        }));
        gate
    }

    #[test]
    fn scene_identity_requires_open_and_wrong_editor_or_entity_never_mutates() {
        let (_temporary, mut controller, first, second) = scene_fixture("SceneIdentity");
        let original_revision = scene_revision(&controller);
        let opening = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::Select {
                key: first.to_string(),
            },
        );
        assert_eq!(controller.scene.browser_selection, Some(first));
        assert_eq!(
            controller.active_scene_asset(),
            Some(first),
            "single Browser selection opens the Scene editor"
        );
        assert!(controller.scene_create_entity().error_code.is_some());
        let outcomes = drain_scene_tasks(&mut controller, opening);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(scene_revision(&controller), original_revision);
        let entity = create_scene_entity_for_test(&mut controller);
        open_scene_for_test(&mut controller, second);
        let revision = scene_revision(&controller);
        assert!(controller.select_scene_entity(entity).error_code.is_some());
        assert!(
            controller
                .scene_set_translation_axis(0, 2.0)
                .error_code
                .is_some()
        );
        assert_eq!(scene_revision(&controller), revision);
        assert!(scene_document(&controller, second).entities.is_empty());
        assert!(
            scene_document(&controller, first)
                .entities
                .contains_key(&entity)
        );
        controller.activate_editor("editor-ui");
        assert!(!controller.scene_editor_active());
        assert_eq!(controller.active_scene_asset(), None);
        assert!(controller.scene_create_entity().error_code.is_some());
        assert_eq!(scene_revision(&controller), revision);
        let refreshed = controller.activate_editor("editor-scene");
        drain_scene_tasks(&mut controller, refreshed);
        assert_eq!(controller.active_scene_asset(), Some(second));
    }

    #[test]
    fn scene_axis_edits_share_project_undo_and_saved_scene_reopens() {
        let (temporary, mut controller, first, _) = scene_fixture("SceneUndoReopen");
        open_scene_for_test(&mut controller, first);
        let entity = create_scene_entity_for_test(&mut controller);
        let initial = controller.scene_set_translation([1.0, 2.0, 3.0]);
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        let initial = controller.scene_set_translation_axis(0, 9.0);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            scene_document(&controller, first)
                .transform(entity)
                .unwrap()
                .translation,
            [9.0, 2.0, 3.0]
        );
        let original_history = controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap();
        let original_revision = scene_revision(&controller);
        assert!(
            controller
                .scene_set_translation_axis(3, 2.0)
                .error_code
                .is_some()
        );
        assert!(
            controller
                .scene_set_translation([f64::NAN, 0.0, 0.0])
                .error_code
                .is_some()
        );
        assert_eq!(scene_revision(&controller), original_revision);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            original_history
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation,
            [1.0, 2.0, 3.0]
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation,
            [9.0, 2.0, 3.0]
        );
        let initial = controller.scene_save();
        drain_scene_tasks(&mut controller, initial);
        assert!(!controller.scene_snapshot().unwrap().author_dirty);
        assert!(controller.close_project().error_code.is_none());
        assert_eq!(controller.current_project_id(), None);
        assert_eq!(controller.active_scene_asset(), None);
        assert!(controller.scene_snapshot().is_none());
        assert!(controller.scene_selected_entity().is_none());
        let initial = controller.open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("SceneUndoReopen.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        let opened = complete_task(&mut controller, initial);
        assert!(opened.error_code.is_none(), "{}", opened.status);
        assert!(
            controller.active_scene_asset().is_none(),
            "reopen does not guess a Scene"
        );
        open_scene_for_test(&mut controller, first);
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(entity)
                .unwrap()
                .translation,
            [9.0, 2.0, 3.0]
        );
        assert!(!controller.scene_snapshot().unwrap().author_dirty);
    }

    #[test]
    fn obsolete_scene_edit_is_cancelled_before_publication_and_busy_calls_do_not_queue() {
        let (_temporary, mut controller, first, second) = scene_fixture("SceneCancel");
        open_scene_for_test(&mut controller, first);
        let revision = scene_revision(&controller);
        let gate = gate_next_project_worker(&mut controller);
        let pending = controller.scene_create_entity();
        assert!(pending.error_code.is_none());
        assert!(controller.has_pending_operation());
        let busy = controller.scene_create_entity();
        assert_eq!(
            busy.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy
            ))
        );
        let close = controller.close_project();
        assert_eq!(
            close.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy
            ))
        );
        let changed = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPinned {
                key: second.to_string(),
            },
        );
        assert_eq!(controller.active_scene_asset(), Some(second));
        gate.wait();
        let outcomes = drain_scene_tasks(&mut controller, changed);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(scene_revision(&controller), revision);
        assert!(scene_document(&controller, first).entities.is_empty());
        assert!(scene_document(&controller, second).entities.is_empty());
        assert_eq!(controller.scene_snapshot().unwrap().scene_asset, second);
        assert!(controller.scene_selected_entity().is_none());
    }

    #[test]
    fn scene_visual_demand_extends_inflight_plan_without_restarting_author_read() {
        use cell_3d::display::ResourceDemand;
        let (_dir, mut controller, first, _) = scene_fixture("SceneDemandGeneration");
        open_scene_for_test(&mut controller, first);
        assert_eq!(
            controller.scene_snapshot().unwrap().demand,
            ResourceDemand::UNLIT
        );
        let before = controller.image_authority_for_test();
        let started = controller.scene_refresh();
        let old_key = controller.scene_request_key().unwrap();
        let token = controller
            .scene
            .pending_read
            .as_ref()
            .unwrap()
            .1
            .token()
            .unwrap();
        assert!(controller.set_scene_resource_demand(ResourceDemand::FULL));
        assert!(!token.is_cancelled());
        assert!(controller.scene_request_is_current(old_key));
        assert!(!controller.set_scene_resource_demand(ResourceDemand::FULL));
        let results = drain_scene_tasks(&mut controller, started);
        assert!(
            results.iter().all(|o| o.error_code.is_none()),
            "{results:?}"
        );
        assert_eq!(
            controller.scene_snapshot().unwrap().demand,
            ResourceDemand::FULL
        );
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn scene_read_cancellation_keeps_receipt_and_authority() {
        let (_dir, mut controller, first, _) = scene_fixture("SceneReadCancellation");
        open_scene_for_test(&mut controller, first);
        let before = controller.image_authority_for_test();
        let started = controller.scene_refresh();
        let token = controller
            .scene
            .pending_read
            .as_ref()
            .unwrap()
            .1
            .token()
            .unwrap();
        controller.invalidate_scene_snapshot();
        assert!(token.is_cancelled());
        assert!(
            controller.tasks.is_pending(),
            "cancel must not release an unconsumed root receipt"
        );
        let outcomes = drain_scene_tasks(&mut controller, started);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
        assert!(controller.scene.pending_read.is_none());
        assert_eq!(controller.image_authority_for_test(), before);
    }

    #[test]
    fn stale_snapshot_and_failed_snapshot_cannot_replace_the_last_successful_picture() {
        let (_temporary, mut controller, first, second) = scene_fixture("SceneSnapshotGeneration");
        open_scene_for_test(&mut controller, first);
        let accepted = controller.scene.snapshot.clone().unwrap();
        let key = controller.scene_request_key().unwrap();
        // A later request owns the generation, even when it targets the same asset again.
        controller.invalidate_scene_snapshot();
        let pending_key = controller.scene_request_key().unwrap();
        let mut wrong = (*accepted).clone();
        wrong.scene_asset = second;
        let stale = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key,
            result: Ok(Arc::new(wrong)),
        });
        assert!(stale.error_code.is_none());
        assert!(Arc::ptr_eq(
            controller.scene.snapshot.as_ref().unwrap(),
            &accepted
        ));
        assert!(controller.scene_error().is_some());
        // A failure for the current request keeps the image but makes old properties read-only.
        controller.scene.refresh_requested = false;
        let failure = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key: pending_key,
            result: Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "test snapshot",
                "missing referenced resource",
            )),
        });
        assert!(failure.error_code.is_some());
        assert!(Arc::ptr_eq(
            controller.scene.snapshot.as_ref().unwrap(),
            &accepted
        ));
        let before = scene_revision(&controller);
        assert!(controller.scene_create_entity().error_code.is_some());
        assert_eq!(scene_revision(&controller), before);
        let initial = controller.scene_refresh();
        drain_scene_tasks(&mut controller, initial);
        assert!(controller.scene_error().is_none());
        assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
    }

    #[test]
    fn busy_scene_snapshot_read_retries_without_discarding_the_last_picture() {
        let (_temporary, mut controller, first, _) = scene_fixture("SceneSnapshotBusyRetry");
        open_scene_for_test(&mut controller, first);
        let accepted = controller.scene.snapshot.clone().unwrap();
        controller.invalidate_scene_snapshot();
        let key = controller.scene_request_key().unwrap();
        controller.scene.refresh_requested = false;
        let busy = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key,
            result: Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "read resource blob",
                "concurrent thumbnail read",
            )),
        });
        assert!(busy.error_code.is_none());
        assert!(controller.scene.refresh_requested);
        assert!(controller.scene.refresh_retry_at.is_some());
        assert!(Arc::ptr_eq(
            controller.scene.snapshot.as_ref().unwrap(),
            &accepted
        ));
        controller.scene.refresh_retry_at = Some(Instant::now() - Duration::from_millis(1));
        let initial = controller.start_scene_refresh().unwrap();
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert!(controller.scene_error().is_none());
        assert_eq!(controller.scene_snapshot().unwrap().scene_asset, first);
    }

    #[test]
    fn snapshot_completed_at_an_older_project_revision_is_reloaded_before_editing() {
        let (_temporary, mut controller, first, _) = scene_fixture("SceneRevision");
        open_scene_for_test(&mut controller, first);
        let accepted = controller.scene.snapshot.clone().unwrap();
        let key = controller.scene_request_key().unwrap();
        let session = controller.session.as_ref().unwrap().clone();
        let result = pollster::block_on(session.execute_command(
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project { id: key.project },
                name: "Later".into(),
            },
            "external committed change".into(),
        ))
        .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        let rejected = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key,
            result: Ok(accepted.clone()),
        });
        assert!(controller.scene_error().is_some());
        assert!(controller.scene.refresh_requested);
        assert!(Arc::ptr_eq(
            controller.scene.snapshot.as_ref().unwrap(),
            &accepted
        ));
        drain_scene_tasks(&mut controller, rejected);
        assert_eq!(
            controller.scene_snapshot().unwrap().project_revision,
            result.revision
        );
        assert!(controller.scene_error().is_none());
    }

    #[test]
    fn already_published_edit_is_consumed_after_switch_without_selecting_in_the_wrong_scene() {
        let (_temporary, mut controller, first, second) = scene_fixture("ScenePublished");
        open_scene_for_test(&mut controller, first);
        let key = controller.scene_request_key().unwrap();
        let session = controller.session.as_ref().unwrap().clone();
        // Hold a real applied result until after the editor has moved to another Scene.
        let plan = pollster::block_on(scene_editor::prepare_scene_edit(
            session.as_ref(),
            SceneEditTarget {
                project: key.project,
                scene: first,
                expected_project_revision: scene_revision(&controller),
            },
            SceneEditRequest::CreateEntity {
                parent: None,
                name: "Published".into(),
            },
            "Published test",
            &mut cell_id::SystemIdGenerator,
            OperationContext::default(),
        ))
        .unwrap()
        .unwrap();
        let result = pollster::block_on(session.apply_prepared(plan)).unwrap();
        let entity = scene_editor::created_scene_entity(&result, first).unwrap();
        controller.scene.asset = Some(second);
        controller.scene.selected_entity = None;
        controller.invalidate_scene_snapshot();
        let output = controller.apply_task_event(ProjectTaskEvent::SceneEditCompleted {
            key,
            label: "Published test".into(),
            select_created: true,
            migration: None,
            result: Ok(Some(result)),
        });
        assert!(
            output.model_changed,
            "published Diff must still refresh Browser and History"
        );
        assert!(controller.can_undo());
        drain_scene_tasks(&mut controller, output);
        assert_eq!(controller.active_scene_asset(), Some(second));
        assert_eq!(controller.scene_selected_entity(), None);
        assert!(
            scene_document(&controller, first)
                .entities
                .contains_key(&entity)
        );
        assert!(scene_document(&controller, second).entities.is_empty());
        let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        drain_scene_tasks(&mut controller, undo);
        assert!(scene_document(&controller, first).entities.is_empty());
        assert_eq!(controller.active_scene_asset(), Some(second));
    }

    #[test]
    fn closing_and_switching_projects_clear_all_scene_identities_and_old_completions() {
        let (_temporary, mut controller, first, _) = scene_fixture("SceneProjectSwitch");
        open_scene_for_test(&mut controller, first);
        create_scene_entity_for_test(&mut controller);
        let old_key = controller.scene_request_key().unwrap();
        let old_snapshot = controller.scene.snapshot.clone().unwrap();
        let second_project = tempfile::tempdir().unwrap();
        let opened = controller.create_project(ProjectSelection::NativePath(
            second_project
                .path()
                .join("Other.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        let completed = complete_task(&mut controller, opened);
        assert!(completed.error_code.is_none(), "{}", completed.status);
        assert_ne!(controller.current_project_id(), Some(old_key.project));
        assert!(controller.active_scene_asset().is_none());
        assert!(controller.scene_selected_entity().is_none());
        assert!(controller.scene_selected_prefab().is_none());
        assert!(controller.scene_snapshot().is_none());
        controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key: old_key,
            result: Ok(old_snapshot),
        });
        assert!(controller.scene_snapshot().is_none());
        assert!(controller.scene_error().is_none());
    }
    #[test]
    fn scene_progressive_batches_publish_descriptors_then_residency_without_author_edits() {
        let (_temporary, mut controller, scene, _) = scene_fixture("ProgressiveSceneController");
        open_scene_for_test(&mut controller, scene);
        let import = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        drain_scene_tasks(&mut controller, import);
        let place = controller.scene_instantiate_selected_prefab();
        drain_scene_tasks(&mut controller, place);
        assert!(!controller.scene_snapshot().unwrap().blocks.is_empty());
        let authority = controller.image_authority_for_test();
        // This test exercises a cold load; retained plans are covered separately.
        controller.scene.cached_load_plans.clear();
        controller.invalidate_scene_snapshot();
        controller.start_scene_refresh().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut saw_descriptors = false;
        let mut generations = Vec::new();
        loop {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
                if let Some(snapshot) = controller.scene_snapshot() {
                    generations.push(snapshot.residency_generation);
                    if snapshot.residency_generation == 0 && controller.scene.load_plan.is_some() {
                        saw_descriptors = true;
                        assert!(!snapshot.projection.draws.is_empty());
                        assert!(snapshot.ready_projection().draws.is_empty());
                        assert!(snapshot.blocks.is_empty());
                        assert!(
                            !controller.has_pending_operation(),
                            "payload queue must not own root author admission between batches"
                        );
                    }
                }
            }
            if !controller.has_pending_operation() && controller.scene.load_plan.is_none() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(saw_descriptors);
        assert!(generations.iter().any(|generation| *generation > 0));
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .ready_projection()
                .draws
                .len(),
            1
        );
        assert_eq!(controller.image_authority_for_test(), authority);
        assert!(controller.scene.pending_read.is_none());
        assert!(controller.scene.load_context.is_none());
    }

    #[test]
    fn progressive_scene_generation_cancels_between_batches_and_author_command_keeps_priority() {
        let (_temporary, mut controller, scene, _) =
            scene_fixture("ProgressiveSceneAuthorPriority");
        open_scene_for_test(&mut controller, scene);
        let import = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        drain_scene_tasks(&mut controller, import);
        let place = controller.scene_instantiate_selected_prefab();
        drain_scene_tasks(&mut controller, place);
        controller.scene.cached_load_plans.clear();
        controller.invalidate_scene_snapshot();
        controller.start_scene_refresh().unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.scene.load_plan.is_none() {
            controller.poll_async();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        let token = controller
            .scene
            .load_context
            .as_ref()
            .unwrap()
            .cancellation
            .clone();
        let before = controller.scene_snapshot().unwrap().scene.entities.len();
        controller.set_scene_payload_loading_suspended(true);
        assert!(controller.poll_async().is_none());
        assert!(!controller.tasks.is_pending());
        assert!(controller.scene.load_plan.is_some());
        assert!(!controller.has_pending_author_operation());
        controller.set_scene_payload_loading_suspended(false);
        let command = controller.scene_create_entity();
        assert!(command.error_code.is_none());
        assert!(
            controller.has_pending_author_operation(),
            "submitted author command must never be classified as disposable payload IO"
        );
        let outcomes = drain_scene_tasks(&mut controller, command);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        assert!(
            token.is_cancelled(),
            "author change must cancel the old residency generation"
        );
        assert_eq!(
            controller.scene_snapshot().unwrap().scene.entities.len(),
            before + 1
        );
        assert_eq!(
            controller
                .scene_snapshot()
                .unwrap()
                .ready_projection()
                .draws
                .len(),
            1
        );
    }

    fn scene_test_glb() -> Vec<u8> {
        let mut json = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0"}, "scene":0, "scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}], "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1.0]}}],
            "buffers":[{"byteLength":36}], "bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        })).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let bin: Vec<u8> = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        let mut bytes = Vec::new();
        bytes.extend(b"glTF");
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend(((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(0x4E4F534A_u32.to_le_bytes());
        bytes.extend(json);
        bytes.extend((bin.len() as u32).to_le_bytes());
        bytes.extend(0x004E4942_u32.to_le_bytes());
        bytes.extend(bin);
        bytes
    }

    #[test]
    fn scene_import_selects_only_its_new_prefab_and_never_implicitly_places_it() {
        let (_temporary, mut controller, first, _) = scene_fixture("SceneImport");
        open_scene_for_test(&mut controller, first);
        let initial = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        let first_prefab = controller.scene_selected_prefab().unwrap();
        assert_eq!(controller.active_scene_asset(), Some(first));
        assert!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities
                .is_empty()
        );
        let initial = controller.scene_import_glb(scene_test_glb(), "triangle.glb".into());
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        let second_prefab = controller.scene_selected_prefab().unwrap();
        assert_ne!(first_prefab, second_prefab);
        assert_eq!(controller.active_scene_asset(), Some(first));
        assert!(
            controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities
                .is_empty()
        );
        let revision = scene_revision(&controller);
        let history = controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap();
        let invalid = controller.scene_import_glb(vec![0; 12], "invalid.glb".into());
        let outcomes = drain_scene_tasks(&mut controller, invalid);
        assert!(outcomes.iter().any(|outcome| outcome.error_code.is_some()));
        assert_eq!(controller.scene_selected_prefab(), Some(second_prefab));
        assert_eq!(scene_revision(&controller), revision);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            history
        );
        let placed = controller.scene_instantiate_selected_prefab();
        let outcomes = drain_scene_tasks(&mut controller, placed);
        assert!(
            outcomes.iter().all(|outcome| outcome.error_code.is_none()),
            "{outcomes:?}"
        );
        let entity = controller.scene_selected_entity().unwrap();
        let document = scene_document(&controller, first);
        assert_eq!(
            document.entities[&entity]
                .prefab_source
                .as_ref()
                .unwrap()
                .prefab,
            second_prefab
        );
        // Selecting a Model must remove the previous Prefab intent rather than reusing it.
        let model = controller
            .session
            .as_ref()
            .unwrap()
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|asset| asset.kind == AssetKind::Model)
            .unwrap()
            .id;
        controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::Select {
                key: model.to_string(),
            },
        );
        assert_eq!(controller.scene_selected_prefab(), None);
        let revision = scene_revision(&controller);
        assert!(
            controller
                .scene_instantiate_selected_prefab()
                .error_code
                .is_some()
        );
        assert_eq!(scene_revision(&controller), revision);
    }

    #[test]
    fn folder_3d_import_publishes_assets_in_captured_folder_and_rejects_stale_target() {
        let (temporary, mut controller, _, _) = scene_fixture("Folder3dImport");
        let folder_key = item_key(&controller, |item| {
            item.kind == ProjectExplorerItemKind::Folder && item.label == "UI"
        });
        let folder = browser_entry(PROJECT_BROWSER_SOURCE_ID, folder_key);
        let (project, destination) = controller.scene_import_target(&folder).unwrap();
        assert_eq!(controller.current_project_id(), Some(project));
        assert!(matches!(destination, ProjectEntryRef::Folder { .. }));

        let initial = controller.scene_import_source_into(
            crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "triangle.glb".into()),
            Some(destination.clone()),
        );
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|result| result.error_code.is_none()),
            "{outcomes:?}"
        );
        assert!(outcomes.iter().any(|result| result.scene_import_completed));
        let prefab = controller.scene_selected_prefab().unwrap();
        let snapshot = controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap();
        let imported_parent = snapshot
            .entries
            .iter()
            .find(|entry| entry.key == ProjectEntryRef::Asset { id: prefab })
            .unwrap()
            .parent
            .clone()
            .unwrap();
        assert!(matches!(imported_parent, ProjectEntryRef::Folder { .. }));
        assert_eq!(
            snapshot
                .entries
                .iter()
                .find(|entry| entry.key == imported_parent)
                .unwrap()
                .parent,
            Some(destination.clone())
        );
        assert!(snapshot.entries.iter().any(|entry| {
            matches!(
                entry.kind,
                ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Model
                }
            ) && entry.parent == Some(imported_parent.clone())
        }));

        let initial = controller.save_project();
        assert!(complete_task(&mut controller, initial).error_code.is_none());
        assert!(controller.close_project().error_code.is_none());
        let initial = controller.open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("Folder3dImport.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        assert!(complete_task(&mut controller, initial).error_code.is_none());
        let reopened = controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap();
        assert_eq!(
            reopened
                .entries
                .iter()
                .find(|entry| entry.key == ProjectEntryRef::Asset { id: prefab })
                .unwrap()
                .parent,
            Some(imported_parent)
        );

        let revision = scene_revision(&controller);
        let invalid = controller.scene_import_source_into(
            crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "triangle.glb".into()),
            Some(ProjectEntryRef::Folder {
                path: db::AssetPath::new("Missing").unwrap(),
            }),
        );
        assert!(invalid.error_code.is_some());
        assert_eq!(scene_revision(&controller), revision);
        assert!(
            controller
                .scene_import_target(&browser_entry("library", folder.entry_key))
                .is_err()
        );
    }

    fn open_ui_for_test(controller: &mut ProjectController, asset: AssetId) {
        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPreview {
                key: asset.to_string(),
            },
        );
        let outcomes = drain_scene_tasks(controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        assert_eq!(controller.active_ui_asset(), Some(asset));
        assert!(controller.ui_snapshot().unwrap().document.is_some());
    }

    #[test]
    fn ui_author_layout_uses_project_history_and_saved_asset_identity() {
        let (temporary, mut controller) = controller_fixture("UiAuthorHistory");
        let first: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let second: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
                .parse()
                .unwrap();
        open_ui_for_test(&mut controller, first);
        let initial = controller.ui_create_widget("Button", None);
        let outcomes = drain_scene_tasks(&mut controller, initial);
        assert!(
            outcomes.iter().all(|o| o.error_code.is_none()),
            "{outcomes:?}"
        );
        let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
        let child = doc.nodes[&doc.root].children[0].child;
        assert!(controller.ui_select_node(child).error_code.is_none());
        let initial = controller.ui_set_property(
            "text",
            cell_semantics::SemanticValue::Text("Saved UI".into()),
        );
        drain_scene_tasks(&mut controller, initial);
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        drain_scene_tasks(&mut controller, initial);
        assert_ne!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .text,
            "Saved UI"
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .text,
            "Saved UI"
        );
        let initial = controller.ui_save();
        drain_scene_tasks(&mut controller, initial);
        assert!(!controller.ui_snapshot().unwrap().dirty);
        open_ui_for_test(&mut controller, second);
        assert!(controller.ui_select_node(child).error_code.is_some());
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .len(),
            1
        );
        assert!(controller.close_project().error_code.is_none());
        let path = temporary.path().join("UiAuthorHistory.cell");
        let initial = controller.open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
        complete_task(&mut controller, initial);
        open_ui_for_test(&mut controller, first);
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&child]
                .text,
            "Saved UI"
        );
    }

    #[test]
    fn ui_author_switch_cancels_unpublished_edit_and_rejects_busy_input() {
        let (_temporary, mut controller) = controller_fixture("UiAuthorCancel");
        let first: AssetId = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let second: AssetId =
            create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
                .parse()
                .unwrap();
        open_ui_for_test(&mut controller, first);
        let revision = scene_revision(&controller);
        let gate = gate_next_project_worker(&mut controller);
        assert!(
            controller
                .ui_create_widget("Button", None)
                .error_code
                .is_none()
        );
        assert_eq!(
            controller.ui_create_widget("Button", None).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::Busy
            ))
        );
        let changed = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::OpenPreview {
                key: second.to_string(),
            },
        );
        gate.wait();
        while controller.tasks.is_pending() {
            if let Some(event) = controller.tasks.poll() {
                controller.apply_task_event(event.unwrap());
            }
            std::thread::yield_now();
        }
        controller.tasks = ProjectTaskHost::new();
        drain_scene_tasks(&mut controller, changed);
        assert_eq!(scene_revision(&controller), revision);
        assert_eq!(controller.active_ui_asset(), Some(second));
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .len(),
            1
        );
        open_ui_for_test(&mut controller, first);
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes
                .len(),
            1
        );
    }
    #[test]
    fn ui_author_structure_commands_preserve_identity_history_and_saved_tree() {
        let (temporary, mut controller) = controller_fixture("UiStructure");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        open_ui_for_test(&mut controller, asset);
        let initial = controller.ui_create_widget("VBox", None);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
        let root = doc.root;
        let group = doc.nodes[&root].children[0].child;
        let initial = controller.ui_create_widget("Label", Some(group));
        drain_scene_tasks(&mut controller, initial);
        let before = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .clone();
        let leaf = before.nodes[&group].children[0].child;
        let initial = controller.ui_clone_node(group);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let cloned = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .clone();
        let copy = cloned.nodes[&root].children[1].child;
        let copy_leaf = cloned.nodes[&copy].children[0].child;
        assert_ne!(copy, group);
        assert_ne!(copy_leaf, leaf);
        assert_eq!(cloned.layout(copy), before.layout(group));
        assert_eq!(cloned.layout(copy_leaf), before.layout(leaf));
        let initial = controller.ui_reorder_node(copy, 0);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&root]
                .children[0]
                .child,
            copy
        );
        let initial = controller.ui_reparent_node(leaf, copy, 1, false);
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        let expected = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .clone();
        assert_eq!(expected.parent_of(leaf), Some(copy));
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .parent_of(leaf),
            Some(group)
        );
        let initial = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        drain_scene_tasks(&mut controller, initial);
        assert_eq!(
            controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
            &expected
        );
        let initial = controller.ui_save();
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|o| o.error_code.is_none())
        );
        assert!(controller.close_project().error_code.is_none());
        let initial = controller.open_project(ProjectSelection::NativePath(
            temporary
                .path()
                .join("UiStructure.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        complete_task(&mut controller, initial);
        open_ui_for_test(&mut controller, asset);
        assert_eq!(
            controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
            &expected
        );
    }

    #[test]
    fn ui_author_structure_rejects_invalid_targets_stale_readonly_and_busy_atomically() {
        let (temporary, mut controller) = controller_fixture("UiStructureRejected");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        let other = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        open_ui_for_test(&mut controller, other);
        let foreign = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        open_ui_for_test(&mut controller, asset);
        let initial = controller.ui_create_widget("VBox", None);
        drain_scene_tasks(&mut controller, initial);
        let doc = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .clone();
        let root = doc.root;
        let group = doc.nodes[&root].children[0].child;
        let initial = controller.ui_create_widget("VBox", Some(group));
        drain_scene_tasks(&mut controller, initial);
        let doc = controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .clone();
        let descendant = doc.nodes[&group].children[0].child;
        for operation in 0..6 {
            let revision = scene_revision(&controller);
            let initial = match operation {
                0 => controller.ui_clone_node(root),
                1 => controller.ui_reorder_node(root, 0),
                2 => controller.ui_reparent_node(group, foreign, 0, true),
                3 => controller.ui_reparent_node(group, group, 0, true),
                4 => controller.ui_reparent_node(root, group, 0, true),
                _ => controller.ui_reparent_node(group, descendant, 0, true),
            };
            assert!(
                drain_scene_tasks(&mut controller, initial)
                    .iter()
                    .any(|o| o.error_code.is_some())
            );
            let initial = controller.ui_refresh();
            drain_scene_tasks(&mut controller, initial);
            assert_eq!(scene_revision(&controller), revision);
            assert_eq!(
                controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
                &doc
            );
        }
        let initial = controller.ui_save();
        drain_scene_tasks(&mut controller, initial);
        let mut reader = ProjectController::new();
        let initial = reader
            .apply_startup(DesktopProjectStartup::parse(
                Some(
                    temporary
                        .path()
                        .join("UiStructureRejected.cell")
                        .as_os_str(),
                ),
                Some(std::ffi::OsStr::new("read-only")),
            ))
            .unwrap();
        complete_task(&mut reader, initial);
        open_ui_for_test(&mut reader, asset);
        for initial in [
            reader.ui_clone_node(group),
            reader.ui_reorder_node(group, 0),
            reader.ui_reparent_node(group, root, 0, true),
        ] {
            assert_eq!(
                initial.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::ReadOnly
                ))
            );
        }
        let gate = gate_next_project_worker(&mut controller);
        assert!(controller.ui_clone_node(group).error_code.is_none());
        for initial in [
            controller.ui_clone_node(group),
            controller.ui_reorder_node(group, 0),
            controller.ui_reparent_node(group, root, 0, true),
        ] {
            assert_eq!(
                initial.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy
                ))
            );
        }
        gate.wait();
        drain_scene_tasks(&mut controller, outcome("wait"));
        // A cached document cannot initiate a command after an external project revision changes.
        let stale = controller.ui_snapshot().unwrap().clone();
        let initial = controller.ui_create_widget("Label", None);
        drain_scene_tasks(&mut controller, initial);
        controller.ui_author.set_test_snapshot(stale);
        for initial in [
            controller.ui_clone_node(group),
            controller.ui_reorder_node(group, 0),
            controller.ui_reparent_node(group, root, 0, true),
        ] {
            assert_eq!(
                initial.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RevisionConflict
                ))
            );
        }
    }
    #[test]
    fn ui_author_clone_allocates_grid_cells_and_dock_regions_atomically() {
        use ui_editor::layout_document::StoredSlot;
        let (_temporary, mut controller) = controller_fixture("UiCloneSlots");
        let asset = create_asset_for_test(&mut controller, None, ProjectAssetTemplate::Ui)
            .parse()
            .unwrap();
        open_ui_for_test(&mut controller, asset);
        for tag in ["GridPanel", "UniformGridPanel", "DockPanel"] {
            let initial = controller.ui_create_widget(tag, None);
            assert!(
                drain_scene_tasks(&mut controller, initial)
                    .iter()
                    .all(|o| o.error_code.is_none())
            );
            let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
            let parent = doc.nodes[&doc.root].children.last().unwrap().child;
            let initial = controller.ui_create_widget("Label", Some(parent));
            drain_scene_tasks(&mut controller, initial);
            let source = controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap()
                .nodes[&parent]
                .children[0]
                .child;
            let count = if tag == "DockPanel" { 4 } else { 1 };
            for _ in 0..count {
                let initial = controller.ui_clone_node(source);
                assert!(
                    drain_scene_tasks(&mut controller, initial)
                        .iter()
                        .all(|o| o.error_code.is_none())
                );
                let doc = controller.ui_snapshot().unwrap().document.as_ref().unwrap();
                let copy = doc.nodes[&parent].children[1].child;
                match (doc.layout(source).unwrap(), doc.layout(copy).unwrap()) {
                    (
                        StoredSlot::Grid {
                            row: a,
                            column: b,
                            item,
                            horizontal,
                            vertical,
                        },
                        StoredSlot::Grid {
                            row: c,
                            column: d,
                            item: item2,
                            horizontal: horizontal2,
                            vertical: vertical2,
                        },
                    ) => {
                        assert_ne!((a, b), (c, d));
                        assert_eq!(
                            (item, horizontal, vertical),
                            (item2, horizontal2, vertical2)
                        );
                    }
                    (
                        StoredSlot::Dock {
                            region,
                            item,
                            horizontal,
                            vertical,
                            ..
                        },
                        StoredSlot::Dock {
                            region: region2,
                            item: item2,
                            horizontal: horizontal2,
                            vertical: vertical2,
                            ..
                        },
                    ) => {
                        assert_ne!(region, region2);
                        assert_eq!(
                            (item, horizontal, vertical),
                            (item2, horizontal2, vertical2)
                        );
                    }
                    _ => panic!("unexpected clone placement"),
                }
            }
            if tag == "DockPanel" {
                let before = controller
                    .ui_snapshot()
                    .unwrap()
                    .document
                    .as_ref()
                    .unwrap()
                    .clone();
                let revision = scene_revision(&controller);
                let initial = controller.ui_clone_node(source);
                assert!(
                    drain_scene_tasks(&mut controller, initial)
                        .iter()
                        .any(|o| o.error_code.is_some())
                );
                let initial = controller.ui_refresh();
                drain_scene_tasks(&mut controller, initial);
                assert_eq!(scene_revision(&controller), revision);
                assert_eq!(
                    controller.ui_snapshot().unwrap().document.as_ref().unwrap(),
                    &before
                );
            }
        }
    }
}
