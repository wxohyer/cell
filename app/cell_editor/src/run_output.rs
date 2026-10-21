//! Shared-process output projection. It owns neither a VM nor author state.
use crate::application_runtime_host::RuntimeOutput;
use crate::output_service::{
    OutputDraft, OutputOrigin, OutputService, OutputSource, OutputStats, bounded_text,
};
pub(crate) use crate::output_service::{
    OutputKind as RunOutputKind, OutputRecord as RunOutputEntry,
};
use blueprint::{OwnerHandle, RunId, RuntimeMessageChannel, SourceLocation};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{Button, DeclarativeUi, Label, Theme, UiAction, UiActionKind, WidgetId, WidgetRef};
use eui_components::{LogEntry, LogKind, LogView};
use std::{collections::VecDeque, sync::Arc};
#[path = "library_task_progress_view.rs"]
mod library_progress;
#[path = "library_ui_access_view.rs"]
mod library_ui_access;
use crate::library_diagnostics::DiagnosticProgressSnapshot;
use eui::Widget;
use library_progress::LibraryTaskProgressView;
use library_ui_access::LibraryUiAccessView;

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("cell-editor", "run-output", 3,
        include_str!("../ui/run_output.eui.xml"), include_str!("../ui/run_output.eui.css"))
        .expect("valid process output template");
}

