//! Resource composition forms project authorized queries and submit one Project command.
use super::*;
use crate::project_controller::UiResourceAuthorContext;
use blueprint_editor_frontend::slot_inspector::{
    SlotEditorKind, SlotEntry, SlotInspector, SlotTypes,
};
use cell_id::IdGeneratorExt;
use cell_project::{
    ProjectAssetQuery, ProjectDomainQuery, ProjectSessionHandle, task_host::ProjectTaskHost,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{Button, Label, Select, SelectOption, TextInput, UiAction};
use std::collections::{BTreeMap, BTreeSet};
use ui_editor::layout_document::EuiSlotExt;
use ui_editor::layout_document::{
    StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout, StoredSlot,
};
use ui_editor::resource_instance::{UiConstructorProperty, UiPublicSlot, UiSlotLayout};
use ui_editor::{UiNodeId, UiProjectAdapter};
thread_local! { static TEMPLATE: ParsedTemplate = ParsedTemplate::parse("cell-editor", "ui-resource-author", 1,
include_str!("../../ui/ui-resource-author.eui.xml"), "").expect("resource composition template"); }
#[cfg(test)]
thread_local! { static RESOURCE_GUARD_DIAGNOSTIC_STATE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
#[derive(Clone, serde::Deserialize)]
struct ExportRecord {
    reference: SemanticRef,
    signature: blueprint_editor::PublicInterfaceSignature,
    #[serde(default)]
    name: String,
}
#[derive(Clone, serde::Deserialize)]
struct SlotRecord {
    reference: SemanticRef,
    declaration: UiPublicSlot,
}
fn resource_contract(
    value: Option<&SemanticValue>,
) -> Result<(Vec<ExportRecord>, Vec<SlotRecord>), String> {
    let Some(value) = value else {
        // A selected local builtin container has no referenced UI contract.
        return Ok((Vec::new(), Vec::new()));
    };
    if serde_json::to_vec(value)
        .map_err(|error| error.to_string())?
        .len()
        > cell_project::DOMAIN_QUERY_MAX_BYTES
    {
        return Err("UI 资源接口超过正式查询预算，请缩小公开合同".into());
    }
    let SemanticValue::Object(contract) = value else {
        return Err("UI 资源接口格式无效，请刷新".into());
    };
    if contract.contains_key(&key("ui.omitted")) {
        return Err("UI 资源接口被截断，无法编辑构造属性，请刷新或更新编辑器".into());
    }
    if contract.len() != 3
        || contract.get(&key("ui.schema_version")) != Some(&SemanticValue::Integer(1))
    {
        return Err("UI 资源接口版本或字段无效，请刷新".into());
    }
    let exports = contract
        .get(&key("ui.constructor_exports"))
        .ok_or("UI 资源接口缺少公开构造属性合同")?;
    let slots = contract
        .get(&key("ui.public_slots"))
        .ok_or("UI 资源接口缺少公开槽合同")?;
    let exports: Vec<ExportRecord> = serde_json::from_value(query_json(exports, 0, &mut 0)?)
        .map_err(|error| format!("UI 公开构造属性合同无效：{error}"))?;
    let slots: Vec<SlotRecord> = serde_json::from_value(query_json(slots, 0, &mut 0)?)
        .map_err(|error| format!("UI 公开槽合同无效：{error}"))?;
    if exports.len() > 1024 || slots.len() > 1024 {
        return Err("公开构造属性或槽超过预算".into());
    }
    Ok((exports, slots))
}
#[derive(Clone)]
enum Phase {
    Assets(ProjectAssetQuery),
    Contract(ProjectDomainQuery),
}
enum Reply {
    Assets(cell_project::ProjectAssetPage),
    Contract(Box<cell_project::ProjectDomainView>),
}
struct Read {
    context: UiResourceAuthorContext,
    session: ProjectSessionHandle,
    sequence: u64,
    phase: Phase,
    resources: Vec<cell_project::AuthorizedAssetEntry>,
    pages: usize,
    bytes: usize,
    retries: u16,
    started: web_time::Instant,
    retry_after: web_time::Instant,
}
#[derive(Default)]
pub(super) struct UiResourceAuthorUi {
    submitted: Option<UiResourceSubmitted>,
    template: Option<TemplateInstance>,
    context: Option<UiResourceAuthorContext>,
    opened: bool,
    dirty: bool,
    verified: Option<UiResourceAuthorContext>,
    tasks: ProjectTaskHost<(
        UiResourceAuthorContext,
        u64,
        Result<Reply, cell_project::ProjectSessionPortError>,
    )>,
    read: Option<Read>,
    sequence: u64,
    resources: Vec<cell_project::AuthorizedAssetEntry>,
    parents: Vec<(UiNodeId, String)>,
    contents: Vec<(UiNodeId, String)>,
    local_slots: Vec<UiPublicSlot>,
    child_slots: Vec<SlotRecord>,
    exports: Vec<ExportRecord>,
    properties: Option<SlotInspector>,
    resource: Option<usize>,
    parent: Option<usize>,
    content: Option<usize>,
    local_slot: Option<usize>,
    child_slot: Option<usize>,
    dock: usize,
    name: String,
    slot_name: String,
    row: String,
    column: String,
    dock_size: String,
    status: String,
}
struct UiResourceSubmitted {
    context: UiResourceAuthorContext,
    session: ProjectSessionHandle,
    request: SemanticActionRequest,
    unknown: bool,
}
impl UiResourceAuthorUi {
    pub(super) fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        let mut result = Vec::new();
        if let Some(t) = &mut self.template {
            result.push(t.output_mut());
        }
        if let Some(p) = &mut self.properties {
            result.push(p.output_mut());
        }
        result
    }
    pub(super) fn set_completion_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.read.is_some()
            || self.tasks.is_pending()
            || self
                .submitted
                .as_ref()
                .is_some_and(|submitted| !submitted.unknown)
    }
    pub(super) fn has_unconfirmed_draft(&self, scene: &eui::UiScene) -> bool {
        self.submitted.is_some()
            || self.has_resource_draft(scene)
            || self.properties.as_ref().is_some_and(|p| p.has_draft(scene))
    }
    fn has_resource_draft(&self, scene: &eui::UiScene) -> bool {
        self.dirty
            || self.template.as_ref().is_some_and(|t| {
                [
                    ("resource-name", self.name.as_str()),
                    ("resource-slot-name", self.slot_name.as_str()),
                    ("resource-row", self.row.as_str()),
                    ("resource-column", self.column.as_str()),
                    ("resource-dock-size", self.dock_size.as_str()),
                ]
                .iter()
                .any(|(id, expected)| {
                    t.id(id).is_some_and(|id| {
                        scene
                            .with_widget(id, |w| {
                                w.as_any().downcast_ref::<TextInput>().is_some_and(|i| {
                                    !i.preedit().is_empty() || i.text() != *expected
                                })
                            })
                            .unwrap_or(false)
                    })
                })
            })
    }
    fn id(&self, key: &str) -> Option<WidgetId> {
        self.template.as_ref()?.id(key)
    }
}
fn resource_selection_unavailable(
    qualification: Option<&Result<bool, cell_project::ProjectSessionPortError>>,
) -> &'static str {
    match qualification {
        Some(Err(error)) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
            "来源暂时忙，请稍后重试本次选择"
        }
        _ => "表单来源已退休，请刷新",
    }
}
fn key(s: &str) -> SemanticName {
    s.parse().unwrap()
}
// Read-only query metadata encodes JSON objects as ordered key/value pairs.
// This decoder is bounded and rejects duplicates; it never accepts author input.
pub(super) fn query_json(
    value: &SemanticValue,
    depth: usize,
    count: &mut usize,
) -> Result<serde_json::Value, String> {
    *count += 1;
    if depth > 32 || *count > 32768 {
        return Err("资源接口元数据超过预算".into());
    }
    Ok(match value {
        SemanticValue::Null => serde_json::Value::Null,
        SemanticValue::Bool(v) => (*v).into(),
        SemanticValue::Integer(v) => (*v).into(),
        SemanticValue::Number(v) => {
            if !v.is_finite() {
                return Err("资源接口包含非有限数值".into());
            }
            if v.fract() == 0. && v.abs() < (1u64 << 53) as f64 {
                (*v as i64).into()
            } else {
                serde_json::Number::from_f64(*v).ok_or("非法数值")?.into()
            }
        }
        SemanticValue::Text(v) => {
            if v.len() > 1024 * 1024 {
                return Err("接口文本超过预算".into());
            }
            v.clone().into()
        }
        SemanticValue::Object(v) => serde_json::Value::Object(
            v.iter()
                .map(|(k, v)| {
                    Ok((
                        k.as_str()
                            .strip_prefix("ui.")
                            .ok_or("接口元数据命名空间无效")?
                            .to_string(),
                        query_json(v, depth + 1, count)?,
                    ))
                })
                .collect::<Result<_, String>>()?,
        ),
        SemanticValue::List(values) => {
            let pairs=!values.is_empty() && values.iter().all(|v|matches!(v,SemanticValue::List(row) if row.len()==2 && matches!(row[0],SemanticValue::Text(_))));
            if pairs {
                let mut object = serde_json::Map::new();
                for pair in values {
                    let SemanticValue::List(pair) = pair else {
                        unreachable!()
                    };
                    let SemanticValue::Text(name) = &pair[0] else {
                        unreachable!()
                    };
                    if object
                        .insert(name.clone(), query_json(&pair[1], depth + 1, count)?)
                        .is_some()
                    {
                        return Err("重复接口字段".into());
                    }
                }
                serde_json::Value::Object(object)
            } else {
                serde_json::Value::Array(
                    values
                        .iter()
                        .map(|v| query_json(v, depth + 1, count))
                        .collect::<Result<_, _>>()?,
                )
            }
        }
        _ => return Err("接口元数据不是纯声明".into()),
    })
}
fn ancestor_ids(
    document: &ui_editor::layout_document::LayoutDocument,
    mut descendant: UiNodeId,
) -> BTreeSet<UiNodeId> {
    let parents = document
        .nodes
        .values()
        .flat_map(|node| node.children.iter().map(move |edge| (edge.child, node.id)))
        .collect::<BTreeMap<_, _>>();
    let mut result = BTreeSet::new();
    for _ in 0..=document.nodes.len() {
        if !result.insert(descendant) {
            break;
        }
        let Some(parent) = parents.get(&descendant) else {
            break;
        };
        descendant = *parent;
    }
    result
}

fn selected(action: &UiAction, max: usize) -> Option<usize> {
    match &action.value {
        UiActionValue::Selection { index, .. } if *index < max => Some(*index),
        _ => None,
    }
}
fn public_slot_layout(
    layout: UiSlotLayout,
    row: &str,
    column: &str,
    dock: usize,
    size: &str,
) -> Result<StoredSlot, String> {
    let item = StoredItemLayout::default();
    let horizontal = StoredAlign::Stretch;
    let vertical = StoredAlign::Stretch;
    let slot = match layout {
        UiSlotLayout::Content => StoredSlot::Content {},
        UiSlotLayout::Wrap => StoredSlot::Wrap { item },
        UiSlotLayout::Overlay => StoredSlot::Overlay {
            item,
            horizontal,
            vertical,
        },
        UiSlotLayout::Linear => StoredSlot::Linear {
            item,
            grow: 0.,
            cross_align: StoredAlign::Stretch,
        },
        UiSlotLayout::Anchor => StoredSlot::Anchor {
            item,
            x: StoredAnchorAxis::Stretch {
                min: 0.,
                max: 1.,
                start_inset: 0.,
                end_inset: 0.,
            },
            y: StoredAnchorAxis::Stretch {
                min: 0.,
                max: 1.,
                start_inset: 0.,
                end_inset: 0.,
            },
            pivot: [0.; 2],
        },
        UiSlotLayout::Grid => StoredSlot::Grid {
            row: row
                .trim()
                .parse()
                .map_err(|_| "网格行必须为 0–65535 的整数")?,
            column: column
                .trim()
                .parse()
                .map_err(|_| "网格列必须为 0–65535 的整数")?,
            item,
            horizontal,
            vertical,
        },
        UiSlotLayout::Dock => {
            let region = match dock {
                0 => StoredDockRegion::Left,
                1 => StoredDockRegion::Right,
                2 => StoredDockRegion::Top,
                3 => StoredDockRegion::Bottom,
                _ => StoredDockRegion::Center,
            };
            let size = if region == StoredDockRegion::Center {
                0.
            } else {
                size.trim()
                    .parse::<f32>()
                    .map_err(|_| "Dock 边长必须为像素数值")?
            };
            StoredSlot::Dock {
                region,
                size: StoredDockSize::Pixels(size),
                min_size: 0.,
                max_size: None,
                resizable: false,
                item,
                horizontal,
                vertical,
            }
        }
    };
    slot.validate().map_err(|e| e.to_string())?;
    Ok(slot)
}

