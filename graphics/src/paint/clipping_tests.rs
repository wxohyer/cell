use super::*;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}
fn glyph(bounds: Rect, clip: Rect) -> GlyphQuad {
    GlyphQuad {
        min: bounds.min,
        max: bounds.max,
        uv_min: Vec2::ZERO,
        uv_max: Vec2::splat(1.),
        color: Color32::white(),
        clip_min: clip.min,
        clip_max: clip.max,
        clip_radius: 0.0,
    }
}

#[test]
fn completely_clipped_primitives_do_not_generate_geometry_or_glyph_mesh() {
    let clip = rect(0., 0., 100., 100.);
    let outside = rect(200., 200., 20., 20.);
    let mut all_empty = true;
    for case in 0..9 {
        let mut builder = UiMeshBuilder::new();
        let name = match case {
            0 => {
                builder.add_rect_with_clip(outside, Some(Color32::white()), None, Some(clip));
                "rect-fill"
            }
            1 => {
                builder.add_quad_with_attributes(
                    outside,
                    Color32::white(),
                    Vec2::ZERO,
                    Vec2::splat(1.),
                    1.,
                    [0.; 4],
                    Some(clip),
                );
                "sampled-quad"
            }
            2 => {
                builder.add_analytic_rounded_rect_with_clip(
                    outside,
                    4.,
                    1.,
                    Some(Color32::white()),
                    Some(Stroke::new(2., Color32::white())),
                    Some(clip),
                );
                "analytic-fill-and-stroke"
            }
            3 => {
                builder.add_analytic_rounded_rect_shadow_with_clip(
                    RoundedRect::new(outside, 4.),
                    Vec2::new(4., 2.),
                    2.,
                    3.,
                    Color32::white(),
                    Some(clip),
                );
                "shadow"
            }
            4..=6 => {
                let kind = [StrokeKind::Middle, StrokeKind::Inside, StrokeKind::Outside][case - 4];
                builder.add_rect_with_clip(
                    outside,
                    None,
                    Some(Stroke::new(2., Color32::white()).with_kind(kind)),
                    Some(clip),
                );
                ["stroke-middle", "stroke-inside", "stroke-outside"][case - 4]
            }
            7 => {
                builder.add_glyph(glyph(outside, clip));
                "glyph"
            }
            _ => {
                builder.add_text_quad(glyph(outside, clip));
                "text-quad"
            }
        };
        let mesh = builder.finish();
        let cpu_payload = mesh.vertices.len() * std::mem::size_of::<Vertex>()
            + mesh.indices.len() * 4
            + mesh.glyphs.len() * std::mem::size_of::<GlyphQuad>();
        // The existing render ABI expands every glyph into 4 x 68-byte GpuVertex + 6 u32 indices.
        let gpu_stream = (mesh.vertices.len() + mesh.glyphs.len() * 4) * 68
            + (mesh.indices.len() + mesh.glyphs.len() * 6) * 4;
        eprintln!(
            "clip-count case={name} vertices={} indices={} glyphs={} cpu_payload_bytes={cpu_payload} compiled_gpu_stream_bytes={gpu_stream}",
            mesh.vertices.len(),
            mesh.indices.len(),
            mesh.glyphs.len()
        );
        all_empty &= mesh.is_empty() && mesh.draw_ranges.is_empty() && mesh.primitives.is_empty();
    }
    assert!(
        all_empty,
        "completely clipped primitive ink must not enter the CPU/GPU mesh stream"
    );
}

