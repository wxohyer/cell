from pathlib import Path
import subprocess

BASE = '37942780a187ea51926c44ddf19fd4ffd8e624cd'
changed = {}
def read(path):
    if path not in changed:
        original = subprocess.check_output(['git', 'show', f'{BASE}:{path}']).decode()
        actual = Path(path).read_text()
        if actual != original:
            raise RuntimeError(f'Unexpected changes since reviewed baseline: {path}')
        changed[path] = actual
    return changed[path]
def replace(path, old, new, count=1):
    text = read(path)
    if text.count(old) != count:
        raise RuntimeError(f'{path}: expected {count} matches, found {text.count(old)} for {old[:100]!r}')
    changed[path] = text.replace(old, new)
def region(path, start, end, new):
    text = read(path)
    if text.count(start) != 1 or text.count(end) != 1:
        raise RuntimeError(f'Ambiguous region in {path}')
    a, b = text.index(start), text.index(end)
    if b <= a:
        raise RuntimeError(f'Invalid region in {path}')
    changed[path] = text[:a] + new + text[b:]

controller = 'app/cell_editor/src/project_controller.rs'
replace(controller, 'mod scene_loading;\n', 'mod scene_loading;\nmod scene_edit_queue;\n')
replace(controller, '    pending_payload: bool,\n', '    pending_payload: bool,\n    payload_write_access: bool,\n    queued_edit: Option<scene_edit_queue::QueuedSceneEdit>,\n')
replace(controller, '    pub status: String,\n', '    pub status: String,\n    /// Resource-only progress does not invalidate the editor input or toolbar.\n    pub scene_residency_only: bool,\n')
replace(controller, '        self.tasks.is_pending() || self.author_read_requested()\n', '        self.tasks.is_pending() || self.author_read_requested() || self.scene.queued_edit.is_some()\n')
replace(controller, '        self.author_read_requested() || (self.tasks.is_pending() && !self.scene.pending_payload)\n', '        self.author_read_requested()\n            || self.scene.queued_edit.is_some()\n            || (self.tasks.is_pending() && !self.scene.pending_payload)\n')
replace(controller, '    pub fn needs_background_poll(&self) -> bool {\n        self.tasks.is_pending()\n', '    pub fn needs_background_poll(&self) -> bool {\n        self.tasks.is_pending()\n            || self.scene.queued_edit.is_some()\n')
replace(controller, '    /// Busy requests are explicitly rejected; there is no deferred queue of author edits.\n', '    /// A single revision-bound intent may wait for a disposable payload read to drain.\n    /// Other busy requests are explicitly rejected; published writes are never replayed.\n')
replace(controller, '        select_created: bool,\n    ) -> ProjectControllerOutcome {\n        if self.has_pending_operation() {', '        select_created: bool,\n    ) -> ProjectControllerOutcome {\n        if self.scene.pending_payload\n            && self.tasks.is_pending()\n            && !self.author_read_requested()\n            && self.scene.queued_edit.is_none()\n        {\n            return self.queue_scene_edit(request, label, select_created);\n        }\n        if self.has_pending_operation() {')
replace(controller, '    fn start_scene_refresh(&mut self) -> Option<ProjectControllerOutcome> {\n', '    fn start_scene_refresh(&mut self) -> Option<ProjectControllerOutcome> {\n        if self.scene.queued_edit.is_some() {\n            return None;\n        }\n')
replace(controller, '            if self.author_read_requested()\n                && let Some(refresh)', '            if let Some(queued) = self.start_queued_scene_edit(&result) {\n                result = queued;\n            }\n            if self.author_read_requested()\n                && let Some(refresh)')
replace(controller, '        if let Some(result) = self.start_scene_refresh() {\n            return Some(result);\n        }\n', '        if let Some(result) = self.start_queued_scene_edit(&ProjectControllerOutcome::default()) {\n            return Some(result);\n        }\n        if let Some(result) = self.start_scene_refresh() {\n            return Some(result);\n        }\n')

loading = 'app/cell_editor/src/project_controller/scene_loading.rs'
replace(loading, '        let plan = self.scene.load_plan.take();\n', '        let plan = self.scene.load_plan.take();\n        let residency_only = plan.is_some();\n        self.scene.payload_write_access = self.has_project_write_access();\n')
replace(loading, '        let result = self.dispatch_task(\n', '        let mut result = self.dispatch_task(\n')
replace(loading, '        if result.error_code.is_some() {\n', '        result.scene_residency_only = residency_only && result.error_code.is_none();\n        if result.error_code.is_some() {\n')
replace(loading, '    ) -> ProjectControllerOutcome {\n        match result {\n', '    ) -> ProjectControllerOutcome {\n        let residency_only = self.scene.pending_payload;\n        match result {\n')
replace(loading, '                result.status = self.scene_status();\n', '                result.status = self.scene_status();\n                // The terminal transition refreshes capabilities once (for example Import).\n                result.scene_residency_only = residency_only && !progress.complete;\n')

