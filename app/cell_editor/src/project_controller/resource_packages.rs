use super::*;

impl ProjectController {
    pub(crate) fn package_import_target(
        &self,
        target: &ProjectBrowserEntryRef,
    ) -> Result<(ProjectId, ProjectEntryRef, cell_project::ProjectRevision), ProjectControllerOutcome> {
        self.resolve_resource_import_target(Some(target))
    }

    pub(crate) fn resolve_resource_import_target(
        &self,
        target: Option<&ProjectBrowserEntryRef>,
    ) -> Result<(ProjectId, ProjectEntryRef, cell_project::ProjectRevision), ProjectControllerOutcome>
    {
        if self.has_pending_operation() || !self.can_modify_project() {
            return Err(outcome("项目忙碌或不可写，暂时无法导入资源"));
        }
        let project = self
            .current_project_id()
            .ok_or_else(|| outcome("请先打开项目"))?;
        let revision = self
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .map_err(scene_port_outcome)?
            .generation;
        Ok((
            project,
            self.resolve_destination(target)?,
            cell_project::ProjectRevision::new(revision),
        ))
    }

    pub(crate) fn export_resource_package(
        &mut self,
        entries: &[ProjectBrowserEntryRef],
    ) -> ProjectControllerOutcome {
        if self.has_pending_operation() {
            return outcome("项目操作正在进行，请稍后导出");
        }
        // The foreground export task pauses directory pagination. Never launch
        // a package reader that could only finish by waiting for its own task.
        if self.document_directory.needs_poll() {
            return outcome("正在读取资源目录，请稍后再导出");
        }
        let entries = match self.resolve_entry_snapshots(entries) {
            Ok(entries) => entries
                .into_iter()
                .map(|entry| entry.key)
                .collect::<Vec<_>>(),
            Err(error) => return error,
        };
        let Some(session) = self.session.clone() else {
            return outcome("请先打开项目");
        };
        if self.package_export.is_some() || self.runtime_export_work_pending() {
            return outcome("已有导出等待交付");
        }
        let project = session.manifest().project_id;
        let generation = self.session_binding_generation;
        let revision = match session.current_explorer_snapshot() {
            Ok(s) => cell_project::ProjectRevision::new(s.generation),
            Err(e) => return scene_port_outcome(e),
        };
        self.dispatch_task(
            move || async move {
                let result = crate::resource_exchange_service::export(
                    session.as_ref(),
                    &entries,
                    revision,
                    crate::resource_exchange_service::ResourcePackageSource::Author,
                    OperationContext::default(),
                )
                .await;
                ProjectTaskEvent::PackageExported {
                    project,
                    session,
                    generation,
                    result,
                }
            },
            "正在打包选中资源及其依赖…".into(),
        )
    }

    pub(crate) fn import_resource_package(
        &mut self,
        selected: crate::resource_package_picker::SelectedPackage,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(selected.project) {
            return outcome("项目已改变，未导入此前选择的资源包");
        }
        let target = ProjectBrowserEntryRef {
            source_id: PROJECT_BROWSER_SOURCE_ID.into(),
            entry_key: entry_key(&selected.destination),
        };
        if let Err(error) = self.package_import_target(&target) {
            return error;
        }
        let session = self.session.as_ref().unwrap().clone();
        if session.document_session().is_some() {
            let generation = self.session_binding_generation;
            return self.dispatch_task(
                move || async move {
                    let result = cell_project::import_resource_package(
                        session.as_ref(),
                        &selected.bytes,
                        selected.destination,
                        selected.revision,
                        OperationContext::default(),
                    )
                    .await;
                    ProjectTaskEvent::PackageImportCompleted {
                        project: selected.project,
                        session,
                        generation,
                        label: "导入资源包".into(),
                        result,
                    }
                },
                "正在校验并导入资源包…".into(),
            );
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Err(error) = self.ensure_bound_authoring() {
            return scene_port_outcome(error);
        }
        #[cfg(feature = "memory-authoring-test")]
        let author_cursor = if self.scene.authoring_mode == ProjectAuthoringMode::Session {
            match session.edit_cursor() {
                Ok(cursor) => Some(cursor),
                Err(error) => return scene_port_outcome(error),
            }
        } else {
            None
        };
        let context = OperationContext::default();
        let generation = self.session_binding_generation;
        self.dispatch_task(
            move || async move {
                if let Err(error) = cell_project::validate_resource_package(&selected.bytes) {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(error));
                }
                if session
                    .current_explorer_snapshot()
                    .map(|snapshot| snapshot.generation)
                    != Ok(selected.revision.value())
                {
                    return ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                        ProjectSessionPortError::new(
                            ProjectSessionErrorCode::RevisionConflict,
                            "import resource package",
                            "project changed while selecting the resource package",
                        ),
                    ));
                }
                let (run, prepared) =
                    match crate::resource_exchange_service::prepare_import_retained(
                        session.as_ref(),
                        &selected.bytes,
                        selected.destination,
                        selected.revision,
                        context.clone(),
                    )
                    .await
                    {
                        Ok(prepared) => prepared,
                        Err(failure) => {
                            return match failure.run {
                                Some(run) => ProjectTaskEvent::PackageImportCleanupRequired {
                                    session,
                                    cleanup: Arc::new(OriginalImportCleanup::Run(run)),
                                    context,
                                    error: failure.error,
                                },
                                None => ProjectTaskEvent::Failed(ProjectTaskFailure::Session(
                                    failure.error,
                                )),
                            };
                        }
                    };
                let cleanup = Arc::new(OriginalImportCleanup::Run(run.clone()));
                let ticket = match prepared.outcome_ticket() {
                    Ok(ticket) => ticket,
                    Err(error) => {
                        return ProjectTaskEvent::PackageImportCleanupRequired {
                            session,
                            cleanup,
                            context,
                            error,
                        };
                    }
                };
                #[cfg(feature = "memory-authoring-test")]
                if let Some(cursor) = author_cursor {
                    return match session.accept_prepared_session_edit(prepared, cursor).await {
                        Ok(accepted) => {
                            if accepted.status
                                != cell_project::ProjectSessionEditStatus::AcceptedInSession
                                && let Err(cleanup) =
                                    session.cancel_import(&run, context.clone()).await
                            {
                                return ProjectTaskEvent::PackageImportCleanupRequired {
                                    session,
                                    cleanup: Arc::new(OriginalImportCleanup::Run(run)),
                                    context,
                                    error: ProjectSessionPortError::new(
                                        cleanup.code(),
                                        "import resource package",
                                        format!("资源包未被会话接受，暂存清理失败：{cleanup}"),
                                    ),
                                };
                            }
                            ProjectTaskEvent::SessionHistoryCompleted {
                                project: selected.project,
                                session,
                                label: "导入资源包".into(),
                                result: Ok(accepted),
                                blueprint: None,
                                scene_selection: None,
                                effects: CommandCompletionEffects::default(),
                            }
                        }
                        Err(error) => unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            Some(cursor),
                            "导入资源包",
                            None,
                            error,
                        ),
                    };
                }
                let result = match session.apply_prepared(prepared).await {
                    Ok(result) => Ok(result),
                    Err(error) => {
                        return unknown_import_event(
                            session,
                            cleanup,
                            ticket,
                            None,
                            "导入资源包",
                            None,
                            error,
                        );
                    }
                };
                if let Ok(applied) = &result
                    && !matches!(
                        applied.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
                    )
                    && let Err(error) = session.cancel_import(&run, context.clone()).await
                {
                    return ProjectTaskEvent::PackageImportCleanupRequired {
                        session,
                        cleanup,
                        context,
                        error,
                    };
                }
                ProjectTaskEvent::PackageImportCompleted {
                    project: selected.project,
                    session,
                    generation,
                    label: "导入资源包".into(),
                    result,
                }
            },
            "正在校验并导入资源包…".into(),
        )
    }
}

