//! Authorized Material author projection and confirmed requests on the existing session.
//! This state owns no working copy, author revision, history or persistence.
use super::*;
#[cfg(test)]
use asset_preview::material_inspector::MaterialApplyRequest;
use asset_preview::material_inspector::{
    MaterialAuthorVersion, MaterialInspectorFrame, MaterialSubmissionResult,
};
use asset_preview::{
    material_inspector::{
        MaterialDefinitionApplyRequest, MaterialDefinitionBaseline,
        MaterialDefinitionInspectorFrame, MaterialTextureOption,
    },
    material_overlay::MaterialPreviewLease,
};
use cell_id::IdGeneratorExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MaterialReadKey {
    project: ProjectId,
    asset: AssetId,
    revision: cell_project::ProjectRevision,
    session_generation: u64,
    cursor: Option<cell_project::ProjectEditCursor>,
}
#[derive(Default)]
pub(super) struct MaterialAuthorState {
    key: Option<MaterialReadKey>,
    wanted: Option<AssetId>,
    binding_generation: u64,
    snapshot: Option<cell_project::ProjectAuthorDocument>,
    error: Option<String>,
    pub(super) reading: bool,
    retries: u8,
    retry_at: Option<Instant>,
    receipt: Option<(MaterialAuthorVersion, MaterialSubmissionResult)>,
    queued: Option<MaterialWriteRequest>,
    baseline: Option<MaterialDefinitionBaseline>,
    fingerprint: Option<db::BlobId>,
    lease: Option<MaterialPreviewLease>,
    textures: Vec<MaterialTextureOption>,
    options_generation: u64,
    definition_receipt: Option<(MaterialDefinitionBaseline, MaterialSubmissionResult)>,
    unknown: Option<Arc<UnknownMaterialWrite>>,
    presentation_write_access: bool,
}
#[derive(Clone)]
pub(super) enum MaterialWriteRequest {
    #[cfg(test)]
    Base(MaterialApplyRequest),
    Definition(Box<MaterialDefinitionApplyRequest>),
}
impl MaterialWriteRequest {
    fn definition(&self) -> Option<&MaterialDefinitionApplyRequest> {
        match self {
            #[cfg(test)]
            Self::Base(_) => None,
            Self::Definition(request) => Some(request),
        }
    }
    fn version(&self) -> MaterialAuthorVersion {
        match self {
            #[cfg(test)]
            Self::Base(request) => request.version,
            Self::Definition(request) => request.baseline.version,
        }
    }
}
pub(super) struct MaterialProjection {
    author: cell_project::ProjectAuthorDocument,
    textures: Vec<MaterialTextureOption>,
}
pub(super) enum MaterialWriteResult {
    KnownFailure(ProjectSessionPortError),
    NoChange,
    #[cfg(feature = "memory-authoring-test")]
    SessionAttempted {
        command: cell_project::ProjectCommandId,
        result: Result<cell_project::ProjectSessionEditResult, ProjectSessionPortError>,
    },
    Attempted {
        ticket: Option<cell_project::ProjectPreparedOutcomeTicket>,
        command: cell_project::ProjectCommandId,
        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },
}
pub(super) struct UnknownMaterialWrite {
    session: ProjectSessionHandle,
    request: MaterialWriteRequest,
    ticket: Option<cell_project::ProjectPreparedOutcomeTicket>,
    command: cell_project::ProjectCommandId,
    session_edit: bool,
    recovered: std::sync::atomic::AtomicBool,
}
impl ProjectController {
    pub fn has_unknown_material_write(&self) -> bool {
        self.material_author.unknown.is_some()
    }
    pub fn can_recover_material_write(&self) -> bool {
        self.material_author
            .unknown
            .as_ref()
            .is_some_and(|owner| !owner.session_edit && !owner.recovered.load(Ordering::Acquire))
    }
    pub fn verify_material_write(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待项目操作结束后核实材质结果",
            );
        }
        let Some(owner) = self.material_author.unknown.clone() else {
            return outcome("没有未知材质写入结果");
        };
        let Some(ticket) = owner.ticket.clone() else {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                format!(
                    "原provider没有opaque ticket，保留命令{}，不重放",
                    owner.command
                ),
            );
        };
        self.dispatch_task(
            move || async move {
                let result = owner.session.prepared_command_outcome(&ticket).await;
                ProjectTaskEvent::MaterialOutcomeVerified {
                    owner,
                    result,
                    history_reset: false,
                }
            },
            "正在原会话核实材质结果…".into(),
        )
    }
    pub fn recover_material_write_and_reset_history(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待项目操作结束后恢复材质发布",
            );
        }
        let Some(owner) = self.material_author.unknown.clone() else {
            return outcome("没有未知材质写入结果");
        };
        if owner.session_edit {
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                "材质会话确认结果未知，保留原会话；不能使用持久发布恢复或重置历史",
            );
        }
        if owner.recovered.load(Ordering::Acquire) {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "原writer恢复已完成，请继续核实，不重复恢复",
            );
        }
        let version = owner.request.version();
        if self.current_project_id() != Some(version.project)
            || owner.session.manifest().project_id != version.project
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "不能跨项目恢复材质发布",
            );
        }
        match owner.session.has_unsaved_author_changes() {
            Ok(false) => {}
            Ok(true) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "原项目有未保存作者修改，保留owner，不重置历史",
                );
            }
            Err(error) => return scene_port_outcome(error),
        }
        self.dispatch_task(
            move || async move {
                let recovered = owner
                    .session
                    .recover_failed_publication_and_reset_history(version.project_revision)
                    .await;
                let history_reset = recovered.is_ok();
                let result = match recovered {
                    Err(error) => Err(error),
                    Ok(()) => match owner.ticket.as_ref() {
                        Some(ticket) => owner.session.prepared_command_outcome(ticket).await,
                        None => Err(ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Unsupported,
                            "material result",
                            "writer恢复完成，仍缺ticket核实结果",
                        )),
                    },
                };
                ProjectTaskEvent::MaterialOutcomeVerified {
                    owner,
                    result,
                    history_reset,
                }
            },
            "正在原writer恢复材质发布（重置已保存Undo/Redo，不重放）…".into(),
        )
    }
    pub(super) fn finish_material_outcome(
        &mut self,
        owner: Arc<UnknownMaterialWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
        history_reset: bool,
    ) -> ProjectControllerOutcome {
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), owner.session.as_ref()));
        if history_reset {
            owner.recovered.store(true, Ordering::Release);
        }
        let mut outcome = self.finish_material_outcome_inner(&owner, result);
        if history_reset {
            if current {
                self.invalidate_material_author_projection();
                self.invalidate_scene_snapshot();
                self.invalidate_ui_snapshot();
                self.clear_material_preview();
                self.clear_model_preview();
                self.refresh();
                outcome.model_changed = true;
            }
            outcome.status = format!(
                "原材质writer恢复已完成、已保存Undo/Redo已重置；{}",
                outcome.status
            );
        }
        outcome
    }
    fn finish_material_outcome_inner(
        &mut self,
        owner: &Arc<UnknownMaterialWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if !self
            .material_author
            .unknown
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, owner))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "原材质owner已退休，未释放其它命令",
            );
        }
        let (feedback, applied) = match result {
            Err(error) => return scene_port_outcome(error),
            Ok(cell_project::ProjectPreparedCommandOutcome::Unknown { reason }) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    format!(
                        "原材质命令{}仍未知：{reason:?}，保留ticket，不重放",
                        owner.command
                    ),
                );
            }
            Ok(cell_project::ProjectPreparedCommandOutcome::Applied { .. }) => {
                (MaterialSubmissionResult::Applied, true)
            }
            Ok(cell_project::ProjectPreparedCommandOutcome::NotApplied { code, .. }) => (
                MaterialSubmissionResult::Rejected(format!(
                    "Core确定未应用：{code:?}，不猜NoChange差别"
                )),
                false,
            ),
        };
        self.material_feedback(&owner.request, feedback);
        self.material_author.unknown = None;
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), owner.session.as_ref()));
        if current {
            if applied {
                self.invalidate_material_author_projection();
            }
            self.refresh();
        }
        ProjectControllerOutcome {
            status: if applied {
                "已核实原材质命令Applied，刷新真实Project状态，未伪造Diff或重放"
            } else {
                "已核实原材质命令确定未应用，保留作者状态，未重放"
            }
            .into(),
            model_changed: current,
            ..Default::default()
        }
    }
    pub fn bind_material_definition_lease(&mut self, lease: MaterialPreviewLease) {
        self.material_author.lease = Some(lease);
        if let Some(baseline) = &mut self.material_author.baseline {
            baseline.lease = lease;
        } else if let (Some(author), Some(key), Some(hash)) = (
            &self.material_author.snapshot,
            &self.material_author.key,
            self.material_author.fingerprint,
        ) {
            self.material_author.baseline = Some(MaterialDefinitionBaseline {
                version: MaterialAuthorVersion {
                    project: author.project,
                    asset: author.asset,
                    project_revision: author.project_revision,
                    author_revision: author.document.revision,
                },
                author_cursor: key.cursor,
                saved_revision: author.saved_revision,
                dirty: author.document.dirty,
                author_fingerprint: hash,
                lease,
            });
        }
    }
    pub fn material_definition_baseline(
        &self,
        asset: AssetId,
    ) -> Option<&MaterialDefinitionBaseline> {
        self.cached_material_author(asset)?;
        self.material_author.baseline.as_ref().filter(|baseline| {
            baseline.version.asset == asset
                && baseline.lease.session_generation == self.session_binding_generation
        })
    }
    pub(super) fn material_definition_options_generation(&self, asset: AssetId) -> Option<u64> {
        self.cached_material_author(asset)?;
        Some(self.material_author.options_generation)
    }
    pub fn material_definition_frame(
        &self,
        asset: AssetId,
    ) -> Option<MaterialDefinitionInspectorFrame<'_>> {
        Some(MaterialDefinitionInspectorFrame {
            base: self.material_author_frame(asset)?,
            baseline: self.material_definition_baseline(asset),
            source: None,
            textures: &self.material_author.textures,
            options_generation: self.material_author.options_generation,
        })
    }
    pub fn take_material_definition_receipt(
        &mut self,
    ) -> Option<(MaterialDefinitionBaseline, MaterialSubmissionResult)> {
        self.material_author.definition_receipt.take()
    }
    pub fn apply_material_definition(
        &mut self,
        request: MaterialDefinitionApplyRequest,
    ) -> ProjectControllerOutcome {
        self.apply_material_request(MaterialWriteRequest::Definition(Box::new(request)))
    }
    fn material_read_key(
        &self,
        asset: AssetId,
    ) -> Result<MaterialReadKey, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "Material author",
                "未打开项目",
            )
        })?;
        let snapshot = session.current_explorer_snapshot()?;
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        session.authorize_asset_views(snapshot.project_id, &[asset], revision)?;
        if self
            .material_author
            .key
            .as_ref()
            .is_some_and(|key| key.asset == asset && key.revision == revision)
        {
            let textures: Vec<_> = self
                .material_author
                .textures
                .iter()
                .map(|option| option.reference.asset)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            if !textures.is_empty() {
                session.authorize_asset_views(snapshot.project_id, &textures, revision)?;
            }
        }
        Ok(MaterialReadKey {
            project: snapshot.project_id,
            asset,
            revision,
            session_generation: self.session_binding_generation,
            cursor: session.author_cursor()?,
        })
    }
    /// Only an active Material author view requests this bounded projection.
    pub(crate) fn request_material_author(&mut self, asset: Option<AssetId>) {
        let changed = self.material_author.wanted != asset
            || self.material_author.binding_generation != self.session_binding_generation;
        self.material_author.wanted = asset;
        self.material_author.binding_generation = self.session_binding_generation;
        if changed {
            self.invalidate_material_author_projection();
        }
        let Some(asset) = asset else {
            if !self.material_author.reading {
                self.material_author.key = None;
                self.material_author.snapshot = None;
                self.material_author.baseline = None;
                self.material_author.fingerprint = None;
                self.material_author.textures.clear();
                self.material_author.error = None;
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
        if (self.background_read_in_flight() || self.has_pending_operation())
            && self.material_author.snapshot.is_some()
            && self.material_author.key.as_ref().is_some_and(|key| {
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
                self.material_author.presentation_write_access = mode == ProjectAccessMode::Writable
            }
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.material_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) => {}
            _ => self.material_author.presentation_write_access = false,
        }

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
        let key = match self.material_read_key(asset) {
            Ok(key) => key,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => return,
            Err(error) => {
                self.material_author.snapshot = None;
                self.material_author.error = Some(error.to_string());
                return;
            }
        };
        if self.material_author.key.as_ref() != Some(&key) {
            self.material_author.key = Some(key.clone());
            self.material_author.snapshot = None;
            self.material_author.baseline = None;
            self.material_author.fingerprint = None;
            self.material_author.textures.clear();
            self.material_author.error = None;
            self.material_author.retries = 0;
            self.material_author.retry_at = None;
        }
        if self
            .material_author
            .retry_at
            .is_some_and(|at| Instant::now() < at)
        {
            return;
        }
        if self.material_author.snapshot.is_some() || self.material_author.error.is_some() {
            return;
        }
        // Dispose preview reads first; never race a second session reader on Web.
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            return;
        }
        let session = self.session.clone().expect("validated session");
        self.material_author.reading = true;
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let context = OperationContext::default();
                    let author = crate::run_input::read_with_backoff(&context, || {
                        session.read_author_document(
                            cell_project::ProjectAuthorDocumentRequest {
                                project: key.project,
                                asset: key.asset,
                                expected_project_revision: key.revision,
                                max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
                            },
                            context.clone(),
                        )
                    })
                    .await?;
                    let textures = material_texture_options(&session, &key, &context).await?;
                    Ok(MaterialProjection { author, textures })
                }
                .await;
                ProjectTaskEvent::MaterialAuthorRead { key, result }
            },
            "正在读取材质作者参数…".into(),
        );
        if result.error_code.is_some() {
            self.material_author.reading = false;
            self.material_author.error = Some(result.status);
        }
    }
    fn material_write_access(&self) -> bool {
        if let Some(documents) = self
            .session
            .as_ref()
            .and_then(|source| source.document_session())
        {
            return self
                .material_author
                .wanted
                .and_then(|asset| documents.current_open_document(asset).ok())
                .is_some_and(|doc| documents.authorize_document_edit(doc.baseline).is_ok());
        }
        if (self.background_read_in_flight()
            || self.tasks.is_pending()
            || self.external_command_pending)
            && self.material_author.key.as_ref().is_some_and(|key| {
                key.session_generation == self.session_binding_generation
                    && Some(key.project) == self.current_project_id()
            })
        {
            // Display-only cached mode while our reader owns the resource gate.
            // Confirmed requests wait for that receipt and then check live access.
            return self.material_author.presentation_write_access;
        }
        match self.session.as_ref().map(|session| session.access_mode()) {
            Some(Ok(mode)) => mode == ProjectAccessMode::Writable,
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.material_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) =>
            {
                self.material_author.presentation_write_access
            }
            _ => false,
        }
    }
    pub(super) fn retry_material_author_read(&mut self, asset: AssetId) {
        if self.material_author.wanted == Some(asset) {
            self.material_author.error = None;
            self.material_author.retries = 0;
            self.material_author.retry_at = None;
        }
    }
    pub(super) fn invalidate_material_author_projection(&mut self) {
        self.material_author.key = None;
        self.material_author.snapshot = None;
        self.material_author.error = None;
        self.material_author.retry_at = None;
        self.material_author.retries = 0;
        self.material_author.baseline = None;
        self.material_author.fingerprint = None;
        self.material_author.textures.clear();
    }
    pub(super) fn material_author_queued(&self) -> bool {
        self.material_author.queued.is_some()
    }
    pub(super) fn start_queued_material_author(&mut self) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return None;
        }
        let request = self.material_author.queued.take()?;
        let saved = request.clone();
        let outcome = self.apply_material_request(request);
        if outcome.error_code.is_some() {
            self.material_feedback(
                &saved,
                MaterialSubmissionResult::Rejected(outcome.status.clone()),
            );
        }
        Some(outcome)
    }
    pub(super) fn start_material_author_read_if_requested(&mut self) -> bool {
        if !self.tasks.is_pending() && self.material_author_read_requested() {
            self.request_material_author(self.material_author.wanted);
            return self.tasks.is_pending();
        }
        false
    }
    pub(super) fn material_author_read_requested(&self) -> bool {
        self.material_author.wanted.is_some()
            && self
                .material_author
                .wanted
                .is_some_and(|asset| self.active_document() == Some((asset, EditorKind::Material)))
            && self.material_author.snapshot.is_none()
            && self.material_author.error.is_none()
    }
    pub(crate) fn material_author_read_error(&self, asset: AssetId) -> Option<&str> {
        (self.material_author.wanted == Some(asset)
            && self.material_author.binding_generation == self.session_binding_generation)
            .then_some(self.material_author.error.as_deref())
            .flatten()
    }
    pub(crate) fn cached_material_author(
        &self,
        asset: AssetId,
    ) -> Option<&cell_project::ProjectAuthorDocument> {
        self.material_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
                && Some(key.revision) == self.document_revision
        })?;
        self.material_author.snapshot.as_ref()
    }
    pub(crate) fn material_author_frame(
        &self,
        asset: AssetId,
    ) -> Option<MaterialInspectorFrame<'_>> {
        let key = self.material_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
        })?;
        Some(MaterialInspectorFrame {
            project: key.project,
            asset,
            project_revision: key.revision,
            author: self.material_author.snapshot.as_ref(),
            writable: self.material_write_access(),
            pending: self.has_pending_operation() || self.material_author.unknown.is_some(),
            error: self.material_author.error.as_deref(),
        })
    }
    pub(super) fn finish_material_author_read(
        &mut self,
        key: MaterialReadKey,
        result: Result<MaterialProjection, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        self.material_author.reading = false;
        if self.material_author.wanted != Some(key.asset)
            || self.material_author.key.as_ref() != Some(&key)
            || self.active_document() != Some((key.asset, EditorKind::Material))
            || self.material_read_key(key.asset).as_ref() != Ok(&key)
        {
            self.material_author.key = None;
            self.material_author.snapshot = None;
            return outcome("材质读取来源已退休");
        }
        match result {
            Ok(projection)
                if projection.author.project == key.project
                    && projection.author.asset == key.asset
                    && projection.author.project_revision == key.revision =>
            {
                let author = projection.author;
                // The callback has just verified the live read key and complete author identity.
                // Adopt that authoritative cursor for view projections, without relaxing PR checks.
                self.document_revision = Some(key.revision);
                let version = MaterialAuthorVersion {
                    project: author.project,
                    asset: author.asset,
                    project_revision: author.project_revision,
                    author_revision: author.document.revision,
                };
                let hash = db::BlobId::for_bytes(&author.document.bytes);
                self.material_author.fingerprint = Some(hash);
                self.material_author.baseline =
                    self.material_author
                        .lease
                        .map(|lease| MaterialDefinitionBaseline {
                            version,
                            lease,
                            author_cursor: key.cursor,
                            saved_revision: author.saved_revision,
                            dirty: author.document.dirty,
                            author_fingerprint: hash,
                        });
                self.material_author.textures = projection.textures;
                self.material_author.options_generation = self
                    .material_author
                    .options_generation
                    .checked_add(1)
                    .expect("material options generation exhausted");
                self.material_author.snapshot = Some(author);
                self.material_author.error = None;
                outcome("材质作者参数已就绪")
            }
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                // A transient read lock is not a terminal author error. Keep the
                // immutable baseline and retry at a bounded rate while wanted.
                self.material_author.retries = self.material_author.retries.saturating_add(1);
                self.material_author.retry_at = Some(Instant::now() + Duration::from_millis(128));
                outcome("材质作者读取等待会话就绪…")
            }
            Err(error) => {
                self.material_author.error = Some(error.to_string());
                scene_port_outcome(error)
            }
            Ok(_) => {
                self.material_author.error = Some("材质作者读取身份不一致".into());
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "材质作者读取身份不一致",
                )
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn apply_material_author(
        &mut self,
        request: MaterialApplyRequest,
    ) -> ProjectControllerOutcome {
        self.apply_material_request(MaterialWriteRequest::Base(request))
    }
    fn apply_material_request(
        &mut self,
        request: MaterialWriteRequest,
    ) -> ProjectControllerOutcome {
        if self.material_author.unknown.is_some() {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "材质写入结果未知，保留原会话与ticket，不能盲重试",
            );
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用材质参数",
            );
        }
        if !self.material_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let version = request.version();
        if let Some(full) = request.definition()
            && (self.material_definition_baseline(version.asset) != Some(&full.baseline)
                || full.options_generation != self.material_author.options_generation)
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "完整材质作者/lease/options基线已改变",
            );
        }
        let same = self.active_document() == Some((version.asset, EditorKind::Material))
            && self
                .material_author
                .snapshot
                .as_ref()
                .is_some_and(|author| {
                    author.project == version.project
                        && author.asset == version.asset
                        && author.project_revision == version.project_revision
                        && author.document.revision == version.author_revision
                })
            && if self.background_read_in_flight() {
                self.material_author.key.as_ref().is_some_and(|key| {
                    key.project == version.project
                        && key.asset == version.asset
                        && key.revision == version.project_revision
                        && key.session_generation == self.session_binding_generation
                })
            } else {
                self.material_read_key(version.asset)
                    .is_ok_and(|key| self.material_author.key.as_ref() == Some(&key))
            };
        if !same {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "材质来源或作者版本已变化，请读取当前参数后重试",
            );
        }
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            self.material_author.queued = Some(request);
            return outcome("正在结束预览读取，然后应用已确认的材质参数…");
        }
        let session = self.session.clone().expect("validated session");
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            let Some(cursor) = self.material_author.key.as_ref().and_then(|key| key.cursor) else {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "材质作者投影缺少确认时的会话游标，请重新读取",
                );
            };
            let author = self
                .material_author
                .snapshot
                .clone()
                .expect("validated author");
            return self.dispatch_task(
                move || async move {
                    let command = cell_id::SystemIdGenerator.generate();
                    let prepared = wait_material_preparation(|| {
                        prepare_material_session_request(
                            session.as_ref(),
                            &request,
                            &author,
                            cursor,
                            command,
                        )
                    })
                    .await;
                    let result = match prepared {
                        Err(error) => MaterialWriteResult::KnownFailure(error),
                        Ok(None) => MaterialWriteResult::NoChange,
                        Ok(Some(plan)) => MaterialWriteResult::SessionAttempted {
                            command,
                            result: session.apply_prepared_session_edit(plan).await,
                        },
                    };
                    ProjectTaskEvent::MaterialAuthorApplied {
                        request: Box::new(request),
                        session,
                        result,
                    }
                },
                "正在确认材质会话修改…".into(),
            );
        }
        self.dispatch_task(
            move || async move {
                let prepared = wait_material_preparation(|| async {
                    match &request {
                        #[cfg(test)]
                        MaterialWriteRequest::Base(base) => {
                            base.prepare(
                                session.as_ref(),
                                cell_id::SystemIdGenerator.generate(),
                                "编辑材质PBR参数".into(),
                                OperationContext::default(),
                            )
                            .await
                        }
                        MaterialWriteRequest::Definition(full) => {
                            async {
                                let plan = full
                                    .prepare(
                                        session.as_ref(),
                                        cell_id::SystemIdGenerator.generate(),
                                        "编辑完整材质定义".into(),
                                        OperationContext::default(),
                                    )
                                    .await?;
                                let version = full.baseline.version;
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
                                    || author.saved_revision != full.baseline.saved_revision
                                    || author.document.dirty != full.baseline.dirty
                                    || db::BlobId::for_bytes(&author.document.bytes)
                                        != full.baseline.author_fingerprint
                                    || session.author_cursor()? != full.baseline.author_cursor
                                {
                                    return Err(ProjectSessionPortError::new(
                                        ProjectSessionErrorCode::RevisionConflict,
                                        "material full preparation",
                                        "确认期间完整作者基线已改变",
                                    ));
                                }
                                Ok(plan)
                            }
                            .await
                        }
                    }
                })
                .await;
                let result = match prepared {
                    Err(error) => MaterialWriteResult::KnownFailure(error),
                    Ok(None) => MaterialWriteResult::NoChange,
                    Ok(Some(plan)) => {
                        let command = plan.preview().command_id;
                        let ticket = plan.outcome_ticket().ok();
                        MaterialWriteResult::Attempted {
                            command,
                            ticket,
                            result: session.apply_prepared(plan).await,
                        }
                    }
                };
                ProjectTaskEvent::MaterialAuthorApplied {
                    request: Box::new(request),
                    session,
                    result,
                }
            },
            "正在确认材质修改…".into(),
        )
    }
    fn material_feedback(
        &mut self,
        request: &MaterialWriteRequest,
        result: MaterialSubmissionResult,
    ) {
        match request {
            #[cfg(test)]
            MaterialWriteRequest::Base(base) => {
                self.material_author.receipt = Some((base.version, result))
            }
            MaterialWriteRequest::Definition(full) => {
                self.material_author.definition_receipt = Some((full.baseline.clone(), result))
            }
        }
    }
    pub(super) fn finish_material_author_apply(
        &mut self,
        request: MaterialWriteRequest,
        session: ProjectSessionHandle,
        result: MaterialWriteResult,
    ) -> ProjectControllerOutcome {
        let current_session = self
            .session
            .as_ref()
            .is_some_and(|current| std::ptr::addr_eq(current.as_ref(), session.as_ref()));
        let mut applied = false;
        let (feedback, outcome) = match result {
            #[cfg(feature = "memory-authoring-test")]
            MaterialWriteResult::SessionAttempted { command, result } => match result {
                Err(error) => {
                    self.material_author.unknown = Some(Arc::new(UnknownMaterialWrite {
                        session,
                        request: request.clone(),
                        command,
                        ticket: None,
                        session_edit: true,
                        recovered: std::sync::atomic::AtomicBool::new(false),
                    }));
                    (
                        MaterialSubmissionResult::Unknown(error.to_string()),
                        scene_port_outcome(error),
                    )
                }
                Ok(result) => {
                    if result.status != cell_project::ProjectSessionEditStatus::AcceptedInSession
                        && result.diagnostics.iter().any(|diagnostic| {
                            matches!(
                                diagnostic.code,
                                ProjectErrorCode::RecoveryRequired
                                    | ProjectErrorCode::FaultedSession
                            )
                        })
                    {
                        self.material_author.unknown = Some(Arc::new(UnknownMaterialWrite {
                            session,
                            request: request.clone(),
                            command,
                            ticket: None,
                            session_edit: true,
                            recovered: std::sync::atomic::AtomicBool::new(false),
                        }));
                        let message =
                            "材质会话确认需要恢复核实，保留原命令与会话，不盲目重试".to_owned();
                        self.material_feedback(
                            &request,
                            MaterialSubmissionResult::Unknown(message.clone()),
                        );
                        return scene_controller_error(
                            ProjectSessionErrorCode::RecoveryRequired,
                            message,
                        );
                    }
                    applied =
                        result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession;
                    let outcome = self.apply_session_history(
                        (request.version().project, session),
                        "确认材质修改".into(),
                        Ok(result),
                        None,
                        None,
                        Default::default(),
                    );
                    let feedback = if applied {
                        MaterialSubmissionResult::Applied
                    } else {
                        MaterialSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome)
                }
            },
            MaterialWriteResult::KnownFailure(error) => (
                MaterialSubmissionResult::Rejected(error.to_string()),
                scene_port_outcome(error),
            ),
            MaterialWriteResult::NoChange => (
                MaterialSubmissionResult::NoChange,
                outcome("材质定义未改变"),
            ),
            MaterialWriteResult::Attempted {
                command,
                ticket,
                result: Err(error),
            } => {
                self.material_author.unknown = Some(Arc::new(UnknownMaterialWrite {
                    session,
                    request: request.clone(),
                    command,
                    ticket,
                    session_edit: false,
                    recovered: std::sync::atomic::AtomicBool::new(false),
                }));
                (
                    MaterialSubmissionResult::Unknown(error.to_string()),
                    scene_port_outcome(error),
                )
            }
            MaterialWriteResult::Attempted {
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
                    self.material_author.unknown = Some(Arc::new(UnknownMaterialWrite {
                        session,
                        request: request.clone(),
                        command,
                        ticket,
                        session_edit: false,
                        recovered: std::sync::atomic::AtomicBool::new(false),
                    }));
                    let message = "材质写入需原会话核实，不能按非Applied认定未应用".to_owned();
                    (
                        MaterialSubmissionResult::Unknown(message.clone()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                    )
                } else {
                    applied = result.status == ProjectCommandStatus::Applied;
                    let outcome = if self.session.as_ref().is_some_and(|current| {
                        std::ptr::addr_eq(current.as_ref(), session.as_ref())
                    }) {
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label: "确认材质修改".into(),
                            effects: Default::default(),
                        })
                    } else {
                        outcome(if applied {
                            "原项目材质已确认，迟到回执已消费"
                        } else {
                            "原项目材质修改未应用"
                        })
                    };
                    (
                        if applied {
                            MaterialSubmissionResult::Applied
                        } else {
                            MaterialSubmissionResult::Rejected(outcome.status.clone())
                        },
                        outcome,
                    )
                }
            }
        };
        self.material_feedback(&request, feedback);
        if applied && current_session {
            self.invalidate_material_author_projection();
        }
        outcome
    }
    pub(crate) fn take_material_author_receipt(
        &mut self,
    ) -> Option<(MaterialAuthorVersion, MaterialSubmissionResult)> {
        self.material_author.receipt.take()
    }
}

