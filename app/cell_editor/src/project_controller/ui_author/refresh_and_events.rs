//! UI 快照刷新调度、资格轮询、异步任务事件回填与本地/文档结果应用。

use super::*;

impl ProjectController {
    pub(super) fn ui_request_key(&self) -> Option<UiRequestKey> {
        Some(UiRequestKey {
            project: self.session.as_ref()?.manifest().project_id,
            asset: self.active_ui_asset()?,
            generation: self.ui_author.generation.load(Ordering::Acquire),
        })
    }
    pub(in crate::project_controller) fn reset_ui_state(&mut self) {
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        self.ui_author = UiControllerState {
            generation: self.ui_author.generation.clone(),
            #[cfg(feature = "memory-authoring-test")]
            session_edits,
            ..Default::default()
        };
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn retire_session_ui_projection(&mut self) {
        self.invalidate_ui_snapshot();
        self.ui_author.snapshot = None;
        // pending/resource_pending/resource_receipt belong to original writes,
        // and their late definite outcomes must still be consumed normally.
    }
    pub(in crate::project_controller) fn invalidate_ui_snapshot(&mut self) {
        self.clear_ui_snapshot_qualification();
        #[cfg(feature = "memory-authoring-test")]
        {
            self.ui_author.publication_read = None;
            self.ui_author.property_receipt = None;
            self.ui_author.root_lease = None;
            self.ui_author.accepted_projection = None;
        }
        self.ui_author.font_receipt = None;
        #[cfg(feature = "memory-authoring-test")]
        {
            self.ui_author.deferred_projection = None;
        }
        self.ui_author.generation.fetch_add(1, Ordering::AcqRel);
        self.ui_author.refresh_requested =
            self.active_ui_asset().is_some() && self.session.is_some();
        self.ui_author.error = self
            .ui_author
            .refresh_requested
            .then(|| "正在读取 UI…".into());
    }
    /// Device-independent view demand for the existing immutable UI reader.
    /// Reactivation never copies the Logic projection into an author document.
    pub(crate) fn set_ui_layout_projection_active(
        &mut self,
        active: bool,
    ) -> Option<ProjectControllerOutcome> {
        self.ui_author.layout_projection_active = active;
        if active && self.ui_author.layout_projection_deferred {
            self.ui_author.layout_projection_deferred = false;
            self.ui_author.refresh_requested = true;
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
        if let Some(retained) = self.ui_author.snapshot_qualification.take()
            && self.ui_author.pending == Some(retained.key)
        {
            self.ui_author.pending = None;
        }
    }

    pub(super) fn retire_ui_qualification_publication(
        &mut self,
        key: UiRequestKey,
        session: &ProjectSessionHandle,
        binding_generation: u64,
    ) {
        #[cfg(feature = "memory-authoring-test")]
        if self
            .ui_author
            .publication_read
            .as_ref()
            .is_some_and(|read| {
                read.key == key
                    && read.binding_generation == binding_generation
                    && ProjectSessionHandle::ptr_eq(&read.session, session)
            })
        {
            self.ui_author.publication_read = None;
        }
        #[cfg(not(feature = "memory-authoring-test"))]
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
        self.ui_author.refresh_requested = false;
        self.ui_author.error = Some(error.to_string());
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
        self.ui_author.snapshot_qualification = Some(UiSnapshotQualification {
            key,
            snapshot,
            session,
            binding_generation: self.session_binding_generation,
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.ui_author.pending = Some(key);
        self.ui_author.refresh_requested = true;
        self.ui_author.error = Some("UI 快照等待原来源资格校验…".into());
        outcome("UI 快照等待原来源资格校验…")
    }

    pub(super) fn poll_ui_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.ui_author.snapshot_qualification.as_ref()?;
        if self.ui_request_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the request flags owned by this exact old key. A
            // newer document generation may already own a different request.
            let owns_request = self.ui_author.pending == Some(retained.key)
                && self.ui_request_key() == Some(retained.key);
            let (key, session, binding_generation) = (
                retained.key,
                retained.session.clone(),
                retained.binding_generation,
            );
            self.retire_ui_qualification_publication(key, &session, binding_generation);
            self.clear_ui_snapshot_qualification();
            if owns_request {
                self.ui_author.refresh_requested = false;
                self.ui_author.error = Some("UI 快照来源已退休，请重新打开或刷新".into());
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
        #[cfg(feature = "memory-authoring-test")]
        if self.ui_author.receipt_delivery.is_some() || self.ui_author.accepted_projection.is_some()
        {
            return true;
        }
        self.ui_author.refresh_requested || self.ui_author.snapshot_qualification.is_some()
    }

    pub(in crate::project_controller) fn start_ui_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(mut pending) = self.ui_author.receipt_delivery.take() {
            let same_session = self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session));
            if !same_session {
                return Some(outcome("UI 接受状态已保留，旧视图回执读取已退休"));
            }
            // A same-Session accepted command still owns project metadata when
            // its old view key retires. Finish the exact original result read;
            // SessionEdited records it before checking the old projection key.
            // Never apply that old view's delivery to the newly active view.
            if self.tasks.is_pending() || web_time::Instant::now() < pending.due {
                self.ui_author.receipt_delivery = Some(pending);
                return None;
            }
            match super::blueprint_author::read_accepted_result_page(
                pending.session.as_ref(),
                &pending.receipt,
                &mut pending.bytes,
                &mut pending.offset,
            ) {
                Ok(Some(result)) => {
                    return Some(self.apply_ui_event(UiTaskEvent::SessionEdited {
                        key: pending.key,
                        session: pending.session,
                        label: pending.label,
                        result: Ok(result),
                        delivery: None,
                    }));
                }
                Ok(None) => pending.retries = 0,
                Err(error)
                    if error.code() == ProjectSessionErrorCode::Busy && pending.retries < 3 =>
                {
                    pending.retries += 1;
                    pending.due = web_time::Instant::now()
                        + std::time::Duration::from_millis(25_u64 << pending.retries);
                }
                Err(error) => {
                    self.invalidate_ui_snapshot();
                    // Without the full Diff no cached author qualification can
                    // be advanced from its old cursor. Re-read wanted current
                    // sources through their existing gates, including a Scene
                    // opened after this UI command was already accepted.
                    self.retire_blueprint_projection();
                    self.invalidate_scene_snapshot_only();
                    return Some(outcome(format!(
                        "UI 已接受；完整回执不可读，视图将重新读取：{error}"
                    )));
                }
            }
            self.ui_author.receipt_delivery = Some(pending);
            return None;
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some((key, session, accepted)) = self.ui_author.accepted_projection.take() {
            if self.ui_request_key() == Some(key)
                && self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
            {
                match self.project_accepted_ui_fields(key, session.as_ref(), &accepted) {
                    Ok(true) => return Some(outcome("UI 已接受并更新")),
                    Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                        self.ui_author.accepted_projection = Some((key, session, accepted));
                        return None;
                    }
                    _ => {
                        self.ui_author.refresh_requested = true;
                        self.ui_author.error = Some("UI 已接受，回显等待重新读取".into());
                    }
                }
            }
        }
        if self.ui_author.snapshot_qualification.is_some() {
            return self.poll_ui_snapshot_qualification();
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return Some(scene_port_outcome(error));
        }
        if self.background_read_in_flight() {
            return None;
        }
        if !self.ui_author.refresh_requested || self.tasks.is_pending() {
            return None;
        }
        self.ui_author.refresh_requested = false;
        self.ui_author.layout_projection_deferred = false;
        let key = self.ui_request_key()?;
        let session = self.session.as_ref()?.clone();
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.ui_author.session_edits;
        let current = match session.current_explorer_snapshot() {
            Ok(s) => s,
            Err(e) => {
                self.ui_author.error = Some(e.to_string());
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
            self.ui_author.snapshot = None;
            self.ui_author.asset = None;
            self.ui_author.selected = None;
            self.ui_author.error = Some("打开的 UI 资源已不存在".into());
            return Some(scene_controller_error(
                ProjectSessionErrorCode::NotFound,
                "打开的 UI 资源已不存在",
            ));
        }
        self.ui_author.pending = Some(key);
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let read_context = OperationContext::default();
                    let revision = ProjectRevision::new(current.generation);
                    #[cfg(feature = "memory-authoring-test")]
                    let cursor = if session_edits {
                        Some(
                            crate::run_input::read_with_backoff(&read_context, || async {
                                session.edit_cursor()
                            })
                            .await?,
                        )
                    } else if session.document_session().is_some() {
                        session.author_cursor()?
                    } else {
                        None
                    };
                    #[cfg(feature = "memory-authoring-test")]
                    if session_edits && let Some(cursor) = cursor {
                        match crate::run_input::read_with_backoff(&read_context, || async {
                            session.session_author_image(
                                key.project,
                                key.asset,
                                revision,
                                cursor,
                                LayoutBudget::default().max_bytes as u64,
                            )
                        })
                        .await
                        {
                            Ok(image) => {
                                if image.project != key.project
                                    || image.asset != key.asset
                                    || image.published_revision != revision
                                    || image.cursor != cursor
                                {
                                    return Err(failure(
                                        ProjectSessionErrorCode::InvalidTarget,
                                        "UI 会话作者映像身份不一致",
                                    ));
                                }
                                return decode_ui_author_snapshot(
                                    key.project,
                                    key.asset,
                                    revision,
                                    image.document,
                                    Some(cursor),
                                );
                            }
                            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {}
                            Err(error) => return Err(error),
                        }
                    }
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
                    #[cfg(feature = "memory-authoring-test")]
                    if let Some(cursor) = cursor
                        && crate::run_input::read_with_backoff(&read_context, || async {
                            if session_edits {
                                session.edit_cursor().map(Some)
                            } else {
                                session.author_cursor()
                            }
                        })
                        .await?
                            != Some(cursor)
                    {
                        return Err(failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "UI 读取期间会话编辑序列已变化",
                        ));
                    }
                    decode_ui_author_snapshot(
                        key.project,
                        key.asset,
                        revision,
                        author.document,
                        #[cfg(feature = "memory-authoring-test")]
                        cursor,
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
            self.ui_author.pending = None;
            self.ui_author.error = Some(result.status.clone());
        }
        Some(result)
    }
    pub(in crate::project_controller) fn apply_ui_event(&mut self, event: UiTaskEvent) -> ProjectControllerOutcome {
        match event {
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionReceipt {
                key,
                session,
                label,
                result,
            } => {
                if result
                    .as_ref()
                    .is_ok_and(|receipt| receipt.project != key.project)
                    || session.manifest().project_id != key.project
                {
                    return outcome("UI 编辑结果的项目来源不一致，等待核对原请求");
                }
                match result {
                    Err(error) => self.apply_ui_event(UiTaskEvent::SessionEdited {
                        key,
                        session,
                        label,
                        result: Err(error),
                        delivery: None,
                    }),
                    Ok(receipt) => match receipt.into_inline_result() {
                        Ok(result) => self.apply_ui_event(UiTaskEvent::SessionEdited {
                            key,
                            session,
                            label,
                            result: Ok(result),
                            delivery: None,
                        }),
                        Err(receipt) => {
                            // The compact acceptance edge is complete even when
                            // its change set needs several bounded reads. Record
                            // recovery/history now; missing pages are never an
                            // empty authoritative Diff or a rejected command.
                            self.session_recovery.accepted_receipt(
                                key.project,
                                session.clone(),
                                &receipt,
                            );
                            let same_binding = self
                                .session
                                .as_ref()
                                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                            let current = self.ui_request_key() == Some(key) && same_binding;
                            if self.ui_author.pending == Some(key) {
                                self.ui_author.pending = None;
                            }
                            if same_binding {
                                self.model.can_undo = receipt.history.can_undo;
                                self.model.can_redo = receipt.history.can_redo;
                                if receipt.status
                                    == cell_project::ProjectSessionEditStatus::AcceptedInSession
                                    && receipt.from != receipt.to
                                    && let Some(item) = self
                                        .model
                                        .items
                                        .iter_mut()
                                        .find(|item| item.key == key.asset.to_string())
                                {
                                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                                }
                            }
                            if current {
                                self.ui_author.error = Some("UI 已接受，完整变更待读取".into());
                            }
                            self.ui_author.receipt_delivery = Some(UiPendingReceipt {
                                key,
                                session,
                                label,
                                receipt,
                                bytes: Vec::new(),
                                offset: 0,
                                due: web_time::Instant::now(),
                                retries: 0,
                            });
                            outcome("UI 已接受，完整变更待读取")
                        }
                    },
                }
            }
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
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                if self.ui_request_key() != Some(key) {
                    return outcome("已忽略退役来源的 UI 读取回执");
                }
                #[cfg(feature = "memory-authoring-test")]
                let publication = self
                    .ui_author
                    .publication_read
                    .as_ref()
                    .filter(|read| read.key == key)
                    .cloned();
                #[cfg(feature = "memory-authoring-test")]
                if publication.as_ref().is_some_and(|read| {
                    read.binding_generation != self.session_binding_generation
                        || !self.session.as_ref().is_some_and(|current| {
                            ProjectSessionHandle::ptr_eq(current, &read.session)
                        })
                }) {
                    self.ui_author.publication_read = None;
                    return outcome("原保存回显来源已退休");
                }
                match result {
                    Ok(s) => {
                        let previous_attempts = self
                            .ui_author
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
                        self.ui_author.refresh_requested = false;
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
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let snapshot_proof = snapshot_qualification_tests::at_proof(
                            snapshot_qualification_tests::ProofStage::Snapshot,
                            || session.current_explorer_snapshot(),
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let snapshot_proof = session.current_explorer_snapshot();
                        let current = match snapshot_proof {
                            Ok(v) => v,
                            Err(e) => {
                                #[cfg(test)]
                                eprintln!(
                                    "R6_UI_LOADED_QUALIFICATION stage=snapshot code={:?} key={key:?} binding={} pending={:?}",
                                    e.code(),
                                    self.session_binding_generation,
                                    self.ui_author.pending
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
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let authorization = snapshot_qualification_tests::at_proof(
                            snapshot_qualification_tests::ProofStage::AssetView,
                            || {
                                session.authorize_asset_views(
                                    s.project,
                                    &[s.asset],
                                    s.project_revision,
                                )
                            },
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let authorization = session.authorize_asset_views(
                            s.project,
                            &[s.asset],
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
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(cursor) = s.edit_cursor {
                            #[cfg(all(test, not(target_arch = "wasm32")))]
                            let cursor_proof = snapshot_qualification_tests::at_proof(
                                snapshot_qualification_tests::ProofStage::Cursor,
                                || session.author_cursor(),
                            );
                            #[cfg(not(all(test, not(target_arch = "wasm32"))))]
                            let cursor_proof = session.author_cursor();
                            match cursor_proof {
                                Ok(Some(current)) if current == cursor => {}
                                Ok(_) => {
                                    self.invalidate_ui_snapshot();
                                    return outcome("UI 作者游标已变化，正在重新读取…");
                                }
                                Err(error) => {
                                    #[cfg(test)]
                                    eprintln!(
                                        "R6_UI_LOADED_QUALIFICATION stage=cursor code={:?} key={key:?} binding={} pending={:?}",
                                        error.code(),
                                        self.session_binding_generation,
                                        self.ui_author.pending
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
                                    return self
                                        .fail_ui_snapshot_qualification(key, &session, error);
                                }
                            }
                        }
                        self.clear_ui_snapshot_qualification();
                        self.ui_author.sync_layout_selection(&s);
                        self.ui_author.font_receipt = None;
                        self.ui_author.snapshot = Some(s);
                        self.ui_author.error = None;
                        #[cfg(feature = "memory-authoring-test")]
                        {
                            self.ui_author.deferred_projection = None;
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(read) = publication {
                            log::debug!(target:"cell_editor::ui_publication", "UI publication read completed: command={} saved_through={:?} key={:?}",read.command,read.saved_through,read.key);
                            self.ui_author.publication_read = None;
                        }
                        outcome(self.ui_status())
                    }
                    Err(e) => {
                        self.clear_ui_snapshot_qualification();
                        self.ui_author.refresh_requested = false;
                        #[cfg(feature = "memory-authoring-test")]
                        if publication.is_some() {
                            self.ui_author.publication_read = None;
                            self.ui_author.error =
                                Some(format!("保存已完成，UI 回显读取失败：{e}"));
                            return outcome(self.ui_status());
                        }
                        self.ui_author.error = Some(e.to_string());
                        scene_port_outcome(e)
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionEdited {
                key,
                session,
                label,
                result,
                delivery,
            } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                let accepted = match result {
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(result) => {
                        if current {
                            self.ui_author.select_created = None;
                            self.ui_author.refresh_requested = true;
                        }
                        let mut outcome = scene_controller_error(
                            ProjectSessionErrorCode::RevisionConflict,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                        if current
                            && matches!(
                                result.status,
                                cell_project::ProjectSessionEditStatus::Rejected
                                    | cell_project::ProjectSessionEditStatus::Conflict
                                    | cell_project::ProjectSessionEditStatus::Unsupported
                            )
                        {
                            outcome.ui_projection_rejected = Some((key.project, key.asset));
                        }
                        return outcome;
                    }
                    Err(error) => {
                        if current {
                            self.ui_author.select_created = None;
                            self.ui_author.refresh_requested = true;
                        }
                        let rejected = current && definitive_ui_edit_rejection(error.code());
                        let mut outcome = scene_port_outcome(error);
                        outcome.ui_projection_rejected =
                            rejected.then_some((key.project, key.asset));
                        return outcome;
                    }
                };
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.project, session.clone(), &accepted);
                if !same_binding || self.current_project_id() != Some(key.project) {
                    return outcome("原项目 UI 编辑已被会话接受");
                }
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(dirty) = accepted
                    .changes
                    .iter()
                    .rev()
                    .find_map(|change| match change {
                        cell_project::ProjectChange::WorkingCopyChanged { asset, dirty }
                            if *asset == key.asset =>
                        {
                            Some(*dirty)
                        }
                        _ => None,
                    })
                    && let Some(item) = self
                        .model
                        .items
                        .iter_mut()
                        .find(|item| item.key == key.asset.to_string())
                {
                    item.state = if dirty {
                        eui_components::ProjectExplorerItemState::Dirty
                    } else {
                        eui_components::ProjectExplorerItemState::Clean
                    };
                }
                if !current {
                    self.retire_session_blueprint_for_changes(&accepted.changes);
                    return outcome("UI 编辑已接受；切回时重新投影");
                }
                // Acceptance and history are already consumed above. A read
                // failure below leaves that accepted result intact.
                match self.project_accepted_ui_fields(key, session.as_ref(), &accepted) {
                    Ok(true) => {
                        return ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ui_projection_rejected: (accepted.from == accepted.to
                                && accepted.changes.is_empty())
                            .then_some((key.project, key.asset)),
                            ..Default::default()
                        };
                    }
                    Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                        self.ui_author.accepted_projection = Some((key, session, accepted));
                        self.ui_author.error = Some("UI 已接受，等待字段投影".into());
                        return outcome("UI 已接受，等待字段投影");
                    }
                    _ => self.retire_session_blueprint_for_changes(&accepted.changes),
                }
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = Some(UiCreatedSelection {
                        key,
                        applied: Some((
                            accepted.published_revision,
                            added_ui_nodes(&accepted.changes, key.asset),
                        )),
                    });
                }
                match delivery {
                    Some(Ok(mut snapshot)) if snapshot.edit_cursor == Some(accepted.to) => {
                        let revision = self.document_revision.unwrap_or(snapshot.project_revision);
                        if !self.publication_bridge(
                            snapshot.project_revision,
                            revision,
                            accepted.to.session,
                        ) {
                            self.invalidate_ui_snapshot();
                            return outcome("UI 已接受；发布基线变化，等待重新投影");
                        }
                        Arc::make_mut(&mut snapshot).project_revision = revision;
                        let font_receipt = self.session_ui_font_receipt(key, &accepted, &snapshot);
                        self.ui_author.error = None;
                        self.ui_author.refresh_requested = false;
                        self.apply_ui_event(UiTaskEvent::Loaded {
                            key,
                            session: session.clone(),
                            result: Ok(snapshot),
                        });
                        if self.ui_author.snapshot.as_ref().is_some_and(|installed| {
                            installed.edit_cursor == Some(accepted.to)
                                && font_receipt.as_ref().is_some_and(|receipt| {
                                    receipt.after_revision == installed.document_revision
                                        && receipt.project_revision == installed.project_revision
                                })
                        }) {
                            self.ui_author.font_receipt = font_receipt;
                        }
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        self.ui_author.error = Some("UI 已接受，回显等待重新读取".into());
                        self.ui_author.refresh_requested = true;
                        outcome("UI 已接受，回显等待重新读取")
                    }
                }
            }
            #[cfg(feature = "memory-authoring-test")]
            UiTaskEvent::SessionSaved {
                key,
                session,
                label,
                result,
            } => self.apply_document_session_publication(key.project, session, label, result),
            UiTaskEvent::Edited { key, label, result } => {
                if self.ui_author.pending == Some(key) {
                    self.ui_author.pending = None;
                }
                let current = self.ui_request_key() == Some(key);
                if self
                    .ui_author
                    .select_created
                    .as_ref()
                    .is_some_and(|selection| selection.key == key)
                {
                    self.ui_author.select_created = match result.as_ref() {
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
                        self.ui_author.select_created = None;
                        self.invalidate_ui_snapshot();
                        self.ui_author.error = Some(e.to_string());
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

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn session_ui_font_receipt(
        &self,
        key: UiRequestKey,
        accepted: &cell_project::ProjectSessionEditResult,
        delivery: &UiAuthorSnapshot,
    ) -> Option<UiFontReceipt> {
        let previous = self.ui_author.snapshot.as_ref()?;
        if previous.project != key.project
            || previous.asset != key.asset
            || delivery.project != key.project
            || delivery.asset != key.asset
            || previous.edit_cursor != Some(accepted.from)
            || delivery.edit_cursor != Some(accepted.to)
        {
            return None;
        }
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: dirty_asset, ..
            },
        ] = accepted.changes.as_slice()
        else {
            return None;
        };
        if *asset != key.asset
            || *dirty_asset != key.asset
            || *before != previous.document_revision
            || before.checked_add(1) != Some(*after)
            || *after != delivery.document_revision
        {
            return None;
        }
        let patch =
            ui_editor::LabelFontPatch::prepare(key.asset, previous.document.as_ref()?, diff)
                .ok()?;
        Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: delivery.project_revision,
            before_revision: *before,
            after_revision: *after,
            patch,
        })
    }

    pub(super) fn try_apply_ui_local_result(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        self.ui_author.font_receipt = None;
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
        let Some(snapshot) = self.ui_author.snapshot.as_ref() else {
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
            || before.checked_add(1) != Some(*after)
        {
            return false;
        }
        let Ok(patch) = ui_editor::LabelFontPatch::prepare(key.asset, document, diff) else {
            return false;
        };
        let snapshot = Arc::make_mut(self.ui_author.snapshot.as_mut().expect("checked snapshot"));
        patch
            .apply(snapshot.document.as_mut().expect("checked document"))
            .expect("validated patch");
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.dirty = *dirty;
        self.ui_author.font_receipt = Some(UiFontReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: result.revision,
            before_revision: *before,
            after_revision: *after,
            patch,
        });
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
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
        #[cfg(feature = "memory-authoring-test")]
        if self.try_project_document_property(key, result, author) {
            return true;
        }
        self.try_apply_ui_local_result(key, result)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn try_project_document_property(
        &mut self,
        key: UiRequestKey,
        result: &cell_project::ProjectCommandResult,
        author: cell_project::ProjectDocumentSnapshot,
    ) -> bool {
        let [
            cell_project::ProjectChange::Semantic {
                asset,
                diff,
                before_author_revision: Some(before),
                after_author_revision: Some(after),
            },
            cell_project::ProjectChange::WorkingCopyChanged {
                asset: changed,
                dirty,
            },
        ] = result.diff.changes.as_slice()
        else {
            return false;
        };
        if *asset != key.asset
            || *changed != key.asset
            || author.baseline.project() != key.project
            || author.baseline.asset() != key.asset
            || author.baseline.document_revision() != *after
            || author.dirty != *dirty
            || result.diff.to_revision != result.revision
        {
            return false;
        }
        let from = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.diff.from_revision.value(),
        };
        let to = cell_project::ProjectEditCursor {
            session: author.baseline.session(),
            seq: result.revision.value(),
        };
        let Some(snapshot) = self.ui_author.snapshot.as_mut().and_then(Arc::get_mut) else {
            return false;
        };
        if snapshot.project != key.project
            || snapshot.asset != key.asset
            || snapshot.project_revision != result.diff.from_revision
            || snapshot.document_revision != *before
            || snapshot.edit_cursor != Some(from)
        {
            return false;
        }
        let Some(document) = snapshot.document.as_mut() else {
            return false;
        };
        let body = cell_project::ProjectDocumentBytes::from_working_state(author.working);
        let Some(layout) = ui_editor::owning_working::project_working_layout(&body) else {
            return false;
        };
        let Some(patch) = layout.layout_read_patch(document, diff) else {
            return false;
        };
        let Some(nodes) = patch.property_rows().and_then(|rows| {
            rows.map(|row| {
                Some(ui_editor_frontend::UiPropertyNodePatch {
                    before: document.nodes.get(&row.id)?.clone(),
                    after: row.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()
        }) else {
            return false;
        };
        patch.apply(document);
        snapshot.project_revision = result.revision;
        snapshot.document_revision = *after;
        snapshot.edit_cursor = Some(to);
        snapshot.dirty = *dirty;
        self.ui_author.property_receipt = Some(ui_editor_frontend::UiPropertyReceipt {
            project: key.project,
            asset: key.asset,
            project_revision: result.revision,
            before_revision: *before,
            after_revision: *after,
            before_cursor: from,
            after_cursor: to,
            nodes,
        });
        self.ui_author.font_receipt = None;
        self.ui_author.error = None;
        self.ui_author.refresh_requested = false;
        true
    }

    pub(in crate::project_controller) fn ui_task_failed(&mut self) {
        self.ui_author.select_created = None;
        if self.ui_author.pending.take().is_some() {
            self.invalidate_ui_snapshot();
        }
    }
}
