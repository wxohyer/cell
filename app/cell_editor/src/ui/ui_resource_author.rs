//! UI 资源编辑面板门面：定义状态机、导出/槽位记录与契约辅助函数，并聚合读取同步与提交交互子模块。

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
        UiSlotLayout::Canvas => StoredSlot::Canvas {
            x: 0.,
            y: 0.,
            width: ui_editor::layout_document::StoredLength::Auto,
            height: ui_editor::layout_document::StoredLength::Auto,
            z_index: 0,
        },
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

#[path = "ui_resource_author/read_and_sync.rs"]
mod read_and_sync;
#[path = "ui_resource_author/submit_and_actions.rs"]
mod submit_and_actions;

#[cfg(test)]
#[path = "ui_resource_author/tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "ui_resource_author/actual_command_tests.rs"]
mod actual_command_tests;

#[cfg(test)]
#[path = "ui_constructor_contract_tests.rs"]
mod constructor_contract_tests;
