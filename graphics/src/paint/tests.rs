//! UI 绘制网格构建器的单元测试。

#[test]
fn attributed_convex_paints_preserve_attributes_clip_and_reject_nonfinite_geometry() {
    let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(8.0));
    let vertices = [
        Vec2::ZERO,
        Vec2::new(8.0, 0.0),
        Vec2::splat(8.0),
        Vec2::new(0.0, 8.0),
    ]
    .map(|pos| {
        Vertex::new(pos, Color32::white())
            .with_mode(13.0)
            .with_data([0.2, 0.3, 0.4, 0.5])
    });
    let mut builder = UiMeshBuilder::new();
    builder.add_convex_polygon_with_attributes(&vertices, Some(clip));
    let before = builder.mesh.clone();
    assert_eq!((before.vertices.len(), before.indices.len()), (4, 6));
    assert!(before.vertices.iter().all(|v| v.clip_min == clip.min
        && v.clip_max == clip.max
        && v.data == [0.2, 0.3, 0.4, 0.5]));
    builder.add_convex_polygon_with_attributes(&vertices[..2], Some(clip));
    builder.add_convex_polygon_with_attributes(&vec![vertices[0]; 129], Some(clip));
    for index in 0..4 {
        let mut invalid = vertices;
        match index {
            0 => invalid[0].pos.x = f32::INFINITY,
            1 => invalid[0].uv.y = f32::NAN,
            2 => invalid[0].mode = f32::INFINITY,
            _ => invalid[0].data[3] = f32::NAN,
        }
        builder.add_convex_polygon_with_attributes(&invalid, Some(clip));
    }
    let invisible = vertices.map(|mut v| {
        v.pos += Vec2::splat(20.0);
        v
    });
    builder.add_convex_polygon_with_attributes(&invisible, Some(clip));
    assert_eq!(builder.mesh.vertices, before.vertices);
    assert_eq!(builder.mesh.indices, before.indices);
}

#[test]
fn clipped_prepared_images_do_not_retain_sources_or_consume_mesh_slots() {
    use crate::paint_image::PaintImage;
    use std::sync::Arc;
    let pixels: Arc<[u8]> = vec![255; 16].into();
    let image = || PaintImage::Raster {
        pixels: pixels.clone(),
        width: 2,
        height: 2,
    };
    let mut builder = UiMeshBuilder::new();
    let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
    // Enough hidden draws to exhaust the per-mesh image limit before the fix.
    for i in 0..5000 {
        builder.add_prepared_image(
            image(),
            Rect::from_min_max(
                Vec2::new(200. + i as f32, 10.),
                Vec2::new(220. + i as f32, 30.),
            ),
            Color32::white(),
            Some(clip),
            0.,
        );
    }
    assert_eq!(
        Arc::strong_count(&pixels),
        1,
        "clipped images must not retain CPU pixel payloads"
    );
    // Only the rotated bounds enter the viewport: testing the source rect is incorrect.
    builder.add_prepared_image(
        image(),
        Rect::from_min_max(Vec2::new(101., 40.), Vec2::new(105., 60.)),
        Color32::white(),
        Some(clip),
        std::f32::consts::FRAC_PI_2,
    );
    builder.add_prepared_image(
        image(),
        Rect::from_min_max(Vec2::new(90., 20.), Vec2::new(120., 40.)),
        Color32::white(),
        Some(clip),
        0.,
    );
    let mesh = builder.finish();
    assert_eq!(mesh.paint_images.len(), 2);
    assert_eq!(mesh.vertices.len(), 8);
    assert_eq!(mesh.indices.len(), 12);
}
use super::*;
use std::fs;

#[test]
fn rejected_svg_rolls_back_only_its_own_mesh() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(8.0)),
        Some(Color32::white()),
        None,
    );
    let before = builder.mesh.clone();
    let icon = SvgIcon::parse(r#"<svg viewBox="0 0 1 1"><path d="M0 0 L1 0 L1 1 Z" fill="ffffff"/><path fill="ffffff" d="M0 0 Q1000000 1 1 1"/></svg>"#).unwrap();
    assert!(
        builder
            .add_svg_icon(
                &icon,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0)),
                SvgIconOptions::default()
            )
            .is_err()
    );
    assert_eq!(builder.mesh.vertices.len(), before.vertices.len());
    assert_eq!(builder.mesh.indices, before.indices);
    assert_eq!(builder.mesh.draw_ranges, before.draw_ranges);
    let invalid = math::PathBuilder::new()
        .move_to(Vec2::new(f32::NAN, 0.0))
        .build();
    assert!(
        builder
            .add_path(&invalid, Some(Color32::white()), None)
            .is_err()
    );
    assert_eq!(builder.mesh.vertices.len(), before.vertices.len());
    assert!(
        SvgIcon::parse(r#"<svg viewBox="0 0 1 1"><path d="M0 0 Q1e300 1 1 1"/></svg>"#).is_err()
    );
}

