//! Scene-specific presentation in the unified shell. Session state stays in ProjectController.
use std::sync::Arc;

use cell_3d::{
    asset::AssetRef,
    document::{SceneEntityId, SceneTransform},
    projection::{MaterialBindingSource, ResolvedMaterialBinding},
};
use cell_project::ProjectRevision;
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, UiValue, WidgetId,
};
use scene_editor::{SceneMaterialTarget, SceneMaterialValue, SceneResourceSnapshot};

use crate::project_controller::{ProjectController, ProjectControllerOutcome};

type Version = (db::ProjectId, db::AssetId, ProjectRevision, u64);
type TransformOwner = (db::ProjectId, db::AssetId, SceneEntityId);
const MAX_MATERIAL_SLOTS: usize = 1024;
type MaterialOption = (db::AssetId, String, db::AssetRevisionId);

#[derive(Clone, Debug, PartialEq, Eq)]
struct MaterialSlot {
    target: SceneMaterialTarget,
    label: String,
    binding: ResolvedMaterialBinding,
    value: SceneMaterialValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MaterialContext {
    version: Version,
    entity: Option<SceneEntityId>,
    slots: Arc<[MaterialSlot]>,
    selected: Option<usize>,
    options: Arc<[MaterialOption]>,
    legacy: bool,
    enabled: bool,
}

struct MaterialCache {
    version: Version,
    entity: Option<SceneEntityId>,
    slots: Arc<[MaterialSlot]>,
    options: Arc<[MaterialOption]>,
}

struct MaterialPresentation {
    generation: u64,
    context: MaterialContext,
}

impl MaterialPresentation {
    fn key(&self, value: &str) -> String {
        format!("{}:{value}", self.generation)
    }

    fn slot_key(&self, slot: &MaterialSlot) -> String {
        self.key(&slot.target.selection_key())
    }

    fn selected(&self) -> Option<&MaterialSlot> {
        self.context
            .selected
            .and_then(|index| self.context.slots.get(index))
    }

    fn material_value(&self, key: &str) -> Option<SceneMaterialValue> {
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

    fn pin_value(&self, checked: bool) -> Option<SceneMaterialValue> {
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

#[derive(Clone, Copy)]
struct TransformDraft {
    version: Version,
    entity: SceneEntityId,
    transform: SceneTransform,
    original: SceneTransform,
    rotation_degrees: [f64; 3],
    original_rotation_degrees: [f64; 3],
}
impl TransformDraft {
    fn owner(self) -> TransformOwner {
        (self.version.0, self.version.1, self.entity)
    }
    fn new(version: Version, entity: SceneEntityId, transform: SceneTransform) -> Self {
        let rotation_degrees = math::core::quaternion_to_euler_xyz_f64(transform.rotation)
            .unwrap_or([0.; 3])
            .map(f64::to_degrees);
        Self {
            version,
            entity,
            transform,
            original: transform,
            rotation_degrees,
            original_rotation_degrees: rotation_degrees,
        }
    }
    fn value(&self, index: usize) -> f64 {
        match index {
            0..=2 => self.transform.translation[index],
            3..=5 => self.rotation_degrees[index - 3],
            _ => self.transform.scale[index - 6],
        }
    }
    fn set_value(&mut self, index: usize, value: f64) {
        match index {
            0..=2 => self.transform.translation[index] = value,
            3..=5 => {
                if self.rotation_degrees[index - 3] == value {
                    return;
                }
                self.rotation_degrees[index - 3] = value;
                self.transform.rotation = if self.rotation_degrees == self.original_rotation_degrees
                {
                    self.original.rotation
                } else {
                    math::core::quaternion_from_euler_xyz_f64(
                        self.rotation_degrees.map(|v| (v % 360.).to_radians()),
                    )
                    .expect("finite UI angles")
                };
            }
            _ => self.transform.scale[index - 6] = value,
        }
    }
}

pub struct SceneUi {
    pub viewport: WidgetId,
    pub hierarchy: WidgetId,
    transform_inputs: [WidgetId; 9],
    properties_tabs: WidgetId,
    write_buttons: [WidgetId; 4],
    import_button: WidgetId,
    material_tabs: WidgetId,
    material_slot: WidgetId,
    material_select: WidgetId,
    material_pin: WidgetId,
    material_enable: WidgetId,
    material_owner: Option<(db::ProjectId, db::AssetId, Option<SceneEntityId>)>,
    selected_material_target: Option<SceneMaterialTarget>,
    material_cache: Option<MaterialCache>,
    presented_material: Option<Arc<MaterialPresentation>>,
    frame_material: Option<Arc<MaterialPresentation>>,
    material_generation: u64,
    material_gesture_blocked: bool,
    mesh_summary_cache: Option<((Version, Option<SceneEntityId>, u64), String)>,
    transform_draft: Option<TransformDraft>,
    submitted_transform: Option<TransformDraft>,
    displayed_transform: Option<TransformDraft>,
    presented_transform: Option<TransformDraft>,
    frame_transform: Option<TransformDraft>,
    pointer_down: bool,
    cancelled: bool,
    transform_gesture_blocked: bool,
    preview_blocked: bool,
}

impl SceneUi {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneUi".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            viewport: WidgetId::new_v4(),
            hierarchy: id("scene-hierarchy")?,
            transform_inputs: [
                id("scene-position-x")?,
                id("scene-position-y")?,
                id("scene-position-z")?,
                id("scene-rotation-x")?,
                id("scene-rotation-y")?,
                id("scene-rotation-z")?,
                id("scene-scale-x")?,
                id("scene-scale-y")?,
                id("scene-scale-z")?,
            ],
            properties_tabs: id("scene-properties-tabs")?,
            write_buttons: [
                WidgetId::new_v4(),
                WidgetId::new_v4(),
                WidgetId::new_v4(),
                WidgetId::new_v4(),
            ],
            import_button: WidgetId::new_v4(),
            material_tabs: id("scene-material-tabs")?,
            material_slot: id("scene-material-slot")?,
            material_select: id("scene-material-select")?,
            material_pin: id("scene-material-pin")?,
            material_enable: id("scene-material-enable")?,
            material_owner: None,
            selected_material_target: None,
            material_cache: None,
            presented_material: None,
            frame_material: None,
            material_generation: 0,
            material_gesture_blocked: false,
            mesh_summary_cache: None,
            transform_draft: None,
            submitted_transform: None,
            displayed_transform: None,
            presented_transform: None,
            frame_transform: None,
            pointer_down: false,
            cancelled: false,
            transform_gesture_blocked: false,
            preview_blocked: false,
        })
    }

