//! CellEditor Blueprint painting aligned with the established Blueprint application.
//! Coordinate adapters keep view-local camera and transient gestures out of the model.
//!
//! Node geometry and data-type visuals live here so the editor model remains
//! renderer-independent and another theme can replace this layer later.

use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeTemplate, PinDirection, PinType};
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
const WIRE_RING_WIDTH: f32 = 2.0;

/// Distance-based shape and visible-neck feedback for drag and release animation.
pub(crate) struct WireFusion {
    pub cursor_radius: f32,
    pub target_radius: f32,
    pub softness: f32,
    pub strength: f32,
    pub connected: bool,
}
impl WireFusion {
    pub const RANGE: f32 = 48.;
    pub fn at(distance: f32, scale: f32) -> Self {
        let strength = (1. - distance / Self::RANGE).clamp(0., 1.);
        let t = (strength * 4.).clamp(0., 1.);
        let grow = t * t * (3. - 2. * t);
        let cursor_radius = 5.5 * scale;
        let base_radius = 5.5 * scale;
        // Attraction growth retreats as the cursor reaches the original Pin.
        let separation = (distance / (base_radius * 2.).max(0.001)).clamp(0., 1.);
        let target_radius = base_radius * (1. + 0.2 * grow * separation);
        // Smooth-min adds k/4 at coincident centers: k must collapse with distance.
        let softness = ((40. + 8. * strength) * scale)
            .min(distance * 1.4)
            .clamp(0.1, 48.);
        // The visible-neck threshold controls highlight intensity. Release eligibility
        // uses the compatible sensing range and completes fusion through animation.
        let saddle = (distance - cursor_radius - target_radius) * 0.5 - softness * 0.25;
        Self {
            cursor_radius,
            target_radius,
            softness,
            strength,
            connected: distance.is_finite() && distance <= Self::RANGE && saddle <= -1.,
        }
    }
}

pub struct BlueprintPaint;

impl BlueprintPaint {
    /// The on-node property presentation and its hit target share this geometry.
    /// Keeping it here prevents the canvas from accepting edits outside the value
    /// that it actually draws.
    pub(super) fn draw_value_label(
        renderer: &mut Renderer,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
        label: &str,
    ) {
        if let Some(pill) = Self::value_rect(node, position, origin, scale) {
            renderer.draw_rounded_rect(
                pill,
                4.0 * scale,
                Some(Color32::from_rgb(17, 19, 24)),
                Some(StrokeStyle::new(Color32::from_rgb(53, 58, 67), scale)),
            );
            let color_inset = crate::node_color_preview::paint(renderer, node, pill, scale);
            draw_zoomed_text(
                renderer,
                Vec2::new(
                    pill.min.x + 8.0 * scale + color_inset,
                    pill.min.y + 4.0 * scale,
                ),
                label,
                Color32::from_rgb(190, 198, 210),
                12.0,
                scale,
                Some(pill.width() - 16.0 * scale - color_inset),
            );
        }
    }

    pub fn value_rect(
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        use blueprint_editor::inspector_schema::Field;
        if matches!(node.property, blueprint_editor::NodeProperty::None)
            || !blueprint_editor::inspector_schema::fields(node)
                .iter()
                .any(|field| matches!(field.field, Field::Value | Field::PrintText))
        {
            return None;
        }
        let min = origin + position * scale;
        let size = node.size * scale;
        let rect = Rect::from_min_max(min, min + size);
        Some(Rect::from_min_max(
            Vec2::new(rect.min.x + 16.0 * scale, rect.max.y - 34.0 * scale),
            Vec2::new(rect.max.x - 16.0 * scale, rect.max.y - 10.0 * scale),
        ))
    }

    pub fn pin_offset(node: &BlueprintNode, pin_index: usize) -> Option<Vec2> {
        let pin = node.pin(pin_index)?;
        let directional_index = (0..pin_index)
            .filter_map(|index| node.pin(index))
            .filter(|candidate| candidate.direction == pin.direction)
            .count() as f32;
        let x = match pin.direction {
            PinDirection::Input => 0.0,
            PinDirection::Output => node.size.x,
        };
        Some(Vec2::new(x, PIN_TOP + directional_index * PIN_GAP))
    }

