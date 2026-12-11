//! Scene 属性控件身份与仅用于展示的更新。
use eui::WidgetExt;
use cell_3d::document::SceneTransform;
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue, UiScene,
    UiValue, Widget, WidgetId,
};

use crate::{inspector_transform::TransformDraft, scene_document_view::SceneCanvasIds};

#[path = "inspector_transform_rows.rs"]
mod transform_rows;
pub use transform_rows::TransformInspectorWork;
use transform_rows::{Axis, TransformRows};

/// 固定 Scene 属性框架和按目标挂载的 Transform 行。
pub struct SceneInspectorWidgets {
    transform: TransformRows,
    title: WidgetId,
    entity_active: WidgetId,
    entity_visible: Option<WidgetId>,
    entity_commands: Option<WidgetId>,
    transform_visible: WidgetId,
    transform_group: WidgetId,
    write_buttons: [WidgetId; 4],
    import_button: WidgetId,
    pub scale_link: WidgetId,
    pub transform_menu: WidgetId,
}

/// 从授权 Scene 状态导出的只读控件投影，说明当前显示值与编辑门禁。
pub struct SceneInspectorWidgetState {
    pub transform: Option<TransformDraft>,
    pub viewport_transform: Option<SceneTransform>,
    pub show_transform: bool,
    pub transform_open: bool,
    pub transform_basis_changed: bool,
    pub enabled: bool,
    pub ready: bool,
    pub submitted: bool,
    pub write_enabled: [bool; 4],
    pub import_enabled: bool,
    pub selected_name: String,
    pub entity_active: Option<bool>,
    pub entity_active_mixed: bool,
    pub mixed_axes: [bool; 9],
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
            transform: TransformRows::new(id("scene-transform-rows")?),
            title: id("scene-inspector")?,
            entity_active: id("scene-entity-active")?,
            entity_visible: output.id("scene-entity-visible"),
            entity_commands: output.id("scene-entity-commands"),
            transform_visible: id("scene-transform-visible")?,
            transform_group: id("scene-transform-group")?,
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

    pub fn outputs_mut(&mut self) -> impl Iterator<Item = &mut BuildOutput> {
        self.transform.outputs_mut()
    }

    pub fn transform_work(&self) -> &TransformInspectorWork {
        &self.transform.work
    }

    pub fn transform_control_id(&self, name: &str) -> Option<WidgetId> {
        self.transform.control_id(name)
    }

    pub fn axis_for(&self, source: WidgetId) -> Option<usize> {
        Some(self.transform.axis_for(source)?.index())
    }

    pub fn entity_active_id(&self) -> WidgetId {
        self.entity_active
    }

