//! Disposable read-only function-library projection and explicit local grant intents.
//! The shell owns scope checks, execution grants and mounting in the existing overlay.
use std::collections::BTreeSet;
#[cfg(target_arch = "wasm32")]
use std::rc::{Rc as SessionRc, Weak as SessionWeak};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc as SessionRc, Weak as SessionWeak};

use blueprint_editor::{LibraryCatalogEntry, LibraryPackageSource};
use cell_project::{
    ProjectRevision, ProjectSessionErrorCode, ProjectSessionHandle, ProjectSessionPort,
    ProjectSessionPortError,
    task_host::{ProjectTaskCompletionWaker, ProjectTaskDispatch, ProjectTaskHost},
};
use cell_storage::OperationContext;
use db::ProjectId;
use eui::widgets::ScrollView;
use eui::{
    Button, FrameContainer, HBox, Label, Modal, SizeBox, Theme, UiAction, UiActionKind, VBox,
    Widget, WidgetId, WidgetRef,
};

use crate::function_library_catalog::{ProjectFunctionPackage, read_project_function_catalog};

#[derive(Clone, Debug)]
pub(super) enum FunctionLibraryAction {
    Rebind {
        action: crate::blueprint_actions::BlueprintEditAction,
    },
    /// The shell supplies its current revision; the last directory baseline may be stale.
    Refresh { project: ProjectId, generation: u64 },
    Grant {
        project: ProjectId,
        generation: u64,
        package_source: LibraryPackageSource,
        digest: String,
    },
    Revoke {
        project: ProjectId,
        generation: u64,
        package_source: LibraryPackageSource,
        digest: String,
    },
}
#[derive(Clone)]
pub(super) struct FunctionLibraryRebindTarget {
    pub context: crate::blueprint_actions::BlueprintEditContext,
    pub node: blueprint_editor::NodeId,
    pub reference: cell_blueprint_function::ExactCallableRef,
    pub source: Option<LibraryPackageSource>,
}
#[derive(Clone)]
struct Origin {
    project: ProjectId,
    // A disposable projection must not keep a closed project's source lease alive.
    session: SessionWeak<ProjectSessionObject>,
    expected_revision: ProjectRevision,
    generation: u64,
}
#[cfg(not(target_arch = "wasm32"))]
type ProjectSessionObject = dyn ProjectSessionPort + Send + Sync;
#[cfg(target_arch = "wasm32")]
type ProjectSessionObject = dyn ProjectSessionPort;
struct Reply {
    request: u64,
    project: ProjectId,
    generation: u64,
    result: Result<Vec<ProjectFunctionPackage>, ProjectSessionPortError>,
}
struct Actions {
    modal: WidgetId,
    close: WidgetId,
    refresh: WidgetId,
    rows: Vec<(WidgetId, FunctionLibraryAction)>,
}

