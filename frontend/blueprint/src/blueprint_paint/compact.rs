//! Compact data operators and assignment cards. Geometry remains a view concern.
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintNode, CompareMode, NodeProperty, NodeTemplate};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Rect, Vec2};

use super::{BlueprintPaint, draw_zoomed_text};

impl BlueprintPaint {
    pub(super) const GET_HEIGHT: f32 = 28.0;
    pub(super) const SET_DATA_Y: f32 = 46.0;

    pub(crate) fn variable_data_offset(template: NodeTemplate) -> Vec2 {
        if matches!(
            template,
            NodeTemplate::GetVariable | NodeTemplate::GetLocal | NodeTemplate::GetBinding
        ) {
            Vec2::new(template.default_size_array()[0], Self::GET_HEIGHT * 0.5)
        } else {
            Vec2::new(0., Self::SET_DATA_Y)
        }
    }

    pub(crate) fn is_get(node: &BlueprintNode) -> bool {
        matches!(
            node.template,
            NodeTemplate::GetVariable | NodeTemplate::GetLocal | NodeTemplate::GetBinding
        )
    }

    fn get_name<'a>(node: &'a BlueprintNode, title: Option<&'a str>) -> &'a str {
        let name = title
            .and_then(|s| s.strip_prefix("Get "))
            .unwrap_or(&node.title);
        name.lines().next().unwrap_or_default()
    }

    fn get_width(label: &str, max_width: f32) -> f32 {
        (eui::widgets::widget::estimate_text_size(label, 13.).x + 40.)
            .ceil()
            .max(76.)
            .min(max_width)
    }

    // A compact Get is right-aligned inside the authored node. Center the
    // visible capsule on a blank-canvas drop without moving its pin on rename.
    pub(crate) fn variable_drop_origin(template: NodeTemplate, label: &str, point: Vec2) -> Vec2 {
        if !matches!(
            template,
            NodeTemplate::GetVariable | NodeTemplate::GetLocal | NodeTemplate::GetBinding
        ) {
            return point;
        }
        let pin = Self::variable_data_offset(template);
        let width = Self::get_width(label.lines().next().unwrap_or_default(), pin.x);
        point - pin + Vec2::new(width * 0.5, 0.)
    }

    // The output is the stable anchor. Renaming a variable only changes the
    // left edge, so retained wires and hit testing never need a font atlas.
    pub(crate) fn get_rect(
        node: &BlueprintNode,
        title: Option<&str>,
        min: Vec2,
        scale: f32,
    ) -> Rect {
        let right = min.x + node.size.x * scale;
        let label = Self::get_name(node, title);
        let width = Self::get_width(label, node.size.x);
        Rect::from_min_max(
            Vec2::new(right - width * scale, min.y),
            Vec2::new(right, min.y + Self::GET_HEIGHT * scale),
        )
    }