/// Retain an unknown Apply's original outcome ticket and provider handle;
/// observation may resolve it, but cleanup and command replay are forbidden.
pub(super) struct UnknownImport {
    session: ProjectSessionHandle,
    _cleanup: Arc<OriginalImportCleanup>,
    ticket: cell_project::ProjectPreparedOutcomeTicket,
    expected: Option<cell_project::ProjectEditCursor>,
    label: String,
    prefab: Option<AssetId>,
    attempts: usize,
    next: Instant,
    in_flight: bool,
}
impl UnknownImport {
    pub(super) fn has_work(&self) -> bool {
        cfg!(feature = "memory-authoring-test")
            && self.expected.is_some()
            && (self.in_flight || self.attempts < 4)
    }
}
pub(super) fn unknown_import_event(
    session: ProjectSessionHandle,
    cleanup: Arc<OriginalImportCleanup>,
    ticket: cell_project::ProjectPreparedOutcomeTicket,
    expected: Option<cell_project::ProjectEditCursor>,
    label: &str,
    prefab: Option<AssetId>,
    error: ProjectSessionPortError,
) -> ProjectTaskEvent {
    ProjectTaskEvent::ImportUnknownRequired {
        unknown: UnknownImport {
            session,
            _cleanup: cleanup,
            ticket,
            expected,
            label: label.into(),
            prefab,
            attempts: 0,
            next: Instant::now() + Duration::from_millis(100),
            in_flight: false,
        },
        error,
    }
}
impl ProjectController {
    /// An explicit close is a new request to observe retained original work,
    /// never permission to replay the import or replace its opaque ticket.
    pub(crate) fn resume_retained_import_observation_for_close(&mut self) {
        if let Some(unknown) = self.import_unknown.as_mut() {
            if !unknown.in_flight && unknown.attempts >= 4 && unknown.expected.is_some() {
                unknown.attempts = 0;
                unknown.next = Instant::now();
            }
        }
        if let Some(cleanup) = self.package_import_cleanup.as_mut() {
            if !cleanup.in_flight && cleanup.attempts >= 4 {
                cleanup.attempts = 0;
                cleanup.next = Instant::now();
            }
        }
    }
    pub(super) fn retain_import_unknown(
        &mut self,
        unknown: UnknownImport,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        debug_assert!(
            self.import_unknown.is_none(),
            "one original import per Controller lane"
        );
        self.import_unknown = Some(unknown);
        ProjectControllerOutcome {
            status: format!("{error}；保留原导入结果票据，未重试应用或自动清理"),
            error_code: Some(ProjectControllerErrorCode::Session(error.code())),
            discard_submitted_edit: false,
            ..Default::default()
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn service_import_unknown_observation(
        &mut self,
    ) -> Option<ProjectControllerOutcome> {
        let unknown = self.import_unknown.as_mut()?;
        let expected = unknown.expected?;
        if unknown.in_flight
            || unknown.attempts >= 4
            || Instant::now() < unknown.next
            || self.tasks.is_pending()
        {
            return None;
        }
        let session = unknown.session.clone();
        let ticket = unknown.ticket.clone();
        unknown.in_flight = true;
        unknown.attempts += 1;
        let dispatched = self.tasks.dispatch(move || async move {
            let result = session
                .prepared_session_edit_outcome(&ticket, expected)
                .await;
            ProjectTaskEvent::ImportUnknownObserved {
                session,
                command: ticket.command_id(),
                result,
            }
        });
        match dispatched {
            Ok(ProjectTaskDispatch::Pending) => {
                Some(outcome("正在观察原导入接受回执，未重试命令…"))
            }
            _ => {
                if let Some(unknown) = self.import_unknown.as_mut() {
                    unknown.in_flight = false;
                    unknown.attempts = unknown.attempts.saturating_sub(1);
                    unknown.next = Instant::now() + Duration::from_millis(250);
                }
                None
            }
        }
    }
    #[cfg(feature = "memory-authoring-test")]
    pub(super) fn accept_import_unknown_observation(
        &mut self,
        session: ProjectSessionHandle,
        command: cell_project::ProjectCommandId,
        result: Result<Option<cell_project::ProjectSessionEditResult>, ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let Some(unknown) = self.import_unknown.as_mut().filter(|unknown| {
            unknown.ticket.command_id() == command
                && ProjectSessionHandle::ptr_eq(&unknown.session, &session)
        }) else {
            return outcome("原导入观察回执已消费");
        };
        unknown.in_flight = false;
        match result {
            Ok(Some(result))
                if result.status == cell_project::ProjectSessionEditStatus::AcceptedInSession =>
            {
                let unknown = self.import_unknown.take().unwrap();
                let project = session.manifest().project_id;
                if let Some(prefab) = unknown.prefab {
                    return self.apply_task_event(ProjectTaskEvent::SceneSessionImportCompleted {
                        project,
                        session,
                        result: Ok((prefab, result)),
                    });
                }
                self.apply_task_event(ProjectTaskEvent::SessionHistoryCompleted {
                    project,
                    session,
                    label: unknown.label,
                    result: Ok(result),
                    blueprint: None,
                    scene_selection: None,
                    effects: CommandCompletionEffects::default(),
                })
            }
            other => {
                unknown.next =
                    Instant::now() + Duration::from_millis(100u64 << unknown.attempts.min(4));
                let message = match other {
                    Err(e) => e.to_string(),
                    _ => "原Core尚无完整接受回执，继续保留Unknown".into(),
                };
                outcome(message)
            }
        }
    }
}

pub(super) enum OriginalImportCleanup {
    Run(cell_project::ImportRun),
    Gltf(scene_editor::GltfImportCleanup),
}
impl OriginalImportCleanup {
    pub(super) async fn cancel(
        &self,
        session: &dyn ProjectSessionPort,
        context: OperationContext,
    ) -> Result<(), ProjectSessionPortError> {
        match self {
            Self::Run(run) => session.cancel_import(run, context).await,
            Self::Gltf(cleanup) => cleanup.cancel(session).await.map_err(|error| {
                ProjectSessionPortError::new(
                    ProjectSessionErrorCode::StorageUnavailable,
                    "cleanup original glTF import",
                    error.to_string(),
                )
            }),
        }
    }
    #[cfg(test)]
    fn run_id(&self) -> cell_project::ImportRunId {
        match self {
            Self::Run(run) => run.id(),
            Self::Gltf(_) => panic!("not a resource run"),
        }
    }
}
/// Only definite preparation/rejection cleanup enters this slot. Unknown Apply
/// receipts never do. It retains the original provider handle across UI switches.
pub(super) struct PackageImportCleanup {
    session: ProjectSessionHandle,
    cleanup: Arc<OriginalImportCleanup>,
    context: OperationContext,
    attempts: usize,
    next: Instant,
    in_flight: bool,
    #[cfg(test)]
    fail_once: bool,
}
impl PackageImportCleanup {
    pub(super) fn has_work(&self) -> bool {
        self.in_flight || self.attempts < 4
    }
}
impl ProjectController {
    pub(super) fn retain_package_import_cleanup(
        &mut self,
        session: ProjectSessionHandle,
        cleanup: Arc<OriginalImportCleanup>,
        context: OperationContext,
        error: ProjectSessionPortError,
    ) -> ProjectControllerOutcome {
        debug_assert!(
            self.package_import_cleanup.is_none(),
            "one original import cleanup per Controller lane"
        );
        if self
            .session
            .as_ref()
            .is_some_and(|current| ProjectSessionHandle::ptr_eq(current, &session))
        {
            self.scene_import_cancel = None;
        }
        self.package_import_cleanup = Some(PackageImportCleanup {
            session,
            cleanup,
            context,
            attempts: 0,
            next: Instant::now() + Duration::from_millis(100),
            in_flight: false,
            #[cfg(test)]
            fail_once: false,
        });
        scene_port_outcome(ProjectSessionPortError::new(
            error.code(),
            "cleanup original resource import",
            format!("{error}；保留原导入暂存，正在有界重试清理，未重新准备或应用"),
        ))
    }
    pub(super) fn service_package_import_cleanup(&mut self) -> Option<ProjectControllerOutcome> {
        let cleanup = self.package_import_cleanup.as_mut()?;
        if cleanup.in_flight
            || cleanup.attempts >= 4
            || Instant::now() < cleanup.next
            || self.tasks.is_pending()
        {
            return None;
        }
        cleanup.in_flight = true;
        cleanup.attempts += 1;
        let session = cleanup.session.clone();
        let original = cleanup.cleanup.clone();
        let context = cleanup.context.clone();
        #[cfg(test)]
        let fail = std::mem::take(&mut cleanup.fail_once);
        let dispatched = self.tasks.dispatch(move || async move {
            #[cfg(test)]
            if fail {
                return ProjectTaskEvent::PackageImportCleanupCompleted {
                    session,
                    cleanup: original,
                    result: Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::StorageUnavailable,
                        "cleanup fault injection",
                        "first cleanup write failed",
                    )),
                };
            }
            let result = original.cancel(session.as_ref(), context).await;
            ProjectTaskEvent::PackageImportCleanupCompleted {
                session,
                cleanup: original,
                result,
            }
        });
        match dispatched {
            Ok(ProjectTaskDispatch::Pending) => Some(outcome("正在清理原资源包导入暂存…")),
            _ => {
                if let Some(cleanup) = self.package_import_cleanup.as_mut() {
                    cleanup.in_flight = false;
                    cleanup.attempts = cleanup.attempts.saturating_sub(1);
                    cleanup.next = Instant::now() + Duration::from_millis(250);
                }
                None
            }
        }
    }
    pub(super) fn accept_package_import_cleanup(
        &mut self,
        session: ProjectSessionHandle,
        original: Arc<OriginalImportCleanup>,
        result: Result<(), ProjectSessionPortError>,
    ) -> ProjectControllerOutcome {
        let Some(cleanup) = self.package_import_cleanup.as_mut().filter(|cleanup| {
            Arc::ptr_eq(&cleanup.cleanup, &original)
                && ProjectSessionHandle::ptr_eq(&cleanup.session, &session)
        }) else {
            return outcome("原导入清理回执已消费");
        };
        cleanup.in_flight = false;
        match result {
            Ok(()) => {
                self.package_import_cleanup = None;
                outcome("原资源包导入暂存已清理，未修改作品")
            }
            Err(error) => {
                cleanup.next =
                    Instant::now() + Duration::from_millis(100u64 << cleanup.attempts.min(4));
                let suffix = if cleanup.attempts >= 4 {
                    "自动清理预算已用尽；原暂存句柄继续保留，退出仍受保护"
                } else {
                    "原暂存句柄继续保留，等待退避后重试"
                };
                scene_port_outcome(ProjectSessionPortError::new(
                    error.code(),
                    "cleanup original resource import",
                    format!("{error}；{suffix}"),
                ))
            }
        }
    }
}

