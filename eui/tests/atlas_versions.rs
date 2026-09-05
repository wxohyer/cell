use eui::{FontAtlas, TextureDirtyRegion, UiTextureAtlas};
use math::Vec2;

#[test]
fn image_upload_progress_is_independent_for_two_consumers() {
    let mut atlas = UiTextureAtlas::new(32, 32);
    let first = atlas.texture_version();
    let second = first;
    atlas.take_dirty_region_since(None);
    atlas.insert_rgba8(2, 2, &[255; 16]);
    let current = atlas.texture_version();
    assert_eq!(current.generation, first.generation);
    assert!(current.revision > first.revision);
    assert_eq!(
        atlas.take_dirty_region_since(Some(first)),
        Some(TextureDirtyRegion {
            x: 0,
            y: 0,
            width: 2,
            height: 2,
        })
    );
    // First consumer has consumed the global dirty region. The second still
    // needs the pixels, and must not mistake that for an up-to-date texture.
    assert_eq!(
        atlas.take_dirty_region_since(Some(second)),
        Some(TextureDirtyRegion {
            x: 0,
            y: 0,
            width: 32,
            height: 32,
        })
    );
    assert_eq!(atlas.take_dirty_region_since(Some(current)), None);
    atlas.insert_rgba8(2, 2, &[127; 16]);
    assert!(atlas.take_dirty_region_since(Some(current)).unwrap().width < 32);
    let other = UiTextureAtlas::new(32, 32).texture_version();
    assert_ne!(other.identity, current.identity);
    assert_eq!(
        atlas.take_dirty_region_since(Some(other)).unwrap().width,
        32
    );
}

#[test]
fn font_upload_progress_and_sampling_invalidation_are_separate() {
    let mut atlas = FontAtlas::default();
    atlas.take_dirty_region_since(None);
    let before = atlas.texture_version();
    atlas.layout_text("A", 18.0, Vec2::ZERO, None);
    let appended = atlas.texture_version();
    assert_eq!(appended.generation, before.generation);
    assert_eq!(appended.content_epoch, before.content_epoch);
    assert!(atlas.take_dirty_region_since(Some(before)).is_some());
    assert!(atlas.take_dirty_region_since(Some(before)).is_some());
    assert_eq!(atlas.take_dirty_region_since(Some(appended)), None);
    let text: String = (0x4e00..0x5200).filter_map(char::from_u32).collect();
    atlas.layout_text(&text, 36.0, Vec2::ZERO, None);
    let grown = atlas.texture_version();
    assert!(grown.generation > appended.generation);
    assert_eq!(grown.content_epoch, appended.content_epoch);
    assert!(grown.dimensions.1 > appended.dimensions.1);
    atlas.set_scale_factor(2.0);
    let reset = atlas.texture_version();
    assert!(reset.content_epoch > grown.content_epoch);
    assert!(reset.generation > grown.generation);
    assert_eq!(reset.dimensions, grown.dimensions);
}
