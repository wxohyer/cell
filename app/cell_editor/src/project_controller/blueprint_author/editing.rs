//! 蓝图编辑入口、展示态分类、行为源编辑/提取以及会话命令执行与保存。

use super::*;

impl ProjectController {
    /// Confirmation admission for the current Blueprint author. A pending projection is
    /// an unavailable author baseline, not evidence of persistence backpressure.
    /// Unrelated disposable UI/Scene/material reads do not own this confirmation slot.
    pub(crate) fn blueprint_author_admission_pending(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.external_command_pending
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
            || self.tasks.is_pending()
            || self.blueprint_author.pending_edit
            || self.blueprint_author.queued_edit.is_some()
            || self.blueprint_refresh_needed()
            || self.scene.queued_edit.is_some()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
    }

    pub(in crate::project_controller) fn blueprint_author_queued(&self) -> bool {
        self.blueprint_author.queued_edit.is_some()
    }

    fn blueprint_disposable_read_in_flight(&self) -> bool {
        self.scene.pending_payload
            || self.effect_author.reading
            || self.material_author.reading
            || self.render_recipe_author.reading
    }

    fn blueprint_blocking_operation(&self) -> bool {
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_error.is_some() || self.scene.deferred_snapshot.is_some() {
            return true;
        }
        self.external_command_pending
            || self.recovery_pending
            || self.package_import_cleanup.is_some()
            || self.import_unknown.is_some()
            || (self.tasks.is_pending() && !self.blueprint_disposable_read_in_flight())
            || self.blueprint_author.pending_edit
            || self.blueprint_refresh_needed()
            || self.scene.queued_edit.is_some()
            || self.material_author_queued()
            || self.render_recipe_author_queued()
            || self.effect_author_queued()
    }

    fn can_coalesce_blueprint_edit(
        existing: &BlueprintEditAction,
        next: &BlueprintEditAction,
    ) -> bool {
        if existing.context != next.context {
            return false;
        }
        match (&existing.kind, &next.kind) {
            (
                BlueprintEditKind::SetProperty {
                    node: a_node,
                    name: a_name,
                    ..
                },
                BlueprintEditKind::SetProperty {
                    node: b_node,
                    name: b_name,
                    ..
                },
            ) => a_node == b_node && a_name == b_name,
            (BlueprintEditKind::Move { node: a, .. }, BlueprintEditKind::Move { node: b, .. }) => {
                a == b
            }
            _ => false,
        }
    }

    fn try_queue_blueprint_edit_for_disposable_read(
        &mut self,
        action: BlueprintEditAction,
    ) -> Result<ProjectControllerOutcome, BlueprintEditAction> {
        if self.blueprint_blocking_operation()
            || !(self.tasks.is_pending() || self.background_read_in_flight())
        {
            return Err(action);
        }
        if !self.project_write_access_for_presentation()
            || self.blueprint_snapshot().is_none()
            || self.blueprint_edit_context() != Some(action.context)
        {
            return Err(action);
        }
        if let Some(existing) = self.blueprint_author.queued_edit.as_ref()
            && !Self::can_coalesce_blueprint_edit(&existing.action, &action)
        {
            return Err(action);
        }
        self.cancel_background_reads();
        if let Some((_, read)) = self.scene.pending_read.as_ref() {
            read.cancel();
        }
        let request_id = cell_id::SystemIdGenerator.generate();
        let generation = self.blueprint_author.generation.load(Ordering::Acquire);
        self.blueprint_author.feedback_submission = Some((
            request_id,
            action.context,
            generation,
            self.session_binding_generation,
        ));
        self.blueprint_author.queued_edit = Some(QueuedBlueprintEdit { action, request_id });
        Ok(outcome("正在结束后台读取，随后应用蓝图修改…"))
    }

