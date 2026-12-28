use super::*;

struct PaintMeasurementProbe {
    id: crate::WidgetId,
    bounds: Rect,
    observations: std::rc::Rc<std::cell::RefCell<Vec<(crate::font::MeasurementStamp, Vec2)>>>,
    overlay_observations: Option<
        std::rc::Rc<std::cell::RefCell<Vec<(&'static str, crate::font::MeasurementStamp, Vec2)>>>,
    >,
}
impl PaintMeasurementProbe {
    fn new(
        observations: std::rc::Rc<std::cell::RefCell<Vec<(crate::font::MeasurementStamp, Vec2)>>>,
    ) -> Self {
        Self {
            id: crate::WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 80.0)),
            observations,
            overlay_observations: None,
        }
    }
    fn observe_overlay(&self, stage: &'static str) {
        if let Some(observations) = &self.overlay_observations {
            observations.borrow_mut().push((
                stage,
                crate::widgets::widget::text_measure::font_measurement_stamp(),
                crate::widgets::widget::estimate_text_size("iiiiWW", 19.0),
            ));
        }
    }
}
impl crate::Widget for PaintMeasurementProbe {
    fn id(&self) -> crate::WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240.0, 80.0)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        // Menu 与 Tab 也在绘制中测量；等价探针记录选中的上下文，
        // 随后仍通过同一个 Renderer 实例绘制。
        let stamp = crate::widgets::widget::text_measure::font_measurement_stamp();
        let size = crate::widgets::widget::estimate_text_size("iiiiWW", 19.0);
        self.observations.borrow_mut().push((stamp, size));
        renderer.draw_text(self.bounds.min, "iiiiWW", Color32::white(), 19.0, None);
    }
    fn invalidation(&self) -> crate::WidgetInvalidation {
        crate::WidgetInvalidation::Paint
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for PaintMeasurementProbe {
    fn overlay_descriptor(&self) -> Option<crate::OverlayDescriptor> {
        self.overlay_observations.as_ref()?;
        self.observe_overlay("descriptor");
        Some(crate::OverlayDescriptor::popup(
            crate::OverlayKind::CustomPopup,
            self.bounds,
        ))
    }
    fn prepare_overlay(&mut self, _: Rect) {
        self.observe_overlay("prepare");
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        self.observe_overlay("nonportal_paint");
        self.render(renderer);
    }
}
fn custom_paint_font() -> FontAtlas {
    let mut fonts = crate::FontManager::empty();
    fonts
        .register_font(
            "Paint Mono",
            include_bytes!(
                "../../../cell_content/runtime/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf"
            ),
        )
        .unwrap();
    fonts.set_default_family(
        crate::FontRole::Ui,
        crate::FontFamilyList::new([crate::FontFamily::named("Paint Mono")]),
    );
    let mut atlas = FontAtlas::with_manager(fonts);
    atlas.set_scale_factor(2.0);
    atlas
}
#[test]
fn ordinary_and_capture_renderer_paint_measure_from_their_custom_font_and_dpr() {
    for capture in [false, true] {
        let mut font = custom_paint_font();
        let service = font.measurement_service();
        let expected = service
            .try_measure_text_with_request_and_options(
                "iiiiWW",
                19.0,
                TextLayoutOptions::default(),
                &FontRequest::default(),
            )
            .unwrap();
        let previous = crate::widgets::widget::text_measure::active_font_measurement_stamp();
        let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let widget = PaintMeasurementProbe::new(observations.clone());
        let mut renderer = if capture {
            Renderer::new_with_widget_capture(&mut font, None)
        } else {
            Renderer::new(&mut font, None)
        };
        renderer.render_widget(&widget);
        assert!(!renderer.into_mesh().glyphs.is_empty());
        assert_eq!(
            &*observations.borrow(),
            &[(service.measurement_stamp(), expected.bounds.size())]
        );
        assert_eq!(
            crate::widgets::widget::text_measure::active_font_measurement_stamp(),
            previous
        );
    }
}
#[test]
fn direct_scene_render_and_export_snapshot_keep_paint_measurement_on_the_scene_service() {
    let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let widget = PaintMeasurementProbe::new(observations.clone());
    let id = widget.id();
    let mut font = custom_paint_font();
    let service = font.measurement_service();
    let expected = service
        .try_measure_text_with_request_and_options(
            "iiiiWW",
            19.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    let mut scene = crate::UiScene::with_font(widget, font);
    assert!(!scene.render(Vec2::new(240.0, 80.0)).glyphs.is_empty());
    let snapshot = scene.mesh_snapshot(Vec2::new(240.0, 80.0));
    assert!(!snapshot.combined_mesh.glyphs.is_empty());
    assert!(snapshot.nodes.iter().any(|node| node.id == id));
    assert!(observations.borrow().len() >= 2);
    assert!(
        observations
            .borrow()
            .iter()
            .all(|actual| *actual == (service.measurement_stamp(), expected.bounds.size()))
    );
    assert_eq!(
        snapshot.font_atlas.pixels,
        scene.font_atlas().borrow().texture_data()
    );
}
#[test]
fn direct_render_and_snapshot_keep_overlay_preparation_descriptors_and_nonportal_paint_in_scope() {
    let observations = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let overlays = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut widget = PaintMeasurementProbe::new(observations);
    widget.overlay_observations = Some(overlays.clone());
    let mut font = custom_paint_font();
    let service = font.measurement_service();
    let expected = service
        .try_measure_text_with_request_and_options(
            "iiiiWW",
            19.0,
            TextLayoutOptions::default(),
            &FontRequest::default(),
        )
        .unwrap();
    let mut scene = crate::UiScene::with_font(widget, font);
    overlays.borrow_mut().clear();
    for snapshot in [false, false, true] {
        if snapshot {
            scene.mesh_snapshot(Vec2::new(240.0, 80.0));
        } else {
            scene.root_mut();
            scene.render(Vec2::new(240.0, 80.0));
        }
    }
    let actual = overlays.borrow();
    for stage in ["descriptor", "prepare", "nonportal_paint"] {
        assert!(
            actual.iter().any(|entry| entry.0 == stage),
            "missing {stage}"
        );
    }
    assert!(
        actual.iter().all(
            |entry| entry.1 == service.measurement_stamp() && entry.2 == expected.bounds.size()
        )
    );
}

#[test]
fn color_paint_checker_cost_is_constant_and_rounded_shapes_stay_bounded() {
    let mut font = FontAtlas::default();
    for size in [1.0, 5.0, 20.0] {
        let mut renderer = Renderer::new(&mut font, None);
        renderer.draw_color_picker_checkerboard(
            Rect::from_min_max(Vec2::ZERO, Vec2::new(240.0, 12.0)),
            size,
            Color32::white(),
            Color32::black(),
        );
        let mesh = renderer.into_mesh();
        assert_eq!((mesh.vertices.len(), mesh.indices.len()), (4, 6));
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.mode == COLOR_CHECKERBOARD_MODE)
        );
    }
    let mut renderer = Renderer::new(&mut font, None);
    let rect = Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(250.0, 22.0));
    renderer.draw_color_picker_hue_bar_rounded(rect, 1.0, 6.0);
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.vertices.len(), 36);
    assert_eq!(mesh.indices.len(), 102);
    assert!(mesh.vertices.iter().all(|v| v.pos.x >= rect.min.x - 0.0001
        && v.pos.x <= rect.max.x + 0.0001
        && v.pos.y >= rect.min.y - 0.0001
        && v.pos.y <= rect.max.y + 0.0001
        && v.mode == 3.0));
}

