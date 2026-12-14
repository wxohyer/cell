//! Freeze only the geometry admitted with this mechanical sample. No independent
//! traversal of world transforms, visibility, animator state or camera culling.
use cell_3d::{
    document::SceneComponentKind,
    parametric::{GeneratedCurve, component_fingerprint},
    projection::{
        DrawIdentity, GeneratedGeometryKey, GeometrySourceKey, ProjectedComponentId,
        SceneProjection,
    },
};
use cell_resources::scene::SceneRuntimeSnapshot;
use render::fire_scene::{
    MAX_COLLISION_TRIANGLES, MAX_SCENE_BODIES, SceneBodies, SceneBody, SceneShape,
};
use std::sync::Arc;

// Use the shape only when its generator fingerprint agrees with the actual
// projection. Dynamic Prefab remaps can otherwise match unrelated component IDs.
fn primitive_shape(
    key: &GeneratedGeometryKey,
    component: ProjectedComponentId,
    sources: &[&SceneRuntimeSnapshot],
) -> SceneShape {
    let id = match component {
        ProjectedComponentId::Author(id) => id,
        ProjectedComponentId::Prefab { component, .. } => component,
    };
    let documents = sources.iter().flat_map(|snapshot| {
        std::iter::once(&snapshot.scene).chain(
            snapshot
                .resources
                .prefabs
                .values()
                .map(|p| &p.document.scene),
        )
    });
    for doc in documents.take(4096) {
        let Some(component) = doc.components.get(&id) else {
            continue;
        };
        let shape = match &component.kind {
            SceneComponentKind::CubeMesh(cube) => {
                SceneShape::Box([cube.length, cube.height, cube.width])
            }
            SceneComponentKind::UvSphereMesh(sphere) => SceneShape::Sphere(sphere.radius),
            _ => continue,
        };
        if component_fingerprint(&component.kind).ok().flatten() == Some(key.fingerprint) {
            return shape;
        }
    }
    SceneShape::Mesh
}

