//! 挂载到 Workbench 共用 UiScene 的保留式 UI 属性行。
//!
//! 字段结构由 `inspector_schema` 投影，行身份与模板挂载复用共享 `KeyedFieldRows`。
//! 此处管理本地草稿、焦点、编辑租约和提交反馈；作者动作由 Host 进入正式命令路径。
use std::collections::{BTreeMap, BTreeSet};
#[allow(unused_imports)]
use ui_editor::layout_document::EuiSlotExt;

use db::{AssetId, ProjectId};
use editor_ui_shared::{ParsedTemplate, field_rows::FieldRowKey};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use eui_components::{
    AlignmentAxis, AlignmentChoice, AlignmentStripWidget, AnchorPresetPickerWidget,
};
use ui_editor::UiNodeId;

use crate::{
    author_view::{UiAuthorViews, UiEventHandlerIntent, UiInspectorLease},
    inspector_schema::{UiInspectorEditorKind, UiInspectorFieldSpec},
};

#[path = "inspector_color.rs"]
mod color;
#[path = "inspector_formula.rs"]
mod formula;

thread_local! {
    static FORMULA: ParsedTemplate = ParsedTemplate::parse(
        "ui", "formula", 1,
        include_str!("../ui/inspector_formula_row.eui.xml"),
        &format!("{}\n{}", include_str!("../ui/inspector_row.eui.css"), include_str!("../ui/inspector_formula.eui.css")),
    ).expect("valid UI formula Inspector template");
    static ATTRIBUTE_COLOR: ParsedTemplate = ParsedTemplate::parse(
        "ui", "attribute-color", 1,
        include_str!("../ui/inspector_color_row.eui.xml"),
        &format!("{}\n{}", include_str!("../ui/inspector_row.eui.css"), include_str!("../ui/inspector_color.eui.css")),
    ).expect("valid UI color Inspector template");
    static ATTRIBUTE_TEXT: ParsedTemplate = parsed("attribute-text", include_str!("../ui/inspector_attribute_text_row.eui.xml"));
    static ATTRIBUTE_CHOICE: ParsedTemplate = parsed("attribute-choice", include_str!("../ui/inspector_attribute_choice_row.eui.xml"));
    static TEXT: ParsedTemplate = parsed("text", include_str!("../ui/inspector_text_row.eui.xml"));
    static PADDING: ParsedTemplate = parsed("padding", include_str!("../ui/inspector_padding_row.eui.xml"));
    static MARGIN_SUMMARY: ParsedTemplate = parsed("margin-summary", include_str!("../ui/inspector_margin_summary.eui.xml"));
    static BOOLEAN: ParsedTemplate = parsed("boolean", include_str!("../ui/inspector_boolean_row.eui.xml"));
    static CHOICE: ParsedTemplate = parsed("choice", include_str!("../ui/inspector_choice_row.eui.xml"));
    static ALIGNMENT: ParsedTemplate = parsed("alignment", include_str!("../ui/inspector_alignment_row.eui.xml"));
    static ANCHOR: ParsedTemplate = parsed("anchor", include_str!("../ui/inspector_anchor_row.eui.xml"));
    static LABEL: ParsedTemplate = parsed("label", include_str!("../ui/inspector_label_row.eui.xml"));
    static EVENT: ParsedTemplate = parsed("event", include_str!("../ui/inspector_event_row.eui.xml"));
    static TOGGLE: ParsedTemplate = parsed("toggle", include_str!("../ui/inspector_toggle_row.eui.xml"));
}

fn parsed(name: &'static str, xml: &'static str) -> ParsedTemplate {
    ParsedTemplate::parse(
        "ui",
        name,
        1,
        xml,
        include_str!("../ui/inspector_row.eui.css"),
    )
    .expect("valid UI Inspector row template")
}

type Target = (ProjectId, AssetId, UiNodeId);

#[path = "inspector_groups.rs"]
mod groups;
use groups::InspectorRowGroups;

const MAX_SUBMISSION_FIELDS: usize = 128;

#[derive(Clone, Debug)]
pub enum UiInspectorDispatchResult {
    Pending,
    /// 分派已结束，包括无改动或仅会话接受的情况。
    /// 此展示信号不等于已耐久发布的 Project Applied 回执。
    Completed,
    Rejected(String),
}

/// 已发送字段候选的展示记录，用原修订、值和诊断判断回执；不拥有项目请求。
struct PendingField {
    revision: u64,
    value: String,
    baseline_error: Option<String>,
    saw_busy: bool,
}

#[derive(Default)]
/// 单字段的待处理或拒绝反馈，保留候选文字以便用户明确重新确认。
struct FieldSubmission {
    pending: Option<PendingField>,
    rejected: Option<(String, String)>,
}

/// 可丢弃的属性展示缓存：比较完整作者身份、值和权限字段，
/// 不能把作者修订号单独作为完整展示键。
struct InspectorPresentation {
    snapshot: Option<(
        (ProjectId, AssetId),
        crate::author_view::UiInspectorSnapshot,
    )>,
    focused: Option<WidgetId>,
    project_revision: Option<cell_project::ProjectRevision>,
    theme: eui::Theme,
}
impl InspectorPresentation {
    fn matches(&self, other: &Self) -> bool {
        let snapshot_matches = match (&self.snapshot, &other.snapshot) {
            (None, None) => true,
            (Some((owner, a)), Some((other_owner, b))) => {
                owner == other_owner
                    && a.root == b.root
                    && a.revision == b.revision
                    && a.selected == b.selected
                    && a.selected_nodes == b.selected_nodes
                    && a.fields == b.fields
                    && a.events == b.events
                    && a.geometry == b.geometry
                    && a.editable == b.editable
                    && a.busy == b.busy
                    && a.error == b.error
            }
            _ => false,
        };
        snapshot_matches
            && self.focused == other.focused
            && self.project_revision == other.project_revision
            && self.theme.mode == other.theme.mode
            && self.theme.density == other.theme.density
            && self.theme.palette == other.theme.palette
            && self.theme.metrics == other.theme.metrics
            && self.theme.typography == other.theme.typography
    }
}

/// 管理动态属性行及尚未确认的交互；不拥有作品正文、历史或独立运行实例。
pub struct UiInspectorRows {
    container: WidgetId,
    presentation: Option<InspectorPresentation>,
    color_draft: Option<color::ColorDraft>,
    formula_draft: Option<formula::FormulaDraft>,
    rows: InspectorRowGroups,
    slot_group: WidgetId,
    padding_group: WidgetId,
    slot_visible: WidgetId,
    padding_visible: WidgetId,
    attribute_visible: WidgetId,
    event_visible: WidgetId,
    current: Vec<FieldRowKey<Target>>,
    draft_leases: BTreeMap<FieldRowKey<Target>, UiInspectorLease>,
    projected_values: BTreeMap<FieldRowKey<Target>, String>,
    submitted: BTreeMap<FieldRowKey<Target>, FieldSubmission>,
    batch_submissions: BTreeMap<WidgetId, String>,
    batch_lease: Option<UiInspectorLease>,
    cancelled_blurs: BTreeSet<WidgetId>,
    author_project_revision: Option<cell_project::ProjectRevision>,
    event_leases: BTreeMap<WidgetId, UiEventHandlerIntent>,
    batch_event_leases: BTreeMap<WidgetId, UiEventHandlerIntent>,
}

