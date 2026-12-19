//! 项目控制器入口模块：聚合项目会话、文档作者态、资产浏览器与异步任务调度。

// 核心拆分模块：基础查询、场景编辑、场景会话、浏览器与资产、任务事件、异步轮询、通用辅助
mod browser_and_assets;
mod core_queries;
mod helpers;
mod scene_author;
mod scene_session;
mod task_events;
mod task_polling;

use helpers::*;
#[cfg(not(target_arch = "wasm32"))]
use task_polling::{preflight_project_open, project_open_finished};

mod automation_port;
mod browser_port;
pub(crate) mod document_project;
mod document_recovery;
mod entrypoints;
mod file_manager;
mod gltf_imports;
mod lifecycle_guard;
mod prefab_author;
mod recent_projects;
#[cfg(not(target_arch = "wasm32"))]
mod saved_open;
#[cfg(all(feature = "scene-demo", any(target_arch = "wasm32", test)))]
mod scene_demo_document;
#[cfg(all(feature = "audio-demo", not(target_arch = "wasm32")))]
pub(crate) use entrypoints::main_entrypoint_policy;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use saved_open::{SavedOpenDocument, SavedOpenPreview};
mod lifecycle;
#[cfg(feature = "memory-authoring-test")]
mod production_authoring;
mod project_save;
#[cfg(feature = "memory-authoring-test")]
pub use production_authoring::ProjectAuthoringMode;
mod function_packages;
pub(crate) mod project_settings;
mod read_tasks;
mod resource_packages;
mod run_release_export;
mod scene_edit_queue;
mod scene_loading;
mod scene_read_retry;
pub(crate) use scene_loading::step_scene_plan_while_busy;
pub(crate) use scene_read_retry::RetryingSceneReadPort;
mod scoped_invalidation;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "project_controller/session_retirement_tests.rs"]
mod session_retirement_tests;
#[cfg(feature = "memory-authoring-test")]
use crate::session_recovery_host::SessionRecoveryHost;
#[cfg(feature = "memory-authoring-test")]
use cell_id::IdGeneratorExt;
use read_tasks::ReadTaskControl;
mod asset_creation;
mod author_graph;
mod behavior_author;
mod blueprint_author;
mod blueprint_capabilities;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod blueprint_ui_capability_tests;
mod debug_breakpoints;
mod declarations;
pub(crate) use blueprint_author::{BehaviorSourceContext, BlueprintAuthorSnapshot};
use blueprint_author::{BlueprintControllerState, BlueprintTaskEvent};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use debug_breakpoints::BreakpointPersistencePhase;
pub(crate) use declarations::DeclarationLease;
mod ui_author;
pub use ui_author::UiAuthorSnapshot;
pub(crate) use ui_author::UiResourceAuthorContext;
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
    time::Duration,
};
use web_time::Instant;

use crate::command::ProjectSelection;
use crate::editor_registry::{EditorKind, EditorRegistry};
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use resource_browser::{
    BrowserProjection, ProjectBrowserViewState, decode_browser_state, encode_browser_state,
};

pub(crate) const WORKBENCH_LAYOUT_KEY: &str = "workbench-layout";

const SCENE_TOOL_STATE_KEY: &str = "cell-scene-viewport-tools";

const PROJECT_BROWSER_VIEW_STATE_KEY: &str = "cell-project-browser-view";
const PROJECT_BROWSER_SOURCE_ID: &str = "project";
const PROJECT_BROWSER_STATE_DEBOUNCE: Duration = Duration::from_millis(150);
mod asset_thumbnails;
mod audio;
mod effect_author;
mod effects;
mod hdr_imports;
mod images;
mod material_author;
mod material_author_preview;
mod material_draft_preview;
mod material_previews;
mod model_previews;
#[cfg(feature = "pathtrace")]
mod model_trace_preview;
mod render_recipe_author;
mod render_recipe_preview;
#[cfg(feature = "pathtrace")]
mod trace_recipe_preview;
pub use crate::image_decode::{ImagePreview, ImageRaster};
pub use asset_preview::material_data::MaterialPreviewData;
pub use asset_preview::model_data::{
    GaussianPreviewResource, ModelPreviewAnimation, ModelPreviewData,
};
use asset_thumbnails::AssetThumbnailState;
use images::ImageControllerState;
use material_previews::MaterialPreviewState;
use model_previews::ModelPreviewState;

