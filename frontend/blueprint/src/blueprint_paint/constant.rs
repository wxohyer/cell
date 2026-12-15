//! Literal cards keep their output fixed while the value is edited.
use super::{BlueprintPaint, draw_zoomed_text};
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintNode, NodeProperty, NodeTemplate};
use eui::Renderer;
use math::{Color32, Rect, Vec2};

impl BlueprintPaint {
    pub(crate) fn constant_width(template: NodeTemplate) -> Option<f32> {
        use NodeTemplate::*;
        Some(match template {
            Boolean | Integer | Float => 100.,
            Color => 120.,
            Vector | Text | String | Name => 156.,
            _ => return None,
        })
    }

    pub(crate) fn creation_size(template: NodeTemplate) -> [f32; 2] {
        Self::constant_width(template)
            .map(|w| [w, Self::GET_HEIGHT])
            .unwrap_or_else(|| template.default_size_array())
    }

    pub(crate) fn constant_size(node: &BlueprintNode) -> Option<Vec2> {
        let width = Self::constant_width(node.template)?;
        let extra = if Self::constant_name(node).is_some() {
            80.
        } else {
            0.
        };
        Some(Vec2::new(
            (width + extra).min(node.size.x),
            Self::GET_HEIGHT,
        ))
    }

    fn constant_name(node: &BlueprintNode) -> Option<&str> {
        node.title
            .lines()
            .next()
            .filter(|s| !s.trim().is_empty() && *s != node.template.title())
    }

    pub(super) fn constant_field(node: &BlueprintNode, rect: Rect, scale: f32) -> Rect {
        let named = Self::constant_name(node).is_some();
        let right = rect.max.x - 10. * scale;
        let left = if named {
            rect.min.x + rect.width() * 0.5
        } else {
            rect.min.x + 6. * scale
        };
        let center = (left + right) * 0.5;
        let (left, right) = if node.template == NodeTemplate::Boolean {
            (center - 21. * scale, center + 21. * scale)
        } else {
            (left, right)
        };
        Rect::from_min_max(
            Vec2::new(left, rect.min.y + 2. * scale),
            Vec2::new(right, rect.max.y - 2. * scale),
        )
    }

    pub(super) fn constant_glow(
        colors: CanvasColors,
        r: &mut Renderer<'_>,
        rect: Rect,
        scale: f32,
    ) {
        r.draw_rounded_rect_with_shadow(
            rect,
            5. * scale,
            None,
            None,
            Some(eui::Shadow {
                offset: Vec2::ZERO,
                spread: scale,
                blur: 7. * scale,
                color: colors.palette.accent.with_alpha(85),
            }),
        );
    }

    pub(super) fn draw_constant(
        colors: CanvasColors,
        r: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        scale: f32,
        preview: Option<&str>,
    ) {
        let field = Self::constant_field(node, rect, scale);
        let ink = if node.enabled {
            colors.palette.text
        } else {
            colors.palette.muted
        };
        let value_ink = if Self::constant_name(node).is_some() {
            colors.palette.muted
        } else {
            ink
        };
        if let Some(name) = Self::constant_name(node)
            && preview.is_none()
        {
            text(
                r,
                name,
                rect.min.x + 10. * scale,
                rect.min.y + 6. * scale,
                rect.width() * 0.5 - 12. * scale,
                ink,
                scale,
            );
        }
        if preview.is_some() {
            r.draw_rect(
                field,
                Some(if node.enabled {
                    colors.palette.surface
                } else {
                    colors.palette.field
                }),
                None,
            );
        }
        let top = rect.min.y + 6. * scale;
        match &node.property {
            NodeProperty::Boolean(value) => {
                Self::draw_boolean_switch(
                    colors,
                    r,
                    field,
                    scale,
                    preview.and_then(|s| s.parse().ok()).unwrap_or(*value),
                    false,
                    false,
                );
            }
            NodeProperty::Color(rgba) => {
                let hex = editor_ui_shared::color_editor::format_hex(
                    rgba.map(|v| (v.clamp(0., 1.) * 255.).round() as u8),
                );
                let inset = crate::node_color_preview::paint(r, node, field, scale);
                text(
                    r,
                    &hex[1..],
                    field.min.x + inset,
                    top,
                    field.width() - inset,
                    value_ink,
                    scale,
                );
            }
            NodeProperty::Vector(values) => {
                let w = field.width() / 3.;
                for (i, (axis, color)) in [("X", 0xFF737D), ("Y", 0x69DF90), ("Z", 0x69B6FF)]
                    .into_iter()
                    .enumerate()
                {
                    let x = field.min.x + w * i as f32;
                    let color =
                        Color32::from_rgb((color >> 16) as u8, (color >> 8) as u8, color as u8);
                    draw_zoomed_text(
                        r,
                        Vec2::new(x + 2. * scale, top),
                        axis,
                        color,
                        13.,
                        scale,
                        None,
                    );
                    text(
                        r,
                        &values[i].to_string(),
                        x + 13. * scale,
                        top,
                        w - 14. * scale,
                        value_ink,
                        scale,
                    );
                }
            }
            prop => {
                let formatted;
                let label = if let Some(label) = preview {
                    label
                } else if let NodeProperty::Text(s) = prop {
                    s
                } else {
                    formatted = prop.display_value();
                    &formatted
                };
                text(r, label, field.min.x, top, field.width(), value_ink, scale);
            }
        }
    }
}

