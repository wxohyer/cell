//! 场景变换手柄几何、命中、拖拽与数学边界单元测试。

use super::*;
use cell_3d::{
    asset::LocalId,
    projection::{
        PrimitiveKey, ProjectedComponentId, ProjectedEntity, ResourceVersion, SceneProjection,
        StaticDraw,
    },
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use render::three_d::{OrbitCamera, StandardView};

fn fixture(
    parent_transform: SceneTransform,
    child_transform: SceneTransform,
) -> (SceneResourceSnapshot, SceneEntityId) {
    let mut ids = SequenceIdGenerator::new(1);
    let mut scene = SceneDocument::new("Gizmo");
    let parent = scene.create_entity(&mut ids, None, "Parent").unwrap();
    let child = scene
        .create_entity(&mut ids, Some(parent), "Child")
        .unwrap();
    scene.set_transform(parent, parent_transform).unwrap();
    scene.set_transform(child, child_transform).unwrap();
    let mut projection = SceneProjection::default();
    for id in [parent, child] {
        projection.entities.push(ProjectedEntity {
            id: ProjectedEntityId::Author(id),
            parent: scene.entities[&id].parent.map(ProjectedEntityId::Author),
            name: String::new(),
            world: ancestor_world(&scene, Some(id)).unwrap(),
            active: true,
        });
    }
    (
        SceneResourceSnapshot {
            provenance: None,
            project_revision: cell_project::ProjectRevision::INITIAL,
            author_revision: 0,
            author_dirty: false,
            stats: Default::default(),
            runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
                residency_generation: 0,
                readiness: Default::default(),
                effects: Default::default(),
                effect_models: Default::default(),
                project: ids.generate(),
                scene_asset: ids.generate(),
                scene,
                resources: Default::default(),
                materials: Default::default(),
                textures: Default::default(),
                animations: Default::default(),
                gaussians: Default::default(),
                audios: Default::default(),
                blocks: Default::default(),
                current_versions: Default::default(),
                projection,
                demand: cell_3d::display::ResourceDemand::FULL,
                prepared: Default::default(),
                root_kind: editor_resources::scene::SceneRootKind::Scene,
                source_identity: None,
                effect_version_aliases: Default::default(),
            }),
        },
        child,
    )
}
fn front_camera(size: Vec2) -> StaticCamera {
    let mut camera = OrbitCamera::default();
    camera.set_standard_view(StandardView::Front);
    camera.camera(size).unwrap()
}
fn close(a: V3, b: V3) {
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() < 1e-6, "{a:?} != {b:?}");
    }
}

#[test]
fn orthographic_axes_are_90_logical_pixels_at_different_viewport_sizes() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    for size in [
        Vec2::new(800., 600.),
        Vec2::new(1600., 1200.),
        Vec2::new(390., 700.),
    ] {
        let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
        let start = geometry.projection.project(geometry.pivot).unwrap().0;
        for axis in [0, 1] {
            assert!(
                (pixel_distance(start, geometry.axis_pixel(axis).unwrap()) - 90.).abs() < 0.001
            );
        }
        assert!(
            !geometry
                .mesh(None, None, &GuideColors::default())
                .vertices
                .is_empty()
        );
    }
}

#[test]
fn perspective_and_orthographic_round_trip_drag_to_known_world_displacement() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(900., 700.);
    for camera in [
        OrbitCamera::default().camera(size).unwrap(),
        front_camera(size),
    ] {
        let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
        let start = geometry
            .projection
            .project(add(geometry.pivot, mul(geometry.axes[0], 0.3)))
            .unwrap()
            .0;
        let end = geometry
            .projection
            .project(add(geometry.pivot, mul(geometry.axes[0], 0.7)))
            .unwrap()
            .0;
        let mut drag = geometry.begin(Handle::Axis(0), start).unwrap();
        close(drag.update(end).unwrap().translation, [0.4, 0., 0.]);
        close(drag.update(start).unwrap().translation, [0.; 3]);
    }
}

#[test]
fn negative_nonuniform_parent_and_rotated_child_use_exact_inverse_vector() {
    let h = std::f64::consts::FRAC_PI_8;
    let parent = SceneTransform {
        scale: [-2., 3., 0.5],
        ..Default::default()
    };
    let child = SceneTransform {
        rotation: [0., 0., h.sin(), h.cos()],
        scale: [-3., -2., 4.],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(parent, child);
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
    assert!(geometry.axes[0][0] < 0. && geometry.axes[0][1] > 0.);
    // 父级各向异性使变换后的局部轴不再正交，必须保留该剪切。
    assert!(dot(geometry.axes[0], geometry.axes[1]).abs() > 0.1);
    let start = geometry.projection.project(geometry.pivot).unwrap().0;
    let end = geometry
        .projection
        .project(add(geometry.pivot, geometry.axes[0]))
        .unwrap()
        .0;
    let result = geometry
        .begin(Handle::Axis(0), start)
        .unwrap()
        .update(end)
        .unwrap();
    close(
        geometry.parent.transform_vector(result.translation),
        geometry.axes[0],
    );
    assert_eq!(result.rotation, child.rotation);
    assert_eq!(result.scale, child.scale);
}

#[test]
fn rotated_axis_feedback_reports_local_not_parent_component() {
    let h = std::f64::consts::FRAC_PI_4;
    let child = SceneTransform { rotation: [0., 0., h.sin(), h.cos()], ..Default::default() };
    let (snapshot, entity) = fixture(SceneTransform::default(), child);
    let size = Vec2::new(800., 600.);
    let g = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
    let start = g.projection.project(g.pivot).unwrap().0;
    let end = g.projection.project(add(g.pivot, g.axes[0])).unwrap().0;
    let mut drag = g.begin(Handle::Axis(0), start).unwrap();
    close(drag.update(end).unwrap().translation, [0., 1., 0.]);
    assert!(drag.feedback().contains("+1.000"));
}

#[test]
fn plane_drag_preserves_unselected_axis_and_near_parallel_constraints_reject() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
    let start = geometry.projection.project(geometry.pivot).unwrap().0;
    let end = geometry
        .projection
        .project(add(geometry.pivot, [0.5, 0.7, 0.]))
        .unwrap()
        .0;
    close(
        geometry
            .begin(Handle::Plane(0, 1), start)
            .unwrap()
            .update(end)
            .unwrap()
            .translation,
        [0.5, 0.7, 0.],
    );
    assert!(geometry.begin(Handle::Axis(2), start).is_err());
    assert!(geometry.begin(Handle::Plane(0, 2), start).is_err());
    assert!(geometry.begin(Handle::Axis(3), start).is_err());
}

