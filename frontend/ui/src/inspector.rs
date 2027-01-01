//! 当前 UI 选择的属性面板。按稳定行键挂载控件，按字段变化更新展示。
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use db::{AssetId, ProjectId};
use editor_ui_shared::{
    ParsedTemplate, TemplateInstance,
    inspector::{
        CollapseMemory, InspectorChange, InspectorController, InspectorDomain, RowKey, RowSpec,
        RowState, row_window,
    },
};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, Widget, WidgetId,
};
use eui_components::{AlignmentChoice, AlignmentStripWidget, AnchorPresetPickerWidget};
use ui_editor::UiNodeId;

use crate::{
    author_view::{
        UiAuthorViews, UiBehaviorEvent, UiEventHandlerIntent, UiInspectorChange, UiInspectorCursor,
        UiInspectorFrame, UiInspectorLease,
    },
    inspector_schema::{UiInspectorEditorKind, UiInspectorFieldSpec},
};
use groups::InspectorRowGroups;
use interaction::{choices, lease, matches_field_value, variant};
use presentation::Updates;

#[path = "inspector_color.rs"]
mod color;
#[path = "inspector_formula.rs"]
mod formula;
#[path = "inspector_groups.rs"]
mod groups;
mod font_catalog;
mod interaction;
mod presentation;
mod templates;
#[cfg(test)]
#[path = "inspector_tests/mod.rs"]
mod tests;

type Document = (ProjectId, AssetId);
type Target = (ProjectId, AssetId, UiNodeId);
type Key = RowKey<Target>;
const MAX_SUBMISSION_FIELDS: usize = 128;

/// 累计记录字段读取、行更新与布局失效，供宿主和回归验证观察。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiInspectorWork {
    pub reads: usize,
    pub writes: usize,
    pub mounted: usize,
    pub removed: usize,
    pub layouts: usize,
}

#[derive(Clone, Debug)]
pub enum UiInspectorDispatchResult {
    Pending,
    /// 分派结束，例如无改动或已被会话接受。
    Completed,
    Rejected(String),
}

struct PendingField {
    revision: u64,
    value: String,
    baseline_error: Option<String>,
    saw_busy: bool,
}

#[derive(Default)]
struct FieldSubmission {
    pending: Option<PendingField>,
    rejected: Option<(String, String)>,
}

#[derive(Clone, PartialEq)]
enum InspectorValue {
    Field(UiInspectorFieldSpec),
    Event(UiBehaviorEvent),
}

struct Fields {
    views: UiAuthorViews,
    events: Rc<BTreeMap<String, UiBehaviorEvent>>,
    reads: Option<RefCell<Vec<String>>>,
}

impl InspectorDomain for Fields {
    type Key = Key;
    type Dependency = String;
    type Value = InspectorValue;

    fn read_row(&self, key: &Key) -> Option<RowState<Self::Value>> {
        if let Some(reads) = &self.reads {
            reads.borrow_mut().push(key.field.clone());
        }
        let value = if key.variant == "event-v1" {
            InspectorValue::Event(self.events.get(&key.field)?.clone())
        } else {
            InspectorValue::Field(self.views.inspector_field(&key.field)?)
        };
        Some(RowState { value })
    }
}

/// 检查器静态框架控件句柄，初始化时一次性绑定。
struct InspectorChromeIds {
    container: WidgetId,
    scroll: WidgetId,
    title: WidgetId,
    type_icon: WidgetId,
    type_icon_visible: WidgetId,
    search_input: WidgetId,
    search_count: WidgetId,
    search_visible: WidgetId,
    search_empty_visible: WidgetId,
    slot_group: WidgetId,
    padding_group: WidgetId,
    coordinate_group: WidgetId,
    typography_group: WidgetId,
    attribute_group: WidgetId,
    render_group: WidgetId,
    event_group: WidgetId,
    slot_visible: WidgetId,
    padding_visible: WidgetId,
    typography_visible: WidgetId,
    attribute_visible: WidgetId,
    render_visible: WidgetId,
    event_visible: WidgetId,
    coordinate_visible: WidgetId,
}

