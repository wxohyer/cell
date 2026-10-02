//! Bounded, retained runtime output. This presentation model owns no author or VM state.
use blueprint::{RunId, RuntimeMessage, SourceLocation};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    Button, DeclarativeUi, Label, TextInput, Theme, UiAction, UiActionKind, WidgetId, WidgetRef,
};
use std::collections::{HashSet, VecDeque};

const MAX_ENTRIES: usize = 256;
const MAX_BYTES: usize = 1024 * 1024;
const MAX_TEXT_BYTES: usize = MAX_BYTES / 4;
const TRUNCATED_SUFFIX: &str = "\n[此条输出过长，已截断]";

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "cell-editor", "run-output", 1,
        include_str!("../ui/run_output.eui.xml"),
        include_str!("../ui/run_output.eui.css"),
    ).expect("valid run output template");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunOutputKind {
    Session,
    Print,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunOutputEntry {
    pub kind: RunOutputKind,
    pub run: Option<RunId>,
    pub source: Option<SourceLocation>,
    pub text: String,
}

impl RunOutputEntry {
    fn retained_bytes(&self) -> usize {
        self.text.len() + std::mem::size_of::<Self>()
    }
}

pub(crate) struct RunOutputPanel {
    template: TemplateInstance,
    root: WidgetId,
    entries: VecDeque<RunOutputEntry>,
    retained_bytes: usize,
    discarded: usize,
    active_run: Option<RunId>,
    status: String,
    dirty: bool,
}

impl RunOutputPanel {
    pub(crate) fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut template = TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&eui::WidgetFactoryRegistry::new(), theme)
                .expect("run output template build")
        });
        let root = template.take_root();
        let root_id = root.id();
        (
            root,
            Self {
                template,
                root: root_id,
                entries: VecDeque::new(),
                retained_bytes: 0,
                discarded: 0,
                active_run: None,
                status: "尚未开始测试".into(),
                dirty: true,
            },
        )
    }

    pub(crate) fn root_id(&self) -> WidgetId {
        self.root
    }

    /// Anchor content has no intrinsic size. Its shell-owned Overlay slot must
    /// fill both axes so records receive a real viewport instead of a zero box.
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
    pub(crate) fn entries(&self) -> &VecDeque<RunOutputEntry> {
        &self.entries
    }
    pub(crate) fn status(&self) -> &str {
        &self.status
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.retained_bytes
    }

    pub(crate) fn set_status(&mut self, status: &str) {
        let status = bounded_text(status);
        if self.status != status {
            self.status = status;
            self.dirty = true;
        }
    }

    pub(crate) fn preparing(&mut self, label: &str) {
        self.status = bounded_text(&format!("正在准备：{label}"));
        self.dirty = true;
    }

    pub(crate) fn begin(&mut self, run: RunId, label: &str) {
        self.active_run = Some(run);
        self.status = bounded_text(&format!("运行中：{label}"));
        self.append(RunOutputEntry {
            kind: RunOutputKind::Session,
            run: Some(run),
            source: None,
            text: format!("开始测试：{label}"),
        });
    }

    pub(crate) fn stop(&mut self) {
        if let Some(run) = self.active_run.take() {
            self.append(RunOutputEntry {
                kind: RunOutputKind::Session,
                run: Some(run),
                source: None,
                text: "测试已停止，运行实例已销毁。".into(),
            });
        }
        self.status = "已停止 · 记录已保留".into();
        self.dirty = true;
    }

    pub(crate) fn fail(&mut self, error: &str) {
        self.status = "测试失败 · 查看错误记录".into();
        self.push_error(self.active_run, error);
    }

    pub(crate) fn push_error(&mut self, run: Option<RunId>, error: &str) {
        self.append(RunOutputEntry {
            kind: RunOutputKind::Error,
            run,
            source: None,
            text: error.into(),
        });
    }

    /// Screen and Console copies of the same effect form one printed record.
    /// Deduplication is confined to this drained batch: repeated invocations remain visible.
    pub(crate) fn push_messages(&mut self, messages: &[RuntimeMessage]) {
        let mut seen = HashSet::new();
        for message in messages {
            let key = (
                message.scope,
                &message.call,
                &message.source,
                message.text.as_str(),
            );
            if !seen.insert(key) {
                continue;
            }
            self.append(RunOutputEntry {
                kind: RunOutputKind::Print,
                run: Some(message.scope.run),
                source: Some(message.source.clone()),
                text: message.text.clone(),
            });
        }
    }

    fn append(&mut self, mut entry: RunOutputEntry) {
        entry.text = bounded_text(&entry.text);
        self.retained_bytes += entry.retained_bytes();
        self.entries.push_back(entry);
        while self.entries.len() > MAX_ENTRIES || self.retained_bytes > MAX_BYTES {
            let removed = self
                .entries
                .pop_front()
                .expect("bounded output contains an entry");
            self.retained_bytes -= removed.retained_bytes();
            self.discarded = self.discarded.saturating_add(1);
        }
        self.dirty = true;
    }

    /// A local presentation operation; it never sends a Project Command.
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.retained_bytes = 0;
        self.discarded = 0;
        self.dirty = true;
    }

    pub(crate) fn handle_action(&mut self, action: &UiAction) -> bool {
        if action.source != self.clear_source() || action.kind != UiActionKind::Activated {
            return false;
        }
        self.clear();
        true
    }

    pub(crate) fn sync(&mut self, ui: &mut DeclarativeUi) {
        if !self.dirty {
            return;
        }
        let scene = ui.runtime_mut().scene_mut();
        // Leave the model dirty if it has not yet been mounted into the shell's one UiScene.
        if scene.with_widget(self.root, |_| ()).is_none() {
            return;
        }
        for (name, text) in [
            ("run-output-status", self.status.clone()),
            (
                "run-output-count",
                if self.discarded == 0 {
                    format!("{} 条记录 · 停止后保留 · 可选中复制", self.entries.len())
                } else {
                    format!(
                        "{} 条记录 · 已移除 {} 条较早记录 · 可选中复制",
                        self.entries.len(),
                        self.discarded
                    )
                },
            ),
        ] {
            scene.with_widget_mut_preserving_structure(self.template.id(name).unwrap(), |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text);
            });
        }
        let text = self.display_text();
        scene.with_widget_mut_preserving_structure(
            self.template.id("run-output-text").unwrap(),
            |widget| {
                let input = widget.as_any_mut().downcast_mut::<TextInput>().unwrap();
                input.set_multiline(true);
                input.set_read_only(true);
                if input.text() != text {
                    input.set_text(text);
                }
            },
        );
        scene.with_widget_mut_preserving_structure(self.clear_source(), |widget| {
            let button = widget.as_any_mut().downcast_mut::<Button>().unwrap();
            button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
            button.set_enabled(!self.entries.is_empty());
        });
        self.dirty = false;
    }

    fn display_text(&self) -> String {
        if self.entries.is_empty() {
            return "尚无输出。点击按钮或拖动滑块，查看蓝图打印与错误。".into();
        }
        let mut text = String::new();
        for entry in &self.entries {
            let kind = match entry.kind {
                RunOutputKind::Session => "会话",
                RunOutputKind::Print => "打印",
                RunOutputKind::Error => "错误",
            };
            text.push_str(&format!("[{kind}] {}\n", entry.text));
        }
        text
    }
}