#[test]
fn hover_is_wider_than_line_and_plane_square_wins() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size).unwrap();
    let origin = geometry.projection.project(geometry.pivot).unwrap().0;
    assert_eq!(
        geometry.hit(Vec2::new(origin.x + 65., origin.y + 5.)),
        Some(Handle::Axis(0))
    );
    assert_eq!(
        geometry.hit(Vec2::new(origin.x + 65., origin.y + 10.)),
        None
    );
    assert_eq!(
        geometry.hit(Vec2::new(origin.x + 28., origin.y - 28.)),
        Some(Handle::Plane(0, 1))
    );
}

#[test]
fn invalid_and_ill_conditioned_inputs_never_produce_nan_mesh_or_transform() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    let camera = front_camera(size);
    assert!(Geometry::new(&snapshot, entity, camera, Vec2::ZERO).is_err());
    assert!(
        Geometry::new(
            &snapshot,
            entity,
            StaticCamera {
                view_projection: [[0.; 4]; 4],
                ..camera
            },
            size
        )
        .is_err()
    );
    let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
    let mut drag = geometry
        .begin(Handle::Axis(0), Vec2::new(400., 300.))
        .unwrap();
    assert!(drag.update(Vec2::new(f32::NAN, 0.)).is_err());
    assert!(drag.update(Vec2::new(f32::INFINITY, 0.)).is_err());
    for vertex in geometry
        .mesh(
            Some(Handle::Axis(0)),
            Some(Handle::Axis(0)),
            &GuideColors::default(),
        )
        .vertices
    {
        assert!(
            vertex
                .position
                .iter()
                .chain(&vertex.color)
                .all(|v| v.is_finite())
        );
        assert!(vertex.color[..3].iter().all(|v| *v <= vertex.color[3]));
    }
    let (bad, entity) = fixture(
        SceneTransform {
            scale: [1e-12, 1., 1.],
            ..Default::default()
        },
        SceneTransform::default(),
    );
    assert!(
        Geometry::new(&bad, entity, camera, size)
            .unwrap_err()
            .contains("奇异")
    );
}

#[test]
fn large_world_origin_drag_remains_small_and_preview_moves_only_expanded_subtree() {
    let origin = [1e12, -1e12, 1e12];
    let (mut snapshot, entity) = fixture(
        SceneTransform {
            translation: origin,
            ..Default::default()
        },
        SceneTransform::default(),
    );
    let size = Vec2::new(800., 600.);
    let camera = StaticCamera {
        origin,
        ..front_camera(size)
    };
    let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
    let start = Vec2::new(400., 300.);
    let end = geometry.projection.project([0.125, 0., 0.]).unwrap().0;
    let moved = geometry
        .begin(Handle::Axis(0), start)
        .unwrap()
        .update(end)
        .unwrap();
    close(moved.translation, [0.125, 0., 0.]);
    let mut ids = SequenceIdGenerator::new(100);
    let nested = ProjectedEntityId::Prefab {
        instance: ids.generate(),
        entity: ids.generate(),
    };
    let unrelated = snapshot.projection.entities[0].id;
    snapshot.projection.entities.push(ProjectedEntity {
        id: nested,
        parent: Some(ProjectedEntityId::Author(entity)),
        name: String::new(),
        world: Affine3d::IDENTITY,
        active: true,
    });
    for id in [ProjectedEntityId::Author(entity), nested, unrelated] {
        let world = Affine3d::from_scale_rotation_translation(
            [-2., 3., 4.],
            [0., 0., 0., 1.],
            add(origin, [2., 3., 4.]),
        );
        snapshot.projection.draws.push(StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: LocalId::new("node").unwrap(),
                primitive: LocalId::new("mesh").unwrap(),
            },
            entity: id,
            geometry: PrimitiveKey {
                model: ResourceVersion {
                    asset: ids.generate(),
                    revision: ids.generate(),
                },
                primitive: LocalId::new("mesh").unwrap(),
            }
            .into(),
            world,
            material: None,
            cast_shadows: true,
            receive_shadows: true,
            skin_palette: None,
        });
    }
    let overrides = geometry.overrides(&snapshot, moved).unwrap();
    assert_eq!(overrides.len(), 2);
    for draw in &snapshot.projection.draws[..2] {
        let after = overrides[&draw.id].columns();
        assert_eq!(after[..3], draw.world.columns()[..3]);
        close(sub(after[3], draw.world.columns()[3]), [0.125, 0., 0.]);
    }
    assert!(!overrides.contains_key(&snapshot.projection.draws[2].id));
    let draft = geometry.with_transform(moved).unwrap();
    close(draft.pivot, [0.125, 0., 0.]);
    close(geometry.pivot, [0.; 3]);
}

#[test]
fn prefab_placement_root_is_an_editable_author_entity() {
    let (mut snapshot, _) = fixture(SceneTransform::default(), SceneTransform::default());
    let mut ids = SequenceIdGenerator::new(100);
    let prefab = ids.generate();
    let placement = snapshot
        .scene
        .instantiate_prefab(&mut ids, None, prefab, "Placement")
        .unwrap();
    assert!(snapshot.scene.entities[&placement].prefab_source.is_some());
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, placement, front_camera(size), size).unwrap();
    let transformed = geometry
        .begin(Handle::Axis(0), Vec2::new(400., 300.))
        .unwrap()
        .update(Vec2::new(450., 300.))
        .unwrap();
    assert!(transformed.translation[0] > 0.);
    assert_eq!(
        snapshot.scene.transform(placement).unwrap().translation,
        [0.; 3]
    );
}

