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

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("cell-editor", "run-output", 2,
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
    selected_original: Option<String>,
    clipboard_text: Option<String>,
    last_tail_sequence: u64,
    last_at_tail: bool,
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
                selected_original: None,
                clipboard_text: None,
                last_tail_sequence: 0,
                last_at_tail: true,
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
    pub(crate) fn entries(&self) -> &VecDeque<Arc<RunOutputEntry>> {
        &self.entries
    }
    pub(crate) fn status(&self) -> &str {
        &self.status
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.stats.retained_bytes
    }
    pub(crate) fn service(&self) -> Arc<OutputService> {
        self.service.clone()
    }
    pub(crate) fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.service.set_waker(Some(wake));
    }
    pub(crate) fn output_stats(&self) -> OutputStats {
        self.service.stats()
    }
    pub(crate) fn needs_frame(&self) -> bool {
        self.service.has_pending()
            || self.service.generation() != self.seen_generation
            || self.clipboard_text.is_some()
            || self.follow_requested
    }
    pub(crate) fn log_source(&self) -> WidgetId {
        self.template.id("run-output-log").unwrap()
    }
    pub(crate) fn take_clipboard_text(&mut self) -> Option<String> {
        self.clipboard_text.take()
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
    /// Adapter for legacy Blueprint/Scene output; never reads process stdout.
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
    pub(crate) fn publish_error(
        &mut self,
        origin: OutputSource,
        run: Option<RunId>,
        owner: Option<OwnerHandle>,
        source: Option<SourceLocation>,
        text: &str,
    ) {
        self.publish(RunOutputKind::Error, run, owner, source, origin, text);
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
    /// P1/P4 compatibility adapter. The old UI test dock displayed Screen in
    /// Output. P3 replaces this with a separate Screen presenter and removes
    /// this method. Deduplication is confined to one drained runtime batch.
    pub(crate) fn push_legacy_messages(&mut self, outputs: &[RuntimeOutput]) {
        let mut seen = std::collections::HashSet::new();
        for output in outputs {
            let message = &output.message;
            let key = (
                message.scope,
                &message.call,
                &message.source,
                message.text.as_str(),
            );
            if !seen.insert(key) {
                continue;
            }
            let mut copy = output.clone();
            copy.message.channel = RuntimeMessageChannel::Console;
            self.push_messages(std::slice::from_ref(&copy));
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
        if action.kind != UiActionKind::Activated {
            return false;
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
    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi) {
        self.collect();
        let log_id = self.log_source();
        let scene = ui.runtime_mut().scene_mut();
        if scene.with_widget(self.root, |_| ()).is_none() {
            return;
        }
        let rows_changed = self.rows_dirty;
        let entries = &self.entries;
        let follow = self.follow_requested;
        let observation = scene
            .with_widget_mut_preserving_structure(log_id, |widget| {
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
            return;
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
            "{}{} · {} · Run:{} · Owner:{} · Asset:{}\n{}",
            if record.truncated {
                "[正文已截断] "
            } else {
                ""
            },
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
            short_id(record.origin.asset.map(|asset| asset.into_raw())),
            record.text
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
        let header = row.text.split_once('\n').unwrap().0;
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
            assert_ne!(header, other_row.text.split_once('\n').unwrap().0);
            assert_eq!(other_row.text.split_once('\n').unwrap().1, record.text);
        }
        assert_eq!(row.text.split_once('\n').unwrap().1, record.text);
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
    #[test]
    fn legacy_screen_only_remains_visible_and_cross_channel_twins_deduplicate() {
        let (_, mut panel) = RunOutputPanel::new(&Theme::default());
        let console = message("legacy UI Screen");
        let mut screen = console.clone();
        screen.channel = RuntimeMessageChannel::Screen;
        let source = OutputSource {
            origin: OutputOrigin::Ui,
            asset: Some(cell_id::SystemIdGenerator.generate()),
            display_name: "Original UI.eui".into(),
        };
        panel.push_legacy_messages(&[RuntimeOutput {
            message: screen.clone(),
            origin: source.clone(),
        }]);
        panel.collect();
        assert_eq!(panel.entries().len(), 1);
        assert_eq!(panel.entries()[0].text, "legacy UI Screen");
        assert_eq!(panel.entries()[0].origin, source);

        let (_, mut another) = RunOutputPanel::new(&Theme::default());
        another.push_legacy_messages(&[
            RuntimeOutput {
                message: screen,
                origin: source.clone(),
            },
            RuntimeOutput {
                message: console,
                origin: source.clone(),
            },
        ]);
        another.collect();
        assert_eq!(another.entries().len(), 1);
        assert_eq!(another.entries()[0].origin, source);
    }
}
