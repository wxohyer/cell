use super::*;
use blueprint_editor::{BlueprintEditor, NodeTemplate, PinType};
use math::Rect;

#[test]
fn analytic_data_pin_keeps_its_hit_center_radius_color_and_stroke_at_every_zoom() {
    let mut document = BlueprintEditor::new();
    let id = document.add_node(NodeTemplate::PrintString, Vec2::new(12., 34.));
    let node = document.node(id).unwrap();
    let mut font = eui::FontAtlas::default();
    for scale in [0.16, 1., 2.] {
        let origin = Vec2::new(23., 41.);
        let mut r = Renderer::new(&mut font, None);
        BlueprintPaint::draw_node(
            &mut r,
            &document,
            Rect::from_min_max(Vec2::splat(-1000.), Vec2::splat(2000.)),
            node,
            false,
            node.position,
            (origin, scale),
        );
        let mesh = r.into_mesh();
        let outline: Vec<_> = mesh
            .vertices
            .iter()
            .filter(|v| v.color == pin_color(PinType::String) && v.mode == -2.)
            .collect();
        assert_eq!(outline.len(), 4, "one analytic outline quad per data pin");
        let center = outline.iter().fold(Vec2::ZERO, |sum, v| sum + v.pos) * 0.25;
        assert!(
            (center
                - BlueprintPaint::pin_screen_position(node, node.position, 1, origin, scale)
                    .unwrap())
            .length()
                < 0.0001
        );
        for v in outline {
            for (actual, expected) in
                v.data
                    .into_iter()
                    .zip([5.5 * scale, 5.5 * scale, 5.5 * scale, 2.3 * scale])
            {
                assert!((actual - expected).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn selected_node_has_distinct_perimeter_and_inset_header() {
    let mut document = BlueprintEditor::new();
    let id = document.add_node(NodeTemplate::PrintString, Vec2::new(12., 34.));
    let node = document.node(id).unwrap();
    let mut font = eui::FontAtlas::default();
    let normal_perimeter = crate::blueprint_theme::CanvasColors::default().outline();
    let selected_perimeter = eui::Theme::dark().palette.accent;
    let mut has_normal_perimeter = [false, false];
    let mut has_selected_perimeter = [false, false];
    for (index, selected) in [false, true].into_iter().enumerate() {
        let mut renderer = Renderer::new(&mut font, None);
        BlueprintPaint::draw_node(
            &mut renderer,
            &document,
            Rect::from_min_max(Vec2::splat(-1000.), Vec2::splat(2000.)),
            node,
            selected,
            node.position,
            (Vec2::new(23., 41.), 1.),
        );
        let mesh = renderer.into_mesh();
        let header = mesh
            .vertices
            .iter()
            .find(|v| v.color == template_color(node.template, node.enabled))
            .unwrap();
        let half = Vec2::new(header.data[0], header.data[1]);
        let fill_min = header.pos - header.uv - half;
        let node_min = Vec2::new(23., 41.) + node.position;
        let inset = if selected { 1.0 } else { 0.6 };
        assert!((fill_min - node_min - Vec2::splat(inset)).length() < 0.001);
        assert!((half.x * 2.0 - (node.size.x - 2.0 * inset)).abs() < 0.001);
        has_normal_perimeter[index] = mesh.vertices.iter().any(|vertex| {
            (vertex.mode == -2. || vertex.mode == cell_graphics::EFFECT_ROUNDED_STROKE_MODE)
                && vertex.color == normal_perimeter
        });
        has_selected_perimeter[index] = mesh.vertices.iter().any(|vertex| {
            (vertex.mode == -2. || vertex.mode == cell_graphics::EFFECT_ROUNDED_STROKE_MODE)
                && vertex.color == selected_perimeter
        });
    }
    assert!(has_normal_perimeter[0]);
    assert!(!has_selected_perimeter[0]);
    assert!(!has_normal_perimeter[1]);
    assert!(has_selected_perimeter[1]);
}

#[test]
fn skipped_pin_redraw_preserves_the_marker_and_leaves_the_label_in_place() {
    use std::collections::BTreeSet;

    let mut document = BlueprintEditor::new();
    let id = document.add_node(NodeTemplate::PrintString, Vec2::new(12., 34.));
    let node = document.node(id).unwrap();
    let mut font = eui::FontAtlas::default();
    let connected = BTreeSet::new();
    let skip = BTreeSet::from([(id, 1)]);
    let transform = (Vec2::new(23., 41.), 1.25);
    let mut draw = |viewport, omit: bool, marker_only: bool| {
        let mut renderer = Renderer::new(&mut font, None);
        if marker_only {
            BlueprintPaint::draw_pin_with_pin_state(
                &mut renderer,
                &connected,
                viewport,
                node,
                node.position,
                transform,
                1,
            );
        } else {
            BlueprintPaint::draw_node_with_pin_state_and_header_skipping(
                Default::default(),
                &mut renderer,
                &connected,
                viewport,
                node,
                false,
                node.position,
                transform,
                NodeHeader::default(),
                omit.then_some(&skip),
            );
        }
        renderer.into_mesh().vertices
    };
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::splat(900.));
    let mut full = draw(viewport, false, false);
    let retained = draw(viewport, true, false);
    let marker = draw(viewport, false, true);
    assert!(!marker.is_empty());
    let start = full
        .windows(marker.len())
        .position(|part| part == marker.as_slice())
        .unwrap();
    full.drain(start..start + marker.len());
    assert_eq!(full, retained);

    let outside = Rect::from_min_max(Vec2::splat(-900.), Vec2::splat(-500.));
    assert!(draw(outside, false, false).is_empty());
    assert!(draw(outside, false, true).is_empty());
}
