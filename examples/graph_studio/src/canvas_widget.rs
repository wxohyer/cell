//! Interactive slot-filling EUI canvas widget for `graph_studio`.
//!
//! Renders the hardware GPU `ExternalImageId` (grid + comments + wires + 96B nodes + 32B pins)
//! and composites crisp zoom-decoupled canvas text (`MSDF` / `ALPHA8`), node header bars,
//! diagnostic badges, wire drag previews, tablet anti-occlusion overlays, and side-by-side
//! comparison cards directly inside the exact laid-out viewport rect.

use cell_graphics::{GLYPH_MODE_ALPHA8, paint_image::ExternalImageId};
use eui::{
    BoundedSemanticsWidget, LayoutConstraints, LayoutSupport, Renderer, StrokeStyle, Widget,
    WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
};
use graph_canvas::{
    ConnectDecision, DissolveConfig, DissolvingNode, FloatingPinBubble, GraphCamera,
    GraphLabelKind, NodeHeaderStyle, PinKey, PortPickerPopup, ProjectedGraphLabel,
    ZoomTextTrackMode, paint_dissolving_nodes, wire_span_control_points,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

/// Accent header strip painted along the top edge of each visible node card.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeHeaderOverlay {
    pub screen_rect: Rect,
    pub corner_radius: f32,
    pub color: Color32,
    pub opacity: f32,
    pub style: NodeHeaderStyle,
}

/// Visual indicator for active [`graph_canvas::PinFieldFeedback`] attraction or repulsion.
#[derive(Clone, Debug, PartialEq)]
pub struct PinFieldOverlay {
    pub screen_pos: Vec2,
    pub radius_px: f32,
    pub is_repulsion: bool,
    pub intensity: f32,
    pub color: Color32,
}

/// One clickable node template inside [`NodeCreatePopup`].
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCreateTemplate {
    pub title: String,
    pub category: String,
    pub color: Color32,
}

/// Popup opened when dragging a wire tip onto empty canvas space.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCreatePopup {
    pub screen_pos: Vec2,
    pub world_pos: Vec2,
    pub source_pin: Option<PinKey>,
    pub templates: Vec<NodeCreateTemplate>,
}

/// Hit-testable button rect emitted for [`NodeCreatePopup`].
#[derive(Clone, Debug, PartialEq)]
pub struct NodeCreateButtonHit {
    pub template_idx: usize,
    pub rect_local: Rect,
}

/// Diagnostic badge pill attached to a node or wire (e.g. `DIAG-ERR` / `frame.pc FAULT`).
#[derive(Clone, Debug, PartialEq)]
pub struct DiagnosticBadgeOverlay {
    pub screen_pos: Vec2,
    pub label: String,
    pub color: Color32,
}

/// Active wire drag preview curve in viewport-local screen coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct WirePreviewOverlay {
    pub start_screen: Vec2,
    pub end_screen: Vec2,
    pub color: Color32,
    pub valid: bool,
    pub tension: f32,
}

/// Active retracting wire animation projected into viewport-local screen coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct RetractingWireOverlay {
    pub points_screen: Vec<Vec2>,
    pub color: Color32,
    pub width_px: f32,
    pub opacity: f32,
}

/// Active node deletion dissolve overlay snapshot.
#[derive(Clone, Debug)]
pub struct DissolveOverlay {
    pub ghosts: Vec<DissolvingNode>,
    pub config: DissolveConfig,
    pub camera: GraphCamera,
    pub canvas_bg: Color32,
}

impl PartialEq for DissolveOverlay {
    fn eq(&self, other: &Self) -> bool {
        self.ghosts == other.ghosts
            && self.config == other.config
            && self.canvas_bg == other.canvas_bg
            && self.camera.zoom.to_bits() == other.camera.zoom.to_bits()
            && self.camera.render_pan == other.camera.render_pan
            && self.camera.stretch == other.camera.stretch
    }
}

/// Side-by-side `ALPHA8` vs `MSDF` text comparison card rendered on the `TextZoomCompare` page.
#[derive(Clone, Debug, PartialEq)]
pub struct TextCompareOverlay {
    pub zoom: f32,
    pub active_mode: ZoomTextTrackMode,
    pub settled_alpha8: bool,
    pub shape_invocations: u64,
    pub cache_hits: u64,
    pub dark_theme: bool,
}

/// Hit-testable button rect emitted for an open tablet Port Picker popup.
#[derive(Clone, Debug, PartialEq)]
pub struct PortPickerButtonHit {
    pub pin: PinKey,
    pub rect_local: Rect,
}

