//! UE-style blueprint shape layer.
//!
//! Node geometry and data-type visuals live here so the editor model remains
//! renderer-independent and another theme can replace this layer later.

use blueprint_editor::{
    BlueprintConnection, BlueprintEditor, BlueprintNode, NodeId, NodeTemplate, PinDirection,
    PinType,
};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

const HEADER_HEIGHT: f32 = 36.0;
const PIN_TOP: f32 = 58.0;
const PIN_GAP: f32 = 28.0;
const WIRE_MIN_SEGMENTS: usize = 24;
const WIRE_MAX_SEGMENTS: usize = 96;
const WIRE_TARGET_SEGMENT_LENGTH: f32 = 10.0;
const WIRE_CORE_WIDTH: f32 = 2.05;
const WIRE_FEATHER_WIDTH: f32 = 2.75;
const WIRE_FEATHER_ALPHA_SCALE: f32 = 0.42;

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
        let points = sample_wire_curve(start, c1, c2, end);
        let base = pin_color(data_type);
        let clamped_opacity = opacity.clamp(0.0, 1.0);
        let base_alpha = (base.a() as f32 * clamped_opacity).round() as u8;
        let feather_alpha =
            (base.a() as f32 * clamped_opacity * WIRE_FEATHER_ALPHA_SCALE).round() as u8;
        let core_color = base.with_alpha(base_alpha);
        let feather_color = base.with_alpha(feather_alpha);

        renderer.draw_polyline_aa(&points, StrokeStyle::new(feather_color, WIRE_FEATHER_WIDTH));
        renderer.draw_polyline_aa(&points, StrokeStyle::new(core_color, WIRE_CORE_WIDTH));
    }

    pub fn draw_node(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        icon: Option<&std::sync::Arc<cell_graphics::svg::VectorGeometry>>,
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
        let scale = editor.view.zoom;
        renderer.draw_rounded_rect_with_shadow(
            rect,
            7.0 * scale,
            Some(if node.enabled {
                Color32::from_rgb(25, 28, 34)
            } else {
                Color32::from_rgb(30, 30, 31)
            }),
            Some(StrokeStyle::new(
                stroke_color,
                if selected { 2.2 * scale } else { 1.2 * scale },
            )),
            Some(Shadow {
                offset: Vec2::new(0.0, 5.0 * scale),
                spread: 1.0 * scale,
                blur: if selected { 15.0 * scale } else { 9.0 * scale },
                color: if selected {
                    Color32::from_rgba_unmultiplied(35, 142, 235, 88)
                } else {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 120)
                },
            }),
        );

        let header = Rect::from_min_max(
            rect.min,
            Vec2::new(rect.max.x, rect.min.y + HEADER_HEIGHT * scale),
        );
        renderer.draw_rounded_rect(
            header,
            7.0 * scale,
            Some(template_color(node.template, node.enabled)),
            None,
        );
        // Flatten the header's bottom corners while preserving the top radius.
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(header.min.x, header.max.y - 8.0 * scale),
                header.max,
            ),
            Some(template_color(node.template, node.enabled)),
            None,
        );

        let title_size = 14.5 * scale;
        let icon_slot = if let Some(icon) = icon {
            let min = rect.min + Vec2::new(11.0, 10.0) * scale;
            renderer.draw_vector(
                icon,
                Rect::from_min_max(min, min + Vec2::new(16.0, 16.0) * scale),
                if node.enabled {
                    Color32::white()
                } else {
                    Color32::from_rgb(156, 160, 168)
                },
            );
            22.0 * scale
        } else {
            0.0
        };
        renderer.draw_text(
            Vec2::new(
                rect.min.x + 13.0 * scale + icon_slot,
                rect.min.y + 9.0 * scale,
            ),
            &node.title,
            if node.enabled {
                Color32::from_rgb(242, 246, 252)
            } else {
                Color32::from_rgb(156, 160, 168)
            },
            title_size,
            Some((rect.width() - 26.0 * scale - icon_slot).max(0.0)),
        );

        if !matches!(
            node.property,
            blueprint_editor::NodeProperty::None | blueprint_editor::NodeProperty::PrintString(_)
        ) {
            let pill = Rect::from_min_max(
                Vec2::new(rect.min.x + 16.0 * scale, rect.max.y - 34.0 * scale),
                Vec2::new(rect.max.x - 16.0 * scale, rect.max.y - 10.0 * scale),
            );
            renderer.draw_rounded_rect(
                pill,
                4.0 * scale,
                Some(Color32::from_rgb(17, 19, 24)),
                Some(StrokeStyle::new(Color32::from_rgb(53, 58, 67), scale)),
            );
            renderer.draw_text(
                Vec2::new(pill.min.x + 8.0 * scale, pill.min.y + 4.0 * scale),
                &node.property.display_value(),
                Color32::from_rgb(190, 198, 210),
                12.0 * scale,
                Some(pill.width() - 16.0 * scale),
            );
        }

        for pin_index in 0..node.pin_count() {
            let Some(pin) = node.pin(pin_index) else {
                continue;
            };
            let Some(center) = Self::pin_screen_position(editor, viewport, node, pin_index) else {
                continue;
            };
            let radius = 5.5 * scale;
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
                draw_flow_pin(renderer, center, scale, color, connected);
            } else {
                renderer.draw_circle(
                    center,
                    radius,
                    Some(if connected {
                        color
                    } else {
                        Color32::from_rgb(18, 21, 26)
                    }),
                    Some(StrokeStyle::new(color, 2.3 * scale)),
                );
            }

            let font_size = 12.0 * scale;
            let label_y = center.y - font_size * 0.52;
            match pin.direction {
                PinDirection::Input => {
                    renderer.draw_text(
                        Vec2::new(center.x + 10.0 * scale, label_y),
                        pin.label,
                        Color32::from_rgb(184, 191, 202),
                        font_size,
                        Some(rect.width() * 0.72),
                    );
                }
                PinDirection::Output => {
                    let approximate_width = pin.label.chars().count() as f32 * font_size * 0.78;
                    renderer.draw_text(
                        Vec2::new(center.x - 10.0 * scale - approximate_width, label_y),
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
                Vec2::new(rect.max.x - 58.0 * scale, rect.min.y + 10.0 * scale),
                "禁用",
                Color32::from_rgb(172, 176, 184),
                11.0 * scale,
                Some(48.0 * scale),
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

fn sample_wire_curve(start: Vec2, c1: Vec2, c2: Vec2, end: Vec2) -> Vec<Vec2> {
    let control_polygon_length = (c1 - start).length() + (c2 - c1).length() + (end - c2).length();
    let segments = (control_polygon_length / WIRE_TARGET_SEGMENT_LENGTH)
        .ceil()
        .clamp(WIRE_MIN_SEGMENTS as f32, WIRE_MAX_SEGMENTS as f32) as usize;
    let mut points = Vec::with_capacity(segments + 1);
    for index in 0..=segments {
        let t = index as f32 / segments as f32;
        let u = 1.0 - t;
        points.push(
            start * (u * u * u)
                + c1 * (3.0 * u * u * t)
                + c2 * (3.0 * u * t * t)
                + end * (t * t * t),
        );
    }
    points
}

/// Draws an execution port as a compact capsule with a directional chevron.
///
/// The outline/solid connection states preserve the familiar Blueprint
/// convention, while the rounded capsule gives execution flow a distinct Cell
/// silhouette without relying on a large triangular play-button.
fn draw_flow_pin(
    renderer: &mut Renderer<'_>,
    center: Vec2,
    zoom: f32,
    color: Color32,
    connected: bool,
) {
    let interior = Color32::from_rgb(18, 21, 26);
    let rect = flow_pin_rect(center, zoom);
    renderer.draw_rounded_rect(
        rect,
        rect.height() * 0.44,
        Some(if connected { color } else { interior }),
        Some(StrokeStyle::new(color, 1.8 * zoom)),
    );

    let chevron = flow_chevron(center, zoom);
    renderer.draw_polyline(
        &chevron,
        StrokeStyle::new(if connected { interior } else { color }, 1.65 * zoom),
        false,
    );
}

fn flow_pin_rect(center: Vec2, zoom: f32) -> Rect {
    let half_width = 10.0 * zoom;
    let half_height = 7.0 * zoom;
    Rect::from_min_max(
        center - Vec2::new(half_width, half_height),
        center + Vec2::new(half_width, half_height),
    )
}

fn flow_chevron(center: Vec2, zoom: f32) -> [Vec2; 3] {
    let half_height = 3.0 * zoom;
    let left = center.x - 2.5 * zoom;
    let tip = center.x + 1.9 * zoom;
    [
        Vec2::new(left, center.y - half_height),
        Vec2::new(tip, center.y),
        Vec2::new(left, center.y + half_height),
    ]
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

    #[test]
    fn flow_pin_chevron_points_in_execution_direction() {
        let center = Vec2::new(20.0, 30.0);
        let rect = flow_pin_rect(center, 1.0);
        let half_scale_rect = flow_pin_rect(center, 0.5);
        let points = flow_chevron(center, 1.0);

        assert!(rect.width() > rect.height());
        assert_eq!((rect.min + rect.max) * 0.5, center);
        assert_eq!(half_scale_rect.width(), rect.width() * 0.5);
        assert_eq!(half_scale_rect.height(), rect.height() * 0.5);
        assert!(points[1].x > points[0].x);
        assert_eq!(points[0].x, points[2].x);
        assert_eq!(points[1].y, center.y);
        assert!((points[0].y + points[2].y - center.y * 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn wire_curve_sampling_adapts_to_screen_length() {
        let short = sample_wire_curve(
            Vec2::ZERO,
            Vec2::new(30.0, 0.0),
            Vec2::new(60.0, 20.0),
            Vec2::new(90.0, 20.0),
        );
        let long = sample_wire_curve(
            Vec2::ZERO,
            Vec2::new(260.0, 0.0),
            Vec2::new(540.0, 180.0),
            Vec2::new(800.0, 180.0),
        );

        assert_eq!(short.len(), WIRE_MIN_SEGMENTS + 1);
        assert!(long.len() > short.len());
        assert!(long.len() <= WIRE_MAX_SEGMENTS + 1);
        assert_eq!(short.first().copied(), Some(Vec2::ZERO));
        assert_eq!(short.last().copied(), Some(Vec2::new(90.0, 20.0)));
    }
}
