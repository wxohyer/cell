//! Runtime capability selection. The provider remains the only author authority.
use super::*;

pub use crate::session_api::ProjectAuthoringMode;

const MAX_ACTIVATION_RETRIES: u8 = 3;

/// Structural preparation is read-only, including allocated candidate IDs.
/// Retry a Busy preparation against the unchanged lease, never the accepting
/// command. Warm scalar edits continue to use their incremental image path.
pub(super) async fn prepare_scene_structure_with_backoff(
    session: &dyn ProjectSessionPort,
    target: SceneEditTarget,
    request: SceneEditRequest,
    label: &str,
    cursor: cell_project::ProjectEditCursor,
    context: OperationContext,
) -> Result<Option<ProjectCommand>, ProjectSessionPortError> {
    crate::run_input::read_with_backoff(&context, || async {
        scene_editor::prepare_scene_session_edit(
            session,
            target,
            request.clone(),
            label,
            &mut cell_id::SystemIdGenerator,
            context.clone(),
            cursor,
        )
        .await
    })
    .await
}

#[cfg(not(target_arch = "wasm32"))]
type ActivationDeadline = std::time::Instant;
#[cfg(target_arch = "wasm32")]
type ActivationDeadline = f64;

fn activation_deadline(retries: u8) -> ActivationDeadline {
    let delay_ms = 10_u64 << retries;
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::Instant::now() + std::time::Duration::from_millis(delay_ms)
    }
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() + delay_ms as f64
    }
}

fn activation_due(deadline: ActivationDeadline) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::Instant::now() >= deadline
    }
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() >= deadline
    }
}

/// Capability retries never own author state or replace a pending write/recovery gate.
#[derive(Default)]
pub(super) struct AuthoringActivationRetry {
    binding: Option<ProjectSessionHandle>,
    generation: u64,
    retries: u8,
    next_probe: Option<ActivationDeadline>,
    deferred_open: Option<DeferredProjectOpen>,
    /// Observe actual capability inspections, independently of recovery epoch reads.
    /// Rebuilding this binding (including an explicit retry) starts at zero.
    #[cfg(test)]
    pub(super) probe_attempts: usize,
}

struct DeferredProjectOpen {
    event: Box<ProjectTaskEvent>,
    binding: ProjectSessionHandle,
    generation: u64,
    already_open: bool,
    main: Option<AssetId>,
    lifecycle_sequence: Option<u64>,
}

pub(super) struct DeferredSceneSnapshot {
    key: SceneRequestKey,
    snapshot: Arc<SceneResourceSnapshot>,
    source: ProjectSessionHandle,
    binding_generation: u64,
    due: ActivationDeadline,
    pub(super) batch: Option<(
        scene_editor::SceneLoadPlan,
        scene_editor::SceneLoadProgress,
        Option<String>,
        bool,
    )>,
}

#[derive(Clone, Copy)]
pub(super) struct SessionAuthorMetadata {
    pub document_revision: u64,
    pub dirty: bool,
    pub cursor: cell_project::ProjectEditCursor,
}