fn assert_partial_geometry_is_preserved(mut paint: impl FnMut(&mut UiMeshBuilder, Option<Rect>)) {
    let clip = rect(0., 0., 100., 100.);
    let mut reference = UiMeshBuilder::new();
    paint(&mut reference, None);
    let mut expected = reference.finish();
    assert!(!expected.is_empty());
    for vertex in &mut expected.vertices {
        *vertex = vertex.with_clip(Some(clip));
    }
    for glyph in &mut expected.glyphs {
        glyph.clip_min = clip.min;
        glyph.clip_max = clip.max;
    }
    let mut clipped = UiMeshBuilder::new();
    paint(&mut clipped, Some(clip));
    let actual = clipped.finish();
    assert_eq!(actual.vertices, expected.vertices);
    assert_eq!(actual.indices, expected.indices);
    assert_eq!(actual.glyphs, expected.glyphs);
    assert_eq!(actual.primitives, expected.primitives);
    assert_eq!(actual.draw_ranges, expected.draw_ranges);
}

#[test]
fn clipping_preserves_partial_quads_aa_and_shadow_ink_beyond_the_logical_rect() {
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_rect_with_clip(rect(90., 20., 20., 20.), Some(Color32::white()), None, clip);
    });
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_quad_with_attributes(
            rect(100., 20., 20., 20.),
            Color32::white(),
            Vec2::ZERO,
            Vec2::splat(1.),
            1.,
            [0.; 4],
            clip,
        );
    });
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_analytic_rounded_rect_with_clip(
            rect(100.2, 20., 10., 20.),
            4.,
            1.,
            Some(Color32::white()),
            None,
            clip,
        );
    });
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_analytic_rounded_rect_with_clip(
            rect(102., 20., 10., 20.),
            4.,
            1.,
            None,
            Some(Stroke::new(6., Color32::white())),
            clip,
        );
    });
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_analytic_rounded_rect_shadow_with_clip(
            RoundedRect::new(rect(130., 20., 20., 20.), 4.),
            Vec2::new(-20., 0.),
            2.,
            12.,
            Color32::white(),
            clip,
        );
    });
}

#[test]
fn clipping_preserves_all_stroke_kinds_fringe_and_large_inset_rings() {
    for kind in [StrokeKind::Middle, StrokeKind::Inside, StrokeKind::Outside] {
        for width in [2., 40.] {
            assert_partial_geometry_is_preserved(|builder, clip| {
                builder.add_rect_with_clip(
                    rect(99., 20., 10., 20.),
                    None,
                    Some(Stroke::new(width, Color32::white()).with_kind(kind)),
                    clip,
                );
            });
        }
    }
    // Only the middle stroke's AA fringe reaches the clip; the logical rect is fully outside.
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_rect_with_clip(
            rect(101.5, 20., 10., 20.),
            None,
            Some(Stroke::new(2., Color32::white())),
            clip,
        );
    });
    // Oversized Inside strokes have actual inner/fringe vertices across the opposite edge.
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_rect_with_clip(
            rect(110., 20., 10., 20.),
            None,
            Some(Stroke::new(40., Color32::white()).with_kind(StrokeKind::Inside)),
            clip,
        );
    });
}

#[test]
fn glyph_clipping_keeps_partial_ink_and_unbounded_source_captures() {
    let mut builder = UiMeshBuilder::new();
    builder.add_glyph(glyph(rect(99.5, 20., 10., 20.), rect(0., 0., 100., 100.)));
    builder.add_text_quad(glyph(
        rect(200., 20., 10., 20.),
        Rect::from_min_max(Vec2::splat(f32::NEG_INFINITY), Vec2::splat(f32::INFINITY)),
    ));
    let mesh = builder.finish();
    assert_eq!(mesh.glyphs.len(), 2);
    assert_eq!(mesh.glyphs[0].min, Vec2::new(99.5, 20.));
    assert_eq!(mesh.glyphs[1].min, Vec2::new(200., 20.));
}

