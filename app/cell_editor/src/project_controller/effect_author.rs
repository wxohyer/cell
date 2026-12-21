//! 将授权的 Effect 文档投影给属性面板，确认后交给原文档会话。
use super::*;
use asset_preview::effect_author_inspector::{
    EffectApplyRequest, EffectAuthorFrame, EffectAuthorVersion, EffectSubmissionResult,
    EffectVerifyTarget, EffectViewLease,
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
            lease: self.authoring.effect_author.lease.ok_or_else(|| {
                effect_error(ProjectSessionErrorCode::InvalidTarget, "特效视图租约未绑定")
            })?,
        })
    }
    pub(crate) fn request_effect_author_from_document(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(lease) = self.authoring.effect_author.lease else {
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
        if asset.is_none() && self.authoring.effect_author.lease != Some(lease) {
            return;
        }
        if asset.is_some_and(|asset| self.active_document() != Some((asset, EditorKind::Effect))) {
            return;
        }
        if self.authoring.effect_author.lease != Some(lease) {
            self.invalidate_effect_author_projection();
        }
        self.authoring.effect_author.lease = Some(lease);
        self.authoring.effect_author.wanted = asset;
        let Some(asset) = asset else {
            if !self.authoring.effect_author.reading {
                self.authoring.effect_author.key = None;
                self.authoring.effect_author.snapshot = None;
                self.authoring.effect_author.author_hash = None;
                self.authoring.effect_author.error = None;
            }
            return;
        };

        // A root command/author worker owns the Session resource gate. Even
        // access-mode reads can interrupt its strict asynchronous read. Only
        // retain presentation while pending; confirmed writes revalidate live.
        if self.tasks.is_pending() || self.external_command_pending || self.effect_author_queued() {
            return;
        }
        // Do not compete with an owned disposable resource read for metadata locks.
        // The cached projection stays on its frozen basis; confirmed writes drain
        // the reader and revalidate the live key before preparation.
        if self.background_read_in_flight()
            && self.authoring.effect_author.snapshot.is_some()
            && self.authoring.effect_author.key.as_ref().is_some_and(|key| {
                key.matches_asset(
                    asset,
                    self.current_project_id(),
                    self.session_binding_generation,
                ) && Some(key.revision) == self.document_revision
            })
        {
            return;
        }
        self.authoring.effect_author.presentation_write_access = self.query_write_access();

        if self.tasks.is_pending()
            || self.external_command_pending
            || self.scene.queued_edit.is_some()
            || self.blueprint_author_queued()
            || self.scene.refresh_requested
            || self.authoring.ui_author.refresh_requested
            || self.blueprint_refresh_needed()
        {
            return;
        }
        let key = match self.effect_read_key(asset) {
            Ok(key) => key,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => return,
            Err(error) => {
                self.authoring.effect_author.snapshot = None;
                self.authoring.effect_author.error = Some(error.to_string());
                return;
            }
        };
        if self.authoring.effect_author.key.as_ref() != Some(&key) {
            self.authoring.effect_author.key = Some(key.clone());
            self.authoring.effect_author.snapshot = None;
            self.authoring.effect_author.error = None;
            self.authoring.effect_author.retries = 0;
        }
        if self.authoring.effect_author.snapshot.is_some() || self.authoring.effect_author.error.is_some() {
            return;
        }
        // Dispose preview reads first; never race a second session reader on Web.
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            return;
        }
        let session = self.session.clone().expect("validated session");
        self.authoring.effect_author.reading = true;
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
            self.authoring.effect_author.reading = false;
            self.authoring.effect_author.error = Some(result.status);
        }
    }
    fn effect_key_matches_session(&self) -> bool {
        self.authoring.effect_author.key.as_ref().is_some_and(|key| {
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
                self.authoring.effect_author.presentation_write_access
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
            return self.authoring.effect_author.presentation_write_access;
        }
        self.query_write_access()
    }
    pub(super) fn invalidate_effect_author_projection(&mut self) {
        self.authoring.effect_author.key = None;
        self.authoring.effect_author.snapshot = None;
        self.authoring.effect_author.author_hash = None;
        self.authoring.effect_author.error = None;
    }
    pub(super) fn try_advance_effect_author_projection(
        &mut self,
        asset: AssetId,
        from_revision: cell_project::ProjectRevision,
        to_revision: cell_project::ProjectRevision,
    ) -> bool {
        if self.active_document() != Some((asset, EditorKind::Effect))
            || self.authoring.effect_author.reading
            || self.authoring.effect_author.snapshot.is_none()
        {
            return false;
        }
        let Some(old_key) = self.authoring.effect_author.key.clone() else {
            return false;
        };
        if !old_key.matches_asset(
            asset,
            self.current_project_id(),
            self.session_binding_generation,
        ) || old_key.revision != from_revision
        {
            return false;
        }
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Some(document_session) = session.document_session() else {
            return false;
        };
        let Ok(open) = document_session.current_open_document(asset) else {
            return false;
        };
        if open.baseline.project() != old_key.project
            || open.baseline.asset() != asset
            || open.baseline.project_revision() != to_revision
        {
            return false;
        }
        if session
            .authorize_asset_views(old_key.project, &[asset], to_revision)
            .is_err()
        {
            return false;
        }
        let Some(working_doc) =
            scene_editor::EffectAdapter::working_document(asset, open.working.as_ref())
        else {
            return false;
        };
        let Ok(bytes) = working_doc.encode() else {
            return false;
        };
        let hash = db::BlobId::for_bytes(&bytes);
        let Some(snapshot) = self.authoring.effect_author.snapshot.as_mut() else {
            return false;
        };
        snapshot.project_revision = to_revision;
        snapshot.document.revision = open.baseline.document_revision();
        snapshot.document.dirty = open.dirty;
        snapshot.document.bytes = bytes.into();
        self.authoring.effect_author.key = Some(EffectReadKey {
            revision: to_revision,
            baseline: open.baseline,
            ..old_key
        });
        self.authoring.effect_author.author_hash = Some(hash);
        self.authoring.effect_author.error = None;
        self.authoring.effect_author.retries = 0;
        self.document_revision = Some(to_revision);
        true
    }
    pub(super) fn try_apply_document_effect_result(
        &mut self,
        result: &cell_project::ProjectCommandResult,
    ) -> bool {
        let Some((asset, EditorKind::Effect)) = self.active_document() else {
            return false;
        };
        if result.diff.to_revision != result.revision {
            return false;
        }
        self.try_advance_effect_author_projection(
            asset,
            result.diff.from_revision,
            result.revision,
        )
    }
    pub(super) fn effect_author_queued(&self) -> bool {
        self.authoring.effect_author.queued.is_some()
    }
    pub(super) fn start_queued_effect_author(&mut self) -> Option<ProjectControllerOutcome> {
        // Skip the queue's own busy bit and disposable refresh requests. All
        // live command/publication gates still have priority over dispatch.
        if self.tasks.is_pending()
            || self.background_read_in_flight()
            || self.session_save_pending()
            || self.project_transaction_pending()
        {
            return None;
        }
        let queued = self.authoring.effect_author.queued.take()?;
        let version = queued.request.version;
        let request_lease = queued.request.lease;
        let same_session = queued.session_generation == self.session_binding_generation
            && self.session.as_ref().is_some_and(|current| {
                std::ptr::addr_eq(current.as_ref(), queued.session.as_ref())
            });
        let outcome = if self
            .authoring.effect_author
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
            self.authoring.effect_author.receipt = Some((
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
            && let Some(lease) = self.authoring.effect_author.lease
        {
            self.request_effect_author(self.authoring.effect_author.wanted, lease);
            return self.tasks.is_pending();
        }
        false
    }
    pub(super) fn effect_author_read_requested(&self) -> bool {
        self.authoring.effect_author
            .wanted
            .is_some_and(|asset| self.active_document() == Some((asset, EditorKind::Effect)))
            && self.authoring.effect_author.snapshot.is_none()
            && self.authoring.effect_author.error.is_none()
    }
    pub fn verify_effect_write(&mut self, target: EffectVerifyTarget) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待项目操作完成后核实特效写入结果",
            );
        }
        let Some(owner) = self.effect_write_to_verify(target) else {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "特效核实目标或原命令已改变",
            );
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
    fn effect_write_to_verify(
        &self,
        target: EffectVerifyTarget,
    ) -> Option<Arc<UnknownEffectWrite>> {
        if self.current_project_id() != Some(target.project)
            || self.active_document() != Some((target.asset, EditorKind::Effect))
            || self.authoring.effect_author.lease != Some(target.lease)
        {
            return None;
        }
        self.authoring.effect_author
            .unknown
            .get(&(target.project, target.asset))
            .filter(|owner| owner.ticket.command_id == target.command)
            .cloned()
    }
    pub(super) fn finish_effect_outcome(
        &mut self,
        owner: Arc<UnknownEffectWrite>,
        result: Result<cell_project::ProjectDocumentCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        use cell_project::ProjectDocumentCommandOutcome;
        let unknown_key = (owner.version.project, owner.version.asset);
        if !self
            .authoring.effect_author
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
        self.authoring.effect_author.unknown.remove(&unknown_key);
        self.finish_effect_author_apply(owner.version, owner.lease, owner.session.clone(), result)
    }
    pub fn cached_effect_author(
        &self,
        asset: AssetId,
    ) -> Option<&cell_project::ProjectAuthorDocument> {
        self.authoring.effect_author.key.as_ref().filter(|key| {
            key.matches_asset(
                asset,
                self.current_project_id(),
                self.session_binding_generation,
            ) && Some(key.revision) == self.document_revision
        })?;
        self.authoring.effect_author.snapshot.as_ref()
    }
    pub fn effect_author_frame(&self, asset: AssetId) -> Option<EffectAuthorFrame<'_>> {
        let key = self.authoring.effect_author.key.as_ref().filter(|key| {
            key.matches_asset(
                asset,
                self.current_project_id(),
                self.session_binding_generation,
            )
        });
        let Some(key) = key else {
            // A retained receipt is independent of a new author read. This
            // projection exposes only the exact receipt for the active view.
            let project = self.current_project_id()?;
            if self.active_document() != Some((asset, EditorKind::Effect))
                || self.authoring.effect_author.wanted != Some(asset)
            {
                return None;
            }
            let owner = self.authoring.effect_author.unknown.get(&(project, asset))?;
            return Some(EffectAuthorFrame {
                project,
                asset,
                project_revision: self
                    .document_revision
                    .unwrap_or(owner.version.project_revision),
                author: None,
                writable: false,
                pending: self.has_pending_operation(),
                unknown: Some(owner.ticket.command_id),
                error: self.authoring.effect_author.error.as_deref(),
                lease: self.authoring.effect_author.lease?,
            });
        };
        Some(EffectAuthorFrame {
            project: key.project,
            asset,
            project_revision: key.revision,
            author: self.cached_effect_author(asset),
            writable: self.effect_write_access(),
            pending: self.has_pending_operation()
                || self.authoring.effect_author.queued.as_ref().is_some_and(|q| {
                    q.request.version.project == key.project && q.request.version.asset == asset
                }),
            unknown: self
                .authoring.effect_author
                .unknown
                .get(&(key.project, asset))
                .map(|owner| owner.ticket.command_id),
            error: self.authoring.effect_author.error.as_deref(),
            lease: key.lease,
        })
    }
    pub(super) fn finish_effect_author_read(
        &mut self,
        key: EffectReadKey,
        result: Result<EffectAuthorProjection, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        self.authoring.effect_author.reading = false;
        if self.authoring.effect_author.wanted != Some(key.asset)
            || self.authoring.effect_author.key.as_ref() != Some(&key)
            || self.active_document() != Some((key.asset, EditorKind::Effect))
        {
            self.authoring.effect_author.key = None;
            self.authoring.effect_author.snapshot = None;
            self.authoring.effect_author.author_hash = None;
            return outcome("特效读取来源已退休");
        }
        let live = self.effect_read_key(key.asset);
        if live.as_ref() != Ok(&key) {
            self.authoring.effect_author.key = None;
            self.authoring.effect_author.snapshot = None;
            self.authoring.effect_author.author_hash = None;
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
                self.authoring.effect_author.author_hash =
                    Some(db::BlobId::for_bytes(&projection.author.document.bytes));
                self.authoring.effect_author.snapshot = Some(projection.author);
                self.authoring.effect_author.error = None;
                outcome("特效参数已就绪")
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.authoring.effect_author.retries < 8 =>
            {
                self.authoring.effect_author.retries += 1;
                outcome("特效作者读取等待会话就绪…")
            }
            Err(error) => {
                self.authoring.effect_author.error = Some(error.to_string());
                scene_port_outcome(error)
            }
            Ok(_) => {
                self.authoring.effect_author.error = Some("特效作者读取身份不一致".into());
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "特效作者读取身份不一致",
                )
            }
        }
    }
    pub fn apply_effect_author(&mut self, request: EffectApplyRequest) -> ProjectControllerOutcome {
        if self
            .authoring.effect_author
            .unknown
            .contains_key(&(request.version.project, request.version.asset))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "特效写入结果未知，保留原会话与命令见证，不能盲重试",
            );
        }
        if self.has_pending_operation() || self.session_save_pending() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用特效参数",
            );
        }
        if !self.effect_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let version = request.version;
        let same = self.authoring.effect_author.lease == Some(request.lease)
            && self.authoring.effect_author.author_hash == Some(request.original_hash)
            && self.active_document() == Some((version.asset, EditorKind::Effect))
            && self.authoring.effect_author.snapshot.as_ref().is_some_and(|author| {
                author.project == version.project
                    && author.asset == version.asset
                    && author.project_revision == version.project_revision
                    && author.document.revision == version.author_revision
            })
            && if self.background_read_in_flight() {
                self.authoring.effect_author.key.as_ref().is_some_and(|key| {
                    key.project == version.project
                        && key.asset == version.asset
                        && key.revision == version.project_revision
                        && key.session_generation == self.session_binding_generation
                })
            } else {
                self.effect_read_key(version.asset)
                    .is_ok_and(|key| self.authoring.effect_author.key.as_ref() == Some(&key))
            };
        if !same {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效来源或作者版本已变化，请读取当前参数后重试",
            );
        }
        let session = self.session.clone().expect("validated session");
        let Some(baseline) = self.authoring.effect_author.key.as_ref().map(|key| key.baseline) else {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "特效文档编辑视图已改变",
            );
        };
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            self.authoring.effect_author.queued = Some(QueuedEffectApply {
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
        let (feedback, outcome, accepted_revision) = match result {
            EffectWriteResult::KnownFailure(error) => (
                EffectSubmissionResult::Rejected(error.to_string()),
                scene_port_outcome(error),
                None,
            ),
            EffectWriteResult::NoChange => (
                EffectSubmissionResult::NoChange,
                outcome("特效定义无变化"),
                None,
            ),
            EffectWriteResult::Attempted {
                ticket,
                result: Err(error),
            } => {
                let command = ticket.command_id;
                self.authoring.effect_author.unknown.insert(
                    (version.project, version.asset),
                    Arc::new(UnknownEffectWrite {
                        session,
                        version,
                        lease,
                        ticket,
                    }),
                );
                (
                    EffectSubmissionResult::Unknown {
                        command,
                        error: error.to_string(),
                    },
                    scene_port_outcome(error),
                    None,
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
                let revision = accepted.then_some(result.revision);
                if !accepted
                    && result.diagnostics.iter().any(|diagnostic| {
                        matches!(
                            diagnostic.code,
                            ProjectErrorCode::RecoveryRequired | ProjectErrorCode::FaultedSession
                        )
                    })
                {
                    let command = ticket.command_id;
                    self.authoring.effect_author.unknown.insert(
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
                        EffectSubmissionResult::Unknown {
                            command,
                            error: message.into(),
                        },
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                        None,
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
                    (feedback, outcome, revision)
                }
            }
        };
        self.authoring.effect_author.receipt = Some((version, lease, feedback));
        if let Some(applied_revision) = accepted_revision
            && current_session
            && !self.authoring.effect_author.key.as_ref().is_some_and(|key| {
                key.asset == version.asset
                    && key.revision == applied_revision
                    && self.authoring.effect_author.snapshot.is_some()
            })
        {
            self.invalidate_effect_author_projection();
        }
        outcome
    }
    pub(crate) fn take_effect_author_receipt(
        &mut self,
    ) -> Option<(EffectAuthorVersion, EffectViewLease, EffectSubmissionResult)> {
        self.authoring.effect_author.receipt.take()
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::super::tests::{
        controller_fixture, drain_scene_tasks, retire_controller_for_reopen,
    };
    use super::*;
    use cell_3d::asset::{AssetData, AssetDocument};
    use cell_3d::effects::ops::ParticlePreset;
    use cell_project::ProjectRevision;

    #[test]
    fn effect_verify_cannot_fall_back_to_another_asset_or_ticket() {
        let (_dir, mut controller) = controller_fixture("effect-ticket-target");
        let project = controller.current_project_id().unwrap();
        let session = controller.session.clone().unwrap();
        let mut ids = cell_id::SystemIdGenerator;
        let [a, b, c]: [AssetId; 3] = std::array::from_fn(|_| ids.generate());
        let lease = EffectViewLease {
            owner: uuid::Uuid::new_v4(),
            generation: 1,
        };
        let version = |asset| EffectAuthorVersion {
            project,
            asset,
            project_revision: ProjectRevision::INITIAL,
            author_revision: 1,
        };
        let mut unknown = |asset| {
            let command_id = ids.generate();
            Arc::new(UnknownEffectWrite {
                session: session.clone(),
                version: version(asset),
                lease,
                ticket: cell_project::ProjectDocumentCommandTicket {
                    project,
                    command_id,
                    expected_revision: ProjectRevision::INITIAL,
                    principal_binding: db::BlobId::for_bytes(b"principal"),
                    request_binding: db::BlobId::for_bytes(b"request"),
                },
            })
        };
        let owner_a = unknown(a);
        let owner_b = unknown(b);
        controller
            .authoring.effect_author
            .unknown
            .insert((project, a), owner_a.clone());
        controller
            .authoring.effect_author
            .unknown
            .insert((project, b), owner_b.clone());
        controller.authoring.effect_author.lease = Some(lease);
        let target = EffectVerifyTarget {
            project,
            asset: b,
            lease,
            command: owner_b.ticket.command_id,
        };
        controller.workbench.active_document = Some((b, EditorKind::Effect));
        assert!(Arc::ptr_eq(
            &controller.effect_write_to_verify(target).unwrap(),
            &owner_b
        ));
        assert!(
            controller
                .effect_write_to_verify(EffectVerifyTarget {
                    command: owner_a.ticket.command_id,
                    ..target
                })
                .is_none()
        );
        controller.authoring.effect_author.wanted = Some(b);
        let frame = controller
            .effect_author_frame(b)
            .expect("retained ticket, no author key");
        assert!(frame.author.is_none());
        assert_eq!(frame.unknown, Some(target.command));
        controller.workbench.active_document = Some((c, EditorKind::Effect));
        assert!(controller.effect_write_to_verify(target).is_none());
        assert_eq!(
            controller
                .verify_effect_write(EffectVerifyTarget { asset: c, ..target })
                .error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::InvalidTarget
            ))
        );
        assert!(!controller.tasks.is_pending());
        assert_eq!(controller.authoring.effect_author.unknown.len(), 2);
    }

    #[test]
    fn queued_effect_survives_leaving_tab_and_blocks_save_and_second_apply() {
        let (dir, mut controller) = controller_fixture("queued-effect-write");
        let project = controller.current_project_id().unwrap();
        let original = ParticlePreset::Fountain.build("Queued effect");
        let bytes = AssetDocument::new(AssetData::Effect(original.clone()))
            .encode()
            .unwrap();
        let imported = controller.import_effect_descriptor(
            project,
            ProjectEntryRef::Project { id: project },
            "Queued.fx".into(),
            bytes.clone(),
            BTreeMap::new(),
        );
        let receipts = drain_scene_tasks(&mut controller, imported);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let asset = controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .values()
            .find(|a| a.kind == scene_editor::effect_asset_kind())
            .unwrap()
            .id;
        let opened = controller.open_document(project, asset);
        let receipts = drain_scene_tasks(&mut controller, opened);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let lease = EffectViewLease {
            owner: uuid::Uuid::new_v4(),
            generation: 1,
        };
        controller.request_effect_author(Some(asset), lease);
        drain_scene_tasks(&mut controller, outcome("test author read"));
        let snapshot = controller.cached_effect_author(asset).unwrap();
        let version = EffectAuthorVersion {
            project,
            asset,
            project_revision: snapshot.project_revision,
            author_revision: snapshot.document.revision,
        };
        let mut definition = original;
        definition.name = "Confirmed queued edit".into();
        let request = EffectApplyRequest {
            version,
            lease,
            original_hash: db::BlobId::for_bytes(&snapshot.document.bytes),
            definition,
        };
        let session = controller.session.clone().unwrap();
        controller.authoring.effect_author.queued = Some(QueuedEffectApply {
            request: request.clone(),
            session: session.clone(),
            session_generation: controller.session_binding_generation,
            baseline: controller.authoring.effect_author.key.as_ref().unwrap().baseline,
        });
        controller.request_effect_author(None, lease);
        controller.workbench.active_document = None;
        assert!(controller.has_pending_operation());
        assert!(controller.save_project().status.contains("本次未保存"));
        assert!(
            controller
                .dispatch_document_save(session.clone(), Some(asset))
                .status
                .contains("本次未保存")
        );
        assert!(
            controller
                .apply_effect_author(request)
                .status
                .contains("项目操作尚未完成")
        );
        assert!(controller.effect_author_queued());
        let receipts = drain_scene_tasks(&mut controller, outcome("drain queued apply"));
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let (actual, actual_lease, result) = controller.take_effect_author_receipt().unwrap();
        assert_eq!((actual, actual_lease), (version, lease));
        assert!(matches!(result, EffectSubmissionResult::Applied));
        let docs = session
            .document_session()
            .unwrap()
            .current_open_document(asset)
            .unwrap();
        assert!(docs.baseline.document_revision() > version.author_revision);
        // Save only after Apply has finished. Verify the Saved body rather
        // than relying on the in-memory working copy or a success toast.
        let save = controller.save_project();
        let receipts = drain_scene_tasks(&mut controller, save);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        assert!(
            receipts.iter().any(|r| r.project_save_completed),
            "{receipts:?}"
        );
        let closed = controller.close_project();
        let receipts = drain_scene_tasks(&mut controller, closed);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        retire_controller_for_reopen(controller, session);

        let mut reopened = ProjectController::new();
        let opened = reopened.open_project(crate::command::ProjectSelection::NativePath(
            dir.path()
                .join("queued-effect-write.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        let receipts = drain_scene_tasks(&mut reopened, opened);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let opened = reopened.open_document(project, asset);
        let receipts = drain_scene_tasks(&mut reopened, opened);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        reopened.request_effect_author(Some(asset), lease);
        drain_scene_tasks(&mut reopened, outcome("read cold-reopened author"));
        let snapshot = reopened.cached_effect_author(asset).unwrap();
        let AssetData::Effect(saved) = AssetDocument::decode(&snapshot.document.bytes)
            .unwrap()
            .data
        else {
            panic!("the saved descriptor must still be an Effect");
        };
        assert_eq!(saved.name, "Confirmed queued edit");
    }

    #[test]
    fn effect_host_edits_and_undo_redo_update_projection_in_place_without_full_readback() {
        let (_dir, mut controller) = controller_fixture("effect-local-incremental");
        let project = controller.current_project_id().unwrap();
        let original = ParticlePreset::Fountain.build("Incremental effect");
        let bytes = AssetDocument::new(AssetData::Effect(original.clone()))
            .encode()
            .unwrap();
        let imported = controller.import_effect_descriptor(
            project,
            ProjectEntryRef::Project { id: project },
            "Incremental.fx".into(),
            bytes,
            BTreeMap::new(),
        );
        let receipts = drain_scene_tasks(&mut controller, imported);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let asset = controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .values()
            .find(|a| a.kind == scene_editor::effect_asset_kind())
            .unwrap()
            .id;
        let opened = controller.open_document(project, asset);
        let receipts = drain_scene_tasks(&mut controller, opened);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        let lease = EffectViewLease {
            owner: uuid::Uuid::new_v4(),
            generation: 1,
        };
        controller.request_effect_author(Some(asset), lease);
        drain_scene_tasks(&mut controller, outcome("initial effect read"));
        let before = controller.cached_effect_author(asset).unwrap().clone();

        // 1. Effect host edit updates EffectAuthorState in place without triggering readback.
        let mut edited = original;
        edited.name = "Updated locally".into();
        edited.seed += 3;
        let applied = controller.apply_effect_author(EffectApplyRequest {
            version: EffectAuthorVersion {
                project,
                asset,
                project_revision: before.project_revision,
                author_revision: before.document.revision,
            },
            lease,
            original_hash: db::BlobId::for_bytes(&before.document.bytes),
            definition: edited,
        });
        let receipts = drain_scene_tasks(&mut controller, applied);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        assert!(
            !controller.effect_author_read_requested(),
            "Effect host edit must not trigger full-document readback"
        );
        let after_edit = controller
            .cached_effect_author(asset)
            .expect("Effect projection must remain resident after edit")
            .clone();
        assert!(after_edit.project_revision > before.project_revision);
        assert!(after_edit.document.revision > before.document.revision);
        let AssetData::Effect(after_effect) = AssetDocument::decode(&after_edit.document.bytes)
            .unwrap()
            .data
        else {
            panic!("expected Effect");
        };
        assert_eq!(after_effect.name, "Updated locally");

        // 2. Undo updates EffectAuthorState in place without full-document readback.
        let undo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Undo);
        let receipts = drain_scene_tasks(&mut controller, undo);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        assert!(
            !controller.effect_author_read_requested(),
            "Effect Undo must not trigger full-document readback"
        );
        let after_undo = controller
            .cached_effect_author(asset)
            .expect("Effect projection must remain resident after Undo")
            .clone();
        let AssetData::Effect(undone_effect) = AssetDocument::decode(&after_undo.document.bytes)
            .unwrap()
            .data
        else {
            panic!("expected Effect");
        };
        assert_eq!(undone_effect.name, "Incremental effect");

        // 3. Redo updates EffectAuthorState in place without full-document readback.
        let redo = controller.handle(PROJECT_BROWSER_SOURCE_ID, ProjectExplorerAction::Redo);
        let receipts = drain_scene_tasks(&mut controller, redo);
        assert!(
            receipts.iter().all(|r| r.error_code.is_none()),
            "{receipts:?}"
        );
        assert!(
            !controller.effect_author_read_requested(),
            "Effect Redo must not trigger full-document readback"
        );
        let after_redo = controller
            .cached_effect_author(asset)
            .expect("Effect projection must remain resident after Redo")
            .clone();
        let AssetData::Effect(redone_effect) = AssetDocument::decode(&after_redo.document.bytes)
            .unwrap()
            .data
        else {
            panic!("expected Effect");
        };
        assert_eq!(redone_effect.name, "Updated locally");
    }
}
