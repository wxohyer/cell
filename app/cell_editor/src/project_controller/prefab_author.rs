//! 预设件复用空间编辑意图，但新对象始终属于其唯一根；写入仍由正式 Prefab Adapter 执行。
use super::*;

impl ProjectController {
    pub(super) fn normalize_prefab_edit(
        &self,
        mut request: SceneEditRequest,
    ) -> Result<SceneEditRequest, ProjectControllerOutcome> {
        if self.workbench.active_editor != EditorKind::Prefab {
            return Ok(request);
        }
        let snapshot = self.current_scene_snapshot()?;
        let root = *snapshot.scene.roots.first().ok_or_else(|| {
            scene_controller_error(ProjectSessionErrorCode::InvalidTarget, "预设件缺少唯一根")
        })?;
        if snapshot.scene.roots.len() != 1 {
            return Err(scene_controller_error(
                ProjectSessionErrorCode::InvalidTarget,
                "预设件根身份无效",
            ));
        }
        match &mut request {
            SceneEditRequest::CreateEntity { parent, .. }
            | SceneEditRequest::CreateAudioSource { parent, .. }
            | SceneEditRequest::CreateParametricMesh { parent, .. }
            | SceneEditRequest::CreateCurve { parent, .. }
            | SceneEditRequest::CreateLight { parent, .. }
            | SceneEditRequest::CreateLightAt { parent, .. }
            | SceneEditRequest::CreateAreaLight { parent, .. }
            | SceneEditRequest::CreateCamera { parent, .. }
            | SceneEditRequest::CreateControlledCamera { parent, .. }
            | SceneEditRequest::InstantiateEffect { parent, .. }
            | SceneEditRequest::InstantiateGaussian { parent, .. }
            | SceneEditRequest::InstantiatePrefab { parent, .. }
            | SceneEditRequest::PasteFragment { parent, .. } => {
                if parent.is_none() {
                    *parent = Some(root);
                }
            }
            SceneEditRequest::ReparentEntity { entity, parent, .. } => {
                if *entity != root && parent.is_none() {
                    *parent = Some(root);
                }
            }
            _ => {}
        }
        Ok(request)
    }
}
