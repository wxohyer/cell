//! UE-style blueprint shape layer.
//!
//! Node geometry and data-type visuals live here so the editor model remains
//! renderer-independent and another theme can replace this layer later.

use editor::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, NodeId, NodeTemplate, PinDirection,
    PinType,
};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

const HEADER_HEIGHT: f32 = 36.0;
const PIN_TOP: f32 = 58.0;
const PIN_GAP: f32 = 28.0;

pub struct BlueprintShapeLayer;

impl BlueprintShapeLayer {
    pub fn pin_canvas_position(node: &BlueprintNode, pin_index: usize) -> Option<Vec2> {
        let pin = node.pin(pin_index)?;
        let directional_index = node
            .pins()
            .into_iter()
            .take(pin_index)
            .filter(|candidate| candidate.direction == pin.direction)
            .count() as f32;
        let x = match pin.direction {
            PinDirection::Input => node.position.x,
            PinDirection::Output => node.position.x + node.size.x,
        };
        Some(Vec2::new(
            x,
            node.position.y + PIN_TOP + directional_index * PIN_GAP,
        ))
    }

    pub fn pin_screen_position(
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        pin_index: usize,
    ) -> Option<Vec2> {
        Self::pin_canvas_position(node, pin_index)
            .map(|point| editor.view.canvas_to_screen(point, viewport.min))
    }

    pub fn draw_connection(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        connection: &BlueprintConnection,
    ) {
        let Some(from_node) = editor.node(connection.from_node) else {
            return;
        };
        let Some(to_node) = editor.node(connection.to_node) else {
            return;
        };
        let Some(start) =
            Self::pin_screen_position(editor, viewport, from_node, connection.from_pin)
        else {
            return;
        };
        let Some(end) = Self::pin_screen_position(editor, viewport, to_node, connection.to_pin)
        else {
            return;
        };
        Self::draw_wire(renderer, start, end, connection.data_type, 1.0);
    }

    pub fn draw_wire(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
    ) {
        let distance = (end.x - start.x).abs().max(90.0) * 0.52;
        let c1 = Vec2::new(start.x + distance, start.y);
        let c2 = Vec2::new(end.x - distance, end.y);
        let mut points = Vec::with_capacity(25);
        for index in 0..=24 {
            let t = index as f32 / 24.0;
            let u = 1.0 - t;
            points.push(
                start * (u * u * u)
                    + c1 * (3.0 * u * u * t)
                    + c2 * (3.0 * u * t * t)
                    + end * (t * t * t),
            );
        }
        let base = pin_color(data_type);
        let alpha = (base.a() as f32 * opacity.clamp(0.0, 1.0)) as u8;
        renderer.draw_polyline(
            &points,
            StrokeStyle::new(base.with_alpha(alpha), 2.25),
            false,
        );
    }

    pub fn draw_node(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
    ) {
        let min = editor.view.canvas_to_screen(node.position, viewport.min);
        let size = node.size * editor.view.zoom;
        let rect = Rect::from_min_max(min, min + size);
        if rect.max.x < viewport.min.x
            || rect.max.y < viewport.min.y
            || rect.min.x > viewport.max.x
            || rect.min.y > viewport.max.y
        {
            return;
        }

        let selected_color = Color32::from_rgb(63, 178, 255);
        let stroke_color = if selected {
            selected_color
        } else if !node.enabled {
            Color32::from_rgb(78, 82, 90)
        } else {
            Color32::from_rgb(58, 64, 74)
        };
        renderer.draw_rounded_rect_with_shadow(
            rect,
            7.0 * editor.view.zoom,
            Some(if node.enabled {
                Color32::from_rgb(25, 28, 34)
            } else {
                Color32::from_rgb(30, 30, 31)
            }),
            Some(StrokeStyle::new(
                stroke_color,
                if selected { 2.2 } else { 1.2 },
            )),
            Some(Shadow {
                offset: Vec2::new(0.0, 5.0),
                spread: 1.0,
                blur: if selected { 15.0 } else { 9.0 },
                color: if selected {
                    Color32::from_rgba_unmultiplied(35, 142, 235, 88)
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 120)
                },
            }),
        );

