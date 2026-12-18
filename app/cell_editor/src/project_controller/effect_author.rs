//! 将授权的 Effect 文档投影给属性面板，确认后交给原文档会话。
use super::*;
use asset_preview::effect_author_inspector::{
    EffectApplyRequest, EffectAuthorFrame, EffectAuthorVersion, EffectSubmissionResult,
    EffectViewLease,
};
use cell_id::IdGeneratorExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EffectReadKey {
    project: ProjectId,
    asset: AssetId,
    revision: cell_project::ProjectRevision,
    session_generation: u64,
    baseline: cell_project::ProjectDocumentBaseline,
    pub(super) lease: EffectViewLease,
}

impl EffectReadKey {
    fn matches_session(&self, project: Option<ProjectId>, session_generation: u64) -> bool {
        Some(self.project) == project && self.session_generation == session_generation
    }

    fn matches_asset(
        &self,
        asset: AssetId,
        project: Option<ProjectId>,
        session_generation: u64,
    ) -> bool {
        self.asset == asset && self.matches_session(project, session_generation)
    }
}
#[derive(Default)]
pub(super) struct EffectAuthorState {
    pub(super) key: Option<EffectReadKey>,
    wanted: Option<AssetId>,
    pub(super) snapshot: Option<cell_project::ProjectAuthorDocument>,
    pub(super) author_hash: Option<db::BlobId>,
    error: Option<String>,
    pub(super) reading: bool,
    retries: u8,
    receipt: Option<(EffectAuthorVersion, EffectViewLease, EffectSubmissionResult)>,
    pub(super) lease: Option<EffectViewLease>,
    unknown: BTreeMap<(ProjectId, AssetId), Arc<UnknownEffectWrite>>,
    queued: Option<QueuedEffectApply>,
    presentation_write_access: bool,
}
struct QueuedEffectApply {
    request: EffectApplyRequest,
    session: ProjectSessionHandle,
    session_generation: u64,
    baseline: cell_project::ProjectDocumentBaseline,
}
pub(super) struct UnknownEffectWrite {
    session: ProjectSessionHandle,
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    ticket: cell_project::ProjectDocumentCommandTicket,
}
impl ProjectController {
    pub fn retry_effect_author_from_document(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, ProjectSessionPortError> {
        if self.active_document() != Some((asset, EditorKind::Effect)) {
            return Err(effect_error(
                ProjectSessionErrorCode::InvalidTarget,
                "特效重读视图已退休",
            ));
        }
        self.invalidate_effect_author_projection();
        self.request_effect_author_from_document(asset)
    }
    pub(super) fn effect_read_key(
        &self,
        asset: AssetId,
    ) -> Result<EffectReadKey, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "Effect author",
                "未打开项目",
            )
        })?;
        let document = session.document_session().ok_or_else(|| {
            effect_error(
                ProjectSessionErrorCode::Unsupported,
                "请在文档工程中编辑特效",
            )
        })?;
        let baseline = document.current_open_document(asset)?.baseline;
        let snapshot = session.current_explorer_snapshot()?;
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        session.authorize_asset_views(snapshot.project_id, &[asset], revision)?;
        Ok(EffectReadKey {
            project: snapshot.project_id,
            asset,
            revision,
            session_generation: self.session_binding_generation,
            baseline,
            lease: self.effect_author.lease.ok_or_else(|| {
                effect_error(ProjectSessionErrorCode::InvalidTarget, "特效视图租约未绑定")
            })?,
        })
    }
    pub(crate) fn request_effect_author_from_document(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(lease) = self.effect_author.lease else {
            return Ok(false);
        };
        if self.active_document() != Some((asset, EditorKind::Effect)) {
            return Ok(false);
        }
        self.request_effect_author(Some(asset), lease);
        Ok(self.tasks.is_pending())
    }
    /// Only an active Effect author view requests this bounded projection.
    pub fn request_effect_author(&mut self, asset: Option<AssetId>, lease: EffectViewLease) {
        if asset.is_none() && self.effect_author.lease != Some(lease) {
            return;
        }
        if asset.is_some_and(|asset| self.active_document() != Some((asset, EditorKind::Effect))) {
            return;
        }
        if self.effect_author.lease != Some(lease) {
            self.invalidate_effect_author_projection();
        }
        self.effect_author.lease = Some(lease);
        self.effect_author.wanted = asset;
        let Some(asset) = asset else {
            if !self.effect_author.reading {
                self.effect_author.key = None;
                self.effect_author.snapshot = None;
                self.effect_author.author_hash = None;
                self.effect_author.error = None;
            }
            return;
        };

        // A root command/author worker owns the Session resource gate. Even
        // access-mode reads can interrupt its strict asynchronous read. Only
        // retain presentation while pending; confirmed writes revalidate live.
        if self.tasks.is_pending() || self.external_command_pending {
            return;
        }
        // Do not compete with an owned disposable resource read for metadata locks.
        // The cached projection stays on its frozen basis; confirmed writes drain
        // the reader and revalidate the live key before preparation.
        if self.background_read_in_flight()
            && self.effect_author.snapshot.is_some()
            && self.effect_author.key.as_ref().is_some_and(|key| {
                key.matches_asset(
                    asset,
                    self.current_project_id(),
                    self.session_binding_generation,
                ) && Some(key.revision) == self.document_revision
            })
        {
            return;
        }
        self.effect_author.presentation_write_access = self.query_write_access();

        if self.tasks.is_pending()
            || self.external_command_pending
            || self.scene.queued_edit.is_some()
            || self.blueprint_author_queued()
            || self.scene.refresh_requested
            || self.ui_author.refresh_requested
            || self.blueprint_refresh_needed()
        {
            return;
        }
        let key = match self.effect_read_key(asset) {
            Ok(key) => key,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => return,
            Err(error) => {
                self.effect_author.snapshot = None;
                self.effect_author.error = Some(error.to_string());
                return;
            }
        };
        if self.effect_author.key.as_ref() != Some(&key) {
            self.effect_author.key = Some(key.clone());
            self.effect_author.snapshot = None;
            self.effect_author.error = None;
            self.effect_author.retries = 0;
        }
        if self.effect_author.snapshot.is_some() || self.effect_author.error.is_some() {
            return;
        }
        // Dispose preview reads first; never race a second session reader on Web.
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            return;
        }
        let session = self.session.clone().expect("validated session");
        self.effect_author.reading = true;
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let author = session
                        .read_author_document(
                            cell_project::ProjectAuthorDocumentRequest {
                                project: key.project,
                                asset: key.asset,
                                expected_project_revision: key.revision,
                                max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
                            },
                            OperationContext::default(),
                        )
                        .await?;
                    Ok(EffectAuthorProjection { author })
                }
                .await;
                ProjectTaskEvent::EffectAuthorRead { key, result }
            },
            "正在读取特效参数…".into(),
        );
        if result.error_code.is_some() {
            self.effect_author.reading = false;
            self.effect_author.error = Some(result.status);
        }
    }
    fn effect_key_matches_session(&self) -> bool {
        self.effect_author.key.as_ref().is_some_and(|key| {
            key.matches_session(self.current_project_id(), self.session_binding_generation)
        })
    }
    fn query_write_access(&self) -> bool {
        match self.session.as_ref().map(|session| session.access_mode()) {
            Some(Ok(mode)) => mode == ProjectAccessMode::Writable,
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.effect_key_matches_session() =>
            {
                self.effect_author.presentation_write_access
            }
            _ => false,
        }
    }
    fn effect_write_access(&self) -> bool {
        if (self.background_read_in_flight()
            || self.tasks.is_pending()
            || self.external_command_pending)
            && self.effect_key_matches_session()
        {
            // Display-only cached mode while our reader owns the resource gate.
            // Confirmed requests wait for that receipt and then check live access.
            return self.effect_author.presentation_write_access;
        }
        self.query_write_access()
    }
    pub(super) fn invalidate_effect_author_projection(&mut self) {
        self.effect_author.key = None;
        self.effect_author.snapshot = None;
        self.effect_author.author_hash = None;
        self.effect_author.error = None;
    }
    pub(super) fn effect_author_queued(&self) -> bool {
        self.effect_author.queued.is_some()
    }
    pub(super) fn start_queued_effect_author(&mut self) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return None;
        }
        let queued = self.effect_author.queued.take()?;
        let version = queued.request.version;
        let request_lease = queued.request.lease;
        let same_session = queued.session_generation == self.session_binding_generation
            && self.session.as_ref().is_some_and(|current| {
                std::ptr::addr_eq(current.as_ref(), queued.session.as_ref())
            });
        let outcome = if self
            .effect_author
            .unknown
            .contains_key(&(version.project, version.asset))
        {
            scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "特效写入结果未知，保留原会话与命令见证，不能盲重试",
            )
        } else if !same_session {
            scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "项目会话已切换，原特效提交已取消",
            )
        } else if !self.query_write_access() {
            scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写")
        } else {
            self.dispatch_effect_apply(queued.session, queued.baseline, queued.request)
        };
        if outcome.error_code.is_some() {
            self.effect_author.receipt = Some((
                version,
                request_lease,
                EffectSubmissionResult::Rejected(outcome.status.clone()),
            ));
        }
        Some(outcome)
    }
    pub(super) fn start_effect_author_read_if_requested(&mut self) -> bool {
        if !self.tasks.is_pending()
            && self.effect_author_read_requested()
            && let Some(lease) = self.effect_author.lease
        {
            self.request_effect_author(self.effect_author.wanted, lease);
            return self.tasks.is_pending();
        }
        false
    }
    pub(super) fn effect_author_read_requested(&self) -> bool {
        self.effect_author
            .wanted
            .is_some_and(|asset| self.active_document() == Some((asset, EditorKind::Effect)))
            && self.effect_author.snapshot.is_none()
            && self.effect_author.error.is_none()
    }
    pub fn verify_effect_write(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待项目操作完成后核实特效写入结果",
            );
        }
        let active_key = self.current_project_id().and_then(|project| {
            let (asset, EditorKind::Effect) = self.active_document()? else {
                return None;
            };
            Some((project, asset))
        });
        let owner = active_key
            .and_then(|key| self.effect_author.unknown.get(&key).cloned())
            .or_else(|| self.effect_author.unknown.values().next().cloned());
        let Some(owner) = owner else {
            return outcome("没有未知特效写入结果");
        };
        self.dispatch_task(
            move || async move {
                let document = owner.session.document_session().expect("原特效文档会话");
                let mut result = document.query_command_result(owner.ticket.clone()).await;
                if matches!(
                    result,
                    Ok(cell_project::ProjectDocumentCommandOutcome::AwaitingRecovery)
                ) && document.flush_document_recovery().await.is_ok()
                {
                    result = document.query_command_result(owner.ticket.clone()).await;
                }
                ProjectTaskEvent::EffectOutcomeVerified { owner, result }
            },
            "正在核实原特效文档命令…".into(),
        )
    }
    pub(super) fn finish_effect_outcome(
        &mut self,
        owner: Arc<UnknownEffectWrite>,
        result: Result<cell_project::ProjectDocumentCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        use cell_project::ProjectDocumentCommandOutcome;
        let unknown_key = (owner.version.project, owner.version.asset);
        if !self
            .effect_author
            .unknown
            .get(&unknown_key)
            .is_some_and(|current| Arc::ptr_eq(current, &owner))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "原特效命令已退休",
            );
        }
        let result = match result {
            Err(error) => return scene_port_outcome(error),
            Ok(ProjectDocumentCommandOutcome::Synced { result }) => EffectWriteResult::Attempted {
                ticket: owner.ticket.clone(),
                result: Ok(result),
            },
            Ok(ProjectDocumentCommandOutcome::NotCommitted) => EffectWriteResult::KnownFailure(
                effect_error(ProjectSessionErrorCode::InvalidRequest, "原特效修改未提交"),
            ),
            Ok(state) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    format!(
                        "特效命令 {} 暂无确定结果 · {state:?}",
                        owner.ticket.command_id
                    ),
                );
            }
        };
        self.effect_author.unknown.remove(&unknown_key);
        self.finish_effect_author_apply(owner.version, owner.lease, owner.session.clone(), result)
    }
    pub fn cached_effect_author(
        &self,
        asset: AssetId,
    ) -> Option<&cell_project::ProjectAuthorDocument> {
        self.effect_author.key.as_ref().filter(|key| {
            key.matches_asset(
                asset,
                self.current_project_id(),
                self.session_binding_generation,
            ) && Some(key.revision) == self.document_revision
        })?;
        self.effect_author.snapshot.as_ref()
    }
    pub fn effect_author_frame(&self, asset: AssetId) -> Option<EffectAuthorFrame<'_>> {
        let key = self.effect_author.key.as_ref().filter(|key| {
            key.matches_asset(
                asset,
                self.current_project_id(),
                self.session_binding_generation,
            )
        })?;
        Some(EffectAuthorFrame {
            project: key.project,
            asset,
            project_revision: key.revision,
            author: self.cached_effect_author(asset),
            writable: self.effect_write_access(),
            pending: self.has_pending_operation()
                || self.effect_author.queued.as_ref().is_some_and(|q| {
                    q.request.version.project == key.project && q.request.version.asset == asset
                }),
            unknown: self
                .effect_author
                .unknown
                .contains_key(&(key.project, asset)),
            error: self.effect_author.error.as_deref(),
            lease: key.lease,
        })
    }
    pub(super) fn finish_effect_author_read(
        &mut self,
        key: EffectReadKey,
        result: Result<EffectAuthorProjection, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        self.effect_author.reading = false;
        if self.effect_author.wanted != Some(key.asset)
            || self.effect_author.key.as_ref() != Some(&key)
            || self.active_document() != Some((key.asset, EditorKind::Effect))
        {
            self.effect_author.key = None;
            self.effect_author.snapshot = None;
            self.effect_author.author_hash = None;
            return outcome("特效读取来源已退休");
        }
        let live = self.effect_read_key(key.asset);
        if live.as_ref() != Ok(&key) {
            self.effect_author.key = None;
            self.effect_author.snapshot = None;
            self.effect_author.author_hash = None;
            return outcome("特效读取来源已退休");
        }
        match result {
            Ok(projection)
                if projection.author.project == key.project
                    && projection.author.asset == key.asset
                    && projection.author.project_revision == key.revision =>
            {
                // The completed read has just revalidated live authorization and the exact
                // author/key. Adopt its view revision without weakening cached PR filters.
                self.document_revision = Some(key.revision);
                self.effect_author.author_hash =
                    Some(db::BlobId::for_bytes(&projection.author.document.bytes));
                self.effect_author.snapshot = Some(projection.author);
                self.effect_author.error = None;
                outcome("特效参数已就绪")
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.effect_author.retries < 8 =>
            {
                self.effect_author.retries += 1;
                outcome("特效作者读取等待会话就绪…")
            }
            Err(error) => {
                self.effect_author.error = Some(error.to_string());
                scene_port_outcome(error)
            }
            Ok(_) => {
                self.effect_author.error = Some("特效作者读取身份不一致".into());
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "特效作者读取身份不一致",
                )
            }
        }
    }
    pub fn apply_effect_author(&mut self, request: EffectApplyRequest) -> ProjectControllerOutcome {
        if self
            .effect_author
            .unknown
            .contains_key(&(request.version.project, request.version.asset))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "特效写入结果未知，保留原会话与命令见证，不能盲重试",
            );
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用特效参数",
            );
        }
        if !self.effect_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let version = request.version;
        let same = self.effect_author.lease == Some(request.lease)
            && self.effect_author.author_hash == Some(request.original_hash)
            && self.active_document() == Some((version.asset, EditorKind::Effect))
            && self.effect_author.snapshot.as_ref().is_some_and(|author| {
                author.project == version.project
                    && author.asset == version.asset
                    && author.project_revision == version.project_revision
                    && author.document.revision == version.author_revision
            })
            && if self.background_read_in_flight() {
                self.effect_author.key.as_ref().is_some_and(|key| {
                    key.project == version.project
                        && key.asset == version.asset
                        && key.revision == version.project_revision
                        && key.session_generation == self.session_binding_generation
                })
            } else {
                self.effect_read_key(version.asset)
                    .is_ok_and(|key| self.effect_author.key.as_ref() == Some(&key))
            };
        if !same {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效来源或作者版本已变化，请读取当前参数后重试",
            );
        }
        let session = self.session.clone().expect("validated session");
        let Some(baseline) = self.effect_author.key.as_ref().map(|key| key.baseline) else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效文档编辑视图已改变",
            );
        };
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            self.effect_author.queued = Some(QueuedEffectApply {
                request,
                session,
                session_generation: self.session_binding_generation,
                baseline,
            });
            return outcome("正在结束预览读取，然后应用已确认的特效参数…");
        }
        self.dispatch_effect_apply(session, baseline, request)
    }
    fn dispatch_effect_apply(
        &mut self,
        session: ProjectSessionHandle,
        baseline: cell_project::ProjectDocumentBaseline,
        request: EffectApplyRequest,
    ) -> ProjectControllerOutcome {
        let version = request.version;
        self.dispatch_task(
            move || async move {
                let command_id = cell_id::SystemIdGenerator.generate();
                let result =
                    prepare_and_apply_effect(&session, baseline, command_id, &request).await;
                ProjectTaskEvent::EffectAuthorApplied {
                    version,
                    lease: request.lease,
                    session,
                    result,
                }
            },
            "正在确认特效文档修改…".into(),
        )
    }
    pub(super) fn finish_effect_author_apply(
        &mut self,
        version: EffectAuthorVersion,
        lease: EffectViewLease,
        session: ProjectSessionHandle,
        result: EffectWriteResult,
    ) -> ProjectControllerOutcome {
        let current_session = self
            .session
            .as_ref()
            .is_some_and(|current| std::ptr::addr_eq(current.as_ref(), session.as_ref()));
        let (feedback, outcome, accepted) = match result {
            EffectWriteResult::KnownFailure(error) => (
                EffectSubmissionResult::Rejected(error.to_string()),
                scene_port_outcome(error),
                false,
            ),
            EffectWriteResult::NoChange => (
                EffectSubmissionResult::NoChange,
                outcome("特效定义无变化"),
                false,
            ),
            EffectWriteResult::Attempted {
                ticket,
                result: Err(error),
            } => {
                self.effect_author.unknown.insert(
                    (version.project, version.asset),
                    Arc::new(UnknownEffectWrite {
                        session,
                        version,
                        lease,
                        ticket,
                    }),
                );
                (
                    EffectSubmissionResult::Unknown(error.to_string()),
                    scene_port_outcome(error),
                    false,
                )
            }
            EffectWriteResult::Attempted {
                ticket,
                result: Ok(result),
            } => {
                let accepted = matches!(
                    result.status,
                    ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                );
                if !accepted
                    && result.diagnostics.iter().any(|diagnostic| {
                        matches!(
                            diagnostic.code,
                            ProjectErrorCode::RecoveryRequired | ProjectErrorCode::FaultedSession
                        )
                    })
                {
                    self.effect_author.unknown.insert(
                        (version.project, version.asset),
                        Arc::new(UnknownEffectWrite {
                            session,
                            version,
                            lease,
                            ticket,
                        }),
                    );
                    let message = "特效文档修改需要核实原命令结果";
                    (
                        EffectSubmissionResult::Unknown(message.into()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                        false,
                    )
                } else {
                    let outcome = if current_session {
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label: "编辑特效参数".into(),
                            effects: Default::default(),
                        })
                    } else {
                        outcome("已消费原特效文档命令的回执")
                    };
                    let feedback = if accepted {
                        EffectSubmissionResult::Applied
                    } else {
                        EffectSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome, accepted)
                }
            }
        };
        self.effect_author.receipt = Some((version, lease, feedback));
        if accepted && current_session {
            self.invalidate_effect_author_projection();
        }
        outcome
    }
    pub(crate) fn take_effect_author_receipt(
        &mut self,
    ) -> Option<(EffectAuthorVersion, EffectViewLease, EffectSubmissionResult)> {
        self.effect_author.receipt.take()
    }
}
fn effect_error(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "effect author", message)
}
pub(super) struct EffectAuthorProjection {
    author: cell_project::ProjectAuthorDocument,
}
pub(super) enum EffectWriteResult {
    KnownFailure(ProjectSessionPortError),
    NoChange,
    Attempted {
        ticket: cell_project::ProjectDocumentCommandTicket,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
}

async fn prepare_and_apply_effect(
    session: &ProjectSessionHandle,
    baseline: cell_project::ProjectDocumentBaseline,
    command_id: cell_project::ProjectCommandId,
    request: &EffectApplyRequest,
) -> EffectWriteResult {
    let prepared = async {
        let document = session.document_session().ok_or_else(|| {
            effect_error(
                ProjectSessionErrorCode::Unsupported,
                "请在文档工程中编辑特效",
            )
        })?;
        let version = request.version;
        if baseline.project() != version.project
            || baseline.asset() != version.asset
            || baseline.project_revision() != version.project_revision
            || baseline.document_revision() != version.author_revision
        {
            return Err(effect_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效文档作者基线已改变",
            ));
        }
        let command = ProjectCommand::ApplySemanticAction {
            asset: version.asset,
            request: request.semantic_request(cell_semantics::SemanticRequestId::from_raw(
                command_id.into_raw(),
            ))?,
        };
        let ticket = document.document_command_result_ticket(baseline, command_id, &command)?;
        let plan = document
            .prepare_document_command(baseline, command_id, command)
            .await?;
        Ok((document, ticket, plan))
    }
    .await;
    match prepared {
        Err(error)
            if error.code() == ProjectSessionErrorCode::InvalidRequest
                && error.provider_message() == "Effect definition unchanged" =>
        {
            EffectWriteResult::NoChange
        }
        Err(error) => EffectWriteResult::KnownFailure(error),
        Ok((document, ticket, plan)) => EffectWriteResult::Attempted {
            ticket,
            result: document
                .apply_prepared_document_command(plan)
                .await
                .map(|receipt| receipt.result),
        },
    }
}

impl ProjectController {
    pub fn effect_drop_resource(
        &self,
        entry: &ProjectBrowserEntryRef,
    ) -> Result<(AssetId, AssetKind, String), ProjectControllerOutcome> {
        let item = self.resolve_entry_snapshot(entry, ProjectControllerErrorCode::StaleEntry)?;
        match (item.key, item.kind) {
            (
                ProjectEntryRef::Asset { id },
                ProjectEntryKind::Asset {
                    asset_kind: kind @ (AssetKind::Model | AssetKind::Texture | AssetKind::Audio),
                },
            ) => Ok((id, kind, item.display_name)),
            _ => Err(crate::scene_ui::status("请选择项目模型、贴图或声音")),
        }
    }
}