#[cfg(not(target_arch = "wasm32"))]
type ProjectPresentationSource = std::sync::Weak<dyn ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type ProjectPresentationSource = std::rc::Weak<dyn ProjectSessionPort>;

struct ProjectAccessPresentation {
    source: ProjectPresentationSource,
    binding_generation: u64,
    writable: bool,
}

pub struct ProjectController {
    package_export: Option<resource_packages::PackageExport>,
    package_import_cleanup: Option<resource_packages::PackageImportCleanup>,
    import_unknown: Option<resource_packages::UnknownImport>,
    runtime_export: Option<run_release_export::RuntimeExport>,
    resource_cache: Arc<editor_resources::resource_cache::ResourceCache>,
    model: ProjectExplorerModel,
    session: Option<ProjectSessionHandle>,
    access_presentation: std::cell::RefCell<Option<ProjectAccessPresentation>>,
    session_binding_generation: u64,
    #[cfg(not(target_arch = "wasm32"))]
    saved_preview: Option<SavedOpenPreview>,
    #[cfg(not(target_arch = "wasm32"))]
    open_preview_generation: u64,
    #[cfg(not(target_arch = "wasm32"))]
    document_open_frame: Option<saved_open::DocumentOpenFrame>,
    document_directory: document_project::DocumentDirectory,
    document_recovery: document_recovery::DocumentRecovery,
    pending_document_history: Option<document_project::PendingDocumentHistory>,
    /// Disposable directory invalidation projection, derived from an already
    /// read Explorer snapshot. It never authorizes or resolves an implementation.
    function_package_stamp: Vec<(AssetId, String)>,
    #[cfg(feature = "memory-authoring-test")]
    authoring_activation_retry: production_authoring::AuthoringActivationRetry,
    external_command_pending: bool,
    recovery_pending: bool,
    author_interaction_active: bool,
    lifecycle: lifecycle::LifecycleControllerState,
    provider: Option<ProjectStoreProviderHandle>,
    recent_projects: recent_projects::RecentProjects,
    tasks: ProjectTaskHost<ProjectTaskEvent>,
    #[cfg(feature = "memory-authoring-test")]
    session_saves: ProjectTaskHost<ProjectTaskEvent>,
    #[cfg(feature = "memory-authoring-test")]
    session_recovery: SessionRecoveryHost,
    images: ImageControllerState,
    asset_thumbnails: AssetThumbnailState,
    material_previews: MaterialPreviewState,
    author_material_previews: material_author_preview::MaterialAuthorPreviewState,
    material_draft_previews: material_draft_preview::MaterialDraftPreviewState,
    material_author: material_author::MaterialAuthorState,
    render_recipe_author: render_recipe_author::RecipeAuthorState,
    effect_author: effect_author::EffectAuthorState,
    recipe_previews: render_recipe_preview::RecipePreviewState,
    #[cfg(feature = "pathtrace")]
    recipe_traces: trace_recipe_preview::TraceRecipeState,
    #[cfg(feature = "pathtrace")]
    model_traces: model_trace_preview::ModelTraceState,
    hdr_imports: hdr_imports::HdrImportState,
    model_previews: ModelPreviewState,
    browser_state_writer: ProjectUserStateWriter,
    pending_layout_write: Option<u64>,
    layout_write_completion: Option<(u64, bool)>,
    debug_breakpoints: debug_breakpoints::BreakpointControllerState,
    browser_state_warnings: VecDeque<ProjectControllerOutcome>,
    browser_state_poll_pending: bool,
    restored_browser_state: Option<ProjectBrowserViewState>,
    restored_scene_tool_state: Option<FloatingToolPanelState>,
    browser_projection: BrowserProjection,
    #[cfg(target_arch = "wasm32")]
    web: WebProjectRuntime,
    editor_registry: EditorRegistry,
    active_editor: EditorKind,
    active_document: Option<(AssetId, EditorKind)>,
    /// A Workbench utility owns focus without closing any retained author document.
    author_surface_suspended: bool,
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
    blueprint_capabilities: blueprint_capabilities::BlueprintCapabilityState,
    asset_creation: asset_creation::AssetCreationState,
}

