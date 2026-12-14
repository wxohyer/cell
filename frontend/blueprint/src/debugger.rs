//! 保留式私有调试面板；所有运行租约归 Host 管理。
pub use crate::debugger_inspection::{DebugInspectionModel, DebugValueRow};
use crate::debugger_inspection::{bounded_text, grouped_values, valid_selection};
use crate::form_projection as projection;
pub use crate::variable_inspection::redacted_value;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::widgets::ScrollView;
use eui::{
    Button, DeclarativeUi, ListItem, ListView, SelectOption, TabView, Theme, TreeGrid,
    TreeGridColumn, UiAction, UiActionKind, UiActionValue, UiScene, Widget, WidgetExt, WidgetId,
    WidgetRef, WidgetVisibility,
};
thread_local! {static TEMPLATE:ParsedTemplate=ParsedTemplate::parse("blueprint","runtime-debugger",6,include_str!("../ui/debugger.eui.xml"),"").expect("debugger template");}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugSourceTarget {
    Frame,
    Trace,
    Fault,
    Wait,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebuggerIntent {
    StartProject,
    StartGraph,
    Refresh,
    Select(usize),
    Pause,
    Continue,
    Into,
    Over,
    Out,
    ToggleBreakpoint,
    SelectBreakpoint(usize),
    ToggleSelectedBreakpoint,
    RemoveSelectedBreakpoint,
    ClearBreakpoints,
    PreviousBreakpoints,
    NextBreakpoints,
    RetryBreakpointPersistence,
    SelectFrame(usize),
    SelectCausal(usize),
    SelectCaller,
    SelectWatchPin(usize),
    AddWatch,
    SelectWatch(usize),
    RemoveWatch,
    ToggleTrace,
    ClearTrace,
    SelectTrace(usize),
    SelectHistory(usize),
    InspectLive,
    RevealSource(DebugSourceTarget),
}
/// Host 提供的个人断点列表、选择和操作能力的只读展示模型。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BreakpointListModel {
    pub summary: String,
    pub records: Vec<String>,
    pub selected: Option<usize>,
    pub selected_enabled: Option<bool>,
    pub available: bool,
    pub has_records: bool,
    pub previous: bool,
    pub next: bool,
    pub can_retry: bool,
}
/// 调试面板所需运行目标、控制能力、断点和现场的完整只读投影。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DebuggerModel {
    pub run: String,
    pub targets: Vec<String>,
    pub selected: Option<usize>,
    pub status: String,
    pub stack: String,
    pub variables: String,
    pub can_control: bool,
    pub paused: bool,
    pub can_continue: bool,
    pub breakpoints: BreakpointListModel,
    pub can_toggle_cursor_breakpoint: bool,
    pub inspection: DebugInspectionModel,
}
/// Only visual preferences cross a change of debug lease. Widget IDs, values,
/// target selections and permissions always come from the new projection.
#[derive(Debug, PartialEq)]
pub struct DebuggerLayout {
    tab: Option<String>,
    scroll: [f32; 5],
}

// A page retains its own viewport; only the active page has fresh geometry.
const SCROLL_PANES: [(&str, &str); 5] = [
    ("variables", "debug-variables"),
    ("watch", "debug-watch-scroll"),
    ("stack", "debug-frame-scroll"),
    ("breakpoints", "debug-breakpoint-scroll"),
    ("details", "debug-details-scroll"),
];

/// 保留式调试模板及上次展示缓存，输出意图而不管理运行租约。
pub struct DebuggerView {
    template: TemplateInstance,
    presented: Option<DebuggerModel>,
    grid_width: f32,
    pending_scroll: [f32; SCROLL_PANES.len()],
}
impl DebuggerView {
    pub fn new(theme: &Theme) -> (WidgetRef, Self) {
        let mut registry = eui::WidgetFactoryRegistry::new();
        registry
            .register("DebugVariablesGrid", |_, _| {
                Ok(Box::new(TreeGrid::new(columns(328.))))
            })
            .expect("debug tree grid registration");
        let mut template =
            TEMPLATE.with(|p| p.instantiate(&registry, theme).expect("debugger build"));
        let root = template.take_root();
        (
            root,
            Self {
                template,
                presented: Default::default(),
                grid_width: 328.,
                pending_scroll: Default::default(),
            },
        )
    }
    pub fn layout(&self, scene: &UiScene) -> DebuggerLayout {
        let tab = self.active_tab(scene);
        let scroll = std::array::from_fn(|index| {
            let (key, widget) = SCROLL_PANES[index];
            let id = self.id(widget);
            let offset = if key == "variables" {
                projection::read(scene, id, TreeGrid::scroll_offset)
            } else {
                projection::read(scene, id, |w: &ScrollView| w.scroll_offset().y)
            };
            offset.unwrap_or_default().max(self.pending_scroll[index])
        });
        DebuggerLayout { tab, scroll }
    }

    pub fn restore_layout(&mut self, scene: &mut UiScene, layout: DebuggerLayout) {
        if let Some(key) = layout.tab {
            scene.with_widget_mut(self.id("debug-tabs"), |w| {
                if let Some(tabs) = w.as_any_mut().downcast_mut::<TabView>() {
                    tabs.set_active_key(&key);
                }
            });
        }
        self.pending_scroll = layout.scroll;
    }

    fn active_tab(&self, scene: &UiScene) -> Option<String> {
        projection::read(scene, self.id("debug-tabs"), |tabs: &TabView| {
            tabs.active_key().map(str::to_owned)
        })
        .flatten()
    }

    fn restore_active_scroll(&mut self, scene: &mut UiScene) {
        if self.pending_scroll.iter().all(|&offset| offset == 0.) {
            return;
        }
        let Some(active) = self.active_tab(scene) else {
            return;
        };
        let Some((index, (_, widget))) = SCROLL_PANES
            .into_iter()
            .enumerate()
            .find(|(_, (key, _))| *key == active)
        else {
            return;
        };
        let offset = self.pending_scroll[index];
        if offset == 0. {
            return;
        }
        let id = self.id(widget);
        let restored = if active == "variables" {
            projection::read(scene, id, |w: &TreeGrid| w.bounds().height() > 0.) == Some(true)
                && projection::edit(scene, id, |w: &mut TreeGrid| w.set_scroll_offset(offset))
                    .is_some()
        } else {
            projection::read(scene, id, |w: &ScrollView| w.viewport_rect().height() > 0.)
                == Some(true)
                && projection::edit(scene, id, |w: &mut ScrollView| {
                    w.set_scroll_offset(math::Vec2::new(0., offset));
                })
                .is_some()
        };
        if restored {
            self.pending_scroll[index] = 0.;
        }
    }