    pub fn pin_screen_position(
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        origin: Vec2,
        scale: f32,
    ) -> Option<Vec2> {
        Self::pin_offset(node, pin_index).map(|offset| origin + (position + offset) * scale)
    }

    pub fn wire_points(start: Vec2, end: Vec2) -> Vec<Vec2> {
        Self::wire_points_at_scale(start, end, 1.)
    }

    /// Endpoints are screen positions; the minimum handle length is in canvas units.
    /// Scaling all four Bezier points equally preserves the curve under camera zoom.
    pub fn wire_points_at_scale(start: Vec2, end: Vec2, scale: f32) -> Vec<Vec2> {
        let distance = (end.x - start.x).abs().max(90. * scale) * 0.52;
        sample_wire_curve(
            start,
            Vec2::new(start.x + distance, start.y),
            Vec2::new(end.x - distance, end.y),
            end,
        )
    }

    pub fn draw_wire(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
    ) {
        Self::draw_wire_at_scale(renderer, start, end, data_type, opacity, 1.);
    }

    pub fn draw_wire_at_scale(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        opacity: f32,
        scale: f32,
    ) {
        let points = Self::wire_points_at_scale(start, end, scale);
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

    pub fn draw_wire_hover(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
    ) {
        let points = Self::wire_points(start, end);
        let color = pin_color(data_type);
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(color.with_alpha(54), WIRE_FEATHER_WIDTH + 5.),
        );
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(Color32::white().with_alpha(205), WIRE_CORE_WIDTH + 1.6),
        );
        renderer.draw_polyline_aa(
            &points,
            StrokeStyle::new(color.with_alpha(245), WIRE_CORE_WIDTH),
        );
    }

    pub fn draw_routed_wire(
        renderer: &mut Renderer<'_>,
        start: Vec2,
        end: Vec2,
        data_type: PinType,
        route: Option<&blueprint_editor::WireRoute>,
        (origin, scale): (Vec2, f32),
        hover: bool,
    ) {
        if route.is_none() && !hover {
            Self::draw_wire_at_scale(renderer, start, end, data_type, 1., scale);
            return;
        }
        let color = pin_color(data_type);
        for path in crate::organization_view::wire_paths(start, end, route, origin, scale) {
            if hover {
                renderer.draw_polyline_aa(
                    &path,
                    StrokeStyle::new(Color32::white().with_alpha(205), WIRE_CORE_WIDTH + 1.6),
                );
            }
            renderer.draw_polyline_aa(
                &path,
                StrokeStyle::new(color.with_alpha(48), WIRE_FEATHER_WIDTH),
            );
            renderer.draw_polyline_aa(&path, StrokeStyle::new(color, WIRE_CORE_WIDTH));
        }
        if let Some(route) = route {
            if let Some(name) = &route.name {
                for point in [
                    start + Vec2::new(54., 0.) * scale,
                    end - Vec2::new(54., 0.) * scale,
                ] {
                    renderer.draw_circle(point, 4. * scale, Some(color), None);
                    renderer.draw_text(
                        point + Vec2::new(0., -20.) * scale,
                        name,
                        color,
                        11. * scale,
                        Some(180. * scale),
                    );
                }
            } else {
                for point in &route.points {
                    let point = origin + Vec2::new(point[0], point[1]) * scale;
                    renderer.draw_circle(
                        point,
                        (4. * scale).max(3.),
                        Some(color),
                        Some(StrokeStyle::new(Color32::white(), 1.)),
                    );
                }
            }
        }
    }

    /// Only distance deforms the cursor/target union; no periodic target halo.
    pub fn draw_wire_fusion_overlay(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
    ) {
        Self::draw_wire_fusion_fade(
            renderer, pointer, endpoint, compatible, scale, data_type, 1.,
        );
    }

    pub fn draw_wire_fusion_fade(
        renderer: &mut Renderer<'_>,
        pointer: Vec2,
        endpoint: Vec2,
        compatible: Option<bool>,
        scale: f32,
        data_type: PinType,
        opacity: f32,
    ) {
        let shape = WireFusion::at(pointer.distance(endpoint), scale);
        if compatible == Some(true) {
            renderer.draw_sdf_fusion(
                pointer,
                endpoint,
                shape.cursor_radius,
                shape.target_radius,
                shape.softness,
                pin_color(data_type).with_alpha(
                    ((if shape.connected {
                        240.
                    } else {
                        150. + 90. * shape.strength
                    }) * opacity.clamp(0., 1.)) as u8,
                ),
            );
        } else {
            let color = if compatible == Some(false) {
                Color32::from_rgb(242, 96, 111)
            } else {
                pin_color(data_type)
            };
            renderer.draw_circle(
                pointer,
                shape.cursor_radius,
                Some(color.with_alpha(22)),
                Some(StrokeStyle::new(
                    color.with_alpha(180),
                    WIRE_RING_WIDTH * scale,
                )),
            );
        }
    }

    pub fn draw_node(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        let (origin, scale) = transform;
        Self::draw_node_with_connectivity(
            renderer,
            |pin| {
                editor.connections.iter().any(|edge| {
                    (edge.from_node == node.id && edge.from_pin == pin)
                        || (edge.to_node == node.id && edge.to_pin == pin)
                })
            },
            viewport,
            node,
            selected,
            position,
            (origin, scale),
        );
    }

    pub fn draw_node_with_pin_state(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        let (origin, scale) = transform;
        Self::draw_node_with_connectivity(
            renderer,
            |pin| connected.contains(&(node.id, pin)),
            viewport,
            node,
            selected,
            position,
            (origin, scale),
        );
    }

    /// Repaint one Pin without changing the caller's node z-order.
    ///
    /// Surfaces use this for dynamic wire feedback after checking whether a
    /// later node body already covers the Pin. A whole-node overlay would make
    /// a lower node's endpoints leak through a node drawn above it.
    pub fn draw_pin_with_pin_state(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        transform: (Vec2, f32),
        pin_index: usize,
    ) {
        let (origin, scale) = transform;
        let is_connected = |pin| connected.contains(&(node.id, pin));
        Self::draw_pin_with_connectivity(
            renderer,
            &is_connected,
            viewport,
            node,
            position,
            origin,
            scale,
            pin_index,
            false,
        );
    }

    /// Returns the painted Pin footprint, including a conservative stroke
    /// margin. It is intentionally wider than the hit target so a later node
    /// can occlude the full visible endpoint.
    pub fn pin_screen_bounds(
        node: &BlueprintNode,
        position: Vec2,
        pin_index: usize,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        let pin = node.pin(pin_index)?;
        let center = Self::pin_screen_position(node, position, pin_index, origin, scale)?;
        let half_extent = if pin.data_type == PinType::Flow {
            Vec2::new(11.0, 8.0) * scale
        } else {
            Vec2::splat(7.0 * scale)
        };
        Some(Rect::from_min_max(
            center - half_extent,
            center + half_extent,
        ))
    }

    fn draw_node_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        let (origin, scale) = transform;
        let min = origin + position * scale;
        let size = node.size * scale;
        let rect = Rect::from_min_max(min, min + size);
        // Include the largest shadow (15 blur + 1 spread + 5 offset) and protruding pins.
        // Dynamic painting and retained painting must agree at the viewport boundary.
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }

        let stroke_color = if selected {
            Color32::from_rgb(124, 211, 255)
        } else if !node.enabled {
            Color32::from_rgb(78, 82, 90)
        } else {
            Color32::from_rgb(58, 64, 74)
        };
        let stroke = Some(StrokeStyle::new(
            stroke_color,
            if selected { 2.2 } else { 1.2 } * scale,
        ));
        renderer.draw_rounded_rect_with_shadow(
            rect,
            7.0 * scale,
            Some(if node.enabled {
                Color32::from_rgb(25, 28, 34)
            } else {
                Color32::from_rgb(30, 30, 31)
            }),
            stroke,
            Some(Shadow {
                offset: Vec2::new(0.0, (if selected { 3.0 } else { 5.0 }) * scale),
                spread: (if selected { 2.0 } else { 1.0 }) * scale,
                blur: if selected { 20.0 } else { 9.0 } * scale,
                color: if selected {
                    Color32::from_rgba_unmultiplied(35, 142, 235, 112)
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

        let icon_slot = if node.template == NodeTemplate::BeginPlay {
            let min = rect.min + Vec2::new(11.0, 10.0) * scale;
            renderer.draw_icon(
                &cell_icons::builtin::editor::NODE,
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
        draw_zoomed_text(
            renderer,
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
            14.5,
            scale,
            Some((rect.width() - 26.0 * scale - icon_slot).max(0.0)),
        );

        Self::draw_value_label(
            renderer,
            node,
            position,
            origin,
            scale,
            &node.property.display_value(),
        );

        Self::draw_pins_with_connectivity(
            renderer,
            is_connected,
            viewport,
            node,
            position,
            (origin, scale),
            true,
        );

        if !node.enabled {
            draw_zoomed_text(
                renderer,
                Vec2::new(rect.max.x - 58.0 * scale, rect.min.y + 10.0 * scale),
                "禁用",
                Color32::from_rgb(172, 176, 184),
                11.0,
                scale,
                Some(48.0 * scale),
            );
        }
    }

    fn draw_pins_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        transform: (Vec2, f32),
        draw_labels: bool,
    ) {
        let (origin, scale) = transform;
        let min = origin + position * scale;
        let size = node.size * scale;
        let rect = Rect::from_min_max(min, min + size);
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }

        for pin_index in 0..node.pin_count() {
            Self::draw_pin_with_connectivity(
                renderer,
                &is_connected,
                viewport,
                node,
                position,
                origin,
                scale,
                pin_index,
                draw_labels,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_pin_with_connectivity(
        renderer: &mut Renderer<'_>,
        is_connected: &impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        position: Vec2,
        origin: Vec2,
        scale: f32,
        pin_index: usize,
        draw_label: bool,
    ) {
        let min = origin + position * scale;
        let size = node.size * scale;
        let rect = Rect::from_min_max(min, min + size);
        let margin = 24. * scale + 1.;
        if rect.max.x + margin < viewport.min.x
            || rect.max.y + margin < viewport.min.y
            || rect.min.x - margin > viewport.max.x
            || rect.min.y - margin > viewport.max.y
        {
            return;
        }
        let Some(pin) = node.pin(pin_index) else {
            return;
        };
        let Some(center) = Self::pin_screen_position(node, position, pin_index, origin, scale)
        else {
            return;
        };
        let radius = 5.5 * scale;
        let color = pin_color(pin.data_type);
        let connected = is_connected(pin_index);
        if pin.data_type == PinType::Flow {
            draw_flow_pin(renderer, center, scale, color, connected);
        } else {
            // A rounded square with half-size radius is the same circle,
            // evaluated analytically instead of streaming 32 polygon segments.
            renderer.draw_rounded_rect(
                Rect::from_min_max(center - Vec2::splat(radius), center + Vec2::splat(radius)),
                radius,
                Some(if connected {
                    color
                } else {
                    Color32::from_rgb(18, 21, 26)
                }),
                Some(StrokeStyle::new(color, 2.3 * scale)),
            );
        }

        if draw_label {
            let font_size = 12.0 * scale;
            let label_y = center.y - font_size * 0.52;
            match pin.direction {
                PinDirection::Input => {
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x + 10.0 * scale, label_y),
                        pin.label.as_ref(),
                        Color32::from_rgb(184, 191, 202),
                        12.0,
                        scale,
                        Some(rect.width() * 0.72),
                    );
                }
                PinDirection::Output => {
                    let approximate_width = pin.label.chars().count() as f32 * font_size * 0.78;
                    draw_zoomed_text(
                        renderer,
                        Vec2::new(center.x - 10.0 * scale - approximate_width, label_y),
                        pin.label.as_ref(),
                        Color32::from_rgb(184, 191, 202),
                        12.0,
                        scale,
                        Some(rect.width() * 0.44),
                    );
                }
            }
        }
    }
}

/// Rasterize canvas text at a small set of power-of-two LODs, then transform
/// its geometry to the exact canvas scale. Continuous pinch values otherwise
/// create a new glyph size for every frame and make the shared atlas grow
/// without bound; editing an inline value forces dynamic repaints and exposes
/// that growth as a process-ending memory spike.
fn draw_zoomed_text(
    renderer: &mut Renderer<'_>,
    origin: Vec2,
    text: &str,
    color: Color32,
    base_font_size: f32,
    canvas_scale: f32,
    max_width: Option<f32>,
) {
    if text.is_empty()
        || !origin.x.is_finite()
        || !origin.y.is_finite()
        || !base_font_size.is_finite()
        || base_font_size <= 0.0
        || !canvas_scale.is_finite()
        || canvas_scale <= 0.0
    {
        return;
    }
    let raster_scale = canvas_scale.log2().round().exp2().clamp(0.125, 8.0);
    let desired_font_size = base_font_size * canvas_scale;
    renderer.draw_text_with_raster_lod(
        origin,
        text,
        color,
        desired_font_size,
        max_width,
        base_font_size * raster_scale,
    );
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
        PinType::Handle => Color32::from_rgb(166, 120, 226),
        PinType::Resource => Color32::from_rgb(220, 172, 87),
        PinType::Bytes => Color32::from_rgb(103, 197, 196),
        PinType::NamedType(_) | PinType::LibraryType { .. } => Color32::from_rgb(56, 184, 166),
        PinType::ImportedType { .. } | PinType::ImportedLibraryType { .. } => {
            Color32::from_rgb(111, 197, 185)
        }
    }
}

pub fn template_color(template: NodeTemplate, enabled: bool) -> Color32 {
    let color = match template {
        NodeTemplate::ArrayMake
        | NodeTemplate::ArrayGet
        | NodeTemplate::ArraySet
        | NodeTemplate::StructMake
        | NodeTemplate::StructGet
        | NodeTemplate::StructSet
        | NodeTemplate::EnumConst
        | NodeTemplate::EnumIs => Color32::from_rgb(56, 115, 127),
        NodeTemplate::ForEach => Color32::from_rgb(52, 71, 94),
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
        NodeTemplate::GetLocal
        | NodeTemplate::SetLocal
        | NodeTemplate::GetVariable
        | NodeTemplate::SetVariable => Color32::from_rgb(37, 111, 101),
        NodeTemplate::SelfValue | NodeTemplate::OwnerValue | NodeTemplate::GetBinding => {
            Color32::from_rgb(47, 76, 129)
        }
        NodeTemplate::EventParameter | NodeTemplate::EmitEvent => Color32::from_rgb(142, 40, 49),
        NodeTemplate::WaitEvent => Color32::from_rgb(118, 82, 37),
        NodeTemplate::FunctionEntry | NodeTemplate::Yield | NodeTemplate::Return => {
            Color32::from_rgb(52, 71, 94)
        }
        NodeTemplate::Convert
        | NodeTemplate::Compare
        | NodeTemplate::Subtract
        | NodeTemplate::Divide
        | NodeTemplate::Not => Color32::from_rgb(42, 97, 112),
        NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => {
            Color32::from_rgb(53, 103, 138)
        }
        NodeTemplate::LibraryCall
        | NodeTemplate::CallFunction
        | NodeTemplate::CallTask
        | NodeTemplate::PublicCall => Color32::from_rgb(98, 61, 124),
        NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
            Color32::from_rgb(74, 100, 65)
        }
        NodeTemplate::SubscribePublicSignal => Color32::from_rgb(124, 61, 77),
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

/// Uses the same GPU grid renderer and shader as the established Blueprint app.
/// Each editor document owns a target so split views never overwrite one another.
pub struct BlueprintGrid {
    pub image: cell_graphics::paint_image::ExternalImageId,
    device: Option<std::sync::Arc<wgpu::Device>>,
    renderer: Option<render::UiGridRenderer>,
    format: Option<wgpu::TextureFormat>,
}
impl Default for BlueprintGrid {
    fn default() -> Self {
        Self {
            image: cell_graphics::paint_image::ExternalImageId::new(),
            device: None,
            renderer: None,
            format: None,
        }
    }
}
pub fn grid_style() -> render::UiGridStyle {
    render::UiGridStyle {
        background: Color32::from_rgb(40, 49, 59),
        minor_line: Color32::from_rgb(70, 81, 94),
        major_line: Color32::from_rgb(113, 128, 146),
        axis_x: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
        axis_y: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
        minor_opacity: 0.24,
        major_opacity: 0.34,
        axis_opacity: 0.0,
        major_interval: 4.0,
        minor_line_width: 0.48,
        minor_line_total_width: 0.9,
        major_line_width: 0.68,
        major_line_total_width: 1.4,
    }
}
impl BlueprintGrid {
    pub fn encode_with_mesh(
        &mut self,
        frame: &mut eui_winit::UiGpuFrame<'_>,
        bounds: Rect,
        origin: Vec2,
        scale: f32,
        mesh: Option<&render::UiMeshRenderer>,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. || !scale.is_finite() || scale <= 0. {
            return Ok(());
        }
        let format = frame
            .context
            .surface_config()
            .ok_or("网格需要已配置的绘图表面")?
            .format;
        let device = frame.context.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(render::UiGridRenderer::new(frame.context));
            self.device = Some(device);
            self.format = Some(format);
        }
        let width = (size.x * frame.scale_factor).ceil().max(1.) as u32;
        let height = (size.y * frame.scale_factor).ceil().max(1.) as u32;
        use render::ui::external_image::ExternalImageEncoding;
        // Match the final host's blend space in both cached and dynamic paths.
        // Opaque Unorm layers contain display-encoded pixels and must be tagged;
        // an sRGB attachment already decodes automatically when sampled.
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else {
            ExternalImageEncoding::SrgbEncodedOpaque
        };
        let target = match frame.images.get(self.image) {
            Some(target)
                if target.size() == (width, height)
                    && target.format() == format
                    && target.encoding() == encoding =>
            {
                target.clone()
            }
            _ => frame
                .images
                .create_target_with_encoding(self.image, width, height, format, encoding)
                .map_err(|e| e.to_string())?,
        };
        let grid = self.renderer.as_mut().unwrap();
        grid.set_srgb_encoded_output(encoding == ExternalImageEncoding::SrgbEncodedOpaque);
        grid.update_state(
            frame.context,
            render::UiGridState::new(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(width as f32, height as f32)),
                (bounds.min - origin) / scale,
                scale * frame.scale_factor,
            )
            .with_style(grid_style())
            .with_device_scale_factor(frame.scale_factor),
        );
        if let Some(mesh) = mesh {
            // One opaque target preserves grid→wires→nodes paint order and avoids
            // an extra alpha-composited layer or a second viewport-sized texture.
            mesh.encode_to_view_with_grid(
                frame.encoder,
                target.view(),
                wgpu::Color::TRANSPARENT,
                Some(grid),
            );
            return Ok(());
        }
        let mut pass = frame
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("cell-editor.blueprint-grid"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.view(),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        grid.draw(&mut pass);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn selected_node_uses_a_bright_perimeter_stroke_and_external_glow() {
        let mut document = BlueprintEditor::new();
        let id = document.add_node(NodeTemplate::Float, Vec2::new(12., 34.));
        let node = document.node(id).unwrap();
        let mut font = eui::FontAtlas::default();
        let normal_perimeter = Color32::from_rgb(58, 64, 74);
        let selected_perimeter = Color32::from_rgb(124, 211, 255);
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
            has_normal_perimeter[index] = mesh
                .vertices
                .iter()
                .any(|vertex| vertex.mode == -2. && vertex.color == normal_perimeter);
            has_selected_perimeter[index] = mesh
                .vertices
                .iter()
                .any(|vertex| vertex.mode == -2. && vertex.color == selected_perimeter);
        }
        assert!(has_normal_perimeter[0]);
        assert!(!has_selected_perimeter[0]);
        assert!(!has_normal_perimeter[1]);
        assert!(has_selected_perimeter[1]);
    }

    #[test]
    fn fusion_and_release_keep_the_source_pin_type_color() {
        let mut font = eui::FontAtlas::default();
        for kind in [
            PinType::String,
            PinType::Text,
            PinType::Boolean,
            PinType::Number,
        ] {
            let mut renderer = Renderer::new(&mut font, None);
            BlueprintPaint::draw_wire_fusion_overlay(
                &mut renderer,
                Vec2::new(20., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
            );
            BlueprintPaint::draw_wire_fusion_fade(
                &mut renderer,
                Vec2::new(32., 20.),
                Vec2::new(32., 20.),
                Some(true),
                1.,
                kind,
                0.5,
            );
            let mesh = renderer.into_mesh();
            let expected = pin_color(kind).to_rgba();
            assert_eq!(mesh.vertices.len(), 8);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| v.color.to_rgba()[..3] == expected[..3])
            );
        }
    }

    #[test]
    fn coincident_fusion_matches_original_pin_including_smooth_min_expansion() {
        for scale in [0.25, 0.5, 1., 2.] {
            let shape = WireFusion::at(0., scale);
            assert_eq!(shape.cursor_radius, 5.5 * scale);
            assert_eq!(shape.target_radius, 5.5 * scale);
            // For coincident equal discs the GPU field radius is r + k/4.
            let actual_radius = shape.target_radius + shape.softness * 0.25;
            assert!((actual_radius - 5.5 * scale).abs() < 0.03);
            assert!(shape.connected);
        }
    }

    #[test]
    fn fusion_stretches_to_thirty_pixels_and_target_grows_only_to_twenty_percent() {
        let near = WireFusion::at(30., 1.);
        assert!(
            near.connected,
            "longer neck should already connect at 30 px"
        );
        assert!(!WireFusion::at(40., 1.).connected);
        for i in (0..=48).rev() {
            let shape = WireFusion::at(i as f32, 1.);
            assert!(shape.target_radius <= 5.5 * 1.2);
        }
        assert!((near.target_radius / 5.5 - 1.2).abs() < 0.0001);
    }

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
    fn short_wire_shape_is_invariant_under_zoom() {
        let start = Vec2::new(120., 20.);
        let end = Vec2::new(150., 220.);
        let handle = 90. * 0.52;
        let c1 = start + Vec2::new(handle, 0.);
        let c2 = end - Vec2::new(handle, 0.);
        let origin = Vec2::new(320., 140.);
        for scale in [0.1, 0.5, 1., 2., 8.] {
            let points = BlueprintPaint::wire_points_at_scale(
                origin + start * scale,
                origin + end * scale,
                scale,
            );
            let segments = points.len() - 1;
            for (index, point) in points.iter().enumerate() {
                let t = index as f32 / segments as f32;
                let u = 1. - t;
                let expected = start * (u * u * u)
                    + c1 * (3. * u * u * t)
                    + c2 * (3. * u * t * t)
                    + end * (t * t * t);
                assert!(((*point - origin) / scale).distance(expected) < 0.002);
            }
        }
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
