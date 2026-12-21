//! UI 会话命令执行、接收字段增量投影、几何重绑与保存事务。

use super::*;

impl ProjectController {
    pub(super) fn execute_ui_command(
        &mut self,
        command: ProjectCommand,
        label: &str,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return scene_controller_error(
                ProjectSessionErrorCode::Busy,
                "项目操作正在进行，请稍候",
            );
        }
        if !self.can_modify_project() {
            return scene_controller_error(ProjectSessionErrorCode::ReadOnly, "项目不可写");
        }
        let revision = match self.current_ui_snapshot() {
            Ok(s) => s.project_revision,
            Err(e) => return e,
        };
        let key = self.ui_request_key().expect("validated UI target");
        let generation = self.authoring.ui_author.generation.clone();
        let session = self.session.as_ref().unwrap().clone();
        // Document projects publish through the same SaveAll ticket as Blueprint.
        // Keep target validation above and the project-session scoped save path intact.
        if session.document_session().is_some()
            && matches!(command, ProjectCommand::CommitWorkingCopy { asset, .. } if asset == key.asset)
        {
            return self.dispatch_document_save(session, Some(key.asset));
        }
        let label = label.to_owned();
        self.authoring.ui_author.pending = Some(key);
        self.authoring.ui_author.error = Some(format!("{label}…"));
        let mut trace = crate::authoring_diagnostics::Trace::new(
            crate::authoring_diagnostics::Domain::Ui,
            key.project,
            key.asset,
            self.application_session_generation(),
            None,
        )
        .map(|trace| trace.command_metadata(&command));
        let busy = trace.and_then(|trace| {
            trace.span(cell_project::diagnostics::ProjectPerformanceStage::UiBusyInterval)
        });
        if let Some(trace) = trace {
            drop(
                trace.point(cell_project::diagnostics::ProjectPerformanceStage::UiCommandDispatch),
            );
        }
        let result =
            self.dispatch_task(
                move || async move {
                    if let Some(trace) = trace {
                        drop(trace.point(
                            cell_project::diagnostics::ProjectPerformanceStage::UiWorkerAccept,
                        ));
                    }
                    let _round_trip = trace.and_then(|trace| {
                        trace.span(
                            cell_project::diagnostics::ProjectPerformanceStage::UiCommandRoundTrip,
                        )
                    });
                    let result = async {
                        let check = || {
                            if generation.load(Ordering::Acquire) == key.generation {
                                Ok(())
                            } else {
                                Err(failure(
                                    ProjectSessionErrorCode::Cancelled,
                                    "UI 资源已切换，取消未发布操作",
                                ))
                            }
                        };
                        check()?;
                        let prepared = session
                            .prepare_command(command, label.clone(), revision)
                            .await?;
                        if let Some(trace) = &mut trace {
                            trace.prepared(prepared.preview().command_id);
                        }
                        check()?;
                        session.apply_prepared(prepared).await
                    }
                    .await;
                    if let (Some(trace), Ok(result)) = (&mut trace, &result) {
                        trace.command = Some(result.command_id);
                        if result.status == cell_project::ProjectCommandStatus::Applied {
                            trace.revision = Some(result.revision);
                        }
                    }
                    ProjectTaskEvent::Ui(UiTaskEvent::Edited { key, label, result })
                        .observed(trace, busy)
                },
                "正在更新 UI…".into(),
            );
        if result.error_code.is_some() {
            self.authoring.ui_author.pending = None;
            self.authoring.ui_author.error = Some(result.status.clone());
        }
        result
    }







}