/// Only a known preparation Busy may wait. No apply is attempted inside this loop;
/// every attempt uses the same frozen request and full baseline checks.
#[cfg(feature = "memory-authoring-test")]
async fn prepare_material_session_request(
    session: &dyn ProjectSessionPort,
    request: &MaterialWriteRequest,
    expected: &cell_project::ProjectAuthorDocument,
    cursor: cell_project::ProjectEditCursor,
    command: cell_project::ProjectCommandId,
) -> Result<Option<cell_project::ProjectPreparedSessionEdit>, ProjectSessionPortError> {
    let version = request.version();
    let invalid = || {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            "prepare material session edit",
            "材质确认时的项目、作者正文或会话游标已变化",
        )
    };
    let expected_hash = db::BlobId::for_bytes(&expected.document.bytes);
    if expected.project != version.project
        || expected.asset != version.asset
        || expected.project_revision != version.project_revision
        || expected.document.revision != version.author_revision
        || expected.document.domain != "cell.resource3d"
    {
        return Err(invalid());
    }
    if let Some(full) = request.definition()
        && (full.baseline.author_cursor != Some(cursor)
            || full.baseline.saved_revision != expected.saved_revision
            || full.baseline.dirty != expected.document.dirty
            || full.baseline.author_fingerprint != expected_hash)
    {
        return Err(invalid());
    }
    let check = || async {
        if session.author_cursor()? != Some(cursor) {
            return Err(invalid());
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
        if author.project != expected.project
            || author.asset != expected.asset
            || author.project_revision != expected.project_revision
            || author.document.revision != expected.document.revision
            || author.document.domain != expected.document.domain
            || author.saved_revision != expected.saved_revision
            || author.document.dirty != expected.document.dirty
            || db::BlobId::for_bytes(&author.document.bytes) != expected_hash
            || session.author_cursor()? != Some(cursor)
        {
            return Err(invalid());
        }
        Ok(())
    };
    check().await?;
    let semantic_id = cell_semantics::SemanticRequestId::from_raw(command.into_raw());
    let semantic = match request {
        #[cfg(test)]
        MaterialWriteRequest::Base(base) => base.semantic_request(semantic_id)?,
        MaterialWriteRequest::Definition(full) => full.semantic_request(semantic_id)?,
    };
    let result = session
        .prepare_session_edit(
            command,
            ProjectCommand::ApplySemanticAction {
                asset: version.asset,
                request: semantic,
            },
            "编辑材质".into(),
            version.project_revision,
            cursor,
        )
        .await;
    check().await?;
    match result {
        Err(error)
            if error.code() == ProjectSessionErrorCode::InvalidRequest
                && error.provider_message()
                    == scene_editor::ThreeDResourceAdapter::MATERIAL_NO_CHANGE_MESSAGE =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}

async fn wait_material_preparation<T, F, Fut>(mut prepare: F) -> Result<T, ProjectSessionPortError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, ProjectSessionPortError>>,
{
    for attempt in 0..8 {
        let result = prepare().await;
        if !result
            .as_ref()
            .is_err_and(|error| error.code() == ProjectSessionErrorCode::Busy)
            || attempt == 7
        {
            return result;
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::sleep(Duration::from_millis(10));
        #[cfg(target_arch = "wasm32")]
        {
            let promise = js_sys::Promise::new(&mut |resolve, reject| {
                if let Some(window) = web_sys::window() {
                    if let Err(error) =
                        window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 10)
                    {
                        let _ = reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &error);
                    }
                } else {
                    let _ =
                        reject.call1(&wasm_bindgen::JsValue::UNDEFINED, &"missing window".into());
                }
            });
            wasm_bindgen_futures::JsFuture::from(promise)
                .await
                .map_err(|_| {
                    ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Cancelled,
                        "material prepare wait",
                        "等待环境不可用",
                    )
                })?;
        }
    }
    unreachable!("bounded preparation loop returns")
}