    pub fn output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
    pub fn intent(&mut self, action: &UiAction) -> Option<DebuggerIntent> {
        let intent = self.decode_intent(action);
        let local_selection_changed = action.kind == UiActionKind::SelectionChanged
            && [
                "debug-target",
                "debug-variables",
                "debug-breakpoint-list",
                "debug-frame",
                "debug-watch-pin",
                "debug-watch-list",
                "debug-trace-list",
                "debug-history-list",
                "debug-causal-list",
            ]
            .into_iter()
            .any(|id| self.template.id(id) == Some(action.source));
        let collapsed = action.kind == UiActionKind::Collapsed
            && Some(action.source) == self.template.id("debug-variables");
        if intent.is_some() || local_selection_changed || collapsed {
            // 本地选择可能已变化；即使 Host 拒绝意图，也必须恢复当前授权投影。
            self.presented = None;
        }
        intent
    }

    fn decode_intent(&self, action: &UiAction) -> Option<DebuggerIntent> {
        if action.kind == UiActionKind::SelectionChanged {
            // ListView 可能另发 Activated。这里只接受一次带稳定键的选择。
            let (entries, key): (&[(&str, fn(usize) -> DebuggerIntent)], _) = match &action.value {
                UiActionValue::Item { key: Some(key), .. } => (
                    &[
                        ("debug-frame", DebuggerIntent::SelectFrame),
                        ("debug-breakpoint-list", DebuggerIntent::SelectBreakpoint),
                        ("debug-watch-list", DebuggerIntent::SelectWatch),
                    ],
                    key,
                ),
                UiActionValue::Selection {
                    key: Some(eui::UiSelectionKey::Text(key)),
                    ..
                } => (
                    &[
                        ("debug-target", DebuggerIntent::Select),
                        ("debug-watch-pin", DebuggerIntent::SelectWatchPin),
                        ("debug-trace-list", DebuggerIntent::SelectTrace),
                        ("debug-history-list", DebuggerIntent::SelectHistory),
                        ("debug-causal-list", DebuggerIntent::SelectCausal),
                    ],
                    key,
                ),
                _ => return None,
            };
            let index = key.parse().ok()?;
            return entries
                .iter()
                .find(|(id, _)| self.template.id(id) == Some(action.source))
                .map(|(_, intent)| intent(index));
        }
        if action.kind != UiActionKind::Activated {
            return None;
        }
        [
            ("debug-watch-add", DebuggerIntent::AddWatch),
            ("debug-watch-remove", DebuggerIntent::RemoveWatch),
            ("debug-trace-toggle", DebuggerIntent::ToggleTrace),
            ("debug-trace-clear", DebuggerIntent::ClearTrace),
            ("debug-inspect-live", DebuggerIntent::InspectLive),
            ("debug-select-caller", DebuggerIntent::SelectCaller),
            (
                "debug-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Frame),
            ),
            (
                "debug-trace-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Trace),
            ),
            (
                "debug-fault-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Fault),
            ),
            (
                "debug-wait-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Wait),
            ),
            ("debug-breakpoint", DebuggerIntent::ToggleBreakpoint),
            (
                "debug-breakpoint-toggle",
                DebuggerIntent::ToggleSelectedBreakpoint,
            ),
            (
                "debug-breakpoint-remove",
                DebuggerIntent::RemoveSelectedBreakpoint,
            ),
            ("debug-breakpoint-clear", DebuggerIntent::ClearBreakpoints),
            (
                "debug-breakpoint-previous",
                DebuggerIntent::PreviousBreakpoints,
            ),
            ("debug-breakpoint-next", DebuggerIntent::NextBreakpoints),
            (
                "debug-breakpoint-retry",
                DebuggerIntent::RetryBreakpointPersistence,
            ),
        ]
        .into_iter()
        .find(|(id, _)| self.template.id(id) == Some(action.source))
        .map(|(_, intent)| intent)
    }
    fn id(&self, key: &str) -> WidgetId {
        self.template.id(key).expect("debugger control")
    }

    fn visible(&self, scene: &mut UiScene, key: &str, show: bool) {
        let state = if show {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        };
        projection::update::<eui::Visibility>(
            scene,
            self.id(key),
            |w| w.visibility() != state,
            |w| w.set_visibility(state),
        );
    }

    fn caption(&self, scene: &mut UiScene, key: &str, text: &str) {
        projection::update::<Button>(
            scene,
            self.id(key),
            |w| w.label() != text,
            |w| w.set_label(text),
        );
    }

    fn section_count(&self, scene: &mut UiScene, key: &str, title: &str, count: usize) {
        let caption = if count == 0 {
            title.to_owned()
        } else {
            format!("{title} {count}")
        };
        projection::update::<TabView>(
            scene,
            self.id("debug-tabs"),
            |tabs| {
                tabs.pages()
                    .iter()
                    .any(|page| page.key() == Some(key) && page.title() != caption)
            },
            |tabs| {
                if let Some(page) = tabs
                    .pages_mut()
                    .iter_mut()
                    .find(|page| page.key() == Some(key))
                {
                    page.set_title(&caption);
                }
            },
        );
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, model: &DebuggerModel) {
        let scene = ui.runtime_mut().scene_mut();
        let grid = self.id("debug-variables");
        // No attached grid means there is no presentation to cache. In particular,
        // the first sync after mounting must still install an identical model.
        let Some(width) = projection::read(scene, grid, |w: &TreeGrid| w.bounds().width().round())
        else {
            self.presented = None;
            return;
        };
        self.restore_active_scroll(scene);
        if width > 0. && width != self.grid_width {
            projection::edit(scene, grid, |w: &mut TreeGrid| {
                w.set_columns(columns(width))
            });
            self.grid_width = width;
        }
        if self.presented.as_ref() == Some(model) {
            return;
        }
        for (key, text) in [("debug-run", &model.run), ("debug-status", &model.status)] {
            projection::label(scene, self.id(key), &bounded_text(text, 240, 3).0);
        }
        self.visible(scene, "debug-status-visible", !model.status.is_empty());
        self.visible(scene, "debug-target-visible", !model.targets.is_empty());
        projection::select(
            scene,
            self.id("debug-target"),
            model
                .targets
                .iter()
                .enumerate()
                .map(|(i, text)| SelectOption::new(i.to_string(), bounded_text(text, 64, 1).0))
                .collect(),
            model.selected,
            !model.targets.is_empty(),
        );
        self.sync_breakpoints(scene, model);
        self.sync_inspection(ui, &model.inspection);
        // 仅缓存展示。Host 仍负责校验授权、来源与租约。
        self.presented = Some(model.clone());
    }

