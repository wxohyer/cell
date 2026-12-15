//! 蓝图后台异步任务事件（加载、编辑、保存、空间就绪）回填与状态机收敛。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn apply_blueprint_event(
        &mut self,
        mut event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        // 在自身失败处理清理 generation/投影前冻结原展示来源；成功写入后的读取失败不是写入拒绝。
        let failure_origin = self.blueprint_author.feedback_submission.and_then(
            |(request, context, view, binding)| {
                if binding != self.session_binding_generation
                    || view != self.blueprint_author.generation.load(Ordering::Acquire)
                {
                    return None;
                }
                let matches =
                    |key: &(ProjectId, AssetId, u64, Option<GraphTarget>),
                     generation: u64,
                     submission: &Option<BlueprintSubmissionReceipt>| {
                        *key == (
                            context.project,
                            context.asset,
                            context.project_revision.value(),
                            Some(context.graph),
                        ) && generation == view
                            && submission
                                .as_ref()
                                .is_none_or(|receipt| receipt.request == request)
                    };
                let rejected = match &event {
                    BlueprintTaskEvent::Edited {
                        key,
                        generation,
                        submission,
                        result,
                        ..
                    } => {
                        matches(key, *generation, submission)
                            && result.as_ref().map_or(true, |value| {
                                value.status != cell_project::ProjectCommandStatus::Applied
                            })
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    BlueprintTaskEvent::SessionReceipt {
                        key,
                        generation,
                        submission,
                        result,
                        ..
                    } => {
                        matches(key, *generation, submission)
                            && result.as_ref().map_or(true, |value| {
                                value.status
                                    != cell_project::ProjectSessionEditStatus::AcceptedInSession
                            })
                    }
                    #[cfg(feature = "memory-authoring-test")]
                    BlueprintTaskEvent::SessionEdited {
                        key,
                        generation,
                        submission,
                        result,
                        ..
                    } => {
                        matches(key, *generation, submission)
                            && result.as_ref().map_or(true, |value| {
                                value.status
                                    != cell_project::ProjectSessionEditStatus::AcceptedInSession
                            })
                    }
                    _ => false,
                };
                rejected.then_some(super::BlueprintFailurePresentation {
                    context,
                    binding_generation: binding,
                })
            },
        );
        #[cfg(all(test, feature = "memory-authoring-test"))]
        if self.blueprint_author.fail_next_submission_delivery
            && let BlueprintTaskEvent::SessionEdited {
                delivery, result, ..
            } = &mut event
            && result.as_ref().is_ok_and(|result| {
                result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession
            })
        {
            *delivery = Some(Err(blueprint_failure(
                ProjectSessionErrorCode::Busy,
                "deterministic first presentation read failure",
            )));
            self.blueprint_author.fail_next_submission_delivery = false;
        }
        // Document commands acknowledge the write before a separate owner read.
        #[cfg(all(test, feature = "memory-authoring-test"))]
        if self.blueprint_author.fail_next_submission_delivery
            && let BlueprintTaskEvent::Loaded {
                session: Some(source),
                result,
                ..
            } = &mut event
            && source.document_session().is_some()
            && result.is_ok()
        {
            *result = Err(blueprint_failure(
                ProjectSessionErrorCode::Busy,
                "deterministic first presentation read failure",
            ));
            self.blueprint_author.fail_next_submission_delivery = false;
        }
        let submission = match &mut event {
            BlueprintTaskEvent::Edited { submission, .. } => submission.take(),
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionEdited { submission, .. }
            | BlueprintTaskEvent::SessionReceipt { submission, .. } => submission.take(),
            _ => None,
        };
        let mut outcome = self.apply_blueprint_event_inner(event);
        if outcome.error_code.is_some() {
            outcome.blueprint_failure = failure_origin;
        }
        if let Some(receipt) = submission {
            outcome.discard_submitted_edit |= receipt.result == BlueprintSubmissionResult::Rejected;
            outcome.blueprint_submission = Some(Box::new(receipt));
        }
        outcome
    }

    #[cfg(test)]
    pub(crate) fn fail_next_blueprint_submission_delivery_for_test(&mut self) {
        self.blueprint_author.fail_next_submission_delivery = true;
    }

    pub(super) fn apply_blueprint_event_inner(
        &mut self,
        event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        let loaded_retirement = match &event {
            BlueprintTaskEvent::Loaded {
                key,
                session: Some(source),
                cursor: Some(cursor),
                result: Ok(snapshot),
            } => self
                .blueprint_author
                .accepted_presentation
                .as_ref()
                .and_then(|accepted| {
                    (self.blueprint_key() == Some(*key)
                        && accepted.binding == self.session_binding_generation
                        && accepted.view
                            == self.blueprint_author.generation.load(Ordering::Acquire)
                        && self
                            .session
                            .as_ref()
                            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, source))
                        && ProjectSessionHandle::ptr_eq(source, &accepted.session)
                        && cursor.session == accepted.to.session
                        && cursor.seq >= accepted.to.seq
                        && snapshot.edit_cursor == Some(*cursor)
                        && snapshot.project == accepted.before.project
                        && snapshot.asset == accepted.before.asset
                        && snapshot.graph == accepted.before.graph)
                        .then_some((
                            accepted.command,
                            accepted.request,
                            accepted.binding,
                            accepted.view,
                            accepted.to,
                        ))
                }),
            _ => None,
        };
        #[cfg(feature = "memory-authoring-test")]
        let loaded_ack = match &event {
            BlueprintTaskEvent::Loaded {
                session: Some(source),
                cursor: Some(cursor),
                result: Ok(snapshot),
                ..
            } => self
                .accepted_blueprint_presentation_context()
                .and_then(|before| {
                    let accepted = self.blueprint_author.accepted_presentation.as_ref()?;
                    (ProjectSessionHandle::ptr_eq(source, &accepted.session)
                        && *cursor == accepted.to
                        && snapshot.edit_cursor == Some(accepted.to)
                        && snapshot.project == before.project
                        && snapshot.asset == before.asset
                        && snapshot.graph == before.graph
                        && snapshot.project_revision == before.project_revision)
                        .then_some((
                            accepted.command,
                            crate::blueprint_actions::BlueprintAppliedReceipt {
                                before,
                                after: BlueprintEditContext {
                                    project: snapshot.project,
                                    asset: snapshot.asset,
                                    graph: snapshot.graph,
                                    project_revision: snapshot.project_revision,
                                    document_revision: snapshot.document_revision,
                                },
                            },
                        ))
                }),
            _ => None,
        };
        let (mut key, result) = match event {
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::HistoryReceipt {
                project,
                session,
                label,
                result,
                scene_selection,
                effects,
            } => {
                if result
                    .as_ref()
                    .is_ok_and(|receipt| receipt.project != project)
                    || session.manifest().project_id != project
                {
                    return outcome("作者结果项目来源不一致，等待核对原请求");
                }
                return match result {
                    Err(error) => self.apply_session_history(
                        (project, session),
                        label,
                        Err(error),
                        None,
                        scene_selection,
                        effects,
                    ),
                    Ok(receipt) => match receipt.into_inline_result() {
                        Ok(result) => self.apply_session_history(
                            (project, session),
                            label,
                            Ok(result),
                            None,
                            scene_selection,
                            effects,
                        ),
                        Err(receipt) => {
                            self.session_recovery.accepted_receipt(
                                project,
                                session.clone(),
                                &receipt,
                            );
                            if self
                                .session
                                .as_ref()
                                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
                            {
                                self.model.can_undo = receipt.history.can_undo;
                                self.model.can_redo = receipt.history.can_redo;
                                self.blueprint_author.error =
                                    Some("作者编辑已接受，完整变更待读取".into());
                                self.mark_session_ui_receipt_pending();
                            }
                            self.blueprint_author.history_receipt_delivery =
                                Some(HistoryPendingReceipt {
                                    project,
                                    session,
                                    label,
                                    receipt,
                                    scene_selection,
                                    effects,
                                    bytes: Vec::new(),
                                    offset: 0,
                                    due: web_time::Instant::now(),
                                    retries: 0,
                                    view: self.active_document(),
                                    graph: self.blueprint_graph_target(),
                                });
                            #[cfg(all(test, not(target_arch = "wasm32")))]
                            if let Some(pending) = &self.blueprint_author.history_receipt_delivery {
                                eprintln!(
                                    "HISTORY_REF_DELIVERY_CAPTURE has_slot=true command={} from={:?} to={:?} view={:?} graph={:?}",
                                    pending.receipt.command_id,
                                    pending.receipt.from,
                                    pending.receipt.to,
                                    pending.view,
                                    pending.graph,
                                );
                            }
                            outcome("作者结果已返回，完整变更待读取")
                        }
                    },
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::GraphSliceLoaded {
                key,
                session,
                lease,
                snapshot,
                declaration_semantics_current,
            } => {
                if self.blueprint_author.full_declaration_read {
                    self.blueprint_author.attempted = None;
                    return outcome("正在等待显式完整声明读取");
                }
                if self.blueprint_key() == Some(key)
                    && self
                        .session
                        .as_ref()
                        .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
                {
                    self.blueprint_author.root_lease = Some(lease.clone());
                    self.blueprint_author.slice_declaration_semantics =
                        Some((Arc::downgrade(&snapshot), declaration_semantics_current));
                }
                return self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                    key,
                    session: Some(session),
                    cursor: Some(lease.cursor()),
                    result: Ok(snapshot),
                });
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionReceipt {
                key,
                session,
                generation,
                label,
                result,
                submission: _,
            } => {
                if result
                    .as_ref()
                    .is_ok_and(|receipt| receipt.project != key.0)
                    || session.manifest().project_id != key.0
                {
                    return outcome("蓝图结果项目来源不一致，等待核对原请求");
                }
                return match result {
                    Err(error) => self.apply_blueprint_event(BlueprintTaskEvent::SessionEdited {
                        key,
                        session,
                        generation,
                        label,
                        result: Err(error),
                        delivery: None,
                        incremental: false,
                        submission: None,
                    }),
                    Ok(receipt) => match receipt.into_inline_result() {
                        Ok(result) => {
                            self.apply_blueprint_event(BlueprintTaskEvent::SessionEdited {
                                key,
                                session,
                                generation,
                                label,
                                result: Ok(result),
                                delivery: None,
                                incremental: false,
                                submission: None,
                            })
                        }
                        Err(receipt) => {
                            self.session_recovery.accepted_receipt(
                                key.0,
                                session.clone(),
                                &receipt,
                            );
                            self.blueprint_author.pending_edit = false;
                            let same_binding = self
                                .session
                                .as_ref()
                                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                            let current = self.blueprint_key() == Some(key)
                                && self.blueprint_author.generation.load(Ordering::Acquire)
                                    == generation
                                && same_binding;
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
                                        .find(|item| item.key == key.1.to_string())
                                {
                                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                                }
                            }
                            if current {
                                self.blueprint_author.error =
                                    Some("Blueprint 已接受，完整变更待读取".into());
                            }
                            self.blueprint_author.receipt_delivery =
                                Some(BlueprintPendingReceipt {
                                    source: self
                                        .blueprint_snapshot()
                                        .map(|s| Arc::downgrade(&s.document))
                                        .unwrap_or_default(),
                                    key,
                                    session,
                                    generation,
                                    label,
                                    receipt,
                                    bytes: Vec::new(),
                                    offset: 0,
                                    due: web_time::Instant::now(),
                                    retries: 0,
                                });
                            outcome("Blueprint 结果已返回，完整变更待读取")
                        }
                    },
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SpatialReady(completion) => {
                return self.apply_spatial_ready_completion(completion);
            }
            BlueprintTaskEvent::DocumentSpatialReady { source, result } => {
                return self.apply_document_spatial_ready(source, result);
            }
            BlueprintTaskEvent::Loaded {
                key,
                session,
                cursor,
                result,
            } => {
                let same_binding = session
                    .as_ref()
                    .zip(self.session.as_ref())
                    .is_some_and(|(source, current)| ProjectSessionHandle::ptr_eq(source, current));
                if self.blueprint_key() != Some(key) || !same_binding {
                    if self.blueprint_author.attempted == Some(key)
                        && self.blueprint_key().is_none()
                    {
                        self.blueprint_author.attempted = None;
                    }
                    return outcome("已忽略退役来源的 Blueprint 读取回执");
                }
                let source = session.as_ref().expect("verified source");
                if let Ok(snapshot) = &result {
                    let attempts = self
                        .blueprint_author
                        .snapshot_qualification
                        .as_ref()
                        .filter(|retained| {
                            retained.key == key
                                && retained.cursor == cursor
                                && retained.binding_generation == self.session_binding_generation
                                && retained.view_generation
                                    == self.blueprint_author.generation.load(Ordering::Acquire)
                                && ProjectSessionHandle::ptr_eq(&retained.session, source)
                                && Arc::ptr_eq(&retained.snapshot, snapshot)
                        })
                        .map_or(self.blueprint_author.read_retries, |retained| {
                            retained.attempts
                        });
                    // The read may finish just before the original source starts
                    // recovery/publication I/O. Keep its decoded candidate and
                    // wait without spending another qualification attempt.
                    if self.tasks.is_pending()
                        || self.session_save_pending()
                        || self.background_read_in_flight()
                    {
                        return self.defer_blueprint_snapshot_qualification(
                            key,
                            cursor,
                            source.clone(),
                            snapshot.clone(),
                            attempts,
                            None,
                        );
                    }
                    let attempts = attempts + 1;
                    self.blueprint_author.read_retries = attempts - 1;
                    let valid = (|| {
                        if source.manifest().project_id != key.0
                            || snapshot.project != key.0
                            || snapshot.asset != key.1
                            || snapshot.project_revision.value() != key.2
                        {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::InvalidTarget,
                                "Blueprint 读取结果身份与原请求不一致",
                            ));
                        }
                        let authorize = || {
                            source.authorize_asset_views(key.0, &[key.1], snapshot.project_revision)
                        };
                        #[cfg(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        ))]
                        let authorization = read_lease_tests::at_proof(
                            read_lease_tests::ProofStage::ClosingAssetView,
                            key,
                            authorize,
                        );
                        #[cfg(not(all(
                            test,
                            feature = "memory-authoring-test",
                            not(target_arch = "wasm32")
                        )))]
                        let authorization = authorize();
                        authorization?;
                        if {
                            #[cfg(all(
                                test,
                                feature = "memory-authoring-test",
                                not(target_arch = "wasm32")
                            ))]
                            let current = read_lease_tests::at_proof(
                                read_lease_tests::ProofStage::ClosingCursor,
                                key,
                                || source.author_cursor(),
                            );
                            #[cfg(not(all(
                                test,
                                feature = "memory-authoring-test",
                                not(target_arch = "wasm32")
                            )))]
                            let current = source.author_cursor();
                            current? != cursor
                        } {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "Blueprint 读取来源已变化，等待当前作者映像",
                            ));
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if snapshot.edit_cursor != cursor {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "Blueprint 读取游标与回执租约不一致",
                            ));
                        }
                        #[cfg(feature = "memory-authoring-test")]
                        if let Some(cursor) = cursor {
                            let read_image = || {
                                source.session_author_image(
                                    key.0,
                                    key.1,
                                    snapshot.project_revision,
                                    cursor,
                                    32 * 1024 * 1024,
                                )
                            };
                            #[cfg(all(test, not(target_arch = "wasm32")))]
                            let image = read_lease_tests::at_proof(
                                read_lease_tests::ProofStage::ClosingImage,
                                key,
                                read_image,
                            );
                            #[cfg(not(all(test, not(target_arch = "wasm32"))))]
                            let image = read_image();
                            match image {
                                Ok(image)
                                    if image.project == key.0
                                        && image.asset == key.1
                                        && image.published_revision
                                            == snapshot.project_revision
                                        && image.cursor == cursor
                                        && image.document.revision
                                            == snapshot.document_revision
                                        && image.document.dirty == snapshot.dirty => {}
                                Ok(_) => {
                                    return Err(blueprint_failure(
                                        ProjectSessionErrorCode::RevisionConflict,
                                        "Blueprint 文档作者版本已变化",
                                    ));
                                }
                                Err(error)
                                    if error.code() == ProjectSessionErrorCode::Unsupported => {}
                                Err(error) => return Err(error),
                            }
                        }
                        Ok(())
                    })();
                    if let Err(error) = valid {
                        if error.code() == ProjectSessionErrorCode::Busy {
                            return self.defer_blueprint_snapshot_qualification(
                                key,
                                cursor,
                                source.clone(),
                                snapshot.clone(),
                                attempts,
                                Some(error),
                            );
                        }
                        self.clear_blueprint_snapshot_qualification();
                        if error.code() == ProjectSessionErrorCode::RevisionConflict {
                            // A genuinely changed source may request its own
                            // fresh reader through the existing frontier. The
                            // old candidate never becomes an authoritative view.
                            return self.defer_blueprint_read(key, cursor, error);
                        }
                        return self.fail_blueprint_snapshot_qualification(key, cursor, error);
                    }
                    self.clear_blueprint_snapshot_qualification();
                }
                if let Err(error) = result {
                    self.clear_blueprint_snapshot_qualification();
                    #[cfg(test)]
                    eprintln!(
                        "R7_BLUEPRINT_READ stage=loaded_read_error code={:?} operation={} key={key:?} retries={}",
                        error.code(),
                        error.operation(),
                        self.blueprint_author.read_retries,
                    );
                    let error = if self.blueprint_author.initialize_owner_graph
                        == Some((key.0, key.1))
                        && super::author_graph::is_missing_owner_attachment(&error)
                    {
                        match self.initialize_empty_owner_graph(cursor) {
                            Ok(outcome) => return outcome,
                            Err(error) => error,
                        }
                    } else {
                        error
                    };
                    return self.defer_blueprint_read(key, cursor, error);
                }
                if self.blueprint_author.initialize_owner_graph == Some((key.0, key.1)) {
                    self.blueprint_author.initialize_owner_graph = None;
                }
                self.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
                self.blueprint_author.read_retries = 0;
                self.blueprint_author.read_retry_requested = false;
                (key, result)
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionEdited {
                mut key,
                session,
                generation,
                label,
                result,
                mut delivery,
                mut incremental,
                submission: _,
            } => {
                self.blueprint_author.pending_edit = false;
                self.blueprint_author.attempted = None;
                let accepted = match result {
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                    {
                        result
                    }
                    Ok(result)
                        if result.status
                            == cell_project::ProjectSessionEditStatus::ResultDetailsExpired =>
                    {
                        // 原结果已确定接受；过期详情不能冒充空 Diff，也不能用
                        // 原 cursor 覆盖当前投影。只退休仍匹配的旧视图并正常重读。
                        let current = self
                            .session
                            .as_ref()
                            .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session))
                            && self.blueprint_key().is_some_and(|current| {
                                current.0 == key.0 && current.1 == key.1 && current.3 == key.3
                            })
                            && self.blueprint_author.generation.load(Ordering::Acquire)
                                == generation;
                        if current {
                            self.retire_blueprint_projection();
                            self.blueprint_author.error = Some(
                                "Blueprint 已接受；原结果详情已过期，等待当前来源重新读取".into(),
                            );
                        }
                        return outcome(format!(
                            "{label} · 原项目编辑已接受；结果详情已过期，不能重发原命令"
                        ));
                    }
                    Ok(result) => {
                        if let Some(diagnostic) = result.diagnostics.first() {
                            let error = ProjectSessionPortError::from_command(
                                "Blueprint session edit",
                                diagnostic.code,
                                diagnostic.message.clone(),
                            );
                            let code = if result.status
                                == cell_project::ProjectSessionEditStatus::Conflict
                            {
                                ProjectSessionErrorCode::RevisionConflict
                            } else {
                                error.code()
                            };
                            return scene_controller_error(code, diagnostic.message.clone());
                        }
                        let code = match result.status {
                            cell_project::ProjectSessionEditStatus::Conflict => {
                                ProjectSessionErrorCode::RevisionConflict
                            }
                            cell_project::ProjectSessionEditStatus::Unsupported => {
                                ProjectSessionErrorCode::Unsupported
                            }
                            _ => ProjectSessionErrorCode::InvalidRequest,
                        };
                        return scene_controller_error(
                            code,
                            format!("{label} 未被项目会话接受：{:?}", result.status),
                        );
                    }
                    Err(error) => return scene_port_outcome(error),
                };
                let same_binding = self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
                self.record_session_accepted(key.0, session.clone(), &accepted);
                if let Some(current_key) = self.blueprint_key()
                    && current_key.0 == key.0
                    && current_key.1 == key.1
                    && current_key.3 == key.3
                    && self.publication_bridge(
                        ProjectRevision::new(key.2),
                        ProjectRevision::new(current_key.2),
                        accepted.to.session,
                    )
                {
                    key.2 = current_key.2;
                }
                let current = same_binding
                    && self.blueprint_key() == Some(key)
                    && self.blueprint_author.generation.load(Ordering::Acquire) == generation;
                if current {
                    self.retain_accepted_blueprint_presentation(&session, &accepted, generation);
                }
                if !same_binding || self.current_project_id() != Some(key.0) {
                    return outcome("原项目 Blueprint 编辑已被会话接受");
                }
                self.invalidate_session_blueprint_content_semantics(&accepted);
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
                    return outcome("Blueprint 已接受，原局部投影仍待读取");
                }
                if self
                    .blueprint_author
                    .pending_local_projection
                    .as_ref()
                    .is_some_and(|pending| {
                        ProjectSessionHandle::ptr_eq(&pending.session, &session)
                            && pending.accepted.to.session == accepted.to.session
                            && pending.accepted.to.seq < accepted.to.seq
                    })
                {
                    self.blueprint_author.pending_local_projection = None;
                }
                if current
                    && accepted.from == accepted.to
                    && accepted.changes.is_empty()
                    && self
                        .blueprint_author
                        .snapshot
                        .as_ref()
                        .is_some_and(|snapshot| snapshot.edit_cursor == Some(accepted.to))
                {
                    self.blueprint_author.error = None;
                    self.blueprint_author.attempted = self.blueprint_key();
                    return outcome(format!("{label} · 无变化"));
                }
                let mut geometry_projected = false;
                let mut content_projected = false;
                if current && delivery.is_none() {
                    match self
                        .try_apply_session_blueprint_local_projection(session.as_ref(), &accepted)
                    {
                        Ok((geometry, content)) => {
                            geometry_projected = geometry;
                            content_projected = content;
                            incremental |= geometry || content;
                        }
                        Err(error) => delivery = Some(Err(error)),
                    }
                }
                if current
                    && delivery.is_none()
                    && !geometry_projected
                    && !content_projected
                    && self.blueprint_author.declaration_semantics_current
                {
                    if let Some(baseline) = self.blueprint_author.snapshot.clone() {
                        match session_blueprint_field_delivery(
                            session.as_ref(),
                            &baseline,
                            &accepted,
                        ) {
                            Ok(Some(projected)) => {
                                delivery = Some(Ok(projected.snapshot));
                                incremental = true;
                                self.blueprint_author.root_lease = projected.root_lease;
                                self.blueprint_author.geometry_receipt = None;
                            }
                            Ok(None) => {}
                            Err(error) => delivery = Some(Err(error)),
                        }
                    }
                }
                let local_projection_busy = current
                    && delivery.as_ref().is_some_and(|result| {
                        result
                            .as_ref()
                            .err()
                            .is_some_and(|error| error.code() == ProjectSessionErrorCode::Busy)
                    })
                    && self.blueprint_local_projection_can_wait(&session, &accepted, generation);
                if self
                    .active_document()
                    .is_some_and(|(asset, kind)| asset == key.1 && kind != EditorKind::Blueprint)
                {
                    if local_projection_busy {
                        self.defer_session_host_projection(key.1);
                    } else if incremental {
                        let rebound =
                            ((geometry_projected || content_projected)
                                && self.session_ui_projection_ready(accepted.to))
                                || (!content_projected
                                    && self.blueprint_author.root_lease.clone().is_some_and(
                                        |lease| self.rebind_session_ui_geometry(&accepted, lease),
                                    ));
                        if !rebound {
                            self.defer_session_host_projection(key.1);
                        }
                    } else {
                        self.invalidate_scene_snapshot();
                    }
                }
                self.model.can_undo = accepted.history.can_undo;
                self.model.can_redo = accepted.history.can_redo;
                if let Some(dirty) = accepted
                    .changes
                    .iter()
                    .rev()
                    .find_map(|change| match change {
                        cell_project::ProjectChange::WorkingCopyChanged { asset, dirty }
                            if *asset == key.1 =>
                        {
                            Some(*dirty)
                        }
                        _ => None,
                    })
                    && let Some(item) = self
                        .model
                        .items
                        .iter_mut()
                        .find(|item| item.key == key.1.to_string())
                {
                    item.state = if dirty {
                        eui_components::ProjectExplorerItemState::Dirty
                    } else {
                        eui_components::ProjectExplorerItemState::Clean
                    };
                }
                if !current {
                    return outcome("Blueprint 编辑已接受；切回时重新投影");
                }
                if local_projection_busy {
                    let queued = self.defer_blueprint_local_projection(
                        session.clone(),
                        accepted.clone(),
                        label.clone(),
                        generation,
                    );
                    return ProjectControllerOutcome {
                        status: if queued {
                            format!("{label} · 已接受，等待局部投影")
                        } else {
                            "Blueprint 已接受；当前投影来源已改变".into()
                        },
                        model_changed: true,
                        ..Default::default()
                    };
                }
                if geometry_projected || content_projected {
                    self.blueprint_author.accepted_presentation = None;
                    return ProjectControllerOutcome {
                        status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                        model_changed: true,
                        ..Default::default()
                    };
                }
                return match delivery {
                    Some(Ok(mut snapshot)) if snapshot.edit_cursor == Some(accepted.to) => {
                        let revision = ProjectRevision::new(key.2);
                        if !self.publication_bridge(
                            snapshot.project_revision,
                            revision,
                            accepted.to.session,
                        ) {
                            self.retire_blueprint_projection();
                            return outcome("Blueprint 已接受；发布基线变化，等待重新投影");
                        }
                        Arc::make_mut(&mut snapshot).project_revision = revision;
                        let before = self
                            .accepted_blueprint_presentation_context()
                            .or_else(|| self.blueprint_edit_context());
                        let after = BlueprintEditContext {
                            graph: snapshot.graph,
                            project: snapshot.project,
                            asset: snapshot.asset,
                            project_revision: snapshot.project_revision,
                            document_revision: snapshot.document_revision,
                        };
                        self.blueprint_author.applied_receipt = before.map(|before| {
                            crate::blueprint_actions::BlueprintAppliedReceipt { before, after }
                        });
                        self.blueprint_author.slice_declaration_semantics = Some((
                            Arc::downgrade(&snapshot),
                            self.blueprint_author.declaration_semantics_current,
                        ));
                        self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                            key,
                            session: Some(session.clone()),
                            cursor: Some(accepted.to),
                            result: Ok(snapshot),
                        });
                        self.blueprint_author.attempted = Some(key);
                        ProjectControllerOutcome {
                            status: format!("{label} · 会话编辑 {}", accepted.to.seq),
                            model_changed: true,
                            ..ProjectControllerOutcome::default()
                        }
                    }
                    _ => {
                        // The write is accepted even if presentation decoding failed.
                        // A later authorized session image repairs this disposable view.
                        self.blueprint_author.error =
                            Some("Blueprint 已接受，回显等待重新读取".into());
                        outcome("Blueprint 已接受，回显等待重新读取")
                    }
                };
            }
            #[cfg(feature = "memory-authoring-test")]
            BlueprintTaskEvent::SessionSaved {
                key,
                session,
                label,
                result,
            } => {
                return self.apply_document_session_publication(key.0, session, label, result);
            }
            BlueprintTaskEvent::Edited {
                key,
                generation,
                label,
                result,
                delivery,
                submission: _,
            } => {
                let current = self.blueprint_key() == Some(key)
                    && self.blueprint_author.generation.load(Ordering::Acquire) == generation;
                self.blueprint_author.pending_edit = false;
                self.blueprint_author.attempted = None;
                if current
                    && result
                        .as_ref()
                        .is_ok_and(|r| r.status == ProjectCommandStatus::Applied)
                    && let Some(Ok(delivery)) = delivery.map(|delivery| *delivery)
                {
                    let (mut snapshot, model_changed) = match delivery {
                        BlueprintEditDelivery::Full {
                            snapshot,
                            model,
                            metadata,
                            projection,
                        } if projection == self.browser_projection => {
                            self.document_metadata = metadata;
                            self.model = model;
                            self.invalidate_scene_snapshot();
                            (snapshot, true)
                        }
                        BlueprintEditDelivery::Local { snapshot, property } => {
                            let applied = result.as_ref().expect("checked Applied");
                            if property {
                                self.record_verified_author_edit(applied);
                            }
                            self.model.generation = applied.revision.value();
                            self.model.can_undo = applied.history.can_undo;
                            self.model.can_redo = applied.history.can_redo;
                            if self.active_document().is_some_and(|(asset, kind)| {
                                asset == key.1 && kind != EditorKind::Blueprint
                            }) {
                                self.invalidate_scene_snapshot();
                                self.invalidate_effect_author_projection();
                                self.ui_author.refresh_requested = true;
                            }
                            if let Some(item) = self
                                .model
                                .items
                                .iter_mut()
                                .find(|item| item.key == key.1.to_string())
                            {
                                item.state = eui_components::ProjectExplorerItemState::Dirty;
                            }
                            (snapshot, true)
                        }
                        _ => {
                            return self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result: result.expect("checked Applied"),
                                label,
                                effects: CommandCompletionEffects::default(),
                            });
                        }
                    };
                    self.blueprint_author.applied_receipt =
                        self.blueprint_edit_context().map(|before| {
                            crate::blueprint_actions::BlueprintAppliedReceipt {
                                before,
                                after: BlueprintEditContext {
                                    graph: snapshot.graph,
                                    project: snapshot.project,
                                    asset: snapshot.asset,
                                    project_revision: snapshot.project_revision,
                                    document_revision: snapshot.document_revision,
                                },
                            }
                        });
                    let revision = snapshot.project_revision;
                    self.document_revision = Some(revision);
                    let new_key = (key.0, key.1, revision.value(), key.3);
                    #[cfg(feature = "memory-authoring-test")]
                    {
                        Arc::make_mut(&mut snapshot).edit_cursor = self
                            .session
                            .as_ref()
                            .and_then(|source| source.author_cursor().ok())
                            .flatten();
                    }
                    self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                        key: new_key,
                        session: self.session.clone(),
                        cursor: self
                            .session
                            .as_ref()
                            .and_then(|source| source.author_cursor().ok())
                            .flatten(),
                        result: Ok(snapshot),
                    });
                    self.blueprint_author.attempted = Some(new_key);
                    return ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", revision.value()),
                        model_changed,
                        ..ProjectControllerOutcome::default()
                    };
                }
                // A failed/obsolete read must never erase an already Applied write. Fall
                // back to the ordinary completion and refresh/recovery path, without retrying it.
                return match result {
                    Ok(result) if self.current_project_id() == Some(key.0) => self
                        .apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label,
                            effects: CommandCompletionEffects::default(),
                        }),
                    Ok(_) => outcome("原项目蓝图操作已完成"),
                    Err(error) if current => {
                        self.blueprint_author.created_selection = None;
                        self.blueprint_author.error = Some(error.to_string());
                        ProjectControllerOutcome {
                            discard_submitted_edit: true,
                            ..scene_port_outcome(error)
                        }
                    }
                    Err(_) => outcome("蓝图操作目标已切换"),
                };
            }
        };
        if self.blueprint_key() != Some(key) {
            // A tab/project change invalidates the old in-flight document.
            self.blueprint_author.attempted = None;
            return outcome("蓝图文档已切换");
        }
        let discard_submitted_edit = result.is_err();
        match result {
            Ok(snapshot) => {
                if Some(snapshot.graph) != key.3 {
                    // Only an unselected first-open view may choose the canonical graph.
                    // A selected graph must retain its complete Definition/Graph identity.
                    if key.3.is_some()
                        || self
                            .blueprint_author
                            .graph_targets
                            .contains_key(&(key.0, key.1))
                    {
                        self.blueprint_author.error =
                            Some("读取结果的图身份与当前目标不一致".into());
                        return outcome("读取结果的图身份与当前目标不一致");
                    }
                    self.blueprint_author
                        .graph_targets
                        .insert((key.0, key.1), snapshot.graph);
                    key.3 = Some(snapshot.graph);
                    self.blueprint_author.attempted = Some(key);
                }
                self.blueprint_author
                    .selected_nodes
                    .retain(|id| snapshot.document.node(*id).is_some());
                if self
                    .blueprint_author
                    .selected
                    .is_some_and(|id| snapshot.document.node(id).is_none())
                {
                    self.blueprint_author.selected =
                        self.blueprint_author.selected_nodes.last().copied();
                }
                if let Some((context, previous)) = self.blueprint_author.created_selection.take()
                    && context.project == snapshot.project
                    && context.asset == snapshot.asset
                    && context.graph == snapshot.graph
                    && context.document_revision < snapshot.document_revision
                {
                    let nodes = snapshot
                        .document
                        .nodes
                        .iter()
                        .map(|n| n.id)
                        .filter(|id| !previous.contains(id))
                        .collect::<Vec<_>>();
                    if !nodes.is_empty() {
                        self.blueprint_author.selected = nodes.last().copied();
                        self.blueprint_author.selected_nodes = nodes;
                    }
                }
                #[cfg(feature = "memory-authoring-test")]
                {
                    let source_semantics_current = self
                        .blueprint_author
                        .slice_declaration_semantics
                        .take()
                        .filter(|(source, _)| {
                            std::sync::Weak::ptr_eq(source, &Arc::downgrade(&snapshot))
                        })
                        .map(|(_, current)| current)
                        .unwrap_or(true);
                    let explicitly_read = self.blueprint_author.full_declaration_read;
                    let invalidated = snapshot.edit_cursor.is_some_and(|cursor| {
                        self.blueprint_author.declaration_semantics_invalidated
                            == Some((snapshot.project, snapshot.asset, cursor.session))
                    });
                    self.blueprint_author.declaration_semantics_current =
                        source_semantics_current && (!invalidated || explicitly_read);
                    if source_semantics_current && explicitly_read && invalidated {
                        self.blueprint_author.declaration_semantics_invalidated = None;
                    }
                    self.blueprint_author.full_declaration_read = false;
                    // A failed lease query must not leave the previous asset's
                    // root attached to a newly loaded presentation.
                    self.blueprint_author.root_lease = None;
                    if let Some(cursor) = snapshot.edit_cursor {
                        if let Some(Ok(lease)) = self.session.as_ref().map(|source| {
                            source.session_author_root_lease(
                                snapshot.project,
                                snapshot.asset,
                                snapshot.project_revision,
                                cursor,
                                32 * 1024 * 1024,
                            )
                        }) {
                            if lease.author_revision() == snapshot.document_revision {
                                self.blueprint_author.root_lease = Some(lease);
                            }
                        }
                    }
                }
                self.blueprint_author.snapshot = Some(snapshot);
                self.blueprint_author.error = None;
                #[cfg(feature = "memory-authoring-test")]
                if let Some((command, receipt)) = loaded_ack
                    && self
                        .blueprint_author
                        .accepted_presentation
                        .as_ref()
                        .is_some_and(|accepted| accepted.command == command)
                {
                    self.blueprint_author.applied_receipt = Some(receipt);
                }
                #[cfg(feature = "memory-authoring-test")]
                if let Some((command, request, binding, view, to)) = loaded_retirement
                    && self
                        .blueprint_author
                        .accepted_presentation
                        .as_ref()
                        .is_some_and(|accepted| {
                            accepted.command == command
                                && accepted.request == request
                                && accepted.binding == binding
                                && accepted.view == view
                                && accepted.to == to
                        })
                {
                    // This successfully qualified source covers this exact old slot.
                    // An earlier Loaded can neither retire a newer slot nor issue its ACK.
                    self.blueprint_author.accepted_presentation = None;
                }
            }
            Err(error) => {
                self.blueprint_author.snapshot = None;
                self.blueprint_author.error = Some(error.to_string());
            }
        }
        ProjectControllerOutcome {
            discard_submitted_edit,
            ..outcome(self.blueprint_status())
        }
    }
}
