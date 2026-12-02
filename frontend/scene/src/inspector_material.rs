//! 材质槽的展示身份；Host 提供已授权选项并执行提交。
use std::sync::Arc;

use cell_3d::{
    asset::AssetRef,
    document::SceneEntityId,
    projection::{MaterialBindingSource, ResolvedMaterialBinding},
};
use db::{AssetId, AssetRevisionId, ProjectId};
use editor_ui_shared::{ParsedTemplate, TemplateInstance, inspector::RowKey};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use eui_components::inspector::{InspectorPanel, InspectorRow, register_row_factory};
use scene_editor::SceneResourceSnapshot;
use scene_editor::{SceneMaterialTarget, SceneMaterialValue};

use crate::inspector_transform::SceneInspectorVersion;

thread_local! {
    static BINDING_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "material-binding", 1,
        include_str!("../ui/material_binding.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Scene material binding template");
}

type BindingTarget = (ProjectId, AssetId, SceneMaterialTarget);

/// 当前材质槽的一组保留字段。键使用完整作者目标；
/// 修订与展示代际属于编辑租约，不触发 Widget 重建。
pub struct MaterialBindingRows {
    container: WidgetId,
    rows: InspectorPanel<RowKey<BindingTarget>, TemplateInstance>,
    selected: Option<RowKey<BindingTarget>>,
    ids: Option<MaterialRowIds>,
}

#[derive(Clone, Copy)]
/// 当前材质槽字段行的控件句柄，用于更新资源、pin 与来源状态。
struct MaterialRowIds {
    material: WidgetId,
    pin: WidgetId,
    pin_status: WidgetId,
    inherited: WidgetId,
    effective: WidgetId,
}

impl MaterialBindingRows {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let container =
            output
                .id("scene-material-binding-rows")
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "MaterialBindingRows".into(),
                    message: "missing material binding container".into(),
                })?;
        Ok(Self {
            container,
            rows: InspectorPanel::new(container),
            selected: None,
            ids: None,
        })
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.rows
            .rows_mut()
            .map(TemplateInstance::output_mut)
            .collect()
    }

    pub fn label_ids(&self) -> Option<(WidgetId, WidgetId)> {
        let ids = self.ids?;
        Some((ids.inherited, ids.effective))
    }

    pub fn pin_status_id(&self) -> Option<WidgetId> {
        Some(self.ids?.pin_status)
    }

    pub fn control_ids(&self) -> Option<(WidgetId, WidgetId)> {
        let ids = self.ids?;
        Some((ids.material, ids.pin))
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        presented: Option<&MaterialPresentation>,
        changed: bool,
        text: &MaterialTextSummary,
    ) -> Result<(), DeclarativeError> {
        let desired = presented.and_then(|presentation| {
            presentation.selected().map(|slot| {
                RowKey::new(
                    self.container,
                    [(
                        presentation.context.version.0,
                        presentation.context.version.1,
                        slot.target.clone(),
                    )],
                    "material.binding",
                    "material-binding-v1",
                )
            })
        });
        let handoff_focus =
            self.selected
                .as_ref()
                .zip(desired.as_ref())
                .is_some_and(|(before, after)| {
                    before != after
                        && before
                            .targets
                            .first()
                            .zip(after.targets.first())
                            .is_some_and(|(old, new)| old.0 == new.0 && old.1 == new.1)
                        && self.ids.is_some_and(|ids| {
                            ui.runtime().scene().focused_widget() == Some(ids.material)
                        })
                });
        let theme = ui.theme();
        self.rows.reconcile(
            ui.runtime_mut().scene_mut(),
            &desired.iter().cloned().collect::<Vec<_>>(),
            |_| {
                let mut factories = eui::WidgetFactoryRegistry::new();
                register_row_factory(&mut factories)?;
                let mut template =
                    BINDING_TEMPLATE.with(|parsed| parsed.instantiate(&factories, &theme))?;
                Ok(InspectorRow::new(
                    template.take_root(),
                    Vec::new(),
                    template,
                ))
            },
        )?;
        self.selected = desired;
        self.ids = self
            .selected
            .as_ref()
            .and_then(|key| self.rows.row(key))
            .and_then(|row| {
                Some(MaterialRowIds {
                    material: row.id("scene-material-select")?,
                    pin: row.id("scene-material-pin")?,
                    pin_status: row.id("scene-material-pin-status")?,
                    inherited: row.id("scene-material-inherited")?,
                    effective: row.id("scene-material-effective")?,
                })
            });
        if handoff_focus && let Some(ids) = self.ids {
            ui.runtime_mut().scene_mut().request_focus(ids.material);
        }
        if let Some(ids) = self.ids {
            let (presentation, slot) = presented
                .and_then(|presentation| presentation.selected().map(|slot| (presentation, slot)))
                .expect("mounted material binding row has a selected slot");
            let editing = presentation.context.enabled;
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(ids.material, |widget| {
                    let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                    if changed {
                        select.set_enabled(false);
                        let mut options = vec![
                            eui::SelectOption::new(presentation.key("inherit"), "继承"),
                            eui::SelectOption::new(presentation.key("none"), "无材质"),
                        ];
                        options.extend(presentation.context.options.iter().map(
                            |(asset, name, _)| {
                                eui::SelectOption::new(presentation.key(&asset.to_string()), name)
                            },
                        ));
                        select.set_option_items(options);
                    }
                    let key = presentation.key(&match slot.value {
                        SceneMaterialValue::Inherit => "inherit".into(),
                        SceneMaterialValue::None => "none".into(),
                        SceneMaterialValue::Material(reference) => reference.asset.to_string(),
                    });
                    select.set_value(Some(&key));
                    select.set_enabled(editing);
                });
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(ids.pin, |widget| {
                    let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                    if changed {
                        checkbox.set_enabled(false);
                    }
                    checkbox.set_checked(matches!(slot.value, SceneMaterialValue::Material(reference) if reference.revision.is_some()));
                    checkbox.set_enabled(editing && matches!(slot.value, SceneMaterialValue::Material(_)));
                });
            for (id, value) in [
                (ids.pin_status, &text.pin),
                (ids.inherited, &text.inherited),
                (ids.effective, &text.effective),
            ] {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .expect("material summary label")
                            .set_text(value);
                    });
            }
        }
        Ok(())
    }
}