fn text(r: &mut Renderer<'_>, label: &str, x: f32, y: f32, width: f32, color: Color32, scale: f32) {
    if width <= 0. {
        return;
    }
    let mut s = label
        .chars()
        .take(64)
        .take_while(|c| !matches!(c, '\n' | '\r'))
        .collect::<String>();
    let mut truncated = s.len() != label.len();
    if s.is_empty() && !truncated {
        s.push_str("\"\"");
    }
    loop {
        if truncated {
            s.push('…');
        }
        let w = r.layout_text(&s, 13., Vec2::ZERO, None).bounds.width() * scale;
        if w <= width {
            draw_zoomed_text(
                r,
                Vec2::new(x + (width - w) * 0.5, y),
                &s,
                color,
                13.,
                scale,
                Some(width),
            );
            return;
        }
        if truncated {
            s.pop();
        }
        if s.pop().is_none() {
            return;
        }
        truncated = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::BlueprintEditor;

    #[test]
    fn constant_mesh_value_and_output_use_one_compact_rect_at_every_zoom() {
        use NodeTemplate::*;
        let mut graph = BlueprintEditor::new();
        let mut font = eui::FontAtlas::default();
        let origin = Vec2::new(30., 50.);
        for template in [Integer, Float, Boolean, String, Text, Name, Color, Vector] {
            let id = graph.add_node(template, Vec2::new(40., 30.));
            let node = graph.node(id).unwrap();
            assert!(!BlueprintPaint::has_standard_header(node));
            let size = BlueprintPaint::compact_size(node).unwrap();
            assert_eq!(size.y, 28.);
            for scale in [0.5, 1., 1.892, 3.] {
                let min = origin + node.position * scale;
                let rect = Rect::from_min_max(min, min + size * scale);
                assert_eq!(
                    BlueprintPaint::node_corner_radius(node, rect, scale),
                    5. * scale
                );
                let field = BlueprintPaint::value_rect(node, node.position, origin, scale).unwrap();
                assert!(field.min.x > min.x && field.max.x < rect.max.x);
                assert!(field.min.y > min.y && field.max.y < rect.max.y);
                let pin =
                    BlueprintPaint::pin_screen_position(node, node.position, 0, origin, scale)
                        .unwrap();
                assert!((pin - Vec2::new(rect.max.x, min.y + 14. * scale)).length() < 0.001);
                let mut r = Renderer::new(&mut font, None);
                BlueprintPaint::draw_node(
                    &mut r,
                    &graph,
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(1024.)),
                    node,
                    true,
                    node.position,
                    (origin, scale),
                );
                let mesh = r.into_mesh();
                let color = CanvasColors::default().pin(node.pin(0).unwrap().data_type);
                let ring: Vec<_> = mesh
                    .vertices
                    .iter()
                    .filter(|v| {
                        v.mode == -2. && v.color == color && (v.data[0] - 5.5 * scale).abs() < 0.001
                    })
                    .collect();
                assert_eq!(ring.len(), 4, "{template:?}");
                let center = ring.iter().fold(Vec2::ZERO, |sum, v| sum + v.pos) * 0.25;
                assert!((center - pin).length() < 0.001);
            }
        }
    }

    #[test]
    fn named_constant_keeps_title_and_edit_target_separate_and_output_stable() {
        let mut graph = BlueprintEditor::new();
        let id = graph.add_node(NodeTemplate::Float, Vec2::ZERO);
        let snapshot = crate::geometry_snapshot::GeometrySnapshot::capture(&graph).unwrap();
        graph.node_mut(id).unwrap().property = NodeProperty::Float(3.5);
        assert!(snapshot.matches(&graph));
        let node = graph.node_mut(id).unwrap();
        node.title = "Gravity".into();
        node.property = NodeProperty::Float(9.81);
        let size = BlueprintPaint::compact_size(node).unwrap();
        let pin = BlueprintPaint::pin_offset(node, 0);
        let field = BlueprintPaint::value_rect(node, Vec2::ZERO, Vec2::ZERO, 1.).unwrap();
        assert!(field.min.x >= size.x * 0.5);
        node.property = NodeProperty::Float(-0.00000123);
        assert_eq!(pin, BlueprintPaint::pin_offset(node, 0));
        assert_eq!(BlueprintPaint::constant_name(node), Some("Gravity"));
        assert!(!snapshot.matches(&graph));
    }
}
