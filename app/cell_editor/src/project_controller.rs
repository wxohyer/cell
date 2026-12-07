mod automation_port;
mod browser_port;
pub(crate) mod document_project;
mod document_recovery;
mod entrypoints;
mod file_manager;
#[cfg(not(target_arch = "wasm32"))]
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
#[cfg(all(test, not(target_arch = "wasm32")))]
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

impl ProjectController {
    /// Current editable Scene source for the formal frozen ApplicationRun preparation.
    /// This only reads the authoritative projection; it owns no second runtime read scheduler.
    pub(crate) fn scene_execution_source(&self) -> Result<Arc<SceneResourceSnapshot>, String> {
        self.current_scene_snapshot()
            .map_err(|error| error.status)?;
        if self.has_pending_author_operation() {
            return Err("请等待已提交的场景操作完成".into());
        }
        self.scene
            .snapshot
            .clone()
            .ok_or_else(|| "场景尚未就绪".into())
    }
    pub(crate) fn application_resource_cache(
        &self,
    ) -> Arc<editor_resources::resource_cache::ResourceCache> {
        self.resource_cache.clone()
    }

    pub fn new() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let provider: ProjectStoreProviderHandle = Arc::new(DesktopProjectStoreProvider::new());
            crate::session_api::configure_product_provider(provider.as_ref())
                .expect("fresh native provider accepts the formal product domain assembly");
            let mut controller = Self {
                package_export: None,
                package_import_cleanup: None,
                import_unknown: None,
                runtime_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                access_presentation: Default::default(),
                session_binding_generation: 0,
                saved_preview: None,
                open_preview_generation: 0,
                document_open_frame: None,
                document_directory: Default::default(),
                pending_document_history: None,
                document_recovery: Default::default(),
                function_package_stamp: Vec::new(),
                #[cfg(feature = "memory-authoring-test")]
                authoring_activation_retry: Default::default(),
                external_command_pending: false,
                recovery_pending: false,
                author_interaction_active: false,
                lifecycle: Default::default(),
                provider: Some(provider),
                recent_projects: Default::default(),
                tasks: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_saves: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_recovery: SessionRecoveryHost::default(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                author_material_previews: Default::default(),
                material_draft_previews: Default::default(),
                material_author: Default::default(),
                render_recipe_author: Default::default(),
                effect_author: Default::default(),
                recipe_previews: Default::default(),
                #[cfg(feature = "pathtrace")]
                recipe_traces: Default::default(),
                #[cfg(feature = "pathtrace")]
                model_traces: Default::default(),
                hdr_imports: Default::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                debug_breakpoints: Default::default(),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                author_surface_suspended: false,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
                blueprint_capabilities: Default::default(),
                asset_creation: Default::default(),
            };
            controller.refresh_recent_projects(None);
            let _ = controller.apply_startup(DesktopProjectStartup::from_environment());
            controller
        }
        #[cfg(target_arch = "wasm32")]
        {
            let mut controller = Self {
                package_export: None,
                package_import_cleanup: None,
                import_unknown: None,
                runtime_export: None,
                resource_cache: Arc::new(editor_resources::resource_cache::ResourceCache::new(
                    editor_resources::resource_cache::ResourceCacheLimits {
                        max_total_bytes: 1536 * 1024 * 1024,
                        ..Default::default()
                    },
                )),
                model: ProjectExplorerModel::default(),
                session: None,
                access_presentation: Default::default(),
                session_binding_generation: 0,
                document_directory: Default::default(),
                pending_document_history: None,
                document_recovery: Default::default(),
                function_package_stamp: Vec::new(),
                #[cfg(feature = "memory-authoring-test")]
                authoring_activation_retry: Default::default(),
                external_command_pending: false,
                recovery_pending: false,
                author_interaction_active: false,
                lifecycle: Default::default(),
                provider: None,
                recent_projects: Default::default(),
                tasks: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_saves: ProjectTaskHost::new(),
                #[cfg(feature = "memory-authoring-test")]
                session_recovery: SessionRecoveryHost::default(),
                images: ImageControllerState::default(),
                asset_thumbnails: AssetThumbnailState::default(),
                material_previews: MaterialPreviewState::default(),
                author_material_previews: Default::default(),
                material_draft_previews: Default::default(),
                material_author: Default::default(),
                render_recipe_author: Default::default(),
                effect_author: Default::default(),
                recipe_previews: Default::default(),
                #[cfg(feature = "pathtrace")]
                recipe_traces: Default::default(),
                #[cfg(feature = "pathtrace")]
                model_traces: Default::default(),
                hdr_imports: Default::default(),
                model_previews: ModelPreviewState::default(),
                browser_state_writer: ProjectUserStateWriter::new(PROJECT_BROWSER_STATE_DEBOUNCE),
                debug_breakpoints: Default::default(),
                browser_state_warnings: VecDeque::new(),
                browser_state_poll_pending: false,
                restored_browser_state: None,
                restored_scene_tool_state: None,
                browser_projection: BrowserProjection::Full,
                web: WebProjectRuntime::new(),
                editor_registry: EditorRegistry::new(),
                active_editor: EditorKind::Scene,
                active_document: None,
                author_surface_suspended: false,
                document_metadata: Vec::new(),
                document_revision: None,
                clipboard: None,
                clipboard_generation: 0,
                verified_author_revisions: VecDeque::new(),
                scene: SceneControllerState::default(),
                scene_import_cancel: None,
                ui_author: UiControllerState::default(),
                blueprint_author: BlueprintControllerState::default(),
                blueprint_capabilities: Default::default(),
                asset_creation: Default::default(),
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
        !self.has_pending_operation() && self.project_write_access_for_presentation()
    }

    /// Presentation only while our resource reader owns the Session gate.
    /// Confirmed commands still recheck live access and Project authorization.
    pub(crate) fn project_write_access_for_presentation(&self) -> bool {
        if self.background_read_in_flight() {
            return self.session.as_ref().is_some_and(|current| {
                self.access_presentation
                    .borrow()
                    .as_ref()
                    .is_some_and(|cached| {
                        cached.binding_generation == self.session_binding_generation
                            && cached.source.upgrade().is_some_and(|source| {
                                ProjectSessionHandle::ptr_eq(&source, current)
                            })
                            && cached.writable
                    })
            });
        }
        self.has_project_write_access()
    }

    /// Access mode is independent of the temporary command-busy input gate.
    pub fn has_project_write_access(&self) -> bool {
        let Some(session) = self.session.as_ref() else {
            self.access_presentation.borrow_mut().take();
            return false;
        };
        match session.access_mode() {
            Ok(mode) => {
                let writable = mode == ProjectAccessMode::Writable;
                *self.access_presentation.borrow_mut() = Some(ProjectAccessPresentation {
                    source: ProjectSessionHandle::downgrade(session),
                    binding_generation: self.session_binding_generation,
                    writable,
                });
                writable
            }
            Err(error) => {
                if error.code() != ProjectSessionErrorCode::Busy {
                    self.access_presentation.borrow_mut().take();
                }
                false
            }
        }
    }

    pub fn can_select_project(&self) -> bool {
        !self.tasks.is_pending() && !self.external_command_pending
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

    /// Composition-root resolver lease, bound to the exact open session. Runtime
    /// hosts only receive the frozen result and never this mutation-capable port.
    pub(crate) fn application_run_source(
        &self,
    ) -> Result<(ProjectSessionHandle, cell_project::ProjectRevision, u64), String> {
        self.application_run_install_source()
            .map_err(|error| error.to_string())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn recovery_ui_source(
        &self,
    ) -> Option<(ProjectId, ProjectSessionHandle, bool, u64)> {
        let session = self.session.clone()?;
        let readonly = session.access_mode().ok() != Some(ProjectAccessMode::Writable);
        Some((
            session.manifest().project_id,
            session,
            readonly,
            self.session_binding_generation,
        ))
    }
    pub(crate) fn set_author_interaction_active(&mut self, active: bool) {
        self.author_interaction_active = active;
    }
    pub(crate) fn set_recovery_pending(&mut self, pending: bool) {
        self.recovery_pending = pending;
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn register_restored_session(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        report: &cell_project::session_recovery::RecoveryRestoreReport,
    ) -> Result<(), String> {
        let current = self
            .session
            .as_ref()
            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
        self.session_recovery.restored(project, session, report)?;
        if current {
            self.activate_production_authoring()
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(crate) fn install_recovered_projection(
        &mut self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        generation: u64,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != generation
            || self
                .session
                .as_ref()
                .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, session))
        {
            return outcome("原项目的未保存修改已恢复");
        }
        self.recovery_pending = false;
        self.retire_session_lifecycle_projections();
        self.refresh();
        ProjectControllerOutcome {
            status: "未保存修改已恢复；请检查并保存项目".into(),
            model_changed: true,
            ..Default::default()
        }
    }
    /// QA observation only: every original source worker/receipt is drained before capture export.
    #[cfg(feature = "read-scale-benchmark")]
    pub(crate) fn read_scale_capture_quiescent(&self) -> bool {
        !self.has_pending_operation()
            && !self.has_pending_author_operation()
            && !self.has_pending_publication()
            && !self.session_recovery.has_pending_io()
    }

    pub(crate) fn application_session_generation(&self) -> u64 {
        self.session_binding_generation
    }
    pub(crate) fn function_package_stamp(&self) -> &[(AssetId, String)] {
        &self.function_package_stamp
    }
    pub(crate) fn application_source_is_current(
        &self,
        source: &ProjectSessionHandle,
        generation: u64,
    ) -> bool {
        self.session_binding_generation == generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, source))
    }
    /// Clone the existing session only for a paced, readonly availability probe.
    /// Its future completion is never a freeze or execution authorization.
    pub(crate) fn application_authorization_retry_source(
        &self,
        project: ProjectId,
        generation: u64,
    ) -> Option<ProjectSessionHandle> {
        (self.session_binding_generation == generation
            && self.current_project_id() == Some(project))
        .then(|| self.session.clone())
        .flatten()
    }
    /// Typed install preflight over the already open unique session.
    pub(crate) fn application_run_install_source(
        &self,
    ) -> Result<(ProjectSessionHandle, cell_project::ProjectRevision, u64), ProjectSessionPortError>
    {
        if self.has_pending_author_operation() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Busy,
                "install run",
                "作者操作正在进行，请等待确切回执后运行",
            ));
        }
        let session = self.session.clone().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "install run",
                "请先打开项目",
            )
        })?;
        if Some(session.manifest().project_id) != self.current_project_id() {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "install run",
                "运行项目会话已变化",
            ));
        }
        let revision = session.current_project_revision()?;
        Ok((session, revision, self.session_binding_generation))
    }
    fn session_save_pending(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.session_saves.is_pending()
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            false
        }
    }
    /// Publication is independent of author admission. Awaiters must drain this
    /// lane, but subsequent scalar edits must not be blocked by it.
    pub(crate) fn has_pending_publication(&self) -> bool {
        self.session_save_pending()
    }
    #[cfg(all(feature = "memory-authoring-test", not(target_arch = "wasm32")))]
    fn dispatch_session_save<Factory, F>(
        &mut self,
        factory: Factory,
        status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + Send + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        match self.session_saves.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(status),
            Ok(ProjectTaskDispatch::Busy) => outcome("保存正在进行；后续修改仍可编辑"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }
    #[cfg(all(feature = "memory-authoring-test", target_arch = "wasm32"))]
    fn dispatch_session_save<Factory, F>(
        &mut self,
        factory: Factory,
        status: String,
    ) -> ProjectControllerOutcome
    where
        Factory: FnOnce() -> F + 'static,
        F: std::future::Future<Output = ProjectTaskEvent> + 'static,
    {
        match self.session_saves.dispatch(factory) {
            Ok(ProjectTaskDispatch::Pending) => outcome(status),
            Ok(ProjectTaskDispatch::Busy) => outcome("保存正在进行；后续修改仍可编辑"),
            Err(error) => self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string())),
        }
    }
    pub fn has_pending_operation(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.pending_document_history.is_some()
            || self.external_command_pending
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
            || self.local_pending_operation()
    }

    /// Only the explicitly tagged Scene residency read is disposable here. Every other root
    /// task (including unknown command results) still blocks a new execution baseline.
    pub fn has_pending_author_operation(&self) -> bool {
        self.external_command_pending || self.has_pending_author_operation_without_external()
    }

    /// Local author/recovery work excluding the automation engine's own
    /// outstanding receipt flag. Classification must not temporarily mutate the
    /// Controller to ignore that flag; every other author gate remains intact.
    pub fn has_pending_author_operation_without_external(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.pending_document_history.is_some()
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
            || self.author_read_requested()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
            || self.scene.queued_edit.is_some()
            || (self.tasks.is_pending() && !self.scene.pending_payload)
    }

    /// Runtime has its own task host, but shares the Session's exclusive resource-read gate.
    /// Let cancelled/previous editor readers drain before starting the next runtime batch.
    #[cfg(test)]
    pub fn set_scene_payload_loading_suspended(&mut self, suspended: bool) {
        self.scene.payload_loading_suspended = suspended;
    }

    pub fn needs_background_poll(&self) -> bool {
        if self.recent_projects.is_pending() {
            return true;
        }
        if self.document_recovery.needs_poll() || self.document_directory.needs_poll() {
            return true;
        }
        #[cfg(feature = "pathtrace")]
        if self.recipe_traces.is_pending() || self.model_traces.is_pending() {
            return true;
        }
        #[cfg(feature = "memory-authoring-test")]
        let recovery_pending = self.session_recovery.has_work();
        #[cfg(not(feature = "memory-authoring-test"))]
        let recovery_pending = false;
        #[cfg(feature = "memory-authoring-test")]
        let activation_retry =
            self.authoring_activation_retry_pending() || self.scene.deferred_snapshot.is_some();
        #[cfg(not(feature = "memory-authoring-test"))]
        let activation_retry = false;
        self.tasks.is_pending()
            || self
                .import_unknown
                .as_ref()
                .is_some_and(|unknown| unknown.has_work())
            || self.runtime_export_work_pending()
            || self.package_export.is_some()
            || self
                .package_import_cleanup
                .as_ref()
                .is_some_and(|cleanup| cleanup.has_work())
            || activation_retry
            || self.session_save_pending()
            || self.material_author_read_requested()
            || self.render_recipe_author_read_requested()
            || self.effect_author_read_requested()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
            || recovery_pending
            || self.scene.queued_edit.is_some()
            || self.images.is_pending()
            || self.asset_thumbnails.needs_background_poll()
            || self.author_material_previews.needs_background_poll()
            || self.material_draft_previews.is_pending()
            || self.material_previews.is_pending()
            || self.model_previews.is_pending()
            || self.recipe_previews.is_pending()
            || self.scene.refresh_requested
            || (self.scene.load_plan.is_some() && !self.scene.payload_loading_suspended)
            || self.ui_refresh_needed()
            || self.blueprint_refresh_needed()
            || !self.browser_state_writer.is_idle()
            || self.breakpoint_background_pending()
            || self.blueprint_capabilities.needs_poll()
            || self.asset_creation.needs_poll()
            || !self.browser_state_warnings.is_empty()
            || self.browser_state_poll_pending
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_projects(&self) -> &[ProjectStoreRecord] {
        &self.web.projects
    }

    pub fn can_undo(&self) -> bool {
        if let Some(history) = self.active_document_history() {
            return history.can_undo;
        }
        self.model.can_undo
    }

    pub fn can_redo(&self) -> bool {
        if let Some(history) = self.active_document_history() {
            return history.can_redo;
        }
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
        if self.active_editor != editor || self.author_surface_suspended {
            self.author_surface_suspended = false;
            self.invalidate_blueprint_work();
            self.active_editor = editor;
            self.active_document = match editor {
                EditorKind::Scene | EditorKind::Prefab => self.scene.asset.and_then(|asset| {
                    self.document_metadata
                        .iter()
                        .any(|(id, _, kind)| *id == asset && *kind == editor)
                        .then_some((asset, editor))
                }),
                EditorKind::Ui => self.ui_author.asset.map(|asset| (asset, editor)),
                _ => None,
            };
            if matches!(editor, EditorKind::Scene | EditorKind::Prefab) {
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
        !self.author_surface_suspended
            && matches!(self.active_editor, EditorKind::Scene | EditorKind::Prefab)
    }

    pub fn active_scene_asset(&self) -> Option<AssetId> {
        if !self.scene_editor_active() {
            return None;
        }
        let (asset, kind) = self.active_document?;
        // 共用空间缓存不代表当前作者目标；切换编辑器种类后不能借用上一文档。
        (kind == self.active_editor
            && matches!(kind, EditorKind::Scene | EditorKind::Prefab)
            && self.scene.asset == Some(asset))
        .then_some(asset)
    }

    /// Use the already-authorized document catalog for imported material slot labels.
    pub(crate) fn preview_asset_name(&self, asset: AssetId) -> Option<&str> {
        self.document_metadata
            .iter()
            .find(|(id, _, _)| *id == asset)
            .map(|(_, title, _)| title.as_str())
    }

    /// Document tabs use their authorized source independently of Browser paging.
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

    /// Retire author input ownership while a non-asset Workbench page is active.
    /// Retain document snapshots, resource residency and dispatch guards: a confirmed
    /// write already preparing on a worker must still complete and deliver its receipt.
    pub(crate) fn suspend_author_surface(&mut self) {
        self.author_surface_suspended = true;
        self.active_document = None;
    }

    pub(crate) fn author_surface_suspended(&self) -> bool {
        self.author_surface_suspended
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
            && (self.scene.pending.is_some()
                || self.scene.refresh_requested
                || self.scene.load_plan.is_some()
                || self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                    snapshot.demand.covers(demand)
                        && (!demand.studio_ibl || snapshot.demand.studio_ibl)
                }))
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
        if self.scene.pending.is_none()
            && self.active_scene_asset().is_some()
            && self.scene.load_plan.is_none()
            && self.scene.snapshot.as_ref().is_some_and(|snapshot| {
                !snapshot.demand.covers(demand)
                    || (demand.studio_ibl && !snapshot.demand.studio_ibl)
            })
        {
            // Keep the retained author picture. The existing scoped read path
            // coalesces this cold demand and validates its source before install.
            self.scene.refresh_requested = true;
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

    #[cfg(test)]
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
                    asset_kind: AssetKind::Audio,
                },
            ) => {
                let source = cell_3d::audio::AudioSource {
                    clip: Some(cell_3d::asset::AssetRef {
                        asset: id,
                        revision: None,
                    }),
                    ..Default::default()
                };
                SceneEditRequest::CreateAudioSource {
                    parent: None,
                    name: name.clone(),
                    source,
                    transform: Default::default(),
                }
            }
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
                    "场景拖入只接受当前项目的单个 Prefab、特效、高斯模型或声音",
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

    #[cfg(test)]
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
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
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
        let generation = self.session_binding_generation;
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
        #[cfg(not(target_arch = "wasm32"))]
        if session.document_session().is_some() {
            return self.import_document_gltf(
                session,
                revision,
                generation,
                destination,
                crate::gltf_source::GltfSource {
                    bytes,
                    name: source_name,
                    dependencies,
                },
                context,
            );
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            let cursor = match session.edit_cursor() {
                Ok(cursor) => cursor,
                Err(error) => {
                    self.scene_import_cancel = None;
                    return scene_port_outcome(error);
                }
            };
            return self.dispatch_task(
                move || async move {
                    let prepared = match scene_editor::prepare_gltf_source_auto_into_retained(
                        session.as_ref(),
                        project,
                        revision,
                        &bytes,
                        &source_name,
                        &mut dependencies,
                        &mut cell_id::SystemIdGenerator,
                        context.clone(),
                        destination,
                        if cfg!(target_arch = "wasm32") {
                            scene_editor::GltfImportProfile::Standard
                        } else {
                            scene_editor::GltfImportProfile::Extended
                        },
                    )
                    .await
                    {
                        Ok(prepared) => prepared,
                        Err(failure) => {
                            return match failure.cleanup {
                                Some(cleanup) => ProjectTaskEvent::PackageImportCleanupRequired {
                                    session,
                                    cleanup: Arc::new(
                                        resource_packages::OriginalImportCleanup::Gltf(cleanup),
                                    ),
                                    context,
                                    error: ProjectSessionPortError::new(
                                        ProjectSessionErrorCode::StorageUnavailable,
                                        "prepare glTF import",
                                        failure.error.to_string(),
                                    ),
                                },
                                None => ProjectTaskEvent::SceneSessionImportCompleted {
                                    project,
                                    session,
                                    result: Err(failure.error),
                                },
                            };
                        }
                    };
                    let (plan, cleanup, prefab) = prepared.into_parts();
                    let cleanup = Arc::new(resource_packages::OriginalImportCleanup::Gltf(cleanup));
                    let ticket = match plan.outcome_ticket() {
                        Ok(ticket) => ticket,
                        Err(error) => {
                            return ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup,
                                context,
                                error,
                            };
                        }
                    };
                    let accepted = match session.accept_prepared_session_edit(plan, cursor).await {
                        Ok(accepted) => accepted,
                        Err(error) => {
                            return resource_packages::unknown_import_event(
                                session,
                                cleanup,
                                ticket,
                                Some(cursor),
                                "导入glTF",
                                Some(prefab),
                                error,
                            );
                        }
                    };
                    if accepted.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
                    {
                        let error = ProjectSessionPortError::new(
                            if accepted.status == cell_project::ProjectSessionEditStatus::Conflict {
                                ProjectSessionErrorCode::RevisionConflict
                            } else {
                                ProjectSessionErrorCode::InvalidRequest
                            },
                            "accept glTF import",
                            format!("import was not accepted: {:?}", accepted.status),
                        );
                        return match cleanup.cancel(session.as_ref(), context.clone()).await {
                            Ok(()) => ProjectTaskEvent::SceneSessionImportCompleted {
                                project,
                                session,
                                result: Err(scene_editor::GltfImportError::Session(error)),
                            },
                            Err(cleanup_error) => ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup,
                                context,
                                error: cleanup_error,
                            },
                        };
                    }
                    ProjectTaskEvent::SceneSessionImportCompleted {
                        project,
                        session,
                        result: Ok((prefab, accepted)),
                    }
                },
                "正在导入 glTF 到项目会话…".into(),
            );
        }
        let dispatched = self.dispatch_task(
            move || async move {
                let prepared = match scene_editor::prepare_gltf_source_auto_into_retained(
                    session.as_ref(),
                    project,
                    revision,
                    &bytes,
                    &source_name,
                    &mut dependencies,
                    &mut cell_id::SystemIdGenerator,
                    context.clone(),
                    destination,
                    if cfg!(target_arch = "wasm32") {
                        scene_editor::GltfImportProfile::Standard
                    } else {
                        scene_editor::GltfImportProfile::Extended
                    },
                )
                .await
                {
                    Ok(prepared) => prepared,
                    Err(failure) => {
                        return match failure.cleanup {
                            Some(cleanup) => ProjectTaskEvent::PackageImportCleanupRequired {
                                session,
                                cleanup: Arc::new(resource_packages::OriginalImportCleanup::Gltf(
                                    cleanup,
                                )),
                                context,
                                error: ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::StorageUnavailable,
                                    "prepare glTF import",
                                    failure.error.to_string(),
                                ),
                            },
                            None => ProjectTaskEvent::SceneImportCompleted {
                                project,
                                session,
                                generation,
                                result: Err(failure.error),
                            },
                        };
                    }
                };
                let (plan, cleanup, prefab) = prepared.into_parts();
                let cleanup = Arc::new(resource_packages::OriginalImportCleanup::Gltf(cleanup));
                let ticket = match plan.outcome_ticket() {
                    Ok(ticket) => ticket,
                    Err(error) => {
                        return ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        };
                    }
                };
                let applied = match session.apply_prepared(plan).await {
                    Ok(result) => result,
                    Err(error) => {
                        return resource_packages::unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            None,
                            "导入glTF",
                            Some(prefab),
                            error,
                        );
                    }
                };
                if !matches!(
                    applied.status,
                    ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                ) {
                    return match cleanup.cancel(session.as_ref(), context.clone()).await {
                        Ok(()) => ProjectTaskEvent::SceneImportCompleted {
                            project,
                            session,
                            generation,
                            result: Err(scene_editor::GltfImportError::NotApplied(Box::new(
                                applied,
                            ))),
                        },
                        Err(error) => ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        },
                    };
                }
                ProjectTaskEvent::SceneImportCompleted {
                    project,
                    session,
                    generation,
                    result: Ok(scene_editor::ImportedScenePrefab { prefab, applied }),
                }
            },
            "正在导入 glTF…".into(),
        );
        if dispatched.error_code.is_some() {
            self.scene_import_cancel = None;
        }
        dispatched
    }

    pub fn scene_cancel_import(&mut self) -> ProjectControllerOutcome {
        if self.import_unknown.is_some() {
            return outcome("原导入应用结果尚未确认，保留原票据；不能按取消清理或重新应用");
        }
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
        #[cfg(target_arch = "wasm32")]
        let known = self.web.projects.clone();
        self.dispatch_task(
            move || async move {
                #[cfg(not(target_arch = "wasm32"))]
                let event = match crate::scene_demo::create_demo(provider.as_ref(), request).await {
                    Ok(demo) => {
                        // The demo has already been saved. A discovery failure must not
                        // discard its session or turn the successful publication into failure.
                        let projects = provider.list_projects().await.unwrap_or_default();
                        ProjectTaskEvent::SceneDemoReady { demo, projects }
                    }
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Internal(error)),
                };
                #[cfg(target_arch = "wasm32")]
                let event = match scene_demo_document::create_demo(provider.as_ref(), request).await
                {
                    Ok(source) => finish_web_document_open(
                        &provider,
                        source,
                        known,
                        "已保存独立三维验收工程",
                        false,
                    )
                    .await
                    .unwrap_or_else(ProjectTaskEvent::Failed),
                    Err(error) => ProjectTaskEvent::Failed(error),
                };
                event
            },
            "正在创建独立三维验收工程…".into(),
        )
    }

    #[cfg(test)]
    pub fn close_project(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() || self.session_save_pending() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候再关闭项目",
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(outcome) = self.guard_document_recovery_transition() {
            return outcome;
        }
        self.browser_state_writer.request_flush();
        self.reset_scene_state();
        if let Some(session) = self.session.take() {
            #[cfg(feature = "memory-authoring-test")]
            {
                self.session_recovery.retire(&session);
                self.retire_authoring_activation_binding(&session, self.session_binding_generation);
            }
            #[cfg(not(feature = "memory-authoring-test"))]
            let _ = session;
        }
        self.session_binding_generation = self.session_binding_generation.wrapping_add(1);
        self.blueprint_capabilities.retire();
        self.asset_creation.retire();
        self.bind_breakpoint_session();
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
            || snapshot.provenance.as_ref().is_some_and(|source| {
                source.root_domain
                    != if self.active_editor == EditorKind::Prefab {
                        "cell.prefab"
                    } else {
                        "cell.scene"
                    }
            })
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
            scene: self.active_scene_asset()?,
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
        self.author_surface_suspended = false;
        self.document_metadata.clear();
        self.document_revision = None;
        self.images.reset();
        self.asset_thumbnails.reset();
        self.material_previews.reset();
        self.author_material_previews.reset();
        self.material_draft_previews.reset();
        self.model_previews.reset();
        #[cfg(feature = "pathtrace")]
        self.model_traces.reset();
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
        #[cfg(feature = "memory-authoring-test")]
        {
            self.scene.deferred_snapshot = None;
            self.scene.snapshot_validation_retries = 0;
        }
        self.cancel_scene_load();
        if let Some((_, read)) = &self.scene.pending_read {
            read.cancel();
        }
        self.scene.generation.fetch_add(1, Ordering::AcqRel);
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

    pub(crate) fn scene_submit_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        self.execute_scene_edit(request, label, select_created)
    }

    fn execute_scene_edit(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        let request = match self.normalize_prefab_edit(request) {
            Ok(request) => request,
            Err(error) => return error,
        };
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.scene.pending_payload
            && self.tasks.is_pending()
            && !self.author_read_requested()
            && self.scene.queued_edit.is_none()
        {
            return self.queue_scene_edit(request, label, select_created);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.session_edits {
            match request {
                SceneEditRequest::RenameEntity { .. }
                | SceneEditRequest::SetTranslationAxis { .. }
                | SceneEditRequest::SetTranslation { .. }
                | SceneEditRequest::SetTransform { .. } => {
                    if self
                        .scene
                        .snapshot
                        .as_ref()
                        .and_then(|snapshot| snapshot.provenance.as_ref())
                        .is_none_or(|provenance| provenance.root_domain == "cell.scene")
                    {
                        return self.execute_scene_session_author(
                            SceneSessionPlan::Scalar(request),
                            label,
                        );
                    }
                }
                SceneEditRequest::Save { .. } => return self.save_scene_session_edits(label),
                _ => {}
            }
            return self.execute_scene_session_structure(request, label, select_created);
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
        let key = self.scene_request_key().expect("validated Scene identity");
        let session = self.session.as_ref().unwrap().clone();
        let generation = self.scene.generation.clone();
        let label = label.to_owned();
        let pending_label = label.clone();
        self.scene.pending = Some(key);
        self.scene.error = Some(format!("{pending_label}…"));
        let result = self.dispatch_task(
            move || async move {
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
                    let SceneSessionPlan::Scalar(request) = plan;
                    let command = {
                        let read_context = OperationContext::default();
                        let author =
                            match crate::run_input::read_with_backoff(&read_context, || async {
                                session.session_author_image(
                                    key.project,
                                    key.scene,
                                    revision,
                                    cursor,
                                    scene_editor::SceneSnapshotLimits::default().max_author_bytes,
                                )
                            })
                            .await
                            {
                                Ok(image) => image.document,
                                Err(error)
                                    if error.code() == ProjectSessionErrorCode::Unsupported =>
                                {
                                    let request = cell_project::ProjectAuthorDocumentRequest {
                                        project: key.project,
                                        asset: key.scene,
                                        expected_project_revision: revision,
                                        max_bytes: scene_editor::SceneSnapshotLimits::default()
                                            .max_author_bytes,
                                    };
                                    let saved =
                                        crate::run_input::read_with_backoff(&read_context, || {
                                            session.read_author_document(
                                                request.clone(),
                                                read_context.clone(),
                                            )
                                        })
                                        .await?;
                                    if saved.project != key.project
                                        || saved.asset != key.scene
                                        || saved.project_revision != revision
                                        || crate::run_input::read_with_backoff(
                                            &read_context,
                                            || async { session.edit_cursor() },
                                        )
                                        .await?
                                            != cursor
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
                            crate::run_input::read_with_backoff(
                                &OperationContext::default(),
                                || async {
                                    session.session_author_image(
                                        key.project,
                                        key.scene,
                                        revision,
                                        accepted.to,
                                        scene_editor::SceneSnapshotLimits::default()
                                            .max_author_bytes,
                                    )
                                },
                            )
                            .await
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
                                old.with_scalar_author_image(
                                    &image,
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
                    session: session.clone(),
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
        let target = match self.active_document() {
            Some((asset, EditorKind::Prefab)) => {
                self.current_project_id().map(|project| SceneRequestKey {
                    project,
                    scene: asset,
                    generation: self.scene.generation.load(Ordering::Acquire),
                })
            }
            Some((asset, EditorKind::Scene)) => {
                self.scene_request_key().filter(|key| key.scene == asset)
            }
            _ => None,
        };
        let Some(key) = target else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "当前编辑器没有打开 Scene 或 Prefab",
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
        let cursor = if self.active_document() == Some((key.scene, EditorKind::Prefab)) {
            // Prefab shares the spatial viewport but retains its own owning codec.
            // Save uses the authoritative project cursor, never a new Session.
            match session.edit_cursor() {
                Ok(cursor) => cursor,
                Err(error) => return scene_port_outcome(error),
            }
        } else {
            let Some(cursor) = self.scene.session_cursor else {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "Scene 会话快照缺少冻结编辑序列，请重读",
                );
            };
            cursor
        };
        let label = label.to_owned();
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_document_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        key.scene,
                        label.clone(),
                        revision,
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::SceneSessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                }
            },
            "正在保存 Scene 会话…".into(),
        )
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
        let updated =
            Arc::new(before.with_scalar_author_image(
                &image,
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
        let root_kind = if self.active_document() == Some((key.scene, EditorKind::Prefab)) {
            AssetKind::Prefab
        } else {
            AssetKind::Scene
        };
        if !contains(key.scene, root_kind) {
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
            if let Some(outcome) = self.guard_document_recovery_transition() {
                return outcome;
            }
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
            let previous = self.session.clone();
            self.dispatch_task(
                move || async move {
                    if let Err(error) = lifecycle_guard::guard_author_state(
                        previous
                            .as_ref()
                            .map(|source| source.as_ref() as &dyn ProjectSessionPort),
                    )
                    .await
                    {
                        return ProjectTaskEvent::Failed(error);
                    }
                    let request =
                        cell_project::ProjectLifecycleRequest::create(ProjectCreateRequest {
                            name,
                            locator: Some(ProjectLocator::DesktopPath(root.clone())),
                        });
                    let selected_at = std::time::Instant::now();
                    match cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref())
                        .create_empty_document_project_for_request(request)
                        .await
                    {
                        Ok(source) => match document_project::SelectedDocumentPort::mount(
                            source,
                            None,
                            Some(root),
                            selected_at,
                        ) {
                            Ok(session) => {
                                saved_open::document_opened_event("创建项目", session, None)
                            }
                            Err(error) => {
                                ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error))
                            }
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
            let pending = format!("正在创建 Web 项目“{}”…", name.trim());
            self.begin_web_document_selection(
                WebDocumentSelection::Create(ProjectCreateRequest {
                    name,
                    locator: None,
                }),
                pending,
                None,
            )
        }
    }

    pub fn open_project(&mut self, selection: ProjectSelection) -> ProjectControllerOutcome {
        self.open_selected_project(selection, true)
    }

    pub(crate) fn open_selected_project(
        &mut self,
        selection: ProjectSelection,
        allow_recovery_wait: bool,
    ) -> ProjectControllerOutcome {
        #[cfg(not(target_arch = "wasm32"))]
        let mut result = {
            let ProjectSelection::NativePath(path) = &selection else {
                return outcome("Desktop 项目打开需要原生 .cell 路径");
            };
            self.begin_native_project_open(
                std::path::Path::new(path),
                "打开项目",
                ProjectAccessMode::Writable,
                Some((&selection, allow_recovery_wait)),
            )
        };
        #[cfg(target_arch = "wasm32")]
        let mut result = {
            let ProjectSelection::WebProject(project) = selection else {
                return outcome("Web 项目打开需要逻辑 ProjectId");
            };
            self.begin_web_document_selection(
                WebDocumentSelection::Open(project),
                "正在打开 Web 项目…".into(),
                Some((selection, allow_recovery_wait)),
            )
        };
        if result.project_open.is_none()
            && (result.error_code.is_some() || !self.tasks.is_pending())
        {
            result.project_open = Some(ProjectOpenFeedback::Finished);
            result
                .error_code
                .get_or_insert(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ));
        }
        result
    }

    fn project_open_recovery_gate(
        &mut self,
        interactive: Option<(&ProjectSelection, bool)>,
    ) -> Option<ProjectControllerOutcome> {
        let mut blocked = self.guard_document_recovery_transition()?;
        if let Some((selection, allow_wait)) = interactive {
            blocked.project_open = Some(
                if allow_wait
                    && self.document_recovery.needs_poll()
                    && blocked.error_code
                        == Some(ProjectControllerErrorCode::Session(
                            ProjectSessionErrorCode::Busy,
                        ))
                {
                    ProjectOpenFeedback::WaitingForRecovery(selection.clone())
                } else {
                    ProjectOpenFeedback::Finished
                },
            );
        }
        Some(blocked)
    }

    pub(crate) fn project_open_recovery_pending(&self) -> bool {
        self.document_recovery.needs_poll()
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
    pub fn open_project_path_with_access(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
    ) -> ProjectControllerOutcome {
        self.begin_native_project_open(path, label, access_mode, None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn begin_native_project_open(
        &mut self,
        path: &std::path::Path,
        label: &str,
        access_mode: ProjectAccessMode,
        interactive: Option<(&ProjectSelection, bool)>,
    ) -> ProjectControllerOutcome {
        let selected_at = std::time::Instant::now();
        if self.external_command_pending {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "原项目命令仍在进行，请完成后再切换",
            );
        }
        if let Some(outcome) = self.project_open_recovery_gate(interactive) {
            return outcome;
        }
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
        let old_session = self.session.clone();
        let selection = interactive.map(|(selection, _)| selection.clone());
        let open = saved_open::NativeOpen::new(provider, path, access_mode, label)
            .with_interactive_feedback(selection.is_some());
        let pending_status = format!("{label}…");
        if self.tasks.is_pending() {
            return outcome("项目操作正在进行，请稍候");
        }
        self.open_preview_generation = self.open_preview_generation.wrapping_add(1);
        let generation = self.open_preview_generation;
        self.dispatch_task(
            move || async move {
                if let Some(event) = preflight_project_open(old_session.as_ref(), selection).await {
                    return event;
                }
                open.start(generation, selected_at).await
            },
            pending_status,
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
            ProjectAssetTemplate::Blueprint => {
                ("New Blueprint", ".bp", AssetKind::Blueprint, "创建蓝图")
            }
            ProjectAssetTemplate::Ui => {
                ("New UI", ".eui", AssetKind::Custom("ui".into()), "创建 UI")
            }
            ProjectAssetTemplate::Scene => ("New Scene", ".scene", AssetKind::Scene, "创建场景"),
            ProjectAssetTemplate::RenderRecipe => (
                "New Render Recipe",
                ".cellrenderrecipe",
                scene_editor::render_recipe_asset_kind(),
                "创建渲染配方",
            ),
            ProjectAssetTemplate::Prefab => {
                ("New Prefab", ".prefab", AssetKind::Prefab, "创建预设件")
            }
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

    pub fn restored_browser_state(&self) -> Option<ProjectBrowserViewState> {
        self.restored_browser_state.clone()
    }

    /// Restored workspace preference; absent/invalid data uses the component default.
    pub(crate) fn workspace_preference_provider(&self) -> Option<ProjectStoreProviderHandle> {
        self.provider.clone()
    }
    pub(crate) fn persist_workspace_preference(
        &mut self,
        project: ProjectId,
        key: &str,
        bytes: Vec<u8>,
    ) -> Option<ProjectControllerOutcome> {
        if self.current_project_id() != Some(project) || bytes.len() > 16 * 1024 {
            return Some(controller_error(
                ProjectControllerErrorCode::StaleSource,
                "偏好所属项目已变化或数据超出预算",
            ));
        }
        let provider = self.provider.clone()?;
        match self.browser_state_writer.queue(
            provider,
            ProjectUserStateKey::new(project, key),
            bytes,
        ) {
            Ok(_) => {
                self.browser_state_poll_pending = true;
                None
            }
            Err(error) => Some(scene_tool_write_warning(error)),
        }
    }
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
        state: &ProjectBrowserViewState,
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
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        let target =
            match self.resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry) {
                Ok(target) => target,
                Err(error) => return error,
            };
        let (
            ProjectEntryRef::Asset { id },
            ProjectEntryKind::Asset { asset_kind: kind },
            Some(path),
        ) = (target.key, target.kind, target.relative_path)
        else {
            return outcome(format!("{} 不是可打开资源", entry.entry_key));
        };
        let descriptor = self.editor_registry.route_asset(&kind, path.as_str());
        if let Some(source) = self.session.clone()
            && let Some(documents) = source.document_session()
        {
            if descriptor.kind == EditorKind::Asset && !is_raster_asset(&kind) {
                return scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "此资源类型没有预览器",
                );
            }
            if let Err(error) = documents.authorize_asset_view(id) {
                return scene_port_outcome(error);
            }
            if owns_document_view(descriptor.kind)
                && let Err(error) = documents.current_open_document(id)
            {
                if !matches!(
                    error.code(),
                    ProjectSessionErrorCode::NotFound | ProjectSessionErrorCode::RevisionConflict
                ) {
                    return scene_port_outcome(error);
                }
                let access = entry.clone();
                return self.dispatch_task(
                    move || async move {
                        let result = source
                            .document_session()
                            .expect("document project")
                            .open_document(id)
                            .await
                            .map(|_| ());
                        ProjectTaskEvent::DocumentAssetOpened {
                            source,
                            access,
                            pinned,
                            result,
                        }
                    },
                    format!("正在打开 {}…", target.display_name),
                );
            }
        }
        if (is_raster_asset(&kind)
            || matches!(descriptor.kind, EditorKind::Model | EditorKind::Effect))
            && pinned
        {
            self.pin_image_document(id);
        }
        let name = target.display_name;
        self.author_surface_suspended = false;
        self.scene.browser_selection = Some(id);
        self.scene.selected_prefab = (kind == AssetKind::Prefab).then_some(id);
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
        if matches!(descriptor.kind, EditorKind::Scene | EditorKind::Prefab) {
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
        if is_raster_asset(&kind) {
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
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        if matches!(command, ProjectCommand::Undo | ProjectCommand::Redo)
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.document_session().is_some())
        {
            return self.execute_active_document_history(command, label, effects);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session
            && matches!(
                command,
                ProjectCommand::SaveAll | ProjectCommand::CommitWorkingCopy { .. }
            )
        {
            return self.save_project();
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session
            && matches!(
                command,
                ProjectCommand::ApplySemanticAction { .. }
                    | ProjectCommand::Undo
                    | ProjectCommand::Redo
                    | ProjectCommand::CreateCheckpoint { .. }
                    | ProjectCommand::CreateFolder { .. }
                    | ProjectCommand::CreateAsset { .. }
                    | ProjectCommand::RenameEntry { .. }
                    | ProjectCommand::MoveEntries { .. }
                    | ProjectCommand::DeleteEntries { .. }
                    | ProjectCommand::RestoreEntries { .. }
                    | ProjectCommand::SetEntrypoint { .. }
                    | ProjectCommand::UpdateProjectSettings { .. }
                    | ProjectCommand::DuplicateAssets { .. }
                    | ProjectCommand::ImportFiles { .. }
                    | ProjectCommand::ReplaceAssetContent { .. }
                    | ProjectCommand::ExtractDomainArtifact { .. }
            )
        {
            // Core owns the supported command set, reducers, authorization and
            // exact recovery/history effects. Never force Save or retry a
            // rejected session command through the durable path.
            return self.execute_session_command(command, label, effects);
        }
        let Some(session) = self.session.clone() else {
            return outcome("未打开可写项目");
        };
        let save_all = matches!(command, ProjectCommand::SaveAll);
        let label = label.to_owned();
        let pending_label = label.clone();
        self.dispatch_task(
            move || async move {
                let event = match session.execute_command(command, label.clone()).await {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects,
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                };
                if save_all {
                    ProjectTaskEvent::ProjectSaveCompleted(Box::new(event))
                } else {
                    event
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
        self.material_previews.invalidate_model_options();
        if let Some(session) = self.session.clone() {
            if !self.tasks.is_pending()
                && let Ok(snapshot) = session.current_explorer_snapshot()
            {
                self.document_revision =
                    Some(cell_project::ProjectRevision::new(snapshot.generation));
                self.document_metadata = document_metadata_from_snapshot(&snapshot);
                self.function_package_stamp = snapshot.entries.iter().filter_map(|entry| {
                    if !matches!(&entry.kind, ProjectEntryKind::Asset { asset_kind } if asset_kind == &blueprint_editor::function_package_kind()) {
                        return None;
                    }
                    let ProjectEntryRef::Asset { id } = entry.key else { return None; };
                    Some((id, format!("{}\n{}", entry.relative_path.as_ref().map_or("", |p|p.as_str()), entry.display_name)))
                }).take(33).collect();
                self.function_package_stamp.sort();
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

    #[cfg(test)]
    pub(crate) fn has_pending_recovery_for_test(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        {
            self.session_recovery.has_work()
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            false
        }
    }

    #[cfg(all(test, feature = "memory-authoring-test"))]
    pub(crate) fn hold_background_publication_for_test(&mut self, hold: bool) {
        self.session_recovery
            .hold_background_publication_for_test(hold);
    }

    /// Observe only the exact in-flight controller task queue in CPU regressions.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_project_task_completion_waker_for_test(&self, wake: eui_winit::HostWaker) {
        assert!(
            self.tasks.is_pending(),
            "bind the current controller task, not an idle host"
        );
        // Bind only this controller task host. Recent/session-save task hosts
        // have independent queues even when their worker threads share a name.
        self.tasks.set_completion_waker(Some(wake));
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
        self.set_isolated_user_state_provider_for_test(root);
        self.recent_projects.enabled_for_test = true;
        self.refresh_recent_projects(None);
    }

    /// Isolate provider state without scheduling unrelated Recent reads.
    /// Fixtures testing Recent navigation use set_user_state_root_for_test instead.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_isolated_user_state_provider_for_test(&mut self, root: std::path::PathBuf) {
        self.provider = Some(Arc::new(DesktopProjectStoreProvider::with_user_state_root(
            root,
        )));
    }

    /// Dedicated new-format lifecycle fixtures. Keep the old broad fixture's
    /// provider behavior unchanged; configure the real product before open.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn set_product_user_state_provider_for_test(&mut self, root: std::path::PathBuf) {
        let provider = DesktopProjectStoreProvider::with_user_state_root(root);
        crate::session_api::configure_product_provider(&provider)
            .expect("fresh dedicated test provider accepts product domains/template");
        self.provider = Some(Arc::new(provider));
        self.recent_projects.enabled_for_test = true;
        self.refresh_recent_projects(None);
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
            ProjectTaskEvent::ProjectOpenNeedsSave(selection) => ProjectControllerOutcome {
                project_open: Some(ProjectOpenFeedback::NeedsSave(selection)),
                ..outcome("当前项目有未保存的修改")
            },
            ProjectTaskEvent::InteractiveProjectOpenFinished(event) => {
                #[cfg(feature = "memory-authoring-test")]
                let mut completed = self.apply_authoring_task_event(*event);
                #[cfg(not(feature = "memory-authoring-test"))]
                let mut completed = self.apply_task_event(*event);
                completed.project_open = Some(ProjectOpenFeedback::Finished);
                completed
            }
            ProjectTaskEvent::ProjectSaveCompleted(event) => {
                if let ProjectTaskEvent::CommandCompleted { result, .. } = event.as_ref() {
                    self.retain_document_blueprint_after_save(result);
                }
                let missing_publication = matches!(
                    event.as_ref(),
                    ProjectTaskEvent::CommandCompleted { result, .. }
                        if result.status != ProjectCommandStatus::Applied
                            && !(result.status == ProjectCommandStatus::Validated
                                && result.diagnostics.is_empty())
                );
                let mut completed = self.apply_task_event(*event);
                if missing_publication && completed.error_code.is_none() {
                    completed.error_code = Some(ProjectControllerErrorCode::Internal);
                    completed.status = "未收到项目发布成功的回执".into();
                }
                completed.project_save_completed = true;
                completed
            }
            ProjectTaskEvent::Observed { trace, busy, event } => {
                drop(busy);
                let _consume = trace
                    .span(cell_project::diagnostics::ProjectPerformanceStage::UiReceiptConsume);
                let mut outcome = self.apply_task_event(*event);
                outcome.authoring_trace = Some(trace);
                outcome
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::FileManagerRevealed {
                host_generation,
                result,
            } => {
                if self.session_binding_generation != host_generation {
                    return outcome("资源定位请求已结束，项目已切换");
                }
                match result {
                    Ok(status) => outcome(status),
                    Err(message) => controller_error(ProjectControllerErrorCode::Internal, message),
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionStructureNoop { key, label } => {
                if self.scene_request_is_current(key) {
                    outcome(format!("{label} · 无变化"))
                } else {
                    outcome("Scene 结构操作目标已切换；无作品修改")
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SessionHistoryCompleted {
                project,
                session,
                label,
                result,
                blueprint,
                scene_selection,
                effects,
            } => self.apply_session_history(
                (project, session),
                label,
                result,
                blueprint,
                scene_selection,
                effects,
            ),
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SessionAutosaved {
                project,
                session,
                cursor,
                result,
            } => match result {
                Ok(saved) if saved.command.status == ProjectCommandStatus::Applied => self
                    .apply_session_publication(project, session, "自动保存项目".into(), Ok(saved)),
                Ok(saved) => {
                    self.session_recovery.save_failed(project, cursor);
                    outcome(format!("自动保存未完成：{:?}", saved.command.status))
                }
                Err(error) => {
                    self.session_recovery.save_failed(project, cursor);
                    scene_port_outcome(error)
                }
            },
            ProjectTaskEvent::HdrImportCompleted(reply) => self.finish_hdr_import(*reply),
            ProjectTaskEvent::HdrImportVerified(reply) => self.finish_hdr_verification(*reply),
            ProjectTaskEvent::RecipeOutcomeVerified {
                owner,
                result,
                history_reset,
            } => self.finish_recipe_outcome(owner, result, history_reset),
            ProjectTaskEvent::RecipeAuthorRead { key, result } => {
                self.finish_render_recipe_author_read(key, result)
            }
            ProjectTaskEvent::RecipeAuthorApplied {
                version,
                lease,
                session,
                result,
            } => self.finish_render_recipe_author_apply(version, lease, session, result),
            ProjectTaskEvent::EffectOutcomeVerified { owner, result } => {
                self.finish_effect_outcome(owner, result)
            }
            ProjectTaskEvent::EffectAuthorRead { key, result } => {
                self.finish_effect_author_read(key, result)
            }
            ProjectTaskEvent::EffectAuthorApplied {
                version,
                lease,
                session,
                result,
            } => self.finish_effect_author_apply(version, lease, session, result),
            ProjectTaskEvent::MaterialOutcomeVerified {
                owner,
                result,
                history_reset,
            } => self.finish_material_outcome(owner, result, history_reset),
            ProjectTaskEvent::MaterialAuthorRead { key, result } => {
                self.finish_material_author_read(key, result)
            }
            ProjectTaskEvent::MaterialAuthorApplied {
                request,
                session,
                result,
            } => self.finish_material_author_apply(*request, session, result),
            ProjectTaskEvent::LifecycleCompleted {
                sequence,
                event,
                core_receipt,
                host_outcome,
                original_intent,
                original_request,
            } => {
                if self.lifecycle.active != Some(sequence) {
                    // Retain late facts without installing an old Session or
                    // disturbing the currently active lifecycle flight.
                    let returned = match lifecycle::project_open_event(&event) {
                        ProjectTaskEvent::ProjectOpened { session, .. } => Some((
                            lifecycle::returned_session_record(session, &original_intent),
                            self.session.as_ref().is_some_and(|current| {
                                ProjectSessionHandle::ptr_eq(current, session)
                            }),
                        )),
                        _ => None,
                    };
                    let host_outcome = host_outcome.or_else(|| {
                        (core_receipt.is_none() && returned.is_some()).then(||
                            crate::automation::lifecycle_protocol::HostLifecycleOutcome::ActivationFailed {
                                error:serde_json::json!({"kind":"stale_source","message":"late original session result not installed by this retired sequence"})
                            })
                    });
                    let completion = lifecycle::ProjectLifecycleCompletion {
                        sequence,
                        project: self.current_project_id(),
                        generation: self.session_binding_generation,
                        error: Some(ProjectControllerErrorCode::StaleSource),
                        status: "原生命周期结果已退役，未替换当前会话".into(),
                        original_intent: Some(original_intent),
                        original_request,
                        core_receipt,
                        host_outcome,
                        returned_session_record: returned
                            .as_ref()
                            .map(|(record, _)| record.clone()),
                        target_installed: returned.map(|(_, installed)| installed),
                    };
                    self.lifecycle.retain(completion);
                    return controller_error(
                        ProjectControllerErrorCode::Internal,
                        "项目生命周期回执已退役，未替换当前会话",
                    );
                }
                self.lifecycle.core_receipt = core_receipt;
                self.lifecycle.host_outcome = host_outcome;
                let opened = lifecycle::project_open_event(&event);
                self.lifecycle.activation_started =
                    matches!(opened, ProjectTaskEvent::ProjectOpened { .. });
                if let ProjectTaskEvent::ProjectOpened { session, .. } = opened {
                    self.lifecycle
                        .observe_returned_session(session, &original_intent);
                }
                #[cfg(feature = "memory-authoring-test")]
                let result = self.apply_authoring_task_event(*event);
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = self.apply_task_event(*event);
                #[cfg(feature = "memory-authoring-test")]
                if result.error_code
                    == Some(ProjectControllerErrorCode::Session(
                        ProjectSessionErrorCode::Busy,
                    ))
                    && self.defer_automation_lifecycle_activation(sequence)
                {
                    // The session is installed, but the original activation still
                    // owns its completion. Do not turn a read-only Busy into a
                    // terminal Open receipt or dispatch another Open.
                    return outcome("项目会话已打开，正在等待作者状态就绪…");
                }
                if self.lifecycle.active == Some(sequence) {
                    self.complete_automation_lifecycle(
                        sequence,
                        result.error_code,
                        result.status.clone(),
                    );
                }
                result
            }
            ProjectTaskEvent::SavedRunExported {
                project,
                session,
                generation,
                result,
            } => self.accept_runtime_export(project, session, generation, result),
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::RuntimeExportStaged {
                publication,
                result,
            } => self.accept_runtime_export_stage(publication, result),
            ProjectTaskEvent::PackageExported {
                project,
                session,
                generation,
                result,
            } => self.accept_package_export(project, session, generation, result),
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::PackageExportStaged { candidate, result } => {
                self.accept_package_export_stage(candidate, result)
            }
            ProjectTaskEvent::ImportUnknownRequired { unknown, error } => {
                self.retain_import_unknown(unknown, error)
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::ImportUnknownObserved {
                session,
                command,
                result,
            } => self.accept_import_unknown_observation(session, command, result),
            ProjectTaskEvent::PackageImportCleanupRequired {
                session,
                cleanup,
                context,
                error,
            } => self.retain_package_import_cleanup(session, cleanup, context, error),
            ProjectTaskEvent::PackageImportCleanupCompleted {
                session,
                cleanup,
                result,
            } => self.accept_package_import_cleanup(session, cleanup, result),
            ProjectTaskEvent::PackageImportCompleted {
                project,
                session,
                generation,
                label,
                result,
            } => {
                if self.current_project_id() != Some(project)
                    || self.session_binding_generation != generation
                    || self
                        .session
                        .as_ref()
                        .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    return outcome(format!(
                        "原项目 {project} 的{label}已结束，当前视图保持不变"
                    ));
                }
                match result {
                    Ok(result) => self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                        result,
                        label,
                        effects: CommandCompletionEffects::default(),
                    }),
                    Err(error) => self.apply_task_failure(ProjectTaskFailure::Session(error)),
                }
            }
            ProjectTaskEvent::Blueprint(event) => self.apply_blueprint_event(event),
            ProjectTaskEvent::Ui(event) => self.apply_ui_event(event),
            #[cfg(all(feature = "scene-demo", not(target_arch = "wasm32")))]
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
                self.refresh_recent_projects(None);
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
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::SavedPreviewAvailable { mut preview, open } => {
                let selected_at = preview.selected_at;
                saved_open::trace_stage(preview.selected_at, "controller_received");
                let presented = if preview.proof.valid() {
                    let (signal, presented) = std::sync::mpsc::sync_channel(1);
                    preview.presented_signal = Some(signal);
                    self.saved_preview = Some(*preview);
                    Some((std::time::Instant::now(), presented))
                } else {
                    None
                };
                let status = if self.saved_preview.is_some() {
                    "已保存版本 · 正在恢复编辑状态"
                } else {
                    "正在打开项目…"
                };
                let result = self.dispatch_task(
                    move || async move {
                        let recovered = open.restore(selected_at).await;
                        // Start recovery immediately. Let fast sessions present one frame before
                        // handing off. A hidden window or failed renderer must still finish open.
                        if matches!(
                            &recovered,
                            ProjectTaskEvent::NativeOpenFinished { main: Some(_), .. }
                        ) && let Some((started, presented)) = presented
                        {
                            let _ = presented.recv_timeout(
                                Duration::from_secs(2).saturating_sub(started.elapsed()),
                            );
                        }
                        recovered
                    },
                    status.into(),
                );
                if result.error_code.is_some() {
                    self.saved_preview = None;
                }
                result
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::NativeOpenFinished { event, main } => {
                self.saved_preview = None;
                #[cfg(feature = "memory-authoring-test")]
                let result = self.apply_native_open_activation(*event, main);
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = self.apply_task_event(*event);
                self.open_recovered_main(result, main)
            }
            ProjectTaskEvent::DocumentProjectMounted {
                event,
                directory,
                main,
                preloaded_ui,
            } => {
                let expected = match lifecycle::project_open_event(&event) {
                    ProjectTaskEvent::ProjectOpened { session, .. } => Some(session.clone()),
                    _ => None,
                };
                let result = self.apply_task_event(*event);
                if expected
                    .as_ref()
                    .zip(self.session.as_ref())
                    .is_some_and(|(expected, actual)| {
                        ProjectSessionHandle::ptr_eq(expected, actual)
                    })
                {
                    self.mount_document_directory(directory);
                    if let Some((baseline, layout)) = preloaded_ui
                        && let Err(error) = self.install_open_document_ui(baseline, *layout)
                    {
                        return scene_port_outcome(error);
                    }
                    return self.open_recovered_main(result, main);
                }
                result
            }
            ProjectTaskEvent::DocumentAssetOpened {
                source,
                access,
                pinned,
                result,
            } => {
                if self
                    .session
                    .as_ref()
                    .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, &source))
                {
                    return outcome("旧项目文档读取已完成");
                }
                match result {
                    Ok(()) => self.open_asset(&access, pinned),
                    Err(error) => scene_port_outcome(error),
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            ProjectTaskEvent::CleanDocumentOpened {
                event,
                baseline,
                layout,
                presentation,
            } => {
                self.saved_preview = None;
                let result = self.apply_task_event(*event);
                if result.error_code.is_some() {
                    return result;
                }
                let asset = baseline.asset();
                if let Err(error) = self.install_open_document_ui(baseline, *layout) {
                    return scene_port_outcome(error);
                }
                let result = self.open_recovered_main(result, Some(asset));
                if result.error_code.is_none() {
                    self.document_open_frame = Some(presentation);
                }
                result
            }
            ProjectTaskEvent::ProjectOpened {
                session,
                projects,
                label,
                browser_state,
                scene_tool_state,
                scene_tool_warning,
            } => {
                if let Some(outcome) = self.guard_document_recovery_transition() {
                    return outcome;
                }
                let already_open = self.session.as_ref().is_some_and(|current| {
                    current.manifest().project_id == session.manifest().project_id
                });
                if self.session.is_some() {
                    self.browser_state_writer.request_flush();
                }
                if let Err(message) = register_session_adapters(session.as_ref()) {
                    return self.apply_task_failure(ProjectTaskFailure::Internal(message));
                }
                self.refresh_recent_projects(Some(session.clone()));
                self.reset_scene_state();
                if let Some(previous) = self.session.replace(session) {
                    #[cfg(feature = "memory-authoring-test")]
                    if !self
                        .session
                        .as_ref()
                        .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &previous))
                    {
                        self.session_recovery.retire(&previous);
                        self.retire_authoring_activation_binding(
                            &previous,
                            self.session_binding_generation,
                        );
                    }
                    #[cfg(not(feature = "memory-authoring-test"))]
                    let _ = previous;
                }
                #[cfg(feature = "memory-authoring-test")]
                self.session_recovery
                    .activate(self.session.as_ref().expect("installed session"));
                self.session_binding_generation = self.session_binding_generation.wrapping_add(1);
                self.blueprint_capabilities.retire();
                self.asset_creation.retire();
                self.bind_breakpoint_session();
                #[cfg(feature = "memory-authoring-test")]
                if let Err(error) = self.activate_production_authoring() {
                    return scene_port_outcome(error);
                }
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
                if !effects.external_result_owner
                    && let Some(source) = self.session.clone()
                    && source.document_session().is_some()
                {
                    self.confirm_consumed_document_result(source, result.clone());
                }
                if result.diff.changes.iter().any(|change| {
                    matches!(
                        change,
                        cell_project::ProjectChange::EntryCreated { .. }
                            | cell_project::ProjectChange::EntryRemoved { .. }
                            | cell_project::ProjectChange::EntryRenamed { .. }
                            | cell_project::ProjectChange::EntryMoved { .. }
                            | cell_project::ProjectChange::AssetRevisionChanged { .. }
                            | cell_project::ProjectChange::ResourceSavedSelectionChanged { .. }
                    )
                }) {
                    self.document_directory.invalidate();
                }
                self.scene_import_cancel = None;
                if result.status == ProjectCommandStatus::Validated && result.diagnostics.is_empty()
                {
                    return ProjectControllerOutcome {
                        finish_rename: effects.finish_rename,
                        ..outcome(format!("{label} · 无变化"))
                    };
                }
                if result.status == ProjectCommandStatus::AcceptedInSession {
                    // The direct import API carries the original Diff, but its Revision
                    // is only Published. Never fabricate a cursor edge or install this
                    // possibly late receipt's history over a newer in-memory author root.
                    let session = self.session.clone();
                    let cursor = session
                        .as_ref()
                        .and_then(|source| source.author_cursor().ok().flatten());
                    if let Some(source) = session.as_ref() {
                        self.request_document_recovery(source.clone(), result.revision.value());
                    }
                    if !result.diff.changes.is_empty() {
                        let preserve_document_ui = session
                            .as_ref()
                            .is_some_and(|source| source.document_session().is_some())
                            && (effects.preserve_ui_snapshot
                                || self.try_apply_document_ui_result(&result));
                        if preserve_document_ui {
                            self.invalidate_scene_snapshot_only();
                        } else {
                            self.invalidate_scene_snapshot();
                        }
                        if !self.try_apply_document_blueprint_result(&result) {
                            #[cfg(feature = "memory-authoring-test")]
                            self.retire_session_blueprint_projection();
                            #[cfg(not(feature = "memory-authoring-test"))]
                            self.retire_blueprint_projection();
                        }
                        self.invalidate_material_author_projection();
                        self.invalidate_render_recipe_author_projection();
                        self.invalidate_effect_author_projection();
                        self.invalidate_saved_material_preview_key();
                        #[cfg(feature = "memory-authoring-test")]
                        {
                            // Old view leases and Draft baselines cannot be rebound
                            // without the original from/to edge. Reacquire memory views.
                            self.scene.cached_snapshots.clear();
                            self.scene.cached_load_plans.clear();
                            self.scene.session_author_cursors.clear();
                            self.scene.session_cursor = cursor;
                        }
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(source) = session.as_ref()
                        && source.document_session().is_none()
                    {
                        // Retain the actual authority for recovery; a current cursor
                        // alone proves neither RecoverySynced nor Saved.
                        self.session_recovery.activate(source);
                    }
                    self.refresh();
                    if let Some(generation) = effects.clear_clipboard_generation {
                        self.clear_clipboard_if_generation(generation);
                    }
                    return ProjectControllerOutcome {
                        status: cursor.map_or_else(
                            || format!("{label} · 已被会话接受"),
                            |cursor| format!("{label} · 已被会话接受，当前会话编辑 {}", cursor.seq),
                        ),
                        model_changed: true,
                        finish_rename: effects.finish_rename,
                        ..Default::default()
                    };
                }
                let retained_scene_stale = self
                    .scene
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.project_revision != result.revision);
                if result.status == ProjectCommandStatus::Applied
                    && !effects.preserve_ui_snapshot
                    && result.diff.author_edits_without_catalog_changes().is_some()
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
                    // Undo/Redo and Save can change the author source independently of
                    // the preview's saved material. Retire its disposable projection.
                    self.invalidate_material_author_projection();
                    self.invalidate_render_recipe_author_projection();
                    self.invalidate_effect_author_projection();
                    // The definite receipt supplies the cache epoch even when a
                    // concurrent disposable reader makes metadata refresh Busy.
                    self.document_revision = Some(result.revision);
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
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::ProjectSessionSaved {
                project,
                session,
                label,
                result,
            } => self.apply_project_session_save(project, session, label, result),
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionImportCompleted {
                project,
                session,
                result,
            } => {
                self.scene_import_cancel = None;
                let current = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                let outcome = match result {
                    Ok((prefab, accepted)) => {
                        if current {
                            self.scene.browser_selection = Some(prefab);
                            self.scene.selected_prefab = Some(prefab);
                        }
                        self.apply_session_history(
                            (project, session),
                            "导入 glTF".into(),
                            Ok(accepted),
                            None,
                            None,
                            CommandCompletionEffects::default(),
                        )
                    }
                    Err(error) => {
                        controller_error(ProjectControllerErrorCode::Import, error.to_string())
                    }
                };
                completed_scene_import(outcome)
            }
            ProjectTaskEvent::SceneImportCompleted {
                project,
                session,
                generation,
                result,
            } => {
                if self.current_project_id() != Some(project)
                    || self.session_binding_generation != generation
                    || self
                        .session
                        .as_ref()
                        .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    if session.document_session().is_some()
                        && let Ok(imported) = result
                    {
                        self.confirm_consumed_document_result(session, imported.applied);
                    }
                    return completed_scene_import(outcome("原项目导入已结束，当前项目保持不变"));
                }
                self.scene_import_cancel = None;
                completed_scene_import(match result {
                    Ok(imported) => {
                        // A later author Undo may already have removed this Prefab.
                        let selected =
                            if session.document_session().is_some() {
                                imported.applied.diff.changes.iter().any(|change| matches!(change,
                                cell_project::ProjectChange::EntryCreated { entry }
                                if entry.key == (ProjectEntryRef::Asset { id: imported.prefab })
                            ))
                            } else {
                                session.current_catalog().ok().is_some_and(|catalog| {
                                    catalog
                                        .assets
                                        .get(&imported.prefab)
                                        .is_some_and(|asset| asset.kind == db::AssetKind::Prefab)
                                })
                            };
                        if selected {
                            self.scene.browser_selection = Some(imported.prefab);
                            self.scene.selected_prefab = Some(imported.prefab);
                        }
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: imported.applied,
                            label: "导入 glTF".into(),
                            effects: CommandCompletionEffects::default(),
                        })
                    }
                    Err(scene_editor::GltfImportError::NotApplied(result)) => self
                        .apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result: *result,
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
            ProjectTaskEvent::SceneLoadAdvanced {
                key,
                frozen_input,
                result,
            } => self.apply_scene_load_batch(key, frozen_input, *result),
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
                        if let Some(scene_editor::SceneSourceProvenance::Author {
                            author_cursor: Some(cursor),
                            ..
                        }) = snapshot.author_provenance()
                        {
                            match self.session.as_ref().unwrap().author_cursor() {
                                Ok(Some(current)) if current == *cursor => {}
                                Ok(_) => {
                                    self.invalidate_scene_snapshot_only();
                                    return outcome("场景作者读取游标已变化，正在重新读取…");
                                }
                                Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                                    return self
                                        .defer_scene_snapshot_validation(key, snapshot, error);
                                }
                                Err(error) => {
                                    self.scene.error = Some(error.to_string());
                                    return scene_port_outcome(error);
                                }
                            }
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if self.scene.session_edits
                            && !matches!(
                                snapshot.author_provenance(),
                                Some(scene_editor::SceneSourceProvenance::Author {
                                    author_cursor: Some(_),
                                    ..
                                })
                            )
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
                                #[cfg(feature = "memory-authoring-test")]
                                Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                                    return self
                                        .defer_scene_snapshot_validation(key, snapshot, error);
                                }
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
                        {
                            self.scene.snapshot_validation_retries = 0;
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if self.scene.session_edits
                            && let Some(scene_editor::SceneSourceProvenance::Author {
                                author_cursor: Some(cursor),
                                ..
                            }) = snapshot.author_provenance()
                        {
                            self.scene
                                .session_author_cursors
                                .insert(snapshot.scene_asset, *cursor);
                            self.scene.session_cursor = Some(*cursor);
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if !matches!(
                            snapshot.author_provenance(),
                            Some(scene_editor::SceneSourceProvenance::Author {
                                author_cursor: Some(_),
                                ..
                            })
                        ) {
                            self.scene
                                .session_author_cursors
                                .remove(&snapshot.scene_asset);
                        }
                        self.scene.snapshot = Some(snapshot);
                        self.scene.error = None;
                        outcome(self.scene_status())
                    }
                    Err(error) => {
                        // The worker retries only the blocked read stage. Exhaustion is
                        // terminal: reopening the descriptor must not reset a payload loop.
                        self.scene.refresh_requested = false;
                        self.scene.error = Some(error.to_string());
                        scene_port_outcome(error)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionEditCompleted {
                key,
                session,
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
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.project, session, &accepted);
                if !same_binding || self.current_project_id() != Some(key.project) {
                    return outcome("原项目 Scene 编辑已被会话接受");
                }
                self.retire_session_blueprint_for_changes(&accepted.changes);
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
                match delivery {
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
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            ProjectTaskEvent::SceneSessionSaved {
                key,
                session,
                label,
                result,
            } => self.apply_document_session_publication(key.project, session, label, result),
            ProjectTaskEvent::SceneEditCompleted {
                key,
                label,
                select_created,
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
        if let Some(sequence) = self.lifecycle.active {
            self.complete_automation_lifecycle(sequence, Some(error_code), message.clone());
        }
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

    #[cfg(feature = "memory-authoring-test")]
    fn record_session_accepted(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        result: &cell_project::ProjectSessionEditResult,
    ) {
        if self
            .session
            .as_ref()
            .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &session))
        {
            self.observe_accepted_publication(result);
            self.advance_session_projection_cursors(result);
        }
        self.session_recovery.accepted(project, session, result);
    }

    #[cfg(feature = "memory-authoring-test")]
    fn record_session_published(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        through: cell_project::ProjectEditCursor,
    ) {
        self.session_recovery.published(project, &session, through);
    }

    pub fn poll_async(&mut self) -> Option<ProjectControllerOutcome> {
        self.poll_async_impl(true)
    }

    fn poll_async_impl(&mut self, allow_publication: bool) -> Option<ProjectControllerOutcome> {
        if let Some(outcome) = self.poll_document_recovery() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_pending_document_history() {
            return Some(outcome);
        }
        self.refresh_asset_creation_capabilities();
        if let Some(outcome) = self.poll_asset_creation_capabilities() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_blueprint_operation_capabilities() {
            return Some(outcome);
        }
        if let Some(outcome) = self.service_package_import_cleanup() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.service_import_unknown_observation() {
            return Some(outcome);
        }
        if let Some(outcome) = self.poll_recent_projects() {
            return Some(outcome);
        }
        self.collect_browser_state_completions();
        // Personal-state readiness is observed through its status and Host wake,
        // never through the project/author command completion channel.
        self.poll_breakpoint_configuration();
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.poll_scene_snapshot_validation() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(outcome) = self.poll_authoring_activation_retry() {
            return Some(outcome);
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        let _ = allow_publication;
        #[cfg(feature = "memory-authoring-test")]
        if allow_publication
            && !self.has_pending_operation()
            && !self.session_save_pending()
            && let Some(project) = self.current_project_id()
            && let Some((session, cursor)) = self
                .session_recovery
                .take_save_due(project, self.author_interaction_active)
        {
            let revision = self
                .document_revision
                .unwrap_or(cell_project::ProjectRevision::INITIAL);
            let source = session.clone();
            let command_id = cell_id::SystemIdGenerator.generate();
            let observation = crate::authoring_diagnostics::bind_capture();
            return Some(self.dispatch_session_save(
                move || async move {
                    let _autosave_observation = observation.map(|capture| {
                        capture
                            .span(
                                cell_project::diagnostics::ProjectPerformanceStage::UiAutosave,
                                Some(command_id),
                            )
                            .with_recovery_cursor(cursor)
                    });
                    let result = source
                        .save_all_session_edits_with_history(
                            command_id,
                            "自动保存项目".into(),
                            revision,
                            cursor,
                            cell_project::ProjectSessionSaveHistory::Preserve,
                        )
                        .await;
                    ProjectTaskEvent::SessionAutosaved {
                        project,
                        session: source,
                        cursor,
                        result,
                    }
                },
                "正在后台保存项目…".into(),
            ));
        }
        #[cfg(feature = "pathtrace")]
        if let Some(outcome) = self.service_trace_recipe_preview() {
            return Some(outcome);
        }
        #[cfg(feature = "pathtrace")]
        if let Some(outcome) = self.service_model_trace_preview() {
            return Some(outcome);
        }
        #[cfg(feature = "memory-authoring-test")]
        let recovery_project = self.current_project_id();
        #[cfg(feature = "memory-authoring-test")]
        let recovery_publication_pending =
            self.session_save_pending() || self.external_command_pending;
        #[cfg(feature = "memory-authoring-test")]
        if let Some(error) = self
            .session_recovery
            .tick_with_publication(recovery_project, recovery_publication_pending)
        {
            self.browser_state_warnings.push_back(controller_error(
                ProjectControllerErrorCode::Internal,
                format!("恢复日志同步失败：{error}"),
            ));
        }
        self.resource_cache.wake_cancelled_waiters();
        // Cancellation only retires disposable work. Keep its already qualified
        // source evidence without querying or copying the Explorer projection.
        let drained_source = self.session.clone();
        let drained_binding = self.session_binding_generation;
        let drained_project = self.current_project_id();
        let drained_revision = self.document_revision;
        let drained_model = (self.model.generation, self.model.state);
        let drained_images = self.images.qualified_scope();
        let drained_thumbnails = self.asset_thumbnails.qualified_scope();
        let cancelled_reads_drained = self.schedule_read_priority();
        self.collect_browser_state_completions();
        #[cfg(feature = "memory-authoring-test")]
        if let Some(event) = self.session_saves.poll() {
            return Some(match event {
                Ok(event) => self.apply_task_event(event),
                Err(error) => {
                    self.apply_task_failure(ProjectTaskFailure::Internal(error.to_string()))
                }
            });
        }
        if let Some(event) = self.tasks.poll() {
            let mut result = match event {
                Ok(event) => {
                    #[cfg(feature = "memory-authoring-test")]
                    {
                        self.apply_authoring_task_event(event)
                    }
                    #[cfg(not(feature = "memory-authoring-test"))]
                    {
                        self.apply_task_event(event)
                    }
                }
                Err(error) => {
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        self.saved_preview = None;
                    }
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
            #[cfg(feature = "memory-authoring-test")]
            let original_blueprint_receipt = result
                .blueprint_submission
                .as_deref()
                .filter(|_| result.error_code.is_none())
                .and_then(|submission| self.blueprint_receipt_for_submission(submission));
            if self.author_read_requested()
                && let Some(refresh) = self.start_scene_refresh()
            {
                if refresh.error_code.is_some() {
                    result.status = format!("{} · {}", result.status, refresh.status);
                    result.error_code = refresh.error_code;
                    result.discard_submitted_edit = true;
                } else {
                    #[cfg(feature = "memory-authoring-test")]
                    if original_blueprint_receipt.is_some()
                        && original_blueprint_receipt == refresh.blueprint_receipt_progress
                    {
                        // Keep the original command ACK/trace and unrelated effects. Only
                        // its fully validated result delivery may supersede its wait status.
                        result.status = refresh.status;
                        result.model_changed |= refresh.model_changed;
                        result.blueprint_receipt_progress = refresh.blueprint_receipt_progress;
                    }
                }
            }
            return Some(result);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() {
            // Receipts above still drain. A capability latch is not another
            // reader and cannot bypass its retry deadline/budget through refresh.
            return self.browser_state_warnings.pop_front();
        }
        if let Some(result) = self.start_queued_scene_edit(&ProjectControllerOutcome::default()) {
            return Some(result);
        }
        if let Some(result) = self.start_queued_effect_author() {
            return Some(result);
        }
        if self.start_effect_author_read_if_requested() {
            return None;
        }
        if let Some(result) = self.start_queued_render_recipe_author() {
            return Some(result);
        }
        if self.start_render_recipe_author_read_if_requested() {
            return Some(outcome("正在读取渲染配方…"));
        }
        if let Some(result) = self.start_queued_material_author() {
            return Some(result);
        }
        if self.start_material_author_read_if_requested() {
            return Some(outcome("正在读取材质作者参数…"));
        }
        if let Some(result) = self.start_scene_refresh() {
            return Some(result);
        }
        if !self.has_pending_operation() {
            if let Some(outcome) = self.poll_document_directory() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_model_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_recipe_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_material_draft_preview() {
                return Some(outcome);
            }
            if let Some(outcome) = self.poll_author_material_preview() {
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
        self.browser_state_warnings.pop_front().or_else(|| {
            cancelled_reads_drained.drained.then(|| {
                let mut result = outcome("取消的后台读取已退出");
                if drained_source.as_ref().is_some_and(|source| {
                    self.application_source_is_current(source, drained_binding)
                }) && drained_project == self.current_project_id()
                    && drained_revision == self.document_revision
                    && drained_model == (self.model.generation, self.model.state)
                    && drained_images == self.images.qualified_scope()
                    && drained_thumbnails == self.asset_thumbnails.qualified_scope()
                {
                    result.preview_pixels = cancelled_reads_drained.pixels;
                }
                result
            })
        })
    }

    fn collect_browser_state_completions(&mut self) {
        while let Some(completion) = self.browser_state_writer.poll_completed() {
            if self.consume_breakpoint_write_completion(&completion) {
                continue;
            }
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
        if !self.has_pending_operation() && !self.has_pending_publication() {
            return initial;
        }
        // Full host regressions render multiple workbenches while worker IO is queued.
        // Keep a bounded wait without treating CPU contention as a failed transaction.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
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
                    if let Err(error) =
                        crate::session_api::configure_product_provider(provider.as_ref())
                    {
                        return ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error));
                    }
                    match provider.list_document_projects().await {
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
        self.begin_web_document_selection(
            WebDocumentSelection::Import(request),
            "正在校验并导入项目到浏览器…".into(),
            None,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn begin_web_document_selection(
        &mut self,
        selection: WebDocumentSelection,
        pending: String,
        interactive: Option<(ProjectSelection, bool)>,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍候");
        }
        if let Some(outcome) = self
            .project_open_recovery_gate(interactive.as_ref().map(|(target, wait)| (target, *wait)))
        {
            return outcome;
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("Web 项目服务仍在初始化");
        };
        let old_session = self.session.clone();
        let known = self.web.projects.clone();
        let flush = self.browser_state_writer.flush(Duration::from_secs(2));
        self.dispatch_task(
            move || async move {
                let selection_feedback = interactive.map(|(selection, _)| selection);
                let interactive = selection_feedback.is_some();
                if let Some(event) =
                    preflight_project_open(old_session.as_ref(), selection_feedback).await
                {
                    return event;
                }
                let result = async {
                    if !flush.await {
                        return Err(ProjectTaskFailure::Internal(
                            "浏览器状态仍在保存，暂未切换项目，请稍后重试".into(),
                        ));
                    }
                    let commands =
                        cell_project::ProjectLifecycleCommands::trusted_local(provider.as_ref());
                    let (source, label, restore_preferences) = match selection {
                        WebDocumentSelection::Create(request) => (
                            commands.create_empty_document_project(request).await,
                            "创建项目",
                            false,
                        ),
                        WebDocumentSelection::Import(request) => (
                            commands
                                .import_document_project_for_request(
                                    cell_project::ProjectLifecycleRequest::import(request),
                                )
                                .await,
                            "导入项目",
                            false,
                        ),
                        WebDocumentSelection::Open(project) => (
                            provider
                                .open_document_project(
                                    ProjectLocator::BrowserProject(project),
                                    ProjectAccessMode::Writable,
                                )
                                .await,
                            "打开项目",
                            true,
                        ),
                    };
                    finish_web_document_open(
                        &provider,
                        source.map_err(ProjectTaskFailure::Store)?,
                        known,
                        label,
                        restore_preferences,
                    )
                    .await
                }
                .await;
                project_open_finished(result.unwrap_or_else(ProjectTaskEvent::Failed), interactive)
            },
            pending,
        )
    }
}

async fn preflight_project_open(
    source: Option<&ProjectSessionHandle>,
    selection: Option<ProjectSelection>,
) -> Option<ProjectTaskEvent> {
    let interactive = selection.is_some();
    let source = source.map(|session| session.as_ref() as &dyn ProjectSessionPort);
    match lifecycle_guard::has_unsaved_author_state(source).await {
        Ok(false) => None,
        Ok(true) => Some(match selection {
            Some(selection) => ProjectTaskEvent::ProjectOpenNeedsSave(selection),
            None => ProjectTaskEvent::Failed(lifecycle_guard::unsaved_author_state_error()),
        }),
        Err(error) => Some(project_open_finished(
            ProjectTaskEvent::Failed(error),
            interactive,
        )),
    }
}

fn project_open_finished(event: ProjectTaskEvent, interactive: bool) -> ProjectTaskEvent {
    if interactive {
        ProjectTaskEvent::InteractiveProjectOpenFinished(Box::new(event))
    } else {
        event
    }
}

#[cfg(target_arch = "wasm32")]
async fn finish_web_document_open(
    provider: &ProjectStoreProviderHandle,
    source: cell_project::ProjectDocumentProjectHandle,
    mut known: Vec<ProjectStoreRecord>,
    label: &str,
    restore_preferences: bool,
) -> Result<ProjectTaskEvent, ProjectTaskFailure> {
    let project = source.manifest().project_id;
    let name = source.manifest().name.clone();
    let author = document_project::open_author_main(source.as_ref())
        .await
        .map_err(ProjectTaskFailure::Session)?;
    let main = author.as_ref().map(|snapshot| snapshot.asset.id);
    let preloaded_ui = match author.as_ref() {
        Some(snapshot)
            if snapshot.asset.kind == AssetKind::Custom("ui".into()) && !snapshot.dirty =>
        {
            Some((
                snapshot.baseline,
                Box::new(
                    document_project::ui_layout(snapshot).map_err(ProjectTaskFailure::Session)?,
                ),
            ))
        }
        _ => None,
    };
    let port = document_project::SelectedDocumentPort::mount(
        source,
        author.as_ref(),
        None,
        Instant::now(),
    )
    .map_err(ProjectTaskFailure::Session)?;
    let (browser_state, scene_tool_state, scene_tool_warning) = if restore_preferences {
        let browser_state = read_browser_state(provider, project).await;
        let (scene_tool_state, scene_tool_warning) = read_scene_tool_state(provider, project).await;
        (browser_state, scene_tool_state, scene_tool_warning)
    } else {
        (None, None, None)
    };
    let label = format!("{label} · {name}");
    let had_known = !known.is_empty();
    known.retain(|record| record.project_id != project);
    known.push(ProjectStoreRecord {
        project_id: project,
        name,
        locator: ProjectLocator::BrowserProject(project),
    });
    let (projects, label) = if had_known {
        (known, label)
    } else {
        lifecycle::project_list_projection(known, provider.list_document_projects().await, label)
    };
    Ok(port.into_open_event_with_ui(main, preloaded_ui, |session| {
        ProjectTaskEvent::ProjectOpened {
            label,
            session,
            projects,
            browser_state,
            scene_tool_state,
            scene_tool_warning,
        }
    }))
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

fn owns_document_view(kind: EditorKind) -> bool {
    matches!(
        kind,
        EditorKind::Ui
            | EditorKind::Blueprint
            | EditorKind::Scene
            | EditorKind::Prefab
            | EditorKind::Effect
    )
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

fn preview_pixels_outcome(
    status: impl Into<String>,
    pixels: PreviewPixelsChange,
) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: status.into(),
        preview_pixels: Some(pixels),
        ..Default::default()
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
    if session.document_session().is_some() {
        // The new provider authorized and decoded the selected domain before handoff.
        return Ok(());
    }
    crate::session_api::configure_product_session(session).map_err(|error| error.to_string())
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
                    | EditorKind::RenderRecipe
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
    let read_only =
        session.access_mode().map_err(|error| error.to_string())? == ProjectAccessMode::ReadOnly;
    if read_only {
        model.state = ProjectExplorerState::ReadOnly;
        model.can_undo = false;
        model.can_redo = false;
    }
    let document_scope = session.document_session().is_some();
    if document_scope {
        model.message = "项目目录".into();
    }
    if read_only || document_scope {
        let renamable = if document_scope && !read_only {
            session
                .renamable_document_folders()
                .map_err(|error| error.to_string())?
        } else {
            Default::default()
        };
        for (entry, item) in snapshot.entries.iter().zip(&mut model.items) {
            if read_only {
                item.capabilities.create = false;
            }
            item.capabilities.rename &= matches!(
                &entry.key,
                ProjectEntryRef::Folder { path } if renamable.contains(path.as_str())
            );
            item.capabilities.duplicate = false;
            item.capabilities.delete = false;
        }
    }
    Ok(model)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSceneToolState {
    schema_id: String,
    schema_version: u32,
    state: FloatingToolPanelState,
}

fn encode_scene_tool_state(state: &FloatingToolPanelState) -> Result<Vec<u8>, String> {
    state.validate().map_err(|error| error.to_string())?;
    serde_json::to_vec(&StoredSceneToolState {
        schema_id: "cell.scene-tool-state".into(),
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
    if stored.schema_id != "cell.scene-tool-state" || stored.schema_version != 1 {
        return Err("不支持的偏好版本".into());
    }
    stored.state.validate().map_err(|error| error.to_string())?;
    Ok(stored.state)
}

async fn read_browser_state(
    provider: &ProjectStoreProviderHandle,
    project: ProjectId,
) -> Option<ProjectBrowserViewState> {
    provider
        .read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY)
        .await
        .ok()
        .flatten()
        .and_then(|bytes| decode_browser_state(&bytes))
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
#[path = "project_controller/tests/mod.rs"]
pub(crate) mod tests;

#[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
#[path = "project_controller/blueprint_node_v1_tests.rs"]
mod blueprint_node_v1_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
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