scene = 'app/cell_editor/src/scene_ui.rs'
replace(scene, 'type Version = (db::ProjectId, db::AssetId, ProjectRevision, u64);\n', 'type Version = (db::ProjectId, db::AssetId, ProjectRevision, u64);\ntype TransformOwner = (db::ProjectId, db::AssetId, SceneEntityId);\n')
replace(scene, 'impl TransformDraft {\n', 'impl TransformDraft {\n    fn owner(self) -> TransformOwner {\n        (self.version.0, self.version.1, self.entity)\n    }\n')
replace(scene, '    transform_draft: Option<TransformDraft>,\n', '    transform_draft: Option<TransformDraft>,\n    submitted_transform: Option<TransformDraft>,\n    displayed_transform: Option<TransformDraft>,\n')
replace(scene, '            transform_draft: None,\n', '            transform_draft: None,\n            submitted_transform: None,\n            displayed_transform: None,\n')
region(scene, '    pub fn sync(\n', '    /// Display a viewport-owned unpublished draft;', '''    pub fn sync(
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
            (s.project, s.scene_asset, s.project_revision, s.author_revision)
        });
        let selected = controller.scene_selected_entity();
        let accepted = snapshot.and_then(|s| {
            let entity = selected?;
            Some(TransformDraft::new(version?, entity, *s.scene.transform(entity)?))
        });
        let owner = accepted.map(TransformDraft::owner);
        let owner_changed = self.displayed_transform.map(TransformDraft::owner) != owner;
        let basis_changed = self.displayed_transform.map(|d| d.version) != version;
        if self.transform_draft.is_some_and(|d| {
            Some(d.version) != version || Some(d.owner()) != owner
        }) {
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
        let ready = current.is_some()
            && controller.scene_edit_ready()
            && !self.preview_blocked;
        self.presented_transform = (ready && inspector_is_editor
            && self.submitted_transform.is_none()).then_some(accepted).flatten();
        let visible = self.transform_draft.or(self.submitted_transform).or(accepted);
        self.displayed_transform = visible;
        ui.runtime_mut().scene_mut().with_widget_mut(self.properties_tabs, |widget| {
            widget.as_any_mut().downcast_mut::<eui::TabView>().unwrap()
                .set_active_key(if active && inspector_is_editor { "scene" } else { "other" });
        });
        let enabled = inspector_is_editor && accepted.is_some()
            && controller.scene_write_access() && !self.preview_blocked;
        for (axis, id) in self.transform_inputs.into_iter().enumerate() {
            let value = visible.map(|d| d.value(axis))
                .unwrap_or(if axis >= 6 { 1. } else { 0. });
            ui.runtime_mut().scene_mut().with_widget_mut_preserving_structure(id, |widget| {
                let input = widget.as_any_mut().downcast_mut::<eui::InputNumber>().unwrap();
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
            let enabled = ready && match index {
                1 => controller.scene_selected_prefab().is_some(),
                2 => selected.is_some(),
                3 => current.is_some_and(|s| s.author_dirty),
                _ => true,
            };
            ui.runtime_mut().scene_mut().with_widget_mut_preserving_structure(id, |widget| {
                widget.as_any_mut().downcast_mut::<eui::Button>().unwrap().set_enabled(enabled);
            });
        }
        ui.runtime_mut().scene_mut()
            .with_widget_mut_preserving_structure(self.import_button, |widget| {
                widget.as_any_mut().downcast_mut::<eui::Button>().unwrap().set_enabled(
                    active && controller.scene_write_access()
                        && !controller.has_pending_author_operation()
                        && !controller.scene_residency_loading(),
                );
            });
        let name = snapshot.and_then(|s| selected.and_then(|id| s.scene.entities.get(&id)))
            .map(|entity| entity.name.clone())
            .unwrap_or_else(|| "请选择场景对象".into());
        ui.view_model_mut().insert("scene.selected-name".into(), UiValue::Text(name));
        ui.view_model_mut().insert("scene.status".into(), UiValue::Text(
            preview_error.map_or_else(|| controller.scene_status(), preview_failure_status)
        ));
        self.sync_materials(ui, controller, snapshot, version, inspector_is_editor, ready);
    }

''')
replace(scene, '        let Some(presented) = self.presented_transform else {\n', '        let Some(presented) = self.displayed_transform else {\n')
replace(scene, '                input.set_enabled(false);\n                input.set_value(draft.value(axis));', '                input.set_value(draft.value(axis));\n                input.set_read_only(true);')
replace(scene, '        let changed = self.presented_material.as_ref().map(|p| &p.context) != context.as_ref();\n        if changed {\n            self.material_gesture_blocked |= self.pointer_down;\n            self.material_generation = self\n                .material_generation\n                .checked_add(1)\n                .expect("material presentation generation exhausted");', '''        let mut previous = self.presented_material.as_ref().map(|p| p.context.clone());
        let availability_changed = previous.as_ref().map(|p| p.enabled)
            != context.as_ref().map(|p| p.enabled);
        if let Some(previous) = &mut previous {
            previous.enabled = context.as_ref().is_some_and(|p| p.enabled);
        }
        let changed = previous.as_ref() != context.as_ref();
        if changed || availability_changed {
            if changed {
                self.material_gesture_blocked |= self.pointer_down;
                self.material_generation = self.material_generation.checked_add(1)
                    .expect("material presentation generation exhausted");
            }''')