async fn material_texture_options(
    session: &ProjectSessionHandle,
    key: &MaterialReadKey,
    context: &OperationContext,
) -> Result<Vec<MaterialTextureOption>, ProjectSessionPortError> {
    let overflow = || {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::BudgetExceeded,
            "material texture options",
            "授权纹理候选超过256资产",
        )
    };
    let conflict = || {
        ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            "material texture options",
            "纹理候选基线已变化",
        )
    };
    let metadata = if let Some(documents) = session.document_session() {
        let mut after = None;
        let mut result = Vec::new();
        loop {
            let page = crate::run_input::read_with_backoff(context, || {
                documents.list_project_documents(
                    cell_project::ProjectDocumentSource::Author,
                    after,
                    128,
                )
            })
            .await?;
            if page.revision != key.revision {
                return Err(conflict());
            }
            result.extend(
                page.assets
                    .into_iter()
                    .filter(|asset| asset.kind == AssetKind::Texture)
                    .map(|asset| cell_project::AuthorizedAssetEntry {
                        asset: asset.id,
                        kind: asset.kind,
                        display_name: asset.display_name,
                        relative_path: asset.path,
                        saved_revision: asset.current_revision,
                    }),
            );
            if result.len() > 256 {
                return Err(overflow());
            }
            after = page.next_after;
            if after.is_none() {
                break;
            }
        }
        result
    } else {
        let mut query = cell_project::ProjectAssetQuery::new(key.project);
        query.expected_revision = Some(key.revision);
        query.kinds = vec![AssetKind::Texture];
        query.limit = 257;
        let page =
            crate::run_input::read_with_backoff(context, || session.query_assets(query.clone()))
                .await?;
        if page.project != key.project || page.project_revision != key.revision {
            return Err(conflict());
        }
        if page.assets.len() > 256 || page.next_cursor.is_some() {
            return Err(overflow());
        }
        page.assets
    };
    let mut textures = Vec::new();
    for metadata in metadata {
        if metadata.kind != AssetKind::Texture {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "material texture options",
                "候选不是纹理资源",
            ));
        }
        let label: String = metadata.display_name.chars().take(112).collect();
        textures.push(MaterialTextureOption {
            reference: cell_3d::asset::AssetRef {
                asset: metadata.asset,
                revision: None,
            },
            label: format!("{label} · 当前"),
        });
        if let Some(revision) = metadata.saved_revision {
            textures.push(MaterialTextureOption {
                reference: cell_3d::asset::AssetRef {
                    asset: metadata.asset,
                    revision: Some(revision),
                },
                label: format!("{label} · 固定保存版"),
            });
        }
    }
    let cursor =
        crate::run_input::read_with_backoff(context, || async { session.author_cursor() }).await?;
    if cursor != key.cursor {
        return Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::RevisionConflict,
            "material texture options",
            "读取候选期间作者版本已改变",
        ));
    }
    Ok(textures)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod full_writer_recovery_tests {
    use super::super::tests::{
        drain_scene_tasks,
        material_full_author_tests::{published_fixture as fixture, request},
    };
    use super::*;

    async fn uncertain(controller: &mut ProjectController, asset: AssetId, apply: bool) {
        let session = controller.session.clone().unwrap();
        let request = request(controller, asset, 0.21);
        let plan = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "actual prepared definition".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let ticket = plan.outcome_ticket().unwrap();
        let command = ticket.command_id();
        if apply {
            assert_eq!(
                session.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        controller.finish_material_author_apply(
            MaterialWriteRequest::Definition(Box::new(request)),
            session,
            MaterialWriteResult::Attempted {
                command,
                ticket: Some(ticket),
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "lost notification",
                    "retain original owner",
                )),
            },
        );
    }
    #[test]
    fn material_full_writer_known_prepare_busy_is_bounded_and_only_confirmed_once() {
        pollster::block_on(async {
            let (_dir, controller, asset) = fixture("MaterialPrepareBusy");
            let session = controller.session.clone().unwrap();
            let request = request(&controller, asset, 0.19);
            let history = session.history_state().unwrap();
            let attempts = std::sync::atomic::AtomicUsize::new(0);
            let prepared = wait_material_preparation(|| async {
                if attempts.fetch_add(1, Ordering::SeqCst) < 3 {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "controlled prepare read gate",
                        "another operation owns resource session",
                    ));
                }
                request
                    .prepare(
                        session.as_ref(),
                        cell_id::SystemIdGenerator.generate(),
                        "actual Core after bounded wait".into(),
                        OperationContext::default(),
                    )
                    .await
            })
            .await
            .unwrap()
            .unwrap();
            assert_eq!(attempts.load(Ordering::SeqCst), 4);
            assert_eq!(
                session.history_state().unwrap(),
                history,
                "preparation and waiting do not publish"
            );
            let denied = std::sync::atomic::AtomicUsize::new(0);
            let result: Result<(), _> = wait_material_preparation(|| async {
                denied.fetch_add(1, Ordering::SeqCst);
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "controlled prepare permission",
                    "revoked",
                ))
            })
            .await;
            assert_eq!(
                result.unwrap_err().code(),
                ProjectSessionErrorCode::PermissionDenied
            );
            assert_eq!(denied.load(Ordering::SeqCst), 1);
            let exhausted = std::sync::atomic::AtomicUsize::new(0);
            let result: Result<(), _> = wait_material_preparation(|| async {
                exhausted.fetch_add(1, Ordering::SeqCst);
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "controlled prepare gate",
                    "still busy",
                ))
            })
            .await;
            assert_eq!(result.unwrap_err().code(), ProjectSessionErrorCode::Busy);
            assert_eq!(exhausted.load(Ordering::SeqCst), 8);
            assert_eq!(session.history_state().unwrap(), history);
            assert_eq!(
                session.apply_prepared(prepared).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(
                session.history_state().unwrap().undo_len,
                history.undo_len + 1
            );
        });
    }
    #[test]
    fn material_full_writer_recovery_healthy_refused_known_reset_query_error_refreshes_once() {
        pollster::block_on(async {
            let (_dir, mut controller, asset) = fixture("MaterialRecoveryHealthy");
            uncertain(&mut controller, asset, false).await;
            let session = controller.session.clone().unwrap();
            let history = session.history_state().unwrap();
            let registry = crate::command::CellEditorCommandRegistry::new();
            let crate::command::CellEditorCommandExecution::Completed(initial) = registry.execute(
                crate::command::CellEditorCommand::RecoverMaterialResetHistory,
                crate::command::CellEditorCommandContext::default(),
                &mut controller,
            ) else {
                panic!("explicit Material recovery command");
            };
            let results = drain_scene_tasks(&mut controller, initial);
            assert!(results.iter().any(|result| result.error_code.is_some()));
            assert_eq!(session.history_state().unwrap(), history);
            assert!(controller.can_recover_material_write());
            let owner = controller.material_author.unknown.clone().unwrap();
            // Callback fault injection covers Host routing only; actual durable Applying recovery is Core-owned.
            let result = controller.finish_material_outcome(
                owner,
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "query after reset",
                    "lost query",
                )),
                true,
            );
            assert!(result.model_changed);
            assert!(result.status.contains("重置"));
            assert!(controller.has_unknown_material_write());
            assert!(!controller.can_recover_material_write());
            let deadline = Instant::now() + Duration::from_secs(10);
            while controller.tasks.is_pending() || controller.material_author_read_requested() {
                controller.poll_async();
                assert!(
                    Instant::now() < deadline,
                    "known reset refresh did not settle"
                );
                std::thread::yield_now();
            }
            assert_eq!(
                controller
                    .recover_material_write_and_reset_history()
                    .error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert!(!controller.tasks.is_pending());
        });
    }
    #[test]
    fn material_full_writer_dirty_recovery_preserves_history_and_owner() {
        pollster::block_on(async {
            let (_dir, mut controller, asset) = fixture("MaterialRecoveryDirty");
            uncertain(&mut controller, asset, true).await;
            let session = controller.session.clone().unwrap();
            assert!(session.has_unsaved_author_changes().unwrap());
            let history = session.history_state().unwrap();
            assert_eq!(
                controller
                    .recover_material_write_and_reset_history()
                    .error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert_eq!(session.history_state().unwrap(), history);
            assert!(controller.has_unknown_material_write());
            assert!(!controller.tasks.is_pending());
        });
    }
    #[test]
    fn material_full_writer_nonapplied_recovery_diagnostic_remains_unknown() {
        let (_dir, mut controller, asset) = fixture("MaterialRecoveryDiagnostic");
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 0.2);
        let initial = controller.finish_material_author_apply(
            MaterialWriteRequest::Definition(Box::new(request.clone())),
            session.clone(),
            MaterialWriteResult::Attempted {
                command: cell_id::SystemIdGenerator.generate(),
                ticket: None,
                result: Ok(cell_project::ProjectCommandResult {
                    command_id: cell_id::SystemIdGenerator.generate(),
                    status: ProjectCommandStatus::Rejected,
                    revision: request.baseline.version.project_revision,
                    diff: cell_project::ProjectDiff {
                        from_revision: request.baseline.version.project_revision,
                        to_revision: request.baseline.version.project_revision,
                        changes: Vec::new(),
                        history: session.history_state().unwrap(),
                    },
                    history: session.history_state().unwrap(),
                    diagnostics: vec![cell_project::ProjectDiagnostic::new(
                        cell_project::ProjectErrorCode::RecoveryRequired,
                        "injected partial publication diagnostic",
                    )],
                }),
            },
        );
        assert!(initial.error_code.is_some());
        assert!(controller.has_unknown_material_write());
        assert!(matches!(
            controller.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Unknown(_)
        ));
        let history = session.history_state().unwrap();
        assert_eq!(
            controller.apply_material_definition(request).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired
            ))
        );
        assert!(controller.verify_material_write().error_code.is_some());
        assert_eq!(session.history_state().unwrap(), history);
        assert!(controller.has_unknown_material_write());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod loading_regressions {
    use super::super::tests::material_author_tests::fixture;
    use super::*;
    use cell_project::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct QueryProbe {
        inner: ProjectSessionHandle,
        queries: AtomicUsize,
        catalog_reads: AtomicUsize,
        allow_catalog: bool,
    }
    impl ProjectSessionQueryPort for QueryProbe {
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            self.inner.current_explorer_snapshot()
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            assert!(
                self.allow_catalog,
                "texture picker must not clone raw Catalog"
            );
            self.catalog_reads.fetch_add(1, Ordering::SeqCst);
            self.inner.current_catalog()
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
            self.inner.author_cursor()
        }
        fn query_assets(
            &self,
            request: ProjectAssetQuery,
        ) -> ProjectSessionFuture<'_, ProjectAssetPage> {
            assert_eq!(request.kinds, [AssetKind::Texture]);
            assert_eq!(request.limit, 257);
            self.queries.fetch_add(1, Ordering::SeqCst);
            self.inner.query_assets(request)
        }
        fn read_asset_metadata(
            &self,
            _: ProjectId,
            _: AssetId,
            _: ProjectRevision,
        ) -> ProjectSessionFuture<'_, AuthorizedAssetEntry> {
            panic!("texture picker must not read individual asset metadata")
        }
    }
    impl ProjectSessionAdapterPort for QueryProbe {
        fn register_domain_adapter(
            &self,
            adapter: Arc<dyn ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(adapter)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl ProjectSessionCommandPort for QueryProbe {
        fn execute_command(
            &self,
            _: ProjectCommand,
            _: String,
        ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
            panic!("read must not write")
        }
    }
    impl ProjectSessionExternalPort for QueryProbe {
        fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
            panic!("read must not reload")
        }
    }

    #[test]
    fn material_texture_picker_uses_one_authorized_page_not_per_asset_try_lock() {
        let (_dir, controller, asset) = fixture("MaterialTextureBatch");
        let key = controller.material_read_key(asset).unwrap();
        let probe = Arc::new(QueryProbe {
            inner: controller.session.clone().unwrap(),
            queries: AtomicUsize::new(0),
            catalog_reads: AtomicUsize::new(0),
            allow_catalog: false,
        });
        let source: ProjectSessionHandle = probe.clone();
        let options = pollster::block_on(material_texture_options(
            &source,
            &key,
            &OperationContext::default(),
        ))
        .unwrap();
        assert_eq!(probe.queries.load(Ordering::SeqCst), 1);
        let page = pollster::block_on(probe.inner.query_assets({
            let mut query = ProjectAssetQuery::new(key.project);
            query.kinds = vec![AssetKind::Texture];
            query
        }))
        .unwrap();
        assert_eq!(
            options.len(),
            page.assets
                .iter()
                .map(|a| 1 + usize::from(a.saved_revision.is_some()))
                .sum::<usize>()
        );
    }

    #[test]
    fn material_model_dropdown_reuses_metadata_until_source_generation_or_refresh_changes() {
        let (_dir, mut controller, _) = fixture("MaterialModelMetadataCache");
        let probe = Arc::new(QueryProbe {
            inner: controller.session.clone().unwrap(),
            queries: AtomicUsize::new(0),
            catalog_reads: AtomicUsize::new(0),
            allow_catalog: true,
        });
        controller.session = Some(probe.clone());
        controller.material_previews.invalidate_model_options();
        let models = controller.material_preview_models();
        for _ in 0..32 {
            assert_eq!(controller.material_preview_models(), models);
        }
        assert_eq!(probe.catalog_reads.load(Ordering::SeqCst), 1);
        controller.session_binding_generation += 1;
        assert_eq!(controller.material_preview_models(), models);
        assert_eq!(probe.catalog_reads.load(Ordering::SeqCst), 2);
        controller.material_previews.invalidate_model_options();
        assert_eq!(controller.material_preview_models(), models);
        assert_eq!(probe.catalog_reads.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn material_busy_after_eight_attempts_remains_retryable_and_retry_resets_author_lane() {
        let (_dir, mut controller, asset) = fixture("MaterialBusyRecovery");
        let key = controller.material_author.key.clone().unwrap();
        controller.material_author.snapshot = None;
        for _ in 0..12 {
            let reply = controller.finish_material_author_read(
                key.clone(),
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read asset metadata",
                    "transient contention",
                )),
            );
            assert!(reply.error_code.is_none());
            assert!(controller.material_author.error.is_none());
            assert!(controller.material_author_read_requested());
        }
        controller.material_author.error = Some("previous failure".into());
        controller.request_author_material_preview(asset);
        assert_eq!(
            controller.author_material_preview_error(asset),
            Some("previous failure")
        );
        controller.retry_material_preview(asset, None);
        assert!(controller.material_author.error.is_none());
        assert!(controller.material_author.retry_at.is_none());
        assert_eq!(controller.material_author.retries, 0);
    }
}
