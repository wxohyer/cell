//! Scene-specific presentation in the unified shell. Session state stays in ProjectController.
use cell_3d::document::{SceneEntityId, SceneTransform};
use eui::{
    BuildOutput, DeclarativeError, DeclarativeUi, UiAction, UiActionKind, UiActionValue,
    UiSelectionKey, WidgetId,
};
use scene_editor::SceneResourceSnapshot;
use scene_editor_frontend::{
    inspector_material::{
        MaterialActionGate, MaterialBindingRows, MaterialDecision, MaterialEditState,
        MaterialTextStatus, MaterialTextSummary, MaterialWidgetIds, sync_widgets,
    },
    inspector_transform::{
        SceneInspectorVersion, TransformDraft, TransformEditState, TransformSync,
    },
    inspector_widgets::{SceneInspectorWidgetState, SceneInspectorWidgets},
};

use crate::project_controller::{ProjectController, ProjectControllerOutcome};

type Version = SceneInspectorVersion;
pub struct SceneUi {
    pub viewport: WidgetId,
    pub hierarchy: WidgetId,
    widgets: SceneInspectorWidgets,
    material_ids: MaterialWidgetIds,
    material_binding_rows: MaterialBindingRows,
    material: MaterialEditState,
    mesh_summary_cache: scene_editor_frontend::inspector::MeshSummaryCache,
    transform: TransformEditState,
    pointer_down: bool,
    cancelled: bool,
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
            widgets: SceneInspectorWidgets::new(output)?,
            material_ids: MaterialWidgetIds::new(output)?,
            material_binding_rows: MaterialBindingRows::new(output)?,
            material: MaterialEditState::default(),
            mesh_summary_cache: Default::default(),
            transform: TransformEditState::default(),
            pointer_down: false,
            cancelled: false,
            preview_blocked: false,
        })
    }

    pub fn set_canvas_ids(&mut self, ids: crate::editor_documents::SceneCanvasIds) {
        self.viewport = ids.viewport;
        self.widgets.set_canvas_ids(ids);
    }

    pub fn material_binding_outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.material_binding_rows.outputs_mut()
    }

    #[cfg(test)]
    pub(crate) fn material_summary_label_ids(&self) -> Option<(WidgetId, WidgetId)> {
        self.material_binding_rows.label_ids()
    }
    #[cfg(test)]
    pub(crate) fn material_pin_status_id(&self) -> Option<WidgetId> {
        self.material_binding_rows.pin_status_id()
    }

    #[cfg(test)]
    pub(crate) fn material_control_id(&self, name: &str) -> Option<WidgetId> {
        let (material, pin) = self.material_binding_rows.control_ids()?;
        match name {
            "scene-material-select" => Some(material),
            "scene-material-pin" => Some(pin),
            _ => None,
        }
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
            self.transform.block_preview(self.pointer_down);
            self.material.block_preview(self.pointer_down);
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
        let ready = current.is_some() && controller.scene_edit_ready() && !self.preview_blocked;
        let projection = self.transform.sync(TransformSync {
            accepted,
            version,
            current: current.is_some(),
            author_pending: controller.has_pending_author_operation(),
            inspector_is_editor,
            pointer_down: self.pointer_down,
            ready,
        });
        let name = snapshot
            .and_then(|snapshot| selected.and_then(|id| snapshot.scene.entities.get(&id)))
            .map(|entity| entity.name.clone())
            .unwrap_or_else(|| "请选择场景对象".into());
        let mesh_summary = self.mesh_summary_cache.present(current, version, selected);
        self.widgets.sync(
            ui,
            SceneInspectorWidgetState {
                active,
                inspector_is_editor,
                visible: projection.visible,
                owner_changed: projection.owner_changed,
                basis_changed: projection.basis_changed,
                enabled: inspector_is_editor
                    && accepted.is_some()
                    && controller.scene_write_access()
                    && !self.preview_blocked,
                ready,
                submitted: self.transform.submitted.is_some(),
                write_enabled: [
                    ready,
                    ready && controller.scene_selected_prefab().is_some(),
                    ready && selected.is_some(),
                    ready && current.is_some_and(|snapshot| snapshot.author_dirty),
                ],
                import_enabled: active
                    && controller.scene_write_access()
                    && !controller.has_pending_author_operation()
                    && !controller.scene_residency_loading(),
                selected_name: name,
                mesh_summary,
                status: preview_error
                    .map_or_else(|| controller.scene_status(), preview_failure_status),
            },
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
        self.widgets
            .show_viewport_draft(ui, self.transform.displayed, transform);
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
        let (context, failure) = self.material.context(
            snapshot,
            version,
            entity,
            inspector_is_editor,
            ready,
            || controller.scene_material_options(),
        );
        let changed = self.material.accept_context(context, self.pointer_down);
        let presented = self.material.presented();
        let text = MaterialTextSummary::from_presentation(
            presented,
            MaterialTextStatus {
                preview_blocked: self.preview_blocked,
                author_pending: controller.has_pending_author_operation(),
                has_snapshot: snapshot.is_some(),
                writable: controller.scene_write_access(),
                entity,
                failure: failure.as_deref(),
            },
        );
        self.material_binding_rows
            .sync(ui, presented, changed, &text)
            .expect("mounted Scene material summary rows");
        sync_widgets(
            ui,
            self.material_ids,
            presented,
            changed,
            !controller.scene_residency_loading(),
            text,
        );
    }

    /// A queued action must retain the exact owner, slot and Catalog choices the user saw.
    /// UI selection keys are presentation-scoped; persistent writes use only typed targets.
    pub fn material_action(
        &mut self,
        action: &UiAction,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let version = controller.scene_snapshot().map(|snapshot| {
            (
                snapshot.project,
                snapshot.scene_asset,
                snapshot.project_revision,
                snapshot.author_revision,
            )
        });
        let decision = self.material.action(
            action,
            self.material_ids
                .action_ids(self.material_binding_rows.control_ids()),
            MaterialActionGate {
                version,
                selected_entity: controller.scene_selected_entity(),
                active_asset: controller.active_scene_asset(),
                editor_active: controller.scene_editor_active(),
                has_scene_error: controller.scene_error().is_some(),
                edit_ready: controller.scene_edit_ready(),
                preview_blocked: self.preview_blocked,
                cancelled: self.cancelled,
            },
        )?;
        Some(match decision {
            MaterialDecision::Rejected => status("材质面板已改变或暂不可编辑，请重新选择"),
            MaterialDecision::SelectedSlot => status("已选择材质槽"),
            MaterialDecision::Unchanged => status("材质绑定未改变"),
            MaterialDecision::EnableBindings => controller.scene_enable_material_bindings(),
            MaterialDecision::SetBinding(target, value) => {
                controller.scene_set_material_binding(target, value)
            }
        })
    }

    pub(crate) fn submitted_transform(
        &self,
    ) -> Option<(crate::scene_interaction::Lease, SceneTransform)> {
        self.transform.submitted.map(|draft| {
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
        self.transform.submitted = None;
    }

    pub(crate) fn cancel_for_execution(&mut self) {
        self.transform.cancel_for_execution();
        self.material.cancel_for_execution();
        self.cancelled = true;
    }

    pub fn begin_input(&mut self, input: crate::editor_input::SceneFrameInput) {
        // Capture what the user actually saw before asynchronous completion or another action
        // in this frame can change selection. A blur action must not acquire a new owner.
        // Reject the whole release frame of an invalidated pointer gesture, including any
        // queued action in it. Once that gesture has ended, fresh keyboard input is independent
        // and must not require another pointer press to become editable.
        let previously_down = self.pointer_down;
        self.pointer_down = input.primary_down;
        self.cancelled = input.cancel_requested || input.window_focused == Some(false);
        self.material.begin_frame(
            previously_down,
            input.primary_down,
            input.primary_released,
            input.primary_pressed,
            self.cancelled,
        );
        self.transform
            .begin_frame(input.primary_pressed, self.pointer_down, self.cancelled);
    }

    pub fn transform_action(&mut self, action: &UiAction, _controller: &ProjectController) -> bool {
        let Some(axis) = self.widgets.axis_for(action.source) else {
            return false;
        };
        if !matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
        ) {
            return false;
        }
        if let UiActionValue::Number(value) = action.value {
            self.transform.update_axis(
                axis,
                value,
                self.preview_blocked || self.cancelled || self.transform.gesture_blocked,
            );
        }
        true
    }

    pub fn finish_transform(
        &mut self,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let draft = self.transform.take_confirmed(
            self.preview_blocked,
            self.pointer_down,
            self.cancelled,
        )?;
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
        self.transform.submitted = Some(draft);
        let result = controller.scene_set_transform(draft.transform);
        if result.error_code.is_some() || !controller.has_pending_author_operation() {
            self.transform.submitted = None;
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

pub(crate) fn status(message: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: message.into(),
        ..Default::default()
    }
}
