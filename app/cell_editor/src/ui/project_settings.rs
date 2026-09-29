//! Disposable settings selection over authorized, revision-bound project queries.
use super::*;
use cell_project::{
    AuthorizedAssetEntry, ProjectAssetQuery, ProjectEntrypointQuery, ProjectEntrypointView,
    ProjectRevision, task_host::ProjectTaskHost,
};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{Button, Label, Select, SelectOption, UiAction};
const MAX_CHOICES: usize = 8192;
thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("cell-editor", "project-settings", 1,
        include_str!("../../ui/project-settings.eui.xml"), "").expect("valid project settings template");
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lease {
    project: db::ProjectId,
    revision: ProjectRevision,
    session: u64,
    sequence: u64,
}
struct Snapshot {
    lease: Lease,
    entry: ProjectEntrypointView,
    assets: Vec<AuthorizedAssetEntry>,
}
#[derive(Clone, Copy)]
struct FormIds {
    choice: WidgetId,
    kind: WidgetId,
    status: WidgetId,
    apply: WidgetId,
    refresh: WidgetId,
    cancel: WidgetId,
}
#[derive(Clone)]
enum ReadPhase {
    Entry,
    Assets(ProjectAssetQuery),
    Verify,
}
enum ReadReply {
    Entry(ProjectEntrypointView),
    Assets(cell_project::ProjectAssetPage),
}
struct ReadProgress {
    phase: ReadPhase,
    entry: Option<ProjectEntrypointView>,
    assets: Vec<AuthorizedAssetEntry>,
    seen: std::collections::BTreeSet<db::AssetId>,
    pages: usize,
    bytes: usize,
}
impl Default for ReadProgress {
    fn default() -> Self {
        Self {
            phase: ReadPhase::Entry,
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
        Self {
            message: message.into(),
            retryable: false,
        }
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
    pending: Option<Lease>,
    snapshot: Option<Snapshot>,
    form: Option<FormIds>,
    template: Option<TemplateInstance>,
}
impl ProjectSettingsUi {
    pub(super) fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || self.retry_at.is_some()
    }
    pub(super) fn is_open(&self) -> bool {
        self.opened
    }
    pub(super) fn template_output_mut(&mut self) -> Option<&mut eui::BuildOutput> {
        self.template.as_mut().map(TemplateInstance::output_mut)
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
    fn settings_lease_current(&self, lease: Lease) -> bool {
        self.project_controller.application_run_source().is_ok_and(
            |(session, revision, generation)| {
                session.manifest().project_id == lease.project
                    && revision == lease.revision
                    && generation == lease.session
            },
        )
    }
    fn mount_project_settings_form(&mut self, message: &str) -> Result<(), String> {
        let mut template = TEMPLATE
            .with(|parsed| {
                parsed.instantiate(
                    &eui::WidgetFactoryRegistry::new(),
                    &self.declarative.theme(),
                )
            })
            .map_err(|e| e.to_string())?;
        let id = |name| {
            template
                .id(name)
                .ok_or_else(|| format!("项目设置缺少控件：{name}"))
        };
        let ids = FormIds {
            choice: id("main-choice")?,
            kind: id("main-kind")?,
            status: id("main-status")?,
            apply: id("main-apply")?,
            refresh: id("main-refresh")?,
            cancel: id("main-cancel")?,
        };
        let root = template.take_root();
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_settings_modal,
            |w| {
                let modal = w
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .expect("project settings modal");
                modal.set_content(root);
                modal.set_visible(true);
            },
        );
        self.project_settings.form = Some(ids);
        self.project_settings.template = Some(template);
        let options = std::iter::once(SelectOption::new("none", "未设置"))
            .chain(
                self.project_settings
                    .snapshot
                    .iter()
                    .flat_map(|s| s.assets.iter())
                    .map(|a| {
                        SelectOption::new(
                            a.asset.to_string(),
                            format!("{} · {}", a.display_name, a.relative_path.as_str()),
                        )
                    }),
            )
            .collect();
        let selected = self.project_settings.snapshot.as_ref().map(|s| {
            s.entry
                .entry
                .as_ref()
                .and_then(|entry| {
                    s.assets
                        .iter()
                        .position(|a| a.asset == entry.asset)
                        .map(|i| i + 1)
                })
                .unwrap_or(0)
        });
        let loaded = self.project_settings.snapshot.is_some();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.choice, |w| {
                let select = w.as_any_mut().downcast_mut::<Select>().unwrap();
                select.set_option_items(options);
                select.set_selected(selected);
                select.set_enabled(loaded);
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.status, |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(message)
            });
        self.sync_project_settings_form();
        Ok(())
    }
    fn sync_project_settings_form(&mut self) {
        let Some(ids) = self.project_settings.form else {
            return;
        };
        let index = self
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.choice, |w| {
                w.as_any()
                    .downcast_ref::<Select>()
                    .and_then(Select::selected)
            })
            .flatten();
        let (description, enabled) = self
            .project_settings
            .snapshot
            .as_ref()
            .map(|snapshot| {
                let current = self.settings_lease_current(snapshot.lease);
                let selected = index
                    .and_then(|i| i.checked_sub(1))
                    .and_then(|i| snapshot.assets.get(i));
                let changed =
                    selected.map(|a| a.asset) != snapshot.entry.entry.as_ref().map(|a| a.asset);
                (
                    if !current {
                        "项目已更改，请刷新后重新选择".into()
                    } else {
                        selected.map_or("未设置主入口".into(), |a| {
                            format!("入口类型：{}", kind_name(&a.kind))
                        })
                    },
                    current
                        && index.is_some()
                        && changed
                        && self.project_controller.can_modify_project(),
                )
            })
            .unwrap_or(("正在读取项目入口…".into(), false));
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.kind, |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(description)
            });
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.apply, |w| {
                w.as_any_mut()
                    .downcast_mut::<Button>()
                    .unwrap()
                    .set_enabled(enabled)
            });
    }
    pub(super) fn open_project_settings(&mut self) -> Result<(), String> {
        if self.author_start_gate() != super::application_run::AuthorStartGate::Ready {
            return Err("请先确认或取消当前编辑，并等待操作完成".into());
        }
        if !self.project_settings.opened
            && self
                .declarative
                .runtime()
                .scene()
                .overlay_manager()
                .focus_scopes()
                .next()
                .is_some()
        {
            return Err("请先关闭当前弹窗，再打开项目设置".into());
        }
        if self.project_settings.tasks.is_pending() {
            return Err("项目设置正在读取，请稍候".into());
        }
        let (session, revision, generation) = self.project_controller.application_run_source()?;
        let sequence = self
            .project_settings
            .sequence
            .checked_add(1)
            .ok_or("项目设置请求序号已耗尽")?;
        self.project_settings.sequence = sequence;
        let lease = Lease {
            project: session.manifest().project_id,
            revision,
            session: generation,
            sequence,
        };
        self.project_settings.read_progress = Some(ReadProgress::default());
        self.project_settings.retries = 0;
        self.project_settings.retry_at = None;
        self.project_settings.read_session = Some(session.clone());
        self.project_settings.opened = true;
        self.project_settings.snapshot = None;
        self.project_settings.pending = Some(lease);
        self.mount_project_settings_form("正在读取可用的主入口资源…")?;
        self.dispatch_project_settings_read(lease, session)
    }
    fn dispatch_project_settings_read(
        &mut self,
        lease: Lease,
        session: cell_project::ProjectSessionHandle,
    ) -> Result<(), String> {
        let phase = self
            .project_settings
            .read_progress
            .as_ref()
            .ok_or("入口读取已取消")?
            .phase
            .clone();
        self.project_settings
            .tasks
            .dispatch(move || async move {
                // One port call per worker turn: preserve progress instead of replaying a
                // successful blocking Head read each time the following try-lock is busy.
                let result = match phase {
                    ReadPhase::Entry | ReadPhase::Verify => session
                        .query_entrypoint(ProjectEntrypointQuery {
                            project: lease.project,
                            expected_revision: lease.revision,
                            role: "main".into(),
                        })
                        .await
                        .map(ReadReply::Entry),
                    ReadPhase::Assets(query) => {
                        session.query_assets(query).await.map(ReadReply::Assets)
                    }
                }
                .map_err(ReadError::port);
                (lease, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn accept_project_settings_read(
        &mut self,
        lease: Lease,
        reply: ReadReply,
    ) -> Result<Option<Snapshot>, ReadError> {
        let progress = self
            .project_settings
            .read_progress
            .as_mut()
            .ok_or("入口读取已取消")?;
        match (&progress.phase, reply) {
            (ReadPhase::Entry, ReadReply::Entry(entry)) => {
                if entry.project != lease.project
                    || entry.project_revision != lease.revision
                    || entry.role != "main"
                {
                    return Err("主入口查询身份已改变".into());
                }
                let policy = entry.policy.as_ref().ok_or("项目尚未声明主入口类型")?;
                let mut query = ProjectAssetQuery::new(lease.project);
                query.expected_revision = Some(lease.revision);
                query.limit = 256;
                query.kinds = policy
                    .allowed_kinds
                    .iter()
                    .filter(|kind| {
                        matches!(kind, db::AssetKind::Blueprint | db::AssetKind::Scene)
                            || matches!(kind,db::AssetKind::Custom(name) if name=="ui")
                    })
                    .cloned()
                    .collect();
                if query.kinds.is_empty() {
                    return Err("此项目没有可用的主入口类型".into());
                }
                progress.entry = Some(entry);
                progress.phase = ReadPhase::Assets(query);
                Ok(None)
            }
            (ReadPhase::Assets(query), ReadReply::Assets(page)) => {
                if page.schema_version != cell_project::ASSET_QUERY_SCHEMA_VERSION
                    || page.project != lease.project
                    || page.project_revision != lease.revision
                {
                    return Err("项目查询版本已改变".into());
                }
                progress.pages += 1;
                if progress.pages > 64 || progress.assets.len() + page.assets.len() > MAX_CHOICES {
                    return Err("主入口资源列表超出分页预算".into());
                }
                for asset in &page.assets {
                    if !query.kinds.contains(&asset.kind) || !progress.seen.insert(asset.asset) {
                        return Err("入口查询返回重复或错误类型的资源".into());
                    }
                    progress.bytes = progress
                        .bytes
                        .saturating_add(128)
                        .saturating_add(asset.display_name.len())
                        .saturating_add(asset.relative_path.as_str().len());
                }
                if progress.bytes > 4 * 1024 * 1024 {
                    return Err("主入口资源列表超出显示预算".into());
                }
                progress.assets.extend(page.assets);
                progress.phase = match page.next_cursor {
                    Some(cursor) => {
                        if query.cursor.as_ref() == Some(&cursor) {
                            return Err("入口查询游标未前进".into());
                        }
                        let mut query = query.clone();
                        query.cursor = Some(cursor);
                        ReadPhase::Assets(query)
                    }
                    None => ReadPhase::Verify,
                };
                Ok(None)
            }
            (ReadPhase::Verify, ReadReply::Entry(entry)) => {
                if progress.entry.as_ref() != Some(&entry) {
                    return Err("入口或入口策略已改变，请刷新".into());
                }
                if entry.entry.as_ref().is_some_and(|current| {
                    !progress.assets.iter().any(|a| a.asset == current.asset)
                }) {
                    return Err("当前主入口不可用于此项目，请刷新权限后重试".into());
                }
                Ok(Some(Snapshot {
                    lease,
                    entry,
                    assets: std::mem::take(&mut progress.assets),
                }))
            }
            _ => Err("入口读取阶段已过期".into()),
        }
    }
    pub(super) fn poll_project_settings(&mut self) -> bool {
        let lease = self
            .project_settings
            .pending
            .or_else(|| self.project_settings.snapshot.as_ref().map(|s| s.lease));
        if self.project_settings.opened
            && lease.is_some_and(|lease| {
                self.project_controller.current_project_id() != Some(lease.project)
                    || self.project_controller.application_session_generation() != lease.session
            })
        {
            self.close_project_settings();
        }

        if self.project_settings.opened
            && self
                .project_settings
                .retry_at
                .is_some_and(|due| web_time::Instant::now() >= due)
        {
            self.project_settings.retry_at = None;
            if let Some((lease, session)) = self
                .project_settings
                .pending
                .zip(self.project_settings.read_session.clone())
            {
                if let Err(error) = self.dispatch_project_settings_read(lease, session) {
                    self.project_settings.pending = None;
                    let _ = self.mount_project_settings_form(&error);
                }
            }
        }
        let Some(completion) = self.project_settings.tasks.poll() else {
            if self.project_settings.opened {
                self.sync_project_settings_form();
            }
            return false;
        };
        let pending = self.project_settings.pending.take();
        if !self.project_settings.opened {
            return false;
        }
        let result = completion
            .map_err(|e| ReadError::from(e.to_string()))
            .and_then(|(lease, result)| {
                if pending != Some(lease)
                    || self.project_controller.current_project_id() != Some(lease.project)
                    || self.project_controller.application_session_generation() != lease.session
                {
                    return Err("项目设置读取已过期，请刷新".into());
                }
                result
            });
        if result.as_ref().is_err_and(|error| error.retryable) && self.project_settings.retries < 8
        {
            if let Some(lease) = pending {
                let delay = 10u64 << self.project_settings.retries.min(4);
                self.project_settings.retries += 1;
                self.project_settings.pending = Some(lease);
                self.project_settings.retry_at =
                    Some(web_time::Instant::now() + std::time::Duration::from_millis(delay));
                return true;
            }
        }
        let result = result.and_then(|reply| {
            self.accept_project_settings_read(pending.ok_or("入口读取已取消")?, reply)
        });
        match result {
            Ok(None) => {
                self.project_settings.pending = pending;
                self.project_settings.retry_at = Some(web_time::Instant::now());
            }
            Ok(Some(snapshot)) => {
                self.project_settings.read_progress = None;
                self.project_settings.read_session = None;
                self.project_settings.snapshot = Some(snapshot);
                let message = if self.project_controller.has_project_write_access() {
                    "选择主入口后点击应用。运行使用已确认的编辑。"
                } else {
                    "只读项目：可以查看入口设置，不能应用修改。"
                };
                let _ = self.mount_project_settings_form(message);
            }
            Err(error) => {
                self.project_settings.read_progress = None;
                self.project_settings.read_session = None;
                self.project_settings.snapshot = None;
                let _ = self.mount_project_settings_form(&error.message);
            }
        }
        true
    }
    fn close_project_settings(&mut self) {
        self.project_settings.opened = false;
        self.project_settings.retry_at = None;
        self.project_settings.read_session = None;
        self.project_settings.read_progress = None;
        self.project_settings.pending = None;
        self.project_settings.snapshot = None;
        self.project_settings.form = None;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.project_settings_modal,
            |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(false)
            },
        );
    }
    pub(super) fn handle_project_settings_action(&mut self, action: &UiAction) -> bool {
        if !self.project_settings.opened {
            return false;
        }
        if action.source == self.ids.project_settings_modal
            && action.kind == UiActionKind::Dismissed
        {
            self.close_project_settings();
            return true;
        }
        let Some(ids) = self.project_settings.form else {
            return false;
        };
        if action.source == ids.choice && action.kind == UiActionKind::SelectionChanged {
            self.sync_project_settings_form();
            return true;
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        if action.source == ids.cancel {
            self.close_project_settings();
            return true;
        }
        if action.source == ids.refresh {
            if let Err(error) = self.open_project_settings() {
                self.with_workbench_mut(|w| w.chrome_mut().status_left = error);
            }
            return true;
        }
        if action.source != ids.apply {
            return false;
        }
        if self.author_start_gate() != super::application_run::AuthorStartGate::Ready {
            return true;
        }
        let Some(snapshot) = self.project_settings.snapshot.as_ref() else {
            return true;
        };
        let Some(index) = self
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.choice, |w| {
                w.as_any()
                    .downcast_ref::<Select>()
                    .and_then(Select::selected)
            })
            .flatten()
        else {
            return true;
        };
        let asset = if index == 0 {
            None
        } else {
            let Some(asset) = snapshot.assets.get(index - 1) else {
                return true;
            };
            Some(asset.asset)
        };
        let lease = snapshot.lease;
        let outcome = self.project_controller.set_main_entrypoint_at_revision(
            lease.project,
            lease.session,
            lease.revision,
            asset,
        );
        let accepted = outcome.error_code.is_none();
        self.apply_project_outcome(outcome);
        if accepted {
            self.close_project_settings();
        } else {
            self.sync_project_settings_form();
        }
        true
    }
}

#[cfg(all(test, unix))]
#[path = "project_settings_tests.rs"]
mod tests;