replace(scene, '                button.set_enabled(enabled && legacy);', '                button.set_enabled(enabled && legacy && !controller.scene_residency_loading());')
replace(scene, '        } else if controller.has_pending_operation() {', '        } else if controller.has_pending_author_operation() {')
replace(scene, '        } else if snapshot.is_some() && !controller.can_modify_project() {', '        } else if snapshot.is_some() && !controller.scene_write_access() {')
replace(scene, '            || !controller.can_modify_project()\n            || controller.has_pending_operation()\n', '            || !controller.scene_edit_ready()\n')
replace(scene, '        Some(controller.scene_set_transform(draft.transform))\n', '''        if draft.transform == draft.original {
            return None;
        }
        self.submitted_transform = Some(draft);
        let result = controller.scene_set_transform(draft.transform);
        if result.error_code.is_some() || !controller.has_pending_author_operation() {
            self.submitted_transform = None;
        }
        Some(result)
''')
replace(scene, '    pub(crate) fn cancel_for_execution(&mut self) {\n', '''    pub(crate) fn submitted_transform(
        &self,
    ) -> Option<(crate::scene_interaction::Lease, SceneTransform)> {
        self.submitted_transform.map(|draft| {
            (crate::scene_interaction::Lease {
                project: draft.version.0,
                asset: draft.version.1,
                revision: draft.version.2,
                author: draft.version.3,
                entity: draft.entity,
            }, draft.transform)
        })
    }

    pub(crate) fn reject_submitted_transform(&mut self) {
        self.submitted_transform = None;
    }

    pub(crate) fn cancel_for_execution(&mut self) {
        self.submitted_transform = None;
''')

number = 'eui/src/widgets/input_number.rs'
replace(number, '    pub fn is_read_only(&self) -> bool {\n', '''    /// Cancel a stale owner/basis gesture without changing availability or stealing focus.
    /// This is not a commit and never emits a ValueChanged action.
    pub fn cancel_edit(&mut self) {
        self.active = None;
        self.dragging = false;
        self.drag_delta = 0.0;
        self.sync_buffer_with_value();
    }

    pub fn is_read_only(&self) -> bool {
''')
changed[number] += '''
#[cfg(test)]
mod owner_reset_tests {
    use super::*;

    #[test]
    fn cancel_edit_preserves_focus_and_availability_without_committing() {
        let mut input = InputNumber::new();
        input.set_value(1.0);
        input.focused = true;
        input.edit_buffer = "25".into();
        input.active = Some(InputRegion::Field);
        input.dragging = true;
        input.cancel_edit();
        assert!(input.is_focused());
        assert!(input.is_enabled());
        assert_eq!(input.value(), 1.0);
        assert_eq!(input.edit_buffer, "1");
        assert!(input.active.is_none());
        assert!(!input.dragging);
    }
}
'''

interaction = 'app/cell_editor/src/scene_interaction.rs'
replace(interaction, '    pub fn has_submission(&self) -> bool {\n', '''    /// Inspector and Gizmo share the same disposable, unconfirmed visual overlay.
    pub fn submit_inspector_transform(&mut self, lease: Lease, value: SceneTransform) {
        self.configure(Some(lease));
        self.cancel_active();
        self.submitted = Some((lease, value));
        self.busy = true;
    }

    pub fn has_submission(&self) -> bool {
''')

