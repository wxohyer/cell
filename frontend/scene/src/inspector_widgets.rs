//! Scene 属性控件身份与仅用于展示的更新。
use cell_3d::document::SceneTransform;
use eui::{BuildOutput, DeclarativeError, DeclarativeUi, UiValue, WidgetId};

use crate::{inspector_transform::TransformDraft, scene_document_view::SceneCanvasIds};

/// 固定 Scene 属性控件的句柄集合，只同步展示、工具可用性和临时 TRS。
pub struct SceneInspectorWidgets {
    transform_inputs: [WidgetId; 9],
    entity_active: WidgetId,
    transform_visible: WidgetId,
    properties_tabs: WidgetId,
    write_buttons: [WidgetId; 4],
    import_button: WidgetId,
    pub scale_link: WidgetId,
    pub transform_menu: WidgetId,
}

/// 从授权 Scene 状态导出的只读控件投影，说明当前显示值、目标变化及编辑门禁。
pub struct SceneInspectorWidgetState {
    pub active: bool,
    pub inspector_is_editor: bool,
    pub visible: Option<TransformDraft>,
    pub owner_changed: bool,
    pub basis_changed: bool,
    pub enabled: bool,
    pub ready: bool,
    pub submitted: bool,
    pub write_enabled: [bool; 4],
    pub import_enabled: bool,
    pub selected_name: String,
    pub entity_active: Option<bool>,
    pub status: String,
    pub linked_scale: bool,
}

impl SceneInspectorWidgets {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneInspectorWidgets".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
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
            entity_active: id("scene-entity-active")?,
            properties_tabs: id("scene-properties-tabs")?,
            transform_visible: id("scene-transform-visible")?,
            write_buttons: [WidgetId::new_v4(); 4],
            import_button: WidgetId::new_v4(),
            scale_link: id("scene-scale-link")?,
            transform_menu: id("scene-transform-menu")?,
        })
    }

    pub fn set_canvas_ids(&mut self, ids: SceneCanvasIds) {
        self.import_button = ids.import_button;
        self.write_buttons = ids.write_buttons;
    }

    pub fn axis_for(&self, source: WidgetId) -> Option<usize> {
        self.transform_inputs.iter().position(|id| *id == source)
    }
    pub fn entity_active_id(&self) -> WidgetId {
        self.entity_active
    }

    pub fn cancel_author_drafts(&self, ui: &mut DeclarativeUi) {
        for id in self.transform_inputs {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(input) = widget.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        input.cancel_edit();
                    }
                });
            ui.runtime_mut()
                .scene_mut()
                .retire_widget_edit_session(id, true);
        }
    }
    pub fn has_unconfirmed_author_draft(&self, scene: &eui::UiScene) -> bool {
        self.transform_inputs.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::InputNumber>()
                        .is_some_and(eui::InputNumber::has_unconfirmed_edit)
                })
                .unwrap_or(false)
        })
    }

    pub fn sync(&self, ui: &mut DeclarativeUi, state: SceneInspectorWidgetState) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.entity_active, |widget| {
                let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                checkbox.set_checked(state.entity_active.unwrap_or(false));
                checkbox.set_enabled(state.enabled && state.ready && !state.submitted);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.transform_visible, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Visibility>()
                    .unwrap()
                    .set_visibility(if state.visible.is_some() {
                        eui::WidgetVisibility::Visible
                    } else {
                        eui::WidgetVisibility::Collapsed
                    });
            });
        let palette = ui.theme().palette;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.scale_link, |widget| {
                let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                button.set_enabled(state.enabled && state.ready && !state.submitted);
                let color = if state.linked_scale {
                    palette.accent
                } else {
                    palette.muted
                };
                if button.style().normal.text_color != color {
                    button.style_mut().normal.text_color = color;
                }
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.transform_menu, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Dropdown>()
                    .unwrap()
                    .set_disabled(!state.enabled || !state.ready || state.submitted);
            });
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.properties_tabs, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::TabView>()
                    .unwrap()
                    .set_active_key(if state.active && state.inspector_is_editor {
                        "scene"
                    } else {
                        "other"
                    });
            });
        for (axis, id) in self.transform_inputs.into_iter().enumerate() {
            let value = state
                .visible
                .map(|draft| draft.value(axis))
                .unwrap_or(if axis >= 6 { 1. } else { 0. });
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap();
                    if state.owner_changed || state.basis_changed {
                        input.cancel_edit();
                    }
                    input.set_enabled(state.enabled);
                    input.set_value(value);
                    // 等待作者接受时只读，不代表目标不存在。
                    input.set_read_only(!state.ready || state.submitted);
                });
        }
        for (id, enabled) in self.write_buttons.into_iter().zip(state.write_enabled) {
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
                    .set_enabled(state.import_enabled);
            });
        for (key, value) in [
            ("scene.selected-name", state.selected_name),
            ("scene.status", state.status),
        ] {
            ui.view_model_mut().insert(key.into(), UiValue::Text(value));
        }
    }

    pub fn show_viewport_draft(
        &self,
        ui: &mut DeclarativeUi,
        displayed: Option<TransformDraft>,
        transform: SceneTransform,
    ) {
        let Some(presented) = displayed else {
            return;
        };
        let draft = TransformDraft::new(presented.version, presented.entity, transform);
        for (axis, id) in self.transform_inputs.into_iter().enumerate() {
            ui.runtime_mut().scene_mut().with_widget_mut(id, |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .unwrap();
                input.set_value(draft.value(axis));
                input.set_read_only(true);
            });
        }
    }
}
