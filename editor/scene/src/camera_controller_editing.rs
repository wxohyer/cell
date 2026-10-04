//! Complete camera controller candidates share the ordinary Scene/Prefab Command boundary.
use cell_3d::{
    camera_controller::CameraControllerConfig,
    document::{SceneComponentKind, SceneDocument},
};
use cell_id::IdGenerator;
use cell_project::{
    ProjectCommandError, ProjectDomainSchema, ProjectErrorCode, domain_operation as op,
    domain_parameter as p,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticProperty, SemanticValue, SemanticValueKind,
};
use std::collections::BTreeMap;

pub(crate) const MAX_CONTROLLER_BYTES: usize = 16 * 1024;
fn name(v: &str) -> SemanticName {
    v.parse().expect("builtin camera controller key")
}
fn invalid(v: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, v.to_string())
}
pub(crate) fn arguments(
    config: &CameraControllerConfig,
) -> Result<BTreeMap<SemanticName, SemanticValue>, ProjectCommandError> {
    config.validate().map_err(invalid)?;
    let json = serde_json::to_string(config).map_err(invalid)?;
    if json.len() > MAX_CONTROLLER_BYTES {
        return Err(invalid("Camera controller payload budget exceeded"));
    }
    Ok(BTreeMap::from([(
        name("scene.camera_controller"),
        SemanticValue::Text(json),
    )]))
}
pub(crate) fn config(
    request: &SemanticActionRequest,
) -> Result<CameraControllerConfig, ProjectCommandError> {
    let Some(SemanticValue::Text(json)) = request.arguments.get(&name("scene.camera_controller"))
    else {
        return Err(invalid("complete Camera controller JSON required"));
    };
    if json.len() > MAX_CONTROLLER_BYTES {
        return Err(invalid("Camera controller payload budget exceeded"));
    }
    let result: CameraControllerConfig = serde_json::from_str(json).map_err(invalid)?;
    result.validate().map_err(invalid)?;
    Ok(result)
}
pub(crate) fn register(schema: &mut ProjectDomainSchema) {
    for (operation, target, description, has_payload) in [
        (
            "scene.camera_controller_add",
            "scene.entity",
            "Add one camera navigation component on its Camera entity.",
            true,
        ),
        (
            "scene.camera_controller_set",
            "scene.component",
            "Replace the complete same-kind controller parameters, preserving identity.",
            true,
        ),
        (
            "scene.camera_controller_replace",
            "scene.component",
            "Replace controller kind, retiring the old identity and allocating a new identity.",
            true,
        ),
        (
            "scene.camera_controller_remove",
            "scene.component",
            "Remove a controller after validating all surviving references.",
            false,
        ),
    ] {
        let parameters = if has_payload {
            vec![p(
                "scene.camera_controller",
                Some(SemanticValueKind::Text),
                true,
                "Validated complete CameraControllerConfig JSON; at most 16 KiB",
            )]
        } else {
            vec![]
        };
        schema
            .operations
            .push(op(operation, &[target], description, parameters));
    }
}
pub(crate) fn apply<G: IdGenerator>(
    scene: &mut SceneDocument,
    request: &SemanticActionRequest,
    ids: &mut G,
) -> Result<(), ProjectCommandError> {
    match request.operation.as_str() {
        "scene.camera_controller_add" => {
            let entity = super::project_adapter::target_entity(&request.target)?;
            scene
                .add_component(ids, entity, config(request)?.into_component())
                .map_err(invalid)?;
        }
        "scene.camera_controller_set"
        | "scene.camera_controller_replace"
        | "scene.camera_controller_remove" => {
            let id = super::project_adapter::target_component(&request.target)?;
            let stored = scene
                .component(id)
                .ok_or_else(|| invalid("missing Camera controller"))?;
            let old = CameraControllerConfig::from_component(&stored.kind)
                .ok_or_else(|| invalid("target is not a Camera controller"))?;
            let entity = stored.entity;
            if request.operation.as_str() == "scene.camera_controller_remove" {
                if !scene.remove_component(id) {
                    return Err(invalid("controller removal failed"));
                }
            } else {
                let next = config(request)?;
                let replace = request.operation.as_str() == "scene.camera_controller_replace";
                if replace == (old.kind() == next.kind()) {
                    return Err(invalid(
                        "same-kind edits use set; a different kind requires explicit replace",
                    ));
                }
                if replace {
                    // References remain exact. Validation rejects any surviving reference to the retired ID.
                    if !scene.remove_component(id) {
                        return Err(invalid("controller replacement failed"));
                    }
                    scene
                        .add_component(ids, entity, next.into_component())
                        .map_err(invalid)?;
                } else {
                    scene.component_mut(id).expect("validated controller").kind =
                        next.into_component();
                }
            }
        }
        _ => return Err(invalid("unsupported Camera controller operation")),
    }
    scene.validate().map_err(invalid)
}
pub(crate) fn properties(
    kind: &SceneComponentKind,
) -> Option<(SemanticName, BTreeMap<SemanticName, SemanticProperty>)> {
    let config = CameraControllerConfig::from_component(kind)?;
    let props = arguments(&config)
        .expect("validated controller")
        .into_iter()
        .map(|(k, value)| {
            (
                k,
                SemanticProperty {
                    value,
                    mutable: false,
                    sensitive: false,
                },
            )
        })
        .collect();
    Some((
        name(&format!("scene.component.{}", config.kind().type_id())),
        props,
    ))
}
pub(crate) fn label(kind: &SceneComponentKind) -> Option<&'static str> {
    use cell_3d::camera_controller::CameraControllerKind as K;
    Some(match CameraControllerConfig::from_component(kind)?.kind() {
        K::Orbit => "Orbit Camera Controller",
        K::PlanarMove => "Planar Move Camera Controller",
        K::Fly => "Fly Camera Controller",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneProjectAdapter, component_ref, entity_ref};
    use cell_3d::{
        camera_controller::CameraControllerKind as K,
        document::{SceneCamera, SceneComponentId, SceneEntityId},
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticChange, SemanticRef};
    fn request(
        ids: &mut SequenceIdGenerator,
        target: SemanticRef,
        operation: &str,
        config: Option<CameraControllerConfig>,
    ) -> SemanticActionRequest {
        SemanticActionRequest {
            request_id: ids.generate(),
            operation: name(operation),
            target,
            expected_revision: Some(0),
            dry_run: false,
            arguments: config
                .as_ref()
                .map(arguments)
                .transpose()
                .unwrap()
                .unwrap_or_default(),
        }
    }
    fn fixture() -> (
        SequenceIdGenerator,
        db::AssetId,
        SceneDocument,
        SceneEntityId,
        SceneComponentId,
    ) {
        let mut ids = SequenceIdGenerator::new(77_819_000);
        let asset = ids.generate();
        let mut scene = SceneDocument::new("Controller commands");
        let entity = scene.create_entity(&mut ids, None, "Camera").unwrap();
        let camera = scene
            .add_component(
                &mut ids,
                entity,
                SceneCamera::perspective_default().into_component(),
            )
            .unwrap();
        scene.set_main_camera(Some(camera)).unwrap();
        (ids, asset, scene, entity, camera)
    }
    fn controller(scene: &SceneDocument) -> SceneComponentId {
        scene
            .components
            .values()
            .find(|c| CameraControllerConfig::from_component(&c.kind).is_some())
            .unwrap()
            .id
    }
    #[test]
    fn complete_optics_adds_to_an_existing_entity_without_replacing_transform_or_main_camera() {
        let (mut ids, asset, mut scene, entity, main) = fixture();
        let bare = scene.create_entity(&mut ids, None, "Empty").unwrap();
        let transform = scene.transform(bare).copied().unwrap();
        let mut camera = SceneCamera::perspective_default();
        camera.field_of_view = 72.;
        let mut req = request(&mut ids, entity_ref(asset, bare), "scene.camera_add", None);
        req.arguments.insert(
            name("scene.camera"),
            SemanticValue::Text(serde_json::to_string(&camera).unwrap()),
        );
        let adapter = SceneProjectAdapter::new();
        let before = adapter.encode(&scene).unwrap();
        let applied = adapter.apply_action(asset, &before, 0, &req).unwrap();
        let after = adapter.decode(&applied.bytes).unwrap();
        assert_eq!(after.entities.len(), scene.entities.len());
        assert_eq!(after.main_camera, Some(main));
        assert_eq!(after.transform(bare), Some(&transform));
        let added = after.entities[&bare]
            .components
            .iter()
            .find(|id| SceneCamera::from_component(&after.components[id].kind).is_some())
            .copied()
            .unwrap();
        assert_eq!(
            SceneCamera::from_component(&after.components[&added].kind),
            Some(camera)
        );
        assert!(applied.diff.changes.iter().any(|c| matches!(c, SemanticChange::NodeAdded {node} if node.reference == component_ref(asset, bare, added))));
        assert!(
            adapter
                .apply_action(asset, &applied.bytes, 0, &req)
                .is_err()
        );
        req.target = entity_ref(asset, entity);
        assert!(adapter.apply_action(asset, &before, 0, &req).is_err());
        assert_eq!(adapter.encode(&scene).unwrap(), before);
    }
    #[test]
    fn add_set_replace_and_camera_cascade_have_complete_diffs_and_current_codec() {
        let (mut ids, asset, scene, entity, camera) = fixture();
        let adapter = SceneProjectAdapter::new();
        let bytes = adapter.encode(&scene).unwrap();
        let add = request(
            &mut ids,
            entity_ref(asset, entity),
            "scene.camera_controller_add",
            Some(K::Orbit.default_config()),
        );
        let added = adapter.apply_action(asset, &bytes, 0, &add).unwrap();
        let mut scene = adapter.decode(&added.bytes).unwrap();
        let first = controller(&scene);
        assert!(added.diff.changes.iter().any(|c| matches!(c,SemanticChange::NodeAdded{node} if node.reference == component_ref(asset,entity,first))));
        let CameraControllerConfig::Orbit(mut config) = K::Orbit.default_config() else {
            unreachable!()
        };
        config.enabled = false;
        config.focus_distance = 12.;
        let set = request(
            &mut ids,
            component_ref(asset, entity, first),
            "scene.camera_controller_set",
            Some(CameraControllerConfig::Orbit(config.clone())),
        );
        let updated = adapter.apply_action(asset, &added.bytes, 0, &set).unwrap();
        scene = adapter.decode(&updated.bytes).unwrap();
        assert_eq!(controller(&scene), first);
        assert_eq!(
            CameraControllerConfig::from_component(&scene.components[&first].kind),
            Some(CameraControllerConfig::Orbit(config))
        );
        assert!(updated.diff.changes.iter().any(|c|matches!(c,SemanticChange::PropertyChanged{target,..} if target == &component_ref(asset,entity,first))));
        let replace = request(
            &mut ids,
            component_ref(asset, entity, first),
            "scene.camera_controller_replace",
            Some(K::Fly.default_config()),
        );
        let replaced = adapter
            .apply_action(asset, &updated.bytes, 0, &replace)
            .unwrap();
        scene = adapter.decode(&replaced.bytes).unwrap();
        let second = controller(&scene);
        assert_ne!(first, second);
        assert!(!scene.components.contains_key(&first));
        assert!(replaced.diff.changes.iter().any(|c|matches!(c,SemanticChange::NodeRemoved{target} if target==&component_ref(asset,entity,first))));
        assert!(replaced.diff.changes.iter().any(|c|matches!(c,SemanticChange::NodeAdded{node} if node.reference==component_ref(asset,entity,second))));
        assert!(replaced.reverse_diff.changes.iter().any(|c|matches!(c,SemanticChange::NodeAdded{node} if node.reference==component_ref(asset,entity,first))));
        let remove = request(
            &mut ids,
            component_ref(asset, entity, camera),
            "scene.component_remove",
            None,
        );
        let removed = adapter
            .apply_action(asset, &replaced.bytes, 0, &remove)
            .unwrap();
        scene = adapter.decode(&removed.bytes).unwrap();
        assert!(scene.main_camera.is_none());
        assert!(!scene.components.contains_key(&camera));
        assert!(!scene.components.contains_key(&second));
        assert_eq!(scene.components.len(), 1);
        for id in [camera, second] {
            assert!(removed.diff.changes.iter().any(|c|matches!(c,SemanticChange::NodeRemoved{target} if target==&component_ref(asset,entity,id))));
        }
        assert_eq!(
            adapter.decode(&adapter.encode(&scene).unwrap()).unwrap(),
            scene
        );
        assert_eq!(adapter.decode(&bytes).unwrap().main_camera, Some(camera));
    }
    #[test]
    fn exact_bound_controller_replacement_or_camera_cascade_rejects_without_rebinding() {
        use blueprint_definition::{
            BehaviorAttachment, BehaviorSlot, BindingDeclaration, BindingKind, BlueprintDefinition,
            EmbeddedBehavior,
        };
        let (mut ids, asset, mut scene, entity, camera) = fixture();
        let adapter = SceneProjectAdapter::new();
        let old = scene
            .add_component(&mut ids, entity, K::Orbit.default_config().into_component())
            .unwrap();
        let binding = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "navigation".into(),
            kind: BindingKind::LocalTarget,
        });
        scene.attachment = Some(BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior {
                definition,
                slot: BehaviorSlot {
                    targets: BTreeMap::from([(
                        binding,
                        cell_3d::document::SceneBehaviorTarget::Component {
                            entity,
                            component: old,
                        },
                    )]),
                    ..Default::default()
                },
            },
        ));
        let before = adapter.encode(&scene).unwrap();
        for (target, op, config) in [
            (
                component_ref(asset, entity, old),
                "scene.camera_controller_replace",
                Some(K::PlanarMove.default_config()),
            ),
            (
                component_ref(asset, entity, old),
                "scene.camera_controller_remove",
                None,
            ),
            (
                component_ref(asset, entity, camera),
                "scene.component_remove",
                None,
            ),
        ] {
            let req = request(&mut ids, target, op, config);
            assert!(adapter.apply_action(asset, &before, 0, &req).is_err());
            assert_eq!(adapter.encode(&scene).unwrap(), before);
        }
    }
    #[test]
    fn conflicting_kind_stale_owner_missing_camera_and_unbounded_payload_are_rejected() {
        let (mut ids, asset, mut scene, entity, _) = fixture();
        let adapter = SceneProjectAdapter::new();
        let old = scene
            .add_component(&mut ids, entity, K::Orbit.default_config().into_component())
            .unwrap();
        let bare = scene.create_entity(&mut ids, None, "No Camera").unwrap();
        let before = adapter.encode(&scene).unwrap();
        for (target, op, config) in [
            (
                entity_ref(asset, bare),
                "scene.camera_controller_add",
                K::Fly.default_config(),
            ),
            (
                entity_ref(asset, entity),
                "scene.camera_controller_add",
                K::PlanarMove.default_config(),
            ),
            (
                component_ref(asset, entity, old),
                "scene.camera_controller_set",
                K::Fly.default_config(),
            ),
            (
                component_ref(asset, entity, old),
                "scene.camera_controller_replace",
                K::Orbit.default_config(),
            ),
            (
                component_ref(asset, bare, old),
                "scene.camera_controller_remove",
                K::Orbit.default_config(),
            ),
        ] {
            let req = request(&mut ids, target, op, Some(config));
            assert!(adapter.apply_action(asset, &before, 0, &req).is_err());
        }
        let mut req = request(
            &mut ids,
            component_ref(asset, entity, old),
            "scene.camera_controller_set",
            Some(K::Orbit.default_config()),
        );
        req.expected_revision = Some(4);
        assert!(adapter.apply_action(asset, &before, 0, &req).is_err());
        req.expected_revision = Some(0);
        req.arguments.insert(
            name("scene.camera_controller"),
            SemanticValue::Text(" ".repeat(MAX_CONTROLLER_BYTES + 1)),
        );
        assert!(adapter.apply_action(asset, &before, 0, &req).is_err());
        assert_eq!(adapter.encode(&scene).unwrap(), before);
    }
}
