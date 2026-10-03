use cell_3d::{asset::VerifiedPrimitive, document::*, parametric::*, picking::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::Arc;
fn attach(
    scene: &mut SceneDocument,
    ids: &mut SequenceIdGenerator,
    kind: SceneComponentKind,
) -> (SceneEntityId, SceneComponentId) {
    let entity = scene.create_entity(ids, None, "Generated").unwrap();
    let id = ids.generate();
    scene.entities.get_mut(&entity).unwrap().components.push(id);
    scene
        .components
        .insert(id, SceneComponent { id, entity, kind });
    (entity, id)
}
#[test]
fn twelve_presets_project_without_any_model_resource_and_clear_cache_rebuilds() {
    let mut ids = SequenceIdGenerator::new(99100);
    let mut scene = SceneDocument::new_parametric("Derived");
    for kind in ParametricMeshKind::ALL {
        attach(&mut scene, &mut ids, kind.default_mesh().into_component());
    }
    for kind in CurvePreset::ALL {
        let value = kind.default_curve(&mut ids).into_component();
        attach(&mut scene, &mut ids, value);
    }
    let projection =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    assert_eq!(projection.draws.len(), 8);
    assert_eq!(projection.lines.len(), 4);
    assert_eq!(projection.generated.len(), 12);
    assert!(
        projection
            .draws
            .iter()
            .all(|d| matches!(d.geometry, GeometrySourceKey::Generated(_)))
    );
    assert!(projection.bounds.is_some());
    for source in projection.generated.values() {
        if let GeneratedCurve::Tube(mesh) = source.as_ref() {
            VerifiedPrimitive::from_generated(mesh).unwrap();
        }
    }
    let again =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    assert_eq!(again, projection);
}
#[test]
fn transform_and_surface_reuse_immutable_generator_results_and_inactivity_removes_outputs() {
    let mut ids = SequenceIdGenerator::new(99101);
    let mut scene = SceneDocument::new_parametric("Derived");
    let (entity, component) = attach(
        &mut scene,
        &mut ids,
        ParametricMeshKind::Cube.default_mesh().into_component(),
    );
    let original =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    let resources = SceneProjectionResources {
        generated: original.generated.clone(),
        ..Default::default()
    };
    let transform = scene.entities[&entity].components[0];
    if let SceneComponentKind::Transform(value) =
        &mut scene.components.get_mut(&transform).unwrap().kind
    {
        value.translation = [4., 5., 6.];
    }
    if let SceneComponentKind::CubeMesh(value) =
        &mut scene.components.get_mut(&component).unwrap().kind
    {
        value.surface.cast_shadows = false;
    }
    let changed = project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    assert_eq!(changed.draws[0].geometry, original.draws[0].geometry);
    assert!(!changed.draws[0].cast_shadows);
    let key = changed.generated.keys().next().unwrap();
    assert!(Arc::ptr_eq(
        &changed.generated[key],
        &original.generated[key]
    ));
    scene.entities.get_mut(&entity).unwrap().active = false;
    let inactive = project_static_scene(&scene, &resources, Default::default(), &|| false).unwrap();
    assert!(
        inactive.draws.is_empty() && inactive.lines.is_empty() && inactive.generated.is_empty()
    );
}
struct Empty;
impl PickGeometrySource for Empty {
    fn primitive(&self, _: &GeometrySourceKey) -> Result<Arc<PickPrimitive>, PickError> {
        Err(PickError::MissingPrimitive)
    }
}
#[test]
fn lines_pick_in_screen_pixels_and_circle_closure_is_visible_and_not_synthetic_model() {
    let mut ids = SequenceIdGenerator::new(99102);
    let mut scene = SceneDocument::new_parametric("Line");
    let mut curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    if let ParametricCurve::Bezier(value) = &mut curve {
        if let BezierShape::Free { points, .. } = &mut value.shape {
            points[0].position = [-0.8, 0., 0.5];
            points[0].handle_right = [0.4, 0., 0.];
            points[1].position = [0.8, 0., 0.5];
            points[1].handle_left = [-0.4, 0., 0.];
        }
    }
    let (entity, _) = attach(&mut scene, &mut ids, curve.into_component());
    let projection =
        project_static_scene(&scene, &Default::default(), Default::default(), &|| false).unwrap();
    let camera = PickCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0.; 3],
    };
    let mut service = PickService::default();
    let request = PickRequest {
        viewport: [200., 200.],
        screen_point: [100., 102.],
        camera,
        backface: PickBackfaceMode::IncludeBackFaces,
        max_hits: 16,
    };
    let result = service.pick(&projection, &request, &Empty).unwrap();
    assert_eq!(
        result.nearest().unwrap().entity,
        ProjectedEntityId::Author(entity)
    );
    assert!(matches!(
        result.nearest().unwrap().primitive,
        GeometrySourceKey::Generated(_)
    ));
    let mut miss = request.clone();
    miss.screen_point[1] = 110.;
    assert!(
        service
            .pick(&projection, &miss, &Empty)
            .unwrap()
            .hits
            .is_empty()
    );
    let clipped =
        project_world_line_segment(camera, [200., 200.], [[-0.8, 0., -0.2], [0.8, 0., 0.8]])
            .unwrap();
    assert!(clipped.parameters[0] > 0.);
    assert!(clipped.depth.iter().all(|z| *z >= 0. && *z <= 1.));
}

#[test]
fn line_projection_rebases_translation_before_adding_tiny_local_coordinates() {
    let camera = PickCamera {
        view_projection: [
            [1000., 0., 0., 0.],
            [0., 1000., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [1e15, 1e15, 1e15],
    };
    let world = math::core::Affine3d::from_scale_rotation_translation(
        [1.; 3],
        [0., 0., 0., 1.],
        camera.origin,
    );
    let line = cell_3d::picking::project_local_line_segment(
        camera,
        [200., 200.],
        world,
        [[-0.0005, 0., 0.5], [0.0005, 0., 0.5]],
    )
    .unwrap();
    assert!((line.screen[0][0] - 50.).abs() < 1e-10);
    assert!((line.screen[1][0] - 150.).abs() < 1e-10);
}
