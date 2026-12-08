//! `memory-first-authoring` 特性下的引用保存投影与准备端口辅助实现。

use super::*;

#[cfg(feature = "memory-first-authoring")]
impl DesktopProjectSession {
    // 只调度原 Core 的固定来源任务；投影等待期间归还整个会话。
    pub(super) async fn prepare_reference_save_port(
        &self,
        request: &ProjectCommandRequest,
        expected: crate::ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
        operation: &'static str,
    ) -> Result<
        Result<crate::ProjectPreparedSessionSave, crate::ProjectCommandError>,
        ProjectSessionPortError,
    > {
        let mut step = {
            let resource = self.import_resource(operation, false)?;
            resource.begin_reference_save_prepare(request, expected, history)
        };
        loop {
            let next = match step {
                Ok(next) => next,
                Err(error) => return Ok(Err(error)),
            };
            match next {
                crate::history::ReferenceSavePrepareStep::Ready(plan) => return Ok(Ok(plan)),
                crate::history::ReferenceSavePrepareStep::Project { ticket, task } => {
                    // 此处没有 Native 锁或 Web 取走的 Resource；沿原任务让出。
                    let completion = match task.drive().await {
                        Ok(completion) => completion,
                        Err(error) => return Ok(Err(error)),
                    };
                    // 让出后重核 Host 外改信号；旧结果/Unknown 直接 Ready，不走此分支。
                    let resource = self.import_resource(operation, true)?;
                    // 复核原 N；不能读取当前游标后重建另一个保存请求。
                    step = resource.resume_reference_save_prepare(ticket, completion);
                }
            }
        }
    }

