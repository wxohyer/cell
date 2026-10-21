//! Prepared projection must preserve dynamic validation and exact immutable source ownership.
use super::*;
use crate::asset::AssetData;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::cell::Cell;

fn fixture() -> (SceneDocument, SceneProjectionResources, SceneEntityId) {
    let AssetData::Model(model) =
        crate::asset::AssetDocument::decode(include_bytes!("../tests/fixtures/model-v1.json"))
            .unwrap()
            .data
    else {
        panic!("Model fixture")
    };
    let mut ids = SequenceIdGenerator::new(735_000);
    let version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let mut scene = SceneDocument::new("Prepared runtime projection");
    let root = scene.create_entity(&mut ids, None, "Root").unwrap();
    scene
        .add_component(
            &mut ids,
            root,
            SceneComponentKind::MeshRenderer {
                model: version.asset,
                material_bindings: Vec::new(),
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    let resources = SceneProjectionResources {
        models: BTreeMap::from([(
            version.asset,
            Arc::new(Versioned {
                version,
                document: model,
            }),
        )]),
        ..Default::default()
    };
    (scene, resources, root)
}
fn direct(
    scene: &SceneDocument,
    resources: &SceneProjectionResources,
    overrides: &RuntimeProjectionOverrides,
    limits: ProjectionLimits,
) -> Result<SceneProjection, ProjectionError> {
    project_runtime_scene(scene, resources, overrides, limits, &|| false)
}
#[test]
fn repeated_prepared_projection_matches_direct_transforms_active_and_source_bytes() {
    let (scene, resources, root) = fixture();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let prepared = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let mut overrides = RuntimeProjectionOverrides::default();
    for step in 0..5 {
        overrides.transforms.insert(
            ProjectedEntityId::Author(root),
            SceneTransform {
                translation: [step as f64, -2., 3.],
                scale: [-2., 3., 1.],
                ..Default::default()
            },
        );
        overrides
            .active
            .insert(ProjectedEntityId::Author(root), step % 2 == 0);
        assert_eq!(
            prepared.project(&overrides, &|| false).unwrap(),
            direct(&scene, &resources, &overrides, Default::default()).unwrap()
        );
    }
    assert_eq!(prepared.models.lock().unwrap().len(), 1);
    assert_eq!(serde_json::to_vec(&scene).unwrap(), bytes);
}
#[test]
fn same_resource_version_different_contents_have_independent_preparation() {
    let (scene, resources, _) = fixture();
    let first = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let initial = first.project(&Default::default(), &|| false).unwrap();
    let mut changed = resources.clone();
    let resource = changed.models.values_mut().next().unwrap();
    Arc::make_mut(resource).document.nodes[0]
        .transform
        .translation[0] += 11.;
    let second =
        PreparedRuntimeProjection::new(scene.clone(), changed.clone(), Default::default(), &|| {
            false
        })
        .unwrap();
    let later = second.project(&Default::default(), &|| false).unwrap();
    assert_ne!(initial, later);
    assert_eq!(
        later,
        direct(&scene, &changed, &Default::default(), Default::default()).unwrap()
    );
    assert_eq!(
        first.project(&Default::default(), &|| false).unwrap(),
        initial
    );
    let mut malformed = scene;
    malformed.schema_id = "different".into();
    assert!(
        PreparedRuntimeProjection::new(malformed, resources, Default::default(), &|| false)
            .is_err()
    );
}
#[test]
fn missing_inactive_resource_still_fails_only_when_activated_and_does_not_cache_partial_work() {
    let (mut scene, resources, _) = fixture();
    let mut ids = SequenceIdGenerator::new(736_000);
    let entity = scene
        .create_entity(&mut ids, None, "Hidden Gaussian")
        .unwrap();
    scene.entities.get_mut(&entity).unwrap().active = false;
    let missing_source = ids.generate();
    scene
        .add_component(
            &mut ids,
            entity,
            SceneComponentKind::GaussianRenderer {
                source: missing_source,
            },
        )
        .unwrap();
    let prepared = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let hidden = prepared.project(&Default::default(), &|| false).unwrap();
    assert_eq!(
        hidden,
        direct(&scene, &resources, &Default::default(), Default::default()).unwrap()
    );
    let fresh = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let mut overrides = RuntimeProjectionOverrides::default();
    overrides
        .active
        .insert(ProjectedEntityId::Author(entity), true);
    assert!(matches!(
        fresh.project(&overrides, &|| false),
        Err(ProjectionError::Resource(_))
    ));
    assert!(matches!(
        direct(&scene, &resources, &overrides, Default::default()),
        Err(ProjectionError::Resource(_))
    ));
    assert!(fresh.models.lock().unwrap().is_empty());
    assert_eq!(
        fresh.project(&Default::default(), &|| false).unwrap(),
        hidden
    );
}
#[test]
fn prepared_projection_keeps_dynamic_override_and_fixed_budget_checks() {
    let (scene, resources, root) = fixture();
    let limits = ProjectionLimits {
        max_expanded_entities: 0,
        ..Default::default()
    };
    let prepared =
        PreparedRuntimeProjection::new(scene.clone(), resources.clone(), limits, &|| false)
            .unwrap();
    assert!(matches!(
        prepared.project(&Default::default(), &|| false),
        Err(ProjectionError::Budget("expanded entities"))
    ));
    assert!(matches!(
        direct(&scene, &resources, &Default::default(), limits),
        Err(ProjectionError::Budget("expanded entities"))
    ));
    let prepared =
        PreparedRuntimeProjection::new(scene, resources, Default::default(), &|| false).unwrap();
    prepared.project(&Default::default(), &|| false).unwrap();
    let mut overrides = RuntimeProjectionOverrides::default();
    overrides.transforms.insert(
        ProjectedEntityId::Author(root),
        SceneTransform {
            translation: [f64::NAN, 0., 0.],
            ..Default::default()
        },
    );
    assert!(prepared.project(&overrides, &|| false).is_err());
    overrides.transforms.clear();
    let mut ids = SequenceIdGenerator::new(737_000);
    overrides
        .active
        .insert(ProjectedEntityId::Author(ids.generate()), true);
    assert!(matches!(
        prepared.project(&overrides, &|| false),
        Err(ProjectionError::RuntimeTarget(_))
    ));
}
#[test]
fn cancelled_or_invalid_model_preparation_is_not_cached_and_retry_succeeds() {
    let (scene, resources, _) = fixture();
    assert!(matches!(
        PreparedRuntimeProjection::new(
            scene.clone(),
            resources.clone(),
            Default::default(),
            &|| true
        ),
        Err(ProjectionError::Cancelled)
    ));
    let prepared = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let calls = Cell::new(0usize);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() >= 6
    };
    assert!(matches!(
        prepared.project(&Default::default(), &cancelled),
        Err(ProjectionError::Cancelled)
    ));
    assert!(prepared.models.lock().unwrap().is_empty());
    assert_eq!(
        prepared.project(&Default::default(), &|| false).unwrap(),
        direct(&scene, &resources, &Default::default(), Default::default()).unwrap()
    );
    assert!(matches!(
        prepared.project(&Default::default(), &|| true),
        Err(ProjectionError::Cancelled)
    ));
    let mut invalid = resources;
    Arc::make_mut(invalid.models.values_mut().next().unwrap())
        .document
        .nodes[0]
        .transform
        .translation[0] = f64::NAN;
    let prepared =
        PreparedRuntimeProjection::new(scene, invalid, Default::default(), &|| false).unwrap();
    assert!(matches!(
        prepared.project(&Default::default(), &|| false),
        Err(ProjectionError::Model(_))
    ));
    assert!(prepared.models.lock().unwrap().is_empty());
}

#[test]
fn prepared_prefab_retirement_and_generated_geometry_match_uncached_projection() {
    let (mut scene, mut resources, root) = fixture();
    let mut ids = SequenceIdGenerator::new(738_000);
    let version = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let mut prefab = PrefabDocument::new(version.asset, "Prefab");
    prefab
        .scene
        .add_component(
            &mut ids,
            prefab.root,
            crate::parametric::ParametricMeshKind::Cube
                .default_mesh()
                .into_component(),
        )
        .unwrap();
    resources.prefabs.insert(
        version.asset,
        Arc::new(Versioned {
            version,
            document: prefab,
        }),
    );
    let placement = scene
        .instantiate_prefab(&mut ids, Some(root), version.asset, "Placement")
        .unwrap();
    let instance = scene.entities[&placement]
        .prefab_source
        .as_ref()
        .unwrap()
        .instance;
    let prepared = PreparedRuntimeProjection::new(
        scene.clone(),
        resources.clone(),
        Default::default(),
        &|| false,
    )
    .unwrap();
    let mut overrides = RuntimeProjectionOverrides::default();
    for retired in [false, true, false] {
        if retired {
            overrides.retired_prefabs.insert(instance);
        } else {
            overrides.retired_prefabs.clear();
        }
        assert_eq!(
            prepared.project(&overrides, &|| false).unwrap(),
            direct(&scene, &resources, &overrides, Default::default()).unwrap()
        );
    }
    overrides.retired_prefabs.insert(ids.generate());
    assert!(matches!(
        prepared.project(&overrides, &|| false),
        Err(ProjectionError::RuntimePrefabTarget(_))
    ));
}

#[test]
fn switching_retired_prefabs_does_not_accumulate_cache_or_bypass_aggregate_budget() {
    let (mut scene, mut resources, _) = fixture();
    let mut ids = SequenceIdGenerator::new(739_000);
    let original = resources.models.values().next().unwrap().clone();
    let nodes = original.document.nodes.len();
    let mut instances = Vec::new();
    for _ in 0..2 {
        let version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        resources.models.insert(
            version.asset,
            Arc::new(Versioned {
                version,
                document: original.document.clone(),
            }),
        );
        let prefab_version = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut prefab = PrefabDocument::new(prefab_version.asset, "Optional model");
        prefab
            .scene
            .add_component(
                &mut ids,
                prefab.root,
                SceneComponentKind::MeshRenderer {
                    model: version.asset,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        resources.prefabs.insert(
            prefab_version.asset,
            Arc::new(Versioned {
                version: prefab_version,
                document: prefab,
            }),
        );
        let root = scene
            .instantiate_prefab(&mut ids, None, prefab_version.asset, "Optional instance")
            .unwrap();
        instances.push(
            scene.entities[&root]
                .prefab_source
                .as_ref()
                .unwrap()
                .instance,
        );
    }
    let limits = ProjectionLimits {
        max_model_nodes: nodes * 2,
        ..Default::default()
    };
    let prepared =
        PreparedRuntimeProjection::new(scene.clone(), resources.clone(), limits, &|| false)
            .unwrap();
    for retired in [instances[0], instances[1], instances[0]] {
        let overrides = RuntimeProjectionOverrides {
            retired_prefabs: std::collections::BTreeSet::from([retired]),
            ..Default::default()
        };
        assert_eq!(
            prepared.project(&overrides, &|| false).unwrap(),
            direct(&scene, &resources, &overrides, limits).unwrap()
        );
        assert_eq!(prepared.models.lock().unwrap().len(), 2);
    }
    let keys: Vec<_> = prepared.models.lock().unwrap().keys().copied().collect();
    assert!(matches!(
        prepared.project(&Default::default(), &|| false),
        Err(ProjectionError::Budget("cached model nodes"))
    ));
    assert!(matches!(
        direct(&scene, &resources, &Default::default(), limits),
        Err(ProjectionError::Budget("cached model nodes"))
    ));
    assert_eq!(
        prepared
            .models
            .lock()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        keys
    );
}
