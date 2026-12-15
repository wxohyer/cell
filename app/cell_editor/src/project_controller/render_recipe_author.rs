//! Authorized Recipe author projection and confirmed requests on the existing session.
//! This state owns no working copy, author revision, history or persistence.
use super::*;
use asset_preview::render_recipe_inspector::{
    RecipeApplyRequest, RecipeAssetOption, RecipeAuthorVersion, RecipeInspectorFrame,
    RecipeSubmissionResult, RecipeViewLease,
};
use cell_id::IdGeneratorExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RecipeReadKey {
    project: ProjectId,
    asset: AssetId,
    revision: cell_project::ProjectRevision,
    session_generation: u64,
    pub(super) cursor: Option<cell_project::ProjectEditCursor>,
    pub(super) lease: RecipeViewLease,
}
#[derive(Default)]
pub(super) struct RecipeAuthorState {
    pub(super) key: Option<RecipeReadKey>,
    wanted: Option<AssetId>,
    pub(super) snapshot: Option<cell_project::ProjectAuthorDocument>,
    pub(super) author_hash: Option<db::BlobId>,
    error: Option<String>,
    pub(super) reading: bool,
    retries: u8,
    receipt: Option<(RecipeAuthorVersion, RecipeViewLease, RecipeSubmissionResult)>,
    pub(super) lease: Option<RecipeViewLease>,
    models: Vec<RecipeAssetOption>,
    environments: Vec<RecipeAssetOption>,
    pub(super) options_generation: u64,
    unknown: Option<Arc<UnknownRecipeWrite>>,
    queued: Option<RecipeApplyRequest>,
    presentation_write_access: bool,
}
pub(super) struct UnknownRecipeWrite {
    session: ProjectSessionHandle,
    version: RecipeAuthorVersion,
    lease: RecipeViewLease,
    command: cell_project::ProjectCommandId,
    ticket: Option<cell_project::ProjectPreparedOutcomeTicket>,
    session_edit: bool,
    recovery_completed: std::sync::atomic::AtomicBool,
}
impl ProjectController {
    pub fn retry_recipe_author_from_document(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, ProjectSessionPortError> {
        if self.active_document() != Some((asset, EditorKind::RenderRecipe)) {
            return Err(recipe_error(
                ProjectSessionErrorCode::InvalidTarget,
                "配方重读视图已退休",
            ));
        }
        self.invalidate_render_recipe_author_projection();
        self.request_recipe_author_from_document(asset)
    }
    pub(super) fn recipe_read_key(
        &self,
        asset: AssetId,
    ) -> Result<RecipeReadKey, ProjectSessionPortError> {
        let session = self.session.as_ref().ok_or_else(|| {
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::NotFound,
                "Recipe author",
                "未打开项目",
            )
        })?;
        let snapshot = session.current_explorer_snapshot()?;
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        session.authorize_asset_views(snapshot.project_id, &[asset], revision)?;
        if self
            .render_recipe_author
            .key
            .as_ref()
            .is_some_and(|key| key.asset == asset && key.revision == revision)
        {
            let options: Vec<_> = self
                .render_recipe_author
                .models
                .iter()
                .chain(&self.render_recipe_author.environments)
                .map(|option| option.reference.asset)
                .collect();
            if !options.is_empty() {
                session.authorize_asset_views(snapshot.project_id, &options, revision)?;
            }
        }
        Ok(RecipeReadKey {
            project: snapshot.project_id,
            asset,
            revision,
            session_generation: self.session_binding_generation,
            cursor: session.author_cursor()?,
            lease: self.render_recipe_author.lease.ok_or_else(|| {
                recipe_error(ProjectSessionErrorCode::InvalidTarget, "配方视图租约未绑定")
            })?,
        })
    }
    pub(crate) fn request_recipe_author_from_document(
        &mut self,
        asset: AssetId,
    ) -> Result<bool, ProjectSessionPortError> {
        let Some(lease) = self.render_recipe_author.lease else {
            return Ok(false);
        };
        if self.active_document() != Some((asset, EditorKind::RenderRecipe)) {
            return Ok(false);
        }
        self.request_render_recipe_author(Some(asset), lease);
        Ok(self.tasks.is_pending())
    }
    /// Only an active Recipe author view requests this bounded projection.
    pub fn request_render_recipe_author(&mut self, asset: Option<AssetId>, lease: RecipeViewLease) {
        if lease.session_generation != self.session_binding_generation {
            self.invalidate_render_recipe_author_projection();
            self.render_recipe_author.error = Some("配方Session租约已退休".into());
            return;
        }
        if self.render_recipe_author.lease != Some(lease) {
            self.invalidate_render_recipe_author_projection();
        }
        self.render_recipe_author.lease = Some(lease);
        self.render_recipe_author.wanted = asset;
        let Some(asset) = asset else {
            if !self.render_recipe_author.reading {
                self.render_recipe_author.key = None;
                self.render_recipe_author.snapshot = None;
                self.render_recipe_author.error = None;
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
            && self.render_recipe_author.snapshot.is_some()
            && self.render_recipe_author.key.as_ref().is_some_and(|key| {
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
                self.render_recipe_author.presentation_write_access =
                    mode == ProjectAccessMode::Writable
            }
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.render_recipe_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) => {}
            _ => self.render_recipe_author.presentation_write_access = false,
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
        let key = match self.recipe_read_key(asset) {
            Ok(key) => key,
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => return,
            Err(error) => {
                self.render_recipe_author.snapshot = None;
                self.render_recipe_author.models.clear();
                self.render_recipe_author.environments.clear();
                self.render_recipe_author.error = Some(error.to_string());
                return;
            }
        };
        if self.render_recipe_author.key.as_ref() != Some(&key) {
            self.render_recipe_author.key = Some(key.clone());
            self.render_recipe_author.snapshot = None;
            self.render_recipe_author.models.clear();
            self.render_recipe_author.environments.clear();
            self.render_recipe_author.error = None;
            self.render_recipe_author.retries = 0;
        }
        if self.render_recipe_author.snapshot.is_some() || self.render_recipe_author.error.is_some()
        {
            return;
        }
        // Dispose preview reads first; never race a second session reader on Web.
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            return;
        }
        let session = self.session.clone().expect("validated session");
        self.render_recipe_author.reading = true;
        let result = self.dispatch_task(
            move || async move {
                let result = async {
                    let author = session
                        .read_author_document(
                            cell_project::ProjectAuthorDocumentRequest {
                                project: key.project,
                                asset: key.asset,
                                expected_project_revision: key.revision,
                                max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
                            },
                            OperationContext::default(),
                        )
                        .await?;
                    let (models, environments) = recipe_options(&session, &key).await?;
                    Ok(RecipeAuthorProjection {
                        author,
                        models,
                        environments,
                    })
                }
                .await;
                ProjectTaskEvent::RecipeAuthorRead { key, result }
            },
            "正在读取渲染配方作者参数…".into(),
        );
        if result.error_code.is_some() {
            self.render_recipe_author.reading = false;
            self.render_recipe_author.error = Some(result.status);
        }
    }
    fn recipe_write_access(&self) -> bool {
        if (self.background_read_in_flight()
            || self.tasks.is_pending()
            || self.external_command_pending)
            && self.render_recipe_author.key.as_ref().is_some_and(|key| {
                key.session_generation == self.session_binding_generation
                    && Some(key.project) == self.current_project_id()
            })
        {
            // Display-only cached mode while our reader owns the resource gate.
            // Confirmed requests wait for that receipt and then check live access.
            return self.render_recipe_author.presentation_write_access;
        }
        match self.session.as_ref().map(|session| session.access_mode()) {
            Some(Ok(mode)) => mode == ProjectAccessMode::Writable,
            Some(Err(error))
                if error.code() == ProjectSessionErrorCode::Busy
                    && (self.tasks.is_pending() || self.background_read_in_flight())
                    && self.render_recipe_author.key.as_ref().is_some_and(|key| {
                        key.session_generation == self.session_binding_generation
                            && Some(key.project) == self.current_project_id()
                    }) =>
            {
                self.render_recipe_author.presentation_write_access
            }
            _ => false,
        }
    }
    pub(super) fn invalidate_render_recipe_author_projection(&mut self) {
        self.render_recipe_author.key = None;
        self.render_recipe_author.snapshot = None;
        self.render_recipe_author.author_hash = None;
        self.render_recipe_author.error = None;
        self.render_recipe_author.models.clear();
        self.render_recipe_author.environments.clear();
    }
    pub(super) fn render_recipe_author_queued(&self) -> bool {
        self.render_recipe_author.queued.is_some()
    }
    pub(super) fn start_queued_render_recipe_author(&mut self) -> Option<ProjectControllerOutcome> {
        if self.tasks.is_pending() || self.background_read_in_flight() {
            return None;
        }
        let request = self.render_recipe_author.queued.take()?;
        let version = request.version;
        let request_lease = request.lease;
        let outcome = self.apply_render_recipe_author(request);
        if outcome.error_code.is_some() {
            self.render_recipe_author.receipt = Some((
                version,
                request_lease,
                RecipeSubmissionResult::Rejected(outcome.status.clone()),
            ));
        }
        Some(outcome)
    }
    pub(super) fn start_render_recipe_author_read_if_requested(&mut self) -> bool {
        if !self.tasks.is_pending() && self.render_recipe_author_read_requested() {
            self.request_render_recipe_author(
                self.render_recipe_author.wanted,
                self.render_recipe_author.lease.unwrap(),
            );
            return self.tasks.is_pending();
        }
        false
    }
    pub(super) fn render_recipe_author_read_requested(&self) -> bool {
        // wanted 是可保留的视图意图，不是后台任务。离开配方后不得反复读取，
        // 否则完成端按 inactive 来源退休，snapshot 仍为空，又会重新排队并阻塞当前作者。
        self.render_recipe_author
            .wanted
            .is_some_and(|asset| self.active_document() == Some((asset, EditorKind::RenderRecipe)))
            && self
                .render_recipe_author
                .lease
                .is_some_and(|lease| lease.session_generation == self.session_binding_generation)
            && self.render_recipe_author.snapshot.is_none()
            && self.render_recipe_author.error.is_none()
    }
    pub fn recover_render_recipe_write_and_reset_history(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待当前任务后恢复配方发布",
            );
        }
        let Some(owner) = self.render_recipe_author.unknown.clone() else {
            return outcome("没有未知配方写入owner");
        };
        if owner.session_edit {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "配方会话修改结果未知，保留原会话与命令；不能执行持久发布恢复或重放",
            );
        }
        if owner.recovery_completed.load(Ordering::Acquire) {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "原writer恢复已完成，不能重复恢复；请继续核实ticket结果",
            );
        }
        if self.current_project_id() != Some(owner.version.project)
            || owner.session.manifest().project_id != owner.version.project
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请选择原配方项目后显式恢复，不能跨项目写入",
            );
        }
        match owner.session.has_unsaved_author_changes() {
            Ok(false) => {}
            Ok(true) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "原项目有未保存作者修改，保留owner，不恢复或重置历史",
                );
            }
            Err(error) => return scene_port_outcome(error),
        }
        self.dispatch_task(
            move || async move {
                let recovered = owner
                    .session
                    .recover_failed_publication_and_reset_history(owner.version.project_revision)
                    .await;
                let history_reset = recovered.is_ok();
                let result = match recovered {
                    Err(error) => Err(error),
                    Ok(()) => match owner.ticket.as_ref() {
                        Some(ticket) => owner.session.prepared_command_outcome(ticket).await,
                        None => Err(recipe_error(
                            ProjectSessionErrorCode::Unsupported,
                            "发布恢复已完成，但原provider未提供outcome ticket，未知owner继续保留",
                        )),
                    },
                };
                ProjectTaskEvent::RecipeOutcomeVerified {
                    owner,
                    result,
                    history_reset,
                }
            },
            "正在原writer恢复配方发布（重置已保存Undo/Redo，不重放）…".into(),
        )
    }
    pub fn verify_render_recipe_write(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待项目操作完成后核实配方写入结果",
            );
        }
        let Some(owner) = self.render_recipe_author.unknown.clone() else {
            return outcome("没有未知配方写入结果");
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
                ProjectTaskEvent::RecipeOutcomeVerified {
                    owner,
                    result,
                    history_reset: false,
                }
            },
            "正在原会话核实配方命令结果（不重放）…".into(),
        )
    }
    pub(super) fn finish_recipe_outcome(
        &mut self,
        owner: Arc<UnknownRecipeWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
        history_reset: bool,
    ) -> ProjectControllerOutcome {
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), owner.session.as_ref()));
        if history_reset {
            owner.recovery_completed.store(true, Ordering::Release);
        }
        let mut outcome = self.finish_recipe_outcome_inner(owner, result);
        if history_reset {
            if current {
                self.invalidate_render_recipe_author_projection();
                self.invalidate_material_author_projection();
                self.invalidate_scene_snapshot();
                self.invalidate_ui_snapshot();
                self.clear_material_preview();
                self.clear_model_preview();
                self.refresh();
                outcome.model_changed = true;
            }
            outcome.status = format!(
                "原配方writer发布恢复已完成，已保存Undo/Redo已重置；{}",
                outcome.status
            );
        }
        outcome
    }
    fn finish_recipe_outcome_inner(
        &mut self,
        owner: Arc<UnknownRecipeWrite>,
        result: Result<cell_project::ProjectPreparedCommandOutcome, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if !self
            .render_recipe_author
            .unknown
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &owner))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "配方未知结果owner已退休，未释放其它命令",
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
                RecipeSubmissionResult::Applied
            }
            Ok(cell_project::ProjectPreparedCommandOutcome::NotApplied { code, .. }) => {
                RecipeSubmissionResult::Rejected(format!(
                    "原Core确定命令未应用：{code:?}；可明确修改草稿后再发新的命令"
                ))
            }
        };
        let applied = matches!(&feedback, RecipeSubmissionResult::Applied);
        self.render_recipe_author.unknown = None;
        self.render_recipe_author.receipt = Some((owner.version, owner.lease, feedback));
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| std::ptr::addr_eq(session.as_ref(), owner.session.as_ref()));
        if current {
            if applied {
                self.invalidate_render_recipe_author_projection();
            }
            self.refresh();
        }
        ProjectControllerOutcome {
            status: if applied {
                "已核实原配方命令Applied；按真实Project状态刷新，没有伪造Diff或重放"
            } else {
                "已核实原配方命令确定未应用；原会话与作者状态保留，未重放"
            }
            .into(),
            model_changed: current,
            ..Default::default()
        }
    }
    pub fn can_recover_render_recipe_write(&self) -> bool {
        self.render_recipe_author
            .unknown
            .as_ref()
            .is_some_and(|owner| {
                !owner.session_edit && !owner.recovery_completed.load(Ordering::Acquire)
            })
    }
    pub fn has_unknown_render_recipe_write(&self) -> bool {
        self.render_recipe_author.unknown.is_some()
    }
    pub fn cached_render_recipe_author(
        &self,
        asset: AssetId,
    ) -> Option<&cell_project::ProjectAuthorDocument> {
        self.render_recipe_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
                && Some(key.revision) == self.document_revision
        })?;
        self.render_recipe_author.snapshot.as_ref()
    }
    pub fn render_recipe_author_frame(&self, asset: AssetId) -> Option<RecipeInspectorFrame<'_>> {
        let key = self.render_recipe_author.key.as_ref().filter(|key| {
            key.asset == asset
                && Some(key.project) == self.current_project_id()
                && key.session_generation == self.session_binding_generation
        })?;
        Some(RecipeInspectorFrame {
            project: key.project,
            asset,
            project_revision: key.revision,
            author: self.cached_render_recipe_author(asset),
            writable: self.recipe_write_access(),
            pending: self.has_pending_operation()
                || self.render_recipe_author.queued.is_some()
                || self.has_unknown_render_recipe_write(),
            error: self.render_recipe_author.error.as_deref(),
            lease: key.lease,
            models: &self.render_recipe_author.models,
            environments: &self.render_recipe_author.environments,
            options_generation: self.render_recipe_author.options_generation,
            capability: if cfg!(feature = "pathtrace") {
                "光栅预览显示模型、相机与环境；界面光追仅执行原始采样（降噪 Off），保存的 OIDN 选项当前不在界面执行"
            } else {
                "本构建未提供光追（Trace）预览；光栅显示模型、相机与环境，采样与追踪质量仅保存，光栅不执行"
            },
        })
    }
    pub(super) fn finish_render_recipe_author_read(
        &mut self,
        key: RecipeReadKey,
        result: Result<RecipeAuthorProjection, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        if let Err(error) = &result {
            self.trace_recipe_read_busy("recipe-author-read-result", error);
        }
        self.render_recipe_author.reading = false;
        if self.render_recipe_author.wanted != Some(key.asset)
            || self.render_recipe_author.key.as_ref() != Some(&key)
            || self.active_document() != Some((key.asset, EditorKind::RenderRecipe))
        {
            self.render_recipe_author.key = None;
            self.render_recipe_author.snapshot = None;
            return outcome("渲染配方读取来源已退休");
        }
        let live = self.recipe_read_key(key.asset);
        if let Err(error) = &live {
            self.trace_recipe_read_busy("recipe-author-tail-key", error);
        }
        if live.as_ref() != Ok(&key) {
            self.render_recipe_author.key = None;
            self.render_recipe_author.snapshot = None;
            return outcome("渲染配方读取来源已退休");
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
                self.render_recipe_author.models = projection.models;
                self.render_recipe_author.environments = projection.environments;
                self.render_recipe_author.options_generation = self
                    .render_recipe_author
                    .options_generation
                    .checked_add(1)
                    .expect("recipe options generation exhausted");
                self.render_recipe_author.author_hash =
                    Some(db::BlobId::for_bytes(&projection.author.document.bytes));
                self.render_recipe_author.snapshot = Some(projection.author);
                self.render_recipe_author.error = None;
                outcome("渲染配方作者参数已就绪")
            }
            Err(error)
                if error.code() == ProjectSessionErrorCode::Busy
                    && self.render_recipe_author.retries < 8 =>
            {
                self.render_recipe_author.retries += 1;
                outcome("渲染配方作者读取等待会话就绪…")
            }
            Err(error) => {
                self.render_recipe_author.error = Some(error.to_string());
                scene_port_outcome(error)
            }
            Ok(_) => {
                self.render_recipe_author.error = Some("渲染配方作者读取身份不一致".into());
                scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "渲染配方作者读取身份不一致",
                )
            }
        }
    }
    pub fn apply_render_recipe_author(
        &mut self,
        request: RecipeApplyRequest,
    ) -> ProjectControllerOutcome {
        if self.render_recipe_author.unknown.is_some() {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "配方写入结果未知，保留原会话与命令见证，不能盲重试",
            );
        }
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作尚未完成，请稍后应用渲染配方参数",
            );
        }
        if !self.recipe_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let version = request.version;
        let same = self.render_recipe_author.lease == Some(request.lease)
            && request.options_generation == self.render_recipe_author.options_generation
            && self.active_document() == Some((version.asset, EditorKind::RenderRecipe))
            && self
                .render_recipe_author
                .snapshot
                .as_ref()
                .is_some_and(|author| {
                    author.project == version.project
                        && author.asset == version.asset
                        && author.project_revision == version.project_revision
                        && author.document.revision == version.author_revision
                })
            && if self.background_read_in_flight() {
                self.render_recipe_author.key.as_ref().is_some_and(|key| {
                    key.project == version.project
                        && key.asset == version.asset
                        && key.revision == version.project_revision
                        && key.session_generation == self.session_binding_generation
                })
            } else {
                self.recipe_read_key(version.asset)
                    .is_ok_and(|key| self.render_recipe_author.key.as_ref() == Some(&key))
            };
        if !same {
            return scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "渲染配方来源或作者版本已变化，请读取当前参数后重试",
            );
        }
        self.cancel_background_reads();
        if self.background_read_in_flight() {
            self.render_recipe_author.queued = Some(request);
            return outcome("正在结束预览读取，然后应用已确认的渲染配方参数…");
        }
        let session = self.session.clone().expect("validated session");
        #[cfg(feature = "memory-authoring-test")]
        if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            let Some(cursor) = self
                .render_recipe_author
                .key
                .as_ref()
                .and_then(|key| key.cursor)
            else {
                return scene_controller_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "配方作者投影缺少确认时的会话游标，请重新读取",
                );
            };
            return self.dispatch_task(
                move || async move {
                    let command = cell_id::SystemIdGenerator.generate();
                    let context = OperationContext::default();
                    let prepared = crate::run_input::read_with_backoff(&context, || {
                        prepare_recipe_session_request(session.as_ref(), &request, cursor, command)
                    })
                    .await;
                    let result = match prepared {
                        Err(error) => RecipeWriteResult::KnownFailure(error),
                        Ok(None) => RecipeWriteResult::NoChange,
                        Ok(Some(prepared)) => RecipeWriteResult::SessionAttempted {
                            command,
                            result: session.apply_prepared_session_edit(prepared).await,
                        },
                    };
                    ProjectTaskEvent::RecipeAuthorApplied {
                        version,
                        lease: request.lease,
                        session,
                        result,
                    }
                },
                "正在确认渲染配方会话修改…".into(),
            );
        }
        self.dispatch_task(
            move || async move {
                let result = match request
                    .prepare(
                        session.as_ref(),
                        cell_id::SystemIdGenerator.generate(),
                        "编辑渲染配方完整定义".into(),
                        OperationContext::default(),
                    )
                    .await
                {
                    Err(error) => RecipeWriteResult::KnownFailure(error),
                    Ok(None) => RecipeWriteResult::NoChange,
                    Ok(Some(prepared)) => {
                        let command = prepared.preview().command_id;
                        let ticket = prepared.outcome_ticket().ok();
                        RecipeWriteResult::Attempted {
                            command,
                            ticket,
                            result: session.apply_prepared(prepared).await,
                        }
                    }
                };
                ProjectTaskEvent::RecipeAuthorApplied {
                    version,
                    lease: request.lease,
                    session,
                    result,
                }
            },
            "正在应用渲染配方完整定义…".into(),
        )
    }
    pub(super) fn finish_render_recipe_author_apply(
        &mut self,
        version: RecipeAuthorVersion,
        lease: RecipeViewLease,
        session: ProjectSessionHandle,
        result: RecipeWriteResult,
    ) -> ProjectControllerOutcome {
        let current_session = self
            .session
            .as_ref()
            .is_some_and(|current| std::ptr::addr_eq(current.as_ref(), session.as_ref()));
        let mut published = false;
        let (feedback, outcome) = match result {
            #[cfg(feature = "memory-authoring-test")]
            RecipeWriteResult::SessionAttempted { command, result } => match result {
                Err(error) => {
                    self.render_recipe_author.unknown = Some(Arc::new(UnknownRecipeWrite {
                        session,
                        version,
                        lease,
                        command,
                        ticket: None,
                        session_edit: true,
                        recovery_completed: std::sync::atomic::AtomicBool::new(false),
                    }));
                    (
                        RecipeSubmissionResult::Unknown(error.to_string()),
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
                    self.render_recipe_author.unknown = Some(Arc::new(UnknownRecipeWrite {
                        session,
                        version,
                        lease,
                        command,
                        ticket: None,
                        session_edit: true,
                        recovery_completed: std::sync::atomic::AtomicBool::new(false),
                    }));
                    let message =
                        "配方会话确认需要恢复核实，保留原命令与会话，不盲目重试".to_owned();
                    (
                        RecipeSubmissionResult::Unknown(message.clone()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                    )
                }
                Ok(result) => {
                    published =
                        result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession;
                    let outcome = self.apply_session_history(
                        (version.project, session),
                        "确认渲染配方修改".into(),
                        Ok(result),
                        None,
                        None,
                        Default::default(),
                    );
                    let feedback = if published {
                        RecipeSubmissionResult::Applied
                    } else {
                        RecipeSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome)
                }
            },
            RecipeWriteResult::KnownFailure(error) => (
                RecipeSubmissionResult::Rejected(error.to_string()),
                scene_port_outcome(error),
            ),
            RecipeWriteResult::NoChange => {
                (RecipeSubmissionResult::NoChange, outcome("配方定义无变化"))
            }
            RecipeWriteResult::Attempted {
                command,
                ticket,
                result: Err(error),
            } => {
                self.render_recipe_author.unknown = Some(Arc::new(UnknownRecipeWrite {
                    recovery_completed: std::sync::atomic::AtomicBool::new(false),
                    session,
                    version,
                    lease,
                    command,
                    ticket,
                    session_edit: false,
                }));
                (
                    RecipeSubmissionResult::Unknown(error.to_string()),
                    scene_port_outcome(error),
                )
            }
            RecipeWriteResult::Attempted {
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
                    self.render_recipe_author.unknown = Some(Arc::new(UnknownRecipeWrite {
                        recovery_completed: std::sync::atomic::AtomicBool::new(false),
                        session,
                        version,
                        lease,
                        command,
                        ticket,
                        session_edit: false,
                    }));
                    let message = "配方发布结果需核对，不能据非Applied认定未发布".to_owned();
                    (
                        RecipeSubmissionResult::Unknown(message.clone()),
                        scene_controller_error(ProjectSessionErrorCode::RecoveryRequired, message),
                    )
                } else {
                    published = result.status == ProjectCommandStatus::Applied;
                    let outcome = if self.session.as_ref().is_some_and(|current| {
                        std::ptr::addr_eq(current.as_ref(), session.as_ref())
                    }) {
                        self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                            result,
                            label: "编辑渲染配方完整定义".into(),
                            effects: Default::default(),
                        })
                    } else {
                        outcome(if published {
                            "原项目配方已确认，原会话回执已消费"
                        } else {
                            "原项目配方修改未被接受"
                        })
                    };
                    let feedback = if published {
                        RecipeSubmissionResult::Applied
                    } else {
                        RecipeSubmissionResult::Rejected(outcome.status.clone())
                    };
                    (feedback, outcome)
                }
            }
        };
        self.render_recipe_author.receipt = Some((version, lease, feedback));
        if published && current_session {
            self.invalidate_render_recipe_author_projection();
        }
        outcome
    }
    pub(crate) fn take_render_recipe_author_receipt(
        &mut self,
    ) -> Option<(RecipeAuthorVersion, RecipeViewLease, RecipeSubmissionResult)> {
        self.render_recipe_author.receipt.take()
    }
}
fn recipe_error(
    code: ProjectSessionErrorCode,
    message: impl Into<String>,
) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, "recipe author", message)
}
pub(super) struct RecipeAuthorProjection {
    author: cell_project::ProjectAuthorDocument,
    models: Vec<RecipeAssetOption>,
    environments: Vec<RecipeAssetOption>,
}
pub(super) enum RecipeWriteResult {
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
pub(super) async fn prepare_recipe_session_request(
    session: &dyn ProjectSessionPort,
    request: &RecipeApplyRequest,
    cursor: cell_project::ProjectEditCursor,
    command: cell_project::ProjectCommandId,
) -> Result<Option<cell_project::ProjectPreparedSessionEdit>, ProjectSessionPortError> {
    let version = request.version;
    let changed = || {
        recipe_error(
            ProjectSessionErrorCode::RevisionConflict,
            "配方确认时的项目、作者版本或会话游标已变化",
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
                    max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
                },
                OperationContext::default(),
            )
            .await?;
        if author.project != version.project
            || author.asset != version.asset
            || author.project_revision != version.project_revision
            || author.document.revision != version.author_revision
            || author.document.domain != cell_3d::render_recipe::RENDER_RECIPE_SCHEMA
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
            "编辑渲染配方完整定义".into(),
            version.project_revision,
            cursor,
        )
        .await;
    check().await?;
    match prepared {
        Err(error)
            if error.code() == ProjectSessionErrorCode::InvalidRequest
                && error.provider_message()
                    == scene_editor::RenderRecipeProjectAdapter::NO_CHANGE_MESSAGE =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}
async fn recipe_options(
    session: &ProjectSessionHandle,
    key: &RecipeReadKey,
) -> Result<(Vec<RecipeAssetOption>, Vec<RecipeAssetOption>), ProjectSessionPortError> {
    let catalog = session.current_catalog()?;
    let mut models = Vec::new();
    let mut environments = Vec::new();
    let mut remaining = 8 * 1024 * 1024u64;
    for asset in catalog
        .assets
        .values()
        .filter(|a| matches!(a.kind, AssetKind::Model | AssetKind::Texture))
    {
        let metadata = match session
            .read_asset_metadata(key.project, asset.id, key.revision)
            .await
        {
            Ok(value) => value,
            Err(e) if e.code() == ProjectSessionErrorCode::PermissionDenied => continue,
            Err(e) => return Err(e),
        };
        let Some(revision) = metadata.saved_revision else {
            continue;
        };
        let option = RecipeAssetOption {
            reference: cell_3d::asset::AssetRef {
                asset: metadata.asset,
                revision: Some(revision),
            },
            label: metadata.display_name.chars().take(128).collect(),
        };
        if metadata.kind == AssetKind::Model {
            models.push(option);
        } else {
            let content = catalog
                .revisions
                .get(&revision)
                .filter(|r| r.asset_id == metadata.asset)
                .and_then(|r| r.blobs.iter().find(|b| b.role == "content"))
                .ok_or_else(|| {
                    recipe_error(ProjectSessionErrorCode::InvalidTarget, "环境候选缺content")
                })?;
            remaining = remaining.checked_sub(content.len).ok_or_else(|| {
                recipe_error(
                    ProjectSessionErrorCode::BudgetExceeded,
                    "环境候选descriptor累计超过8MiB",
                )
            })?;
            let read = session
                .read_resource_blob(
                    cell_project::ProjectResourceBlobRequest {
                        project: key.project,
                        asset: metadata.asset,
                        revision,
                        role: "content".into(),
                        max_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
                        expected_project_revision: Some(key.revision),
                    },
                    OperationContext::default().with_budget(8 * 1024 * 1024),
                )
                .await?;
            if read.project != key.project
                || read.project_revision != key.revision
                || read.asset != metadata.asset
                || read.revision != revision
                || read.blob != content.blob
                || db::BlobId::for_bytes(&read.bytes) != content.blob
                || read.bytes.len() as u64 != content.len
            {
                return Err(recipe_error(
                    ProjectSessionErrorCode::RevisionConflict,
                    "环境descriptor身份不匹配",
                ));
            }
            let document = cell_3d::asset::AssetDocument::decode(&read.bytes).map_err(|e| {
                recipe_error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
            })?;
            if matches!(document.data,cell_3d::asset::AssetData::Texture(ref t) if t.format==cell_3d::asset::PixelFormat::Rgba16Float && t.origin==cell_3d::asset::PixelOrigin::TopLeft)
            {
                environments.push(option);
            }
        }
        if models.len() > 256 || environments.len() > 256 {
            return Err(recipe_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "候选列表超过256项，请缩小项目范围",
            ));
        }
    }
    let snapshot = session.current_explorer_snapshot()?;
    if snapshot.project_id != key.project
        || snapshot.generation != key.revision.value()
        || session.author_cursor()? != key.cursor
    {
        return Err(recipe_error(
            ProjectSessionErrorCode::RevisionConflict,
            "读取配方候选期间项目已改变",
        ));
    }
    Ok((models, environments))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod recovery_tests {
    #[cfg(feature = "memory-authoring-test")]
    use super::super::tests::render_recipe_author_tests::{fixture, request};
    use super::*;
    #[test]
    #[cfg(feature = "memory-authoring-test")]
    fn recipe_session_nonaccepted_recovery_diagnostics_preserve_unknown_owner_without_ticket() {
        for code in [
            ProjectErrorCode::RecoveryRequired,
            ProjectErrorCode::FaultedSession,
        ] {
            let (_dir, mut controller, asset) = fixture(&format!("RecipeUnknown{code:?}"));
            let session = controller.session.clone().unwrap();
            let request = request(&controller, asset, 0.5);
            let cursor = session.author_cursor().unwrap().unwrap();
            let command = cell_id::SystemIdGenerator.generate();
            let history = session.history_state().unwrap();
            let outcome = controller.finish_render_recipe_author_apply(
                request.version,
                request.lease,
                session.clone(),
                RecipeWriteResult::SessionAttempted {
                    command,
                    result: Ok(cell_project::ProjectSessionEditResult {
                        command_id: command,
                        status: cell_project::ProjectSessionEditStatus::Rejected,
                        published_revision: request.version.project_revision,
                        from: cursor,
                        to: cursor,
                        changes: vec![],
                        history,
                        diagnostics: vec![cell_project::ProjectDiagnostic::new(
                            code,
                            "uncertain result",
                        )],
                    }),
                },
            );
            assert_eq!(
                outcome.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            let unknown = controller.render_recipe_author.unknown.as_ref().unwrap();
            assert!(ProjectSessionHandle::ptr_eq(&unknown.session, &session));
            assert_eq!(unknown.command, command);
            assert!(unknown.ticket.is_none());
            assert!(unknown.session_edit);
            assert!(!controller.can_recover_render_recipe_write());
            assert!(matches!(
                controller.take_render_recipe_author_receipt().unwrap().2,
                RecipeSubmissionResult::Unknown(_)
            ));
            assert_eq!(
                controller.apply_render_recipe_author(request).error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert_eq!(session.history_state().unwrap(), history);
        }
    }
    #[test]
    fn recipe_recovery_explicit_healthy_rejection_and_known_reset_unknown_callback_are_distinct() {
        pollster::block_on(async {
            let (_dir, mut controller, asset) =
                super::super::tests::render_recipe_author_tests::fixture("RecipeRecoveryIntent");
            super::super::tests::render_recipe_author_tests::publish_fixture(
                &mut controller,
                asset,
            );
            let session = controller.session.clone().unwrap();
            let request =
                super::super::tests::render_recipe_author_tests::request(&controller, asset, 1.);
            let version = request.version;
            let lease = request.lease;
            let plan = request
                .prepare(
                    session.as_ref(),
                    cell_id::SystemIdGenerator.generate(),
                    "prepare only".into(),
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            let ticket = plan.outcome_ticket().unwrap();
            let command = ticket.command_id();
            controller.finish_render_recipe_author_apply(
                version,
                lease,
                session.clone(),
                RecipeWriteResult::Attempted {
                    command,
                    ticket: Some(ticket),
                    result: Err(recipe_error(
                        ProjectSessionErrorCode::Transport,
                        "injected uncertain reply",
                    )),
                },
            );
            let history = session.history_state().unwrap();
            let initial = controller.recover_render_recipe_write_and_reset_history();
            let outcomes = super::super::tests::drain_scene_tasks(&mut controller, initial);
            assert!(outcomes.iter().any(|outcome| outcome.error_code.is_some()));
            assert_eq!(session.history_state().unwrap(), history);
            assert!(controller.has_unknown_render_recipe_write());
            let owner = controller.render_recipe_author.unknown.clone().unwrap();
            // Only callback routing is injected; the Core's real Applying recovery is tested by its owner.
            let outcome = controller.finish_recipe_outcome(
                owner,
                Ok(cell_project::ProjectPreparedCommandOutcome::Unknown {
                    reason: cell_project::ProjectPreparedOutcomeUnknownReason::PublicationUncertain,
                }),
                true,
            );
            assert!(outcome.status.contains("重置"));
            assert!(outcome.model_changed);
            assert!(controller.has_unknown_render_recipe_write());
            assert!(!controller.can_recover_render_recipe_write());
            let deadline = Instant::now() + Duration::from_secs(10);
            while controller.tasks.is_pending() || controller.render_recipe_author_read_requested()
            {
                let _ = controller.poll_async();
                assert!(
                    Instant::now() < deadline,
                    "author refresh after known recovery did not drain"
                );
                std::thread::yield_now();
            }
            assert_eq!(
                controller
                    .recover_render_recipe_write_and_reset_history()
                    .error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert!(!controller.tasks.is_pending());
        })
    }
    #[test]
    fn recipe_recovery_dirty_author_never_resets_history() {
        pollster::block_on(async {
            let (_dir, mut controller, asset) =
                super::super::tests::render_recipe_author_tests::fixture("RecipeRecoveryDirty");
            super::super::tests::render_recipe_author_tests::publish_fixture(
                &mut controller,
                asset,
            );
            let session = controller.session.clone().unwrap();
            let request =
                super::super::tests::render_recipe_author_tests::request(&controller, asset, 1.);
            let version = request.version;
            let lease = request.lease;
            let plan = request
                .prepare(
                    session.as_ref(),
                    cell_id::SystemIdGenerator.generate(),
                    "actual dirty".into(),
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            let ticket = plan.outcome_ticket().unwrap();
            let command = ticket.command_id();
            session.apply_prepared(plan).await.unwrap();
            controller.finish_render_recipe_author_apply(
                version,
                lease,
                session.clone(),
                RecipeWriteResult::Attempted {
                    command,
                    ticket: Some(ticket),
                    result: Err(recipe_error(
                        ProjectSessionErrorCode::Transport,
                        "lost actual apply response",
                    )),
                },
            );
            let history = session.history_state().unwrap();
            assert_eq!(
                controller
                    .recover_render_recipe_write_and_reset_history()
                    .error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert!(!controller.tasks.is_pending());
            assert_eq!(session.history_state().unwrap(), history);
            assert!(controller.has_unknown_render_recipe_write());
        })
    }
}