documents = 'app/cell_editor/src/editor_documents.rs'
replace(documents, '                    let active = Some(key) == active_key.as_ref();\n                    if let Some(current)', '                    let active = Some(key) == active_key.as_ref();\n                    let busy = controller.has_pending_author_operation();\n                    let writable = controller.scene_write_access();\n                    if let Some(current)')
replace(documents, '        let busy = controller.has_pending_operation();\n        for record in self.records.values_mut() {', '        let busy = controller.has_pending_author_operation();\n        for record in self.records.values_mut() {')
replace(documents, '    pub fn sync_blueprint_toolbar(\n', '''    pub(crate) fn preview_inspector_submission(
        &mut self,
        lease: crate::scene_interaction::Lease,
        value: cell_3d::document::SceneTransform,
    ) {
        if self.project != Some(lease.project) {
            return;
        }
        for record in self.records.values_mut() {
            if record.asset == lease.asset
                && let Surface::Scene { preview, snapshot: Some(snapshot), .. } = &mut record.surface
                && crate::scene_interaction::Lease::new(snapshot, lease.entity) == lease
                && snapshot.scene.entities.contains_key(&lease.entity)
            {
                preview.interaction.submit_inspector_transform(lease, value);
            }
        }
    }

    /// Payload completion updates render input only, not widget identities or capabilities.
    pub(crate) fn sync_scene_residency(&mut self, controller: &ProjectController) {
        let Some(current) = controller.scene_snapshot() else { return; };
        if self.project != Some(current.project) { return; }
        for record in self.records.values_mut() {
            if record.asset == current.scene_asset
                && let Surface::Scene { preview, snapshot, .. } = &mut record.surface
                && snapshot.as_ref().is_some_and(|old| {
                    old.project_revision == current.project_revision
                        && old.author_revision == current.author_revision
                        && (old.residency_generation != current.residency_generation
                            || old.demand != current.demand)
                })
            {
                preview.accept_snapshot(current);
                *snapshot = Some(Arc::new(current.clone()));
            }
        }
    }

    pub fn sync_blueprint_toolbar(
''')

ui = 'app/cell_editor/src/ui.rs'
replace(ui, '    fn apply_project_outcome(&mut self, outcome: ProjectControllerOutcome) {\n', '''    fn apply_project_outcome(&mut self, outcome: ProjectControllerOutcome) {
        if outcome.scene_residency_only && outcome.error_code.is_none()
            && !outcome.discard_submitted_edit
        {
            self.editor_documents.sync_scene_residency(&self.project_controller);
            self.with_workbench_mut(|workbench| {
                workbench.chrome_mut().status_left = outcome.status;
            });
            return;
        }
''')
replace(ui, '        if outcome.discard_submitted_edit {\n', '        if outcome.discard_submitted_edit {\n            self.scene_ui.reject_submitted_transform();\n')
replace(ui, '    fn refresh_scene_ui(&mut self) {\n', '''    fn refresh_scene_ui(&mut self) {
        if let Some((lease, value)) = self.scene_ui.submitted_transform() {
            self.editor_documents.preview_inspector_submission(lease, value);
        }
''')
replace(ui, '                && !self.project_controller.has_pending_operation()\n        });\n        self.editor_documents\n            .update_scene_hover', '                && !self.project_controller.has_pending_author_operation()\n        });\n        self.editor_documents\n            .update_scene_hover')

tests = 'app/cell_editor/src/ui/scene_tests.rs'
replace(tests, 'const SIZE: Vec2 = Vec2::new(1200., 800.);\n', 'const SIZE: Vec2 = Vec2::new(1200., 800.);\n\n#[path = "scene_stability_tests.rs"]\nmod scene_stability;\n')
readme = 'app/cell_editor/README.md'
changed[readme] = read(readme) + '''
## 场景加载与属性提交

资源驻留批次只更新渲染输入与 BottomBar，不重绑 Inspector 或反复切换工具栏。
Inspector 提交保留未确认的显示值，并复用 Gizmo 的临时视觉覆盖；ProjectSession 仍是
唯一作者权威。写入期间输入保持焦点但暂时只读，最终快照到达后交接，失败明确回退。
变换未改变时不启动事务。详情与回归入口见
[场景加载与属性稳定性](docs/scene-inspector-stability.md)。
'''

# All replacements have been checked against the reviewed source before writing any file.
for path, text in changed.items():
    Path(path).write_text(text)
print('Updated:', '\n'.join(changed))