pub type MaterialOption = (AssetId, String, AssetRevisionId);

#[derive(Clone, Debug, PartialEq, Eq)]
/// 一个精确材质目标的标签、解析绑定及作者值，供组件独立展示。
pub struct MaterialSlot {
    pub target: SceneMaterialTarget,
    pub label: String,
    pub binding: ResolvedMaterialBinding,
    pub value: SceneMaterialValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// 当前版本与实体的只读材质槽、选择和授权目录，作为面板同步基线。
pub struct MaterialContext {
    pub version: SceneInspectorVersion,
    pub entity: Option<SceneEntityId>,
    pub slots: Arc<[MaterialSlot]>,
    pub selected: Option<usize>,
    pub options: Arc<[MaterialOption]>,

    pub enabled: bool,
}

/// 按作者版本和实体保留的材质槽/目录投影，避免逐帧重复查询构造。
pub struct MaterialCache {
    pub version: SceneInspectorVersion,
    pub entity: Option<SceneEntityId>,
    pub slots: Arc<[MaterialSlot]>,
    pub options: Arc<[MaterialOption]>,
}

/// 材质属性面板的临时选择与展示状态；Host 按需提供授权选项，
/// 此状态不拥有材质资产。
#[derive(Default)]
pub struct MaterialEditState {
    owner: Option<(db::ProjectId, AssetId, Option<SceneEntityId>)>,
    selected_target: Option<SceneMaterialTarget>,
    cache: Option<MaterialCache>,
    presented: Option<Arc<MaterialPresentation>>,
    frame: Option<Arc<MaterialPresentation>>,
    generation: u64,
    gesture_blocked: bool,
}

#[derive(Clone, Copy)]
/// 一次材质交互涉及的槽、材质和 pin 控件身份。
pub struct MaterialControlIds {
    pub slot: WidgetId,
    pub material: Option<WidgetId>,
    pub pin: Option<WidgetId>,
}

#[derive(Clone, Copy)]
/// 材质动作的当前版本、选择和可编辑性门禁，防止旧视图输入越权。
pub struct MaterialActionGate {
    pub version: Option<SceneInspectorVersion>,
    pub selected_entity: Option<SceneEntityId>,
    pub active_asset: Option<AssetId>,
    pub editor_active: bool,
    pub has_scene_error: bool,
    pub edit_ready: bool,
    pub preview_blocked: bool,
    pub cancelled: bool,
}

pub enum MaterialDecision {
    Rejected,
    SelectedSlot,
    Unchanged,
    SetBinding(SceneMaterialTarget, SceneMaterialValue),
}

/// 材质面板的来源、有效值、继承、pin 与空状态说明文字。
#[derive(Clone, PartialEq, Eq)]
pub struct MaterialTextSummary {
    pub state: String,
    pub effective: String,
    pub inherited: String,
    pub pin: String,
    pub empty: String,
}

/// 生成材质说明所需的作者/预览可用状态，不携带写入权限凭据。
#[derive(Clone, Copy)]
pub struct MaterialTextStatus<'a> {
    pub preview_blocked: bool,
    pub author_pending: bool,
    pub has_snapshot: bool,
    pub writable: bool,
    pub entity: Option<SceneEntityId>,
    pub failure: Option<&'a str>,
}