/// Transient editor selection and immutable display input. The project port owns all author data.
#[derive(Default)]
struct SceneControllerState {
    #[cfg(feature = "memory-authoring-test")]
    authoring_binding: Option<ProjectSessionHandle>,
    #[cfg(feature = "memory-authoring-test")]
    authoring_mode: ProjectAuthoringMode,
    #[cfg(feature = "memory-authoring-test")]
    authoring_error: Option<ProjectSessionPortError>,
    #[cfg(feature = "memory-authoring-test")]
    publication_edges: VecDeque<(
        cell_project::ProjectRevision,
        cell_project::ProjectRevision,
        cell_project::ProjectEditSessionId,
    )>,
    #[cfg(feature = "memory-authoring-test")]
    session_edits: bool,
    #[cfg(feature = "memory-authoring-test")]
    session_cursor: Option<cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    session_author_cursors: BTreeMap<AssetId, cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    deferred_snapshot: Option<production_authoring::DeferredSceneSnapshot>,
    #[cfg(feature = "memory-authoring-test")]
    snapshot_validation_retries: u8,
    display_demand: Option<cell_3d::display::ResourceDemand>,
    asset: Option<AssetId>,
    browser_selection: Option<AssetId>,
    selection: scene_editor_frontend::selection::SceneSelection,
    selected_prefab: Option<AssetId>,
    snapshot: Option<Arc<SceneResourceSnapshot>>,
    /// One strong snapshot per open Scene document. These Arcs are the CPU-side
    /// resource reference counts; tab activation never changes them and close removes one.
    cached_snapshots: BTreeMap<AssetId, Arc<SceneResourceSnapshot>>,
    cached_load_plans: BTreeMap<AssetId, scene_editor::SceneLoadPlan>,
    error: Option<String>,
    generation: Arc<AtomicU64>,
    refresh_requested: bool,
    pending: Option<SceneRequestKey>,
    pending_read: Option<(SceneRequestKey, ReadTaskControl)>,
    load_plan: Option<scene_editor::SceneLoadPlan>,
    frozen_load_input: Option<(SceneRequestKey, Arc<crate::run_input::FrozenRunInput>)>,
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectAssetTemplate {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    RenderRecipe,
    ParticleSystem,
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
    external_result_owner: bool,
    clear_clipboard_generation: Option<u64>,
    preserve_ui_snapshot: bool,
}

impl CommandCompletionEffects {
    const fn finish_rename() -> Self {
        Self {
            finish_rename: true,
            external_result_owner: false,
            clear_clipboard_generation: None,
            preserve_ui_snapshot: false,
        }
    }

    const fn clear_clipboard(generation: u64) -> Self {
        Self {
            finish_rename: false,
            external_result_owner: false,
            clear_clipboard_generation: Some(generation),
            preserve_ui_snapshot: false,
        }
    }