/// Complete per-frame overlay state pushed from `GraphStudioApp` into [`StudioCanvasWidget`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StudioCanvasOverlay {
    pub dark_theme: bool,
    pub node_headers: Vec<NodeHeaderOverlay>,
    pub labels: Vec<ProjectedGraphLabel>,
    pub diagnostics: Vec<DiagnosticBadgeOverlay>,
    /// Optional rotated OBB wireframe hulls for visible wire segments (screen-local).
    pub obb_wireframes: Vec<[Vec2; 4]>,
    pub wire_preview: Option<WirePreviewOverlay>,
    /// Active retracting wire animations after disconnection.
    pub retracting_wires: Vec<RetractingWireOverlay>,
    /// Active node deletion dissolve ghosts & particles.
    pub dissolve: Option<DissolveOverlay>,
    /// Alt/Option disconnect cursor reticle position (viewport-local screen px).
    pub disconnect_cursor: Option<Vec2>,
    /// Active marquee box selection rect (viewport-local screen px).
    pub marquee_rect: Option<Rect>,
    /// Whether the active marquee uses Crossing/Intersect mode (green) vs Contain/Window mode (blue).
    pub marquee_crossing: bool,
    /// Active pin distance-field attraction / repulsion visual cue.
    pub pin_field: Option<PinFieldOverlay>,
    /// Drop-on-empty-canvas quick node creation popup.
    pub node_create_popup: Option<NodeCreatePopup>,
    /// Tablet drag finger position & `56px` offset crosshair reticle (viewport-local screen px).
    pub tablet_finger_and_reticle: Option<(Vec2, Vec2)>,
    /// Tablet `42px` magnetic snap ring `(center_local, radius_px)`.
    pub magnetic_snap_ring: Option<(Vec2, f32)>,
    pub pin_bubble: Option<FloatingPinBubble>,
    pub port_picker: Option<PortPickerPopup>,
    pub text_compare: Option<TextCompareOverlay>,
    pub page_banner: Option<String>,
    /// Compact corner telemetry HUD rendered at bottom-right of canvas.
    pub corner_hud: Option<String>,
    pub gpu_error: Option<String>,
}

impl StudioCanvasOverlay {
    /// Computes clickable viewport-local button rectangles for [`NodeCreatePopup`].
    pub fn node_create_buttons(&self, viewport_size: Vec2) -> Vec<NodeCreateButtonHit> {
        let Some(popup) = &self.node_create_popup else {
            return Vec::new();
        };
        let popup_w = 216.0_f32;
        let row_h = 30.0_f32;
        let header_h = 28.0_f32;
        let total_h = header_h + popup.templates.len() as f32 * (row_h + 5.0) + 10.0;
        let origin = Vec2::new(
            popup
                .screen_pos
                .x
                .clamp(12.0, (viewport_size.x - popup_w - 12.0).max(12.0)),
            popup
                .screen_pos
                .y
                .clamp(12.0, (viewport_size.y - total_h - 12.0).max(12.0)),
        );
        popup
            .templates
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                let y = origin.y + header_h + 4.0 + idx as f32 * (row_h + 5.0);
                NodeCreateButtonHit {
                    template_idx: idx,
                    rect_local: Rect::from_min_max(
                        Vec2::new(origin.x + 8.0, y),
                        Vec2::new(origin.x + popup_w - 8.0, y + row_h),
                    ),
                }
            })
            .collect()
    }
    /// Computes clickable viewport-local button rectangles for the active [`PortPickerPopup`].
    pub fn port_picker_buttons(&self, viewport_size: Vec2) -> Vec<PortPickerButtonHit> {
        let Some(popup) = &self.port_picker else {
            return Vec::new();
        };
        let popup_w = 240.0_f32;
        let row_h = 36.0_f32;
        let header_h = 30.0_f32;
        let total_h = header_h + popup.candidates.len() as f32 * (row_h + 6.0) + 10.0;
        let origin = Vec2::new(
            popup
                .screen_pos
                .x
                .clamp(12.0, (viewport_size.x - popup_w - 12.0).max(12.0)),
            popup
                .screen_pos
                .y
                .clamp(12.0, (viewport_size.y - total_h - 12.0).max(12.0)),
        );
        popup
            .candidates
            .iter()
            .enumerate()
            .map(|(idx, cand)| {
                let y = origin.y + header_h + 4.0 + idx as f32 * (row_h + 6.0);
                PortPickerButtonHit {
                    pin: cand.pin,
                    rect_local: Rect::from_min_max(
                        Vec2::new(origin.x + 8.0, y),
                        Vec2::new(origin.x + popup_w - 8.0, y + row_h),
                    ),
                }
            })
            .collect()
    }
}

