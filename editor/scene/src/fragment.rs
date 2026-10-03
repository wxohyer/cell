//! Bounded, immutable author fragments. Copies contain author records, never projections.
use std::collections::{BTreeMap, BTreeSet};

use cell_3d::document::{
    PrefabInstanceId, SceneComponentId, SceneComponentKind, SceneDocument, SceneEntityId,
    SceneValue,
};
use cell_id::{IdGenerator, IdGeneratorExt};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use db::{AssetId, ProjectId};
use serde::{Deserialize, Serialize};

pub const MAX_SCENE_FRAGMENT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_SCENE_FRAGMENT_ENTITIES: usize = 8192;
const MAX_FRAGMENT_COMPONENTS: usize = 65536;
const MAX_SCENE_AUTHOR_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SceneFragment {
    version: u32,
    pub(crate) source_project: ProjectId,
    source_scene: AssetId,
    document: SceneDocument,
}

fn invalid(message: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidTarget, message.to_string())
}

/// Retain the outermost selected subtrees in author hierarchy order.
pub fn scene_selection_roots(
    scene: &SceneDocument,
    entities: &[SceneEntityId],
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    if entities.is_empty() || entities.len() > MAX_SCENE_FRAGMENT_ENTITIES {
        return Err(invalid(
            "Scene selection is empty or exceeds the entity budget",
        ));
    }
    scene.validate().map_err(invalid)?;
    let selected: BTreeSet<_> = entities.iter().copied().collect();
    if selected.iter().any(|id| !scene.entities.contains_key(id)) {
        return Err(invalid(
            "Scene selection contains an entity outside this document",
        ));
    }
    let mut roots = Vec::new();
    let mut stack: Vec<_> = scene.roots.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        if selected.contains(&id) {
            roots.push(id);
        } else {
            stack.extend(scene.entities[&id].children.iter().rev().copied());
        }
    }
    Ok(roots)
}

fn capture(
    scene: &SceneDocument,
    entities: &[SceneEntityId],
) -> Result<SceneDocument, ProjectCommandError> {
    let roots = scene_selection_roots(scene, entities)?;
    if let Some(slot) = scene
        .behavior
        .as_ref()
        .map(|behavior| &behavior.slot)
        .or_else(|| scene.attachment.as_ref().map(|attachment| &attachment.slot))
    {
        let mut selected = BTreeSet::new();
        let mut pending = roots.clone();
        while let Some(id) = pending.pop() {
            if selected.insert(id) {
                pending.extend(scene.entities[&id].children.iter().copied());
            }
        }
        if slot.targets.values().any(|target| match target {
            cell_3d::document::SceneBehaviorTarget::Entity { entity }
            | cell_3d::document::SceneBehaviorTarget::Component { entity, .. } => {
                selected.contains(entity)
            }
        }) {
            return Err(invalid(
                "subtree copy includes behavior-bound targets; copy the whole resource or explicitly remove those bindings first",
            ));
        }
    }
    let mut document = SceneDocument::new("Scene fragment");
    document.schema_version = scene.schema_version;
    document.roots = roots.clone();
    let mut stack = roots;
    while let Some(id) = stack.pop() {
        if document.entities.len() >= MAX_SCENE_FRAGMENT_ENTITIES {
            return Err(invalid("Scene fragment exceeds the entity budget"));
        }
        let entity = scene.entities[&id].clone();
        stack.extend(entity.children.iter().copied());
        for component in &entity.components {
            if document.components.len() >= MAX_FRAGMENT_COMPONENTS {
                return Err(invalid("Scene fragment exceeds the component budget"));
            }
            document
                .components
                .insert(*component, scene.components[component].clone());
        }
        document.entities.insert(id, entity);
    }
    for root in &document.roots {
        document.entities.get_mut(root).unwrap().parent = None;
    }
    validate_fragment_document(&document)?;
    if serde_json::to_vec(&document).map_err(invalid)?.len() > MAX_SCENE_FRAGMENT_BYTES {
        return Err(invalid("Scene fragment exceeds the byte budget"));
    }
    Ok(document)
}