impl UiInspectorRows {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "UiInspectorRows".into(),
                message: format!("missing declared UI Inspector element: {name}"),
            })
        };
        let container = id("ui-inspector-rows")?;
        Ok(Self {
            container,
            presentation: None,
            color_draft: None,
            formula_draft: None,
            rows: InspectorRowGroups::new(
                container,
                id("ui-inspector-slot-rows")?,
                id("ui-inspector-padding-rows")?,
                id("ui-inspector-margin-summary")?,
                id("ui-inspector-attribute-rows")?,
                id("ui-inspector-event-rows")?,
            ),
            slot_group: id("ui-slot-group")?,
            padding_group: id("ui-padding-group")?,
            slot_visible: id("ui-slot-visible")?,
            padding_visible: id("ui-padding-visible")?,
            attribute_visible: id("ui-attribute-visible")?,
            event_visible: id("ui-event-visible")?,
            current: Vec::new(),
            draft_leases: BTreeMap::new(),
            projected_values: BTreeMap::new(),
            submitted: BTreeMap::new(),
            batch_submissions: BTreeMap::new(),
            batch_lease: None,
            cancelled_blurs: BTreeSet::new(),
            author_project_revision: None,
            event_leases: BTreeMap::new(),
            batch_event_leases: BTreeMap::new(),
        })
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }

    /// 接收 Host 已授权 UiAuthorSnapshot 的精确元数据；
    /// 不能从不同含义的文档修订号推导 ProjectRevision。
    pub fn set_author_project_context(&mut self, revision: Option<cell_project::ProjectRevision>) {
        self.author_project_revision = revision;
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &UiAuthorViews,
        owner: Option<(ProjectId, AssetId)>,
    ) -> Result<(), DeclarativeError> {
        let snapshot =
            owner.and_then(|owner| views.inspector_snapshot().map(|snapshot| (owner, snapshot)));
        let presentation = InspectorPresentation {
            snapshot: snapshot.clone(),
            focused: ui.runtime().scene().focused_widget(),
            project_revision: self.author_project_revision,
            theme: ui.theme(),
        };
        // 待处理回执和模态颜色候选值继续走原状态归并路径。
        // 稳定投影应避免无改动的可变 Widget 访问：
        // UiScene 的可变访问接口会保守地请求重绘。
        let reusable = self.color_can_reuse_presentation(ui.runtime().scene())
            && self.formula_draft.is_none()
            && self
                .submitted
                .values()
                .all(|submission| submission.pending.is_none())
            && self.cancelled_blurs.is_empty();
        if reusable
            && self
                .presentation
                .as_ref()
                .is_some_and(|old| old.matches(&presentation))
            && self.unfocused_text_matches(ui)
        {
            // 两次投影之间可能先切走再恢复原选择。
            // 即使最终展示快照相同，作者视图也已在切换时退役标题句柄。
            let title_key = self
                .current
                .iter()
                .find(|key| key.field == "widget.name")
                .cloned();
            let title = title_key
                .as_ref()
                .and_then(|key| self.rows.row(key))
                .and_then(|row| row.id("ui-row-text"));
            views.set_inspector_title_widget(title);
            return Ok(());
        }
        self.presentation = None;
        let desired = snapshot
            .as_ref()
            .map_or_else(Vec::new, |((project, asset), snapshot)| {
                let mut desired = snapshot
                    .fields
                    .iter()
                    .filter(|field| field.key != "slot.section" && field.key != "attribute.section")
                    .map(|field| {
                        let targets = if snapshot.selected_nodes.is_empty() {
                            vec![snapshot.selected]
                        } else {
                            snapshot.selected_nodes.clone()
                        };
                        FieldRowKey::new(
                            self.container,
                            targets.into_iter().map(|node| (*project, *asset, node)),
                            &field.key,
                            variant(field),
                        )
                    })
                    .collect::<Vec<_>>();
                desired.extend(snapshot.events.iter().map(|event| {
                    FieldRowKey::new(
                        self.container,
                        [(*project, *asset, snapshot.selected)],
                        format!("behavior.event:{}", event.host_event),
                        "event-v1",
                    )
                }));
                desired
            });
        self.projected_values = desired
            .iter()
            .filter_map(|key| {
                let spec = snapshot
                    .as_ref()?
                    .1
                    .fields
                    .iter()
                    .find(|spec| spec.key == key.field)?;
                Some((
                    key.clone(),
                    if spec.mixed {
                        String::new()
                    } else {
                        spec.value.clone()
                    },
                ))
            })
            .collect();
        let theme = ui.theme();
        self.rows
            .reconcile(ui.runtime_mut().scene_mut(), &desired, |key| {
                let mut factories = eui::WidgetFactoryRegistry::new();
                eui_components::register_declarative_factories(&mut factories)?;
                match key.variant.as_str() {
                    "formula-v1" => FORMULA.with(|row| row.instantiate(&factories, &theme)),
                    "color-v1" => ATTRIBUTE_COLOR.with(|row| row.instantiate(&factories, &theme)),
                    "choice-v1" if key.field.starts_with("attribute.") => {
                        ATTRIBUTE_CHOICE.with(|row| row.instantiate(&factories, &theme))
                    }
                    "text-v1" if key.field.starts_with("attribute.") => {
                        ATTRIBUTE_TEXT.with(|row| row.instantiate(&factories, &theme))
                    }
                    "boolean-v1" => BOOLEAN.with(|row| row.instantiate(&factories, &theme)),
                    "choice-v1" => CHOICE.with(|row| row.instantiate(&factories, &theme)),
                    "alignment-v1" => ALIGNMENT.with(|row| row.instantiate(&factories, &theme)),
                    "anchor-v1" => ANCHOR.with(|row| row.instantiate(&factories, &theme)),
                    "event-v1" => EVENT.with(|row| row.instantiate(&factories, &theme)),
                    "toggle-v1" => TOGGLE.with(|row| row.instantiate(&factories, &theme)),
                    "label-v1" => LABEL.with(|row| row.instantiate(&factories, &theme)),
                    _ if key.field == "slot.item.margin" => {
                        MARGIN_SUMMARY.with(|row| row.instantiate(&factories, &theme))
                    }
                    _ if key.field.starts_with("slot.item.margin.") => {
                        PADDING.with(|row| row.instantiate(&factories, &theme))
                    }
                    _ => TEXT.with(|row| row.instantiate(&factories, &theme)),
                }
            })?;
        self.current = desired;
        self.event_leases.retain(|id, _| {
            self.rows
                .owner_for_widget(*id)
                .is_some_and(|key| self.current.contains(key))
        });
        self.finish_cancelled_blurs(ui);
        self.draft_leases
            .retain(|key, _| self.current.contains(key));
        self.submitted.retain(|key, _| self.current.contains(key));
        views.set_inspector_title_widget(None);
        let fields = snapshot
            .as_ref()
            .map(|(_, snapshot)| snapshot.fields.as_slice())
            .unwrap_or(&[]);
        let heading = fields.iter().find(|field| field.key == "slot.section");
        for key in self
            .current
            .clone()
            .iter()
            .filter(|key| key.variant == "color-v1")
        {
            if let Some((_, snapshot)) = &snapshot
                && let Some(spec) = snapshot.fields.iter().find(|field| field.key == key.field)
            {
                self.sync_color_row(ui, key, spec, snapshot.editable);
            }
        }
        for key in self
            .current
            .clone()
            .iter()
            .filter(|key| key.variant == "formula-v1")
        {
            if let Some((_, snapshot)) = &snapshot {
                self.sync_formula_row(ui, key, snapshot.editable);
            }
        }
        for (id, visible) in [
            (self.slot_visible, heading.is_some()),
            (
                self.event_visible,
                snapshot.as_ref().is_some_and(|(_, s)| !s.events.is_empty()),
            ),
            (
                self.attribute_visible,
                fields.iter().any(|field| field.attribute.is_some()),
            ),
            (
                self.padding_visible,
                fields
                    .iter()
                    .any(|field| field.key.starts_with("slot.item.margin.")),
            ),
        ] {
            let visibility = if visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Collapsed
            };
            if ui
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.visibility())
                != Some(visibility)
            {
                ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Visibility>()
                        .unwrap()
                        .set_visibility(visibility);
                });
            }
        }
        if let Some(heading) = heading {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.slot_group, |widget| {
                    let group = widget.as_any_mut().downcast_mut::<eui::Collapse>().unwrap();
                    if group
                        .item("slot")
                        .is_some_and(|item| item.label() != heading.label)
                    {
                        group.item_mut("slot").unwrap().set_label(&heading.label);
                    }
                });
        }
        if let Some((_, snapshot)) = snapshot {
            for key in self.current.iter().filter(|key| key.variant == "event-v1") {
                let Some(event) = snapshot
                    .events
                    .iter()
                    .find(|event| key.field == format!("behavior.event:{}", event.host_event))
                else {
                    continue;
                };
                let Some(id) = self.rows.row(key).and_then(|row| row.id("ui-row-toggle")) else {
                    continue;
                };
                if let Some(row) = self.rows.row(key) {
                    let unbind = row.id("ui-row-unbind").unwrap();
                    ui.runtime_mut().scene_mut().with_widget_mut(unbind, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Button>()
                            .unwrap()
                            .set_enabled(event.has_handler && snapshot.editable);
                    });
                    let choice = row.id("ui-row-bind").unwrap();
                    ui.runtime_mut().scene_mut().with_widget_mut(choice, |w| {
                        let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                        let mut items = vec![eui::SelectOption::new("none", "绑定已有同类事件…")];
                        items.extend(event.candidates.iter().enumerate().map(
                            |(i, (label, _, _))| {
                                eui::SelectOption::new(
                                    format!("bind:{}:{i}", snapshot.revision),
                                    label,
                                )
                            },
                        ));
                        if select.options() != items {
                            select.set_option_items(items);
                            select.set_selected(Some(0));
                        }
                        select.set_enabled(
                            !event.has_handler && snapshot.editable && !event.candidates.is_empty(),
                        );
                    });
                }
                let label = match event.host_event.as_str() {
                    "ui.activate" => "点击 Click",
                    "ui.value_changed" => "值变化 ValueChanged",
                    "ui.submitted" => "提交",
                    "ui.mount" => "界面挂载",
                    "ui.unmount" => "界面移除",
                    event => event,
                };
                let row = self.rows.row(key).unwrap();
                let label_id = row.id("ui-row-event-label").unwrap();
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(label_id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .set_text(label);
                    });
                let menu_id = row.id("ui-row-more").unwrap();
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(menu_id, |widget| {
                        let menu = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
                        menu.menu_mut().set_item_enabled(
                            "unbind",
                            event.has_handler && snapshot.editable && !event.shared_source,
                        );
                        menu.menu_mut().set_item_enabled(
                            "bind-options",
                            !event.has_handler && snapshot.editable && !event.candidates.is_empty(),
                        );
                    });
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        button.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                        button.set_label("");
                        button.set_semantics_label(Some(format!(
                            "{}{label}{}",
                            if event.shared_source {
                                "查看来源："
                            } else if event.has_handler {
                                "打开事件："
                            } else {
                                "添加事件："
                            },
                            if !event.has_handler && !event.runtime_supported {
                                "（安全宿主尚未支持）"
                            } else {
                                ""
                            }
                        )));
                        button.set_icon_ref(Some(if event.has_handler || event.shared_source {
                            cell_icons::builtin::editor::EVENT_BOUND
                        } else {
                            cell_icons::builtin::editor::EVENT_UNBOUND
                        }));
                        button.set_enabled(
                            (event.shared_source
                                || event.has_handler
                                || (snapshot.editable && event.runtime_supported))
                                && self.author_project_revision.is_some(),
                        );
                    });
            }
            for (key, spec) in
                self.current
                    .iter()
                    .zip(snapshot.fields.iter().filter(|field| {
                        field.key != "slot.section" && field.key != "attribute.section"
                    }))
            {
                let row = self.rows.row(key).expect("reconciled UI Inspector field");
                let editing = snapshot.editable
                    && spec.editor != UiInspectorEditorKind::ReadOnly
                    && spec.editor != UiInspectorEditorKind::Heading;
                if let Some(id) = row.id("ui-row-label") {
                    let text = if matches!(
                        spec.editor,
                        UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading
                    ) {
                        if spec.value.is_empty() {
                            spec.label.clone()
                        } else {
                            format!("{}   {}", spec.label, spec.value)
                        }
                    } else {
                        spec.label.clone()
                    };
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Label>()
                                .unwrap()
                                .set_text(text);
                        });
                }
                if let Some(attribute) = &spec.attribute {
                    let source = row.id("ui-row-source").expect("attribute source label");
                    let reset = row.id("ui-row-reset").expect("attribute reset");
                    let label = match attribute.source {
                        crate::inspector_schema::UiInspectorValueSource::Default => "默认 / 主题",
                        crate::inspector_schema::UiInspectorValueSource::CssLiteral => "来自 CSS",
                        crate::inspector_schema::UiInspectorValueSource::CssToken => {
                            "来自 CSS · 主题 token"
                        }
                        crate::inspector_schema::UiInspectorValueSource::Literal => "此控件自定义",
                        crate::inspector_schema::UiInspectorValueSource::Token => {
                            "此控件 · 主题 token"
                        }
                        crate::inspector_schema::UiInspectorValueSource::Mixed => "来源 / 值不同",
                    };
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(source, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Label>()
                                .unwrap()
                                .set_text(label)
                        });
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(reset, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::Button>()
                                .unwrap()
                                .set_enabled(editing && attribute.resettable)
                        });
                }
                match key.variant.as_str() {
                    "boolean-v1" => {
                        let id = row.id("ui-row-boolean").expect("boolean control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let checkbox =
                                widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                            checkbox.set_checked(spec.value == "true");
                            checkbox.set_enabled(editing);
                        });
                    }
                    "choice-v1" => {
                        let id = row.id("ui-row-choice").expect("choice control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                            let options = choices(spec);
                            if select.options() != options {
                                select.set_option_items(options);
                            }
                            let placeholder = if spec.mixed { "多个值" } else { &spec.value };
                            if select.style().placeholder != placeholder {
                                select.style_mut().placeholder = placeholder.into();
                            }
                            select.set_value(if spec.mixed { None } else { Some(&spec.value) });
                            select.set_enabled(editing);
                        });
                    }
                    "alignment-v1" => {
                        let id = row.id("ui-row-alignment").expect("alignment control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let align = widget
                                .as_any_mut()
                                .downcast_mut::<AlignmentStripWidget>()
                                .unwrap();
                            align.set_axis(alignment_axis(&spec.key));
                            align.set_selected(AlignmentChoice::parse(&spec.value));
                            align.set_enabled(editing);
                        });
                    }
                    "anchor-v1" => {
                        let id = row.id("ui-row-anchor").expect("anchor control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let picker = widget
                                .as_any_mut()
                                .downcast_mut::<AnchorPresetPickerWidget>()
                                .unwrap();
                            picker.set_value(&spec.value);
                            picker.set_enabled(editing);
                        });
                    }
                    "toggle-v1" => {
                        let id = row.id("ui-row-toggle").expect("toggle control");
                        ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                            let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                            button.set_label(format!("{}   {}", spec.label, spec.value));
                            button.set_enabled(editing);
                        });
                    }
                    "label-v1" => {}
                    _ => {
                        let id = row.id("ui-row-text").expect("text control");
                        let focused = ui.runtime().scene().focused_widget() == Some(id);
                        // Escape、窗口失焦及未完成的输入法组合不会产生 Submitted 动作。
                        // 后续协调属性行时，不能把这些临时文字当作已接受的修改保留。
                        let mut refresh_from_author = false;
                        if let Some(submission) = self.submitted.get_mut(key)
                            && let Some(pending) = &mut submission.pending
                        {
                            pending.saw_busy |= snapshot.busy;
                            if snapshot.busy {
                                // 跟踪请求处理中的诊断，以区分上一次尝试的相同错误
                                // 与本次请求的实际结果。
                                pending.baseline_error = snapshot.error.clone();
                            }
                            if !snapshot.busy
                                && snapshot.error.is_some()
                                && snapshot.error != pending.baseline_error
                            {
                                submission.rejected = Some((
                                    pending.value.clone(),
                                    format!(
                                        "提交未被接受：{}；请重新确认",
                                        snapshot.error.as_deref().unwrap()
                                    ),
                                ));
                                submission.pending = None;
                            } else if snapshot.revision != pending.revision && !snapshot.busy {
                                if matches_field_value(spec, &pending.value) {
                                    refresh_from_author = true;
                                } else {
                                    submission.rejected = Some((
                                        pending.value.clone(),
                                        "作者修订已变化，但字段未匹配确认候选；请核对后重新确认"
                                            .into(),
                                    ));
                                }
                                submission.pending = None;
                            } else if !snapshot.busy && pending.saw_busy {
                                if matches_field_value(spec, &pending.value) {
                                    refresh_from_author = true;
                                } else {
                                    submission.rejected = Some((
                                        pending.value.clone(),
                                        "尚未观察到字段更新；请核对后重新确认".into(),
                                    ));
                                }
                                submission.pending = None;
                            }
                        }
                        self.submitted
                            .retain(|_, item| item.pending.is_some() || item.rejected.is_some());
                        let submission = self.submitted.get(key);
                        let retained_value = submission.and_then(|item| {
                            item.rejected
                                .as_ref()
                                .map(|(value, _)| value.as_str())
                                .or_else(|| {
                                    item.pending.as_ref().map(|pending| pending.value.as_str())
                                })
                        });
                        let rejection = submission.and_then(|item| {
                            item.rejected.as_ref().map(|(_, error)| error.as_str())
                        });
                        if !focused && submission.is_none() {
                            self.draft_leases.remove(key);
                        }
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(id, |widget| {
                                let input = widget
                                    .as_any_mut()
                                    .downcast_mut::<eui::TextInput>()
                                    .unwrap();
                                let display = if spec.mixed { "" } else { &spec.value };
                                input.set_placeholder(if spec.mixed {
                                    "多个值"
                                } else if spec.key == "slot.item.margin" {
                                    "单值或左,上,右,下"
                                } else {
                                    ""
                                });
                                if let Some(value) = retained_value {
                                    if input.text() != value {
                                        input.set_text(value);
                                    }
                                } else if ((!focused && !self.draft_leases.contains_key(key))
                                    || refresh_from_author)
                                    && input.text() != display
                                {
                                    input.set_text(display);
                                }
                                if let Some(error) = rejection {
                                    input.set_error(error);
                                } else if refresh_from_author {
                                    input.clear_error();
                                }
                                input.set_read_only(!editing);
                            });
                        if spec.key == "widget.name" {
                            views.set_inspector_title_widget(Some(id));
                        }
                    }
                }
            }
        }
        self.sync_color_draft(ui, views);
        self.sync_color_feedback(ui);
        self.sync_formula_draft(ui, views);
        if reusable
            && self.color_can_reuse_presentation(ui.runtime().scene())
            && self.formula_draft.is_none()
            && self
                .submitted
                .values()
                .all(|submission| submission.pending.is_none())
            && self.cancelled_blurs.is_empty()
        {
            self.presentation = Some(presentation);
        }
        Ok(())
    }

    // 平台退役或直接控件接入可能在没有属性动作时改变未聚焦的缓冲。
    // 保留既有的作者值恢复行为，不能让展示缓存掩盖这种变化。
    fn unfocused_text_matches(&mut self, ui: &DeclarativeUi) -> bool {
        let focused = ui.runtime().scene().focused_widget();
        for key in &self.current {
            if !matches!(key.variant.as_str(), "text-v1" | "color-v1")
                || self.draft_leases.contains_key(key)
            {
                continue;
            }
            let Some(id) = self.rows.row(key).and_then(|row| row.id("ui-row-text")) else {
                continue;
            };
            if Some(id) == focused {
                continue;
            }
            let rejected = self
                .submitted
                .get(key)
                .and_then(|submission| submission.rejected.as_ref());
            let Some(value) = rejected
                .map(|(value, _)| value)
                .or_else(|| self.projected_values.get(key))
            else {
                return false;
            };
            if ui.runtime().scene().with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .is_some_and(|input| {
                        input.text() == value
                            && rejected
                                .is_none_or(|(_, error)| input.error() == Some(error.as_str()))
                    })
            }) != Some(true)
            {
                return false;
            }
        }
        true
    }

    /// 一个批次对应一个 Host 帧；即使首次分派同步失败，
    /// Enter 和失焦也不能在同批次重复确认同一候选值。
    pub fn begin_action_batch(&mut self, views: &UiAuthorViews) {
        self.batch_submissions.clear();
        let snapshot = views.inspector_snapshot();
        self.batch_lease = snapshot.as_ref().map(lease);
        self.batch_event_leases.clear();
        if let (Some(snapshot), Some(project_revision)) = (snapshot, self.author_project_revision) {
            for key in self.current.iter().filter(|key| key.variant == "event-v1") {
                let Some((project, asset, _)) = key.targets.first().copied() else {
                    continue;
                };
                let Some(event) = snapshot
                    .events
                    .iter()
                    .find(|event| key.field == format!("behavior.event:{}", event.host_event))
                else {
                    continue;
                };
                let Some(row) = self.rows.row(key) else {
                    continue;
                };
                for control in [
                    "ui-row-toggle",
                    "ui-row-bind",
                    "ui-row-unbind",
                    "ui-row-more",
                ] {
                    if let Some(id) = row.id(control) {
                        self.batch_event_leases.insert(
                            id,
                            UiEventHandlerIntent {
                                project,
                                asset,
                                project_revision,
                                root: snapshot.root,
                                revision: snapshot.revision,
                                target: event.target,
                                host_event: event.host_event.clone(),
                                action: crate::author_view::UiEventHandlerAction::Ensure,
                            },
                        );
                    }
                }
            }
        }
    }

    /// 仅有焦点不算草稿。已发送候选值保持 Pending/Unknown，
    /// 额外的本地编辑或输入法组合才属于尚未确认的内容。
    pub fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        if self.formula_draft.is_some() {
            return self.formula_has_unconfirmed_draft()
                || scene.focused_widget().is_some_and(|id| {
                    scene
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                });
        }
        if self.color_draft.is_some() {
            // 原生弹层的通道输入有独立候选基线；不与隐藏的作者源码输入比较。
            return self.color_has_unconfirmed_draft()
                || self.color_has_unconfirmed_native_edit(scene)
                || scene.focused_widget().is_some_and(|id| {
                    scene
                        .with_widget(id, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<eui::TextInput>()
                                .is_some_and(|input| !input.preedit().is_empty())
                        })
                        .unwrap_or(false)
                });
        }
        let Some(id) = scene.focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(id) else {
            return false;
        };
        if !self.current.contains(key) {
            return false;
        }
        scene
            .with_widget(id, |widget| {
                let Some(input) = widget.as_any().downcast_ref::<eui::TextInput>() else {
                    return false;
                };
                if !input.preedit().is_empty() {
                    return true;
                }
                let baseline = self
                    .submitted
                    .get(key)
                    .and_then(|submission| submission.pending.as_ref())
                    .map(|pending| pending.value.as_str());
                if let Some(baseline) = baseline {
                    return input.text() != baseline;
                }
                self.projected_values
                    .get(key)
                    .is_some_and(|baseline| input.text() != baseline)
            })
            .unwrap_or(false)
    }

    /// Editor Input 的语义取消仅丢弃当前聚焦的本地候选值，
    /// 不取消或补偿任何已发送的命令。
    pub fn cancel_focused_draft(&mut self, ui: &mut DeclarativeUi, views: &UiAuthorViews) -> bool {
        if !self.cancel_focused_draft_for_transition(ui, views) {
            return false;
        }
        if let Some(canvas) = views.canvas_widget_id(ui.runtime().scene()) {
            ui.runtime_mut().scene_mut().request_focus(canvas);
        }
        true
    }

    /// 先恢复缓冲并抑制取消引起的失焦提交，最终表面焦点交接由 App 完成。
    /// 已提交的 Pending/Unknown 展示状态及其 Project 请求保持完整。
    pub fn cancel_focused_draft_for_transition(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &UiAuthorViews,
    ) -> bool {
        self.presentation = None;
        if self.cancel_formula_draft(ui) || self.cancel_color_draft(ui) {
            return true;
        }
        if ui
            .runtime()
            .scene()
            .overlay_manager()
            .focus_scopes()
            .next()
            .is_some()
        {
            return false;
        }
        let Some(source) = ui.runtime().scene().focused_widget() else {
            return false;
        };
        let Some(key) = self.rows.owner_for_widget(source).cloned() else {
            return false;
        };
        if !matches!(key.variant.as_str(), "text-v1" | "color-v1") || !self.current.contains(&key) {
            return false;
        }
        // 颜色触发器也属于同一字段；只有源码 TextInput 才有可取消的文字缓冲。
        if ui
            .runtime()
            .scene()
            .with_widget(source, |widget| widget.as_any().is::<eui::TextInput>())
            != Some(true)
        {
            return false;
        }
        let Some(snapshot) = views.inspector_snapshot() else {
            return false;
        };
        let Some(spec) = snapshot.fields.iter().find(|field| field.key == key.field) else {
            return false;
        };
        let pending = self.submitted.get_mut(&key).and_then(|submission| {
            submission.rejected = None;
            submission
                .pending
                .as_ref()
                .map(|pending| pending.value.clone())
        });
        self.submitted
            .retain(|_, item| item.pending.is_some() || item.rejected.is_some());
        self.draft_leases.remove(&key);
        let value = pending.unwrap_or_else(|| {
            if spec.mixed {
                String::new()
            } else {
                spec.value.clone()
            }
        });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(source, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text_silent(value);
                input.retire_edit_session(true);
                input.clear_error();
                // 正式的一次性退役只抑制本次取消引起的失焦提交。
            });
        self.cancelled_blurs.insert(source);
        true
    }

    /// 焦点切换后清理已退役来源；声明的失焦策略保持不变，
    /// 一次性抑制由 TextInput 自行消费。
    pub fn finish_cancelled_blurs(&mut self, ui: &mut DeclarativeUi) {
        self.cancelled_blurs.retain(|id| {
            ui.runtime()
                .scene()
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .is_some_and(eui::TextInput::is_focused)
                })
                .unwrap_or(false)
        });
    }

    pub fn finish_dispatch(&mut self, source: WidgetId, result: UiInspectorDispatchResult) {
        self.presentation = None;
        self.finish_color_dispatch(source, &result);
        self.finish_formula_dispatch(source, &result);
        let Some(key) = self.rows.owner_for_widget(source) else {
            return;
        };
        let Some(submission) = self.submitted.get_mut(key) else {
            return;
        };
        match result {
            UiInspectorDispatchResult::Pending => {
                if let Some(pending) = &mut submission.pending {
                    pending.saw_busy = true;
                }
            }
            UiInspectorDispatchResult::Completed => {
                submission.pending = None;
            }
            UiInspectorDispatchResult::Rejected(error) => {
                if let Some(pending) = submission.pending.take() {
                    submission.rejected =
                        Some((pending.value, format!("{error}；尚未接受，请重新确认")));
                } else if let Some((_, diagnostic)) = &mut submission.rejected {
                    // Host 的同步刷新可能已观察到不匹配；
                    // 优先使用它为此来源给出的精确分派原因。
                    *diagnostic = format!("{error}；尚未接受，请重新确认");
                }
            }
        }
    }

    pub fn handle_action(
        &mut self,
        action: &UiAction,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
    ) -> bool {
        if action.source == self.slot_group || action.source == self.padding_group {
            self.presentation = None;
            return true;
        }
        let Some(key) = self.rows.owner_for_widget(action.source).cloned() else {
            return false;
        };
        if !self.current.contains(&key) {
            return false;
        }
        self.presentation = None;
        let Some(snapshot) = views.inspector_snapshot() else {
            return true;
        };
        let mut current_nodes = if snapshot.selected_nodes.is_empty() {
            vec![snapshot.selected]
        } else {
            snapshot.selected_nodes.clone()
        };
        current_nodes.sort();
        current_nodes.dedup();
        let mut mounted_nodes = key
            .targets
            .iter()
            .map(|(_, _, node)| *node)
            .collect::<Vec<_>>();
        mounted_nodes.sort();
        mounted_nodes.dedup();
        if current_nodes != mounted_nodes {
            // 同帧选择切换可能先于属性行协调发生。
            // 旧 Widget 来源绝不能取得新选择的编辑租约。
            return true;
        }
        if key.variant == "event-v1" {
            let Some(event) = snapshot
                .events
                .iter()
                .find(|event| key.field == format!("behavior.event:{}", event.host_event))
            else {
                return true;
            };
            let Some((project, asset, _)) = key.targets.first().copied() else {
                return true;
            };
            let menu_selection = if self.rows.row(&key).and_then(|row| row.id("ui-row-more"))
                == Some(action.source)
                && action.kind == UiActionKind::Activated
            {
                match &action.value {
                    UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(key)),
                        ..
                    } => Some(key.as_str()),
                    UiActionValue::Text(key) => Some(key.as_str()),
                    _ => None,
                }
            } else {
                None
            };
            if menu_selection == Some("bind-options") {
                if let Some(id) = self
                    .rows
                    .row(&key)
                    .and_then(|row| row.id("ui-row-bind-options"))
                {
                    ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Visibility>()
                            .unwrap()
                            .set_visibility(eui::WidgetVisibility::Visible);
                    });
                }
                return true;
            }
            let captured = self
                .batch_event_leases
                .get(&action.source)
                .cloned()
                .or_else(|| {
                    self.author_project_revision
                        .map(|project_revision| UiEventHandlerIntent {
                            project,
                            asset,
                            project_revision,
                            root: snapshot.root,
                            revision: snapshot.revision,
                            target: event.target,
                            host_event: event.host_event.clone(),
                            action: crate::author_view::UiEventHandlerAction::Ensure,
                        })
                });
            let captured = captured.map(|mut intent| {
                if self.rows.row(&key).and_then(|row| row.id("ui-row-unbind"))
                    == Some(action.source)
                    || menu_selection == Some("unbind")
                {
                    intent.action = crate::author_view::UiEventHandlerAction::Unbind;
                } else if self.rows.row(&key).and_then(|row| row.id("ui-row-bind"))
                    == Some(action.source)
                    && let UiActionValue::Selection {
                        key: Some(UiSelectionKey::Text(key)),
                        ..
                    } = &action.value
                    && let Some((_, path, event_path)) = key
                        .strip_prefix("bind:")
                        .and_then(|payload| payload.split_once(':'))
                        .filter(|(revision, _)| {
                            revision.parse::<u64>().ok() == Some(snapshot.revision)
                        })
                        .and_then(|(_, index)| index.parse::<usize>().ok())
                        .and_then(|i| event.candidates.get(i))
                {
                    let reference = |kind: &str, path: &cell_semantics::SemanticPath| {
                        cell_semantics::SemanticRef::document_path(
                            cell_semantics::SemanticName::new(kind).unwrap(),
                            asset.into_raw(),
                            path.clone(),
                        )
                    };
                    intent.action = if let Some(event) = event_path {
                        crate::author_view::UiEventHandlerAction::BindEntry {
                            event: reference("blueprint.event", event),
                            entry: reference("blueprint.node", path),
                        }
                    } else {
                        crate::author_view::UiEventHandlerAction::Bind(reference(
                            "blueprint.handler",
                            path,
                        ))
                    };
                }
                intent
            });
            if action.kind == UiActionKind::SelectionChanged || menu_selection.is_some() {
                if let Some(intent) = captured.clone().filter(|i| {
                    matches!(
                        i.action,
                        crate::author_view::UiEventHandlerAction::Bind(_)
                            | crate::author_view::UiEventHandlerAction::BindEntry { .. }
                            | crate::author_view::UiEventHandlerAction::Unbind
                    )
                }) && let Err(error) = views.request_event_handler(intent)
                {
                    views.set_error(Some(error));
                }
                return true;
            }
            if !["ui-row-toggle", "ui-row-unbind"]
                .iter()
                .any(|name| self.rows.row(&key).and_then(|row| row.id(name)) == Some(action.source))
            {
                return true;
            }
            if action.kind == UiActionKind::Pressed {
                if let Some(intent) = captured {
                    self.event_leases.insert(action.source, intent);
                }
            } else if action.kind == UiActionKind::Released {
                self.event_leases.remove(&action.source);
            } else if action.kind == UiActionKind::Activated {
                let intent = self.event_leases.remove(&action.source).or(captured);
                if let Some(intent) = intent
                    && let Err(error) = views.request_event_handler(intent)
                {
                    views.set_error(Some(error));
                }
            }
            return true;
        }
        let Some(spec) = snapshot.fields.iter().find(|field| field.key == key.field) else {
            return true;
        };
        let forwarded;
        let action = match self.handle_color_action(action, &key, spec, &snapshot, views, ui) {
            color::ColorAction::Unhandled => action,
            color::ColorAction::Handled => return true,
            color::ColorAction::Confirm(candidate) => {
                forwarded = candidate;
                &forwarded
            }
        };
        let formula_forwarded;
        let action = match self.handle_formula_action(action, &key, spec, &snapshot, ui) {
            formula::FormulaAction::Unhandled => action,
            formula::FormulaAction::Handled => return true,
            formula::FormulaAction::Confirm(candidate) => {
                formula_forwarded = candidate;
                &formula_forwarded
            }
        };
        if action.kind == UiActionKind::Activated
            && spec.attribute.is_some()
            && self.rows.row(&key).and_then(|row| row.id("ui-row-reset")) == Some(action.source)
        {
            let frozen = self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot));
            if let Ok(true) = views.reset_inspector_attribute(frozen, &spec.key) {
                let text = self.rows.row(&key).and_then(|row| row.id("ui-row-text"));
                if text.is_some() && ui.runtime().scene().focused_widget() == text {
                    self.cancel_focused_draft(ui, views);
                }
                self.submitted.remove(&key);
                self.draft_leases.remove(&key);
            }
            return true;
        }
        let value = match (&action.kind, &action.value) {
            (UiActionKind::Submitted, UiActionValue::Text(value))
                if matches!(key.variant.as_str(), "text-v1" | "color-v1" | "formula-v1") =>
            {
                value.clone()
            }
            (UiActionKind::ValueChanged, UiActionValue::Text(_))
                if matches!(key.variant.as_str(), "text-v1" | "color-v1") =>
            {
                if let Some(submission) = self.submitted.get_mut(&key) {
                    submission.rejected = None;
                }
                self.draft_leases.entry(key.clone()).or_insert_with(|| {
                    self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot))
                });
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .clear_error();
                        });
                }
                return true;
            }
            (UiActionKind::ValueChanged, UiActionValue::Bool(value))
                if key.variant == "boolean-v1" =>
            {
                value.to_string()
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(value)),
                    ..
                },
            ) if key.variant == "choice-v1" => value.clone(),
            (UiActionKind::SelectionChanged, UiActionValue::Text(value))
                if matches!(key.variant.as_str(), "alignment-v1" | "anchor-v1") =>
            {
                value.clone()
            }
            (UiActionKind::Activated, _) if key.variant == "toggle-v1" => String::new(),
            _ => return false,
        };
        if action.kind == UiActionKind::Submitted {
            if self.batch_submissions.get(&action.source) == Some(&value)
                || self
                    .submitted
                    .get(&key)
                    .and_then(|item| item.pending.as_ref())
                    .is_some_and(|pending| pending.value == value)
            {
                return true;
            }
            self.batch_submissions.insert(action.source, value.clone());
            let touched = self.draft_leases.contains_key(&key);
            let unchanged = if spec.attribute.as_ref().is_some_and(|attribute| {
                !touched
                    && (spec.mixed
                        || attribute.source
                            != crate::inspector_schema::UiInspectorValueSource::Literal
                            && attribute.source
                                != crate::inspector_schema::UiInspectorValueSource::Token)
            }) {
                true
            } else if spec.attribute.as_ref().is_some_and(|attribute| {
                touched
                    && (attribute.source
                        == crate::inspector_schema::UiInspectorValueSource::CssLiteral
                        || attribute.source
                            == crate::inspector_schema::UiInspectorValueSource::CssToken
                        || attribute.source
                            == crate::inspector_schema::UiInspectorValueSource::Default)
            }) {
                false
            } else if spec.key == "widget.text"
                || spec
                    .attribute
                    .as_ref()
                    .is_some_and(|attribute| attribute.literal_text)
            {
                value == spec.value
            } else {
                value.trim() == spec.value.trim()
            };
            if unchanged
                && self
                    .submitted
                    .get(&key)
                    .is_none_or(|item| item.pending.is_none())
            {
                self.draft_leases.remove(&key);
                self.submitted.remove(&key);
                return true;
            }
            if self.submitted.len() >= MAX_SUBMISSION_FIELDS && !self.submitted.contains_key(&key) {
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .set_error("待处理字段数量超过预算；此字段尚未接受");
                        });
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
                return true;
            }
        }
        let frozen = if action.kind == UiActionKind::Submitted {
            self.draft_leases
                .remove(&key)
                .unwrap_or_else(|| self.batch_lease.clone().unwrap_or_else(|| lease(&snapshot)))
        } else {
            lease(&snapshot)
        };
        match views.submit_inspector_field(frozen.clone(), &spec.key, &value) {
            Ok(true) if action.kind == UiActionKind::Submitted => {
                let submission = self.submitted.entry(key.clone()).or_default();
                submission.rejected = None;
                submission.pending = Some(PendingField {
                    revision: frozen.revision,
                    value,
                    baseline_error: snapshot.error.clone(),
                    saw_busy: false,
                });
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .clear_error();
                        });
                }
            }
            result @ (Ok(false) | Err(_)) if action.kind == UiActionKind::Submitted => {
                let error = if snapshot.busy {
                    "项目正在处理前一笔修改；此字段尚未接受，请稍后重新确认".to_owned()
                } else if !snapshot.editable {
                    "当前界面不可编辑；此字段尚未接受".to_owned()
                } else if frozen.revision != snapshot.revision {
                    "编辑基线已变化；此字段尚未接受，请重新确认".to_owned()
                } else if let Err(error) = result {
                    format!("{error}；此字段尚未接受")
                } else if spec.key == "slot.item.margin" {
                    "请输入一个数或左、上、右、下四个逗号分隔的数；原值未变".to_owned()
                } else {
                    "字段格式或目标无效；原值未变，请重新确认".to_owned()
                };
                self.submitted.entry(key.clone()).or_default().rejected =
                    Some((value.clone(), error.clone()));
                if let Some(id) = self.rows.row(&key).and_then(|row| row.id("ui-row-text")) {
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(id, |widget| {
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui::TextInput>()
                                .unwrap()
                                .set_error(error);
                        });
                    ui.runtime_mut().scene_mut().request_focus(id);
                }
            }
            _ => {}
        }
        true
    }
}

