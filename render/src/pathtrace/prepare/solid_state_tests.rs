use super::*;
use std::collections::BTreeSet;

fn instance() -> GpuInstance {
    GpuInstance {
        world: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        inverse: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
        meta: [0; 4],
    }
}
fn triangle(points: [[f64; 3]; 3]) -> GpuTriangle {
    let mut out = GpuTriangle::zeroed();
    out.positions = points.map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, 0.]);
    out
}
fn voxel_mesh(cells: &BTreeSet<[i32; 3]>) -> Vec<GpuTriangle> {
    let mut out = Vec::new();
    for &[x, y, z] in cells {
        let corners = [
            [
                [x + 1, y, z],
                [x + 1, y + 1, z],
                [x + 1, y + 1, z + 1],
                [x + 1, y, z + 1],
            ],
            [[x, y, z], [x, y, z + 1], [x, y + 1, z + 1], [x, y + 1, z]],
            [
                [x, y + 1, z],
                [x, y + 1, z + 1],
                [x + 1, y + 1, z + 1],
                [x + 1, y + 1, z],
            ],
            [[x, y, z], [x + 1, y, z], [x + 1, y, z + 1], [x, y, z + 1]],
            [
                [x, y, z + 1],
                [x + 1, y, z + 1],
                [x + 1, y + 1, z + 1],
                [x, y + 1, z + 1],
            ],
            [[x, y, z], [x, y + 1, z], [x + 1, y + 1, z], [x + 1, y, z]],
        ];
        for (side, offset) in [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .into_iter()
        .enumerate()
        {
            if cells.contains(&[x + offset[0], y + offset[1], z + offset[2]]) {
                continue;
            }
            let p = corners[side].map(|v| v.map(f64::from));
            out.push(triangle([p[0], p[1], p[2]]));
            out.push(triangle([p[0], p[2], p[3]]));
        }
    }
    out
}
fn cube(origin: [f64; 3], size: f64) -> Vec<GpuTriangle> {
    voxel_mesh(&BTreeSet::from([[0, 0, 0]]))
        .into_iter()
        .map(|mut t| {
            for p in &mut t.positions {
                for i in 0..3 {
                    p[i] = (origin[i] + f64::from(p[i]) * size) as f32;
                }
            }
            t
        })
        .collect()
}
fn body(triangles: &[GpuTriangle]) -> TraceResult<Body> {
    Body::build(triangles, &instance(), &mut Work::new(&|| Ok(())))
}
fn face(points: [[f64; 3]; 3]) -> Face {
    let n = cross(sub(points[1], points[0]), sub(points[2], points[0]));
    let length = norm(n);
    Face {
        ids: [0, 1, 2],
        points,
        normal: n.map(|v| v / length),
        bounds: bounds(&points),
    }
}

#[test]
fn connected_concave_l_and_open_mouth_thick_cup_qualify() {
    let l = voxel_mesh(&BTreeSet::from([[0, 0, 0], [1, 0, 0], [0, 1, 0]]));
    let l = body(&l).unwrap();
    let mut cells = BTreeSet::new();
    for x in 0..3 {
        for y in 0..3 {
            for z in 0..3 {
                if x != 1 || y != 1 || z == 0 {
                    cells.insert([x, y, z]);
                }
            }
        }
    }
    let cup = body(&voxel_mesh(&cells)).unwrap();
    let mut work = Work::new(&|| Ok(()));
    assert!(contains_point(&l, [0.5, 0.5, 0.5], &mut work).unwrap());
    assert!(!contains_point(&l, [1.5, 1.5, 0.5], &mut work).unwrap());
    assert!(contains_point(&cup, [0.5, 1.5, 1.5], &mut work).unwrap());
    assert!(!contains_point(&cup, [1.5, 1.5, 2.5], &mut work).unwrap());
}
#[test]
fn nested_and_disjoint_inside_overlapping_bounds_accept_but_touch_and_cross_reject() {
    let outer = body(&cube([0.; 3], 3.)).unwrap();
    let inner = body(&cube([1.; 3], 1.)).unwrap();
    assert!(pair_relation(&outer, &inner, &mut Work::new(&|| Ok(()))).is_ok());
    let l = body(&voxel_mesh(&BTreeSet::from([
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
    ])))
    .unwrap();
    let empty_corner = body(&cube([1.2, 1.2, 0.2], 0.6)).unwrap();
    assert!(!disjoint(&l.bounds, &empty_corner.bounds, 0.));
    assert!(pair_relation(&l, &empty_corner, &mut Work::new(&|| Ok(()))).is_ok());
    let touch = body(&cube([3., 1., 1.], 1.)).unwrap();
    assert!(pair_relation(&outer, &touch, &mut Work::new(&|| Ok(()))).is_err());
    let cross = body(&cube([2.5, 1., 1.], 1.)).unwrap();
    assert!(pair_relation(&outer, &cross, &mut Work::new(&|| Ok(()))).is_err());
}
#[test]
fn manifold_winding_holes_disconnected_shells_and_negative_volume_reject() {
    let mut missing = cube([0.; 3], 1.);
    missing.pop();
    assert!(body(&missing).is_err());
    let mut flipped = cube([0.; 3], 1.);
    flipped[0].positions.swap(1, 2);
    assert!(body(&flipped).is_err());
    let mut inward = cube([0.; 3], 1.);
    for t in &mut inward {
        t.positions.swap(1, 2);
    }
    assert!(body(&inward).is_err());
    let mut disconnected = cube([0.; 3], 1.);
    disconnected.extend(cube([2.; 3], 1.));
    assert!(body(&disconnected).is_err());
    let mut duplicate = cube([0.; 3], 1.);
    duplicate.push(duplicate[0]);
    assert!(body(&duplicate).is_err());
}
#[test]
fn negative_transform_preserves_outward_shell_qualification() {
    let mut mirrored = instance();
    mirrored.world[0][0] = -1.;
    mirrored.inverse[0][0] = -1.;
    mirrored.normal[0][0] = -1.;
    mirrored.meta[2] = 1;
    assert!(Body::build(&cube([0.; 3], 1.), &mirrored, &mut Work::new(&|| Ok(()))).is_ok());
}
#[test]
fn triangle_contacts_allow_only_actual_shared_vertex_or_edge() {
    let a = face([[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]);
    let coplanar_neighbor = face([[1., 0., 0.], [1., 1., 0.], [0., 1., 0.]]);
    let shared_edge = [[1., 0., 0.], [0., 1., 0.]];
    assert!(!forbidden_contact(&a, &coplanar_neighbor, &shared_edge, 1e-8).unwrap());
    assert!(forbidden_contact(&a, &coplanar_neighbor, &[], 1e-8).unwrap());
    let crossing = face([[0.2, 0.2, -1.], [0.2, 0.2, 1.], [0.8, 0.2, 0.]]);
    assert!(forbidden_contact(&a, &crossing, &[], 1e-8).unwrap());
    let folded = face([[1., 0., 0.], [0., 1., 0.], [0.2, 0.2, 0.]]);
    assert!(forbidden_contact(&a, &folded, &shared_edge, 1e-8).unwrap());
    let vertex_neighbor = face([[0., 0., 0.], [-1., 0., 0.], [0., -1., 0.]]);
    assert!(!forbidden_contact(&a, &vertex_neighbor, &[[0.; 3]], 1e-8).unwrap());
    let crossing_from_vertex = face([[0., 0., 0.], [0.5, 0.25, -1.], [0.5, 0.25, 1.]]);
    assert!(forbidden_contact(&a, &crossing_from_vertex, &[[0.; 3]], 1e-8).unwrap());
}
#[test]
fn work_budget_and_cancellation_are_observed_inside_shell_validation() {
    let calls = std::cell::Cell::new(0usize);
    let cancelled = || {
        calls.set(calls.get() + 1);
        if calls.get() > 1 {
            Err("cancelled solid test".into())
        } else {
            Ok(())
        }
    };
    let mut cells = BTreeSet::new();
    for x in 0..4 {
        for y in 0..4 {
            cells.insert([x, y, 0]);
        }
    }
    let result = Body::build(&voxel_mesh(&cells), &instance(), &mut Work::new(&cancelled));
    assert!(result.is_err());
    assert!(calls.get() > 1);
    let mut work = Work::new(&|| Ok(()));
    work.count = MAX_PLANE_TESTS;
    assert!(work.step().unwrap_err().contains("work budget"));
}
#[test]
fn camera_still_requires_external_bbox_and_nonintersecting_near_plane() {
    let mut state = PreparedSolidState::empty();
    state.count = 1;
    state.bounds[0] = [0., 0., 0., 1., 1., 1.];
    let mut camera = TraceCamera::default();
    camera.position = [0.5, 0.5, 3.];
    camera.target = [0.5, 0.5, 0.5];
    camera.near = 0.01;
    assert!(state.validate_camera(camera, [0.; 3]).is_ok());
    camera.position = [0.5; 3];
    camera.target = [0., 0., -1.];
    assert!(state.validate_camera(camera, [0.; 3]).is_err());
    camera.position = [0.5, 0.5, 3.];
    camera.target = [0.5, 0.5, 0.5];
    camera.near = 2.5;
    assert!(state.validate_camera(camera, [0.; 3]).is_err());
}

#[test]
fn active_solid_white_vertex_rgba_rejects_color_alpha_and_nonfinite_without_mutation() {
    let mut input = cube([0.; 3], 1.);
    for triangle in &mut input {
        triangle.colors = [[1.; 4]; 3];
    }
    assert!(validate_white_vertices(&input, &mut Work::new(&|| Ok(()))).is_ok());
    for (channel, value) in [(0, 0.9), (3, 0.5), (1, f32::NAN)] {
        let mut changed = input.clone();
        changed[0].colors[0][channel] = value;
        let before = bytemuck::cast_slice::<GpuTriangle, u8>(&changed).to_vec();
        assert!(
            validate_white_vertices(&changed, &mut Work::new(&|| Ok(())))
                .unwrap_err()
                .contains("white vertex RGBA")
        );
        assert_eq!(bytemuck::cast_slice::<GpuTriangle, u8>(&changed), before);
    }
}

#[test]
fn absorption_offset_budget_uses_scene_floor_and_actual_packed_relative_positions() {
    let epsilon =
        maximum_ray_epsilon([-0.5; 3], [0.5; 3], &[-0.5, -0.5, -0.5, 0.5, 0.5, 0.5]).unwrap();
    assert!(epsilon >= 1e-6 && epsilon < 1.00001e-6);
    assert!(validate_absorption_offset([0., 500., 0.], epsilon).is_ok());
    assert!(validate_absorption_offset([0., 2000., 0.], epsilon).is_err());
    assert!(validate_absorption_offset([0.; 3], epsilon).is_ok());
    assert!(validate_absorption_offset([f32::NAN, 0., 0.], epsilon).is_err());
    let large = maximum_ray_epsilon(
        [-500.; 3],
        [500.; 3],
        &[-500., -500., -500., 500., 500., 500.],
    )
    .unwrap();
    assert!(validate_absorption_offset([0.5; 3], large).is_ok());
    assert!(validate_absorption_offset([2.; 3], large).is_err());
    let outside =
        maximum_ray_epsilon([-0.5; 3], [0.5; 3], &[-0.5, -0.5, -0.5, 1., 0.5, 0.5]).unwrap();
    assert!(
        outside >= 2e-6,
        "actual packed coordinates participate, not only the source bbox floor"
    );
}
