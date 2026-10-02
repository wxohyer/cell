//! Bounded color swatches for the existing Color constant, including alpha zero.
use blueprint_editor::{BlueprintNode, NodeProperty};
use eui::Renderer;
use math::{Color32, Rect, Vec2};

pub(super) fn paint(
    renderer: &mut Renderer<'_>,
    node: &BlueprintNode,
    pill: Rect,
    scale: f32,
) -> f32 {
    let NodeProperty::Color(rgba) = node.property else {
        return 0.;
    };
    let min = pill.min + Vec2::splat(4. * scale);
    let size = 16. * scale;
    let cell = size / 4.;
    for row in 0..4 {
        for column in 0..4 {
            let from = min + Vec2::new(column as f32 * cell, row as f32 * cell);
            let color = if (row + column) % 2 == 0 {
                Color32::from_rgb(200, 200, 200)
            } else {
                Color32::from_rgb(112, 112, 112)
            };
            renderer.draw_rect(
                Rect::from_min_max(from, from + Vec2::splat(cell)),
                Some(color),
                None,
            );
        }
    }
    renderer.draw_rect(
        Rect::from_min_max(min, min + Vec2::splat(size)),
        Some(editor_ui_shared::color_editor::normalized_to_color32(rgba)),
        None,
    );
    20. * scale
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fully_transparent_color_still_has_a_bounded_visible_checkerboard() {
        let mut document = blueprint_editor::BlueprintEditor::new();
        let id = document.add_node(blueprint_editor::NodeTemplate::Color, Vec2::ZERO);
        document.node_mut(id).unwrap().property = NodeProperty::Color([1., 0., 0., 0.]);
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        assert_eq!(
            paint(
                &mut renderer,
                document.node(id).unwrap(),
                Rect::from_min_max(Vec2::ZERO, Vec2::new(100., 24.)),
                1.
            ),
            20.
        );
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(200, 200, 200))
        );
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.color == Color32::from_rgb(112, 112, 112))
        );
        assert!(
            mesh.vertices.len() <= 68,
            "16 checker cells and at most one color quad"
        );
        assert!(
            mesh.vertices
                .iter()
                .all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())
        );
    }
}