/// 使用同一个纯 Slot 解析器比较字段投影，统一单位、浮点格式和单值边距展开。
/// 文本字段保持精确比较。
fn matches_field_value(spec: &UiInspectorFieldSpec, candidate: &str) -> bool {
    if spec.value == candidate {
        return true;
    }
    if spec.editor == UiInspectorEditorKind::Color {
        return color::equivalent_color_values(&spec.value, candidate);
    }
    if let Some(key) = spec.key.strip_prefix("slot.") {
        use ui_editor::layout_document::{StoredDockRegion, StoredSlot};
        let bases = [
            StoredSlot::from_eui(eui::layout::OverlaySlot::default()),
            StoredSlot::from_eui(eui::layout::AnchorSlot::default()),
            StoredSlot::from_eui(eui::layout::LinearSlot::default()),
            StoredSlot::grid(0, 0),
            StoredSlot::Wrap {
                item: Default::default(),
            },
            StoredSlot::dock(StoredDockRegion::Left),
        ];
        for base in bases {
            if let (Some(actual), Some(requested)) = (
                ui_editor::slot_inspector::parse_slot_field(base, key, &spec.value),
                ui_editor::slot_inspector::parse_slot_field(base, key, candidate),
            ) {
                return actual == requested;
            }
        }
        return false;
    }
    if spec.editor == UiInspectorEditorKind::Number {
        return spec
            .value
            .parse::<f64>()
            .ok()
            .zip(candidate.trim().parse::<f64>().ok())
            .is_some_and(|(actual, requested)| actual.is_finite() && actual == requested);
    }
    if spec.key == "container.cell_size" {
        if spec.value.eq_ignore_ascii_case("auto") && candidate.trim().eq_ignore_ascii_case("auto")
        {
            return true;
        }
        let parse = |value: &str| {
            value
                .split_whitespace()
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()
        };
        return parse(&spec.value)
            .zip(parse(candidate))
            .is_some_and(|(actual, requested)| actual.len() == 2 && actual == requested);
    }
    false
}