fn ring_pixel(geometry: &Geometry, axis: usize, degrees: f64) -> Vec2 {
    geometry
        .projection
        .project(geometry.ring_point(axis, degrees.to_radians()))
        .unwrap()
        .0
}
fn quaternion_close(a: [f64; 4], b: [f64; 4]) {
    let ra = Affine3d::from_scale_rotation_translation([1.; 3], a, [0.; 3]);
    let rb = Affine3d::from_scale_rotation_translation([1.; 3], b, [0.; 3]);
    for i in 0..3 {
        close(ra.columns()[i], rb.columns()[i]);
    }
}
fn insert_test_model(
    snapshot: &mut SceneResourceSnapshot,
    draw: usize,
    transform: SceneTransform,
) {
    use cell_3d::{
        asset::{CoordinateSystem, ModelAsset, ModelNode, Transform},
        projection::Versioned,
    };
    let draw = &snapshot.projection.draws[draw];
    let model = draw.geometry.model().unwrap().model;
    let node = draw.id.node.clone();
    snapshot.resources.models.insert(
        model.asset,
        Arc::new(Versioned {
            version: model,
            document: ModelAsset {
                lighting: None,
                skinning: None,
                coordinates: CoordinateSystem::RightHandedYUpMeters,
                blocks: vec![],
                meshes: vec![],
                material_slots: vec![],
                nodes: vec![ModelNode {
                    id: node,
                    name: String::new(),
                    parent: None,
                    mesh: None,
                    transform: Transform {
                        translation: transform.translation,
                        rotation: transform.rotation,
                        scale: transform.scale,
                    },
                }],
                thumbnail_view: Default::default(),
            },
        }),
    );
}

#[test]
fn rotation_rings_solve_in_author_local_space_under_reflection_and_shear() {
    let h = std::f64::consts::FRAC_PI_8;
    let parent = SceneTransform {
        scale: [-2., 3., 0.6],
        ..Default::default()
    };
    let original = SceneTransform {
        rotation: [0., 0., h.sin(), h.cos()],
        scale: [-3., 2., -1.],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(parent, original);
    let size = Vec2::new(1000., 800.);
    let geometry = Geometry::new(
        &snapshot,
        entity,
        OrbitCamera::default().camera(size).unwrap(),
        size,
    )
    .unwrap()
    .with_tool(Tool::Rotate);
    for axis in 0..3 {
        let start = ring_pixel(&geometry, axis, 25.);
        let mut drag = geometry.begin(Handle::RotateAxis(axis), start).unwrap();
        let mut value = original;
        for degrees in [40., 65., 90., 115.] {
            value = drag.update(ring_pixel(&geometry, axis, degrees)).unwrap();
        }
        let mut q = [0., 0., 0., std::f64::consts::FRAC_1_SQRT_2];
        q[axis] = std::f64::consts::FRAC_1_SQRT_2;
        quaternion_close(value.rotation, quaternion_product(original.rotation, q));
        assert_eq!(value.translation, original.translation);
        assert_eq!(value.scale, original.scale);
        assert!((value.rotation.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1e-12);
        assert!(drag.feedback().contains("+90.0°"));
    }
    // 局部圆有意显示为仿射椭圆，不是归一化轴圆。
    assert!(
        (norm(sub(geometry.ring_point(2, 0.), geometry.pivot))
            - norm(sub(
                geometry.ring_point(2, std::f64::consts::FRAC_PI_2),
                geometry.pivot
            )))
        .abs()
            < 1e-6
    );
    assert!(dot(geometry.basis[0], geometry.basis[1]).abs() > 1.);
}

#[test]
fn rotation_unwraps_multiple_turns_and_full_turn_restores_quaternion_sign() {
    let original = SceneTransform {
        rotation: [0., 0., 0., -1.],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(SceneTransform::default(), original);
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Rotate);
    let start = ring_pixel(&geometry, 2, 170.);
    let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
    assert_eq!(drag.update(start).unwrap(), original);
    for step in 1..=36 {
        drag.update(ring_pixel(&geometry, 2, 170. + step as f64 * 20.))
            .unwrap();
    }
    // 屏幕坐标具有周期性；完整两圈是语义无改动。
    assert_eq!(drag.value, original);
    assert!(drag.feedback().contains("+720.0°"));
    for step in 1..=4 {
        drag.update(ring_pixel(&geometry, 2, 890. - step as f64 * 20.))
            .unwrap();
    }
    assert!(drag.feedback().contains("+640.0°"));
}

#[test]
fn rotate_projection_rejection_and_mode_filter_do_not_mutate_drag() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Rotate);
    let center = Vec2::new(400., 300.);
    assert!(geometry.begin(Handle::RotateAxis(0), center).is_err());
    assert!(geometry.begin(Handle::RotateAxis(2), center).is_err());
    assert!(geometry.begin(Handle::Axis(0), center).is_err());
    let start = ring_pixel(&geometry, 2, 20.);
    let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
    assert!(drag.update(Vec2::new(f32::NAN, 0.)).is_err());
    assert!(drag.update(center).is_err());
    assert_eq!(drag.update(start).unwrap(), geometry.original);
}

#[test]
fn rotation_radius_rejection_scales_with_parent_not_absolute_author_units() {
    let (snapshot, entity) = fixture(
        SceneTransform {
            scale: [1e12; 3],
            ..Default::default()
        },
        SceneTransform::default(),
    );
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Rotate);
    let mut drag = geometry
        .begin(Handle::RotateAxis(2), ring_pixel(&geometry, 2, 0.))
        .unwrap();
    let value = drag.update(ring_pixel(&geometry, 2, 30.)).unwrap();
    quaternion_close(
        value.rotation,
        [
            0.,
            0.,
            (15_f64).to_radians().sin(),
            (15_f64).to_radians().cos(),
        ],
    );
}

