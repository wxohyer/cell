//! 来源绑定的蓝图操作能力投影；独立只读队列不占作者命令槽位。
use super::*;
use blueprint_editor_frontend::blueprint_availability::{
    BlueprintAvailability, BlueprintOperationState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CapabilityKey {
    context: crate::blueprint_actions::BlueprintEditContext,
    cursor: cell_project::ProjectEditCursor,
    binding: u64,
    writable: bool,
    epoch: u64,
}
struct CapabilityReply {
    key: CapabilityKey,
    session: ProjectSessionHandle,
    result: Result<cell_project::ProjectEffectiveCapabilities, ProjectSessionPortError>,
}
pub(super) struct BlueprintCapabilityState {
    tasks: ProjectTaskHost<CapabilityReply>,
    pending: Option<CapabilityKey>,
    cached: Option<(
        CapabilityKey,
        Result<cell_project::ProjectEffectiveCapabilities, ProjectSessionPortError>,
    )>,
    attempted: Option<CapabilityKey>,
    retries: u8,
    retry_due: Option<web_time::Instant>,
    epoch: u64,
    observed_access: Option<bool>,
}
impl Default for BlueprintCapabilityState {
    fn default() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            pending: None,
            cached: None,
            attempted: None,
            retries: 0,
            retry_due: None,
            epoch: 0,
            observed_access: None,
        }
    }
}
impl BlueprintCapabilityState {
    pub(super) fn set_host_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn needs_poll(&self) -> bool {
        self.tasks.is_pending() || self.retry_due.is_some()
    }
    pub(super) fn worker_pending(&self) -> bool {
        self.tasks.is_pending()
    }
    pub(super) fn retire(&mut self) {
        // 旧只读回执仍须排空，不能清掉 task host 再开启无限旧读取。
        self.cached = None;
        self.attempted = None;
        self.retry_due = None;
        self.retries = 0;
        self.epoch = self.epoch.wrapping_add(1);
    }
}
fn unavailable(
    context: Option<crate::blueprint_actions::BlueprintEditContext>,
    reason: &str,
) -> BlueprintAvailability {
    BlueprintAvailability {
        context,
        blocked_reason: Some(reason.into()),
        ..Default::default()
    }
}
fn pending(
    context: Option<crate::blueprint_actions::BlueprintEditContext>,
    reason: &str,
) -> BlueprintAvailability {
    BlueprintAvailability {
        pending: true,
        ..unavailable(context, reason)
    }
}
impl ProjectController {
    fn blueprint_capability_key(&self) -> Option<CapabilityKey> {
        let context = self.blueprint_edit_context()?;
        let cursor = self.session.as_ref()?.author_cursor().ok().flatten()?;
        Some(CapabilityKey {
            context,
            cursor,
            binding: self.session_binding_generation,
            writable: self.project_write_access_for_presentation(),
            epoch: self.authoring.blueprint_capabilities.epoch,
        })
    }
    pub(crate) fn invalidate_blueprint_operation_availability(&mut self) {
        self.authoring.blueprint_capabilities.retire();
    }

    /// 经验证的本地几何/标量回执只推进了修订与游标，不改变资产的有效操作权限；
    /// 直接推进已命中基线的能力缓存键，避免拖动结束后触发多余的 pending -> ready 抖动。
    pub(in crate::project_controller) fn advance_blueprint_capabilities_for_local_edit(
        &mut self,
        before: crate::blueprint_actions::BlueprintEditContext,
        after: crate::blueprint_actions::BlueprintEditContext,
        cursor: Option<cell_project::ProjectEditCursor>,
    ) {
        let Some(cursor) = cursor else {
            return;
        };
        if !before.same_graph(after) {
            return;
        }
        let binding = self.session_binding_generation;
        let writable = self.project_write_access_for_presentation();
        let epoch = self.authoring.blueprint_capabilities.epoch;
        if let Some((cached_key, result)) = &mut self.authoring.blueprint_capabilities.cached
            && result.is_ok()
            && cached_key.context == before
            && cached_key.binding == binding
            && cached_key.writable == writable
            && cached_key.epoch == epoch
        {
            let next_key = CapabilityKey {
                context: after,
                cursor,
                binding,
                writable,
                epoch,
            };
            *cached_key = next_key;
            self.authoring.blueprint_capabilities.attempted = Some(next_key);
            self.authoring.blueprint_capabilities.retry_due = None;
            self.authoring.blueprint_capabilities.retries = 0;
        }
    }