/// Slot-filling EUI widget that owns the exact canvas viewport rectangle, displays the GPU
/// `ExternalImageId`, and paints all canvas text and interaction overlays.
pub struct StudioCanvasWidget {
    id: WidgetId,
    image_id: ExternalImageId,
    overlay: StudioCanvasOverlay,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioCanvasWidget {
    pub fn new(image_id: ExternalImageId) -> Self {
        Self {
            id: Uuid::new_v4(),
            image_id,
            overlay: StudioCanvasOverlay::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_overlay(&mut self, overlay: StudioCanvasOverlay) -> bool {
        if self.overlay != overlay {
            self.overlay = overlay;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn mark_gpu_frame_dirty(&mut self) {
        self.dirty = true;
    }

    fn color_with_opacity(color: Color32, opacity: f32) -> Color32 {
        let [r, g, b, a] = color.to_rgba();
        let next_a = ((f32::from(a) * opacity.clamp(0.0, 1.0)).round() as u32).min(255) as u8;
        Color32::from_rgba_unmultiplied(r, g, b, next_a)
    }

    fn paint_label(
        &self,
        renderer: &mut Renderer,
        origin_offset: Vec2,
        label: &ProjectedGraphLabel,
    ) {
        if label.opacity <= 0.01 || label.lines.is_empty() {
            return;
        }
        let color = Self::color_with_opacity(label.color, label.opacity);
        let eff_px = label.effective_font_px.clamp(4.0, 64.0);
        let line_h = eff_px * 1.25;

        // Compare tracks visibly:
        // - MSDF/SDF track: continuous matrix scale from unit-zoom raster LOD (`base_px`), zero snap jitter.
        // - ALPHA8 track: quantized integer pixel rasterization (snapped to discrete pixel size).
        let is_alpha8 = label.glyph_mode == GLYPH_MODE_ALPHA8;
        let base_px = (eff_px / label.scale_factor.max(0.05)).clamp(8.0, 28.0);
        let raster_px = if is_alpha8 {
            eff_px.round().clamp(8.0, 48.0)
        } else {
            let lod = renderer.zoom_text_lod(
                base_px,
                label.scale_factor.log2().round().exp2().clamp(0.5, 4.0),
            );
            (base_px * lod).clamp(10.0, 48.0)
        };

        let geometry_scale = eff_px / raster_px;
        for (i, line) in label.lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let x = if label.right_aligned {
                let measured_w = renderer
                    .layout_text(line, raster_px, Vec2::ZERO, None)
                    .bounds
                    .size()
                    .x
                    * geometry_scale;
                origin_offset.x + label.screen_origin.x - measured_w
            } else {
                origin_offset.x + label.screen_origin.x
            };
            let y = origin_offset.y + label.screen_origin.y + i as f32 * line_h;
            let pos = if is_alpha8 {
                Vec2::new(x.round(), y.round())
            } else {
                Vec2::new(x, y)
            };
            renderer.draw_text_with_raster_lod(pos, line, color, eff_px, None, raster_px);
        }
    }

    fn paint_text_compare_card(&self, renderer: &mut Renderer, cmp: &TextCompareOverlay) {
        let card_w = 560.0_f32.min((self.bounds.size().x - 32.0).max(260.0));
        let card_h = 188.0_f32;
        let min = Vec2::new(self.bounds.max.x - card_w - 16.0, self.bounds.min.y + 46.0);
        let rect = Rect::from_min_max(min, min + Vec2::new(card_w, card_h));

        let (bg, border, title_col, sub_col, divider_col) = if cmp.dark_theme {
            (
                Color32::from_rgba_unmultiplied(18, 22, 30, 236),
                Color32::from_rgba_unmultiplied(88, 118, 168, 200),
                Color32::from_rgb(236, 242, 252),
                Color32::from_rgb(154, 174, 204),
                Color32::from_rgba_unmultiplied(72, 86, 112, 180),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(250, 252, 255, 242),
                Color32::from_rgba_unmultiplied(164, 178, 204, 220),
                Color32::from_rgb(20, 26, 36),
                Color32::from_rgb(76, 88, 108),
                Color32::from_rgba_unmultiplied(196, 206, 224, 200),
            )
        };

        renderer.draw_rounded_rect(
            rect,
            CornerRadii::uniform(10.0),
            Some(bg),
            Some(StrokeStyle::new(border, 1.2)),
        );

        let header = format!(
            "Text Zoom Compare · Zoom {:.2}x · Active {:?}{} · Shapes:{} Hits:{}",
            cmp.zoom,
            cmp.active_mode,
            if cmp.settled_alpha8 {
                " (Settled ALPHA8)"
            } else {
                ""
            },
            cmp.shape_invocations,
            cmp.cache_hits
        );
        renderer.draw_text(
            min + Vec2::new(14.0, 10.0),
            &header,
            title_col,
            12.5,
            Some(card_w - 28.0),
        );

        let mid_x = min.x + card_w * 0.5;
        renderer.draw_polyline(
            &[
                Vec2::new(mid_x, min.y + 34.0),
                Vec2::new(mid_x, rect.max.y - 12.0),
            ],
            StrokeStyle::new(divider_col, 1.0),
            false,
        );

        let sample_px = (13.0 * cmp.zoom).clamp(5.0, 34.0);
        let fade_t = ((sample_px - 8.0) / 1.5).clamp(0.0, 1.0);
        let sample_opacity = fade_t * fade_t * (3.0 - 2.0 * fade_t);
        let sample_col = Self::color_with_opacity(title_col, sample_opacity);

        // Left column: MSDF continuous matrix-scaled track
        renderer.draw_text(
            min + Vec2::new(14.0, 38.0),
            "MSDF Track (Unit-Zoom Shaped)",
            Color32::from_rgb(76, 209, 132),
            11.5,
            None,
        );
        if sample_opacity > 0.005 {
            renderer.draw_text_with_raster_lod(
                min + Vec2::new(14.0, 62.0),
                "Principled BSDF · 0.016 ms",
                sample_col,
                sample_px,
                None,
                16.0,
            );
        }
        renderer.draw_text_with_raster_lod(
            min + Vec2::new(14.0, 108.0),
            "Roughness 0.42  |  tnum 123.45",
            sub_col,
            (11.0 * cmp.zoom).clamp(6.0, 24.0),
            None,
            14.0,
        );

        // Right column: ALPHA8 discrete pixel-quantized track
        renderer.draw_text(
            Vec2::new(mid_x + 12.0, min.y + 38.0),
            "ALPHA8 Track (Pixel-Snapped)",
            Color32::from_rgb(245, 194, 66),
            11.5,
            None,
        );
        let snapped_px = sample_px.round().clamp(8.0, 34.0);
        if sample_opacity > 0.005 {
            renderer.draw_text_with_raster_lod(
                Vec2::new((mid_x + 12.0).round(), (min.y + 62.0).round()),
                "Principled BSDF · 0.016 ms",
                sample_col,
                snapped_px,
                None,
                snapped_px,
            );
        }
        let snapped_sub = (11.0 * cmp.zoom).round().clamp(8.0, 24.0);
        renderer.draw_text_with_raster_lod(
            Vec2::new((mid_x + 12.0).round(), (min.y + 108.0).round()),
            "Roughness 0.42  |  tnum 123.45",
            sub_col,
            snapped_sub,
            None,
            snapped_sub,
        );

        let fade_note = format!(
            "Effective: {:.1}px (<8–9px fade opacity: {:.0}%)",
            sample_px,
            sample_opacity * 100.0
        );
        renderer.draw_text(
            min + Vec2::new(14.0, card_h - 24.0),
            &fade_note,
            sub_col,
            11.0,
            None,
        );
    }

    fn paint_port_picker(&self, renderer: &mut Renderer, popup: &PortPickerPopup) {
        let buttons = self.overlay.port_picker_buttons(self.bounds.size());
        if buttons.is_empty() {
            return;
        }
        let first = buttons[0].rect_local;
        let last = buttons[buttons.len() - 1].rect_local;
        let card_rect = Rect::from_min_max(
            self.bounds.min + Vec2::new(first.min.x - 8.0, first.min.y - 34.0),
            self.bounds.min + Vec2::new(first.max.x + 8.0, last.max.y + 8.0),
        );
        let bg = if self.overlay.dark_theme {
            Color32::from_rgba_unmultiplied(24, 30, 42, 245)
        } else {
            Color32::from_rgba_unmultiplied(252, 253, 255, 248)
        };
        let text_col = if self.overlay.dark_theme {
            Color32::from_rgb(238, 244, 255)
        } else {
            Color32::from_rgb(22, 28, 38)
        };
        renderer.draw_rounded_rect(
            card_rect,
            CornerRadii::uniform(10.0),
            Some(bg),
            Some(StrokeStyle::new(Color32::from_rgb(92, 184, 255), 1.5)),
        );
        renderer.draw_text(
            card_rect.min + Vec2::new(10.0, 8.0),
            &format!("Connect to {}:", popup.node_title),
            text_col,
            12.0,
            Some(card_rect.size().x - 20.0),
        );
        for (btn, cand) in buttons.iter().zip(popup.candidates.iter()) {
            let r = Rect::from_min_max(
                self.bounds.min + btn.rect_local.min,
                self.bounds.min + btn.rect_local.max,
            );
            let fill =
                Color32::from_rgba_unmultiplied(cand.color.r(), cand.color.g(), cand.color.b(), 48);
            renderer.draw_rounded_rect(
                r,
                CornerRadii::uniform(7.0),
                Some(fill),
                Some(StrokeStyle::new(cand.color, 1.2)),
            );
            renderer.draw_text(
                r.min + Vec2::new(12.0, 9.0),
                &format!("{}  ({})", cand.label, cand.type_tag),
                text_col,
                12.5,
                Some(r.size().x - 24.0),
            );
        }
    }
}

impl Widget for StudioCanvasWidget {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        // Minimum usable canvas size; VBox LinearSlot(grow: 1.0, Align::Stretch) expands to fill viewport.
        Vec2::new(320.0, 240.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = LayoutConstraints::loose(Vec2::new(
            if max_size.x.is_finite() {
                max_size.x.max(0.0)
            } else {
                320.0
            },
            if max_size.y.is_finite() {
                max_size.y.max(0.0)
            } else {
                240.0
            },
        ))
        .constrain(max_size);
        self.arrange(Rect::from_min_max(origin, origin + size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.size().x <= 1.0 || self.bounds.size().y <= 1.0 {
            return;
        }
        renderer.push_clip(self.bounds);

        // 1. Hardware GPU graph canvas image (Early-Z grid + comments + OBB wires + 96B nodes + 32B pins).
        renderer.draw_external_image(self.image_id, self.bounds, Color32::white());

        let origin = self.bounds.min;

        // 2. Crisp node header color bars (aligned to GPU node top edges & NodeHeaderStyle).
        for hdr in &self.overlay.node_headers {
            let rect =
                Rect::from_min_max(origin + hdr.screen_rect.min, origin + hdr.screen_rect.max);
            let r = hdr.corner_radius;
            match hdr.style {
                NodeHeaderStyle::ColorBar => {
                    let fill = Self::color_with_opacity(hdr.color, hdr.opacity);
                    if r < 2.5 || rect.size().y < 6.0 {
                        renderer.draw_rect(rect, Some(fill), None);
                    } else {
                        renderer.draw_rounded_rect(
                            rect,
                            CornerRadii::new(r, r, 2.0, 2.0),
                            Some(fill),
                            None,
                        );
                    }
                }
                NodeHeaderStyle::Flat => {
                    let subtle = Self::color_with_opacity(hdr.color, hdr.opacity * 0.24);
                    if r < 2.5 || rect.size().y < 6.0 {
                        renderer.draw_rect(rect, Some(subtle), None);
                    } else {
                        renderer.draw_rounded_rect(
                            rect,
                            CornerRadii::new(r, r, 2.0, 2.0),
                            Some(subtle),
                            None,
                        );
                    }
                }
                NodeHeaderStyle::Divider => {
                    let line_y = rect.max.y;
                    let line_col = Self::color_with_opacity(hdr.color, hdr.opacity * 0.9);
                    renderer.draw_polyline(
                        &[
                            Vec2::new(rect.min.x + 6.0, line_y),
                            Vec2::new(rect.max.x - 6.0, line_y),
                        ],
                        StrokeStyle::new(line_col, 2.0),
                        false,
                    );
                }
            }
        }

        // 2b. Optional rotated OBB wireframe overlay (debug inspection of segment culling/packing).
        if !self.overlay.obb_wireframes.is_empty() {
            let obb_stroke = StrokeStyle::new(
                if self.overlay.dark_theme {
                    Color32::from_rgba_unmultiplied(110, 226, 255, 130)
                } else {
                    Color32::from_rgba_unmultiplied(32, 118, 210, 140)
                },
                1.0,
            );
            for quad in &self.overlay.obb_wireframes {
                let pts = [
                    origin + quad[0],
                    origin + quad[1],
                    origin + quad[2],
                    origin + quad[3],
                ];
                renderer.draw_polyline(&pts, obb_stroke, true);
            }
        }

        // 3. Projected zoom-decoupled canvas text (Comment headers, Node titles, Pin labels, Live numbers).
        for label in &self.overlay.labels {
            // Keep comment headers subtly tinted and crisp.
            if label.kind == GraphLabelKind::GroupCommentTitle {
                self.paint_label(renderer, origin, label);
            }
        }
        for label in &self.overlay.labels {
            if label.kind != GraphLabelKind::GroupCommentTitle {
                self.paint_label(renderer, origin, label);
            }
        }

        // 4. Diagnostic badges (`DIAG-ERR` / `frame.pc` highlight pills).
        for badge in &self.overlay.diagnostics {
            let pos = origin + badge.screen_pos;
            let measured_w = renderer
                .layout_text(&badge.label, 10.5, Vec2::ZERO, None)
                .bounds
                .size()
                .x;
            let w = (measured_w + 16.0).max(58.0);
            let pill = Rect::from_min_max(pos, pos + Vec2::new(w, 20.0));
            renderer.draw_rounded_rect(pill, CornerRadii::uniform(6.0), Some(badge.color), None);
            renderer.draw_text(
                pos + Vec2::new(8.0, 4.0),
                &badge.label,
                Color32::white(),
                10.5,
                None,
            );
        }

        // 4.5. Retracting wire animations after disconnection.
        for rw in &self.overlay.retracting_wires {
            if rw.points_screen.len() >= 2 && rw.opacity > 0.01 {
                let pts: Vec<Vec2> = rw.points_screen.iter().map(|&p| origin + p).collect();
                renderer.draw_polyline_aa(
                    &pts,
                    StrokeStyle::new(
                        Self::color_with_opacity(rw.color, rw.opacity),
                        rw.width_px,
                    ),
                );
            }
        }

        // 4.6. Node deletion dissolve ghosts & particles.
        if let Some(d) = &self.overlay.dissolve {
            paint_dissolving_nodes(
                renderer,
                self.bounds,
                &d.camera,
                &d.ghosts,
                &d.config,
                self.overlay.dark_theme,
                d.canvas_bg,
            );
        }

        // 5. Interactive wire drag preview curve.
        if let Some(preview) = &self.overlay.wire_preview {
            let [p0, p1, p2, p3] =
                wire_span_control_points(preview.start_screen, preview.end_screen, preview.tension);
            let pts: Vec<Vec2> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0;
                    let pt = math::algorithm::discrete::de_casteljau_2d(&[p0, p1, p2, p3], t);
                    origin + Vec2::new(pt.x, pt.y)
                })
                .collect();
            let col = if preview.valid {
                preview.color
            } else {
                Color32::from_rgb(246, 84, 88)
            };
            renderer.draw_polyline_aa(&pts, StrokeStyle::new(col, 2.6));
        }

        // 5b. Pin distance-field attraction / repulsion ring cue.
        if let Some(pf) = &self.overlay.pin_field {
            let c = origin + pf.screen_pos;
            let fill = Self::color_with_opacity(pf.color, (pf.intensity * 0.28).clamp(0.06, 0.35));
            let stroke =
                Self::color_with_opacity(pf.color, (0.45 + pf.intensity * 0.55).clamp(0.4, 1.0));
            renderer.draw_circle(
                c,
                pf.radius_px.max(8.0),
                Some(fill),
                Some(StrokeStyle::new(
                    stroke,
                    if pf.is_repulsion { 2.0 } else { 1.6 },
                )),
            );
        }

        // 5c. Marquee box selection rect (green for Crossing/Intersect, blue for Contain/Window).
        if let Some(m) = self.overlay.marquee_rect {
            let mr = Rect::from_min_max(origin + m.min, origin + m.max);
            let (fill, stroke) = if self.overlay.marquee_crossing {
                (
                    Color32::from_rgba_unmultiplied(76, 209, 132, 36),
                    Color32::from_rgba_unmultiplied(88, 224, 146, 220),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(64, 152, 255, 36),
                    Color32::from_rgba_unmultiplied(92, 184, 255, 220),
                )
            };
            renderer.draw_rounded_rect(
                mr,
                CornerRadii::uniform(4.0),
                Some(fill),
                Some(StrokeStyle::new(stroke, 1.3)),
            );
        }

        // 5d. Drop-on-empty-canvas quick node creation popup.
        if let Some(popup) = &self.overlay.node_create_popup {
            let buttons = self.overlay.node_create_buttons(self.bounds.size());
            if !buttons.is_empty() {
                let first = buttons[0].rect_local;
                let last = buttons[buttons.len() - 1].rect_local;
                let card = Rect::from_min_max(
                    origin + Vec2::new(first.min.x - 8.0, first.min.y - 32.0),
                    origin + Vec2::new(first.max.x + 8.0, last.max.y + 8.0),
                );
                let (bg, fg) = if self.overlay.dark_theme {
                    (
                        Color32::from_rgba_unmultiplied(22, 28, 38, 245),
                        Color32::from_rgb(236, 242, 252),
                    )
                } else {
                    (
                        Color32::from_rgba_unmultiplied(252, 253, 255, 248),
                        Color32::from_rgb(22, 28, 38),
                    )
                };
                renderer.draw_rounded_rect(
                    card,
                    CornerRadii::uniform(10.0),
                    Some(bg),
                    Some(StrokeStyle::new(Color32::from_rgb(92, 184, 255), 1.4)),
                );
                renderer.draw_text(
                    card.min + Vec2::new(10.0, 8.0),
                    "Create Node Here:",
                    fg,
                    11.5,
                    Some(card.size().x - 20.0),
                );
                for (btn, tmpl) in buttons.iter().zip(popup.templates.iter()) {
                    let r = Rect::from_min_max(
                        origin + btn.rect_local.min,
                        origin + btn.rect_local.max,
                    );
                    let fill = Color32::from_rgba_unmultiplied(
                        tmpl.color.r(),
                        tmpl.color.g(),
                        tmpl.color.b(),
                        42,
                    );
                    renderer.draw_rounded_rect(
                        r,
                        CornerRadii::uniform(6.0),
                        Some(fill),
                        Some(StrokeStyle::new(tmpl.color, 1.1)),
                    );
                    renderer.draw_text(
                        r.min + Vec2::new(10.0, 7.0),
                        &format!("+ {} ({})", tmpl.title, tmpl.category),
                        fg,
                        11.5,
                        Some(r.size().x - 16.0),
                    );
                }
            }
        }

        // 6. Tablet anti-occlusion overlays: 42px magnetic snap ring, 56px offset crosshair reticle, pin bubble.
        if let Some((center_local, radius)) = self.overlay.magnetic_snap_ring {
            renderer.draw_circle(
                origin + center_local,
                radius,
                Some(Color32::from_rgba_unmultiplied(92, 184, 255, 28)),
                Some(StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(92, 184, 255, 160),
                    1.4,
                )),
            );
        }
        if let Some((finger, reticle)) = self.overlay.tablet_finger_and_reticle {
            let f_abs = origin + finger;
            let r_abs = origin + reticle;
            renderer.draw_polyline_aa(
                &[f_abs, r_abs],
                StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 214, 102, 150), 1.2),
            );
            let cross = 9.0;
            let reticle_col = Color32::from_rgb(255, 214, 102);
            renderer.draw_circle(r_abs, 6.0, None, Some(StrokeStyle::new(reticle_col, 1.5)));
            renderer.draw_polyline(
                &[r_abs - Vec2::new(cross, 0.0), r_abs + Vec2::new(cross, 0.0)],
                StrokeStyle::new(reticle_col, 1.4),
                false,
            );
            renderer.draw_polyline(
                &[r_abs - Vec2::new(0.0, cross), r_abs + Vec2::new(0.0, cross)],
                StrokeStyle::new(reticle_col, 1.4),
                false,
            );
        }
        if let Some(bubble) = &self.overlay.pin_bubble {
            let (tag_str, border_col) = match &bubble.decision {
                ConnectDecision::Allow => ("OK", Color32::from_rgb(76, 209, 132)),
                ConnectDecision::AllowWithConversion { label } => {
                    (label.as_str(), Color32::from_rgb(245, 194, 66))
                }
                ConnectDecision::Reject { .. } => ("Incompatible", Color32::from_rgb(246, 68, 76)),
            };
            let text = format!("{} ({}) · {}", bubble.label, bubble.type_tag, tag_str);
            let bw = (text.chars().count() as f32 * 7.2 + 20.0).max(110.0);
            let b_min = origin + bubble.screen_pos - Vec2::new(bw * 0.5, 22.0);
            let rect = Rect::from_min_max(b_min, b_min + Vec2::new(bw, 24.0));
            renderer.draw_rounded_rect(
                rect,
                CornerRadii::uniform(6.0),
                Some(Color32::from_rgba_unmultiplied(18, 22, 30, 238)),
                Some(StrokeStyle::new(border_col, 1.3)),
            );
            renderer.draw_text(
                b_min + Vec2::new(10.0, 5.0),
                &text,
                Color32::white(),
                11.5,
                None,
            );
        }

        // 7. Tablet Port Picker Popup (large clickable buttons).
        if let Some(popup) = &self.overlay.port_picker {
            self.paint_port_picker(renderer, popup);
        }

        // 8. Dedicated TextZoomCompare side-by-side card.
        if let Some(cmp) = &self.overlay.text_compare {
            self.paint_text_compare_card(renderer, cmp);
        }

        // 8.5. Alt/Option disconnect cursor indicator (red circle + X).
        if let Some(dc) = self.overlay.disconnect_cursor {
            let c = origin + dc;
            renderer.draw_circle(
                c,
                9.5,
                Some(Color32::from_rgba_unmultiplied(246, 68, 76, 42)),
                Some(StrokeStyle::new(Color32::from_rgb(246, 68, 76), 1.6)),
            );
            let x_stroke = StrokeStyle::new(Color32::from_rgb(246, 68, 76), 1.7);
            renderer.draw_polyline_aa(
                &[c + Vec2::new(-4.5, -4.5), c + Vec2::new(4.5, 4.5)],
                x_stroke,
            );
            renderer.draw_polyline_aa(
                &[c + Vec2::new(4.5, -4.5), c + Vec2::new(-4.5, 4.5)],
                x_stroke,
            );
        }

        // 9. 顶部场景提示条（按中英文宽度分别估算，确保单行不换行）。
        if let Some(banner) = &self.overlay.page_banner {
            let text_w: f32 = banner
                .chars()
                .map(|ch| if ch.is_ascii() { 6.6 } else { 12.2 })
                .sum();
            let bw = (text_w + 24.0).min((self.bounds.size().x - 28.0).max(160.0));
            let b_min = origin + Vec2::new(14.0, 12.0);
            let rect = Rect::from_min_max(b_min, b_min + Vec2::new(bw, 26.0));
            let (bg, fg) = if self.overlay.dark_theme {
                (
                    Color32::from_rgba_unmultiplied(20, 26, 36, 212),
                    Color32::from_rgb(206, 220, 242),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(250, 252, 255, 226),
                    Color32::from_rgb(36, 48, 66),
                )
            };
            renderer.draw_rounded_rect(rect, CornerRadii::uniform(6.0), Some(bg), None);
            renderer.draw_text(
                b_min + Vec2::new(12.0, 6.0),
                banner,
                fg,
                11.5,
                Some(bw - 20.0),
            );
        }

        // 9b. Compact corner HUD badge (bottom-right of canvas: FPS, Zoom, Segs, VRAM, Dirty).
        if let Some(hud) = &self.overlay.corner_hud {
            let max_hw = (self.bounds.size().x - 28.0).max(0.0);
            let hw = (hud.chars().count() as f32 * 6.5 + 22.0).min(max_hw);
            if hw > 16.0 {
                let h_min = Vec2::new(self.bounds.max.x - hw - 12.0, self.bounds.max.y - 34.0);
                let rect = Rect::from_min_max(h_min, h_min + Vec2::new(hw, 24.0));
                let (bg, fg) = if self.overlay.dark_theme {
                    (
                        Color32::from_rgba_unmultiplied(16, 20, 28, 214),
                        Color32::from_rgb(196, 214, 238),
                    )
                } else {
                    (
                        Color32::from_rgba_unmultiplied(250, 252, 255, 228),
                        Color32::from_rgb(36, 48, 66),
                    )
                };
                renderer.draw_rounded_rect(rect, CornerRadii::uniform(6.0), Some(bg), None);
                renderer.draw_text(
                    h_min + Vec2::new(10.0, 5.5),
                    hud,
                    fg,
                    10.8,
                    Some((hw - 16.0).max(0.0)),
                );
            }
        }

        // 10. Non-silent GPU error banner if encode ever fails.
        if let Some(err) = &self.overlay.gpu_error {
            let rect = Rect::from_min_max(
                origin + Vec2::new(16.0, self.bounds.size().y - 46.0),
                Vec2::new(self.bounds.max.x - 16.0, self.bounds.max.y - 12.0),
            );
            renderer.draw_rounded_rect(
                rect,
                CornerRadii::uniform(8.0),
                Some(Color32::from_rgba_unmultiplied(196, 36, 44, 240)),
                Some(StrokeStyle::new(Color32::from_rgb(255, 160, 164), 1.5)),
            );
            renderer.draw_text(
                rect.min + Vec2::new(12.0, 9.0),
                &format!("GPU ERROR: {err}"),
                Color32::white(),
                12.5,
                Some(rect.size().x - 24.0),
            );
        }

        renderer.pop_clip();
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn handle_event(&mut self, _ctx: &mut eui::EventContext<'_>, _event: &eui::UiEvent) {}

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_visible: true,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl BoundedSemanticsWidget for StudioCanvasWidget {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            label: Some("Graph Canvas Viewport".into()),
            read_only: false,
            ..WidgetSemantics::default()
        }
    }
}

impl WidgetSurface for StudioCanvasWidget {
    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange(rect);
        self.layout_dirty = false;
    }
}