#[test]
fn rectangle_fill_creates_two_triangles() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(2.0, 1.0)),
        Some(Color32::white()),
        None,
    );
    let mesh = builder.finish();
    let path = StdPath::new("assets/tests/rect_fill.obj");
    mesh.write_obj(path).expect("write rect obj");
    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.indices.len(), 6);
}

#[test]
fn subtree_zoom_preserves_image_sampling_and_glyphs_and_old_geometry() {
    let mut builder = UiMeshBuilder::new();
    let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(30.0, 40.0));
    builder.add_rect(rect, Some(Color32::white()), None);
    let prefix = builder.mesh.vertices.clone();
    let start = builder.vertex_count();
    // Prepared images encode a resource index in data[0], never a length.
    for mode in [1.0, 2.0, 3.0, 4.0, 5.0, 9.0, 10.0, 11.0] {
        builder.add_quad_with_attributes(
            rect,
            Color32::white(),
            Vec2::new(0.2, 0.3),
            Vec2::new(0.7, 0.8),
            mode,
            [3.0, 0.4, 0.5, 0.6],
            None,
        );
    }
    let original = builder.mesh.vertices[start..].to_vec();
    let glyph = GlyphQuad {
        min: rect.min,
        max: rect.max,
        uv_min: Vec2::new(20.0, 30.0),
        uv_max: Vec2::new(40.0, 60.0),
        color: Color32::white(),
        clip_min: Vec2::splat(f32::NEG_INFINITY),
        clip_max: Vec2::splat(f32::INFINITY),
        clip_radius: 0.0,
    };
    builder.add_text_quad(glyph);
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.0));
    let delta = Vec2::new(5.0, -2.0);
    builder
        .scale_translate_since(start, 0, delta, 2.0, Some(viewport))
        .unwrap();
    assert_eq!(&builder.mesh.vertices[..start], prefix);
    for (before, after) in original.iter().zip(&builder.mesh.vertices[start..]) {
        assert_eq!(after.pos, before.pos * 2.0 + delta);
        assert_eq!(after.uv, before.uv);
        assert_eq!(after.data, before.data);
        assert_eq!(after.clip_min, viewport.min);
        assert_eq!(after.clip_max, viewport.max);
    }
    let transformed = builder.mesh.glyphs[0];
    assert_eq!(transformed.min, glyph.min * 2.0 + delta);
    assert_eq!(transformed.max, glyph.max * 2.0 + delta);
    assert_eq!(transformed.uv_min, glyph.uv_min);
    assert_eq!(transformed.uv_max, glyph.uv_max);
    assert_eq!(transformed.clip_min, viewport.min);
    assert_eq!(transformed.clip_max, viewport.max);
}

#[test]
fn subtree_zoom_scales_analytic_and_texture_sdf_distances() {
    let mut builder = UiMeshBuilder::new();
    let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(60.0, 80.0));
    builder.add_analytic_rounded_rect_with_clip(
        rect,
        6.0,
        1.0,
        Some(Color32::white()),
        Some(Stroke::new(2.0, Color32::black())),
        None,
    );
    builder.add_analytic_rounded_rect_shadow_with_clip(
        RoundedRect::new(rect, 6.0_f32),
        Vec2::new(2.0, 3.0),
        1.0,
        4.0,
        Color32::black(),
        None,
    );
    for mode in [6.0, 7.0, 8.0] {
        builder.add_quad_with_attributes(
            rect,
            Color32::white(),
            Vec2::ZERO,
            Vec2::splat(1.0),
            mode,
            [12.0, 3.0, 0.0, 0.0],
            None,
        );
    }
    let before = builder.mesh.vertices.clone();
    builder
        .scale_translate_since(0, 0, Vec2::new(4.0, 6.0), 0.5, None)
        .unwrap();
    for (old, new) in before.iter().zip(&builder.mesh.vertices) {
        assert_eq!(new.pos, old.pos * 0.5 + Vec2::new(4.0, 6.0));
        if old.mode < -0.5 {
            assert_eq!(new.uv, old.uv * 0.5);
            for index in 0..4 {
                assert_eq!(new.data[index], old.data[index] * 0.5);
            }
        } else {
            assert_eq!(new.uv, old.uv);
            assert_eq!(new.data, [6.0, 1.5, 0.0, 0.0]);
        }
    }
}