impl CellEditor {
    pub(super) fn open_ui_resource_author(&mut self) -> Result<(), String> {
        if self.ui_resource_author.opened
            && self
                .ui_resource_author
                .has_unconfirmed_draft(self.declarative.runtime().scene())
        {
            return Err("请先确认或取消资源组合草稿".into());
        }
        self.ui_resource_author.opened = true;
        self.refresh_ui_resource_author()
    }
    fn resource_context_current(&self, context: UiResourceAuthorContext) -> bool {
        self.resource_context_qualification(context)
            .unwrap_or(false)
    }
    fn resource_context_qualification(
        &self,
        context: UiResourceAuthorContext,
    ) -> Result<bool, cell_project::ProjectSessionPortError> {
        let current = self.project_controller.ui_resource_author_context_result();
        #[cfg(test)]
        RESOURCE_GUARD_DIAGNOSTIC_STATE.with(|previous| {
            let state=(current != Ok(Some(context))).then(|| format!("expected={context:?} result={current:?} verified={:?} read={} submitted={} pending={} publication={} author_pending={}",
                self.ui_resource_author.verified,self.ui_resource_author.read.is_some(),self.ui_resource_author.submitted.is_some(),
                self.project_controller.has_pending_operation(),self.project_controller.has_pending_publication(),self.project_controller.has_pending_author_operation()));
            let changed=previous.borrow().as_ref()!=state.as_ref();
            if changed {
                if let Some(state)=&state { eprintln!("UI_RESOURCE_GUARD {state}"); }
                *previous.borrow_mut()=state;
            }
        });
        current.map(|actual| actual == Some(context))
    }

