//! Device-independent HDR Texture import orchestration. GUI and headless callers use this path.
use super::*;
use cell_3d::provenance::{SourceIdentity, SourceObjectIdentity};
use cell_3d_tools::HdrTextureOptions;
use cell_id::IdGeneratorExt;
use scene_editor::{HdrImportError, HdrImportTarget, ProjectHdrTextureImport};
#[path = "hdr_recovery.rs"]
pub(super) mod recovery;
pub(super) use recovery::HdrVerificationReply;
use recovery::{HdrVerified, HdrWitness};

#[derive(Debug)]
pub struct HdrTextureImportRequest {
    pub project: ProjectId,
    pub revision: cell_project::ProjectRevision,
    pub author_cursor: Option<cell_project::ProjectEditCursor>,
    pub options: HdrTextureOptions,
    pub target: HdrImportTarget,
    pub bytes: Vec<u8>,
}
#[derive(Default)]
pub(super) struct HdrImportState {
    retained: Option<Arc<RetainedHdrImport>>,
    active_cancel: Option<cell_storage::CancellationToken>,
}
pub(super) struct RetainedHdrImport {
    project: ProjectId,
    session: ProjectSessionHandle,
    job: ProjectHdrTextureImport,
    command: Option<cell_project::ProjectCommandId>,
    message: String,
    unknown_write: bool,
    witness: Option<HdrWitness>,
    author_cursor: Option<cell_project::ProjectEditCursor>,
}
pub(super) enum HdrReply {
    #[cfg(feature = "memory-authoring-test")]
    SessionCompleted(cell_project::ProjectSessionEditResult),
    Applied(cell_project::ProjectCommandResult),
    NotApplied(cell_project::ProjectCommandResult),
    Failed(HdrImportError),
    Retained {
        job: Box<ProjectHdrTextureImport>,
        command: Option<cell_project::ProjectCommandId>,
        message: String,
        unknown_write: bool,
        witness: Option<HdrWitness>,
        author_cursor: Option<cell_project::ProjectEditCursor>,
    },
}
pub(super) struct HdrTaskReply {
    project: ProjectId,
    session: ProjectSessionHandle,
    reply: HdrReply,
}
impl ProjectController {
    /// A reviewable plan is frozen once, before staging. Paths do not change during view frames.
    pub fn plan_hdr_texture_import(
        &self,
        project: ProjectId,
        destination: ProjectEntryRef,
        file: cell_project::ProjectImportFile,
    ) -> Result<HdrTextureImportRequest, ProjectControllerOutcome> {
        if self.has_pending_operation() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "请等待项目操作结束后导入HDR纹理",
            ));
        }
        if !self.has_project_write_access() {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::ReadOnly,
                "项目不可写",
            ));
        }
        if self.current_project_id() != Some(project) {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "HDR来源项目已变化",
            ));
        }
        if file.bytes.is_empty()
            || file.bytes.len() > 64 * 1024 * 1024
            || file.name.contains('/')
            || file.name.contains('\\')
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "请选择一个不超过64 MiB的HDR或EXR文件",
            ));
        }
        let (stem, extension) = file.name.rsplit_once('.').ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidRequest, "HDR来源缺少扩展名")
        })?;
        if !matches!(extension.to_ascii_lowercase().as_str(), "hdr" | "exr") {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "HDR纹理来源只接受HDR/EXR",
            ));
        }
        db::AssetPath::new(&file.name).map_err(|e| {
            scene_controller_error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
        })?;
        let entry = browser_entry(PROJECT_BROWSER_SOURCE_ID, entry_key(&destination));
        let actual = self.resolve_destination(Some(&entry))?;
        if actual != destination {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "HDR导入目录已变化",
            ));
        }
        let session = self.session.as_ref().expect("validated session");
        let snapshot = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        let catalog = session.current_catalog().map_err(scene_port_outcome)?;
        let final_snapshot = session
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?;
        if snapshot.project_id != project
            || catalog.project_id != project
            || final_snapshot.project_id != project
            || snapshot.generation != final_snapshot.generation
        {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::RevisionConflict,
                "HDR导入目录版本已变化",
            ));
        }
        let revision = cell_project::ProjectRevision::new(snapshot.generation);
        let stem = if stem.is_empty() { "HDR Texture" } else { stem };
        let prefix = match &destination {
            ProjectEntryRef::Project { .. } => None,
            ProjectEntryRef::Folder { path } => Some(path.as_str()),
            _ => {
                return Err(scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "HDR目标必须是目录",
                ));
            }
        };
        let mut paths = None;
        for index in 0..2048 {
            let label = if index == 0 {
                stem.to_owned()
            } else {
                format!("{stem} {}", index + 1)
            };
            let texture = db::AssetPath::new(format!("{label}.celltexture")).map_err(|e| {
                scene_controller_error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
            })?;
            let record = db::AssetPath::new(format!("{label}.cellimport")).map_err(|e| {
                scene_controller_error(ProjectSessionErrorCode::InvalidRequest, e.to_string())
            })?;
            let occupied = |path: &db::AssetPath| {
                let full = prefix.map_or_else(
                    || path.as_str().to_owned(),
                    |p| format!("{p}/{}", path.as_str()),
                );
                catalog
                    .assets
                    .values()
                    .any(|asset| asset.path.as_str() == full)
                    || snapshot.entries.iter().any(|entry| {
                        entry
                            .relative_path
                            .as_ref()
                            .is_some_and(|path| path.as_str() == full)
                    })
            };
            if !occupied(&texture) && !occupied(&record) {
                paths = Some((texture, record));
                break;
            }
        }
        let (texture_path, record_path) = paths.ok_or_else(|| {
            scene_controller_error(
                ProjectSessionErrorCode::BudgetExceeded,
                "HDR输出命名超过2048个候选预算",
            )
        })?;
        let source_id: cell_semantics::SemanticRequestId = cell_id::SystemIdGenerator.generate();
        let options = HdrTextureOptions::new(
            SourceIdentity {
                project_namespace: format!("{project}:hdr-source"),
                object: SourceObjectIdentity::Persistent {
                    id: source_id.to_string(),
                },
            },
            file.name,
        );
        Ok(HdrTextureImportRequest {
            project,
            revision,
            author_cursor: {
                #[cfg(feature = "memory-authoring-test")]
                {
                    if self.scene.authoring_mode == ProjectAuthoringMode::Session {
                        Some(
                            self.session
                                .as_ref()
                                .ok_or_else(|| {
                                    scene_controller_error(
                                        ProjectSessionErrorCode::NotFound,
                                        "未打开项目",
                                    )
                                })?
                                .edit_cursor()
                                .map_err(scene_port_outcome)?,
                        )
                    } else {
                        None
                    }
                }
                #[cfg(not(feature = "memory-authoring-test"))]
                {
                    None
                }
            },
            options,
            target: HdrImportTarget {
                destination,
                texture_path,
                record_path,
            },
            bytes: file.bytes,
        })
    }
    pub fn import_selected_hdr_texture(
        &mut self,
        mut selected: crate::image_file_picker::SelectedImages,
    ) -> ProjectControllerOutcome {
        if selected.files.len() != 1 {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "HDR纹理导入一次只接受一个来源",
            );
        }
        match self.plan_hdr_texture_import(
            selected.project,
            selected.destination,
            selected.files.remove(0),
        ) {
            Ok(request) => self.import_hdr_texture_request(request),
            Err(outcome) => outcome,
        }
    }
    /// Same capability used by the picker and by non-window authoring callers.
    pub fn import_hdr_texture_request(
        &mut self,
        request: HdrTextureImportRequest,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(ProjectSessionErrorCode::Busy, "项目操作尚未结束");
        }
        if self.hdr_imports.retained.is_some() {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "先前HDR导入结果/清理尚未核实，保留原句柄；不能盲目重试",
            );
        }
        if !self.has_project_write_access() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let Some(session) = self.session.clone() else {
            return scene_controller_error(ProjectSessionErrorCode::NotFound, "未打开项目");
        };
        if session.manifest().project_id != request.project {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "HDR请求不属于当前项目",
            );
        }
        let project = request.project;
        let context = OperationContext::default();
        self.hdr_imports.active_cancel = Some(context.cancellation.clone());
        let outcome = self.dispatch_task(
            move || async move {
                let reply = run_hdr_import(&session, request, context).await;
                ProjectTaskEvent::HdrImportCompleted(Box::new(HdrTaskReply {
                    project,
                    session,
                    reply,
                }))
            },
            "正在导入HDR纹理与来源记录…".into(),
        );
        if outcome.error_code.is_some() {
            self.hdr_imports.active_cancel = None;
        }
        outcome
    }

    pub(super) fn finish_hdr_import(&mut self, result: HdrTaskReply) -> ProjectControllerOutcome {
        self.hdr_imports.active_cancel = None;
        if self.current_project_id() != Some(result.project)
            && matches!(&result.reply, HdrReply::Applied(_))
        {
            return outcome(format!(
                "原项目 {} 的HDR纹理与来源记录已成功发布",
                result.project
            ));
        }
        match result.reply {
            #[cfg(feature = "memory-authoring-test")]
            HdrReply::SessionCompleted(accepted) => {
                self.apply_task_event(ProjectTaskEvent::SessionHistoryCompleted {
                    project: result.project,
                    session: result.session,
                    label: "导入HDR纹理与来源记录".into(),
                    result: Ok(accepted),
                    blueprint: None,
                    scene_selection: None,
                    effects: Default::default(),
                })
            }
            HdrReply::Applied(applied) => {
                self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                    result: applied,
                    label: "导入HDR纹理与来源记录".into(),
                    effects: Default::default(),
                })
            }
            HdrReply::NotApplied(result) => {
                self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                    result,
                    label: "导入HDR纹理与来源记录".into(),
                    effects: Default::default(),
                })
            }
            HdrReply::Failed(error) => match error {
                HdrImportError::Session(error) => scene_port_outcome(error),
                other => controller_error(ProjectControllerErrorCode::Import, other.to_string()),
            },
            HdrReply::Retained {
                job,
                command,
                message,
                unknown_write,
                witness,
                author_cursor,
            } => {
                self.hdr_imports.retained = Some(Arc::new(RetainedHdrImport {
                    project: result.project,
                    session: result.session,
                    job: *job,
                    command,
                    message: message.clone(),
                    unknown_write,
                    witness,
                    author_cursor,
                }));
                scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    self.hdr_import_recovery_status().unwrap_or(message),
                )
            }
        }
    }
    /// Explicit recovery intent. Opens only the witnessed project read-only; no reload or replay.
    pub fn reopen_hdr_import_read_only(
        &mut self,
        selection: ProjectSelection,
    ) -> ProjectControllerOutcome {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = selection;
            return scene_controller_error(
                ProjectSessionErrorCode::Unsupported,
                "Web provider尚无只读重开能力；保留恢复owner",
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.has_pending_operation() {
                return scene_controller_error(
                    ProjectSessionErrorCode::Busy,
                    "等待当前项目任务结束",
                );
            }
            let Some(owner) = self.hdr_imports.retained.clone() else {
                return outcome("没有需要恢复的HDR导入owner");
            };
            match owner.session.has_unsaved_author_changes() {
                Ok(false) => {}
                Ok(true) => {
                    return scene_controller_error(
                        ProjectSessionErrorCode::RecoveryRequired,
                        "原会话有未保存作者修改，保留owner，不只读重开",
                    );
                }
                Err(error) => return scene_port_outcome(error),
            }
            let ProjectSelection::NativePath(path) = selection else {
                return scene_controller_error(
                    ProjectSessionErrorCode::InvalidTarget,
                    "需要原项目本机路径",
                );
            };
            let Some(provider) = self.provider.clone() else {
                return outcome("项目存储服务未就绪");
            };
            self.dispatch_task(
                move || async move {
                    match provider
                        .open_project_readonly_recovery(
                            ProjectLocator::DesktopPath(path.into()),
                            owner.project,
                        )
                        .await
                    {
                        Ok(session) if session.manifest().project_id == owner.project => {
                            ProjectTaskEvent::ProjectOpened {
                                label: "已显式只读重开HDR导入项目；新会话无原Undo历史，原owner仍保留，请核实结果"
                                    .into(),
                                session,
                                projects: Vec::new(),
                                browser_state: None,
                                scene_tool_state: None,
                                scene_tool_warning: None,
                            }
                        }
                        Ok(_) => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                            ProjectSessionPortError::new(
                                ProjectSessionErrorCode::InvalidTarget,
                                "read-only HDR reopen",
                                "选择的项目不属于原导入见证",
                            ),
                        )),
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                    }
                },
                "正在显式只读重开HDR导入项目（新会话无原Undo历史）…".into(),
            )
        }
    }
    /// Explicit original-writer recovery. This intent acknowledges reset of saved Undo/Redo.
    pub fn recover_hdr_publication_and_reset_history(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待当前项目任务结束后恢复HDR发布",
            );
        }
        let Some(owner) = self.hdr_imports.retained.clone() else {
            return outcome("没有待恢复HDR导入owner");
        };
        if self.current_project_id() != Some(owner.project)
            || owner.session.manifest().project_id != owner.project
        {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择原HDR项目；不会跨项目恢复",
            );
        }
        if !owner.unknown_write {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidRequest,
                "明确未发布的暂存请使用核实/清理，不重置撤销历史",
            );
        }
        if owner.author_cursor.is_some() {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "HDR会话接受结果未知，保留原作者会话与命令见证；不能用持久发布恢复重置其历史",
            );
        }
        match owner.session.has_unsaved_author_changes() {
            Ok(false) => {}
            Ok(true) => {
                return scene_controller_error(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "原项目仍有未保存作者修改，保留owner，不恢复或重置历史",
                );
            }
            Err(error) => return scene_port_outcome(error),
        }
        let context = OperationContext::default().with_budget(128 * 1024 * 1024);
        self.hdr_imports.active_cancel = Some(context.cancellation.clone());
        let outcome = self.dispatch_task(
            move || async move {
                let read_session = owner.session.clone();
                let recovered = if context.cancellation.is_cancelled() {
                    Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Cancelled,
                        "recover HDR publication",
                        "恢复意图已取消",
                    ))
                } else {
                    read_session
                        .recover_failed_publication_and_reset_history(owner.job.revision())
                        .await
                };
                let history_reset = recovered.is_ok();
                let result = match recovered {
                    Ok(()) => recovery::verify(&owner, &read_session, &context).await,
                    Err(error) => Err(error),
                };
                ProjectTaskEvent::HdrImportVerified(Box::new(HdrVerificationReply {
                    owner,
                    read_session,
                    result,
                    history_reset,
                }))
            },
            "正在原写会话恢复HDR发布；成功将重置已保存Undo/Redo，不重放导入…".into(),
        );
        if outcome.error_code.is_some() {
            self.hdr_imports.active_cancel = None;
        }
        outcome
    }
    /// Explicit read-only outcome verification on the original session. No replay/reload.
    pub fn verify_hdr_import_result(&mut self) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "等待当前项目任务结束后核实HDR结果",
            );
        }
        let Some(owner) = self.hdr_imports.retained.clone() else {
            return outcome("没有需要核实的HDR导入结果");
        };
        if self.current_project_id() != Some(owner.project) {
            return scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "请先选择原HDR项目；不会跨项目核实",
            );
        }
        let read_session = self
            .session
            .clone()
            .filter(|session| session.manifest().project_id == owner.project)
            .unwrap_or_else(|| owner.session.clone());
        let context = OperationContext::default().with_budget(128 * 1024 * 1024);
        self.hdr_imports.active_cancel = Some(context.cancellation.clone());
        let outcome = self.dispatch_task(
            move || async move {
                let result = recovery::verify(&owner, &read_session, &context).await;
                ProjectTaskEvent::HdrImportVerified(Box::new(HdrVerificationReply {
                    owner,
                    read_session,
                    result,
                    history_reset: false,
                }))
            },
            "正在核实HDR确切输出/来源见证（不会重载或重放）…".into(),
        );
        if outcome.error_code.is_some() {
            self.hdr_imports.active_cancel = None;
        }
        outcome
    }
    pub(super) fn finish_hdr_verification(
        &mut self,
        reply: HdrVerificationReply,
    ) -> ProjectControllerOutcome {
        let history_reset = reply.history_reset;
        let current_writer = self.session.as_ref().is_some_and(|session| {
            std::ptr::addr_eq(session.as_ref(), reply.owner.session.as_ref())
        });
        let mut outcome = self.finish_hdr_verification_inner(reply);
        if history_reset {
            if current_writer {
                // Recovery can install a different validated Head even when verification fails.
                // Retire view projections and retry read caches; never leave old author data live.
                self.invalidate_material_author_projection();
                self.invalidate_scene_snapshot();
                self.invalidate_ui_snapshot();
                self.clear_material_preview();
                self.clear_model_preview();
                self.images.clear_failures();
                self.asset_thumbnails.clear_failures();
                self.refresh();
                outcome.model_changed = true;
            }
            outcome.status = format!(
                "原写会话发布恢复已完成，已保存Undo/Redo已重置；{}",
                outcome.status
            );
        }
        outcome
    }
    fn finish_hdr_verification_inner(
        &mut self,
        reply: HdrVerificationReply,
    ) -> ProjectControllerOutcome {
        self.hdr_imports.active_cancel = None;
        if !self
            .hdr_imports
            .retained
            .as_ref()
            .is_some_and(|owner| Arc::ptr_eq(owner, &reply.owner))
        {
            return scene_controller_error(
                ProjectSessionErrorCode::RecoveryRequired,
                "HDR恢复owner已变化，未释放其它导入的句柄",
            );
        }
        match reply.result {
            Err(error) => scene_port_outcome(error),
            Ok(HdrVerified::Published(revision)) => {
                let check = reply
                    .owner
                    .witness
                    .as_ref()
                    .ok_or_else(|| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RecoveryRequired,
                            "verify HDR outcome",
                            "缺完整发布见证",
                        )
                    })
                    .and_then(|witness| {
                        recovery::catalog_membership(&reply.owner, witness, &reply.read_session)
                    });
                match check {
                    Ok(current) if current == revision => {}
                    Ok(_) => {
                        return scene_controller_error(
                            ProjectSessionErrorCode::RecoveryRequired,
                            "核实回执到达前原项目版本变化，保留owner",
                        );
                    }
                    Err(error) => return scene_port_outcome(error),
                }
                self.hdr_imports.retained = None;
                if self.session.as_ref().is_some_and(|session| {
                    std::ptr::addr_eq(session.as_ref(), reply.read_session.as_ref())
                }) {
                    self.document_revision = Some(revision);
                    self.refresh();
                }
                ProjectControllerOutcome {
                    status: if reply.history_reset {"HDR确切输出/来源已核实，释放owner，未重放导入"}else if std::ptr::addr_eq(reply.owner.session.as_ref(),reply.read_session.as_ref()) {"已核实HDR确切输出/来源已发布，释放恢复owner；未重载或清除历史"}else{"已核实显式重开会话中的HDR确切输出/来源；释放原恢复owner，原会话Undo历史随其退役"}.into(),
                    model_changed: self.current_project_id() == Some(reply.owner.project),
                    ..Default::default()
                }
            }
            Ok(HdrVerified::Cleaned) => {
                self.hdr_imports.retained = None;
                outcome("已清理明确未发布的HDR暂存，释放owner；作者数据与历史未修改")
            }
            Ok(HdrVerified::NotPublished) => {
                self.hdr_imports.retained = None;
                outcome(
                    "Project已确认原完整Head未推进且意图全部settled，HDR未发布；退休原暂存并释放owner，未重放作者命令",
                )
            }
        }
    }
    /// Signal cancellation; the original task/run is still drained, never dropped.
    pub fn cancel_hdr_texture_import(&self) -> bool {
        if let Some(token) = &self.hdr_imports.active_cancel {
            token.cancel();
            true
        } else {
            false
        }
    }
    pub fn has_hdr_import_recovery(&self) -> bool {
        self.hdr_imports.retained.is_some()
    }
    pub fn hdr_import_recovery_status(&self) -> Option<String> {
        self.hdr_imports.retained.as_ref().map(|value| {
            format!(
                "Project {} · Command {:?} · unknown={} · {} · Session {} · Frozen Revision {} · Texture {} · Record {}",
                value.project,
                value.command,
                value.unknown_write,
                value.message,
                value.session.manifest().project_id,
                value.job.revision().value(),
                value.job.target().texture_path.as_str(),
                value.job.target().record_path.as_str()
            )
        })
    }
}
async fn run_hdr_import(
    session: &ProjectSessionHandle,
    request: HdrTextureImportRequest,
    context: OperationContext,
) -> HdrReply {
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = request.author_cursor {
        match session.edit_cursor() {
            Ok(current) if current == cursor => {}
            Ok(_) => {
                return HdrReply::Failed(HdrImportError::Session(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RevisionConflict,
                    "import HDR Texture",
                    "HDR计划的作者游标已变化，未重新绑定基线",
                )));
            }
            Err(error) => return HdrReply::Failed(HdrImportError::Session(error)),
        }
    }
    let max_output_blocks = request.options.limits.max_output_blocks;
    let source_identity = request.options.source.clone();
    let source_sha = db::BlobId::for_bytes(&request.bytes);
    let source_len = request.bytes.len() as u64;
    let job = match ProjectHdrTextureImport::begin(
        session.as_ref(),
        request.options,
        request.target,
        request.revision,
        context,
    )
    .await
    {
        Ok(job) => job,
        Err(error) => return HdrReply::Failed(error),
    };
    let command = match job.prepare(session.as_ref(), &request.bytes).await {
        Ok(command) => command,
        Err(HdrImportError::Cleanup { error, cleanup }) => {
            return HdrReply::Retained {
                job: Box::new(job),
                command: None,
                message: format!("{error}; HDR暂存清理失败：{cleanup}"),
                unknown_write: false,
                witness: None,
                author_cursor: request.author_cursor,
            };
        }
        Err(error) => return HdrReply::Failed(error),
    };
    let command_id = command.preview().command_id;
    let witness = HdrWitness::from_preview(
        command.preview(),
        source_identity,
        source_sha,
        source_len,
        max_output_blocks,
    );
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = request.author_cursor {
        return match session.accept_prepared_session_edit(command, cursor).await {
            Ok(accepted)
                if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                HdrReply::SessionCompleted(accepted)
            }
            Ok(rejected)
                if rejected.diagnostics.iter().any(|diagnostic| {
                    matches!(
                        diagnostic.code,
                        ProjectErrorCode::RecoveryRequired | ProjectErrorCode::FaultedSession
                    )
                }) =>
            {
                HdrReply::Retained {
                    job: Box::new(job),
                    command: Some(command_id),
                    message: "HDR会话接受结果需要恢复，保留原作者会话、命令与暂存；未取消或重试"
                        .into(),
                    unknown_write: true,
                    witness,
                    author_cursor: Some(cursor),
                }
            }
            Ok(rejected) => match job.cancel(session.as_ref()).await {
                Ok(()) => HdrReply::SessionCompleted(rejected),
                Err(error) => HdrReply::Retained {
                    job: Box::new(job),
                    command: Some(command_id),
                    message: format!("HDR未被会话接受，暂存清理失败：{error}"),
                    unknown_write: false,
                    witness,
                    author_cursor: Some(cursor),
                },
            },
            Err(error) => HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!(
                    "HDR会话接受结果未知：{error}；保留原作者会话、命令与暂存，未取消或重试"
                ),
                unknown_write: true,
                witness,
                author_cursor: Some(cursor),
            },
        };
    }
    let result = session.apply_prepared(command).await;
    finish_hdr_apply(session, job, command_id, witness, result).await
}
async fn finish_hdr_apply(
    session: &ProjectSessionHandle,
    job: ProjectHdrTextureImport,
    command_id: cell_project::ProjectCommandId,
    witness: Option<HdrWitness>,
    result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
) -> HdrReply {
    match result {
        Ok(applied) if applied.status == ProjectCommandStatus::Applied => {
            HdrReply::Applied(applied)
        }
        Ok(rejected) if recovery::apply_requires_recovery(session.as_ref(), &rejected) => {
            HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!(
                    "HDR结果需要恢复（{:?}），不能据此认定未发布；保留原暂存与确切输出见证",
                    rejected.status
                ),
                unknown_write: true,
                witness,
                author_cursor: None,
            }
        }
        Ok(rejected) => match job.cancel(session.as_ref()).await {
            Ok(()) => HdrReply::NotApplied(rejected),
            Err(error) => HdrReply::Retained {
                job: Box::new(job),
                command: Some(command_id),
                message: format!("HDR未发布（{:?}），暂存清理失败：{error}", rejected.status),
                unknown_write: false,
                witness,
                author_cursor: None,
            },
        },
        // Publication may already be durable. Keep the original owner and receipt identity;
        // neither cancellation nor replay is justified by a transport/provider error.
        Err(error) => HdrReply::Retained {
            job: Box::new(job),
            command: Some(command_id),
            message: format!(
                "HDR发布结果未知：{error}；保留命令{command_id}和暂存恢复证据，未取消或重试"
            ),
            unknown_write: true,
            witness,
            author_cursor: None,
        },
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn hdr_unknown_reply_retains_original_owner_and_blocks_blind_hdr_retry() {
        pollster::block_on(async {
            let (_dir, mut controller) = super::super::tests::controller_fixture("HdrUnknownApp");
            let project = controller.current_project_id().unwrap();
            let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
            bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "Studio.hdr".into(),
                        bytes: bytes.clone(),
                    },
                )
                .unwrap();
            let session = controller.session.clone().unwrap();
            let max_output_blocks = request.options.limits.max_output_blocks;
            let source_identity = request.options.source.clone();
            let job = ProjectHdrTextureImport::begin(
                session.as_ref(),
                request.options,
                request.target,
                request.revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
            let command = plan.preview().command_id;
            let witness = HdrWitness::from_preview(
                plan.preview(),
                source_identity,
                db::BlobId::for_bytes(&request.bytes),
                request.bytes.len() as u64,
                max_output_blocks,
            );
            let applied = session.apply_prepared(plan).await.unwrap();
            assert_eq!(applied.status, ProjectCommandStatus::Applied);
            // Only the notification is injected as lost; publication/record/source are real Project writes.
            let outcome = controller.finish_hdr_import(HdrTaskReply {
                project,
                session: session.clone(),
                reply: HdrReply::Retained {
                    job: Box::new(job),
                    command: Some(command),
                    message: "injected lost reply after real apply".into(),
                    unknown_write: true,
                    witness,
                    author_cursor: None,
                },
            });
            assert!(outcome.error_code.is_some());
            assert!(controller.has_hdr_import_recovery());
            assert!(
                controller
                    .hdr_import_recovery_status()
                    .unwrap()
                    .contains(&command.to_string())
            );
            assert_eq!(session.current_catalog().unwrap().assets.len(), 2);
            let before = session.history_state().unwrap();
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "Studio.hdr".into(),
                        bytes,
                    },
                )
                .unwrap();
            assert!(
                controller
                    .import_hdr_texture_request(request)
                    .error_code
                    .is_some()
            );
            assert_eq!(session.history_state().unwrap(), before);
            assert!(
                controller
                    .hdr_imports
                    .retained
                    .as_ref()
                    .unwrap()
                    .unknown_write
            );
        })
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
mod recovery_tests {
    use super::*;
    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn hdr_unknown_session_acceptance_cannot_use_durable_absence_to_retire_its_owner() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrUnknownAuthor");
            let project = controller.current_project_id().unwrap();
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "Unknown.hdr".into(),
                        bytes: bytes(),
                    },
                )
                .unwrap();
            let session = controller.session.clone().unwrap();
            let cursor = session.edit_cursor().unwrap();
            let job = ProjectHdrTextureImport::begin(
                session.as_ref(),
                request.options,
                request.target,
                request.revision,
                OperationContext::default(),
            )
            .await
            .unwrap();
            let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
            let accepted = session
                .accept_prepared_session_edit(plan, cursor)
                .await
                .unwrap();
            assert_eq!(
                accepted.status,
                cell_project::ProjectSessionEditStatus::AcceptedInSession
            );
            let owner = Arc::new(RetainedHdrImport {
                project,
                session,
                job,
                command: Some(accepted.command_id),
                unknown_write: true,
                author_cursor: Some(cursor),
                message: "injected lost acceptance notification".into(),
                witness: None,
            });
            controller.hdr_imports.retained = Some(owner.clone());
            let history = owner.session.history_state().unwrap();
            let outcome = controller.verify_hdr_import_result();
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(replies.iter().any(|r| r.error_code.is_some()));
            assert!(controller.has_hdr_import_recovery());
            assert_eq!(owner.session.history_state().unwrap(), history);
            assert_eq!(owner.session.edit_cursor().unwrap(), accepted.to);
            assert_eq!(owner.session.current_catalog().unwrap().assets.len(), 2);
        });
    }
    struct RecoveryCallback {
        completed: std::sync::atomic::AtomicBool,
        calls: std::sync::atomic::AtomicUsize,
        deny: std::sync::atomic::AtomicBool,
        expected: cell_project::ProjectRevision,
    }
    struct RecoveryReadPort {
        inner: ProjectSessionHandle,
        fault: bool,
        deny: bool,
        callback: Option<Arc<RecoveryCallback>>,
    }
    impl cell_project::ProjectSessionQueryPort for RecoveryReadPort {
        fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
            self.inner.access_mode()
        }
        #[cfg(feature = "memory-authoring-test")]
        fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
            self.inner.edit_cursor()
        }
        #[cfg(feature = "memory-authoring-test")]
        fn author_cursor(
            &self,
        ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
            self.inner.author_cursor()
        }
        #[cfg(feature = "memory-authoring-test")]
        fn session_is_fully_published(
            &self,
            project: ProjectId,
            cursor: cell_project::ProjectEditCursor,
        ) -> Result<bool, ProjectSessionPortError> {
            self.inner.session_is_fully_published(project, cursor)
        }
        fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
            self.inner.has_unsaved_author_changes()
        }
        fn read_resource_blob(
            &self,
            request: cell_project::ProjectResourceBlobRequest,
            context: OperationContext,
        ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
            self.inner.read_resource_blob(request, context)
        }
        fn manifest(&self) -> &db::ProjectManifest {
            self.inner.manifest()
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
            if self.fault
                && self
                    .callback
                    .as_ref()
                    .is_none_or(|callback| !callback.completed.load(Ordering::Acquire))
            {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RecoveryRequired,
                    "injected old fault",
                    "explicit reopen required",
                ))
            } else {
                self.inner.current_explorer_snapshot()
            }
        }
        fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
            self.inner.current_catalog()
        }
        fn history_state(
            &self,
        ) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
            self.inner.history_state()
        }
        fn authorize_asset_views(
            &self,
            p: ProjectId,
            a: &[db::AssetId],
            r: cell_project::ProjectRevision,
        ) -> Result<(), ProjectSessionPortError> {
            if self.deny
                || self
                    .callback
                    .as_ref()
                    .is_some_and(|callback| callback.deny.load(Ordering::Acquire))
            {
                Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "injected authorization",
                    "denied",
                ))
            } else {
                self.inner.authorize_asset_views(p, a, r)
            }
        }
    }
    impl cell_project::ProjectSessionAdapterPort for RecoveryReadPort {
        fn register_domain_adapter(
            &self,
            a: Arc<dyn cell_project::ProjectDomainAdapter>,
        ) -> Result<(), ProjectSessionPortError> {
            self.inner.register_domain_adapter(a)
        }
        fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
            self.inner.registered_domain_adapter_count()
        }
        fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
            self.inner.registered_domain_names()
        }
    }
    impl cell_project::ProjectSessionCommandPort for RecoveryReadPort {
        fn retire_import_if_not_published<'a>(
            &'a self,
            run: &'a cell_project::ImportRun,
            context: OperationContext,
        ) -> cell_project::ProjectSessionFuture<'a, bool> {
            self.inner.retire_import_if_not_published(run, context)
        }
        fn execute_command<'a>(
            &'a self,
            c: ProjectCommand,
            l: String,
        ) -> cell_project::ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
            self.inner.execute_command(c, l)
        }
    }
    impl cell_project::ProjectSessionExternalPort for RecoveryReadPort {
        fn recover_failed_publication_and_reset_history(
            &self,
            revision: cell_project::ProjectRevision,
        ) -> cell_project::ProjectSessionFuture<'_, ()> {
            Box::pin(async move {
                if self.deny
                    || self
                        .callback
                        .as_ref()
                        .is_some_and(|callback| callback.deny.load(Ordering::Acquire))
                {
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::PermissionDenied,
                        "injected original writer recovery",
                        "denied",
                    ));
                }
                let Some(callback) = self.callback.as_ref() else {
                    return self
                        .inner
                        .recover_failed_publication_and_reset_history(revision)
                        .await;
                };
                assert_eq!(
                    revision, callback.expected,
                    "App must use frozen original writer baseline"
                );
                assert!(!self.inner.has_unsaved_author_changes()?);
                callback.calls.fetch_add(1, Ordering::AcqRel);
                callback.completed.store(true, Ordering::Release);
                Ok(())
            })
        }
        fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
            Box::pin(async { panic!("verification must not reload") })
        }
    }
    fn bytes() -> Vec<u8> {
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
        bytes
    }
    async fn retained(controller: &mut ProjectController, publish: bool) -> Arc<RetainedHdrImport> {
        retained_source(controller, publish, bytes(), None).await
    }
    async fn retained_source(
        controller: &mut ProjectController,
        publish: bool,
        source_bytes: Vec<u8>,
        block_bytes: Option<usize>,
    ) -> Arc<RetainedHdrImport> {
        let project = controller.current_project_id().unwrap();
        let mut request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Recover.hdr".into(),
                    bytes: source_bytes.clone(),
                },
            )
            .unwrap();
        if let Some(block_bytes) = block_bytes {
            request.options.limits.block_bytes = block_bytes;
        }
        let max_output_blocks = request.options.limits.max_output_blocks;
        let source = request.options.source.clone();
        let session = controller.session.clone().unwrap();
        let job = ProjectHdrTextureImport::begin(
            session.as_ref(),
            request.options,
            request.target,
            request.revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
        let command = plan.preview().command_id;
        let witness = HdrWitness::from_preview(
            plan.preview(),
            source,
            db::BlobId::for_bytes(&source_bytes),
            source_bytes.len() as u64,
            max_output_blocks,
        );
        if publish {
            assert_eq!(
                session.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        let owner = Arc::new(RetainedHdrImport {
            project,
            session,
            job,
            command: Some(command),
            message: "injected notification loss".into(),
            unknown_write: publish,
            witness,
            author_cursor: None,
        });
        controller.hdr_imports.retained = Some(owner.clone());
        owner
    }
    #[test]
    fn hdr_recovery_published_exact_outputs_release_owner_without_resetting_history() {
        pollster::block_on(async {
            let (_dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverExact");
            let owner = retained(&mut controller, true).await;
            let before = owner.session.history_state().unwrap();
            let outcome = controller.verify_hdr_import_result();
            let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                results.iter().all(|r| r.error_code.is_none()),
                "{results:?}"
            );
            assert!(!controller.has_hdr_import_recovery());
            assert_eq!(owner.session.history_state().unwrap(), before);
            let project = controller.current_project_id().unwrap();
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "Recover.hdr".into(),
                        bytes: bytes(),
                    },
                )
                .unwrap();
            let outcome = controller.import_hdr_texture_request(request);
            assert!(
                super::super::tests::drain_scene_tasks(&mut controller, outcome)
                    .iter()
                    .all(|r| r.error_code.is_none())
            );
        })
    }
    #[test]
    fn hdr_recovery_definite_cleanup_releases_owner_and_never_modifies_author() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRecoverCleanup");
            let owner = retained(&mut controller, false).await;
            let before = owner.session.history_state().unwrap();
            let outcome = controller.verify_hdr_import_result();
            assert!(
                super::super::tests::drain_scene_tasks(&mut controller, outcome)
                    .iter()
                    .all(|r| r.error_code.is_none())
            );
            assert!(!controller.has_hdr_import_recovery());
            assert_eq!(owner.session.history_state().unwrap(), before);
            assert!(owner.session.current_catalog().unwrap().assets.is_empty());
        })
    }
    #[test]
    fn hdr_recovery_dirty_and_wrong_same_path_identity_keep_owner_conservatively() {
        pollster::block_on(async {
            let (_dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverDirty");
            let owner = retained(&mut controller, true).await;
            let mut wrong = owner.witness.as_ref().unwrap().clone();
            wrong.texture.asset = cell_id::SystemIdGenerator.generate();
            assert!(recovery::catalog_membership(&owner, &wrong, &owner.session).is_err());
            let project = owner.project;
            let material = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Material(
                cell_3d::asset::MaterialAsset {
                    model: cell_3d::asset::MaterialModel::Pbr {
                        base_color: [1.; 4],
                        metallic: 0.,
                        roughness: 0.5,
                        emissive: [0.; 3],
                        normal_scale: 1.,
                        occlusion_strength: 1.,
                        extensions: Default::default(),
                    },
                    alpha: cell_3d::asset::AlphaMode::Opaque,
                    double_sided: false,
                    textures: vec![],
                },
            ));
            owner
                .session
                .execute_command(
                    ProjectCommand::ImportFiles {
                        destination: ProjectEntryRef::Project { id: project },
                        files: vec![cell_project::ProjectImportFile {
                            name: "Dirty.cellmaterial".into(),
                            bytes: material.encode().unwrap(),
                        }],
                    },
                    "创建待编辑材质".into(),
                )
                .await
                .unwrap();
            let catalog = owner.session.current_catalog().unwrap();
            let asset = catalog
                .assets
                .values()
                .find(|asset| asset.kind == db::AssetKind::Material)
                .unwrap()
                .id;
            let revision = cell_project::ProjectRevision::new(
                owner
                    .session
                    .current_explorer_snapshot()
                    .unwrap()
                    .generation,
            );
            let author = owner
                .session
                .read_author_document(
                    cell_project::ProjectAuthorDocumentRequest {
                        project,
                        asset,
                        expected_project_revision: revision,
                        max_bytes: 1024 * 1024,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let request = asset_preview::material_inspector::MaterialApplyRequest {
                version: asset_preview::material_inspector::MaterialAuthorVersion {
                    project,
                    asset,
                    project_revision: revision,
                    author_revision: author.document.revision,
                },
                target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
                parameters: cell_3d::asset::PbrBaseParameters {
                    base_color: [1.; 4],
                    metallic: 0.,
                    roughness: 0.2,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                },
            };
            let plan = request
                .prepare(
                    owner.session.as_ref(),
                    cell_id::SystemIdGenerator.generate(),
                    "未保存作者修改".into(),
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            owner.session.apply_prepared(plan).await.unwrap();
            let before = owner.session.history_state().unwrap();
            let error = recovery::verify(
                &owner,
                &owner.session,
                &OperationContext::default().with_budget(128 * 1024 * 1024),
            )
            .await
            .err()
            .expect("dirty must preserve original owner");
            assert!(error.to_string().contains("未保存"));
            let recovery = controller.recover_hdr_publication_and_reset_history();
            assert_eq!(
                recovery.error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
            assert!(!controller.has_pending_operation());
            assert_eq!(owner.session.history_state().unwrap(), before);
            assert!(controller.has_hdr_import_recovery());
            owner
                .session
                .execute_command(ProjectCommand::SaveAll, "显式保存作者修改".into())
                .await
                .unwrap();
            let saved_history = owner.session.history_state().unwrap();
            assert!(saved_history.can_undo);
            assert!(!owner.session.has_unsaved_author_changes().unwrap());
            let outcome = controller.verify_hdr_import_result();
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                replies.iter().all(|r| r.error_code.is_none()),
                "{replies:?}"
            );
            assert_eq!(owner.session.history_state().unwrap(), saved_history);
            assert!(!controller.has_hdr_import_recovery());
        })
    }
    #[test]
    fn hdr_recovery_missing_outputs_cancel_and_explicit_reopen_are_conservative() {
        pollster::block_on(async {
            let (dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverReopen");
            let owner = retained(&mut controller, false).await;
            owner
                .session
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project { id: owner.project },
                        name: "HeadMoved".into(),
                    },
                    "推进完整Head".into(),
                )
                .await
                .unwrap();
            controller.hdr_imports.retained = None;
            let owner = Arc::try_unwrap(owner).ok().unwrap();
            let mut owner = RetainedHdrImport {
                unknown_write: true,
                ..owner
            };
            let error = recovery::verify(&owner, &owner.session, &OperationContext::default())
                .await
                .err()
                .unwrap();
            assert!(
                matches!(
                    error.code(),
                    ProjectSessionErrorCode::NotFound | ProjectSessionErrorCode::RecoveryRequired
                ),
                "{error}"
            );
            assert!(owner.session.current_catalog().unwrap().assets.is_empty());
            owner.witness = None;
            assert!(
                recovery::verify(&owner, &owner.session, &OperationContext::default())
                    .await
                    .is_err()
            );
            owner.job.cancel(owner.session.as_ref()).await.unwrap();
            let owner = retained(&mut controller, true).await;
            let context = OperationContext::default();
            context.cancellation.cancel();
            assert!(
                recovery::verify(&owner, &owner.session, &context)
                    .await
                    .is_err()
            );
            assert!(controller.has_hdr_import_recovery());
            let denied: ProjectSessionHandle = Arc::new(RecoveryReadPort {
                inner: owner.session.clone(),
                fault: false,
                deny: true,
                callback: None,
            });
            assert_eq!(
                recovery::catalog_membership(&owner, owner.witness.as_ref().unwrap(), &denied)
                    .unwrap_err()
                    .code(),
                ProjectSessionErrorCode::PermissionDenied
            );
            let faulty: ProjectSessionHandle = Arc::new(RecoveryReadPort {
                inner: owner.session.clone(),
                fault: true,
                deny: false,
                callback: None,
            });
            controller.hdr_imports.retained = None;
            let owner = Arc::try_unwrap(owner).ok().unwrap();
            let owner = Arc::new(RetainedHdrImport {
                session: faulty,
                ..owner
            });
            assert!(
                recovery::catalog_membership(
                    &owner,
                    owner.witness.as_ref().unwrap(),
                    &owner.session
                )
                .is_err()
            );
            controller.hdr_imports.retained = Some(owner.clone());
            let commands = crate::command::CellEditorCommandRegistry::new();
            use crate::command::{
                CellEditorCommand, CellEditorCommandContext, CellEditorCommandExecution,
                ProjectSelectionPurpose,
            };
            assert!(matches!(
                commands.execute(
                    CellEditorCommand::ReopenHdrReadOnly,
                    CellEditorCommandContext::default(),
                    &mut controller
                ),
                CellEditorCommandExecution::NeedsProjectSelection(ProjectSelectionPurpose::Open)
            ));
            let context = CellEditorCommandContext {
                open_project: Some(ProjectSelection::NativePath(
                    dir.path()
                        .join("HdrRecoverReopen.cell")
                        .to_string_lossy()
                        .into_owned(),
                )),
                ..Default::default()
            };
            let CellEditorCommandExecution::Completed(outcome) = commands.execute(
                CellEditorCommand::ReopenHdrReadOnly,
                context,
                &mut controller,
            ) else {
                panic!("explicit selected project must open")
            };
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                replies.iter().all(|r| r.error_code.is_none()),
                "{replies:?}"
            );
            assert_eq!(
                controller.session.as_ref().unwrap().access_mode().unwrap(),
                ProjectAccessMode::ReadOnly
            );
            assert!(!Arc::ptr_eq(
                &owner.session,
                controller.session.as_ref().unwrap()
            ));
            let outcome = controller.verify_hdr_import_result();
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                replies.iter().all(|r| r.error_code.is_none()),
                "{replies:?}"
            );
            assert!(!controller.has_hdr_import_recovery());
            drop(owner);
            drop(denied);
            let outcome = controller.open_project(ProjectSelection::NativePath(
                dir.path()
                    .join("HdrRecoverReopen.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                replies.iter().all(|r| r.error_code.is_none()),
                "{replies:?}"
            );
            assert_eq!(
                controller.session.as_ref().unwrap().access_mode().unwrap(),
                ProjectAccessMode::Writable
            );
            let project = controller.current_project_id().unwrap();
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "AfterRecover.hdr".into(),
                        bytes: bytes(),
                    },
                )
                .unwrap();
            let outcome = controller.import_hdr_texture_request(request);
            assert!(
                super::super::tests::drain_scene_tasks(&mut controller, outcome)
                    .iter()
                    .all(|r| r.error_code.is_none())
            );
        })
    }
    #[test]
    fn hdr_recovery_explicit_writer_menu_calls_original_port_once_then_consumes_verification() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRecoverWriterMenu");
            let owner = retained(&mut controller, true).await;
            controller.hdr_imports.retained = None;
            let owner = Arc::try_unwrap(owner).ok().unwrap();
            let callback = Arc::new(RecoveryCallback {
                completed: std::sync::atomic::AtomicBool::new(false),
                calls: std::sync::atomic::AtomicUsize::new(0),
                deny: std::sync::atomic::AtomicBool::new(true),
                expected: owner.job.revision(),
            });
            let original: ProjectSessionHandle = Arc::new(RecoveryReadPort {
                inner: owner.session.clone(),
                fault: true,
                deny: false,
                callback: Some(callback.clone()),
            });
            let owner = Arc::new(RetainedHdrImport {
                session: original.clone(),
                ..owner
            });
            controller.session = Some(original);
            controller.hdr_imports.retained = Some(owner.clone());
            let outcome = controller.verify_hdr_import_result();
            assert!(
                super::super::tests::drain_scene_tasks(&mut controller, outcome)
                    .iter()
                    .any(|r| r.error_code.is_some())
            );
            assert_eq!(
                callback.calls.load(Ordering::Acquire),
                0,
                "verify must never auto-recover"
            );
            assert!(controller.has_hdr_import_recovery());
            let registry = crate::command::CellEditorCommandRegistry::new();
            let history = owner.session.history_state().unwrap();
            let crate::command::CellEditorCommandExecution::Completed(denied) = registry.execute(
                crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory,
                crate::command::CellEditorCommandContext::default(),
                &mut controller,
            ) else {
                panic!("explicit recovery must route original port")
            };
            let denied_replies = super::super::tests::drain_scene_tasks(&mut controller, denied);
            assert!(denied_replies.iter().any(|reply| reply.error_code
                == Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::PermissionDenied
                ))));
            assert_eq!(callback.calls.load(Ordering::Acquire), 0);
            assert_eq!(owner.session.history_state().unwrap(), history);
            assert!(controller.has_hdr_import_recovery());
            callback.deny.store(false, Ordering::Release);
            assert_eq!(
                crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory.title(),
                "恢复 HDR 发布（重置撤销历史）"
            );
            let crate::command::CellEditorCommandExecution::Completed(outcome) = registry.execute(
                crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory,
                crate::command::CellEditorCommandContext::default(),
                &mut controller,
            ) else {
                panic!("explicit menu must route original recovery intent")
            };
            let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                replies.iter().all(|r| r.error_code.is_none()),
                "{replies:?}"
            );
            assert!(replies.iter().any(|r| r.status.contains("重置")));
            assert_eq!(callback.calls.load(Ordering::Acquire), 1);
            assert!(!controller.has_hdr_import_recovery());
        })
    }
    #[test]
    fn hdr_recovery_small_blocks_above_1024_spans_publish_and_verify() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRecoverSmallBlocks");
            let mut source = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 4096\n".to_vec();
            for _ in 0..4096 {
                source.extend([128, 64, 32, 130]);
            }
            let owner = retained_source(&mut controller, true, source, Some(16)).await;
            let witness = owner.witness.as_ref().unwrap();
            let catalog = owner.session.current_catalog().unwrap();
            let role = catalog.revisions[&witness.record.revision.unwrap()]
                .blobs
                .iter()
                .find(|blob| blob.role == "content")
                .unwrap();
            let content = owner
                .session
                .read_resource_blob(
                    cell_project::ProjectResourceBlobRequest {
                        project: owner.project,
                        asset: witness.record.asset,
                        revision: witness.record.revision.unwrap(),
                        role: "content".into(),
                        max_bytes: role.len,
                        expected_project_revision: None,
                    },
                    OperationContext::default(),
                )
                .await
                .unwrap();
            let record = cell_3d::import_record::ImportRecord::decode(&content.bytes).unwrap();
            assert!(record.sources[0].chunks.len() > 1024);
            assert!(record.sources[0].chunks.len() <= witness.max_output_blocks);
            let outcome = controller.verify_hdr_import_result();
            let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                results.iter().all(|result| result.error_code.is_none()),
                "{results:?}"
            );
            assert!(!controller.has_hdr_import_recovery());
        })
    }
    #[test]
    fn hdr_recovery_project_not_published_proof_releases_unknown_owner_without_replay() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRecoverNotPublished");
            let owner = retained(&mut controller, false).await;
            controller.hdr_imports.retained = None;
            let owner = Arc::try_unwrap(owner).ok().unwrap();
            let owner = Arc::new(RetainedHdrImport {
                unknown_write: true,
                ..owner
            });
            controller.hdr_imports.retained = Some(owner.clone());
            let history = owner.session.history_state().unwrap();
            let outcome = controller.verify_hdr_import_result();
            let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                results.iter().all(|result| result.error_code.is_none()),
                "{results:?}"
            );
            assert!(!controller.has_hdr_import_recovery());
            assert_eq!(owner.session.history_state().unwrap(), history);
            assert!(owner.session.current_catalog().unwrap().assets.is_empty());
            let project = owner.project;
            let request = controller
                .plan_hdr_texture_import(
                    project,
                    ProjectEntryRef::Project { id: project },
                    cell_project::ProjectImportFile {
                        name: "AfterProof.hdr".into(),
                        bytes: bytes(),
                    },
                )
                .unwrap();
            let outcome = controller.import_hdr_texture_request(request);
            assert!(
                super::super::tests::drain_scene_tasks(&mut controller, outcome)
                    .iter()
                    .all(|result| result.error_code.is_none())
            );
        })
    }
    #[test]
    fn hdr_recovery_published_then_undo_is_not_a_not_published_proof() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRecoverUndoProof");
            let owner = retained(&mut controller, true).await;
            owner
                .session
                .execute_command(ProjectCommand::Undo, "显式撤销已发布导入".into())
                .await
                .unwrap();
            let history = owner.session.history_state().unwrap();
            let outcome = controller.verify_hdr_import_result();
            let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
            assert!(
                results.iter().any(|result| result.error_code.is_some()),
                "{results:?}"
            );
            assert!(controller.has_hdr_import_recovery());
            assert_eq!(owner.session.history_state().unwrap(), history);
        })
    }
    #[test]
    fn hdr_rejected_recovery_required_is_never_classified_as_definite_failure() {
        pollster::block_on(async {
            let (_dir, mut controller) =
                super::super::tests::controller_fixture("HdrRejectedRecovery");
            let owner = retained(&mut controller, false).await;
            controller.hdr_imports.retained = None;
            let owner = Arc::try_unwrap(owner).ok().unwrap();
            let session = owner.session.clone();
            let revision = cell_project::ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            );
            let history = session.history_state().unwrap();
            let result = cell_project::ProjectCommandResult {
                command_id: cell_id::SystemIdGenerator.generate(),
                status: ProjectCommandStatus::Rejected,
                revision,
                diff: cell_project::ProjectDiff::empty(revision, history),
                history,
                diagnostics: vec![cell_project::ProjectDiagnostic::new(
                    ProjectErrorCode::RecoveryRequired,
                    "PublishIncomplete",
                )],
            };
            let reply = finish_hdr_apply(
                &session,
                owner.job,
                owner.command.unwrap(),
                owner.witness,
                Ok(result),
            )
            .await;
            let HdrReply::Retained {
                job,
                unknown_write,
                witness,
                ..
            } = reply
            else {
                panic!("RecoveryRequired must retain, never cancel")
            };
            assert!(unknown_write);
            assert!(witness.is_some());
            job.cancel(session.as_ref()).await.unwrap();
        })
    }
}