#[test]
fn color_paint_rejects_invalid_input_without_partial_geometry() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.0));
    let white = Color32::white();
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        renderer.draw_color_picker_checkerboard(rect, size, white, white);
    }
    for rect in [
        Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        Rect::from_min_max(Vec2::ZERO, Vec2::new(f32::NAN, 1.0)),
    ] {
        renderer.draw_color_picker_gradient(rect, &[(0.0, white), (1.0, white)], 90.0);
    }
    for stops in [
        vec![],
        vec![(0.7, white), (0.3, white)],
        vec![(f32::NAN, white)],
        vec![(1.1, white)],
        vec![(0.0, white); 17],
    ] {
        renderer.draw_color_picker_gradient(rect, &stops, 90.0);
    }
    renderer.draw_color_picker_gradient(rect, &[(0.0, white)], f32::INFINITY);
    renderer.draw_color_picker_palette_rounded(rect, f32::NAN, 1.0, 3.0);
    renderer.draw_color_picker_hue_bar_rounded(rect, 1.0, f32::NAN);
    assert!(renderer.into_mesh().is_empty());
}

#[test]
fn color_paint_gradient_stop_budget_and_clip_survive_piecewise_geometry() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let clip = Rect::from_min_max(Vec2::new(5.0, 5.0), Vec2::new(95.0, 25.0));
    renderer.push_clip(clip);
    let stops: Vec<_> = (0..16)
        .map(|i| {
            (
                i as f32 / 15.0,
                Color32::from_rgba_unmultiplied(i * 17, 0, 255, 128),
            )
        })
        .collect();
    renderer.draw_color_picker_gradient_rounded(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 30.0)),
        &stops,
        37.0,
        6.0,
    );
    let mesh = renderer.into_mesh();
    assert!(!mesh.is_empty());
    assert!(mesh.vertices.len() <= 16 * 40);
    assert!(mesh.vertices.iter().all(|v| v.clip_min == clip.min
        && v.clip_max == clip.max
        && v.mode == COLOR_LINEAR_GRADIENT_MODE
        && v.data.iter().all(|v| v.is_finite())));
}

#[test]
fn failed_text_preparation_never_panics_or_publishes_a_partial_ui_mesh() {
    let mut font = FontAtlas::with_manager(crate::FontManager::new());
    font.layout_text("A", 18.0, Vec2::ZERO, None);
    let mut limits = font.limits();
    limits.max_glyphs = 1;
    font.set_limits(limits).unwrap();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.draw_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(100.0, 100.0)),
        Some(Color32::white()),
        None,
    );
    let failed = renderer.draw_text(Vec2::ZERO, "B", Color32::white(), 18.0, None);
    assert_eq!(failed.error(), Some(crate::FontLoadError::AtlasCapacity));
    let mesh = renderer.into_mesh();
    assert!(mesh.glyphs.is_empty());
    assert!(mesh.vertices.is_empty());
    assert_eq!(font.take_error(), Some(crate::FontLoadError::AtlasCapacity));
}
use crate::font::FontAtlas;
use crate::frame::Shadow;
use math::{Color32, Rect, Vec2};

