//! Authorized Material author projection and confirmed requests on the existing session.
//! This state owns no working copy, author revision, history or persistence.
use super::*;
use asset_preview::material_inspector::{
    MaterialApplyRequest, MaterialAuthorVersion, MaterialInspectorFrame, MaterialSubmissionResult,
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
    snapshot: Option<cell_project::ProjectAuthorDocument>,
    error: Option<String>,
    reading: bool,
    retries: u8,
    receipt: Option<(MaterialAuthorVersion, MaterialSubmissionResult)>,
    queued: Option<MaterialApplyRequest>,
    presentation_write_access: bool,
}
impl ProjectController {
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
        self.material_author.wanted = asset;
        // Do not compete with an owned disposable resource read for metadata locks.
        // The cached projection stays on its frozen basis; confirmed writes drain
        // the reader and revalidate the live key before preparation.
        if self.background_read_in_flight()
            && self.material_author.snapshot.is_some()
            && self.material_author.key.as_ref().is_some_and(|key| {
                Some(key.asset) == asset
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

        let Some(asset) = asset else {
            if !self.material_author.reading {
                self.material_author.key = None;
                self.material_author.snapshot = None;
                self.material_author.error = None;
            }
            return;
        };
        if self.tasks.is_pending()
            || self.external_command_pending
            || self.scene.queued_edit.is_some()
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
            self.material_author.error = None;
            self.material_author.retries = 0;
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
                let result = session
                    .read_author_document(
                        cell_project::ProjectAuthorDocumentRequest {
                            project: key.project,
                            asset: key.asset,
                            expected_project_revision: key.revision,
                            max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
                        },
                        OperationContext::default(),
                    )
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
        if self.background_read_in_flight()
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
    pub(super) fn invalidate_material_author_projection(&mut self) {
        self.material_author.key = None;
        self.material_author.snapshot = None;
        self.material_author.error = None;
    }
    pub(super) fn material_author_queued(&self) -> bool {
        self.material_author.queued.is_some()
    }
    pub(super) fn start_queued_material_author(&mut self) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return None;
        }
        let request = self.material_author.queued.take()?;
        let version = request.version;
        let outcome = self.apply_material_author(request);
        if outcome.error_code.is_some() {
            self.material_author.receipt = Some((
                version,
                MaterialSubmissionResult::Rejected(outcome.status.clone()),
            ));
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
            && self.material_author.snapshot.is_none()
            && self.material_author.error.is_none()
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
            pending: self.has_pending_operation(),
            error: self.material_author.error.as_deref(),
        })
    }
    pub(super) fn finish_material_author_read(
        &mut self,
        key: MaterialReadKey,
        result: Result<cell_project::ProjectAuthorDocument, ProjectSessionPortError>,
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
            Ok(author)
                if author.project == key.project
                    && author.asset == key.asset
                    && author.project_revision == key.revision =>
            {
                self.material_author.snapshot = Some(author);
                self.material_author.error = None;
                outcome("材质作者参数已就绪")
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.material_author.retries < 8 =>
            {
                self.material_author.retries += 1;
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
    pub(crate) fn apply_material_author(
        &mut self,
        request: MaterialApplyRequest,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用材质参数",
            );
        }
        if !self.material_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let version = request.version;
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
        self.dispatch_task(
            move || async move {
                let result = async {
                    match request
                        .prepare(
                            session.as_ref(),
                            cell_id::SystemIdGenerator.generate(),
                            "编辑材质 PBR 参数".into(),
                            OperationContext::default(),
                        )
                        .await?
                    {
                        Some(prepared) => session.apply_prepared(prepared).await.map(Some),
                        None => Ok(None),
                    }
                }
                .await;
                ProjectTaskEvent::MaterialAuthorApplied { version, result }
            },
            "正在应用材质参数…".into(),
        )
    }
    pub(super) fn finish_material_author_apply(
        &mut self,
        version: MaterialAuthorVersion,
        result: Result<Option<cell_project::ProjectCommandResult>, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        // Consume every definite publication before considering whether its view still exists.
        let mut published = false;
        let (feedback, outcome) = match result {
            Ok(Some(result)) => {
                let applied = result.status == ProjectCommandStatus::Applied;
                published = applied;
                let result = self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                    result,
                    label: "编辑材质 PBR 参数".into(),
                    effects: Default::default(),
                });
                let feedback = if applied {
                    MaterialSubmissionResult::Applied
                } else {
                    MaterialSubmissionResult::Rejected(result.status.clone())
                };
                (feedback, result)
            }
            Ok(None) => (
                MaterialSubmissionResult::NoChange,
                outcome("材质参数无变化"),
            ),
            Err(error) => {
                let message = error.to_string();
                (
                    MaterialSubmissionResult::Rejected(message),
                    scene_port_outcome(error),
                )
            }
        };
        self.material_author.receipt = Some((version, feedback));
        if published {
            self.material_author.key = None;
            self.material_author.snapshot = None;
        }
        outcome
    }
    pub(crate) fn take_material_author_receipt(
        &mut self,
    ) -> Option<(MaterialAuthorVersion, MaterialSubmissionResult)> {
        self.material_author.receipt.take()
    }
}