/// Copy the current authorized snapshot without touching its author revision or history.
pub fn copy_scene_fragment(
    project: ProjectId,
    asset: AssetId,
    scene: &SceneDocument,
    entities: &[SceneEntityId],
) -> Result<String, ProjectCommandError> {
    let payload = serde_json::to_string(&SceneFragment {
        version: 1,
        source_project: project,
        source_scene: asset,
        document: capture(scene, entities)?,
    })
    .map_err(invalid)?;
    if payload.len() > MAX_SCENE_FRAGMENT_BYTES {
        return Err(invalid("Scene fragment exceeds the byte budget"));
    }
    Ok(payload)
}

fn validate_fragment_document(scene: &SceneDocument) -> Result<(), ProjectCommandError> {
    if scene.behavior.is_some() || scene.attachment.is_some() {
        return Err(invalid(
            "Scene subtree fragments cannot contain owner-level behavior",
        ));
    }
    if scene.roots.is_empty()
        || scene.entities.len() > MAX_SCENE_FRAGMENT_ENTITIES
        || scene.components.len() > MAX_FRAGMENT_COMPONENTS
    {
        return Err(invalid(
            "Scene fragment is empty or exceeds its record budget",
        ));
    }
    scene.validate().map_err(invalid)
}

pub(crate) fn decode_scene_fragment(payload: &str) -> Result<SceneFragment, ProjectCommandError> {
    if payload.len() > MAX_SCENE_FRAGMENT_BYTES {
        return Err(invalid("Scene fragment exceeds the byte budget"));
    }
    let fragment: SceneFragment = serde_json::from_str(payload).map_err(invalid)?;
    if fragment.version != 1 {
        return Err(invalid("unsupported Scene fragment version"));
    }
    validate_fragment_document(&fragment.document)?;
    Ok(fragment)
}

fn rewrite_value(
    value: &mut SceneValue,
    entities: &BTreeMap<SceneEntityId, SceneEntityId>,
    destination: &SceneDocument,
    same_scene: bool,
) -> Result<(), ProjectCommandError> {
    if let SceneValue::Entity(id) = value {
        *id = rewrite_entity(*id, entities, destination, same_scene)?;
    }
    Ok(())
}

fn rewrite_entity(
    entity: SceneEntityId,
    entities: &BTreeMap<SceneEntityId, SceneEntityId>,
    destination: &SceneDocument,
    same_scene: bool,
) -> Result<SceneEntityId, ProjectCommandError> {
    if let Some(mapped) = entities.get(&entity) {
        return Ok(*mapped);
    }
    if same_scene && destination.entities.contains_key(&entity) {
        return Ok(entity);
    }
    Err(invalid(
        "Scene fragment references an entity outside its source subtrees; it cannot be resolved in the destination",
    ))
}

fn instance_ids(scene: &SceneDocument) -> BTreeSet<PrefabInstanceId> {
    scene
        .entities
        .values()
        .filter_map(|entity| entity.prefab_source.as_ref().map(|s| s.instance))
        .chain(
            scene
                .components
                .values()
                .filter_map(|component| match &component.kind {
                    SceneComponentKind::PrefabInstance { instance, .. } => Some(*instance),
                    _ => None,
                }),
        )
        .collect()
}