#[test]
fn scaled_paint_uses_inverse_clip_and_restores_ancestor_clip() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let ancestor = Rect::from_min_max(Vec2::new(25.0, 30.0), Vec2::new(100.0, 110.0));
    renderer.push_clip(ancestor);
    let viewport = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(90.0, 100.0));
    let delta = Vec2::new(5.0, 10.0);
    renderer
        .render_scaled_translated_clipped(viewport, delta, 2.0, |renderer| {
            assert_eq!(
                renderer.clip_rect(),
                Some(Rect::from_min_max(
                    Vec2::new(10.0, 10.0),
                    Vec2::new(42.5, 45.0)
                ))
            );
            renderer.push_clip(Rect::from_min_max(
                Vec2::new(15.0, 15.0),
                Vec2::new(60.0, 60.0),
            ));
            renderer.draw_image_quad(
                Rect::from_min_max(Vec2::new(20.0, 20.0), Vec2::new(30.0, 30.0)),
                Vec2::ZERO,
                Vec2::splat(1.0),
                Color32::white(),
            );
            renderer.pop_clip();
        })
        .unwrap();
    assert_eq!(renderer.clip_rect(), Some(ancestor));
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.vertices[0].pos, Vec2::new(45.0, 50.0));
    assert!(
        mesh.vertices
            .iter()
            .all(|v| v.clip_min == Vec2::new(35.0, 40.0) && v.clip_max == Vec2::new(90.0, 100.0))
    );
    assert_eq!(mesh.vertices[0].uv, Vec2::ZERO);
}

#[test]
fn invalid_scaled_paint_skips_callback_and_overflow_rolls_back_output() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
    renderer.draw_image_quad(viewport, Vec2::ZERO, Vec2::splat(1.0), Color32::white());
    let before = renderer.builder.vertex_count();
    for scale in [0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert!(
            renderer
                .render_scaled_translated_clipped(viewport, Vec2::ZERO, scale, |_| panic!(
                    "invalid transform must not paint"
                ))
                .is_err()
        );
        assert_eq!(renderer.builder.vertex_count(), before);
        assert_eq!(renderer.clip_rect(), None);
    }
    assert!(
        renderer
            .render_scaled_translated_clipped(viewport, Vec2::ZERO, 2.0, |renderer| {
                renderer.draw_image_quad(
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(f32::MAX)),
                    Vec2::ZERO,
                    Vec2::splat(1.0),
                    Color32::white(),
                );
            })
            .is_err()
    );
    assert_eq!(renderer.builder.vertex_count(), before);
    assert_eq!(renderer.clip_rect(), None);
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.indices.len(), 6);
    assert_eq!(mesh.draw_ranges[0].count, 6);
}

#[test]
fn external_images_use_the_current_clip_and_stay_between_surrounding_paint_operations() {
    use cell_graphics::{
        UiDrawKind,
        paint_image::{EXTERNAL_IMAGE_MODE, ExternalImageId, PaintImage},
    };
    let id = ExternalImageId::new();
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::new(40.0, 60.0));
    let outer_clip = Rect::from_min_max(Vec2::new(5.0, 8.0), Vec2::new(35.0, 50.0));
    renderer.draw_rect(rect, Some(Color32::white()), None);
    renderer.push_clip(outer_clip);
    renderer.push_clip(Rect::from_min_max(
        Vec2::new(10.0, 12.0),
        Vec2::new(45.0, 40.0),
    ));
    let tint = Color32::from_rgba_unmultiplied(120, 180, 240, 128);
    renderer.draw_external_image(id, rect, tint);
    renderer.draw_text(Vec2::new(10.0, 12.0), "x", Color32::white(), 12.0, None);
    renderer.pop_clip();
    renderer.draw_external_image_rotated(id, rect, tint, std::f32::consts::FRAC_PI_2);
    renderer.pop_clip();
    renderer.draw_rect(rect, Some(Color32::white()), None);
    let mesh = renderer.into_mesh();
    assert!(
        matches!(mesh.paint_images.as_slice(), [PaintImage::External(a), PaintImage::External(b)] if *a == id && *b == id)
    );
    assert_eq!(
        mesh.draw_ranges
            .iter()
            .map(|range| range.kind)
            .collect::<Vec<_>>(),
        vec![
            UiDrawKind::Geometry,
            UiDrawKind::Glyph,
            UiDrawKind::Geometry
        ]
    );
    let external = mesh
        .vertices
        .iter()
        .filter(|vertex| vertex.mode == EXTERNAL_IMAGE_MODE)
        .collect::<Vec<_>>();
    assert_eq!(external.len(), 8);
    assert!(external[..4].iter().all(|vertex| vertex.data[0] == 0.0
        && vertex.color == tint
        && vertex.clip_min == Vec2::new(10.0, 12.0)
        && vertex.clip_max == Vec2::new(35.0, 40.0)));
    assert!(external[4..].iter().all(|vertex| vertex.data[0] == 1.0
        && vertex.color == tint
        && vertex.clip_min == outer_clip.min
        && vertex.clip_max == outer_clip.max));
    assert_eq!(external[0].pos, rect.min);
    assert_ne!(external[4].pos, rect.min);
    assert!(mesh.image_mapping.is_none());
}