#[derive(Clone, Copy)]
/// 材质面板固定 Tab、槽与状态字段的挂载身份。
pub struct MaterialWidgetIds {
    pub tabs: WidgetId,
    pub slot: WidgetId,
    pub state: WidgetId,
    pub empty: WidgetId,
    pub extent: WidgetId,
}

impl MaterialWidgetIds {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "MaterialWidgetIds".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            tabs: id("scene-material-tabs")?,
            slot: id("scene-material-slot")?,
            state: id("scene-material-state")?,
            empty: id("scene-material-empty")?,
            extent: id("scene-material-extent")?,
        })
    }

    pub fn action_ids(self, dynamic: Option<(WidgetId, WidgetId)>) -> MaterialControlIds {
        MaterialControlIds {
            slot: self.slot,
            material: dynamic.map(|ids| ids.0),
            pin: dynamic.map(|ids| ids.1),
        }
    }
}

pub(super) fn sync_material_widgets(
    ui: &mut DeclarativeUi,
    ids: MaterialWidgetIds,
    presented: Option<&MaterialPresentation>,
    changed: bool,
    text: &MaterialTextSummary,
) {
    let slot = presented.and_then(MaterialPresentation::selected);
    let enabled = presented.is_some_and(|presentation| presentation.context.enabled);
    let editing = enabled && slot.is_some();
    let mode = if slot.is_some() { "binding" } else { "empty" };
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(ids.tabs, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::TabView>()
                .unwrap()
                .set_active_key(mode);
        });
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(ids.slot, |widget| {
            let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
            if changed {
                // 安装另一组槽身份前先退役已打开的弹出菜单。
                select.set_enabled(false);
                select.set_option_items(
                    presented
                        .map(|presentation| {
                            presentation
                                .context
                                .slots
                                .iter()
                                .map(|slot| {
                                    eui::SelectOption::new(presentation.slot_key(slot), &slot.label)
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                );
            }
            select.set_value(
                presented
                    .zip(slot)
                    .map(|(presentation, slot)| presentation.slot_key(slot))
                    .as_deref(),
            );
            select.set_enabled(editing);
        });
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(ids.extent, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::SizeBox>()
                .unwrap()
                .set_height(Some(match mode {
                    "binding" => 250.,
                    _ => 32.,
                }));
        });
    for (id, value) in [(ids.state, &text.state), (ids.empty, &text.empty)] {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(value);
            });
    }
}