    pub(super) fn draw_get(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        title: Option<&str>,
        selected: bool,
        scale: f32,
    ) {
        let stroke = if selected {
            colors.palette.accent
        } else if node.enabled {
            colors.outline()
        } else {
            colors.palette.border
        };
        renderer.draw_rounded_rect_with_shadow(
            rect,
            Self::node_corner_radius(node, rect, scale),
            Some(if node.enabled {
                colors.palette.surface
            } else {
                colors.palette.field
            }),
            Some(StrokeStyle::new(
                stroke,
                if selected { 2. * scale } else { scale },
            )),
            Some(Shadow {
                offset: Vec2::new(0., 2.) * scale,
                spread: 0.,
                blur: 5. * scale,
                color: colors.shadow(88),
            }),
        );
        if node.template == NodeTemplate::GetBinding {
            let dot_r = 3.5 * scale;
            let dot_center = Vec2::new(rect.min.x + 11. * scale, (rect.min.y + rect.max.y) * 0.5);
            renderer.draw_circle(
                dot_center,
                dot_r,
                Some(colors.pin(blueprint_editor::PinType::Object)),
                None,
            );
        }
        let name = Self::get_name(node, title);
        let available = (rect.width() / scale - if node.template == NodeTemplate::GetBinding { 38. } else { 30. }).max(1.);
        let measure = |r: &mut Renderer<'_>, text: &str| {
            r.layout_text(text, 13., Vec2::ZERO, None).bounds.width()
        };
        let mut short;
        let label = if measure(renderer, name) > available {
            short = name.chars().take(64).collect::<String>();
            loop {
                short.push('…');
                if measure(renderer, &short) <= available || short == "…" {
                    break;
                }
                short.pop();
                short.pop();
            }
            short.as_str()
        } else {
            name
        };
        let x =
            ((rect.width() - measure(renderer, label) * scale) * 0.5 - 3. * scale).max(8. * scale);
        draw_zoomed_text(
            renderer,
            rect.min + Vec2::new(x, 6. * scale),
            label,
            if node.enabled {
                colors.palette.text
            } else {
                colors.palette.muted
            },
            13.,
            scale,
            Some(available * scale),
        );
    }

    pub(crate) fn is_set(node: &BlueprintNode) -> bool {
        matches!(
            node.template,
            NodeTemplate::SetVariable | NodeTemplate::SetLocal
        )
    }

    fn operator(node: &BlueprintNode) -> Option<&'static str> {
        Some(match node.template {
            NodeTemplate::Add => "+",
            NodeTemplate::Subtract => "−",
            NodeTemplate::Multiply => "×",
            NodeTemplate::Divide => "÷",
            NodeTemplate::Not => "NOT",
            NodeTemplate::Compare => match node.property {
                NodeProperty::Comparison(CompareMode::Equal) => "=",
                NodeProperty::Comparison(CompareMode::NotEqual) => "≠",
                NodeProperty::Comparison(CompareMode::Less) => "<",
                NodeProperty::Comparison(CompareMode::LessEqual) => "≤",
                NodeProperty::Comparison(CompareMode::Greater) => ">",
                NodeProperty::Comparison(CompareMode::GreaterEqual) => "≥",
                _ => return None,
            },
            _ => return None,
        })
    }

    pub(crate) fn compact_size(node: &BlueprintNode) -> Option<Vec2> {
        if let Some(size) = Self::constant_size(node) {
            return Some(size);
        }
        if Self::is_set(node) {
            return Some(Vec2::new(node.size.x.min(174.), 62.));
        }
        Self::operator(node)?;
        Some(if node.template == NodeTemplate::Not {
            Vec2::new(90., 40.)
        } else {
            Vec2::new(120., 60.)
        })
    }

    pub(super) fn draw_compact(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        title: Option<&str>,
        selected: bool,
        scale: f32,
    ) {
        let rim = if selected {
            colors.palette.accent
        } else if node.enabled {
            colors.outline()
        } else {
            colors.palette.border
        };
        let ink = if node.enabled {
            colors.palette.text
        } else {
            colors.palette.muted
        };
        let set = Self::is_set(node);
        if selected && Self::constant_width(node.template).is_some() {
            Self::constant_glow(colors, renderer, rect, scale);
        }
        renderer.draw_rounded_rect_with_shadow(
            rect,
            Self::node_corner_radius(node, rect, scale),
            Some(if node.enabled {
                colors.palette.surface
            } else {
                colors.palette.field
            }),
            Some(StrokeStyle::new(
                rim,
                if selected { 2. } else { 1. } * scale,
            )),
            Some(Shadow {
                offset: Vec2::new(0., 2.) * scale,
                spread: 0.,
                blur: 5. * scale,
                color: colors.shadow(88),
            }),
        );
        if Self::constant_size(node).is_some() {
            Self::draw_constant(colors, renderer, node, rect, scale, None);
            return;
        }
        if set {
            let name = title
                .and_then(|s| s.strip_prefix("Set "))
                .unwrap_or(&node.title);
            draw_zoomed_text(
                renderer,
                rect.min + Vec2::new(18., 9.) * scale,
                "SET",
                if node.enabled {
                    colors.palette.accent
                } else {
                    ink
                },
                11.,
                scale,
                None,
            );
            draw_zoomed_text(
                renderer,
                rect.min + Vec2::new(48., 8.) * scale,
                name,
                ink,
                13.,
                scale,
                Some((rect.width() - 65. * scale).max(1.)),
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    rect.min + Vec2::new(12., 30.) * scale,
                    Vec2::new(rect.max.x - 12. * scale, rect.min.y + 31. * scale),
                ),
                Some(colors.palette.border),
                None,
            );
            if let Some(pin) = node.pin(1) {
                draw_zoomed_text(
                    renderer,
                    rect.min + Vec2::new(14., 39.) * scale,
                    pin.data_type.label(),
                    colors.palette.muted,
                    12.,
                    scale,
                    Some(rect.width() - 28. * scale),
                );
            }
        } else if let Some(op) = Self::operator(node) {
            let custom = node.title != node.template.title();
            let font = if op == "NOT" || custom { 13. } else { 23. };
            let measured = renderer
                .layout_text(op, font, Vec2::ZERO, None)
                .bounds
                .size();
            let center = (rect.min + rect.max) * 0.5;
            draw_zoomed_text(
                renderer,
                center - (measured * 0.5 + Vec2::new(0., if custom { 8. } else { 0. })) * scale,
                op,
                ink,
                font,
                scale,
                None,
            );
            if custom {
                draw_zoomed_text(
                    renderer,
                    Vec2::new(rect.min.x + 13. * scale, center.y),
                    &node.title,
                    ink,
                    11.,
                    scale,
                    Some(rect.width() - 26. * scale),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{NodeHeader, template_color};
    use super::*;
    use blueprint_editor::{BlueprintEditor, PinDirection};

    #[test]
    fn variable_get_capsules_share_the_output_anchor_across_renames_and_zoom() {
        for template in [
            NodeTemplate::GetVariable,
            NodeTemplate::GetLocal,
            NodeTemplate::GetBinding,
        ] {
            let mut document = BlueprintEditor::new();
            let id = document.add_node(template, Vec2::new(30., 10.));
            // A bound Get receives its data output from the declaration signature.
            document.node_mut(id).unwrap().dynamic_pins = NodeTemplate::Float.pins().to_vec();
            let node = document.node(id).unwrap();
            let mut font = eui::FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_node_with_header(
                Default::default(),
                &mut renderer,
                &document,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(800.)),
                node,
                true,
                node.position,
                (Vec2::ZERO, 1.),
                NodeHeader {
                    title: Some("Get 速度"),
                    icon: None,
                },
            );
            let mesh = renderer.into_mesh();
            assert!(
                mesh.vertices
                    .iter()
                    .any(|v| v.color == eui::Theme::dark().palette.accent)
            );
            assert!(
                !mesh
                    .vertices
                    .iter()
                    .any(|v| v.color == template_color(template, true))
            );
            assert_eq!(BlueprintPaint::get_name(node, Some("Get 速度")), "速度");
            for scale in [0.5, 1., 2.] {
                let bounds =
                    |name| BlueprintPaint::get_rect(node, Some(name), node.position * scale, scale);
                let short = bounds("Get X");
                let long = bounds("Get HorizontalSpeed");
                assert!(short.width() < long.width());
                assert_eq!(short.max, long.max);
                assert_eq!(short.height(), 28. * scale);
                let output =
                    BlueprintPaint::pin_screen_position(node, node.position, 0, Vec2::ZERO, scale)
                        .unwrap();
                assert_eq!(output, Vec2::new(short.max.x, short.min.y + 14. * scale));
            }
        }
    }

    #[test]
    fn get_grab_decoration_tracks_the_visible_capsule_during_drag() {
        let mut font = eui::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        for template in [NodeTemplate::GetVariable, NodeTemplate::GetLocal] {
            let mut graph = BlueprintEditor::new();
            let id = graph.add_node(template, Vec2::ZERO);
            let node = graph.node(id).unwrap();
            let origin = Vec2::new(-45., 53.);
            let position = Vec2::new(120., 45.);
            for (title, scale) in [("Get a", 1.892), ("Get HorizontalSpeed", 0.75)] {
                let mut decoration = None;
                BlueprintPaint::draw_node_with_pin_state_layers(
                    Default::default(),
                    &mut renderer,
                    &Default::default(),
                    Rect::from_min_max(Vec2::ZERO, Vec2::splat(1200.)),
                    node,
                    true,
                    position,
                    (origin, scale),
                    NodeHeader {
                        title: Some(title),
                        icon: None,
                    },
                    None,
                    None,
                    |_, rect| decoration = Some(rect),
                );
                let visible =
                    BlueprintPaint::get_rect(node, Some(title), origin + position * scale, scale);
                assert_eq!(decoration, Some(visible));
                assert_eq!(
                    BlueprintPaint::node_corner_radius(node, visible, scale),
                    visible.height() * 0.5
                );
            }
        }
    }

    #[test]
    fn compact_operators_and_assignments_share_pin_geometry() {
        let mut graph = BlueprintEditor::new();
        for t in [
            NodeTemplate::Add,
            NodeTemplate::Subtract,
            NodeTemplate::Multiply,
            NodeTemplate::Divide,
            NodeTemplate::Compare,
            NodeTemplate::Not,
            NodeTemplate::SetVariable,
            NodeTemplate::SetLocal,
        ] {
            let id = graph.add_node(t, Vec2::new(50., 60.));
            let n = graph.node_mut(id).unwrap();
            if BlueprintPaint::is_set(n) {
                n.dynamic_pins = NodeTemplate::Delay.pins().to_vec();
                n.dynamic_pins.push(NodeTemplate::Float.pins()[0].clone());
            }
            let size = BlueprintPaint::compact_size(n).unwrap();
            for i in 0..n.pin_count() {
                let p = BlueprintPaint::pin_offset(n, i).unwrap();
                assert_eq!(
                    p.x,
                    if n.pin(i).unwrap().direction == PinDirection::Output {
                        size.x
                    } else {
                        0.
                    }
                );
                assert!(p.y >= 12. && p.y <= size.y - 12.);
            }
            if t == NodeTemplate::Compare {
                n.property = NodeProperty::Comparison(CompareMode::GreaterEqual);
                assert_eq!(BlueprintPaint::operator(n), Some("≥"));
            }
        }
    }
}