#[test]
fn draw_text_empty_returns_zero_rect() {
    let mut font = FontAtlas::default();
    let mut r = Renderer::new(&mut font, None);
    let origin = Vec2::new(10.0, 10.0);
    let layout = r.draw_text(origin, "", math::Color32::white(), 12.0, None);
    assert_eq!(layout.bounds.min, origin);
    assert_eq!(layout.bounds.max, origin);
}

#[test]
fn text_raster_lod_preserves_exact_geometry_scale_and_clip() {
    let mut source_font = FontAtlas::default();
    let mut source = Renderer::new(&mut source_font, None);
    source.draw_text(Vec2::ZERO, "Zoom", Color32::white(), 12.0, Some(100.0));
    let source = source.into_mesh();

    let origin = Vec2::new(31.0, 47.0);
    let clip = Rect::from_min_max(Vec2::new(20.0, 30.0), Vec2::new(260.0, 180.0));
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.push_clip(clip);
    renderer.draw_text_with_raster_lod(origin, "Zoom", Color32::white(), 24.0, Some(200.0), 12.0);
    let output = renderer.into_mesh();
    assert_eq!(output.glyphs.len(), source.glyphs.len());
    for (actual, expected) in output.glyphs.iter().zip(source.glyphs.iter()) {
        assert_eq!(actual.min, origin + expected.min * 2.0);
        assert_eq!(actual.max, origin + expected.max * 2.0);
        assert_eq!((actual.clip_min, actual.clip_max), (clip.min, clip.max));
    }
}

#[test]
fn draw_rect_and_text_produces_mesh_vertices() {
    let mut font = FontAtlas::default();
    let mut r = Renderer::new(&mut font, None);
    r.draw_rect(
        math::Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(10.0, 10.0)),
        Some(math::Color32::white()),
        None,
    );
    r.draw_text(
        Vec2::new(2.0, 2.0),
        "Hi",
        math::Color32::white(),
        12.0,
        None,
    );
    let mesh = r.into_mesh();
    assert!(!mesh.vertices.is_empty() || !mesh.indices.is_empty());
}

#[test]
fn rounded_rect_aa_keeps_a_one_physical_pixel_fringe() {
    let mut font = FontAtlas::default();
    assert!(font.set_scale_factor(2.0));
    let mut renderer = Renderer::new(&mut font, None);
    renderer.draw_rounded_rect_aa(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(44.0, 24.0)),
        12.0,
        Some(Color32::white()),
        None,
    );

    let mesh = renderer.into_mesh();
    let min_x = mesh
        .vertices
        .iter()
        .map(|vertex| vertex.pos.x)
        .fold(f32::INFINITY, f32::min);
    assert!((min_x + 0.25).abs() < 0.01);
    assert_eq!(mesh.vertices.len(), 4);
    assert!(mesh.vertices.iter().all(|vertex| vertex.mode == -1.0));
}

#[test]
fn polyline_aa_keeps_a_one_physical_pixel_side_feather() {
    let mut font = FontAtlas::default();
    assert!(font.set_scale_factor(2.0));
    let mut renderer = Renderer::new(&mut font, None);
    renderer.draw_polyline_aa(
        &[Vec2::ZERO, Vec2::new(20.0, 0.0)],
        StrokeStyle::new(Color32::white(), 2.0),
    );

    let mesh = renderer.into_mesh();
    let first_row = &mesh.vertices[..4];
    assert!((first_row[0].pos.y - first_row[1].pos.y - 0.5).abs() < 1.0e-4);
    assert_eq!(first_row[0].color.a(), 0);
    assert_eq!(first_row[1].color.a(), 255);
    assert_eq!(first_row[2].color.a(), 255);
    assert_eq!(first_row[3].color.a(), 0);
}

#[test]
fn rect_visibility_uses_active_clip() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let inside = Rect::from_min_max(Vec2::new(5.0, 5.0), Vec2::new(15.0, 15.0));
    let outside = Rect::from_min_max(Vec2::new(25.0, 25.0), Vec2::new(35.0, 35.0));

    assert!(renderer.is_rect_visible(outside));
    renderer.push_clip(Rect::from_min_max(Vec2::ZERO, Vec2::new(20.0, 20.0)));
    assert!(renderer.is_rect_visible(inside));
    assert!(!renderer.is_rect_visible(outside));
}

#[test]
fn draw_rounded_rect_with_shadow_generates_geometry() {
    let mut font = FontAtlas::default();
    let mut r = Renderer::new(&mut font, None);
    r.draw_rounded_rect_with_shadow(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(120.0, 80.0)),
        12.0,
        Some(Color32::from_rgb(40, 44, 60)),
        Some(StrokeStyle::new(
            Color32::from_rgba_unmultiplied(255, 255, 255, 80),
            2.0,
        )),
        Some(Shadow {
            offset: Vec2::new(6.0, 6.0),
            spread: 6.0,
            blur: 18.0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
        }),
    );

    let mesh = r.into_mesh();
    assert!(!mesh.vertices.is_empty());
    assert!(!mesh.indices.is_empty());
}

