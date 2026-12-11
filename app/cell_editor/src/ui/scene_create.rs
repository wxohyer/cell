//! Scene create-menu authorization. The menu owns view state; Project Command owns edits.
use super::*;
use cell_3d::{
    document::{SceneCamera, SceneTransform},
    light::{AreaLight, PunctualLight},
};
use scene_editor::SceneEditRequest;
use scene_editor_frontend::scene_create_menu::{SceneCreateKind, SceneCreateMenu};

#[derive(Clone, Copy)]
pub(super) struct Lease {
    project: db::ProjectId,
    asset: db::AssetId,
    revision: cell_project::ProjectRevision,
    author_revision: u64,
    viewport: WidgetId,
    menu: WidgetId,
    bounds: math::Rect,
    transform: SceneTransform,
}

impl CellEditor {
    pub(super) fn cancel_scene_create(&mut self) {
        if let Some(lease) = self.scene_create_lease.take() {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(lease.menu, |widget| {
                    if let Some(menu) = widget.as_any_mut().downcast_mut::<SceneCreateMenu>() {
                        menu.close();
                    }
                });
        }
    }

    pub(super) fn retire_scene_create_if_stale(&mut self) {
        let Some(lease) = self.scene_create_lease else {
            return;
        };
        let current = self.project_controller.scene_snapshot();
        let valid = current.is_some_and(|snapshot| {
            snapshot.project == lease.project
                && snapshot.scene_asset == lease.asset
                && snapshot.project_revision == lease.revision
                && snapshot.author_revision == lease.author_revision
        }) && self
            .editor_documents
            .active_scene_ids()
            .is_some_and(|ids| ids.viewport == lease.viewport && ids.create_menu == lease.menu)
            && self.project_controller.active_scene_asset() == Some(lease.asset)
            && self.project_controller.can_modify_project()
            && !self.project_controller.has_pending_operation();
        if !valid {
            self.cancel_scene_create();
        }
    }

