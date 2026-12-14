//! Disposable scene residency batches. Author commands and descriptor refreshes keep root priority.
use super::scene_read_retry::RetryingSceneReadPort;
use super::*;
use scene_editor::{SceneLoadPlan, SceneLoadProgress, SceneLoadStepBudget, SceneResourceReadiness};
const DEFAULT_BATCH_BYTES: u64 = 16 * 1024 * 1024;
/// Shared Editor/Runtime background step cap. Blob-byte admission and per-blob yield/cancellation
/// remain independent; 64 avoids reauthorizing a large Model after every four tiny/duplicate blobs.
pub(super) const DEFAULT_SCENE_LOAD_OBJECTS: usize = 64;
fn scene_payload_limit() -> u64 {
    if cfg!(target_arch = "wasm32") {
        512 * 1024 * 1024
    } else {
        768 * 1024 * 1024
    }
}
impl ProjectController {
    pub(super) fn cancel_scene_load(&mut self) {
        if let Some(context) = self.scene.load_context.take() {
            context.cancellation.cancel();
        }
        self.scene.load_plan = None;
        self.scene.frozen_load_input = None;
        self.scene.load_batch_bytes = 0;
        self.scene.loading_notice = None;
    }
    pub(super) fn dispatch_scene_load(
        &mut self,
        key: SceneRequestKey,
        session: ProjectSessionHandle,
        revision: cell_project::ProjectRevision,
        demand: cell_3d::display::ResourceDemand,
    ) -> ProjectControllerOutcome {
        if let Some(documents) = session.document_session() {
            let source = match documents.current_open_document(key.scene) {
                Ok(source) => source,
                Err(cause) => return scene_port_outcome(cause),
            };
            if source.working.referenced_assets().is_empty() {
                self.scene.refresh_requested = false;
                self.scene.pending = Some(key);
                self.scene.loading_notice = None;
                let mut read = ReadTaskControl::default();
                let context = read.begin(cell_storage::OperationPriority::High);
                self.scene.pending_read = Some((key, read));
                let result = self.dispatch_task(
                    move || async move {
                        let result = async {
                            let documents = session.document_session().expect("document project");
                            documents.authorize_document_view(source.baseline)?;
                            let snapshot =
                                Arc::new(super::document_project::standalone_scene_projection(
                                    &source,
                                    demand,
                                    false,
                                    &|| context.check(0).is_err(),
                                )?);
                            documents.authorize_document_view(source.baseline)?;
                            Ok(snapshot)
                        }
                        .await;
                        ProjectTaskEvent::SceneSnapshotLoaded { key, result }
                    },
                    "正在读取场景…".into(),
                );
                if result.error_code.is_some() {
                    self.scene.pending_read = None;
                    self.scene.pending = None;
                    self.scene.error = Some(result.status.clone());
                }
                return result;
            }
            let plan = self.scene.load_plan.take();
            let residency_only = plan.is_some();
            self.scene.pending_payload = plan.is_some();
            let previous = self.scene.snapshot.clone();
            let retained = plan
                .is_none()
                .then(|| self.scene.cached_load_plans.get(&key.scene).cloned())
                .flatten();
            let cached_input = self
                .scene
                .frozen_load_input
                .as_ref()
                .filter(|(k, _)| *k == key)
                .map(|(_, input)| input.clone());
            let cache = self.resource_cache.clone();
            let mut read = ReadTaskControl::default();
            let context = if plan.is_some() && self.scene.load_context.is_some() {
                read.attach(self.scene.load_context.clone().unwrap())
            } else {
                let context = read.begin(cell_storage::OperationPriority::High);
                self.scene.load_context = Some(context.clone());
                self.scene.load_batch_bytes = DEFAULT_BATCH_BYTES;
                context
            };
            let budget = SceneLoadStepBudget {
                max_payload_bytes: self
                    .scene
                    .load_batch_bytes
                    .max(DEFAULT_BATCH_BYTES)
                    .min(scene_payload_limit()),
                max_objects: DEFAULT_SCENE_LOAD_OBJECTS,
            };
            self.scene.refresh_requested = false;
            self.scene.pending = Some(key);
            self.scene.pending_read = Some((key, read));
            let baseline = source.baseline;
            let mut result = self.dispatch_task(
                move || async move {
                    let outcome = async {
                        let documents = session.document_session().expect("document project");
                        documents.authorize_document_view(baseline)?;
                        let input = match cached_input {
                            Some(input) => input,
                            None => Arc::new(
                                crate::run_input::resolve_asset(
                                    session.as_ref(),
                                    key.scene,
                                    revision,
                                    crate::run_input::RunReadPolicy::ConfirmedAuthor,
                                    Default::default(),
                                    context.clone(),
                                )
                                .await?,
                            ),
                        };
                        // A live author preview, unlike an already running Player, must
                        // still own the exact author cursor used to freeze dependencies.
                        let reader = crate::frozen_resource_input::FrozenResourceReader::build(
                            &input,
                            session.as_ref(),
                            input.root,
                            true,
                        )?;
                        let waiting_reader = RetryingSceneReadPort::await_busy(&reader);
                        let (plan, progress) = match plan {
                            Some(mut plan) => {
                                plan.resume(context)?;
                                plan.request_demand(demand)?;
                                let progress = step_scene_plan_while_busy(
                                    &mut plan,
                                    &waiting_reader,
                                    budget,
                                    previous.as_deref(),
                                )
                                .await?;
                                (plan, progress)
                            }
                            None => {
                                let mut plan = SceneLoadPlan::describe_with_reader(
                                    &waiting_reader,
                                    input.root.asset,
                                    scene_editor::SceneSnapshotRequest {
                                        project: input.project,
                                        revision: input.project_revision,
                                        limits: SceneSnapshotLimits {
                                            max_resource_bytes: scene_payload_limit(),
                                            ..Default::default()
                                        },
                                        context,
                                    },
                                    demand,
                                    Some(cache),
                                )
                                .await?;
                                if let Some(previous) = &retained {
                                    plan.request_demand(previous.snapshot().demand)?;
                                    plan.reuse_residency(previous);
                                }
                                let pending = plan
                                    .snapshot()
                                    .readiness
                                    .values()
                                    .filter(|v| matches!(v, SceneResourceReadiness::Pending))
                                    .count();
                                let progress = SceneLoadProgress {
                                    pending_resources: pending,
                                    complete: plan.is_complete(),
                                    ..Default::default()
                                };
                                (plan, progress)
                            }
                        };
                        documents.authorize_document_view(baseline)?;
                        Ok::<_, ProjectSessionPortError>((input, plan, progress))
                    }
                    .await;
                    let (frozen_input, result) = match outcome {
                        Ok((input, plan, progress)) => (Some(input), Ok((plan, progress))),
                        Err(err) => (None, Err(err)),
                    };
                    ProjectTaskEvent::SceneLoadAdvanced {
                        key,
                        frozen_input,
                        result: Box::new(result),
                    }
                },
                "正在读取场景资源…".into(),
            );
            result.scene_residency_only = residency_only && result.error_code.is_none();
            if result.error_code.is_some() {
                self.scene.pending_read = None;
                self.scene.pending = None;
                self.scene.pending_payload = false;
                self.cancel_scene_load();
                self.scene.error = Some(result.status.clone());
            }
            return result;
        }
        let plan = self.scene.load_plan.take();
        let residency_only = plan.is_some();
        self.scene.pending_payload = plan.is_some();
        let previous = self.scene.snapshot.clone();
        let retained = plan
            .is_none()
            .then(|| self.scene.cached_load_plans.get(&key.scene).cloned())
            .flatten();
        let cache = self.resource_cache.clone();
        let mut read = ReadTaskControl::default();
        let context = if plan.is_some() && self.scene.load_context.is_some() {
            read.attach(self.scene.load_context.clone().unwrap())
        } else {
            let context = read.begin(cell_storage::OperationPriority::High);
            self.scene.load_context = Some(context.clone());
            self.scene.load_batch_bytes = DEFAULT_BATCH_BYTES;
            context
        };
        let budget = SceneLoadStepBudget {
            max_payload_bytes: self
                .scene
                .load_batch_bytes
                .max(DEFAULT_BATCH_BYTES)
                .min(scene_payload_limit()),
            max_objects: DEFAULT_SCENE_LOAD_OBJECTS,
        };
        self.scene.refresh_requested = false;
        self.scene.pending = Some(key);
        self.scene.pending_read = Some((key, read));
        let mut result = self.dispatch_task(
            move || async move {
                let source = scene_editor::ProjectSceneReadPort::new(session.as_ref());
                let reader = RetryingSceneReadPort::await_busy(&source);
                let result = match plan {
                    Some(mut plan) => {
                        async {
                            plan.resume(context)?;
                            plan.request_demand(demand)?;
                            let progress = step_scene_plan_while_busy(
                                &mut plan,
                                &reader,
                                budget,
                                previous.as_deref(),
                            )
                            .await?;
                            Ok((plan, progress))
                        }
                        .await
                    }
                    None => SceneLoadPlan::describe_with_reader(
                        &reader,
                        key.scene,
                        scene_editor::SceneSnapshotRequest {
                            project: key.project,
                            revision,
                            limits: SceneSnapshotLimits {
                                max_resource_bytes: scene_payload_limit(),
                                ..Default::default()
                            },
                            context,
                        },
                        demand,
                        Some(cache),
                    )
                    .await
                    .and_then(|mut plan| {
                        if let Some(previous) = &retained {
                            plan.request_demand(previous.snapshot().demand)?;
                            plan.reuse_residency(previous);
                        }
                        let pending = plan
                            .snapshot()
                            .readiness
                            .values()
                            .filter(|v| matches!(v, SceneResourceReadiness::Pending))
                            .count();
                        let progress = SceneLoadProgress {
                            pending_resources: pending,
                            complete: plan.is_complete(),
                            ..Default::default()
                        };
                        Ok((plan, progress))
                    }),
                };
                ProjectTaskEvent::SceneLoadAdvanced {
                    key,
                    frozen_input: None,
                    result: Box::new(result),
                }
            },
            "正在读取场景资源…".into(),
        );
        result.scene_residency_only = residency_only && result.error_code.is_none();
        if result.error_code.is_some() {
            self.scene.pending_read = None;
            self.scene.pending = None;
            self.scene.pending_payload = false;
            self.cancel_scene_load();
            self.scene.error = Some(result.status.clone());
        }
        result
    }
    pub(super) fn apply_scene_load_batch(
        &mut self,
        key: SceneRequestKey,
        frozen_input: Option<Arc<crate::run_input::FrozenRunInput>>,
        result: Result<(SceneLoadPlan, SceneLoadProgress), ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let residency_only = self.scene.pending_payload;
        if self.scene_request_is_current(key)
            && let Some(input) = frozen_input
        {
            self.scene.frozen_load_input = Some((key, input));
        }
        match result {
            Err(error) => {
                let current = self.scene_request_is_current(key);
                let result = self.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
                    key,
                    result: Err(error),
                });
                // Drain the original receipt before cancelling its shared generation token;
                // otherwise a permission/identity failure would masquerade as cancellation.
                if current {
                    self.cancel_scene_load();
                }
                result
            }
            Ok((mut plan, mut progress)) => {
                let mut demand_error = None;
                if self.scene_request_is_current(key) {
                    // A preset may change while a read is in flight. Retain its result and
                    // append missing payloads instead of cancel/re-describe/re-upload.
                    let demand = self.scene.display_demand.unwrap_or(plan.snapshot().demand);
                    if let Err(error) = plan.request_demand(demand) {
                        demand_error = Some(error.to_string());
                    }
                    progress.complete = plan.is_complete();
                    progress.pending_resources = plan
                        .snapshot()
                        .readiness
                        .values()
                        .filter(|s| matches!(s, SceneResourceReadiness::Pending))
                        .count();
                }
                // Reuse the existing receipt drain and authority/identity installation checks.
                let mut result = self.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
                    key,
                    result: Ok(Arc::new(plan.snapshot().clone())),
                });
                #[cfg(feature = "memory-authoring-test")]
                if let Some(deferred) = self.scene.deferred_snapshot.as_mut() {
                    deferred.batch = Some((plan, progress, demand_error, residency_only));
                    return result;
                }
                self.finish_scene_load_batch(
                    key,
                    plan,
                    progress,
                    demand_error,
                    residency_only,
                    &mut result,
                );
                result
            }
        }
    }

    pub(super) fn finish_scene_load_batch(
        &mut self,
        key: SceneRequestKey,
        plan: SceneLoadPlan,
        progress: SceneLoadProgress,
        demand_error: Option<String>,
        residency_only: bool,
        result: &mut ProjectControllerOutcome,
    ) {
        if !self.scene_request_is_current(key) || result.error_code.is_some() {
            return;
        }
        if self.scene.snapshot.as_ref().is_none_or(|snapshot| {
            snapshot.project != plan.snapshot().project
                || snapshot.project_revision != plan.snapshot().project_revision
                || snapshot.author_revision != plan.snapshot().author_revision
                || snapshot.residency_generation != plan.snapshot().residency_generation
        }) {
            return;
        }
        self.scene.loading_notice = if demand_error.is_some() {
            demand_error
        } else if progress.failed_resources > 0 {
            Some(format!("{} 项资源未能加载", progress.failed_resources))
        } else if !progress.complete {
            Some(format!("正在加载 {} 项资源", progress.pending_resources))
        } else {
            None
        };
        self.scene.cached_load_plans.insert(key.scene, plan.clone());
        if !progress.complete {
            // No implicit oversize-first-task exception: the worker reported no progress.
            // Explicitly admit the required whole-blob background IO batch within Scene cap.
            self.scene.load_batch_bytes = progress
                .minimum_required_payload_bytes
                .unwrap_or(DEFAULT_BATCH_BYTES)
                .min(scene_payload_limit());
            self.scene.load_plan = Some(plan);
        } else {
            self.scene.frozen_load_input = None;
            self.scene.load_context = None;
            self.scene.load_batch_bytes = 0;
        }
        result.status = self.scene_status();
        // The terminal transition refreshes capabilities once (for example Import).
        result.scene_residency_only = residency_only && !progress.complete;
    }
}
/// Resume one immutable, atomic payload batch when a single read's bounded Busy
/// retries expire. The plan checks its original cancellation/byte context before
/// every attempt and reauthorizes the same frozen sources. No new plan or timeout.
pub(crate) async fn step_scene_plan_while_busy(
    plan: &mut SceneLoadPlan,
    reader: &dyn scene_editor::SceneSnapshotReadPort,
    budget: SceneLoadStepBudget,
    previous: Option<&SceneResourceSnapshot>,
) -> Result<SceneLoadProgress, ProjectSessionPortError> {
    loop {
        match plan
            .step_with_reader_yield(reader, budget, previous, yield_scene_batch)
            .await
        {
            Err(cause) if cause.code() == ProjectSessionErrorCode::Busy => {
                // Only the unconfirmed batch may repeat. Earlier accepted batches
                // and their exact resource identities remain owned by this plan.
                yield_scene_batch().await;
            }
            result => return result,
        }
    }
}

pub(crate) async fn yield_scene_batch() {
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::yield_now();
    #[cfg(target_arch = "wasm32")]
    {
        // A timer task returns control to browser input/paint. Promise.resolve alone would only
        // enqueue another microtask and could starve rendering for a warm-cache decode batch.
        let promise = js_sys::Promise::new(&mut |resolve, reject| {
            if let Some(window) = web_sys::window() {
                if let Err(error) =
                    window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
                {
                    let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &error);
                }
            } else {
                let _ = reject.call1(
                    &wasm_bindgen::JsValue::UNDEFINED,
                    &wasm_bindgen::JsValue::from_str("scene batch requires a browser window"),
                );
            }
        });
        let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
    }
}