    pub fn transform_expanded(&self, scene: &UiScene) -> bool {
        scene
            .with_widget(self.transform_group, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::Collapse>()
                    .and_then(|group| group.item("transform"))
                    .is_some_and(eui::CollapseItem::is_expanded)
            })
            .unwrap_or(false)
    }

    pub fn transform_group_action(&self, action: &UiAction) -> Option<bool> {
        if action.source != self.transform_group
            || !matches!(
                action.kind,
                UiActionKind::Expanded | UiActionKind::Collapsed
            )
        {
            return None;
        }
        let UiActionValue::Expansion { key, .. } = &action.value else {
            return None;
        };
        (key == "transform").then_some(action.kind == UiActionKind::Expanded)
    }

    pub fn restore_transform_axis(&mut self, axis: usize) {
        self.transform.restore_axis(Axis::from_index(axis));
    }

    pub fn retire_transform_edit(&mut self, ui: &mut DeclarativeUi, axis: usize) {
        self.transform
            .retire_edit(ui.runtime_mut().scene_mut(), Axis::from_index(axis));
    }

    pub fn cancel_author_drafts(&mut self, ui: &mut DeclarativeUi, axis: Option<usize>) {
        let scene = ui.runtime_mut().scene_mut();
        let axis = axis.map(Axis::from_index).or_else(|| {
            self.transform
                .has_unconfirmed_edit(scene)
                .then(|| self.transform.axis_for(scene.focused_widget()?))
                .flatten()
        });
        if let Some(axis) = axis {
            self.transform.retire_edit(scene, axis);
        }
    }

    pub fn has_unconfirmed_author_draft(&self, scene: &UiScene) -> bool {
        self.transform.has_unconfirmed_edit(scene)
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, state: SceneInspectorWidgetState) {
        let theme = ui.theme();
        let writable = state.enabled && state.ready && !state.submitted;
        let scene = ui.runtime_mut().scene_mut();
        patch_widget::<eui::Label>(
            scene,
            self.title,
            |title| title.text() != state.selected_name,
            |title| title.set_text(&state.selected_name),
        );
        let checked = state.entity_active.unwrap_or(false);
        let indeterminate = state.entity_active_mixed;
        patch_widget::<eui::Checkbox>(
            scene,
            self.entity_active,
            |checkbox| {
                checkbox.is_checked() != checked
                    || checkbox.is_indeterminate() != indeterminate
                    || checkbox.is_enabled() != writable
            },
            |checkbox| {
                checkbox.set_checked(checked);
                checkbox.set_indeterminate(indeterminate);
                checkbox.set_enabled(writable);
            },
        );
        for id in [self.entity_visible, self.entity_commands]
            .into_iter()
            .flatten()
        {
            set_visible(scene, id, state.entity_active.is_some());
        }
        set_visible(scene, self.transform_visible, state.show_transform);
        let color = if state.linked_scale {
            theme.palette.accent
        } else {
            theme.palette.muted
        };
        patch_widget::<eui::Button>(
            scene,
            self.scale_link,
            |button| button.is_enabled() != writable || button.style().normal.text_color != color,
            |button| {
                button.set_enabled(writable);
                if button.style().normal.text_color != color {
                    button.style_mut().normal.text_color = color;
                }
            },
        );
        patch_widget::<eui::Dropdown>(
            scene,
            self.transform_menu,
            |menu| {
                menu.is_disabled() == writable || (state.transform_basis_changed && menu.is_open())
            },
            |menu| {
                menu.set_disabled(!writable);
                if state.transform_basis_changed && menu.is_open() {
                    menu.set_open(false);
                }
            },
        );
        self.transform
            .sync(
                scene,
                &theme,
                state.transform,
                state.viewport_transform,
                state.transform_open,
                state.enabled,
                // Gizmo 暂时占用编辑入口时，未受影响的轴无需重写。
                !state.ready && state.viewport_transform.is_none() && !state.submitted,
                state.submitted,
                state.mixed_axes,
            )
            .expect("mounted Scene Transform rows");
        for (id, enabled) in self.write_buttons.into_iter().zip(state.write_enabled) {
            set_button_enabled(scene, id, enabled);
        }
        set_button_enabled(scene, self.import_button, state.import_enabled);
        let status = UiValue::Text(state.status);
        if ui.view_model().get("scene.status") != Some(&status) {
            ui.view_model_mut().insert("scene.status".into(), status);
        }
    }
}

/// 先在只读借用中比较，避免控件值未变时触发一帧绘制。
fn patch_widget<W: Widget + 'static>(
    scene: &mut UiScene,
    id: WidgetId,
    needed: impl FnOnce(&W) -> bool,
    apply: impl FnOnce(&mut W),
) -> Option<bool> {
    if scene.with_widget(id, |widget| {
        widget.as_any().downcast_ref::<W>().is_some_and(needed)
    }) != Some(true)
    {
        return None;
    }
    scene.with_widget_mut_preserving_structure(id, |widget| {
        let widget = widget.as_any_mut().downcast_mut::<W>().unwrap();
        apply(widget);
        widget.invalidation().needs_layout()
    })
}

fn set_visible(scene: &mut UiScene, id: WidgetId, visible: bool) {
    let visibility = if visible {
        eui::WidgetVisibility::Visible
    } else {
        eui::WidgetVisibility::Collapsed
    };
    patch_widget::<eui::Visibility>(
        scene,
        id,
        |widget| widget.visibility() != visibility,
        |widget| widget.set_visibility(visibility),
    );
}

fn set_button_enabled(scene: &mut UiScene, id: WidgetId, enabled: bool) {
    patch_widget::<eui::Button>(
        scene,
        id,
        |button| button.is_enabled() != enabled,
        |button| button.set_enabled(enabled),
    );
}