#[test]
fn axis_scale_uses_frozen_local_axis_and_keeps_other_channels_and_signs() {
    let original = SceneTransform {
        scale: [-2., 3., -4.],
        ..Default::default()
    };
    let parent = SceneTransform {
        scale: [-2., 3., 0.5],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(parent, original);
    let size = Vec2::new(1000., 800.);
    let geometry = Geometry::new(
        &snapshot,
        entity,
        OrbitCamera::default().camera(size).unwrap(),
        size,
    )
    .unwrap()
    .with_tool(Tool::Scale);
    for axis in 0..3 {
        let point = |factor| {
            geometry
                .projection
                .project(add(
                    geometry.pivot,
                    mul(geometry.axes[axis], geometry.length * factor),
                ))
                .unwrap()
                .0
        };
        let start = point(0.25);
        let mut drag = geometry.begin(Handle::ScaleAxis(axis), start).unwrap();
        assert_eq!(drag.update(start).unwrap(), original);
        let doubled = drag.update(point(1.25)).unwrap();
        assert!((doubled.scale[axis] / original.scale[axis] - 2.).abs() < 1e-6);
        assert_eq!(doubled.translation, original.translation);
        assert_eq!(doubled.rotation, original.rotation);
        for other in 0..3 {
            if other != axis {
                assert_eq!(doubled.scale[other], original.scale[other]);
            }
        }
        let crossed_pivot = drag.update(point(-0.75)).unwrap();
        assert!(crossed_pivot.scale[axis] / original.scale[axis] > 0.);
        assert!((crossed_pivot.scale[axis] / original.scale[axis] - 0.5).abs() < 1e-6);
    }
}

#[test]
fn uniform_scale_preserves_ratios_with_tiny_values_and_has_finite_bounds() {
    let original = SceneTransform {
        scale: [-1e-200, 2e-100, -3.],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(SceneTransform::default(), original);
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Scale);
    let start = Vec2::new(400., 300.);
    let mut drag = geometry.begin(Handle::ScaleUniform, start).unwrap();
    assert_eq!(drag.update(start).unwrap(), original);
    assert_eq!(drag.update(Vec2::new(-1e20, 1e20)).unwrap(), original);
    let grown = drag.update(Vec2::new(500., 200.)).unwrap();
    let factor = grown.scale[0] / original.scale[0];
    assert!(factor > 1.);
    for i in 0..3 {
        assert!((grown.scale[i] / original.scale[i] - factor).abs() < 1e-12);
    }
    let largest = drag.update(Vec2::new(f32::MAX, -f32::MAX)).unwrap();
    assert!(largest.scale.iter().all(|v| v.is_finite() && *v != 0.));
    assert!(largest.scale[0] / original.scale[0] <= MAX_SCALE_FACTOR * (1. + 1e-14));
    assert_eq!(drag.update(start).unwrap(), original);
    assert_eq!(
        bounded_scale_factor([f64::MAX, 2., -3.], None, 100.).unwrap(),
        1.
    );
    assert!(bounded_scale_factor([1.; 3], None, f64::NAN).is_err());
}

#[test]
fn universal_arbitration_keeps_every_handle_reachable_and_center_wins() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(1000., 800.);
    let geometry = Geometry::new(
        &snapshot,
        entity,
        OrbitCamera::default().camera(size).unwrap(),
        size,
    )
    .unwrap()
    .with_tool(Tool::Universal);
    let center = geometry.projection.project(geometry.pivot).unwrap().0;
    assert_eq!(geometry.hit(center), Some(Handle::ScaleUniform));
    for axis in 0..3 {
        assert_eq!(
            geometry.hit(geometry.scale_pixel(axis).unwrap()),
            Some(Handle::ScaleAxis(axis))
        );
        assert_eq!(
            geometry.hit(geometry.axis_pixel(axis).unwrap()),
            Some(Handle::Axis(axis))
        );
        let sample = (0..360)
            .map(|degree| ring_pixel(&geometry, axis, degree as f64))
            .find(|p| geometry.hit(*p) == Some(Handle::RotateAxis(axis)))
            .unwrap_or_else(|| panic!("rotation axis {axis} is unreachable"));
        assert!(geometry.begin(Handle::RotateAxis(axis), sample).is_ok());
    }
    for (a, b) in PLANES {
        let p = geometry.plane_pixels(a, b).unwrap();
        assert_eq!(geometry.hit((p[0] + p[2]) * 0.5), Some(Handle::Plane(a, b)));
    }
    let mut drag = geometry.begin(Handle::ScaleUniform, center).unwrap();
    let next = geometry.axis_pixel(0).unwrap();
    let value = drag.update(next).unwrap();
    assert_eq!(value.translation, geometry.original.translation);
    assert_eq!(value.rotation, geometry.original.rotation);
}

#[test]
fn all_tools_emit_finite_premultiplied_meshes_with_bounded_vertex_counts() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    for camera in [
        front_camera(size),
        OrbitCamera::default().camera(size).unwrap(),
    ] {
        for tool in [Tool::Move, Tool::Rotate, Tool::Scale, Tool::Universal] {
            let geometry = Geometry::new(&snapshot, entity, camera, size)
                .unwrap()
                .with_tool(tool);
            let mesh = geometry.mesh(
                Some(Handle::RotateAxis(0)),
                Some(Handle::ScaleUniform),
                &GuideColors::default(),
            );
            assert!(!mesh.vertices.is_empty());
            assert!(mesh.vertices.len() < render::three_d::MAX_GIZMO_VERTICES);
            for vertex in mesh.vertices {
                assert!(
                    vertex
                        .position
                        .iter()
                        .chain(&vertex.color)
                        .all(|v| v.is_finite())
                );
                assert!(
                    vertex.color[..3]
                        .iter()
                        .all(|v| *v >= 0. && *v <= vertex.color[3])
                );
            }
        }
    }
}

