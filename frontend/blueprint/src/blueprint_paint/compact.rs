//! Compact data operators and assignment cards. Geometry remains a view concern.
use super::*;
use blueprint_editor::{CompareMode, NodeProperty};

impl BlueprintPaint {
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
        renderer: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        title: Option<&str>,
        selected: bool,
        scale: f32,
    ) {
        let rim = if selected {
            Color32::from_rgb(81, 202, 237)
        } else if node.enabled {
            Color32::from_rgb(73, 91, 107)
        } else {
            Color32::from_rgb(65, 69, 75)
        };
        let ink = if node.enabled {
            Color32::from_rgb(228, 238, 245)
        } else {
            Color32::from_rgb(135, 143, 154)
        };
        let set = Self::is_set(node);
        renderer.draw_rounded_rect_with_shadow(
            rect,
            if set { 9. } else { 12. } * scale,
            Some(if node.enabled {
                Color32::from_rgb(25, 33, 43)
            } else {
                Color32::from_rgb(31, 32, 36)
            }),
            Some(StrokeStyle::new(
                rim,
                if selected { 2. } else { 1. } * scale,
            )),
            Some(Shadow {
                offset: Vec2::new(0., 2.) * scale,
                spread: 0.,
                blur: 5. * scale,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 88),
            }),
        );
        if set {
            let name = title
                .and_then(|s| s.strip_prefix("Set "))
                .unwrap_or(&node.title);
            draw_zoomed_text(
                renderer,
                rect.min + Vec2::new(18., 9.) * scale,
                "SET",
                if node.enabled {
                    Color32::from_rgb(131, 189, 209)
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
                Some(Color32::from_rgb(48, 61, 75)),
                None,
            );
            if let Some(pin) = node.pin(1) {
                draw_zoomed_text(
                    renderer,
                    rect.min + Vec2::new(14., 39.) * scale,
                    pin.data_type.label(),
                    Color32::from_rgb(157, 174, 190),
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
    use super::*;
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