    pub(super) fn open_scene_create_menu_at(
        &mut self,
        position: Option<Vec2>,
        mode: SceneMenuMode,
    ) -> bool {
        self.cancel_scene_create();
        let Some(ids) = self.editor_documents.active_scene_ids() else {
            return false;
        };
        let Some(snapshot) = self.project_controller.scene_snapshot() else {
            return false;
        };
        if self.project_controller.active_scene_asset() != Some(snapshot.scene_asset)
            || self.project_controller.has_pending_operation()
            || !self.project_controller.can_modify_project()
            || self.preview_error.is_some()
        {
            return false;
        }
        let Some(bounds) = self
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.viewport, |widget| widget.bounds())
        else {
            return false;
        };
        let local_pos = position.unwrap_or_else(|| bounds.size() * 0.5);
        let Ok(transform) = self
            .editor_documents
            .active_scene_creation_transform(&self.declarative, local_pos)
        else {
            return false;
        };
        let lease = Lease {
            project: snapshot.project,
            asset: snapshot.scene_asset,
            revision: snapshot.project_revision,
            author_revision: snapshot.author_revision,
            viewport: ids.viewport,
            menu: ids.create_menu,
            bounds,
            transform,
        };
        let opened = self
            .declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(ids.create_menu, |widget| {
                let menu = widget
                    .as_any_mut()
                    .downcast_mut::<SceneCreateMenu>()
                    .expect("SceneCreateMenu factory");
                match mode {
                    SceneMenuMode::Add => menu.open(bounds.min + local_pos, bounds, true),
                    SceneMenuMode::CurveContext => {
                        menu.open_curve_context(bounds.min + local_pos, bounds, true)
                    }
                    SceneMenuMode::HandleType => {
                        menu.open_handle_type_menu(bounds.min + local_pos, bounds, true)
                    }
                }
            })
            .is_some();
        self.scene_create_lease = opened.then_some(lease);
        opened
    }

    pub(super) fn focus_scene_viewport_for_transform(&mut self, input: &eui::UiInputFrame) {
        if !self.project_controller.scene_editor_active()
            || !self.editor_area_visible()
            || self.application_run_ui.running()
            || self.project_controller.scene_selected_entity().is_none()
        {
            return;
        }
        let scene = self.declarative.runtime().scene();
        if scene.overlay_keyboard_owned()
            || scene.focused_widget().is_some_and(|id| id != self.scene_ui.hierarchy)
        {
            return;
        }
        let Some(ids) = self.editor_documents.active_scene_ids() else {
            return;
        };
        let Some(pointer) = input.pointer_position() else {
            return;
        };
        let in_viewport = scene.with_widget(ids.viewport, |widget| {
            let bounds = widget.bounds();
            pointer.x >= bounds.min.x && pointer.x < bounds.max.x
                && pointer.y >= bounds.min.y && pointer.y < bounds.max.y
        }).unwrap_or(false);
        if !in_viewport || scene.overlay_manager().topmost_blocking(pointer).is_some()
        {
            return;
        }
        // 从层级选中后，光标回到视口即可启动变换，属性输入框仍保留键盘焦点。
        let starts_transform = input.events().iter().any(|event| {
            let modifiers = event.modifiers;
            !modifiers.control && !modifiers.command && !modifiers.alt && !modifiers.shift
                && matches!(&event.kind,
                    input::UiInputEventKind::Key {
                        key: input::UiInputKey::Character(key),
                        pressed: true,
                        repeat: false,
                    } if matches!(key.as_str(), "g" | "r" | "s"))
        });
        if starts_transform {
            self.declarative.runtime_mut().scene_mut().request_focus(ids.viewport);
        }
    }

    pub(super) fn handle_scene_curve_shortcuts(&mut self, input: &eui::UiInputFrame) -> bool {
        self.editor_documents
            .set_scene_shift_down(input.modifiers().shift);
        self.editor_documents
            .set_scene_ctrl_down(input.modifiers().control || input.modifiers().command);
        if !self.project_controller.scene_editor_active()
            || !self.editor_area_visible()
            || self.declarative.runtime().scene().overlay_keyboard_owned()
            || self.application_run_ui.running()
            || self.preview_error.is_some()
            || self.project_controller.has_pending_author_operation()
            || self.editor_documents.scene_object_modal_active()
        {
            return false;
        }
        let focused = self.declarative.runtime().scene().focused_widget();
        let viewport_allowed = focused.is_none()
            || focused == Some(self.scene_ui.viewport)
            || focused == Some(self.scene_ui.hierarchy);
        if !viewport_allowed {
            return false;
        }
        let viewport_pointer = self
            .editor_documents
            .active_scene_ids()
            .and_then(|ids| {
                let bounds = self
                    .declarative
                    .runtime()
                    .scene()
                    .with_widget(ids.viewport, |w| w.bounds())?;
                let p = input.pointer_position()?;
                Some(p - bounds.min)
            });

        use input::{UiInputCommand, UiInputEventKind, UiInputKey};
        use scene_editor_frontend::parametric_gizmo::CurveModalOp;
        use scene_editor_frontend::scene_create_menu::CurveEditOp;

        let mut handled_any = false;
        for event in input.events() {
            match &event.kind {
                UiInputEventKind::Command {
                    command: UiInputCommand::Cut,
                    ..
                } if self.editor_documents.scene_curve_control_mode().is_some()
                    && !self.editor_documents.scene_curve_modal_active() =>
                {
                    if let Some(outcome) = self.editor_documents.apply_scene_curve_edit_op(
                        CurveEditOp::DissolveVertices,
                        viewport_pointer,
                        &mut self.project_controller,
                    ) {
                        self.apply_project_outcome(outcome);
                        handled_any = true;
                    }
                }
                UiInputEventKind::Key {
                    key,
                    pressed: true,
                    repeat: false,
                } => {
                    let mods = event.modifiers;
                    let ctrl = mods.control || mods.command;
                    match key {
                        UiInputKey::Tab if !ctrl && !mods.alt && !mods.shift => {
                            if self.editor_documents.toggle_scene_curve_edit_mode() {
                                handled_any = true;
                            }
                        }
                        UiInputKey::Tab if mods.shift && !ctrl && !mods.alt => {
                            self.handle_scene_command("scene-snap-toggle");
                            handled_any = true;
                        }
                        UiInputKey::Enter if self.editor_documents.scene_curve_modal_active() => {
                            if let Some(outcome) = self
                                .editor_documents
                                .confirm_scene_curve_modal(&mut self.project_controller)
                            {
                                self.apply_project_outcome(outcome);
                            }
                            handled_any = true;
                        }
                        UiInputKey::Backspace
                            if self.editor_documents.scene_curve_modal_active() =>
                        {
                            self.editor_documents.scene_curve_modal_pop_numeric();
                            handled_any = true;
                        }
                        UiInputKey::Delete
                            if self.editor_documents.scene_curve_control_mode().is_some()
                                && !self.editor_documents.scene_curve_modal_active() =>
                        {
                            if let Some(outcome) = self.editor_documents.apply_scene_curve_edit_op(
                                CurveEditOp::DeleteVertices,
                                viewport_pointer,
                                &mut self.project_controller,
                            ) {
                                self.apply_project_outcome(outcome);
                                handled_any = true;
                            }
                        }
                        UiInputKey::Character(ch) => {
                            let lower = ch.to_ascii_lowercase();
                            if lower == "a" && mods.shift && !ctrl && !mods.alt {
                                if self.open_scene_create_menu_at(
                                    viewport_pointer,
                                    SceneMenuMode::Add,
                                ) {
                                    handled_any = true;
                                }
                                continue;
                            }
                            if self.editor_documents.scene_curve_control_mode().is_none() {
                                if !ctrl && !mods.alt && !mods.shift {
                                    match lower.as_str() {
                                        "," => {
                                            self.handle_scene_command("scene-space-toggle");
                                            handled_any = true;
                                        }
                                        "." => {
                                            self.handle_scene_command("scene-pivot-cycle");
                                            handled_any = true;
                                        }
                                        "h" if self.project_controller.can_modify_project() => {
                                            let selected = self
                                                .project_controller
                                                .scene_selected_entities();
                                            let to_hide: Vec<_> = self
                                                .project_controller
                                                .scene_snapshot()
                                                .map(|snapshot| {
                                                    selected
                                                        .into_iter()
                                                        .filter(|id| {
                                                            snapshot
                                                                .scene
                                                                .entities
                                                                .get(id)
                                                                .is_some_and(|e| e.active)
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            if !to_hide.is_empty() {
                                                let outcome =
                                                    self.project_controller.scene_submit_edit(
                                                        SceneEditRequest::SetEntitiesActive {
                                                            entities: to_hide,
                                                            active: false,
                                                        },
                                                        "隐藏选中对象",
                                                        false,
                                                    );
                                                self.apply_project_outcome(outcome);
                                                handled_any = true;
                                            }
                                        }
                                        "a" => {
                                            let all: Vec<_> = self
                                                .project_controller
                                                .scene_snapshot()
                                                .map(|s| s.scene.entities.keys().copied().collect())
                                                .unwrap_or_default();
                                            if !all.is_empty() {
                                                let primary = self
                                                    .project_controller
                                                    .scene_selected_entity()
                                                    .filter(|id| all.contains(id))
                                                    .or_else(|| all.first().copied());
                                                let outcome = self
                                                    .project_controller
                                                    .select_scene_entities(all, primary);
                                                self.apply_project_outcome(outcome);
                                                handled_any = true;
                                            }
                                        }
                                        "f" => {
                                            let selected = self
                                                .project_controller
                                                .scene_selected_entities();
                                            match self
                                                .editor_documents
                                                .frame_scene_entities(&mut self.declarative, &selected)
                                            {
                                                Ok(true) => handled_any = true,
                                                Ok(false) => {}
                                                Err(error) => {
                                                    self.apply_project_outcome(
                                                        crate::scene_ui::status(error),
                                                    );
                                                    handled_any = true;
                                                }
                                            }
                                        }
                                        _ => {}
                                    }
                                } else if mods.shift && !ctrl && !mods.alt && lower == "f" {
                                    match self
                                        .editor_documents
                                        .frame_scene_entities(&mut self.declarative, &[])
                                    {
                                        Ok(true) => handled_any = true,
                                        Ok(false) => {}
                                        Err(error) => {
                                            self.apply_project_outcome(crate::scene_ui::status(
                                                error,
                                            ));
                                            handled_any = true;
                                        }
                                    }
                                } else if mods.alt && !ctrl && !mods.shift {
                                    match lower.as_str() {
                                        "h" if self.project_controller.can_modify_project() => {
                                            let hidden: Vec<_> = self
                                                .project_controller
                                                .scene_snapshot()
                                                .map(|snapshot| {
                                                    snapshot
                                                        .scene
                                                        .entities
                                                        .values()
                                                        .filter(|e| !e.active)
                                                        .map(|e| e.id)
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            if !hidden.is_empty() {
                                                let outcome =
                                                    self.project_controller.scene_submit_edit(
                                                        SceneEditRequest::SetEntitiesActive {
                                                            entities: hidden,
                                                            active: true,
                                                        },
                                                        "显示全部隐藏对象",
                                                        false,
                                                    );
                                                self.apply_project_outcome(outcome);
                                                handled_any = true;
                                            }
                                        }
                                        "a" => {
                                            if !self
                                                .project_controller
                                                .scene_selected_entities()
                                                .is_empty()
                                            {
                                                let outcome = self
                                                    .project_controller
                                                    .clear_scene_selection();
                                                self.apply_project_outcome(outcome);
                                                handled_any = true;
                                            }
                                        }
                                        _ => {}
                                    }
                                } else if ctrl && !mods.alt && !mods.shift && lower == "i" {
                                    let current =
                                        self.project_controller.scene_selected_entities();
                                    let inverted: Vec<_> = self
                                        .project_controller
                                        .scene_snapshot()
                                        .map(|snapshot| {
                                            snapshot
                                                .scene
                                                .entities
                                                .keys()
                                                .copied()
                                                .filter(|id| !current.contains(id))
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    let primary = inverted.first().copied();
                                    let outcome = if inverted.is_empty() {
                                        self.project_controller.clear_scene_selection()
                                    } else {
                                        self.project_controller
                                            .select_scene_entities(inverted, primary)
                                    };
                                    self.apply_project_outcome(outcome);
                                    handled_any = true;
                                }
                                continue;
                            }
                            if self.editor_documents.scene_curve_modal_active() {
                                let axis = match lower.as_str() {
                                    "x" => Some(0),
                                    "y" => Some(1),
                                    "z" => Some(2),
                                    _ => None,
                                };
                                if let Some(axis) = axis
                                    && !ctrl
                                    && !mods.alt
                                {
                                    if mods.shift {
                                        handled_any |= self
                                            .editor_documents
                                            .scene_curve_modal_toggle_plane(axis);
                                    } else {
                                        handled_any |= self
                                            .editor_documents
                                            .scene_curve_modal_toggle_axis(axis);
                                    }
                                } else if !ctrl
                                    && !mods.alt
                                    && ch.chars().count() == 1
                                    && let Some(c) = ch.chars().next()
                                    && (c.is_ascii_digit() || c == '.' || c == '-')
                                {
                                    handled_any |= self
                                        .editor_documents
                                        .scene_curve_modal_push_numeric(c);
                                }
                                continue;
                            }
                            match lower.as_str() {
                                "g" if !ctrl && !mods.alt && !mods.shift => {
                                    match self.editor_documents.begin_scene_curve_modal(
                                        CurveModalOp::Grab,
                                        viewport_pointer,
                                    ) {
                                        Ok(()) => handled_any = true,
                                        Err(e) => {
                                            self.apply_project_outcome(crate::scene_ui::status(e))
                                        }
                                    }
                                }
                                "r" if !ctrl && !mods.alt && !mods.shift => {
                                    match self.editor_documents.begin_scene_curve_modal(
                                        CurveModalOp::Rotate,
                                        viewport_pointer,
                                    ) {
                                        Ok(()) => handled_any = true,
                                        Err(e) => {
                                            self.apply_project_outcome(crate::scene_ui::status(e))
                                        }
                                    }
                                }
                                "s" if !ctrl && !mods.shift => {
                                    let op = if mods.alt {
                                        CurveModalOp::Radius
                                    } else {
                                        CurveModalOp::Scale
                                    };
                                    match self
                                        .editor_documents
                                        .begin_scene_curve_modal(op, viewport_pointer)
                                    {
                                        Ok(()) => handled_any = true,
                                        Err(e) => {
                                            self.apply_project_outcome(crate::scene_ui::status(e))
                                        }
                                    }
                                }
                                "t" if ctrl && !mods.alt && !mods.shift => {
                                    match self.editor_documents.begin_scene_curve_modal(
                                        CurveModalOp::Tilt,
                                        viewport_pointer,
                                    ) {
                                        Ok(()) => handled_any = true,
                                        Err(e) => {
                                            self.apply_project_outcome(crate::scene_ui::status(e))
                                        }
                                    }
                                }
                                "t" if mods.alt && !ctrl && !mods.shift => {
                                    if let Some(outcome) =
                                        self.editor_documents.apply_scene_curve_edit_op(
                                            CurveEditOp::ClearTilt,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "e" if !ctrl && !mods.alt && !mods.shift => {
                                    if let Some(outcome) =
                                        self.editor_documents.apply_scene_curve_edit_op(
                                            CurveEditOp::Extrude,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "d" if mods.shift && !ctrl && !mods.alt => {
                                    if let Some(outcome) =
                                        self.editor_documents.apply_scene_curve_edit_op(
                                            CurveEditOp::Duplicate,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "v" if !ctrl && !mods.alt && !mods.shift => {
                                    if self.open_scene_create_menu_at(
                                        viewport_pointer,
                                        SceneMenuMode::HandleType,
                                    ) {
                                        handled_any = true;
                                    }
                                }
                                "f" if !ctrl && !mods.alt && !mods.shift => {
                                    if let Some(outcome) =
                                        self.editor_documents.apply_scene_curve_edit_op(
                                            CurveEditOp::MakeSegment,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "c" if mods.alt && !ctrl && !mods.shift => {
                                    if let Some(outcome) =
                                        self.editor_documents.apply_scene_curve_edit_op(
                                            CurveEditOp::ToggleCyclic,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "x" if !mods.alt && !mods.shift => {
                                    let op = if ctrl {
                                        CurveEditOp::DissolveVertices
                                    } else {
                                        CurveEditOp::DeleteVertices
                                    };
                                    if let Some(outcome) = self
                                        .editor_documents
                                        .apply_scene_curve_edit_op(
                                            op,
                                            viewport_pointer,
                                            &mut self.project_controller,
                                        )
                                    {
                                        self.apply_project_outcome(outcome);
                                        handled_any = true;
                                    }
                                }
                                "a" if mods.alt && !ctrl && !mods.shift => {
                                    handled_any |= self.editor_documents.scene_curve_deselect_all();
                                }
                                "a" if !ctrl && !mods.alt && !mods.shift => {
                                    handled_any |= self.editor_documents.scene_curve_select_all();
                                }
                                "i" if ctrl && !mods.alt && !mods.shift => {
                                    handled_any |=
                                        self.editor_documents.scene_curve_invert_selection();
                                }
                                "l" if !ctrl && !mods.alt && !mods.shift => {
                                    handled_any |= self.editor_documents.scene_curve_select_linked();
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if handled_any {
            self.refresh_scene_ui();
        }
        handled_any
    }

    pub(super) fn scene_create_action(&mut self, action: &eui::UiAction) -> bool {
        let ids = self.editor_documents.active_scene_ids();
        if let Some((_ids, position)) = ids.and_then(|ids| {
            eui_components::ImageViewport::context_position_from_ui(action, ids.viewport)
                .map(|point| (ids, point))
        }) {
            if self.editor_documents.scene_curve_modal_active()
                || self.editor_documents.scene_blocks_context_menu()
            {
                return true;
            }
            let mode = if self.editor_documents.scene_curve_control_mode().is_some() {
                SceneMenuMode::CurveContext
            } else {
                SceneMenuMode::Add
            };
            self.open_scene_create_menu_at(Some(position), mode);
            return true;
        }

        let Some(lease) = self.scene_create_lease else {
            return false;
        };
        let menu_action = self
            .declarative
            .runtime()
            .scene()
            .with_widget(lease.menu, |widget| {
                let menu = widget.as_any().downcast_ref::<SceneCreateMenu>()?;
                Some((
                    menu.kind_for_action(action),
                    menu.curve_op_for_action(action),
                    menu.is_dismissal(action),
                ))
            })
            .flatten();
        let Some((kind, curve_op, dismissed)) = menu_action else {
            return false;
        };
        if !dismissed && kind.is_none() && curve_op.is_none() {
            return false;
        }
        self.scene_create_lease = None;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(lease.menu, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<SceneCreateMenu>()
                    .expect("SceneCreateMenu factory")
                    .close();
            });
        if let Some(op) = curve_op {
            if let Some(outcome) = self.editor_documents.apply_scene_curve_edit_op(
                op,
                None,
                &mut self.project_controller,
            ) {
                self.apply_project_outcome(outcome);
            }
            self.refresh_scene_ui();
            return true;
        }
        let Some(kind) = kind else {
            return true;
        };
        let current = self.project_controller.scene_snapshot();
        let valid = current.is_some_and(|snapshot| {
            snapshot.project == lease.project
                && snapshot.scene_asset == lease.asset
                && snapshot.project_revision == lease.revision
                && snapshot.author_revision == lease.author_revision
        }) && self.project_controller.active_scene_asset() == Some(lease.asset)
            && self
                .editor_documents
                .active_scene_ids()
                .is_some_and(|ids| ids.viewport == lease.viewport && ids.create_menu == lease.menu)
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(lease.viewport, |widget| widget.bounds() == lease.bounds)
                .unwrap_or(false)
            && !self.project_controller.has_pending_operation()
            && self.project_controller.can_modify_project()
            && self.preview_error.is_none();
        if !valid {
            self.apply_project_outcome(crate::scene_ui::status("场景或视口已改变，请重新创建"));
            return true;
        }
        let (request, label) = create_request(kind, None, lease.transform);
        self.inspector_owner = InspectorOwner::Editor;
        let outcome = self
            .project_controller
            .scene_submit_edit(request, label, true);
        self.apply_project_outcome(outcome);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SceneMenuMode {
    Add,
    CurveContext,
    HandleType,
}

pub(super) fn create_request(
    kind: SceneCreateKind,
    parent: Option<cell_3d::document::SceneEntityId>,
    transform: SceneTransform,
) -> (SceneEditRequest, &'static str) {
    use cell_3d::audio::AudioPreset;
    use cell_3d::parametric::{CurvePreset, ParametricMeshKind};
    let audio = match kind {
        SceneCreateKind::SpatialAudio => Some((AudioPreset::SpatialEffect, "空间音效")),
        SceneCreateKind::AmbientAudio => Some((AudioPreset::Ambient, "环境声音")),
        SceneCreateKind::MusicAudio => Some((AudioPreset::Music, "背景音乐")),
        SceneCreateKind::NarrationAudio => Some((AudioPreset::Narration, "解说声音")),
        _ => None,
    };
    if let Some((preset, name)) = audio {
        return (
            SceneEditRequest::CreateAudioSource {
                parent,
                name: name.into(),
                source: preset.source(),
                transform,
            },
            "创建声音源",
        );
    }
    let mesh = match kind {
        SceneCreateKind::Plane => Some(ParametricMeshKind::Plane),
        SceneCreateKind::Cube => Some(ParametricMeshKind::Cube),
        SceneCreateKind::Circle => Some(ParametricMeshKind::Circle),
        SceneCreateKind::UvSphere => Some(ParametricMeshKind::UvSphere),
        SceneCreateKind::Cylinder => Some(ParametricMeshKind::Cylinder),
        SceneCreateKind::Cone => Some(ParametricMeshKind::Cone),
        SceneCreateKind::Torus => Some(ParametricMeshKind::Torus),
        SceneCreateKind::Grid => Some(ParametricMeshKind::Grid),
        _ => None,
    };
    if let Some(mesh) = mesh {
        return (
            SceneEditRequest::CreateParametricMesh {
                parent,
                name: kind.name().into(),
                mesh: mesh.default_mesh(),
                transform,
            },
            kind.command_label(),
        );
    }
    let curve = match kind {
        SceneCreateKind::BezierCurve => Some(CurvePreset::BezierCurve),
        SceneCreateKind::BezierCircle => Some(CurvePreset::BezierCircle),
        SceneCreateKind::NurbsCurve => Some(CurvePreset::NurbsCurve),
        SceneCreateKind::NurbsCircle => Some(CurvePreset::NurbsCircle),
        SceneCreateKind::Path => Some(CurvePreset::Path),
        _ => None,
    };
    if let Some(curve) = curve {
        return (
            SceneEditRequest::CreateCurve {
                parent,
                name: kind.name().into(),
                curve: curve.default_curve(&mut cell_id::SystemIdGenerator),
                transform,
            },
            kind.command_label(),
        );
    }
    let color_linear = [1.0, 1.0, 1.0];
    match kind {
        SceneCreateKind::Point => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "点光源".into(),
                light: PunctualLight::Point {
                    color_linear,
                    intensity_candela: 100.0,
                    range_meters: Some(10.0),
                },
                transform,
            },
            "创建点光源",
        ),
        SceneCreateKind::Sun => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "太阳光".into(),
                light: PunctualLight::Directional {
                    color_linear,
                    illuminance_lux: 3.0,
                },
                transform,
            },
            "创建太阳光",
        ),
        SceneCreateKind::Spot => (
            SceneEditRequest::CreateLightAt {
                parent,
                name: "聚光灯".into(),
                light: PunctualLight::Spot {
                    color_linear,
                    intensity_candela: 1000.0,
                    range_meters: Some(20.0),
                    inner_cone_angle_rad: 15.0_f64.to_radians(),
                    outer_cone_angle_rad: 22.5_f64.to_radians(),
                },
                transform,
            },
            "创建聚光灯",
        ),
        SceneCreateKind::Area => (
            SceneEditRequest::CreateAreaLight {
                parent,
                name: "面光源".into(),
                light: AreaLight {
                    color_linear,
                    luminous_flux_lm: 500.0,
                    width_meters: 2.0,
                    height_meters: 1.0,
                },
                transform,
            },
            "创建面光源",
        ),
        kind @ (SceneCreateKind::OrbitCamera
        | SceneCreateKind::PlanarMoveCamera
        | SceneCreateKind::FlyCamera) => {
            use cell_3d::camera_controller::CameraControllerKind;
            let controller = match kind {
                SceneCreateKind::OrbitCamera => CameraControllerKind::Orbit,
                SceneCreateKind::PlanarMoveCamera => CameraControllerKind::PlanarMove,
                _ => CameraControllerKind::Fly,
            };
            (
                SceneEditRequest::CreateControlledCamera {
                    parent,
                    name: kind.name().into(),
                    camera: SceneCamera::perspective_default(),
                    controller: controller.default_config(),
                    transform,
                },
                kind.command_label(),
            )
        }
        SceneCreateKind::SpatialAudio
        | SceneCreateKind::AmbientAudio
        | SceneCreateKind::MusicAudio
        | SceneCreateKind::NarrationAudio => unreachable!("audio presets handled above"),
        SceneCreateKind::Camera => (
            SceneEditRequest::CreateCamera {
                parent,
                name: "相机".into(),
                camera: SceneCamera::perspective_default(),
                transform,
            },
            "创建相机",
        ),
        _ => unreachable!("parametric creation choices were handled above"),
    }
}
