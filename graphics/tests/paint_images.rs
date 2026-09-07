use cell_graphics::{UiMeshBuilder, paint_image::PaintImage};
use math::{Color32, Rect, Vec2};
use std::sync::Arc;

fn image(pixels: &Arc<[u8]>) -> PaintImage {
    PaintImage::Raster {
        pixels: pixels.clone(),
        width: 1,
        height: 1,
    }
}
fn add(builder: &mut UiMeshBuilder, pixels: &Arc<[u8]>) {
    builder.add_prepared_image(
        image(pixels),
        Rect::from_min_max(Vec2::ZERO, Vec2::splat(16.0)),
        Color32::white(),
        None,
        0.0,
    );
}
#[test]
fn split_append_and_rollback_keep_sources_and_remap_frame_indices() {
    let a: Arc<[u8]> = Arc::from([255, 0, 0, 255]);
    let b: Arc<[u8]> = Arc::from([0, 0, 255, 255]);
    let mut builder = UiMeshBuilder::new();
    add(&mut builder, &a);
    let start = (
        builder.vertex_count(),
        builder.index_count(),
        builder.glyph_count(),
    );
    add(&mut builder, &b);
    let overlay = builder.split_since(start.0, start.1, start.2);
    let mut base = builder.finish();
    assert_eq!(base.paint_images.len(), 1);
    assert_eq!(overlay.paint_images.len(), 1);
    assert!(overlay.vertices.iter().all(|v| v.data[0] == 0.0));
    let checkpoint = base.checkpoint();
    base.append(&overlay);
    assert_eq!(base.paint_images.len(), 2);
    assert!(base.vertices[4..].iter().all(|v| v.data[0] == 1.0));
    let PaintImage::Raster { pixels, .. } = &base.paint_images[1] else {
        panic!()
    };
    assert!(Arc::ptr_eq(pixels, &b));
    drop(overlay);
    assert_eq!(Arc::strong_count(&b), 2);
    base.truncate(checkpoint);
    assert_eq!(base.paint_images.len(), 1);
    assert_eq!(base.indices.len(), 6);
    assert_eq!(Arc::strong_count(&b), 1);
}
#[test]
fn invalid_placement_does_not_pin_a_source_or_append_partial_geometry() {
    let pixels: Arc<[u8]> = Arc::from([255, 255, 255, 255]);
    let mut builder = UiMeshBuilder::new();
    builder.add_prepared_image(
        image(&pixels),
        Rect::from_min_max(Vec2::new(f32::NAN, 0.0), Vec2::splat(16.0)),
        Color32::white(),
        None,
        0.0,
    );
    let mesh = builder.finish();
    assert!(mesh.vertices.is_empty() && mesh.paint_images.is_empty());
    assert_eq!(Arc::strong_count(&pixels), 1);
}