fn insert<G: IdGenerator>(
    destination: &mut SceneDocument,
    source: &SceneDocument,
    placements: &BTreeMap<SceneEntityId, Option<SceneEntityId>>,
    same_scene: bool,
    duplicate: bool,
    destination_asset: Option<AssetId>,
    ids: &mut G,
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    if source.schema_version > destination.schema_version {
        return Err(invalid(
            "Scene fragment requires a newer destination Scene schema; migrate explicitly first",
        ));
    }
    for parent in placements.values().flatten() {
        if !destination.entities.contains_key(parent) {
            return Err(invalid(
                "Scene paste parent does not belong to the destination",
            ));
        }
    }
    let mut entities = BTreeMap::new();
    let mut used_entities: BTreeSet<_> = destination
        .entities
        .keys()
        .chain(source.entities.keys())
        .copied()
        .collect();
    for old in source.entities.keys() {
        let new = ids.generate::<SceneEntityId>();
        if !used_entities.insert(new) {
            return Err(invalid("Scene fragment entity identity collision"));
        }
        entities.insert(*old, new);
    }
    let mut components = BTreeMap::new();
    let mut used_components: BTreeSet<_> = destination
        .components
        .keys()
        .chain(source.components.keys())
        .copied()
        .collect();
    for old in source.components.keys() {
        let new = ids.generate::<SceneComponentId>();
        if !used_components.insert(new) {
            return Err(invalid("Scene fragment component identity collision"));
        }
        components.insert(*old, new);
    }
    let mut instances = BTreeMap::new();
    let mut used_instances = instance_ids(destination);
    used_instances.extend(instance_ids(source));
    for old in instance_ids(source) {
        let new = ids.generate::<PrefabInstanceId>();
        if !used_instances.insert(new) {
            return Err(invalid("Scene fragment Prefab instance identity collision"));
        }
        instances.insert(old, new);
    }
    let mut candidate = destination.clone();
    for old in source.entities.values() {
        let mut entity = old.clone();
        entity.id = entities[&old.id];
        entity.parent = old
            .parent
            .map(|id| entities[&id])
            .or(placements.get(&old.id).copied().flatten());
        entity.children = old.children.iter().map(|id| entities[id]).collect();
        entity.components = old.components.iter().map(|id| components[id]).collect();
        if let Some(source) = &mut entity.prefab_source {
            source.instance = instances[&source.instance];
        }
        if duplicate && placements.contains_key(&old.id) {
            entity.name = format!("{} Copy", entity.name);
        }
        candidate.entities.insert(entity.id, entity);
    }
    for old in source.components.values() {
        let mut component = old.clone();
        component.id = components[&old.id];
        component.entity = entities[&old.entity];
        if let Some(mut curve) =
            cell_3d::parametric::ParametricCurve::from_component(&component.kind)
        {
            curve.remap_point_ids(ids);
            component.kind = curve.into_component();
        }
        match &mut component.kind {
            SceneComponentKind::Effect(effect) => {
                let mut failure = None;
                effect.visit_targets_mut(|target| {
                    let (entity, component, path) = match target {
                        cell_3d::document::EffectTarget::Scene {
                            scene,
                            entity,
                            component,
                            instance_path,
                            ..
                        } => {
                            if let Some(asset) = destination_asset {
                                *scene = asset;
                            }
                            (entity, component, Some(instance_path))
                        }
                        cell_3d::document::EffectTarget::PrefabLocal {
                            entity, component, ..
                        } => (entity, component, None),
                    };
                    if let Some(path) = path.filter(|p| !p.is_empty()) {
                        for instance in path {
                            if let Some(id) = instances.get(instance) {
                                *instance = *id;
                            } else if !same_scene {
                                failure = Some(invalid(
                                    "Effect anchor points outside copied Prefab instances",
                                ));
                            }
                        }
                    } else {
                        match rewrite_entity(*entity, &entities, destination, same_scene) {
                            Ok(id) => *entity = id,
                            Err(e) => failure = Some(e),
                        };
                        if let Some(id) = components.get(component) {
                            *component = *id;
                        } else if !same_scene || !destination.components.contains_key(component) {
                            failure =
                                Some(invalid("Effect target component outside copied fragment"));
                        }
                    }
                });
                if let Some(error) = failure {
                    return Err(error);
                }
            }
            SceneComponentKind::PrefabInstance {
                instance,
                local_to_entity,
                overrides,
                ..
            } => {
                *instance = instances[instance];
                for entity in local_to_entity.values_mut() {
                    *entity = rewrite_entity(*entity, &entities, destination, same_scene)?;
                }
                for property in overrides {
                    rewrite_value(&mut property.value, &entities, destination, same_scene)?;
                }
            }
            SceneComponentKind::Custom { properties, .. } => {
                for value in properties.values_mut() {
                    rewrite_value(value, &entities, destination, same_scene)?;
                }
            }
            _ => {}
        }
        candidate.components.insert(component.id, component);
    }
    let mut created = Vec::new();
    for root in &source.roots {
        let new = entities[root];
        let siblings = match placements[root] {
            Some(parent) => &mut candidate.entities.get_mut(&parent).unwrap().children,
            None => &mut candidate.roots,
        };
        let position = if duplicate {
            siblings
                .iter()
                .position(|id| id == root)
                .map_or(siblings.len(), |i| i + 1)
        } else {
            siblings.len()
        };
        siblings.insert(position, new);
        created.push(new);
    }
    candidate.validate().map_err(invalid)?;
    if serde_json::to_vec_pretty(&candidate)
        .map_err(invalid)?
        .len()
        > MAX_SCENE_AUTHOR_BYTES
    {
        return Err(invalid(
            "Scene paste exceeds the author document byte budget",
        ));
    }
    *destination = candidate;
    Ok(created)
}