fn bounded_text(text: &str) -> String {
    if text.len() <= MAX_TEXT_BYTES {
        return text.into();
    }
    let mut end = MAX_TEXT_BYTES - TRUNCATED_SUFFIX.len();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{TRUNCATED_SUFFIX}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint::{
        EffectCallId, InstanceHandle, InvocationScope, OwnerHandle, RuntimeMessageChannel,
        SourceOwner,
    };
    use cell_id::IdGeneratorExt;
    use eui::Widget;
    use std::{collections::BTreeMap, time::Duration};

    fn message(text: &str) -> RuntimeMessage {
        let mut ids = cell_id::SystemIdGenerator;
        let run = ids.generate();
        let owner = OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let instance = InstanceHandle {
            owner,
            instance: ids.generate(),
            generation: 1,
        };
        let invocation = ids.generate();
        RuntimeMessage {
            scope: InvocationScope {
                run,
                owner,
                instance,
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
            channel: RuntimeMessageChannel::Screen,
            text: text.into(),
            color: [1.; 4],
            duration: Duration::from_secs(3),
            key: None,
        }
    }

    #[test]
    fn one_effect_prints_once_but_multiple_clicks_and_values_remain_visible() {
        let (_, mut panel) = RunOutputPanel::new(&Theme::default());
        let first = message("按钮验证通过");
        let mut console = first.clone();
        console.channel = RuntimeMessageChannel::Console;
        panel.push_messages(&[first.clone(), console]);
        assert_eq!(panel.entries().len(), 1);
        assert_eq!(panel.entries()[0].run, Some(first.scope.run));
        assert_eq!(panel.entries()[0].source, Some(first.source.clone()));
        let mut second_click = first.clone();
        second_click.scope.invocation = cell_id::SystemIdGenerator.generate();
        second_click.call.invocation = second_click.scope.invocation;
        panel.push_messages(&[second_click, message("0.375"), message("0.625")]);
        assert_eq!(panel.entries().len(), 4);
        assert_eq!(panel.entries()[2].text, "0.375");
        assert_eq!(panel.entries()[3].text, "0.625");
    }

    #[test]
    fn stop_preserves_records_and_new_run_appends_a_separator() {
        let (_, mut panel) = RunOutputPanel::new(&Theme::default());
        let first = message("first");
        panel.begin(first.scope.run, "当前界面");
        panel.push_messages(&[first]);
        panel.stop();
        assert_eq!(panel.entries().len(), 3);
        assert!(panel.status().contains("记录已保留"));
        let next = message("second");
        panel.begin(next.scope.run, "下一次界面测试");
        panel.push_messages(&[next]);
        assert_eq!(panel.entries().len(), 5);
        assert_eq!(panel.entries()[3].kind, RunOutputKind::Session);
        assert_eq!(panel.entries()[1].text, "first");
    }

    #[test]
    fn bounded_records_and_utf8_truncation_preserve_recent_output() {
        let (_, mut panel) = RunOutputPanel::new(&Theme::default());
        for index in 0..300 {
            panel.push_error(None, &index.to_string());
        }
        assert_eq!(panel.entries().len(), MAX_ENTRIES);
        assert_eq!(panel.entries().front().unwrap().text, "44");
        assert_eq!(panel.entries().back().unwrap().text, "299");
        assert!(panel.retained_bytes() <= MAX_BYTES);
        let oversized = "滑块数值".repeat(MAX_TEXT_BYTES);
        for _ in 0..8 {
            panel.push_error(None, &oversized);
        }
        assert!(panel.retained_bytes() <= MAX_BYTES);
        assert!(panel.entries().len() < MAX_ENTRIES);
        assert!(
            panel
                .entries()
                .back()
                .unwrap()
                .text
                .ends_with(TRUNCATED_SUFFIX)
        );
        assert!(panel.entries().back().unwrap().text.len() <= MAX_TEXT_BYTES);
        panel.clear();
        assert!(panel.entries().is_empty());
        assert_eq!(panel.retained_bytes(), 0);
        assert_eq!(panel.discarded, 0);
    }

    #[test]
    fn clear_rejects_previous_views_and_non_activation_actions() {
        let (_, old) = RunOutputPanel::new(&Theme::default());
        let (_, mut current) = RunOutputPanel::new(&Theme::default());
        current.fail("编译失败：事件连线类型不匹配");
        assert_eq!(current.entries()[0].kind, RunOutputKind::Error);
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
    fn mounted_panel_is_read_only_and_idle_sync_keeps_text_selection() {
        let (root, mut panel) = RunOutputPanel::new(&Theme::default());
        let mut ui = DeclarativeUi::new_with_theme(
            "<OverlayPanel id=\"fixture\"/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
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
        panel.push_error(None, "编译错误");
        panel.sync(&mut ui);
        let input = panel.template.id("run-output-text").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(input, |widget| {
                let input = widget.as_any_mut().downcast_mut::<TextInput>().unwrap();
                assert!(input.is_read_only());
                assert!(input.is_multiline());
                assert!(input.text().contains("编译错误"));
                input.select_all();
            });
        panel.sync(&mut ui);
        ui.runtime().scene().with_widget(input, |widget| {
            let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
            assert_eq!(input.selection_range(), Some(0..input.text().len()));
        });
        let action = UiAction::new(panel.clear_source(), UiActionKind::Activated);
        assert!(panel.handle_action(&action));
        panel.sync(&mut ui);
        ui.runtime().scene().with_widget(input, |widget| {
            assert!(
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .text()
                    .contains("尚无输出")
            );
        });
    }

    #[test]
    fn output_viewport_fills_shell_slot_and_exposes_visible_multiline_records() {
        let (root, mut panel) = RunOutputPanel::new(&Theme::default());
        let mut ui = DeclarativeUi::new_with_theme(
            "<OverlayPanel id=\"fixture\"/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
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
        let message = message("0.625");
        panel.begin(message.scope.run, "New UI.eui");
        panel.push_messages(&[message]);
        panel.sync(&mut ui);
        for size in [math::Vec2::new(640., 240.), math::Vec2::new(420., 180.)] {
            ui.runtime_mut().update(size);
            let panel_bounds = ui
                .runtime()
                .scene()
                .with_widget(panel.root_id(), |widget| widget.bounds())
                .unwrap();
            assert_eq!(panel_bounds.size(), size);
            let input_id = panel.template.id("run-output-text").unwrap();
            let input_bounds = ui
                .runtime()
                .scene()
                .with_widget(input_id, |widget| {
                    let input = widget.as_any().downcast_ref::<TextInput>().unwrap();
                    assert!(input.is_multiline() && input.is_read_only());
                    assert!(input.text().contains("0.625"));
                    input.bounds()
                })
                .unwrap();
            assert!(input_bounds.width() >= size.x - 24.);
            assert!(input_bounds.height() >= size.y - 76.);
            assert!(
                input_bounds.min.x >= panel_bounds.min.x
                    && input_bounds.max.x <= panel_bounds.max.x
            );
            assert!(
                input_bounds.min.y >= panel_bounds.min.y
                    && input_bounds.max.y <= panel_bounds.max.y
            );
            let semantics = ui.runtime().scene().semantics_tree().unwrap();
            let input = semantics
                .find(input_id)
                .expect("visible output must have an accessibility node");
            assert!(input.bounds.width() > 0. && input.bounds.height() > 0.);
        }
    }
}
