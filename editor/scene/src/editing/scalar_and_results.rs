//! 场景标量编辑规划与新建实体结果提取辅助实现。

use super::*;

/// Pure planning for common local Scene fields. The GUI and a session-local
/// author edit both call this function after obtaining the same authorized
/// author document. It never reads a Widget or publishes a Project revision.
pub fn plan_scene_scalar_edit<G: IdGenerator>(
    asset: AssetId,
    scene: &SceneDocument,
    author_revision: u64,
    request: &SceneEditRequest,
    ids: &mut G,
) -> Result<Option<ProjectCommand>, Error> {
    let (reference, operation, arguments) = match request {
        SceneEditRequest::RenameEntity { entity, name } => {
            require_entity(scene, *entity)?;
            let name = name.trim();
            if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                return Err(error(Code::InvalidRequest, "scene entity name is invalid"));
            }
            if scene.entities[entity].name == name {
                return Ok(None);
            }
            (
                entity_ref(asset, *entity),
                "scene.entity_rename",
                BTreeMap::from([(
                    semantic_name("scene.name"),
                    SemanticValue::Text(name.into()),
                )]),
            )
        }
        SceneEditRequest::SetTranslationAxis {
            entity,
            axis,
            value,
        } => {
            if *axis >= 3 || !value.is_finite() {
                return Err(error(
                    Code::InvalidRequest,
                    "translation axis or value is invalid",
                ));
            }
            require_entity(scene, *entity)?;
            let mut transform = scene
                .transform(*entity)
                .cloned()
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if transform.translation[*axis] == *value {
                return Ok(None);
            }
            transform.translation[*axis] = *value;
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(transform),
            )
        }
        SceneEditRequest::SetTranslation {
            entity,
            translation,
        } => {
            require_entity(scene, *entity)?;
            if translation.iter().any(|value| !value.is_finite()) {
                return Err(error(
                    Code::InvalidRequest,
                    "translation values must be finite",
                ));
            }
            let mut transform = scene
                .transform(*entity)
                .cloned()
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if transform.translation == *translation {
                return Ok(None);
            }
            transform.translation = *translation;
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(transform),
            )
        }
        SceneEditRequest::SetTransform { entity, transform } => {
            require_entity(scene, *entity)?;
            transform
                .validate()
                .map_err(|failure| error(Code::InvalidRequest, failure.to_string()))?;
            let current = scene
                .transform(*entity)
                .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
            if current == transform {
                return Ok(None);
            }
            (
                entity_ref(asset, *entity),
                "scene.transform_set",
                transform_arguments(*transform),
            )
        }
        _ => return Err(error(Code::Unsupported, "not a scalar Scene edit")),
    };
    Ok(Some(ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: ids.generate::<SemanticRequestId>(),
            target: reference,
            operation: semantic_name(operation),
            arguments,
            expected_revision: Some(author_revision),
            dry_run: false,
        },
    }))
}


/// Recover one newly created root, including a complete subtree, from an applied Scene Diff.
/// Multiple newly created roots never silently choose an arbitrary primary selection.
pub fn created_scene_entity(
    result: &ProjectCommandResult,
    scene: AssetId,
) -> Option<SceneEntityId> {
    let roots = created_scene_entities(result, scene);
    (roots.len() == 1).then(|| roots[0])
}

/// Added author entities whose parent was not added by this command are the pasted roots.
/// Complete identities and containment relationships are checked before changing view state.
pub fn created_scene_entities(result: &ProjectCommandResult, scene: AssetId) -> Vec<SceneEntityId> {
    if !matches!(
        result.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::AcceptedInSession
    ) {
        return Vec::new();
    }
    created_scene_entities_from_changes(&result.diff.changes, scene)
}

/// Extract created roots from either Applied or Accepted changes. The caller
/// checks its receipt status; complete domain identities are validated here.
pub fn created_scene_entities_from_changes(
    changes: &[ProjectChange],
    scene: AssetId,
) -> Vec<SceneEntityId> {
    let nodes = changes
        .iter()
        .filter_map(|change| match change {
            ProjectChange::Semantic { asset, diff, .. } if *asset == scene => {
                Some(diff.changes.iter())
            }
            _ => None,
        })
        .flatten()
        .filter_map(|change| {
            let SemanticChange::NodeAdded { node } = change else {
                return None;
            };
            if !matches!(node.kind.as_str(), "scene.entity" | "prefab.entity") {
                return None;
            }
            let node = if node.kind.as_str() == "prefab.entity" {
                let mut node = node.clone();
                crate::prefab::normalize_prefab_entity_node(&mut node).ok()?;
                node
            } else {
                node.clone()
            };
            let SemanticIdentity::DocumentPath { document, path } = &node.reference.identity else {
                return None;
            };
            if *document != scene.into_raw() {
                return None;
            }
            let entity = path.as_str().strip_prefix("scene/entity/")?.parse().ok()?;
            (node.reference == entity_ref(scene, entity)).then_some((entity, node))
        })
        .collect::<BTreeMap<_, _>>();
    let mut roots = Vec::new();
    for (entity, node) in &nodes {
        let parents = node
            .relations
            .iter()
            .filter(|relation| {
                relation.kind.as_str() == "semantic.contained_by"
                    && relation.source == node.reference
            })
            .collect::<Vec<_>>();
        if parents.len() != 1 {
            return Vec::new();
        }
        let parent = &parents[0].target;
        if parent == &scene_root_ref(scene) {
            roots.push(*entity);
            continue;
        }
        let SemanticIdentity::DocumentPath { document, path } = &parent.identity else {
            return Vec::new();
        };
        let Some(parent_id) = path
            .as_str()
            .strip_prefix("scene/entity/")
            .and_then(|id| id.parse().ok())
        else {
            return Vec::new();
        };
        if *document != scene.into_raw() || parent != &entity_ref(scene, parent_id) {
            return Vec::new();
        }
        if !nodes.contains_key(&parent_id) {
            roots.push(*entity);
        }
    }
    roots
}