pub(crate) fn paste_scene_fragment<G: IdGenerator>(
    scene: &mut SceneDocument,
    asset: AssetId,
    payload: &str,
    parent: Option<SceneEntityId>,
    ids: &mut G,
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    let fragment = decode_scene_fragment(payload)?;
    let placements = fragment
        .document
        .roots
        .iter()
        .map(|root| (*root, parent))
        .collect();
    insert(
        scene,
        &fragment.document,
        &placements,
        asset == fragment.source_scene,
        false,
        Some(asset),
        ids,
    )
}

pub(crate) fn duplicate_scene_entities<G: IdGenerator>(
    scene: &mut SceneDocument,
    entities: &[SceneEntityId],
    ids: &mut G,
) -> Result<Vec<SceneEntityId>, ProjectCommandError> {
    let source = capture(scene, entities)?;
    let placements = source
        .roots
        .iter()
        .map(|root| (*root, scene.entities[root].parent))
        .collect();
    insert(scene, &source, &placements, true, true, None, ids)
}

pub(crate) fn delete_scene_entities(
    scene: &mut SceneDocument,
    entities: &[SceneEntityId],
) -> Result<(), ProjectCommandError> {
    let roots = scene_selection_roots(scene, entities)?;
    let mut candidate = scene.clone();
    for root in roots {
        candidate.delete_entity(root);
    }
    let removed = |entity: &SceneEntityId| {
        scene.entities.contains_key(entity) && !candidate.entities.contains_key(entity)
    };
    let removed_value = |value: &SceneValue| matches!(value, SceneValue::Entity(id) if removed(id));
    for component in candidate.components.values() {
        let referenced = match &component.kind {
            SceneComponentKind::Effect(effect) => effect.targets().any(|target| match target {
                cell_3d::document::EffectTarget::Scene{entity,instance_path,..} if !instance_path.is_empty() => {
                    let _=entity;
                    instance_path.iter().any(|instance| !candidate.components.values().any(|c|matches!(c.kind,SceneComponentKind::PrefabInstance{instance:i,..} if i==*instance)))
                },
                target=>removed(&target.entity()),
            }),
            SceneComponentKind::Custom { properties, .. } => properties.values().any(removed_value),
            SceneComponentKind::PrefabInstance {
                local_to_entity,
                overrides,
                ..
            } => {
                local_to_entity.values().any(removed)
                    || overrides.iter().any(|item| removed_value(&item.value))
            }
            _ => false,
        };
        if referenced {
            return Err(invalid(
                "Scene deletion would leave a surviving component with a dangling entity reference",
            ));
        }
    }
    candidate.validate().map_err(invalid)?;
    *scene = candidate;
    Ok(())
}

#[cfg(test)]
#[path = "fragment_tests.rs"]
mod tests;
