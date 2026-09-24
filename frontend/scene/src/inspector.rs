//! Read-only Scene Inspector summaries from the authorized resource snapshot.
use cell_3d::{
    document::{SceneComponentKind, SceneEntityId},
    projection::ProjectedEntityId,
};
use scene_editor::SceneResourceSnapshot;

pub fn mesh_summary(
    snapshot: Option<&SceneResourceSnapshot>,
    selected: Option<SceneEntityId>,
) -> String {
    let Some(snapshot) = snapshot else {
        return "模型 · 尚无可用场景快照".into();
    };
    let Some(entity) = selected.and_then(|id| snapshot.scene.entities.get(&id)) else {
        return "模型 · 选择对象后查看".into();
    };
    let mut meshes = 0usize;
    let mut primitives = 0usize;
    let mut pending = 0usize;
    let mut gaussian = 0usize;
    for component in entity
        .components
        .iter()
        .filter_map(|id| snapshot.scene.components.get(id))
    {
        match &component.kind {
            SceneComponentKind::MeshRenderer { model, .. }
            | SceneComponentKind::SkinnedMeshRenderer { model, .. } => {
                if let Some(resource) = snapshot.resources.models.get(model) {
                    meshes += resource.document.meshes.len();
                    primitives += resource
                        .document
                        .meshes
                        .iter()
                        .map(|mesh| mesh.primitives.len())
                        .sum::<usize>();
                } else {
                    pending += 1;
                }
            }
            SceneComponentKind::GaussianRenderer { .. } => gaussian += 1,
            _ => {}
        }
    }
    if meshes > 0 || primitives > 0 {
        format!("模型 · {meshes} 网格 / {primitives} 图元")
    } else if gaussian > 0 {
        format!("高斯模型 · {gaussian} 个渲染组件")
    } else if pending > 0 {
        "模型 · 引用已存在，等待资源就绪".into()
    } else if let Some(source) = &entity.prefab_source {
        let draws = snapshot
            .projection
            .draws
            .iter()
            .filter(|draw| {
                matches!(draw.entity, ProjectedEntityId::Prefab { instance, .. } if instance == source.instance)
            })
            .count();
        if draws > 0 {
            format!("Prefab 来源 · {draws} 个渲染图元")
        } else {
            "Prefab 来源 · 网格由定义或子对象提供".into()
        }
    } else {
        "模型 · 当前对象无直接网格组件".into()
    }
}