    pub fn set_canvas_ids(&mut self, ids: crate::editor_documents::SceneCanvasIds) {
        self.viewport = ids.viewport;
        self.import_button = ids.import_button;
        self.write_buttons = ids.write_buttons;
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &ProjectController,
        inspector_is_editor: bool,
        preview_error: Option<&str>,
    ) {
        self.preview_blocked = preview_error.is_some();
        if self.preview_blocked {
            self.transform_draft = None;
            self.submitted_transform = None;
            self.presented_transform = None;
            self.frame_transform = None;
            self.transform_gesture_blocked |= self.pointer_down;
            self.presented_material = None;
            self.frame_material = None;
            self.material_gesture_blocked |= self.pointer_down;
        }
        let active = controller.active_scene_asset().is_some();
        // A pending write does not make the last accepted values disappear. Display and
        // edit authority are separate: the retained snapshot is not a write credential.
        let snapshot = controller.scene_snapshot().filter(|s| {
            Some(s.project) == controller.current_project_id()
                && Some(s.scene_asset) == controller.active_scene_asset()
        });
        let current = snapshot.filter(|_| controller.scene_error().is_none());
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        let selected = controller.scene_selected_entity();
        let accepted = snapshot.and_then(|s| {
            let entity = selected?;
            Some(TransformDraft::new(
                version?,
                entity,
                *s.scene.transform(entity)?,
            ))
        });
        let owner = accepted.map(TransformDraft::owner);
        let owner_changed = self.displayed_transform.map(TransformDraft::owner) != owner;
        let basis_changed = self.displayed_transform.map(|d| d.version) != version;
        if self
            .transform_draft
            .is_some_and(|d| Some(d.version) != version || Some(d.owner()) != owner)
        {
            self.transform_draft = None;
        }
        if owner_changed || !inspector_is_editor {
            self.transform_draft = None;
            self.submitted_transform = None;
        }
        // Root author work is serial. Keep the submitted display through BOTH apply and
        // the follow-up authoritative read; unrelated payload progress cannot acknowledge it.
        if self.submitted_transform.is_some()
            && current.is_some()
            && !controller.has_pending_author_operation()
        {
            self.submitted_transform = None;
        }
        if (owner_changed || basis_changed) && self.pointer_down {
            self.transform_gesture_blocked = true;
        }
        let ready = current.is_some() && controller.scene_edit_ready() && !self.preview_blocked;
        self.presented_transform =
            (ready && inspector_is_editor && self.submitted_transform.is_none())
                .then_some(accepted)
                .flatten();
        let visible = self
            .transform_draft
            .or(self.submitted_transform)
            .or(accepted);
        self.displayed_transform = visible;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.properties_tabs, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(if active && inspector_is_editor {
                        "scene"
                    } else {
                        "other"
                    });
            });
        let enabled = inspector_is_editor
            && accepted.is_some()
            && controller.scene_write_access()
            && !self.preview_blocked;
        for (axis, id) in self.transform_inputs.into_iter().enumerate() {
            let value = visible
                .map(|d| d.value(axis))
                .unwrap_or(if axis >= 6 { 1. } else { 0. });
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    if owner_changed || basis_changed {
                        input.cancel_edit();
                    }
                    input.set_enabled(enabled);
                    input.set_value(value);
                    // Read-only preserves focus. Disabled is reserved for genuinely unavailable
                    // targets, permission loss or a failed preview, never a pending submission.
                    input.set_read_only(!ready || self.submitted_transform.is_some());
                });
        }
        for (index, id) in self.write_buttons.into_iter().enumerate() {
            let enabled = ready
                && match index {
                    1 => controller.scene_selected_prefab().is_some(),
                    2 => selected.is_some(),
                    3 => current.is_some_and(|s| s.author_dirty),
                    _ => true,
                };
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Button>()
                        .unwrap()
                        .set_enabled(enabled);
                });
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.import_button, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_enabled(
                        active
                            && controller.scene_write_access()
                            && !controller.has_pending_author_operation()
                            && !controller.scene_residency_loading(),
                    );
            });
        let name = snapshot
            .and_then(|s| selected.and_then(|id| s.scene.entities.get(&id)))
            .map(|entity| entity.name.clone())
            .unwrap_or_else(|| "请选择场景对象".into());
        ui.view_model_mut()
            .insert("scene.selected-name".into(), UiValue::Text(name));
        let mesh_summary = if let (Some(snapshot), Some(version)) = (current, version) {
            let key = (version, selected, snapshot.residency_generation);
            if self
                .mesh_summary_cache
                .as_ref()
                .is_none_or(|(cached, _)| *cached != key)
            {
                self.mesh_summary_cache = Some((
                    key,
                    scene_editor_frontend::inspector::mesh_summary(Some(snapshot), selected),
                ));
            }
            self.mesh_summary_cache.as_ref().unwrap().1.clone()
        } else {
            self.mesh_summary_cache = None;
            scene_editor_frontend::inspector::mesh_summary(None, selected)
        };
        ui.view_model_mut()
            .insert("scene.mesh-summary".into(), UiValue::Text(mesh_summary));
        ui.view_model_mut().insert(
            "scene.status".into(),
            UiValue::Text(
                preview_error.map_or_else(|| controller.scene_status(), preview_failure_status),
            ),
        );
        self.sync_materials(
            ui,
            controller,
            snapshot,
            version,
            inspector_is_editor,
            ready,
        );
    }

    /// Display a viewport-owned unpublished draft; input widgets are read-only for this gesture.
    pub fn show_viewport_draft(
        &mut self,
        ui: &mut DeclarativeUi,
        transform: cell_3d::document::SceneTransform,
    ) {
        let Some(presented) = self.displayed_transform else {
            return;
        };
        let draft = TransformDraft::new(presented.version, presented.entity, transform);
        for (axis, id) in self.transform_inputs.into_iter().enumerate() {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
                let input = w.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
                input.set_value(draft.value(axis));
                input.set_read_only(true);
            });
        }
    }

    fn sync_materials(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &ProjectController,
        snapshot: Option<&SceneResourceSnapshot>,
        version: Option<Version>,
        inspector_is_editor: bool,
        ready: bool,
    ) {
        let entity = controller.scene_selected_entity();
        let mut failure = None;
        let context = snapshot
            .zip(version)
            .filter(|_| inspector_is_editor)
            .and_then(|(snapshot, version)| {
                if self
                    .material_cache
                    .as_ref()
                    .is_none_or(|cache| cache.version != version || cache.entity != entity)
                {
                    let slots = match entity
                        .map(|entity| snapshot.material_slots(entity, MAX_MATERIAL_SLOTS))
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
                        Err(error) => {
                            failure = Some(error.to_string());
                            return None;
                        }
                    };
                    let options = match controller.scene_material_options() {
                        Ok(options) => options,
                        Err(error) => {
                            failure = Some(error);
                            return None;
                        }
                    };
                    self.material_cache = Some(MaterialCache {
                        version,
                        entity,
                        slots: slots.into(),
                        options: options.into(),
                    });
                }
                let cache = self
                    .material_cache
                    .as_ref()
                    .expect("validated material presentation cache");
                let slots = cache.slots.clone();
                let options = cache.options.clone();
                let owner = (version.0, version.1, entity);
                if self.material_owner != Some(owner) {
                    self.selected_material_target = None;
                    self.material_owner = Some(owner);
                }
                let selected = self
                    .selected_material_target
                    .as_ref()
                    .and_then(|target| slots.iter().position(|slot| &slot.target == target))
                    .or_else(|| (!slots.is_empty()).then_some(0));
                self.selected_material_target = selected.map(|index| slots[index].target.clone());
                Some(MaterialContext {
                    version,
                    entity,
                    slots,
                    selected,
                    options,
                    legacy: snapshot.scene.schema_version == 1,
                    enabled: ready,
                })
            });
        let mut previous = self.presented_material.as_ref().map(|p| p.context.clone());
        let availability_changed =
            previous.as_ref().map(|p| p.enabled) != context.as_ref().map(|p| p.enabled);
        if let Some(previous) = &mut previous {
            previous.enabled = context.as_ref().is_some_and(|p| p.enabled);
        }
        let changed = previous.as_ref() != context.as_ref();
        if changed || availability_changed {
            if changed {
                self.material_gesture_blocked |= self.pointer_down;
                self.material_generation = self
                    .material_generation
                    .checked_add(1)
                    .expect("material presentation generation exhausted");
            }
            self.presented_material = context.map(|context| {
                Arc::new(MaterialPresentation {
                    generation: self.material_generation,
                    context,
                })
            });
        }
        let presented = self.presented_material.as_deref();
        let slot = presented.and_then(MaterialPresentation::selected);
        let legacy = presented.is_some_and(|p| p.context.legacy);
        let enabled = presented.is_some_and(|p| p.context.enabled);
        let editing = enabled && !legacy && slot.is_some();
        let mode = if legacy {
            "legacy"
        } else if slot.is_some() {
            "binding"
        } else {
            "empty"
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.material_tabs, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(mode);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.material_slot, |widget| {
                let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                if changed {
                    // Close retained popups before assigning new option identities.
                    select.set_enabled(false);
                    select.set_option_items(
                        presented
                            .map(|p| {
                                p.context
                                    .slots
                                    .iter()
                                    .map(|slot| {
                                        eui::SelectOption::new(p.slot_key(slot), &slot.label)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    );
                }
                select.set_value(
                    presented
                        .zip(slot)
                        .map(|(p, slot)| p.slot_key(slot))
                        .as_deref(),
                );
                select.set_enabled(editing);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.material_select, |widget| {
                let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                if changed {
                    select.set_enabled(false);
                    let options = presented
                        .map(|p| {
                            let mut options = vec![
                                eui::SelectOption::new(p.key("inherit"), "继承"),
                                eui::SelectOption::new(p.key("none"), "无材质"),
                            ];
                            options.extend(p.context.options.iter().map(|(asset, name, _)| {
                                eui::SelectOption::new(p.key(&asset.to_string()), name)
                            }));
                            options
                        })
                        .unwrap_or_default();
                    select.set_option_items(options);
                }
                let key = presented.zip(slot).map(|(p, slot)| {
                    p.key(&match slot.value {
                        SceneMaterialValue::Inherit => "inherit".into(),
                        SceneMaterialValue::None => "none".into(),
                        SceneMaterialValue::Material(reference) => reference.asset.to_string(),
                    })
                });
                select.set_value(key.as_deref());
                select.set_enabled(editing);
            });
        ui.runtime_mut().scene_mut().with_widget_mut(self.material_pin, |widget| {
            let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
            if changed { checkbox.set_enabled(false); }
            checkbox.set_checked(slot.is_some_and(|slot| {
                matches!(slot.value, SceneMaterialValue::Material(reference) if reference.revision.is_some())
            }));
            checkbox.set_enabled(editing && slot.is_some_and(|slot| matches!(slot.value, SceneMaterialValue::Material(_))));
        });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.material_enable, |widget| {
                let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                if changed {
                    button.set_enabled(false);
                }
                button.set_enabled(enabled && legacy && !controller.scene_residency_loading());
            });
        let state = if self.preview_blocked {
            "预览未更新 · 材质暂不可修改".into()
        } else if controller.has_pending_author_operation() {
            "正在处理 · 请稍候".into()
        } else if snapshot.is_some() && !controller.scene_write_access() {
            "只读 · 材质不可修改".into()
        } else {
            slot.map_or_else(String::new, |slot| {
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
                    SceneMaterialTarget::Renderer { .. } => slot.binding.model_default,
                };
                let pin = match slot.value {
                    SceneMaterialValue::Material(AssetRef {
                        revision: Some(revision),
                        ..
                    }) => format!("已固定版本 {}", short_id(revision)),
                    SceneMaterialValue::Material(_) => "跟随项目中的当前版本".into(),
                    _ => "选择项目材质后可固定版本".into(),
                };
                (
                    format!(
                        "当前效果：{}",
                        material_name(slot.binding.effective, &p.context.options)
                    ),
                    format!("继承来源：{}", material_name(inherited, &p.context.options)),
                    pin,
                )
            },
        );
        for (key, value) in [
            ("scene.material-state", state),
            ("scene.material-effective", effective),
            ("scene.material-inherited", inherited),
            ("scene.material-pin-status", pin),
            (
                "scene.material-empty",
                failure.map_or_else(
                    || {
                        if entity.is_some() {
                            "当前对象没有静态材质槽".into()
                        } else {
                            "请选择场景对象查看材质槽".into()
                        }
                    },
                    |error| format!("材质不可编辑：{error}"),
                ),
            ),
        ] {
            ui.view_model_mut().insert(key.into(), UiValue::Text(value));
        }
    }

    /// A queued action must retain the exact owner, slot and Catalog choices the user saw.
    /// UI selection keys are presentation-scoped; persistent writes use only typed targets.
    pub fn material_action(
        &mut self,
        action: &UiAction,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let selection = [self.material_slot, self.material_select].contains(&action.source)
            && action.kind == UiActionKind::SelectionChanged;
        let pin = action.source == self.material_pin && action.kind == UiActionKind::ValueChanged;
        let enable =
            action.source == self.material_enable && action.kind == UiActionKind::Activated;
        if !selection && !pin && !enable {
            return None;
        }
        let rejected = || status("材质面板已改变或暂不可编辑，请重新选择");
        let Some(frame) = self.frame_material.as_ref() else {
            return Some(rejected());
        };
        let current = controller.scene_snapshot().map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        if self.preview_blocked
            || self.cancelled
            || self.material_gesture_blocked
            || !frame.context.enabled
            || self
                .presented_material
                .as_ref()
                .is_none_or(|p| p.generation != frame.generation)
            || current != Some(frame.context.version)
            || controller.scene_selected_entity() != frame.context.entity
            || controller.active_scene_asset() != Some(frame.context.version.1)
            || !controller.scene_editor_active()
            || controller.scene_error().is_some()
            || !controller.scene_edit_ready()
        {
            return Some(rejected());
        }
        if enable {
            return Some(if frame.context.legacy {
                controller.scene_enable_material_bindings()
            } else {
                rejected()
            });
        }
        if frame.context.legacy {
            return Some(rejected());
        }
        if action.source == self.material_slot {
            if let Some(key) = selection_key(action)
                && let Some(slot) = frame
                    .context
                    .slots
                    .iter()
                    .find(|slot| frame.slot_key(slot) == key)
            {
                self.selected_material_target = Some(slot.target.clone());
                // Subsequent actions in this same frame still belong to the previous slot.
                self.frame_material = None;
                return Some(status("已选择材质槽"));
            }
            return Some(rejected());
        }
        let Some(slot) = frame.selected() else {
            return Some(rejected());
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
            return Some(rejected());
        };
        if value == slot.value {
            return Some(status("材质绑定未改变"));
        }
        let target = slot.target.clone();
        self.frame_material = None;
        Some(controller.scene_set_material_binding(target, value))
    }

    pub(crate) fn submitted_transform(
        &self,
    ) -> Option<(crate::scene_interaction::Lease, SceneTransform)> {
        self.submitted_transform.map(|draft| {
            (
                crate::scene_interaction::Lease {
                    project: draft.version.0,
                    asset: draft.version.1,
                    revision: draft.version.2,
                    author: draft.version.3,
                    entity: draft.entity,
                },
                draft.transform,
            )
        })
    }

    pub(crate) fn reject_submitted_transform(&mut self) {
        self.submitted_transform = None;
    }

    pub(crate) fn cancel_for_execution(&mut self) {
        self.submitted_transform = None;
        self.transform_draft = None;
        self.frame_transform = None;
        self.frame_material = None;
        self.transform_gesture_blocked = true;
        self.material_gesture_blocked = true;
        self.cancelled = true;
    }

    pub fn begin_input(&mut self, input: crate::editor_input::SceneFrameInput) {
        // Capture what the user actually saw before asynchronous completion or another action
        // in this frame can change selection. A blur action must not acquire a new owner.
        self.frame_transform = self.presented_transform;
        self.frame_material = self.presented_material.clone();
        // Reject the whole release frame of an invalidated pointer gesture, including any
        // queued action in it. Once that gesture has ended, fresh keyboard input is independent
        // and must not require another pointer press to become editable.
        if !self.pointer_down && !input.primary_down && !input.primary_released {
            self.material_gesture_blocked = false;
        }
        self.pointer_down = input.primary_down;
        if input.primary_pressed {
            self.transform_gesture_blocked = false;
            self.material_gesture_blocked = false;
        }
        self.cancelled = input.cancel_requested || input.window_focused == Some(false);
        if self.cancelled {
            self.transform_draft = None;
            self.transform_gesture_blocked = self.pointer_down;
            self.frame_material = None;
            self.material_gesture_blocked = self.pointer_down;
        }
    }

    pub fn transform_action(&mut self, action: &UiAction, _controller: &ProjectController) -> bool {
        let Some(axis) = self
            .transform_inputs
            .iter()
            .position(|id| *id == action.source)
        else {
            return false;
        };
        if !matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) {
            return false;
        }
        if self.preview_blocked || self.cancelled || self.transform_gesture_blocked {
            return true;
        }
        if let UiActionValue::Number(value) = action.value
            && value.is_finite()
            && let Some(frame_transform) = self.frame_transform
        {
            let version = frame_transform.version;
            let entity = frame_transform.entity;
            let mut draft = self
                .transform_draft
                .filter(|draft| draft.version == version && draft.entity == entity)
                .unwrap_or(frame_transform);
            draft.set_value(axis, value);
            self.transform_draft = Some(draft);
        }
        true
    }

    pub fn finish_transform(
        &mut self,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        if self.preview_blocked {
            self.transform_draft = None;
            self.frame_transform = None;
            return None;
        }
        if self.transform_gesture_blocked {
            self.transform_draft = None;
            if !self.pointer_down {
                self.transform_gesture_blocked = false;
            }
            return None;
        }
        if self.pointer_down || self.cancelled {
            return None;
        }
        let draft = self.transform_draft.take()?;
        let current = controller.scene_snapshot().map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        if current != Some(draft.version)
            || controller.scene_selected_entity() != Some(draft.entity)
            || !controller.scene_editor_active()
            || controller.scene_error().is_some()
            || controller.active_scene_asset() != Some(draft.version.1)
        {
            return Some(status("场景或选择已改变，请重新输入变换"));
        }
        if draft.transform == draft.original {
            return None;
        }
        self.submitted_transform = Some(draft);
        let result = controller.scene_set_transform(draft.transform);
        if result.error_code.is_some() || !controller.has_pending_author_operation() {
            self.submitted_transform = None;
        }
        Some(result)
    }

    pub fn hierarchy_action(&self, action: &UiAction) -> Option<SceneEntityId> {
        if action.source != self.hierarchy || action.kind != UiActionKind::SelectionChanged {
            return None;
        }
        if let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } = &action.value
        {
            key.parse().ok()
        } else {
            None
        }
    }
}

pub fn preview_failure_status(error: &str) -> String {
    format!("场景预览未更新：{error} · 画面保留上次成功结果，场景暂不可编辑")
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

fn short_id(id: impl cell_id::TypedCellId) -> String {
    // Typed Display starts with a kind prefix; UUID suffixes also distinguish nearby versions.
    let raw = id.as_raw().to_string();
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

pub(crate) fn status(message: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: message.into(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::short_id;

    #[test]
    fn short_revision_labels_distinguish_adjacent_ids_with_the_same_prefix() {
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