pub(crate) struct RunOutputPanel {
    template: TemplateInstance,
    root: WidgetId,
    service: Arc<OutputService>,
    entries: VecDeque<Arc<RunOutputEntry>>,
    stats: OutputStats,
    seen_generation: u64,
    active_run: Option<RunId>,
    source_run: Option<RunId>,
    default_source: OutputSource,
    status: String,
    dirty: bool,
    rows_dirty: bool,
    follow_requested: bool,
    projection_visible: bool,
    selected_original: Option<String>,
    clipboard_text: Option<String>,
    last_tail_sequence: u64,
    last_at_tail: bool,
    library_progress: LibraryTaskProgressView,
    ui_access: LibraryUiAccessView,
    animator_read_access: LibraryUiAccessView,
    animator_seek_access: LibraryUiAccessView,
    public_read_access: LibraryUiAccessView,
    public_write_access: LibraryUiAccessView,
    diagnostics_button: Option<(WidgetId, RunId, u64)>,
    diagnostics_button_enabled: bool,
    retired_diagnostics_buttons: VecDeque<(WidgetId, RunId, u64)>,
    diagnostics_revoke: Option<(RunId, u64)>,
}
impl RunOutputPanel {
    pub(crate) fn new(theme: &Theme) -> (WidgetRef, Self) {
        // CellEditor unit fixtures must not share process history accidentally.
        #[cfg(test)]
        let service = Arc::new(OutputService::new(Default::default()));
        #[cfg(not(test))]
        let service = OutputService::global();
        Self::new_with_service(theme, service)
    }
    pub(crate) fn new_with_service(
        theme: &Theme,
        service: Arc<OutputService>,
    ) -> (WidgetRef, Self) {
        let mut registry = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut registry)
            .expect("shared LogView factories");
        let mut template = TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&registry, theme)
                .expect("process output build")
        });
        let root = template.take_root();
        let root_id = root.id();
        (
            root,
            Self {
                template,
                root: root_id,
                service,
                entries: VecDeque::new(),
                stats: OutputStats::default(),
                seen_generation: u64::MAX,
                active_run: None,
                source_run: None,
                default_source: OutputSource::default(),
                status: "尚未开始测试".into(),
                dirty: true,
                rows_dirty: true,
                follow_requested: false,
                projection_visible: false,
                selected_original: None,
                clipboard_text: None,
                last_tail_sequence: 0,
                last_at_tail: true,
                library_progress: Default::default(),
                ui_access: Default::default(),
                animator_read_access: LibraryUiAccessView::with_labels(
                    "撤销动画读取权限",
                    "动画读取权限已结束",
                ),
                animator_seek_access: LibraryUiAccessView::with_labels(
                    "撤销动画定位权限",
                    "动画定位权限已结束",
                ),
                public_read_access: LibraryUiAccessView::with_labels(
                    "撤销公开属性读取权限",
                    "公开属性读取权限已结束",
                ),
                public_write_access: LibraryUiAccessView::with_labels(
                    "撤销公开属性写入权限",
                    "公开属性写入权限已结束",
                ),
                diagnostics_button: None,
                diagnostics_button_enabled: false,
                retired_diagnostics_buttons: VecDeque::new(),
                diagnostics_revoke: None,
            },
        )
    }
    pub(crate) fn root_id(&self) -> WidgetId {
        self.root
    }
    pub(crate) fn mount_slot() -> eui::OverlaySlot {
        eui::OverlaySlot {
            horizontal: eui::Align::Stretch,
            vertical: eui::Align::Stretch,
            ..Default::default()
        }
    }
    pub(crate) fn clear_source(&self) -> WidgetId {
        self.template.id("run-output-clear").unwrap()
    }
    pub(crate) fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    #[cfg(test)]
    pub(crate) fn entries(&self) -> &VecDeque<Arc<RunOutputEntry>> {
        &self.entries
    }
    #[cfg(test)]
    pub(crate) fn status(&self) -> &str {
        &self.status
    }
    #[cfg(test)]
    pub(crate) fn service(&self) -> Arc<OutputService> {
        self.service.clone()
    }
    pub(crate) fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.service.set_waker(Some(wake));
    }
    #[cfg(test)]
    pub(crate) fn needs_frame(&self) -> bool {
        self.needs_frame_for_visibility(true)
    }
    /// Collection and clipboard delivery remain live independently of the retained view.
    /// Deferred display controls must not turn a hidden Console into a redraw loop.
    pub(crate) fn needs_frame_for_visibility(&self, visible: bool) -> bool {
        self.service.has_pending()
            || self.service.generation() != self.seen_generation
            || self.clipboard_text.is_some()
            || (visible
                && (self.follow_requested
                    || self.library_progress.needs_frame()
                    || self.ui_access.needs_frame()
                    || self.animator_read_access.needs_frame()
                    || self.animator_seek_access.needs_frame()
                    || self.public_read_access.needs_frame()
                    || self.public_write_access.needs_frame()))
    }
    pub(crate) fn log_source(&self) -> WidgetId {
        self.template.id("run-output-log").unwrap()
    }
    pub(crate) fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_text.take()
    }
    /// Projection only: Runtime has already accepted and budgeted these rows.
    pub(crate) fn set_library_progress(&mut self, snapshot: Option<DiagnosticProgressSnapshot>) {
        self.library_progress.set(snapshot);
    }
    /// Only this readonly projection's settled deadline requests a Host frame.
    /// Ordinary queued Console records retain their existing collection path.
    pub(crate) fn library_ui_access_frame_due(&self) -> bool {
        self.ui_access.needs_frame()
            || self.animator_read_access.needs_frame()
            || self.animator_seek_access.needs_frame()
            || self.public_read_access.needs_frame()
            || self.public_write_access.needs_frame()
    }
    pub(crate) fn library_progress_frame_due(&self) -> bool {
        self.library_progress.frame_due(web_time::Instant::now())
    }
    /// The original displayed identity survives Stop, Run switches and grant rotation.
    pub(crate) fn set_library_ui_access(
        &mut self,
        snapshot: Option<crate::application_runtime_host::UiValueAccessSnapshot>,
    ) {
        self.ui_access.set(snapshot);
    }
    pub(crate) fn set_library_animator_access(
        &mut self,
        snapshot: Option<crate::application_runtime_host::SceneAnimatorAccessSnapshot>,
    ) {
        self.animator_read_access.set(snapshot.map(|s| {
            crate::application_runtime_host::UiValueAccessSnapshot {
                run: s.run,
                generation: s.generation,
                enabled: s.read_enabled,
            }
        }));
        self.animator_seek_access.set(snapshot.map(|s| {
            crate::application_runtime_host::UiValueAccessSnapshot {
                run: s.run,
                generation: s.generation,
                enabled: s.seek_enabled,
            }
        }));
    }
    pub(crate) fn take_library_animator_revoke(
        &mut self,
    ) -> Option<(
        RunId,
        u64,
        crate::application_runtime_host::SceneAnimatorAccess,
    )> {
        use crate::application_runtime_host::SceneAnimatorAccess;
        self.animator_read_access
            .take()
            .map(|(run, generation)| (run, generation, SceneAnimatorAccess::Read))
            .or_else(|| {
                self.animator_seek_access
                    .take()
                    .map(|(run, generation)| (run, generation, SceneAnimatorAccess::Seek))
            })
    }
    pub(crate) fn set_library_public_number_access(
        &mut self,
        snapshot: Option<crate::application_runtime_host::PublicNumberAccessSnapshot>,
    ) {
        self.public_read_access.set(snapshot.map(|s| {
            crate::application_runtime_host::UiValueAccessSnapshot {
                run: s.run,
                generation: s.generation,
                enabled: s.read_enabled,
            }
        }));
        self.public_write_access.set(snapshot.map(|s| {
            crate::application_runtime_host::UiValueAccessSnapshot {
                run: s.run,
                generation: s.generation,
                enabled: s.write_enabled,
            }
        }));
    }
    pub(crate) fn take_library_public_number_revoke(
        &mut self,
    ) -> Option<(
        RunId,
        u64,
        crate::application_runtime_host::PublicNumberAccess,
    )> {
        use crate::application_runtime_host::PublicNumberAccess;
        self.public_read_access
            .take()
            .map(|(run, generation)| (run, generation, PublicNumberAccess::Read))
            .or_else(|| {
                self.public_write_access
                    .take()
                    .map(|(run, generation)| (run, generation, PublicNumberAccess::Write))
            })
    }
    pub(crate) fn take_library_ui_revoke(&mut self) -> Option<(RunId, u64)> {
        self.ui_access.take()
    }
    pub(crate) fn take_library_diagnostics_revoke(&mut self) -> Option<(RunId, u64)> {
        self.diagnostics_revoke.take()
    }

    /// Session separators use the frozen root; individual messages carry their host snapshot.
    pub(crate) fn register_runtime_sources(
        &mut self,
        run: RunId,
        input: &crate::run_input::FrozenRunInput,
    ) {
        self.source_run = Some(run);
        self.default_source = input
            .assets
            .get(&input.root)
            .map(|asset| {
                let origin = match &asset.kind {
                    db::AssetKind::Scene | db::AssetKind::Prefab => OutputOrigin::Scene,
                    db::AssetKind::Custom(name) if name == "ui" => OutputOrigin::Ui,
                    _ => OutputOrigin::Blueprint,
                };
                OutputSource {
                    origin,
                    asset: Some(asset.key.asset),
                    display_name: asset
                        .path
                        .as_str()
                        .rsplit('/')
                        .next()
                        .unwrap_or(asset.path.as_str())
                        .into(),
                }
            })
            .unwrap_or_default();
    }
    pub(crate) fn set_status(&mut self, status: &str) {
        let status = bounded_text(status, 4096).0;
        if self.status != status {
            self.status = status;
            self.dirty = true;
        }
    }
    pub(crate) fn set_preparation_source(&mut self, origin: OutputSource) {
        self.default_source = origin;
        self.source_run = None;
    }
    pub(crate) fn preparing(&mut self, label: &str) {
        self.set_status(&format!("正在准备：{label}"));
    }
    pub(crate) fn begin(&mut self, run: RunId, label: &str) {
        self.library_progress.begin(run);
        self.active_run = Some(run);
        if self.source_run != Some(run) {
            self.source_run = Some(run);
            self.default_source = OutputSource {
                display_name: bounded_text(label, 512).0,
                ..Default::default()
            };
        }
        self.set_status(&format!("运行中：{label}"));
        self.publish(
            RunOutputKind::Session,
            Some(run),
            None,
            None,
            self.default_source.clone(),
            &format!("开始：{label}"),
        );
    }
    pub(crate) fn stop(&mut self) {
        self.library_progress.stop();
        self.ui_access.set(None);
        self.animator_read_access.set(None);
        self.animator_seek_access.set(None);
        self.public_read_access.set(None);
        self.public_write_access.set(None);
        if let Some(run) = self.active_run.take() {
            self.publish(
                RunOutputKind::Session,
                Some(run),
                None,
                None,
                self.default_source.clone(),
                "运行已停止，记录已保留。",
            );
        }
        self.set_status("已停止 · 记录已保留");
    }
    pub(crate) fn fail(&mut self, error: &str) {
        self.set_status("测试失败 · 查看错误记录");
        self.push_error(self.active_run, error);
    }
    pub(crate) fn push_error(&mut self, run: Option<RunId>, error: &str) {
        self.publish(
            RunOutputKind::Error,
            run,
            None,
            None,
            self.default_source.clone(),
            error,
        );
    }
    /// Publishes structured Blueprint/Scene Host output with its actual run/source identity; never reads process stdout.
    pub(crate) fn publish_console(
        &mut self,
        origin: OutputSource,
        run: Option<RunId>,
        owner: Option<OwnerHandle>,
        source: Option<SourceLocation>,
        text: &str,
    ) {
        self.publish(RunOutputKind::Print, run, owner, source, origin, text);
    }
    pub(crate) fn push_messages(&mut self, messages: &[RuntimeOutput]) {
        for output in messages {
            let message = &output.message;
            if message.channel != RuntimeMessageChannel::Console {
                continue;
            }
            self.service.publish(OutputDraft {
                kind: RunOutputKind::Print,
                run: Some(message.scope.run),
                owner: Some(message.scope.owner),
                source: Some(message.source.clone()),
                origin: output.origin.clone(),
                text: message.text.clone(),
            });
        }
    }
    fn publish(
        &mut self,
        kind: RunOutputKind,
        run: Option<RunId>,
        owner: Option<OwnerHandle>,
        source: Option<SourceLocation>,
        origin: OutputSource,
        text: &str,
    ) {
        self.service.publish(OutputDraft {
            kind,
            run,
            owner,
            source,
            origin,
            text: text.into(),
        });
    }
    /// Call even while Console is hidden. One call drains at most consume_batch records.
    pub(crate) fn collect(&mut self) -> usize {
        let count = self.service.collect();
        if self.service.generation() != self.seen_generation {
            let (entries, stats) = self.service.snapshot();
            self.rows_dirty |= self.entries.len() != entries.len()
                || self.entries.front().map(|entry| entry.sequence)
                    != entries.front().map(|entry| entry.sequence)
                || self.entries.back().map(|entry| entry.sequence)
                    != entries.back().map(|entry| entry.sequence);
            self.entries = entries;
            self.stats = stats;
            self.seen_generation = stats.generation;
            self.dirty = true;
        }
        count
    }
    pub(crate) fn clear(&mut self) {
        self.service.clear();
        self.collect();
        self.last_tail_sequence = 0;
    }
    pub(crate) fn handle_action(&mut self, action: &UiAction) -> bool {
        if self.ui_access.handle(action)
            || self.animator_read_access.handle(action)
            || self.animator_seek_access.handle(action)
            || self.public_read_access.handle(action)
            || self.public_write_access.handle(action)
        {
            return true;
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        let diagnostics_identity = self
            .diagnostics_button
            .iter()
            .chain(self.retired_diagnostics_buttons.iter())
            .find(|(id, _, _)| *id == action.source)
            .map(|(_, run, grant)| (*run, *grant));
        if let Some(identity) = diagnostics_identity {
            if self.diagnostics_revoke.is_none() {
                self.diagnostics_revoke = Some(identity);
            }
            return true;
        }
        if action.source == self.clear_source() {
            self.clear();
            return true;
        }
        if Some(action.source) == self.template.id("run-output-follow") {
            self.follow_requested = true;
            self.dirty = true;
            return true;
        }
        if Some(action.source) == self.template.id("run-output-copy") {
            self.clipboard_text = self.selected_original.clone();
            return true;
        }
        false
    }
    /// Visible component convenience entry; application owners must supply actual tool visibility.
    #[cfg(test)]
    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi) {
        self.sync_for_visibility(ui, true);
    }
    pub(crate) fn sync_for_visibility(&mut self, ui: &mut DeclarativeUi, visible: bool) -> bool {
        self.collect();
        if !visible {
            self.projection_visible = false;
            return false;
        }
        if ui
            .runtime()
            .scene()
            .with_widget(self.root, |_| ())
            .is_none()
        {
            self.projection_visible = false;
            return false;
        }
        let reveal = !std::mem::replace(&mut self.projection_visible, true);
        let now = web_time::Instant::now();
        let progress_changed = if reveal {
            self.library_progress.project_on_reveal(now)
        } else {
            self.library_progress.project(now)
        };
        let mut changed = false;
        if progress_changed {
            self.sync_library_progress(ui);
            changed = true;
        } else if self.library_progress.take_controls_changed() {
            self.sync_library_diagnostics_control(ui);
            changed = true;
        }
        changed |= self.ui_access.needs_frame()
            || self.animator_read_access.needs_frame()
            || self.animator_seek_access.needs_frame()
            || self.public_read_access.needs_frame()
            || self.public_write_access.needs_frame();
        let access_slot = self.template.id("run-output-ui-access-slot").unwrap();
        let style_source = self.clear_source();
        self.ui_access.sync(ui, access_slot, style_source);
        self.animator_read_access.sync(
            ui,
            self.template.id("run-output-animator-read-slot").unwrap(),
            style_source,
        );
        self.animator_seek_access.sync(
            ui,
            self.template.id("run-output-animator-seek-slot").unwrap(),
            style_source,
        );
        self.public_read_access.sync(
            ui,
            self.template.id("run-output-public-read-slot").unwrap(),
            style_source,
        );
        self.public_write_access.sync(
            ui,
            self.template.id("run-output-public-write-slot").unwrap(),
            style_source,
        );
        let log_id = self.log_source();
        let scene = ui.runtime_mut().scene_mut();
        if scene.with_widget(self.root, |_| ()).is_none() {
            return changed;
        }
        let rows_changed = self.rows_dirty;
        let entries = &self.entries;
        let follow = self.follow_requested;
        // Observation must stay read-only: even a no-op mutable Scene access
        // invalidates the window mesh on every scheduled application frame.
        if rows_changed || follow {
            changed = true;
            scene.with_widget_mut_preserving_structure(log_id, |widget| {
                let log = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
                if rows_changed {
                    let old_last = log.rows().last().map(|row| row.sequence);
                    let first = entries.front().map(|record| record.sequence);
                    let last = entries.back().map(|record| record.sequence);
                    if entries.is_empty() {
                        log.clear();
                    } else if log.rows().is_empty()
                        || old_last.is_some_and(|old| first.is_some_and(|first| old < first))
                        || old_last.is_some_and(|old| last.is_some_and(|last| old > last))
                    {
                        log.set_rows(entries.iter().map(|record| log_row(record)));
                    } else {
                        log.extend(
                            entries
                                .iter()
                                .filter(|record| {
                                    old_last.is_none_or(|sequence| record.sequence > sequence)
                                })
                                .map(|record| log_row(record)),
                        );
                        log.truncate(entries.len());
                    }
                }
                if follow {
                    log.set_follow_tail(true);
                    log.scroll_to_end();
                }
            });
        }
        let observation = scene
            .with_widget(log_id, |widget| {
                let log = widget.as_any().downcast_ref::<LogView>().unwrap();
                (log.is_at_tail(), log.selected_original_text(1024 * 1024))
            })
            .unwrap();
        let tail_sequence = self
            .entries
            .back()
            .map(|record| record.sequence)
            .unwrap_or(0);
        if observation.0 {
            self.last_tail_sequence = tail_sequence;
        }
        let copy_changed = self.selected_original != observation.1;
        let tail_changed = self.last_at_tail != observation.0;
        self.last_at_tail = observation.0;
        self.selected_original = observation.1;
        let new_records = !observation.0 && tail_sequence > self.last_tail_sequence;
        if !self.dirty && !copy_changed && !tail_changed {
            return changed;
        }
        let stats = self.stats;
        let pressure = if stats.dropped_errors > 0 {
            format!("注意：丢弃错误 {} · ", stats.dropped_errors)
        } else {
            String::new()
        };
        let count = format!(
            "{pressure}{} 条 · 待入库 {} · 淘汰 {} · 丢弃 {} · 截断 {}{}",
            stats.retained_records,
            stats.queued_records,
            stats.evicted,
            stats.dropped,
            stats.truncated,
            if new_records {
                " · 有新记录，点击跟随"
            } else {
                ""
            }
        );
        for (name, text) in [
            ("run-output-status", self.status.clone()),
            ("run-output-count", count),
        ] {
            scene.with_widget_mut_preserving_structure(self.template.id(name).unwrap(), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text);
            });
        }
        for (name, enabled) in [
            (
                "run-output-clear",
                !self.entries.is_empty() || stats.queued_records > 0,
            ),
            ("run-output-follow", !observation.0 || new_records),
            ("run-output-copy", self.selected_original.is_some()),
        ] {
            scene.with_widget_mut_preserving_structure(self.template.id(name).unwrap(), |widget| {
                let button = widget.as_any_mut().downcast_mut::<Button>().unwrap();
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                button.set_enabled(enabled);
            });
        }
        self.dirty = false;
        self.rows_dirty = false;
        self.follow_requested = false;
        true
    }
    fn sync_library_progress(&mut self, ui: &mut DeclarativeUi) {
        self.library_progress.take_controls_changed();
        self.sync_library_diagnostics_control(ui);
        let snapshot = self.library_progress.shown();
        let rows = snapshot.map_or(0, |s| s.rows.len());
        let text = self.library_progress.text();
        let progress_id = self.template.id("run-output-progress").unwrap();
        let text_id = self.template.id("run-output-progress-text").unwrap();
        let log_id = self.log_source();
        let scene = ui.runtime_mut().scene_mut();
        scene.with_widget_mut_preserving_structure(text_id, |w| {
            w.as_any_mut()
                .downcast_mut::<Label>()
                .unwrap()
                .set_text(text);
        });
        // Empty rows retain the original 59px LogView start exactly. A compact
        // scroll area exposes every retained row without consuming the panel.
        let height = (rows as f32 * 22.).min(88.);
        scene.with_widget_mut_preserving_structure(self.root, |w| {
            let panel = w.as_any_mut().downcast_mut::<eui::AnchorPanel>().unwrap();
            let mut progress = *panel.slot(progress_id).unwrap();
            progress.item.size.height = eui::LayoutLength::Pixels(height);
            panel.set_slot(progress_id, progress).unwrap();
            let mut log = *panel.slot(log_id).unwrap();
            log.y = eui::AnchorAxis::Stretch {
                min: 0.,
                max: 1.,
                start_inset: 59. + if rows == 0 { 0. } else { height + 4. },
                end_inset: 8.,
            };
            panel.set_slot(log_id, log).unwrap();
        });
    }
    fn sync_library_diagnostics_control(&mut self, ui: &mut DeclarativeUi) {
        let snapshot = self.library_progress.shown();
        let identity = snapshot.map(|s| (s.run, s.grant_generation));
        let enabled = snapshot.is_some_and(|s| s.enabled);
        let slot_id = self.template.id("run-output-revoke-slot").unwrap();
        let scene = ui.runtime_mut().scene_mut();
        if self
            .diagnostics_button
            .as_ref()
            .map(|(_, run, grant)| (*run, *grant))
            != identity
            || self.diagnostics_button_enabled != enabled
        {
            if let Some(old) = self.diagnostics_button.take() {
                if self.retired_diagnostics_buttons.len() == 8 {
                    self.retired_diagnostics_buttons.pop_front();
                }
                self.retired_diagnostics_buttons.push_back(old);
            }
            let button = identity.map(|(run, grant)| {
                let style = scene
                    .with_widget(self.clear_source(), |w| {
                        w.as_any().downcast_ref::<Button>().unwrap().style().clone()
                    })
                    .unwrap();
                let mut button = Button::new("撤销此运行诊断权限").with_style(style);
                button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                self.diagnostics_button = Some((button.id(), run, grant));
                Box::new(button) as WidgetRef
            });
            scene.with_widget_mut(slot_id, |w| {
                let slot = w.as_any_mut().downcast_mut::<eui::SizeBox>().unwrap();
                if let Some(button) = button {
                    slot.set_child(button);
                } else {
                    slot.clear_child();
                }
            });
            self.diagnostics_button_enabled = enabled;
        }
        if let Some((id, _, _)) = self.diagnostics_button {
            scene.with_widget_mut_preserving_structure(id, |w| {
                let button = w.as_any_mut().downcast_mut::<Button>().unwrap();
                button.set_enabled(enabled);
                button.set_label(if enabled {
                    "撤销此运行诊断权限"
                } else {
                    "此运行诊断权限已结束"
                });
            });
        }
    }
}
fn log_row(record: &RunOutputEntry) -> LogEntry {
    let kind = match record.kind {
        RunOutputKind::Error => LogKind::Error,
        RunOutputKind::Session => LogKind::Success,
        RunOutputKind::Print => LogKind::Info,
    };
    LogEntry::new(
        record.sequence,
        kind,
        format!(
            "{}{}\n{} · {} · Run:{} · Owner:{} · Asset:{}",
            if record.truncated {
                "[正文已截断] "
            } else {
                ""
            },
            record.text,
            record.origin.origin.label(),
            record.origin.display_name,
            short_id(record.run.map(|run| run.into_raw())),
            record.owner.map_or_else(
                || "—".into(),
                |owner| {
                    format!(
                        "{}/{}",
                        short_id(Some(owner.owner.into_raw())),
                        owner.generation
                    )
                }
            ),
            short_id(record.origin.asset.map(|asset| asset.into_raw()))
        ),
    )
}
fn short_id(id: Option<cell_id::CellId>) -> String {
    // UUID v7 starts with a timestamp, so preserve its distinguishing random tail.
    id.map_or_else(|| "—".into(), |id| id.to_string()[24..].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint::{EffectCallId, InstanceHandle, InvocationScope, RuntimeMessage, SourceOwner};
    use cell_id::IdGeneratorExt;
    use eui::Widget;
    fn message(text: &str) -> RuntimeMessage {
        let mut ids = cell_id::SystemIdGenerator;
        let run = ids.generate();
        let owner = OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let invocation = ids.generate();
        RuntimeMessage {
            scope: InvocationScope {
                run,
                owner,
                instance: InstanceHandle {
                    owner,
                    instance: ids.generate(),
                    generation: 1,
                },
                invocation,
                task: ids.generate(),
            },
            call: EffectCallId {
                invocation,
                frame: ids.generate(),
                node: "print".into(),
                ordinal: 1,
            },
            source: SourceLocation {
                owner: SourceOwner {
                    project: ids.generate::<db::ProjectId>().into_raw(),
                    resource: ids.generate::<db::AssetId>().into_raw(),
                    definition: ids.generate(),
                },
                graph: ids.generate(),
                node: Some(ids.generate()),
                pin: None,
                port: None,
            },
            channel: RuntimeMessageChannel::Console,
            text: text.into(),
            color: [1.; 4],
            duration: std::time::Duration::from_secs(3),
            key: None,
        }
    }
    fn mounted() -> (DeclarativeUi, RunOutputPanel) {
        let (root, panel) = RunOutputPanel::new(&Theme::default());
        let mut ui = DeclarativeUi::new_with_theme(
            "<OverlayPanel id=\"fixture\"/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let slot = ui.output().id("fixture").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(root, RunOutputPanel::mount_slot())
                    .unwrap();
            });
        (ui, panel)
    }
    #[test]
    fn unchanged_sync_preserves_idle_mesh_and_new_output_still_projects() {
        let (mut ui, mut panel) = mounted();
        let size = math::Vec2::new(800., 500.);
        panel.sync(&mut ui);
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..8 {
            panel.sync(&mut ui);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert!(!frame.mesh_changed);
            assert!(frame.timings.base_mesh_reused);
            assert_eq!(frame.timings.layout_passes, 0);
        }
        panel.publish_console(OutputSource::default(), None, None, None, "new output");
        panel.sync(&mut ui);
        assert!(
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default())
                .mesh_changed
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(panel.log_source(), |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<LogView>()
                        .unwrap()
                        .rows()
                        .len()
                }),
            Some(1)
        );
        panel.clear();
        panel.sync(&mut ui);
        assert!(
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default())
                .mesh_changed
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(panel.log_source(), |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<LogView>()
                        .unwrap()
                        .rows()
                        .len()
                }),
            Some(0)
        );
    }
    #[test]
    fn screen_only_is_never_a_console_record_and_runtime_identity_is_retained() {
        let (_, mut panel) = RunOutputPanel::new(&Theme::default());
        let console = message("按钮验证通过");
        let mut screen = console.clone();
        screen.channel = RuntimeMessageChannel::Screen;
        let host_asset = cell_id::SystemIdGenerator.generate();
        let source = OutputSource {
            origin: OutputOrigin::Ui,
            asset: Some(host_asset),
            display_name: "Original UI.eui".into(),
        };
        panel.push_messages(&[RuntimeOutput {
            message: screen,
            origin: source.clone(),
        }]);
        panel.collect();
        assert!(panel.entries().is_empty());
        panel.push_messages(&[RuntimeOutput {
            message: console.clone(),
            origin: source,
        }]);
        panel.collect();
        assert_eq!(panel.entries().len(), 1);
        let record = &panel.entries()[0];
        assert_eq!(record.run, Some(console.scope.run));
        assert_eq!(record.owner, Some(console.scope.owner));
        assert_eq!(record.source, Some(console.source.clone()));
        assert_eq!(record.origin.display_name, "Original UI.eui");
        assert_eq!(record.origin.origin, OutputOrigin::Ui);
        assert_eq!(record.origin.asset, Some(host_asset));
        assert_ne!(
            record.origin.asset.unwrap().into_raw(),
            console.source.owner.resource
        );
    }
    #[test]
    fn row_headers_distinguish_same_named_assets_runs_and_owner_generations() {
        let mut ids = cell_id::SequenceIdGenerator::new(106_300_000);
        let run = ids.generate();
        let owner = OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let record = RunOutputEntry {
            sequence: 1,
            timestamp_millis: 0,
            kind: RunOutputKind::Print,
            level: crate::output_service::OutputLevel::Info,
            run: Some(run),
            owner: Some(owner),
            source: None,
            origin: OutputSource {
                origin: OutputOrigin::Ui,
                asset: Some(ids.generate()),
                display_name: "Same UI.eui".into(),
            },
            text: "first line\n  second line🙂".into(),
            truncated: false,
        };
        let row = log_row(&record);
        let (message, header) = row.text.rsplit_once('\n').unwrap();
        assert_eq!(message, record.text);
        assert!(header.contains("Run:") && header.contains("Owner:") && header.contains("Asset:"));
        let mut other_asset = record.clone();
        other_asset.origin.asset = Some(ids.generate());
        let mut other_run = record.clone();
        let next_run = ids.generate();
        other_run.run = Some(next_run);
        other_run.owner.as_mut().unwrap().run = next_run;
        let mut other_owner = record.clone();
        other_owner.owner.as_mut().unwrap().owner = ids.generate();
        let mut next_generation = record.clone();
        next_generation.owner.as_mut().unwrap().generation += 1;
        for other in [other_asset, other_run, other_owner, next_generation] {
            let other_row = log_row(&other);
            let (message, other_header) = other_row.text.rsplit_once('\n').unwrap();
            assert_ne!(header, other_header);
            assert_eq!(message, record.text);
        }
        assert_eq!(row.text.rsplit_once('\n').unwrap().0, record.text);
    }
    #[test]
    fn explicit_shared_service_aggregates_multiple_panels_and_stopped_history() {
        let service = Arc::new(OutputService::new(Default::default()));
        let (_, mut first) = RunOutputPanel::new_with_service(&Theme::default(), service.clone());
        let (_, mut second) = RunOutputPanel::new_with_service(&Theme::default(), service);
        let run = cell_id::SystemIdGenerator.generate();
        first.begin(run, "UI A");
        first.publish_console(
            OutputSource {
                origin: OutputOrigin::Ui,
                asset: None,
                display_name: "A.eui".into(),
            },
            Some(run),
            None,
            None,
            "A print",
        );
        second.publish_console(
            OutputSource {
                origin: OutputOrigin::Scene,
                asset: None,
                display_name: "B.scene".into(),
            },
            None,
            None,
            None,
            "B print",
        );
        first.stop();
        first.collect();
        second.collect();
        assert_eq!(first.entries(), second.entries());
        assert_eq!(first.entries().len(), 4);
        assert_eq!(first.entries()[1].origin.display_name, "A.eui");
        assert_eq!(first.entries()[2].origin.display_name, "B.scene");
        assert!(first.status().contains("已停止"));
        first.clear();
        second.collect();
        assert!(second.entries().is_empty());
        let (_, isolated_a) = RunOutputPanel::new(&Theme::default());
        let (_, isolated_b) = RunOutputPanel::new(&Theme::default());
        assert!(!Arc::ptr_eq(&isolated_a.service(), &isolated_b.service()));
    }
    #[test]
    fn hidden_collection_stays_bounded_and_can_reveal_ten_thousand_records() {
        let (mut ui, mut panel) = mounted();
        let service = panel.service();
        for index in 0..10_000 {
            service.publish(OutputDraft {
                kind: RunOutputKind::Print,
                run: None,
                owner: None,
                source: None,
                origin: OutputSource::default(),
                text: format!("record {index}"),
            });
        }
        // Collection is independent from visibility, layout and the existence of a runtime.
        let mut passes = 0;
        while panel.needs_frame() {
            assert!(panel.collect() <= 256);
            passes += 1;
        }
        assert_eq!(passes, 40);
        assert_eq!(panel.entries().len(), 10_000);
        panel.sync(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(640., 240.));
        ui.runtime()
            .scene()
            .with_widget(panel.log_source(), |widget| {
                let log = widget.as_any().downcast_ref::<LogView>().unwrap();
                assert_eq!(log.rows().len(), 10_000);
                assert!(log.bounds().width() > 600. && log.bounds().height() > 160.);
                assert!(log.vertical_scroll_range() > 200_000.);
            });
        assert!(
            ui.runtime()
                .scene()
                .semantics_tree()
                .unwrap()
                .find(panel.log_source())
                .is_some()
        );
    }
    #[test]
    fn explicit_clear_rejects_previous_view_sources_and_preserves_status() {
        let (_, old) = RunOutputPanel::new(&Theme::default());
        let (_, mut current) = RunOutputPanel::new(&Theme::default());
        current.fail("编译失败");
        current.collect();
        assert!(
            !current.handle_action(&UiAction::new(old.clear_source(), UiActionKind::Activated))
        );
        assert!(!current.handle_action(&UiAction::new(
            current.clear_source(),
            UiActionKind::ValueChanged
        )));
        assert_eq!(current.entries().len(), 1);
        assert!(current.handle_action(&UiAction::new(
            current.clear_source(),
            UiActionKind::Activated
        )));
        assert!(current.entries().is_empty());
        assert!(current.status().contains("失败"));
    }
    #[test]
    fn original_copy_uses_shared_log_selection_and_a_queued_clipboard_hook() {
        let (mut ui, mut panel) = mounted();
        panel.publish_console(
            OutputSource::default(),
            None,
            None,
            None,
            "line one\n  line two🙂",
        );
        panel.sync(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(640., 240.));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(panel.log_source(), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<LogView>()
                    .unwrap()
                    .select_all();
            });
        panel.sync(&mut ui);
        let copy = panel.template.id("run-output-copy").unwrap();
        assert!(panel.handle_action(&UiAction::new(copy, UiActionKind::Activated)));
        assert!(panel.needs_frame());
        let copied = panel.take_clipboard_text().unwrap();
        assert!(copied.contains("line one\n  line two🙂"));
        assert!(panel.take_clipboard_text().is_none());
    }
    fn progress_snapshot(run: RunId) -> DiagnosticProgressSnapshot {
        let mut source = message("diagnostic source");
        source.scope.run = run;
        source.scope.owner.run = run;
        source.scope.instance.owner.run = run;
        DiagnosticProgressSnapshot {
            run,
            enabled: true,
            grant_generation: 1,
            generation: 1,
            rows: vec![crate::library_diagnostics::DiagnosticProgressRow {
                scope: source.scope,
                call: source.call,
                source: source.source,
                label: "迭代轮数".into(),
                completed: 256,
                total: 1024,
                phase: crate::library_diagnostics::ProgressPhase::Working,
            }],
        }
    }
    #[test]
    fn progress_uses_real_counts_clear_keeps_rows_and_empty_restores_original_log_space() {
        let (mut ui, mut panel) = mounted();
        let run = cell_id::SystemIdGenerator.generate();
        panel.begin(run, "Task");
        panel.sync(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(1000., 240.));
        let original = ui
            .runtime()
            .scene()
            .with_widget(panel.log_source(), |w| w.bounds())
            .unwrap();
        panel.set_library_progress(Some(progress_snapshot(run)));
        // The initial empty projection may already have been drawn; advance
        // only the projection clock in this deterministic presentation test.
        panel
            .library_progress
            .project(web_time::Instant::now() + std::time::Duration::from_millis(100));
        panel.sync_library_progress(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(1000., 240.));
        let text = panel.library_progress.text();
        assert!(text.contains("256/1024 · 计算中"));
        let viewport = ui
            .runtime()
            .scene()
            .with_widget(panel.template.id("run-output-progress").unwrap(), |w| {
                w.as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .viewport_rect()
            })
            .unwrap();
        let content = ui
            .runtime()
            .scene()
            .with_widget(
                panel.template.id("run-output-progress-text").unwrap(),
                |w| w.bounds(),
            )
            .unwrap();
        assert!(
            viewport.height() >= content.height(),
            "the compact single-row viewport must contain the complete label, not clip it: {viewport:?} / {content:?}"
        );
        let with_rows = ui
            .runtime()
            .scene()
            .with_widget(panel.log_source(), |w| w.bounds())
            .unwrap();
        assert!(with_rows.min.y > original.min.y);
        panel.clear();
        assert!(panel.entries().is_empty());
        assert_eq!(
            panel.library_progress.text(),
            text,
            "clearing logs is not a diagnostic budget reset"
        );
        panel.set_library_progress(None);
        panel.sync(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(1000., 240.));
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(panel.log_source(), |w| w.bounds())
                .unwrap(),
            original
        );
    }
    #[test]
    fn revoke_actions_keep_the_displayed_run_and_grant_across_run_switch_and_stop() {
        let (mut ui, mut panel) = mounted();
        let a = cell_id::SystemIdGenerator.generate();
        let b = cell_id::SystemIdGenerator.generate();
        panel.begin(a, "A");
        panel.set_library_progress(Some(progress_snapshot(a)));
        panel.sync(&mut ui);
        let old_button = panel.diagnostics_button.unwrap().0;
        assert!(panel.handle_action(&UiAction::new(old_button, UiActionKind::Activated)));
        panel.begin(b, "B");
        let mut current = progress_snapshot(b);
        current.grant_generation = 9;
        panel.set_library_progress(Some(current));
        panel.sync(&mut ui);
        let current_button = panel.diagnostics_button.unwrap().0;
        assert_ne!(
            old_button, current_button,
            "retired UI identities must not target the next Run"
        );
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((a, 1)));
        assert!(panel.handle_action(&UiAction::new(old_button, UiActionKind::Activated)));
        assert_eq!(
            panel.take_library_diagnostics_revoke(),
            Some((a, 1)),
            "a late old action retains its original identity"
        );
        assert!(panel.handle_action(&UiAction::new(current_button, UiActionKind::Activated)));
        panel.stop();
        panel.sync(&mut ui);
        assert!(panel.library_progress.shown().is_none());
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((b, 9)));
        panel.set_library_progress(Some(progress_snapshot(b)));
        panel.sync(&mut ui);
        assert!(panel.library_progress.shown().is_none());
        assert!(panel.diagnostics_button.is_none());
    }
    #[test]
    fn same_stamp_permission_withdrawal_retires_the_button_before_the_next_numeric_tick() {
        let (mut ui, mut panel) = mounted();
        let run = cell_id::SystemIdGenerator.generate();
        panel.begin(run, "Task");
        panel.set_library_progress(Some(progress_snapshot(run)));
        panel.sync(&mut ui);
        let old_button = panel.diagnostics_button.unwrap().0;
        let old_text = panel.library_progress.text();
        let mut withdrawn = progress_snapshot(run);
        withdrawn.enabled = false;
        panel.set_library_progress(Some(withdrawn));
        panel.sync(&mut ui);
        let retired_button = panel.diagnostics_button.unwrap().0;
        assert_ne!(old_button, retired_button);
        assert!(!panel.diagnostics_button_enabled);
        assert_eq!(panel.library_progress.text(), old_text);
        assert!(panel.handle_action(&UiAction::new(old_button, UiActionKind::Activated)));
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((run, 1)));
        panel.set_library_progress(Some(progress_snapshot(run)));
        panel.sync(&mut ui);
        assert!(!panel.diagnostics_button_enabled);
    }

    // Pointer input crosses the actual mounted widget tree; no UiAction is injected.
    // DeclarativeUi currently exposes runtime().update_with_input; there is no
    // separate DeclarativeUi::update API in this source snapshot.
    fn pointer_revoke_component_frame(
        ui: &mut DeclarativeUi,
        panel: &mut RunOutputPanel,
        input: &mut input::UiInputCollector,
        size: math::Vec2,
    ) -> eui::UiFrame {
        let frame = ui
            .runtime_mut()
            .update_with_input(size, &input.next_frame_with_delta(None, 0.));
        ui.capture_bindings(&frame);
        for action in &frame.actions {
            panel.handle_action(action);
        }
        panel.sync(ui);
        ui.apply_bindings();
        frame
    }
    fn pointer_revoke_button_center(
        ui: &DeclarativeUi,
        panel: &RunOutputPanel,
        size: math::Vec2,
    ) -> (WidgetId, math::Vec2) {
        let id = panel
            .diagnostics_button
            .expect("displayed revoke identity")
            .0;
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                assert!(
                    widget.is_enabled(),
                    "current revoke button is actually enabled"
                );
                widget.bounds()
            })
            .expect("dynamic button is mounted in SizeBox/HBox");
        assert!(
            bounds.width() > 1. && bounds.height() > 1.,
            "real button bounds: {bounds:?}"
        );
        let center = (bounds.min + bounds.max) * 0.5;
        assert!(
            center.x >= 0. && center.y >= 0. && center.x < size.x && center.y < size.y,
            "click point must be inside the actual fixture viewport: {bounds:?}"
        );
        let hit = ui.runtime().scene().hit_test_widget(center);
        let slot_bounds = ui
            .runtime()
            .scene()
            .with_widget(panel.template.id("run-output-revoke-slot").unwrap(), |w| {
                w.bounds()
            });
        assert_eq!(
            hit,
            Some(id),
            "visible revoke geometry must be in the retained hit path: button={bounds:?}, slot={slot_bounds:?}, center={center:?}"
        );
        (id, center)
    }
    #[test]
    fn object_grant_button_uses_real_pointer_and_never_retargets_a_held_gesture() {
        let (mut ui, mut panel) = mounted();
        let size = math::Vec2::new(1440., 260.);
        let a = cell_id::SystemIdGenerator.generate();
        let b = cell_id::SystemIdGenerator.generate();
        let snapshot = |run| crate::application_runtime_host::UiValueAccessSnapshot {
            run,
            generation: 1,
            enabled: true,
        };
        panel.set_library_ui_access(Some(snapshot(a)));
        panel.sync(&mut ui);
        let mut input = input::UiInputCollector::default();
        input.focus_gained();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        let center = |ui: &DeclarativeUi, id: WidgetId| {
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let bounds = widget.bounds();
                    (bounds.min + bounds.max) * 0.5
                })
                .unwrap()
        };
        let first = panel.ui_access.button_id().unwrap();
        let point = center(&ui, first);
        assert_eq!(ui.runtime().scene().hit_test_widget(point), Some(first));
        input.pointer_moved(point);
        input.primary_pressed();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(panel.take_library_ui_revoke().is_none());
        panel.set_library_ui_access(Some(snapshot(a)));
        panel.sync(&mut ui);
        assert_eq!(panel.ui_access.button_id(), Some(first));
        input.primary_released();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert_eq!(panel.take_library_ui_revoke(), Some((a, 1)));
        input.primary_pressed();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        panel.set_library_ui_access(None);
        panel.sync(&mut ui);
        panel.set_library_ui_access(Some(snapshot(b)));
        panel.sync(&mut ui);
        input.primary_released();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            panel.take_library_ui_revoke().is_none(),
            "old Down cannot activate the replacement grant"
        );
        let next = panel.ui_access.button_id().unwrap();
        assert_ne!(first, next);
        input.pointer_moved(center(&ui, next));
        input.primary_pressed();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        input.primary_released();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert_eq!(panel.take_library_ui_revoke(), Some((b, 1)));
        panel.set_library_ui_access(Some(
            crate::application_runtime_host::UiValueAccessSnapshot {
                enabled: false,
                ..snapshot(b)
            },
        ));
        panel.sync(&mut ui);
        panel.set_library_ui_access(None);
        panel.sync(&mut ui);
        panel.set_library_ui_access(Some(snapshot(b)));
        panel.sync(&mut ui);
        assert!(
            !ui.runtime()
                .scene()
                .with_widget(panel.ui_access.button_id().unwrap(), |widget| widget
                    .is_enabled())
                .unwrap(),
            "old same-generation projection cannot re-enable revoked grant"
        );
    }

    #[test]
    fn actual_pointer_revoke_button_emits_current_run_and_grant_after_down_up() {
        let (mut ui, mut panel) = mounted();
        let size = math::Vec2::new(1200., 260.);
        let run = cell_id::SystemIdGenerator.generate();
        let mut snapshot = progress_snapshot(run);
        snapshot.grant_generation = 7;
        panel.begin(run, "Pointer revoke");
        panel.set_library_progress(Some(snapshot));
        panel.sync(&mut ui);
        let mut input = input::UiInputCollector::default();
        input.focus_gained();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        let (button, center) = pointer_revoke_button_center(&ui, &panel, size);
        assert!(panel.take_library_diagnostics_revoke().is_none());

        input.pointer_moved(center);
        input.primary_pressed();
        let down = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            down.actions
                .iter()
                .any(|action| action.source == button && action.kind == UiActionKind::Pressed),
            "physical Down must reach the mounted dynamic button: {:?}",
            down.actions
        );
        assert!(
            panel.take_library_diagnostics_revoke().is_none(),
            "Down alone cannot revoke"
        );
        assert_eq!(
            panel.diagnostics_button.unwrap().0,
            button,
            "normal row sync must preserve the pressed button identity"
        );

        input.primary_released();
        let up = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert_eq!(
            up.actions
                .iter()
                .filter(|action| action.source == button && action.kind == UiActionKind::Activated)
                .count(),
            1,
            "one physical Up must produce exactly the original Button Activated: {:?}",
            up.actions
        );
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((run, 7)));
        assert!(panel.take_library_diagnostics_revoke().is_none());
    }
    #[test]
    fn actual_pointer_revoke_retirement_between_down_up_does_not_activate_replacement() {
        let (mut ui, mut panel) = mounted();
        let size = math::Vec2::new(1200., 260.);
        let run = cell_id::SystemIdGenerator.generate();
        let mut snapshot = progress_snapshot(run);
        snapshot.grant_generation = 11;
        panel.begin(run, "Pointer retirement");
        panel.set_library_progress(Some(snapshot.clone()));
        panel.sync(&mut ui);
        let mut input = input::UiInputCollector::default();
        input.focus_gained();
        pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        let (old, center) = pointer_revoke_button_center(&ui, &panel, size);
        input.pointer_moved(center);
        input.primary_pressed();
        let down = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            down.actions
                .iter()
                .any(|action| action.source == old && action.kind == UiActionKind::Pressed)
        );

        // Model the current !live.authorized -> None -> authorized-same-stamp
        // presentation path, without claiming that SourceBusy caused a live run.
        panel.set_library_progress(None);
        panel.sync(&mut ui);
        assert!(panel.diagnostics_button.is_none());
        panel.set_library_progress(Some(snapshot));
        // Advance only the disposable projection clock; no timer/sleep or fake UI
        // event is needed to wait out its normal100ms coalescing interval.
        assert!(
            panel
                .library_progress
                .project(web_time::Instant::now() + std::time::Duration::from_millis(100))
        );
        panel.sync_library_progress(&mut ui);
        // Layout is rebuilt on the real Up input frame below. At this point
        // only inspect identity, not freshly mounted zero-size geometry.
        let new = panel.diagnostics_button.unwrap().0;
        assert_ne!(old, new);
        input.primary_released();
        let up = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            !up.actions
                .iter()
                .any(|action| action.source == new && action.kind == UiActionKind::Activated),
            "old Down cannot activate the replacement Button: {:?}",
            up.actions
        );
        assert!(
            panel.take_library_diagnostics_revoke().is_none(),
            "an interrupted physical gesture must not silently target the new identity"
        );

        // A new complete gesture on the actual replacement geometry must work.
        let (current, fresh_center) = pointer_revoke_button_center(&ui, &panel, size);
        assert_eq!(current, new);
        input.pointer_moved(fresh_center);
        input.primary_pressed();
        let down = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            down.actions
                .iter()
                .any(|action| action.source == current && action.kind == UiActionKind::Pressed)
        );
        input.primary_released();
        let up = pointer_revoke_component_frame(&mut ui, &mut panel, &mut input, size);
        assert!(
            up.actions
                .iter()
                .any(|action| action.source == current && action.kind == UiActionKind::Activated)
        );
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((run, 11)));
    }
    #[test]
    fn hidden_projection_collects_bounded_output_without_mutating_widgets_or_requesting_view_frames()
     {
        let (mut ui, mut panel) = mounted();
        panel.sync(&mut ui);
        ui.runtime_mut().update(math::Vec2::new(800., 500.));
        let count_id = panel.template.id("run-output-count").unwrap();
        let original_count = ui
            .runtime()
            .scene()
            .with_widget(count_id, |w| {
                w.as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap();
        let run = cell_id::SystemIdGenerator.generate();
        panel.begin(run, "Hidden task");
        panel.set_library_progress(Some(progress_snapshot(run)));
        panel.set_library_ui_access(Some(
            crate::application_runtime_host::UiValueAccessSnapshot {
                run,
                generation: 1,
                enabled: true,
            },
        ));
        for index in 0..10_000 {
            panel.publish_console(
                OutputSource::default(),
                Some(run),
                None,
                None,
                &format!("hidden {index}"),
            );
        }
        let mut passes = 0;
        while panel.needs_frame_for_visibility(false) {
            let before = panel.entries.len();
            assert!(!panel.sync_for_visibility(&mut ui, false));
            assert!(panel.entries.len() - before <= 256);
            passes += 1;
            assert!(passes <= 40);
        }
        assert_eq!(passes, 40);
        assert_eq!(panel.entries.len(), 10_001);
        assert!(panel.dirty && panel.rows_dirty);
        assert!(panel.needs_frame_for_visibility(true));
        assert!(!panel.needs_frame_for_visibility(false));
        assert_eq!(
            ui.runtime().scene().with_widget(panel.log_source(), |w| {
                w.as_any().downcast_ref::<LogView>().unwrap().rows().len()
            }),
            Some(0)
        );
        assert_eq!(
            ui.runtime().scene().with_widget(count_id, |w| {
                w.as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            }),
            Some(original_count)
        );
        assert!(panel.diagnostics_button.is_none());
        assert!(panel.ui_access.button_id().is_none());
        assert!(panel.sync_for_visibility(&mut ui, true));
        assert_eq!(
            ui.runtime().scene().with_widget(panel.log_source(), |w| {
                w.as_any().downcast_ref::<LogView>().unwrap().rows().len()
            }),
            Some(10_001)
        );
        assert!(panel.diagnostics_button.is_some());
        assert!(panel.ui_access.button_id().is_some());
        assert!(!panel.needs_frame_for_visibility(true));
    }

    #[test]
    fn hidden_withdrawal_run_switch_and_stop_keep_exact_button_identities_until_reveal() {
        let (mut ui, mut panel) = mounted();
        let a = cell_id::SystemIdGenerator.generate();
        let b = cell_id::SystemIdGenerator.generate();
        panel.begin(a, "A");
        panel.set_library_progress(Some(progress_snapshot(a)));
        panel.sync(&mut ui);
        let old_button = panel.diagnostics_button.unwrap().0;
        assert!(!panel.sync_for_visibility(&mut ui, false));
        let mut withdrawn = progress_snapshot(a);
        withdrawn.enabled = false;
        panel.set_library_progress(Some(withdrawn));
        assert!(!panel.library_progress.shown().unwrap().enabled);
        assert!(!panel.sync_for_visibility(&mut ui, false));
        assert!(!panel.needs_frame_for_visibility(false));
        assert!(panel.handle_action(&UiAction::new(old_button, UiActionKind::Activated)));
        panel.begin(b, "B");
        let mut next = progress_snapshot(b);
        next.grant_generation = 9;
        panel.set_library_progress(Some(next));
        assert!(!panel.sync_for_visibility(&mut ui, false));
        assert_eq!(panel.diagnostics_button.unwrap().0, old_button);
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((a, 1)));
        assert!(panel.sync_for_visibility(&mut ui, true));
        let current = panel.diagnostics_button.unwrap().0;
        assert_ne!(current, old_button);
        assert!(panel.handle_action(&UiAction::new(old_button, UiActionKind::Activated)));
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((a, 1)));
        assert!(!panel.sync_for_visibility(&mut ui, false));
        panel.stop();
        assert!(panel.library_progress.shown().is_none());
        assert!(!panel.sync_for_visibility(&mut ui, false));
        assert!(!panel.needs_frame_for_visibility(false));
        assert!(panel.sync_for_visibility(&mut ui, true));
        assert!(panel.diagnostics_button.is_none());
        assert!(panel.handle_action(&UiAction::new(current, UiActionKind::Activated)));
        assert_eq!(panel.take_library_diagnostics_revoke(), Some((b, 9)));
    }
}