impl MaterialTextSummary {
    pub fn from_presentation(
        presented: Option<&MaterialPresentation>,
        status: MaterialTextStatus<'_>,
    ) -> Self {
        let slot = presented.and_then(MaterialPresentation::selected);
        let state = if status.preview_blocked {
            "预览未更新 · 材质暂不可修改".into()
        } else if status.author_pending {
            "正在处理 · 请稍候".into()
        } else if status.has_snapshot && !status.writable {
            "只读 · 材质不可修改".into()
        } else {
            slot.map_or_else(String::new, |slot| {
                if matches!(slot.target, SceneMaterialTarget::Generated { .. }) {
                    return if slot.binding.effective.is_some() {
                        "surface 材质 · 当前参数组件".into()
                    } else {
                        "内置中性默认表面".into()
                    };
                }
                match slot.binding.source {
                    MaterialBindingSource::Model => "继承 Model 默认材质",
                    MaterialBindingSource::Renderer
                        if matches!(slot.target, SceneMaterialTarget::Prefab { .. }) =>
                    {
                        "继承 Definition 材质"
                    }
                    MaterialBindingSource::Renderer => "Renderer 覆盖 · 当前对象",
                    MaterialBindingSource::Instance => "实例覆盖 · 仅影响当前实例",
                }
                .into()
            })
        };
        let (effective, inherited, pin) = presented.zip(slot).map_or_else(
            || (String::new(), String::new(), String::new()),
            |(p, slot)| {
                let inherited = match slot.target {
                    SceneMaterialTarget::Prefab { .. } => slot
                        .binding
                        .renderer_override
                        .unwrap_or(slot.binding.model_default),
                    SceneMaterialTarget::Renderer { .. }
                    | SceneMaterialTarget::Generated { .. } => slot.binding.model_default,
                };
                let pin = match slot.value {
                    SceneMaterialValue::Material(AssetRef {
                        revision: Some(revision),
                        ..
                    }) => format!("已固定版本 {}", short_id(revision)),
                    SceneMaterialValue::Material(_) => "跟随项目中的当前版本".into(),
                    _ => "选择项目材质后可固定版本".into(),
                };
                let displayed_name = |reference: Option<AssetRef>| {
                    if reference.is_none()
                        && matches!(slot.target, SceneMaterialTarget::Generated { .. })
                    {
                        "内置中性默认表面".into()
                    } else {
                        material_name(reference, &p.context.options)
                    }
                };
                (
                    format!("当前效果：{}", displayed_name(slot.binding.effective)),
                    format!("继承来源：{}", displayed_name(inherited)),
                    pin,
                )
            },
        );
        let empty = status.failure.map_or_else(
            || {
                if status.entity.is_some() {
                    "当前对象没有静态材质槽".into()
                } else {
                    "请选择场景对象查看材质槽".into()
                }
            },
            |error| format!("材质不可编辑：{error}"),
        );
        Self {
            state,
            effective,
            inherited,
            pin,
            empty,
        }
    }
}

fn short_id(id: impl std::fmt::Display) -> String {
    let raw = id.to_string();
    raw[raw.len() - 8..].to_owned()
}

fn material_name(reference: Option<AssetRef>, options: &[MaterialOption]) -> String {
    reference.map_or_else(
        || "无材质".into(),
        |reference| {
            let name = options
                .iter()
                .find(|option| option.0 == reference.asset)
                .map(|option| option.1.clone())
                .unwrap_or_else(|| format!("材质 {}", short_id(reference.asset)));
            if reference.revision.is_some() {
                format!("{name}（固定版本）")
            } else {
                name
            }
        },
    )
}

impl MaterialEditState {
    pub fn action(
        &mut self,
        action: &UiAction,
        ids: MaterialControlIds,
        gate: MaterialActionGate,
    ) -> Option<MaterialDecision> {
        let selection = (action.source == ids.slot || ids.material == Some(action.source))
            && action.kind == UiActionKind::SelectionChanged;
        let pin = ids.pin == Some(action.source) && action.kind == UiActionKind::ValueChanged;
        if !selection && !pin {
            return None;
        }
        let Some(frame) = self.frame() else {
            return Some(MaterialDecision::Rejected);
        };
        if gate.preview_blocked
            || gate.cancelled
            || self.gesture_blocked
            || !frame.context.enabled
            || self
                .presented()
                .is_none_or(|p| p.generation != frame.generation)
            || gate.version != Some(frame.context.version)
            || gate.selected_entity != frame.context.entity
            || gate.active_asset != Some(frame.context.version.1)
            || !gate.editor_active
            || gate.has_scene_error
            || !gate.edit_ready
        {
            return Some(MaterialDecision::Rejected);
        }
        if action.source == ids.slot {
            if let Some(key) = selection_key(action)
                && let Some(slot) = frame
                    .context
                    .slots
                    .iter()
                    .find(|slot| frame.slot_key(slot) == key)
            {
                let target = slot.target.clone();
                self.select_target(target);
                return Some(MaterialDecision::SelectedSlot);
            }
            return Some(MaterialDecision::Rejected);
        }
        let Some(slot) = frame.selected() else {
            return Some(MaterialDecision::Rejected);
        };
        let value = if pin {
            match action.value {
                UiActionValue::Bool(checked) => frame.pin_value(checked),
                _ => None,
            }
        } else {
            selection_key(action).and_then(|key| frame.material_value(key))
        };
        let Some(value) = value else {
            return Some(MaterialDecision::Rejected);
        };
        if value == slot.value {
            return Some(MaterialDecision::Unchanged);
        }
        let target = slot.target.clone();
        self.retire_frame();
        Some(MaterialDecision::SetBinding(target, value))
    }

