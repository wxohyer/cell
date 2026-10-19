//! Saved runtime publication and exact-source external delivery, separate from resource exchange.
use super::*;

pub(super) struct RuntimeExport {
    project: ProjectId,
    session: ProjectSessionHandle,
    generation: u64,
    publication: Arc<cell_publish::build::RuntimePublication>,
    selecting: bool,
    context: OperationContext,
    #[cfg(test)]
    source_verifications: std::cell::Cell<usize>,
    #[cfg(not(target_arch = "wasm32"))]
    stage: RuntimeDeliveryStage,
}
#[cfg(not(target_arch = "wasm32"))]
enum RuntimeDeliveryStage {
    Waiting,
    Ready(crate::publication_delivery::NativeOutput),
    Writing(crate::publication_delivery::NativeOutput),
    Prepared(crate::publication_delivery::StagedFile),
}

impl RuntimeExport {
    fn verify(&self, controller: &ProjectController) -> Result<(), ProjectSessionPortError> {
        #[cfg(test)]
        self.source_verifications
            .set(self.source_verifications.get() + 1);
        if controller.current_project_id() != Some(self.project)
            || !controller.application_source_is_current(&self.session, self.generation)
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "deliver runtime publication",
                "项目已切换，原发布结果未交付",
            ));
        }
        crate::publication_service::verify_current(self.session.as_ref(), &self.publication)
    }
}

impl ProjectController {
    pub(crate) fn export_saved_run_package(
        &mut self,
        target: cell_blueprint_function::LibraryTarget,
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation()
            || self.has_pending_publication()
            || self.package_export.is_some()
            || self.runtime_export.is_some()
        {
            return outcome("项目操作正在进行，请稍后发布已保存项目");
        }
        let Some(session) = self.session.clone() else {
            return outcome("请先打开项目");
        };
        let project = session.manifest().project_id;
        let generation = self.session_binding_generation;
        let revision = match session.current_explorer_snapshot() {
            Ok(snapshot) => cell_project::ProjectRevision::new(snapshot.generation),
            Err(error) => {
                return ProjectControllerOutcome {
                    status: format!("无法读取保存发布来源：{error}"),
                    error_code: Some(ProjectControllerErrorCode::Session(error.code())),
                    ..Default::default()
                };
            }
        };
        self.dispatch_task(
            move || async move {
                let result = crate::publication_service::build_saved(
                    session.as_ref(),
                    revision,
                    crate::publication_service::PublicationProfile::from_target(target),
                    OperationContext::default(),
                )
                .await;
                ProjectTaskEvent::SavedRunExported {
                    project,
                    session,
                    generation,
                    result,
                }
            },
            "正在核验已保存的主入口、函数实现与完整依赖…".into(),
        )
    }

    pub(super) fn accept_runtime_export(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        generation: u64,
        result: Result<cell_publish::build::RuntimePublication, String>,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || !self.application_source_is_current(&session, generation)
        {
            return outcome("原项目的运行包核验已结束；项目已切换，未打开保存窗口");
        }
        match result {
            Ok(publication) => {
                let status = format!(
                    "已构建 {} 已保存版本 PR{}，共 {} 项资源及依赖；请选择项目外新文件",
                    publication.report.target_profile,
                    publication.report.project_revision,
                    publication.report.resources,
                );
                self.runtime_export = Some(RuntimeExport {
                    project,
                    session,
                    generation,
                    publication: Arc::new(publication),
                    selecting: false,
                    context: OperationContext::default(),
                    #[cfg(test)]
                    source_verifications: std::cell::Cell::new(0),
                    #[cfg(not(target_arch = "wasm32"))]
                    stage: RuntimeDeliveryStage::Waiting,
                });
                outcome(status)
            }
            Err(message) => {
                scene_controller_error(ProjectSessionErrorCode::InvalidRequest, message)
            }
        }
    }