fn lease(snapshot: &crate::author_view::UiInspectorSnapshot) -> UiInspectorLease {
    UiInspectorLease {
        revision: snapshot.revision,
        selected: snapshot.selected,
        selected_nodes: snapshot.selected_nodes.clone(),
        geometry: snapshot.geometry,
    }
}

fn variant(field: &UiInspectorFieldSpec) -> &'static str {
    if field.value == "多个值" && field.editor == UiInspectorEditorKind::Boolean {
        return "choice-v1";
    }
    match field.editor {
        UiInspectorEditorKind::Formula => "formula-v1",
        UiInspectorEditorKind::Color => "color-v1",
        UiInspectorEditorKind::Boolean => "boolean-v1",
        UiInspectorEditorKind::Alignment => "alignment-v1",
        UiInspectorEditorKind::AnchorPreset => "anchor-v1",
        UiInspectorEditorKind::Choice
        | UiInspectorEditorKind::DockRegion
        | UiInspectorEditorKind::Unit => "choice-v1",
        UiInspectorEditorKind::Toggle => "toggle-v1",
        UiInspectorEditorKind::ReadOnly | UiInspectorEditorKind::Heading => "label-v1",
        _ => "text-v1",
    }
}

fn alignment_axis(key: &str) -> AlignmentAxis {
    if key.ends_with("vertical") {
        AlignmentAxis::Vertical
    } else if key.ends_with("cross_align") {
        AlignmentAxis::Cross
    } else {
        AlignmentAxis::Horizontal
    }
}