pub fn freeze_fire_colliders(
    projection: &SceneProjection,
    sources: &[&SceneRuntimeSnapshot],
    accepted: impl Fn(&DrawIdentity) -> bool,
) -> Arc<SceneBodies> {
    let mut result = SceneBodies::default();
    let mut decode_bytes = 8 * 1024 * 1024_u64;
    // Bound decoding even if every candidate is malformed or exceeds its budget.
    // Selection, including overflow, is independent of projection traversal order.
    let mut candidates = std::collections::BTreeMap::new();
    for draw in &projection.draws {
        if !accepted(&draw.id) {
            continue;
        }
        if draw.skin_palette.is_some() {
            result.skipped += 1;
            continue;
        }
        candidates.insert(&draw.id, draw);
        if candidates.len() > MAX_SCENE_BODIES * 4 {
            candidates.pop_last();
            result.skipped += 1;
        }
    }
    for draw in candidates.into_values() {
        let (shape, mesh) = match &draw.geometry {
            GeometrySourceKey::Generated(key) => {
                let shape = primitive_shape(key, draw.id.component, sources);
                let mesh = projection
                    .generated
                    .get(key)
                    .and_then(|g| match g.as_ref() {
                        GeneratedCurve::Tube(mesh) => Some(mesh.decoded_arc()),
                        GeneratedCurve::Line(_) => None,
                    })
                    .or_else(|| {
                        sources
                            .iter()
                            .find_map(|s| s.prepared.generated(key).map(|p| p.decoded_arc()))
                    });
                (shape, mesh)
            }
            GeometrySourceKey::Model(key) => {
                let mesh = sources.iter().find_map(|source| {
                    let model = source
                        .resources
                        .models
                        .get(&key.model.asset)
                        .filter(|m| m.version == key.model)?;
                    if let Some(verified) = source.prepared.primitive(key, &model.document) {
                        return Some(verified.decoded_arc());
                    }
                    // Legacy fixtures can supply authorized blocks without a prepared
                    // CPU cache. Never fetch missing data from another resource domain.
                    let bytes = model.document.primitive_output_bytes(&key.primitive).ok()?;
                    decode_bytes = decode_bytes.checked_sub(bytes)?;
                    model
                        .document
                        .decode_primitive(&key.primitive, bytes, |block| {
                            source.blocks.get(&block.blob).map(AsRef::as_ref)
                        })
                        .ok()
                        .map(Arc::new)
                });
                (SceneShape::Mesh, mesh)
            }
        };
        let mesh = mesh.filter(|m| {
            m.joints.is_none()
                && m.weights.is_none()
                && m.positions.len() <= MAX_COLLISION_TRIANGLES * 3
                && m.indices.len() <= MAX_COLLISION_TRIANGLES * 3
        });
        if shape == SceneShape::Mesh && mesh.is_none() {
            result.skipped += 1;
            continue;
        }
        result.bodies.push(SceneBody {
            id: draw.id.clone(),
            geometry: draw.geometry.clone(),
            world: draw.world,
            shape,
            mesh,
        });
    }
    // Reserve the first slots for cheap analytic bodies. Preserve identity order
    // within both classes, including for first-owner overlap resolution.
    result
        .bodies
        .sort_by_key(|body| body.shape == SceneShape::Mesh);
    result.skipped += result.bodies.len().saturating_sub(MAX_SCENE_BODIES);
    result.bodies.truncate(MAX_SCENE_BODIES);
    Arc::new(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        document::{PrefabDocument, SceneDocument},
        projection::*,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_resources::scene::SceneRootKind;

    #[test]
    fn fire_collision_freezes_only_accepted_draws_and_retires_one_prefab() {
        let mut ids = SequenceIdGenerator::new(904);
        let mut scene = SceneDocument::new("Smoke");
        let entity = scene.create_entity(&mut ids, None, "Sphere").unwrap();
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::UvSphereMesh(Default::default()),
            )
            .unwrap();
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut prefab = PrefabDocument::new(version.asset, "Door");
        prefab
            .scene
            .add_component(
                &mut ids,
                prefab.root,
                SceneComponentKind::CubeMesh(Default::default()),
            )
            .unwrap();
        let door = scene
            .instantiate_prefab(&mut ids, None, version.asset, "East")
            .unwrap();
        scene
            .instantiate_prefab(&mut ids, None, version.asset, "West")
            .unwrap();
        let instance = scene.entities[&door]
            .prefab_source
            .as_ref()
            .unwrap()
            .instance;
        let mut source = SceneRuntimeSnapshot::from_scene_document(
            ids.generate(),
            ids.generate(),
            SceneRootKind::Scene,
            scene,
        )
        .unwrap();
        source.resources.prefabs.insert(
            version.asset,
            Arc::new(Versioned {
                version,
                document: prefab,
            }),
        );
        let project = |overrides| {
            project_runtime_scene(
                &source.scene,
                &source.resources,
                &overrides,
                Default::default(),
                &|| false,
            )
            .unwrap()
        };
        let mut overrides = RuntimeProjectionOverrides::default();
        let projection = project(overrides.clone());
        let frame = freeze_fire_colliders(&projection, &[&source], |_| true);
        assert_eq!(frame.bodies.len(), 3);
        assert_eq!(
            frame
                .bodies
                .iter()
                .filter(|b| matches!(b.shape, SceneShape::Box(_)))
                .count(),
            2
        );
        assert_eq!(
            frame
                .bodies
                .iter()
                .filter(|b| matches!(b.shape, SceneShape::Sphere(_)))
                .count(),
            1
        );
        overrides.retired_prefabs.insert(instance);
        let retired = project(overrides);
        let one = freeze_fire_colliders(&retired, &[&source], |id| {
            matches!(id.component, ProjectedComponentId::Prefab { .. })
        });
        assert_eq!(one.bodies.len(), 1);
        assert!(
            !matches!(one.bodies[0].id.component, ProjectedComponentId::Prefab{ instance:i,.. } if i == instance)
        );
        assert_eq!(frame.bodies.len(), 3);
    }
}