pub(super) struct FunctionLibraryUi {
    tasks: ProjectTaskHost<Reply>,
    execution_tasks: ProjectTaskHost<
        Result<
            crate::function_package_execution::VerifiedFunctionPackageExecution,
            ProjectSessionPortError,
        >,
    >,
    execution_context: Option<OperationContext>,
    origin: Option<Origin>,
    context: Option<OperationContext>,
    request: u64,
    queued: bool,
    packages: Vec<ProjectFunctionPackage>,
    visible: bool,
    dirty_view: bool,
    status: &'static str,
    actions: Option<Actions>,
    rendered_grants: BTreeSet<String>,
    rebind_target: Option<FunctionLibraryRebindTarget>,
    new_baseline_requested: bool,
}
impl FunctionLibraryUi {
    pub(super) fn new() -> Self {
        Self {
            tasks: ProjectTaskHost::new(),
            execution_tasks: ProjectTaskHost::new(),
            execution_context: None,
            origin: None,
            context: None,
            request: 0,
            queued: false,
            packages: Vec::new(),
            visible: false,
            dirty_view: true,
            status: "",
            actions: None,
            rendered_grants: BTreeSet::new(),
            rebind_target: None,
            new_baseline_requested: false,
        }
    }
    pub(super) fn set_waker(&self, waker: ProjectTaskCompletionWaker) {
        self.tasks.set_completion_waker(Some(waker.clone()));
        self.execution_tasks.set_completion_waker(Some(waker));
    }
    pub(super) fn is_pending(&self) -> bool {
        self.tasks.is_pending() || self.queued || self.execution_tasks.is_pending()
    }
    /// Call only when the shell's package stamp or project/session scope changes.
    /// A newer request cancels and supersedes the previous read; it never grants execution.
    pub(super) fn request_refresh(
        &mut self,
        project: ProjectId,
        session: ProjectSessionHandle,
        expected_revision: ProjectRevision,
        generation: u64,
        packages_present: bool,
    ) {
        self.cancel_read();
        self.new_baseline_requested = false;
        self.origin = Some(Origin {
            project,
            session: SessionRc::downgrade(&session),
            expected_revision,
            generation,
        });
        self.packages.clear();
        self.actions = None;
        self.status = if packages_present {
            "正在读取项目函数库…"
        } else {
            ""
        };
        self.queued = packages_present;
        self.dirty_view = true;
        self.dispatch();
    }
    /// Retire the scope on project close; a late completion cannot repopulate the catalog.
    pub(super) fn detach(&mut self) {
        self.cancel_read();
        if let Some(context) = self.execution_context.take() {
            context.cancellation.cancel();
        }
        // Completed verification receipts own their original Session proof.
        // Retire them now, so a close/open need not wait for another UI frame.
        while self.execution_tasks.poll().is_some() {}
        self.new_baseline_requested = false;
        self.origin = None;
        self.rebind_target = None;
        self.packages.clear();
        self.queued = false;
        self.visible = false;
        self.actions = None;
        self.status = "";
        self.dirty_view = true;
    }
    fn cancel_read(&mut self) {
        if let Some(context) = self.context.take() {
            context.cancellation.cancel();
        }
        self.request = self
            .request
            .checked_add(1)
            .expect("function catalog request identity exhausted");
    }
    fn dispatch(&mut self) -> bool {
        if !self.queued || self.tasks.is_pending() {
            return false;
        }
        let Some(origin) = self.origin.clone() else {
            self.queued = false;
            return false;
        };
        let Some(session) = origin.session.upgrade() else {
            self.detach();
            return false;
        };
        let context = OperationContext::default().with_budget(16 * 1024 * 1024);
        self.context = Some(context.clone());
        let request = self.request;
        match self.tasks.dispatch(move || async move {
            let result = read_project_function_catalog(
                session.as_ref(),
                origin.project,
                origin.expected_revision,
                context,
            )
            .await;
            Reply {
                request,
                project: origin.project,
                generation: origin.generation,
                result,
            }
        }) {
            Ok(ProjectTaskDispatch::Pending) => {
                self.queued = false;
            }
            Ok(ProjectTaskDispatch::Busy) => return false,
            Err(_) => {
                self.queued = false;
                self.context = None;
                self.status = "暂时无法读取函数库，请重新读取。";
            }
        }
        self.dirty_view = true;
        true
    }
    /// Always poll, including while hidden, to retire cancelled work before dispatching the newest scope.
    pub(super) fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.tasks.poll() {
            match event {
                Ok(reply)
                    if reply.request == self.request
                        && self.origin.as_ref().is_some_and(|origin| {
                            origin.project == reply.project && origin.generation == reply.generation
                        }) =>
                {
                    self.context = None;
                    match reply.result {
                        Ok(packages) if packages.len() <= 32 => {
                            self.packages = packages;
                            self.status = "";
                        }
                        Ok(_) => {
                            self.packages.clear();
                            self.status = "项目函数包超过目录上限，请减少后重新读取。";
                        }
                        Err(error) => {
                            self.new_baseline_requested =
                                error.code() == ProjectSessionErrorCode::RevisionConflict;
                            self.packages.clear();
                            self.status = read_error(error.code());
                        }
                    }
                    self.actions = None;
                    self.dirty_view = true;
                    changed = true;
                }
                Err(_) if !self.queued && self.origin.is_some() => {
                    self.context = None;
                    self.packages.clear();
                    self.status = "暂时无法读取函数库，请重新读取。";
                    self.actions = None;
                    self.dirty_view = true;
                    changed = true;
                }
                _ => {}
            }
        }
        self.dispatch() || changed
    }
    pub(super) fn request_execution_verification(
        &mut self,
        session: ProjectSessionHandle,
        intent: crate::function_package_execution::FunctionPackageExecutionIntent,
    ) -> Result<(), String> {
        if self.execution_tasks.is_pending() {
            return Err("函数包授权核对正在进行，请稍后重试".into());
        }
        let context = OperationContext::default();
        let task_context = context.clone();
        match self
            .execution_tasks
            .dispatch(move || async move {
                crate::function_package_execution::verify_function_package_execution(
                    session,
                    intent,
                    task_context,
                )
                .await
            })
            .map_err(|error| format!("无法核对函数包授权：{error}"))?
        {
            ProjectTaskDispatch::Pending => {
                self.execution_context = Some(context);
                self.dirty_view = true;
                Ok(())
            }
            ProjectTaskDispatch::Busy => Err("函数包授权核对正在进行，请稍后重试".into()),
        }
    }
    pub(super) fn poll_execution_verification(
        &mut self,
    ) -> Option<
        Result<
            crate::function_package_execution::VerifiedFunctionPackageExecution,
            ProjectSessionPortError,
        >,
    > {
        let event = self.execution_tasks.poll()?;
        self.execution_context = None;
        self.dirty_view = true;
        Some(event.unwrap_or_else(|error| {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::Internal,
                "verify function package execution",
                error.to_string(),
            ))
        }))
    }
    pub(super) fn catalog(&self) -> Vec<LibraryCatalogEntry> {
        self.packages
            .iter()
            .flat_map(|package| package.entries.iter().cloned())
            .collect()
    }
    pub(super) fn take_new_baseline_request(&mut self) -> bool {
        std::mem::take(&mut self.new_baseline_requested)
    }
    pub(super) fn set_rebind_target(&mut self, target: Option<FunctionLibraryRebindTarget>) {
        self.rebind_target = target;
        self.dirty_view = true;
    }
    pub(super) fn show(&mut self) {
        self.visible = true;
        self.dirty_view = true;
    }
    pub(super) fn hide(&mut self) {
        self.visible = false;
        self.actions = None;
        self.dirty_view = true;
    }
    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(super) fn handle_action(&mut self, action: &UiAction) -> Option<FunctionLibraryAction> {
        if !self.visible {
            return None;
        }
        let ids = self.actions.as_ref()?;
        if (action.source == ids.modal && action.kind == UiActionKind::Dismissed)
            || (action.source == ids.close && action.kind == UiActionKind::Activated)
        {
            self.hide();
            return None;
        }
        if action.kind != UiActionKind::Activated {
            return None;
        }
        if action.source == ids.refresh {
            return (!self.is_pending())
                .then(|| self.origin.as_ref())
                .flatten()
                .map(|origin| FunctionLibraryAction::Refresh {
                    project: origin.project,
                    generation: origin.generation,
                });
        }
        if self.is_pending() {
            return None;
        }
        let intent = ids
            .rows
            .iter()
            .find(|(id, _)| *id == action.source)?
            .1
            .clone();
        self.dirty_view = true;
        Some(intent)
    }
    /// Some replaces the mounted root, including an invisible Modal after hide/detach.
    pub(super) fn take_root(
        &mut self,
        theme: &Theme,
        approved_digests: &BTreeSet<String>,
    ) -> Option<WidgetRef> {
        if self.rendered_grants != *approved_digests {
            self.rendered_grants = approved_digests.clone();
            self.dirty_view = true;
        }
        if !self.dirty_view {
            return None;
        }
        self.dirty_view = false;
        let pending = self.is_pending();
        let mut content = VBox::new();
        content.set_padding(math::Vec2::splat(20.));
        content.set_gap(10.).expect("finite library spacing");
        content.push(label("项目函数库", theme));
        content.push(label(
            "授权仅对当前应用会话、当前项目和这个精确函数包有效。",
            theme,
        ));
        content.push(label(
            "导入和浏览不会执行函数；撤销授权后，后续执行需重新授权。",
            theme,
        ));
        let mut rows = VBox::new();
        rows.set_gap(10.).expect("finite library spacing");
        let mut row_actions = Vec::new();
        if self.packages.is_empty() {
            rows.push(label(
                if self.origin.is_none() {
                    "请先打开一个项目。"
                } else if pending {
                    "正在读取…"
                } else if !self.status.is_empty() {
                    self.status
                } else {
                    "暂无项目函数库。请在“文件”菜单导入 .cellfn 文件。"
                },
                theme,
            ));
        }
        for package in &self.packages {
            let mut row = VBox::new();
            row.set_padding(math::Vec2::splat(10.));
            row.set_gap(4.).expect("finite library spacing");
            row.push(label(
                format!(
                    "{}  ·  {}",
                    short(&package.descriptor.library.name, 24),
                    short(&package.descriptor.library.version, 20)
                ),
                theme,
            ));
            row.push(label(
                format!("来源：{}", short(&package.relative_path, 36)),
                theme,
            ));
            row.push(label(
                format!(
                    "包标识：{}  ·  {} 个函数",
                    short(
                        package
                            .descriptor
                            .package_digest
                            .strip_prefix("sha256:")
                            .unwrap_or(&package.descriptor.package_digest),
                        12
                    ),
                    package.entries.len()
                ),
                theme,
            ));
            let names = package
                .descriptor
                .library
                .functions
                .iter()
                .take(3)
                .map(|function| short(&function.name, 12))
                .collect::<Vec<_>>()
                .join("、");
            row.push(label(
                format!(
                    "函数：{}{}",
                    names,
                    if package.entries.len() > 3 { "…" } else { "" }
                ),
                theme,
            ));
            let approved = approved_digests.contains(&package.descriptor.package_digest);
            let mut button = Button::new(if approved {
                "撤销执行授权"
            } else {
                "允许本次执行"
            });
            button.apply_theme(theme);
            button.set_enabled(!pending && self.origin.is_some());
            if let Some(origin) = &self.origin {
                let intent = if approved {
                    FunctionLibraryAction::Revoke {
                        project: origin.project,
                        generation: origin.generation,
                        package_source: package.source,
                        digest: package.descriptor.package_digest.clone(),
                    }
                } else {
                    FunctionLibraryAction::Grant {
                        project: origin.project,
                        generation: origin.generation,
                        package_source: package.source,
                        digest: package.descriptor.package_digest.clone(),
                    }
                };
                row_actions.push((button.id(), intent));
            }
            row.push(button);
            if let Some(target) = &self.rebind_target
                && let Some(entry) = package.entries.iter().find(|entry| {
                    entry.reference.identity.function_id == target.reference.identity.function_id
                        && entry.library.id == target.reference.identity.library.id
                        && entry.library.namespace == target.reference.identity.library.namespace
                })
            {
                let restore = entry.reference == target.reference;
                let mode = if restore {
                    blueprint_editor::function_library::LibraryRebindMode::RestoreExact
                } else {
                    blueprint_editor::function_library::LibraryRebindMode::CompatibleUpgrade
                };
                let mut rebind = Button::new(if restore {
                    "用此包恢复选中函数库"
                } else {
                    "将选中函数库升级到此包"
                });
                rebind.apply_theme(theme);
                rebind.set_enabled(!pending);
                row_actions.push((
                    rebind.id(),
                    FunctionLibraryAction::Rebind {
                        action: crate::blueprint_actions::BlueprintEditAction {
                            context: target.context,
                            kind: blueprint_editor::BlueprintEditKind::RebindLibraryCall {
                                node: target.node,
                                expected_reference: target.reference.clone(),
                                expected_source: target.source,
                                source: package.source,
                                mode,
                            },
                        },
                    },
                ));
                row.push(rebind);
                row.push(label(
                    "恢复或升级会一次更新同库的所有使用节点；接口变化会被拒绝。",
                    theme,
                ));
            }
            let mut frame = FrameContainer::themed(eui::frame::FrameRole::Group, Box::new(row));
            frame.apply_theme(theme);
            rows.push(frame);
        }
        let mut scroll = ScrollView::with_content(Box::new(rows));
        scroll.apply_theme(theme);
        scroll.set_allow_horizontal_scroll(false);
        let mut viewport = SizeBox::new().with_child(scroll);
        viewport.set_height(Some(if self.packages.is_empty() { 72. } else { 300. }));
        content.push(viewport);
        let mut buttons = HBox::new();
        buttons.set_gap(8.).expect("finite library spacing");
        let mut refresh = Button::new("重新读取");
        refresh.apply_theme(theme);
        refresh.set_enabled(!pending && self.origin.is_some());
        let refresh_id = refresh.id();
        buttons.push(refresh);
        let mut close = Button::new("关闭");
        close.apply_theme(theme);
        let close_id = close.id();
        buttons.push(close);
        content.push(buttons);
        let mut frame = FrameContainer::themed(eui::frame::FrameRole::Window, Box::new(content));
        frame.apply_theme(theme);
        let mut sized = SizeBox::new().with_child(frame);
        sized.set_width(Some(660.));
        sized.set_max_width(Some(660.));
        let mut modal = Modal::new(Box::new(sized));
        modal.apply_theme(theme);
        modal.set_dismiss_on_background(false);
        modal.set_dismiss_on_escape(true);
        modal.set_visible(self.visible);
        self.actions = self.visible.then_some(Actions {
            modal: modal.id(),
            close: close_id,
            refresh: refresh_id,
            rows: row_actions,
        });
        Some(Box::new(modal))
    }
}
impl Drop for FunctionLibraryUi {
    fn drop(&mut self) {
        if let Some(context) = &self.execution_context {
            context.cancellation.cancel();
        }
        if let Some(context) = &self.context {
            context.cancellation.cancel();
        }
    }
}
fn label(text: impl Into<String>, theme: &Theme) -> Label {
    let mut label = Label::new(text);
    label.apply_theme(theme);
    label
}
fn short(text: &str, limit: usize) -> String {
    let mut chars = text.chars();
    let mut result: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}
fn read_error(code: ProjectSessionErrorCode) -> &'static str {
    match code {
        ProjectSessionErrorCode::PermissionDenied
        | ProjectSessionErrorCode::AuthenticationRequired => "当前没有读取函数库的权限。",
        ProjectSessionErrorCode::RevisionConflict | ProjectSessionErrorCode::ExternalConflict => {
            "项目内容已改变，请重新读取。"
        }
        ProjectSessionErrorCode::Busy | ProjectSessionErrorCode::LeaseBusy => {
            "项目正在处理其他操作，请稍后重新读取。"
        }
        ProjectSessionErrorCode::BudgetExceeded => "函数库目录超过读取上限。",
        ProjectSessionErrorCode::Cancelled => "读取已取消，可重新读取。",
        ProjectSessionErrorCode::NotFound => "函数包已不可用，请重新读取。",
        _ => "暂时无法读取函数库，请重新读取。",
    }
}
