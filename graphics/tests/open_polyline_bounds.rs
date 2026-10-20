use cell_graphics::{UiMeshBuilder, paint::open_polyline_aa_bounds};
use math::{Color32, Vec2, stroke::Stroke};

#[test]
fn open_polyline_bounds_contain_actual_aa_mesh_at_sharp_joins_and_scales() {
    let paths = [
        vec![Vec2::new(0.0, 0.0), Vec2::new(30.0, 0.0)],
        vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(5.0, 20.0),
            Vec2::new(8.0, -20.0),
            Vec2::new(40.0, -20.0),
        ],
        vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(10.001, 0.0),
        ],
        vec![
            Vec2::new(-10.0, 0.0),
            Vec2::new(0.0, 0.0),
            Vec2::new(-9.999, 0.001),
        ],
    ];
    for points in paths {
        for width in [0.35, 1.0, 4.0] {
            for feather in [0.5, 0.8, 1.0] {
                let bounds = open_polyline_aa_bounds(&points, width, feather).unwrap();
                let mut builder = UiMeshBuilder::new();
                builder.add_polyline_aa(&points, Stroke::new(width, Color32::white()), feather);
                let mesh = builder.finish();
                assert!(!mesh.vertices.is_empty());
                for vertex in mesh.vertices {
                    let p = vertex.pos;
                    assert!(p.x.is_finite() && p.y.is_finite());
                    assert!(
                        p.x >= bounds.min.x - 0.0001
                            && p.y >= bounds.min.y - 0.0001
                            && p.x <= bounds.max.x + 0.0001
                            && p.y <= bounds.max.y + 0.0001,
                        "vertex={p:?} bounds={bounds:?} width={width} feather={feather}"
                    );
                }
            }
        }
    }
}

#[test]
fn open_polyline_bounds_reject_degenerate_or_nonfinite_inputs() {
    let line = [Vec2::ZERO, Vec2::new(10.0, 0.0)];
    for width in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(open_polyline_aa_bounds(&line, width, 1.0).is_none());
    }
    for feather in [-1.0, f32::NAN, f32::INFINITY] {
        assert!(open_polyline_aa_bounds(&line, 1.0, feather).is_none());
    }
    assert!(open_polyline_aa_bounds(&[], 1.0, 1.0).is_none());
    assert!(open_polyline_aa_bounds(&[Vec2::ZERO, Vec2::ZERO], 1.0, 1.0).is_none());
    assert!(open_polyline_aa_bounds(&[Vec2::ZERO, Vec2::new(f32::NAN, 1.0)], 1.0, 1.0).is_none());
    assert!(open_polyline_aa_bounds(&line, 1.0, 0.0).is_some());
}