    fn sync_breakpoints(&self, scene: &mut UiScene, model: &DebuggerModel) {
        let page = &model.breakpoints;
        let selected = valid_selection(page.selected, page.records.len()).is_some();
        let cursor = model.can_toggle_cursor_breakpoint;
        let summary = if page.summary.is_empty() {
            "暂无断点"
        } else {
            &page.summary
        };
        projection::label(
            scene,
            self.id("debug-breakpoint-summary"),
            &bounded_text(summary, 240, 3).0,
        );
        sync_list(
            scene,
            self.id("debug-breakpoint-list"),
            &page.records,
            page.selected,
            page.available,
        );
        self.caption(
            scene,
            "debug-breakpoint-toggle",
            match page.selected_enabled {
                Some(true) => "停用",
                Some(false) => "启用",
                None => "切换",
            },
        );
        for (key, show) in [
            ("debug-breakpoints-visible", !page.records.is_empty()),
            ("debug-breakpoint-tools", page.has_records || cursor),
            ("debug-breakpoint-current-visible", cursor),
            ("debug-breakpoint-actions", selected),
            ("debug-breakpoint-clear-visible", page.has_records),
            ("debug-breakpoint-pages", page.previous || page.next),
            ("debug-breakpoint-retry-visible", page.can_retry),
        ] {
            self.visible(scene, key, show);
        }
        for (key, enabled) in [
            ("debug-breakpoint", cursor),
            ("debug-breakpoint-toggle", selected),
            ("debug-breakpoint-remove", selected),
            ("debug-breakpoint-clear", page.has_records),
            ("debug-breakpoint-previous", page.previous),
            ("debug-breakpoint-next", page.next),
            ("debug-breakpoint-retry", page.can_retry),
        ] {
            projection::button(scene, self.id(key), page.available && enabled);
        }
    }

    fn sync_inspection(&self, ui: &mut DeclarativeUi, model: &DebugInspectionModel) {
        let scene = ui.runtime_mut().scene_mut();
        let frame = valid_selection(model.selected_frame, model.frames.len());
        let pin = valid_selection(model.selected_pin, model.pin_choices.len());
        let watch = valid_selection(model.selected_watch, model.watches.len());
        let trace = valid_selection(model.selected_trace, model.trace.len());
        let history = valid_selection(model.selected_history, model.history.len());
        let causal = valid_selection(model.selected_causal, model.causal.len());
        let id = self.id("debug-variables");
        let selected = projection::read(scene, id, TreeGrid::selected).flatten();
        let mut grid = grouped_values(model, selected);
        let mut row_count = grid.rows.len();
        if let Some(Err(error)) =
            projection::edit(scene, id, |tree: &mut TreeGrid| tree.set_rows(grid.rows))
        {
            // A rejected replacement must never leave the previous frame visible.
            log::error!("调试变量表更新失败: {error:?}");
            projection::edit(scene, id, |tree: &mut TreeGrid| tree.set_rows(Vec::new()));
            row_count = 0;
            grid.count = 0;
            grid.detail = None;
            grid.truncated = true;
        }
        self.section_count(scene, "variables", "变量", grid.count);
        self.section_count(scene, "watch", "监视", model.watches.len());
        self.section_count(scene, "stack", "堆栈", model.frames.len());
        let empty = row_count == 0;
        projection::label(
            scene,
            self.id("debug-value-detail"),
            grid.detail.as_deref().unwrap_or_default(),
        );
        projection::label(
            scene,
            self.id("debug-variables-empty"),
            if frame.is_some() {
                "当前帧没有可查看的变量"
            } else if history.is_some() {
                "此现场未保留变量"
            } else {
                "暂停后可查看变量"
            },
        );
        projection::label(
            scene,
            self.id("debug-frames-empty"),
            if history.is_some() {
                "此现场未保留调用堆栈"
            } else {
                "暂停后可查看调用堆栈"
            },
        );
        let show_picker = model.can_inspect && model.can_watch && !model.pin_choices.is_empty();
        // A personal watch can outlive its frame. Removing it needs no live Pin.
        let show_remove = model.can_inspect && watch.is_some();
        let frame_source = model.can_inspect && frame.is_some() && model.can_reveal_frame;
        let trace_source = model.can_inspect && trace.is_some() && model.can_reveal_trace;
        let fault_source = model.can_inspect && history.is_some() && model.can_reveal_fault;
        let wait_source = model.can_inspect && history.is_none() && model.can_reveal_wait;
        for (key, show) in [
            ("debug-variables-visible", !empty),
            ("debug-variables-empty-visible", empty),
            ("debug-value-detail-visible", grid.detail.is_some()),
            (
                "debug-variables-truncated",
                grid.truncated || model.truncated,
            ),
            ("debug-frames-visible", !model.frames.is_empty()),
            ("debug-frames-empty-visible", model.frames.is_empty()),
            ("debug-reveal-visible", frame_source),
            ("debug-trace-reveal-visible", trace_source),
            ("debug-fault-reveal-visible", fault_source),
            ("debug-wait-reveal-visible", wait_source),
            ("debug-watch-visible", !model.watches.is_empty()),
            ("debug-watch-tools", show_picker || show_remove),
            ("debug-watch-picker-visible", show_picker),
            ("debug-watch-add-visible", show_picker),
            ("debug-watch-remove-visible", show_remove),
            (
                "debug-watch-empty-visible",
                !show_picker && model.watches.is_empty(),
            ),
            (
                "debug-watch-detail-visible",
                watch.is_some() && !model.watch_detail.is_empty(),
            ),
        ] {
            self.visible(scene, key, show);
        }
        let mut truncated = model.truncated || grid.truncated;
        truncated |= sync_list(
            scene,
            self.id("debug-frame"),
            &model.frames,
            frame,
            model.can_inspect,
        );
        truncated |= sync_list(
            scene,
            self.id("debug-watch-list"),
            &model.watches,
            watch,
            model.can_inspect,
        );
        for (id, items, selected, enabled) in [
            (
                "debug-causal-list",
                &model.causal,
                causal,
                model.can_inspect,
            ),
            ("debug-watch-pin", &model.pin_choices, pin, model.can_watch),
            ("debug-trace-list", &model.trace, trace, model.can_inspect),
            (
                "debug-history-list",
                &model.history,
                history,
                !model.history.is_empty(),
            ),
        ] {
            let options = items
                .iter()
                .enumerate()
                .map(|(index, text)| {
                    let (text, clipped) = bounded_text(text, 64, 1);
                    truncated |= clipped;
                    let option = SelectOption::new(index.to_string(), text);
                    if id == "debug-watch-pin"
                        && let Some(&Some(marker)) = model.pin_markers.get(index)
                    {
                        option.with_marker(marker)
                    } else {
                        option
                    }
                })
                .collect();
            projection::select(
                scene,
                self.id(id),
                options,
                selected,
                enabled && !items.is_empty(),
            );
        }
        let mut labels = Vec::new();
        for (id, text, empty) in [
            (
                "debug-watch-detail",
                if watch.is_some() {
                    model.watch_detail.as_str()
                } else {
                    ""
                },
                "选择监视项以查看值与状态。",
            ),
            (
                "debug-trace-detail",
                if trace.is_some() {
                    model.trace_detail.as_str()
                } else {
                    ""
                },
                "选择轨迹记录以查看位置与阶段。",
            ),
            ("debug-fault-detail", model.fault.as_str(), "无故障现场。"),
            (
                "debug-causal-detail",
                model.causal_detail.as_str(),
                "没有已捕获的公开调用来源。",
            ),
            (
                "debug-wait-detail",
                model.wait_detail.as_str(),
                "当前调用没有已安装的异步等待。",
            ),
        ] {
            let (text, clipped) = bounded_text(if text.is_empty() { empty } else { text }, 720, 12);
            truncated |= clipped;
            labels.push((id, text));
        }
        let (mut status, clipped) = bounded_text(&model.status, 160, 3);
        truncated |= clipped;
        if truncated {
            if !status.is_empty() {
                status.push('\n');
            }
            status.push_str("部分数据或文字已截断；显示范围有上限。");
        }
        if status.is_empty() {
            status = "选择实时调用或保留现场。值只读，文本由宿主脱敏。".into();
        }
        labels.push(("debug-inspection-status", status));
        for (id, text) in labels {
            projection::label(scene, self.id(id), &text);
        }
        for (id, enabled) in [
            ("debug-watch-add", show_picker && pin.is_some()),
            ("debug-watch-remove", show_remove),
            ("debug-trace-toggle", model.can_record),
            (
                "debug-trace-clear",
                model.can_record && !model.trace.is_empty(),
            ),
            ("debug-inspect-live", model.can_inspect),
            (
                "debug-select-caller",
                model.can_select_caller && causal.is_some(),
            ),
            ("debug-reveal-source", frame_source),
            ("debug-trace-reveal-source", trace_source),
            ("debug-fault-reveal-source", fault_source),
            ("debug-wait-reveal-source", wait_source),
        ] {
            projection::button(scene, self.id(id), enabled);
        }
        self.caption(
            scene,
            "debug-trace-toggle",
            if model.trace_enabled {
                "停止记录"
            } else {
                "开始记录"
            },
        );
    }
}