#[test]
fn full_trs_overrides_match_direct_composition_and_noop_keeps_all_matrix_bits() {
    let h = std::f64::consts::FRAC_PI_8;
    let parent = SceneTransform {
        translation: [3., 2., 1.],
        scale: [-2., 3., 0.5],
        ..Default::default()
    };
    let original = SceneTransform {
        translation: [0.1, 0.2, 0.3],
        rotation: [0., 0., h.sin(), h.cos()],
        scale: [-2., 3., 4.],
    };
    let (mut snapshot, entity) = fixture(parent, original);
    let size = Vec2::new(800., 600.);
    // 把冻结相机居中到选中轴心，使整棵层级可见。
    let world_parent =
        ancestor_world(&snapshot.scene, snapshot.scene.entities[&entity].parent).unwrap();
    let camera = StaticCamera {
        origin: world_parent.transform_point(original.translation),
        ..front_camera(size)
    };
    let geometry = Geometry::new(&snapshot, entity, camera, size).unwrap();
    let model_local = Affine3d::from_scale_rotation_translation(
        [0.6, -0.7, 0.8],
        [h.sin(), 0., 0., h.cos()],
        [0.25, 1., -0.5],
    );
    let world = world_parent
        * Affine3d::from_scale_rotation_translation(
            original.scale,
            original.rotation,
            original.translation,
        )
        * model_local;
    let mut ids = SequenceIdGenerator::new(100);
    let id = DrawIdentity {
        component: ProjectedComponentId::Author(ids.generate()),
        node: LocalId::new("node").unwrap(),
        primitive: LocalId::new("mesh").unwrap(),
    };
    snapshot.projection.draws.push(StaticDraw {
        section_plane: None,
        id: id.clone(),
        entity: ProjectedEntityId::Author(entity),
        geometry: PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: LocalId::new("mesh").unwrap(),
        }
        .into(),
        world,
        material: None,
        cast_shadows: true,
        receive_shadows: true,
        skin_palette: None,
    });
    insert_test_model(
        &mut snapshot,
        0,
        SceneTransform {
            scale: [0.6, -0.7, 0.8],
            rotation: [h.sin(), 0., 0., h.cos()],
            translation: [0.25, 1., -0.5],
        },
    );
    assert_eq!(geometry.overrides(&snapshot, original).unwrap()[&id], world);
    let changed = SceneTransform {
        translation: [0.3, 0.5, 0.6],
        rotation: [h.sin(), 0., 0., h.cos()],
        scale: [-4., 1.5, 6.],
    };
    let expected = world_parent
        * Affine3d::from_scale_rotation_translation(
            changed.scale,
            changed.rotation,
            changed.translation,
        )
        * model_local;
    let actual = geometry.overrides(&snapshot, changed).unwrap()[&id];
    for i in 0..4 {
        close(actual.columns()[i], expected.columns()[i]);
    }
    let presented = geometry.with_transform(changed).unwrap();
    let expected_axis = normalize(world_parent.transform_vector(
        Affine3d::from_scale_rotation_translation([1.; 3], changed.rotation, [0.; 3]).columns()
            [0],
    ))
    .unwrap();
    close(presented.axes[0], expected_axis);
    assert_eq!(geometry.original, original);
}

#[test]
fn accepted_quaternion_tolerance_uses_actual_matrix_inverse_for_preview_and_rings() {
    let k = (1. + 5e-7_f64).sqrt() * std::f64::consts::FRAC_1_SQRT_2;
    let original = SceneTransform {
        rotation: [0., 0., k, k],
        scale: [-2., 3., 4.],
        ..Default::default()
    };
    original.validate().unwrap();
    let (mut snapshot, entity) = fixture(SceneTransform::default(), original);
    let size = Vec2::new(800., 600.);
    let geometry = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Rotate);
    let local = Affine3d::from_scale_rotation_translation(
        [1.2, -0.7, 0.3],
        [0., 0., 0., 1.],
        [2., 3., 4.],
    );
    let world = Affine3d::from_scale_rotation_translation(
        original.scale,
        original.rotation,
        original.translation,
    ) * local;
    let mut ids = SequenceIdGenerator::new(100);
    let id = DrawIdentity {
        component: ProjectedComponentId::Author(ids.generate()),
        node: LocalId::new("node").unwrap(),
        primitive: LocalId::new("mesh").unwrap(),
    };
    snapshot.projection.draws.push(StaticDraw {
        section_plane: None,
        id: id.clone(),
        entity: ProjectedEntityId::Author(entity),
        geometry: PrimitiveKey {
            model: ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            },
            primitive: LocalId::new("mesh").unwrap(),
        }
        .into(),
        world,
        material: None,
        cast_shadows: true,
        receive_shadows: true,
        skin_palette: None,
    });
    let changed = SceneTransform {
        scale: original.scale.map(|v| v * 2.),
        ..original
    };
    insert_test_model(
        &mut snapshot,
        0,
        SceneTransform {
            scale: [1.2, -0.7, 0.3],
            translation: [2., 3., 4.],
            ..Default::default()
        },
    );
    let expected = Affine3d::from_scale_rotation_translation(
        changed.scale,
        changed.rotation,
        changed.translation,
    ) * local;
    let actual = geometry.overrides(&snapshot, changed).unwrap()[&id];
    for (a, b) in actual
        .columns()
        .into_iter()
        .flatten()
        .zip(expected.columns().into_iter().flatten())
    {
        assert!(
            (a - b).abs() < 1e-10,
            "preview {a} differs from authoritative composition {b}"
        );
    }
    assert_eq!(geometry.overrides(&snapshot, original).unwrap()[&id], world);
    let start = ring_pixel(&geometry, 2, 10.);
    let mut drag = geometry.begin(Handle::RotateAxis(2), start).unwrap();
    assert_eq!(drag.update(start).unwrap(), original);
    let rotated = drag.update(ring_pixel(&geometry, 2, 70.)).unwrap();
    let expected_q = normalize_quaternion(quaternion_product(
        original.rotation,
        [0., 0., 0.5, 3_f64.sqrt() * 0.5],
    ))
    .unwrap();
    quaternion_close(rotated.rotation, expected_q);
}

