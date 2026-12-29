use crate::font::{FontAtlas, FontManager, FontRequest, TextLayoutOptions};
use crate::{EventState, Renderer, TextEditState, TextInput};
use cell_graphics::{GlyphQuad, UiMeshBuilder};
use math::{Color32, Rect, Vec2};

#[test]
fn trailing_controls_remain_source_cursor_and_selection_bytes_even_when_caret_is_canonical() {
    use unicode_segmentation::UnicodeSegmentation;
    for text in ["\n", "\r\n", "A\n", "A\r\n", "A\n\n", "A\r\n\r\n"] {
        let mut editor = TextInput::new();
        editor.set_multiline(true);
        editor.set_text(text);
        editor.set_cursor(text.len());
        assert_eq!(editor.cursor(), text.len());
        editor.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                move_left: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(
            editor.cursor(),
            text.grapheme_indices(true).last().unwrap().0
        );
        editor.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(editor.cursor(), text.len());
        assert_eq!(editor.selection_range(), Some(0..text.len()));
        assert_eq!(editor.text(), text);
    }
}

#[test]
fn cloned_logical_service_measures_while_renderer_exclusively_borrows_the_atlas() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let service = atlas.measurement_service();
    let mut renderer = Renderer::new(&mut atlas, None);
    let measured = service
        .try_measure_text_with_request_and_options(
            "Renderer 中文",
            16.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    renderer
        .draw_measured_text(&measured, Vec2::ZERO, Color32::white())
        .unwrap();
    assert!(!renderer.into_mesh().glyphs.is_empty());
}

#[test]
fn renderer_draw_text_layout_respects_edited_rects_and_streams_consistent_uvs() {
    let mut atlas = FontAtlas::with_manager(FontManager::new());
    let mut layout = atlas.layout_text("AB", 18.0, Vec2::ZERO, None);
    layout.glyphs.reverse();
    layout.glyphs.push(layout.glyphs[0].clone());
    for glyph in &mut layout.glyphs {
        glyph.rect.min = glyph.rect.min * 1.5 + Vec2::new(4.0, 6.0);
        glyph.rect.max = glyph.rect.max * 1.5 + Vec2::new(4.0, 6.0);
    }
    let pixels = atlas.layout_pixel_uvs(&layout).unwrap();
    let color = Color32::white();
    let clip = Rect::from_min_max(Vec2::ZERO, Vec2::splat(2000.0));
    let mut expected = UiMeshBuilder::new();
    let scale = atlas.scale_factor();
    let inv_scale = 1.0 / scale;
    let snap = |rect: Rect| {
        let size = rect.max - rect.min;
        let min = Vec2::new(
            (rect.min.x * scale).round() * inv_scale,
            (rect.min.y * scale).round() * inv_scale,
        );
        (min, min + size)
    };
    for (glyph, &(uv_min, uv_max)) in layout.glyphs.iter().zip(&pixels) {
        let (min, max) = snap(glyph.rect);
        expected.add_glyph(GlyphQuad {
            min,
            max,
            uv_min,
            uv_max,
            color,
            clip_min: clip.min,
            clip_max: clip.max,
            clip_radius: 0.0,
        });
    }
    let mut renderer = Renderer::new(&mut atlas, None);
    renderer.push_clip(clip);
    renderer.draw_text_layout(&layout, color).unwrap();
    let later = renderer.draw_text(Vec2::new(2.0, 3.0), "Z", color, 40.0, None);
    assert_eq!(later.error(), None);
    let actual = renderer.into_mesh();
    let final_version = atlas.texture_version();
    for glyph in &later.glyphs {
        let (min, max) = snap(glyph.rect);
        expected.add_glyph(GlyphQuad {
            min,
            max,
            uv_min: Vec2::new(
                glyph.uv_min.x * final_version.dimensions.0 as f32,
                glyph.uv_min.y * final_version.dimensions.1 as f32,
            ),
            uv_max: Vec2::new(
                glyph.uv_max.x * final_version.dimensions.0 as f32,
                glyph.uv_max.y * final_version.dimensions.1 as f32,
            ),
            color,
            clip_min: clip.min,
            clip_max: clip.max,
            clip_radius: 0.0,
        });
    }
    let mut expected = expected.finish();
    for glyph in &mut expected.glyphs {
        glyph.uv_min.x *= 1.0 / final_version.dimensions.0 as f32;
        glyph.uv_min.y *= 1.0 / final_version.dimensions.1 as f32;
        glyph.uv_max.x *= 1.0 / final_version.dimensions.0 as f32;
        glyph.uv_max.y *= 1.0 / final_version.dimensions.1 as f32;
    }
    assert_eq!(actual.glyphs, expected.glyphs);
    assert_eq!(actual.draw_ranges, expected.draw_ranges);
    assert_eq!(actual.font_mapping, Some(final_version.mapping()));
}