    pub fn block_preview(&mut self, pointer_down: bool) {
        self.presented = None;
        self.frame = None;
        self.gesture_blocked |= pointer_down;
    }

    pub fn context(
        &mut self,
        snapshot: Option<&SceneResourceSnapshot>,
        version: Option<SceneInspectorVersion>,
        entity: Option<SceneEntityId>,
        inspector_is_editor: bool,
        ready: bool,
        options: impl FnOnce() -> Result<Vec<MaterialOption>, String>,
    ) -> (Option<MaterialContext>, Option<String>) {
        let Some((snapshot, version)) = snapshot.zip(version).filter(|_| inspector_is_editor)
        else {
            return (None, None);
        };
        if self
            .cache
            .as_ref()
            .is_none_or(|cache| cache.version != version || cache.entity != entity)
        {
            let slots = match entity
                .map(|entity| snapshot.material_slots(entity, 1024))
                .transpose()
            {
                Ok(slots) => slots
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| MaterialSlot {
                        target: row.target,
                        label: row.label,
                        binding: row.binding,
                        value: row.value,
                    })
                    .collect::<Vec<_>>(),
                Err(error) => return (None, Some(error.to_string())),
            };
            let options = match options() {
                Ok(options) => options,
                Err(error) => return (None, Some(error)),
            };
            self.cache = Some(MaterialCache {
                version,
                entity,
                slots: slots.into(),
                options: options.into(),
            });
        }
        let cache = self.cache.as_ref().expect("validated material cache");
        let slots = cache.slots.clone();
        let owner = (version.0, version.1, entity);
        if self.owner != Some(owner) {
            self.selected_target = None;
            self.owner = Some(owner);
        }
        let selected = self
            .selected_target
            .as_ref()
            .and_then(|target| slots.iter().position(|slot| &slot.target == target))
            .or_else(|| (!slots.is_empty()).then_some(0));
        self.selected_target = selected.map(|index| slots[index].target.clone());
        (
            Some(MaterialContext {
                version,
                entity,
                slots,
                selected,
                options: cache.options.clone(),

                enabled: ready,
            }),
            None,
        )
    }

    /// 单个组件独立的视图选择，复用同一授权资源目录。
    pub fn component_context(
        &self,
        base: &MaterialContext,
        component: cell_3d::document::SceneComponentId,
    ) -> MaterialContext {
        let mut context = base.clone();
        context.slots = base
            .slots
            .iter()
            .filter(|slot| slot.target.component() == component)
            .cloned()
            .collect::<Vec<_>>()
            .into();
        context.selected = self
            .selected_target
            .as_ref()
            .and_then(|target| context.slots.iter().position(|slot| &slot.target == target))
            .or_else(|| (!context.slots.is_empty()).then_some(0));
        context
    }

    pub fn accept_context(&mut self, context: Option<MaterialContext>, pointer_down: bool) -> bool {
        let mut previous = self.presented.as_ref().map(|p| p.context.clone());
        let availability_changed =
            previous.as_ref().map(|p| p.enabled) != context.as_ref().map(|p| p.enabled);
        if let Some(previous) = &mut previous {
            previous.enabled = context.as_ref().is_some_and(|p| p.enabled);
        }
        let changed = previous.as_ref() != context.as_ref();
        if changed || availability_changed {
            if changed {
                self.gesture_blocked |= pointer_down;
                self.generation = self
                    .generation
                    .checked_add(1)
                    .expect("material presentation generation exhausted");
            }
            self.presented = context.map(|context| {
                Arc::new(MaterialPresentation {
                    generation: self.generation,
                    context,
                })
            });
        }
        changed
    }

    pub fn presented(&self) -> Option<&MaterialPresentation> {
        self.presented.as_deref()
    }

    pub fn frame(&self) -> Option<&MaterialPresentation> {
        self.frame.as_deref()
    }

    pub fn gesture_blocked(&self) -> bool {
        self.gesture_blocked
    }

    pub fn begin_frame(
        &mut self,
        previously_down: bool,
        primary_down: bool,
        primary_released: bool,
        primary_pressed: bool,
        cancelled: bool,
    ) {
        self.frame = self.presented.clone();
        if !previously_down && !primary_down && !primary_released {
            self.gesture_blocked = false;
        }
        if primary_pressed {
            self.gesture_blocked = false;
        }
        if cancelled {
            self.frame = None;
            self.gesture_blocked = primary_down;
        }
    }

    pub fn select_target(&mut self, target: SceneMaterialTarget) {
        self.selected_target = Some(target);
        self.frame = None;
    }

    pub fn retire_frame(&mut self) {
        self.frame = None;
    }

    pub fn cancel_for_execution(&mut self) {
        self.frame = None;
        self.gesture_blocked = true;
    }
}