impl ProjectController {
    /// Retain the already read projection while only its authority proof is Busy.
    /// No document/blob reader, decoder, command or publication is replayed.
    pub(super) fn defer_scene_snapshot_validation(
        &mut self,
        key: SceneRequestKey,
        snapshot: Arc<SceneResourceSnapshot>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        if self.scene.snapshot_validation_retries >= 8 {
            self.scene.deferred_snapshot = None;
            self.scene.snapshot_validation_retries = 0;
            self.scene.error = Some(error.to_string());
            return scene_port_outcome(error);
        }
        self.scene.snapshot_validation_retries += 1;
        let Some(source) = self.session.clone() else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "Scene validation source was detached",
            );
        };
        self.scene.deferred_snapshot = Some(DeferredSceneSnapshot {
            key,
            snapshot,
            source,
            binding_generation: self.session_binding_generation,
            due: activation_deadline(self.scene.snapshot_validation_retries.min(3)),
            batch: None,
        });
        self.scene.error = Some("场景快照等待会话身份校验…".into());
        outcome("场景快照等待会话身份校验…")
    }

    pub(super) fn poll_scene_snapshot_validation(&mut self) -> Option<ProjectControllerOutcome> {
        let deferred = self.scene.deferred_snapshot.as_ref()?;
        if !self.scene_request_is_current(deferred.key)
            || deferred.binding_generation != self.session_binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|source| !ProjectSessionHandle::ptr_eq(source, &deferred.source))
        {
            self.scene.deferred_snapshot = None;
            self.scene.snapshot_validation_retries = 0;
            return None;
        }
        if !activation_due(deferred.due) || self.tasks.is_pending() {
            return None;
        }
        let deferred = self
            .scene
            .deferred_snapshot
            .take()
            .expect("pending validation");
        let mut result = self.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
            key: deferred.key,
            result: Ok(deferred.snapshot),
        });
        if let Some(next) = self.scene.deferred_snapshot.as_mut() {
            next.batch = deferred.batch;
        } else if result.error_code.is_none()
            && let Some((plan, progress, notice, residency_only)) = deferred.batch
        {
            self.finish_scene_load_batch(
                deferred.key,
                plan,
                progress,
                notice,
                residency_only,
                &mut result,
            );
        }
        Some(result)
    }
    /// Retire only detached activation bookkeeping. Recovery and in-flight
    /// receipts retain the original author authority independently of this cache.
    /// Call after handing the exact source to its existing retirement lifecycle.
    pub(super) fn retire_authoring_activation_binding(
        &mut self,
        source: &ProjectSessionHandle,
        generation: u64,
    ) {
        if self
            .session
            .as_ref()
            .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, source))
        {
            return;
        }
        let retry = &self.authoring_activation_retry;
        if retry.generation != generation
            || retry
                .binding
                .as_ref()
                .is_none_or(|binding| !ProjectSessionHandle::ptr_eq(binding, source))
            || retry.deferred_open.as_ref().is_some_and(|open| {
                open.generation != generation
                    || !ProjectSessionHandle::ptr_eq(&open.binding, source)
            })
        {
            return;
        }
        if let Some(sequence) = retry
            .deferred_open
            .as_ref()
            .and_then(|open| open.lifecycle_sequence)
        {
            self.complete_automation_lifecycle(
                sequence,
                Some(ProjectControllerErrorCode::StaleSource),
                "原项目激活来源已退役".into(),
            );
        }
        self.authoring_activation_retry = AuthoringActivationRetry::default();
    }

    /// Direct adapters/tests may rebind a port without a GUI ProjectOpened
    /// event. Probe once per binding, never on each warm scalar submission.
    pub(super) fn ensure_bound_authoring(&mut self) -> Result<(), ProjectSessionPortError> {
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        let same_binding = self
            .scene
            .authoring_binding
            .as_ref()
            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, session));
        // Cache successful capability selection, not stale errors. A Busy or
        // changed permission/recovery state must be observed again by the next
        // formal entry; an error never selects the Published fallback.
        if !same_binding || !self.activation_binding_matches() {
            self.activate_production_authoring()?;
        } else if let Some(error) = &self.scene.authoring_error {
            // Formal entries share the tick budget; they cannot restart a failed
            // probe every frame or silently bypass a terminal capability error.
            return Err(error.clone());
        }
        // A non-GUI binding has no ProjectOpened refresh. Establish its display
        // baseline once; a transparent wrapper on a loaded view does not query it.
        if self.document_revision.is_none() {
            let current = self
                .session
                .as_ref()
                .expect("bound provider")
                .current_explorer_snapshot()?;
            self.document_revision = Some(cell_project::ProjectRevision::new(current.generation));
            self.document_metadata = document_metadata_from_snapshot(&current);
        }
        Ok(())
    }

    /// I/O-free per-asset metadata from the one Core working authority. Never
    /// dereference bytes, hash, decode, or infer author dirtiness from a cursor.
    pub(super) fn current_session_author_metadata(
        &self,
        asset: AssetId,
        published_revision: cell_project::ProjectRevision,
    ) -> Option<SessionAuthorMetadata> {
        self.checked_session_author_metadata(asset, published_revision)
            .ok()
    }

    /// A read proof, not an acknowledgement of a save or inference from its cursor.
    pub(super) fn checked_session_author_metadata(
        &self,
        asset: AssetId,
        published_revision: cell_project::ProjectRevision,
    ) -> Result<SessionAuthorMetadata, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "author metadata",
                "project session is absent",
            )
        })?;
        let project = session.manifest().project_id;
        let cursor = session.edit_cursor()?;
        let image = session.session_author_image(
            project,
            asset,
            published_revision,
            cursor,
            32 * 1024 * 1024,
        )?;
        if image.project != project
            || image.asset != asset
            || image.published_revision != published_revision
            || image.cursor != cursor
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "author metadata",
                "author image identity differs from the exact read request",
            ));
        }
        if session.edit_cursor()? != cursor {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RevisionConflict,
                "author metadata",
                "author cursor changed during the immutable metadata read",
            ));
        }
        Ok(SessionAuthorMetadata {
            document_revision: image.document.revision,
            dirty: image.document.dirty,
            cursor,
        })
    }

    pub(crate) fn poll_async_without_publication(&mut self) -> Option<ProjectControllerOutcome> {
        self.poll_async_impl(false)
    }
    pub(super) fn execute_scene_session_structure(
        &mut self,
        request: SceneEditRequest,
        label: &str,
        select_created: bool,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_scene_snapshot() {
            Ok(snapshot) => snapshot.project_revision,
            Err(error) => return self.reject_stale_scene_input(error),
        };
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        // Freeze the validated view's full author lease. Recovery IO can make
        // a synchronous capability read Busy; prepare/accept still check this
        // exact cursor on the original source and never replay the command.
        let Some(cursor) = self.scene.session_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "Scene author view has no frozen edit cursor",
            );
        };
        let key = self.scene_request_key().expect("validated Scene target");
        let guard = self.scene.generation.clone();
        let label = label.to_owned();
        let pending = format!("{label}…");
        self.dispatch_task(
            move || async move {
                let result = async {
                    let cancelled = || {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Cancelled,
                            "Scene session operation",
                            "Scene target changed before acceptance",
                        )
                    };
                    if guard.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    let command = prepare_scene_structure_with_backoff(
                        session.as_ref(),
                        SceneEditTarget {
                            project: key.project,
                            scene: key.scene,
                            expected_project_revision: revision,
                        },
                        request,
                        &label,
                        cursor,
                        OperationContext::default(),
                    )
                    .await
                    .map_err(|cause| {
                        ProjectSessionPortError::new(
                            cause.code(),
                            "Scene structural preparation",
                            cause.to_string(),
                        )
                    })?;
                    if guard.load(Ordering::Acquire) != key.generation {
                        return Err(cancelled());
                    }
                    let Some(command) = command else {
                        return Ok(None);
                    };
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
                        .map_err(|cause| {
                            ProjectSessionPortError::new(
                                cause.code(),
                                "Scene structural acceptance",
                                cause.to_string(),
                            )
                        })
                }
                .await;
                let result = match result {
                    Ok(Some(result)) => Ok(result),
                    Ok(None) => return ProjectTaskEvent::SceneSessionStructureNoop { key, label },
                    Err(error) => Err(error),
                };
                ProjectTaskEvent::SessionHistoryCompleted {
                    project: key.project,
                    session,
                    label,
                    result,
                    blueprint: None,
                    scene_selection: select_created.then_some(key),
                    effects: CommandCompletionEffects::default(),
                }
            },
            pending,
        )
    }

    pub(super) fn execute_session_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
        effects: CommandCompletionEffects,
    ) -> ProjectControllerOutcome {
        let Some(session) = self.session.clone() else {
            return outcome("未打开项目");
        };
        let cursor = match session.edit_cursor() {
            Ok(cursor) => Some(cursor),
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && matches!(&command, ProjectCommand::Undo | ProjectCommand::Redo) =>
            {
                // History retains the confirmed input lease, not a later cursor
                // fetched after an unrelated recovery/read task releases the gate.
                let frozen = self
                    .session_blueprint_projection()
                    .and_then(|s| s.edit_cursor)
                    .or_else(|| self.ui_snapshot().and_then(|s| s.edit_cursor))
                    .or(self.scene.session_cursor);
                match frozen {
                    Some(cursor) => Some(cursor),
                    None => return scene_port_outcome(error),
                }
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && matches!(
                        &command,
                        ProjectCommand::CreateAsset { .. }
                            | ProjectCommand::CreateFolder { .. }
                            | ProjectCommand::ImportFiles { .. }
                    ) =>
            {
                None
            }
            Err(error) => return scene_port_outcome(error),
        };
        let Some(revision) = self.document_revision else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "Project command has no frozen publication baseline",
            );
        };
        let project = session.manifest().project_id;
        let label = label.to_owned();
        let pending = format!("{label}…");
        self.dispatch_task(
            move || async move {
                let result = async {
                    let context = OperationContext::default();
                    // Only independent creation/import may await its first cursor;
                    // Undo/Redo and existing author edits retain the input lease.
                    let cursor = match cursor {
                        Some(cursor) => cursor,
                        None => {
                            crate::run_input::read_with_backoff(&context, || async {
                                session.edit_cursor()
                            })
                            .await?
                        }
                    };
                    let current = crate::run_input::read_with_backoff(&context, || async {
                        session.current_explorer_snapshot()
                    })
                    .await?;
                    if current.project_id != project || current.generation != revision.value() {
                        return Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "session command baseline",
                            "captured publication baseline changed before acceptance",
                        ));
                    }
                    session
                        .accept_session_edit_receipt(
                            cell_id::SystemIdGenerator.generate(),
                            command,
                            label.clone(),
                            revision,
                            cursor,
                        )
                        .await
                }
                .await;
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::HistoryReceipt {
                    project,
                    session,
                    label,
                    result,
                    scene_selection: None,
                    effects,
                })
            },
            pending,
        )
    }

    pub(super) fn apply_session_history(
        &mut self,
        origin: (ProjectId, ProjectSessionHandle),
        label: String,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
        blueprint: Option<
            Result<blueprint_author::SessionBlueprintDelivery, ProjectSessionPortError>,
        >,
        scene_selection: Option<SceneRequestKey>,
        effects: CommandCompletionEffects,
    ) -> ProjectControllerOutcome {
        let (project, session) = origin;
        let accepted = match result {
            Ok(accepted)
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                accepted
            }
            Ok(accepted) if accepted.status == cell_project::ProjectSessionEditStatus::Rejected => {
                let code = accepted
                    .diagnostics
                    .first()
                    .map(|diagnostic| diagnostic.code)
                    .unwrap_or(ProjectErrorCode::OperationFailed);
                return ProjectControllerOutcome {
                    status: format!(
                        "{label} 被拒绝：{}",
                        accepted
                            .diagnostics
                            .iter()
                            .map(|diagnostic| diagnostic.message.as_str())
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                    error_code: Some(ProjectControllerErrorCode::Command(code)),
                    ..Default::default()
                };
            }
            Ok(accepted) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    format!("{label} 未被会话接受：{:?}", accepted.status),
                );
            }
            Err(error) => return scene_port_outcome(error),
        };
        let current = self
            .session
            .as_ref()
            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
        self.record_session_accepted(project, session.clone(), &accepted);
        if !current {
            return outcome("原项目历史操作已被接受");
        }
        self.invalidate_session_blueprint_content_semantics(&accepted);
        if accepted.from == accepted.to && accepted.changes.is_empty() {
            self.model.can_undo = accepted.history.can_undo;
            self.model.can_redo = accepted.history.can_redo;
            if let Some(generation) = effects.clear_clipboard_generation {
                self.clear_clipboard_if_generation(generation);
            }
            return ProjectControllerOutcome {
                status: format!("{label} · 无变化"),
                finish_rename: effects.finish_rename,
                ..Default::default()
            };
        }
        let projection =
            self.try_apply_session_blueprint_local_projection(session.as_ref(), &accepted);
        let generation = self.blueprint_author_view_generation();
        let local_projection_busy = blueprint.is_none()
            && projection
                .as_ref()
                .err()
                .is_some_and(|error| error.code() == ProjectSessionErrorCode::Busy)
            && self.blueprint_local_projection_can_wait(&session, &accepted, generation);
        let (geometry_projected, content_projected) = projection.unwrap_or((false, false));
        let blueprint = blueprint.or_else(|| {
            if geometry_projected || content_projected || local_projection_busy {
                return None;
            }
            if !self.blueprint_declaration_semantics_current() {
                return None;
            }
            let baseline = self.session_blueprint_projection()?;
            if !author_body_changed(&accepted.changes, baseline.asset) {
                return None;
            }
            match blueprint_author::session_blueprint_field_delivery(
                session.as_ref(),
                &baseline,
                &accepted,
            ) {
                Ok(Some(delivery)) => Some(Ok(delivery)),
                Ok(None) => None,
                Err(error) => Some(Err(error)),
            }
        });
        // These projections freeze the whole author cursor. Undo/Redo can
        // change their body without advancing Published, so a PR-only check
        // cannot qualify the retained Material/Recipe snapshot after a receipt.
        // Retain wanted intent; the existing author lanes reload on the next poll.
        self.invalidate_material_author_projection();
        self.invalidate_render_recipe_author_projection();
        self.invalidate_effect_author_projection();
        self.invalidate_saved_material_preview_key();
        if let Some(key) = scene_selection
            && self.scene_request_is_current(key)
        {
            let created =
                scene_editor::created_scene_entities_from_changes(&accepted.changes, key.scene);
            if !created.is_empty() {
                let primary = created.last().copied();
                self.scene.selection.set_many(created, primary);
            }
        }
        let incremental_host = blueprint
            .as_ref()
            .and_then(|delivery| delivery.as_ref().ok())
            .filter(|delivery| delivery.incremental)
            .map(|delivery| delivery.snapshot.asset)
            .or_else(|| {
                (geometry_projected || content_projected || local_projection_busy)
                    .then(|| self.blueprint_snapshot().map(|snapshot| snapshot.asset))
                    .flatten()
            });
        let precise_root = blueprint
            .as_ref()
            .and_then(|delivery| delivery.as_ref().ok())
            .filter(|delivery| delivery.geometry_only)
            .and_then(|delivery| delivery.root_lease.clone());
        let ui_fields = self
            .project_session_ui_receipt(session.as_ref(), &accepted)
            .unwrap_or(false);
        let ui_geometry = !ui_fields
            && (((geometry_projected || content_projected)
                && self.session_ui_projection_ready(accepted.to))
                || precise_root
                    .is_some_and(|lease| self.rebind_session_ui_geometry(&accepted, lease)));
        if !geometry_projected && !content_projected && !local_projection_busy {
            self.install_session_blueprint_receipt(
                &accepted,
                blueprint.map(|delivery| delivery.map(|delivery| delivery.snapshot)),
            );
        }
        if let Some(asset) = incremental_host.filter(|_| !ui_fields && !ui_geometry) {
            self.defer_session_host_projection(asset);
        } else if !ui_fields && !ui_geometry && !effects.preserve_ui_snapshot {
            self.invalidate_session_ui_changes(&accepted.changes);
        }
        let changed = author_body_assets(&accepted.changes);
        if self.scene.snapshot.as_ref().is_some_and(|snapshot| {
            changed.contains(&snapshot.scene_asset)
                || snapshot
                    .current_versions
                    .keys()
                    .any(|asset| changed.contains(asset))
        }) && incremental_host.is_none()
        {
            self.invalidate_scene_snapshot_only();
        }
        self.scene.cached_snapshots.retain(|asset, snapshot| {
            !changed.contains(asset)
                && !snapshot
                    .current_versions
                    .keys()
                    .any(|asset| changed.contains(asset))
        });
        self.scene
            .cached_load_plans
            .retain(|asset, _| !changed.contains(asset));
        for change in &accepted.changes {
            if let cell_project::ProjectChange::WorkingCopyChanged { asset, dirty } = change
                && let Some(item) = self
                    .model
                    .items
                    .iter_mut()
                    .find(|item| item.key == asset.to_string())
            {
                item.state = if *dirty {
                    eui_components::ProjectExplorerItemState::Dirty
                } else {
                    eui_components::ProjectExplorerItemState::Clean
                };
            }
        }
        if accepted.changes.iter().any(|change| {
            !matches!(
                change,
                cell_project::ProjectChange::Semantic { .. }
                    | cell_project::ProjectChange::WorkingCopyChanged { .. }
            )
        }) {
            self.refresh();
        }
        self.model.can_undo = accepted.history.can_undo;
        self.model.can_redo = accepted.history.can_redo;
        if let Some(generation) = effects.clear_clipboard_generation {
            self.clear_clipboard_if_generation(generation);
        }
        let status = if local_projection_busy {
            let queued = self.defer_blueprint_local_projection(
                session,
                accepted.clone(),
                label.clone(),
                generation,
            );
            if queued {
                format!("{label} · 已接受，等待局部投影")
            } else {
                "历史操作已接受；当前 Blueprint 投影来源已改变".into()
            }
        } else {
            format!("{label} · 会话编辑 {}", accepted.to.seq)
        };
        ProjectControllerOutcome {
            status,
            model_changed: true,
            finish_rename: effects.finish_rename,
            ..Default::default()
        }
    }

    /// A restore or confirmed discard can replace all author identities at once.
    /// Retire disposable views/bridges while preserving every pending write and
    /// its original completion/Applied receipt slot.
    pub(super) fn retire_session_lifecycle_projections(&mut self) {
        self.verified_author_revisions.clear();
        self.scene.publication_edges.clear();
        self.scene.cached_snapshots.clear();
        self.scene.cached_load_plans.clear();
        self.scene.session_author_cursors.clear();
        self.scene.snapshot = None;
        self.retire_session_blueprint_projection();
        self.retire_session_ui_projection();
        self.invalidate_scene_snapshot_only();
        self.invalidate_material_author_projection();
        self.invalidate_render_recipe_author_projection();
        self.invalidate_effect_author_projection();
        self.invalidate_saved_material_preview_key();
    }

    pub(super) fn advance_session_projection_cursors(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        self.advance_session_blueprint_cursor(accepted);
        self.advance_session_ui_cursor(accepted);
        for cursor in self.scene.session_author_cursors.values_mut() {
            if *cursor == accepted.from {
                *cursor = accepted.to;
            }
        }
        if self.scene.session_cursor == Some(accepted.from) {
            self.scene.session_cursor = Some(accepted.to);
        }
    }

    /// A proven Blueprint scalar cannot affect host layout/render bindings. Keep
    /// display payloads, but retire their complete author leases: those still
    /// contain an old inline Blueprint body. Reacquire the host only when its
    /// author surface is explicitly activated, never on every graph scalar.
    pub(super) fn defer_session_host_projection(&mut self, asset: AssetId) {
        self.defer_session_ui_projection(asset);
        self.scene.cached_snapshots.remove(&asset);
        self.scene.cached_load_plans.remove(&asset);
        if self
            .scene
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.scene_asset == asset)
        {
            self.invalidate_scene_snapshot_only();
            self.scene.refresh_requested = false;
        }
    }

    pub(super) fn observe_accepted_publication(
        &mut self,
        accepted: &cell_project::ProjectSessionEditResult,
    ) {
        let Some(from) = self.document_revision else {
            return;
        };
        let to = accepted.published_revision;
        if from.value() >= to.value() {
            return;
        }
        // Core accepted the exact author cursor under this confirmed Published
        // revision, including its strictly checked save-only stale-lease alias.
        // The save event may still be queued on the independent publication lane.
        self.scene
            .publication_edges
            .push_back((from, to, accepted.to.session));
        while self.scene.publication_edges.len() > 16 {
            self.scene.publication_edges.pop_front();
        }
        self.rebase_session_blueprint_revision(from, to);
        self.rebase_session_ui_revision(from, to);
        if let Some(snapshot) = self.scene.snapshot.as_mut()
            && snapshot.project_revision == from
        {
            Arc::make_mut(snapshot).project_revision = to;
        }
        for snapshot in self.scene.cached_snapshots.values_mut() {
            if snapshot.project_revision == from {
                Arc::make_mut(snapshot).project_revision = to;
            }
        }
        self.document_revision = Some(to);
    }

    /// A save-only revision edge proves that author projections retain the same
    /// bodies. It is display evidence, never a credential for a Project command.
    pub(super) fn publication_bridge(
        &self,
        mut from: cell_project::ProjectRevision,
        to: cell_project::ProjectRevision,
        session: cell_project::ProjectEditSessionId,
    ) -> bool {
        for (before, after, edit_session) in &self.scene.publication_edges {
            if from == to {
                return true;
            }
            if *before == from && *edit_session == session {
                from = *after;
            }
        }
        from == to
    }

    pub(super) fn apply_session_publication(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        label: String,
        result: Result<cell_project::ProjectSessionSaveResult, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let saved = match result {
            Ok(saved) => saved,
            Err(error) => return scene_port_outcome(error),
        };
        if saved.command.status != ProjectCommandStatus::Applied {
            if saved.command.status == ProjectCommandStatus::Validated {
                return outcome(format!("{label} · 当前范围没有待保存改动"));
            }
            if saved.command.status == ProjectCommandStatus::ResultDetailsExpired {
                return scene_controller_error(
                    ProjectSessionErrorCode::ResultDetailsExpired,
                    format!("{label}结果详情已过期，需要核对原命令事实；没有重试保存"),
                );
            }
            if saved.command.status == ProjectCommandStatus::Unsupported {
                return scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    format!(
                        "{label}范围暂不支持：新建资源和目录变更请先使用“保存项目”，之后可单独保存文档"
                    ),
                );
            }
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                format!("{label} 未发布：{:?}", saved.command.status),
            );
        }
        let current = self
            .session
            .as_ref()
            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
        self.record_session_published(project, session, saved.saved_through);
        if !current {
            return outcome("原项目保存已完成");
        }
        self.scene.publication_edges.push_back((
            saved.command.diff.from_revision,
            saved.command.revision,
            saved.saved_through.session,
        ));
        while self.scene.publication_edges.len() > 16 {
            self.scene.publication_edges.pop_front();
        }
        self.rebase_session_blueprint_publication(&saved);
        self.rebase_session_ui_publication(&saved);
        self.rebase_session_scene_publication(&saved);
        self.document_revision = Some(saved.command.revision);
        // Material/Recipe also carry saved-version and dirty metadata. Retire
        // those projections now and let the existing lanes reload them; do not
        // relabel their previous author bytes as a freshly published source.
        self.invalidate_material_author_projection();
        self.invalidate_render_recipe_author_projection();
        self.invalidate_effect_author_projection();
        self.invalidate_saved_material_preview_key();
        // Refresh Catalog/browser metadata without synchronously reading bodies.
        self.refresh();
        ProjectControllerOutcome {
            status: label,
            model_changed: true,
            ..Default::default()
        }
    }

    fn rebase_session_scene_publication(&mut self, saved: &cell_project::ProjectSessionSaveResult) {
        let from = saved.command.diff.from_revision;
        let to = saved.command.revision;
        let mut assets: std::collections::BTreeSet<_> =
            self.scene.cached_snapshots.keys().copied().collect();
        if let Some(snapshot) = &self.scene.snapshot {
            assets.insert(snapshot.scene_asset);
        }
        let metadata: BTreeMap<_, _> = assets
            .into_iter()
            .filter_map(|asset| {
                self.current_session_author_metadata(asset, to)
                    .map(|metadata| (asset, metadata))
            })
            .collect();
        let rebase = |snapshot: &mut Arc<SceneResourceSnapshot>| {
            if snapshot.project_revision != from && snapshot.project_revision != to {
                return;
            }
            let next = Arc::make_mut(snapshot);
            next.project_revision = to;
            let actual = metadata.get(&next.scene_asset).filter(|metadata| {
                metadata.cursor.session == saved.saved_through.session
                    && metadata.document_revision == next.author_revision
            });
            if let Some(actual) = actual {
                next.author_dirty = actual.dirty;
            }
            if let Some(provenance) = next.provenance.as_mut()
                && let scene_editor::SceneSourceProvenance::Author {
                    project_revision,
                    dirty,
                    saved_revision,
                    author_cursor,
                    ..
                } = &mut provenance.author
            {
                *project_revision = to;
                if let Some(actual) = actual {
                    *dirty = actual.dirty;
                    *author_cursor = Some(actual.cursor);
                }
                for change in &saved.command.diff.changes {
                    if let cell_project::ProjectChange::AssetRevisionChanged {
                        asset, after, ..
                    } = change
                        && *asset == next.runtime.scene_asset
                    {
                        *saved_revision = *after;
                    }
                }
            }
        };
        if let Some(snapshot) = self.scene.snapshot.as_mut() {
            rebase(snapshot);
        }
        for snapshot in self.scene.cached_snapshots.values_mut() {
            rebase(snapshot);
        }
        // Retire only loader bookkeeping; retained author/resource projections stay resident.
        self.scene.cached_load_plans.clear();
    }
    /// Activate production authoring for the bound provider, without editing or
    /// materializing any document. Only an explicit Unsupported capability may
    /// select the durable path; transient/authorization/recovery errors gate it.
    pub fn activate_production_authoring(
        &mut self,
    ) -> Result<ProjectAuthoringMode, ProjectSessionPortError> {
        // This public entry is an explicit retry. Automatic ticks use the probe
        // below without resetting this binding's retry frontier.
        let deferred_open =
            self.authoring_activation_retry
                .deferred_open
                .take()
                .filter(|open| {
                    if (open.generation != self.session_binding_generation
                        || self.session.as_ref().is_none_or(|bound| {
                            !ProjectSessionHandle::ptr_eq(bound, &open.binding)
                        }))
                        && let Some(sequence) = open.lifecycle_sequence
                    {
                        self.complete_automation_lifecycle(
                            sequence,
                            Some(ProjectControllerErrorCode::StaleSource),
                            "原项目激活来源已变化".into(),
                        );
                    }
                    self.session
                        .as_ref()
                        .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &open.binding))
                        && open.generation == self.session_binding_generation
                });
        self.authoring_activation_retry = AuthoringActivationRetry {
            binding: self.session.clone(),
            generation: self.session_binding_generation,
            deferred_open,
            ..Default::default()
        };
        self.probe_production_authoring()
    }

    fn probe_production_authoring(
        &mut self,
    ) -> Result<ProjectAuthoringMode, ProjectSessionPortError> {
        self.scene.authoring_binding = self.session.clone();
        // Retain the trusted original source before a capability probe can fail
        // or a cold retained Root is detached without an App edit receipt.
        if let Some(session) = self.session.as_ref() {
            self.session_recovery.activate(session);
        }
        let result: Result<_, ProjectSessionPortError> = (|| {
            let session = self.session.as_ref().ok_or_else(|| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::NotFound,
                    "activate authoring",
                    "no project session is bound",
                )
            })?;
            #[cfg(test)]
            {
                self.authoring_activation_retry.probe_attempts += 1;
            }
            let capability = crate::session_api::inspect_authoring_capability(session.as_ref())?;
            Ok((capability.mode, capability.cursor))
        })();
        match result {
            Ok((mode, cursor)) => {
                let document_authoring = self
                    .session
                    .as_ref()
                    .is_some_and(|source| source.document_session().is_some());
                if (mode == ProjectAuthoringMode::PublishedOnly || document_authoring)
                    && let Some(session) = self.session.as_ref()
                {
                    self.session_recovery.forget_published_binding(session);
                }
                let enabled = mode == ProjectAuthoringMode::Session;
                self.blueprint_author.session_edits = enabled;
                self.ui_author.session_edits = enabled;
                self.scene.session_edits = enabled;
                self.scene.authoring_mode = mode;
                self.scene.authoring_error = None;
                self.scene.session_cursor = cursor;
                self.authoring_activation_retry.next_probe = None;
                Ok(mode)
            }
            Err(error) => {
                self.authoring_activation_retry.next_probe = (error.code()
                    == ProjectSessionErrorCode::Busy
                    && self.authoring_activation_retry.retries < MAX_ACTIVATION_RETRIES)
                    .then(|| activation_deadline(self.authoring_activation_retry.retries));
                self.scene.authoring_error = Some(error.clone());
                if !self.authoring_activation_retry_scheduled()
                    && let Some(open) = self.authoring_activation_retry.deferred_open.as_mut()
                    && open.generation == self.session_binding_generation
                    && self
                        .session
                        .as_ref()
                        .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &open.binding))
                    && let Some(sequence) = open.lifecycle_sequence
                    && self.lifecycle.active == Some(sequence)
                {
                    // An explicit probe can terminate without another poll.
                    // Finish only this exact activation's original receipt now;
                    // a later successful manual retry must not upgrade it.
                    open.lifecycle_sequence = None;
                    self.complete_automation_lifecycle(
                        sequence,
                        Some(ProjectControllerErrorCode::Session(error.code())),
                        error.to_string(),
                    );
                }
                Err(error)
            }
        }
    }

    fn activation_binding_matches(&self) -> bool {
        self.authoring_activation_retry.generation == self.session_binding_generation
            && match (&self.authoring_activation_retry.binding, &self.session) {
                (Some(previous), Some(current)) => ProjectSessionHandle::ptr_eq(previous, current),
                (None, None) => true,
                _ => false,
            }
    }

    fn activation_probe_admitted(&self) -> bool {
        // Native recent-project discovery reads the same Session resource while
        // authorizing its root. Wait for that original lane to drain before
        // consuming this activation's bounded retry frontier.
        #[cfg(not(target_arch = "wasm32"))]
        if self.recent_projects.is_pending() {
            return false;
        }
        !self.external_command_pending
            && !self.recovery_pending
            && !self.tasks.is_pending()
            && !self.session_save_pending()
            && !self.session_recovery.has_pending_io()
            && !self.background_read_in_flight()
    }

    pub(super) fn authoring_activation_retry_scheduled(&self) -> bool {
        self.activation_binding_matches()
            && self
                .scene
                .authoring_error
                .as_ref()
                .is_some_and(|error| error.code() == ProjectSessionErrorCode::Busy)
            && self.authoring_activation_retry.next_probe.is_some()
    }

    pub(super) fn authoring_activation_retry_pending(&self) -> bool {
        self.session.is_some()
            && self.activation_probe_admitted()
            && ((self.scene.authoring_error.is_none()
                && self.authoring_activation_retry.deferred_open.is_some())
                || (self.scene.authoring_error.is_some()
                    && (!self.activation_binding_matches()
                        || self.authoring_activation_retry_scheduled())))
    }

    pub(super) fn poll_authoring_activation_retry(&mut self) -> Option<ProjectControllerOutcome> {
        if !self.authoring_activation_retry_pending() {
            return None;
        }
        if self.scene.authoring_error.is_none() {
            let open = self
                .authoring_activation_retry
                .deferred_open
                .take()
                .expect("pending successful activation tail");
            return Some(self.finish_deferred_project_open(open));
        }
        let result = if !self.activation_binding_matches() {
            self.activate_production_authoring()
        } else {
            if !self
                .authoring_activation_retry
                .next_probe
                .is_some_and(activation_due)
            {
                return None;
            }
            self.authoring_activation_retry.retries += 1;
            self.probe_production_authoring()
        };
        Some(match result {
            Err(error) => {
                if let Some(sequence) = self
                    .authoring_activation_retry
                    .deferred_open
                    .as_ref()
                    .and_then(|open| open.lifecycle_sequence)
                {
                    if error.code() == ProjectSessionErrorCode::Busy
                        && self.authoring_activation_retry_scheduled()
                        && self.lifecycle.active == Some(sequence)
                    {
                        return Some(outcome("项目会话已打开，正在等待作者状态就绪…"));
                    }
                    if let Some(open) = self.authoring_activation_retry.deferred_open.as_mut() {
                        open.lifecycle_sequence = None;
                    }
                    self.complete_automation_lifecycle(
                        sequence,
                        Some(ProjectControllerErrorCode::Session(error.code())),
                        error.to_string(),
                    );
                }
                scene_port_outcome(error)
            }
            Ok(_) => {
                if let Some(open) = self.authoring_activation_retry.deferred_open.take() {
                    self.finish_deferred_project_open(open)
                } else {
                    match self.ensure_bound_authoring() {
                        Ok(()) => ProjectControllerOutcome {
                            status: "Authoring capability is ready".into(),
                            model_changed: true,
                            ..Default::default()
                        },
                        Err(error) => scene_port_outcome(error),
                    }
                }
            }
        })
    }

    /// Bind a transient activation to the accepted Host Open/Create receipt.
    /// This is only continuation bookkeeping: session and author authority stay
    /// with the original provider, and each retry consumes the existing frontier.
    #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
    pub(super) fn defer_automation_lifecycle_activation(&mut self, sequence: u64) -> bool {
        if self.lifecycle.active != Some(sequence) || !self.authoring_activation_retry_scheduled() {
            return false;
        }
        let Some(open) = self.authoring_activation_retry.deferred_open.as_mut() else {
            return false;
        };
        if open.generation != self.session_binding_generation
            || !self
                .session
                .as_ref()
                .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &open.binding))
        {
            return false;
        }
        open.lifecycle_sequence = Some(sequence);
        true
    }

    /// Preserve ProjectOpened's remaining UI initialization without reinstalling
    /// its session, resetting Scene state, or incrementing the binding generation.
    pub(super) fn apply_authoring_task_event(
        &mut self,
        event: ProjectTaskEvent,
    ) -> ProjectControllerOutcome {
        #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
        if matches!(&event, ProjectTaskEvent::LifecycleCompleted { .. }) {
            // The wrapper consumes its inner ProjectOpened through this same
            // function before deciding whether its original receipt is final.
            return self.apply_task_event(event);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if matches!(
            &event,
            ProjectTaskEvent::NativeOpenFinished { .. }
                | ProjectTaskEvent::CleanDocumentOpened { .. }
        ) {
            return self.apply_task_event(event);
        }
        let continuation = match lifecycle::project_open_event(&event) {
            ProjectTaskEvent::ProjectOpened {
                session,
                projects,
                label,
                browser_state,
                scene_tool_state,
                scene_tool_warning,
            } => Some((
                session.clone(),
                self.session.as_ref().is_some_and(|current| {
                    current.manifest().project_id == session.manifest().project_id
                }),
                Box::new(ProjectTaskEvent::ProjectOpened {
                    session: session.clone(),
                    projects: projects.clone(),
                    label: label.clone(),
                    browser_state: browser_state.clone(),
                    scene_tool_state: *scene_tool_state,
                    scene_tool_warning: scene_tool_warning.clone(),
                }),
            )),
            _ => None,
        };
        let main = match &event {
            ProjectTaskEvent::DocumentProjectMounted { main, .. } => *main,
            _ => None,
        };
        let outcome = self.apply_task_event(event);
        if let Some((binding, already_open, event)) = continuation
            && self.scene.authoring_error.is_some()
            && self
                .session
                .as_ref()
                .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &binding))
        {
            self.authoring_activation_retry.deferred_open = Some(DeferredProjectOpen {
                event,
                binding,
                generation: self.session_binding_generation,
                already_open,
                lifecycle_sequence: None,
                main,
            });
        }
        outcome
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn apply_native_open_activation(
        &mut self,
        event: ProjectTaskEvent,
        main: Option<AssetId>,
    ) -> ProjectControllerOutcome {
        let is_open = matches!(
            lifecycle::project_open_event(&event),
            ProjectTaskEvent::ProjectOpened { .. }
        );
        let result = self.apply_authoring_task_event(event);
        if is_open
            && result.error_code.is_some()
            && let Some(open) = self.authoring_activation_retry.deferred_open.as_mut()
            && open.generation == self.session_binding_generation
        {
            open.main = main;
        }
        result
    }

    fn finish_deferred_project_open(
        &mut self,
        open: DeferredProjectOpen,
    ) -> ProjectControllerOutcome {
        if open
            .lifecycle_sequence
            .is_some_and(|sequence| self.lifecycle.active != Some(sequence))
        {
            return controller_error(
                ProjectControllerErrorCode::StaleSource,
                "原项目激活回执已退役，未恢复旧项目视图",
            );
        }
        if open.generation != self.session_binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|current| !ProjectSessionHandle::ptr_eq(current, &open.binding))
        {
            if let Some(sequence) = open.lifecycle_sequence {
                let result = controller_error(
                    ProjectControllerErrorCode::StaleSource,
                    "原项目激活来源已变化，未恢复旧项目视图",
                );
                self.complete_automation_lifecycle(
                    sequence,
                    result.error_code,
                    result.status.clone(),
                );
                return result;
            }
            return outcome("Original project activation completed");
        }
        let ProjectTaskEvent::ProjectOpened {
            projects,
            label,
            browser_state,
            scene_tool_state,
            scene_tool_warning,
            ..
        } = *open.event
        else {
            unreachable!("frozen project-open tail")
        };
        #[cfg(target_arch = "wasm32")]
        {
            self.web.projects = projects;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = projects;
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
        let result = ProjectControllerOutcome {
            status: if open.already_open {
                format!("{label}（已打开）")
            } else {
                label
            },
            model_changed: true,
            project_list_changed: cfg!(target_arch = "wasm32"),
            restore_browser_state: true,
            ..Default::default()
        };
        let result = self.open_recovered_main(result, open.main);
        if let Some(sequence) = open.lifecycle_sequence {
            self.complete_automation_lifecycle(sequence, result.error_code, result.status.clone());
        }
        result
    }

    pub fn production_authoring_mode(
        &self,
    ) -> Result<ProjectAuthoringMode, ProjectSessionPortError> {
        if let Some(error) = &self.scene.authoring_error {
            return Err(error.clone());
        }
        Ok(self.scene.authoring_mode)
    }

    /// Presentation readiness only. Full domain/history/security validation is
    /// performed by Core restore, not inferred from a GUI history counter.
    pub(crate) fn recovered_projection_installed(
        &self,
        project: ProjectId,
        session: &ProjectSessionHandle,
        binding_generation: u64,
        cursor: cell_project::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        if self.current_project_id() != Some(project)
            || self.session_binding_generation != binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, session))
        {
            return Ok(false);
        }
        if session.edit_cursor()? != cursor {
            return Ok(false);
        }
        // recovery_pending is this reconciliation's own gate, not outstanding
        // author work. Waiting for it here would prevent the installation ACK.
        if self.external_command_pending
            || self.author_read_requested()
            || self.scene.queued_edit.is_some()
            || (self.tasks.is_pending() && !self.scene.pending_payload)
        {
            return Ok(false);
        }
        if let Some((asset, _)) = self.active_document()
            && self.blueprint_snapshot().is_some_and(|snapshot| {
                snapshot.asset == asset && snapshot.edit_cursor == Some(cursor)
            })
        {
            return Ok(true);
        }
        match self.active_document() {
            Some((asset, EditorKind::Blueprint)) => {
                Ok(self.session_blueprint_projection().is_some_and(|snapshot| {
                    snapshot.asset == asset && snapshot.edit_cursor == Some(cursor)
                }))
            }
            Some((_, EditorKind::Ui)) => Ok(self.session_ui_projection_ready(cursor)),
            Some((asset, EditorKind::Scene | EditorKind::Prefab)) => Ok(self
                .scene
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.scene_asset == asset)
                && self.scene.session_cursor == Some(cursor)
                && !self.scene.refresh_requested
                && self.scene.error.is_none()),
            _ => Ok(true),
        }
    }
}

pub(super) fn author_body_changed(changes: &[cell_project::ProjectChange], asset: AssetId) -> bool {
    author_body_assets(changes).contains(&asset)
}

fn author_body_assets(
    changes: &[cell_project::ProjectChange],
) -> std::collections::BTreeSet<AssetId> {
    changes
        .iter()
        .filter_map(|change| match change {
            cell_project::ProjectChange::Semantic { asset, .. }
            | cell_project::ProjectChange::AssetDependenciesChanged { asset, .. } => Some(*asset),
            cell_project::ProjectChange::EntryRemoved {
                target: ProjectEntryRef::Asset { id },
            } => Some(*id),
            _ => None,
        })
        .collect()
}