        let header = Rect::from_min_max(
            rect.min,
            Vec2::new(rect.max.x, rect.min.y + HEADER_HEIGHT * editor.view.zoom),
        );
        renderer.draw_rounded_rect(
            header,
            7.0 * editor.view.zoom,
            Some(template_color(node.template, node.enabled)),
            None,
        );
        // Flatten the header's bottom corners while preserving the top radius.
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(header.min.x, header.max.y - 8.0 * editor.view.zoom),
                header.max,
            ),
            Some(template_color(node.template, node.enabled)),
            None,
        );

        let title_size = (14.5 * editor.view.zoom).clamp(10.0, 19.0);
        renderer.draw_text(
            Vec2::new(
                rect.min.x + 13.0 * editor.view.zoom,
                rect.min.y + 9.0 * editor.view.zoom,
            ),
            &node.title,
            if node.enabled {
                Color32::from_rgb(242, 246, 252)
            } else {
                Color32::from_rgb(156, 160, 168)
            },
            title_size,
            Some(rect.width() - 26.0 * editor.view.zoom),
        );

        if !matches!(
            node.property,
            editor::NodeProperty::None | editor::NodeProperty::PrintString(_)
        ) {
            let pill = Rect::from_min_max(
                Vec2::new(
                    rect.min.x + 16.0 * editor.view.zoom,
                    rect.max.y - 34.0 * editor.view.zoom,
                ),
                Vec2::new(
                    rect.max.x - 16.0 * editor.view.zoom,
                    rect.max.y - 10.0 * editor.view.zoom,
                ),
            );
            renderer.draw_rounded_rect(
                pill,
                4.0,
                Some(Color32::from_rgb(17, 19, 24)),
                Some(StrokeStyle::new(Color32::from_rgb(53, 58, 67), 1.0)),
            );
            renderer.draw_text(
                Vec2::new(pill.min.x + 8.0, pill.min.y + 4.0),
                &node.property.display_value(),
                Color32::from_rgb(190, 198, 210),
                (12.0 * editor.view.zoom).clamp(9.0, 15.0),
                Some(pill.width() - 16.0),
            );
        }

        for pin_index in 0..node.pin_count() {
            let Some(pin) = node.pin(pin_index) else {
                continue;
            };
            let Some(center) = Self::pin_screen_position(editor, viewport, node, pin_index) else {
                continue;
            };
            let radius = (5.5 * editor.view.zoom).clamp(3.5, 7.0);
            let color = pin_color(pin.data_type);
            let connected = editor
                .connections
                .iter()
                .any(|connection| match pin.direction {
                    PinDirection::Input => {
                        connection.to_node == node.id && connection.to_pin == pin_index
                    }
                    PinDirection::Output => {
                        connection.from_node == node.id && connection.from_pin == pin_index
                    }
                });
            if pin.data_type == PinType::Flow {
                let points = [
                    Vec2::new(center.x - radius, center.y - radius),
                    Vec2::new(center.x + radius, center.y),
                    Vec2::new(center.x - radius, center.y + radius),
                ];
                if connected {
                    renderer.draw_polygon(&points, Some(color), Some(StrokeStyle::new(color, 1.5)));
                } else {
                    renderer.draw_polyline(&points, StrokeStyle::new(color, 1.8), false);
                }
            } else {
                renderer.draw_circle(
                    center,
                    radius,
                    Some(if connected {
                        color
                    } else {
                        Color32::from_rgb(18, 21, 26)
                    }),
                    Some(StrokeStyle::new(color, 2.3)),
                );
            }

            let font_size = (12.0 * editor.view.zoom).clamp(8.0, 15.0);
            let label_y = center.y - font_size * 0.52;
            match pin.direction {
                PinDirection::Input => {
                    renderer.draw_text(
                        Vec2::new(center.x + 10.0 * editor.view.zoom, label_y),
                        pin.label,
                        Color32::from_rgb(184, 191, 202),
                        font_size,
                        Some(rect.width() * 0.72),
                    );
                }
                PinDirection::Output => {
                    let approximate_width = pin.label.chars().count() as f32 * font_size * 0.78;
                    renderer.draw_text(
                        Vec2::new(
                            center.x - 10.0 * editor.view.zoom - approximate_width,
                            label_y,
                        ),
                        pin.label,
                        Color32::from_rgb(184, 191, 202),
                        font_size,
                        Some(rect.width() * 0.44),
                    );
                }
            }
        }

        if !node.enabled {
            renderer.draw_text(
                Vec2::new(rect.max.x - 58.0, rect.min.y + 10.0),
                "禁用",
                Color32::from_rgb(172, 176, 184),
                11.0,
                Some(48.0),
            );
        }
    }

    pub fn hit_pin(
        editor: &BlueprintEditor,
        viewport: Rect,
        pointer: Vec2,
        direction: PinDirection,
    ) -> Option<(NodeId, usize)> {
        editor.nodes.iter().rev().find_map(|node| {
            (0..node.pin_count())
                .filter_map(|pin_index| node.pin(pin_index).map(|pin| (pin_index, pin)))
                .filter(|(_, pin)| pin.direction == direction)
                .find_map(|(pin_index, _)| {
                    let center = Self::pin_screen_position(editor, viewport, node, pin_index)?;
                    ((center - pointer).length_squared() <= 12.0 * 12.0)
                        .then_some((node.id, pin_index))
                })
        })
    }
}