fn selection_key(action: &UiAction) -> Option<&str> {
    match &action.value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } => Some(key),
        _ => None,
    }
}

/// 带展示代际的材质上下文快照，冻结同帧用户看到的选项目标。
pub struct MaterialPresentation {
    pub generation: u64,
    pub context: MaterialContext,
}

impl MaterialPresentation {
    pub fn key(&self, value: &str) -> String {
        format!("{}:{value}", self.generation)
    }

    pub fn slot_key(&self, slot: &MaterialSlot) -> String {
        self.key(&slot.target.selection_key())
    }

    pub fn selected(&self) -> Option<&MaterialSlot> {
        self.context
            .selected
            .and_then(|index| self.context.slots.get(index))
    }

    pub fn material_value(&self, key: &str) -> Option<SceneMaterialValue> {
        if key == self.key("inherit") {
            return Some(SceneMaterialValue::Inherit);
        }
        if key == self.key("none") {
            return Some(SceneMaterialValue::None);
        }
        let pinned = self.selected().is_some_and(|slot| {
            matches!(slot.value, SceneMaterialValue::Material(reference) if reference.revision.is_some())
        });
        self.context
            .options
            .iter()
            .find_map(|(asset, _, revision)| {
                (key == self.key(&asset.to_string())).then(|| {
                    if let Some(SceneMaterialValue::Material(reference)) =
                        self.selected().map(|slot| slot.value)
                        && reference.asset == *asset
                    {
                        return SceneMaterialValue::Material(reference);
                    }
                    SceneMaterialValue::Material(AssetRef {
                        asset: *asset,
                        revision: pinned.then_some(*revision),
                    })
                })
            })
    }

