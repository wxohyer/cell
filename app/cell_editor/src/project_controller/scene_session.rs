//! 场景快照校验、失效与状态重置、会话编辑执行、保存事务与增量刷新调度。

use super::*;

impl ProjectController {
    pub(super) fn current_scene_snapshot(
        &self,
    ) -> Result<&SceneResourceSnapshot, ProjectControllerOutcome> {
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

    pub(super) fn reject_stale_scene_input(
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

    pub(super) fn scene_request_key(&self) -> Option<SceneRequestKey> {
        Some(SceneRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            scene: self.active_scene_asset()?,
            generation: self.scene.generation.load(Ordering::Acquire),
        })
    }

    pub(super) fn scene_request_is_current(&self, key: SceneRequestKey) -> bool {
        self.scene_request_key() == Some(key)
    }

    pub(super) fn reset_scene_state(&mut self) {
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

    pub(super) fn invalidate_scene_snapshot(&mut self) {
        self.invalidate_ui_snapshot();
        self.invalidate_scene_snapshot_only();
    }

    pub(super) fn invalidate_scene_snapshot_only(&mut self) {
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

    pub(super) fn select_browser_asset(
        &mut self,
        entry: &ProjectBrowserEntryRef,
    ) -> ProjectControllerOutcome {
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

    pub(super) fn execute_scene_edit(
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
        // Document projects publish through the same SaveAll ticket as Blueprint.
        // Keep target validation above and the project-session scoped save path intact.
        if session.document_session().is_some() && matches!(request, SceneEditRequest::Save { .. })
        {
            return self.dispatch_document_save(session, Some(key.scene));
        }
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
    pub(super) fn execute_scene_session_author(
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
    pub(super) fn save_scene_session_edits(&mut self, label: &str) -> ProjectControllerOutcome {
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
    pub(super) fn resync_scene_session_scalar(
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
    pub(super) fn start_scene_refresh(&mut self) -> Option<ProjectControllerOutcome> {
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
            self.scene.selection.clear();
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
}
