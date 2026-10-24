//! Explicit, reviewed lifecycle migration. The controller never reads or writes project bytes.
use super::*;
use cell_project::{
    ProjectFormatMigrationDirection, ProjectFormatMigrationPlan,
    ProjectFormatMigrationRecoveryRequest, ProjectFormatMigrationRequest,
    ProjectFormatMigrationState, ProjectLifecycleCommands, ProjectLifecycleOutcome,
    ProjectLifecycleRequest, ProjectLifecycleResult,
};

#[derive(Default)]
pub(super) struct FormatMigrationControllerState {
    review: Option<FormatMigrationReview>,
}

pub(super) struct FormatMigrationReview {
    pub locator: ProjectLocator,
    pub label: String,
    pub generation: u64,
    pub kind: FormatMigrationReviewKind,
}
pub(super) enum FormatMigrationReviewKind {
    Upgrade(ProjectFormatMigrationPlan),
    Recover(cell_project::ProjectCommandId),
}

impl ProjectController {
    pub fn plan_format_migration(
        &mut self,
        selection: ProjectSelection,
        recover: bool,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() || self.has_pending_publication() {
            return outcome("项目操作正在进行，请稍候再升级");
        }
        self.browser_state_writer.request_flush();
        if !self.browser_state_writer.is_idle() {
            return outcome("浏览器视图状态仍在保存，请稍后检查项目格式");
        }
        let locator = match selection {
            ProjectSelection::NativePath(path) => ProjectLocator::DesktopPath(path.into()),
            ProjectSelection::WebProject(id) => ProjectLocator::BrowserProject(id),
            ProjectSelection::WebProjectName(_) => return outcome("请选择一个已关闭的现有项目"),
        };
        let label = match &locator {
            ProjectLocator::RemoteProject(_) => return outcome("远程项目暂不提供格式升级入口"),
            ProjectLocator::DesktopPath(path) => path.display().to_string(),
            ProjectLocator::BrowserProject(id) => {
                #[cfg(target_arch = "wasm32")]
                let name = self
                    .web
                    .projects
                    .iter()
                    .find(|p| p.project_id == *id)
                    .map(|p| p.name.as_str())
                    .unwrap_or("Web 项目");
                #[cfg(not(target_arch = "wasm32"))]
                let name = "Web 项目";
                format!("{name}（此浏览器：{id}）")
            }
        };
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        if let Err(error) =
            crate::session_api::configure_product_migration_provider(provider.as_ref())
        {
            return controller_error(
                ProjectControllerErrorCode::Store(error.code()),
                error.to_string(),
            );
        }
        self.format_migration.review = None;
        let old_session = self.session.clone();
        let generation = self.session_binding_generation;
        self.dispatch_task(
            move || async move {
                if let Err(error) = lifecycle_guard::guard_author_state(
                    old_session
                        .as_ref()
                        .map(|s| s.as_ref() as &dyn ProjectSessionPort),
                )
                .await
                {
                    return ProjectTaskEvent::Failed(error);
                }
                let result = async {
                    let kind = if recover {
                        let command = provider
                            .inspect_project_format_migration(locator.clone())
                            .await?
                            .ok_or_else(|| {
                                ProjectStoreError::provider_with_code(
                                    ProjectStoreErrorCode::InvalidRequest,
                                    "inspect format migration",
                                    "该项目没有可恢复的格式升级记录",
                                )
                            })?;
                        match provider
                            .query_project_format_migration(locator.clone(), command)
                            .await?
                        {
                            ProjectFormatMigrationState::Pending => {
                                FormatMigrationReviewKind::Recover(command)
                            }
                            ProjectFormatMigrationState::Settled(_) => {
                                return Err(ProjectStoreError::provider_with_code(
                                    ProjectStoreErrorCode::Conflict,
                                    "inspect format migration",
                                    "格式升级已确定完成或回退，请正常打开项目；不要重复恢复",
                                ));
                            }
                            ProjectFormatMigrationState::NotStarted => {
                                return Err(ProjectStoreError::provider_with_code(
                                    ProjectStoreErrorCode::InvalidRequest,
                                    "inspect format migration",
                                    "原格式升级尚未开始",
                                ));
                            }
                        }
                    } else {
                        use cell_id::IdGeneratorExt;
                        let command = cell_id::SystemIdGenerator.generate();
                        FormatMigrationReviewKind::Upgrade(
                            provider
                                .plan_project_format_migration(locator.clone(), command)
                                .await?,
                        )
                    };
                    Ok::<_, ProjectStoreError>(FormatMigrationReview {
                        locator,
                        label,
                        generation,
                        kind,
                    })
                }
                .await;
                match result {
                    Ok(review) => ProjectTaskEvent::FormatMigrationReviewed(review),
                    Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)),
                }
            },
            "正在只读检查项目格式、保留材料与预算…".into(),
        )
    }

    pub(super) fn finish_format_migration_review(
        &mut self,
        review: FormatMigrationReview,
    ) -> ProjectControllerOutcome {
        if review.generation != self.session_binding_generation {
            return outcome("项目会话已变化，升级计划已取消，请重新选择项目");
        }
        self.format_migration.review = Some(review);
        outcome("格式检查完成，请审阅后明确确认升级或恢复")
    }

    pub(crate) fn format_migration_review(&self) -> Option<(String, String, bool)> {
        let review = self.format_migration.review.as_ref()?;
        if review.generation != self.session_binding_generation {
            return None;
        }
        let (title, body, recovery) = match &review.kind {
            FormatMigrationReviewKind::Upgrade(plan) => (
                "升级项目作者格式",
                format!(
                    "项目：{}\n位置：{}\n\n作者格式 1 → 2。升级后旧版 Cell 将拒绝打开和写入此项目。\n\n当前作品、撤销/重做与有效恢复材料会保留；原文件闭包的可验证备份保存在项目内，升级不会清理历史。\n\n需保护 {} 个文件，共 {} 字节；请预留至少这部分备份空间及少量迁移元数据空间。源文件变化、预算不足或检查失败会明确拒绝。\n\n请选择已关闭且获得授权的项目。确认后将升级此确切项目并重新打开。若结果未知，请使用“恢复项目格式升级”检查原请求，勿再次升级。",
                    plan.project_name(),
                    review.label,
                    plan.file_count(),
                    plan.protected_bytes()
                ),
                false,
            ),
            FormatMigrationReviewKind::Recover(_) => (
                "恢复项目格式升级",
                format!(
                    "项目：{}\n\n已找到原升级记录并检查状态。普通编辑须等恢复完成。\n\n“完成升级”继续原请求并启用作者格式 2，旧版 Cell 将拒绝打开和写入。\n“回退升级”恢复受保护的原格式 1。两个选项都会保留原作品、历史与可验证备份，成功后正式重新打开。\n\n检查不通过或结果未知时保留原请求，请先核实，勿重新提交新升级。",
                    review.label
                ),
                true,
            ),
        };
        Some((title.into(), body, recovery))
    }

    pub(crate) fn cancel_format_migration_review(&mut self) {
        self.format_migration.review = None;
    }

    pub(crate) fn confirm_format_migration(&mut self, rollback: bool) -> ProjectControllerOutcome {
        if self.has_pending_operation() || self.has_pending_publication() {
            return outcome("项目操作正在进行，尚未提交格式升级");
        }
        self.browser_state_writer.request_flush();
        if !self.browser_state_writer.is_idle() {
            return outcome("浏览器视图状态仍在保存，尚未提交格式升级");
        }
        let Some(review) = self.format_migration.review.take() else {
            return outcome("没有待确认的格式升级计划");
        };
        if review.generation != self.session_binding_generation {
            return outcome("项目会话已变化，请重新检查格式升级计划");
        }
        let Some(provider) = self.provider.clone() else {
            return outcome("项目存储服务未就绪");
        };
        let locator = review.locator;
        let generation = review.generation;
        let request = match review.kind {
            FormatMigrationReviewKind::Upgrade(plan) if !rollback => {
                ProjectLifecycleRequest::migrate_format(ProjectFormatMigrationRequest {
                    locator: locator.clone(),
                    plan,
                })
            }
            FormatMigrationReviewKind::Recover(command_id) => {
                ProjectLifecycleRequest::recover_format(ProjectFormatMigrationRecoveryRequest {
                    locator: locator.clone(),
                    command_id,
                    direction: if rollback {
                        ProjectFormatMigrationDirection::RollBack
                    } else {
                        ProjectFormatMigrationDirection::Complete
                    },
                })
            }
            _ => return outcome("升级计划不支持直接回退，请先确认其执行状态"),
        };
        let old_session = self.session.clone();
        self.dispatch_task(
            move || async move {
                if let Err(error) = lifecycle_guard::guard_author_state(
                    old_session
                        .as_ref()
                        .map(|s| s.as_ref() as &dyn ProjectSessionPort),
                )
                .await
                {
                    return ProjectTaskEvent::Failed(error);
                }
                let result = ProjectLifecycleCommands::trusted_local(provider.as_ref())
                    .execute(request)
                    .await;
                ProjectTaskEvent::FormatMigrationExecuted {
                    generation,
                    locator,
                    result,
                }
            },
            "正在执行已确认的格式升级请求…".into(),
        )
    }

    pub(super) fn finish_format_migration(
        &mut self,
        generation: u64,
        locator: ProjectLocator,
        result: ProjectLifecycleResult,
    ) -> ProjectControllerOutcome {
        let command = result.command_id;
        match result.outcome {
            ProjectLifecycleOutcome::Migrated(proof) => {
                if generation != self.session_binding_generation {
                    return outcome(format!(
                        "项目格式迁移已确定完成（请求 {command}，项目 {}）；当前会话已变化，未替换当前项目。请正常打开该项目，勿重新升级。",
                        proof.project_id
                    ));
                }
                let Some(provider) = self.provider.clone() else {
                    return outcome("升级结果已确定，请重新打开项目");
                };
                let completed = if proof.direction == ProjectFormatMigrationDirection::RollBack {
                    "格式已回退"
                } else {
                    "格式已升级"
                };
                self.dispatch_task(move || async move {
                    let event = match provider.open_project(locator, ProjectAccessMode::Writable).await {
                        Ok(session) => {
                            let project = session.manifest().project_id;
                            let browser_state = provider.read_user_state(project, PROJECT_BROWSER_VIEW_STATE_KEY).await.ok().flatten().and_then(|bytes| decode_browser_state(&bytes));
                            let (scene_tool_state, scene_tool_warning) = read_scene_tool_state(&provider, project).await;
                            ProjectTaskEvent::ProjectOpened { label: format!("{completed}并重新打开 · {}", session.manifest().name), session, projects: Vec::new(), browser_state, scene_tool_state, scene_tool_warning }
                        }
                        Err(error) => ProjectTaskEvent::Failed(ProjectTaskFailure::Store(ProjectStoreError::provider_with_code(error.code(), "reopen migrated project", format!("{completed}（请求 {command}），但重新打开失败：{error}。请正常打开项目，勿重新升级。")))),
                    };
                    ProjectTaskEvent::FormatMigrationReopened { generation, event: Box::new(event) }
                }, format!("{completed}，正在正式重新打开…"))
            }
            ProjectLifecycleOutcome::Rejected(error) => {
                self.apply_task_event(ProjectTaskEvent::Failed(ProjectTaskFailure::Store(error)))
            }
            ProjectLifecycleOutcome::Unknown(error) => controller_error(
                ProjectControllerErrorCode::Store(error.code()),
                format!(
                    "格式升级结果未知（请求 {command}）：{error}。请使用“恢复项目格式升级”核实原请求，不要重复升级。"
                ),
            ),
            _ => controller_error(
                ProjectControllerErrorCode::Internal,
                "格式升级收到非迁移结果，请核实原请求",
            ),
        }
    }
}