#[test]
fn invalid_subtree_zoom_is_atomic_and_identity_zoom_still_clips() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0)),
        Some(Color32::white()),
        None,
    );
    let before = builder.mesh.clone();
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MAX] {
        assert!(
            builder
                .scale_translate_since(0, 0, Vec2::ZERO, scale, None)
                .is_err()
        );
        assert_eq!(builder.mesh.vertices, before.vertices);
        assert_eq!(builder.mesh.indices, before.indices);
        assert_eq!(builder.mesh.draw_ranges, before.draw_ranges);
    }
    let clip = Rect::from_min_max(Vec2::splat(2.0), Vec2::splat(10.0));
    builder
        .scale_translate_since(0, 0, Vec2::ZERO, 1.0, Some(clip))
        .unwrap();
    assert!(
        builder
            .mesh
            .vertices
            .iter()
            .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
    );
}

#[test]
fn subtree_translation_moves_geometry_but_keeps_viewport_clip_fixed() {
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 80.0));
    let delta = Vec2::new(-6.0, -12.0);
    let source_clip = Rect::from_min_max(viewport.min - delta, viewport.max - delta);
    let mut builder = UiMeshBuilder::new();
    let vertex_start = builder.vertex_count();
    let glyph_start = builder.glyph_count();
    builder.add_rect_with_clip(
        Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(50.0, 40.0)),
        Some(Color32::white()),
        None,
        Some(source_clip),
    );

    builder.translate_since(vertex_start, glyph_start, delta, Some(viewport));
    let mesh = builder.finish();
    assert_eq!(mesh.vertices[0].pos, Vec2::new(4.0, 8.0));
    assert!(
        mesh.vertices
            .iter()
            .all(|vertex| vertex.clip_min == viewport.min && vertex.clip_max == viewport.max)
    );
}

#[test]
fn draw_ranges_preserve_geometry_and_glyph_interleaving_through_split_and_append() {
    let glyph = GlyphQuad {
        min: Vec2::ZERO,
        max: Vec2::splat(8.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::splat(1.0),
        color: Color32::white(),
        clip_min: Vec2::splat(f32::NEG_INFINITY),
        clip_max: Vec2::splat(f32::INFINITY),
        clip_radius: 0.0,
    };
    let mut builder = UiMeshBuilder::new();
    builder.add_text_quad(glyph);
    let capture_vertex = builder.vertex_count();
    let capture_index = builder.index_count();
    let capture_glyph = builder.glyph_count();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0)),
        Some(Color32::black()),
        None,
    );
    builder.add_text_quad(glyph);

    let overlay = builder.split_since(capture_vertex, capture_index, capture_glyph);
    let base = builder.finish();
    assert_eq!(base.draw_ranges[0].kind, UiDrawKind::Glyph);
    assert_eq!(
        overlay
            .draw_ranges
            .iter()
            .map(|range| range.kind)
            .collect::<Vec<_>>(),
        vec![UiDrawKind::Geometry, UiDrawKind::Glyph]
    );

    let mut compositor = UiMeshBuilder::new();
    compositor.append_mesh(&base);
    compositor.append_mesh(&overlay);
    let composed = compositor.finish();
    assert_eq!(
        composed
            .draw_ranges
            .iter()
            .map(|range| range.kind)
            .collect::<Vec<_>>(),
        vec![UiDrawKind::Glyph, UiDrawKind::Geometry, UiDrawKind::Glyph]
    );
}

#[test]
fn checkpoint_truncates_a_transient_overlay_without_losing_base_ranges() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(12.0)),
        Some(Color32::white()),
        None,
    );
    let mut mesh = builder.finish();
    let checkpoint = mesh.checkpoint();
    let base_indices = mesh.indices.clone();
    let base_ranges = mesh.draw_ranges.clone();

    let mut overlay = UiMeshBuilder::new();
    overlay.add_rect(
        Rect::from_min_max(Vec2::splat(2.0), Vec2::splat(8.0)),
        Some(Color32::black()),
        None,
    );
    mesh.append(&overlay.finish());
    assert!(mesh.indices.len() > base_indices.len());

    mesh.truncate(checkpoint);
    assert_eq!(mesh.indices, base_indices);
    assert_eq!(mesh.draw_ranges, base_ranges);
}

#[test]
fn circle_generates_vertices() {
    let mut builder = UiMeshBuilder::new();
    builder.add_circle(
        Circle::new(Vec2::ZERO, 1.0),
        16,
        Some(Color32::white()),
        None,
    );
    let mesh = builder.finish();
    assert!(mesh.vertices.len() >= 16);
    assert!(mesh.indices.len() >= 3 * 14);
}

#[test]
fn polygon_stroke_generates_quads() {
    let mut builder = UiMeshBuilder::new();
    let points = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.5, 1.0),
    ];
    builder.add_polygon(&points, None, Some(Stroke::new(0.1, Color32::white())));
    let mesh = builder.finish();
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.indices.is_empty());
}