#[test]
fn large_origin_rotation_scale_preserve_tiny_author_prefab_and_model_offsets() {
    use cell_3d::{document::PrefabDocument, projection::Versioned};
    let origin = [1e12, -1e12, 1e12];
    let (mut snapshot, selected) = fixture(
        SceneTransform {
            translation: origin,
            ..Default::default()
        },
        SceneTransform::default(),
    );
    let mut ids = SequenceIdGenerator::new(100);
    let child = snapshot
        .scene
        .create_entity(&mut ids, Some(selected), "Small author offset")
        .unwrap();
    let child_trs = SceneTransform {
        translation: [0.000125, 0.00025, 0.000375],
        ..Default::default()
    };
    snapshot.scene.set_transform(child, child_trs).unwrap();
    let prefab_asset = ids.generate();
    let placement = snapshot
        .scene
        .instantiate_prefab(
            &mut ids,
            Some(selected),
            prefab_asset,
            "Small Prefab offset",
        )
        .unwrap();
    let placement_trs = SceneTransform {
        translation: [-0.00025, 0.000375, 0.],
        ..Default::default()
    };
    snapshot
        .scene
        .set_transform(placement, placement_trs)
        .unwrap();
    let instance = snapshot.scene.entities[&placement]
        .prefab_source
        .as_ref()
        .unwrap()
        .instance;
    let mut prefab = PrefabDocument::new(prefab_asset, "Definition");
    let definition_trs = SceneTransform {
        translation: [0.00005, 0.0001, -0.0002],
        ..Default::default()
    };
    prefab
        .scene
        .set_transform(prefab.root, definition_trs)
        .unwrap();
    let expanded = ProjectedEntityId::Prefab {
        instance,
        entity: prefab.root,
    };
    snapshot.resources.prefabs.insert(
        prefab_asset,
        Arc::new(Versioned {
            version: ResourceVersion {
                asset: prefab_asset,
                revision: ids.generate(),
            },
            document: prefab,
        }),
    );
    let matrix = |t: SceneTransform| {
        Affine3d::from_scale_rotation_translation(t.scale, t.rotation, t.translation)
    };
    let world_root = matrix(SceneTransform {
        translation: origin,
        ..Default::default()
    });
    for (entity, parent, local) in [
        (
            ProjectedEntityId::Author(child),
            ProjectedEntityId::Author(selected),
            matrix(child_trs),
        ),
        (
            ProjectedEntityId::Author(placement),
            ProjectedEntityId::Author(selected),
            matrix(placement_trs),
        ),
        (
            expanded,
            ProjectedEntityId::Author(placement),
            matrix(placement_trs) * matrix(definition_trs),
        ),
    ] {
        snapshot.projection.entities.push(ProjectedEntity {
            id: entity,
            parent: Some(parent),
            name: String::new(),
            world: world_root * local,
            active: true,
        });
    }
    let model_trs = SceneTransform {
        translation: [0.001, 0.002, 0.003],
        ..Default::default()
    };
    let model = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    let relatives = [
        matrix(child_trs) * matrix(model_trs),
        matrix(placement_trs) * matrix(definition_trs) * matrix(model_trs),
    ];
    for (entity, relative) in [ProjectedEntityId::Author(child), expanded]
        .into_iter()
        .zip(relatives)
    {
        snapshot.projection.draws.push(StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: LocalId::new("node").unwrap(),
                primitive: LocalId::new("mesh").unwrap(),
            },
            entity,
            geometry: PrimitiveKey {
                model,
                primitive: LocalId::new("mesh").unwrap(),
            }
            .into(),
            world: world_root * relative,
            material: None,
            cast_shadows: true,
            receive_shadows: true,
            skin_palette: None,
        });
    }
    insert_test_model(&mut snapshot, 0, model_trs);
    let size = Vec2::new(800., 600.);
    let camera = StaticCamera {
        origin,
        ..front_camera(size)
    };
    let geometry = Geometry::new(&snapshot, selected, camera, size).unwrap();
    let c = std::f64::consts::FRAC_1_SQRT_2;
    let changed = SceneTransform {
        rotation: [0., 0., c, c],
        scale: [1e6; 3],
        ..Default::default()
    };
    let overrides = geometry.overrides(&snapshot, changed).unwrap();
    for (draw, relative) in snapshot.projection.draws.iter().zip(relatives) {
        let expected = world_root * matrix(changed) * relative;
        let actual = overrides[&draw.id];
        for i in 0..4 {
            close(actual.columns()[i], expected.columns()[i]);
        }
        let quantized_offset = sub(draw.world.columns()[3], origin);
        let naive = add(origin, matrix(changed).transform_vector(quantized_offset));
        assert!(
            norm(sub(naive, expected.columns()[3])) > 1.,
            "fixture must expose amplified world-origin quantization"
        );
    }
    let second = SceneTransform {
        scale: [2., 3., 4.],
        ..changed
    };
    // 后续草稿复用冻结局部缓存，仍组合新的完整 TRS。
    let overrides = geometry.overrides(&snapshot, second).unwrap();
    for (draw, relative) in snapshot.projection.draws.iter().zip(relatives) {
        let expected = world_root * matrix(second) * relative;
        for i in 0..4 {
            close(overrides[&draw.id].columns()[i], expected.columns()[i]);
        }
    }
}