pub fn pin_color(data_type: PinType) -> Color32 {
    match data_type {
        PinType::Flow => Color32::from_rgb(245, 245, 245),
        PinType::Boolean => Color32::from_rgb(176, 0, 16),
        PinType::Integer => Color32::from_rgb(0, 152, 170),
        PinType::Number => Color32::from_rgb(74, 174, 42),
        PinType::String => Color32::from_rgb(232, 0, 174),
        PinType::Text => Color32::from_rgb(214, 67, 160),
        PinType::Color => Color32::from_rgb(0, 111, 216),
        PinType::Name => Color32::from_rgb(198, 113, 255),
        PinType::Vector => Color32::from_rgb(225, 170, 41),
        PinType::Object => Color32::from_rgb(71, 126, 219),
        PinType::Any => Color32::from_rgb(82, 176, 230),
    }
}

pub fn template_color(template: NodeTemplate, enabled: bool) -> Color32 {
    let color = match template {
        NodeTemplate::BeginPlay => Color32::from_rgb(142, 40, 49),
        NodeTemplate::Branch => Color32::from_rgb(52, 71, 94),
        NodeTemplate::Boolean => Color32::from_rgb(94, 54, 57),
        NodeTemplate::Integer => Color32::from_rgb(34, 102, 111),
        NodeTemplate::Float => Color32::from_rgb(37, 111, 101),
        NodeTemplate::String | NodeTemplate::Text | NodeTemplate::Name => {
            Color32::from_rgb(88, 55, 107)
        }
        NodeTemplate::Color => Color32::from_rgb(35, 77, 131),
        NodeTemplate::Vector => Color32::from_rgb(117, 85, 32),
        NodeTemplate::Object => Color32::from_rgb(47, 76, 129),
        NodeTemplate::Add | NodeTemplate::Multiply => Color32::from_rgb(42, 97, 112),
        NodeTemplate::PrintString => Color32::from_rgb(98, 61, 124),
        NodeTemplate::Delay => Color32::from_rgb(118, 82, 37),
        NodeTemplate::FormatText | NodeTemplate::Append => Color32::from_rgb(53, 103, 138),
    };
    if enabled {
        color
    } else {
        Color32::from_rgb(
            (color.r() as f32 * 0.48) as u8,
            (color.g() as f32 * 0.48) as u8,
            (color.b() as f32 * 0.48) as u8,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ue_pin_palette_keeps_data_types_visually_distinct() {
        let colors = [
            pin_color(PinType::Flow),
            pin_color(PinType::Boolean),
            pin_color(PinType::Integer),
            pin_color(PinType::Number),
            pin_color(PinType::String),
            pin_color(PinType::Text),
            pin_color(PinType::Color),
            pin_color(PinType::Name),
            pin_color(PinType::Vector),
            pin_color(PinType::Object),
        ];
        for (index, color) in colors.iter().enumerate() {
            assert!(!colors[..index].contains(color));
        }
        assert_eq!(pin_color(PinType::Flow), Color32::from_rgb(245, 245, 245));
        assert_eq!(pin_color(PinType::Boolean), Color32::from_rgb(176, 0, 16));
        assert_eq!(pin_color(PinType::Integer), Color32::from_rgb(0, 152, 170));
        assert_eq!(pin_color(PinType::Number), Color32::from_rgb(74, 174, 42));
        assert_eq!(pin_color(PinType::String), Color32::from_rgb(232, 0, 174));
        assert_eq!(pin_color(PinType::Text), Color32::from_rgb(214, 67, 160));
        assert_eq!(pin_color(PinType::Color), Color32::from_rgb(0, 111, 216));
        assert_eq!(pin_color(PinType::Name), Color32::from_rgb(198, 113, 255));
        assert_eq!(pin_color(PinType::Vector), Color32::from_rgb(225, 170, 41));
        assert_eq!(pin_color(PinType::Object), Color32::from_rgb(71, 126, 219));
    }
}