    pub(super) async fn run_reference_maintenance(
        &self,
        ticket: &crate::history::ReferenceMaintenanceTicket,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<(), ProjectSessionPortError> {
        for _ in 0..=256 {
            let wait = {
                let resource = self.import_resource(operation, false)?;
                resource
                    .validate_reference_maintenance(ticket, request)
                    .map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                if !resource.reference_maintenance_needed().map_err(|e| {
                    ProjectSessionPortError::from_command(operation, e.code, e.message)
                })? {
                    return Ok(());
                }
                resource
                    .reference_runtime()
                    .ok_or_else(|| {
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::Unsupported,
                            operation,
                            "reference maintenance unavailable",
                        )
                    })?
                    .wait_save_lane()
                    .map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?
            };
            wait.await
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?;
            self.flush_session_recovery().await?;
            let resource = self.import_resource(operation, false)?;
            resource
                .validate_reference_maintenance(ticket, request)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?;
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "maintenance prefix did not retire within bounded queue",
        ))
    }
    pub(super) async fn prepare_reference_port(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<crate::ProjectPreparedSessionEdit, ProjectSessionPortError> {
        self.prepare_reference_port_with_import(request, operation, None)
            .await
    }
    pub(super) async fn prepare_reference_port_with_import(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
        mut original_import: Option<
            crate::history::reference_resource_prepare::ReferenceResourceTask,
        >,
    ) -> Result<crate::ProjectPreparedSessionEdit, ProjectSessionPortError> {
        let mut prepared = None;
        let mut history_candidate = None;
        let mut resource_completion = None;
        for _ in 0..=crate::history::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS {
            let step = {
                // 每次让出后先重验 Host 外改，再续接同一候选；只有 None 才首次准备。
                let mut resource = self.import_resource(operation, true)?;
                if let Some(task) = original_import.take() {
                    Ok(crate::history::ReferencePrepareStep::Resource { task })
                } else if let Some(completion) = resource_completion.take() {
                    resource.continue_reference_resource(completion)
                } else {
                    match history_candidate.take() {
                        Some(candidate) => resource.continue_reference_candidate(candidate),
                        None => match prepared.take() {
                            Some(plan) => resource.continue_reference_prepared(plan),
                            None => resource.reference_prepare_step(request),
                        },
                    }
                }
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
            };
            match step {
                crate::history::ReferencePrepareStep::Ready(plan) => return Ok(plan),
                crate::history::ReferencePrepareStep::Resource { task } => {
                    // 只克隆原Session的backend句柄；离开live锁/borrow后才读取源正文。
                    let storage = {
                        let resource = self.import_resource(operation, true)?;
                        resource.storage_host()
                    };
                    resource_completion = Some(task.run(&storage).await);
                    // 下一轮回到同一Core核验原source/policy，失败completion也消费原结果。
                }
                crate::history::ReferencePrepareStep::History { candidate, task } => {
                    // 历史派生准入在 Host 锁/owned Resource 归还后推进原候选。
                    task.drive().await.map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                    history_candidate = Some(candidate);
                }
                crate::history::ReferencePrepareStep::Project {
                    prepared: plan,
                    task,
                } => {
                    // 原 Mutex / Resource 已归还；投影不重跑 reducer 或重新分配作者 ID。
                    task.drive().await.map_err(|e| {
                        ProjectSessionPortError::from_command(operation, e.code, e.message)
                    })?;
                    prepared = Some(plan);
                }
                crate::history::ReferencePrepareStep::Maintenance {
                    ticket,
                    prepared: plan,
                } => {
                    self.run_reference_maintenance(&ticket, request, operation)
                        .await?;
                    prepared = plan;
                }
            }
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "maintenance preparation bound",
        ))
    }
    pub(super) async fn accept_reference_port(
        &self,
        request: &crate::ProjectSessionEditRequest,
        operation: &'static str,
    ) -> Result<crate::ProjectSessionEditResult, ProjectSessionPortError> {
        let mut prepared = None;
        let mut history_candidate = None;
        let mut resource_completion = None;
        for _ in 0..=crate::history::reference_maintenance::MAX_REFERENCE_PREPARE_CONTINUATIONS {
            let step = {
                // 同一原请求与候选跨等待保留；重取原 Session 后才验证并继续。
                let mut resource = self.import_resource(operation, true)?;
                let step = if let Some(completion) = resource_completion.take() {
                    resource.continue_reference_resource(completion)
                } else {
                    match history_candidate.take() {
                        Some(candidate) => resource.continue_reference_candidate(candidate),
                        None => match prepared.take() {
                            Some(plan) => resource.continue_reference_prepared(plan),
                            None => {
                                if let Some(result) = resource.reference_cached_edit(request) {
                                    return Ok(result);
                                }
                                resource.reference_prepare_step(request)
                            }
                        },
                    }
                };
                match step {
                    Ok(step) => step,
                    Err(error) => {
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                }
            };
            match step {
                crate::history::ReferencePrepareStep::Ready(plan) => {
                    self.maintain_reference_plan(&plan, operation).await?;
                    let mut resource = self.import_resource(operation, true)?;
                    return Ok(pollster::block_on(
                        resource.apply_prepared_session_edit(plan),
                    ));
                }
                crate::history::ReferencePrepareStep::Resource { task } => {
                    // 只克隆原Session的backend句柄；离开live锁/borrow后才读取源正文。
                    let storage = {
                        let resource = self.import_resource(operation, true)?;
                        resource.storage_host()
                    };
                    resource_completion = Some(task.run(&storage).await);
                    // 下一轮回到同一Core核验原source/policy，失败completion也消费原结果。
                }
                crate::history::ReferencePrepareStep::History { candidate, task } => {
                    if let Err(error) = task.drive().await {
                        let resource = self.import_resource(operation, true)?;
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                    history_candidate = Some(candidate);
                }
                crate::history::ReferencePrepareStep::Project {
                    prepared: plan,
                    task,
                } => {
                    // 此 await 不持有 Native 锁或 Web 的 owned Resource。
                    if let Err(error) = task.drive().await {
                        let resource = self.import_resource(operation, true)?;
                        return Ok(resource.reference_failure_result(&request.command, error));
                    }
                    prepared = Some(plan);
                }
                crate::history::ReferencePrepareStep::Maintenance {
                    ticket,
                    prepared: plan,
                } => {
                    self.run_reference_maintenance(&ticket, request, operation)
                        .await?;
                    prepared = plan;
                }
            }
        }
        Err(ProjectSessionPortError::new(
            ProjectSessionErrorCode::Busy,
            operation,
            "bounded preterminal maintenance did not complete",
        ))
    }
    pub(super) async fn maintain_reference_plan(
        &self,
        plan: &crate::ProjectPreparedSessionEdit,
        operation: &'static str,
    ) -> Result<(), ProjectSessionPortError> {
        let Some(request) = plan.reference_request() else {
            return Ok(());
        };
        let ticket = {
            let resource = self.import_resource(operation, false)?;
            if !resource
                .reference_maintenance_needed()
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
            {
                return Ok(());
            }
            resource
                .capture_reference_maintenance(request)
                .map_err(|e| ProjectSessionPortError::from_command(operation, e.code, e.message))?
        };
        self.run_reference_maintenance(&ticket, request, operation)
            .await
    }
}
