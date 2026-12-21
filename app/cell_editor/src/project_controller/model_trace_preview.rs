//! Disposable Model viewport Trace input on the existing Session and shared Recipe factory.
//! Inputs are revisioned and qualified against the current Session.
use super::read_tasks::ReadTaskControl;
use super::*;
use crate::render_recipe_input::{
    FrozenRecipeInput, RecipeInputRequest, derive_model_preview_pose, derive_recipe_input,
    freeze_model_preview_input, model_preview_control_upper_bytes,
};
use crate::trace_recipe_input::{
    TraceRecipeBudget, TraceRecipeInput, build_model_trace_preview_input, derive_trace_recipe_input,
};
use asset_preview::model_data::ModelTracePose;
use asset_preview::model_lighting::ModelEnvironment;
use asset_preview::render_recipe_data::{
    RecipePreviewBaseline, RecipePreviewEnvironmentKey, RecipePreviewKey,
};
use asset_preview::render_recipe_inspector::{
    RecipeAuthorVersion, RecipeCandidateKind, RecipeViewLease,
};
use asset_preview::trace_recipe_data::TraceRecipePreviewData;
use cell_3d::{asset::AssetRef, render_recipe::*};
use cell_project::{ProjectEditCursor, ProjectRevision};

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
    environment: Option<Arc<ModelEnvironment>>,
}
struct Reply(
    Scope,
    Wanted,
    u64,
    Result<
        (
            Arc<FrozenRecipeInput>,
            Arc<TraceRecipePreviewData>,
            Option<Arc<TraceRecipeInput>>,
        ),
        ProjectSessionPortError,
    >,
);
/// The immutable-phase identity of a Trace candidate. Camera, output size, exposure,
/// sampling and trace controls are deliberately excluded: they never alter the
/// frozen model, pose, stage, lighting or prepared acceleration structure.
fn same_phase(a: &Wanted, b: &Wanted) -> bool {
    let env = |w: &Wanted| w.environment.as_ref().map(|e| e.prepared().digest());
    a.asset == b.asset
        && a.pose == b.pose
        && a.parameters.stage == b.parameters.stage
        && a.parameters.lighting == b.parameters.lighting
        && a.parameters.material_overrides == b.parameters.material_overrides
        && env(a) == env(b)
}
fn model_definition(asset: AssetId, p: &RenderRecipeParameters) -> AuthorRecipeDefinition {
    AuthorRecipeDefinition {
        source: RecipeSource::Model {
            model: AssetRef {
                asset,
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
    }
}
/// Small-parameter derivation on an exact, still-authorized frozen phase. Any refusal
/// (budget, drift, capability) returns None so the caller performs the original cold
/// build, which owns the user-visible error.
fn derive_model_trace(
    scope: &Scope,
    previous: &Arc<TraceRecipeInput>,
    wanted: &Wanted,
    cache: &Arc<scene_editor::resource_cache::ResourceCache>,
    context: &cell_storage::OperationContext,
    additional: u64,
    cancelled: &dyn Fn() -> bool,
) -> Option<Arc<TraceRecipeInput>> {
    let source = derive_recipe_input(
        &scope.session,
        previous.source().author_key(),
        Arc::new(model_definition(wanted.asset, &wanted.parameters)),
        cache,
        previous.source(),
        context,
    )
    .ok()?;
    if !previous.can_derive_runtime_config(&source).ok()? {
        return None;
    }
    derive_trace_recipe_input(
        Arc::new(source),
        previous,
        TraceRecipeBudget {
            additional_old_trace_bytes: additional,
            ..Default::default()
        },
        cancelled,
    )
    .ok()
    .map(Arc::new)
}
/// Weak identity only: the live front owner, not Host, keeps the prepared scene resident.
struct Previous {
    scope: Scope,
    wanted: Wanted,
    input: std::sync::Weak<TraceRecipeInput>,
}
pub(super) struct ModelTraceState {
    tasks: ProjectTaskHost<Reply>,
    control: ReadTaskControl,
    enabled: bool,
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
    previous: Option<Previous>,
}
impl Default for ModelTraceState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            control: Default::default(),
            enabled: false,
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
            previous: None,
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
        self.external = 0;
        self.external_owners.clear();
        self.raster_bytes = 0;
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
        self.previous = None;
    }
    /// Same immutable phase, new view parameters: cancel in-flight work and drop the
    /// stale candidate, but keep the derivation seed.
    fn retarget(&mut self, wanted: Wanted) {
        self.control.cancel();
        self.wanted = Some(wanted);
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
        // A pending Model/Trace reader owns the lane before any Session metadata query.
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
        !self.previews.model_traces.tasks.is_pending()
            && self.read_metadata_admitted(super::read_tasks::ReadLane::Model)
            && self
                .previews.model_traces
                .retry
                .is_none_or(|at| Instant::now() >= at)
    }
    pub(crate) fn set_model_preview_ray_tracing_enabled(&mut self, enabled: bool) -> bool {
        if self.previews.model_traces.enabled == enabled {
            return false;
        }
        self.previews.model_traces.enabled = enabled;
        self.previews.model_traces.clear();
        log::debug!(target: "cell_editor::model_trace", "Model preview ray tracing enabled={enabled}");
        true
    }
    pub(crate) fn model_trace_enabled(&self) -> Result<Option<bool>, String> {
        Ok(Some(self.previews.model_traces.enabled))
    }
    pub(crate) fn request_model_trace_preview(
        &mut self,
        asset: AssetId,
        parameters: &RenderRecipeParameters,
        pose: &ModelTracePose,
        generation: u64,
        environment: Option<&Arc<ModelEnvironment>>,
    ) -> bool {
        if !self.previews.model_traces.enabled || self.active_document() != Some((asset, EditorKind::Model))
        {
            self.previews.model_traces.clear();
            return false;
        }
        let wanted = Wanted {
            asset,
            parameters: parameters.clone(),
            pose: pose.clone(),
            generation,
            environment: environment.cloned(),
        };
        if self.previews.model_traces.wanted.as_ref() != Some(&wanted) {
            if self
                .previews.model_traces
                .wanted
                .as_ref()
                .is_some_and(|old| same_phase(old, &wanted))
            {
                self.previews.model_traces.retarget(wanted);
            } else {
                self.previews.model_traces.clear();
                self.previews.model_traces.wanted = Some(wanted);
            }
        }
        self.start_model_trace_preview()
    }
    pub(crate) fn clear_model_trace_preview(&mut self, asset: AssetId) {
        if self
            .previews.model_traces
            .wanted
            .as_ref()
            .is_some_and(|w| w.asset == asset)
        {
            self.previews.model_traces.clear();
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
            self.previews.model_traces.data.as_ref().is_some_and(|data| {
                owners
                    .iter()
                    .any(|owner| owner.as_ptr() == Arc::as_ptr(data))
            })
        };
        let overlap_changed =
            includes_current(&owners) != includes_current(&self.previews.model_traces.external_owners);
        // Keep the fresh exact identities even when replacing a foreign peer of
        // the same size. Only changed bytes/current-DTO overlap affect admission.
        self.previews.model_traces.external_owners = owners;
        if self.previews.model_traces.external == bytes && !overlap_changed {
            return false;
        }
        self.previews.model_traces.external = bytes;
        match self.previews.model_traces.budget_generation.checked_add(1) {
            Some(next) => self.previews.model_traces.budget_generation = next,
            None => {
                self.previews.model_traces.clear();
                self.previews.model_traces.error = Some("模型光追预算代次溢出".into());
                return true;
            }
        }
        if let Some(data) = &self.previews.model_traces.data {
            let owned = data.retained_owned_cpu_upper_bytes();
            let overlap = if self
                .previews.model_traces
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
                .and_then(|n| n.checked_add(self.previews.model_traces.raster_bytes))
                .is_some_and(|n| n <= 512 * 1024 * 1024);
            if admitted {
                if let Some((_, _, generation)) = &mut self.previews.model_traces.attempted {
                    *generation = self.previews.model_traces.budget_generation;
                }
                self.previews.model_traces.error = None;
                return true;
            }
            self.previews.model_traces.data = None;
            self.previews.model_traces.source = None;
            self.previews.model_traces.previous = None;
            self.previews.model_traces.error = Some("模型光追 CPU 预算超过 512 MiB".into());
        }
        self.previews.model_traces.control.cancel();
        self.previews.model_traces.attempted = None;
        true
    }

    fn start_model_trace_preview(&mut self) -> bool {
        let Some(wanted) = self.previews.model_traces.wanted.clone() else {
            return false;
        };
        if !self.previews.model_traces.enabled || !self.model_trace_admitted() {
            return false;
        }
        self.previews.model_traces.retry = None;
        let scope = match self.model_trace_scope() {
            Ok(scope) => scope,
            Err(error) if transient(&error) => {
                self.previews.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
                return false;
            }
            Err(_) => return false,
        };
        let budget_generation = self.previews.model_traces.budget_generation;
        if let Some((attempt, candidate, budget)) = &self.previews.model_traces.attempted {
            if !attempt.same(&scope) {
                self.previews.model_traces.data = None;
                self.previews.model_traces.source = None;
                self.previews.model_traces.source_requested = false;
                self.previews.model_traces.attempted = None;
                self.previews.model_traces.error = None;
            } else if candidate == &wanted && *budget == budget_generation {
                return false;
            }
        }
        let Some(model) = self.model_preview_data(wanted.asset) else {
            if !self.previews.model_previews.read_in_flight() {
                if !self.previews.model_traces.source_requested {
                    // A project publication can retire the raster DTO's revision while
                    // retaining the same asset interest. Explicitly refresh once;
                    // the normal reader still owns its bounded Busy retry policy.
                    self.previews.model_traces.source_requested = true;
                    self.retry_model_preview(wanted.asset);
                } else if let Some(error) =
                    self.model_preview_error(wanted.asset).map(str::to_owned)
                {
                    self.previews.model_traces.error = Some(error);
                    self.previews.model_traces.attempted = Some((scope, wanted, budget_generation));
                }
            }
            return false;
        };
        let ModelPreviewData::Mesh {
            snapshot,
            animations,
        } = model.as_ref()
        else {
            self.previews.model_traces.error =
                Some("模型光追支持 Mesh 的静止或暂停节点姿态；高斯、效果和 Prefab 暂不支持".into());
            self.previews.model_traces.attempted = Some((scope, wanted, budget_generation));
            return false;
        };
        if !wanted.pose.time.is_finite() || wanted.pose.time < 0. {
            self.previews.model_traces.error = Some("动画暂停时刻必须是有限非负时间".into());
            return false;
        }
        let animation = match wanted.pose.clip {
            Some(version) => match animations.iter().find(|a| a.version == version) {
                Some(animation) if wanted.pose.time <= animation.clip.clip.duration => {
                    Some(animation.clone())
                }
                _ => {
                    self.previews.model_traces.error =
                        Some("暂停姿态片段未绑定当前模型，或时间超出片段范围".into());
                    self.previews.model_traces.attempted = Some((scope, wanted, budget_generation));
                    return false;
                }
            },
            None => None,
        };
        if let Err(error) = wanted.parameters.validate() {
            self.previews.model_traces.error = Some(error.into());
            return false;
        }
        if !wanted.parameters.material_overrides.is_empty() {
            self.previews.model_traces.error = Some("模型光追不接受临时材质覆盖".into());
            return false;
        }
        let raster_bytes = match model_preview_control_upper_bytes(
            animations,
            &wanted.pose,
            wanted.environment.as_deref(),
        ) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.previews.model_traces.error = Some(error.to_string());
                return false;
            }
        };
        self.previews.model_traces.raster_bytes = raster_bytes;
        // Host-only old DTO/source owners are synchronously released below,
        // before the worker can allocate. A front/producer owner remains charged
        // in external; charging the dropped Host owner would count a phantom copy.
        let Some(additional) = self.previews.model_traces.external.checked_add(raster_bytes) else {
            self.previews.model_traces.error = Some("模型光追 CPU 预算溢出".into());
            return false;
        };
        let snapshot_root = snapshot.root;
        let raster_keepalive = snapshot.clone();
        let cache = self.resource_cache.clone();
        // Only a still-live front owner can seed a derivation; Host never keeps the
        // prepared scene alive by itself, so the 512 MiB accounting stays honest.
        let previous = self
            .previews.model_traces
            .previous
            .take()
            .filter(|p| p.scope.same(&scope) && same_phase(&p.wanted, &wanted))
            .and_then(|p| p.input.upgrade());
        let context = self
            .previews.model_traces
            .control
            .begin(cell_storage::OperationPriority::Normal);
        self.previews.model_traces.data = None;
        self.previews.model_traces.source = None;
        self.previews.model_traces.error = None;
        self.previews.model_traces.attempted = Some((scope.clone(), wanted.clone(), budget_generation));
        match self.previews.model_traces.tasks.dispatch(move || async move {
            let result = async {
                verify_scope(&scope)?;
                let cancelled = || context.check(0).is_err();
                // Camera, output size, exposure and sampling controls do not change the
                // frozen model, pose, stage, lighting or prepared BVH. Derive from the
                // live front instead of re-reading, copying and rebuilding everything.
                let fast = previous.as_ref().and_then(|previous| {
                    derive_model_trace(
                        &scope, previous, &wanted, &cache, &context, additional, &cancelled,
                    )
                });
                let input = match fast {
                    Some(input) => input,
                    None => {
                        drop(previous);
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
                        let source = freeze_model_preview_input(
                            &scope.session,
                            RecipeInputRequest {
                                project: scope.project,
                                asset: wanted.asset,
                                project_revision: scope.revision,
                                author_revision,
                                author_cursor: scope.cursor,
                                definition: model_definition(wanted.asset, &wanted.parameters),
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
                        Arc::new(
                            build_model_trace_preview_input(
                                Arc::new(source),
                                wanted.environment.as_deref(),
                                TraceRecipeBudget {
                                    additional_old_trace_bytes: additional,
                                    ..Default::default()
                                },
                                &cancelled,
                            )
                            .map_err(|e| {
                                port_error(ProjectSessionErrorCode::Unsupported, e.to_string())
                            })?,
                        )
                    }
                };
                let a = input.source().author_key();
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
                    model: input.source().model().root,
                    environment: wanted
                        .environment
                        .as_ref()
                        .map_or(RecipePreviewEnvironmentKey::BuiltinNeutral, |env| {
                            RecipePreviewEnvironmentKey::ModelViewport(env.prepared().digest())
                        }),
                };
                let data = input
                    .preview_data(key)
                    .map_err(|e| port_error(ProjectSessionErrorCode::Unsupported, e))?;
                verify_scope(&scope)?;
                Ok((input.source().clone(), data, Some(input)))
            }
            .await;
            Reply(scope, wanted, budget_generation, result)
        }) {
            Ok(ProjectTaskDispatch::Pending) => true,
            _ => {
                self.previews.model_traces.control.finish();
                self.previews.model_traces.error = Some("模型光追输入任务无法启动".into());
                false
            }
        }
    }
    pub(super) fn service_model_trace_preview(&mut self) -> Option<ProjectControllerOutcome> {
        let active = self.active_document();
        if !self.previews.model_traces.enabled
            || !matches!(active, Some((_, EditorKind::Model)))
            || self.has_pending_operation()
            || self
                .previews.model_traces
                .wanted
                .as_ref()
                .is_some_and(|w| active != Some((w.asset, EditorKind::Model)))
        {
            self.previews.model_traces.clear();
        }
        let Some(reply) = self.previews.model_traces.tasks.poll() else {
            self.start_model_trace_preview();
            return None;
        };
        if self.previews.model_traces.control.finish() {
            self.previews.model_traces.attempted = None;
            return Some(outcome("模型光追取消回执已消费"));
        }
        let Reply(scope, wanted, generation, result) = match reply {
            Ok(reply) => reply,
            Err(error) => {
                self.previews.model_traces.error = Some(error.to_string());
                return Some(outcome("模型光追任务回执已消费"));
            }
        };
        if self.model_trace_scope().is_ok_and(|now| scope.same(&now))
            && self.previews.model_traces.wanted.as_ref() == Some(&wanted)
            && generation == self.previews.model_traces.budget_generation
        {
            match result {
                Ok((source, data, input)) => {
                    self.previews.model_traces.previous = input.map(|input| Previous {
                        scope: scope.clone(),
                        wanted: wanted.clone(),
                        input: Arc::downgrade(&input),
                    });
                    log::debug!(
                        target: "cell_editor::model_trace",
                        "Model preview ray tracing input ready asset={} generation={}",
                        wanted.asset,
                        wanted.generation
                    );
                    self.previews.model_traces.source = Some(source);
                    self.previews.model_traces.data = Some(data);
                    self.previews.model_traces.error = None;
                }
                Err(e) if transient(&e) => {
                    self.previews.model_traces.attempted = None;
                    self.previews.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
                }
                Err(e) => self.previews.model_traces.error = Some(e.to_string()),
            }
        } else {
            self.previews.model_traces.attempted = None;
            self.previews.model_traces.retry = Some(Instant::now() + Duration::from_millis(100));
        }
        Some(outcome("模型光追输入回执已消费"))
    }
    pub(crate) fn model_trace_preview_data(
        &self,
        asset: AssetId,
    ) -> Option<Arc<TraceRecipePreviewData>> {
        if !self.previews.model_traces.enabled || self.active_document() != Some((asset, EditorKind::Model))
        {
            return None;
        }
        let scope = self.model_trace_scope().ok()?;
        let (attempt, wanted, budget_generation) = self.previews.model_traces.attempted.as_ref()?;
        if self.previews.model_traces.wanted.as_ref() != Some(wanted)
            || *budget_generation != self.previews.model_traces.budget_generation
        {
            return None;
        }
        if wanted.asset != asset || !attempt.same(&scope) {
            return None;
        }
        let data = self.previews.model_traces.data.as_ref()?;
        scope
            .session
            .authorize_asset_views(
                scope.project,
                self.previews.model_traces.source.as_ref()?.view_asset_ids(),
                scope.revision,
            )
            .ok()?;
        Some(data.clone())
    }
    pub(crate) fn model_trace_preview_error(&self, asset: AssetId) -> Option<&str> {
        self.previews.model_traces
            .wanted
            .as_ref()
            .filter(|w| w.asset == asset)?;
        self.previews.model_traces.error.as_deref()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "model_trace_preview_tests.rs"]
mod tests;
