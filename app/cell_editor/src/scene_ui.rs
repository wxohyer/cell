//! Scene-specific presentation in the unified shell. Session state stays in ProjectController.
use cell_3d::document::{SceneDocument, SceneEntityId};
use cell_project::ProjectRevision;
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, UiValue, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction};
use math::Vec2;

use crate::project_controller::{ProjectController, ProjectControllerOutcome};
use crate::scene_preview::ScenePreview;

type Version = (db::ProjectId, db::AssetId, ProjectRevision, u64);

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
    }

    pub fn begin_input(&mut self, input: &eui::UiInputFrame) {
        // Capture what the user actually saw before asynchronous completion or another action
        // in this frame can change selection. A blur action must not acquire a new owner.
        self.frame_position = self.presented_position;
        self.pointer_down = input.pointer_down();
        if input.pointer_pressed() {
            self.position_gesture_blocked = false;
        }
        self.cancelled = input.cancel_requested() || input.window_focused() == Some(false);
        if self.cancelled {
            self.position_draft = None;
            self.position_gesture_blocked = self.pointer_down;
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
