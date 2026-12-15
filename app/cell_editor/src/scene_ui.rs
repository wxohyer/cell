//! Narrow Scene presentation adapter: the frontend owns view/Draft state;
//! this Host supplies authorized snapshots and executes Project Commands.
use std::ops::{Deref, DerefMut};

use cell_3d::document::{SceneEntityId, SceneTransform};
use eui::{BuildOutput, DeclarativeError, DeclarativeUi, UiAction};
use scene_editor_frontend::{
    inspector_material::{MaterialActionGate, MaterialDecision},
    scene_ui::{SceneFrameInput, SceneUi as ScenePresentation, SceneUiFrame},
};

use crate::project_controller::{ProjectController, ProjectControllerOutcome};

pub struct SceneUi {
    presentation: ScenePresentation,
}

impl Deref for SceneUi {
    type Target = ScenePresentation;
    fn deref(&self) -> &Self::Target {
        &self.presentation
    }
}
impl DerefMut for SceneUi {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.presentation
    }
}

impl SceneUi {
    pub fn new(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        Ok(Self {
            presentation: ScenePresentation::new(output)?,
        })
    }

    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &ProjectController,
        inspector_is_editor: bool,
        preview_error: Option<&str>,
        viewport_transform: Option<SceneTransform>,
        gizmo_hint: Option<&str>,
    ) {
        self.presentation
            .set_audio_options(controller.scene_audio_options().unwrap_or_default());
        self.presentation
            .set_surface_sources(controller.scene_surface_sources().unwrap_or_default());
        let selected_entities = controller.scene_selected_entities();
        self.presentation.sync(
            ui,
            SceneUiFrame {
                active: controller.active_scene_asset().is_some(),
                snapshot: controller.scene_snapshot(),
                project: controller.current_project_id(),
                scene_asset: controller.active_scene_asset(),
                selected: controller.scene_selected_entity(),
                selected_entities: &selected_entities,
                has_scene_error: controller.scene_error().is_some(),
                edit_ready: controller.scene_edit_ready(),
                pending_author: controller.has_pending_author_operation(),
                write_access: controller.scene_write_access(),
                residency_loading: controller.scene_residency_loading(),
                selected_prefab: controller.scene_selected_prefab().is_some(),
                inspector_is_editor,
                preview_error,
                viewport_transform,
                scene_status: if preview_error.is_none() {
                    gizmo_hint.map_or_else(|| controller.scene_status(), str::to_owned)
                } else {
                    String::new()
                },
            },
            || controller.scene_material_options(),
        );
    }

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
        let decision = self.presentation.material_decision(
            action,
            MaterialActionGate {
                version,
                selected_entity: controller.scene_selected_entity(),
                active_asset: controller.active_scene_asset(),
                editor_active: controller.scene_editor_active(),
                has_scene_error: controller.scene_error().is_some(),
                edit_ready: controller.scene_edit_ready(),
                preview_blocked: false,
                cancelled: false,
            },
        )?;
        Some(match decision {
            MaterialDecision::Rejected => warning("材质面板已改变或暂不可编辑，请重新选择"),
            MaterialDecision::SelectedSlot => status("已选择材质槽"),
            MaterialDecision::Unchanged => status("材质绑定未改变"),
            MaterialDecision::SetBinding(target, value) => {
                controller.scene_set_material_binding(target, value)
            }
        })
    }

    pub(crate) fn submitted_transform(
        &self,
    ) -> Option<(crate::scene_interaction::Lease, SceneTransform)> {
        self.presentation.submitted_transform().map(|draft| {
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

    pub(crate) fn draft_transform(
        &self,
    ) -> Option<(crate::scene_interaction::Lease, SceneTransform)> {
        self.presentation.draft_transform().map(|draft| {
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

    pub fn begin_input(&mut self, input: crate::editor_input::SceneFrameInput) {
        self.presentation.begin_input(SceneFrameInput {
            primary_pressed: input.primary_pressed,
            primary_released: input.primary_released,
            primary_down: input.primary_down,
            cancel_requested: input.cancel_requested,
            window_focused: input.window_focused,
        });
    }

    pub fn transform_action(&mut self, action: &UiAction, _controller: &ProjectController) -> bool {
        self.presentation.transform_action(action)
    }

    pub fn finish_transform(
        &mut self,
        controller: &mut ProjectController,
    ) -> Option<ProjectControllerOutcome> {
        let draft = self.presentation.take_confirmed_transform()?;
        let current = controller.scene_snapshot().map(|snapshot| {
            (
                snapshot.project,
                snapshot.scene_asset,
                snapshot.project_revision,
                snapshot.author_revision,
            )
        });
        if current != Some(draft.version)
            || controller.scene_selected_entity() != Some(draft.entity)
            || !controller.scene_editor_active()
            || controller.scene_error().is_some()
            || controller.active_scene_asset() != Some(draft.version.1)
        {
            return Some(warning("场景或选择已改变，请重新输入变换"));
        }
        let selected_entities = controller.scene_selected_entities();
        let batch = if selected_entities.len() >= 2 {
            controller.scene_snapshot().map(|snapshot| {
                scene_editor_frontend::inspector_transform::apply_transform_draft_to_selection(
                    &snapshot.scene,
                    &selected_entities,
                    draft,
                )
            })
        } else {
            None
        };
        let has_batch_changes = batch.as_ref().is_some_and(|items| !items.is_empty());
        if draft.transform == draft.original && !has_batch_changes {
            return None;
        }
        self.presentation.mark_transform_submitted(draft);
        let result = match batch {
            Some(transforms)
                if transforms.len() >= 2
                    || (transforms.len() == 1 && transforms[0].0 != draft.entity) =>
            {
                controller.scene_set_transforms(transforms)
            }
            _ => controller.scene_set_transform(draft.transform),
        };
        if result.error_code.is_some() || !controller.has_pending_author_operation() {
            self.presentation.reject_submitted_transform();
        }
        Some(result)
    }

    pub fn hierarchy_action(&self, action: &UiAction) -> Option<SceneEntityId> {
        self.presentation.hierarchy_action(action)
    }
}

pub use scene_editor_frontend::scene_ui::preview_failure_status;

pub(crate) fn status(message: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        status: message.into(),
        ..Default::default()
    }
}

pub(crate) fn warning(message: impl Into<String>) -> ProjectControllerOutcome {
    ProjectControllerOutcome {
        editor_warning: true,
        ..status(message)
    }
}