fn choices(field: &UiInspectorFieldSpec) -> Vec<eui::SelectOption> {
    if !field.choices.is_empty() {
        return field
            .choices
            .iter()
            .map(|(value, label)| eui::SelectOption::new(value, label))
            .collect();
    }
    if let Some(attribute) = &field.attribute {
        return attribute
            .choices
            .iter()
            .map(|(value, label)| eui::SelectOption::new(value, label))
            .collect();
    }
    let values: &[&str] = match field.editor {
        UiInspectorEditorKind::Boolean => &["true", "false"],
        UiInspectorEditorKind::DockRegion => &["Top", "Bottom", "Left", "Right", "Center"],
        UiInspectorEditorKind::Unit => &["px", "%", "Auto"],
        _ => &[],
    };
    values
        .iter()
        .map(|value| eui::SelectOption::new(*value, *value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{FontAtlas, Theme, UiValue, Widget};
    use math::Vec2;
    use std::{collections::BTreeMap, sync::Arc};
    use ui_editor::layout_document::{
        ChildLink, LayoutDocument, StoredAlign, StoredItemLayout, StoredSlot, UiLayoutNode,
    };

    fn fixture(
        parent_tag: &str,
    ) -> (
        UiAuthorViews,
        DeclarativeUi,
        UiInspectorRows,
        Arc<LayoutDocument>,
        UiNodeId,
        (ProjectId, AssetId),
    ) {
        let views = UiAuthorViews::new();
        let mut document = LayoutDocument::new("Inspector", UiLayoutNode::new(parent_tag));
        let button = UiLayoutNode::new("Button");
        let node = button.id;
        document.nodes.insert(node, button);
        let slot = match parent_tag {
            "AnchorPanel" => StoredSlot::from_eui(eui::layout::AnchorSlot::default()),
            _ => StoredSlot::Overlay {
                item: StoredItemLayout::default(),
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
        };
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: node,
                slot,
            });
        let document = Arc::new(document);
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        views.register_factories(&mut factories).unwrap();
        let xml = format!(
            "<TabView selected-key=\"ui\">{}</TabView>",
            crate::INSPECTOR_TEMPLATE
        );
        let mut ui = DeclarativeUi::new_with_theme(
            &xml,
            crate::INSPECTOR_STYLES,
            &factories,
            BTreeMap::<String, UiValue>::new(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let mut rows = UiInspectorRows::new(ui.output()).unwrap();
        let owner = (
            ProjectId::from_bytes([1; 16]).unwrap(),
            AssetId::from_bytes([2; 16]).unwrap(),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        (views, ui, rows, document, node, owner)
    }

    fn control(rows: &mut UiInspectorRows, field: &str, name: &str) -> WidgetId {
        let key = rows
            .current
            .iter()
            .find(|key| key.field == field)
            .unwrap()
            .clone();
        rows.rows.row(&key).unwrap().id(name).unwrap()
    }

    fn text(ui: &DeclarativeUi, input: WidgetId) -> (String, Option<String>) {
        ui.runtime()
            .scene()
            .with_widget(input, |widget| {
                let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                (input.text().to_owned(), input.error().map(str::to_owned))
            })
            .unwrap()
    }

    fn confirm(
        rows: &mut UiInspectorRows,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
        input: WidgetId,
        value: &str,
    ) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text(value);
            });
        rows.handle_action(
            &UiAction::new(input, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(value.into())),
            views,
            ui,
        );
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text(value.into())),
            views,
            ui,
        );
    }

    #[test]
    fn continuous_confirmations_keep_busy_candidate_and_require_explicit_new_confirmation() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let name = control(&mut rows, "widget.name", "ui-row-text");
        let content = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, name, "Login Title");
        rows.finish_dispatch(name, UiInspectorDispatchResult::Pending);
        views.set_busy(true);
        confirm(&mut rows, &views, &mut ui, content, "欢迎登录");
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, name).0, "Login Title");
        let rejected = text(&ui, content);
        assert_eq!(rejected.0, "欢迎登录");
        assert!(rejected.1.unwrap().contains("尚未接受"));
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::UiAuthorAction::SetProperty { revision: 7, property, .. }] if property == "name")
        );
        let mut after_name = (*original).clone();
        after_name.nodes.get_mut(&node).unwrap().name = "Login Title".into();
        views.set_document(Some(Arc::new(after_name.clone())), 8);
        views.set_selection(Some(node));
        views.set_busy(false);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, content).0, "欢迎登录");
        assert!(text(&ui, content).1.is_some());
        assert!(
            views.drain_actions().is_empty(),
            "receipt does not retry a rejected candidate"
        );
        rows.begin_action_batch(&views);
        // 新的明确确认使用新建立的租约，
        // 不替换前次请求的基线，也不在后台重试前次请求。
        rows.handle_action(
            &UiAction::new(content, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("欢迎登录".into())),
            &views,
            &mut ui,
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperty { revision: 8, property, .. }] if property == "text")
        );
        after_name.nodes.get_mut(&node).unwrap().text = "欢迎登录".into();
        views.set_document(Some(Arc::new(after_name)), 9);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(rows.submitted.is_empty());
        assert_eq!(text(&ui, content), ("欢迎登录".into(), None));
    }

    #[test]
    fn newer_busy_candidate_on_same_field_does_not_overwrite_already_sent_confirmation() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(
            &mut rows,
            &views,
            &mut ui,
            input,
            "First accepted candidate",
        );
        rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
        views.set_busy(true);
        rows.begin_action_batch(&views);
        confirm(
            &mut rows,
            &views,
            &mut ui,
            input,
            "Second unaccepted candidate",
        );
        let key = rows
            .current
            .iter()
            .find(|key| key.field == "widget.text")
            .unwrap();
        assert_eq!(
            rows.submitted[key].pending.as_ref().unwrap().value,
            "First accepted candidate"
        );
        assert_eq!(
            rows.submitted[key].rejected.as_ref().unwrap().0,
            "Second unaccepted candidate"
        );
        assert_eq!(views.drain_actions().len(), 1);
        let mut after = (*original).clone();
        after.nodes.get_mut(&node).unwrap().text = "First accepted candidate".into();
        views.set_document(Some(Arc::new(after)), 8);
        views.set_selection(Some(node));
        views.set_busy(false);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, "Second unaccepted candidate");
        assert!(text(&ui, input).1.unwrap().contains("尚未接受"));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn queued_old_row_never_adopts_a_new_selection_before_reconciliation() {
        let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        let mut next = (*original).clone();
        let other = UiLayoutNode::new("Button");
        let other_id = other.id;
        let slot = *next.layout(node).unwrap();
        next.nodes
            .get_mut(&next.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: other_id,
                slot,
            });
        next.nodes.insert(other_id, other);
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(other_id));
        rows.begin_action_batch(&views);
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("old field".into())),
                &views,
                &mut ui
            )
        );
        assert!(views.drain_actions().is_empty());
        assert!(rows.submitted.is_empty());
    }

    #[test]
    fn conflict_receipt_does_not_replace_candidate_with_an_external_revision_value() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "My confirmed candidate");
        rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
        views.drain_actions();
        views.set_busy(true);
        views.set_error(Some("编辑 UI…".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let mut external = (*original).clone();
        external.nodes.get_mut(&node).unwrap().text = "Externally changed".into();
        views.set_document(Some(Arc::new(external)), 8);
        views.set_selection(Some(node));
        views.set_busy(false);
        views.set_error(Some("原基线冲突".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, "My confirmed candidate");
        assert!(text(&ui, input).1.unwrap().contains("原基线冲突"));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn unrelated_revision_does_not_settle_a_nonmatching_field_candidate() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "Unsettled candidate");
        rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
        views.drain_actions();
        views.set_document(Some(original), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, "Unsettled candidate");
        assert!(text(&ui, input).1.unwrap().contains("未匹配"));
        rows.finish_dispatch(
            input,
            UiInspectorDispatchResult::Rejected("精确的原请求冲突".into()),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, "Unsettled candidate");
        assert!(text(&ui, input).1.unwrap().contains("精确的原请求冲突"));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn slot_receipt_compares_normalized_candidate_instead_of_display_spelling() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "4.0");
        let actions = views.drain_actions();
        let [crate::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice() else {
            panic!("expected one confirmed margin command");
        };
        let mut next = (*original).clone();
        next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(rows.submitted.is_empty());
        assert_eq!(text(&ui, input), ("4".into(), None));
        assert!(matches_field_value(
            &UiInspectorFieldSpec {
                key: "slot.item.width".into(),
                label: "宽度".into(),
                value: "120px".into(),
                editor: UiInspectorEditorKind::Length,
                choices: vec![],
                attribute: None,
                mixed: false,
            },
            "120"
        ));
    }

    #[test]
    fn same_frame_confirmation_keeps_original_lease_after_a_synchronous_first_result() {
        let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
        let name = control(&mut rows, "widget.name", "ui-row-text");
        let content = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, name, "First");
        views.drain_actions();
        rows.finish_dispatch(name, UiInspectorDispatchResult::Completed);
        let mut next = (*original).clone();
        next.nodes.get_mut(&node).unwrap().name = "First".into();
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        // 这些动作产生于修订号为 7 的同一个 Input 帧。
        confirm(&mut rows, &views, &mut ui, content, "Second");
        assert!(views.drain_actions().is_empty());
        assert!(text(&ui, content).1.unwrap().contains("基线"));
        rows.begin_action_batch(&views);
        rows.handle_action(
            &UiAction::new(content, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Second".into())),
            &views,
            &mut ui,
        );
        assert!(matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetProperty { revision: 8, .. }]
        ));
    }

    #[test]
    fn cancelling_rejected_field_restores_author_value_and_suppresses_cancelled_blur() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        let other = control(&mut rows, "widget.name", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "Rejected candidate");
        views.drain_actions();
        rows.finish_dispatch(
            input,
            UiInspectorDispatchResult::Rejected("Conflict".into()),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        ui.runtime_mut().scene_mut().request_focus(other);
        let cancelled_frame = ui.runtime_mut().scene_mut().update(
            Vec2::new(360., 600.),
            eui::UiInput {
                cancel: true,
                ..Default::default()
            },
        );
        assert!(
            !cancelled_frame
                .actions
                .iter()
                .any(|action| action.source == input && action.kind == UiActionKind::Submitted)
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input), (original.nodes[&node].text.clone(), None));
        assert!(rows.submitted.is_empty());
        assert!(views.drain_actions().is_empty());
        assert!(rows.cancelled_blurs.is_empty());
        // 这一次取消引起的失焦被抑制后，恢复模板的正常策略。
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        ui.runtime_mut().scene_mut().request_focus(other);
        let ordinary_blur = ui
            .runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        assert!(
            ordinary_blur
                .actions
                .iter()
                .any(|action| action.source == input && action.kind == UiActionKind::Submitted)
        );
    }

    #[test]
    fn cancel_does_not_drop_a_dispatched_pending_confirmation_or_its_late_result() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "Dispatched candidate");
        rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
        views.set_busy(true);
        assert!(rows.cancel_focused_draft(&mut ui, &views));
        let key = rows
            .current
            .iter()
            .find(|key| key.field == "widget.text")
            .unwrap();
        assert!(rows.submitted[key].pending.is_some());
        assert_eq!(
            views.drain_actions().len(),
            1,
            "cancel does not remove the original request"
        );
        let mut accepted = (*original).clone();
        accepted.nodes.get_mut(&node).unwrap().text = "Dispatched candidate".into();
        views.set_document(Some(Arc::new(accepted)), 8);
        views.set_selection(Some(node));
        views.set_busy(false);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(rows.submitted.is_empty());
        assert_eq!(text(&ui, input), ("Dispatched candidate".into(), None));
        assert!(
            views.drain_actions().is_empty(),
            "cancel does not generate compensation"
        );
    }

    #[test]
    fn modal_focus_scope_keeps_inspector_cancel_from_stealing_its_focus() {
        let (views, _, _, _, _, owner) = fixture("OverlayPanel");
        let mut factories = eui::WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories).unwrap();
        views.register_factories(&mut factories).unwrap();
        let xml = format!(
            "<OverlayPanel><TabView selected-key=\"ui\">{}</TabView><Modal id=\"blocking-modal\" visible=\"false\"><TextInput id=\"modal-input\"/></Modal></OverlayPanel>",
            crate::INSPECTOR_TEMPLATE
        );
        let mut ui = DeclarativeUi::new_with_theme(
            &xml,
            crate::INSPECTOR_STYLES,
            &factories,
            BTreeMap::<String, UiValue>::new(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let mut rows = UiInspectorRows::new(ui.output()).unwrap();
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let modal = ui.output().id("blocking-modal").unwrap();
        let modal_input = ui.output().id("modal-input").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(modal, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Modal>()
                    .unwrap()
                    .set_visible(true)
            });
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(600., 600.), Default::default());
        ui.runtime_mut().scene_mut().request_focus(modal_input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(600., 600.), Default::default());
        assert!(
            ui.runtime()
                .scene()
                .overlay_manager()
                .focus_scopes()
                .next()
                .is_some()
        );
        assert!(!rows.cancel_focused_draft(&mut ui, &views));
        assert_eq!(ui.runtime().scene().focused_widget(), Some(modal_input));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn same_pending_candidate_is_confirmed_once_before_author_receipt() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "Confirmed once");
        for _ in 0..2 {
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Confirmed once".into())),
                &views,
                &mut ui,
            );
        }
        rows.begin_action_batch(&views);
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("Confirmed once".into())),
            &views,
            &mut ui,
        );
        assert_eq!(views.drain_actions().len(), 1);
    }

    #[test]
    fn dispatch_failure_keeps_text_through_unfocus_and_later_revision_refresh() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "保留的确认候选");
        views.drain_actions();
        rows.finish_dispatch(
            input,
            UiInspectorDispatchResult::Rejected("原基线冲突".into()),
        );
        views.set_document(Some(original), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, "保留的确认候选");
        assert!(text(&ui, input).1.unwrap().contains("原基线冲突"));
        assert!(views.drain_actions().is_empty());
        views.set_selection(None);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(rows.submitted.is_empty());
        assert!(
            !rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("旧候选".into())),
                &views,
                &mut ui
            )
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn whitespace_text_is_a_meaningful_edit_and_not_trimmed_as_duplicate() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.text", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "  ");
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperty { value: cell_semantics::SemanticValue::Text(value), .. }] if value == "  ")
        );
    }

    #[test]
    fn attribute_reset_routes_one_null_batch_and_reveals_css_without_changing_the_stylesheet() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let mut document = (*original).clone();
        document.nodes.get_mut(&node).unwrap().tag = "Label".into();
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("font-size".into(), "34".into());
        document.stylesheet = "Label { font-size: 21; }".into();
        views.set_document(Some(Arc::new(document.clone())), 10);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "attribute.font-size", "ui-row-text");
        let reset = control(&mut rows, "attribute.font-size", "ui-row-reset");
        rows.begin_action_batch(&views);
        assert!(rows.handle_action(
            &UiAction::new(reset, UiActionKind::Activated),
            &views,
            &mut ui
        ));
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 10 }] if edits.len() == 1 && edits[0].value == cell_semantics::SemanticValue::Null)
        );
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .remove("font-size");
        views.set_document(Some(Arc::new(document.clone())), 11);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input), ("21".into(), None));
        assert_eq!(document.stylesheet, "Label { font-size: 21; }");
        assert!(
            !ui.runtime()
                .scene()
                .with_widget(reset, |widget| widget.is_enabled())
                .unwrap()
        );
        assert_eq!(
            control(&mut rows, "attribute.font-size", "ui-row-text"),
            input
        );
    }

    #[test]
    fn attribute_text_keeps_literal_spaces_and_default_blur_does_not_materialize_an_override() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let mut document = (*original).clone();
        document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
        document
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("placeholder".into(), "多个值".into());
        views.set_document(Some(Arc::new(document)), 10);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let placeholder = control(&mut rows, "attribute.placeholder", "ui-row-text");
        assert_eq!(
            text(&ui, placeholder).0,
            "多个值",
            "an authored literal is not mixed selection"
        );
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, placeholder, "  多个值  ");
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("  多个值  ".into()))
        );
        let font = control(&mut rows, "attribute.font-size", "ui-row-text");
        rows.begin_action_batch(&views);
        rows.handle_action(
            &UiAction::new(font, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("".into())),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn declared_visibility_and_alignment_emit_one_revision_bound_intent() {
        let (views, mut ui, mut rows, original, node, _) = fixture("OverlayPanel");
        let visible = control(&mut rows, "widget.visible", "ui-row-boolean");
        assert!(
            rows.handle_action(
                &UiAction::new(visible, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Bool(false)),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Bool(false)
        }] if *target == node && property == "visible")
        );
        assert!(original.nodes[&node].visible);
        let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
        assert!(
            rows.handle_action(
                &UiAction::new(alignment, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text("End".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: None
        }] if matches!(edits.as_slice(), [(target, StoredSlot::Overlay {
            horizontal: StoredAlign::End, vertical: StoredAlign::Start, ..
        })] if *target == node))
        );
        assert!(matches!(
            original.layout(node),
            Some(StoredSlot::Overlay {
                horizontal: StoredAlign::Start,
                ..
            })
        ));
    }

    #[test]
    fn text_edit_uses_frozen_revision_and_does_not_mutate_author_document() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text("Draft".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        let original_name = original.nodes[&node].name.clone();

        // 编辑器聚焦时保留字段；期间出现的作者修订变化，
        // 会使首次输入时建立的租约失效。
        let next = (*original).clone();
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Draft".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(original.nodes[&node].name, original_name);
    }

    #[test]
    fn readonly_and_selection_change_reject_stale_field_actions() {
        let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        views.set_read_only(true);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Forbidden".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        views.set_read_only(false);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let previous = input;
        views.set_selection(None);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            !rows.handle_action(
                &UiAction::new(previous, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("Stale".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn stable_field_identity_survives_revision_and_releases_on_new_target() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let mut updated = (*original).clone();
        updated.nodes.get_mut(&node).unwrap().name = "Updated".into();
        views.set_document(Some(Arc::new(updated)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("Updated".into())
        );
        views.set_selection(Some(original.root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_ne!(control(&mut rows, "widget.name", "ui-row-text"), input);
    }

    #[test]
    fn mixed_slot_values_commit_as_one_atomic_batch_and_invalid_text_is_rejected() {
        let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
        let mut document = (*original).clone();
        let second = UiLayoutNode::new("Button");
        let second_id = second.id;
        document.nodes.insert(second_id, second);
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: second_id,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout {
                        width: ui_editor::layout_document::StoredLength::Pixels(42.),
                        ..Default::default()
                    },
                    horizontal: StoredAlign::End,
                    vertical: StoredAlign::Center,
                },
            });
        let document = Arc::new(document);
        views.set_document(Some(document.clone()), 12);
        views.set_selections(Some(first), vec![first, second_id]);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "slot.item.width", "ui-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("60px".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        let [
            crate::author_view::UiAuthorAction::SetSlots {
                edits,
                revision: 12,
                generation: None,
            },
        ] = actions.as_slice()
        else {
            panic!("{actions:?}");
        };
        assert_eq!(edits.len(), 2);
        for (id, slot) in edits {
            assert_eq!(
                Some(*slot),
                document
                    .layout(*id)
                    .and_then(|old| ui_editor::slot_inspector::parse_slot_field(
                        *old,
                        "item.width",
                        "60px"
                    ))
            );
        }
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("NaN".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
        assert_eq!(document.layout(first), original.layout(first));
    }

    #[test]
    fn grid_attribute_text_uses_existing_property_command() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("GridPanel");
        let root = views.inspector_snapshot().unwrap().root;
        views.set_selection(Some(root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "container.cell_size", "ui-row-text");
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("140 75".into())),
                &views,
                &mut ui,
            )
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::author_view::UiAuthorAction::SetProperty { node, revision: 7, property, value: cell_semantics::SemanticValue::Text(value) }] if *node == root && property == "attribute.cell-size" && value == "140 75")
        );
        assert!(
            rows.handle_action(
                &UiAction::new(input, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text("NaN 4".into())),
                &views,
                &mut ui,
            )
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn mounted_text_input_accepts_ime_text_and_commits_once() {
        let (views, mut ui, mut rows, _, node, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(views.has_active_edit(ui.runtime().scene()));
        let initial = ui
            .runtime()
            .scene()
            .with_widget(input, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .unwrap()
                    .text()
                    .to_owned()
            })
            .unwrap();
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    insert: Some("世界".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(views.drain_actions().is_empty());
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                text_edit: Some(eui::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetProperty {
            node: target, revision: 7, property, value: cell_semantics::SemanticValue::Text(value)
        }] if *target == node && property == "name" && value == &format!("{initial}世界"))
        );
    }

    #[test]
    fn unchanged_margin_submission_does_not_start_another_command() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("0".into())),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
        assert!(rows.submitted.is_empty());
    }

    #[test]
    fn pending_margin_text_waits_for_author_receipt_despite_an_existing_warning() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        views.set_error(Some("Existing preview warning".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("4")
            });
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("4".into())),
            &views,
            &mut ui,
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        views.set_busy(true);
        views.set_error(Some("编辑 UI…".into()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        assert!(
            !rows.submitted.is_empty(),
            "progress is not a completion receipt"
        );
        views.set_busy(false);
        views.set_error(None);
        let actions = views.drain_actions();
        let [crate::author_view::UiAuthorAction::SetSlots { edits, .. }] = actions.as_slice()
        else {
            panic!("expected aggregate intent")
        };
        let mut next = (*document).clone();
        next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("4".into())
        );
        assert!(rows.submitted.is_empty());
    }

    #[test]
    fn margin_header_edits_while_folded_without_toggling_and_uses_one_slot_intent() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(input, |widget| widget.bounds())
            .unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        for pressed in [true, false] {
            ui.runtime_mut().scene_mut().update(
                math::Vec2::new(360., 600.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed,
                        released: !pressed,
                    }),
                    pointer_pressed: pressed,
                    ..Default::default()
                },
            );
        }
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.padding_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("padding")
                    .unwrap()
                    .is_expanded()),
            Some(false)
        );
        rows.handle_action(
            &UiAction::new(input, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("1,2,3,4".into())),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
        rows.handle_action(
            &UiAction::new(input, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("1,2,3,4".into())),
            &views,
            &mut ui,
        );
        let actions = views.drain_actions();
        let [
            crate::author_view::UiAuthorAction::SetSlots {
                edits, revision: 7, ..
            },
        ] = actions.as_slice()
        else {
            panic!("expected one aggregate Slot intent")
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].1.item().unwrap().margin, [1., 2., 3., 4.]);
        assert_eq!(
            document.layout(node).unwrap().item().unwrap().margin,
            [0.; 4]
        );
        let mut next = (*document).clone();
        next.nodes.get_mut(&next.root).unwrap().children[0].slot = edits[0].1;
        views.set_document(Some(Arc::new(next)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "slot.item.margin", "ui-row-text"), input);
        assert_eq!(
            ui.runtime().scene().with_widget(input, |widget| widget
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()),
            Some("1, 2, 3, 4".into())
        );
    }

    #[test]
    fn folding_slot_and_padding_retains_inputs_and_does_not_edit_the_document() {
        use eui::WidgetVisibility;
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin.left", "ui-row-text");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(rows.padding_group, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("padding", true);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(rows.slot_group, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_expanded("slot", false);
            });
        views.set_document(Some(document.clone()), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            control(&mut rows, "slot.item.margin.left", "ui-row-text"),
            input
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.slot_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("slot")
                    .unwrap()
                    .is_expanded()),
            Some(false)
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.padding_group, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .unwrap()
                    .item("padding")
                    .unwrap()
                    .is_expanded()),
            Some(true)
        );
        assert!(views.drain_actions().is_empty());
        views.set_selection(Some(document.root));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(rows.slot_visible, |widget| widget.visibility()),
            Some(WidgetVisibility::Collapsed)
        );
    }

    #[test]
    fn mounted_anchor_preset_uses_geometry_lease_and_keeps_author_immutable() {
        let (views, mut ui, mut rows, document, node, _) = fixture("AnchorPanel");
        let picker = control(&mut rows, "anchor.preset", "ui-row-anchor");
        assert_eq!(
            ui.runtime().scene().with_widget(picker, |widget| widget
                .as_any()
                .downcast_ref::<AnchorPresetPickerWidget>()
                .unwrap()
                .value()
                .to_owned()),
            Some("左上".into())
        );
        let before = *document.layout(node).unwrap();
        assert!(
            rows.handle_action(
                &UiAction::new(picker, UiActionKind::SelectionChanged)
                    .with_value(UiActionValue::Text("居中".into())),
                &views,
                &mut ui,
            )
        );
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::author_view::UiAuthorAction::SetSlots {
            edits, revision: 7, generation: Some(_)
        }] if edits.len() == 1 && edits[0].0 == node)
        );
        assert_eq!(*document.layout(node).unwrap(), before);
    }

    #[test]
    fn focused_row_keeps_cursor_and_ime_preedit_during_value_reprojection() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_cursor(2);
            });
        ui.runtime_mut().scene_mut().update_with_event(
            size,
            Default::default(),
            eui::UiEventKind::Ime(eui::UiImeEvent {
                preedit: "候选".into(),
                cursor: Some((0, 6)),
            }),
        );
        let mut changed = (*document).clone();
        changed.nodes.get_mut(&node).unwrap().name = "New authority value".into();
        views.set_document(Some(Arc::new(changed)), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(control(&mut rows, "widget.name", "ui-row-text"), input);
        ui.runtime()
            .scene()
            .with_widget(input, |widget| {
                let field = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
                assert_eq!(field.cursor(), 2);
                assert_eq!(field.preedit(), "候选");
            })
            .unwrap();
    }
    #[test]
    fn event_group_is_compact_and_secondary_menu_never_creates_a_handler() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let document = (*document).clone();
        views.set_document(Some(Arc::new(document)), 7);
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
        let options = control(
            &mut rows,
            "behavior.event:ui.activate",
            "ui-row-bind-options",
        );
        assert_eq!(
            ui.runtime().scene().with_widget(button, |w| {
                let button = w.as_any().downcast_ref::<eui::Button>().unwrap();
                (
                    button.label().to_owned(),
                    button.icon_ref().cloned(),
                    button.semantics().label,
                )
            }),
            Some((
                String::new(),
                Some(cell_icons::builtin::editor::EVENT_UNBOUND),
                Some("添加事件：点击 Click".into())
            ))
        );
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(options, |w| w.visibility()),
            Some(eui::WidgetVisibility::Collapsed)
        );
        rows.begin_action_batch(&views);
        assert!(rows.handle_action(
            &UiAction::new(menu, UiActionKind::Activated),
            &views,
            &mut ui
        ));
        assert!(views.drain_actions().is_empty());
        let group = ui.output().id("ui-event-group").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(group, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("events", false)
        });
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle"),
            button
        );
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn bound_event_navigates_and_menu_unbind_uses_frozen_command_context() {
        use cell_id::IdGeneratorExt;
        use cell_project::ProjectDomainAdapter;
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let document = (*document).clone();
        let adapter = ui_editor::UiProjectAdapter::new();
        let request = cell_semantics::SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target: blueprint_editor_owner_ref(owner.1),
            operation: "behavior.event_handler_ensure".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "behavior.host_event".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("ui.activate".into()),
                ),
                (
                    "behavior.target".parse().unwrap(),
                    cell_semantics::SemanticValue::Reference(Box::new(ui_editor::widget_ref(
                        owner.1, node,
                    ))),
                ),
            ]),
            expected_revision: Some(7),
            dry_run: false,
        };
        let result = adapter
            .apply_action(
                owner.1,
                &adapter.encode_layout(&document).unwrap(),
                7,
                &request,
            )
            .unwrap();
        views.set_document(
            Some(Arc::new(adapter.decode_layout(&result.bytes).unwrap())),
            8,
        );
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        assert_eq!(
            ui.runtime().scene().with_widget(button, |w| w
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .icon_ref()
                .cloned()),
            Some(Some(cell_icons::builtin::editor::EVENT_BOUND))
        );
        let menu = control(&mut rows, "behavior.event:ui.activate", "ui-row-more");
        rows.begin_action_batch(&views);
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
        // 验证真实的非选择型 Dropdown：它发出 Activated(Text)，
        // 而非 Select 控件使用的 SelectionChanged 动作。
        let actions = ui
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(menu, |widget| {
                let dropdown = widget.as_any_mut().downcast_mut::<eui::Dropdown>().unwrap();
                dropdown.layout(Vec2::new(40., 40.), Vec2::new(360., 600.));
                dropdown.set_open(true);
                let popup = dropdown.popup_bounds().unwrap();
                let position = popup.min
                    + Vec2::new(
                        20.,
                        dropdown.menu().style().padding.y
                            + dropdown.menu().style().item_height * 1.5,
                    );
                let mut actions = Vec::new();
                for pressed in [true, false] {
                    actions.extend(
                        dropdown
                            .apply_event_state(
                                eui::EventState {
                                    pointer: Some(eui::PointerState {
                                        position,
                                        pressed,
                                        released: !pressed,
                                    }),
                                    focus: true,
                                    ..Default::default()
                                },
                                0.,
                                eui::MotionTheme::default(),
                            )
                            .actions,
                    );
                }
                actions
            })
            .unwrap();
        assert!(
            actions
                .iter()
                .any(|action| action.kind == UiActionKind::Activated
                    && action.value == UiActionValue::Text("unbind".into()))
        );
        for action in &actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)] if intent.project_revision.value() == 12 && intent.revision == 8 && intent.action == crate::author_view::UiEventHandlerAction::Unbind)
        );
    }
    fn blueprint_editor_owner_ref(asset: AssetId) -> cell_semantics::SemanticRef {
        cell_semantics::SemanticRef::document_path(
            "behavior.owner".parse().unwrap(),
            asset.into_raw(),
            cell_semantics::SemanticPath::new("behavior").unwrap(),
        )
    }

    #[test]
    fn behavior_event_row_freezes_full_project_context_for_keyboard_batch() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let behavior = (*document).clone();
        views.set_document(Some(Arc::new(behavior)), 7);
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(12)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        rows.begin_action_batch(&views);
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(13)));
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: button,
                action: eui::SemanticsAction::Activate,
            });
        let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project == owner.0 && intent.asset == owner.1 && intent.project_revision.value() == 12
                && intent.revision == 7 && intent.root == document.root && intent.target == Some(node)
                && intent.host_event == "ui.activate")
        );
        assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(14)));
        rows.begin_action_batch(&views);
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(15)));
        ui.runtime_mut().scene_mut().request_focus(button);
        ui.runtime_mut().update(Vec2::new(360., 600.));
        let frame = ui.runtime_mut().scene_mut().update_with_event(
            Vec2::new(360., 600.),
            Default::default(),
            eui::UiEventKind::Key(eui::UiKeyEvent {
                key: eui::UiKey::Enter,
                repeat_count: 1,
                modifiers: Default::default(),
            }),
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::EnsureEventHandler(intent)]
            if intent.project_revision.value()==14 && intent.revision==7)
        );
    }

    #[test]
    fn event_pressed_lease_rejects_later_author_revision_and_old_owner() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let document = (*original).clone();
        let document = Arc::new(document);
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(4)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let old = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        rows.begin_action_batch(&views);
        rows.handle_action(&UiAction::new(old, UiActionKind::Pressed), &views, &mut ui);
        views.set_document(Some(document.clone()), 8);
        views.set_selection(Some(node));
        rows.handle_action(
            &UiAction::new(old, UiActionKind::Activated),
            &views,
            &mut ui,
        );
        assert!(views.drain_actions().is_empty());
        let next_owner = (ProjectId::from_bytes([9; 16]).unwrap(), owner.1);
        rows.sync(&mut ui, &views, Some(next_owner)).unwrap();
        rows.begin_action_batch(&views);
        assert!(!rows.handle_action(
            &UiAction::new(old, UiActionKind::Activated),
            &views,
            &mut ui
        ));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn current_event_entry_is_available_and_logic_hides_entries() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(1)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            views
                .inspector_snapshot()
                .unwrap()
                .events
                .iter()
                .any(|event| event.host_event == "ui.activate" && event.runtime_supported)
        );
        let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        rows.handle_action(
            &UiAction::new(button, UiActionKind::Activated),
            &views,
            &mut ui,
        );
        assert!(matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::EnsureEventHandler(_)]
        ));
        views.set_surface(crate::UiAuthorSurface::Logic);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(views.inspector_snapshot().unwrap().events.is_empty());
        assert!(!rows.current.iter().any(|key| key.variant == "event-v1"));
    }

    #[test]
    fn run_draft_query_counts_edit_or_ime_but_not_focus_or_pending() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(360., 600.), Default::default());
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        rows.begin_action_batch(&views);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("local draft");
            });
        assert!(
            rows.has_unconfirmed_draft(ui.runtime().scene()),
            "query runs before action dispatch"
        );
        confirm(&mut rows, &views, &mut ui, input, "local draft");
        rows.finish_dispatch(input, UiInspectorDispatchResult::Pending);
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        ui.runtime_mut().scene_mut().update_with_event(
            Vec2::new(360., 600.),
            Default::default(),
            eui::UiEventKind::Ime(eui::UiImeEvent {
                preedit: "候选".into(),
                cursor: Some((0, 6)),
            }),
        );
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
        assert_eq!(text(&ui, input).0, "local draft");
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
        assert!(
            rows.submitted
                .values()
                .any(|submission| submission.pending.is_some())
        );
    }
    #[test]
    fn protected_value_event_rows_are_disabled_and_cannot_queue_handler_intents() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let mut protected = (*document).clone();

        protected.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
        protected
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("password".into(), "true".into());
        views.set_document(Some(Arc::new(protected)), 7);
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let events = views.inspector_snapshot().unwrap().events;
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|event| !event.runtime_supported && event.runtime_note.is_some())
        );
        for event in events {
            let button = control(
                &mut rows,
                &format!("behavior.event:{}", event.host_event),
                "ui-row-toggle",
            );
            let semantics = ui
                .runtime()
                .scene()
                .with_widget(button, |widget| widget.semantics())
                .unwrap();
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(button, |widget| widget.is_enabled()),
                Some(false)
            );
            assert!(semantics.label.unwrap().contains("安全宿主"));
            rows.handle_action(
                &UiAction::new(button, UiActionKind::Activated),
                &views,
                &mut ui,
            );
        }
        assert!(views.drain_actions().is_empty());
    }
    #[test]
    fn activating_event_entry_preserves_focused_draft_until_host_surface_transition() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let document = (*document).clone();
        views.set_document(Some(Arc::new(document)), 7);
        views.set_selection(Some(node));
        rows.set_author_project_context(Some(cell_project::ProjectRevision::new(2)));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let button = control(&mut rows, "behavior.event:ui.activate", "ui-row-toggle");
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut().update(Vec2::new(360., 600.));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("unconfirmed")
            });
        rows.begin_action_batch(&views);
        ui.runtime_mut()
            .perform_semantics_action(eui::SemanticsActionRequest {
                target: button,
                action: eui::SemanticsAction::Activate,
            });
        let frame = ui.runtime_mut().update(Vec2::new(360., 600.));
        assert!(
            !frame
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Submitted)
        );
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::EnsureEventHandler(_)]
        ));
        assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
    }

    fn inspector_color_event(
        rows: &mut UiInspectorRows,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
        kind: UiActionKind,
        rgba: [u8; 4],
    ) -> WidgetId {
        let picker = control(rows, "attribute.background", "ui-row-color");
        rows.handle_action(
            &UiAction::new(picker, kind).with_value(UiActionValue::Color { rgba, source: None }),
            views,
            ui,
        );
        picker
    }

    fn inspector_color_change(
        rows: &mut UiInspectorRows,
        views: &UiAuthorViews,
        ui: &mut DeclarativeUi,
        rgba: [u8; 4],
    ) -> WidgetId {
        rows.begin_action_batch(views);
        inspector_color_event(rows, views, ui, UiActionKind::EditStarted, rgba);
        let picker = inspector_color_event(rows, views, ui, UiActionKind::ValueChanged, rgba);
        inspector_color_event(rows, views, ui, UiActionKind::Completed, rgba);
        picker
    }

    #[test]
    fn inspector_color_native_confirmation_submits_once_and_preserves_source_path() {
        let (views, mut ui, mut rows, document, node, _) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
        assert!(views.drain_actions().is_empty());
        assert!(!document.nodes[&node].attributes.contains_key("background"));
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        for _ in 0..2 {
            inspector_color_event(
                &mut rows,
                &views,
                &mut ui,
                UiActionKind::EditConfirmed,
                rgba,
            );
        }
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        rows.handle_action(
            &UiAction::new(source, UiActionKind::Submitted)
                .with_value(UiActionValue::Text("#11182780".into())),
            &views,
            &mut ui,
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1 && edits[0].node == node && edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
        );
        rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
        rows.sync_color_draft(&mut ui, &views);
        assert!(!rows.color_has_unconfirmed_draft());
    }

    #[test]
    fn inspector_color_cancel_close_and_surface_transition_discard_only_local_candidate() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        for kind in [UiActionKind::EditCancelled, UiActionKind::Closed] {
            inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
            inspector_color_event(&mut rows, &views, &mut ui, kind, [10, 20, 30, 128]);
            assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
            assert!(views.drain_actions().is_empty());
        }
        inspector_color_change(&mut rows, &views, &mut ui, [10, 20, 30, 128]);
        assert!(rows.cancel_focused_draft_for_transition(&mut ui, &views));
        assert!(!rows.color_has_unconfirmed_draft());
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_source_entry_keeps_exact_hex_token_and_rejects_invalid_value() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
        rows.handle_action(
            &UiAction::new(toggle, UiActionKind::Activated),
            &views,
            &mut ui,
        );
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        for value in ["bad hex", "#11182780"] {
            rows.begin_action_batch(&views);
            rows.handle_action(
                &UiAction::new(source, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(value.into())),
                &views,
                &mut ui,
            );
            rows.handle_action(
                &UiAction::new(source, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text(value.into())),
                &views,
                &mut ui,
            );
            let actions = views.drain_actions();
            if value == "bad hex" {
                assert!(actions.is_empty());
            } else {
                assert!(
                    matches!(actions.as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
                );
            }
        }
    }

    #[test]
    fn inspector_color_open_close_and_format_selection_preserve_css_source() {
        let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
        Arc::make_mut(&mut document).stylesheet =
            "Button { background: token(color.accent); }".into();
        views.set_document(Some(document.clone()), 7);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        rows.begin_action_batch(&views);
        for kind in [
            UiActionKind::Opened,
            UiActionKind::SelectionChanged,
            UiActionKind::Closed,
        ] {
            inspector_color_event(&mut rows, &views, &mut ui, kind, [22, 119, 255, 255]);
        }
        assert!(views.drain_actions().is_empty());
        assert_eq!(
            document.stylesheet,
            "Button { background: token(color.accent); }"
        );
        assert!(!document.nodes[&node].attributes.contains_key("background"));
        assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
    }

    #[test]
    fn inspector_color_noop_confirmation_preserves_literal_token_and_none() {
        for source in ["#00112233", "token(color.accent)", "none"] {
            let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
            Arc::make_mut(&mut document)
                .nodes
                .get_mut(&node)
                .unwrap()
                .attributes
                .insert("background".into(), source.into());
            views.set_document(Some(document.clone()), 7);
            views.set_selection(Some(node));
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            let rgba = editor_ui_shared::color_editor::css_color(source, &ui.theme())
                .unwrap()
                .to_rgba();
            rows.begin_action_batch(&views);
            for kind in [
                UiActionKind::Opened,
                UiActionKind::EditStarted,
                UiActionKind::SelectionChanged,
                UiActionKind::EditConfirmed,
                UiActionKind::Closed,
            ] {
                inspector_color_event(&mut rows, &views, &mut ui, kind, rgba);
            }
            assert!(views.drain_actions().is_empty());
            assert_eq!(document.nodes[&node].attributes["background"], source);
        }
    }

    #[test]
    fn inspector_color_mixed_selection_clear_is_one_atomic_none_request() {
        let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
        let doc = Arc::make_mut(&mut document);
        doc.nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("background".into(), "#112233".into());
        let mut other = UiLayoutNode::new("Button");
        other
            .attributes
            .insert("background".into(), "#445566".into());
        let other_id = other.id;
        doc.nodes.insert(other_id, other);
        let mut edge = doc.nodes[&doc.root].children[0].clone();
        edge.child = other_id;
        doc.nodes.get_mut(&doc.root).unwrap().children.push(edge);
        views.set_document(Some(document), 7);
        views.set_selections(Some(node), vec![node, other_id]);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            views
                .inspector_snapshot()
                .unwrap()
                .fields
                .iter()
                .find(|field| field.key == "attribute.background")
                .unwrap()
                .mixed
        );
        rows.begin_action_batch(&views);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::Cleared,
            [0, 0, 0, 0],
        );
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            [0, 0, 0, 0],
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 2 && edits.iter().all(|edit| edit.value == cell_semantics::SemanticValue::Text("none".into())))
        );
    }

    #[test]
    fn inspector_color_busy_candidate_requires_new_explicit_gesture() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        views.set_busy(true);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(views.drain_actions().is_empty());
        assert!(rows.color_has_unconfirmed_draft());
        views.set_busy(false);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(views.drain_actions().is_empty());
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("#11182780".into()))
        );
    }

    #[test]
    fn inspector_color_stable_rejection_reuses_layout_mesh_and_keeps_candidate() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert_eq!(views.drain_actions().len(), 1);
        rows.finish_dispatch(
            picker,
            UiInspectorDispatchResult::Rejected("测试拒绝".into()),
        );
        let size = Vec2::new(700., 650.);
        for _ in 0..3 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        let retained = text(&ui, source);
        assert_eq!(retained.0, "#11182780");
        assert!(retained.1.is_some());
        for _ in 0..3 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
            assert!(frame.timings.base_mesh_reused);
            assert_eq!(text(&ui, source), retained);
            assert!(views.drain_actions().is_empty());
        }
    }

    #[test]
    fn inspector_color_closed_pending_keeps_late_rejection_visible() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert_eq!(views.drain_actions().len(), 1);
        rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
        inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Closed, rgba);
        assert!(rows.color_draft.is_none());
        rows.finish_dispatch(
            picker,
            UiInspectorDispatchResult::Rejected("晚到拒绝".into()),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(visibility, |widget| widget.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert_eq!(text(&ui, source).0, "#11182780");
        assert!(text(&ui, source).1.unwrap().contains("晚到拒绝"));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_revision_mismatch_keeps_rejected_candidate_visible() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        let picker = inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert_eq!(views.drain_actions().len(), 1);
        rows.finish_dispatch(picker, UiInspectorDispatchResult::Pending);
        views.set_document(Some(document.clone()), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        let visibility = control(&mut rows, "attribute.background", "ui-color-source-editor");
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(visibility, |widget| widget.visibility()),
            Some(eui::WidgetVisibility::Visible)
        );
        assert_eq!(text(&ui, source).0, "#11182780");
        assert!(text(&ui, source).1.unwrap().contains("字段未匹配"));
        assert!(!document.nodes[&node].attributes.contains_key("background"));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_clear_is_none_and_new_revision_retires_unconfirmed_candidate() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        let rgba = [17, 24, 39, 128];
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(&mut rows, &views, &mut ui, UiActionKind::Cleared, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("none".into()))
        );
        rows.cancel_color_draft(&mut ui);
        rows.submitted.clear();
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        views.set_document(Some(document), 8);
        views.set_selection(Some(node));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(!rows.color_has_unconfirmed_draft());
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_source_row_keeps_rgb_readable_in_narrow_inspector() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        for (name, keys) in [
            ("ui-slot-group", vec![]),
            ("ui-attribute-group", vec!["attributes"]),
        ] {
            let id = ui.output().id(name).unwrap();
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_active_keys(keys);
            });
        }
        let size = Vec2::new(300., 650.);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        let picker = control(&mut rows, "attribute.background", "ui-row-color");
        let source_toggle = control(&mut rows, "attribute.background", "ui-color-source-toggle");
        let reset = control(&mut rows, "attribute.background", "ui-row-reset");
        let picker_bounds = ui
            .runtime()
            .scene()
            .with_widget(picker, |w| w.bounds())
            .unwrap();
        let toggle_bounds = ui
            .runtime()
            .scene()
            .with_widget(source_toggle, |w| w.bounds())
            .unwrap();
        assert!(toggle_bounds.min.y >= picker_bounds.max.y);
        let reset_bounds = ui
            .runtime()
            .scene()
            .with_widget(reset, |w| w.bounds())
            .unwrap();
        assert!(reset_bounds.min.y >= picker_bounds.max.y);
        assert!(toggle_bounds.max.x <= reset_bounds.min.x);
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| {
                let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                let style = picker.style();
                let text_width = picker_bounds.width()
                    - style.trigger_padding.x * 2.
                    - style.swatch_size
                    - style.trigger_gap;
                let required =
                    eui::widgets::widget::estimate_text_size("rgb(22, 119, 255)", style.font_size)
                        .x;
                assert!(
                    text_width >= required,
                    "RGB 文本不能被源码辅助入口挤成省略号：picker={picker_bounds:?}, text_width={text_width}, required={required}, source_toggle={toggle_bounds:?}"
                );
            })
            .unwrap();
        rows.handle_action(
            &UiAction::new(source_toggle, UiActionKind::Activated),
            &views,
            &mut ui,
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        let source = control(&mut rows, "attribute.background", "ui-row-text");
        let source_bounds = ui
            .runtime()
            .scene()
            .with_widget(source, |w| w.bounds())
            .unwrap();
        let toggle_bounds = ui
            .runtime()
            .scene()
            .with_widget(source_toggle, |w| w.bounds())
            .unwrap();
        assert!(source_bounds.max.x <= toggle_bounds.min.x);
        assert!(source_bounds.height() > 0.);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_native_popup_escapes_scroll_clip_and_drag_sync_preserves_candidate() {
        let (views, mut ui, mut rows, document, node, owner) = fixture("OverlayPanel");
        ui.set_theme_with_mounted_outputs(Theme::light(), &mut rows.outputs_mut())
            .unwrap();
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let size = Vec2::new(700., 650.);
        for (name, keys) in [
            ("ui-slot-group", vec![]),
            ("ui-attribute-group", vec!["attributes"]),
        ] {
            let id = ui.output().id(name).unwrap();
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Collapse>()
                    .unwrap()
                    .set_active_keys(keys);
            });
        }
        ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                delta_seconds: 1.,
                ..Default::default()
            },
        );
        ui.runtime_mut().scene_mut().render(size);
        let picker = control(&mut rows, "attribute.background", "ui-row-color");
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(picker, |widget| widget.bounds())
            .unwrap();
        assert!(bounds.width() > 100. && bounds.height() == 24.);
        assert!(bounds.max.x <= size.x);
        let scroll = ui.output().id("ui-inspector-scroll").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(scroll, |widget| {
                let scroll = widget
                    .as_any_mut()
                    .downcast_mut::<eui::widgets::ScrollView>()
                    .unwrap();
                let y = (bounds.min.y - scroll.viewport_rect().min.y - 32.).max(0.);
                scroll.set_scroll_offset(Vec2::new(0., y));
            });
        ui.runtime_mut().scene_mut().render(size);
        let offset = ui
            .runtime()
            .scene()
            .with_widget(scroll, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
            })
            .unwrap();
        let point = (bounds.min + bounds.max) * 0.5 - offset;
        assert_eq!(ui.runtime().scene().hit_test_widget(point), Some(picker));
        rows.begin_action_batch(&views);
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        assert!(
            frame
                .actions
                .iter()
                .any(|action| action.source == picker && action.kind == UiActionKind::Opened)
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        ui.runtime_mut().scene_mut().render(size);
        let entry = ui
            .runtime()
            .scene()
            .overlay_manager()
            .entries()
            .iter()
            .find(|entry| entry.owner == picker)
            .unwrap();
        assert!(entry.focus_scope);
        assert_eq!(entry.kind, eui::OverlayKind::ColorPicker);
        assert!(
            ui.runtime()
                .scene()
                .with_widget(picker, |widget| widget.overlay_escapes_parent_clip())
                .unwrap()
        );
        assert!(entry.bounds.width() >= 280. && entry.bounds.width() < size.x);
        assert!(entry.bounds.min.x >= 0. && entry.bounds.max.x <= size.x);
        let popup = entry.bounds;
        let style = ui
            .runtime()
            .scene()
            .with_widget(picker, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .style()
                    .clone()
            })
            .unwrap();
        ui.runtime()
            .scene()
            .with_widget(picker, |widget| {
                let picker = widget.as_any().downcast_ref::<eui::ColorPicker>().unwrap();
                assert!(!picker.allow_clear(), "属性颜色弹层不显示顶部清空按钮");
                // 对照同一样式开启清空入口的高度，确认关闭后连同标题留白一起收回。
                let mut with_clear = picker.clone();
                with_clear.set_allow_clear(true);
                let expanded = with_clear.popup_bounds().unwrap();
                assert!(expanded.height() > popup.height() + style.section_gap);
            })
            .unwrap();
        let alpha = popup.min
            + Vec2::new(
                popup.width() * 0.5,
                style.popup_padding.y
                    + style.palette_height
                    + style.section_gap
                    + style.bar_height
                    + style.bar_gap
                    + style.bar_height * 0.5,
            );
        assert_eq!(ui.runtime().scene().hit_test_widget(alpha), Some(picker));
        rows.begin_action_batch(&views);
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: alpha,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let value = ui
            .runtime()
            .scene()
            .with_widget(picker, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .value()
            })
            .unwrap();
        assert!(rows.has_unconfirmed_draft(ui.runtime().scene()));
        for _ in 0..3 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            // 兼容 UiInput 的 pointer=None 明确表示设备离开并发送 Cancel；
            // 普通按住空帧保留指针位置和按下状态，不重复发送 pressed 边沿。
            let frame = ui.runtime_mut().scene_mut().update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position: alpha,
                        pressed: true,
                        released: false,
                    }),
                    ..Default::default()
                },
            );
            assert!(
                !frame
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::EditCancelled)
            );
            for action in &frame.actions {
                rows.handle_action(action, &views, &mut ui);
            }
            assert_eq!(
                ui.runtime()
                    .scene()
                    .with_widget(picker, |widget| widget
                        .as_any()
                        .downcast_ref::<eui::ColorPicker>()
                        .unwrap()
                        .value())
                    .unwrap(),
                value
            );
            assert!(views.drain_actions().is_empty());
        }
        // 真实丢失指针应恢复作者值并丢弃候选，不能伪装成一次提交。
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(frame.actions.iter().any(|action| action.source == picker && action.kind == UiActionKind::EditCancelled));
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(!rows.has_unconfirmed_draft(ui.runtime().scene()));
        assert!(views.drain_actions().is_empty());
        // 同一弹层中下一次真实手势仍能正常确认一次。
        rows.begin_action_batch(&views);
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: alpha,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        let frame = ui.runtime_mut().scene_mut().update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: alpha,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
        );
        for action in &frame.actions {
            rows.handle_action(action, &views, &mut ui);
        }
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 7 }] if edits.len() == 1)
        );
        assert_eq!(views.inspector_snapshot().unwrap().revision, 7);
        assert!(!document.nodes[&node].attributes.contains_key("background"));
    }

    #[test]
    fn inspector_color_trigger_focus_without_draft_is_safe_to_cancel() {
        let (views, mut ui, mut rows, _, _, _) = fixture("OverlayPanel");
        let picker = control(&mut rows, "attribute.background", "ui-row-color");
        ui.runtime_mut().scene_mut().request_focus(picker);
        ui.runtime_mut()
            .scene_mut()
            .update(Vec2::new(700., 650.), Default::default());
        assert!(!rows.cancel_focused_draft_for_transition(&mut ui, &views));
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn inspector_color_accepted_revision_keeps_popup_and_next_gesture_uses_new_lease() {
        let (views, mut ui, mut rows, mut document, node, owner) = fixture("OverlayPanel");
        let picker = control(&mut rows, "attribute.background", "ui-row-color");
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(picker, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::ColorPicker>()
                    .unwrap()
                    .set_open(true)
            });
        let rgba = [17, 24, 39, 128];
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert_eq!(views.drain_actions().len(), 1);
        Arc::make_mut(&mut document)
            .nodes
            .get_mut(&node)
            .unwrap()
            .attributes
            .insert("background".into(), "#11182780".into());
        views.set_document(Some(document), 8);
        views.set_selection(Some(node));
        rows.finish_dispatch(picker, UiInspectorDispatchResult::Completed);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert!(
            ui.runtime()
                .scene()
                .with_widget(picker, |widget| widget
                    .as_any()
                    .downcast_ref::<eui::ColorPicker>()
                    .unwrap()
                    .is_popup_visible())
                .unwrap()
        );
        let rgba = [30, 40, 50, 64];
        inspector_color_change(&mut rows, &views, &mut ui, rgba);
        inspector_color_event(
            &mut rows,
            &views,
            &mut ui,
            UiActionKind::EditConfirmed,
            rgba,
        );
        assert!(
            matches!(views.drain_actions().as_slice(), [crate::UiAuthorAction::SetProperties { edits, revision: 8 }] if edits[0].value == cell_semantics::SemanticValue::Text("#1E283240".into()))
        );
    }

    #[test]
    fn unchanged_inspector_projection_keeps_layout_and_mesh_clean() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let size = Vec2::new(360., 600.);
        for _ in 0..2 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        let choice = control(&mut rows, "slot.width_unit", "ui-row-choice");
        for _ in 0..3 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
            assert!(frame.timings.base_mesh_reused);
            assert_eq!(
                control(&mut rows, "slot.width_unit", "ui-row-choice"),
                choice
            );
        }
    }

    #[test]
    fn projection_cache_keeps_focus_draft_and_restores_unfocused_buffer() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "widget.name", "ui-row-text");
        let original = text(&ui, input).0;
        let size = Vec2::new(360., 600.);
        // 直接控件接入可能在没有属性动作时改变未聚焦的缓冲；
        // 下一次同步仍须恢复其作者值。
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("stale buffer");
            });
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(text(&ui, input).0, original);
        ui.runtime_mut().scene_mut().request_focus(input);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(input, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap()
                    .set_text("focused draft");
            });
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(text(&ui, input).0, "focused draft");
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn projection_cache_refreshes_mixed_choice_author_changes_and_undo() {
        let (views, mut ui, mut rows, original, first, owner) = fixture("OverlayPanel");
        let mut document = (*original).clone();
        let mut second = UiLayoutNode::new("Button");
        second.attributes.insert("type".into(), "primary".into());
        let second_id = second.id;
        document.nodes.insert(second_id, second);
        let mut link = document.nodes[&document.root].children[0].clone();
        link.child = second_id;
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(link);
        views.set_document(Some(Arc::new(document)), 8);
        views.set_selections(Some(first), vec![first, second_id]);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let mixed = control(&mut rows, "attribute.type", "ui-row-choice");
        assert!(
            ui.runtime()
                .scene()
                .with_widget(mixed, |w| {
                    let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                    select.value().is_none() && select.style().placeholder == "多个值"
                })
                .unwrap()
        );
        views.set_selections(Some(first), vec![first]);
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let single = control(&mut rows, "attribute.type", "ui-row-choice");
        let mut changed = (*original).clone();
        changed
            .nodes
            .get_mut(&first)
            .unwrap()
            .attributes
            .insert("type".into(), "primary".into());
        // 不能单独使用修订号标识投影缓存。
        views.set_document(Some(Arc::new(changed)), 8);
        views.set_selection(Some(first));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            ui.runtime()
                .scene()
                .with_widget(single, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .value()
                        .map(str::to_owned)
                })
                .flatten()
                .as_deref(),
            Some("primary")
        );
        views.set_document(Some(original), 9);
        views.set_selection(Some(first));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        assert_eq!(
            control(&mut rows, "attribute.type", "ui-row-choice"),
            single
        );
        assert_eq!(
            ui.runtime().scene().with_widget(single, |w| {
                let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                (
                    select.value().map(str::to_owned),
                    select.style().placeholder.clone(),
                )
            }),
            Some((Some("secondary".into()), "secondary".into()))
        );
    }

    #[test]
    fn cached_projection_restores_rename_handle_after_selection_round_trip() {
        let (views, mut ui, mut rows, _, node, owner) = fixture("OverlayPanel");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        let input = control(&mut rows, "widget.name", "ui-row-text");
        views.set_selection(None);
        views.set_selection(Some(node));
        assert!(!views.begin_rename(ui.runtime_mut().scene_mut()));
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(views.begin_rename(ui.runtime_mut().scene_mut()));
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(ui.runtime().scene().focused_widget(), Some(input));
    }

    #[test]
    fn unchanged_rejected_candidate_keeps_error_visible_without_dirtying_mesh() {
        let (views, mut ui, mut rows, _, _, owner) = fixture("OverlayPanel");
        let input = control(&mut rows, "slot.item.margin", "ui-row-text");
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "invalid margin");
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let rejected = text(&ui, input);
        assert_eq!(rejected.0, "invalid margin");
        assert!(rejected.1.is_some());
        let size = Vec2::new(360., 600.);
        // 被拒绝的提交会请求焦点；测量重复的同值错误展示前，
        // 先完成真实焦点交接及其投影同步。
        for _ in 0..2 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
        }
        for _ in 0..3 {
            rows.sync(&mut ui, &views, Some(owner)).unwrap();
            let frame = ui
                .runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
            assert_eq!(text(&ui, input), rejected);
        }
        assert!(views.drain_actions().is_empty());
        rows.begin_action_batch(&views);
        confirm(&mut rows, &views, &mut ui, input, "8");
        assert!(matches!(
            views.drain_actions().as_slice(),
            [crate::UiAuthorAction::SetSlots { .. }]
        ));
    }

    #[test]
    fn alignment_real_pointer_routes_one_frozen_slot_intent_and_rejection_keeps_author_value() {
        let (views, mut ui, mut rows, original, node, owner) = fixture("OverlayPanel");
        let alignment = control(&mut rows, "slot.overlay.horizontal", "ui-row-alignment");
        let size = Vec2::new(360., 600.);
        ui.runtime_mut().update(size);
        let point = ui
            .runtime()
            .scene()
            .with_widget(alignment, |widget| {
                let bounds = widget.bounds();
                // End is the third of four compact options; stay away from borders.
                Vec2::new(
                    bounds.min.x + bounds.width() * 0.625,
                    (bounds.min.y + bounds.max.y) * 0.5,
                )
            })
            .unwrap();
        rows.begin_action_batch(&views);
        ui.runtime_mut().pointer_moved(point);
        ui.runtime_mut().pointer_pressed();
        ui.runtime_mut().pointer_released();
        let frame = ui.runtime_mut().update(size);
        let selections: Vec<_> = frame
            .actions
            .iter()
            .filter(|action| {
                action.source == alignment && action.kind == UiActionKind::SelectionChanged
            })
            .collect();
        assert_eq!(selections.len(), 1, "real retained control must emit once");
        assert_eq!(selections[0].value, UiActionValue::Text("End".into()));
        assert!(rows.handle_action(selections[0], &views, &mut ui));
        let actions = views.drain_actions();
        assert!(
            matches!(actions.as_slice(), [crate::UiAuthorAction::SetSlots {
            revision: 7, edits, generation: None,
        }] if matches!(edits.as_slice(), [(target, StoredSlot::Overlay {
            horizontal: StoredAlign::End, vertical: StoredAlign::Start, ..
        })] if *target == node))
        );
        assert!(matches!(
            original.layout(node),
            Some(StoredSlot::Overlay {
                horizontal: StoredAlign::Start,
                ..
            })
        ));
        rows.finish_dispatch(
            alignment,
            UiInspectorDispatchResult::Rejected("denied".into()),
        );
        rows.sync(&mut ui, &views, Some(owner)).unwrap();
        let selected = ui
            .runtime()
            .scene()
            .with_widget(alignment, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<AlignmentStripWidget>()
                    .unwrap()
                    .selected()
            })
            .unwrap();
        assert_eq!(selected, Some(AlignmentChoice::Start));
        assert!(
            views.drain_actions().is_empty(),
            "projection cannot retry rejected command"
        );
    }
}