#[test]
fn polyline_aa_builds_one_continuous_solid_and_feather_strip() {
    let points = [
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(20.0, 5.0),
    ];
    let mut builder = UiMeshBuilder::new();
    builder.add_polyline_aa(&points, Stroke::new(4.0, Color32::white()), 1.0);

    let mesh = builder.finish();
    assert_eq!(mesh.vertices.len(), points.len() * 4);
    assert_eq!(mesh.indices.len(), (points.len() - 1) * 3 * 6);
    assert_eq!(
        mesh.vertices
            .iter()
            .filter(|vertex| vertex.color.a() == 0)
            .count(),
        points.len() * 2
    );
    assert_eq!(
        mesh.vertices
            .iter()
            .filter(|vertex| vertex.color.a() == 255)
            .count(),
        points.len() * 2
    );
    assert_eq!(mesh.primitive_ranges().len(), 1);
    assert_eq!(mesh.primitive_ranges()[0].kind, UiPrimitiveKind::Stroke);
}

#[test]
fn polyline_aa_centers_the_feather_on_the_requested_width() {
    let points = [Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)];
    let mut builder = UiMeshBuilder::new();
    builder.add_polyline_aa(&points, Stroke::new(4.0, Color32::white()), 1.0);

    let mesh = builder.finish();
    let first_row = &mesh.vertices[..4];
    assert!((first_row[0].pos.y - 2.5).abs() < 1.0e-4);
    assert!((first_row[1].pos.y - 1.5).abs() < 1.0e-4);
    assert!((first_row[2].pos.y + 1.5).abs() < 1.0e-4);
    assert!((first_row[3].pos.y + 2.5).abs() < 1.0e-4);
}

#[test]
fn stroke_kind_inside_and_outside_affect_bounds() {
    let square = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(0.0, 1.0),
    ];

    let inside_stroke = Stroke::new(0.2, Color32::white()).with_kind(StrokeKind::Inside);
    let mut inside_builder = UiMeshBuilder::new();
    inside_builder.add_polygon(&square, None, Some(inside_stroke));
    let inside_mesh = inside_builder.finish();
    let mut min_inside = Vec2::new(f32::INFINITY, f32::INFINITY);
    let mut max_inside = Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
    for vertex in &inside_mesh.vertices {
        min_inside.x = min_inside.x.min(vertex.pos.x);
        min_inside.y = min_inside.y.min(vertex.pos.y);
        max_inside.x = max_inside.x.max(vertex.pos.x);
        max_inside.y = max_inside.y.max(vertex.pos.y);
    }
    assert!(min_inside.x >= -1.0e-3);
    assert!(min_inside.y >= -1.0e-3);
    assert!(max_inside.x <= 1.0 + 1.0e-3);
    assert!(max_inside.y <= 1.0 + 1.0e-3);

    let outside_stroke = Stroke::new(0.2, Color32::white()).with_kind(StrokeKind::Outside);
    let mut outside_builder = UiMeshBuilder::new();
    outside_builder.add_polygon(&square, None, Some(outside_stroke));
    let outside_mesh = outside_builder.finish();
    let mut max_extent = f32::NEG_INFINITY;
    for vertex in &outside_mesh.vertices {
        max_extent = max_extent.max(vertex.pos.x.max(vertex.pos.y));
    }
    assert!(max_extent > 1.1);
}

#[test]
fn polygon_shadow_adds_gradient_ring() {
    let triangle = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 1.0),
    ];
    let color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);

    let mut builder = UiMeshBuilder::new();
    builder.add_polygon_shadow(&triangle, Vec2::new(1.0, 2.0), 0.2, 0.3, color);
    let mesh = builder.finish();
    assert!(mesh.vertices.len() >= triangle.len() * 2);
    assert!(mesh.vertices.iter().any(|v| v.color.a() == color.a()));
    assert!(mesh.vertices.iter().any(|v| v.color.a() == 0));
    let (sum_x, sum_y) = mesh
        .vertices
        .iter()
        .fold((0.0, 0.0), |(sx, sy), v| (sx + v.pos.x, sy + v.pos.y));
    let count = mesh.vertices.len() as f32;
    assert!(sum_x / count > 1.0);
    assert!(sum_y / count > 2.0);
}