#[test]
fn sdf_fusion_emits_a_procedural_union_quad_with_local_centers() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.draw_sdf_fusion(
        Vec2::new(20.0, 24.0),
        Vec2::new(56.0, 24.0),
        7.0,
        8.0,
        14.0,
        Color32::white(),
    );
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.vertices.len(), 4);
    assert!(mesh.vertices.iter().all(|vertex| vertex.mode < -3.5));
    assert_eq!(mesh.vertices[0].data, [36.0, 0.0, 7.0, 8.0]);
    assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
    // k/4 可能超出原圆边界，需保持并集不被裁切。
    assert!(mesh.vertices[0].pos.x <= 20. - 7. - 14. / 4.);
    assert!(mesh.vertices[2].pos.x >= 56. + 8. + 14. / 4.);
}

#[test]
fn sdf_repulsion_emits_liquify_fill_and_stroke_quads_with_dual_pushes() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.draw_sdf_repulsion(
        Vec2::new(40.0, 30.0),
        5.5,
        Vec2::new(0.6, 0.0),
        Vec2::new(0.0, -0.4),
        2.8,
        0.85,
        Some(Color32::from_rgb(18, 21, 26)),
        Some(StrokeStyle::new(Color32::from_rgb(0, 152, 170), 2.3)),
    );
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.vertices.len(), 8);
    assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    // packed = offset_q(17) * 100 + radius_q(28) = 1728；填充 style_frac = 0.75
    assert!((mesh.vertices[0].mode - (SDF_REPULSION_MODE + 1728.75)).abs() < 1.0e-3);
    assert_eq!(mesh.vertices[0].data, [0.6, 0.0, 0.0, -0.4]);
    // 描边：half_stroke_ratio = 1.15 / 5.5
    let expected_stroke_mode = SDF_REPULSION_MODE + 1728.0 + (2.3 * 0.5 / 5.5);
    assert!((mesh.vertices[4].mode - expected_stroke_mode).abs() < 1.0e-3);
    assert_eq!(mesh.vertices[4].data, [0.6, 0.0, 0.0, -0.4]);
}

#[test]
fn capture_and_replay_mesh() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let capture = renderer.begin_capture();
    renderer.draw_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 10.0)),
        Some(Color32::white()),
        None,
    );
    let captured = renderer.end_capture(capture);
    assert!(!captured.vertices.is_empty());
    assert!(!captured.indices.is_empty());

    renderer.draw_mesh(&captured).unwrap();
    let mesh = renderer.into_mesh();
    assert_eq!(mesh.vertices.len(), captured.vertices.len());
    assert_eq!(mesh.indices.len(), captured.indices.len());
}

#[test]
fn retained_layer_capture_is_unclipped_and_does_not_leak_into_parent() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.));
    let outside = Rect::from_min_max(Vec2::splat(80.), Vec2::splat(100.));
    renderer.push_clip(viewport);
    renderer.draw_rect(viewport, Some(Color32::white()), None);
    let layer = renderer.capture_unclipped(|capture| {
        assert_eq!(capture.clip_rect(), None);
        assert!(capture.is_rect_visible(outside));
        capture.draw_rect(outside, Some(Color32::white()), None);
        // 局部裁剪即使入栈出栈不平衡，也不能改变父级裁剪栈。
        capture.push_clip(outside);
    });
    assert_eq!(renderer.clip_rect(), Some(viewport));
    let parent = renderer.into_mesh();
    assert_eq!(parent.vertices.len(), 4);
    assert_eq!(parent.indices.len(), 6);
    assert_eq!(parent.draw_ranges.len(), 1);
    assert_eq!(parent.vertices[0].pos, viewport.min);
    assert_eq!(layer.vertices[0].pos, outside.min);
    assert_eq!(layer.vertices[0].clip_min, Vec2::splat(f32::NEG_INFINITY));
    assert_eq!(layer.vertices[0].clip_max, Vec2::splat(f32::INFINITY));
}

#[test]
fn retained_layer_translation_preserves_geometry_glyphs_and_source_clip() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let source = Rect::from_min_max(Vec2::new(70., 10.), Vec2::new(120., 50.));
    let local_clip = Rect::from_min_max(Vec2::new(72., 12.), Vec2::new(115., 45.));
    let layer = renderer.capture_unclipped(|capture| {
        capture.push_clip(local_clip);
        capture.draw_rounded_rect(source, 5., Some(Color32::white()), None);
        capture.draw_text(source.min, "Node 200", Color32::white(), 12., None);
    });
    assert!(!layer.glyphs.is_empty());
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
    let ancestor = Rect::from_min_max(Vec2::new(4., 4.), Vec2::splat(90.));
    renderer.push_clip(ancestor);
    let delta = Vec2::new(-60., 3.);
    renderer
        .draw_mesh_translated_clipped(&layer, viewport, delta)
        .unwrap();
    let painted = renderer.into_mesh();
    let expected_clip = Rect::from_min_max(local_clip.min + delta, local_clip.max + delta);
    assert_eq!(painted.indices, layer.indices);
    assert_eq!(painted.draw_ranges, layer.draw_ranges);
    for (original, moved) in layer.vertices.iter().zip(&painted.vertices) {
        assert_eq!(moved.pos, original.pos + delta);
        assert_eq!(moved.uv, original.uv);
        assert_eq!(moved.data, original.data);
        assert_eq!(moved.clip_min, expected_clip.min);
        assert_eq!(moved.clip_max, expected_clip.max);
    }
    for (original, moved) in layer.glyphs.iter().zip(&painted.glyphs) {
        assert_eq!(moved.min, original.min + delta);
        assert_eq!(moved.max, original.max + delta);
        assert_eq!(moved.uv_min, original.uv_min);
        assert_eq!(moved.uv_max, original.uv_max);
        assert_eq!(moved.clip_min, expected_clip.min);
        assert_eq!(moved.clip_max, expected_clip.max);
    }
    assert_eq!(layer.vertices[0].clip_min, local_clip.min);
}

