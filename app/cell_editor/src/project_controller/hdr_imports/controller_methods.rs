//! ProjectController 的 HDR 贴图导入发起、结果回填与恢复校验方法。

use super::*;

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
        let generation = self.session_binding_generation;
        let context = OperationContext::default();
        self.hdr_imports.active_cancel = Some(context.cancellation.clone());
        let outcome = self.dispatch_task(
            move || async move {
                let reply = run_hdr_import(&session, request, context).await;
                ProjectTaskEvent::HdrImportCompleted(Box::new(HdrTaskReply {
                    project,
                    session,
                    generation,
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

    pub(in super::super) fn finish_hdr_import(&mut self, result: HdrTaskReply) -> ProjectControllerOutcome {
        let current = self.current_project_id() == Some(result.project)
            && self.session_binding_generation == result.generation
            && self
                .session
                .as_ref()
                .is_some_and(|bound| ProjectSessionHandle::ptr_eq(bound, &result.session));
        if current {
            self.hdr_imports.active_cancel = None;
        }
        #[cfg(feature = "memory-authoring-test")]
        if !current && let HdrReply::SessionCompleted(accepted) = &result.reply {
            if accepted.status == cell_project::ProjectSessionEditStatus::AcceptedInSession {
                self.session_recovery
                    .accepted(result.project, result.session, accepted);
            }
            return outcome("原项目HDR作者操作已结束，当前视图保持不变");
        }
        if !current && let HdrReply::Completed(receipt) = &result.reply {
            let state = if receipt.status == ProjectCommandStatus::AcceptedInSession {
                "已被原会话接受"
            } else {
                "已成功发布"
            };
            return outcome(format!(
                "原项目 {} 的HDR纹理与来源记录{state}",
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
            HdrReply::Completed(applied) => {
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
                #[cfg(feature = "memory-authoring-test")]
                author_query,
            } => {
                self.hdr_imports.retained = Some(Arc::new(RetainedHdrImport {
                    project: result.project,
                    session: result.session,
                    generation: result.generation,
                    job: *job,
                    command,
                    message: message.clone(),
                    unknown_write,
                    witness,
                    author_cursor,
                    #[cfg(feature = "memory-authoring-test")]
                    author_query,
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
        #[cfg(feature = "memory-authoring-test")]
        if owner.unknown_write
            && let Some(query) = owner.author_query.as_ref()
        {
            // Query the original CID and complete request binding on its original
            // authority. Neither the current cursor nor catalog absence can stand
            // in for an acceptance receipt, and Unknown never permits cancellation.
            let observed = owner
                .session
                .query_command_result(query, &OperationContext::default());
            let accepted = match observed {
                Ok(cell_project::ProjectCommandResultState::Settled {
                    fact,
                    details:
                        cell_project::ProjectCommandResultDetails::Available {
                            result: cell_project::ProjectSettledCommandDetails::Author { result },
                        },
                }) if Some(fact.command_id) == owner.command
                    && fact.project == owner.project
                    && fact.outcome
                        == cell_project::ProjectSettledCommandOutcome::AuthorAccepted
                    && fact.command_id == result.command_id
                    && fact.from == result.from
                    && fact.to == result.to
                    && result.status
                        == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
                {
                    result
                }
                Err(error) => return scene_port_outcome(error),
                _ => {
                    return scene_controller_error(
                        ProjectSessionErrorCode::RecoveryRequired,
                        "原HDR命令尚无完整作者接受回执；保留原owner与请求，未取消或重试",
                    );
                }
            };
            self.hdr_imports.retained = None;
            self.session_recovery
                .accepted(owner.project, owner.session.clone(), &accepted);
            if self.current_project_id() != Some(owner.project)
                || self.session_binding_generation != owner.generation
                || self
                    .session
                    .as_ref()
                    .is_none_or(|bound| !ProjectSessionHandle::ptr_eq(bound, &owner.session))
            {
                return outcome("原HDR命令已确认被原会话接受；当前视图保持不变");
            }
            let revision = accepted.published_revision;
            return self.apply_task_event(ProjectTaskEvent::CommandCompleted {
                result: cell_project::ProjectCommandResult {
                    command_id: accepted.command_id,
                    status: ProjectCommandStatus::AcceptedInSession,
                    revision,
                    diff: cell_project::ProjectDiff {
                        from_revision: revision,
                        to_revision: revision,
                        changes: accepted.changes,
                        history: accepted.history,
                    },
                    history: accepted.history,
                    diagnostics: accepted.diagnostics,
                },
                label: "核实原HDR作者接受".into(),
                effects: Default::default(),
            });
        }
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
    pub(in super::super) fn finish_hdr_verification(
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
