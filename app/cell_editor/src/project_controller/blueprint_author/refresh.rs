//! 蓝图快照刷新调度、资格轮询与本地投影延迟队列管理。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn blueprint_refresh_needed(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.pending_local_projection.is_some()
            || self.blueprint_author.history_receipt_delivery.is_some()
            || self.blueprint_author.receipt_delivery.is_some()
        {
            // Accepted result delivery is real read work even without an active
            // Blueprint key (for example project Undo while a plain UI is open).
            // The existing reader owns paging/backoff and retires old sources;
            // keep scheduling it until the slot is consumed or retired.
            return true;
        }
        self.blueprint_author.snapshot_qualification.is_some()
            || self.blueprint_key().is_some_and(|key| {
                self.blueprint_author.attempted != Some(key)
                    || self.blueprint_author.read_retry_requested
                    || self.blueprint_read_source_changed()
            })
    }

    pub(super) fn blueprint_read_source_changed(&self) -> bool {
        self.blueprint_author.error.is_some()
            && self
                .session
                .as_ref()
                .and_then(|session| session.author_cursor().ok())
                .is_some_and(|cursor| {
                    self.blueprint_author.read_lease.is_some_and(|(binding, previous)| {
                        binding != self.session_binding_generation
                            // An unavailable cursor is not evidence of a new
                            // epoch. In particular a failed worker capture must
                            // not turn every later Some observation into a fresh
                            // initial-plus-three read budget.
                            || previous.zip(cursor).is_some_and(|(previous, current)| previous != current)
                    })
                })
    }

    pub(super) fn defer_blueprint_read(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.error = Some(error.to_string());
        let retryable = matches!(
            error.code(),
            ProjectSessionErrorCode::Busy
                | ProjectSessionErrorCode::RevisionConflict
                | ProjectSessionErrorCode::Cancelled
        );
        self.blueprint_author.read_retry_requested =
            retryable && self.blueprint_author.read_retries < 3;
        if !self.blueprint_author.read_retry_requested
            && self.blueprint_author.initialize_owner_graph == Some((key.0, key.1))
        {
            self.blueprint_author.initialize_owner_graph = None;
        }
        #[cfg(test)]
        eprintln!(
            "R7_BLUEPRINT_READ stage=defer_full_read code={:?} operation={} key={key:?} retries={} retry_requested={}",
            error.code(),
            error.operation(),
            self.blueprint_author.read_retries,
            self.blueprint_author.read_retry_requested,
        );
        // An owner without an inline canvas offers creation or Library navigation.
        // Explicit graph requests and provider/authorization errors still fail.
        if (super::author_graph::is_missing_owner_attachment(&error)
            || (error.code() == ProjectSessionErrorCode::Unsupported
                && error.operation() == "owner graph projection"
                && key.3.is_none()))
            && self.current_project_id() == Some(key.0)
            && matches!(
                self.active_document(),
                Some((
                    asset,
                    EditorKind::Ui | EditorKind::Scene | EditorKind::Prefab | EditorKind::Effect
                )) if asset == key.1
            )
        {
            return outcome(error.to_string());
        }
        // A read failure is not a rejected author command. Keep the last body
        // and its submitted pose until a matching authoritative delivery arrives.
        scene_port_outcome(error)
    }
    pub(super) fn clear_blueprint_snapshot_qualification(&mut self) {
        if let Some(retained) = self.blueprint_author.snapshot_qualification.take()
            && self.blueprint_author.attempted == Some(retained.key)
            && self.blueprint_author.generation.load(Ordering::Acquire) == retained.view_generation
        {
            self.blueprint_author.read_retry_requested = false;
        }
    }

    pub(super) fn fail_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.read_retry_requested = false;
        self.blueprint_author.error = Some(error.to_string());
        scene_port_outcome(error)
    }

    pub(super) fn defer_blueprint_snapshot_qualification(
        &mut self,
        key: (ProjectId, AssetId, u64, Option<GraphTarget>),
        cursor: Option<cell_project::ProjectEditCursor>,
        session: ProjectSessionHandle,
        snapshot: Arc<BlueprintAuthorSnapshot>,
        attempts: u8,
        error: Option<ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if attempts >= MAX_BLUEPRINT_READ_ATTEMPTS {
            #[cfg(test)]
            eprintln!(
                "R7_BLUEPRINT_READ stage=qualification_exhausted key={key:?} attempts={attempts}"
            );
            return self.fail_blueprint_snapshot_qualification(
                key,
                cursor,
                error.expect("only an actual Busy proof consumes the last attempt"),
            );
        }
        self.blueprint_author.snapshot_qualification = Some(BlueprintSnapshotQualification {
            key,
            snapshot,
            cursor,
            session,
            binding_generation: self.session_binding_generation,
            view_generation: self.blueprint_author.generation.load(Ordering::Acquire),
            attempts,
            due: web_time::Instant::now()
                + std::time::Duration::from_millis(10_u64 << attempts.min(3)),
        });
        self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.read_retry_requested = true;
        self.blueprint_author.error = Some("Blueprint 快照等待原来源资格校验…".into());
        #[cfg(test)]
        eprintln!("R7_BLUEPRINT_READ stage=defer_qualification key={key:?} attempts={attempts}");
        outcome("Blueprint 快照等待原来源资格校验…")
    }

    pub(super) fn poll_blueprint_snapshot_qualification(&mut self) -> Option<ProjectControllerOutcome> {
        let retained = self.blueprint_author.snapshot_qualification.as_ref()?;
        if self.blueprint_key() != Some(retained.key)
            || retained.binding_generation != self.session_binding_generation
            || retained.view_generation != self.blueprint_author.generation.load(Ordering::Acquire)
            || self
                .session
                .as_ref()
                .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &retained.session))
        {
            // Only retire the old candidate's own frontier. A newer key or
            // generation may already own a separate refresh demand.
            self.clear_blueprint_snapshot_qualification();
            return Some(outcome("已忽略退役来源的 Blueprint 资格校验候选"));
        }
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < retained.due
        {
            return None;
        }
        let event = BlueprintTaskEvent::Loaded {
            key: retained.key,
            session: Some(retained.session.clone()),
            cursor: retained.cursor,
            result: Ok(retained.snapshot.clone()),
        };
        Some(self.apply_blueprint_event(event))
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn blueprint_author_view_generation(&self) -> u64 {
        self.blueprint_author.generation.load(Ordering::Acquire)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn try_apply_session_blueprint_local_projection(
        &mut self,
        session: &dyn ProjectSessionPort,
        accepted: &cell_project::ProjectSessionEditResult,
    ) -> Result<(bool, bool), ProjectSessionPortError> {
        let geometry = match self.try_apply_session_blueprint_geometry(session, accepted) {
            Ok(value) => value,
            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => false,
            Err(error) => return Err(error),
        };
        if geometry {
            return Ok((true, false));
        }
        match self.try_apply_session_blueprint_content(session, accepted) {
            Ok(content) => Ok((false, content)),
            Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {
                Ok((false, false))
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn blueprint_local_projection_can_wait(
        &self,
        session: &ProjectSessionHandle,
        accepted: &cell_project::ProjectSessionEditResult,
        generation: u64,
    ) -> bool {
        let Some(key) = self.blueprint_key() else {
            return false;
        };
        self.blueprint_author.generation.load(Ordering::Acquire) == generation
            && self
                .session
                .as_ref()
                .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, session))
            && self
                .blueprint_author
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| {
                    snapshot.project == key.0
                        && snapshot.asset == key.1
                        && Some(snapshot.graph) == key.3
                        && snapshot.edit_cursor == Some(accepted.from)
                        && blueprint_local_projection_diff_scope(snapshot, accepted)
                })
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn defer_blueprint_local_projection(
        &mut self,
        session: ProjectSessionHandle,
        accepted: cell_project::ProjectSessionEditResult,
        label: String,
        generation: u64,
    ) -> bool {
        if !self.blueprint_local_projection_can_wait(&session, &accepted, generation) {
            return false;
        }
        if self
            .blueprint_author
            .pending_local_projection
            .as_ref()
            .is_some_and(|pending| {
                ProjectSessionHandle::ptr_eq(&pending.session, &session)
                    && pending.accepted.command_id == accepted.command_id
                    && pending.accepted.to == accepted.to
            })
        {
            return true;
        }
        let key = self
            .blueprint_key()
            .expect("qualified local projection scope");
        if self
            .blueprint_author
            .snapshot_qualification
            .as_ref()
            .is_some_and(|candidate| {
                candidate.binding_generation == self.session_binding_generation
                    && candidate.view_generation == generation
                    && candidate.key.0 == key.0
                    && candidate.key.1 == key.1
                    && candidate.key.3 == key.3
                    && ProjectSessionHandle::ptr_eq(&candidate.session, &session)
                    && candidate.cursor.is_some_and(|cursor| {
                        cursor.session == accepted.to.session && cursor.seq < accepted.to.seq
                    })
            })
        {
            self.clear_blueprint_snapshot_qualification();
        }
        self.blueprint_author.error = Some("Blueprint 已接受，等待局部投影读取".into());
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.pending_local_projection = Some(BlueprintPendingLocalProjection {
            key,
            session,
            binding_generation: self.session_binding_generation,
            view_generation: generation,
            accepted,
            label,
            attempts: 1,
            due: web_time::Instant::now() + std::time::Duration::from_millis(25),
        });
        true
    }

    /// Retry only reads and installation for one already accepted result. This
    /// slot neither owns a Command nor aliases the sole mutable display owner.
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn poll_blueprint_local_projection(&mut self) -> Option<ProjectControllerOutcome> {
        let mut pending = self.blueprint_author.pending_local_projection.take()?;
        let current = self.session_binding_generation == pending.binding_generation
            && self.blueprint_author.generation.load(Ordering::Acquire) == pending.view_generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session))
            && self.blueprint_key().is_some_and(|key| {
                key.0 == pending.key.0
                    && key.1 == pending.key.1
                    && key.3 == pending.key.3
                    && self.publication_bridge(
                        ProjectRevision::new(pending.key.2),
                        ProjectRevision::new(key.2),
                        pending.accepted.to.session,
                    )
            });
        if !current {
            return Some(outcome("原接受状态已保留，旧 Blueprint 局部投影已退休"));
        }
        if self.tasks.is_pending()
            || self.session_save_pending()
            || self.background_read_in_flight()
            || web_time::Instant::now() < pending.due
        {
            self.blueprint_author.pending_local_projection = Some(pending);
            return None;
        }
        if !self
            .blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| {
                snapshot.project == pending.key.0
                    && snapshot.asset == pending.key.1
                    && Some(snapshot.graph) == pending.key.3
                    && snapshot.edit_cursor == Some(pending.accepted.from)
            })
        {
            // Another qualified result already owns this presentation. Do not
            // retire or mutate its snapshot while dropping this older frontier.
            return Some(outcome("接受状态已保留，Blueprint 局部投影来源已更新"));
        }
        pending.attempts = pending.attempts.saturating_add(1);
        let projected = (|| {
            close_blueprint_projection_cursor(pending.session.as_ref(), pending.accepted.to)?;
            self.try_apply_session_blueprint_local_projection(
                pending.session.as_ref(),
                &pending.accepted,
            )
            .map(|(geometry, content)| geometry || content)
        })();
        match projected {
            Ok(true) => {
                if self.blueprint_author.full_declaration_read {
                    // A user may have requested a complete declaration source
                    // while the accepted field projection was pending.
                    self.blueprint_author.attempted = None;
                }
                if self.active_document().is_some_and(|(asset, kind)| {
                    asset == pending.key.1 && kind != EditorKind::Blueprint
                }) && !self.session_ui_projection_ready(pending.accepted.to)
                {
                    self.defer_session_host_projection(pending.key.1);
                }
                Some(ProjectControllerOutcome {
                    status: format!("{} · 会话编辑 {}", pending.label, pending.accepted.to.seq),
                    model_changed: true,
                    ..Default::default()
                })
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && pending.attempts < MAX_BLUEPRINT_READ_ATTEMPTS =>
            {
                pending.due = web_time::Instant::now()
                    + std::time::Duration::from_millis(25_u64 << (pending.attempts - 1));
                self.blueprint_author.pending_local_projection = Some(pending);
                None
            }
            result => {
                let reason = match result {
                    Err(error) => error.to_string(),
                    Ok(false) => "字段不支持局部投影".into(),
                    Ok(true) => unreachable!("success handled above"),
                };
                self.blueprint_author.error = Some(format!(
                    "Blueprint 已接受；局部投影未完成，将重新读取：{reason}"
                ));
                self.blueprint_author.attempted = None;
                Some(outcome(
                    "Blueprint 已接受；局部读取已结束，等待当前来源重新投影",
                ))
            }
        }
    }

    pub(in crate::project_controller) fn start_blueprint_refresh(&mut self) -> Option<ProjectControllerOutcome> {
        #[cfg(feature = "memory-authoring-test")]
        if let Some(mut pending) = self.blueprint_author.history_receipt_delivery.take() {
            let current = self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session))
                && self.active_document() == pending.view
                && self.blueprint_graph_target() == pending.graph;
            if !current {
                return Some(outcome("原项目接受状态已保留，旧视图回执读取已退休"));
            }
            if self.tasks.is_pending() || web_time::Instant::now() < pending.due {
                self.blueprint_author.history_receipt_delivery = Some(pending);
                return None;
            }
            match read_accepted_result_page(
                pending.session.as_ref(),
                &pending.receipt,
                &mut pending.bytes,
                &mut pending.offset,
            ) {
                Ok(Some(result)) => {
                    return Some(self.apply_session_history(
                        (pending.project, pending.session),
                        pending.label,
                        Ok(result),
                        None,
                        pending.scene_selection,
                        pending.effects,
                    ));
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
                    self.retire_blueprint_projection();
                    self.invalidate_ui_snapshot();
                    self.invalidate_scene_snapshot();
                    return Some(outcome(format!(
                        "作者编辑已接受；完整回执不可读，视图将重新读取：{error}"
                    )));
                }
            }
            self.blueprint_author.history_receipt_delivery = Some(pending);
            return None;
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Some(mut pending) = self.blueprint_author.receipt_delivery.take() {
            let current = self.blueprint_key() == Some(pending.key)
                && self.blueprint_author.generation.load(Ordering::Acquire) == pending.generation
                && self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session));
            if !current {
                return Some(outcome("Blueprint 接受状态已保留，旧图回执读取已退休"));
            }
            if self.tasks.is_pending() || web_time::Instant::now() < pending.due {
                self.blueprint_author.receipt_delivery = Some(pending);
                return None;
            }
            match read_accepted_result_page(
                pending.session.as_ref(),
                &pending.receipt,
                &mut pending.bytes,
                &mut pending.offset,
            ) {
                Ok(Some(result)) => {
                    let completed = (pending.receipt.command_id, pending.receipt.to);
                    let mut outcome =
                        self.apply_blueprint_event(BlueprintTaskEvent::SessionEdited {
                            key: pending.key,
                            session: pending.session,
                            generation: pending.generation,
                            label: pending.label,
                            result: Ok(result),
                            delivery: None,
                            incremental: false,
                            submission: None,
                        });
                    outcome.blueprint_receipt_progress = Some(completed);
                    return Some(outcome);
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
                    self.retire_blueprint_projection();
                    return Some(outcome(format!(
                        "Blueprint 已接受；完整回执不可读，视图将重新读取：{error}"
                    )));
                }
            }
            self.blueprint_author.receipt_delivery = Some(pending);
            return None;
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.pending_local_projection.is_some() {
            return self.poll_blueprint_local_projection();
        }
        if self.blueprint_author.snapshot_qualification.is_some() {
            return self.poll_blueprint_snapshot_qualification();
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return Some(scene_port_outcome(error));
        }
        if self.background_read_in_flight() {
            return None;
        }
        let key = self.blueprint_key()?;
        if self.tasks.is_pending() {
            return None;
        }
        let source_changed = self.blueprint_read_source_changed();
        if self.blueprint_author.attempted == Some(key)
            && !self.blueprint_author.read_retry_requested
            && !source_changed
        {
            return None;
        }
        if self.blueprint_author.attempted != Some(key) || source_changed {
            self.blueprint_author.read_retries = 0;
        }
        if self.blueprint_author.read_retry_requested && !source_changed {
            self.blueprint_author.read_retries += 1;
        }
        self.blueprint_author.read_retry_requested = false;
        let session = self.session.as_ref()?.clone();
        let select_initial = !self
            .blueprint_author
            .graph_targets
            .contains_key(&(key.0, key.1));
        #[cfg(feature = "memory-authoring-test")]
        let session_edits = self.blueprint_author.session_edits;
        self.blueprint_author.attempted = Some(key);
        self.blueprint_author.error = None;
        if !self
            .blueprint_author
            .snapshot
            .as_ref()
            .is_some_and(|s| s.project == key.0 && s.asset == key.1 && Some(s.graph) == key.3)
        {
            self.blueprint_author.selected = None;
            self.blueprint_author.selected_nodes.clear();
            self.blueprint_author.created_selection = None;
        }
        #[cfg(feature = "memory-authoring-test")]
        let declaration_projection = (!self.blueprint_author.full_declaration_read)
            .then(|| {
                self.blueprint_author
                    .declaration_projection
                    .clone()
                    .or_else(|| self.blueprint_author.snapshot.clone())
            })
            .flatten();
        #[cfg(feature = "memory-authoring-test")]
        let declaration_semantics_current = self.blueprint_author.declaration_semantics_current;
        let result = self.dispatch_task(
            move || async move {
                #[cfg(all(test, feature = "memory-authoring-test", not(target_arch = "wasm32")))]
                let cursor = read_lease_tests::at_proof(
                    read_lease_tests::ProofStage::WorkerCursor,
                    key,
                    || session.author_cursor(),
                );
                #[cfg(not(all(
                    test,
                    feature = "memory-authoring-test",
                    not(target_arch = "wasm32")
                )))]
                let cursor = session.author_cursor();
                #[cfg(feature = "memory-authoring-test")]
                if session_edits
                    && let (Some(baseline), Ok(Some(cursor))) = (&declaration_projection, &cursor)
                {
                    match read_blueprint_graph_slice(session.as_ref(), key, *cursor, baseline) {
                        Ok(Some((snapshot, lease))) => {
                            return ProjectTaskEvent::Blueprint(
                                BlueprintTaskEvent::GraphSliceLoaded {
                                    key,
                                    session,
                                    lease,
                                    snapshot,
                                    declaration_semantics_current,
                                },
                            );
                        }
                        Err(error) if error.code() == ProjectSessionErrorCode::Unsupported => {}
                        Err(error) => {
                            return ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded {
                                key,
                                session: Some(session),
                                cursor: Some(*cursor),
                                result: Err(error),
                            });
                        }
                        Ok(None) => {}
                    }
                }
                #[cfg(feature = "memory-authoring-test")]
                let result = if let Err(error) = &cursor {
                    Err(error.clone())
                } else if session_edits {
                    read_blueprint_session_snapshot(
                        session.as_ref(),
                        key,
                        cursor.as_ref().ok().copied().flatten(),
                        select_initial,
                    )
                    .await
                } else {
                    read_blueprint_snapshot(session.as_ref(), key, select_initial)
                        .await
                        .map(|mut snapshot| {
                            Arc::make_mut(&mut snapshot).edit_cursor =
                                cursor.as_ref().ok().copied().flatten();
                            snapshot
                        })
                };
                #[cfg(not(feature = "memory-authoring-test"))]
                let result = match &cursor {
                    Ok(_) => read_blueprint_snapshot(session.as_ref(), key, select_initial).await,
                    Err(error) => Err(error.clone()),
                };
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(session),
                    cursor: cursor.ok().flatten(),
                    result,
                })
            },
            "正在读取 Blueprint…".into(),
        );
        if result.error_code.is_some() {
            self.blueprint_author.error = Some(result.status.clone());
        }
        Some(result)
    }
}