    pub fn pin_value(&self, checked: bool) -> Option<SceneMaterialValue> {
        let SceneMaterialValue::Material(reference) = self.selected()?.value else {
            return None;
        };
        if reference.revision.is_some() == checked {
            return Some(SceneMaterialValue::Material(reference));
        }
        let revision = if checked {
            Some(
                self.context
                    .options
                    .iter()
                    .find(|option| option.0 == reference.asset)?
                    .2,
            )
        } else {
            None
        };
        Some(SceneMaterialValue::Material(AssetRef {
            revision,
            ..reference
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{asset::LocalId, document::SceneComponentId, projection::MaterialBindingSource};
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectRevision;

    #[test]
    fn slot_keys_reject_old_generation_and_pin_toggles_preserve_asset() {
        let mut ids = cell_id::SystemIdGenerator;
        let material = ids.generate();
        let pinned_revision = ids.generate();
        let current_revision = ids.generate();
        let reference = AssetRef {
            asset: material,
            revision: Some(pinned_revision),
        };
        let row = MaterialSlot {
            target: SceneMaterialTarget::Renderer {
                entity: ids.generate(),
                component: ids.generate::<SceneComponentId>(),
                model: ids.generate(),
                slot: LocalId::new("surface").unwrap(),
            },
            label: "surface".into(),
            binding: ResolvedMaterialBinding {
                model_default: None,
                renderer_override: None,
                instance_override: None,
                effective: Some(reference),
                source: MaterialBindingSource::Renderer,
            },
            value: SceneMaterialValue::Material(reference),
        };
        let presentation = MaterialPresentation {
            generation: 7,
            context: MaterialContext {
                version: (ids.generate(), ids.generate(), ProjectRevision::new(1), 2),
                entity: Some(row.target.entity()),
                slots: vec![row].into(),
                selected: Some(0),
                options: vec![(material, "Material".into(), current_revision)].into(),

                enabled: true,
            },
        };
        let key = presentation.key(&material.to_string());
        assert_eq!(
            presentation.material_value(&key),
            Some(SceneMaterialValue::Material(reference))
        );
        assert_eq!(
            presentation.pin_value(false),
            Some(SceneMaterialValue::Material(AssetRef {
                revision: None,
                ..reference
            }))
        );
        assert_eq!(
            MaterialPresentation {
                generation: 8,
                context: presentation.context.clone(),
            }
            .material_value(&key),
            None
        );
    }

    #[test]
    fn presentation_change_invalidates_same_frame_material_action() {
        let mut ids = cell_id::SystemIdGenerator;
        let context = MaterialContext {
            version: (ids.generate(), ids.generate(), ProjectRevision::new(4), 3),
            entity: None,
            slots: Arc::from([]),
            selected: None,
            options: Arc::from([]),

            enabled: true,
        };
        let mut state = MaterialEditState::default();
        assert!(state.accept_context(Some(context.clone()), false));
        state.begin_frame(false, false, false, false, false);
        let old_generation = state.frame().unwrap().generation;
        assert!(!state.accept_context(
            Some(MaterialContext {
                enabled: false,
                ..context.clone()
            }),
            false
        ));
        assert_eq!(state.presented().unwrap().generation, old_generation);
        assert!(state.accept_context(
            Some(MaterialContext {
                entity: Some(ids.generate()),
                enabled: false,
                ..context
            }),
            false
        ));
        assert_ne!(state.presented().unwrap().generation, old_generation);
        assert_eq!(state.frame().unwrap().generation, old_generation);
        state.cancel_for_execution();
        assert!(state.frame().is_none());
        assert!(state.gesture_blocked());
    }

    #[test]
    fn action_freezes_exact_slot_and_rejects_stale_author_version() {
        use cell_3d::{asset::LocalId, document::SceneComponentId};
        let mut ids = cell_id::SystemIdGenerator;
        let project = ids.generate();
        let scene = ids.generate();
        let entity = ids.generate();
        let material = ids.generate();
        let target = SceneMaterialTarget::Renderer {
            entity,
            component: ids.generate::<SceneComponentId>(),
            model: ids.generate(),
            slot: LocalId::new("surface").unwrap(),
        };
        let slot = MaterialSlot {
            target: target.clone(),
            label: "surface".into(),
            binding: ResolvedMaterialBinding {
                model_default: None,
                renderer_override: None,
                instance_override: None,
                effective: None,
                source: MaterialBindingSource::Renderer,
            },
            value: SceneMaterialValue::Inherit,
        };
        let context = MaterialContext {
            version: (project, scene, ProjectRevision::new(3), 5),
            entity: Some(entity),
            slots: vec![slot].into(),
            selected: Some(0),
            options: vec![(material, "Mat".into(), ids.generate())].into(),

            enabled: true,
        };
        let ids = MaterialControlIds {
            slot: WidgetId::new_v4(),
            material: Some(WidgetId::new_v4()),
            pin: Some(WidgetId::new_v4()),
        };
        let mut state = MaterialEditState::default();
        assert!(state.accept_context(Some(context.clone()), false));
        state.begin_frame(false, false, false, false, false);
        let key = state.frame().unwrap().key(&material.to_string());
        let action = UiAction::new(ids.material.unwrap(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text(key)),
            });
        let gate = MaterialActionGate {
            version: Some(context.version),
            selected_entity: Some(entity),
            active_asset: Some(scene),
            editor_active: true,
            has_scene_error: false,
            edit_ready: true,
            preview_blocked: false,
            cancelled: false,
        };
        assert!(matches!(
            state.action(
                &action,
                ids,
                MaterialActionGate {
                    version: Some((project, scene, ProjectRevision::new(4), 5)),
                    ..gate
                }
            ),
            Some(MaterialDecision::Rejected)
        ));
        match state.action(&action, ids, gate) {
            Some(MaterialDecision::SetBinding(found, SceneMaterialValue::Material(reference))) => {
                assert_eq!(found, target);
                assert_eq!(reference.asset, material);
            }
            _ => panic!("expected exact material binding intent"),
        }
        assert!(state.frame().is_none());
    }

    #[test]
    fn short_revision_labels_distinguish_adjacent_ids_with_same_prefix() {
        let first: db::AssetRevisionId = "revision:01900000-0000-7000-8000-000000000001"
            .parse()
            .unwrap();
        let second: db::AssetRevisionId = "revision:01900000-0000-7000-8000-000000000002"
            .parse()
            .unwrap();
        assert_eq!(short_id(first), "00000001");
        assert_eq!(short_id(second), "00000002");
    }
}