fn columns(width: f32) -> Vec<TreeGridColumn> {
    // 为 TreeGrid 原生滚动条保留 10 px，避免末列被截掉。
    let usable = (width - 10.).max(0.);
    let name = (usable * 0.43).round();
    let ty = (usable * 0.24).round();
    vec![
        TreeGridColumn::new("名称", name),
        TreeGridColumn::new("类型", ty),
        TreeGridColumn::new("当前值", usable - name - ty),
    ]
}

fn sync_list(
    scene: &mut UiScene,
    id: WidgetId,
    items: &[String],
    selected: Option<usize>,
    enabled: bool,
) -> bool {
    let mut clipped = false;
    let labels: Vec<_> = items
        .iter()
        .map(|item| {
            let (text, truncated) = bounded_text(item, 96, 1);
            clipped |= truncated;
            text
        })
        .collect();
    let enabled = enabled && !items.is_empty();
    let selected_id = |list: &ListView| {
        selected
            .and_then(|i| list.items().get(i))
            .map(|item| item.id)
    };
    projection::update::<ListView>(
        scene,
        id,
        |list| {
            list.is_enabled() != enabled
                || list.selected() != selected_id(list)
                || list
                    .items()
                    .iter()
                    .map(|item| &item.label)
                    .ne(labels.iter())
        },
        |list| {
            if list.items().len() != labels.len() {
                list.clear_items();
                for (i, label) in labels.iter().enumerate() {
                    list.add_item(ListItem::new(label).with_key(i.to_string()));
                }
            } else if list
                .items()
                .iter()
                .map(|item| &item.label)
                .ne(labels.iter())
            {
                for (item, label) in list.items_mut().iter_mut().zip(&labels) {
                    item.label.clone_from(label);
                }
            }
            list.set_selected(selected_id(list));
            list.set_enabled(enabled);
        },
    );
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_strings_are_redacted() {
        for value in [
            blueprint::Value::Str("secret".into()),
            blueprint::Value::Text("secret".into()),
            blueprint::Value::Object("secret".into()),
        ] {
            assert_eq!(redacted_value(Some(&value)), "[文本已隐藏]");
        }
    }

    #[test]
    fn bytes_debug_projection_never_reads_or_formats_payload() {
        use cell_id::{IdGeneratorExt, SystemIdGenerator};
        let run = SystemIdGenerator.generate();
        let owner = blueprint::OwnerHandle {
            run,
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = blueprint::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let value = blueprint::Value::Bytes(issuer.input(owner, b"secret bytes body").unwrap());
        assert_eq!(redacted_value(Some(&value)), "[字节数据已隐藏]");
        assert!(!redacted_value(Some(&value)).contains("secret"));
        assert_eq!(issuer.stats().pins, 0);
    }
}

#[cfg(test)]
mod retained_tests {
    use super::*;
    #[test]
    fn rebuilding_for_a_new_lease_rejects_previous_button_and_selection_ids() {
        let (_, mut old) = DebuggerView::new(&Theme::default());
        let (_, mut new) = DebuggerView::new(&Theme::default());
        for name in [
            "debug-start-project",
            "debug-start-graph",
            "debug-pause",
            "debug-continue",
            "debug-into",
            "debug-over",
            "debug-out",
        ] {
            assert!(old.template.id(name).is_none(), "toolbar owns {name}");
        }
        for name in [
            "debug-breakpoint",
            "debug-breakpoint-toggle",
            "debug-breakpoint-remove",
            "debug-breakpoint-clear",
            "debug-breakpoint-previous",
            "debug-breakpoint-next",
            "debug-breakpoint-retry",
        ] {
            let action = UiAction::new(old.template.id(name).unwrap(), UiActionKind::Activated);
            assert!(old.intent(&action).is_some());
            assert_eq!(new.intent(&action), None);
        }
        let mut action = UiAction::new(
            old.template.id("debug-target").unwrap(),
            UiActionKind::SelectionChanged,
        );
        action.value = UiActionValue::Selection {
            index: 0,
            key: Some(eui::UiSelectionKey::Text("0".into())),
        };
        assert_eq!(old.intent(&action), Some(DebuggerIntent::Select(0)));
        assert_eq!(new.intent(&action), None);
        action.source = old.template.id("debug-breakpoint-list").unwrap();
        assert_eq!(old.intent(&action), None);
        action.value = UiActionValue::Item {
            index: 0,
            id: WidgetId::new_v4(),
            key: Some("0".into()),
        };
        assert_eq!(
            old.intent(&action),
            Some(DebuggerIntent::SelectBreakpoint(0))
        );
        assert_eq!(new.intent(&action), None);
        action.value = UiActionValue::Selection {
            index: 0,
            key: None,
        };
        assert_eq!(old.intent(&action), None);
    }
}

#[cfg(test)]
mod inspection_tests {
    use super::*;
    use eui::{BoundedSemanticsWidget, Label, Select, Widget};

    #[test]
    fn inspection_controls_route_and_reject_every_retired_source() {
        let (_, mut old) = DebuggerView::new(&Theme::default());
        let (_, mut new) = DebuggerView::new(&Theme::default());
        for (name, expected) in [
            ("debug-watch-add", DebuggerIntent::AddWatch),
            ("debug-watch-remove", DebuggerIntent::RemoveWatch),
            ("debug-trace-toggle", DebuggerIntent::ToggleTrace),
            ("debug-trace-clear", DebuggerIntent::ClearTrace),
            ("debug-inspect-live", DebuggerIntent::InspectLive),
            (
                "debug-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Frame),
            ),
            (
                "debug-trace-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Trace),
            ),
            (
                "debug-fault-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Fault),
            ),
            (
                "debug-wait-reveal-source",
                DebuggerIntent::RevealSource(DebugSourceTarget::Wait),
            ),
        ] {
            let action = UiAction::new(old.template.id(name).unwrap(), UiActionKind::Activated);
            assert_eq!(old.intent(&action), Some(expected));
            assert_eq!(new.intent(&action), None);
        }
        for (name, expected) in [
            ("debug-frame", DebuggerIntent::SelectFrame(2)),
            ("debug-watch-pin", DebuggerIntent::SelectWatchPin(2)),
            ("debug-watch-list", DebuggerIntent::SelectWatch(2)),
            ("debug-trace-list", DebuggerIntent::SelectTrace(2)),
            ("debug-history-list", DebuggerIntent::SelectHistory(2)),
        ] {
            let source = old.template.id(name).unwrap();
            let mut action = UiAction::new(source, UiActionKind::SelectionChanged);
            let selection = |key: Option<&str>| {
                if matches!(name, "debug-frame" | "debug-watch-list") {
                    UiActionValue::Item {
                        index: 9,
                        id: WidgetId::new_v4(),
                        key: key.map(str::to_owned),
                    }
                } else {
                    UiActionValue::Selection {
                        index: 9,
                        key: key.map(|key| eui::UiSelectionKey::Text(key.into())),
                    }
                }
            };
            action.value = selection(Some("2"));
            assert_eq!(old.intent(&action), Some(expected));
            assert_eq!(new.intent(&action), None);
            assert_eq!(
                old.intent(&UiAction::new(source, UiActionKind::Activated)),
                None
            );
            for key in [
                None,
                Some(""),
                Some("-1"),
                Some("not-an-index"),
                Some("999999999999999999999999999999"),
            ] {
                action.value = selection(key);
                assert_eq!(old.intent(&action), None);
                assert_eq!(new.intent(&action), None);
            }
        }
    }

    fn fixture() -> (DeclarativeUi, DebuggerView) {
        let mut ui = DeclarativeUi::new_with_theme(
            "<OverlayPanel id=\"host\"/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            std::collections::BTreeMap::new(),
            Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let (root, view) = DebuggerView::new(&ui.theme());
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            })
            .unwrap();
        (ui, view)
    }

    #[test]
    fn sync_before_attachment_does_not_cache_an_unpresented_model() {
        let (mut ui, mut view) = fixture();
        let (mut other, _) = fixture();
        let model = DebuggerModel {
            run: "new run".into(),
            status: "new status".into(),
            ..Default::default()
        };
        view.sync(&mut other, &model);
        view.sync(&mut ui, &model);
        assert_eq!(label(&ui, &view, "debug-run"), model.run);
        assert_eq!(label(&ui, &view, "debug-status"), model.status);
    }

    #[test]
    fn absent_layout_does_not_change_the_default_variables_tab() {
        let (_, old) = fixture();
        let (mut ui, mut view) = fixture();
        let scene = ui.runtime_mut().scene_mut();
        let defaults = view.layout(scene);
        view.restore_layout(scene, old.layout(scene));
        assert_eq!(view.layout(scene), defaults);
    }

    #[test]
    fn a_new_lease_preserves_active_tab_and_scroll_without_reusing_actions() {
        let (mut ui, mut view) = fixture();
        let model = DebuggerModel::default();
        let size = math::Vec2::new(240., 180.);
        view.sync(&mut ui, &model);
        let scene = ui.runtime_mut().scene_mut();
        scene.with_widget_mut(view.id("debug-tabs"), |w| {
            w.as_any_mut()
                .downcast_mut::<TabView>()
                .unwrap()
                .set_active_key("details");
        });
        scene.update(size, Default::default());
        scene.with_widget_mut(view.id("debug-details-scroll"), |w| {
            w.as_any_mut()
                .downcast_mut::<ScrollView>()
                .unwrap()
                .set_scroll_offset(math::Vec2::new(0., 24.));
        });
        let saved = view.layout(scene);
        assert_eq!(saved.tab.as_deref(), Some("details"));
        assert_eq!(saved.scroll[4], 24.);
        let (mut next_ui, mut next) = fixture();
        next.restore_layout(next_ui.runtime_mut().scene_mut(), view.layout(scene));
        next.sync(&mut next_ui, &model);
        next_ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        next.sync(&mut next_ui, &model);
        assert_eq!(next.layout(next_ui.runtime().scene()), saved);
        assert_eq!(next.pending_scroll, [0.; SCROLL_PANES.len()]);
        assert_ne!(view.id("debug-watch-add"), next.id("debug-watch-add"));
    }

    fn click_tab(ui: &mut DeclarativeUi, view: &DebuggerView, key: &str, size: math::Vec2) {
        let scene = ui.runtime_mut().scene_mut();
        let point = projection::read(scene, view.id("debug-tabs"), |w: &TabView| {
            let tab = w
                .pages()
                .iter()
                .find(|page| page.key() == Some(key))
                .unwrap();
            let bounds = w.tab_bounds(tab.id()).unwrap();
            let center = (bounds.min + bounds.max) * 0.5;
            let bar = w.tab_bar_bounds();
            assert!((bar.min.x..=bar.max.x).contains(&center.x));
            center
        })
        .unwrap();
        for down in [true, false] {
            scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: point,
                        pressed: down,
                        released: !down,
                    }),
                    pointer_pressed: down,
                    ..Default::default()
                },
            );
        }
        assert_eq!(view.active_tab(scene).as_deref(), Some(key));
    }

    #[test]
    fn tabs_fill_the_panel_and_live_lists_route_each_activation_once() {
        let (mut ui, mut view) = fixture();
        let mut model = DebuggerModel {
            run: "已暂停".into(),
            targets: vec!["实例 1 · 调用 1".into()],
            selected: Some(0),
            can_toggle_cursor_breakpoint: true,
            breakpoints: BreakpointListModel {
                available: true,
                has_records: true,
                selected: Some(0),
                selected_enabled: Some(false),
                records: vec!["BeginPlay".into(), "Print".into()],
                summary: "共 2 个 · 已启用 1 个".into(),
                ..Default::default()
            },
            inspection: DebugInspectionModel {
                frames: vec!["Main".into(), "Update".into()],
                selected_frame: Some(0),
                frame_values: vec![DebugValueRow {
                    group: "locals".into(),
                    name: "count".into(),
                    type_name: "Int".into(),
                    value: "5".into(),
                    ..Default::default()
                }],
                pin_choices: vec!["count".into(), "speed".into()],
                selected_pin: Some(0),
                watches: vec!["count = 5".into(), "speed = 8".into()],
                selected_watch: Some(0),
                watch_detail: "count · Int · 5".into(),
                can_inspect: true,
                can_watch: true,
                ..Default::default()
            },
            ..Default::default()
        };
        // On a narrow and a tall workbench the active page gets all remaining
        // height, not a fixed nine-row table or a stack of competing lists.
        for size in [math::Vec2::new(240., 320.), math::Vec2::new(480., 720.)] {
            for _ in 0..3 {
                view.sync(&mut ui, &model);
                ui.runtime_mut()
                    .scene_mut()
                    .update(size, Default::default());
            }
            click_tab(&mut ui, &view, "variables", size);
            let scene = ui.runtime().scene();
            let content =
                projection::read(scene, view.id("debug-tabs"), TabView::content_bounds).unwrap();
            let values =
                projection::read(scene, view.id("debug-variables"), TreeGrid::bounds).unwrap();
            assert!(content.height() > size.y * 0.7, "{content:?}");
            assert!(
                values.height() >= content.height() - 1.,
                "{content:?} {values:?}"
            );
            assert!(values.width() >= size.x - 10., "{values:?}");
            for (key, scroll) in [
                ("watch", "debug-watch-scroll"),
                ("stack", "debug-frame-scroll"),
                ("breakpoints", "debug-breakpoint-scroll"),
            ] {
                click_tab(&mut ui, &view, key, size);
                let viewport = projection::read(
                    ui.runtime().scene(),
                    view.id(scroll),
                    ScrollView::viewport_rect,
                )
                .unwrap();
                assert!(
                    viewport.height() > content.height() * 0.55,
                    "{key}: {viewport:?}"
                );
                assert!(viewport.max.y <= size.y);
            }
            click_tab(&mut ui, &view, "details", size);
            assert_eq!(
                view.intent(&UiAction::new(
                    view.id("debug-trace-reveal-source"),
                    UiActionKind::Activated
                )),
                Some(DebuggerIntent::RevealSource(DebugSourceTarget::Trace))
            );
        }
        let size = math::Vec2::new(480., 720.);
        for (key, name, expected) in [
            ("stack", "debug-frame", DebuggerIntent::SelectFrame(1)),
            (
                "breakpoints",
                "debug-breakpoint-list",
                DebuggerIntent::SelectBreakpoint(1),
            ),
            ("watch", "debug-watch-list", DebuggerIntent::SelectWatch(1)),
        ] {
            click_tab(&mut ui, &view, key, size);
            let id = view.id(name);
            let actions = ui
                .runtime_mut()
                .scene_mut()
                .with_widget_mut(id, |widget| {
                    let list = widget.as_any_mut().downcast_mut::<ListView>().unwrap();
                    list.perform_semantics_action(
                        list.items()[1].id,
                        &eui::SemanticsAction::Activate,
                    )
                    .unwrap()
                    .actions
                })
                .unwrap();
            assert_eq!(
                actions
                    .iter()
                    .filter_map(|a| view.intent(a))
                    .collect::<Vec<_>>(),
                [expected]
            );
            // 被拒绝后恢复 Host 的选择，不能把列表的临时选中当作新的来源。
            view.sync(&mut ui, &model);
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let list = widget.as_any().downcast_ref::<ListView>().unwrap();
                    assert_eq!(list.selected(), Some(list.items()[0].id));
                })
                .unwrap();
        }
        for (enabled, text) in [(false, "启用"), (true, "停用")] {
            model.breakpoints.selected_enabled = Some(enabled);
            view.sync(&mut ui, &model);
            ui.runtime()
                .scene()
                .with_widget(view.id("debug-breakpoint-toggle"), |widget| {
                    assert_eq!(
                        widget.as_any().downcast_ref::<Button>().unwrap().label(),
                        text
                    );
                })
                .unwrap();
        }
    }

    #[test]
    fn unchanged_projection_reuses_mesh_but_changes_and_rejected_intents_refresh() {
        let (mut ui, mut view) = fixture();
        let mut model = DebuggerModel {
            run: "run".into(),
            targets: vec!["first".into(), "second".into()],
            selected: Some(0),
            ..Default::default()
        };
        let size = math::Vec2::new(360., 900.);
        view.sync(&mut ui, &model);
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
        }
        for _ in 0..8 {
            view.sync(&mut ui, &model);
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default());
            assert!(!frame.mesh_changed);
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(frame.timings.base_mesh_reused);
        }
        model.status = "paused at a different node".into();
        view.sync(&mut ui, &model);
        assert_eq!(label(&ui, &view, "debug-status"), model.status);
        assert!(
            ui.runtime_mut()
                .scene_mut()
                .update(size, eui::UiInput::default())
                .mesh_changed
        );

        // EUI 在 Host 拒绝意图前已改变本地选择。
        let source = view.template.id("debug-target").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(source, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<Select>()
                    .unwrap()
                    .set_selected(Some(1));
            });
        let action = UiAction::new(source, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 1,
                key: Some(eui::UiSelectionKey::Text("1".into())),
            },
        );
        assert_eq!(view.intent(&action), Some(DebuggerIntent::Select(1)));
        view.sync(&mut ui, &model);
        assert_eq!(
            ui.runtime().scene().with_widget(source, |widget| {
                widget.as_any().downcast_ref::<Select>().unwrap().selected()
            }),
            Some(Some(0))
        );
    }

    fn label(ui: &DeclarativeUi, view: &DebuggerView, name: &str) -> String {
        ui.runtime()
            .scene()
            .with_widget(view.template.id(name).unwrap(), |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Label>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap()
    }

    #[test]
    fn empty_and_dead_selection_disable_watch_changes_and_hide_stale_details() {
        let (mut ui, view) = fixture();
        let mut inspection = DebugInspectionModel {
            frames: vec!["frame".into()],
            selected_frame: Some(5),
            pin_choices: vec!["pin".into()],
            pin_markers: vec![crate::variable_inspection::debug_type_marker(
                &blueprint::ValueType::Int,
            )],
            selected_pin: Some(5),
            watches: vec!["watch".into()],
            selected_watch: Some(5),
            trace: vec!["step".into()],
            selected_trace: Some(5),
            history: vec!["fault".into()],
            selected_history: Some(5),
            watch_detail: "stale watch".into(),
            trace_detail: "stale trace".into(),
            can_inspect: true,
            can_watch: true,
            can_record: true,
            ..Default::default()
        };
        view.sync_inspection(&mut ui, &inspection);
        for name in ["debug-frame", "debug-watch-list"] {
            assert_eq!(
                ui.runtime().scene().with_widget(view.id(name), |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<ListView>()
                        .unwrap()
                        .selected()
                }),
                Some(None)
            );
        }
        for name in ["debug-watch-pin", "debug-trace-list", "debug-history-list"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        let select = widget.as_any().downcast_ref::<Select>().unwrap();
                        let marker = if name == "debug-watch-pin" {
                            inspection.pin_markers[0]
                        } else {
                            None
                        };
                        assert_eq!(select.options()[0].marker(), marker);
                        select.selected()
                    }),
                Some(None)
            );
        }
        for name in ["debug-watch-add", "debug-watch-remove"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(false)
            );
        }
        assert!(!label(&ui, &view, "debug-watch-detail").contains("stale"));
        assert!(!label(&ui, &view, "debug-trace-detail").contains("stale"));
        inspection.selected_pin = Some(0);
        inspection.selected_watch = Some(0);
        view.sync_inspection(&mut ui, &inspection);
        for name in ["debug-watch-add", "debug-watch-remove"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(true)
            );
        }
        view.sync_inspection(&mut ui, &DebugInspectionModel::default());
        assert!(!label(&ui, &view, "debug-watch-detail").contains("stale"));
    }

    #[test]
    fn returned_frame_watch_can_be_removed_without_a_live_pin_picker() {
        let (mut ui, mut view) = fixture();
        let mut model = DebugInspectionModel {
            watches: vec!["Add.result = 不可用".into()],
            selected_watch: Some(0),
            can_inspect: true,
            ..Default::default()
        };
        view.sync_inspection(&mut ui, &model);
        let scene = ui.runtime().scene();
        for (name, visible) in [
            ("debug-watch-tools", true),
            ("debug-watch-picker-visible", false),
            ("debug-watch-add-visible", false),
            ("debug-watch-remove-visible", true),
        ] {
            assert_eq!(
                projection::read(scene, view.id(name), |w: &eui::Visibility| w.visibility()
                    == WidgetVisibility::Visible),
                Some(visible),
                "{name}"
            );
        }
        let remove = view.id("debug-watch-remove");
        assert_eq!(
            projection::read(scene, remove, Button::is_enabled),
            Some(true)
        );
        assert_eq!(
            projection::read(scene, view.id("debug-watch-add"), Button::is_enabled),
            Some(false)
        );
        assert_eq!(
            view.intent(&UiAction::new(remove, UiActionKind::Activated)),
            Some(DebuggerIntent::RemoveWatch)
        );
        model.can_inspect = false;
        view.sync_inspection(&mut ui, &model);
        assert_eq!(
            projection::read(ui.runtime().scene(), remove, Button::is_enabled),
            Some(false)
        );
    }

    #[test]
    fn inspection_values_are_read_only_host_projection_with_visible_truncation() {
        let (mut ui, mut view) = fixture();
        let inspection = DebugInspectionModel {
            frames: vec!["Main".into()],
            selected_frame: Some(0),
            frame_values: vec![DebugValueRow {
                group: "parameters".into(),
                name: "count".into(),
                type_name: "Int".into(),
                type_marker: crate::variable_inspection::debug_type_marker(
                    &blueprint::ValueType::Int,
                ),
                value: "7".into(),
                state: "ready".into(),
                depth: 0,
            }],
            instance_values: vec![DebugValueRow {
                group: "instance".into(),
                name: "message".into(),
                type_name: "Text".into(),
                type_marker: crate::variable_inspection::debug_type_marker(
                    &blueprint::ValueType::Text,
                ),
                value: "[redacted]".into(),
                state: "retained".into(),
                depth: 0,
            }],
            fault: "Host fault scene\n".repeat(100),
            can_inspect: true,
            trace_enabled: true,
            can_record: true,
            ..Default::default()
        };
        let before = inspection.clone();
        view.sync_inspection(&mut ui, &inspection);
        assert_eq!(inspection, before);
        let grid = view.id("debug-variables");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(grid, |widget| {
                let tree = widget.as_any_mut().downcast_mut::<TreeGrid>().unwrap();
                tree.layout(math::Vec2::ZERO, math::Vec2::new(328., 260.));
                let rows = tree.semantics_children();
                assert_eq!(rows.len(), 2);
                let message = &rows[0].children[0].semantics;
                assert_eq!(message.label.as_deref(), Some("message"));
                assert!(message.read_only);
                assert_eq!(
                    message.value.as_deref(),
                    Some("类型: Text\n当前值: [redacted]")
                );
                let count = &rows[1].children[0];
                assert_eq!(
                    count.semantics.value.as_deref(),
                    Some("类型: Int\n当前值: 7")
                );
                tree.perform_semantics_action(count.id, &eui::SemanticsAction::Activate)
                    .unwrap();
                let selected = tree.selected().unwrap();
                let marker = inspection.frame_values[0].type_marker.unwrap();
                assert_eq!(tree.cell_marker(selected, 1), Some(marker));
                assert_eq!(tree.cell_marker(selected, 2), None);
                tree.perform_semantics_action(rows[0].id, &eui::SemanticsAction::Collapse)
                    .unwrap();
            })
            .unwrap();
        assert!(label(&ui, &view, "debug-inspection-status").contains("截断"));
        assert!(label(&ui, &view, "debug-fault-detail").chars().count() <= 723);
        for name in [
            "debug-variables",
            "debug-watch-detail",
            "debug-trace-detail",
            "debug-fault-detail",
        ] {
            let source = view.template.id(name).unwrap();
            assert_eq!(
                view.intent(&UiAction::new(source, UiActionKind::Activated)),
                None
            );
            assert_eq!(
                view.intent(&UiAction::new(source, UiActionKind::ValueChanged)),
                None
            );
        }
        assert_eq!(
            ui.runtime().scene().with_widget(
                view.template.id("debug-trace-toggle").unwrap(),
                |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Button>()
                        .unwrap()
                        .label()
                        .to_owned()
                }
            ),
            Some("停止记录".into())
        );
        let mut refreshed = inspection.clone();
        refreshed.frame_values[0].value = "8".into();
        view.sync_inspection(&mut ui, &refreshed);
        assert!(label(&ui, &view, "debug-value-detail").contains("8  ·  ready"));
        ui.runtime()
            .scene()
            .with_widget(grid, |widget| {
                let tree = widget.as_any().downcast_ref::<TreeGrid>().unwrap();
                let rows = tree.semantics_children();
                assert_eq!(rows[0].semantics.expanded, Some(false));
                assert_eq!(rows[1].children[0].semantics.selected, Some(true));
                assert_eq!(
                    rows[1].children[0].semantics.value.as_deref(),
                    Some("类型: Int\n当前值: 8")
                );
            })
            .unwrap();
    }

    #[test]
    fn reveal_buttons_only_offer_their_own_authorized_location() {
        let (mut ui, view) = fixture();
        let mut model = DebugInspectionModel {
            can_inspect: true,
            history: vec!["故障".into()],
            selected_history: Some(0),
            trace: vec!["最后一条".into()],
            selected_trace: Some(0),
            can_reveal_trace: true,
            can_reveal_fault: true,
            ..Default::default()
        };
        let check = |ui: &DeclarativeUi, expected: [bool; 4]| {
            for (prefix, enabled) in ["debug", "debug-trace", "debug-fault", "debug-wait"]
                .into_iter()
                .zip(expected)
            {
                let scene = ui.runtime().scene();
                let visible = projection::read(
                    scene,
                    view.id(&format!("{prefix}-reveal-visible")),
                    |w: &eui::Visibility| w.visibility() == WidgetVisibility::Visible,
                );
                let active = projection::read(
                    scene,
                    view.id(&format!("{prefix}-reveal-source")),
                    |w: &Button| w.is_enabled(),
                );
                assert_eq!(
                    (visible, active),
                    (Some(enabled), Some(enabled)),
                    "{prefix}"
                );
            }
        };
        view.sync_inspection(&mut ui, &model);
        check(&ui, [false, true, true, false]);
        model.selected_history = None;
        model.selected_trace = None;
        model.can_reveal_wait = true;
        view.sync_inspection(&mut ui, &model);
        check(&ui, [false, false, false, true]);
        model.frames = vec!["Main".into()];
        model.selected_frame = Some(0);
        model.can_reveal_frame = true;
        model.can_reveal_wait = false;
        view.sync_inspection(&mut ui, &model);
        check(&ui, [true, false, false, false]);
        model.can_inspect = false;
        view.sync_inspection(&mut ui, &model);
        check(&ui, [false; 4]);
    }

    #[test]
    fn retained_history_and_trace_controls_do_not_require_a_live_paused_frame() {
        let (mut ui, view) = fixture();
        let inspection = DebugInspectionModel {
            history: vec!["Completed / retained".into()],
            selected_history: Some(0),
            trace: vec!["last checkpoint".into()],
            selected_trace: Some(0),
            trace_detail: "retained trace".into(),
            fault: "retained fault".into(),
            can_inspect: true,
            can_record: true,
            can_watch: false,
            ..Default::default()
        };
        view.sync_inspection(&mut ui, &inspection);
        for name in ["debug-history-list", "debug-trace-list"] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Select>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(true)
            );
        }
        for (name, enabled) in [
            ("debug-trace-toggle", true),
            ("debug-trace-clear", true),
            ("debug-watch-add", false),
            ("debug-watch-remove", false),
        ] {
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(view.template.id(name).unwrap(), |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Button>()
                            .unwrap()
                            .is_enabled()
                    }),
                Some(enabled)
            );
        }
        assert_eq!(label(&ui, &view, "debug-trace-detail"), "retained trace");
        assert_eq!(label(&ui, &view, "debug-fault-detail"), "retained fault");
    }
}
