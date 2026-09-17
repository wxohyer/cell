from pathlib import Path
import subprocess

BASE = '619db84ff0108e7bc16b0041eec1e8d90f07c684'
changed = {}
def read(path):
    if path not in changed:
        original = subprocess.check_output(['git', 'show', f'{BASE}:{path}']).decode()
        if Path(path).read_text() != original:
            raise RuntimeError(f'Unexpected source changes: {path}')
        changed[path] = original
    return changed[path]
def replace(path, old, new, count=1):
    text = read(path)
    if text.count(old) != count:
        raise RuntimeError(f'{path}: expected {count} matches, got {text.count(old)}: {old[:100]!r}')
    changed[path] = text.replace(old, new)

controller = 'app/cell_editor/src/project_controller.rs'
replace(controller, '    payload_write_access: bool,', '    presentation_write_access: bool,')
replace(controller, '        self.cancel_background_reads();\n        match self.tasks.dispatch(factory) {', '''        if !self.tasks.is_pending() {
            // Web temporarily lends its resource cell to reads and writes. Preserve the
            // last known access only for presentation while our own task owns that cell.
            self.scene.presentation_write_access = self.has_project_write_access();
        }
        self.cancel_background_reads();
        match self.tasks.dispatch(factory) {''', 2)
loading = 'app/cell_editor/src/project_controller/scene_loading.rs'
replace(loading, '        self.scene.payload_write_access = self.has_project_write_access();\n', '')
queue = 'app/cell_editor/src/project_controller/scene_edit_queue.rs'
replace(queue, '''        if self.scene.pending_payload && self.tasks.is_pending() {
            self.scene.payload_write_access
        } else {
            self.has_project_write_access()
        }''', '''        self.session.as_ref().is_some_and(|session| {
            presentation_write_access(
                session.access_mode(),
                self.tasks.is_pending(),
                self.scene.presentation_write_access,
            )
        })''')
replace(queue, '        self.scene.payload_write_access = self.has_project_write_access();', '        self.scene.presentation_write_access = self.has_project_write_access();')
changed[queue] += '''
// This fallback is deliberately narrower than caching permissions in general. A live
// read-only answer or any real failure wins; Busy without an owned task also fails closed.
fn presentation_write_access(
    access: Result<ProjectAccessMode, ProjectSessionPortError>,
    task_pending: bool,
    previous: bool,
) -> bool {
    match access {
        Ok(mode) => mode == ProjectAccessMode::Writable,
        Err(error) if error.code() == ProjectSessionErrorCode::Busy && task_pending => previous,
        Err(_) => false,
    }
}

#[cfg(test)]
mod access_tests {
    use super::*;

    fn failure(code: ProjectSessionErrorCode) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        Err(ProjectSessionPortError::new(code, "access test", "injected"))
    }

    #[test]
    fn web_resource_busy_preserves_only_the_owned_task_presentation() {
        assert!(presentation_write_access(failure(ProjectSessionErrorCode::Busy), true, true));
        assert!(!presentation_write_access(failure(ProjectSessionErrorCode::Busy), true, false));
        assert!(!presentation_write_access(failure(ProjectSessionErrorCode::Busy), false, true));
    }

    #[test]
    fn real_readonly_and_permission_failures_override_cached_access() {
        assert!(!presentation_write_access(Ok(ProjectAccessMode::ReadOnly), true, true));
        for code in [ProjectSessionErrorCode::PermissionDenied, ProjectSessionErrorCode::FaultedSession] {
            assert!(!presentation_write_access(failure(code), true, true));
        }
    }

    #[test]
    fn a_live_writable_answer_does_not_inherit_stale_readonly_presentation() {
        assert!(presentation_write_access(Ok(ProjectAccessMode::Writable), false, false));
        assert!(presentation_write_access(Ok(ProjectAccessMode::Writable), true, false));
    }
}
'''
documents = 'app/cell_editor/src/editor_documents.rs'
replace(documents, '''                let owner = if !blocked
                    && controller.has_project_write_access()''', '''                let owner = if !blocked
                    && controller.scene_write_access()''')
material_tests = 'app/cell_editor/src/ui/scene_material_tests.rs'
replace(material_tests, '''            .schema_version,
        cell_3d::document::SCENE_EFFECTS_SCHEMA_VERSION
    );''', '''            .schema_version,
        cell_3d::document::SCENE_GAUSSIAN_SCHEMA_VERSION
    );''')
doc = 'app/cell_editor/docs/scene-inspector-stability.md'
changed[doc] = read(doc) + '''
## Web 临时借用与权限显示

WebResourceCell 在作者读写期间可能使 access_mode 暂时返回 Busy。这不等于权限撤销：
仅在本控制器持有运行中任务且错误为 Busy 时，显示层沿用派发前的可写状态；
明确只读、PermissionDenied、故障及空闲时的 Busy 均不使用该回退。
Inspector 与 Gizmo 使用同一呈现规则，作品提交仍经过 Session 的实时权限校验。
相关纯状态回归位于 `project_controller::scene_edit_queue::access_tests`。

材质 Inspector 的共享测试夹具仍断言迁移到旧 Effects v4，而应用已经注册 Gaussian v5
适配器。本分支将夹具的精确版本断言更新为 `SCENE_GAUSSIAN_SCHEMA_VERSION`，
保留其余迁移、权限、输入归属、撤销和保存重开断言，不跳过材质交互测试。
'''
for path, text in changed.items():
    Path(path).write_text(text)
print('Updated:', '\n'.join(changed))