    const fn preserve_ui_snapshot() -> Self {
        Self {
            finish_rename: false,
            external_result_owner: false,
            clear_clipboard_generation: None,
            preserve_ui_snapshot: true,
        }
    }
}

/// Disposable pixel/read progress; it carries no author or Catalog change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreviewPixelsChange {
    Images,
    Thumbnails,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectControllerOutcome {
    /// 本次编辑操作的即时警告，使用工作台 Message，不改变命令回执语义。
    pub(crate) editor_warning: bool,
    /// P0 observer identity only; never participates in author state or input policy.
    pub(crate) authoring_trace: Option<crate::authoring_diagnostics::Trace>,
    pub status: String,
    pub(crate) project_open: Option<ProjectOpenFeedback>,
    pub(crate) project_save_completed: bool,
    /// Resource-only progress does not invalidate the editor input or toolbar.
    pub scene_residency_only: bool,
    /// 只读能力缓存刷新，不覆盖操作结果文案或触发作者文档重读。
    pub blueprint_capabilities_changed: bool,
    pub asset_creation_capabilities_changed: bool,
    /// 仅真实蓝图编辑拒绝的原始展示来源；不参与授权或作者状态。
    pub blueprint_failure: Option<BlueprintFailurePresentation>,
    pub preview_pixels: Option<PreviewPixelsChange>,
    /// The asynchronous 3D import reached a terminal ProjectSession result.
    pub scene_import_completed: bool,
    pub model_changed: bool,
    pub finish_rename: bool,
    pub project_list_changed: bool,
    pub restore_browser_state: bool,
    pub error_code: Option<ProjectControllerErrorCode>,
    /// Terminal author-edit rejection/no-op; unrelated status warnings leave previews alone.
    pub discard_submitted_edit: bool,
    /// Current UI command finished without an accepted change to the displayed layout.
    pub(crate) ui_projection_rejected: Option<(ProjectId, AssetId)>,
    /// Command acknowledgement, independent of presentation/read success.
    pub blueprint_submission: Option<Box<BlueprintSubmissionReceipt>>,
    /// Exact result-read completion; only merges progress into its original accepted ACK.
    /// This is presentation causality, not author state or a second result queue.
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) blueprint_receipt_progress: Option<(
        cell_project::ProjectCommandId,
        cell_project::ProjectEditCursor,
    )>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProjectOpenFeedback {
    NeedsSave(ProjectSelection),
    WaitingForRecovery(ProjectSelection),
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintFailurePresentation {
    pub context: crate::blueprint_actions::BlueprintEditContext,
    pub binding_generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlueprintSubmissionReceipt {
    pub request: cell_semantics::SemanticRequestId,
    pub binding_generation: u64,
    pub view_generation: u64,
    pub result: BlueprintSubmissionResult,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlueprintSubmissionResult {
    Accepted {
        before: crate::blueprint_actions::BlueprintEditContext,
        cursor: Option<cell_project::ProjectEditCursor>,
    },
    /// A confirmed document command validated the existing value without an author edit.
    Unchanged {
        before: crate::blueprint_actions::BlueprintEditContext,
    },
    Rejected,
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

#[cfg(target_arch = "wasm32")]
enum WebDocumentSelection {
    Create(ProjectCreateRequest),
    Import(cell_project::ProjectImportRequest),
    Open(ProjectId),
}

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
enum ProjectTaskEvent {
    ProjectOpenNeedsSave(ProjectSelection),
    InteractiveProjectOpenFinished(Box<ProjectTaskEvent>),
    ProjectSaveCompleted(Box<ProjectTaskEvent>),
    DocumentProjectSaved {
        source: ProjectSessionHandle,
        ticket: cell_project::ProjectDocumentCommandTicket,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
    Observed {
        trace: crate::authoring_diagnostics::Trace,
        busy: cell_project::diagnostics::ProjectPerformanceSpan,
        event: Box<ProjectTaskEvent>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    FileManagerRevealed {
        host_generation: u64,
        result: Result<String, String>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionStructureNoop {
        key: SceneRequestKey,
        label: String,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionHistoryCompleted {
        project: ProjectId,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
        blueprint:
            Option<Result<blueprint_author::SessionBlueprintDelivery, ProjectSessionPortError>>,
        scene_selection: Option<SceneRequestKey>,
        effects: CommandCompletionEffects,
    },
    #[cfg(feature = "memory-authoring-test")]
    SessionAutosaved {
        project: ProjectId,
        session: ProjectSessionHandle,
        cursor: cell_project::ProjectEditCursor,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    },
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    LifecycleCompleted {
        sequence: u64,
        event: Box<ProjectTaskEvent>,
        core_receipt: Option<lifecycle::LifecycleCoreReceipt>,
        host_outcome: Option<crate::automation::lifecycle_protocol::HostLifecycleOutcome>,
        original_intent: crate::automation::ProjectIntent,
        original_request: Option<cell_project::ProjectLifecycleRequest>,
    },
    PackageExported {
        project: ProjectId,
        session: ProjectSessionHandle,
        generation: u64,
        result: Result<
            crate::resource_exchange_service::ResourceExchangeCandidate,
            ProjectSessionPortError,
        >,
    },
    #[cfg(not(target_arch = "wasm32"))]
    PackageExportStaged {
        candidate: Arc<crate::resource_exchange_service::ResourceExchangeCandidate>,
        result: Result<
            crate::resource_exchange_delivery::StagedFile,
            crate::resource_exchange_delivery::DeliveryError,
        >,
    },
    SavedRunExported {
        project: ProjectId,
        session: cell_project::ProjectSessionHandle,
        generation: u64,
        result: Result<cell_publish::build::RuntimePublication, String>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    RuntimeExportStaged {
        publication: Arc<cell_publish::build::RuntimePublication>,
        result: Result<
            crate::publication_delivery::StagedFile,
            crate::publication_delivery::DeliveryError,
        >,
    },
    ImportUnknownRequired {
        unknown: resource_packages::UnknownImport,
        error: ProjectSessionPortError,
    },
    #[cfg(feature = "memory-authoring-test")]
    ImportUnknownObserved {
        session: ProjectSessionHandle,
        command: cell_project::ProjectCommandId,
        result: Result<Option<cell_project::ProjectSessionEditResult>, ProjectSessionPortError>,
    },
    PackageImportCleanupRequired {
        session: ProjectSessionHandle,
        cleanup: Arc<resource_packages::OriginalImportCleanup>,
        context: OperationContext,
        error: ProjectSessionPortError,
    },
    PackageImportCleanupCompleted {
        session: ProjectSessionHandle,
        cleanup: Arc<resource_packages::OriginalImportCleanup>,
        result: Result<(), ProjectSessionPortError>,
    },
    PackageImportCompleted {
        project: ProjectId,
        session: ProjectSessionHandle,
        generation: u64,
        label: String,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
    Blueprint(BlueprintTaskEvent),
    Ui(UiTaskEvent),
    #[cfg(all(feature = "scene-demo", not(target_arch = "wasm32")))]
    SceneDemoReady {
        demo: crate::scene_demo::DemoScene,
        projects: Vec<ProjectStoreRecord>,
    },
    ProviderReady {
        provider: ProjectStoreProviderHandle,
        projects: Vec<ProjectStoreRecord>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    SavedPreviewAvailable {
        preview: Box<SavedOpenPreview>,
        open: saved_open::NativeOpen,
    },
    #[cfg(not(target_arch = "wasm32"))]
    NativeOpenFinished {
        event: Box<ProjectTaskEvent>,
        main: Option<AssetId>,
    },
    DocumentProjectMounted {
        event: Box<ProjectTaskEvent>,
        directory: document_project::DirectoryCache,
        main: Option<AssetId>,
        preloaded_ui: Option<(
            cell_project::ProjectDocumentBaseline,
            Box<ui_editor::layout_document::LayoutDocument>,
        )>,
    },
    DocumentAssetOpened {
        source: ProjectSessionHandle,
        access: ProjectBrowserEntryRef,
        pinned: bool,
        result: Result<(), ProjectSessionPortError>,
    },
    #[cfg(not(target_arch = "wasm32"))]
    CleanDocumentOpened {
        event: Box<ProjectTaskEvent>,
        baseline: cell_project::ProjectDocumentBaseline,
        layout: Box<ui_editor::layout_document::LayoutDocument>,
        presentation: saved_open::DocumentOpenFrame,
    },
    ProjectOpened {
        session: ProjectSessionHandle,
        projects: Vec<ProjectStoreRecord>,
        label: String,
        browser_state: Option<ProjectBrowserViewState>,
        scene_tool_state: Option<FloatingToolPanelState>,
        scene_tool_warning: Option<String>,
    },
    HdrImportCompleted(Box<hdr_imports::HdrTaskReply>),
    HdrImportVerified(Box<hdr_imports::HdrVerificationReply>),
    RecipeOutcomeVerified {
        history_reset: bool,
        owner: Arc<render_recipe_author::UnknownRecipeWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
    },
    RecipeAuthorRead {
        key: render_recipe_author::RecipeReadKey,
        result: Result<render_recipe_author::RecipeAuthorProjection, ProjectSessionPortError>,
    },
    RecipeAuthorApplied {
        version: asset_preview::render_recipe_inspector::RecipeAuthorVersion,
        lease: asset_preview::render_recipe_inspector::RecipeViewLease,
        session: ProjectSessionHandle,
        result: render_recipe_author::RecipeWriteResult,
    },
    EffectOutcomeVerified {
        owner: Arc<effect_author::UnknownEffectWrite>,
        result: Result<cell_project::ProjectDocumentCommandOutcome, ProjectSessionPortError>,
    },
    EffectAuthorRead {
        key: effect_author::EffectReadKey,
        result: Result<effect_author::EffectAuthorProjection, ProjectSessionPortError>,
    },
    EffectAuthorApplied {
        version: asset_preview::effect_author_inspector::EffectAuthorVersion,
        lease: asset_preview::effect_author_inspector::EffectViewLease,
        session: ProjectSessionHandle,
        result: effect_author::EffectWriteResult,
    },
    MaterialOutcomeVerified {
        owner: Arc<material_author::UnknownMaterialWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
        history_reset: bool,
    },
    MaterialAuthorRead {
        key: material_author::MaterialReadKey,
        result: Result<material_author::MaterialProjection, ProjectSessionPortError>,
    },
    MaterialAuthorApplied {
        request: Box<material_author::MaterialWriteRequest>,
        session: ProjectSessionHandle,
        result: material_author::MaterialWriteResult,
    },
    CommandCompleted {
        result: cell_project::ProjectCommandResult,
        label: String,
        effects: CommandCompletionEffects,
    },
    #[cfg(feature = "memory-authoring-test")]
    ProjectSessionSaved {
        project: ProjectId,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    },
    ExternalReloaded {
        changed_paths: usize,
    },
    SceneLoadAdvanced {
        key: SceneRequestKey,
        frozen_input: Option<Arc<crate::run_input::FrozenRunInput>>,
        result: Box<
            Result<
                (scene_editor::SceneLoadPlan, scene_editor::SceneLoadProgress),
                ProjectSessionPortError,
            >,
        >,
    },
    SceneSnapshotLoaded {
        key: SceneRequestKey,
        result: Result<Arc<SceneResourceSnapshot>, ProjectSessionPortError>,
    },
    SceneImportCompleted {
        project: ProjectId,
        session: ProjectSessionHandle,
        generation: u64,
        result: Result<scene_editor::ImportedScenePrefab, scene_editor::GltfImportError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionImportCompleted {
        project: ProjectId,
        session: ProjectSessionHandle,
        result: Result<
            (AssetId, cell_project::ProjectSessionEditResult),
            scene_editor::GltfImportError,
        >,
    },
    SceneEditCompleted {
        key: SceneRequestKey,
        label: String,
        select_created: bool,
        result: Result<Option<cell_project::ProjectCommandResult>, ProjectSessionPortError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionEditCompleted {
        key: SceneRequestKey,
        session: ProjectSessionHandle,
        label: String,
        result: Result<Option<cell_project::ProjectSessionEditResult>, ProjectSessionPortError>,
        delivery: Option<Result<Arc<SceneResourceSnapshot>, ProjectSessionPortError>>,
    },
    #[cfg(feature = "memory-authoring-test")]
    SceneSessionSaved {
        key: SceneRequestKey,
        session: ProjectSessionHandle,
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

impl ProjectTaskEvent {
    fn observed(
        self,
        trace: Option<crate::authoring_diagnostics::Trace>,
        busy: Option<cell_project::diagnostics::ProjectPerformanceSpan>,
    ) -> Self {
        match (trace, busy) {
            (Some(trace), Some(busy)) => Self::Observed {
                trace,
                busy,
                event: Box::new(self),
            },
            _ => self,
        }
    }
}

impl Default for ProjectController {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "project_controller/tests/mod.rs"]
pub(crate) mod tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "project_controller/blueprint_node_v1_tests.rs"]
mod blueprint_node_v1_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod blueprint_property_v4_tests;
#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "project_controller/blueprint_wire_v2_tests.rs"]
mod blueprint_wire_v2_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "project_controller/author_surface_tests.rs"]
mod author_surface_tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
mod cli_author_admission_tests {
    use super::*;

    #[test]
    fn automation_classification_ignores_only_its_own_pending_flag() {
        let mut controller = ProjectController::new();
        assert!(!controller.has_pending_author_operation_without_external());
        controller.external_command_pending = true;
        assert!(controller.has_pending_author_operation());
        assert!(!controller.has_pending_author_operation_without_external());
        assert!(controller.external_command_pending);
        controller.recovery_pending = true;
        assert!(controller.has_pending_author_operation_without_external());
        controller.recovery_pending = false;
        controller.scene.authoring_error = Some(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            "author admission test",
            "original recovery authority still owns its gate",
        ));
        assert!(controller.has_pending_author_operation_without_external());
        assert!(controller.external_command_pending);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "project_controller/authoring_observation_tests.rs"]
mod authoring_observation_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod resource_creation_qa_tests;