#[test]
fn tessellate_convex_polygon_shadow_reports_status() {
    let triangle = vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(0.0, 1.0),
    ];
    let mut builder = UiMeshBuilder::new();
    assert!(builder.tessellate_convex_polygon_shadow(
        &triangle,
        Vec2::new(0.0, 0.0),
        0.2,
        0.3,
        Color32::from_rgba_unmultiplied(1, 2, 3, 100),
    ));

    let mut degenerate = UiMeshBuilder::new();
    assert!(!degenerate.tessellate_convex_polygon_shadow(
        &triangle[..2],
        Vec2::ZERO,
        0.1,
        0.2,
        Color32::from_rgba_unmultiplied(4, 5, 6, 50),
    ));
}

#[test]
fn path_with_bezier_generates_geometry() {
    let path = math::path::PathBuilder::new()
        .move_to(Vec2::new(0.0, 0.0))
        .quadratic_to(Vec2::new(0.5, 1.0), Vec2::new(1.0, 0.0))
        .close()
        .build();
    let mut builder = UiMeshBuilder::new();
    builder
        .add_path(&path, Some(Color32::white()), None)
        .unwrap();
    let mesh = builder.finish();
    assert!(mesh.vertices.len() >= 3);
}

#[test]
fn obj_export_contains_vertices_and_faces() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
        Some(Color32::white()),
        None,
    );
    let mesh = builder.finish();
    let path = StdPath::new("assets/tests/obj_export_rect.obj");
    mesh.write_obj(path).expect("write obj export");
    let obj = fs::read_to_string(path).expect("read obj export");
    assert!(obj.lines().any(|line| line.starts_with("v 0")));
    assert!(obj.lines().any(|line| line.starts_with("f ")));
}

#[test]
fn rounded_rect_fill_and_stroke() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 200.0));
    let rounded = RoundedRect::new(rect, 20.0);

    let mut fill_builder = UiMeshBuilder::new();
    fill_builder.add_rounded_rect(rounded, 6, Some(Color32::white()), None);
    let fill_mesh = fill_builder.finish();
    fill_mesh
        .write_obj(StdPath::new("assets/tests/rounded_rect_fill.obj"))
        .expect("rounded rect fill obj");
    assert!(fill_mesh.indices.len() >= 6);

    let mut stroke_builder = UiMeshBuilder::new();
    let stroke = Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round);
    stroke_builder.add_rounded_rect(rounded, 6, None, Some(stroke));
    let stroke_mesh = stroke_builder.finish();
    stroke_mesh
        .write_obj(StdPath::new("assets/tests/rounded_rect_stroke.obj"))
        .expect("rounded rect stroke obj");
    assert!(!stroke_mesh.indices.is_empty());
}

#[test]
fn rounded_rect_aa_adds_centered_coverage_fringe() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(44.0, 24.0));
    let rounded = RoundedRect::new(rect, 12.0);
    let mut builder = UiMeshBuilder::new();
    builder.add_rounded_rect_aa_with_clip(rounded, 8, 1.0, Some(Color32::white()), None, None);

    let mesh = builder.finish();
    assert!(mesh.vertices.iter().any(|vertex| vertex.color.a() == 0));
    assert!(mesh.vertices.iter().any(|vertex| vertex.pos.x < 0.0));
    assert!(mesh.vertices.iter().any(|vertex| vertex.pos.x > 44.0));
    assert_eq!(
        mesh.primitive_ranges()
            .iter()
            .filter(|range| range.kind == UiPrimitiveKind::Fill)
            .count(),
        2,
        "the solid interior and coverage fringe should be separate fill ranges"
    );
}

#[test]
fn rounded_rect_fill_with_shadow_to_obj() {
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(160.0, 120.0));
    let rounded = RoundedRect::new(rect, 18.0);
    let points = rounded.to_path(8);

    let mut builder = UiMeshBuilder::new();
    builder.add_rounded_rect(rounded, 8, Some(Color32::from_rgb(210, 220, 235)), None);

    let offset = Vec2::new(6.0, -6.0);
    let spread = 12.0;
    let blur = 18.0;
    let shadow_color = Color32::from_rgba_unmultiplied(0, 0, 0, 140);
    assert!(builder.tessellate_convex_polygon_shadow(&points, offset, spread, blur, shadow_color,));

    builder.add_rounded_rect_shadow(rounded, 8, offset, spread, blur, shadow_color);
    let mesh = builder.finish();
    let path = StdPath::new("assets/tests/rounded_rect_fill_shadow.obj");
    mesh.write_obj(path)
        .expect("rounded rect fill shadow obj export");

    assert!(mesh.vertices.len() > points.len());
    assert!(mesh.indices.len() >= 6);
    let transparent_vertices = mesh
        .vertices
        .iter()
        .filter(|vertex| vertex.color.a() == 0)
        .count();
    assert!(
        transparent_vertices > 0,
        "shadow skirt should fade to transparent"
    );
}

