//! Authorized Effect author projection and confirmed requests on the existing session.
//! This state owns no working copy, author revision, history or persistence.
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
    pub(super) cursor: Option<cell_project::ProjectEditCursor>,
    pub(super) lease: EffectViewLease,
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
    unknown: Option<Arc<UnknownEffectWrite>>,
    queued: Option<EffectApplyRequest>,
    presentation_write_access: bool,
}
pub(super) struct UnknownEffectWrite {
    session: ProjectSessionHandle,
    version: EffectAuthorVersion,
    lease: EffectViewLease,
    command: cell_project::ProjectCommandId,
    ticket: Option<cell_project::ProjectPreparedOutcomeTicket>,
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
        let snapshot = session.current_explorer_snapshot()?;
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        session.authorize_asset_views(snapshot.project_id, &[asset], revision)?;
        Ok(EffectReadKey {
            project: snapshot.project_id,
            asset,
            revision,
            session_generation: self.session_binding_generation,
            cursor: session.author_cursor()?,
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
                key.asset == asset
                    && Some(key.project) == self.current_project_id()
                    && key.session_generation == self.session_binding_generation
                    && Some(key.revision) == self.document_revision
            })
        {
            return;
        }
        match self.session.as_ref().map(|session| session.access_mode()) {
            Some(Ok(mode)) => {
                self.effect_author.presentation_write_access = mode == ProjectAccessMode::Writable
            }
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.effect_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) => {}
            _ => self.effect_author.presentation_write_access = false,
        }

        if self.tasks.is_pending()
            || self.external_command_pending
            || self.scene.queued_edit.is_some()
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
            "正在读取体积特效作者参数…".into(),
        );
        if result.error_code.is_some() {
            self.effect_author.reading = false;
            self.effect_author.error = Some(result.status);
        }
    }
    fn effect_write_access(&self) -> bool {
        if (self.background_read_in_flight()
            || self.tasks.is_pending()
            || self.external_command_pending)
            && self.effect_author.key.as_ref().is_some_and(|key| {
                key.session_generation == self.session_binding_generation
                    && Some(key.project) == self.current_project_id()
            })
        {
            // Display-only cached mode while our reader owns the resource gate.
            // Confirmed requests wait for that receipt and then check live access.
            return self.effect_author.presentation_write_access;
        }
        match self.session.as_ref().map(|session| session.access_mode()) {
            Some(Ok(mode)) => mode == ProjectAccessMode::Writable,
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.effect_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) =>
            {
                self.effect_author.presentation_write_access
            }
            _ => false,
        }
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
        let request = self.effect_author.queued.take()?;
        let version = request.version;
        let request_lease = request.lease;
        let outcome = self.apply_effect_author(request);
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
        if !self.tasks.is_pending() && self.effect_author_read_requested() {
            self.request_effect_author(
                self.effect_author.wanted,
                self.effect_author.lease.unwrap(),
            );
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
        let Some(owner) = self.effect_author.unknown.clone() else {
            return outcome("没有未知特效写入结果");
        };
        let Some(ticket) = owner.ticket.clone() else {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                format!(
                    "原provider未提供opaque outcome ticket，继续保留命令{}与原会话；不重放",
                    owner.command
                ),
            );
        };
        self.dispatch_task(
            move || async move {
                let result = owner.session.prepared_command_outcome(&ticket).await;
                ProjectTaskEvent::EffectOutcomeVerified { owner, result }
            },
            "正在原会话核实特效命令结果（不重放）…".into(),
        )
    }
    pub(super) fn finish_effect_outcome(
        &mut self,
        owner: Arc<UnknownEffectWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        self.finish_effect_outcome_inner(owner, result)
    }
    fn finish_effect_outcome_inner(
        &mut self,
        owner: Arc<UnknownEffectWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if !self
            .effect_author
            .unknown
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &owner))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "特效未知结果owner已退休，未释放其它命令",
            );
        }
        let feedback = match result {
            Err(error) => return scene_port_outcome(error),
            Ok(cell_project::ProjectPreparedCommandOutcome::Unknown { reason }) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    format!(
                        "命令{}尚无确定结果：{reason:?}；保留原会话与ticket，不重放",
                        owner.command
                    ),
                );
            }
            Ok(cell_project::ProjectPreparedCommandOutcome::Applied { .. }) => {
                EffectSubmissionResult::Applied
            }
            Ok(cell_project::ProjectPreparedCommandOutcome::NotApplied { code, .. }) => {
                EffectSubmissionResult::Rejected(format!(
                    "原Core确定命令未应用：{code:?}；可明确修改草稿后再发新的命令"
                ))
            }
        };
        let applied = matches!(&feedback, EffectSubmissionResult::Applied);
        self.effect_author.unknown = None;
        self.effect_author.receipt = Some((owner.version, owner.lease, feedback));
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), owner.session.as_ref()));
        if current {
            if applied {
                self.invalidate_effect_author_projection();
            }
            self.refresh();
        }
        ProjectControllerOutcome {
            status: if applied {
                "已核实原特效命令Applied；按真实Project状态刷新，没有伪造Diff或重放"
            } else {
                "已核实原特效命令确定未应用；原会话与作者状态保留，未重放"
            }
            .into(),
            model_changed: current,
            ..Default::default()
        }
    }
    pub fn has_unknown_effect_write(&self) -> bool {
        self.effect_author.unknown.is_some()
    }
    pub fn cached_effect_author(
        &self,
        asset: AssetId,
    ) -> Option<&cell_project::ProjectAuthorDocument> {
        self.effect_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
                && Some(key.revision) == self.document_revision
        })?;
        self.effect_author.snapshot.as_ref()
    }
    pub fn effect_author_frame(&self, asset: AssetId) -> Option<EffectAuthorFrame<'_>> {
        let key = self.effect_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
        })?;
        Some(EffectAuthorFrame {
            project: key.project,
            asset,
            project_revision: key.revision,
            author: self.cached_effect_author(asset),
            writable: self.effect_write_access(),
            pending: self.has_pending_operation() || self.effect_author.queued.is_some(),
            unknown: self.has_unknown_effect_write(),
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
            return outcome("体积特效读取来源已退休");
        }
        let live = self.effect_read_key(key.asset);
        if live.as_ref() != Ok(&key) {
            self.effect_author.key = None;
            self.effect_author.snapshot = None;
            return outcome("体积特效读取来源已退休");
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
                outcome("体积特效作者参数已就绪")
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.effect_author.retries < 8 =>
            {
                self.effect_author.retries += 1;
                outcome("体积特效作者读取等待会话就绪…")
            }
            Err(error) => {
                self.effect_author.error = Some(error.to_string());
                scene_port_outcome(error)
            }
            Ok(_) => {
                self.effect_author.error = Some("体积特效作者读取身份不一致".into());
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "体积特效作者读取身份不一致",
                )
            }
        }
    }
    pub fn apply_effect_author(&mut self, request: EffectApplyRequest) -> ProjectControllerOutcome {
        if self.effect_author.unknown.is_some() {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "特效写入结果未知，保留原会话与命令见证，不能盲重试",
            );
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用体积特效参数",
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
                "体积特效来源或作者版本已变化，请读取当前参数后重试",
            );
        }
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            self.effect_author.queued = Some(request);
            return outcome("正在结束预览读取，然后应用已确认的体积特效参数…");
        }
        let session = self.session.clone().expect("validated session");
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            let Some(cursor) = self.effect_author.key.as_ref().and_then(|key| key.cursor) else {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "特效作者投影缺少确认时的会话游标，请重新读取",
                );
            };
            return self.dispatch_task(
                move || async move {
                    let command = cell_id::SystemIdGenerator.generate();
                    let context = OperationContext::default();
                    let prepared = crate::run_input::read_with_backoff(&context, || {
                        prepare_effect_session_request(session.as_ref(), &request, cursor, command)
                    })
                    .await;
                    let result = match prepared {
                        Err(error) => EffectWriteResult::KnownFailure(error),
                        Ok(None) => EffectWriteResult::NoChange,
                        Ok(Some(prepared)) => EffectWriteResult::SessionAttempted {
                            command,
                            result: session.apply_prepared_session_edit(prepared).await,
                        },
                    };
                    ProjectTaskEvent::EffectAuthorApplied {
                        version,
                        lease: request.lease,
                        session,
                        result,
                    }
                },
                "正在确认体积特效会话修改…".into(),
            );
        }
        self.dispatch_task(
            move || async move {
                let result = match request
                    .prepare(
                        session.as_ref(),
                        cell_id::SystemIdGenerator.generate(),
                        "编辑体积特效完整定义".into(),
                        OperationContext::default(),
                    )
                    .await
                {
                    Err(error) => EffectWriteResult::KnownFailure(error),
                    Ok(None) => EffectWriteResult::NoChange,
                    Ok(Some(prepared)) => {
                        let command = prepared.preview().command_id;
                        let ticket = prepared.outcome_ticket().ok();
                        EffectWriteResult::Attempted {
                            command,
                            ticket,
                            result: session.apply_prepared(prepared).await,
                        }
                    }
                };
                ProjectTaskEvent::EffectAuthorApplied {
                    version,
                    lease: request.lease,
                    session,
                    result,
                }
            },
            "正在应用体积特效完整定义…".into(),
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
        let mut published = false;
        let (feedback, outcome) = match result {
            #[cfg(feature = "memory-authoring-test")]
            EffectWriteResult::SessionAttempted { command, result } => match result {
                Err(error) => {
                    self.effect_author.unknown = Some(Arc::new(UnknownEffectWrite {
                        session,
                        version,
                        lease,
                        command,
                        ticket: None,
                    }));
                    (
                        EffectSubmissionResult::Unknown(error.to_string()),
                        scene_port_outcome(error),
                    )
                }
                Ok(result)
                    if result.status
                        != cell_project::ProjectSessionEditStatus::AcceptedInSession
                        && result.diagnostics.iter().any(|diagnostic| {
                            matches!(
                                diagnostic.code,
                                ProjectErrorCode::RecoveryRequired
                                    | ProjectErrorCode::FaultedSession
                            )
                        }) =>
                {
                    self.effect_author.unknown = Some(Arc::new(UnknownEffectWrite {
                        session,
                        version,
                        lease,
                        command,
                        ticket: None,
                    }));
                    let message =
                        "特效会话确认需要恢复核实，保留原命令与会话，不盲目重试".to_owned();
                    (
                        EffectSubmissionResult::Unknown(message.clone()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                    )
                }
                Ok(result) => {
                    published =
                        result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession;
                    let outcome = self.apply_session_history(
                        (version.project, session),
                        "确认体积特效修改".into(),
                        Ok(result),
                        None,
                        None,
                        Default::default(),
                    );
                    let feedback = if published {
                        EffectSubmissionResult::Applied
                    } else {
                        EffectSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome)
                }
            },
            EffectWriteResult::KnownFailure(error) => (
                EffectSubmissionResult::Rejected(error.to_string()),
                scene_port_outcome(error),
            ),
            EffectWriteResult::NoChange => {
                (EffectSubmissionResult::NoChange, outcome("特效定义无变化"))
            }
            EffectWriteResult::Attempted {
                command,
                ticket,
                result: Err(error),
            } => {
                self.effect_author.unknown = Some(Arc::new(UnknownEffectWrite {
                    session,
                    version,
                    lease,
                    command,
                    ticket,
                }));
                (
                    EffectSubmissionResult::Unknown(error.to_string()),
                    scene_port_outcome(error),
                )
            }
            EffectWriteResult::Attempted {
                command,
                ticket,
                result: Ok(result),
            } => {
                if result.status != ProjectCommandStatus::Applied
                    && (result.diagnostics.iter().any(|d| {
                        matches!(
                            d.code,
                            cell_project::ProjectErrorCode::RecoveryRequired
                                | cell_project::ProjectErrorCode::FaultedSession
                        )
                    }) || session.current_explorer_snapshot().is_err())
                {
                    self.effect_author.unknown = Some(Arc::new(UnknownEffectWrite {
                        session,
                        version,
                        lease,
                        command,
                        ticket,
                    }));
                    let message = "特效发布结果需核对，不能据非Applied认定未发布".to_owned();
                    (
                        EffectSubmissionResult::Unknown(message.clone()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                    )
                } else {
                    published = result.status == ProjectCommandStatus::Applied;
                    let outcome = if self.session.as_ref().is_some_and(|current| {
                        std::ptr::addr_eq(current.as_ref(), session.as_ref())
                    }) {
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label: "编辑体积特效完整定义".into(),
                            effects: Default::default(),
                        })
                    } else {
                        outcome(if published {
                            "原项目特效已确认，原会话回执已消费"
                        } else {
                            "原项目特效修改未被接受"
                        })
                    };
                    let feedback = if published {
                        EffectSubmissionResult::Applied
                    } else {
                        EffectSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome)
                }
            }
        };
        self.effect_author.receipt = Some((version, lease, feedback));
        if published && current_session {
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
    #[cfg(feature = "memory-authoring-test")]
    SessionAttempted {
        command: cell_project::ProjectCommandId,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
    },
    Attempted {
        command: cell_project::ProjectCommandId,
        ticket: Option<cell_project::ProjectPreparedOutcomeTicket>,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
}
#[cfg(feature = "memory-authoring-test")]
pub(super) async fn prepare_effect_session_request(
    session: &dyn ProjectSessionPort,
    request: &EffectApplyRequest,
    cursor: cell_project::ProjectEditCursor,
    command: cell_project::ProjectCommandId,
) -> Result<Option<cell_project::ProjectPreparedSessionEdit>, ProjectSessionPortError> {
    let version = request.version;
    let changed = || {
        effect_error(
            ProjectSessionErrorCode::RevisionConflict,
            "特效确认时的项目、作者版本或会话游标已变化",
        )
    };
    let check = || async {
        if session.manifest().project_id != version.project
            || session.author_cursor()? != Some(cursor)
        {
            return Err(changed());
        }
        let author = session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project: version.project,
                    asset: version.asset,
                    expected_project_revision: version.project_revision,
                    max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
                },
                OperationContext::default(),
            )
            .await?;
        if author.project != version.project
            || author.asset != version.asset
            || author.project_revision != version.project_revision
            || author.document.revision != version.author_revision
            || author.document.domain != "cell.effect"
            || db::BlobId::for_bytes(&author.document.bytes) != request.original_hash
            || session.author_cursor()? != Some(cursor)
        {
            return Err(changed());
        }
        Ok(())
    };
    check().await?;
    let prepared = session
        .prepare_session_edit(
            command,
            ProjectCommand::ApplySemanticAction {
                asset: version.asset,
                request: request.semantic_request(cell_semantics::SemanticRequestId::from_raw(
                    command.into_raw(),
                ))?,
            },
            "编辑体积特效完整定义".into(),
            version.project_revision,
            cursor,
        )
        .await;
    check().await?;
    match prepared {
        Err(error)
            if error.code() == ProjectSessionErrorCode::InvalidRequest
                && error.provider_message() == "Effect definition unchanged" =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "effect_author_tests.rs"]
mod tests;