    /// Readiness never consumes the original bounded artifact. Busy retries the
    /// same source; invalidated authority retires it without opening a chooser.
    pub(crate) fn runtime_export_needs_selection(&mut self) -> Result<bool, String> {
        let Some(export) = self.runtime_export.as_ref() else {
            return Ok(false);
        };
        if export.selecting {
            return Ok(false);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !matches!(export.stage, RuntimeDeliveryStage::Waiting) {
            return Ok(false);
        }
        match export.verify(self) {
            Ok(()) => Ok(true),
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => Ok(false),
            Err(error) => {
                self.runtime_export = None;
                Err(error.to_string())
            }
        }
    }
    pub(crate) fn runtime_export_selection_started(&mut self) {
        if let Some(export) = &mut self.runtime_export {
            export.selecting = true;
        }
    }
    pub(crate) fn cancel_runtime_export_selection(&mut self) {
        if self
            .runtime_export
            .as_ref()
            .is_some_and(|export| export.selecting)
        {
            if let Some(export) = self.runtime_export.take() {
                export.context.cancellation.cancel();
            }
        }
    }
    pub(crate) fn cancel_runtime_export_for_close(&mut self) {
        if let Some(export) = self.runtime_export.take() {
            export.context.cancellation.cancel();
        }
    }
    pub(crate) fn runtime_export_work_pending(&self) -> bool {
        self.runtime_export.is_some()
    }
    #[cfg(test)]
    pub(crate) fn runtime_export_verifications_for_test(&self) -> Option<usize> {
        self.runtime_export
            .as_ref()
            .map(|export| export.source_verifications.get())
    }
    #[cfg(test)]
    pub(crate) fn runtime_export_observation_for_test(&self) -> String {
        let Some(export) = &self.runtime_export else {
            return "no runtime artifact".into();
        };
        #[cfg(not(target_arch = "wasm32"))]
        let stage = match export.stage {
            RuntimeDeliveryStage::Waiting => "waiting",
            RuntimeDeliveryStage::Ready(_) => "ready-to-stage",
            RuntimeDeliveryStage::Writing(_) => "writing",
            RuntimeDeliveryStage::Prepared(_) => "prepared",
        };
        #[cfg(target_arch = "wasm32")]
        let stage = "browser";
        format!(
            "runtime stage={stage} selecting={} generation={} current_generation={} same_binding={} frozen_pr={} frozen_cursor={:?} live_cursor={:?}",
            export.selecting,
            export.generation,
            self.session_binding_generation,
            self.application_source_is_current(&export.session, export.generation),
            export.publication.report.project_revision,
            export.publication.source.author_cursor(),
            export.session.author_cursor()
        )
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn select_runtime_export_output(
        &mut self,
        selected: Option<crate::publication_delivery::NativeOutput>,
    ) -> ProjectControllerOutcome {
        let Some(output) = selected else {
            self.cancel_runtime_export_selection();
            return outcome("已取消保存已发布项目");
        };
        let Some(export) = self.runtime_export.as_mut() else {
            return outcome("原项目发布结果已退休，未写入文件");
        };
        // A queued choice can outlive a source switch. A replacement build has
        // not opened this chooser and must not inherit the old output selection.
        if !export.selecting {
            return outcome("原输出选择已退休，当前发布结果未被替换");
        }
        // Stage only original bytes; final installation checks the source again.
        export.selecting = false;
        if !matches!(export.stage, RuntimeDeliveryStage::Waiting) {
            return outcome("发布交付正在进行");
        }
        if let Err(error) = output.validate() {
            self.runtime_export = None;
            return outcome(format!("已构建运行包；输出位置无效：{error}"));
        }
        export.stage = RuntimeDeliveryStage::Ready(output);
        outcome("运行包已构建，等待原来源核验与外部文件准备…")
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn accept_runtime_export_stage(
        &mut self,
        publication: Arc<cell_publish::build::RuntimePublication>,
        result: Result<
            crate::publication_delivery::StagedFile,
            crate::publication_delivery::DeliveryError,
        >,
    ) -> ProjectControllerOutcome {
        let Some(export) = self
            .runtime_export
            .as_mut()
            .filter(|export| Arc::ptr_eq(&export.publication, &publication))
        else {
            // Dropping a late original stage guard cleans only its own temporary.
            return outcome("原发布交付已退休，未安装旧文件");
        };
        match result {
            Ok(staged) => {
                export.stage = RuntimeDeliveryStage::Prepared(staged);
                outcome("运行包临时文件已完成，正在核实原来源后交付…")
            }
            Err(error) if error.is_busy() => {
                if let RuntimeDeliveryStage::Writing(output) = &export.stage {
                    export.stage = RuntimeDeliveryStage::Ready(output.clone());
                }
                outcome("原来源暂时忙碌，保留已构建运行包等待交付")
            }
            Err(error) => {
                self.runtime_export = None;
                outcome(format!("运行包已构建；文件尚未交付：{error}"))
            }
        }
    }

    /// Called from idle Host service as well as normal frames. Only the small
    /// atomic installation occurs here; all payload writes have already settled.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn service_runtime_export_delivery(&mut self) -> Option<ProjectControllerOutcome> {
        let mut export = self.runtime_export.take()?;
        if matches!(export.stage, RuntimeDeliveryStage::Writing(_)) {
            // The original worker owns payload IO and post-stage Head checks.
            // Repeated Core reads on every idle turn only contend with that
            // verification. Binding/cancellation still retire the original work;
            // Prepared performs the complete source check before installation.
            if self.current_project_id() != Some(export.project)
                || !self.application_source_is_current(&export.session, export.generation)
            {
                export.context.cancellation.cancel();
                return Some(outcome("运行包已构建；项目来源已切换，文件未交付"));
            }
            if !self.tasks.is_pending() {
                export.context.cancellation.cancel();
                return Some(outcome(
                    "运行包已构建；原文件任务未返回确定暂存回执，未安装目标",
                ));
            }
            self.runtime_export = Some(export);
            return None;
        }
        match export.verify(self) {
            Ok(()) => {}
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                self.runtime_export = Some(export);
                return None;
            }
            Err(error) => {
                export.context.cancellation.cancel();
                return Some(outcome(format!(
                    "运行包已构建；原来源失效，文件未交付：{error}"
                )));
            }
        }
        if let RuntimeDeliveryStage::Ready(output) = &export.stage {
            if self.tasks.is_pending() {
                self.runtime_export = Some(export);
                return None;
            }
            let output = output.clone();
            let publication = export.publication.clone();
            let session = export.session.clone();
            let context = export.context.clone();
            export.stage = RuntimeDeliveryStage::Writing(output.clone());
            self.runtime_export = Some(export);
            let dispatched = self.tasks.dispatch(move || async move {
                let result = async {
                    let staged = crate::publication_delivery::stage_with_context(
                        output,
                        &publication.cellapp,
                        &context,
                    )?;
                    crate::publication_delivery::verify_staged_source(
                        session.as_ref(),
                        &publication.source,
                        &context,
                    )
                    .await?;
                    Ok(staged)
                }
                .await;
                ProjectTaskEvent::RuntimeExportStaged {
                    publication,
                    result,
                }
            });
            return match dispatched {
                Ok(ProjectTaskDispatch::Pending) => {
                    Some(outcome("运行包已构建，正在准备外部文件…"))
                }
                Ok(ProjectTaskDispatch::Busy) => {
                    if let Some(export) = &mut self.runtime_export
                        && let RuntimeDeliveryStage::Writing(output) = &export.stage
                    {
                        export.stage = RuntimeDeliveryStage::Ready(output.clone());
                    }
                    None
                }
                Err(error) => {
                    self.runtime_export = None;
                    Some(outcome(format!("运行包已构建；无法准备外部文件：{error}")))
                }
            };
        }
        let RuntimeDeliveryStage::Prepared(staged) = &mut export.stage else {
            self.runtime_export = Some(export);
            return None;
        };
        let session = export.session.clone();
        let publication = export.publication.clone();
        let generation = export.generation;
        let result = staged.install(|| {
            if !self.application_source_is_current(&session, generation) {
                return Err(
                    crate::publication_delivery::DeliveryCheckError::SourceRejected {
                        code: "instance_changed".into(),
                        message: "项目已切换".into(),
                    },
                );
            }
            crate::publication_service::verify_current(session.as_ref(), &publication)
                .map_err(crate::publication_delivery::DeliveryCheckError::from_port)
        });
        match result {
            Ok(_) => Some(outcome(".cellapp 已发布项目已保存，可使用 Cell 运行器打开")),
            Err(error) if error.is_busy() => {
                self.runtime_export = Some(export);
                None
            }
            Err(error) if error.delivered => Some(outcome(format!(
                "运行包文件已安装；交付持久性或清理仍需核实，不能按未交付重试：{error}"
            ))),
            Err(error) => Some(outcome(format!("运行包已构建；文件未交付：{error}"))),
        }
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    fn take_verified_runtime_export_bytes(&mut self) -> Option<Vec<u8>> {
        let mut export = self.runtime_export.take()?;
        match export.verify(self) {
            Ok(()) => {}
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                export.selecting = false;
                self.runtime_export = Some(export);
                return None;
            }
            Err(_) => return None,
        }
        match Arc::try_unwrap(export.publication) {
            Ok(publication) => Some(publication.cellapp),
            Err(publication) => {
                export.publication = publication;
                export.selecting = false;
                self.runtime_export = Some(export);
                None
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_runtime_export_for_browser(&mut self) -> Option<Vec<u8>> {
        self.take_verified_runtime_export_bytes()
    }
    #[cfg(test)]
    pub(crate) fn take_runtime_export(&mut self) -> Option<Vec<u8>> {
        self.take_verified_runtime_export_bytes()
    }
}

#[cfg(test)]
pub(super) async fn publish_runtime_main(
    session: &dyn ProjectSessionPort,
    revision: cell_project::ProjectRevision,
    target: cell_blueprint_function::LibraryTarget,
    _specs: &[blueprint::HostOperationSpec],
    context: OperationContext,
) -> Result<cell_publish::build::RuntimePublication, String> {
    crate::publication_service::build_saved(
        session,
        revision,
        crate::publication_service::PublicationProfile::from_target(target),
        context,
    )
    .await
}
