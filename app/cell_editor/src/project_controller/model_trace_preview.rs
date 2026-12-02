//! Disposable Model viewport Trace input on the existing Session and shared Recipe factory.
//! Settings/read receipts are revisioned; no author Recipe or renderer is created here.
use super::read_tasks::ReadTaskControl;
use super::*;
use crate::render_recipe_input::{
    FrozenRecipeInput, RecipeInputRequest, derive_model_preview_pose, freeze_model_preview_input,
    model_preview_control_upper_bytes,
};
use crate::trace_recipe_input::{TraceRecipeBudget, build_model_trace_preview_input};
use asset_preview::model_data::{ModelTraceActivation, ModelTracePose};
use asset_preview::model_lighting::ModelEnvironment;
use asset_preview::render_recipe_data::{
    RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey,
};
use asset_preview::render_recipe_inspector::{
    RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease,
};
use asset_preview::trace_recipe_data::TraceRecipePreviewData;
use cell_3d::{asset::AssetRef, render_recipe::*};
use cell_project::{ProjectEditCursor, ProjectRevision, ProjectSettingsQuery};

#[derive(Clone)]
struct Scope {
    session: ProjectSessionHandle,
    project: ProjectId,
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    binding: u64,
}
impl Scope {
    fn same(&self, other: &Self) -> bool {
        ProjectSessionHandle::ptr_eq(&self.session, &other.session)
            && self.project == other.project
            && self.revision == other.revision
            && self.cursor == other.cursor
            && self.binding == other.binding
    }
}
#[derive(Clone, PartialEq)]
struct Wanted {
    asset: AssetId,
    parameters: RenderRecipeParameters,
    pose: ModelTracePose,
    generation: u64,
    activation: ModelTraceActivation,
    environment: Option<Arc<ModelEnvironment>>,
}
enum Reply {
    Settings(Scope, Result<bool, ProjectSessionPortError>),
    Input(
        Scope,
        Wanted,
        u64,
        Result<(Arc<FrozenRecipeInput>, Arc<TraceRecipePreviewData>), ProjectSessionPortError>,
    ),
}
pub(super) struct ModelTraceState {
    tasks: ProjectTaskHost<Reply>,
    control: ReadTaskControl,
    settings: Option<(Scope, Result<bool, String>)>,
    reading_scope: Option<Scope>,
    wanted: Option<Wanted>,
    source_requested: bool,
    attempted: Option<(Scope, Wanted, u64)>,
    data: Option<Arc<TraceRecipePreviewData>>,
    source: Option<Arc<FrozenRecipeInput>>,
    error: Option<String>,
    external: u64,
    external_owners: Vec<std::sync::Weak<TraceRecipePreviewData>>,
    raster_bytes: u64,
    budget_generation: u64,
    retry: Option<Instant>,
}
impl Default for ModelTraceState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            control: Default::default(),
            settings: None,
            reading_scope: None,
            wanted: None,
            source_requested: false,
            attempted: None,
            data: None,
            source: None,
            error: None,
            external: 0,
            external_owners: Vec::new(),
            raster_bytes: 0,
            budget_generation: 0,
            retry: None,
        }
    }
}
impl ModelTraceState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn read_in_flight(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending() || self.retry.is_some()
    }
    pub(super) fn cancel_work(&self) {
        self.control.cancel();
    }
    pub(super) fn reset(&mut self) {
        self.clear();
        self.settings = None;
        self.external = 0;
        self.external_owners.clear();
        self.raster_bytes = 0;
        // An in-flight reading_scope/task still owns its receipt until drained.
    }
    pub(super) fn clear(&mut self) {
        self.control.cancel();
        self.wanted = None;
        self.source_requested = false;
        self.data = None;
        self.source = None;
        self.attempted = None;
        self.error = None;
        self.retry = None;
    }
}
fn port_error(code: ProjectSessionErrorCode, text: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "model Trace preview", text)
}
fn transient(error: &ProjectSessionPortError) -> bool {
    matches!(
        error.code(),
        ProjectSessionErrorCode::Busy
            | ProjectSessionErrorCode::RevisionConflict
            | ProjectSessionErrorCode::Cancelled
    )
}
fn verify_scope(scope: &Scope) -> Result<(), ProjectSessionPortError> {
    let snapshot = scope.session.current_explorer_snapshot()?;
    if snapshot.project_id != scope.project
        || snapshot.generation != scope.revision.value()
        || scope.session.author_cursor()? != scope.cursor
    {
        return Err(port_error(
            ProjectSessionErrorCode::RevisionConflict,
            "模型光追项目版本或作者状态已改变",
        ));
    }
    Ok(())
}
impl ProjectController {
    fn model_trace_scope(&self) -> Result<Scope, ProjectSessionPortError> {
        // This must precede every Session metadata query, including cached-setting
        // and display qualification. A pending Model/Trace reader owns the lane.
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Model) {
            return Err(port_error(
                ProjectSessionErrorCode::Busy,
                "等待当前资源读取回执",
            ));
        }
        let session = self
            .session
            .clone()
            .ok_or_else(|| port_error(ProjectSessionErrorCode::InvalidTarget, "请先打开项目"))?;
        let cursor = session.author_cursor()?;
        let snapshot = session.current_explorer_snapshot()?;
        let scope = Scope {
            project: session.manifest().project_id,
            revision: ProjectRevision::new(snapshot.generation),
            session,
            cursor,
            binding: self.session_binding_generation,
        };
        verify_scope(&scope)?;
        Ok(scope)
    }
    fn model_trace_admitted(&self) -> bool {
        !self.model_traces.tasks.is_pending()
            && self.read_metadata_admitted(super::read_tasks::ReadLane::Model)
            && self
                .model_traces
                .retry
                .is_none_or(|at| Instant::now() >= at)
    }
    pub(crate) fn model_trace_enabled(&mut self) -> Result<Option<bool>, String> {
        if !self.read_metadata_admitted(super::read_tasks::ReadLane::Model) {
            return Ok(None);
        }
        let scope = match self.model_trace_scope() {
            Ok(scope) => scope,
            Err(error) if transient(&error) => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if let Some((old, value)) = &self.model_traces.settings {
            if old.same(&scope) {
                return value.clone().map(Some);
            }
        }
        // A stale enabled projection must never authorize a new Job or old image.
        self.model_traces.data = None;
        self.model_traces.source = None;
        self.model_traces.source_requested = false;
        self.model_traces.attempted = None;
        if self
            .model_traces
            .reading_scope
            .as_ref()
            .is_some_and(|old| old.same(&scope))
        {
            return Ok(None);
        }
        self.model_traces.control.cancel();
        if !self.model_trace_admitted() {
            return Ok(None);
        }
        self.model_traces.retry = None;
        let context = self
            .model_traces
            .control
            .begin(cell_storage::OperationPriority::Normal);
        self.model_traces.reading_scope = Some(scope.clone());
        let worker = scope.clone();
        if self
            .model_traces
            .tasks
            .dispatch(move || async move {
                let result = async {
                    context.check(0).map_err(|e| {
                        port_error(ProjectSessionErrorCode::Cancelled, e.to_string())
                    })?;
                    let value = worker
                        .session
                        .query_project_settings(ProjectSettingsQuery {
                            project: worker.project,
                            expected_revision: worker.revision,
                        })
                        .await?;
                    verify_scope(&worker)?;
                    if value.project != worker.project || value.revision != worker.revision {
                        return Err(port_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            "项目设置读取身份已改变",
                        ));
                    }
                    Ok(value.settings.raytracing_enabled)
                }
                .await;
                Reply::Settings(worker, result)
            })
            .is_err()
        {
            self.model_traces.control.finish();
            return Err("模型光追设置读取无法启动".into());
        }
        Ok(None)
    }
    pub(crate) fn request_model_trace_preview(
        &mut self,
        asset: AssetId,
        parameters: &RenderRecipeParameters,
        pose: &ModelTracePose,
        generation: u64,
        activation: ModelTraceActivation,
        environment: Option<&Arc<ModelEnvironment>>,
    ) -> bool {
        if self.active_document() != Some((asset, EditorKind::Model)) {
            self.model_traces.clear();
            return false;
        }
        let wanted = Wanted {
            asset,
            parameters: parameters.clone(),
            pose: pose.clone(),
            generation,
            activation,
            environment: environment.cloned(),
        };
        if self.model_traces.wanted.as_ref() != Some(&wanted) {
            self.model_traces.clear();
            self.model_traces.wanted = Some(wanted);
        }
        self.start_model_trace_preview()
    }
    pub(crate) fn clear_model_trace_preview(&mut self, asset: AssetId) {
        if self
            .model_traces
            .wanted
            .as_ref()
            .is_some_and(|w| w.asset == asset)
        {
            self.model_traces.clear();
        }
    }
    pub(crate) fn set_model_trace_external_cpu_bytes(&mut self, bytes: u64) {
        self.set_model_trace_cpu_residency(bytes, &[]);
    }
    /// Identity evidence only; Weak entries never keep frontend owners alive.
    /// A cold factory still charges the complete external peak as old owners.
    pub(crate) fn set_model_trace_cpu_residency(
        &mut self,
        bytes: u64,
        inputs: &[Arc<TraceRecipePreviewData>],
    ) -> bool {
        let mut owners = inputs.iter().map(Arc::downgrade).collect::<Vec<_>>();
        owners.sort_unstable_by_key(|owner| owner.as_ptr() as usize);
        owners.dedup_by(|a, b| std::sync::Weak::ptr_eq(a, b));
        let includes_current = |owners: &[std::sync::Weak<TraceRecipePreviewData>]| {
            self.model_traces.data.as_ref().is_some_and(|data| {
                owners
                    .iter()
                    .any(|owner| owner.as_ptr() == Arc::as_ptr(data))
            })
        };
        let overlap_changed =
            includes_current(&owners) != includes_current(&self.model_traces.external_owners);
        // Keep the fresh exact identities even when replacing a foreign peer of
        // the same size. Only changed bytes/current-DTO overlap affect admission.
        self.model_traces.external_owners = owners;
        if self.model_traces.external == bytes && !overlap_changed {
            return false;
        }
        self.model_traces.external = bytes;
        match self.model_traces.budget_generation.checked_add(1) {
            Some(next) => self.model_traces.budget_generation = next,
            None => {
                self.model_traces.clear();
                self.model_traces.error = Some("模型光追预算代次溢出".into());
                return true;
            }
        }
        if let Some(data) = &self.model_traces.data {
            let owned = data.retained_owned_cpu_upper_bytes();
            let overlap = if self
                .model_traces
                .external_owners
                .iter()
                .any(|owner| owner.as_ptr() == Arc::as_ptr(data))
            {
                owned
            } else {
                0
            };
            let admitted = bytes
                .checked_sub(overlap)
                .and_then(|external| owned.checked_add(external))
                .and_then(|n| n.checked_add(self.model_traces.raster_bytes))
                .is_some_and(|n| n <= 512 * 1024 * 1024);
            if admitted {
                if let Some((_, _, generation)) = &mut self.model_traces.attempted {
                    *generation = self.model_traces.budget_generation;
                }
                self.model_traces.error = None;
                return true;
            }
            self.model_traces.data = None;
            self.model_traces.source = None;
            self.model_traces.error = Some("模型光追 CPU 预算超过 512 MiB".into());
        }
        self.model_traces.control.cancel();
        self.model_traces.attempted = None;
        true
    }

    fn start_model_trace_preview(&mut self) -> bool {
        let Some(wanted) = self.model_traces.wanted.clone() else {
            return false;
        };
        if (wanted.activation == ModelTraceActivation::ProjectDefault
            && !matches!(self.model_trace_enabled(), Ok(Some(true))))
            || !self.model_trace_admitted()
        {
            return false;
        }
        self.model_traces.retry = None;
        let scope = match self.model_trace_scope() {
            Ok(s) => s,
            Err(_) => return false,
        };
        let budget_generation = self.model_traces.budget_generation;
        if self
            .model_traces
            .attempted
            .as_ref()
            .is_some_and(|(s, w, b)| s.same(&scope) && w == &wanted && *b == budget_generation)
        {
            return false;
        }
        let Some(model) = self.model_preview_data(wanted.asset) else {
            if !self.model_previews.read_in_flight() {
                if !self.model_traces.source_requested {
                    // A settings publication can retire the raster DTO's PR while
                    // retaining the same asset interest. Explicitly refresh once;
                    // the normal reader still owns its bounded Busy retry policy.
                    self.model_traces.source_requested = true;
                    self.retry_model_preview(wanted.asset);
                } else if let Some(error) =
                    self.model_preview_error(wanted.asset).map(str::to_owned)
                {
                    self.model_traces.error = Some(error);
                    self.model_traces.attempted = Some((scope, wanted, budget_generation));
                }
            }
            return false;
        };
        let ModelPreviewData::Mesh {
            snapshot,
            animations,
        } = model.as_ref()
        else {
            self.model_traces.error =
                Some("模型光追支持 Mesh 的静止或暂停节点姿态；高斯、效果和 Prefab 暂不支持".into());
            self.model_traces.attempted = Some((scope, wanted, budget_generation));
            return false;
        };
        if !wanted.pose.time.is_finite() || wanted.pose.time < 0. {
            self.model_traces.error = Some("动画暂停时刻必须是有限非负时间".into());
            return false;
        }
        let animation = match wanted.pose.clip {
            Some(version) => match animations.iter().find(|a| a.version == version) {
                Some(animation) if wanted.pose.time <= animation.clip.clip.duration => {
                    Some(animation.clone())
                }
                _ => {
                    self.model_traces.error =
                        Some("暂停姿态片段未绑定当前模型，或时间超出片段范围".into());
                    self.model_traces.attempted = Some((scope, wanted, budget_generation));
                    return false;
                }
            },
            None => None,
        };
        if let Err(error) = wanted.parameters.validate() {
            self.model_traces.error = Some(error.into());
            return false;
        }
        if !wanted.parameters.material_overrides.is_empty() {
            self.model_traces.error = Some("模型光追不接受临时材质覆盖".into());
            return false;
        }
        let raster_bytes = match model_preview_control_upper_bytes(
            animations,
            &wanted.pose,
            wanted.environment.as_deref(),
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.model_traces.error = Some(error.to_string());
                return false;
            }
        };
        self.model_traces.raster_bytes = raster_bytes;
        // Host-only old DTO/source owners are synchronously released below,
        // before the worker can allocate. A front/producer owner remains charged
        // in external; charging the dropped Host owner would count a phantom copy.
        let Some(additional) = self.model_traces.external.checked_add(raster_bytes) else {
            self.model_traces.error = Some("模型光追 CPU 预算溢出".into());
            return false;
        };
        let snapshot_root = snapshot.root;
        let raster_keepalive = snapshot.clone();
        let cache = self.resource_cache.clone();
        let context = self
            .model_traces
            .control
            .begin(cell_storage::OperationPriority::Normal);
        self.model_traces.data = None;
        self.model_traces.source = None;
        self.model_traces.error = None;
        self.model_traces.attempted = Some((scope.clone(), wanted.clone(), budget_generation));
        match self.model_traces.tasks.dispatch(move || async move {
            let result = async {
                verify_scope(&scope)?;
                if wanted.activation == ModelTraceActivation::ProjectDefault {
                    let settings = scope
                        .session
                        .query_project_settings(ProjectSettingsQuery {
                            project: scope.project,
                            expected_revision: scope.revision,
                        })
                        .await?;
                    if settings.project != scope.project || settings.revision != scope.revision {
                        return Err(port_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            "模型光追设置读取身份已改变",
                        ));
                    }
                    if !settings.settings.raytracing_enabled {
                        return Err(port_error(
                            ProjectSessionErrorCode::Unsupported,
                            "项目未开启光追",
                        ));
                    }
                }
                let author = scope
                    .session
                    .read_author_document(
                        cell_project::ProjectAuthorDocumentRequest {
                            project: scope.project,
                            asset: wanted.asset,
                            expected_project_revision: scope.revision,
                            max_bytes: 8 * 1024 * 1024,
                        },
                        context.clone(),
                    )
                    .await?;
                let author_revision = author.document.revision;
                drop(author);
                let p = &wanted.parameters;
                let source = freeze_model_preview_input(
                    &scope.session,
                    RecipeInputRequest {
                        project: scope.project,
                        asset: wanted.asset,
                        project_revision: scope.revision,
                        author_revision,
                        author_cursor: scope.cursor,
                        definition: AuthorRecipeDefinition {
                            source: RecipeSource::Model {
                                model: AssetRef {
                                    asset: wanted.asset,
                                    revision: None,
                                },
                            },
                            environment: RecipeEnvironment::Builtin {
                                profile: RecipeBuiltinEnvironment::NeutralStudio,
                            },
                            settings: ProjectRecipeSettings {
                                camera: p.camera.clone(),
                                trace: p.trace.clone(),
                                output: p.output.clone(),
                                stage: p.stage.clone(),
                                lighting: p.lighting.clone(),
                            },
                        },
                    },
                    context.clone(),
                    cache,
                    additional,
                    Some(raster_keepalive),
                )
                .await?;
                if source.model().root != snapshot_root {
                    return Err(port_error(
                        ProjectSessionErrorCode::RevisionConflict,
                        "暂停姿态模型基线已改变",
                    ));
                }
                let source = derive_model_preview_pose(
                    source,
                    animation.as_ref(),
                    &wanted.pose,
                    &scope.session,
                    &context,
                    additional,
                )?;
                let a = source.author_key();
                let key = RecipePreviewKey {
                    baseline: RecipePreviewBaseline {
                        author_cursor: a.author_cursor,
                        saved_revision: a.saved_revision,
                        dirty: a.dirty,
                        content_hash: a.content_hash,
                    },
                    version: RecipeAuthorVersion {
                        project: a.project,
                        asset: a.asset,
                        project_revision: a.project_revision,
                        author_revision: a.author_revision,
                    },
                    lease: RecipeViewLease {
                        session_generation: scope.binding,
                        view_generation: wanted.generation,
                    },
                    options_generation: 0,
                    candidate_generation: wanted.generation,
                    kind: RecipeCandidateKind::Draft,
                    model: source.model().root,
                    environment: wanted
                        .environment
                        .as_ref()
                        .map_or(RecipePreviewEnvironmentKey::BuiltinNeutral, |env| {
                            RecipePreviewEnvironmentKey::ModelViewport(env.prepared().digest())
                        }),
                };
                let cancelled = || context.check(0).is_err();
                let input = Arc::new(
                    build_model_trace_preview_input(
                        Arc::new(source),
                        wanted.environment.as_deref(),
                        TraceRecipeBudget {
                            additional_old_trace_bytes: additional,
                            ..Default::default()
                        },
                        &cancelled,
                    )
                    .map_err(|e| port_error(ProjectSessionErrorCode::Unsupported, e.to_string()))?,
                );
                let data = input
                    .preview_data(key)
                    .map_err(|e| port_error(ProjectSessionErrorCode::Unsupported, e))?;
                verify_scope(&scope)?;
                Ok((input.source().clone(), data))
            }
            .await;
            Reply::Input(scope, wanted, budget_generation, result)
        }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            _ => {
                self.model_traces.control.finish();
                self.model_traces.error = Some("模型光追输入任务无法启动".into());
                false
            }
        }
    }
    pub(super) fn service_model_trace_preview(&mut self) -> Option<ProjectControllerOutcome> {
        let active_model = matches!(self.active_document(), Some((_, EditorKind::Model)));
        if !active_model
            || self.has_pending_operation()
            || self
                .model_traces
                .wanted
                .as_ref()
                .is_some_and(|w| self.active_document() != Some((w.asset, EditorKind::Model)))
        {
            self.model_traces.clear();
        }
        let Some(reply) = self.model_traces.tasks.poll() else {
            // The first settings read precedes any Trace intent. Keep this
            // phase driven by the Host after a transient qualification failure,
            // even when no further UI input requests another document sync.
            if active_model
                && !self.has_pending_operation()
                && self.model_traces.wanted.is_none()
                && (self.model_traces.settings.is_none() || self.model_traces.retry.is_some())
                && self
                    .model_traces
                    .retry
                    .is_none_or(|due| Instant::now() >= due)
            {
                match self.model_trace_enabled() {
                    Ok(Some(_)) | Err(_) => self.model_traces.retry = None,
                    Ok(None) if !self.model_traces.tasks.is_pending() => {
                        self.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
                    }
                    Ok(None) => {}
                }
            }
            self.start_model_trace_preview();
            return None;
        };
        self.model_traces.reading_scope = None;
        let cancelled = self.model_traces.control.finish();
        let reply = match reply {
            Ok(r) => r,
            Err(e) => {
                self.model_traces.error = Some(e.to_string());
                return Some(outcome("模型光追任务回执已消费"));
            }
        };
        if cancelled {
            self.model_traces.attempted = None;
            return Some(outcome("模型光追取消回执已消费"));
        }
        match reply {
            Reply::Settings(scope, result) => {
                let current = self.model_trace_scope();
                if current.as_ref().is_ok_and(|now| scope.same(now)) {
                    self.model_traces.retry = None;
                    match result {
                        Err(e) if transient(&e) => {
                            self.model_traces.retry =
                                Some(Instant::now() + Duration::from_millis(100))
                        }
                        value => {
                            self.model_traces.settings =
                                Some((scope, value.map_err(|e| e.to_string())))
                        }
                    }
                } else if active_model
                    && !self.has_pending_operation()
                    && (current.is_ok() || current.as_ref().is_err_and(|e| transient(e)))
                {
                    // Never install a stale candidate. Re-query the current
                    // active source after the competing read has retired.
                    self.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
                }
            }
            Reply::Input(scope, wanted, generation, result) => {
                if self.model_trace_scope().is_ok_and(|now| scope.same(&now))
                    && self.model_traces.wanted.as_ref() == Some(&wanted)
                    && generation == self.model_traces.budget_generation
                {
                    match result {
                        Ok((source, data)) => {
                            self.model_traces.source = Some(source);
                            self.model_traces.data = Some(data);
                            self.model_traces.error = None;
                        }
                        Err(e) if transient(&e) => {
                            self.model_traces.attempted = None;
                            self.model_traces.retry =
                                Some(Instant::now() + Duration::from_millis(100));
                        }
                        Err(e) => self.model_traces.error = Some(e.to_string()),
                    }
                } else {
                    self.model_traces.attempted = None;
                    self.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
                }
            }
        }
        Some(outcome("模型光追输入回执已消费"))
    }
    pub(crate) fn model_trace_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<TraceRecipePreviewData>> {
        if self.has_pending_operation()
            || self.active_document() != Some((asset, EditorKind::Model))
        {
            return None;
        }
        let scope = self.model_trace_scope().ok()?;
        let (attempt, wanted, budget_generation) = self.model_traces.attempted.as_ref()?;
        if (wanted.activation == ModelTraceActivation::ProjectDefault
            && !self
                .model_traces
                .settings
                .as_ref()
                .is_some_and(|(settings, enabled)| {
                    settings.same(&scope) && matches!(enabled, Ok(true))
                }))
            || self.model_traces.wanted.as_ref() != Some(wanted)
            || *budget_generation != self.model_traces.budget_generation
        {
            return None;
        }
        if wanted.asset != asset || !attempt.same(&scope) {
            return None;
        }
        let data = self.model_traces.data.as_ref()?;
        scope
            .session
            .authorize_asset_views(
                scope.project,
                self.model_traces.source.as_ref()?.view_asset_ids(),
                scope.revision,
            )
            .ok()?;
        Some(data.clone())
    }
    pub(crate) fn model_trace_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.model_traces
            .wanted
            .as_ref()
            .filter(|w| w.asset == asset)?;
        self.model_traces.error.as_deref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "model_trace_preview_tests.rs"]
mod tests;