#[test]
fn retained_layer_zero_translation_still_clips_geometry_and_glyphs() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let layer = renderer.capture_unclipped(|capture| {
        capture.draw_rect(
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.)),
            Some(Color32::white()),
            None,
        );
        capture.draw_text(
            Vec2::new(20., 20.),
            "Blueprint",
            Color32::white(),
            12.,
            None,
        );
    });
    let viewport = Rect::from_min_max(Vec2::splat(10.), Vec2::splat(90.));
    let ancestor = Rect::from_min_max(Vec2::splat(20.), Vec2::splat(100.));
    renderer.push_clip(ancestor);
    renderer
        .draw_mesh_translated_clipped(&layer, viewport, Vec2::ZERO)
        .unwrap();
    let painted = renderer.into_mesh();
    let clip = intersect_rect(viewport, ancestor);
    assert!(!painted.glyphs.is_empty());
    assert!(
        painted
            .vertices
            .iter()
            .all(|v| v.clip_min == clip.min && v.clip_max == clip.max)
    );
    assert!(
        painted
            .glyphs
            .iter()
            .all(|g| g.clip_min == clip.min && g.clip_max == clip.max)
    );
    assert_eq!(painted.vertices[0].pos, layer.vertices[0].pos);
}

#[test]
fn retained_layer_rejects_reset_atlas_and_invalid_transform_atomically() {
    let mut font = FontAtlas::default();
    let layer = Renderer::new(&mut font, None).capture_unclipped(|capture| {
        capture.draw_text(Vec2::ZERO, "Node", Color32::white(), 12., None);
    });
    assert!(font.set_scale_factor(2.));
    let mut renderer = Renderer::new(&mut font, None);
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.));
    renderer.draw_rect(viewport, Some(Color32::white()), None);
    assert_eq!(
        renderer.draw_mesh_translated_clipped(&layer, viewport, Vec2::ZERO),
        Err(TranslatedMeshError::Atlas(StaleMeshError::FontAtlas))
    );
    let geometry = renderer.capture_unclipped(|capture| {
        capture.draw_image_quad(
            Rect::from_min_max(Vec2::splat(f32::MAX * 0.5), Vec2::splat(f32::MAX)),
            Vec2::ZERO,
            Vec2::splat(1.),
            Color32::white(),
        );
    });
    for delta in [Vec2::splat(f32::NAN), Vec2::splat(f32::MAX)] {
        assert_eq!(
            renderer.draw_mesh_translated_clipped(&geometry, viewport, delta),
            Err(TranslatedMeshError::InvalidTransform)
        );
    }
    let painted = renderer.into_mesh();
    assert_eq!(painted.vertices.len(), 4);
    assert_eq!(painted.indices.len(), 6);
    assert_eq!(painted.draw_ranges.len(), 1);
    assert!(painted.glyphs.is_empty());
}