    /// Embedded Logic and standalone documents have different command parameters
    /// even when they advertise the same operation name.
    pub(crate) fn standalone_blueprint_document(&self) -> bool {
        self.active_document().is_some_and(|(asset, kind)| {
            kind == EditorKind::Blueprint
                && self
                    .blueprint_edit_context()
                    .is_some_and(|context| context.asset == asset)
        }) && self
            .session
            .as_ref()
            .is_some_and(|session| session.document_session().is_some())
    }

    /// The v3 document command port rejects preparation during publication.
    /// Keep projecting the accepted definition while the same writer is busy.
    pub(crate) fn blueprint_member_availability(&mut self) -> BlueprintAvailability {
        let mut availability = self.blueprint_operation_availability();
        if self
            .session
            .as_ref()
            .is_some_and(|source| self.document_recovery.publishing_for(source))
        {
            availability.pending = true;
            availability.blocked_reason = Some("正在同步上一笔修改…".into());
        }
        availability
    }

    /// 只读能力按完整来源只派发一次；每帧仅比较缓存键，不同步查询文档或能力。
    pub(crate) fn blueprint_operation_availability(&mut self) -> BlueprintAvailability {
        let context = self.blueprint_edit_context();
        if self.blueprint_author_admission_pending() {
            return pending(context, "正在处理项目操作，请稍候");
        }
        let writable = self.project_write_access_for_presentation();
        if self.authoring.blueprint_capabilities.observed_access != Some(writable) {
            self.authoring.blueprint_capabilities.retire();
            self.authoring.blueprint_capabilities.observed_access = Some(writable);
        }
        if self.has_open_project() && !writable {
            let (reason, is_pending) = match self.session.as_ref().map(|s| s.access_mode()) {
                Some(Ok(ProjectAccessMode::ReadOnly)) => ("当前项目只读，无法修改蓝图", false),
                Some(Err(error)) if error.code() == ProjectSessionErrorCode::PermissionDenied => {
                    ("没有修改当前项目的权限", false)
                }
                _ => ("正在核对项目访问状态，请稍候", true),
            };
            let mut state = unavailable(context, reason);
            state.pending = is_pending;
            return state;
        }
        if context.is_none() {
            return unavailable(None, "请先打开一个蓝图，等待画布加载完成");
        }
        if self.blueprint_author_admission_pending() {
            return pending(context, "正在处理项目操作，请稍候");
        }
        if !self.project_write_access_for_presentation() {
            return unavailable(context, "当前项目只读，无法修改蓝图");
        }
        let Some(key) = self.blueprint_capability_key() else {
            return unavailable(context, "当前项目尚未提供此蓝图的编辑能力");
        };
        self.refresh_blueprint_operation_capabilities(key);
        let Some((cached_key, result)) = &self.authoring.blueprint_capabilities.cached else {
            return pending(context, "正在核对可用操作，请稍候");
        };
        if *cached_key != key {
            return pending(context, "正在核对可用操作，请稍候");
        }
        let capabilities = match result {
            Ok(value) => value,
            Err(error) => {
                let mut state = unavailable(
                    context,
                    if self.authoring.blueprint_capabilities.retry_due.is_some() {
                        "正在等待项目状态就绪，请稍候"
                    } else {
                        capability_error_message(error.code())
                    },
                );
                state.pending = self.authoring.blueprint_capabilities.retry_due.is_some();
                return state;
            }
        };
        let mut operations = BTreeMap::new();
        for operation in &capabilities.domain_operations {
            let enabled = operation.supported && operation.implemented && operation.authorized;
            operations.insert(
                operation.operation.clone(),
                BlueprintOperationState {
                    enabled,
                    reason: (!enabled).then(|| {
                        if !operation.authorized {
                            return "没有修改此蓝图的权限".into();
                        }
                        match operation.reason.as_deref() {
                            Some("permission_denied") => "没有修改此蓝图的权限",
                            Some("read_only") => "当前项目只读，无法修改蓝图",
                            _ => "当前项目暂不支持此操作",
                        }
                        .into()
                    }),
                },
            );
        }
        for (name, tag, available, empty_reason) in [
            ("project.save", "save_all", true, "当前没有待保存的修改"),
            (
                "project.undo",
                "undo",
                self.can_undo(),
                "当前没有可撤销的操作",
            ),
            (
                "project.redo",
                "redo",
                self.can_redo(),
                "当前没有可重做的操作",
            ),
        ] {
            let supported = capabilities
                .commands
                .iter()
                .any(|c| c.tag == tag && c.supported && c.implemented && c.authorized);
            operations.insert(
                name.into(),
                BlueprintOperationState {
                    enabled: supported && available,
                    reason: (!supported || !available).then(|| {
                        if !available {
                            empty_reason.into()
                        } else {
                            "当前项目不允许此操作".into()
                        }
                    }),
                },
            );
        }
        BlueprintAvailability {
            context,
            pending: false,
            blocked_reason: None,
            layout_only_organization: self.standalone_blueprint_document(),
            connected_create: self.standalone_blueprint_document(),
            operations,
        }
    }
    fn refresh_blueprint_operation_capabilities(&mut self, key: CapabilityKey) {
        if self.authoring.blueprint_capabilities.tasks.is_pending() {
            return;
        }
        if self.authoring.blueprint_capabilities.attempted == Some(key) {
            return;
        }
        if self
            .authoring.blueprint_capabilities
            .retry_due
            .is_some_and(|due| web_time::Instant::now() < due)
        {
            return;
        }
        self.authoring.blueprint_capabilities.retry_due = None;
        // 等原有只读 lane 归还来源门，不为已知的本机读取占用消耗 Busy 重试预算。
        if self.background_read_in_flight() {
            return;
        }
        if self
            .authoring.blueprint_capabilities
            .cached
            .as_ref()
            .is_some_and(|(old, _)| *old != key)
        {
            self.authoring.blueprint_capabilities.cached = None;
            self.authoring.blueprint_capabilities.retries = 0;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        // 先保存访问显示事实，worker 借用 Session 时不把暂时 Busy 误当权限撤销。
        let _ = self.has_project_write_access();
        let dispatched = self
            .authoring.blueprint_capabilities
            .tasks
            .dispatch(move || async move {
                let result = async {
                    if session.author_cursor()? != Some(key.cursor) {
                        return Err(capability_conflict());
                    }
                    let value = session
                        .query_effective_capabilities(
                            cell_project::ProjectEffectiveCapabilitiesQuery {
                                project: key.context.project,
                                expected_revision: key.context.project_revision,
                                expected_cursor: key.cursor,
                                asset: Some(key.context.asset),
                                create_kinds: Vec::new(),
                            },
                        )
                        .await?;
                    if session.author_cursor()? != Some(key.cursor)
                        || value.project != key.context.project
                        || value.revision != key.context.project_revision
                        || value.cursor != key.cursor
                        || value.asset != Some(key.context.asset)
                    {
                        return Err(capability_conflict());
                    }
                    Ok(value)
                }
                .await;
                CapabilityReply {
                    key,
                    session,
                    result,
                }
            });
        match dispatched {
            Ok(ProjectTaskDispatch::Pending) => {
                self.authoring.blueprint_capabilities.pending = Some(key);
                self.authoring.blueprint_capabilities.attempted = Some(key);
            }
            Err(error) => {
                self.authoring.blueprint_capabilities.attempted = Some(key);
                self.authoring.blueprint_capabilities.cached = Some((
                    key,
                    Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Internal,
                        "blueprint capability task",
                        error.to_string(),
                    )),
                ));
            }
            Ok(ProjectTaskDispatch::Busy) => {}
        }
    }
    pub(super) fn poll_blueprint_operation_capabilities(
        &mut self,
    ) -> Option<ProjectControllerOutcome> {
        let event = self.authoring.blueprint_capabilities.tasks.poll();
        if let Some(event) = event {
            let pending = self.authoring.blueprint_capabilities.pending.take();
            match event {
                Ok(reply) => {
                    let current = self
                        .session
                        .as_ref()
                        .is_some_and(|s| ProjectSessionHandle::ptr_eq(s, &reply.session))
                        && self.blueprint_capability_key() == Some(reply.key);
                    if current {
                        let transient = reply.result.as_ref().err().is_some_and(|e| {
                            matches!(
                                e.code(),
                                ProjectSessionErrorCode::Busy
                                    | ProjectSessionErrorCode::RevisionConflict
                            )
                        });
                        self.authoring.blueprint_capabilities.cached = Some((reply.key, reply.result));
                        if transient && self.authoring.blueprint_capabilities.retries < 3 {
                            self.authoring.blueprint_capabilities.retries += 1;
                            self.authoring.blueprint_capabilities.attempted = None;
                            self.authoring.blueprint_capabilities.retry_due = Some(
                                web_time::Instant::now() + std::time::Duration::from_millis(24),
                            );
                        }
                    } else {
                        self.authoring.blueprint_capabilities.attempted = None;
                    }
                }
                Err(error) => {
                    let current =
                        pending.filter(|key| self.blueprint_capability_key() == Some(*key));
                    self.authoring.blueprint_capabilities.cached = current.map(|key| {
                        (
                            key,
                            Err(ProjectSessionPortError::new(
                                ProjectSessionErrorCode::Internal,
                                "blueprint capability task",
                                error.to_string(),
                            )),
                        )
                    });
                    if current.is_none() {
                        self.authoring.blueprint_capabilities.attempted = None;
                    }
                    // 明确失败留在该来源的 attempted，不每帧重新生成任务。
                }
            }
            return Some(ProjectControllerOutcome {
                blueprint_capabilities_changed: true,
                ..Default::default()
            });
        }
        if self
            .authoring.blueprint_capabilities
            .retry_due
            .is_some_and(|due| web_time::Instant::now() >= due)
            && !self.blueprint_author_admission_pending()
            && let Some(key) = self.blueprint_capability_key()
        {
            self.refresh_blueprint_operation_capabilities(key);
        }
        None
    }
}
fn capability_conflict() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::RevisionConflict,
        "blueprint capability",
        "author source changed",
    )
}
pub(super) fn capability_error_message(code: ProjectSessionErrorCode) -> &'static str {
    match code {
        ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::LeaseBusy => {
            "项目暂忙，操作状态未就绪，请稍后重新打开蓝图"
        }
        ProjectSessionErrorCode::PermissionDenied
        | ProjectSessionErrorCode::AuthenticationRequired => "没有读取此蓝图操作权限的授权",
        ProjectSessionErrorCode::ReadOnly => "当前项目只读，无法修改蓝图",
        ProjectSessionErrorCode::RevisionConflict | ProjectSessionErrorCode::ExternalConflict => {
            "蓝图来源已更新，请等待重新加载"
        }
        ProjectSessionErrorCode::Unsupported => "当前项目尚未提供此蓝图的编辑能力",
        _ => "暂时无法确认蓝图可用操作，请重新打开蓝图后重试",
    }
}
