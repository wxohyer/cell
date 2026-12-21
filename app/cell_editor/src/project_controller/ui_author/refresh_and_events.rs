//! UI 快照刷新调度、资格轮询、异步任务事件回填与本地/文档结果应用。

use super::*;

impl ProjectController {
    pub(super) fn ui_request_key(&self) -> Option<UiRequestKey> {
        Some(UiRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            asset: self.active_ui_asset()?,
            generation: self.authoring.ui_author.generation.load(Ordering::Acquire),
        })
    }
    pub(in crate::project_controller) fn reset_ui_state(&mut self) {
        self.authoring.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        self.authoring.ui_author = UiControllerState {
            generation: self.authoring.ui_author.generation.clone(),
            ..Default::default()
        };
    }
    pub(in crate::project_controller) fn invalidate_ui_snapshot(&mut self) {
        self.clear_ui_snapshot_qualification();
        self.authoring.ui_author.font_receipt = None;
        self.authoring.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        self.authoring.ui_author.refresh_requested =
            self.active_ui_asset().is_some() && self.session.is_some();
        self.authoring.ui_author.error = self
            .authoring.ui_author
            .refresh_requested
            .then(|| "正在读取 UI…".into());
    }
    /// Device-independent view demand for the existing immutable UI reader.
    /// Reactivation never copies the Logic projection into an author document.
    pub(crate) fn set_ui_layout_projection_active(
        &mut self,
        active: bool,
    ) -> Option<ProjectControllerOutcome> {
        self.authoring.ui_author.layout_projection_active = active;
        if active && self.authoring.ui_author.layout_projection_deferred {
            self.authoring.ui_author.layout_projection_deferred = false;
            self.authoring.ui_author.refresh_requested = true;
            return self.start_ui_refresh();
        }
        None
    }

    pub fn ui_refresh(&mut self) -> ProjectControllerOutcome {
        self.invalidate_ui_snapshot();
        self.start_ui_refresh()
            .unwrap_or_else(|| outcome(self.ui_status()))
    }
    pub(super) fn clear_ui_snapshot_qualification(&mut self) {
        if let Some(retained) = self.authoring.ui_author.snapshot_qualification.take()
            && self.authoring.ui_author.pending == Some(retained.key)
        {
            self.authoring.ui_author.pending = None;
        }
    }

    pub(super) fn retire_ui_qualification_publication(
        &mut self,
        key: UiRequestKey,
        session: &ProjectSessionHandle,
        binding_generation: u64,
    ) {
        let _ = (key, session, binding_generation);
    }

    pub(super) fn fail_ui_snapshot_qualification(
        &mut self,
        key: UiRequestKey,
        session: &ProjectSessionHandle,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.retire_ui_qualification_publication(key, session, self.session_binding_generation);
        self.clear_ui_snapshot_qualification();
        self.authoring.ui_author.refresh_requested = false;
        self.authoring.ui_author.error = Some(error.to_string());
        scene_port_outcome(error)
    }

    pub(super) fn defer_ui_snapshot_qualification(
        &mut self,
        key: UiRequestKey,
        session: ProjectSessionHandle,
        snapshot: Arc<UiAuthorSnapshot>,
        attempts: u8,
        error: Option<ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if attempts >= MAX_UI_SNAPSHOT_QUALIFICATION_ATTEMPTS {
            let error = error.expect("only an actual Busy probe consumes an attempt");
            return self.fail_ui_snapshot_qualification(key, &session, error);
        }
        self.authoring.ui_author.snapshot_qualification = Some(UiSnapshotQualification {
            key,
            snapshot,
            session,
            binding_generation: self.session_binding_generation,
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.authoring.ui_author.pending = Some(key);
        self.authoring.ui_author.refresh_requested = true;
        self.authoring.ui_author.error = Some("UI 快照等待原来源资格校验…".into());
        outcome("UI 快照等待原来源资格校验…")
    }

    pub(super) fn poll_ui_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.authoring.ui_author.snapshot_qualification.as_ref()?;
        if self.ui_request_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the request flags owned by this exact old key. A
            // newer document generation may already own a different request.
            let owns_request = self.authoring.ui_author.pending == Some(retained.key)
                && self.ui_request_key() == Some(retained.key);
            let (key, session, binding_generation) = (
                retained.key,
                retained.session.clone(),
                retained.binding_generation,
            );
            self.retire_ui_qualification_publication(key, &session, binding_generation);
            self.clear_ui_snapshot_qualification();
            if owns_request {
                self.authoring.ui_author.refresh_requested = false;
                self.authoring.ui_author.error = Some("UI 快照来源已退休，请重新打开或刷新".into());
            }
            return Some(outcome("已忽略退役来源的 UI 资格校验候选"));
        }
        // Drain the actual original read/publication first. Waiting or rendering
        // frames never spends an attempt at a still-busy source qualification.
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < retained.due
        {
            return None;
        }
        let key = retained.key;
        let session = retained.session.clone();
        let snapshot = retained.snapshot.clone();
        Some(self.apply_ui_event(UiTaskEvent::Loaded {
            key,
            session,
            result: Ok(snapshot),
        }))
    }

    /// Exact outstanding read work, independent of whether an old UI view is
    /// still active. Accepted result delivery must finish its metadata phase;
    /// dirty/error state alone is never a scheduling signal.
    pub(in crate::project_controller) fn ui_refresh_needed(&self) -> bool {
        self.authoring.ui_author.refresh_requested || self.authoring.ui_author.snapshot_qualification.is_some()
    }

    pub(in crate::project_controller) fn start_ui_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        if self.authoring.ui_author.snapshot_qualification.is_some() {
            return self.poll_ui_snapshot_qualification();
        }
        if self.background_read_in_flight() {
            return None;
        }
        if !self.authoring.ui_author.refresh_requested || self.tasks.is_pending() {
            return None;
        }
        self.authoring.ui_author.refresh_requested = false;
        self.authoring.ui_author.layout_projection_deferred = false;
        let key = self.ui_request_key()?;
        let session = self.session.as_ref()?.clone();
        let current = match session.current_explorer_snapshot() {
            Ok(s) => s,
            Err(e) => {
                self.authoring.ui_author.error = Some(e.to_string());
                return Some(scene_port_outcome(e));
            }
        };
        if current.project_id != key.project
            || !current.entries.iter().any(|e| {
                e.key == (ProjectEntryRef::Asset { id: key.asset })
                    && e.kind
                        == (ProjectEntryKind::Asset {
                            asset_kind: AssetKind::Custom("ui".into()),
                        })
            })
        {
            self.authoring.ui_author.snapshot = None;
            self.authoring.ui_author.asset = None;
            self.authoring.ui_author.selected = None;
            self.authoring.ui_author.error = Some("打开的 UI 资源已不存在".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 UI 资源已不存在",
            ));
        }
        self.authoring.ui_author.pending = Some(key);
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let read_context = OperationContext::default();
                    let revision = ProjectRevision::new(current.generation);
                    let request = ProjectAuthorDocumentRequest {
                        project: key.project,
                        asset: key.asset,
                        expected_project_revision: revision,
                        max_bytes: LayoutBudget::default().max_bytes as u64,
                    };
                    let author = crate::run_input::read_with_backoff(&read_context, || {
                        session.read_author_document(request.clone(), read_context.clone())
                    })
                    .await?;
                    if author.project != key.project
                        || author.asset != key.asset
                        || author.project_revision != revision
                    {
                        return Err(failure(
                            ProjectSessionErrorCode::InvalidTarget,
                            "UI 快照身份不一致",
                        ));
                    }
                    decode_ui_author_snapshot(
                        key.project,
                        key.asset,
                        revision,
                        author.document,
                    )
                }
                .await;
                ProjectTaskEvent::Ui(UiTaskEvent::Loaded {
                    key,
                    session,
                    result,
                })
            },
            "正在读取 UI…".into(),
        );
        if result.error_code.is_some() {
            self.authoring.ui_author.pending = None;
            self.authoring.ui_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(in crate::project_controller) fn apply_ui_event(&mut self, event: UiTaskEvent) -> ProjectControllerOutcome {
        match event {
            UiTaskEvent::ResourceEdited {
                source,
                result,
                delivery,
                apply_started,
            } => self.apply_ui_resource_submit_result(*source, result, delivery, apply_started),
            UiTaskEvent::Loaded {
                key,
                session,
                result,
            } => {
                if !self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    return outcome("已忽略退役来源的 UI 读取回执");
                }
                // A same-source receipt still completes its own retired read.
                // It cannot install an old generation or clear another read key.
                if self.authoring.ui_author.pending == Some(key) {
                    self.authoring.ui_author.pending = None;
                }
                if self.ui_request_key() != Some(key) {
                    return outcome("已忽略退役来源的 UI 读取回执");
                }
                match result {
                    Ok(s) => {
                        let previous_attempts = self
                            .authoring.ui_author
                            .snapshot_qualification
                            .as_ref()
                            .filter(|retained| {
                                retained.key == key
                                    && retained.binding_generation
                                        == self.session_binding_generation
                                    && ProjectSessionHandle::ptr_eq(&retained.session, &session)
                                    && Arc::ptr_eq(&retained.snapshot, &s)
                            })
                            .map_or(0, |retained| retained.attempts);
                        self.authoring.ui_author.refresh_requested = false;
                        if self.tasks.is_pending()
                            || self.background_read_in_flight()
                            || self.session_save_pending()
                        {
                            #[cfg(test)]
                            eprintln!(
                                "R6_UI_LOADED_QUALIFICATION stage=await_original_io attempts={previous_attempts} key={key:?}"
                            );
                            return self.defer_ui_snapshot_qualification(
                                key,
                                session,
                                s,
                                previous_attempts,
                                None,
                            );
                        }
                        let attempts = previous_attempts + 1;
                        let snapshot_proof = session.current_explorer_snapshot();
                        let current = match snapshot_proof {
                            Ok(v) => v,
                            Err(e) => {
                                #[cfg(test)]
                                eprintln!(
                                    "R6_UI_LOADED_QUALIFICATION stage=snapshot code={:?} key={key:?} binding={} pending={:?}",
                                    e.code(),
                                    self.session_binding_generation,
                                    self.authoring.ui_author.pending
                                );
                                if e.code() == ProjectSessionErrorCode::Busy {
                                    return self.defer_ui_snapshot_qualification(
                                        key,
                                        session,
                                        s,
                                        attempts,
                                        Some(e),
                                    );
                                }
                                return self.fail_ui_snapshot_qualification(key, &session, e);
                            }
                        };
                        if s.project != key.project
                            || s.asset != key.asset
                            || current.project_id != key.project
                            || current.generation != s.project_revision.value()
                        {
                            self.invalidate_ui_snapshot();
                            return outcome("UI 版本已变化，正在重新读取…");
                        }
                        // Recheck the actual asset permission on this exact original
                        // source/PR before closing its author cursor. A catalog or
                        // a previously decoded body is never a fresh view grant.
                        let authorization = session.authorize_asset_views(
                            key.project,
                            &[key.asset],
                            s.project_revision,
                        );
                        if let Err(error) = authorization {
                            #[cfg(test)]
                            eprintln!(
                                "R6_UI_LOADED_QUALIFICATION stage=asset_view code={:?} key={key:?}",
                                error.code()
                            );
                            if error.code() == ProjectSessionErrorCode::Busy {
                                return self.defer_ui_snapshot_qualification(
                                    key,
                                    session,
                                    s,
                                    attempts,
                                    Some(error),
                                );
                            }
                            return self.fail_ui_snapshot_qualification(key, &session, error);
                        }
                        self.clear_ui_snapshot_qualification();
                        self.authoring.ui_author.sync_layout_selection(&s);
                        self.authoring.ui_author.font_receipt = None;
                        self.authoring.ui_author.snapshot = Some(s);
                        self.authoring.ui_author.error = None;
                        outcome(self.ui_status())
                    }
                    Err(e) => {
                        self.clear_ui_snapshot_qualification();
                        self.authoring.ui_author.refresh_requested = false;
                        self.authoring.ui_author.error = Some(e.to_string());
                        scene_port_outcome(e)
                    }
                }
            }
            UiTaskEvent::Edited { key, label, result } => {
                if self.authoring.ui_author.pending == Some(key) {
                    self.authoring.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                if self
                    .authoring.ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.authoring.ui_author.select_created = match result.as_ref() {
                        Ok(result)
                            if current
                                && matches!(
                                    result.status,
                                    cell_project::ProjectCommandStatus::Applied
                                        | cell_project::ProjectCommandStatus::AcceptedInSession
                                ) =>
                        {
                            let added = added_ui_nodes(&result.diff.changes, key.asset);
                            Some(UiCreatedSelection {
                                key,
                                applied: Some((result.revision, added)),
                            })
                        }
                        _ => None,
                    };
                }
                match result {
                    Ok(result)
                        if self
                            .session
                            .as_ref()
                            .is_some_and(|s| s.manifest().project_id == key.project) =>
                    {
                        let rejected = current
                            && matches!(
                                result.status,
                                cell_project::ProjectCommandStatus::Validated
                                    | cell_project::ProjectCommandStatus::Rejected
                                    | cell_project::ProjectCommandStatus::Conflict
                                    | cell_project::ProjectCommandStatus::Unsupported
                            );
                        let mut outcome = if self.try_apply_ui_local_result(key, &result) {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::preserve_ui_snapshot(),
                            })
                        } else {
                            self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result,
                                label,
                                effects: CommandCompletionEffects::default(),
                            })
                        };
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        outcome
                    }
                    Ok(_) => outcome("原项目 UI 操作已完成"),
                    Err(e) if current => {
                        self.authoring.ui_author.select_created = None;
                        self.invalidate_ui_snapshot();
                        self.authoring.ui_author.error = Some(e.to_string());
                        let rejected = definitive_ui_edit_rejection(e.code());
                        let mut outcome = scene_port_outcome(e);
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        outcome
                    }
                    Err(_) => outcome(self.ui_status()),
                }
            }
        }
    }


    pub(super) fn try_apply_ui_local_result(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        self.authoring.ui_author.font_receipt = None;
        let document_accepted = result.status
            == cell_project::ProjectCommandStatus::AcceptedInSession
            && self
                .session
                .as_ref()
                .is_some_and(|source| source.document_session().is_some());
        if !(document_accepted || result.status == cell_project::ProjectCommandStatus::Applied)
            || self.ui_request_key() != Some(key)
        {
            return false;
        }
        let Some(snapshot) = self.authoring.ui_author.snapshot.as_ref() else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || result.diff.from_revision != snapshot.project_revision
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let Some(document) = snapshot.document.as_ref() else {
            return false;
        };
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.asset
            || *dirty_asset != key.asset
            || *before != snapshot.document_revision
            || *after == *before
        {
            return false;
        }
        if before.checked_add(1) == Some(*after)
            && let Ok(patch) = ui_editor::LabelFontPatch::prepare(key.asset, document, diff)
        {
            self.clear_ui_snapshot_qualification();
            let snapshot = Arc::make_mut(
                self.authoring
                    .ui_author
                    .snapshot
                    .as_mut()
                    .expect("checked snapshot"),
            );
            patch
                .apply(snapshot.document.as_mut().expect("checked document"))
                .expect("validated patch");
            snapshot.project_revision = result.revision;
            snapshot.document_revision = *after;
            snapshot.dirty = *dirty;
            self.authoring.ui_author.font_receipt = Some(UiFontReceipt {
                project: key.project,
                asset: key.asset,
                project_revision: result.revision,
                before_revision: *before,
                after_revision: *after,
                patch,
            });
            self.authoring.ui_author.error = None;
            self.authoring.ui_author.refresh_requested = false;
            return true;
        }
        let Some(working) = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
            .and_then(|source| source.current_open_document(key.asset).ok())
            .filter(|author| {
                author.baseline.project() == key.project
                    && author.baseline.asset() == key.asset
                    && author.baseline.project_revision() == result.revision
                    && author.baseline.document_revision() == *after
                    && author.dirty == *dirty
            })
            .and_then(|author| {
                author
                    .working
                    .component(ui_editor::owning_working::UI_OWNING_WORKING_COMPONENT)
                    .and_then(ui_editor::owning_working::UiWorkingLayout::from_component)
            })
        else {
            return false;
        };
        let Some(patch) = working.layout_read_patch(document, diff) else {
            return false;
        };
        self.clear_ui_snapshot_qualification();
        let snapshot_arc = self
            .authoring
            .ui_author
            .snapshot
            .as_mut()
            .expect("checked snapshot");
        {
            let snapshot = Arc::make_mut(snapshot_arc);
            patch.apply(snapshot.document.as_mut().expect("checked document"));
            snapshot.project_revision = result.revision;
            snapshot.document_revision = *after;
            snapshot.dirty = *dirty;
        }
        let updated = Arc::clone(snapshot_arc);
        self.authoring.ui_author.sync_layout_selection(&updated);
        self.authoring.ui_author.error = None;
        self.authoring.ui_author.refresh_requested = false;
        true
    }

    pub(in crate::project_controller) fn try_apply_document_ui_result(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some(key) = self.ui_request_key() else {
            return false;
        };
        let Some(source) = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
        else {
            return false;
        };
        let Ok(author) = source.current_open_document(key.asset) else {
            return false;
        };
        if author.baseline.project_revision() != result.revision {
            return false;
        }
        self.try_apply_ui_local_result(key, result)
    }


    pub(in crate::project_controller) fn ui_task_failed(&mut self) {
        self.authoring.ui_author.select_created = None;
        if self.authoring.ui_author.pending.take().is_some() {
            self.invalidate_ui_snapshot();
        }
    }
}