#[test]
fn polygon_fill_and_stroke_to_obj() {
    let points = vec![
        Vec2::new(-60.0, -20.0),
        Vec2::new(0.0, -80.0),
        Vec2::new(60.0, -20.0),
        Vec2::new(80.0, 40.0),
        Vec2::new(0.0, 90.0),
        Vec2::new(-80.0, 40.0),
    ];

    let mut fill_builder = UiMeshBuilder::new();
    fill_builder.add_polygon(&points, Some(Color32::white()), None);
    let fill_mesh = fill_builder.finish();
    fill_mesh
        .write_obj(StdPath::new("assets/tests/polygon_fill.obj"))
        .expect("polygon fill obj");
    assert!(fill_mesh.indices.len() >= 6);

    let mut stroke_builder = UiMeshBuilder::new();
    stroke_builder.add_polygon(
        &points,
        None,
        Some(Stroke::new(6.0, Color32::white()).with_line_cap(LineCap::Round)),
    );
    let stroke_mesh = stroke_builder.finish();
    stroke_mesh
        .write_obj(StdPath::new("assets/tests/polygon_stroke.obj"))
        .expect("polygon stroke obj");
    assert!(!stroke_mesh.indices.is_empty());
}

#[test]
fn bezier_path_fill_and_stroke_to_obj() {
    let path = math::path::PathBuilder::new()
        .move_to(Vec2::new(-120.0, 0.0))
        .cubic_to(
            Vec2::new(-60.0, 140.0),
            Vec2::new(60.0, -140.0),
            Vec2::new(120.0, 0.0),
        )
        .quadratic_to(Vec2::new(0.0, 60.0), Vec2::new(-120.0, 0.0))
        .close()
        .build();

    let mut fill_builder = UiMeshBuilder::new();
    fill_builder
        .add_path(&path, Some(Color32::white()), None)
        .unwrap();
    let fill_mesh = fill_builder.finish();
    fill_mesh
        .write_obj(StdPath::new("assets/tests/bezier_path_fill.obj"))
        .expect("bezier fill obj");
    assert!(fill_mesh.indices.len() >= 6);

    let mut stroke_builder = UiMeshBuilder::new();
    stroke_builder
        .add_path(
            &path,
            None,
            Some(Stroke::new(4.0, Color32::white()).with_line_cap(LineCap::Round)),
        )
        .unwrap();
    let stroke_mesh = stroke_builder.finish();
    stroke_mesh
        .write_obj(StdPath::new("assets/tests/bezier_path_stroke.obj"))
        .expect("bezier stroke obj");
    assert!(!stroke_mesh.indices.is_empty());
}

#[test]
fn circle_fill_and_stroke_to_obj() {
    let circle = Circle::new(Vec2::ZERO, 75.0);

    let mut fill_builder = UiMeshBuilder::new();
    fill_builder.add_circle(circle, 48, Some(Color32::white()), None);
    let fill_mesh = fill_builder.finish();
    fill_mesh
        .write_obj(StdPath::new("assets/tests/circle_fill.obj"))
        .expect("circle fill obj");
    assert!(fill_mesh.indices.len() >= 96);

    let mut stroke_builder = UiMeshBuilder::new();
    stroke_builder.add_circle(
        circle,
        48,
        None,
        Some(Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round)),
    );
    let stroke_mesh = stroke_builder.finish();
    stroke_mesh
        .write_obj(StdPath::new("assets/tests/circle_stroke.obj"))
        .expect("circle stroke obj");
    assert!(!stroke_mesh.indices.is_empty());
}

#[test]
fn ellipse_fill_and_stroke_to_obj() {
    let ellipse = Ellipse::new(Vec2::new(20.0, -10.0), Vec2::new(120.0, 60.0));

    let mut fill_builder = UiMeshBuilder::new();
    fill_builder.add_ellipse(ellipse, 64, Some(Color32::white()), None);
    let fill_mesh = fill_builder.finish();
    fill_mesh
        .write_obj(StdPath::new("assets/tests/ellipse_fill.obj"))
        .expect("ellipse fill obj");
    assert!(fill_mesh.indices.len() >= 120);

    let mut stroke_builder = UiMeshBuilder::new();
    stroke_builder.add_ellipse(
        ellipse,
        64,
        None,
        Some(Stroke::new(5.0, Color32::white()).with_line_cap(LineCap::Round)),
    );
    let stroke_mesh = stroke_builder.finish();
    stroke_mesh
        .write_obj(StdPath::new("assets/tests/ellipse_stroke.obj"))
        .expect("ellipse stroke obj");
    assert!(!stroke_mesh.indices.is_empty());
}