#[test]
fn completely_clipped_nine_slice_does_not_generate_the_shared_grid() {
    let mut empty = true;
    for fill_center in [false, true] {
        let mut builder = UiMeshBuilder::new();
        builder.add_nine_slice_grid(
            [200., 204., 216., 220.],
            [200., 204., 216., 220.],
            [0., 0.1, 0.9, 1.],
            [0., 0.1, 0.9, 1.],
            Color32::white(),
            5.,
            [0.; 4],
            fill_center,
            Some(rect(0., 0., 100., 100.)),
        );
        let mesh = builder.finish();
        eprintln!(
            "nine-slice-count fill_center={fill_center} vertices={} indices={}",
            mesh.vertices.len(),
            mesh.indices.len()
        );
        empty &= mesh.is_empty();
    }
    assert!(
        empty,
        "a fully clipped nine-slice grid must not enter the mesh"
    );
}

#[test]
fn nine_slice_clipping_keeps_nonmonotonic_visible_geometry_and_unbounded_captures() {
    for clip in [None, Some(rect(0., 0., 100., 100.))] {
        let mut builder = UiMeshBuilder::new();
        // Both endpoint columns lie outside; an interior column still enters the clip.
        builder.add_nine_slice_grid(
            [200., 50., 220., 230.],
            [20., 24., 36., 40.],
            [0., 0.1, 0.9, 1.],
            [0., 0.1, 0.9, 1.],
            Color32::white(),
            5.,
            [0.; 4],
            true,
            clip,
        );
        let mesh = builder.finish();
        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 54);
        assert_eq!(mesh.vertices[1].pos, Vec2::new(50., 20.));
    }
}

#[test]
fn completely_clipped_polygon_open_stroke_and_path_do_not_generate_mesh() {
    let points = [
        Vec2::new(200., 200.),
        Vec2::new(220., 210.),
        Vec2::new(230., 200.),
    ];
    let clip = Some(rect(0., 0., 100., 100.));
    let mut empty = true;
    for case in 0..10 {
        let mut builder = UiMeshBuilder::new();
        match case {
            0 => {
                builder.add_polygon_with_clip(&points, Some(Color32::white()), None, clip);
            }
            1 => {
                builder.add_polygon_aa_with_clip(&points, 2., Some(Color32::white()), None, clip);
            }
            2..=4 => {
                builder.add_polyline_with_clip(
                    &points,
                    Stroke::new(4., Color32::white())
                        .with_line_cap([LineCap::Flat, LineCap::Round, LineCap::Square][case - 2]),
                    false,
                    clip,
                );
            }
            5..=7 => {
                builder.add_polyline_aa_with_clip(
                    &points,
                    Stroke::new(4., Color32::white())
                        .with_line_cap([LineCap::Flat, LineCap::Round, LineCap::Square][case - 5]),
                    1.,
                    clip,
                );
            }
            8 => {
                let path = math::path::PathBuilder::new()
                    .move_to(points[0])
                    .line_to(points[1])
                    .line_to(points[2])
                    .close()
                    .build();
                builder
                    .add_path_with_clip(
                        &path,
                        Some(Color32::white()),
                        Some(Stroke::new(4., Color32::white())),
                        clip,
                    )
                    .unwrap();
            }
            _ => {
                let path = math::path::PathBuilder::new()
                    .move_to(points[0])
                    .cubic_to(points[1], points[2], Vec2::new(240., 220.))
                    .build();
                builder
                    .add_path_with_clip(
                        &path,
                        None,
                        Some(Stroke::new(4., Color32::white()).with_line_cap(LineCap::Round)),
                        clip,
                    )
                    .unwrap();
            }
        }
        let mesh = builder.finish();
        eprintln!(
            "generic-clip-count case={case} vertices={} indices={}",
            mesh.vertices.len(),
            mesh.indices.len()
        );
        empty &= mesh.is_empty();
    }
    assert!(
        empty,
        "fully clipped generic primitive outlines must not enter the mesh"
    );
}

