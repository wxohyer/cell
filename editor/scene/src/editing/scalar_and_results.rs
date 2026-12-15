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
        SceneEditRequest::SetTransforms { transforms } => {
            if transforms.is_empty() || transforms.len() > 8192 {
                return Err(error(
                    Code::InvalidRequest,
                    "batch transform requires between 1 and 8192 entities",
                ));
            }
            let mut seen = BTreeSet::new();
            let mut changed = Vec::with_capacity(transforms.len());
            for (entity, transform) in transforms {
                if !seen.insert(*entity) {
                    return Err(error(
                        Code::InvalidRequest,
                        "duplicate entity in batch transform",
                    ));
                }
                require_entity(scene, *entity)?;
                transform
                    .validate()
                    .map_err(|failure| error(Code::InvalidRequest, failure.to_string()))?;
                let current = scene
                    .transform(*entity)
                    .ok_or_else(|| error(Code::InvalidRequest, "Scene entity has no Transform"))?;
                if current != transform {
                    changed.push((*entity, *transform));
                }
            }
            if changed.is_empty() {
                return Ok(None);
            }
            if changed.len() == 1 {
                let (entity, transform) = changed[0];
                (
                    entity_ref(asset, entity),
                    "scene.transform_set",
                    transform_arguments(transform),
                )
            } else {
                let payload = serde_json::to_string(&changed)
                    .map_err(|e| error(Code::InvalidRequest, e.to_string()))?;
                if payload.len() > 2 * 1024 * 1024 {
                    return Err(error(
                        Code::InvalidRequest,
                        "batch transform payload exceeds 2 MiB budget",
                    ));
                }
                (
                    scene_root_ref(asset),
                    "scene.transforms_set",
                    BTreeMap::from([(
                        semantic_name("scene.transforms"),
                        SemanticValue::Text(payload),
                    )]),
                )
            }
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

#[cfg(test)]
mod batch_transform_tests {
    use super::*;
    use cell_id::SequenceIdGenerator;

    #[test]
    fn plan_set_transforms_handles_noop_single_downgrade_batch_and_duplicates() {
        let mut ids = SequenceIdGenerator::new(1);
        let asset: AssetId = ids.generate();
        let mut scene = SceneDocument::new("BatchTransform");
        let a = scene.create_entity(&mut ids, None, "A").unwrap();
        let b = scene.create_entity(&mut ids, None, "B").unwrap();
        let orig_a = *scene.transform(a).unwrap();
        let orig_b = *scene.transform(b).unwrap();

        // 1. 全未变化 -> Ok(None)
        let noop = plan_scene_scalar_edit(
            asset,
            &scene,
            1,
            &SceneEditRequest::SetTransforms {
                transforms: vec![(a, orig_a), (b, orig_b)],
            },
            &mut ids,
        )
        .unwrap();
        assert!(noop.is_none());

        // 2. 仅一个实体变化 -> 降级为 scene.transform_set
        let moved_a = SceneTransform {
            translation: [1.0, 2.0, 3.0],
            ..orig_a
        };
        let single = plan_scene_scalar_edit(
            asset,
            &scene,
            1,
            &SceneEditRequest::SetTransforms {
                transforms: vec![(a, moved_a), (b, orig_b)],
            },
            &mut ids,
        )
        .unwrap()
        .unwrap();
        match single {
            ProjectCommand::ApplySemanticAction { request, .. } => {
                assert_eq!(request.operation.as_str(), "scene.transform_set");
            }
            _ => panic!("expected ApplySemanticAction"),
        }

        // 3. 多个实体变化 -> 生成 scene.transforms_set，且可原子应用到文档
        let moved_b = SceneTransform {
            translation: [-4.0, 5.0, -6.0],
            ..orig_b
        };
        let batch = plan_scene_scalar_edit(
            asset,
            &scene,
            1,
            &SceneEditRequest::SetTransforms {
                transforms: vec![(a, moved_a), (b, moved_b)],
            },
            &mut ids,
        )
        .unwrap()
        .unwrap();
        match batch {
            ProjectCommand::ApplySemanticAction { request, .. } => {
                assert_eq!(request.operation.as_str(), "scene.transforms_set");
                let body = serde_json::to_vec(&scene).unwrap();
                let adapter = crate::SceneProjectAdapter::new();
                let applied = cell_project::ProjectDomainAdapter::apply_action(
                    &adapter, asset, &body, 1, &request,
                )
                .unwrap();
                let updated: SceneDocument = serde_json::from_slice(&applied.bytes).unwrap();
                assert_eq!(*updated.transform(a).unwrap(), moved_a);
                assert_eq!(*updated.transform(b).unwrap(), moved_b);
            }
            _ => panic!("expected ApplySemanticAction"),
        }

        // 4. 重复实体 ID 应被拒绝
        let dup = plan_scene_scalar_edit(
            asset,
            &scene,
            1,
            &SceneEditRequest::SetTransforms {
                transforms: vec![(a, moved_a), (a, moved_a)],
            },
            &mut ids,
        );
        assert!(dup.is_err());
    }
}

