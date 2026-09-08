//! Scene-specific presentation in the unified shell. Session state stays in ProjectController.
use std::sync::Arc;

use cell_3d::{
    asset::AssetRef,
    document::{SceneDocument, SceneEntityId},
    projection::{MaterialBindingSource, ResolvedMaterialBinding},
};
use cell_project::ProjectRevision;
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, UiValue, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction};
use math::Vec2;
use scene_editor::{SceneMaterialTarget, SceneMaterialValue, SceneResourceSnapshot};

use crate::project_controller::{ProjectController, ProjectControllerOutcome};
use crate::scene_preview::ScenePreview;

type Version = (db::ProjectId, db::AssetId, ProjectRevision, u64);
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
struct PositionDraft {
    version: Version,
    entity: SceneEntityId,
    translation: [f64; 3],
}

pub struct SceneUi {
    pub viewport: WidgetId,
    pub hierarchy: WidgetId,
    positions: [WidgetId; 3],
    editor_tabs: WidgetId,
    structure_tabs: WidgetId,
    properties_tabs: WidgetId,
    editor_dock: WidgetId,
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
    preview: ScenePreview,
    hierarchy_version: Option<Version>,
    position_draft: Option<PositionDraft>,
    presented_position: Option<PositionDraft>,
    frame_position: Option<PositionDraft>,
    pointer_down: bool,
    cancelled: bool,
    position_gesture_blocked: bool,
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
            viewport: id("scene-viewport")?,
            hierarchy: id("scene-hierarchy")?,
            positions: [
                id("scene-position-x")?,
                id("scene-position-y")?,
                id("scene-position-z")?,
            ],
            editor_tabs: id("scene-editor-tabs")?,
            structure_tabs: id("scene-structure-tabs")?,
            properties_tabs: id("scene-properties-tabs")?,
            editor_dock: id("scene-editor-dock")?,
            write_buttons: [
                id("scene-create-button")?,
                id("scene-place-button")?,
                id("scene-delete-button")?,
                id("scene-save-button")?,
            ],
            import_button: id("scene-import-button")?,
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
            preview: ScenePreview::default(),
            hierarchy_version: None,
            position_draft: None,
            presented_position: None,
            frame_position: None,
            pointer_down: false,
            cancelled: false,
            position_gesture_blocked: false,
            preview_blocked: false,
        })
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
            // GPU completion can arrive after begin_input captured this frame's owner.
            // None of the old input state may survive a failed preview or its recovery.
            self.position_draft = None;
            self.presented_position = None;
            self.frame_position = None;
            self.position_gesture_blocked |= self.pointer_down;
            self.presented_material = None;
            self.frame_material = None;
            self.material_gesture_blocked |= self.pointer_down;
        }
        let active = controller.scene_editor_active();
        let current = controller.scene_snapshot().filter(|snapshot| {
            active
                && controller.scene_error().is_none()
                && Some(snapshot.scene_asset) == controller.active_scene_asset()
        });
        let version = current.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        let selected = controller.scene_selected_entity();
        if self
            .position_draft
            .as_ref()
            .is_some_and(|draft| Some(draft.version) != version || Some(draft.entity) != selected)
        {
            self.position_draft = None;
        }
        for (id, scene) in [
            (self.editor_tabs, active),
            (self.structure_tabs, active),
            (self.properties_tabs, active && inspector_is_editor),
        ] {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(if scene { "scene" } else { "other" });
            });
        }
        let roots = (self.hierarchy_version != version).then(|| {
            current
                .map(|s| {
                    s.scene
                        .roots
                        .iter()
                        .map(|id| hierarchy_node(&s.scene, *id))
                        .collect()
                })
                .unwrap_or_default()
        });
        self.hierarchy_version = version;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.hierarchy, |widget| {
                let tree = widget.as_any_mut().downcast_mut::<eui::TreeView>().unwrap();
                let mut state = tree.state();
                state.selected_key = selected.map(|id| id.to_string());
                if let Some(roots) = roots {
                    tree.set_roots(roots);
                }
                tree.restore_state(&state);
            });
        let transform = current.and_then(|s| selected.and_then(|id| s.scene.transform(id)));
        let ready = current.is_some()
            && controller.can_modify_project()
            && !controller.has_pending_operation()
            && !self.preview_blocked;
        let presented = if ready && inspector_is_editor {
            version
                .zip(selected)
                .zip(transform)
                .map(|((version, entity), transform)| PositionDraft {
                    version,
                    entity,
                    translation: transform.translation,
                })
        } else {
            None
        };
        let identity_changed = self.presented_position.map(|p| (p.version, p.entity))
            != presented.map(|p| (p.version, p.entity));
        if identity_changed && self.pointer_down {
            self.position_gesture_blocked = true;
        }
        self.presented_position = presented;
        for (axis, id) in self.positions.into_iter().enumerate() {
            let draft = self.position_draft.as_ref().map(|d| d.translation[axis]);
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .unwrap();
                // A new owner must require a new pointer press, even when both owners happen
                // to show the same number. Toggling here clears InputNumber's private gesture.
                if identity_changed {
                    input.set_enabled(false);
                }
                input.set_enabled(ready && transform.is_some());
                input.set_value(
                    draft.unwrap_or_else(|| transform.map_or(0., |t| t.translation[axis])),
                );
            });
        }
        for (index, id) in self.write_buttons.into_iter().enumerate() {
            let enabled = ready
                && match index {
                    1 => controller.scene_selected_prefab().is_some(),
                    2 => selected.is_some(),
                    3 => current.is_some_and(|snapshot| snapshot.author_dirty),
                    _ => true,
                };
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_enabled(enabled);
            });
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.import_button, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_enabled(
                        active
                            && controller.can_modify_project()
                            && !controller.has_pending_operation(),
                    );
            });
        let name = current
            .and_then(|s| selected.and_then(|id| s.scene.entities.get(&id)))
            .map(|entity| entity.name.clone())
            .unwrap_or_else(|| "请选择场景对象".into());
        ui.view_model_mut()
            .insert("scene.selected-name".into(), UiValue::Text(name));
        ui.view_model_mut().insert(
            "scene.status".into(),
            UiValue::Text(if active {
                preview_error.map_or_else(|| controller.scene_status(), preview_failure_status)
            } else {
                controller.scene_status()
            }),
        );
        self.sync_materials(ui, controller, current, version, inspector_is_editor, ready);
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
        let changed = self.presented_material.as_ref().map(|p| &p.context) != context.as_ref();
        if changed {
            self.material_gesture_blocked |= self.pointer_down;
            self.material_generation = self
                .material_generation
                .checked_add(1)
                .expect("material presentation generation exhausted");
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
                button.set_enabled(enabled && legacy);
            });
        let state = if self.preview_blocked {
            "预览未更新 · 材质暂不可修改".into()
        } else if controller.has_pending_operation() {
            "正在处理 · 请稍候".into()
        } else if snapshot.is_some() && !controller.can_modify_project() {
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
            || !controller.can_modify_project()
            || controller.has_pending_operation()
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

    pub fn begin_input(&mut self, input: &eui::UiInputFrame) {
        // Capture what the user actually saw before asynchronous completion or another action
        // in this frame can change selection. A blur action must not acquire a new owner.
        self.frame_position = self.presented_position;
        self.frame_material = self.presented_material.clone();
        // Reject the whole release frame of an invalidated pointer gesture, including any
        // queued action in it. Once that gesture has ended, fresh keyboard input is independent
        // and must not require another pointer press to become editable.
        if !self.pointer_down && !input.pointer_down() && !input.pointer_released() {
            self.material_gesture_blocked = false;
        }
        self.pointer_down = input.pointer_down();
        if input.pointer_pressed() {
            self.position_gesture_blocked = false;
            self.material_gesture_blocked = false;
        }
        self.cancelled = input.cancel_requested() || input.window_focused() == Some(false);
        if self.cancelled {
            self.position_draft = None;
            self.position_gesture_blocked = self.pointer_down;
            self.frame_material = None;
            self.material_gesture_blocked = self.pointer_down;
        }
    }

    pub fn reflow(&mut self, ui: &mut DeclarativeUi, size: Vec2) -> bool {
        // Wrap at the available editor width. Keep stable widget identities while replacing
        // only the Dock item's size; the nested toolbar remains the same retained subtree.
        let height = ui
            .runtime()
            .scene()
            .with_widget(self.editor_dock, |widget| {
                let dock = widget.as_any().downcast_ref::<eui::DockPanel>().unwrap();
                let top = dock.top()?;
                if widget.bounds().width() <= 0. {
                    return None;
                }
                let height = top
                    .measure(eui::LayoutConstraints::loose(Vec2::new(
                        widget.bounds().width(),
                        f32::INFINITY,
                    )))
                    .y
                    .max(28.)
                    + 8.;
                ((top.bounds().height() - height).abs() > 0.5).then_some(height)
            })
            .flatten();
        if let Some(height) = height {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.editor_dock, |widget| {
                    let dock = widget
                        .as_any_mut()
                        .downcast_mut::<eui::DockPanel>()
                        .unwrap();
                    if let Some(top) = dock.remove(eui::DockRegion::Top) {
                        dock.set_top(
                            eui::DockItem::with_widget(top, eui::DockSize::Pixels(height))
                                .min_size(0.),
                        );
                    }
                });
            ui.runtime_mut().render(size);
            return true;
        }
        false
    }

    /// Collect only the latest value while dragging. The author transaction is submitted once
    /// after release, bound to the exact entity and snapshot that started the local draft.
    pub fn position_action(&mut self, action: &UiAction, _controller: &ProjectController) -> bool {
        let Some(axis) = self.positions.iter().position(|id| *id == action.source) else {
            return false;
        };
        if !matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) {
            return false;
        }
        if self.preview_blocked || self.cancelled || self.position_gesture_blocked {
            return true;
        }
        if let UiActionValue::Number(value) = action.value
            && value.is_finite()
            && let Some(frame_position) = self.frame_position
        {
            let version = frame_position.version;
            let entity = frame_position.entity;
            let mut translation = self
                .position_draft
                .as_ref()
                .filter(|draft| draft.version == version && draft.entity == entity)
                .map(|draft| draft.translation)
                .unwrap_or(frame_position.translation);
            translation[axis] = value;
            self.position_draft = Some(PositionDraft {
                version,
                entity,
                translation,
            });
        }
        true
    }

    pub fn finish_positions(
        &mut self,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        if self.preview_blocked {
            self.position_draft = None;
            self.frame_position = None;
            return None;
        }
        if self.position_gesture_blocked {
            self.position_draft = None;
            if !self.pointer_down {
                self.position_gesture_blocked = false;
            }
            return None;
        }
        if self.pointer_down || self.cancelled {
            return None;
        }
        let draft = self.position_draft.take()?;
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
            return Some(status("场景或选择已改变，请重新输入坐标"));
        }
        Some(controller.scene_set_translation(draft.translation))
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

    pub fn camera_action(
        &mut self,
        ui: &DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<bool, String>> {
        let action = ImageViewportAction::from_ui(action, self.viewport)?;
        let size = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds().size())
            .unwrap_or(Vec2::new(1., 1.));
        let active = matches!(action, ImageViewportAction::Activate(_));
        let result = match action {
            ImageViewportAction::PrimaryDrag(delta) => self.preview.orbit.rotate(delta),
            ImageViewportAction::SecondaryDrag(delta) => self.preview.orbit.pan(delta, size),
            ImageViewportAction::Wheel(delta) => self.preview.orbit.zoom(delta.y),
            _ => Ok(()),
        };
        Some(result.map(|_| active).map_err(|e| e.to_string()))
    }

    pub fn fit(&mut self) {
        self.preview.fit_requested = true;
    }

    pub fn encode(
        &mut self,
        ui: &DeclarativeUi,
        controller: &ProjectController,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        if !controller.scene_editor_active() {
            return Ok(false);
        }
        let image = ui.runtime().scene().with_widget(self.viewport, |w| {
            let viewport = w.as_any().downcast_ref::<ImageViewport>().unwrap();
            (viewport.image_id(), w.bounds().size())
        });
        if let Some((image, size)) = image
            && size.x > 0.
            && size.y > 0.
        {
            let snapshot = controller.scene_snapshot();
            self.preview.encode(frame, image, size, snapshot)?;
            // Rendering an empty view or a retained older Scene is not recovery of the
            // active author's input. Its normal loading/error state must settle first.
            return Ok(snapshot.is_some_and(|snapshot| {
                Some(snapshot.project) == controller.current_project_id()
                    && Some(snapshot.scene_asset) == controller.active_scene_asset()
                    && controller.scene_error().is_none()
                    && !controller.has_pending_operation()
            }));
        }
        // A hidden view has not proven that its failed GPU input can now be rendered.
        Ok(false)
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

fn hierarchy_node(scene: &SceneDocument, id: SceneEntityId) -> eui::TreeNode {
    // Snapshot validation already bounds hierarchy depth and verifies each child identity.
    let entity = &scene.entities[&id];
    let mut node = eui::TreeNode::new(&entity.name)
        .with_key(id.to_string())
        .with_secondary(if entity.prefab_source.is_some() {
            "Prefab 实例"
        } else {
            "实体"
        });
    node.children = entity
        .children
        .iter()
        .map(|id| hierarchy_node(scene, *id))
        .collect();
    node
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