#[test]
fn clipping_keeps_actual_acute_miter_and_round_or_square_cap_ink() {
    let points = [
        Vec2::new(110., 20.),
        Vec2::new(120., 20.),
        Vec2::new(110.1, 20.1),
    ];
    assert_partial_geometry_is_preserved(|builder, clip| {
        builder.add_polyline_aa_with_clip(&points, Stroke::new(10., Color32::white()), 1., clip);
    });
    for cap in [LineCap::Round, LineCap::Square] {
        let mut builder = UiMeshBuilder::new();
        builder.add_polyline_with_clip(
            &[Vec2::new(101.5, 20.), Vec2::new(121.5, 20.)],
            Stroke::new(4., Color32::white()).with_line_cap(cap),
            false,
            Some(rect(0., 0., 100., 100.)),
        );
        let mesh = builder.finish();
        assert!(!mesh.is_empty());
        assert!(
            mesh.vertices.iter().any(|v| v.pos.x < 100.),
            "only the actual {cap:?} cap reaches the clip"
        );
        assert!(
            mesh.indices
                .iter()
                .all(|&index| (index as usize) < mesh.vertices.len())
        );
    }
}

#[test]
fn apply_rounded_clip_since_clamps_radius_and_preserves_tighter_child_clips() {
    let mut builder = UiMeshBuilder::new();
    let outer = rect(10., 20., 40., 20.);
    let inner = rect(14., 22., 12., 10.);
    let pre_start = builder.checkpoint();
    assert_eq!(pre_start.vertices, 0);

    // Pre-existing vertex outside the checkpoint must stay rectangular.
    builder.add_rect_with_clip(
        rect(12., 22., 4., 4.),
        Some(Color32::white()),
        None,
        Some(outer),
    );
    let vertex_start = builder.vertex_count();
    assert_eq!(vertex_start, 4);
    let glyph_start = builder.glyph_count();

    // Matching clip, unbounded clip, and tighter child clip.
    builder.add_rect_with_clip(outer, Some(Color32::white()), None, Some(outer));
    builder.add_rect_with_clip(outer, Some(Color32::white()), None, None);
    builder.add_rect_with_clip(inner, Some(Color32::white()), None, Some(inner));
    builder.add_glyph(glyph(rect(12., 24., 6., 8.), outer));
    builder.add_glyph(glyph(rect(15., 23., 6., 8.), inner));
    builder.add_text_quad(glyph(
        rect(18., 24., 6., 8.),
        Rect::from_min_max(Vec2::splat(f32::NEG_INFINITY), Vec2::splat(f32::INFINITY)),
    ));

    // Requested radius 30 exceeds half of height (10), so it clamps to 10.
    builder.apply_rounded_clip_since(vertex_start, glyph_start, outer, 30.);
    // Verify anisotropic scaling propagates clip_radius by min(scale.x, scale.y).
    builder
        .scale_xy_translate_since(
            vertex_start,
            glyph_start,
            Vec2::new(5., 7.),
            Vec2::new(2., 3.),
            None,
        )
        .unwrap();

    let mesh = builder.finish();
    // Pre-existing vertex untouched.
    assert_eq!(mesh.vertices[0].clip_radius, 0.);
    // Matching outer rect vertices (4..8) and unbounded vertices (8..12) got radius 10 * 2 = 20.
    for v in &mesh.vertices[4..12] {
        assert_eq!(v.clip_radius, 20.);
        assert_eq!(v.clip_min, Vec2::new(25., 67.));
        assert_eq!(v.clip_max, Vec2::new(105., 127.));
    }
    // Tighter inner rect vertices (12..16) were NOT widened or rounded.
    for v in &mesh.vertices[12..16] {
        assert_eq!(v.clip_radius, 0.);
        assert_eq!(v.clip_min, Vec2::new(33., 73.));
        assert_eq!(v.clip_max, Vec2::new(57., 103.));
    }
    // Glyphs: outer and unbounded got scaled radius 20; inner stayed 0.
    assert_eq!(mesh.glyphs[0].clip_radius, 20.);
    assert_eq!(mesh.glyphs[1].clip_radius, 0.);
    assert_eq!(mesh.glyphs[2].clip_radius, 20.);
}