#[test]
fn retained_layer_rebases_grown_image_atlas_and_rejects_foreign_atlas() {
    let mut font = FontAtlas::default();
    let mut images = UiTextureAtlas::new(8, 8);
    let handle = images.insert_rgba8(2, 2, &[255; 16]);
    let rect = Rect::from_min_max(Vec2::ZERO, Vec2::splat(20.));
    let layer = Renderer::new(&mut font, Some(&images)).capture_unclipped(|capture| {
        let info = capture.image_info(handle).unwrap();
        capture.draw_image_quad(rect, info.uv_min, info.uv_max, Color32::white());
    });
    images.insert_rgba8(16, 16, &[255; 1024]);
    assert_ne!(
        layer.image_mapping,
        Some(images.texture_version().mapping())
    );
    let expected = images.image_info(handle).unwrap();
    let mut renderer = Renderer::new(&mut font, Some(&images));
    renderer
        .draw_mesh_translated_clipped(&layer, rect, Vec2::ZERO)
        .unwrap();
    let painted = renderer.into_mesh();
    assert_eq!(painted.vertices[0].uv, expected.uv_min);
    assert_eq!(
        painted.image_mapping,
        Some(images.texture_version().mapping())
    );

    let foreign = UiTextureAtlas::new(8, 8);
    let mut renderer = Renderer::new(&mut font, Some(&foreign));
    renderer.draw_rect(rect, Some(Color32::white()), None);
    assert_eq!(
        renderer.draw_mesh_translated_clipped(&layer, rect, Vec2::ZERO),
        Err(TranslatedMeshError::Atlas(StaleMeshError::ImageAtlas))
    );
    assert_eq!(renderer.into_mesh().vertices.len(), 4);
}
#[test]
fn full_font_request_selects_distinct_real_weight_glyphs() {
    let mut atlas = FontAtlas::default();
    let mut renderer = Renderer::new(&mut atlas, None);
    let regular = renderer.draw_text_with_request(
        Vec2::ZERO,
        "Login",
        Color32::white(),
        20.,
        None,
        &FontRequest::default().with_weight(crate::FontWeight::REGULAR),
    );
    let semibold = renderer.draw_text_with_request(
        Vec2::ZERO,
        "Login",
        Color32::white(),
        20.,
        None,
        &FontRequest::default().with_weight(crate::FontWeight::SEMIBOLD),
    );
    assert_ne!(regular.glyphs[0].uv_min, semibold.glyphs[0].uv_min);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod uv_streaming_atomic_tests {
    use super::*;
    use crate::font::{FontAtlasLimits, FontLoadError, FontSourceRecoveryFixture};

    #[test]
    fn rejected_layouts_leave_raw_builder_and_merged_tail_range_unchanged() {
        let fixture = FontSourceRecoveryFixture::new("uv-streaming-builder-atomicity");
        let mut foreign_font = FontAtlas::default();
        let foreign = foreign_font.layout_text("BA", 18.0, Vec2::ZERO, None);
        assert_eq!(foreign.error(), None);
        for failure in 0..4 {
            let mut font = FontAtlas::with_manager(fixture.manager.clone());
            let good = font.layout_text("AB", 18.0, Vec2::ZERO, None);
            assert_eq!(good.error(), None);
            assert_eq!(good.glyphs.len(), 2);
            let mut renderer = Renderer::new(&mut font, None);
            renderer.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.0)),
                Some(Color32::white()),
                None,
            );
            renderer.draw_text_layout(&good, Color32::white()).unwrap();
            // 通过现有的消费式 API 读出尚未结束的真实构建器，再将其恢复。
            // 借此绕过 into_mesh 对错误锁存状态的清理。
            let before = std::mem::take(&mut renderer.builder).finish();
            assert!(!before.vertices.is_empty());
            assert_eq!(before.glyphs.len(), 2);
            assert_eq!(
                before.draw_ranges.last().unwrap().kind,
                cell_graphics::UiDrawKind::Glyph
            );
            renderer.builder.append_mesh(&before);
            let checkpoint = format!("{:?}", renderer.builder.checkpoint());
            let mut bad = good.clone();
            let expected_error = match failure {
                0 => {
                    // 头部仍指向目标图集，开头字形有效；
                    // 只有末尾来源取自另一份真实字体源。
                    *bad.glyphs.last_mut().unwrap() = foreign.glyphs[0].clone();
                    Some(FontLoadError::Invalid(
                        "retained glyph font source identity changed",
                    ))
                }
                1 => {
                    bad = foreign.clone();
                    None
                }
                2 => {
                    renderer.font.trim_glyph_cache();
                    renderer
                        .font
                        .set_limits(FontAtlasLimits {
                            max_glyphs: 1,
                            ..renderer.font.limits()
                        })
                        .unwrap();
                    Some(FontLoadError::AtlasCapacity)
                }
                _ => {
                    renderer.font.record_error(FontLoadError::Allocation);
                    Some(FontLoadError::Allocation)
                }
            };
            assert_eq!(
                renderer.draw_text_layout(&bad, Color32::white()),
                Err(StaleMeshError::FontAtlas)
            );
            assert_eq!(format!("{:?}", renderer.builder.checkpoint()), checkpoint);
            assert_eq!(renderer.font.take_error(), expected_error);
            let after = renderer.builder.finish(); // 有意不调用 into_mesh。
            assert_eq!(after.vertices, before.vertices);
            assert_eq!(after.indices, before.indices);
            assert_eq!(after.glyphs, before.glyphs);
            assert_eq!(after.primitives, before.primitives);
            assert_eq!(after.draw_ranges, before.draw_ranges);
            assert_eq!(after.font_mapping, before.font_mapping);
            assert_eq!(after.image_mapping, before.image_mapping);
            assert!(after.paint_images.is_empty());
            assert!(before.paint_images.is_empty());
        }
    }
}

#[test]
fn rejected_captures_expire_after_trim_even_without_any_glyph_quads() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let start = renderer.begin_capture();
    renderer
        .font
        .record_error(crate::FontLoadError::AtlasCapacity);
    let a = renderer.end_capture(start);
    let b = renderer.capture_unclipped(|_| {});
    assert!(a.is_empty() && b.is_empty());
    assert_eq!(font.take_error(), Some(crate::FontLoadError::AtlasCapacity));
    font.trim_glyph_cache();
    let renderer = Renderer::new(&mut font, None);
    assert!(!renderer.mesh_is_reusable(&a));
    assert!(!renderer.mesh_is_reusable(&b));
}

#[test]
fn zoom_lod_tracks_device_density_and_reuses_samples_until_the_next_dpi_change() {
    let mut font = FontAtlas::default();
    font.set_scale_factor(2.);
    let renderer = Renderer::new(&mut font, None);
    assert_eq!(renderer.zoom_text_lod(14.5, 8.), 4.);
    assert_eq!(renderer.zoom_text_lod(14.5, 0.5), 0.5);
    assert!(font.reduce_zoom_quality());
    assert!(!font.reduce_zoom_quality());
    assert_eq!(Renderer::new(&mut font, None).zoom_text_lod(14.5, 8.), 2.);
    font.set_scale_factor(1.);
    assert_eq!(Renderer::new(&mut font, None).zoom_text_lod(14.5, 8.), 8.);
}

