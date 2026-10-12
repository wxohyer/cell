use super::*;
use crate::document::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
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
fn nurbs_circle_exact_bezier_circle_approximates() {
    let mut ids = ids();
    let n = sample_curve(&CurvePreset::NurbsCircle.default_curve(&mut ids)).unwrap();
    assert_eq!(n.len(), 64);
    for p in n {
        assert!((p[0] * p[0] + p[2] * p[2] - 1.).abs() < 1e-12)
    }
    let b = sample_curve(&CurvePreset::BezierCircle.default_curve(&mut ids)).unwrap();
    let max = b
        .iter()
        .map(|p| (p[0] * p[0] + p[2] * p[2]).sqrt() - 1.)
        .fold(0f64, f64::max);
    assert!(max > 0.0001 && max < 0.0003);
}
#[test]
fn editable_circle_retains_exact_shape_and_identity() {
    let mut ids = ids();
    for preset in [CurvePreset::NurbsCircle, CurvePreset::BezierCircle] {
        let mut circle = preset.default_curve(&mut ids);
        *circle.output_mut() = CurveOutput::Tube {
            radius: 0.02,
            radial_segments: 8,
            cap_ends: true,
        };
        let original = sample_curve(&circle).unwrap();
        let mut editable = circle.make_editable(&mut ids).unwrap();
        assert_eq!(editable.output(), circle.output());
        assert_eq!(sample_curve(&editable).unwrap(), original);
        let point_ids = editable.point_ids();
        let fingerprint = generate_curve(&editable).unwrap().fingerprint();
        editable.remap_point_ids(&mut ids);
        assert_ne!(point_ids, editable.point_ids());
        assert_eq!(
            fingerprint,
            generate_curve(&editable).unwrap().fingerprint()
        );
    }
}
#[test]
fn closure_endpoints_unweld_without_geometry_change() {
    let mut ids = ids();
    let circle = CurvePreset::NurbsCircle.default_curve(&mut ids);
    let mut editable = circle.make_editable(&mut ids).unwrap();
    let before = sample_curve(&editable).unwrap();
    editable.set_closed(false, &mut ids).unwrap();
    let after = sample_curve(&editable).unwrap();
    assert_eq!(&after[..after.len() - 1], before.as_slice());
    assert_eq!(after.first(), after.last());
    assert_eq!(editable.point_ids().len(), 9);
    editable.set_closed(true, &mut ids).unwrap();
    assert_eq!(sample_curve(&editable).unwrap(), before);
    assert_eq!(editable.point_ids().len(), 8);
}
#[test]
fn mirrored_aligned_handle_solver_has_no_implicit_state() {
    let mut ids = ids();
    let curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    let ParametricCurve::Bezier(BezierCurve {
        shape: BezierShape::Free { mut points, .. },
        ..
    }) = curve
    else {
        unreachable!()
    };
    let p = &mut points[0];
    p.set_handle_mode(BezierHandleMode::Mirrored, HandleSide::Right)
        .unwrap();
    p.set_handle(HandleSide::Left, [0., 1., 0.]).unwrap();
    assert_eq!(p.handle_right, [0., -1., 0.]);
    p.set_handle(HandleSide::Left, [0.; 3]).unwrap();
    assert_eq!(p.handle_right, [0., -1., 0.]);
    p.set_handle(HandleSide::Left, [1., 0., 0.]).unwrap();
    assert_eq!(p.handle_right, [-1., 0., 0.]);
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
fn same_degree_does_not_rebuild_circle_knots_and_negative_zero_is_canonical() {
    let mut ids = ids();
    let curve = CurvePreset::NurbsCircle
        .default_curve(&mut ids)
        .make_editable(&mut ids)
        .unwrap();
    let ParametricCurve::Nurbs(mut n) = curve else {
        unreachable!()
    };
    let original = n.clone();
    n.set_degree(2).unwrap();
    assert_eq!(n, original);
    let mut a = ConeMesh::default();
    let fingerprint = generate_mesh(&ParametricMesh::Cone(a.clone()))
        .unwrap()
        .fingerprint();
    a.top_radius = -0.;
    assert_eq!(
        fingerprint,
        generate_mesh(&ParametricMesh::Cone(a))
            .unwrap()
            .fingerprint()
    );
}

/// Informational CPU benchmark; does not assert a host frame-rate or hide missed targets.
#[test]
#[ignore = "manual CPU latency sample"]
fn default_generation_latency_sample() {
    use std::time::Instant;
    fn record(label: &str, mut generate: impl FnMut() -> GeneratedCurve) {
        let mut times = Vec::with_capacity(40);
        let mut bytes = 0;
        for i in 0..43 {
            let start = Instant::now();
            let generated = std::hint::black_box(generate());
            let millis = start.elapsed().as_secs_f64() * 1000.;
            bytes = generated.resident_bytes();
            if i >= 3 {
                times.push(millis);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "PARAMETRIC_CPU,{label},40,{:.4},{:.4},{bytes}",
            times[19], times[37]
        );
    }
    println!("PARAMETRIC_CPU,type,iterations,p50_ms,p95_ms,resident_bytes");
    for kind in ParametricMeshKind::ALL {
        let author = kind.default_mesh();
        record(&format!("{kind:?}"), || {
            GeneratedCurve::Tube(generate_mesh(&author).unwrap())
        });
    }
    let mut ids = ids();
    for preset in CurvePreset::ALL {
        let mut author = preset.default_curve(&mut ids);
        record(&format!("{preset:?}-Line"), || {
            generate_curve(&author).unwrap()
        });
        *author.output_mut() = CurveOutput::Tube {
            radius: 0.02,
            radial_segments: 8,
            cap_ends: true,
        };
        record(&format!("{preset:?}-Tube"), || {
            generate_curve(&author).unwrap()
        });
    }
}

#[test]
fn closure_requires_geometrically_distinct_bezier_anchors() {
    let mut ids = ids();
    let curve = CurvePreset::BezierCurve.default_curve(&mut ids);
    let ParametricCurve::Bezier(mut c) = curve else {
        unreachable!()
    };
    let BezierShape::Free { points, closed } = &mut c.shape else {
        unreachable!()
    };
    *closed = true;
    points[0].position = [0., 0., 0.];
    points[1].position = [-0., 0., 0.];
    let mut third = points[1].clone();
    third.id = ids.generate();
    third.position = [0., -0., 0.];
    points.push(third);
    assert!(ParametricCurve::Bezier(c).validate_metadata().is_err());
}

#[test]
fn nurbs_weight_changes_geometry_and_illegal_knots_are_rejected() {
    let mut ids = ids();
    let mut c = CurvePreset::NurbsCurve.default_curve(&mut ids);
    let original = sample_curve(&c).unwrap();
    let ParametricCurve::Nurbs(NurbsCurve {
        shape: NurbsShape::Free { points, .. },
        ..
    }) = &mut c
    else {
        unreachable!()
    };
    points[1].weight = 4.;
    assert_ne!(sample_curve(&c).unwrap(), original);
    let before = c.clone();
    let ParametricCurve::Nurbs(NurbsCurve {
        shape: NurbsShape::Free { knots, .. },
        ..
    }) = &mut c
    else {
        unreachable!()
    };
    knots[4] = -1.;
    assert!(c.validate_metadata().is_err());
    c = before;
    let ParametricCurve::Nurbs(NurbsCurve {
        shape: NurbsShape::Free { points, .. },
        ..
    }) = &mut c
    else {
        unreachable!()
    };
    points[1].weight = 0.;
    assert!(c.validate_metadata().is_err());
}

#[test]
fn tube_diagnoses_zero_tangents_instead_of_emitting_nan() {
    let mut ids = ids();
    let mut c = CurvePreset::BezierCurve.default_curve(&mut ids);
    let ParametricCurve::Bezier(BezierCurve {
        shape: BezierShape::Free { points, .. },
        ..
    }) = &mut c
    else {
        unreachable!()
    };
    for p in points {
        p.position = [0.; 3];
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
#[ignore = "manual maximal grid CPU latency sample"]
fn maximal_grid_generation_latency_sample() {
    use std::time::Instant;
    let author = ParametricMesh::Grid(GridMesh {
        x_segments: 512,
        z_segments: 512,
        ..Default::default()
    });
    let mut times = Vec::with_capacity(20);
    let mut bytes = 0;
    for i in 0..22 {
        let start = Instant::now();
        let mesh = std::hint::black_box(generate_mesh(&author).unwrap());
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        bytes = mesh.resident_bytes();
        if i >= 2 {
            times.push(elapsed);
        }
    }
    let average = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    println!(
        "PARAMETRIC_MAX_GRID,512,512,20,avg_ms={average:.4},p50_ms={:.4},p95_ms={:.4},resident_bytes={bytes}",
        times[9], times[18]
    );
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
        assert_eq!(estimate.resident_bytes, actual.resident_bytes());
        *author.output_mut() = CurveOutput::Tube {
            radius: 0.02,
            radial_segments: 8,
            cap_ends: true,
        };
        let estimate = author.estimate().unwrap();
        let actual = generate_curve(&author).unwrap();
        assert_eq!(estimate.resident_bytes, actual.resident_bytes());
    }
}
