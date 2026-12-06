use super::*;
use crate::picking::{PickBackfaceMode, PickCamera, PickRequest, PickService};

fn assert_uv(actual: [f64; 2], expected: [f64; 2]) {
    for axis in 0..2 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-6,
            "{actual:?} != {expected:?}"
        );
    }
}

#[test]
fn wall_and_arc_use_the_rendered_triangles_in_both_directions() {
    let world = Affine3d::from_columns([
        [2., 0.25, 0.1],
        [0.1, 3., 0.5],
        [0., 0., 0.75],
        [100_000., -15_000., 90_000.],
    ]);
    let ray_origin = [0., 0., 1.];
    for shape in [
        UiSurfaceShape::Plane,
        UiSurfaceShape::Arc {
            angle_radians: 1.5,
            segments: 8,
        },
    ] {
        let geometry = UiSurface {
            shape,
            ..UiSurface::default()
        }
        .geometry()
        .unwrap();
        for expected in [[0., 0.1], [0.14, 0.43], [0.5, 0.5], [0.6, 0.92], [1., 0.25]] {
            let point = geometry.world_at_uv(world, expected).unwrap();
            let mut origin = world.transform_point(ray_origin);
            let vertical_offset = expected[1] - 0.5;
            let aligned = world.transform_vector([0., -vertical_offset * 0.9, 0.]);
            for axis in 0..3 {
                origin[axis] += aligned[axis];
            }
            let direction = std::array::from_fn(|i| (point[i] - origin[i]) * 17.);
            let hit = geometry.hit(world, PickRay { origin, direction }).unwrap();
            assert_uv(hit.uv, expected);
            assert!(
                hit.world_position
                    .iter()
                    .zip(point)
                    .all(|(actual, expected)| (*actual - expected).abs() < 1e-7)
            );
        }
    }
}

#[test]
fn plane_pick_uses_camera_conventions_and_drag_continues_past_edge() {
    let geometry = UiSurface::default().geometry().unwrap();
    let world = Affine3d::from_columns([[1., 0., 0.], [0., 1., 0.], [0., 0., -1.], [0., 0., 0.4]]);
    let camera = PickCamera {
        view_projection: [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        origin: [0.; 3],
    };
    // Reflecting Z only leaves winding intact, so reverse the winding with Y too.
    let world = Affine3d::from_columns({
        let mut columns = world.columns();
        columns[1][1] = -1.;
        columns
    });
    let expected = [0.18, 0.25];
    let viewport = [640., 360.];
    let screen = camera
        .project_point(geometry.world_at_uv(world, expected).unwrap(), viewport)
        .unwrap();
    let ray = PickService::ray_for_screen(&PickRequest {
        viewport,
        screen_point: screen,
        camera,
        backface: PickBackfaceMode::CullBackFaces,
        max_hits: 1,
    })
    .unwrap();
    assert_uv(geometry.hit(world, ray).unwrap().uv, expected);
    assert!(
        geometry
            .hit(
                Affine3d::IDENTITY,
                PickRay {
                    origin: [0., 0., -1.],
                    direction: [0., 0., 1.]
                }
            )
            .is_none()
    );
    let ray = PickRay {
        origin: [1.2, 0.9, 1.],
        direction: [0., 0., -1.],
    };
    assert!(geometry.hit(Affine3d::IDENTITY, ray).is_none());
    assert_uv(
        geometry.captured_uv(Affine3d::IDENTITY, ray, 0.8).unwrap(),
        [1.25, -0.5],
    );
}

#[test]
fn arc_capture_unwraps_and_valid_small_panels_still_hit() {
    let arc = UiSurface {
        shape: UiSurfaceShape::Arc {
            angle_radians: 1.5,
            segments: 24,
        },
        ..UiSurface::default()
    };
    let geometry = arc.geometry().unwrap();
    let radius = arc.world_width / 1.5;
    let ray_to_theta = |theta: f64| PickRay {
        origin: [0., 0., radius],
        direction: [theta.sin(), 0., -theta.cos()],
    };
    let left = geometry
        .captured_uv(Affine3d::IDENTITY, ray_to_theta(3.13), 2.55)
        .unwrap();
    let right = geometry
        .captured_uv(Affine3d::IDENTITY, ray_to_theta(-3.13), left[0])
        .unwrap();
    assert!(right[0] > left[0] && right[0] - left[0] < 0.02);
    assert!(
        geometry
            .captured_uv(
                Affine3d::IDENTITY,
                PickRay {
                    origin: [0., 0., radius],
                    direction: [0., 1., 0.]
                },
                left[0],
            )
            .is_none()
    );

    let small = UiSurface {
        shape: UiSurfaceShape::Arc {
            angle_radians: 0.2,
            segments: MAX_ARC_SEGMENTS,
        },
        logical_size: [4096, 1],
        world_width: 0.001,
        ..UiSurface::default()
    }
    .geometry()
    .unwrap();
    let ray = PickRay {
        origin: [0., 0., 1.],
        direction: [0., 0., -1.],
    };
    assert_uv(small.hit(Affine3d::IDENTITY, ray).unwrap().uv, [0.5, 0.5]);
}

#[test]
fn model_material_surface_roundtrips_and_validates_without_standalone_geometry() {
    for slot in [
        UiMaterialSlot::BaseColor,
        UiMaterialSlot::Emissive,
        UiMaterialSlot::BaseColorAndEmissive,
    ] {
        let surface = UiSurface {
            shape: UiSurfaceShape::ModelMaterial {
                slot,
                primitive_index: Some(1),
            },
            logical_size: [1024, 512],
            pixels_per_logical_unit: 2,
            ..UiSurface::default()
        };
        assert!(surface.is_model_material());
        assert_eq!(surface.model_material_binding(), Some((slot, Some(1))));
        surface.validate().unwrap();
        assert!(surface.geometry().is_err());
        let json = serde_json::to_string(&surface).unwrap();
        let parsed: UiSurface = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, surface);
    }
}