#[test]
/// Create polylines with different line caps and export to OBJ files.
/// Verify that the meshes are generated and contain indices.
fn polyline_line_caps_to_obj() {
    let points = [Vec2::new(-50.0, 0.0), Vec2::new(50.0, 0.0)];
    let stroke_width = 6.0;

    let mut flat_builder = UiMeshBuilder::new();
    flat_builder.add_polyline(
        &points,
        Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Flat),
        false,
    );
    let flat_mesh = flat_builder.finish();
    flat_mesh
        .write_obj(StdPath::new("assets/tests/polyline_flat.obj"))
        .expect("flat line obj");
    assert!(!flat_mesh.indices.is_empty());

    let mut square_builder = UiMeshBuilder::new();
    square_builder.add_polyline(
        &points,
        Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Square),
        false,
    );
    let square_mesh = square_builder.finish();
    square_mesh
        .write_obj(StdPath::new("assets/tests/polyline_square.obj"))
        .expect("square line obj");
    assert!(!square_mesh.indices.is_empty());

    let mut round_builder = UiMeshBuilder::new();
    round_builder.add_polyline(
        &points,
        Stroke::new(stroke_width, Color32::white()).with_line_cap(LineCap::Round),
        false,
    );
    let round_mesh = round_builder.finish();
    round_mesh
        .write_obj(StdPath::new("assets/tests/polyline_round.obj"))
        .expect("round line obj");
    assert!(!round_mesh.indices.is_empty());
}

#[test]
fn composite_path_stroke_to_obj() {
    fn arc_points(
        center: Vec2,
        radius: f32,
        start_angle: f32,
        end_angle: f32,
        segments: usize,
    ) -> Vec<Vec2> {
        let mut pts = Vec::new();
        for i in 0..=segments {
            let t = i as f32 / segments as f32;
            let angle = start_angle + (end_angle - start_angle) * t;
            pts.push(Vec2::new(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            ));
        }
        pts
    }

    let mut builder = math::path::PathBuilder::new();
    builder = builder.move_to(Vec2::new(-150.0, -80.0));
    builder = builder.line_to(Vec2::new(-30.0, -40.0));

    let arc = arc_points(
        Vec2::new(0.0, -10.0),
        50.0,
        -std::f32::consts::PI,
        -std::f32::consts::FRAC_PI_2,
        10,
    );
    for point in arc.into_iter().skip(1) {
        builder = builder.line_to(point);
    }

    builder = builder.quadratic_to(Vec2::new(40.0, 70.0), Vec2::new(90.0, 20.0));
    builder = builder.cubic_to(
        Vec2::new(130.0, -30.0),
        Vec2::new(180.0, 120.0),
        Vec2::new(210.0, -10.0),
    );

    let path = builder.build();
    let mut mesh_builder = UiMeshBuilder::new();
    mesh_builder
        .add_path(
            &path,
            None,
            Some(Stroke::new(6.0, Color32::white()).with_line_cap(LineCap::Round)),
        )
        .unwrap();
    let mesh = mesh_builder.finish();
    mesh.write_obj(StdPath::new("assets/tests/composite_path_stroke.obj"))
        .expect("composite path stroke obj");
    assert!(!mesh.indices.is_empty());
}

#[test]
fn svg_icon_paths_generate_geometry() {
    let svg = r##"<svg viewBox="0 0 24 24" stroke="#112233" stroke-width="2" fill="none">
        <path d="M4 12H20M12 4V20" />
    </svg>"##;
    let mut builder = UiMeshBuilder::new();
    builder
        .add_svg_icon_from_str(
            svg,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(24.0)),
            SvgIconOptions::default(),
        )
        .expect("svg icon");
    let mesh = builder.finish();
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.indices.is_empty());
}

#[test]
fn live_region_splits_draw_ranges_and_propagates_through_append() {
    let mut sub = UiMeshBuilder::new();
    sub.add_rect(
        Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(20.0, 20.0)),
        Some(Color32::from_rgb(10, 20, 30)),
        None,
    );
    let sub_mesh = sub.finish();

    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
        Some(Color32::white()),
        None,
    );
    builder.begin_live_region();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(2.0, 2.0), Vec2::new(8.0, 8.0)),
        Some(Color32::from_rgb(200, 10, 10)),
        None,
    );
    builder.append_mesh(&sub_mesh);
    builder.end_live_region();
    builder.add_rect(
        Rect::from_min_max(Vec2::new(30.0, 30.0), Vec2::new(40.0, 40.0)),
        Some(Color32::from_rgb(10, 200, 10)),
        None,
    );
    let mesh = builder.finish();
    assert_eq!(mesh.draw_ranges.len(), 3);
    assert!(!mesh.draw_ranges[0].live);
    assert_eq!(mesh.draw_ranges[0].count, 6);
    assert!(mesh.draw_ranges[1].live);
    assert_eq!(mesh.draw_ranges[1].count, 12);
    assert!(!mesh.draw_ranges[2].live);
    assert_eq!(mesh.draw_ranges[2].count, 6);
}

