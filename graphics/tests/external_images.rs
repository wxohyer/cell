use cell_graphics::{
    GlyphQuad, UiDrawKind, UiMeshBuilder,
    paint_image::{
        EXTERNAL_IMAGE_MODE, ExternalImageId, PaintImage, RASTER_IMAGE_MODE, prepared_image_mode,
    },
};
use math::{Color32, Rect, Vec2};
use std::sync::Arc;

fn rect() -> Rect {
    Rect::from_min_max(Vec2::new(2.0, 4.0), Vec2::new(34.0, 28.0))
}
fn external(builder: &mut UiMeshBuilder, id: ExternalImageId, clip: Rect) {
    builder.add_prepared_image(
        PaintImage::External(id),
        rect(),
        Color32::white(),
        Some(clip),
        0.0,
    );
}
fn raster(builder: &mut UiMeshBuilder) {
    builder.add_prepared_image(
        PaintImage::Raster {
            pixels: Arc::from([255, 255, 255, 255]),
            width: 1,
            height: 1,
        },
        rect(),
        Color32::white(),
        None,
        0.0,
    );
}
fn glyph(builder: &mut UiMeshBuilder) {
    builder.add_glyph(GlyphQuad {
        min: Vec2::ZERO,
        max: Vec2::splat(10.0),
        uv_min: Vec2::ZERO,
        uv_max: Vec2::splat(1.0),
        color: Color32::white(),
        clip_min: Vec2::ZERO,
        clip_max: Vec2::splat(20.0),
        clip_radius: 0.0,
    });
}

#[test]
fn external_references_keep_clip_and_painter_order_through_split_append_and_rollback() {
    let a = ExternalImageId::new();
    let b = ExternalImageId::new();
    let clip = Rect::from_min_max(Vec2::new(8.0, 9.0), Vec2::new(24.0, 25.0));
    let mut builder = UiMeshBuilder::new();
    raster(&mut builder);
    let start = (
        builder.vertex_count(),
        builder.index_count(),
        builder.glyph_count(),
    );
    external(&mut builder, a, clip);
    glyph(&mut builder);
    external(&mut builder, b, clip);
    let overlay = builder.split_since(start.0, start.1, start.2);
    let mut base = builder.finish();
    assert!(matches!(
        base.paint_images.as_slice(),
        [PaintImage::Raster { .. }]
    ));
    assert!(
        matches!(overlay.paint_images.as_slice(), [PaintImage::External(first), PaintImage::External(second)] if *first == a && *second == b)
    );
    assert_eq!(
        overlay
            .draw_ranges
            .iter()
            .map(|range| (range.kind, range.start, range.count))
            .collect::<Vec<_>>(),
        vec![
            (UiDrawKind::Geometry, 0, 6),
            (UiDrawKind::Glyph, 0, 1),
            (UiDrawKind::Geometry, 6, 6)
        ]
    );
    for (vertices, index) in [(&overlay.vertices[..4], 0.0), (&overlay.vertices[4..], 1.0)] {
        assert!(
            vertices
                .iter()
                .all(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE
                    && vertex.data[0] == index
                    && vertex.clip_min == clip.min
                    && vertex.clip_max == clip.max)
        );
    }
    assert_eq!(overlay.vertices[0].uv, Vec2::ZERO);
    assert_eq!(overlay.vertices[2].uv, Vec2::splat(1.0));
    let saved_vertices = base.vertices.clone();
    let saved_ranges = base.draw_ranges.clone();
    let checkpoint = base.checkpoint();
    base.append(&overlay);
    assert_eq!(base.paint_images.len(), 3);
    assert!(
        base.vertices[..4]
            .iter()
            .all(|vertex| vertex.mode == RASTER_IMAGE_MODE && vertex.data[0] == 0.0)
    );
    assert!(
        base.vertices[4..8]
            .iter()
            .all(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE && vertex.data[0] == 1.0)
    );
    assert!(
        base.vertices[8..]
            .iter()
            .all(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE && vertex.data[0] == 2.0)
    );
    assert_eq!(
        base.draw_ranges
            .iter()
            .map(|range| (range.kind, range.start, range.count))
            .collect::<Vec<_>>(),
        vec![
            (UiDrawKind::Geometry, 0, 12),
            (UiDrawKind::Glyph, 0, 1),
            (UiDrawKind::Geometry, 12, 6)
        ]
    );
    base.truncate(checkpoint);
    assert_eq!(base.vertices, saved_vertices);
    assert_eq!(base.draw_ranges, saved_ranges);
    assert_eq!(base.paint_images.len(), 1);
    assert!(base.glyphs.is_empty());
}

#[test]
fn compaction_preserves_unregistered_external_ids_and_remaps_only_prepared_vertices() {
    let id = ExternalImageId::new();
    let mut builder = UiMeshBuilder::new();
    external(&mut builder, id, rect());
    let mut mesh = builder.finish();
    mesh.paint_images
        .insert(0, PaintImage::External(ExternalImageId::new()));
    for vertex in &mut mesh.vertices {
        vertex.data[0] = 1.0;
    }
    let mut ordinary = mesh.vertices[0];
    ordinary.mode = 0.0;
    ordinary.data[0] = 17.0;
    mesh.vertices.push(ordinary);
    mesh.compact_paint_images();
    assert!(matches!(mesh.paint_images.as_slice(), [PaintImage::External(kept)] if *kept == id));
    assert!(
        mesh.vertices[..4]
            .iter()
            .all(|vertex| vertex.data[0] == 0.0)
    );
    assert_eq!(mesh.vertices[4].data[0], 17.0);
    assert!(prepared_image_mode(EXTERNAL_IMAGE_MODE));
    assert!(!prepared_image_mode(5.0));
    assert!(!prepared_image_mode(f32::NAN));
}

#[test]
fn invalid_external_placement_never_leaves_an_orphaned_image_reference() {
    let id = ExternalImageId::new();
    for (bounds, angle) in [
        (Rect::from_min_max(Vec2::ZERO, Vec2::ZERO), 0.0),
        (
            Rect::from_min_max(Vec2::new(f32::NAN, 0.0), Vec2::splat(20.0)),
            0.0,
        ),
        (rect(), f32::INFINITY),
    ] {
        let mut builder = UiMeshBuilder::new();
        builder.add_prepared_image(
            PaintImage::External(id),
            bounds,
            Color32::white(),
            None,
            angle,
        );
        let mesh = builder.finish();
        assert!(mesh.is_empty());
        assert!(mesh.paint_images.is_empty());
    }
}