impl InspectorChromeIds {
    fn new(id: &impl Fn(&str) -> Result<WidgetId, DeclarativeError>) -> Result<Self, DeclarativeError> {
        Ok(Self {
            container: id("ui-inspector-basic-rows")?,
            scroll: id("ui-inspector-scroll")?,
            title: id("ui-inspector")?,
            type_icon: id("ui-inspector-type-icon")?,
            type_icon_visible: id("ui-inspector-type-icon-visible")?,
            search_input: id("ui-inspector-search")?,
            search_count: id("ui-inspector-search-count")?,
            search_visible: id("ui-inspector-search-visible")?,
            search_empty_visible: id("ui-inspector-search-empty-visible")?,
            slot_group: id("ui-slot-group")?,
            padding_group: id("ui-padding-group")?,
            coordinate_group: id("ui-inspector-coordinate-group")?,
            typography_group: id("ui-typography-group")?,
            attribute_group: id("ui-attribute-group")?,
            render_group: id("ui-render-group")?,
            event_group: id("ui-event-group")?,
            slot_visible: id("ui-slot-visible")?,
            padding_visible: id("ui-padding-visible")?,
            typography_visible: id("ui-typography-visible")?,
            attribute_visible: id("ui-attribute-visible")?,
            render_visible: id("ui-render-visible")?,
            event_visible: id("ui-event-visible")?,
            coordinate_visible: id("ui-inspector-coordinate-visible")?,
        })
    }
}

/// 单行按 `Key` 归档的投影与编辑状态，统一随行挂载生命周期清理。
#[derive(Default)]
struct RowRecord {
    value: Option<InspectorValue>,
    draft_lease: Option<UiInspectorLease>,
    projected_value: Option<String>,
    placeholder: Option<&'static str>,
    submitted: Option<FieldSubmission>,
    event_option_revision: Option<u64>,
}

/// 保留属性控件及本地草稿。已接受值和编辑准入通过 `UiAuthorViews` 获取。
pub struct UiWidgetInspector {
    chrome: InspectorChromeIds,
    rows: InspectorRowGroups,
    controller: InspectorController<Fields>,
    source: Option<UiInspectorCursor>,
    frame: Option<UiInspectorFrame>,
    owner: Option<Document>,
    schema: Vec<UiInspectorFieldSpec>,
    events: Rc<BTreeMap<String, UiBehaviorEvent>>,
    event_order: Vec<String>,
    row_state: BTreeMap<Key, RowRecord>,
    current: Vec<Key>,
    /// 真正挂载的行（虚拟化时为窗口子集，其余等于 current）。
    mounted_current: Vec<Key>,
    /// 虚拟化窗口桶（滚动偏移/视口按行高量化），变化才重挂窗口。
    window_bucket: Option<(i32, i32)>,
    repaint: BTreeSet<Key>,
    focused: Option<WidgetId>,
    theme: Option<eui::Theme>,
    editable: bool,
    event_context_available: bool,
    search_query: String,
    /// 字段级复制缓冲（字段键, 值）；粘贴走统一提交通道。
    field_clipboard: Option<(String, String)>,
    coordinates_expanded: bool,
    /// 分组折叠态按控件类型记忆；宿主可经 encode/restore 持久化。
    collapse_memory: CollapseMemory,
    collapse_type: Option<String>,
    color_draft: Option<color::ColorDraft>,
    formula_draft: Option<formula::FormulaDraft>,
    batch_submissions: BTreeMap<WidgetId, String>,
    batch_lease: Option<UiInspectorLease>,
    author_project_revision: Option<cell_project::ProjectRevision>,
    event_leases: BTreeMap<WidgetId, UiEventHandlerIntent>,
    batch_event_leases: BTreeMap<WidgetId, UiEventHandlerIntent>,
    trace: bool,
    work: UiInspectorWork,
    #[cfg(test)]
    last_work: Updates,
}