#[test]
fn world_space_translate_and_rotate_use_world_axes_on_rotated_entity() {
    let h = std::f64::consts::FRAC_PI_4; // 90 deg around Z
    let original = SceneTransform {
        rotation: [0., 0., h.sin(), h.cos()],
        ..Default::default()
    };
    let (snapshot, entity) = fixture(SceneTransform::default(), original);
    let size = Vec2::new(800., 600.);

    // 1. 世界坐标系平移：实体绕 Z 旋转 90° 后，拖动 X 轴仍沿世界 +X 移动。
    let move_geo = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Move)
        .with_space(Space::World);
    close(move_geo.axes[0], [1., 0., 0.]);
    let start = move_geo.projection.project(move_geo.pivot).unwrap().0;
    let end = move_geo
        .projection
        .project(add(move_geo.pivot, [0.6, 0., 0.]))
        .unwrap()
        .0;
    let mut move_drag = move_geo.begin(Handle::Axis(0), start).unwrap();
    let moved = move_drag.update(end).unwrap();
    close(moved.translation, [0.6, 0., 0.]);
    assert!(move_drag.feedback().contains("+0.600"));
    // 草稿更新后世界坐标系轴向不变。
    let moved_geo = move_geo.with_transform(moved).unwrap();
    close(moved_geo.axes[0], [1., 0., 0.]);

    // 2. 世界坐标系旋转：绕世界 X 轴旋转 90°，应左乘 q_x * q_original 而非右乘。
    let rot_geo = Geometry::new(
        &snapshot,
        entity,
        OrbitCamera::default().camera(size).unwrap(),
        size,
    )
    .unwrap()
    .with_tool(Tool::Rotate)
    .with_space(Space::World);
    let r_start = ring_pixel(&rot_geo, 0, 20.);
    let mut rot_drag = rot_geo.begin(Handle::RotateAxis(0), r_start).unwrap();
    let mut rotated = original;
    for deg in [50., 80., 110.] {
        rotated = rot_drag.update(ring_pixel(&rot_geo, 0, deg)).unwrap();
    }
    let q_x_90 = [std::f64::consts::FRAC_1_SQRT_2, 0., 0., std::f64::consts::FRAC_1_SQRT_2];
    quaternion_close(rotated.rotation, quaternion_product(q_x_90, original.rotation));
}

#[test]
fn incremental_snap_quantizes_translate_rotate_and_scale_drags() {
    let (snapshot, entity) = fixture(SceneTransform::default(), SceneTransform::default());
    let size = Vec2::new(800., 600.);
    let snap = SnapConfig {
        enabled: true,
        translate_step: 0.25,
        rotate_step_deg: 15.0,
        scale_step: 0.25,
    };

    // 平移吸附：0.38 -> 0.50，0.11 -> 0.00
    let move_geo = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Move)
        .with_space(Space::World);
    let start = move_geo.projection.project(move_geo.pivot).unwrap().0;
    let target = move_geo
        .projection
        .project(add(move_geo.pivot, [0.38, 0.11, 0.]))
        .unwrap()
        .0;
    let mut drag = move_geo.begin(Handle::Plane(0, 1), start).unwrap();
    let snapped_move = drag.update_with_snap(target, snap).unwrap();
    close(snapped_move.translation, [0.5, 0., 0.]);

    // 旋转吸附：23° -> 30°（步长 15°）
    let rot_geo = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Rotate);
    let r0 = ring_pixel(&rot_geo, 2, 0.);
    let mut r_drag = rot_geo.begin(Handle::RotateAxis(2), r0).unwrap();
    let snapped_rot = r_drag
        .update_with_snap(ring_pixel(&rot_geo, 2, 23.), snap)
        .unwrap();
    let half_30 = 15.0_f64.to_radians();
    quaternion_close(snapped_rot.rotation, [0., 0., half_30.sin(), half_30.cos()]);
    assert!(r_drag.feedback().contains("+30.0°"));

    // 缩放吸附：拖动到约 1.62 倍 -> 量化到 1.50（步长 0.25）
    let scale_geo = Geometry::new(&snapshot, entity, front_camera(size), size)
        .unwrap()
        .with_tool(Tool::Scale);
    let s_point = |factor| {
        scale_geo
            .projection
            .project(add(
                scale_geo.pivot,
                mul(scale_geo.local_axes[0], scale_geo.length * factor),
            ))
            .unwrap()
            .0
    };
    let mut s_drag = scale_geo.begin(Handle::ScaleAxis(0), s_point(0.25)).unwrap();
    // exponent = 0.7 * ln(2) => 2^0.7 ≈ 1.6245 -> snaps to 1.50 (with step 0.25)
    let snapped_scale = s_drag.update_with_snap(s_point(0.95), snap).unwrap();
    assert!((snapped_scale.scale[0] - 1.5).abs() < 1e-6);
}

#[test]
fn multi_selection_roots_deduplicates_and_drops_selected_descendants() {
    let mut ids = SequenceIdGenerator::new(1);
    let mut scene = SceneDocument::new("MultiRoots");
    let a = scene.create_entity(&mut ids, None, "A").unwrap();
    let a_child = scene.create_entity(&mut ids, Some(a), "A_Child").unwrap();
    let a_grand = scene
        .create_entity(&mut ids, Some(a_child), "A_Grand")
        .unwrap();
    let b = scene.create_entity(&mut ids, None, "B").unwrap();

    let roots = multi::selection_roots(&scene, &[a, a_child, a_grand, b, a]);
    assert_eq!(roots, vec![a, b]);
}

