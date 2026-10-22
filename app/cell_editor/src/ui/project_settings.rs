//! A retained project settings tab. The form owns only a disposable Draft;
//! project.json publication and accepted state belong to ProjectSession.
use super::*;
use crate::project_controller::project_settings::{
    SettingsProgress, SettingsWrite, SettingsWriteReceipt,
};
use cell_project::{
    AuthorizedAssetEntry, ProjectAssetQuery, ProjectEntrypointQuery, ProjectEntrypointView,
    ProjectRevision, ProjectSettingsQuery, ProjectSettingsView, task_host::ProjectTaskHost,
};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{Button, Label, Select, SelectOption, TextInput, UiAction};
use eui_components::{WorkbenchView, WorkbenchViewGrid};

#[path = "project_settings/actions.rs"]
mod actions;
#[path = "project_settings/read.rs"]
mod read;
#[path = "project_settings/view.rs"]
mod view;

const MAX_CHOICES: usize = 8192;
thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("cell-editor", "project-settings", 3,
        include_str!("../../ui/project-settings.eui.xml"), include_str!("../../ui/project-settings.eui.css"))
        .expect("valid project settings template");
    static CONFIRM: ParsedTemplate = ParsedTemplate::parse("cell-editor", "project-settings-confirm", 1,
        include_str!("../../ui/project-settings-confirm.eui.xml"), include_str!("../../ui/project-settings.eui.css"))
        .expect("valid settings confirmation template");
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lease {
    project: db::ProjectId,
    revision: ProjectRevision,
    session: u64,
    sequence: u64,
    edit: Option<cell_project::ProjectEditCursor>,
}
struct Snapshot {
    lease: Lease,
    source: cell_project::ProjectSessionHandle,
    settings: ProjectSettingsView,
    assets: Vec<AuthorizedAssetEntry>,
}
#[derive(Clone, Copy)]
struct FormIds {
    navigation: WidgetId,
    pages: WidgetId,
    scroll: WidgetId,
    heading: WidgetId,
    subheading: WidgetId,
    name: WidgetId,
    author: WidgetId,
    description: WidgetId,
    version: WidgetId,
    raytracing_enabled: WidgetId,
    icon: WidgetId,
    icon_preview: WidgetId,
    project_name: WidgetId,
    location: WidgetId,
    project_id: WidgetId,
    name_error: WidgetId,
    choice: WidgetId,
    kind: WidgetId,
    path: WidgetId,
    locate: WidgetId,
    clear: WidgetId,
    status: WidgetId,
    apply: WidgetId,
    refresh: WidgetId,
    discard: WidgetId,
    notice: WidgetId,
    notice_text: WidgetId,
    reload: WidgetId,
    reload_visible: WidgetId,
}
#[derive(Clone, Copy)]
struct ConfirmIds {
    save: WidgetId,
    discard: WidgetId,
    cancel: WidgetId,
}
#[derive(Clone, Copy)]
enum ConfirmIntent {
    Close,
    Reload,
    Command(CellEditorCommand),
}
#[derive(Clone, Copy)]
enum AfterWrite {
    Close,
    Command(CellEditorCommand),
}
struct PendingWrite {
    lease: Lease,
    source: cell_project::ProjectSessionHandle,
    receipt: SettingsWriteReceipt,
    submitted: Option<db::ProjectSettings>,
    after: Option<AfterWrite>,
}
#[derive(Clone)]
enum ReadPhase {
    Revision,
    Settings,
    Entry,
    Assets(ProjectAssetQuery),
    VerifyEntry,
    VerifySettings,
}
enum ReadReply {
    Revision(ProjectRevision, Option<cell_project::ProjectEditCursor>),
    Settings(ProjectSettingsView),
    Entry(ProjectEntrypointView),
    Assets(cell_project::ProjectAssetPage),
}
struct ReadProgress {
    phase: ReadPhase,
    settings: Option<ProjectSettingsView>,
    entry: Option<ProjectEntrypointView>,
    assets: Vec<AuthorizedAssetEntry>,
    seen: std::collections::BTreeSet<db::AssetId>,
    pages: usize,
    bytes: usize,
}
impl Default for ReadProgress {
    fn default() -> Self {
        Self {
            phase: ReadPhase::Revision,
            settings: None,
            entry: None,
            assets: Vec::new(),
            seen: Default::default(),
            pages: 0,
            bytes: 0,
        }
    }
}
struct ReadError {
    message: String,
    retryable: bool,
}
impl From<&str> for ReadError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}
impl From<String> for ReadError {
    fn from(message: String) -> Self {
        Self {
            message,
            retryable: false,
        }
    }
}
impl ReadError {
    fn port(error: cell_project::ProjectSessionPortError) -> Self {
        Self {
            retryable: error.code() == cell_project::ProjectSessionErrorCode::Busy,
            message: error.to_string(),
        }
    }
}
#[derive(Default)]
pub(super) struct ProjectSettingsUi {
    tasks: ProjectTaskHost<(Lease, Result<ReadReply, ReadError>)>,
    sequence: u64,
    retries: u8,
    retry_at: Option<web_time::Instant>,
    read_session: Option<cell_project::ProjectSessionHandle>,
    read_progress: Option<ReadProgress>,
    opened: bool,
    key: Option<String>,
    owner: Option<(db::ProjectId, u64)>,
    pending: Option<Lease>,
    snapshot: Option<Snapshot>,
    draft: Option<db::ProjectSettings>,
    writing: Option<PendingWrite>,
    retired_writes: Vec<PendingWrite>,
    form: Option<FormIds>,
    template: Option<TemplateInstance>,
    confirmation: Option<(ConfirmIntent, ConfirmIds, TemplateInstance)>,
    status: String,
    read_failed: bool,
    stale: bool,
    tab_dirty: Option<bool>,
    locate_pending: Option<db::AssetId>,
}
impl ProjectSettingsUi {
    pub(super) fn needs_frame(&self) -> bool {
        // A ready receipt still needs a delivery frame. An unknown result waits
        // for explicit reconciliation instead of keeping the idle UI spinning.
        self.tasks.is_pending()
            || self.retry_at.is_some()
            || self
                .writing
                .as_ref()
                .is_some_and(|w| w.receipt.needs_frame() || !w.receipt.is_unknown())
            || self
                .retired_writes
                .iter()
                .any(|w| w.receipt.needs_frame() || !w.receipt.is_unknown())
            || self.locate_pending.is_some()
    }
    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.opened
    }
    pub(super) fn dirty(&self) -> bool {
        self.draft
            .as_ref()
            .zip(self.snapshot.as_ref())
            .is_some_and(|(draft, snapshot)| draft != &snapshot.settings.settings)
    }
    pub(super) fn blocks_author_action(&self) -> bool {
        self.dirty() || self.writing.is_some() || self.confirmation.is_some()
    }
    pub(super) fn save_available(&self) -> bool {
        self.dirty()
            && self.pending.is_none()
            && self.writing.as_ref().is_none_or(|w| w.receipt.is_unknown())
            && !self.stale
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.settings.external_settings.is_none() && !s.settings.read_only)
            && self.draft.as_ref().is_some_and(|d| d.validate().is_ok())
    }
    pub(super) fn template_outputs_mut(&mut self) -> Vec<&mut eui::BuildOutput> {
        let mut outputs = self
            .template
            .as_mut()
            .map(TemplateInstance::output_mut)
            .into_iter()
            .collect::<Vec<_>>();
        if let Some((_, _, template)) = self.confirmation.as_mut() {
            outputs.push(template.output_mut());
        }
        outputs
    }
    pub(super) fn set_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
}
fn kind_name(kind: &db::AssetKind) -> &'static str {
    match kind {
        db::AssetKind::Blueprint => "蓝图",
        db::AssetKind::Scene => "场景",
        db::AssetKind::Custom(value) if value == "ui" => "界面",
        _ => "不支持的类型",
    }
}
impl CellEditor {
    pub(super) fn protect_settings_exit(&mut self) {
        self.activate_settings_tab();
        self.project_settings.status = "项目设置尚未保存，请保存或放弃更改后再退出".into();
        self.sync_project_settings_form();
        self.with_workbench_mut(|w| {
            w.chrome_mut().status_left = "项目设置尚未保存，请先保存或放弃更改".into()
        });
    }
    fn settings_lease_current(&self, lease: Lease) -> bool {
        self.project_controller.current_project_id() == Some(lease.project)
            && self.project_controller.application_session_generation() == lease.session
            && self.project_settings.sequence == lease.sequence
    }
    pub(super) fn settings_tab_active(&self) -> bool {
        self.project_settings.key.as_deref().is_some_and(|key| {
            self.declarative
                .runtime()
                .scene()
                .with_widget(self.editor_documents.tabs, |w| {
                    w.as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .is_some_and(|grid| grid.active_view_key() == Some(key))
                })
                .unwrap_or(false)
        })
    }
    pub(super) fn reconcile_project_settings_tab(&mut self) -> bool {
        if !self.project_settings.opened {
            return false;
        }
        if self
            .project_settings
            .owner
            .is_some_and(|(project, session)| {
                self.project_controller.current_project_id() != Some(project)
                    || self.project_controller.application_session_generation() != session
            })
        {
            self.close_project_settings();
            return true;
        }
        if self.settings_tab_active() && !self.project_controller.author_surface_suspended() {
            self.editor_documents.suspend_author_surface();
            self.project_controller.suspend_author_surface();
            self.refresh_scene_ui();
            self.sync_editor_titlebar();
            return true;
        }
        false
    }
    fn activate_settings_tab(&mut self) {
        let Some(key) = self.project_settings.key.clone() else {
            return;
        };
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.editor_documents.tabs,
            |w| {
                let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                if let Some(group) = grid
                    .snapshot()
                    .groups
                    .iter()
                    .find(|g| g.view_order.contains(&key))
                {
                    grid.set_active_view(&group.key, &key);
                }
            },
        );
        self.reconcile_project_settings_tab();
    }
    pub(super) fn open_project_settings(&mut self) -> Result<(), String> {
        if self.project_settings.opened
            && self.project_settings.owner
                == self
                    .project_controller
                    .current_project_id()
                    .map(|p| (p, self.project_controller.application_session_generation()))
        {
            if !self.settings_tab_active()
                && self.current_live_gate_without_settings()
                    != super::application_run::AuthorStartGate::Ready
            {
                return Err("请先确认当前编辑并等待操作完成".into());
            }
            self.activate_settings_tab();
            return Ok(());
        }
        if self.current_live_gate_without_settings()
            != super::application_run::AuthorStartGate::Ready
        {
            return Err("请先确认或取消当前编辑，并等待操作完成".into());
        }
        let (session, generation) = self.project_controller.project_settings_source()?;
        let project = session.manifest().project_id;
        self.project_settings.opened = true;
        self.project_settings.owner = Some((project, generation));
        self.project_settings.key = Some(format!("project-settings/{project}/{generation}"));
        self.mount_project_settings_form()?;
        self.activate_settings_tab();
        if self.project_settings.tasks.is_pending() {
            self.project_settings.status = "等待上一次读取结束…".into();
            Ok(())
        } else {
            self.begin_project_settings_read()
        }
    }
    fn begin_project_settings_read(&mut self) -> Result<(), String> {
        if self.project_settings.tasks.is_pending() || self.project_settings.writing.is_some() {
            return Err("项目设置操作正在进行".into());
        }
        let (session, generation) = self.project_controller.project_settings_source()?;
        self.project_settings.sequence = self
            .project_settings
            .sequence
            .checked_add(1)
            .ok_or("项目设置请求序号已耗尽")?;
        let lease = Lease {
            project: session.manifest().project_id,
            revision: ProjectRevision::new(0),
            session: generation,
            sequence: self.project_settings.sequence,
            edit: None,
        };
        self.project_settings.pending = Some(lease);
        self.project_settings.read_session = Some(session.clone());
        self.project_settings.read_progress = Some(ReadProgress::default());
        self.project_settings.retry_at = None;
        self.project_settings.retries = 0;
        self.project_settings.read_failed = false;
        self.project_settings.status = "正在读取 project.json…".into();
        self.dispatch_project_settings_read(lease, session)
    }
    fn close_project_settings(&mut self) {
        let was_active = self.settings_tab_active();
        let mut next = None;
        if let Some(key) = self.project_settings.key.take() {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.editor_documents.tabs,
                |w| {
                    let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                    grid.close_view(&key);
                    next = grid.active_view_key().map(str::to_owned);
                },
            );
        }
        self.hide_settings_confirmation();
        self.project_settings.opened = false;
        self.project_settings.owner = None;
        self.project_settings.retry_at = None;
        self.project_settings.read_session = None;
        self.project_settings.read_progress = None;
        self.project_settings.pending = None;
        self.project_settings.snapshot = None;
        self.project_settings.draft = None;
        self.project_settings.form = None;
        self.project_settings.template = None;
        self.project_settings.locate_pending = None;
        if was_active && let Some(key) = next {
            let action = UiAction::new(self.editor_documents.tabs, UiActionKind::SelectionChanged)
                .with_value(UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(key)),
                });
            if let Some(outcome) = self.editor_documents.action(
                &mut self.declarative,
                &mut self.project_controller,
                &action,
            ) {
                self.apply_project_outcome(outcome);
            }
        }
        self.sync_editor_titlebar();
    }
    fn save_project_settings(&mut self, after: Option<AfterWrite>) {
        if let Some(write) = &self.project_settings.writing {
            if write.receipt.is_unknown() {
                let result = self
                    .project_controller
                    .reconcile_project_settings_receipt(&write.receipt);
                self.project_settings.status = match result {
                    Ok(()) => "正在核实原项目设置保存请求…".into(),
                    Err(e) => e,
                };
            }
            return;
        }
        if self.current_live_gate_without_settings()
            != super::application_run::AuthorStartGate::Ready
        {
            return;
        }
        let Some(snapshot) = self.project_settings.snapshot.as_ref() else {
            return;
        };
        let Some(draft) = self.project_settings.draft.clone() else {
            return;
        };
        if let Err(error) = draft.validate() {
            self.project_settings.status = error;
            self.sync_project_settings_form();
            return;
        }
        if snapshot.settings.external_settings.is_some() || self.project_settings.stale {
            self.project_settings.status = "请先处理文件变更，再保存设置".into();
            return;
        }
        if !self.project_settings.dirty() {
            if let Some(after) = after {
                self.finish_settings_intent(after);
            }
            return;
        }
        let write = SettingsWrite::Save {
            settings: draft.clone(),
            manifest: snapshot.settings.manifest_hash,
        };
        self.dispatch_settings_write(write, Some(draft), after);
    }
    fn dispatch_settings_write(
        &mut self,
        write: SettingsWrite,
        submitted: Option<db::ProjectSettings>,
        after: Option<AfterWrite>,
    ) {
        if self.project_settings.writing.is_some() || self.project_settings.pending.is_some() {
            return;
        }
        let Some(lease) = self.project_settings.snapshot.as_ref().map(|s| s.lease) else {
            return;
        };
        let source = self
            .project_settings
            .snapshot
            .as_ref()
            .unwrap()
            .source
            .clone();
        let (outcome, receipt) = self.project_controller.write_project_settings(
            lease.project,
            lease.session,
            lease.revision,
            write,
            source.clone(),
            lease.edit,
        );
        if outcome.error_code.is_none() {
            self.project_settings.writing = Some(PendingWrite {
                lease,
                source,
                receipt,
                submitted,
                after,
            });
            self.project_settings.status = "正在保存项目设置…".into();
        } else {
            self.project_settings.status = outcome.status.clone();
        }
        self.apply_project_outcome(outcome);
        self.sync_project_settings_form();
    }
    fn finish_settings_intent(&mut self, after: AfterWrite) {
        match after {
            AfterWrite::Close => self.close_project_settings(),
            AfterWrite::Command(command) => {
                self.close_project_settings();
                self.pending_settings_navigation = Some((
                    command,
                    self.project_controller.application_session_generation(),
                ));
            }
        }
    }
    fn poll_settings_write(&mut self) -> bool {
        let mut changed = false;
        let retired = std::mem::take(&mut self.project_settings.retired_writes);
        for write in retired {
            let (outcome, progress) = self
                .project_controller
                .poll_project_settings_receipt(&write.receipt);
            if let Some(outcome) = outcome {
                self.apply_project_outcome(outcome);
                changed = true;
            }
            if matches!(
                progress,
                SettingsProgress::Pending | SettingsProgress::Unknown(_)
            ) {
                self.project_settings.retired_writes.push(write);
            }
        }
        let Some(write) = self.project_settings.writing.take() else {
            return changed;
        };
        if matches!(&write.receipt, SettingsWriteReceipt::Durable(_))
            && self.project_controller.has_pending_operation()
        {
            self.project_settings.writing = Some(write);
            return changed;
        }
        let (outcome, progress) = self
            .project_controller
            .poll_project_settings_receipt(&write.receipt);
        if let Some(outcome) = outcome {
            self.apply_project_outcome(outcome);
            changed = true;
        }
        if !self.settings_lease_current(write.lease)
            || self
                .project_controller
                .project_settings_source()
                .ok()
                .is_none_or(|(source, _)| {
                    !cell_project::ProjectSessionHandle::ptr_eq(&source, &write.source)
                })
        {
            if matches!(
                progress,
                SettingsProgress::Pending | SettingsProgress::Unknown(_)
            ) {
                self.project_settings.retired_writes.push(write);
            }
            return true;
        }
        match progress {
            SettingsProgress::Pending => {
                self.project_settings.writing = Some(write);
            }
            SettingsProgress::Unknown(error) => {
                self.project_settings.status =
                    format!("{error}；结果未知，输入与原请求已保留。点击保存仅核实原请求");
                self.project_settings.writing = Some(write);
                changed = true;
            }
            SettingsProgress::Saved(revision) => {
                if let Some(submitted) = write.submitted
                    && let Some(snapshot) = self.project_settings.snapshot.as_mut()
                {
                    snapshot.settings.settings = submitted.clone();
                    snapshot.lease.revision = revision;
                    self.project_settings.draft = Some(submitted);
                }
                if let Some(after) = write.after {
                    self.finish_settings_intent(after);
                } else {
                    if let Err(error) = self.begin_project_settings_read() {
                        self.project_settings.status = format!("保存已完成，回读失败：{error}");
                    }
                }
                changed = true;
            }
            SettingsProgress::Rejected(error) => {
                self.project_settings.status = format!("{error}；输入已保留，请刷新核对");
                self.project_settings.stale = true;
                self.project_settings.read_failed = true;
                changed = true;
            }
        }
        changed
    }
}

#[cfg(all(test, unix))]
#[path = "project_settings_tests.rs"]
mod tests;