    pub(in crate::project_controller) fn start_queued_blueprint_edit(
        &mut self,
    ) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return None;
        }
        let queued = self.blueprint_author.queued_edit.take()?;
        let context = queued.action.context;
        let binding_generation = self.session_binding_generation;
        if self.blueprint_edit_context() != Some(context) {
            let view_generation = self.blueprint_author.generation.load(Ordering::Acquire);
            return Some(ProjectControllerOutcome {
                blueprint_submission: Some(Box::new(BlueprintSubmissionReceipt {
                    request: queued.request_id,
                    binding_generation,
                    view_generation,
                    result: BlueprintSubmissionResult::Rejected,
                })),
                blueprint_failure: Some(super::BlueprintFailurePresentation {
                    context,
                    binding_generation,
                }),
                ..scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "等待期间蓝图上下文已改变，未提交旧输入",
                )
            });
        }
        let mut result = self.apply_blueprint_edit_inner(queued.action, Some(queued.request_id));
        if result.error_code.is_some() {
            result.blueprint_failure = Some(super::BlueprintFailurePresentation {
                context,
                binding_generation,
            });
        }
        Some(result)
    }

    /// Original semantic command identity plus the existing controller view/session generations.
    /// Consumers bind a presentation lease only; Session remains the result owner.
    pub(crate) fn blueprint_submission_identity(
        &self,
    ) -> Option<(cell_semantics::SemanticRequestId, u64, u64)> {
        self.blueprint_author
            .feedback_submission
            .map(|(request, _, view, binding)| (request, binding, view))
    }

    /// Freeze only the pending reader that belongs to this original accepted command.
    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn blueprint_receipt_for_submission(
        &self,
        submission: &BlueprintSubmissionReceipt,
    ) -> Option<(
        cell_project::ProjectCommandId,
        cell_project::ProjectEditCursor,
    )> {
        let BlueprintSubmissionResult::Accepted {
            before,
            cursor: Some(to),
        } = submission.result
        else {
            return None;
        };
        let pending = self.blueprint_author.receipt_delivery.as_ref()?;
        let (request, context, view, binding) = self.blueprint_author.feedback_submission?;
        (request == submission.request
            && context == before
            && view == pending.generation
            && binding == self.session_binding_generation
            && pending.receipt.project == before.project
            && pending.receipt.to == to
            && pending.key
                == (
                    before.project,
                    before.asset,
                    before.project_revision.value(),
                    Some(before.graph),
                )
            && self.blueprint_author.generation.load(Ordering::Acquire) == pending.generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &pending.session)))
        .then_some((pending.receipt.command_id, to))
    }

    /// Qualification does not authorize a command. Busy carries no context and
    /// can preserve only the exact already displayed source's UI/Draft.
    pub(crate) fn blueprint_presentation_state(
        &self,
    ) -> crate::blueprint_actions::BlueprintPresentationState {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        if let Some(context) = self.blueprint_edit_context() {
            return P::Qualified(context);
        }
        #[cfg(feature = "memory-authoring-test")]
        {
            if let Some(state) = self.accepted_blueprint_presentation_state() {
                return state;
            }
            return self
                .pending_blueprint_presentation_state()
                .unwrap_or(P::Invalid);
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        P::Invalid
    }
    #[cfg(test)]
    pub(crate) fn blueprint_presentation_context(&self) -> Option<BlueprintEditContext> {
        self.blueprint_presentation_state().context()
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn classify_blueprint_presentation(
        session: &ProjectSessionHandle,
        lease: &cell_project::ProjectAuthorRootLease,
        context: BlueprintEditContext,
        expected_cursor: Option<cell_project::ProjectEditCursor>,
    ) -> crate::blueprint_actions::BlueprintPresentationState {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        if session.access_mode().ok() != Some(cell_project::ProjectAccessMode::Writable) {
            return P::Invalid;
        }
        let validation = session.validate_author_root_lease(lease);
        let cursor = session.author_cursor();
        // Known denial/conflict/source change wins even if another read is Busy.
        if validation
            .as_ref()
            .is_err_and(|e| e.code() != ProjectSessionErrorCode::Busy)
            || cursor
                .as_ref()
                .is_err_and(|e| e.code() != ProjectSessionErrorCode::Busy)
            || cursor.as_ref().is_ok_and(|c| {
                c.is_none() || expected_cursor.is_some_and(|expected| *c != Some(expected))
            })
        {
            return P::Invalid;
        }
        if validation.is_err() || cursor.is_err() {
            P::BusySuspended
        } else {
            P::Qualified(context)
        }
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn pending_blueprint_presentation_state(
        &self,
    ) -> Option<crate::blueprint_actions::BlueprintPresentationState> {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        let pending = self.blueprint_author.receipt_delivery.as_ref()?;
        let session = self.session.as_ref()?;
        let snapshot = self.blueprint_snapshot()?;
        let cursor = snapshot.edit_cursor?;
        let lease = self.blueprint_author.root_lease.as_ref()?;
        let (_, context, view, binding) = self.blueprint_author.feedback_submission?;
        let expected = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        if !(context == expected
            && binding == self.session_binding_generation
            && view == pending.generation
            && self.blueprint_author.generation.load(Ordering::Acquire) == pending.generation
            && ProjectSessionHandle::ptr_eq(session, &pending.session)
            && self.current_project_id() == Some(snapshot.project)
            && self.blueprint_key() == Some(pending.key)
            && pending.key
                == (
                    snapshot.project,
                    snapshot.asset,
                    snapshot.project_revision.value(),
                    Some(snapshot.graph),
                )
            && pending.receipt.project == snapshot.project
            && pending.receipt.from == cursor
            && pending.receipt.to.session == cursor.session
            && pending.receipt.to.seq > cursor.seq
            && self.blueprint_author.read_lease == Some((binding, Some(cursor)))
            && lease.project() == snapshot.project
            && lease.asset() == snapshot.asset
            && lease.published_revision() == snapshot.project_revision
            && lease.author_revision() == snapshot.document_revision
            && lease.cursor() == cursor
            && std::sync::Weak::ptr_eq(&pending.source, &Arc::downgrade(&snapshot.document)))
        {
            return Some(P::Invalid);
        }
        Some(Self::classify_blueprint_presentation(
            session,
            lease,
            expected,
            Some(pending.receipt.to),
        ))
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn accepted_blueprint_presentation_context(&self) -> Option<BlueprintEditContext> {
        self.accepted_blueprint_presentation_state()?.context()
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn accepted_blueprint_presentation_state(
        &self,
    ) -> Option<crate::blueprint_actions::BlueprintPresentationState> {
        use crate::blueprint_actions::BlueprintPresentationState as P;
        let accepted = self.blueprint_author.accepted_presentation.as_ref()?;
        let session = self.session.as_ref()?;
        let snapshot = self.blueprint_snapshot()?;
        let (request, before, view, binding) = self.blueprint_author.feedback_submission?;
        let context = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        if !(ProjectSessionHandle::ptr_eq(session, &accepted.session)
            && accepted.binding == binding
            && binding == self.session_binding_generation
            && accepted.view == view
            && view == self.blueprint_author.generation.load(Ordering::Acquire)
            && accepted.request == request
            && accepted.before == before
            && before == context
            && self.current_project_id() == Some(context.project)
            && self.blueprint_key()
                == Some((
                    context.project,
                    context.asset,
                    context.project_revision.value(),
                    Some(context.graph),
                ))
            && snapshot.edit_cursor == Some(accepted.from)
            && self.blueprint_author.read_lease == Some((binding, Some(accepted.from)))
            && std::sync::Weak::ptr_eq(&accepted.source, &Arc::downgrade(&snapshot.document))
            && accepted.to.session == accepted.from.session
            && accepted.to.seq > accepted.from.seq
            && accepted.lease.project() == context.project
            && accepted.lease.asset() == context.asset
            && accepted.lease.published_revision() == context.project_revision
            && accepted.lease.author_revision() == context.document_revision
            && accepted.lease.cursor() == accepted.from)
        {
            return Some(P::Invalid);
        }
        Some(Self::classify_blueprint_presentation(
            session,
            &accepted.lease,
            context,
            Some(accepted.to),
        ))
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn retain_accepted_blueprint_presentation(
        &mut self,
        session: &ProjectSessionHandle,
        accepted: &cell_project::ProjectSessionEditResult,
        view: u64,
    ) {
        if accepted.from == accepted.to {
            return;
        }
        let Some((request, before, original_view, binding)) =
            self.blueprint_author.feedback_submission
        else {
            return;
        };
        let Some(snapshot) = self.blueprint_snapshot() else {
            return;
        };
        let Some(lease) = self.blueprint_author.root_lease.as_ref() else {
            return;
        };
        if view != original_view
            || binding != self.session_binding_generation
            || self.blueprint_author.generation.load(Ordering::Acquire) != view
            || !self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, session))
            || session.manifest().project_id != before.project
            || snapshot.edit_cursor != Some(accepted.from)
            || before
                != (BlueprintEditContext {
                    project: snapshot.project,
                    asset: snapshot.asset,
                    graph: snapshot.graph,
                    project_revision: snapshot.project_revision,
                    document_revision: snapshot.document_revision,
                })
            || self.blueprint_author.read_lease != Some((binding, Some(accepted.from)))
            || lease.project() != before.project
            || lease.asset() != before.asset
            || lease.published_revision() != before.project_revision
            || lease.author_revision() != before.document_revision
            || lease.cursor() != accepted.from
        {
            return;
        }
        self.blueprint_author.accepted_presentation = Some(BlueprintAcceptedPresentation {
            command: accepted.command_id,
            request,
            before,
            from: accepted.from,
            to: accepted.to,
            session: session.clone(),
            binding,
            view,
            source: Arc::downgrade(&snapshot.document),
            lease: lease.clone(),
        });
    }

    pub fn blueprint_edit_context(&self) -> Option<BlueprintEditContext> {
        if self.blueprint_author.error.is_some() {
            return None;
        }
        self.blueprint_snapshot().map(|s| BlueprintEditContext {
            graph: s.graph,
            project: s.project,
            asset: s.asset,
            project_revision: s.project_revision,
            document_revision: s.document_revision,
        })
    }
    /// Platform-neutral source for an internal readonly author form. Asset bytes
    /// and descriptors still pass through the bound, authorized Query Port.
    pub(crate) fn behavior_author_source(
        &self,
    ) -> Result<(ProjectSessionHandle, ProjectRevision, u64), ProjectSessionPortError> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| blueprint_failure(ProjectSessionErrorCode::NotFound, "项目已关闭"))?;
        let current = session.current_explorer_snapshot()?;
        if current.project_id != session.manifest().project_id {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "行为来源会话身份已变化",
            ));
        }
        Ok((
            session.clone(),
            ProjectRevision::new(current.generation),
            self.application_session_generation(),
        ))
    }

    pub(crate) fn behavior_source_owner(&self) -> Option<(ProjectId, AssetId, ProjectRevision)> {
        self.behavior_source_owner_result().ok().flatten()
    }
    /// Distinguish a resource without a host attachment from a temporarily busy
    /// authoritative reader, so a readonly refresh never discards a valid Draft.
    pub(crate) fn behavior_source_owner_result(
        &self,
    ) -> Result<Option<(ProjectId, AssetId, ProjectRevision)>, ProjectSessionPortError> {
        let Some((asset, kind)) = self.active_document() else {
            return Ok(None);
        };
        if !matches!(
            kind,
            EditorKind::Blueprint
                | EditorKind::Ui
                | EditorKind::Scene
                | EditorKind::Prefab
                | EditorKind::Effect
        ) {
            return Ok(None);
        }
        let Some(session) = self.session.as_ref() else {
            return Ok(None);
        };
        let current = session.current_explorer_snapshot()?;
        let catalog = session.current_catalog()?;
        if catalog.project_id != current.project_id {
            return Err(blueprint_failure(
                ProjectSessionErrorCode::RevisionConflict,
                "行为来源查询的项目身份已变化",
            ));
        }
        let Some(record) = catalog.assets.get(&asset) else {
            return Ok(None);
        };
        if !matches!(
            record.kind,
            AssetKind::Blueprint | AssetKind::Scene | AssetKind::Prefab | AssetKind::Effect
        ) && record.kind != AssetKind::Custom("ui".into())
            && record.kind != AssetKind::Custom("cell.effect".into())
        {
            return Ok(None);
        }
        Ok(Some((
            catalog.project_id,
            asset,
            ProjectRevision::new(current.generation),
        )))
    }

    pub(crate) fn behavior_source_context(&self) -> Option<BehaviorSourceContext> {
        let (asset, kind) = self.active_document()?;
        self.behavior_source_owner()?;
        let (project, project_revision, document_revision, slot) = match kind {
            EditorKind::Ui => {
                let snapshot = self.ui_snapshot()?;
                let document = snapshot.document.as_ref()?;
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.document_revision,
                    document.attachment.as_ref().map(|a| a.slot_id),
                )
            }
            EditorKind::Scene | EditorKind::Prefab => {
                let snapshot = self.scene_snapshot()?;
                if snapshot.scene_asset != asset {
                    return None;
                }
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.author_revision,
                    snapshot.scene.attachment.as_ref().map(|a| a.slot_id),
                )
            }
            EditorKind::Effect => {
                if let Some(author) = self.cached_effect_author(asset) {
                    let effect = scene_editor::EffectAdapter::new()
                        .decode(&author.document.bytes)
                        .ok()?;
                    (
                        author.project,
                        author.project_revision,
                        author.document.revision,
                        match &effect.data {
                            cell_3d::asset::AssetData::Effect(effect) => {
                                effect.attachment.as_ref().map(|a| a.slot_id)
                            }
                            _ => None,
                        },
                    )
                } else {
                    let snapshot = self.blueprint_snapshot()?;
                    if snapshot.asset != asset {
                        return None;
                    }
                    (
                        snapshot.project,
                        snapshot.project_revision,
                        snapshot.document_revision,
                        snapshot.attachment_slot,
                    )
                }
            }
            EditorKind::Blueprint => {
                let snapshot = self.blueprint_snapshot()?;
                if snapshot.asset != asset {
                    return None;
                }
                (
                    snapshot.project,
                    snapshot.project_revision,
                    snapshot.document_revision,
                    snapshot.attachment_slot,
                )
            }
            _ => return None,
        };
        let current = self.session.as_ref()?.current_explorer_snapshot().ok()?;
        if current.project_id != project || current.generation != project_revision.value() {
            return None;
        }
        let attachment_target = slot
            .map(|id| blueprint_editor::attachment_authoring::attachment_ref(asset.into_raw(), id));
        Some(BehaviorSourceContext {
            project,
            asset,
            project_revision,
            document_revision,
            target: attachment_target.clone().unwrap_or_else(|| {
                blueprint_editor::behavior::behavior_owner_ref(asset.into_raw())
            }),
            attachment_target,
            edit_cursor: behavior_source_edit_cursor(self.session.as_ref()?.as_ref()),
        })
    }

    pub(crate) fn behavior_extraction_context(
        &self,
    ) -> Option<(BlueprintEditContext, cell_semantics::SemanticRef)> {
        let context = self.blueprint_edit_context()?;
        let owner = self.behavior_source_context()?;
        if context.project != owner.project
            || context.asset != owner.asset
            || context.project_revision != owner.project_revision
            || context.document_revision != owner.document_revision
        {
            return None;
        }
        Some((context, owner.attachment_target?))
    }

    pub(crate) fn apply_behavior_slot_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
    ) -> ProjectControllerOutcome {
        let owns_target = matches!(&request.target.identity,
            cell_semantics::SemanticIdentity::DocumentPath { document, .. }
                if *document == context.asset.into_raw());
        if !owns_target
            || !matches!(
                request.operation.as_str(),
                "behavior.slot_initial_set"
                    | "behavior.slot_initial_remove"
                    | "behavior.resource_bind"
                    | "behavior.local_bind"
            )
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "实例参数表单的操作或完整目标身份无效",
            );
        }
        self.apply_behavior_owner_request(context, request, "修改蓝图实例参数")
    }

    pub(crate) fn apply_behavior_source_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
    ) -> ProjectControllerOutcome {
        if request.target != context.target || request.operation.as_str() != "behavior.source_set" {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "共享来源表单的操作或完整目标身份无效",
            );
        }
        self.apply_behavior_owner_request(context, request, "选择共享蓝图来源")
    }

    pub(super) fn apply_behavior_owner_request(
        &mut self,
        context: BehaviorSourceContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.behavior_source_owner()
            != Some((context.project, context.asset, context.project_revision))
            || request.expected_revision != Some(context.document_revision)
            || context.edit_cursor
                != self
                    .session
                    .as_ref()
                    .and_then(|s| behavior_source_edit_cursor(s.as_ref()))
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "行为实例表单来源已过期，请重新读取",
            );
        }
        let label = label.to_string();
        if self.has_pending_author_operation() || !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目未就绪或没有写权限");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        self.dispatch_task(
            move || async move {
                let result = async {
                    if behavior_source_edit_cursor(session.as_ref()) != context.edit_cursor {
                        return Err(blueprint_failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "行为实例来源读取后，作者会话已变化",
                        ));
                    }
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ApplySemanticAction {
                                asset: context.asset,
                                request,
                            },
                            label.clone(),
                            context.project_revision,
                        )
                        .await?;
                    if session.author_cursor()? != context.edit_cursor {
                        return Err(blueprint_failure(
                            ProjectSessionErrorCode::RevisionConflict,
                            "行为实例准备期间作者会话已变化",
                        ));
                    }
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: label.clone(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            "正在校验并选择共享蓝图来源…".into(),
        )
    }

    /// Declaration/Slot forms share the same exact-context author command path
    /// as graph edits. The form owns only a Draft and never publishes a body.
    pub(crate) fn apply_behavior_author_request(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        let request_id = request.request_id;
        let mut outcome = self.apply_behavior_author_request_inner(context, request, label);
        if matches!(outcome.error_code, Some(ProjectControllerErrorCode::Session(code)) if definite_blueprint_rejection(code))
        {
            outcome.blueprint_submission = Some(Box::new(BlueprintSubmissionReceipt {
                request: request_id,
                binding_generation: self.session_binding_generation,
                view_generation: self.blueprint_author.generation.load(Ordering::Acquire),
                result: BlueprintSubmissionResult::Rejected,
            }));
            outcome.discard_submitted_edit = true;
        }
        outcome
    }

    pub(super) fn apply_behavior_author_request_inner(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "行为作者表单来源已过期，请重新读取",
            );
        }
        if !request.operation.as_str().starts_with("behavior.") {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                "行为表单只能提交正式行为作者命令",
            );
        }
        self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset: context.asset,
                request,
            },
            label,
        )
    }

    /// The Project port prepares a sealed two-resource candidate and applies it
    /// once. Late Applied still flows through the normal project consumer.
    pub(crate) fn extract_behavior_to_library(
        &mut self,
        context: BlueprintEditContext,
        request: SemanticActionRequest,
        destination: cell_project::ProjectEntryRef,
        name: String,
        pin_new_reference: bool,
    ) -> ProjectControllerOutcome {
        if self.blueprint_edit_context() != Some(context)
            || request.expected_revision != Some(context.document_revision)
            || request.dry_run
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "共享提取来源已过期，请重新读取",
            );
        }
        if self.has_pending_operation() || !self.can_modify_project() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作未就绪或没有写权限",
            );
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "项目已关闭");
        };
        let generation = self.session_binding_generation;
        self.dispatch_task(
            move || async move {
                let result = async {
                    let prepared = session
                        .prepare_command(
                            ProjectCommand::ExtractDomainArtifact {
                                asset: context.asset,
                                request,
                                destination,
                                name,
                                pin_new_reference,
                            },
                            "提取共享蓝图".into(),
                            context.project_revision,
                        )
                        .await?;
                    session.apply_prepared(prepared).await
                }
                .await;
                match result {
                    Ok(result) => ProjectTaskEvent::CommandCompleted {
                        result,
                        label: "提取共享蓝图".into(),
                        effects: CommandCompletionEffects::default(),
                    },
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error)),
                }
            },
            format!("正在准备共享蓝图提取 · 会话{generation}…"),
        )
    }

    pub fn apply_blueprint_edit(
        &mut self,
        action: BlueprintEditAction,
    ) -> ProjectControllerOutcome {
        let context = action.context;
        let binding_generation = self.session_binding_generation;
        let mut result = self.apply_blueprint_edit_inner(action, None);
        if result.error_code.is_some() {
            result.blueprint_failure = Some(super::BlueprintFailurePresentation {
                context,
                binding_generation,
            });
        }
        result
    }
    pub(super) fn apply_blueprint_edit_inner(
        &mut self,
        action: BlueprintEditAction,
        request_id: Option<cell_semantics::SemanticRequestId>,
    ) -> ProjectControllerOutcome {
        let action = match self.try_queue_blueprint_edit_for_disposable_read(action) {
            Ok(queued) => return queued,
            Err(action) => action,
        };
        let snapshot = match self.current_blueprint_author() {
            Ok(s) => s,
            Err(e) => return e,
        };
        if self.blueprint_edit_context() != Some(action.context) {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图编辑上下文已改变，忽略旧操作",
            );
        }
        // 先核对原图租约。文档工程沿用工具栏的保存计划校验，不能连带发布其它资源。
        if matches!(action.kind, BlueprintEditKind::Save) {
            #[cfg(feature = "memory-authoring-test")]
            if let Err(error) = self.ensure_bound_authoring() {
                return scene_port_outcome(error);
            }
            if let Some(session) = self.session.as_ref()
                && session.document_session().is_some()
            {
                return self.dispatch_document_save(session.clone(), Some(action.context.asset));
            }
            return self.save_project();
        }
        let asset = snapshot.asset;
        let created_selection = matches!(
            &action.kind,
            BlueprintEditKind::Clone { .. }
                | BlueprintEditKind::DuplicateMany { .. }
                | BlueprintEditKind::Paste { .. }
        )
        .then(|| {
            (
                action.context,
                snapshot
                    .document
                    .nodes
                    .iter()
                    .map(|node| node.id)
                    .collect::<Vec<_>>(),
            )
        });
        let plan = match blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            action.context.graph,
            &snapshot.document,
            action.kind,
        ) {
            Ok(Some(plan)) => plan,
            Ok(None) => {
                if !snapshot.dirty {
                    return outcome("蓝图已保存");
                }
                return self.execute_blueprint_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save Blueprint".into(),
                    },
                    "保存蓝图",
                );
            }
            Err(error) => return scene_controller_error(error.code, error.message),
        };
        let result = self.execute_blueprint_command(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: request_id.unwrap_or_else(|| cell_id::SystemIdGenerator.generate()),
                    target: plan.target,
                    operation: blueprint_name(plan.operation),
                    arguments: plan.arguments,
                    expected_revision: Some(action.context.document_revision),
                    dry_run: false,
                },
            },
            plan.label,
        );
        if result.error_code.is_none() && self.blueprint_author.pending_edit {
            self.blueprint_author.created_selection = created_selection;
        }
        result
    }
    pub(in crate::project_controller) fn invalidate_blueprint_work(&mut self) {
        self.invalidate_blueprint_operation_availability();
        self.blueprint_author.queued_edit = None;
        self.blueprint_author.feedback_submission = None;
        self.clear_blueprint_snapshot_qualification();
        self.blueprint_author.applied_receipt = None;
        #[cfg(feature = "memory-authoring-test")]
        {
            self.blueprint_author.accepted_presentation = None;
        }
        self.blueprint_author
            .generation
            .fetch_add(1, Ordering::AcqRel);
        self.blueprint_author.attempted = None;
        self.blueprint_author.error = None;
    }
    pub(in crate::project_controller) fn blueprint_task_failed(&mut self) {
        self.blueprint_author.queued_edit = None;
        if self.blueprint_author.pending_edit {
            self.blueprint_author.pending_edit = false;
            self.invalidate_blueprint_work();
        }
    }
    pub(super) fn current_blueprint_author(
        &self,
    ) -> Result<&BlueprintAuthorSnapshot, ProjectControllerOutcome> {
        if self.blueprint_author_admission_pending() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            ));
        }
        if !self.project_write_access_for_presentation() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "项目不可写",
            ));
        }
        let s = self.blueprint_snapshot().ok_or_else(|| {
            scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "蓝图作者文档尚未加载",
            )
        })?;
        // The immutable view supplies the baseline. Live revision/permission/Head checks
        // belong to prepare_command on the worker, not two synchronous full-tree UI reads.
        Ok(s)
    }
    pub(super) fn execute_blueprint_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        if self.blueprint_author.session_edits {
            return match command {
                ProjectCommand::ApplySemanticAction { .. } => {
                    self.execute_blueprint_session_edit(command, label)
                }
                ProjectCommand::CommitWorkingCopy { .. } => {
                    self.save_blueprint_session_edits(label)
                }
                _ => scene_controller_error(
                    ProjectSessionErrorCode::Unsupported,
                    "会话模式暂不支持此蓝图命令",
                ),
            };
        }
        let snapshot = match self.current_blueprint_author() {
            Ok(s) => s,
            Err(e) => return e,
        };
        // Local move/property projection verifies exact graph_attachment_receipt proofs for
        // embedded blueprints as well, falling back to full document reload if anything else changed.
        let baseline = self.blueprint_author.snapshot.as_ref().cloned();
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let revision = snapshot.project_revision;
        let submission_before = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        let submission_binding = self.session_binding_generation;
        let confirmed_semantic = matches!(
            &command,
            ProjectCommand::ApplySemanticAction { request, .. } if !request.dry_run
        );
        let submission_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => Some(request.request_id),
            _ => None,
        };
        let generation = self.blueprint_author.generation.load(Ordering::Acquire);
        let guard = self.blueprint_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        #[cfg(feature = "memory-authoring-test")]
        {
            self.blueprint_author.accepted_presentation = None;
        }
        self.blueprint_author.feedback_submission = submission_request.map(|request| {
            (
                request,
                submission_before,
                generation,
                self.session_binding_generation,
            )
        });
        let property_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. }
                if request.operation.as_str() == "blueprint.property_set" =>
            {
                Some(request.clone())
            }
            _ => None,
        };
        let label = label.to_owned();
        let projection = self.browser_projection.clone();
        self.blueprint_author.pending_edit = true;
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Blueprint,
            key.0,
            key.1,
            self.application_session_generation(),
            key.3,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let prior = self.document_recovery.prior_publication(&session);
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace {
                    drop(
                        trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ),
                    );
                }
                let _round_trip = trace.and_then(|trace| {
                    trace.span(
                        cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                    )
                });
                #[cfg(target_arch = "wasm32")]
                yield_blueprint_feedback_frame().await;
                #[cfg(target_arch = "wasm32")]
                let web_started = js_sys::Date::now();
                let mut apply_started = false;
                let result = async {
                    let check = || {
                        if guard.load(Ordering::Acquire) == generation {
                            Ok(())
                        } else {
                            Err(blueprint_failure(
                                ProjectSessionErrorCode::Cancelled,
                                "蓝图文档已切换，取消未发布操作",
                            ))
                        }
                    };
                    prior.wait(&OperationContext::default()).await?;
                    check()?;
                    #[cfg(not(target_arch = "wasm32"))]
                    let started = Instant::now();
                    #[cfg(target_arch = "wasm32")]
                    let started = web_started;
                    let prepared = session
                        .prepare_command(command, label.clone(), revision)
                        .await?;
                    if let Some(trace) = &mut trace {
                        trace.prepared(prepared.preview().command_id);
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    let prepared_at = Instant::now();
                    #[cfg(target_arch = "wasm32")]
                    let prepared_at = js_sys::Date::now();
                    check()?;
                    apply_started = true;
                    let result = session.apply_prepared(prepared).await;
                    #[cfg(not(target_arch = "wasm32"))]
                    log::debug!(target: "cell_editor::blueprint_latency",
                        "prepare_ms={:.3} apply_ms={:.3}",
                        prepared_at.duration_since(started).as_secs_f64() * 1000.,
                        prepared_at.elapsed().as_secs_f64() * 1000.);
                    #[cfg(target_arch = "wasm32")]
                    log::info!(target: "cell_editor::blueprint_latency",
                        "project={} asset={} prepare_ms={:.2} apply_ms={:.2}",
                        key.0, key.1, prepared_at - started, js_sys::Date::now() - prepared_at);
                    result
                }
                .await;
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectCommandStatus::Applied {
                        trace.revision = Some(result.revision);
                    }
                }
                let delivery = match &result {
                    Ok(result) if result.status == ProjectCommandStatus::Applied => {
                        if let Some((snapshot, property)) =
                            baseline.as_deref().and_then(|baseline| {
                                project_moved_blueprint(baseline, result)
                                    .map(|snapshot| (snapshot, false))
                                    .or_else(|| {
                                        property_request.as_ref().and_then(|request| {
                                            project_property_blueprint(baseline, request, result)
                                                .map(|snapshot| (snapshot, true))
                                        })
                                    })
                            })
                        {
                            Some(Ok(BlueprintEditDelivery::Local { snapshot, property }))
                        } else {
                            Some(
                                read_blueprint_delivery(
                                    session.as_ref(),
                                    (key.0, key.1, result.revision.value(), key.3),
                                    projection,
                                )
                                .await,
                            )
                        }
                    }
                    _ => None,
                };
                #[cfg(target_arch = "wasm32")]
                log::info!(target: "cell_editor::blueprint_latency",
                    "project={} asset={} local_receipt={} task_to_delivery_ms={:.2}",
                    key.0, key.1,
                    matches!(delivery.as_ref(), Some(Ok(BlueprintEditDelivery::Local { .. }))),
                    js_sys::Date::now() - web_started);
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Edited {
                    key,
                    generation,
                    label,
                    submission: submission_request.and_then(|request| {
                        let terminal = match &result {
                            Ok(result)
                                if result.status == ProjectCommandStatus::Applied
                                    || (result.status
                                        == ProjectCommandStatus::AcceptedInSession
                                        && session.document_session().is_some()) =>
                            {
                                BlueprintSubmissionResult::Accepted {
                                    before: submission_before,
                                    cursor: None,
                                }
                            }
                            Ok(result)
                                if confirmed_semantic
                                    && apply_started
                                    && session.document_session().is_some()
                                    && result.status == ProjectCommandStatus::Validated
                                    && result.diagnostics.is_empty()
                                    && result.revision == revision
                                    && result.diff.from_revision == revision
                                    && result.diff.to_revision == revision
                                    && result.diff.changes.is_empty() =>
                            {
                                BlueprintSubmissionResult::Unchanged {
                                    before: submission_before,
                                }
                            }
                            // Before apply no mutation has been submitted, even on Busy.
                            // Never infer rejection from an unknown write result.
                            Err(error)
                                if !apply_started || definite_blueprint_rejection(error.code()) =>
                            {
                                BlueprintSubmissionResult::Rejected
                            }
                            _ => return None,
                        };
                        Some(BlueprintSubmissionReceipt {
                            request,
                            binding_generation: submission_binding,
                            view_generation: generation,
                            result: terminal,
                        })
                    }),
                    result,
                    delivery: delivery.map(Box::new),
                })
                .observed(trace, busy)
            },
            "正在更新 Blueprint…".into(),
        );
        if outcome.error_code.is_some() {
            self.blueprint_author.pending_edit = false;
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn execute_blueprint_session_edit(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_blueprint_author() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图会话快照缺少冻结编辑序列，请重读",
            );
        };
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let generation = self.blueprint_author.generation.load(Ordering::Acquire);
        let submission_before = BlueprintEditContext {
            project: snapshot.project,
            asset: snapshot.asset,
            graph: snapshot.graph,
            project_revision: snapshot.project_revision,
            document_revision: snapshot.document_revision,
        };
        let submission_binding = self.session_binding_generation;
        let submission_request = match &command {
            ProjectCommand::ApplySemanticAction { request, .. } => Some(request.request_id),
            _ => None,
        };
        let guard = self.blueprint_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        self.blueprint_author.accepted_presentation = None;
        self.blueprint_author.feedback_submission = submission_request.map(|request| {
            (
                request,
                submission_before,
                generation,
                self.session_binding_generation,
            )
        });
        let label = label.to_owned();
        self.blueprint_author.pending_edit = true;
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Blueprint,
            key.0,
            key.1,
            self.application_session_generation(),
            key.3,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let command_id = cell_id::SystemIdGenerator.generate();
        if let Some(trace) = &mut trace {
            trace.link(command_id);
        }
        let outcome = self.dispatch_task(
            move || async move {
                if let Some(trace) = trace { drop(trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept)); }
                let _round_trip = trace.and_then(|trace| trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip));
                let result = if guard.load(Ordering::Acquire) != generation {
                    Err(blueprint_failure(
                        ProjectSessionErrorCode::Cancelled,
                        "蓝图文档已切换，未发出的编辑已取消",
                    ))
                } else {
                    session
                        .accept_session_edit_receipt(
                            command_id,
                            command,
                            label.clone(),
                            ProjectRevision::new(key.2),
                            cursor,
                        )
                        .await
                };
                if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                    trace.command = Some(result.command_id);
                    if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                        trace.revision = Some(ProjectRevision::new(key.2));
                        trace.cursor = Some(result.to);
                    }
                }
                // Consume the acceptance before requesting a graph/field lease.
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SessionReceipt {
                    key,
                    session: session.clone(),
                    generation,
                    label,
                    submission: submission_request.and_then(|request| {
                        let terminal = match &result {
                            Ok(result) if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession => BlueprintSubmissionResult::Accepted { before: submission_before, cursor: Some(result.to) },
                            Ok(_) => BlueprintSubmissionResult::Rejected,
                            Err(error) if definite_blueprint_rejection(error.code()) => BlueprintSubmissionResult::Rejected,
                            _ => return None,
                        };
                        Some(BlueprintSubmissionReceipt {
                            request, binding_generation: submission_binding,
                            view_generation: generation, result: terminal,
                        })
                    }),
                    result,
                }).observed(trace, busy)
            },
            "正在接受 Blueprint 编辑…".into(),
        );
        if outcome.error_code.is_some() {
            self.blueprint_author.pending_edit = false;
        }
        outcome
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn apply_document_session_publication(
        &mut self,
        project: db::ProjectId,
        session: cell_project::ProjectSessionHandle,
        label: String,
        result: Result<
            cell_project::ProjectSessionSaveResult,
            cell_project::ProjectSessionPortError,
        >,
    ) -> ProjectControllerOutcome {
        if result.as_ref().is_ok_and(|saved| {
            saved.command.status == ProjectCommandStatus::Validated
                && saved.command.diff.changes.is_empty()
        }) {
            let current = self.current_project_id() == Some(project)
                && self
                    .session
                    .as_ref()
                    .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &session));
            // A clean owner publishes nothing. Its receipt retains the previous
            // saved prefix and must not acknowledge unrelated confirmed edits.
            return if current {
                if let Ok(saved) = &result {
                    self.rebase_session_ui_publication(saved);
                }
                outcome(format!("{label}: no changes to save"))
            } else {
                outcome("Original project document save completed")
            };
        }
        self.apply_session_publication(project, session, label, result)
    }

    #[cfg(feature = "memory-authoring-test")]
    pub(in crate::project_controller) fn save_blueprint_session_edits(
        &mut self,
        label: &str,
    ) -> ProjectControllerOutcome {
        let snapshot = match self.current_blueprint_author() {
            Ok(snapshot) => snapshot,
            Err(outcome) => return outcome,
        };
        let Some(cursor) = snapshot.edit_cursor else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "蓝图会话快照缺少冻结编辑序列，请重读",
            );
        };
        let key = (
            snapshot.project,
            snapshot.asset,
            snapshot.project_revision.value(),
            Some(snapshot.graph),
        );
        let session = self.session.as_ref().unwrap().clone();
        let label = label.to_owned();
        self.dispatch_session_save(
            move || async move {
                let result = session
                    .save_document_session_edits(
                        cell_id::SystemIdGenerator.generate(),
                        key.1,
                        label.clone(),
                        ProjectRevision::new(key.2),
                        cursor,
                    )
                    .await;
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::SessionSaved {
                    key,
                    session: session.clone(),
                    label,
                    result,
                })
            },
            "正在保存 Blueprint 会话…".into(),
        )
    }
}