pub(super) struct PackageExport {
    project: ProjectId,
    session: ProjectSessionHandle,
    generation: u64,
    candidate: Arc<crate::resource_exchange_service::ResourceExchangeCandidate>,
    selecting: bool,
    context: OperationContext,
    #[cfg(test)]
    source_verifications: std::cell::Cell<usize>,
    #[cfg(not(target_arch = "wasm32"))]
    stage: PackageDeliveryStage,
}
#[cfg(not(target_arch = "wasm32"))]
enum PackageDeliveryStage {
    Waiting,
    Ready(crate::resource_exchange_delivery::NativeOutput),
    Writing(crate::resource_exchange_delivery::NativeOutput),
    Prepared(crate::resource_exchange_delivery::StagedFile),
}

impl PackageExport {
    fn verify(&self, controller: &ProjectController) -> Result<(), ProjectSessionPortError> {
        #[cfg(test)]
        self.source_verifications
            .set(self.source_verifications.get() + 1);
        if controller.current_project_id() != Some(self.project)
            || !controller.application_source_is_current(&self.session, self.generation)
        {
            return Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::InvalidTarget,
                "deliver runtime candidate",
                "项目已切换，原资源包结果未交付",
            ));
        }
        self.candidate.source.verify_current(self.session.as_ref())
    }
}

