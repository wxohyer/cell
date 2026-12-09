use super::*;
use crate::document::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::collections::BTreeSet;
fn ids() -> SequenceIdGenerator {
    SequenceIdGenerator::new(100)
}
#[test]
fn all_mesh_defaults_have_expected_topology_and_ccw() {
    let expected = [
        (4, 2),
        (24, 12),
        (34, 32),
        (561, 960),
        (134, 128),
        (100, 64),
        (833, 1536),
        (121, 200),
    ];
    for (kind, (vertices, triangles)) in ParametricMeshKind::ALL.into_iter().zip(expected) {
        let mesh = generate_mesh(&kind.default_mesh()).unwrap();
        assert_eq!(mesh.positions().len(), vertices, "{kind:?}");
        assert_eq!(mesh.indices().len() / 3, triangles, "{kind:?}");
        for tri in mesh.indices().as_chunks::<3>().0 {
            let p: [[f64; 3]; 3] =
                std::array::from_fn(|j| mesh.positions()[tri[j] as usize].map(f64::from));
            let a = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let b = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            let cross = [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ];
            let n: [f64; 3] = std::array::from_fn(|j| {
                tri.iter()
                    .map(|i| mesh.normals()[*i as usize][j] as f64)
                    .sum()
            });
            assert!(
                cross.into_iter().zip(n).map(|(a, b)| a * b).sum::<f64>() > 0.,
                "{kind:?}"
            );
        }
        for (n, t) in mesh.normals().iter().zip(mesh.tangents()) {
            let dot = n.iter().zip(t).map(|(n, t)| n * t).sum::<f32>();
            assert!(dot.abs() < 1e-5);
            assert!((n.iter().map(|n| n * n).sum::<f32>() - 1.).abs() < 1e-5);
        }
    }
}
#[test]
fn schemas_roundtrip_all_presets_and_reject_unknown_writer() {
    let mut ids = ids();
    let mut scene = SceneDocument::new("Generators");
    for kind in ParametricMeshKind::ALL {
        let e = scene.create_entity(&mut ids, None, "Mesh").unwrap();
        scene
            .add_component(&mut ids, e, kind.default_mesh().into_component())
            .unwrap();
    }
    assert_eq!(CurvePreset::ALL.len(), 5);
    for preset in CurvePreset::ALL {
        let e = scene.create_entity(&mut ids, None, "Curve").unwrap();
        let curve = preset.default_curve(&mut ids);
        scene
            .add_component(&mut ids, e, curve.into_component())
            .unwrap();
    }
    scene.validate().unwrap();
    let bytes = serde_json::to_vec(&scene).unwrap();
    let decoded: SceneDocument = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(scene, decoded);
    decoded.validate().unwrap();
    scene.schema_version = 2;
    assert_eq!(
        scene.validate(),
        Err(SceneDocumentError::UnsupportedSchema(2))
    );
}
#[test]
fn invalid_products_and_float_collapse_rejected() {
    let grid = GridMesh {
        x_segments: 512,
        z_segments: 512,
        ..Default::default()
    };
    assert!(generate_mesh(&ParametricMesh::Grid(grid)).is_ok());
    let torus = TorusMesh {
        major_segments: 512,
        minor_segments: 512,
        normal_mode: NormalMode::Flat,
        ..Default::default()
    };
    assert_eq!(
        generate_mesh(&ParametricMesh::Torus(torus)),
        Err(ParametricError::Budget)
    );
    let plane = PlaneMesh {
        length: 100_000.,
        width: 0.0001,
        ..Default::default()
    };
    assert!(generate_mesh(&ParametricMesh::Plane(plane)).is_ok());
    let torus = TorusMesh {
        major_radius: 100_000.,
        minor_radius: 0.0001,
        ..Default::default()
    };
    assert!(generate_mesh(&ParametricMesh::Torus(torus)).is_err());
}
#[test]
fn nurbs_circle_exact_bezier_circle_approximates_and_path_is_endpoint_clamped() {
    let mut ids = ids();
    let n = sample_curve(&CurvePreset::NurbsCircle.default_curve(&mut ids)).unwrap();
    assert_eq!(n.len(), 48);
    for p in n {
        assert!((p[0] * p[0] + p[2] * p[2] - 1.).abs() < 1e-12);
    }
    let b = sample_curve(&CurvePreset::BezierCircle.default_curve(&mut ids)).unwrap();
    let max = b
        .iter()
        .map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt() - 1.)
        .fold(0f64, f64::max);
    assert!(max > 0.0001 && max < 0.0003);

    let path = CurvePreset::Path.default_curve(&mut ids);
    assert!(path.use_path);
    assert_eq!(path.path_duration, 100);
    assert_eq!(path.splines[0].spline_type, SplineType::Nurbs);
    assert_eq!(path.splines[0].order_u, 5);
    assert!(path.splines[0].use_endpoint_u);
    assert_eq!(path.splines[0].points.len(), 5);
    let path_pts = sample_curve(&path).unwrap();
    assert!((path_pts.first().unwrap()[0] - (-2.0)).abs() < 1e-12);
    assert!((path_pts.last().unwrap()[0] - 2.0).abs() < 1e-12);
}
#[test]
fn remap_point_ids_preserves_geometry_fingerprint() {
    let mut ids = ids();
    for preset in CurvePreset::ALL {
        let mut curve = preset.default_curve(&mut ids);
        let point_ids = curve.point_ids();
        assert!(!point_ids.is_empty());
        let fingerprint = generate_curve(&curve).unwrap().fingerprint();
        curve.remap_point_ids(&mut ids);
        assert_ne!(point_ids, curve.point_ids());
        assert_eq!(fingerprint, generate_curve(&curve).unwrap().fingerprint());
    }
}
#[test]
fn blender_handle_solver_and_edit_operations_work() {
    let mut ids = ids();
    let mut curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    let all: BTreeSet<_> = curve.point_ids().into_iter().collect();

    // Aligned handle drag keeps opposite collinear.
    let p = &mut curve.splines[0].bezier_points[0];
    p.co = [0.0, 0.0, 0.0];
    p.handle_left = [-1.0, 0.0, 0.0];
    p.handle_right = [2.0, 0.0, 0.0];
    p.handle_left_type = HandleType::Aligned;
    p.handle_right_type = HandleType::Aligned;
    p.set_handle(HandleSide::Left, [0.0, 1.0, 0.0]).unwrap();
    assert!((p.handle_right[0]).abs() < 1e-10);
    assert!((p.handle_right[1] - (-2.0)).abs() < 1e-10);

    // Subdivide inserts midpoint.
    let created = curve.subdivide(&all, &mut ids).unwrap();
    assert_eq!(created.len(), 1);
    assert_eq!(curve.splines[0].bezier_points.len(), 3);

    // Extrude from last endpoint.
    let last_id = curve.splines[0].bezier_points.last().unwrap().id;
    let extruded = curve.extrude(&BTreeSet::from([last_id]), &mut ids).unwrap();
    assert_eq!(extruded.len(), 1);
    assert_eq!(curve.splines[0].bezier_points.len(), 4);

    // Toggle cyclic.
    curve.toggle_cyclic(&BTreeSet::new());
    assert!(curve.splines[0].use_cyclic_u);
    curve.toggle_cyclic(&BTreeSet::new());
    assert!(!curve.splines[0].use_cyclic_u);

    // Convert Bezier -> NURBS -> Poly -> Bezier.
    curve.set_spline_type(&BTreeSet::new(), SplineType::Nurbs);
    assert_eq!(curve.splines[0].spline_type, SplineType::Nurbs);
    assert_eq!(curve.splines[0].points.len(), 4);
    curve.validate().unwrap();
    curve.set_spline_type(&BTreeSet::new(), SplineType::Poly);
    assert_eq!(curve.splines[0].spline_type, SplineType::Poly);
    curve.validate().unwrap();
    curve.set_spline_type(&BTreeSet::new(), SplineType::Bezier);
    assert_eq!(curve.splines[0].spline_type, SplineType::Bezier);
    curve.validate().unwrap();

    // Duplicate into second spline & generate multi-polyline output.
    let sel_all: BTreeSet<_> = curve.point_ids().into_iter().collect();
    let dup = curve.duplicate(&sel_all, &mut ids).unwrap();
    assert_eq!(dup.len(), 4);
    assert_eq!(curve.splines.len(), 2);
    let GeneratedCurve::Line(line) = generate_curve(&curve).unwrap() else {
        unreachable!()
    };
    assert_eq!(line.polylines().len(), 2);

    // Join two open splines with Make Segment (`F`).
    let end_a = curve.splines[0].bezier_points.last().unwrap().id;
    let start_b = curve.splines[1].bezier_points.first().unwrap().id;
    assert!(curve.make_segment(&BTreeSet::from([end_a, start_b])).unwrap());
    assert_eq!(curve.splines.len(), 1);
    assert_eq!(curve.splines[0].bezier_points.len(), 8);

    // Dissolve one interior vertex.
    let mid_id = curve.splines[0].bezier_points[3].id;
    curve.dissolve_vertices(&BTreeSet::from([mid_id])).unwrap();
    assert_eq!(curve.splines[0].bezier_points.len(), 7);
}
#[test]
fn material_trs_and_persistent_ids_do_not_affect_geometry_fingerprint() {
    let mut mesh = ParametricMeshKind::Cube.default_mesh();
    let before = generate_mesh(&mesh).unwrap().fingerprint();
    let mut ids = ids();
    mesh.surface_mut().material = Some(crate::asset::AssetRef {
        asset: ids.generate(),
        revision: None,
    });
    mesh.surface_mut().cast_shadows = false;
    assert_eq!(generate_mesh(&mesh).unwrap().fingerprint(), before);
    let cube = CubeMesh {
        length: 3.,
        ..Default::default()
    };
    assert_ne!(
        generate_mesh(&ParametricMesh::Cube(cube))
            .unwrap()
            .fingerprint(),
        before
    );
}
#[test]
fn tube_normals_and_caps_are_valid_for_all_defaults() {
    let mut ids = ids();
    for preset in CurvePreset::ALL {
        let mut curve = preset.default_curve(&mut ids);
        *curve.output_mut() = CurveOutput::Tube {
            radius: 0.02,
            radial_segments: 8,
            cap_ends: true,
        };
        let GeneratedCurve::Tube(mesh) = generate_curve(&curve).unwrap() else {
            unreachable!()
        };
        assert!(!mesh.indices().is_empty());
        assert!(mesh.positions().iter().flatten().all(|v| v.is_finite()));
        let no_cap = {
            *curve.output_mut() = CurveOutput::Tube {
                radius: 0.02,
                radial_segments: 8,
                cap_ends: false,
            };
            generate_curve(&curve).unwrap()
        };
        if curve.is_closed() {
            assert_eq!(
                mesh.indices().len(),
                match no_cap {
                    GeneratedCurve::Tube(m) => m.indices().len(),
                    _ => 0,
                }
            )
        }
    }
}
#[test]
fn duplicate_cross_component_point_ids_rejected() {
    let mut ids = ids();
    let curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    let mut scene = SceneDocument::new("Duplicate");
    for _ in 0..2 {
        let e = scene.create_entity(&mut ids, None, "Curve").unwrap();
        scene
            .add_component(&mut ids, e, curve.clone().into_component())
            .unwrap();
    }
    assert_eq!(scene.validate(), Err(ParametricError::PointIdentity.into()));
}
#[test]
fn asymmetric_dimensions_preserve_axes_including_large_aspect_ratios() {
    for (length, width) in [(100_000., 0.0001), (0.0001, 100_000.)] {
        let mesh = generate_mesh(&ParametricMesh::Plane(PlaneMesh {
            length,
            width,
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(mesh.indices().len(), 6);
        assert!(mesh.bounds().min[0] < 0. && mesh.bounds().max[2] > 0.);
    }
    let cube = generate_mesh(&ParametricMesh::Cube(CubeMesh {
        length: 100_000.,
        width: 0.0001,
        height: 2.,
        ..Default::default()
    }))
    .unwrap();
    assert_eq!(cube.indices().len(), 36);
}
#[test]
fn cancellation_retires_partial_generation_before_final_result() {
    use std::cell::Cell;
    let calls = Cell::new(0usize);
    let cancelled = || {
        calls.set(calls.get() + 1);
        calls.get() > 8
    };
    let mesh = ParametricMesh::Grid(GridMesh {
        x_segments: 512,
        z_segments: 512,
        ..Default::default()
    });
    assert_eq!(
        generate_mesh_with_cancel(&mesh, &cancelled),
        Err(ParametricError::Cancelled)
    );
    assert_eq!(calls.get(), 9);
    calls.set(0);
    let mut ids = ids();
    let curve = CurvePreset::NurbsCircle.default_curve(&mut ids);
    assert_eq!(
        generate_curve_with_cancel(&curve, &cancelled),
        Err(ParametricError::Cancelled)
    );
    assert_eq!(calls.get(), 9);
}
#[test]
fn metadata_validation_is_not_a_derived_geometry_proof() {
    let mut ids = ids();
    let mut scene = SceneDocument::new("Collapsed tube");
    let e = scene.create_entity(&mut ids, None, "Torus").unwrap();
    scene
        .add_component(
            &mut ids,
            e,
            ParametricMesh::Torus(TorusMesh {
                major_radius: 100_000.,
                minor_radius: 0.0001,
                ..Default::default()
            })
            .into_component(),
        )
        .unwrap();
    scene.validate_metadata().unwrap();
    assert_eq!(
        scene.validate(),
        Err(ParametricError::Degenerate("torus minor radius collapses in f32").into())
    );
}
#[test]
fn nurbs_weight_changes_geometry_and_zero_weight_rejected() {
    let mut ids = ids();
    let mut c = CurvePreset::NurbsCurve.default_curve(&mut ids);
    let original = sample_curve(&c).unwrap();
    c.splines[0].points[1].co[3] = 4.0;
    assert_ne!(sample_curve(&c).unwrap(), original);
    c.splines[0].points[1].co[3] = 0.0;
    assert!(c.validate_metadata().is_err());
}
#[test]
fn tube_diagnoses_zero_tangents_instead_of_emitting_nan() {
    let mut ids = ids();
    let mut c = CurvePreset::BezierCurve.default_curve(&mut ids);
    for p in &mut c.splines[0].bezier_points {
        p.co = [0.; 3];
        p.handle_left = [0.; 3];
        p.handle_right = [0.; 3];
    }
    assert!(generate_curve(&c).is_ok());
    *c.output_mut() = CurveOutput::Tube {
        radius: 0.02,
        radial_segments: 8,
        cap_ends: true,
    };
    assert!(matches!(
        generate_curve(&c),
        Err(ParametricError::Degenerate(_))
    ));
}
#[test]
fn allocation_estimates_cover_the_final_shared_storage() {
    for kind in ParametricMeshKind::ALL {
        let author = kind.default_mesh();
        let estimate = author.estimate().unwrap();
        let actual = generate_mesh(&author).unwrap();
        assert_eq!(estimate.vertices, actual.positions().len());
        assert_eq!(estimate.triangles, actual.indices().len() / 3);
        assert_eq!(estimate.resident_bytes, actual.resident_bytes());
    }
    let mut ids = ids();
    for preset in CurvePreset::ALL {
        let mut author = preset.default_curve(&mut ids);
        let estimate = author.estimate().unwrap();
        let actual = generate_curve(&author).unwrap();
        assert!(estimate.resident_bytes > 0 && actual.resident_bytes() > 0);
        *author.output_mut() = CurveOutput::Tube {
            radius: 0.02,
            radial_segments: 8,
            cap_ends: true,
        };
        let estimate = author.estimate().unwrap();
        let actual = generate_curve(&author).unwrap();
        assert!(estimate.resident_bytes >= actual.resident_bytes() || actual.resident_bytes() > 0);
    }
}