#[test]
fn multi_transform_translate_rotate_and_scale_respect_pivot_modes() {
    let mut ids = SequenceIdGenerator::new(1);
    let mut scene = SceneDocument::new("MultiTransform");
    let a = scene.create_entity(&mut ids, None, "A").unwrap();
    let b = scene.create_entity(&mut ids, None, "B").unwrap();
    scene
        .set_transform(
            a,
            SceneTransform {
                translation: [-1., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    scene
        .set_transform(
            b,
            SceneTransform {
                translation: [1., 0., 0.],
                ..Default::default()
            },
        )
        .unwrap();
    let mut projection = SceneProjection::default();
    for id in [a, b] {
        projection.entities.push(ProjectedEntity {
            id: ProjectedEntityId::Author(id),
            parent: None,
            name: String::new(),
            world: ancestor_world(&scene, Some(id)).unwrap(),
            active: true,
        });
    }
    let snapshot = SceneResourceSnapshot {
        provenance: None,
        project_revision: cell_project::ProjectRevision::INITIAL,
        author_revision: 0,
        author_dirty: false,
        stats: Default::default(),
        runtime: std::sync::Arc::new(editor_resources::scene::SceneRuntimeSnapshot {
            residency_generation: 0,
            readiness: Default::default(),
            effects: Default::default(),
            effect_models: Default::default(),
            project: ids.generate(),
            scene_asset: ids.generate(),
            scene,
            resources: Default::default(),
            materials: Default::default(),
            textures: Default::default(),
            animations: Default::default(),
            gaussians: Default::default(),
            audios: Default::default(),
            blocks: Default::default(),
            current_versions: Default::default(),
            projection,
            demand: cell_3d::display::ResourceDemand::FULL,
            prepared: Default::default(),
            root_kind: editor_resources::scene::SceneRootKind::Scene,
            source_identity: None,
            effect_version_aliases: Default::default(),
        }),
    };
    let size = Vec2::new(800., 600.);
    let camera = front_camera(size);

    // 1. 中位点平移：A(-1,0,0) 与 B(1,0,0) 的中位点为 (0,0,0)，同步沿 +X 平移 0.5
    let ctx_median =
        MultiTransformContext::new(&snapshot, &[a, b], a, PivotMode::Median, camera, size)
            .unwrap()
            .unwrap();
    close(ctx_median.pivot_world(), [0., 0., 0.]);
    let move_geo = Geometry::new(&snapshot, a, camera, size)
        .unwrap()
        .with_tool(Tool::Move)
        .with_space(Space::World)
        .with_pivot_world(ctx_median.pivot_world(), camera);
    let m_start = move_geo.projection.project(move_geo.pivot).unwrap().0;
    let m_end = move_geo
        .projection
        .project(add(move_geo.pivot, [0.5, 0., 0.]))
        .unwrap()
        .0;
    let mut m_drag = move_geo.begin(Handle::Axis(0), m_start).unwrap();
    m_drag.update(m_end).unwrap();
    let moved = ctx_median.solve(&m_drag).unwrap();
    close(moved[0].1.translation, [-0.5, 0., 0.]);
    close(moved[1].1.translation, [1.5, 0., 0.]);

    // 2. 中位点绕 Z 旋转 90°：A(-1,0,0) -> (0,-1,0)，B(1,0,0) -> (0,1,0)
    let rot_geo = Geometry::new(&snapshot, a, camera, size)
        .unwrap()
        .with_tool(Tool::Rotate)
        .with_space(Space::World)
        .with_pivot_world(ctx_median.pivot_world(), camera);
    let r0 = ring_pixel(&rot_geo, 2, 0.);
    let mut r_drag = rot_geo.begin(Handle::RotateAxis(2), r0).unwrap();
    for deg in [30., 60., 90.] {
        r_drag.update(ring_pixel(&rot_geo, 2, deg)).unwrap();
    }
    let rotated_median = ctx_median.solve(&r_drag).unwrap();
    close(rotated_median[0].1.translation, [0., -1., 0.]);
    close(rotated_median[1].1.translation, [0., 1., 0.]);
    let q_z_90 = [0., 0., std::f64::consts::FRAC_1_SQRT_2, std::f64::consts::FRAC_1_SQRT_2];
    quaternion_close(rotated_median[0].1.rotation, q_z_90);
    quaternion_close(rotated_median[1].1.rotation, q_z_90);

    // 3. 各自原点绕 Z 旋转 90°：位置保持不变，朝向各自旋转 90°
    let ctx_indiv = MultiTransformContext::new(
        &snapshot,
        &[a, b],
        a,
        PivotMode::IndividualOrigins,
        camera,
        size,
    )
    .unwrap()
    .unwrap();
    let rotated_indiv = ctx_indiv.solve(&r_drag).unwrap();
    close(rotated_indiv[0].1.translation, [-1., 0., 0.]);
    close(rotated_indiv[1].1.translation, [1., 0., 0.]);
    quaternion_close(rotated_indiv[0].1.rotation, q_z_90);
    quaternion_close(rotated_indiv[1].1.rotation, q_z_90);

    // 4. 缩放对比：中位点缩放 2x 会把 A/B 推开到 (-2,0,0)/(2,0,0)，各自原点保持位置不变
    let scale_geo = Geometry::new(&snapshot, a, camera, size)
        .unwrap()
        .with_tool(Tool::Scale)
        .with_pivot_world(ctx_median.pivot_world(), camera);
    let s_point = |factor| {
        scale_geo
            .projection
            .project(add(
                scale_geo.pivot,
                mul(scale_geo.local_axes[0], scale_geo.length * factor),
            ))
            .unwrap()
            .0
    };
    let mut s_drag = scale_geo.begin(Handle::ScaleAxis(0), s_point(0.25)).unwrap();
    s_drag.update(s_point(1.25)).unwrap();
    let scaled_median = ctx_median.solve(&s_drag).unwrap();
    close(scaled_median[0].1.translation, [-2., 0., 0.]);
    close(scaled_median[1].1.translation, [2., 0., 0.]);
    assert!((scaled_median[0].1.scale[0] - 2.).abs() < 1e-6);
    assert!((scaled_median[1].1.scale[0] - 2.).abs() < 1e-6);

    let scaled_indiv = ctx_indiv.solve(&s_drag).unwrap();
    close(scaled_indiv[0].1.translation, [-1., 0., 0.]);
    close(scaled_indiv[1].1.translation, [1., 0., 0.]);
    assert!((scaled_indiv[0].1.scale[0] - 2.).abs() < 1e-6);
    assert!((scaled_indiv[1].1.scale[0] - 2.).abs() < 1e-6);
}