impl ProjectController {
    pub(super) fn accept_package_export(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        generation: u64,
        result: Result<
            crate::resource_exchange_service::ResourceExchangeCandidate,
            ProjectSessionPortError,
        >,
    ) -> ProjectControllerOutcome {
        if self.current_project_id() != Some(project)
            || !self.application_source_is_current(&session, generation)
        {
            return outcome("原项目的资源包核验已结束；项目已切换，未打开保存窗口");
        }
        match result {
            Ok(candidate) => {
                let status = format!(
                    "已打包 PR{}，共 {} 项资源及依赖；请选择项目外新文件",
                    candidate.report.project_revision.value(),
                    candidate.report.asset_count,
                );
                self.package_export = Some(PackageExport {
                    project,
                    session,
                    generation,
                    candidate: Arc::new(candidate),
                    selecting: false,
                    context: OperationContext::default(),
                    #[cfg(test)]
                    source_verifications: std::cell::Cell::new(0),
                    #[cfg(not(target_arch = "wasm32"))]
                    stage: PackageDeliveryStage::Waiting,
                });
                outcome(status)
            }
            Err(message) => scene_port_outcome(message),
        }
    }

    /// Readiness never consumes the original bounded artifact. Busy retries the
    /// same source; invalidated authority retires it without opening a chooser.
    pub(crate) fn package_export_needs_selection(&mut self) -> Result<bool, String> {
        let Some(export) = self.package_export.as_ref() else {
            return Ok(false);
        };
        if export.selecting {
            return Ok(false);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !matches!(export.stage, PackageDeliveryStage::Waiting) {
            return Ok(false);
        }
        match export.verify(self) {
            Ok(()) => Ok(true),
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => Ok(false),
            Err(error) => {
                self.package_export = None;
                Err(error.to_string())
            }
        }
    }
    pub(crate) fn package_export_selection_started(&mut self) {
        if let Some(export) = &mut self.package_export {
            export.selecting = true;
        }
    }
    pub(crate) fn cancel_package_export_selection(&mut self) {
        if self
            .package_export
            .as_ref()
            .is_some_and(|export| export.selecting)
        {
            if let Some(export) = self.package_export.take() {
                export.context.cancellation.cancel();
            }
        }
    }
    pub(crate) fn cancel_package_export_for_close(&mut self) {
        if let Some(export) = self.package_export.take() {
            export.context.cancellation.cancel();
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn select_package_export_output(
        &mut self,
        selected: Option<crate::resource_exchange_delivery::NativeOutput>,
    ) -> ProjectControllerOutcome {
        let Some(output) = selected else {
            self.cancel_package_export_selection();
            return outcome("已取消保存资源包");
        };
        let Some(export) = self.package_export.as_mut() else {
            return outcome("原项目资源包结果已退休，未写入文件");
        };
        // A queued choice can outlive a source switch. A replacement build has
        // not opened this chooser and must not inherit the old output selection.
        if !export.selecting {
            return outcome("原输出选择已退休，当前资源包结果未被替换");
        }
        // Stage only original bytes; final installation checks the source again.
        export.selecting = false;
        if !matches!(export.stage, PackageDeliveryStage::Waiting) {
            return outcome("发布交付正在进行");
        }
        if let Err(error) = output.validate() {
            self.package_export = None;
            return outcome(format!("已构建资源包；输出位置无效：{error}"));
        }
        export.stage = PackageDeliveryStage::Ready(output);
        outcome("资源包已构建，等待原来源核验与外部文件准备…")
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn accept_package_export_stage(
        &mut self,
        candidate: Arc<crate::resource_exchange_service::ResourceExchangeCandidate>,
        result: Result<
            crate::resource_exchange_delivery::StagedFile,
            crate::resource_exchange_delivery::DeliveryError,
        >,
    ) -> ProjectControllerOutcome {
        let Some(export) = self
            .package_export
            .as_mut()
            .filter(|export| Arc::ptr_eq(&export.candidate, &candidate))
        else {
            // Dropping a late original stage guard cleans only its own temporary.
            return outcome("原发布交付已退休，未安装旧文件");
        };
        match result {
            Ok(staged) => {
                export.stage = PackageDeliveryStage::Prepared(staged);
                outcome("资源包临时文件已完成，正在核实原来源后交付…")
            }
            Err(error) if error.is_busy() => {
                if let PackageDeliveryStage::Writing(output) = &export.stage {
                    export.stage = PackageDeliveryStage::Ready(output.clone());
                }
                outcome("原来源暂时忙碌，保留已构建资源包等待交付")
            }
            Err(error) => {
                self.package_export = None;
                outcome(format!("资源包已构建；文件尚未交付：{error}"))
            }
        }
    }

    /// Called from idle Host service as well as normal frames. Only the small
    /// atomic installation occurs here; all payload writes have already settled.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn service_package_export_delivery(&mut self) -> Option<ProjectControllerOutcome> {
        let mut export = self.package_export.take()?;
        if matches!(export.stage, PackageDeliveryStage::Writing(_)) {
            // The original worker owns payload IO and post-stage Head checks.
            // Repeated Core reads on every idle turn only contend with that
            // verification. Binding/cancellation still retire the original work;
            // Prepared performs the complete source check before installation.
            if self.current_project_id() != Some(export.project)
                || !self.application_source_is_current(&export.session, export.generation)
            {
                export.context.cancellation.cancel();
                return Some(outcome("资源包已构建；项目来源已切换，文件未交付"));
            }
            if !self.tasks.is_pending() {
                export.context.cancellation.cancel();
                return Some(outcome(
                    "资源包已构建；原文件任务未返回确定暂存回执，未安装目标",
                ));
            }
            self.package_export = Some(export);
            return None;
        }
        match export.verify(self) {
            Ok(()) => {}
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                self.package_export = Some(export);
                return None;
            }
            Err(error) => {
                export.context.cancellation.cancel();
                return Some(outcome(format!(
                    "资源包已构建；原来源失效，文件未交付：{error}"
                )));
            }
        }
        if let PackageDeliveryStage::Ready(output) = &export.stage {
            if self.tasks.is_pending() {
                self.package_export = Some(export);
                return None;
            }
            let output = output.clone();
            let candidate = export.candidate.clone();
            let session = export.session.clone();
            let context = export.context.clone();
            export.stage = PackageDeliveryStage::Writing(output.clone());
            self.package_export = Some(export);
            let dispatched = self.tasks.dispatch(move || async move {
                let result = async {
                    let staged = crate::resource_exchange_delivery::stage_with_context(
                        output,
                        &candidate.bytes,
                        &context,
                    )?;
                    crate::resource_exchange_delivery::verify_staged_source(
                        session.as_ref(),
                        &candidate.source,
                        &context,
                    )
                    .await?;
                    Ok(staged)
                }
                .await;
                ProjectTaskEvent::PackageExportStaged { candidate, result }
            });
            return match dispatched {
                Ok(ProjectTaskDispatch::Pending) => {
                    Some(outcome("资源包已构建，正在准备外部文件…"))
                }
                Ok(ProjectTaskDispatch::Busy) => {
                    if let Some(export) = &mut self.package_export
                        && let PackageDeliveryStage::Writing(output) = &export.stage
                    {
                        export.stage = PackageDeliveryStage::Ready(output.clone());
                    }
                    None
                }
                Err(error) => {
                    self.package_export = None;
                    Some(outcome(format!("资源包已构建；无法准备外部文件：{error}")))
                }
            };
        }
        let PackageDeliveryStage::Prepared(staged) = &mut export.stage else {
            self.package_export = Some(export);
            return None;
        };
        let session = export.session.clone();
        let candidate = export.candidate.clone();
        let generation = export.generation;
        let result = staged.install(|| {
            if !self.application_source_is_current(&session, generation) {
                return Err(
                    crate::resource_exchange_delivery::DeliveryCheckError::SourceRejected {
                        code: "instance_changed".into(),
                        message: "项目已切换".into(),
                    },
                );
            }
            candidate
                .source
                .verify_current(session.as_ref())
                .map_err(crate::resource_exchange_delivery::DeliveryCheckError::from_port)
        });
        match result {
            Ok(_) => Some(outcome("资源包已保存到项目外")),
            Err(error) if error.is_busy() => {
                self.package_export = Some(export);
                None
            }
            Err(error) if error.delivered => Some(outcome(format!(
                "资源包文件已安装；交付持久性或清理仍需核实，不能按未交付重试：{error}"
            ))),
            Err(error) => Some(outcome(format!("资源包已构建；文件未交付：{error}"))),
        }
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    fn take_verified_package_export_bytes(&mut self) -> Option<Vec<u8>> {
        let mut export = self.package_export.take()?;
        match export.verify(self) {
            Ok(()) => {}
            Err(error) if error.code() == ProjectSessionErrorCode::Busy => {
                export.selecting = false;
                self.package_export = Some(export);
                return None;
            }
            Err(_) => return None,
        }
        match Arc::try_unwrap(export.candidate) {
            Ok(candidate) => Some(candidate.bytes),
            Err(candidate) => {
                export.candidate = candidate;
                export.selecting = false;
                self.package_export = Some(export);
                None
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn take_package_export_for_browser(&mut self) -> Option<Vec<u8>> {
        self.take_verified_package_export_bytes()
    }
    #[cfg(test)]
    pub(crate) fn take_package_export(&mut self) -> Option<Vec<u8>> {
        self.take_verified_package_export_bytes()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn finish(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        let last = settle(controller, initial);
        assert!(last.error_code.is_none(), "{last:?}");
        last
    }
    fn settle(
        controller: &mut ProjectController,
        initial: ProjectControllerOutcome,
    ) -> ProjectControllerOutcome {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut last = initial;
        while controller.has_pending_operation() {
            if let Some(result) = controller.poll_async() {
                last = result;
            }
            assert!(Instant::now() < deadline, "package task timed out");
            std::thread::yield_now();
        }
        last
    }

    #[cfg(feature = "memory-authoring-test")]
    #[test]
    fn unknown_import_consumes_only_original_core_receipt_without_reapplying_or_cleanup() {
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("PackageUnknown");
        let project = controller.current_project_id().unwrap();
        let initial = controller.execute(
            ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: vec![ProjectImportFile {
                    name: "source.png".into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                }],
            },
            "fixture",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|a| a.path.as_str().ends_with("source.png"))
            .unwrap()
            .id;
        let initial = controller.export_resource_package(&[browser_entry(
            PROJECT_BROWSER_SOURCE_ID,
            asset.to_string(),
        )]);
        finish(&mut controller, initial);
        let bytes = controller.take_package_export().unwrap();
        let session = controller.session.clone().unwrap();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let cursor = session.edit_cursor().unwrap();
        let (run, prepared) =
            pollster::block_on(crate::resource_exchange_service::prepare_import_retained(
                session.as_ref(),
                &bytes,
                ProjectEntryRef::Project { id: project },
                revision,
                OperationContext::default(),
            ))
            .unwrap();
        let ticket = prepared.outcome_ticket().unwrap();
        let event = unknown_import_event(
            session.clone(),
            Arc::new(OriginalImportCleanup::Run(run.clone())),
            ticket,
            Some(cursor),
            "original lost reply",
            None,
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::StorageUnavailable,
                "lost reply",
                "accepted reply was lost",
            ),
        );
        controller.apply_task_event(event);
        assert!(controller.has_pending_operation());
        assert!(
            controller.package_import_cleanup.is_none(),
            "unknown apply cannot enter automatic cleanup"
        );
        let deadline = Instant::now() + Duration::from_secs(15);
        for attempt in 1..=4 {
            controller.import_unknown.as_mut().unwrap().next = Instant::now();
            loop {
                controller.poll_async();
                let unknown = controller
                    .import_unknown
                    .as_ref()
                    .expect("None never means NotApplied");
                if unknown.attempts == attempt && !unknown.in_flight {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
        assert_eq!(controller.import_unknown.as_ref().unwrap().attempts, 4);
        assert!(
            controller.has_pending_operation(),
            "four None results cannot drain close"
        );
        let accepted =
            pollster::block_on(session.accept_prepared_session_edit(prepared, cursor)).unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let authoritative = (
            session.edit_cursor().unwrap(),
            session.history_state().unwrap(),
            session.current_catalog().unwrap(),
        );
        controller.resume_retained_import_observation_for_close();
        assert_eq!(
            controller.import_unknown.as_ref().unwrap().attempts,
            0,
            "an explicit close rechecks the same opaque ticket"
        );
        controller.import_unknown.as_mut().unwrap().next = Instant::now();
        let deadline = Instant::now() + Duration::from_secs(15);
        while controller.import_unknown.is_some() {
            controller.poll_async();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(controller.package_import_cleanup.is_none());
        assert_eq!(
            (
                session.edit_cursor().unwrap(),
                session.history_state().unwrap(),
                session.current_catalog().unwrap()
            ),
            authoritative,
            "receipt consumption must not execute another command"
        );
        assert!(
            pollster::block_on(session.cancel_import(&run, OperationContext::default())).is_err(),
            "actual accepted run stays consumed, never cancelled by Unknown observer"
        );
    }

    #[test]
    fn original_cleanup_failure_is_retained_then_drained_without_author_changes() {
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("PackageCleanup");
        let session = controller.session.clone().unwrap();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let before = (
            session.author_cursor().unwrap(),
            session.history_state().unwrap(),
            session.current_catalog().unwrap(),
        );
        let context = OperationContext::default();
        let run = pollster::block_on(session.begin_import(
            cell_project::ImportBudget::default(),
            revision,
            context.clone(),
        ))
        .unwrap();
        let id = run.id();
        controller.retain_package_import_cleanup(
            session.clone(),
            Arc::new(OriginalImportCleanup::Run(run)),
            context,
            ProjectSessionPortError::new(
                ProjectSessionErrorCode::StorageUnavailable,
                "prepare cleanup",
                "original cleanup failed",
            ),
        );
        {
            let cleanup = controller.package_import_cleanup.as_mut().unwrap();
            cleanup.fail_once = true;
            cleanup.next = Instant::now();
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            controller.poll_async();
            let cleanup = controller
                .package_import_cleanup
                .as_ref()
                .expect("failed cleanup must keep original run");
            if cleanup.attempts == 1 && !cleanup.in_flight {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            controller
                .package_import_cleanup
                .as_ref()
                .unwrap()
                .cleanup
                .run_id(),
            id
        );
        assert!(
            controller.has_pending_operation(),
            "close must continue draining original cleanup"
        );
        controller.package_import_cleanup.as_mut().unwrap().next = Instant::now();
        while controller.package_import_cleanup.is_some() {
            controller.poll_async();
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            (
                session.author_cursor().unwrap(),
                session.history_state().unwrap(),
                session.current_catalog().unwrap()
            ),
            before
        );
        assert!(
            !controller.has_pending_operation(),
            "confirmed cleanup releases original close gate"
        );
    }

    #[test]
    fn v3_cellpack_controller_transfers_effect_and_blueprint_as_one_batch() {
        use super::super::tests::{controller_fixture, drain_scene_tasks};
        use crate::resource_package_picker::SelectedPackage;
        let drain = |controller: &mut ProjectController, initial| {
            let results = drain_scene_tasks(controller, initial);
            assert!(
                results.iter().all(|r| r.error_code.is_none()),
                "{results:?}"
            );
        };
        let (_from, mut source) = controller_fixture("ExportPack");
        for kind in [
            ProjectAssetTemplate::ParticleSystem,
            ProjectAssetTemplate::Blueprint,
        ] {
            let created = source.create_asset(None, kind);
            drain(&mut source, created);
        }
        let saved = source.save_project();
        drain(&mut source, saved);
        let original = source.current_catalog().unwrap();
        let selection = original
            .assets
            .keys()
            .map(|id| browser_entry(PROJECT_BROWSER_SOURCE_ID, id.to_string()))
            .collect::<Vec<_>>();
        assert_eq!(selection.len(), 2);
        let exported = source.export_resource_package(&selection);
        drain(&mut source, exported);
        let bytes = source.take_package_export().expect("verified export");
        let (_to, mut target) = controller_fixture("ImportPack");
        let project = target.current_project_id().unwrap();
        let session = target.session.as_ref().unwrap().clone();
        let documents = session.document_session().unwrap();
        let revision = documents.current_revision().unwrap();
        let selected = |bytes| SelectedPackage {
            project,
            revision,
            bytes,
            destination: ProjectEntryRef::Project { id: project },
        };
        let mut damaged = bytes.clone();
        *damaged.last_mut().unwrap() ^= 1;
        let rejected = target.import_resource_package(selected(damaged));
        let results = drain_scene_tasks(&mut target, rejected);
        assert!(
            results.iter().any(|r| r.error_code.is_some()),
            "{results:?}"
        );
        assert_eq!(documents.current_revision().unwrap(), revision);
        assert!(target.current_catalog().unwrap().assets.is_empty());

        let imported = target.import_resource_package(selected(bytes.clone()));
        drain(&mut target, imported);
        let current = documents.current_revision().unwrap();
        assert_eq!(current.value(), revision.value() + 1);
        let copied = target.current_catalog().unwrap();
        assert_eq!(copied.assets.len(), 2);
        for input in original.assets.values() {
            let output = copied
                .assets
                .values()
                .find(|a| a.kind == input.kind)
                .unwrap();
            assert_eq!(
                output.path.as_str(),
                format!("Imported Package/{}", input.path.as_str())
            );
            assert_ne!(input.id, output.id);
            assert_ne!(input.current_revision, output.current_revision);
            let saved = pollster::block_on(documents.read_execution_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project,
                    asset: output.id,
                    expected_project_revision: current,
                    max_bytes: 2 << 20,
                },
                Some(output.current_revision.unwrap()),
                OperationContext::default(),
            ))
            .unwrap();
            assert_eq!(saved.asset, output.id);
            assert!(!saved.document.bytes.is_empty());
        }
        let rejected = target.import_resource_package(selected(bytes));
        let results = drain_scene_tasks(&mut target, rejected);
        assert!(
            results.iter().any(|r| r.error_code.is_some()),
            "{results:?}"
        );
        assert_eq!(documents.current_revision().unwrap(), current);
        assert_eq!(target.current_catalog().unwrap().assets, copied.assets);
        let undo = target.execute_resource_action(ProjectCommand::Undo, "撤销导入".into());
        drain(&mut target, undo);
        assert!(target.current_catalog().unwrap().assets.is_empty());
        assert!(target.resource_trash().is_empty());
        let save = target.save_project();
        drain(&mut target, save);
        let redo = target.execute_resource_action(ProjectCommand::Redo, "重做导入".into());
        drain(&mut target, redo);
        let save = target.save_project();
        drain(&mut target, save);
        assert_eq!(target.current_catalog().unwrap().assets, copied.assets);
    }

    #[test]
    fn resource_package_choice_does_not_deliver_after_a_confirmed_author_change() {
        let (directory, mut controller) =
            super::super::tests::controller_fixture("PackageLateChoice");
        let project = controller.current_project_id().unwrap();
        let import = |name: &str| ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project { id: project },
            files: vec![ProjectImportFile {
                name: name.into(),
                bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
            }],
        };
        let initial = controller.execute(
            import("first.png"),
            "fixture",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        let asset = controller
            .current_catalog()
            .unwrap()
            .assets
            .values()
            .find(|a| a.path.as_str().ends_with("first.png"))
            .unwrap()
            .id;
        let initial = controller.export_resource_package(&[browser_entry(
            PROJECT_BROWSER_SOURCE_ID,
            asset.to_string(),
        )]);
        finish(&mut controller, initial);
        assert_eq!(controller.package_export_needs_selection().unwrap(), true);
        controller.package_export_selection_started();
        let path = directory.path().join("late.cellpack");
        let initial = controller.execute(
            import("second.png"),
            "actual later edit",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        controller.select_package_export_output(Some(
            crate::resource_exchange_delivery::NativeOutput {
                path: path.to_str().unwrap().into(),
                overwrite: false,
            },
        ));
        let rejected = controller
            .service_package_export_delivery()
            .expect("late source rejects at same Host safe point");
        assert!(rejected.status.contains("原来源失效"), "{rejected:?}");
        assert!(controller.package_export.is_none());
        assert!(!path.exists());
        assert_eq!(
            controller.current_catalog().unwrap().assets.len(),
            2,
            "later accepted edit survives export rejection"
        );
    }

    #[test]
    fn resource_package_controller_roundtrip_and_undo() {
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("PackageRoundtrip");
        let project = controller.current_project_id().unwrap();
        let destination = ProjectEntryRef::Project { id: project };
        let initial = controller.execute(
            ProjectCommand::ImportFiles {
                destination: destination.clone(),
                files: vec![ProjectImportFile {
                    name: "checker.png".into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                }],
            },
            "package fixture",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        let before = controller.current_catalog().unwrap();
        let asset = before
            .assets
            .values()
            .find(|a| a.path.as_str().ends_with("checker.png"))
            .unwrap()
            .id;
        let initial = controller.export_resource_package(&[browser_entry(
            PROJECT_BROWSER_SOURCE_ID,
            asset.to_string(),
        )]);
        finish(&mut controller, initial);
        let bytes = controller.take_package_export().expect("exported bytes");
        let stale_bytes = bytes.clone();
        let selected_revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        #[cfg(feature = "memory-authoring-test")]
        let before_accept = {
            let session = controller.session.as_ref().unwrap();
            (
                session.edit_cursor().unwrap(),
                session.history_state().unwrap(),
            )
        };
        let mut corrupt = bytes.clone();
        *corrupt.last_mut().unwrap() ^= 0x80;
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: destination.clone(),
                bytes: corrupt,
                revision: selected_revision,
            });
        assert!(settle(&mut controller, initial).error_code.is_some());
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            selected_revision.value(),
            "damaged packages must fail before author writes"
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: destination.clone(),
                bytes,
                revision: selected_revision,
            });
        finish(&mut controller, initial);
        assert_eq!(
            controller.current_catalog().unwrap().assets.len(),
            before.assets.len() + 1
        );
        #[cfg(feature = "memory-authoring-test")]
        {
            let session = controller.session.as_ref().unwrap();
            assert_eq!(
                session.current_explorer_snapshot().unwrap().generation,
                selected_revision.value()
            );
            assert_eq!(session.edit_cursor().unwrap().seq, before_accept.0.seq + 1);
            assert_eq!(
                session.history_state().unwrap().undo_len,
                before_accept.1.undo_len + 1
            );
            assert!(controller.model.can_undo);
        }
        let initial = controller.execute(
            ProjectCommand::Undo,
            "undo package",
            CommandCompletionEffects::default(),
        );
        finish(&mut controller, initial);
        assert_eq!(controller.current_catalog().unwrap().assets, before.assets);
        // Session Undo changes EditSeq, not PublishedRevision. Establish a real
        // newer publication before checking the old picker revision below.
        #[cfg(feature = "memory-authoring-test")]
        {
            use cell_id::IdGeneratorExt;
            let session = controller.session.as_ref().unwrap();
            let cursor = session.edit_cursor().unwrap();
            let saved = pollster::block_on(session.save_all_session_edits(
                cell_id::SystemIdGenerator.generate(),
                "Publish a newer picker baseline".into(),
                selected_revision,
                cursor,
            ))
            .unwrap();
            assert_eq!(
                saved.command.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                saved.command.diagnostics
            );
            assert_eq!(saved.saved_through, cursor);
            assert!(
                session.current_explorer_snapshot().unwrap().generation > selected_revision.value()
            );
        }
        let current = controller.current_catalog().unwrap();
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination,
                bytes: stale_bytes,
                revision: selected_revision,
            });
        let rejected = settle(&mut controller, initial);
        assert!(rejected.error_code.is_some(), "{rejected:?}");
        assert_eq!(controller.current_catalog().unwrap(), current);
    }

    #[test]
    #[ignore = "requires CELL_RESOURCE_PACKAGE_PATH pointing to an external .cellpack"]
    fn external_resource_package_imports_through_registered_editor_adapters() {
        let path = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_PATH").expect("set CELL_RESOURCE_PACKAGE_PATH"),
        );
        let bytes = std::fs::read(&path).expect("read external package");
        let (_directory, mut controller) =
            super::super::tests::controller_fixture("ExternalPackageImport");
        let project = controller.current_project_id().unwrap();
        let revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: ProjectEntryRef::Project { id: project },
                revision,
                bytes,
            });
        let outcome = settle(&mut controller, initial);
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        let catalog = controller.current_catalog().unwrap();
        assert!(!catalog.assets.is_empty());
        eprintln!(
            "imported {} resources from {}",
            catalog.assets.len(),
            path.display()
        );
    }

    #[test]
    #[ignore = "writes the explicit CELL_RESOURCE_PACKAGE_TARGET project"]
    fn external_resource_package_imports_into_explicit_project() {
        let package = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_PATH").expect("set CELL_RESOURCE_PACKAGE_PATH"),
        );
        let target = std::path::PathBuf::from(
            std::env::var_os("CELL_RESOURCE_PACKAGE_TARGET")
                .expect("set CELL_RESOURCE_PACKAGE_TARGET"),
        );
        let bytes = std::fs::read(&package).expect("read external package");
        let mut controller = ProjectController::new();
        let initial = controller
            .apply_startup(cell_project::DesktopProjectStartup::parse(
                Some(target.as_os_str()),
                None,
            ))
            .expect("startup opens target");
        let opened = settle(&mut controller, initial);
        assert!(opened.error_code.is_none(), "{opened:?}");
        let project = controller.current_project_id().expect("opened project");
        let before = controller.current_catalog().unwrap().assets.len();
        let revision = cell_project::ProjectRevision::new(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let initial =
            controller.import_resource_package(crate::resource_package_picker::SelectedPackage {
                project,
                destination: ProjectEntryRef::Project { id: project },
                revision,
                bytes,
            });
        let imported = settle(&mut controller, initial);
        assert!(imported.error_code.is_none(), "{imported:?}");
        let after = controller.current_catalog().unwrap().assets.len();
        assert_eq!(after, before + 16);
        eprintln!(
            "imported {} resources into {}",
            after - before,
            target.display()
        );
    }
}