#[test]
fn render_clipped_rounded_and_translated_clip_apply_radius_to_matching_geometry_and_glyphs() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let box_rect = Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(110.0, 60.0));
    let inner_clip = Rect::from_min_max(Vec2::new(20.0, 24.0), Vec2::new(60.0, 52.0));

    renderer.render_clipped_rounded(box_rect, 12.0, |r| {
        r.draw_rect(box_rect, Some(Color32::white()), None);
        r.draw_text(Vec2::new(16.0, 28.0), "Clip", Color32::white(), 12.0, None);
        r.push_clip(inner_clip);
        r.draw_rect(inner_clip, Some(Color32::white()), None);
        r.pop_clip();
    });
    assert_eq!(renderer.clip_rect(), None);

    let translated_viewport = Rect::from_min_max(Vec2::new(0.0, 80.0), Vec2::new(80.0, 120.0));
    renderer.render_translated_clipped_rounded(
        translated_viewport,
        40.0,
        Vec2::new(0.0, 80.0),
        |r| {
            r.draw_rect(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(80.0, 40.0)),
                Some(Color32::white()),
                None,
            );
            r.draw_text(Vec2::new(8.0, 8.0), "Scroll", Color32::white(), 12.0, None);
        },
    );

    let mesh = renderer.into_mesh();
    assert!(!mesh.glyphs.is_empty());
    // First rect (vertices 0..4) matches box_rect -> radius 12.
    assert!(mesh.vertices[0..4].iter().all(|v| v.clip_radius == 12.0));
    // Inner tighter clipped rect (vertices 4..8) stays rectangular -> radius 0.
    assert!(mesh.vertices[4..8].iter().all(|v| v.clip_radius == 0.0));
    // Translated rect (vertices 8..12) clamps requested 40.0 to min(80, 40) * 0.5 = 20.0.
    assert!(mesh.vertices[8..12].iter().all(|v| v.clip_radius == 20.0));
    assert!(
        mesh.glyphs
            .iter()
            .filter(|g| g.clip_min == box_rect.min)
            .all(|g| g.clip_radius == 12.0)
    );
    assert!(
        mesh.glyphs
            .iter()
            .filter(|g| g.clip_min == translated_viewport.min)
            .all(|g| g.clip_radius == 20.0)
    );
}

#[test]
fn translated_and_captured_passes_transform_and_clip_surfaces_and_border_beams() {
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    let viewport = Rect::from_min_max(Vec2::new(20.0, 40.0), Vec2::new(320.0, 240.0));
    let delta = Vec2::new(0.0, -75.0);
    let card_rect = Rect::from_min_max(Vec2::new(40.0, 140.0), Vec2::new(240.0, 220.0));

    renderer.render_translated_clipped(viewport, delta, |r| {
        let mut surface = cell_graphics::SurfaceInstance::default();
        surface.rect = [140.0, 180.0, 100.0, 40.0];
        r.draw_surface(surface);
        r.draw_border_beam(
            card_rect,
            CornerRadii::uniform(12.0),
            Color32::from_rgb(76, 145, 255),
            Color32::from_rgb(70, 201, 148),
            2.0,
            0.25,
            0.35,
        );
    });

    let mesh = renderer.into_mesh();
    assert_eq!(mesh.surfaces.len(), 1);
    assert_eq!(mesh.border_beams.len(), 1);
    assert_eq!(mesh.surfaces[0].instance.rect[0], 140.0);
    assert_eq!(mesh.surfaces[0].instance.rect[1], 105.0);
    assert_eq!(
        mesh.surfaces[0].clip_rect,
        Some([20.0, 40.0, 320.0, 240.0])
    );
    assert_eq!(mesh.border_beams[0].rect[0], 140.0);
    assert_eq!(mesh.border_beams[0].rect[1], 105.0);
    assert_eq!(
        mesh.border_beams[0].clip_rect,
        [20.0, 40.0, 320.0, 240.0]
    );

    // Retained capture + draw_mesh_translated_clipped must also preserve and translate border_beams.
    let mut renderer = Renderer::new(&mut font, None);
    let cap = renderer.begin_capture();
    renderer.draw_border_beam(
        card_rect,
        CornerRadii::uniform(12.0),
        Color32::from_rgb(76, 145, 255),
        Color32::from_rgb(70, 201, 148),
        2.0,
        0.25,
        0.35,
    );
    let captured = renderer.end_capture(cap);
    assert_eq!(captured.border_beams.len(), 1);

    renderer
        .draw_mesh_translated_clipped(&captured, viewport, delta)
        .unwrap();
    let replayed = renderer.into_mesh();
    assert_eq!(replayed.border_beams.len(), 1);
    assert_eq!(replayed.border_beams[0].rect[1], 105.0);
    assert_eq!(
        replayed.border_beams[0].clip_rect,
        [20.0, 40.0, 320.0, 240.0]
    );
}
