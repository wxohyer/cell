//! `DesktopProjectSession` 的 `ProjectSessionCommandPort` 命令执行与保存端口实现。

use super::*;

impl ProjectSessionCommandPort for DesktopProjectSession {












    fn begin_import(
        &self,
        budget: crate::ImportBudget,
        expected_revision: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ImportRun> {
        Box::pin(async move {
            let mut resource = self.import_resource("begin import", true)?;
            pollster::block_on(resource.begin_import(
                &self.principal,
                expected_revision,
                budget,
                &context,
            ))
            .map_err(|e| desktop_port_error("begin import", e.into()))
        })
    }
    fn stage_import_blob<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        bytes: &'a [u8],
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::StagedBlob> {
        Box::pin(async move {
            let mut resource = self.import_resource("stage import blob", true)?;
            pollster::block_on(resource.stage_import_blob(run, &self.principal, bytes, &context))
                .map_err(|e| desktop_port_error("stage import blob", e.into()))
        })
    }
    fn seal_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, crate::SealedImport> {
        Box::pin(async move {
            let mut resource = self.import_resource("seal import", true)?;
            pollster::block_on(resource.seal_import(run, &self.principal, &context))
                .map_err(|e| desktop_port_error("seal import", e.into()))
        })
    }
    fn cancel_import<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, ()> {
        Box::pin(async move {
            let mut resource = self.import_resource("cancel import", false)?;
            pollster::block_on(resource.cancel_import(run, &self.principal, &context))
                .map_err(|e| desktop_port_error("cancel import", e.into()))
        })
    }
    fn retire_import_if_not_published<'a>(
        &'a self,
        run: &'a crate::ImportRun,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'a, bool> {
        Box::pin(async move {
            let mut resource = self.import_resource("retire import if not published", true)?;
            pollster::block_on(resource.retire_import_if_not_published(
                run,
                &self.principal,
                &context,
            ))
            .map_err(|e| desktop_port_error("retire import if not published", e.into()))
        })
    }

    fn prepare_import_graph(
        &self,
        seal: crate::SealedImport,
        graph: crate::ImportCandidateGraph,
        destination: ProjectEntryRef,
        label: String,
        expected_revision: ProjectRevision,
        context: cell_storage::OperationContext,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async move {
            let mut original = Some((seal, graph));
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ImportResourceGraph { destination },
            };
            let (seal, graph) = original.expect("legacy import input");
            let resource = self.import_resource("prepare import graph", true)?;

            pollster::block_on(resource.prepare_import_graph(&request, seal, graph, &context))
                .map(crate::ProjectPreparedCommand::local)
                .map_err(|e| {
                    ProjectSessionPortError::from_command("prepare import graph", e.code, e.message)
                })
        })
    }

    fn prepare_command(
        &self,
        command: ProjectCommand,
        label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, crate::ProjectPreparedCommand> {
        Box::pin(async move {
            self.ensure_settings_write_ready(&command)
                .map_err(|e| desktop_port_error("prepare command", e))?;
            let resource = self.resource.lock().map_err(|_| {
                desktop_port_error("prepare command", DesktopProjectCommandError::Poisoned)
            })?;
            let request = ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision,
                principal: self.principal.clone(),
                label,
                merge_key: None,
                dry_run: false,
                command,
            };
            pollster::block_on(resource.prepare_command(&request))
                .map(crate::ProjectPreparedCommand::local)
                .map_err(|e| {
                    ProjectSessionPortError::from_command("prepare command", e.code, e.message)
                })
        })
    }
    fn apply_prepared(
        &self,
        plan: crate::ProjectPreparedCommand,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            let plan = plan.into_local()?;
            self.ensure_settings_write_ready(&plan.request.command)
                .map_err(|e| desktop_port_error("apply prepared command", e))?;
            if plan.request.principal != self.principal {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "apply prepared command",
                    "plan principal differs from this session",
                ));
            }
            let mut resource = self.resource.lock().map_err(|_| {
                desktop_port_error(
                    "apply prepared command",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            // Acquire every fallible guard before Core can install an Applied result.
            let mut external = self.external.lock().map_err(|_| {
                desktop_port_error(
                    "apply prepared command",
                    DesktopProjectCommandError::Poisoned,
                )
            })?;
            let result = pollster::block_on(resource.apply_prepared(plan));
            if result.status == crate::ProjectCommandStatus::Applied {
                external.acknowledge(resource.last_publication().expect("applied publication"));
            }
            Ok(result)
        })
    }

    fn execute_command_at_revision(
        &self,
        command: ProjectCommand,
        label: String,
        expected_revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::execute_command_at_revision(
                self,
                command,
                label,
                expected_revision,
            )
            .map_err(|error| desktop_port_error("execute command at revision", error))
        })
    }

    fn execute_command<'a>(
        &'a self,
        command: ProjectCommand,
        label: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        Box::pin(async move {
            DesktopProjectSession::execute_command(self, command, label)
                .map_err(|error| desktop_port_error("execute command", error))
        })
    }
}