#[test]
fn subtree_anisotropic_stretch_scales_axes_independently_and_preserves_analytic_dims() {
    let mut builder = UiMeshBuilder::new();
    let rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(50.0, 60.0));
    // Analytic rounded rect (mode < -0.5)
    builder.add_quad_with_attributes(
        rect,
        Color32::white(),
        Vec2::new(-20.0, -20.0),
        Vec2::new(20.0, 20.0),
        -1.0,
        [20.0, 20.0, 6.0, 1.0],
        None,
    );
    let scale = Vec2::new(1.06, 1.0);
    let pivot = Vec2::new(10.0, 20.0);
    let delta = Vec2::new(pivot.x * (1.0 - scale.x), pivot.y * (1.0 - scale.y));
    let viewport = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(200.0, 200.0));
    builder
        .scale_xy_translate_since(0, 0, delta, scale, Some(viewport))
        .unwrap();
    let verts = &builder.mesh.vertices;
    assert_eq!(verts.len(), 4);
    // Anchor at pivot stays fixed; opposite X stretches by 1.06 while Y stays 1.0.
    assert!((verts[0].pos.x - 10.0).abs() < 1e-4);
    assert!((verts[0].pos.y - 20.0).abs() < 1e-4);
    assert!((verts[2].pos.x - (10.0 + 40.0 * 1.06)).abs() < 1e-4);
    assert!((verts[2].pos.y - 60.0).abs() < 1e-4);
    assert!((verts[0].data[0] - 20.0 * 1.06).abs() < 1e-4);
    assert!((verts[0].data[1] - 20.0).abs() < 1e-4);
    assert!((verts[0].data[2] - 6.0).abs() < 1e-4);
}

#[test]
fn concave_tooltip_bubble_polygon_triangulates_without_exterior_bleed() {
    // Reproduces a Tooltip with a left-pointing arrow on its left edge (concave at both arrow bases).
    let contour = vec![
        Vec2::new(100.0, 20.0),  // top-left corner start
        Vec2::new(106.0, 14.0),  // top-left corner end
        Vec2::new(300.0, 14.0),  // top-right
        Vec2::new(306.0, 20.0),
        Vec2::new(306.0, 80.0),  // bottom-right
        Vec2::new(300.0, 86.0),
        Vec2::new(106.0, 86.0),  // bottom-left
        Vec2::new(100.0, 80.0),
        Vec2::new(100.0, 56.0),  // arrow lower base (reflex)
        Vec2::new(94.0, 50.0),   // arrow tip
        Vec2::new(100.0, 44.0),  // arrow upper base (reflex)
    ];

    // Exact signed polygon area
    let mut twice_poly_area = 0.0_f32;
    for i in 0..contour.len() {
        let a = contour[i];
        let b = contour[(i + 1) % contour.len()];
        twice_poly_area += a.x * b.y - b.x * a.y;
    }
    let expected_area = twice_poly_area.abs() * 0.5;

    let mut builder = UiMeshBuilder::new();
    builder.add_polygon_with_clip(&contour, Some(Color32::white()), None, None);
    let mesh = builder.finish();

    assert_eq!(mesh.indices.len() % 3, 0);
    assert!(!mesh.indices.is_empty());

    // Exterior point between the top-left corner and the upper arrow edge (where a fan from pts[0] bled).
    let exterior_probe = Vec2::new(98.5, 35.0);
    let mut total_tri_area = 0.0_f32;
    for tri in mesh.indices.chunks_exact(3) {
        let a = Vec2::from(mesh.vertices[tri[0] as usize].pos);
        let b = Vec2::from(mesh.vertices[tri[1] as usize].pos);
        let c = Vec2::from(mesh.vertices[tri[2] as usize].pos);
        let area = 0.5 * ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs();
        total_tri_area += area;

        // Verify the exterior probe does NOT lie inside any emitted triangle.
        let sign = |p1: Vec2, p2: Vec2, p3: Vec2| (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y);
        let d1 = sign(exterior_probe, a, b);
        let d2 = sign(exterior_probe, b, c);
        let d3 = sign(exterior_probe, c, a);
        let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
        let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
        assert!(
            has_neg && has_pos,
            "emitted triangle ({a:?}, {b:?}, {c:?}) bled into exterior point {exterior_probe:?}"
        );
    }

    assert!(
        (total_tri_area - expected_area).abs() < 1e-2,
        "triangulated area {total_tri_area} must match exact concave polygon area {expected_area}"
    );
}
