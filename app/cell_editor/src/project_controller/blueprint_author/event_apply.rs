//! 蓝图后台异步任务事件（加载、编辑、保存、空间就绪）回填与状态机收敛。

use super::*;

impl ProjectController {
    pub(in crate::project_controller) fn apply_blueprint_event(
        &mut self,
        mut event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        // 在自身失败处理清理 generation/投影前冻结原展示来源；成功写入后的读取失败不是写入拒绝。
        let failure_origin = self.authoring.blueprint_author.feedback_submission.and_then(
            |(request, context, view, binding)| {
                if binding != self.session_binding_generation
                    || view != self.authoring.blueprint_author.generation.load(Ordering::Acquire)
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
                    _ => false,
                };
                rejected.then_some(super::BlueprintFailurePresentation {
                    context,
                    binding_generation: binding,
                })
            },
        );
        // Document commands acknowledge the write before a separate owner read.
        let submission = match &mut event {
            BlueprintTaskEvent::Edited { submission, .. } => submission.take(),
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


    pub(super) fn apply_blueprint_event_inner(
        &mut self,
        event: BlueprintTaskEvent,
    ) -> ProjectControllerOutcome {
        let (mut key, result) = match event {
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
                    if self.authoring.blueprint_author.attempted == Some(key)
                        && self.blueprint_key().is_none()
                    {
                        self.authoring.blueprint_author.attempted = None;
                    }
                    return outcome("已忽略退役来源的 Blueprint 读取回执");
                }
                let source = session.as_ref().expect("verified source");
                if let Ok(snapshot) = &result {
                    let attempts = self
                        .authoring.blueprint_author
                        .snapshot_qualification
                        .as_ref()
                        .filter(|retained| {
                            retained.key == key
                                && retained.cursor == cursor
                                && retained.binding_generation == self.session_binding_generation
                                && retained.view_generation
                                    == self.authoring.blueprint_author.generation.load(Ordering::Acquire)
                                && ProjectSessionHandle::ptr_eq(&retained.session, source)
                                && Arc::ptr_eq(&retained.snapshot, snapshot)
                        })
                        .map_or(self.authoring.blueprint_author.read_retries, |retained| {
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
                    self.authoring.blueprint_author.read_retries = attempts - 1;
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
                        let authorization = authorize();
                        authorization?;
                        if {
                            let current = source.author_cursor();
                            current? != cursor
                        } {
                            return Err(blueprint_failure(
                                ProjectSessionErrorCode::RevisionConflict,
                                "Blueprint 读取来源已变化，等待当前作者映像",
                            ));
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
                        self.authoring.blueprint_author.read_retries,
                    );
                    let error = if self.authoring.blueprint_author.initialize_owner_graph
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
                if self.authoring.blueprint_author.initialize_owner_graph == Some((key.0, key.1)) {
                    self.authoring.blueprint_author.initialize_owner_graph = None;
                }
                self.authoring.blueprint_author.read_lease = Some((self.session_binding_generation, cursor));
                self.authoring.blueprint_author.read_retries = 0;
                self.authoring.blueprint_author.read_retry_requested = false;
                (key, result)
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
                    && self.authoring.blueprint_author.generation.load(Ordering::Acquire) == generation;
                self.authoring.blueprint_author.pending_edit = false;
                self.authoring.blueprint_author.attempted = None;
                if current
                    && result
                        .as_ref()
                        .is_ok_and(|r| r.status == ProjectCommandStatus::Applied)
                    && let Some(Ok(delivery)) = delivery.map(|delivery| *delivery)
                {
                    let (snapshot, model_changed) = match delivery {
                        BlueprintEditDelivery::Full {
                            snapshot,
                            model,
                            metadata,
                            projection,
                        } if projection == self.browser_state.browser_projection => {
                            self.workbench.document_metadata = metadata;
                            self.model = model;
                            self.invalidate_scene_snapshot();
                            (snapshot, true)
                        }
                        BlueprintEditDelivery::Local { snapshot, property } => {
                            let applied = result.as_ref().expect("checked Applied");
                            if property {
                                self.record_verified_author_edit(applied);
                            }
                            let history_changed = self.model.can_undo != applied.history.can_undo
                                || self.model.can_redo != applied.history.can_redo;
                            self.model.generation = applied.revision.value();
                            self.model.can_undo = applied.history.can_undo;
                            self.model.can_redo = applied.history.can_redo;
                            if let Some((asset, kind)) = self
                                .active_document()
                                .filter(|(asset, kind)| *asset == key.1 && *kind != EditorKind::Blueprint)
                            {
                                self.advance_host_projection_after_embedded_blueprint_edit(
                                    asset,
                                    kind,
                                    applied.diff.from_revision,
                                    snapshot.project_revision,
                                    Some(snapshot.document_revision),
                                    snapshot.dirty,
                                );
                            }
                            let mut item_dirtied = false;
                            if let Some(item) = self
                                .model
                                .items
                                .iter_mut()
                                .find(|item| item.key == key.1.to_string())
                            {
                                if item.state != eui_components::ProjectExplorerItemState::Dirty {
                                    item.state = eui_components::ProjectExplorerItemState::Dirty;
                                    item_dirtied = true;
                                }
                            }
                            self.authoring.blueprint_author.preserve_structure_revision_once =
                                !property;
                            (snapshot, history_changed || item_dirtied)
                        }
                        _ => {
                            return self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                                result: result.expect("checked Applied"),
                                label,
                                effects: CommandCompletionEffects::default(),
                            });
                        }
                    };
                    let receipt = self.blueprint_edit_context().map(|before| {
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
                    self.authoring.blueprint_author.applied_receipt = receipt;
                    let revision = snapshot.project_revision;
                    self.document_revision = Some(revision);
                    let cursor = self
                        .session
                        .as_ref()
                        .and_then(|source| source.author_cursor().ok())
                        .flatten();
                    if self.authoring.blueprint_author.preserve_structure_revision_once
                        && let Some(receipt) = receipt
                    {
                        self.advance_blueprint_capabilities_for_local_edit(
                            receipt.before,
                            receipt.after,
                            cursor,
                        );
                    }
                    let new_key = (key.0, key.1, revision.value(), key.3);
                    self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                        key: new_key,
                        session: self.session.clone(),
                        cursor,
                        result: Ok(snapshot),
                    });
                    self.authoring.blueprint_author.attempted = Some(new_key);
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
                        self.authoring.blueprint_author.created_selection = None;
                        self.authoring.blueprint_author.error = Some(error.to_string());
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
            self.authoring.blueprint_author.attempted = None;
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
                            .authoring.blueprint_author
                            .graph_targets
                            .contains_key(&(key.0, key.1))
                    {
                        self.authoring.blueprint_author.error =
                            Some("读取结果的图身份与当前目标不一致".into());
                        return outcome("读取结果的图身份与当前目标不一致");
                    }
                    self.authoring.blueprint_author
                        .graph_targets
                        .insert((key.0, key.1), snapshot.graph);
                    key.3 = Some(snapshot.graph);
                    self.authoring.blueprint_author.attempted = Some(key);
                }
                self.authoring.blueprint_author
                    .selected_nodes
                    .retain(|id| snapshot.document.node(*id).is_some());
                if self
                    .authoring.blueprint_author
                    .selected
                    .is_some_and(|id| snapshot.document.node(id).is_none())
                {
                    self.authoring.blueprint_author.selected =
                        self.authoring.blueprint_author.selected_nodes.last().copied();
                }
                if let Some((context, previous)) = self.authoring.blueprint_author.created_selection.take()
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
                        self.authoring.blueprint_author.selected = nodes.last().copied();
                        self.authoring.blueprint_author.selected_nodes = nodes;
                    }
                }
                if !std::mem::take(
                    &mut self
                        .authoring
                        .blueprint_author
                        .preserve_structure_revision_once,
                ) {
                    self.authoring.blueprint_author.structure_revision = self
                        .authoring
                        .blueprint_author
                        .structure_revision
                        .wrapping_add(1);
                }
                self.authoring.blueprint_author.snapshot = Some(snapshot);
                self.authoring.blueprint_author.error = None;
            }
            Err(error) => {
                self.authoring
                    .blueprint_author
                    .preserve_structure_revision_once = false;
                self.authoring.blueprint_author.structure_revision = self
                    .authoring
                    .blueprint_author
                    .structure_revision
                    .wrapping_add(1);
                self.authoring.blueprint_author.snapshot = None;
                self.authoring.blueprint_author.error = Some(error.to_string());
            }
        }
        ProjectControllerOutcome {
            discard_submitted_edit,
            ..outcome(self.blueprint_status())
        }
    }
}