    fn mount_ui_resource_form(&mut self) -> Result<(), String> {
        let mut template = TEMPLATE
            .with(|p| p.instantiate(&WidgetFactoryRegistry::new(), &self.declarative.theme()))
            .map_err(|e| e.to_string())?;
        let root = template.take_root();
        self.replace_resource_panel(self.ids.ui_resource_author_panel, root)?;
        self.ui_resource_author.template = Some(template);
        self.ui_resource_author.properties = None;
        Ok(())
    }
    fn replace_resource_panel(&mut self, id: WidgetId, root: eui::WidgetRef) -> Result<(), String> {
        let mut result = Err("资源面板已退休".into());
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |w| {
                let Some(panel) = w.as_any_mut().downcast_mut::<eui::OverlayPanel>() else {
                    return;
                };
                let old = panel.children().map(|w| w.id()).collect::<Vec<_>>();
                for id in old {
                    panel.remove_child(id);
                }
                result = panel
                    .add_child(root, eui::OverlaySlot::default())
                    .map(|_| ())
                    .map_err(|e| e.to_string());
            });
        result
    }
    fn reconcile_ui_resource_submission(&mut self) -> bool {
        let Some(submitted) = self.ui_resource_author.submitted.as_ref() else {
            return true;
        };
        let resolution = self.project_controller.ui_resource_submission_resolution(
            submitted.context,
            &submitted.request,
            &submitted.session,
        );
        match resolution {
            None => false,
            Some(Err(error)) => {
                self.ui_resource_author.submitted.as_mut().unwrap().unknown = true;
                self.ui_resource_author.status =
                    format!("Submitted resource result is unresolved; do not retry: {error}");
                false
            }
            Some(Ok(false)) => {
                self.ui_resource_author.submitted = None;
                self.ui_resource_author.status =
                    "Resource command rejected; the original draft is retained".into();
                true
            }
            Some(Ok(true)) => {
                let submitted = self.ui_resource_author.submitted.take().unwrap();
                if self.ui_resource_author.context == Some(submitted.context) {
                    self.ui_resource_author.dirty = false;
                    self.ui_resource_author.properties = None;
                    self.ui_resource_author.context = None;
                    self.ui_resource_author.verified = None;
                    self.ui_resource_author.read = None;
                    if let Err(error) = self.mount_ui_resource_form() {
                        self.ui_resource_author.status = error;
                    }
                }
                true
            }
        }
    }
    fn refresh_ui_resource_author(&mut self) -> Result<(), String> {
        if !self.reconcile_ui_resource_submission() {
            self.sync_ui_resource_form();
            return Ok(());
        }
        let context = self
            .project_controller
            .ui_resource_author_context()
            .ok_or("请先打开界面并选择容器或资源实例")?;
        let session = self.project_controller.ui_resource_author_source(context)?;
        let revision = context.project_revision;
        self.ui_resource_author.context = Some(context);
        self.ui_resource_author.verified = None;
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.read = None;
        self.ui_resource_author.resources.clear();
        self.ui_resource_author.exports.clear();
        self.ui_resource_author.child_slots.clear();
        self.ui_resource_author.parents.clear();
        self.ui_resource_author.contents.clear();
        self.ui_resource_author.local_slots.clear();
        self.mount_ui_resource_form()?;
        let doc = self
            .project_controller
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .ok_or("UI 作者文档未就绪")?;
        if doc.nodes.len() > 4096 || doc.public_slots.len() > 1024 {
            return Err("资源组合面板的作者选择超过预算；可通过正式分页命令操作".into());
        }
        let ancestors = ancestor_ids(doc, context.node);
        let registry = WidgetFactoryRegistry::new();
        self.ui_resource_author.parents = doc
            .nodes
            .values()
            .filter(|n| {
                n.resource_instance.is_none()
                    && doc.default_slot(n.id, &registry).is_ok()
                    && registry.descriptor(&n.tag).is_some_and(|d| {
                        !matches!(
                            d.child_policy,
                            eui::WidgetChildPolicy::Single | eui::WidgetChildPolicy::OptionalSingle
                        ) || n.children.is_empty()
                    })
            })
            .map(|n| (n.id, n.name.clone()))
            .collect();
        self.ui_resource_author.contents = doc
            .nodes
            .values()
            .filter(|n| n.id != doc.root && n.id != context.node && !ancestors.contains(&n.id))
            .map(|n| (n.id, n.name.clone()))
            .collect();
        self.ui_resource_author.local_slots = doc.public_slots.values().cloned().collect();
        if self.ui_resource_author.parents.len() > 4096
            || self.ui_resource_author.contents.len() > 4096
        {
            return Err("UI 容器与内容选择超过预算".into());
        }
        self.ui_resource_author.context = Some(context);
        self.ui_resource_author.verified = None;
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.resource = None;
        self.ui_resource_author.parent = self
            .ui_resource_author
            .parents
            .iter()
            .position(|p| p.0 == context.node)
            .or_else(|| (!self.ui_resource_author.parents.is_empty()).then_some(0));
        self.ui_resource_author.content = None;
        self.ui_resource_author.child_slot = None;
        self.ui_resource_author.local_slot = None;
        self.ui_resource_author.exports.clear();
        self.ui_resource_author.child_slots.clear();
        self.ui_resource_author.resources.clear();
        self.ui_resource_author.name = "Component".into();
        self.ui_resource_author.slot_name = "Content".into();
        self.ui_resource_author.row = "0".into();
        self.ui_resource_author.column = "0".into();
        self.ui_resource_author.dock_size = "160".into();
        self.ui_resource_author.dock = 4;
        self.ui_resource_author.sequence = self
            .ui_resource_author
            .sequence
            .checked_add(1)
            .ok_or("资源读取代际已耗尽")?;
        let mut query = ProjectAssetQuery::new(context.project);
        query.expected_revision = Some(revision);
        query.kinds = vec![db::AssetKind::Custom("ui".into())];
        query.limit = 128;
        self.ui_resource_author.read = Some(Read {
            context,
            session,
            sequence: self.ui_resource_author.sequence,
            phase: Phase::Assets(query),
            resources: vec![],
            pages: 0,
            bytes: 0,
            retries: 0,
            started: web_time::Instant::now(),
            retry_after: web_time::Instant::now(),
        });
        self.ui_resource_author.status = "正在读取授权 UI 资源与公开接口…".into();
        self.sync_ui_resource_form();
        self.dispatch_ui_resource_read()
    }
    fn dispatch_ui_resource_read(&mut self) -> Result<(), String> {
        let r = self
            .ui_resource_author
            .read
            .as_ref()
            .ok_or("资源读取已取消")?;
        if r.started.elapsed() >= std::time::Duration::from_secs(30) {
            self.ui_resource_author.read = None;
            return Err("资源读取等待超过 30 秒，请刷新".into());
        }
        if web_time::Instant::now() < r.retry_after {
            return Ok(());
        }
        let context = r.context;
        let sequence = r.sequence;
        let phase = r.phase.clone();
        let session = r.session.clone();
        let dispatched = self.ui_resource_author.tasks.dispatch(move || async move {
            let result = match phase {
                Phase::Assets(q) => session.query_assets(q).await.map(Reply::Assets),
                Phase::Contract(q) => session
                    .query_domain(q)
                    .await
                    .map(|view| Reply::Contract(Box::new(view))),
            };
            (context, sequence, result)
        });
        if let Err(error) = dispatched {
            self.ui_resource_author.read = None;
            return Err(error.to_string());
        }
        Ok(())
    }
    pub(super) fn poll_ui_resource_author(&mut self) {
        if !self.ui_resource_author.opened {
            return;
        }
        if !self.reconcile_ui_resource_submission() {
            self.sync_ui_resource_form();
            return;
        }
        let current = match self.project_controller.ui_resource_author_context_result() {
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => return,
            Ok(current) => current,
            Err(_) => None,
        };
        if self
            .ui_resource_author
            .context
            .is_some_and(|context| current != Some(context))
        {
            if self
                .ui_resource_author
                .has_unconfirmed_draft(self.declarative.runtime().scene())
            {
                self.ui_resource_author.read = None;
                self.ui_resource_author.status =
                    "Resource source changed; confirm or cancel the retained draft explicitly"
                        .into();
                self.sync_ui_resource_form();
                return;
            }
            self.ui_resource_author.read = None;
            self.ui_resource_author.context = None;
            self.ui_resource_author.dirty = false;
            self.ui_resource_author.properties = None;
            if current.is_some() {
                if let Err(error) = self.refresh_ui_resource_author() {
                    self.ui_resource_author.status = error;
                }
            } else {
                self.ui_resource_author.status = "原 UI 作者来源已退休；请打开界面并刷新".into();
                let _ = self.mount_ui_resource_form();
            }
        }
        if self.ui_resource_author.context.is_none()
            && self.ui_resource_author.read.is_none()
            && !self.project_controller.has_pending_author_operation()
            && current.is_some()
            && let Err(error) = self.refresh_ui_resource_author()
        {
            self.ui_resource_author.status = error;
        }
        if self.ui_resource_author.read.is_some()
            && !self.ui_resource_author.tasks.is_pending()
            && let Err(error) = self.dispatch_ui_resource_read()
        {
            self.ui_resource_author.status = error;
        }
        if let Some(task) = self.ui_resource_author.tasks.poll() {
            let Ok((context, sequence, result)) = task else {
                self.ui_resource_author.read = None;
                self.ui_resource_author.status = "资源读取任务失败，请刷新".into();
                return;
            };
            if current != Some(context)
                || self
                    .ui_resource_author
                    .read
                    .as_ref()
                    .is_none_or(|r| r.context != context || r.sequence != sequence)
            {
                return;
            }
            let result = self.consume_ui_resource_read(result);
            if let Err(error) = result {
                self.ui_resource_author.read = None;
                self.ui_resource_author.verified = None;
                self.ui_resource_author.resources.clear();
                self.ui_resource_author.exports.clear();
                self.ui_resource_author.child_slots.clear();
                self.ui_resource_author.properties = None;
                if let Some(id) = self.ui_resource_author.id("resource-properties") {
                    let _ = self.replace_resource_panel(id, Box::new(Label::new(error.clone())));
                }
                self.ui_resource_author.status = error;
            }
        }
        self.sync_ui_resource_form();
    }
    fn consume_ui_resource_read(
        &mut self,
        result: Result<Reply, cell_project::ProjectSessionPortError>,
    ) -> Result<(), String> {
        let mut read = self
            .ui_resource_author
            .read
            .take()
            .ok_or("资源读取已退休")?;
        let reply = match result {
            Ok(v) => {
                read.retries = 0;
                v
            }
            Err(e)
                if e.code() == cell_project::ProjectSessionErrorCode::Busy
                    && read.retries < 64
                    && read.started.elapsed() < std::time::Duration::from_secs(30) =>
            {
                read.retries += 1;
                read.retry_after = web_time::Instant::now()
                    + std::time::Duration::from_millis(
                        (10u64 << u32::from(read.retries.min(6))).min(500),
                    );
                self.ui_resource_author.read = Some(read);
                // Keep the immutable source lease and yield to the next UI
                // frame, so an ordinary background reader can release its lock.
                return Ok(());
            }
            Err(e) => {
                return Err(format!(
                    "资源读取失败（Busy 重试 {} 次，已等待 {:.1} 秒）：{e}",
                    read.retries,
                    read.started.elapsed().as_secs_f64()
                ));
            }
        };
        if read
            .session
            .author_cursor()
            .map_err(|error| error.to_string())?
            != read.context.edit_cursor
        {
            return Err("共享来源读取后作者会话已变化，请刷新".into());
        }
        match reply {
            Reply::Assets(page) => {
                if page.project != read.context.project
                    || page.project_revision != read.context.project_revision
                {
                    return Err("资源列表版本已变化".into());
                }
                read.pages += 1;
                read.bytes += serde_json::to_vec(&page).map_err(|e| e.to_string())?.len();
                if read.pages > 16
                    || read.bytes > 2 * 1024 * 1024
                    || read.resources.len() + page.assets.len() > 2048
                {
                    return Err("授权 UI 资源列表超过预算".into());
                }
                for asset in page.assets {
                    if asset.asset != read.context.asset
                        && !read.resources.iter().any(|r| r.asset == asset.asset)
                    {
                        read.resources.push(asset);
                    }
                }
                if let Some(cursor) = page.next_cursor {
                    let Phase::Assets(mut q) = read.phase else {
                        return Err("资源分页阶段无效".into());
                    };
                    q.cursor = Some(cursor);
                    read.phase = Phase::Assets(q);
                } else {
                    let mut q = ProjectDomainQuery::new(read.context.asset);
                    q.query.scope = Some(UiProjectAdapter::widget_reference(
                        read.context.asset,
                        read.context.node,
                    ));
                    q.query.limit = Some(1);
                    read.phase = Phase::Contract(q);
                }
                self.ui_resource_author.read = Some(read);
                self.dispatch_ui_resource_read()
            }
            Reply::Contract(view) => {
                let view = *view;
                if view.project != read.context.project
                    || view.asset != read.context.asset
                    || view.project_revision != read.context.project_revision
                    || view.document_revision != read.context.document_revision
                    || view.snapshot.next_cursor.is_some()
                {
                    return Err("UI 资源接口的完整作者来源已变化".into());
                }
                let node = view
                    .snapshot
                    .nodes
                    .iter()
                    .find(|n| {
                        n.reference
                            == UiProjectAdapter::widget_reference(
                                read.context.asset,
                                read.context.node,
                            )
                    })
                    .ok_or("UI 资源接口缺少原完整节点，请刷新")?;
                let contract = node
                    .properties
                    .get(&key("ui.resource_contract"))
                    .map(|p| &p.value);
                if node.properties.contains_key(&key("ui.resource_instance")) && contract.is_none()
                {
                    return Err("UI 资源实例缺少实际公开接口，请刷新".into());
                }
                let (exports, child_slots) = resource_contract(contract)?;
                self.ui_resource_author.resources = read.resources;
                self.ui_resource_author.exports = exports;
                self.ui_resource_author.child_slots = child_slots;
                self.install_ui_constructor_form()?;
                self.ui_resource_author.verified = Some(read.context);
                self.ui_resource_author.status =
                    "接口与布局选择已就绪；确认一次提交，取消保留作品状态。".into();
                Ok(())
            }
        }
    }
    fn install_ui_constructor_form(&mut self) -> Result<(), String> {
        let Some(ctx) = self.ui_resource_author.context else {
            return Ok(());
        };
        let instance = self
            .project_controller
            .ui_snapshot()
            .and_then(|s| s.document.as_ref())
            .and_then(|d| d.nodes.get(&ctx.node))
            .and_then(|n| n.resource_instance.as_ref());
        let mut entries = Vec::new();
        for (index, record) in self.ui_resource_author.exports.iter().enumerate() {
            if record.signature.kind != blueprint_editor::InterfaceKind::Property
                || record.signature.inputs.len() != 1
            {
                continue;
            }
            let types = SlotTypes::from_public_signature(&record.signature)?;
            let ty = record.signature.inputs[0].data_type;
            let value = if let Some(property) =
                instance.and_then(|i| i.properties.get(&record.signature.qualified.export))
            {
                property.value.clone()
            } else {
                blueprint_editor_frontend::slot_inspector::default_value(&types, ty, 0)?
            };
            entries.push(SlotEntry {
                target: record.reference.clone(),
                label: if record.name.is_empty() {
                    format!("公开属性 {}", index + 1)
                } else {
                    record.name.clone()
                },
                editor: SlotEditorKind::Value { ty, value, types },
            });
        }
        let Some(id) = self.ui_resource_author.id("resource-properties") else {
            return Err("构造属性容器已退休".into());
        };
        if entries.is_empty() {
            self.ui_resource_author.properties = None;
            self.replace_resource_panel(
                id,
                Box::new(Label::new("该资源没有可修改的公开构造属性")),
            )?;
        } else {
            let (root, form) = SlotInspector::new(entries, &self.declarative.theme())?;
            self.replace_resource_panel(id, root)?;
            self.ui_resource_author.properties = Some(form);
        }
        Ok(())
    }
    fn sync_ui_resource_form(&mut self) {
        let ready = self.ui_resource_author.context.is_some_and(|c| {
            self.resource_context_current(c) && self.ui_resource_author.verified == Some(c)
        }) && self.ui_resource_author.submitted.is_none()
            && self.ui_resource_author.read.is_none()
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_author_operation();
        for key in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<TextInput>()
                            .unwrap()
                            .set_read_only(!ready);
                    });
            }
        }
        let lists = [
            (
                "resource-choice",
                self.ui_resource_author
                    .resources
                    .iter()
                    .map(|r| r.display_name.clone())
                    .collect::<Vec<_>>(),
                self.ui_resource_author.resource,
            ),
            (
                "resource-parent",
                self.ui_resource_author
                    .parents
                    .iter()
                    .map(|p| p.1.clone())
                    .collect(),
                self.ui_resource_author.parent,
            ),
            (
                "resource-content",
                self.ui_resource_author
                    .contents
                    .iter()
                    .map(|p| p.1.clone())
                    .collect(),
                self.ui_resource_author.content,
            ),
            (
                "resource-local-slot",
                self.ui_resource_author
                    .local_slots
                    .iter()
                    .map(|p| p.name.clone())
                    .collect(),
                self.ui_resource_author.local_slot,
            ),
            (
                "resource-child-slot",
                self.ui_resource_author
                    .child_slots
                    .iter()
                    .map(|p| p.declaration.name.clone())
                    .collect(),
                self.ui_resource_author.child_slot,
            ),
            (
                "resource-dock",
                vec![
                    "左".into(),
                    "右".into(),
                    "上".into(),
                    "下".into(),
                    "铺满剩余区域".into(),
                ],
                Some(self.ui_resource_author.dock),
            ),
        ];
        for (key, labels, selection) in lists {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        let s = w.as_any_mut().downcast_mut::<Select>().unwrap();
                        s.set_option_items(
                            labels
                                .into_iter()
                                .enumerate()
                                .map(|(i, label)| SelectOption::new(i.to_string(), label))
                                .collect(),
                        );
                        s.set_selected(selection);
                        s.set_enabled(ready);
                    });
            }
        }
        let selected_node = self.ui_resource_author.context.and_then(|c| {
            self.project_controller
                .ui_snapshot()
                .and_then(|s| s.document.as_ref())
                .and_then(|d| d.nodes.get(&c.node))
        });
        let is_resource = selected_node.is_some_and(|n| n.resource_instance.is_some());
        let context_name = selected_node.map_or("请选择界面作者节点".into(), |n| {
            format!("当前作者节点：{}", n.name)
        });
        for (key, text) in [
            ("resource-context", context_name),
            ("resource-status", self.ui_resource_author.status.clone()),
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Label>()
                            .unwrap()
                            .set_text(text)
                    });
            }
        }
        for key in [
            "resource-create",
            "resource-rebind",
            "resource-slot-declare",
            "resource-slot-remove",
            "resource-content-attach",
            "resource-content-detach",
        ] {
            if let Some(id) = self.ui_resource_author.id(key) {
                let enabled = ready
                    && match key {
                        "resource-create" => {
                            self.ui_resource_author.resource.is_some()
                                && self.ui_resource_author.parent.is_some()
                        }
                        "resource-rebind" => {
                            is_resource && self.ui_resource_author.resource.is_some()
                        }
                        "resource-slot-declare" => !is_resource,
                        "resource-slot-remove" => self.ui_resource_author.local_slot.is_some(),
                        "resource-content-attach" => {
                            is_resource
                                && self.ui_resource_author.child_slot.is_some()
                                && self.ui_resource_author.content.is_some()
                        }
                        "resource-content-detach" => {
                            is_resource
                                && self.ui_resource_author.content.is_some()
                                && self.ui_resource_author.parent.is_some()
                        }
                        _ => false,
                    };
                self.declarative
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(id, |w| {
                        w.as_any_mut()
                            .downcast_mut::<Button>()
                            .unwrap()
                            .set_enabled(enabled)
                    });
            }
        }
        if let Some(p) = &self.ui_resource_author.properties {
            p.sync(
                &mut self.declarative,
                ready,
                &self.ui_resource_author.status,
            );
        }
    }
    pub(super) fn cancel_ui_resource_author_draft(&mut self) {
        if self.ui_resource_author.submitted.is_some() {
            self.ui_resource_author.status =
                "The confirmed resource result is still pending; its source is retained".into();
            self.sync_ui_resource_form();
            return;
        }
        if !self.ui_resource_author.opened {
            return;
        }
        self.ui_resource_author.dirty = false;
        self.ui_resource_author.read = None;
        self.ui_resource_author.context = None;
        self.ui_resource_author.properties = None;
        if let Err(error) = self.refresh_ui_resource_author() {
            let _ = self.mount_ui_resource_form();
            self.ui_resource_author.status = error;
        }
    }
    fn submit_ui_resource_form(
        &mut self,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
        label: &str,
    ) -> Result<(), String> {
        if self.ui_resource_author.submitted.is_some() {
            return Err("The original resource submission is still pending; do not retry".into());
        }
        let context = self.ui_resource_author.context.ok_or("作者来源已退休")?;
        if !self.resource_context_current(context)
            || self.ui_resource_author.read.is_some()
            || self.ui_resource_author.verified != Some(context)
        {
            return Err("资源接口读取或作者来源已变化，请刷新".into());
        }
        let session = self.project_controller.ui_resource_author_source(context)?;
        let request = SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: key(operation),
            arguments,
            expected_revision: Some(context.document_revision),
            dry_run: false,
        };
        let outcome = self.project_controller.apply_ui_resource_author_request(
            context,
            request.clone(),
            label,
        );
        let failed = outcome.error_code.is_some();
        let status = outcome.status.clone();
        if !failed {
            self.ui_resource_author.submitted = Some(UiResourceSubmitted {
                context,
                session,
                request,
                unknown: false,
            });
        }
        self.apply_project_outcome(outcome);
        if failed {
            return Err(status);
        }
        // Dispatch is not acceptance. Keep the frozen draft until its real receipt.
        self.ui_resource_author.status = status;
        self.sync_ui_resource_form();
        Ok(())
    }
    fn validate_resource_form_texts(&mut self) -> Result<(), String> {
        let mut texts = Vec::new();
        for key in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            let id = self
                .ui_resource_author
                .id(key)
                .ok_or("资源表单字段已退休")?;
            let text = self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<TextInput>()
                        .map(|i| (i.text().to_string(), !i.preedit().is_empty()))
                })
                .flatten()
                .ok_or("资源表单字段已退休")?;
            if text.0.len() > 1024 || text.1 {
                self.ui_resource_author.dirty = true;
                return Err("请先完成输入；资源字段不可超过 1024 字节".into());
            }
            texts.push(text.0);
        }
        let mut texts = texts.into_iter();
        self.ui_resource_author.name = texts.next().unwrap();
        self.ui_resource_author.slot_name = texts.next().unwrap();
        self.ui_resource_author.row = texts.next().unwrap();
        self.ui_resource_author.column = texts.next().unwrap();
        self.ui_resource_author.dock_size = texts.next().unwrap();
        Ok(())
    }
    fn resource_form_command(&mut self, command: &str) -> Result<(), String> {
        self.validate_resource_form_texts()?;
        let ctx = self
            .ui_resource_author
            .context
            .ok_or("请先读取 UI 资源接口")?;
        let selected = UiProjectAdapter::widget_reference(ctx.asset, ctx.node);
        let local_ref = |node| UiProjectAdapter::widget_reference(ctx.asset, node);
        let mut args = BTreeMap::new();
        match command {
            "resource-create" | "resource-rebind" => {
                let resource = self
                    .ui_resource_author
                    .resources
                    .get(
                        self.ui_resource_author
                            .resource
                            .ok_or("请选择授权 UI 资源")?,
                    )
                    .ok_or("资源选择已退休")?;
                let reference = cell_project::ProjectDomainAssetReference {
                    asset: resource.asset,
                    expected_kind: Some(db::AssetKind::Custom("ui".into())),
                    pinned_revision: None,
                };
                args.insert(
                    key("ui.resource"),
                    UiProjectAdapter::resource_reference_value(&reference)
                        .map_err(|e| e.to_string())?,
                );
                let (target, operation, label) = if command == "resource-create" {
                    args.insert(
                        key("ui.name"),
                        SemanticValue::Text(self.ui_resource_author.name.clone()),
                    );
                    let parent = self
                        .ui_resource_author
                        .parents
                        .get(self.ui_resource_author.parent.ok_or("请选择本界面容器")?)
                        .ok_or("容器选择已退休")?;
                    (
                        local_ref(parent.0),
                        "ui.resource_instance_create",
                        "插入 UI 资源实例",
                    )
                } else {
                    (
                        selected,
                        "ui.resource_instance_rebind",
                        "更换 UI 资源实例来源",
                    )
                };
                self.submit_ui_resource_form(target, operation, args, label)
            }
            "resource-slot-declare" => {
                args.insert(
                    key("ui.name"),
                    SemanticValue::Text(self.ui_resource_author.slot_name.clone()),
                );
                self.submit_ui_resource_form(
                    selected,
                    "ui.public_slot_declare",
                    args,
                    "公开 UI 内容槽",
                )
            }
            "resource-slot-remove" => {
                let slot = self
                    .ui_resource_author
                    .local_slots
                    .get(
                        self.ui_resource_author
                            .local_slot
                            .ok_or("请选择本界面公开槽")?,
                    )
                    .ok_or("公开槽已退休")?;
                args.insert(
                    key("ui.public_slot"),
                    SemanticValue::Reference(Box::new(UiProjectAdapter::public_slot_reference(
                        ctx.asset, slot.id,
                    ))),
                );
                let root = self
                    .project_controller
                    .ui_snapshot()
                    .and_then(|s| s.document.as_ref())
                    .ok_or("作者文档已退休")?
                    .root;
                self.submit_ui_resource_form(
                    local_ref(root),
                    "ui.public_slot_remove",
                    args,
                    "移除 UI 公开槽",
                )
            }
            "resource-content-attach" => {
                let child = self
                    .ui_resource_author
                    .contents
                    .get(self.ui_resource_author.content.ok_or("请选择调用者内容")?)
                    .ok_or("内容选择已退休")?
                    .0;
                let slot = self
                    .ui_resource_author
                    .child_slots
                    .get(
                        self.ui_resource_author
                            .child_slot
                            .ok_or("请选择子资源公开槽")?,
                    )
                    .ok_or("子资源公开槽已退休")?;
                let layout = public_slot_layout(
                    slot.declaration.layout,
                    &self.ui_resource_author.row,
                    &self.ui_resource_author.column,
                    self.ui_resource_author.dock,
                    &self.ui_resource_author.dock_size,
                )?;
                args.insert(
                    key("ui.child"),
                    SemanticValue::Reference(Box::new(local_ref(child))),
                );
                args.insert(
                    key("ui.public_slot"),
                    SemanticValue::Reference(Box::new(slot.reference.clone())),
                );
                args.insert(
                    key("ui.slot"),
                    UiProjectAdapter::slot_value(&layout).map_err(|e| e.to_string())?,
                );
                self.submit_ui_resource_form(
                    selected,
                    "ui.slot_content_attach",
                    args,
                    "确认调用者内容与槽布局",
                )
            }
            "resource-content-detach" => {
                let child = self
                    .ui_resource_author
                    .contents
                    .get(
                        self.ui_resource_author
                            .content
                            .ok_or("请选择要移回的内容")?,
                    )
                    .ok_or("内容选择已退休")?
                    .0;
                let parent = self
                    .ui_resource_author
                    .parents
                    .get(self.ui_resource_author.parent.ok_or("请选择本界面容器")?)
                    .ok_or("容器选择已退休")?
                    .0;
                let document = self
                    .project_controller
                    .ui_snapshot()
                    .and_then(|s| s.document.as_ref())
                    .ok_or("作者文档已退休")?;
                if document.parent_of(child) != Some(ctx.node) {
                    return Err("选中内容未挂在当前资源实例中".into());
                }
                let slot = document
                    .default_slot(parent, &WidgetFactoryRegistry::new())
                    .map_err(|e| e.to_string())?;
                args.insert(
                    key("ui.parent"),
                    SemanticValue::Reference(Box::new(local_ref(parent))),
                );
                args.insert(
                    key("ui.slot"),
                    UiProjectAdapter::slot_value(&slot).map_err(|e| e.to_string())?,
                );
                self.submit_ui_resource_form(
                    local_ref(child),
                    "ui.slot_content_detach",
                    args,
                    "移回 UI 调用者内容",
                )
            }
            _ => Err("未知 UI 资源表单操作".into()),
        }
    }
    pub(super) fn handle_ui_resource_author_action(&mut self, action: &UiAction) -> bool {
        if self.ui_resource_author.submitted.is_some() {
            let property_cancel = self
                .ui_resource_author
                .properties
                .as_mut()
                .and_then(|properties| properties.output_mut().id("slot-cancel"));
            if self.ui_resource_author.id("resource-cancel") == Some(action.source)
                || property_cancel == Some(action.source)
            {
                self.ui_resource_author.status =
                    "Wait for the original confirmed resource result; no retry or draft loss"
                        .into();
                self.sync_ui_resource_form();
                return true;
            }
        }
        if !self.ui_resource_author.opened {
            return false;
        }
        if self.ui_resource_author.properties.is_some() {
            let result = self
                .ui_resource_author
                .properties
                .as_mut()
                .unwrap()
                .action(action);
            match result {
                Err(error) => {
                    self.ui_resource_author.status = error;
                    return true;
                }
                Ok(Some(Some(request))) => {
                    if self
                        .ui_resource_author
                        .has_resource_draft(self.declarative.runtime().scene())
                    {
                        self.ui_resource_author.status =
                            "请先确认或取消其它资源组合草稿，再确认构造属性".into();
                        return true;
                    }
                    let result = (|| {
                        let record = self
                            .ui_resource_author
                            .exports
                            .iter()
                            .find(|e| e.reference == request.target)
                            .ok_or("构造属性来源已退休")?
                            .clone();
                        let value = if request.operation.as_str() == "behavior.slot_initial_remove"
                        {
                            SemanticValue::Null
                        } else {
                            let value = blueprint_editor::behavior::parse_author_value(
                                request
                                    .arguments
                                    .get(&key("behavior.value"))
                                    .ok_or("构造属性值缺失")?,
                            )
                            .map_err(|e| e.to_string())?;
                            UiProjectAdapter::constructor_property_value(&UiConstructorProperty {
                                signature: record.signature,
                                value,
                            })
                            .map_err(|e| e.to_string())?
                        };
                        let ctx = self.ui_resource_author.context.ok_or("作者上下文已退休")?;
                        self.submit_ui_resource_form(
                            UiProjectAdapter::widget_reference(ctx.asset, ctx.node),
                            "ui.constructor_property_set",
                            BTreeMap::from([
                                (
                                    key("ui.export"),
                                    SemanticValue::Reference(Box::new(record.reference)),
                                ),
                                (key("ui.value"), value),
                            ]),
                            "修改 UI 资源构造属性",
                        )
                    })();
                    if let Err(error) = result {
                        self.ui_resource_author.status = error;
                    }
                    return true;
                }
                Ok(Some(None)) => {
                    if let Some(root) = self
                        .ui_resource_author
                        .properties
                        .as_mut()
                        .and_then(|p| p.take_rebuild(&self.declarative.theme()))
                        && let Some(id) = self.ui_resource_author.id("resource-properties")
                        && let Err(error) = self.replace_resource_panel(id, root)
                    {
                        self.ui_resource_author.status = error;
                    }
                    self.sync_ui_resource_form();
                    return true;
                }
                Ok(None) => {}
            }
        }
        let choices = [
            ("resource-choice", self.ui_resource_author.resources.len()),
            ("resource-parent", self.ui_resource_author.parents.len()),
            ("resource-content", self.ui_resource_author.contents.len()),
            (
                "resource-local-slot",
                self.ui_resource_author.local_slots.len(),
            ),
            (
                "resource-child-slot",
                self.ui_resource_author.child_slots.len(),
            ),
            ("resource-dock", 5),
        ];
        for (id, max) in choices {
            if Some(action.source) == self.ui_resource_author.id(id)
                && action.kind == UiActionKind::SelectionChanged
            {
                // Keep the exact guard, including its read short-circuit. Retain
                // the typed denial only to distinguish Busy feedback from a
                // genuinely retired/mismatched/unauthorized source.
                let qualification = self
                    .ui_resource_author
                    .read
                    .is_none()
                    .then(|| {
                        self.ui_resource_author
                            .context
                            .map(|context| self.resource_context_qualification(context))
                    })
                    .flatten();
                if !matches!(&qualification, Some(Ok(true))) {
                    #[cfg(test)]
                    eprintln!(
                        "UI_RESOURCE_SELECTION_REJECT field={id} read={} context={:?} verified={:?} indices=({:?},{:?},{:?},{:?},{:?})",
                        self.ui_resource_author.read.is_some(),
                        self.ui_resource_author.context,
                        self.ui_resource_author.verified,
                        self.ui_resource_author.resource,
                        self.ui_resource_author.parent,
                        self.ui_resource_author.content,
                        self.ui_resource_author.child_slot,
                        self.ui_resource_author.local_slot
                    );
                    self.ui_resource_author.status =
                        resource_selection_unavailable(qualification.as_ref()).into();
                    return true;
                }
                let value = selected(action, max);
                match id {
                    "resource-choice" => self.ui_resource_author.resource = value,
                    "resource-parent" => self.ui_resource_author.parent = value,
                    "resource-content" => self.ui_resource_author.content = value,
                    "resource-local-slot" => self.ui_resource_author.local_slot = value,
                    "resource-child-slot" => self.ui_resource_author.child_slot = value,
                    _ => self.ui_resource_author.dock = value.unwrap_or(4),
                }
                self.ui_resource_author.dirty = true;
                self.sync_ui_resource_form();
                return true;
            }
        }
        for id in [
            "resource-name",
            "resource-slot-name",
            "resource-row",
            "resource-column",
            "resource-dock-size",
        ] {
            if Some(action.source) == self.ui_resource_author.id(id)
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Submitted
                )
            {
                if let UiActionValue::Text(value) = &action.value {
                    if value.len() > 1024 {
                        self.ui_resource_author.dirty = true;
                        self.ui_resource_author.status = "表单字段超过文本预算".into();
                        return true;
                    }
                    match id {
                        "resource-name" => self.ui_resource_author.name = value.clone(),
                        "resource-slot-name" => self.ui_resource_author.slot_name = value.clone(),
                        "resource-row" => self.ui_resource_author.row = value.clone(),
                        "resource-column" => self.ui_resource_author.column = value.clone(),
                        _ => self.ui_resource_author.dock_size = value.clone(),
                    }
                    self.ui_resource_author.dirty = true;
                }
                return true;
            }
        }
        if action.kind != UiActionKind::Activated {
            return false;
        }
        for id in [
            "resource-refresh",
            "resource-cancel",
            "resource-create",
            "resource-rebind",
            "resource-slot-declare",
            "resource-slot-remove",
            "resource-content-attach",
            "resource-content-detach",
        ] {
            if Some(action.source) == self.ui_resource_author.id(id) {
                let result = match id {
                    "resource-refresh" => {
                        if self
                            .ui_resource_author
                            .has_unconfirmed_draft(self.declarative.runtime().scene())
                        {
                            Err("请先确认或取消表单草稿，再刷新".into())
                        } else {
                            self.refresh_ui_resource_author()
                        }
                    }
                    "resource-cancel" => {
                        self.cancel_ui_resource_author_draft();
                        Ok(())
                    }
                    _ => self.resource_form_command(id),
                };
                if let Err(error) = result {
                    self.ui_resource_author.status = error;
                }
                self.sync_ui_resource_form();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_selection_feedback_keeps_identity_and_permission_denials_retired() {
        let busy = Err(cell_project::ProjectSessionPortError::new(
            cell_project::ProjectSessionErrorCode::Busy,
            "qualification",
            "temporarily unavailable",
        ));
        assert_eq!(
            resource_selection_unavailable(Some(&busy)),
            "来源暂时忙，请稍后重试本次选择"
        );
        for code in [
            cell_project::ProjectSessionErrorCode::PermissionDenied,
            cell_project::ProjectSessionErrorCode::RevisionConflict,
            cell_project::ProjectSessionErrorCode::InvalidTarget,
        ] {
            let rejected = Err(cell_project::ProjectSessionPortError::new(
                code,
                "qualification",
                "source is not eligible",
            ));
            assert_eq!(
                resource_selection_unavailable(Some(&rejected)),
                "表单来源已退休，请刷新"
            );
        }
        assert_eq!(
            resource_selection_unavailable(Some(&Ok(false))),
            "表单来源已退休，请刷新"
        );
        assert_eq!(
            resource_selection_unavailable(None),
            "表单来源已退休，请刷新"
        );
    }
    #[test]
    fn metadata_decoder_rejects_duplicate_keys_and_nonfinite_values() {
        let pair = |v| SemanticValue::List(vec![SemanticValue::Text("name".into()), v]);
        assert!(
            query_json(
                &SemanticValue::List(vec![
                    pair(SemanticValue::Text("a".into())),
                    pair(SemanticValue::Text("b".into()))
                ]),
                0,
                &mut 0
            )
            .is_err()
        );
        assert!(query_json(&SemanticValue::Number(f64::NAN), 0, &mut 0).is_err());
    }
    #[test]
    fn slot_form_uses_actual_layout_and_rejects_invalid_geometry() {
        assert!(matches!(
            public_slot_layout(UiSlotLayout::Content, "x", "x", 0, "NaN").unwrap(),
            StoredSlot::Content {}
        ));
        assert!(public_slot_layout(UiSlotLayout::Grid, "-1", "0", 0, "160").is_err());
        assert!(public_slot_layout(UiSlotLayout::Dock, "0", "0", 0, "NaN").is_err());
        assert!(matches!(
            public_slot_layout(UiSlotLayout::Dock, "0", "0", 4, "NaN").unwrap(),
            StoredSlot::Dock {
                region: StoredDockRegion::Center,
                size: StoredDockSize::Pixels(0.),
                ..
            }
        ));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod actual_command_tests {
    use super::super::blueprint_tests::{create_asset, fixture, open, settle};
    use super::*;
    use crate::project_controller::ProjectAssetTemplate;
    use eui::{SemanticsAction, SemanticsActionRequest};
    use eui_winit::{PlatformCapabilities, PlatformKind};
    const SIZE: Vec2 = Vec2::new(1440., 1000.);
    fn author_snapshot_mark(
        app: &CellEditor,
    ) -> Option<(
        cell_project::ProjectRevision,
        u64,
        bool,
        Option<cell_project::ProjectEditCursor>,
    )> {
        app.project_controller.ui_snapshot().map(|snapshot| {
            #[cfg(feature = "memory-authoring-test")]
            let cursor = snapshot.edit_cursor;
            #[cfg(not(feature = "memory-authoring-test"))]
            let cursor = None;
            (
                snapshot.project_revision,
                snapshot.document_revision,
                snapshot.dirty,
                cursor,
            )
        })
    }
    fn pump(app: &mut CellEditor) {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
    }
    fn wait(app: &mut CellEditor) {
        let ready = |app: &CellEditor| {
            !app.ui_resource_author.needs_frame()
                && !app.project_controller.has_pending_operation()
                && !app.project_controller.has_pending_author_operation()
                && !app.project_controller.has_pending_publication()
                && app.ui_resource_author.context.is_some_and(|context| {
                    app.ui_resource_author.verified == Some(context)
                        && app.project_controller.ui_resource_author_context_result()
                            == Ok(Some(context))
                })
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if app.project_controller.has_pending_operation()
                || app.project_controller.has_pending_publication()
            {
                settle(app, None);
            }
            pump(app);
            if ready(app) {
                // The final full frame can schedule another form read or consume
                // an independently dispatched publication. Recheck that same
                // complete source instead of returning a previously ready frame.
                pump(app);
                if ready(app) {
                    return;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{}; expected={:?}; current={:?}; publication={}; read={}; submitted={}",
                app.ui_resource_author.status,
                app.ui_resource_author.context,
                app.project_controller.ui_resource_author_context_result(),
                app.project_controller.has_pending_publication(),
                app.ui_resource_author.read.is_some(),
                app.ui_resource_author.submitted.is_some()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn semantic(app: &mut CellEditor, id: WidgetId, action: SemanticsAction) {
        app.declarative
            .runtime_mut()
            .perform_semantics_action(SemanticsActionRequest { target: id, action });
        pump(app);
    }
    fn activate_checked(app: &mut CellEditor, id: WidgetId) {
        let semantics = app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .and_then(|tree| tree.find(id).cloned());
        let window_focused = app.declarative.runtime().scene().is_window_focused();
        let button = app.declarative.runtime().scene().with_widget(id, |widget| {
            let button = widget.as_any().downcast_ref::<Button>().unwrap();
            (button.is_enabled(), widget.bounds())
        });
        assert!(
            button.is_some_and(|(enabled, _)| enabled),
            "button={button:?}, status={}; expected={:?}; current={:?}; snapshot={:?}; pending={}; publication={}; background_reads={}; dirty={}; draft={}; read={}; submitted={}; verified={:?}; can_modify={}; author_pending={}; indices=({:?},{:?},{:?},{:?},{:?}); target={id:?}",
            app.ui_resource_author.status,
            app.ui_resource_author.context,
            app.project_controller.ui_resource_author_context_result(),
            author_snapshot_mark(app),
            app.project_controller.has_pending_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.background_read_in_flight_for_test(),
            app.ui_resource_author.dirty,
            app.ui_resource_author
                .has_unconfirmed_draft(app.declarative.runtime().scene()),
            app.ui_resource_author.read.is_some(),
            app.ui_resource_author.submitted.is_some(),
            app.ui_resource_author.verified,
            app.project_controller.can_modify_project(),
            app.project_controller.has_pending_author_operation(),
            app.ui_resource_author.resource,
            app.ui_resource_author.parent,
            app.ui_resource_author.content,
            app.ui_resource_author.child_slot,
            app.ui_resource_author.local_slot
        );
        app.declarative
            .runtime_mut()
            .perform_semantics_action(SemanticsActionRequest {
                target: id,
                action: SemanticsAction::Activate,
            });
        let frame = app.update(&Default::default(), SIZE);
        assert!(
            frame
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Activated),
            "no Activated action for {id:?}; actions={:?}; button={button:?}; semantics={semantics:?}; window_focused={window_focused}; focused={:?}; status={}",
            frame.actions,
            app.declarative.runtime().scene().focused_widget(),
            app.ui_resource_author.status
        );
        app.process_frame(frame, SIZE);
        eprintln!(
            "resource GUI action {id:?}: {}",
            app.ui_resource_author.status
        );
    }
    fn show(app: &mut CellEditor) {
        pump(app);
        let (already_visible, bounds) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.activity_bar, |widget| {
                let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
                (
                    activity.active_key() == Some("ui-resource-author")
                        && activity.sidebar_visible(),
                    activity
                        .item_bounds_for_key("ui-resource-author")
                        .expect("formal UI resource activity item"),
                )
            })
            .unwrap();
        if !already_visible {
            let mut input = input::UiInputCollector::default();
            input.pointer_moved((bounds.min + bounds.max) * 0.5);
            input.primary_pressed();
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            input.primary_released();
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
        }
        wait(app);
        assert!(
            app.ui_resource_author.verified.is_some(),
            "{}",
            app.ui_resource_author.status
        );
    }
    fn author(app: &CellEditor, asset: db::AssetId) -> cell_project::ProjectAuthorDocument {
        let (session, revision, _) = app.project_controller.application_run_source().unwrap();
        pollster::block_on(session.read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: revision,
                max_bytes: 32 * 1024 * 1024,
            },
            Default::default(),
        ))
        .unwrap()
    }
    fn author_command(
        app: &mut CellEditor,
        asset: db::AssetId,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) {
        let document = author(app, asset);
        let session = app.project_controller.automation_session().unwrap();
        let command = cell_project::ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target,
                operation: key(operation),
                arguments,
                expected_revision: Some(document.document.revision),
                dry_run: false,
            },
        };
        #[cfg(feature = "memory-authoring-test")]
        {
            let generation = app.project_controller.automation_generation();
            let cursor = session.edit_cursor().unwrap();
            let prepared = pollster::block_on(session.prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                command,
                "正式 Session Command 构造资源 GUI 验证夹具".into(),
                document.project_revision,
                cursor,
            ))
            .unwrap();
            let accepted =
                pollster::block_on(session.apply_prepared_session_edit(prepared)).unwrap();
            assert_eq!(
                accepted.status,
                cell_project::ProjectSessionEditStatus::AcceptedInSession,
                "{accepted:?}"
            );
            let outcome = app.project_controller.consume_automation_session_result(
                session.manifest().project_id,
                generation,
                session.clone(),
                accepted,
            );
            settle(app, Some(outcome));
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        {
            let prepared = pollster::block_on(session.prepare_command(
                command,
                "正式 Command 构造资源 GUI 验证夹具".into(),
                document.project_revision,
            ))
            .unwrap();
            let result = pollster::block_on(session.apply_prepared(prepared)).unwrap();
            assert_eq!(
                result.status,
                cell_project::ProjectCommandStatus::Applied,
                "{result:?}"
            );
        }
        let outcome = app.project_controller.ui_refresh();
        settle(app, Some(outcome));
    }
    fn property_field(app: &mut CellEditor, name: &str) -> WidgetId {
        app.ui_resource_author
            .properties
            .as_mut()
            .expect("public constructor inspector")
            .output_mut()
            .id(name)
            .expect("formal inspector field")
    }
    fn select(app: &mut CellEditor, id: WidgetId, index: usize) {
        wait(app);
        semantic(app, id, SemanticsAction::ScrollIntoView);
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .and_then(|tree| tree.find(id).map(|node| node.bounds))
            .expect("selected resource control exposed in the active UI page");
        let mut input = input::UiInputCollector::default();
        input.pointer_moved((bounds.min + bounds.max) * 0.5);
        input.primary_pressed();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.primary_released();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w
                    .as_any()
                    .downcast_ref::<Select>()
                    .unwrap()
                    .is_open())
                .unwrap()
        );
        for key in std::iter::once(input::UiInputKey::Home)
            .chain(std::iter::repeat_n(input::UiInputKey::ArrowDown, index))
            .chain(std::iter::once(input::UiInputKey::Enter))
        {
            input.key_input(key.clone(), true, false);
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            input.key_input(key, false, false);
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
        }
    }
    #[test]
    fn real_resource_form_stages_slot_name_and_inserts_one_instance_through_project_command() {
        let (temp, mut app, _) = fixture();
        let child = create_asset(&mut app, ProjectAssetTemplate::Ui);
        open(&mut app, child);
        let child_panel = {
            let doc = app
                .project_controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap();
            doc.root
        };
        let outcome = app.project_controller.ui_select_node(child_panel);
        app.apply_project_outcome(outcome);
        show(&mut app);
        let session = app.project_controller.automation_session().unwrap();
        let before = author(&app, child);
        let history = session.history_state().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        let cursor_before_declare = session.edit_cursor().unwrap();
        let published_before_declare = before.project_revision;
        let name = app.ui_resource_author.id("resource-slot-name").unwrap();
        semantic(
            &mut app,
            name,
            SemanticsAction::SetValue("CancelledSlot".into()),
        );
        let cancel = app.ui_resource_author.id("resource-cancel").unwrap();
        activate_checked(&mut app, cancel);
        wait(&mut app);
        assert_eq!(author(&app, child), before);
        assert_eq!(session.history_state().unwrap(), history);
        let name = app.ui_resource_author.id("resource-slot-name").unwrap();
        semantic(
            &mut app,
            name,
            SemanticsAction::SetValue("CallerContent".into()),
        );
        assert_eq!(author(&app, child), before);
        assert!(
            app.ui_resource_author
                .has_unconfirmed_draft(app.declarative.runtime().scene())
        );
        let declare = app.ui_resource_author.id("resource-slot-declare").unwrap();
        activate_checked(&mut app, declare);
        wait(&mut app);
        let declared = author(&app, child);
        #[cfg(feature = "memory-authoring-test")]
        {
            assert_eq!(declared.project_revision, published_before_declare);
            assert_eq!(declared.document.revision, before.document.revision + 1);
            let cursor = session.edit_cursor().unwrap();
            assert_eq!(cursor.session, cursor_before_declare.session);
            assert_eq!(cursor.seq, cursor_before_declare.seq + 1);
        }
        let doc = UiProjectAdapter::new()
            .decode_layout(&declared.document.bytes)
            .unwrap();
        assert!(
            doc.public_slots
                .values()
                .any(|s| s.name == "CallerContent" && s.target == child_panel),
            "status={} / slots={:?}",
            app.ui_resource_author.status,
            doc.public_slots
        );
        assert_eq!(
            session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
        semantic(&mut app, declare, SemanticsAction::Activate);
        assert_eq!(author(&app, child), declared);
        // Setup public author declarations through the same exposed command
        // port; later constructor edits are made only through real EUI intents.
        author_command(
            &mut app,
            child,
            blueprint_editor::behavior::behavior_owner_ref(child.into_raw()),
            "behavior.ensure",
            BTreeMap::new(),
        );
        let child_doc = UiProjectAdapter::new()
            .decode_layout(&author(&app, child).document.bytes)
            .unwrap();
        let definition = child_doc
            .attachment
            .as_ref()
            .unwrap()
            .source
            .definition_id();
        author_command(
            &mut app,
            child,
            blueprint_editor::behavior::definition_ref(child.into_raw(), definition),
            "behavior.variable_create",
            BTreeMap::from([
                (key("behavior.name"), SemanticValue::Text("Count".into())),
                (key("behavior.type"), SemanticValue::Text("number".into())),
            ]),
        );
        let child_doc = UiProjectAdapter::new()
            .decode_layout(&author(&app, child).document.bytes)
            .unwrap();
        let variable = child_doc
            .attachment
            .as_ref()
            .unwrap()
            .source
            .inline_definition()
            .unwrap()
            .variables[0]
            .id;
        author_command(
            &mut app,
            child,
            blueprint_editor::behavior::definition_ref(child.into_raw(), definition),
            "behavior.interface_create",
            BTreeMap::from([
                (key("behavior.name"), SemanticValue::Text("Count".into())),
                (key("behavior.kind"), SemanticValue::Text("property".into())),
                (
                    key("behavior.mode"),
                    SemanticValue::Text("read_write".into()),
                ),
                (
                    key("behavior.variable"),
                    SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                        child.into_raw(),
                        definition,
                        "variables",
                        variable,
                    ))),
                ),
            ]),
        );
        let declared = author(&app, child);
        let owner = create_asset(&mut app, ProjectAssetTemplate::Ui);
        open(&mut app, owner);
        let parent = {
            let doc = app
                .project_controller
                .ui_snapshot()
                .unwrap()
                .document
                .as_ref()
                .unwrap();
            doc.root
        };
        let outcome = app.project_controller.ui_select_node(parent);
        app.apply_project_outcome(outcome);
        show(&mut app);
        let original = author(&app, owner);
        let history = session.history_state().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        let cursor_before_create = session.edit_cursor().unwrap();
        let index = app
            .ui_resource_author
            .resources
            .iter()
            .position(|r| r.asset == child)
            .unwrap();
        let choice = app.ui_resource_author.id("resource-choice").unwrap();
        select(&mut app, choice, index);
        assert_eq!(author(&app, owner), original);
        let create = app.ui_resource_author.id("resource-create").unwrap();
        activate_checked(&mut app, create);
        wait(&mut app);
        let after = author(&app, owner);
        #[cfg(feature = "memory-authoring-test")]
        {
            assert_eq!(after.project_revision, original.project_revision);
            assert_eq!(after.document.revision, original.document.revision + 1);
            let cursor = session.edit_cursor().unwrap();
            assert_eq!(cursor.session, cursor_before_create.session);
            assert_eq!(cursor.seq, cursor_before_create.seq + 1);
        }
        let doc = UiProjectAdapter::new()
            .decode_layout(&after.document.bytes)
            .unwrap();
        let instance_node = doc
            .nodes
            .values()
            .find(|n| n.resource_instance.is_some())
            .unwrap()
            .id;
        let instances = doc
            .nodes
            .values()
            .filter_map(|n| n.resource_instance.as_ref())
            .collect::<Vec<_>>();
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].resource.asset, child);
        assert_eq!(
            session.history_state().unwrap().undo_len,
            history.undo_len + 1
        );
        assert!(app.execute_command_id(crate::command::CellEditorCommand::Undo.id()));
        settle(&mut app, None);
        assert_eq!(author(&app, owner).document.bytes, original.document.bytes);
        assert!(app.execute_command_id(crate::command::CellEditorCommand::Redo.id()));
        settle(&mut app, None);
        assert_eq!(author(&app, owner).document.bytes, after.document.bytes);
        let outcome = app.project_controller.ui_select_node(instance_node);
        app.apply_project_outcome(outcome);
        show(&mut app);
        assert_eq!(app.ui_resource_author.exports.len(), 1);
        let field = property_field(&mut app, "slot-value");
        semantic(&mut app, field, SemanticsAction::SetValue("9".into()));
        let constructor_before = author(&app, owner);
        // A simultaneous main-resource draft cannot be silently discarded by
        // confirming a constructor field.
        let resource_name = app.ui_resource_author.id("resource-name").unwrap();
        semantic(
            &mut app,
            resource_name,
            SemanticsAction::SetValue("Unconfirmed name".into()),
        );
        let apply = property_field(&mut app, "slot-apply");
        activate_checked(&mut app, apply);
        assert_eq!(author(&app, owner), constructor_before);
        assert!(
            app.ui_resource_author
                .has_resource_draft(app.declarative.runtime().scene())
        );
        let cancel = app.ui_resource_author.id("resource-cancel").unwrap();
        activate_checked(&mut app, cancel);
        wait(&mut app);
        let field = property_field(&mut app, "slot-value");
        semantic(&mut app, field, SemanticsAction::SetValue("9".into()));
        let apply = property_field(&mut app, "slot-apply");
        activate_checked(&mut app, apply);
        wait(&mut app);
        let property_doc = UiProjectAdapter::new()
            .decode_layout(&author(&app, owner).document.bytes)
            .unwrap();
        assert_eq!(
            property_doc.nodes[&instance_node]
                .resource_instance
                .as_ref()
                .unwrap()
                .properties
                .values()
                .next()
                .unwrap()
                .value,
            blueprint_editor::AuthorValue::Number(9.)
        );
        let reset = property_field(&mut app, "slot-reset");
        activate_checked(&mut app, reset);
        wait(&mut app);
        let property_doc = UiProjectAdapter::new()
            .decode_layout(&author(&app, owner).document.bytes)
            .unwrap();
        assert!(
            property_doc.nodes[&instance_node]
                .resource_instance
                .as_ref()
                .unwrap()
                .properties
                .is_empty()
        );
        let outcome = app
            .project_controller
            .ui_create_widget("Label", Some(parent));
        settle(&mut app, Some(outcome));
        let local = UiProjectAdapter::new()
            .decode_layout(&author(&app, owner).document.bytes)
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "Label")
            .unwrap()
            .id;
        let outcome = app.project_controller.ui_select_node(instance_node);
        app.apply_project_outcome(outcome);
        show(&mut app);
        let index = app
            .ui_resource_author
            .contents
            .iter()
            .position(|entry| entry.0 == local)
            .unwrap();
        let content = app.ui_resource_author.id("resource-content").unwrap();
        select(&mut app, content, index);
        let choice = app.ui_resource_author.id("resource-child-slot").unwrap();
        select(&mut app, choice, 0);
        let attach = app
            .ui_resource_author
            .id("resource-content-attach")
            .unwrap();
        activate_checked(&mut app, attach);
        wait(&mut app);
        let content_doc = UiProjectAdapter::new()
            .decode_layout(&author(&app, owner).document.bytes)
            .unwrap();
        assert_eq!(content_doc.parent_of(local), Some(instance_node));
        assert!(
            content_doc.nodes[&instance_node]
                .children
                .iter()
                .any(|edge| edge.child == local && edge.public_slot.is_some())
        );
        let index = app
            .ui_resource_author
            .contents
            .iter()
            .position(|entry| entry.0 == local)
            .unwrap();
        let content = app.ui_resource_author.id("resource-content").unwrap();
        select(&mut app, content, index);
        let index = app
            .ui_resource_author
            .parents
            .iter()
            .position(|entry| entry.0 == parent)
            .unwrap();
        let target = app.ui_resource_author.id("resource-parent").unwrap();
        select(&mut app, target, index);
        let detach = app
            .ui_resource_author
            .id("resource-content-detach")
            .unwrap();
        activate_checked(&mut app, detach);
        wait(&mut app);
        let after = author(&app, owner);
        let content_doc = UiProjectAdapter::new()
            .decode_layout(&after.document.bytes)
            .unwrap();
        assert_eq!(content_doc.parent_of(local), Some(parent));
        let outcome = app.project_controller.save_project();
        settle(&mut app, Some(outcome));
        drop(session);
        drop(app);
        let mut reopened = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        reopened
            .project_controller
            .set_user_state_root_for_test(temp.path().join("user-state"));
        let outcome =
            reopened
                .project_controller
                .open_project(crate::command::ProjectSelection::NativePath(
                    temp.path()
                        .join("blueprint.cell")
                        .to_string_lossy()
                        .into_owned(),
                ));
        settle(&mut reopened, Some(outcome));
        open(&mut reopened, owner);
        assert_eq!(
            author(&reopened, owner).document.bytes,
            after.document.bytes
        );
        open(&mut reopened, child);
        assert_eq!(
            author(&reopened, child).document.bytes,
            declared.document.bytes
        );
    }
    /// Faults are denials at the real authority transport. Every successful query,
    /// adapter and command delegates to the original Core/Principal, and this one
    /// wrapper identity is installed before creating or reading the UI resource.
    mod busy_qualification_tests {
        use super::*;
        use cell_project::*;
        use cell_storage::OperationContext;
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        };
        struct ResourceGate {
            inner: ProjectSessionHandle,
            foreground: std::thread::ThreadId,
            busy: AtomicBool,
            injected: AtomicUsize,
            commands: AtomicUsize,
            after_reply: AtomicBool,
            reply_release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
            reply_ready: AtomicBool,
            phase: Mutex<&'static str>,
        }
        impl ResourceGate {
            fn note_call(&self, name: &str) {
                if matches!(
                    name,
                    "execute_command_at_revision"
                        | "accept_session_edit"
                        | "prepare_session_edit"
                        | "apply_prepared_session_edit"
                        | "prepare_command"
                        | "apply_prepared"
                        | "execute_command"
                        | "save_all_session_edits"
                        | "save_all_session_edits_with_history"
                        | "save_document_session_edits"
                ) {
                    self.commands.fetch_add(1, Ordering::SeqCst);
                }
            }
            fn arm(&self, phase: &'static str) {
                *self.phase.lock().unwrap() = phase;
                self.busy.store(true, Ordering::Release);
            }
        }
        macro_rules! forward {
        ($(
            $(#[$attribute:meta])*
            fn $name:ident $(<$generic:lifetime>)? (
                &$($borrow:lifetime)? self $(, $argument:ident: $type:ty)* $(,)?
            ) -> $result:ty;
        )*) => {
            $(
                $(#[$attribute])*
                fn $name $(<$generic>)? (
                    &$($borrow)? self $(, $argument: $type)*
                ) -> $result {
                    self.note_call(stringify!($name));
                    self.inner.$name($($argument),*)
                }
            )*
        };
    }

        impl ProjectSessionQueryPort for ResourceGate {
            forward! {
                fn supports_local_paths(&self) -> bool;
                fn query_local_project_root(&self,project:db::ProjectId,revision:ProjectRevision)->ProjectSessionFuture<'_,std::path::PathBuf>;
                fn prepared_command_outcome<'a>(&'a self,ticket:&'a ProjectPreparedOutcomeTicket)->ProjectSessionFuture<'a,ProjectPreparedCommandOutcome>;
                fn has_unsaved_author_changes(&self)->Result<bool,ProjectSessionPortError>;
                fn read_asset_metadata_batch(&self,project:db::ProjectId,assets:Vec<db::AssetId>,revision:ProjectRevision)->ProjectSessionFuture<'_,Vec<AuthorizedAssetEntry>>;
                fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError>;
                #[cfg(feature = "memory-authoring-test")]
                fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError>;
                #[cfg(feature = "memory-authoring-test")]
                fn session_is_fully_published(&self, project: db::ProjectId, cursor: ProjectEditCursor) -> Result<bool, ProjectSessionPortError>;
                #[cfg(feature = "memory-authoring-test")]
                fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>>;
                #[cfg(feature = "memory-authoring-test")]
                fn reconcile_session_recovery(&self, request: cell_project::session_recovery::RecoveryReconciliationRequest) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
                fn resource_package_companions(&self, assets: &[db::AssetId], revision: ProjectRevision) -> Result<Vec<db::AssetId>, ProjectSessionPortError>;
                fn read_saved_author_document(&self, request: ProjectSavedAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument>;
                fn saved_publication_snapshot(&self, project: db::ProjectId, expected: ProjectRevision) -> ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot>;
                fn read_saved_publication_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
                fn read_resource_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
                fn read_asset_metadata(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision) -> ProjectSessionFuture<'_, AuthorizedAssetEntry>;
                fn query_assets(&self, request: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage>;
                fn query_entrypoint(&self, query: ProjectEntrypointQuery) -> ProjectSessionFuture<'_, ProjectEntrypointView>;
                fn manifest(&self) -> &db::ProjectManifest;
                fn query_project_settings(&self, query: ProjectSettingsQuery) -> ProjectSessionFuture<'_, ProjectSettingsView>;
                fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError>;
                fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
                fn current_browser_snapshot(&self, location: Option<&ProjectEntryRef>) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
                fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;
                fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError>;
            }

            fn authorize_asset_views(
                &self,
                project: db::ProjectId,
                assets: &[db::AssetId],
                revision: ProjectRevision,
            ) -> Result<(), ProjectSessionPortError> {
                if std::thread::current().id() == self.foreground
                    && self.busy.swap(false, Ordering::AcqRel)
                {
                    self.injected.fetch_add(1, Ordering::SeqCst);
                    eprintln!(
                        "UI_RESOURCE_BUSY_INJECT operation=authorize_asset_views phase={} project={project} assets={assets:?} revision={revision:?}",
                        *self.phase.lock().unwrap()
                    );
                    return Err(ProjectSessionPortError::new(
                        ProjectSessionErrorCode::Busy,
                        "controlled resource qualification",
                        "one real-authority transport query is temporarily unavailable",
                    ));
                }
                self.inner.authorize_asset_views(project, assets, revision)
            }
            fn query_domain(
                &self,
                request: ProjectDomainQuery,
            ) -> ProjectSessionFuture<'_, ProjectDomainView> {
                let future = self.inner.query_domain(request);
                Box::pin(async move {
                    let reply = future.await;
                    if reply.is_ok() && self.after_reply.swap(false, Ordering::AcqRel) {
                        self.arm("contract reply");
                        let release = self.reply_release.lock().unwrap().take();
                        self.reply_ready.store(true, Ordering::Release);
                        if let Some(release) = release {
                            if release
                                .recv_timeout(std::time::Duration::from_secs(30))
                                .is_err()
                            {
                                return Err(ProjectSessionPortError::new(
                                    ProjectSessionErrorCode::Cancelled,
                                    "controlled contract delivery",
                                    "diagnostic gate was not released",
                                ));
                            }
                        }
                    }
                    reply
                })
            }
            #[cfg(feature = "memory-authoring-test")]
            fn session_author_image(
                &self,
                project: db::ProjectId,
                asset: db::AssetId,
                revision: ProjectRevision,
                cursor: ProjectEditCursor,
                max_bytes: u64,
            ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
                self.inner
                    .session_author_image(project, asset, revision, cursor, max_bytes)
            }
            fn read_author_document(
                &self,
                request: ProjectAuthorDocumentRequest,
                context: OperationContext,
            ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
                self.inner.read_author_document(request, context)
            }
        }

        impl ProjectSessionAdapterPort for ResourceGate {
            forward! {
                fn configure_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
                fn register_entrypoint_policy(&self, policy: ProjectEntrypointPolicy) -> Result<(), ProjectSessionPortError>;
                fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
                fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
                fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
            }
        }

        impl ProjectSessionCommandPort for ResourceGate {
            #[cfg(feature = "memory-authoring-test")]
            fn save_document_session_edits(
                &self,
                id: ProjectCommandId,
                asset: db::AssetId,
                label: String,
                revision: ProjectRevision,
                cursor: ProjectEditCursor,
            ) -> ProjectSessionFuture<'_, ProjectSessionSaveResult> {
                self.note_call("save_document_session_edits");
                self.inner
                    .save_document_session_edits(id, asset, label, revision, cursor)
            }
            forward! {
                #[cfg(feature="memory-authoring-test")]
                fn prepare_session_edit(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionEdit>;
                #[cfg(feature="memory-authoring-test")]
                fn apply_prepared_session_edit(&self,plan:ProjectPreparedSessionEdit)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
                #[cfg(feature="memory-authoring-test")]
                fn prepare_session_save(&self,id:ProjectCommandId,asset:Option<db::AssetId>,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
                #[cfg(feature="memory-authoring-test")]
                fn prepare_session_save_scoped(&self,id:ProjectCommandId,scope:ProjectSessionSaveScope,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
                #[cfg(feature="memory-authoring-test")]
                fn save_settings_session_edits(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
                #[cfg(feature="memory-authoring-test")]
                fn apply_prepared_session_save(&self,plan:ProjectPreparedSessionSave)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
                #[cfg(feature="memory-authoring-test")]
                fn save_all_session_edits_with_history(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor,history:ProjectSessionSaveHistory)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
                fn retire_import_if_not_published<'a>(&'a self,run:&'a ImportRun,context:OperationContext)->ProjectSessionFuture<'a,bool>;
                fn execute_command_at_revision(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectCommandResult>;
                #[cfg(feature = "memory-authoring-test")]
                fn accept_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
                #[cfg(feature = "memory-authoring-test")]
                fn accept_prepared_session_edit(&self, plan: ProjectPreparedCommand, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
                #[cfg(feature = "memory-authoring-test")]
                fn save_all_session_edits(&self, id: ProjectCommandId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
                #[cfg(feature = "memory-authoring-test")]
                fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64>;
                #[cfg(feature = "memory-authoring-test")]
                fn restore_session_recovery(&self, paths: Vec<cell_storage::VirtualPath>) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
                fn begin_import(&self, budget: ImportBudget, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ImportRun>;
                fn stage_import_blob<'a>(&'a self, run: &'a ImportRun, bytes: &'a [u8], context: OperationContext) -> ProjectSessionFuture<'a, StagedBlob>;
                fn seal_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, SealedImport>;
                fn cancel_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, ()>;
                fn prepare_import_graph(&self, seal: SealedImport, graph: ImportCandidateGraph, destination: ProjectEntryRef, label: String, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
                fn prepare_command(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
                fn apply_prepared(&self, plan: ProjectPreparedCommand) -> ProjectSessionFuture<'_, ProjectCommandResult>;
                fn execute_command<'a>(&'a self, command: ProjectCommand, label: String) -> ProjectSessionFuture<'a, ProjectCommandResult>;
            }
        }

        impl ProjectSessionExternalPort for ResourceGate {
            forward! {
                fn poll_external_changes(&self) -> Result<ProjectSessionExternalState, ProjectSessionPortError>;
                fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, ExternalChangePlan>;
                fn apply_external_changes(&self, plan: ExternalChangePlan, resolutions: BTreeMap<String, ExternalChangeResolution>) -> ProjectSessionFuture<'_, ProjectCommandResult>;
                fn recover_failed_publication_and_reset_history(&self,revision:ProjectRevision)->ProjectSessionFuture<'_,()>;
                fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
            }
        }
        struct GateProvider {
            inner: DesktopProjectStoreProvider,
            foreground: std::thread::ThreadId,
            sessions: Mutex<Vec<Arc<ResourceGate>>>,
        }
        impl GateProvider {
            fn wrap(&self, inner: ProjectSessionHandle) -> ProjectSessionHandle {
                let mut sessions = self.sessions.lock().unwrap();
                if let Some(existing) = sessions
                    .iter()
                    .find(|gate| ProjectSessionHandle::ptr_eq(&gate.inner, &inner))
                {
                    return existing.clone();
                }
                let gate = Arc::new(ResourceGate {
                    inner,
                    foreground: self.foreground,
                    busy: AtomicBool::new(false),
                    injected: AtomicUsize::new(0),
                    commands: AtomicUsize::new(0),
                    after_reply: AtomicBool::new(false),
                    reply_release: Mutex::new(None),
                    reply_ready: AtomicBool::new(false),
                    phase: Mutex::new("disarmed"),
                });
                sessions.push(gate.clone());
                gate
            }
        }
        impl ProjectStoreProvider for GateProvider {
            fn capabilities(&self) -> ProjectStoreCapabilities {
                self.inner.capabilities()
            }
            fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
                self.inner.list_projects()
            }
            fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
                self.inner.list_recent_projects()
            }
            fn remember_recent_project(
                &self,
                record: ProjectStoreRecord,
            ) -> ProjectStoreFuture<'_, ()> {
                self.inner.remember_recent_project(record)
            }
            fn create_project(
                &self,
                request: ProjectCreateRequest,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async move {
                    self.inner
                        .create_project(request)
                        .await
                        .map(|session| self.wrap(session))
                })
            }
            fn import_project(
                &self,
                request: ProjectImportRequest,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async move {
                    self.inner
                        .import_project(request)
                        .await
                        .map(|session| self.wrap(session))
                })
            }
            fn open_project(
                &self,
                locator: ProjectLocator,
                mode: ProjectAccessMode,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async move {
                    self.inner
                        .open_project(locator, mode)
                        .await
                        .map(|session| self.wrap(session))
                })
            }
            fn open_project_with_read_admission(
                &self,
                locator: ProjectLocator,
                mode: ProjectAccessMode,
                admission: Option<ProjectReadAdmissionHandle>,
            ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError>
            {
                let future = self
                    .inner
                    .open_project_with_read_admission(locator, mode, admission)?;
                Ok(Box::pin(async move {
                    future.await.map(|session| self.wrap(session))
                }))
            }
            fn open_project_readonly_recovery(
                &self,
                locator: ProjectLocator,
                project: db::ProjectId,
            ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
                Box::pin(async move {
                    self.inner
                        .open_project_readonly_recovery(locator, project)
                        .await
                        .map(|session| self.wrap(session))
                })
            }
            fn delete_project(&self, locator: ProjectLocator) -> ProjectStoreFuture<'_, ()> {
                self.inner.delete_project(locator)
            }
            fn read_user_state(
                &self,
                project: db::ProjectId,
                key: &str,
            ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
                self.inner.read_user_state(project, key)
            }
            fn write_user_state(
                &self,
                project: db::ProjectId,
                key: &str,
                bytes: Vec<u8>,
            ) -> ProjectStoreFuture<'_, ()> {
                self.inner.write_user_state(project, key, bytes)
            }
        }
        fn fixture_with_gate() -> (
            tempfile::TempDir,
            CellEditor,
            db::AssetId,
            Arc<ResourceGate>,
        ) {
            let temporary = tempfile::tempdir().unwrap();
            let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
                PlatformKind::Windows,
            ));
            let provider = Arc::new(GateProvider {
                inner: DesktopProjectStoreProvider::with_user_state_root(
                    temporary.path().join("user-state"),
                ),
                foreground: std::thread::current().id(),
                sessions: Mutex::new(Vec::new()),
            });
            crate::project_controller::tests::install_store_provider_for_ui_test(
                &mut app.project_controller,
                provider.clone(),
            );
            let created = app.project_controller.create_project(
                crate::command::ProjectSelection::NativePath(
                    temporary
                        .path()
                        .join("resource-gate.cell")
                        .to_string_lossy()
                        .into_owned(),
                ),
            );
            settle(&mut app, Some(created));
            let gate = {
                let sessions = provider.sessions.lock().unwrap();
                assert_eq!(
                    sessions.len(),
                    1,
                    "the store returns one stable wrapper for the real Core"
                );
                sessions[0].clone()
            };
            let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
            open(&mut app, asset);
            show(&mut app);
            let saved = app.project_controller.save_project();
            settle(&mut app, Some(saved));
            wait(&mut app);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while app
                .project_controller
                .background_poll_observation_for_test()
                .blocks_author_boundary()
            {
                pump(&mut app);
                // The real App gates its idle cache lane on a GPU host. This
                // source-only fixture services the existing metadata/cache lookup
                // entry explicitly; it does not generate a thumbnail or skip IO.
                app.project_controller
                    .request_asset_thumbnail_cache_lookup();
                assert!(
                    std::time::Instant::now() < deadline,
                    "fixture setup must drain real source work: {}",
                    app.project_controller.source_busy_observation_for_test()
                );
                std::thread::yield_now();
            }
            wait(&mut app);
            (temporary, app, asset, gate)
        }
        fn enabled(app: &CellEditor, key: &str) -> bool {
            let id = app.ui_resource_author.id(key).unwrap();
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Button>()
                        .unwrap()
                        .is_enabled()
                })
                .unwrap()
        }
        fn capture_real_dock_selection(
            app: &mut CellEditor,
        ) -> (UiAction, input::UiInputCollector) {
            let id = app.ui_resource_author.id("resource-dock").unwrap();
            semantic(app, id, SemanticsAction::ScrollIntoView);
            let bounds = app
                .declarative
                .runtime()
                .scene()
                .semantics_tree()
                .and_then(|tree| tree.find(id).map(|node| node.bounds))
                .expect("the visible resource Select has canonical screen bounds");
            let mut input = input::UiInputCollector::default();
            input.pointer_moved((bounds.min + bounds.max) * 0.5);
            input.primary_pressed();
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            input.primary_released();
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            assert!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(id, |widget| widget
                        .as_any()
                        .downcast_ref::<Select>()
                        .unwrap()
                        .is_open())
                    .unwrap(),
                "actual pointer must open the resource Select"
            );
            for key in [input::UiInputKey::Home, input::UiInputKey::Enter] {
                for pressed in [true, false] {
                    input.key_input(key.clone(), pressed, false);
                    let mut frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
                    if let Some(action) = frame
                        .actions
                        .iter()
                        .find(|action| {
                            action.source == id && action.kind == UiActionKind::SelectionChanged
                        })
                        .cloned()
                    {
                        // Keep normal frame work; consume this actual EUI semantic
                        // action once below, under one precise transport denial.
                        frame.actions.retain(|action| {
                            !(action.source == id && action.kind == UiActionKind::SelectionChanged)
                        });
                        app.process_frame(frame, SIZE);
                        if pressed {
                            input.key_input(key.clone(), false, false);
                        }
                        return (action, input);
                    }
                    app.process_frame(frame, SIZE);
                }
            }
            panic!("real Select did not produce its SelectionChanged action");
        }
        #[test]
        fn one_busy_ready_query_disables_then_recovers_without_retiring_author_source() {
            let (_temporary, mut app, asset, gate) = fixture_with_gate();
            let context = app.ui_resource_author.context.unwrap();
            let before = author(&app, asset);
            let history = gate.inner.history_state().unwrap();
            let cursor = gate.inner.author_cursor().unwrap();
            let commands = gate.commands.load(Ordering::SeqCst);
            assert!(enabled(&app, "resource-slot-declare"));
            gate.arm("ready editable");
            app.sync_ui_resource_form();
            assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
            assert!(!enabled(&app, "resource-slot-declare"));
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert_eq!(app.ui_resource_author.verified, Some(context));
            wait(&mut app);
            assert!(enabled(&app, "resource-slot-declare"));
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert_eq!(author(&app, asset), before);
            assert_eq!(gate.inner.history_state().unwrap(), history);
            assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
            assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
            eprintln!(
                "UI_RESOURCE_BUSY_PHASE ready recovered=true context={context:?} status={}",
                app.ui_resource_author.status
            );
        }
        #[test]
        fn one_busy_selection_guard_records_actual_choice_and_recovers_same_authority() {
            let (_temporary, mut app, asset, gate) = fixture_with_gate();
            let context = app.ui_resource_author.context.unwrap();
            let before = author(&app, asset);
            let history = gate.inner.history_state().unwrap();
            let cursor = gate.inner.author_cursor().unwrap();
            let commands = gate.commands.load(Ordering::SeqCst);
            let original = app.ui_resource_author.dock;
            let (action, mut input) = capture_real_dock_selection(&mut app);
            gate.arm("SelectionChanged");
            assert!(app.handle_ui_resource_author_action(&action));
            assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
            let after = app.ui_resource_author.dock;
            let status = app.ui_resource_author.status.clone();
            assert_eq!(
                after, original,
                "a rejected selection must not silently stage or replay the offered value"
            );
            assert_eq!(status, "来源暂时忙，请稍后重试本次选择");
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert_eq!(app.ui_resource_author.verified, Some(context));
            wait(&mut app);
            assert!(enabled(&app, "resource-slot-declare"));
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert_eq!(author(&app, asset), before);
            assert_eq!(gate.inner.history_state().unwrap(), history);
            assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
            assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
            eprintln!(
                "UI_RESOURCE_BUSY_PHASE selection before={original} offered={:?} after={after} recovered=true rejected_status={status:?} current_status={:?} context={context:?}",
                action.value, app.ui_resource_author.status
            );
        }
        #[test]
        fn one_busy_contract_reply_qualification_preserves_read_and_completes_same_source() {
            let (_temporary, mut app, asset, gate) = fixture_with_gate();
            let before = author(&app, asset);
            let history = gate.inner.history_state().unwrap();
            let cursor = gate.inner.author_cursor().unwrap();
            let commands = gate.commands.load(Ordering::SeqCst);
            let (release, released) = std::sync::mpsc::channel();
            *gate.reply_release.lock().unwrap() = Some(released);
            gate.after_reply.store(true, Ordering::Release);
            app.refresh_ui_resource_author().unwrap();
            let context = app.ui_resource_author.context.unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !gate.reply_ready.load(Ordering::Acquire) {
                app.poll_ui_resource_author();
                assert!(
                    std::time::Instant::now() < deadline,
                    "real contract reply not delivered"
                );
                std::thread::yield_now();
            }
            app.poll_ui_resource_author();
            assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert!(app.ui_resource_author.read.is_some());
            release.send(()).unwrap();
            wait(&mut app);
            assert_eq!(app.ui_resource_author.context, Some(context));
            assert_eq!(app.ui_resource_author.verified, Some(context));
            assert!(enabled(&app, "resource-slot-declare"));
            assert_eq!(author(&app, asset), before);
            assert_eq!(gate.inner.history_state().unwrap(), history);
            assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
            assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
            eprintln!(
                "UI_RESOURCE_BUSY_PHASE contract recovered=true context={context:?} status={}",
                app.ui_resource_author.status
            );
        }
    }
}

#[cfg(test)]
#[path = "ui_constructor_contract_tests.rs"]
mod constructor_contract_tests;