impl UiWidgetInspector {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "UiWidgetInspector".into(),
                message: format!("missing declared UI Inspector element: {name}"),
            })
        };
        Ok(Self {
            chrome: InspectorChromeIds::new(&id)?,
            rows: InspectorRowGroups::new(id)?,
            controller: InspectorController::default(),
            source: None,
            frame: None,
            owner: None,
            schema: Vec::new(),
            events: Rc::default(),
            event_order: Vec::new(),
            row_state: BTreeMap::new(),
            current: Vec::new(),
            mounted_current: Vec::new(),
            window_bucket: None,
            repaint: BTreeSet::new(),
            focused: None,
            theme: None,
            editable: false,
            event_context_available: false,
            search_query: String::new(),
            field_clipboard: None,
            coordinates_expanded: false,
            collapse_memory: CollapseMemory::default(),
            collapse_type: None,
            color_draft: None,
            formula_draft: None,
            batch_submissions: BTreeMap::new(),
            batch_lease: None,
            author_project_revision: None,
            event_leases: BTreeMap::new(),
            batch_event_leases: BTreeMap::new(),
            trace: cfg!(test)
                || (!cfg!(target_arch = "wasm32")
                    && std::env::var_os("CELL_INSPECTOR_TRACE").as_deref()
                        == Some(std::ffi::OsStr::new("1"))),
            work: UiInspectorWork::default(),
            #[cfg(test)]
            last_work: Updates::default(),
        })
    }

    fn row_submitted(&self, key: &Key) -> Option<&FieldSubmission> {
        self.row_state.get(key).and_then(|r| r.submitted.as_ref())
    }

    fn row_submitted_mut(&mut self, key: &Key) -> Option<&mut FieldSubmission> {
        self.row_state
            .get_mut(key)
            .and_then(|r| r.submitted.as_mut())
    }

    fn row_submitted_or_default(&mut self, key: &Key) -> &mut FieldSubmission {
        self.row_state
            .entry(key.clone())
            .or_default()
            .submitted
            .get_or_insert_with(FieldSubmission::default)
    }

    fn remove_row_submitted(&mut self, key: &Key) {
        if let Some(record) = self.row_state.get_mut(key) {
            record.submitted = None;
        }
    }

    fn prune_empty_submitted(&mut self) {
        for record in self.row_state.values_mut() {
            if record
                .submitted
                .as_ref()
                .is_some_and(|item| item.pending.is_none() && item.rejected.is_none())
            {
                record.submitted = None;
            }
        }
    }

    fn submitted_count(&self) -> usize {
        self.row_state
            .values()
            .filter(|r| r.submitted.is_some())
            .count()
    }

    fn has_draft_lease(&self, key: &Key) -> bool {
        self.row_state
            .get(key)
            .is_some_and(|r| r.draft_lease.is_some())
    }

    fn take_draft_lease(&mut self, key: &Key) -> Option<UiInspectorLease> {
        self.row_state
            .get_mut(key)
            .and_then(|r| r.draft_lease.take())
    }

    fn set_draft_lease(&mut self, key: &Key, lease: UiInspectorLease) {
        self.row_state.entry(key.clone()).or_default().draft_lease = Some(lease);
    }

    fn ensure_draft_lease(
        &mut self,
        key: &Key,
        make: impl FnOnce() -> UiInspectorLease,
    ) {
        self.row_state
            .entry(key.clone())
            .or_default()
            .draft_lease
            .get_or_insert_with(make);
    }

    fn projected_value(&self, key: &Key) -> Option<&str> {
        self.row_state
            .get(key)
            .and_then(|r| r.projected_value.as_deref())
    }

    fn set_projected_value(&mut self, key: &Key, value: String) {
        self.row_state
            .entry(key.clone())
            .or_default()
            .projected_value = Some(value);
    }

    fn replace_placeholder(
        &mut self,
        key: &Key,
        placeholder: &'static str,
    ) -> Option<&'static str> {
        self.row_state
            .entry(key.clone())
            .or_default()
            .placeholder
            .replace(placeholder)
    }

    fn event_option_revision(&self, key: &Key) -> Option<u64> {
        self.row_state.get(key).and_then(|r| r.event_option_revision)
    }

    fn set_event_option_revision(&mut self, key: &Key, revision: u64) {
        self.row_state
            .entry(key.clone())
            .or_default()
            .event_option_revision = Some(revision);
    }

    pub fn work(&self) -> UiInspectorWork {
        self.work
    }

    /// 折叠记忆的持久化文本（宿主存入工作区偏好，启动时 restore）。
    pub fn collapse_memory_text(&self) -> String {
        self.collapse_memory.encode()
    }

    pub fn restore_collapse_memory(&mut self, text: &str) {
        self.collapse_memory = CollapseMemory::decode(text);
        // 强制下次 sync 按记忆恢复当前类型分组。
        self.collapse_type = None;
    }

    fn collapse_groups(&self) -> [(WidgetId, &'static str, bool); 7] {
        [
            (self.chrome.slot_group, "slot", true),
            (self.chrome.padding_group, "padding", false),
            (self.chrome.coordinate_group, "coordinates", false),
            (self.chrome.typography_group, "typography", true),
            (self.chrome.attribute_group, "attributes", true),
            (self.chrome.render_group, "render", false),
            (self.chrome.event_group, "events", true),
        ]
    }

    /// 切换选中类型时恢复该类型上次的折叠态（无记忆用模板默认）。
    fn restore_collapse_for_type(&mut self, ui: &mut DeclarativeUi, type_key: &str) {
        for (group, key, default) in self.collapse_groups() {
            let desired = self
                .collapse_memory
                .expanded(type_key, key)
                .unwrap_or(default);
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(group, |widget| {
                    if let Some(collapse) = widget.as_any_mut().downcast_mut::<eui::Collapse>() {
                        collapse.set_expanded(key, desired);
                    }
                });
        }
    }

    fn record_collapse_for_type(&mut self, ui: &DeclarativeUi, type_key: &str) {
        for (group, key, _) in self.collapse_groups() {
            let state = expanded(ui, group, key);
            self.collapse_memory.record(type_key, key, state);
        }
    }

    /// 当前来源有新字段变化时，即使画布拖动未发出控件动作也需要同步。
    pub fn needs_field_sync(&self, views: &UiAuthorViews) -> bool {
        self.source
            .as_ref()
            .is_some_and(|cursor| views.inspector_has_change_since(cursor))
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows.outputs_mut()
    }

    pub fn set_author_project_context(&mut self, revision: Option<cell_project::ProjectRevision>) {
        self.author_project_revision = revision;
    }

    fn find_rows(&self, frame: Option<&UiInspectorFrame>, owner: Option<Document>) -> Vec<Key> {
        let Some((frame, (project, asset))) = frame.zip(owner) else {
            return Vec::new();
        };
        let primary = [frame.selected];
        let targets = if frame.selected_nodes.is_empty() {
            primary.as_slice()
        } else {
            &frame.selected_nodes
        };
        self.schema
            .iter()
            .filter(|field| {
                !matches!(field.key.as_str(), "slot.section" | "attribute.section")
                    && (self.coordinates_expanded
                        || !self.search_query.is_empty()
                        || !is_coordinate(&field.key))
                    && field_matches_query(field, &self.search_query)
            })
            .map(|field| {
                Key::new(
                    self.chrome.container,
                    targets.iter().map(|node| (project, asset, *node)),
                    &field.key,
                    variant(field, targets.len() == 1),
                )
            })
            .chain(
                self.event_order
                    .iter()
                    .filter(|field| {
                        self.events
                            .get(*field)
                            .is_some_and(|event| event_matches_query(event, &self.search_query))
                    })
                    .map(|field| {
                        Key::new(
                            self.chrome.container,
                            [(project, asset, frame.selected)],
                            field,
                            "event-v1",
                        )
                    }),
            )
            .collect()
    }

    /// 属性行估算高度（属性行模板固定 46px）。
    const ATTRIBUTE_ROW_HEIGHT: f32 = 46.0;
    /// 属性行数超过此阈值才启用窗口化挂载。
    const VIRTUALIZE_ATTRIBUTE_ROWS: usize = 72;

    fn scroll_metrics(&self, ui: &DeclarativeUi) -> Option<(f32, f32)> {
        ui.runtime().scene().with_widget(self.chrome.scroll, |widget| {
            widget.as_any().downcast_ref::<eui::widgets::ScrollView>().map(|scroll| {
                (scroll.scroll_offset().y, scroll.viewport_rect().size().y)
            })
        }).flatten()
    }

    /// 宿主帧管线用：滚动窗口桶变化且虚拟化生效时需要一次 sync 重挂窗口。
    pub fn needs_virtual_sync(&self, ui: &DeclarativeUi) -> bool {
        if self.window_bucket.is_none() {
            return false;
        }
        self.scroll_metrics(ui).is_some_and(|(offset, viewport)| {
            Some((
                (offset / Self::ATTRIBUTE_ROW_HEIGHT).floor() as i32,
                (viewport / Self::ATTRIBUTE_ROW_HEIGHT).floor() as i32,
            )) != self.window_bucket
        })
    }

    fn mount(
        &mut self,
        ui: &mut DeclarativeUi,
        desired: Vec<Key>,
        updates: &mut Updates,
    ) -> Result<Vec<String>, DeclarativeError> {
        let has_core = self
            .schema
            .iter()
            .any(|spec| groups::is_core_typography_attribute(&spec.key));
        let attribute_keys: Vec<Key> = desired
            .iter()
            .filter(|key| {
                key.field.starts_with("attribute.")
                    && !groups::is_typography_attribute(&key.field, has_core)
            })
            .cloned()
            .collect();
        // 窗口化：仅搜索为空、属性行足够多且视口已知时启用。焦点/草稿/
        // 已提交待回执行钉住不卸载，避免滚动丢失编辑状态。
        let mut window = None;
        let mut bucket = None;
        if self.search_query.is_empty()
            && attribute_keys.len() > Self::VIRTUALIZE_ATTRIBUTE_ROWS
            && let Some((offset, viewport)) = self.scroll_metrics(ui)
            && viewport > 0.0
        {
            bucket = Some((
                (offset / Self::ATTRIBUTE_ROW_HEIGHT).floor() as i32,
                (viewport / Self::ATTRIBUTE_ROW_HEIGHT).floor() as i32,
            ));
            let heights = vec![Self::ATTRIBUTE_ROW_HEIGHT; attribute_keys.len()];
            // 属性组在滚动内容中的大致起点：其上方分组行数估算。偏移先扣
            // 掉上方估算高度，窗口计算只针对属性组自身坐标。
            let above = desired.len().saturating_sub(attribute_keys.len()) as f32
                * Self::ATTRIBUTE_ROW_HEIGHT
                * 0.5;
            let win = row_window(&heights, (offset - above).max(0.0), viewport, 12);
            let mut mounted: BTreeSet<Key> =
                attribute_keys[win.range.clone()].iter().cloned().collect();
            if let Some(focused) = self.focused.and_then(|id| self.rows.owner_for_widget(id)) {
                mounted.insert(focused.clone());
            }
            for (key, record) in &self.row_state {
                if record.draft_lease.is_some()
                    || record.submitted.as_ref().is_some_and(|item| item.pending.is_some())
                {
                    mounted.insert(key.clone());
                }
            }
            window = Some(groups::AttributeWindow {
                mounted,
                top_spacer: win.top_spacer,
                bottom_spacer: win.bottom_spacer,
            });
        }
        if desired == self.current && bucket == self.window_bucket {
            return Ok(Vec::new());
        }
        let mounted_desired: Vec<Key> = match &window {
            Some(window) => desired
                .iter()
                .filter(|key| {
                    !attribute_keys.contains(key) || window.mounted.contains(key)
                })
                .cloned()
                .collect(),
            None => desired.clone(),
        };
        let old: BTreeSet<_> = self.mounted_current.iter().collect();
        let mounted: Vec<_> = mounted_desired
            .iter()
            .filter(|key| !old.contains(key))
            .map(|key| key.field.clone())
            .collect();
        let active: BTreeSet<_> = desired.iter().collect();
        let theme = ui.theme();
        updates.layouts += self.rows.reconcile_windowed(
            ui.runtime_mut().scene_mut(),
            &desired,
            has_core,
            &theme,
            window.as_ref(),
        )?;
        updates.mounted = mounted.len();
        updates.removed = old
            .difference(&mounted_desired.iter().collect::<BTreeSet<_>>())
            .count();
        if desired != self.current {
            self.controller.set_rows(
                &desired
                    .iter()
                    .map(|key| RowSpec {
                        key: key.clone(),
                        dependencies: vec![key.field.clone()],
                    })
                    .collect::<Vec<_>>(),
            );
            self.row_state.retain(|key, _| active.contains(key));
        }
        self.event_leases
            .retain(|id, _| self.rows.owner_for_widget(*id).is_some());
        self.current = desired;
        self.mounted_current = mounted_desired;
        self.window_bucket = bucket;
        Ok(mounted)
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        views: &UiAuthorViews,
        owner: Option<Document>,
    ) -> Result<(), DeclarativeError> {
        let frame = owner.and_then(|_| views.inspector_frame());
        let owner = owner.filter(|_| frame.is_some());
        let target_changed = owner != self.owner
            || frame
                .as_ref()
                .map(|f| (f.root, f.selected, &f.selected_nodes))
                != self
                    .frame
                    .as_ref()
                    .map(|f| (f.root, f.selected, &f.selected_nodes));
        let (cursor, change) = if frame.is_some() {
            views
                .inspector_change((!target_changed).then_some(self.source.as_ref()).flatten())
                .map_or((None, UiInspectorChange::Context), |(cursor, change)| {
                    (Some(cursor), change)
                })
        } else {
            (None, UiInspectorChange::Context)
        };
        let refresh_schema = target_changed || matches!(change, UiInspectorChange::Structure);
        let mut updates = Updates::default();
        if target_changed {
            self.cancel_color_draft(ui);
            self.cancel_formula_draft(ui);
        }
        let mut coordinates_expanded = expanded(ui, self.chrome.coordinate_group, "coordinates");
        let next_query = ui
            .runtime()
            .scene()
            .with_widget(self.chrome.search_input, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::TextInput>()
                    .map(|input| input.text().trim().to_lowercase())
            })
            .flatten()
            .unwrap_or_default();
        let search_changed = next_query != self.search_query;
        if search_changed {
            self.search_query = next_query;
        }
        if refresh_schema {
            self.schema = frame
                .as_ref()
                .map_or_else(Vec::new, |_| views.inspector_structure());
            self.event_order.clear();
            self.events = Rc::new(if frame.is_some() {
                views
                    .inspector_events()
                    .into_iter()
                    .map(|event| {
                        let key = format!("behavior.event:{}", event.host_event);
                        self.event_order.push(key.clone());
                        (key, event)
                    })
                    .collect()
            } else {
                BTreeMap::new()
            });
        }
        if refresh_schema || search_changed {
            let title = frame
                .as_ref()
                .and_then(|_| views.inspector_selection_title());
            self.present_sections(ui, title.as_ref(), &mut updates);
        }
        // 折叠记忆：搜索期间分组被自动展开，不记录也不恢复，避免污染记忆。
        if self.search_query.is_empty() {
            let type_key = frame
                .as_ref()
                .and_then(|_| views.inspector_selection_title())
                .map(|(title, _)| title);
            if type_key != self.collapse_type {
                if let Some(type_key) = &type_key {
                    self.restore_collapse_for_type(ui, type_key);
                }
                self.collapse_type = type_key;
                coordinates_expanded =
                    expanded(ui, self.chrome.coordinate_group, "coordinates");
            } else if let Some(type_key) = &type_key {
                let type_key = type_key.clone();
                self.record_collapse_for_type(ui, &type_key);
            }
        }
        let structure =
            refresh_schema || search_changed || coordinates_expanded != self.coordinates_expanded;
        self.coordinates_expanded = coordinates_expanded;
        let mut affected = match change {
            UiInspectorChange::Fields(fields) => fields,
            _ => Vec::new(),
        };
        if structure {
            affected.extend(self.mount(ui, self.find_rows(frame.as_ref(), owner), &mut updates)?);
        } else if self.needs_virtual_sync(ui) {
            // 纯滚动跨过窗口桶：只重挂窗口行，值投影由 row_state 保留，
            // 新挂载行经 affected 走常规 present。
            let desired = self.current.clone();
            affected.extend(self.mount(ui, desired, &mut updates)?);
        }

        let mut paint = std::mem::take(&mut self.repaint);
        if refresh_schema || !affected.is_empty() {
            // 坐标收起时没有挂载行，因此变更只读取仍有订阅者的字段。
            let domain = Fields {
                views: views.clone(),
                events: self.events.clone(),
                reads: self.trace.then(RefCell::default),
            };
            let projection = self.controller.refresh(
                &domain,
                if refresh_schema {
                    InspectorChange::AllVisible
                } else {
                    InspectorChange::Fields(&affected)
                },
                |key, state| {
                    self.row_state.entry(key.clone()).or_default().value = Some(state.value.clone());
                    paint.insert(key.clone());
                },
            );
            updates.read_count = projection.reads;
            updates.reads = domain.reads.map_or_else(Vec::new, RefCell::into_inner);
        }

        let editable = frame.as_ref().is_some_and(|frame| frame.can_edit);
        if editable != self.editable {
            paint.extend(self.current.iter().cloned());
        }
        self.editable = editable;
        let events_available = self.author_project_revision.is_some();
        if events_available != self.event_context_available {
            paint.extend(
                self.current
                    .iter()
                    .filter(|key| key.variant == "event-v1")
                    .cloned(),
            );
        }
        self.event_context_available = events_available;
        let theme = ui.theme();
        if self.theme.as_ref().is_none_or(|last| {
            last.mode != theme.mode
                || last.density != theme.density
                || last.palette != theme.palette
                || last.metrics != theme.metrics
                || last.typography != theme.typography
        }) {
            paint.extend(
                self.current
                    .iter()
                    .filter(|key| key.variant == "color-v1")
                    .cloned(),
            );
            self.theme = Some(theme);
        }

        let focused = ui.runtime().scene().focused_widget();
        if self.focused != focused {
            if let Some(key) = self.focused.and_then(|old| self.rows.owner_for_widget(old)) {
                paint.insert(key.clone());
            }
            self.focused = focused;
        }
        let context_changed = match (&frame, &self.frame) {
            (Some(current), Some(last)) => {
                current.revision != last.revision
                    || current.busy != last.busy
                    || current.error != last.error
            }
            _ => frame.is_some() || self.frame.is_some(),
        };
        if context_changed {
            // 作者修订或分派状态可结束 Pending，只重绘等待回执的行。
            paint.extend(
                self.row_state.iter().filter_map(|(key, record)| {
                    record
                        .submitted
                        .as_ref()
                        .is_some_and(|item| item.pending.is_some())
                        .then(|| key.clone())
                }),
            );
        }
        self.frame = frame;
        self.owner = owner;
        self.source = cursor;
        if let Some(frame) = self.frame.clone() {
            for key in paint {
                if !self.rows.is_mounted(&key) {
                    continue;
                }
                if let Some(value) = self.row_state.get(&key).and_then(|r| r.value.clone()) {
                    match value {
                        InspectorValue::Field(spec) => {
                            self.present_field(ui, &key, &spec, &frame, &mut updates)
                        }
                        InspectorValue::Event(event) => {
                            self.present_event(ui, &key, &event, &frame, &mut updates)
                        }
                    }
                }
            }
        }
        if refresh_schema || search_changed {
            let name_input = self
                .current
                .iter()
                .find(|key| key.field == "widget.name")
                .and_then(|key| self.rows.row(key))
                .and_then(|row| row.id("ui-row-text"));
            views.set_inspector_name_input(name_input);
        }
        self.sync_color_draft(ui, views);
        self.sync_formula_draft(ui, views);
        if self.trace && (structure || context_changed || !affected.is_empty() || updates.changed())
        {
            eprintln!(
                "CELL_INSPECTOR_TRACE domain=ui target={owner:?} revision={:?} coordinates={} affected={affected:?} reads={} read_fields={:?} writes={:?} mounted={} removed={} layout={} structure={structure}",
                self.frame.as_ref().map(|f| f.revision),
                self.coordinates_expanded,
                updates.read_count,
                updates.reads,
                updates.writes,
                updates.mounted,
                updates.removed,
                updates.layouts,
            );
        }
        self.work.reads += updates.read_count;
        self.work.writes += updates.writes.len();
        self.work.mounted += updates.mounted;
        self.work.removed += updates.removed;
        self.work.layouts += updates.layouts;
        #[cfg(test)]
        {
            self.last_work = updates;
        }
        Ok(())
    }
}

fn expanded(ui: &DeclarativeUi, group: WidgetId, key: &str) -> bool {
    ui.runtime().scene().with_widget(group, |widget| {
        widget
            .as_any()
            .downcast_ref::<eui::Collapse>()
            .and_then(|collapse| collapse.item(key))
            .is_some_and(eui::CollapseItem::is_expanded)
    }) == Some(true)
}

fn is_coordinate(key: &str) -> bool {
    key.starts_with("slot.anchor.")
}

pub(super) fn field_matches_query(field: &UiInspectorFieldSpec, query: &str) -> bool {
    query.is_empty()
        || field.label.to_lowercase().contains(query)
        || field.key.to_lowercase().contains(query)
}

pub(super) fn event_label(host_event: &str) -> &str {
    match host_event {
        "ui.activate" => "点击 Click",
        "ui.value_changed" => "值变化 ValueChanged",
        "ui.submitted" => "提交",
        "ui.mount" => "界面挂载",
        "ui.unmount" => "界面移除",
        event => event,
    }
}

pub(super) fn event_matches_query(event: &UiBehaviorEvent, query: &str) -> bool {
    query.is_empty()
        || event.host_event.to_lowercase().contains(query)
        || event_label(&event.host_event).to_lowercase().contains(query)
}
