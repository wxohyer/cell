//! Interactive orbital horizon sun-arc control for procedural sky time-of-day.
use crate::model_lighting::{
    DEFAULT_SKY_TIME_HOURS, SKY_TIME_MAX_HOURS, SKY_TIME_MIN_HOURS, SkySettings, format_sky_time,
    sky_time_to_elevation_and_rotation_deg,
};
use eui::renderer::StrokeStyle;
use eui::{
    EventContext, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind, Renderer,
    UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId,
    WidgetInvalidation, WidgetPolicy,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::f32::consts::PI;
use std::time::Duration;
use web_time::Instant;

const ARC_INSET_X: f32 = 16.0;
const ARC_EDGE_Y_RATIO: f32 = 0.67;
const ARC_RISE_RATIO: f32 = 0.21;
const CORNER_RADIUS: f32 = 6.0;
const WHEEL_STEP_HOURS: f32 = 0.25;
const DOUBLE_CLICK_MAX_INTERVAL: Duration = Duration::from_millis(320);
const DOUBLE_CLICK_MAX_DISTANCE_SQ: f32 = 36.0;

pub(super) struct SkyArcControl {
    id: WidgetId,
    bounds: Rect,
    time_hours: f32,
    sky: SkySettings,
    hovered: bool,
    dragging: bool,
    dirty: bool,
    border_color: Color32,
    last_click: Option<(Instant, Vec2)>,
}

impl SkyArcControl {
    pub(super) fn new(time_hours: f32, sky: SkySettings) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            time_hours: time_hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS),
            sky,
            hovered: false,
            dragging: false,
            dirty: true,
            border_color: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
            last_click: None,
        }
    }

    pub(super) fn set_state(&mut self, time_hours: f32, sky: SkySettings) {
        let clamped = time_hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS);
        if (self.time_hours - clamped).abs() > 1e-4 || self.sky != sky {
            self.time_hours = clamped;
            self.sky = sky;
            self.dirty = true;
        }
    }

    #[cfg(test)]
    pub(super) fn time_hours(&self) -> f32 {
        self.time_hours
    }

    fn normalized_time(&self) -> f32 {
        ((self.time_hours - SKY_TIME_MIN_HOURS) / (SKY_TIME_MAX_HOURS - SKY_TIME_MIN_HOURS))
            .clamp(0.0, 1.0)
    }

    fn arc_span(&self) -> (f32, f32) {
        let left = self.bounds.min.x + ARC_INSET_X;
        let right = (self.bounds.max.x - ARC_INSET_X).max(left + 1.0);
        (left, right)
    }

    fn arc_y_at_x(&self, x: f32) -> f32 {
        let (left, right) = self.arc_span();
        let center_x = 0.5 * (left + right);
        let half_span = (0.5 * (right - left)).max(1.0);
        let u = (x - center_x) / half_span;
        let edge_y = self.bounds.min.y + self.bounds.height() * ARC_EDGE_Y_RATIO;
        let rise = (self.bounds.height() * ARC_RISE_RATIO).clamp(14.0, 26.0);
        let apex_y = edge_y - rise;
        apex_y + rise * u * u
    }

    fn arc_tangent_at_x(&self, x: f32) -> Vec2 {
        let (left, right) = self.arc_span();
        let center_x = 0.5 * (left + right);
        let half_span = (0.5 * (right - left)).max(1.0);
        let rise = (self.bounds.height() * ARC_RISE_RATIO).clamp(14.0, 26.0);
        let dy_dx = (2.0 * rise * (x - center_x)) / (half_span * half_span);
        Vec2::new(1.0, dy_dx).normalize_or_zero()
    }

    fn arc_point(&self, t: f32) -> Vec2 {
        let t = t.clamp(0.0, 1.0);
        let (left, right) = self.arc_span();
        let x = left + (right - left) * t;
        Vec2::new(x, self.arc_y_at_x(x))
    }

    fn hours_from_x(&self, x: f32) -> f32 {
        let (left, right) = self.arc_span();
        let t = ((x - left) / (right - left)).clamp(0.0, 1.0);
        SKY_TIME_MIN_HOURS + t * (SKY_TIME_MAX_HOURS - SKY_TIME_MIN_HOURS)
    }

    fn contains(&self, pos: Vec2) -> bool {
        pos.x >= self.bounds.min.x
            && pos.x <= self.bounds.max.x
            && pos.y >= self.bounds.min.y
            && pos.y <= self.bounds.max.y
    }

    fn set_time_and_emit(&mut self, ctx: &mut EventContext<'_>, next_hours: f32) {
        let clamped = next_hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS);
        if (clamped - self.time_hours).abs() > 1e-3 {
            self.time_hours = clamped;
            self.dirty = true;
            ctx.emit_action_value(
                UiActionKind::ValueChanged,
                UiActionValue::Number(f64::from(clamped)),
            );
        }
    }

    fn update_from_pointer(&mut self, ctx: &mut EventContext<'_>, position: Vec2) {
        if !position.x.is_finite() {
            return;
        }
        let next = self.hours_from_x(position.x);
        self.set_time_and_emit(ctx, next);
    }

    fn rounded_bottom_y(&self, x: f32) -> f32 {
        let r = CORNER_RADIUS.min(self.bounds.width() * 0.5).min(self.bounds.height() * 0.5);
        let dist_left = (x - self.bounds.min.x).max(0.0);
        let dist_right = (self.bounds.max.x - x).max(0.0);
        let edge_dist = dist_left.min(dist_right);
        if edge_dist >= r {
            self.bounds.max.y
        } else {
            let dx = r - edge_dist;
            let dy = (r * r - dx * dx).max(0.0).sqrt();
            self.bounds.max.y - r + dy
        }
    }

    fn render_sky_backdrop(&self, renderer: &mut Renderer, elevation_factor: f32) {
        let mut preview_sky = self.sky;
        let (elev, _) = sky_time_to_elevation_and_rotation_deg(self.time_hours);
        preview_sky.set(crate::model_lighting::SkyField::Elevation, elev);
        let sample = preview_sky.sampler(0.03);
        let raw_top = tonemap_aces(sample([0.0, 0.92, 0.39]));
        let raw_mid = tonemap_aces(sample([0.0, 0.42, 0.91]));
        let raw_horizon = tonemap_aces(sample([0.0, 0.04, 0.999]));

        // Keep physical sky hue while deepening the zenith so the sunrise glow reads crisply.
        let deep_zenith = lerp_color(
            Color32::from_rgb(13, 14, 21),
            Color32::from_rgb(18, 28, 46),
            elevation_factor,
        );
        let warm_horizon_tint = lerp_color(
            Color32::from_rgb(122, 62, 34),
            Color32::from_rgb(112, 134, 166),
            elevation_factor,
        );
        let sky_top = lerp_color(raw_top, deep_zenith, 0.58);
        let sky_mid = lerp_color(raw_mid, deep_zenith, 0.36);
        let sky_horizon = lerp_color(raw_horizon, warm_horizon_tint, 0.22);

        let ground_base = Color32::from_rgb(18, 17, 20);
        renderer.draw_linear_gradient_rounded(
            self.bounds,
            &[
                (0.0, sky_top),
                (0.36, sky_mid),
                (0.68, sky_horizon),
                (0.84, ground_base),
                (1.0, Color32::from_rgb(13, 12, 15)),
            ],
            180.0,
            CORNER_RADIUS,
        );
    }

    fn render_sun_bloom(
        &self,
        renderer: &mut Renderer,
        sun: Vec2,
        elevation_factor: f32,
        boost: f32,
    ) {
        let outer_color = lerp_color(
            Color32::from_rgb(255, 114, 38),
            Color32::from_rgb(255, 218, 148),
            elevation_factor,
        );
        let mid_color = lerp_color(
            Color32::from_rgb(255, 174, 78),
            Color32::from_rgb(255, 238, 194),
            elevation_factor,
        );
        let inner_color = lerp_color(
            Color32::from_rgb(255, 232, 184),
            Color32::from_rgb(255, 250, 234),
            elevation_factor,
        );

        let bloom_layers: [(f32, Color32, f32); 7] = [
            (46.0, outer_color, 11.0),
            (35.0, outer_color, 16.0),
            (26.0, mid_color, 24.0),
            (18.5, mid_color, 36.0),
            (13.0, inner_color, 54.0),
            (8.8, inner_color, 84.0),
            (5.8, Color32::from_rgb(255, 250, 238), 125.0),
        ];
        for (radius, color, alpha) in bloom_layers {
            let a = (alpha * boost).clamp(0.0, 255.0).round() as u8;
            renderer.draw_circle(
                sun,
                radius * (0.94 + 0.06 * boost),
                Some(with_alpha(color, a)),
                None,
            );
        }

        // Broad atmospheric horizon wash along the orbital arc right above the rim.
        let segments = 40;
        let width = self.bounds.width().max(1.0);
        let mut wash_pts = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let f = i as f32 / segments as f32;
            let x = self.bounds.min.x + width * f;
            let y = self.arc_y_at_x(x) - 2.5;
            let d = (x - sun.x) / (width * 0.28);
            let g = (-d * d).exp();
            let a = (g * 78.0 * boost).clamp(0.0, 255.0).round() as u8;
            let c = lerp_color(outer_color, mid_color, g);
            wash_pts.push((Vec2::new(x, y), with_alpha(c, a)));
        }
        renderer.draw_colored_polyline_aa(&wash_pts, 11.0, false, false, false);
    }

    fn render_lower_horizon_mask(&self, renderer: &mut Renderer, sun: Vec2, elevation_factor: f32) {
        let segments = 44;
        let width = self.bounds.width().max(1.0);
        let base_dark = Color32::from_rgb(17, 16, 19);
        let warm_spill = lerp_color(
            Color32::from_rgb(36, 24, 19),
            Color32::from_rgb(30, 29, 32),
            elevation_factor,
        );

        for i in 0..segments {
            let f0 = i as f32 / segments as f32;
            let f1 = (i + 1) as f32 / segments as f32;
            let x0 = self.bounds.min.x + width * f0;
            let x1 = (self.bounds.min.x + width * f1 + if i + 1 < segments { 0.45 } else { 0.0 })
                .min(self.bounds.max.x);
            let y0 = self.arc_y_at_x(x0);
            let y1 = self.arc_y_at_x(x1);
            let by0 = self.rounded_bottom_y(x0);
            let by1 = self.rounded_bottom_y(x1);

            let xm = 0.5 * (x0 + x1);
            let d = (xm - sun.x) / (width * 0.26);
            let spill = (-d * d).exp() * 0.85;
            let fill = lerp_color(base_dark, warm_spill, spill);

            renderer.draw_polygon(
                &[
                    Vec2::new(x0, y0),
                    Vec2::new(x1, y1),
                    Vec2::new(x1, by1),
                    Vec2::new(x0, by0),
                ],
                Some(fill),
                None,
            );
        }
    }

    fn render_horizon_rim_and_sun(
        &self,
        renderer: &mut Renderer,
        sun: Vec2,
        elevation_factor: f32,
        boost: f32,
    ) {
        let segments = 48;
        let width = self.bounds.width().max(1.0);
        let warm_rim = lerp_color(
            Color32::from_rgb(255, 166, 76),
            Color32::from_rgb(255, 232, 178),
            elevation_factor,
        );
        let hot_rim = Color32::from_rgb(255, 252, 244);
        let cool_edge = Color32::from_rgb(218, 224, 236);

        let mut halo_pts = Vec::with_capacity(segments + 1);
        let mut rim_pts = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let f = i as f32 / segments as f32;
            let x = self.bounds.min.x + width * f;
            let pos = Vec2::new(x, self.arc_y_at_x(x));
            let d_wide = (x - sun.x) / (width * 0.25);
            let d_tight = (x - sun.x) / (width * 0.11);
            let g_wide = (-d_wide * d_wide).exp();
            let g_tight = (-d_tight * d_tight).exp();

            let halo_a = (g_wide * 120.0 * boost).clamp(0.0, 255.0).round() as u8;
            halo_pts.push((pos, with_alpha(lerp_color(warm_rim, hot_rim, g_tight), halo_a)));

            let rim_rgb = lerp_color(lerp_color(cool_edge, warm_rim, g_wide), hot_rim, g_tight);
            let rim_a = (36.0 + g_wide * 135.0 + g_tight * 84.0) * boost.min(1.1);
            rim_pts.push((pos, with_alpha(rim_rgb, rim_a.clamp(0.0, 255.0).round() as u8)));
        }
        renderer.draw_colored_polyline_aa(&halo_pts, 3.2, false, false, false);
        renderer.draw_colored_polyline_aa(&rim_pts, 1.3, false, false, false);

        // Horizontal tangent flare streak right on the sun.
        let tangent = self.arc_tangent_at_x(sun.x);
        let flare_half = if self.dragging { 22.0 } else if self.hovered { 19.0 } else { 16.0 };
        let flare_pts = [
            (sun - tangent * flare_half, with_alpha(warm_rim, 0)),
            (sun - tangent * (flare_half * 0.42), with_alpha(hot_rim, 165)),
            (sun, with_alpha(hot_rim, 255)),
            (sun + tangent * (flare_half * 0.42), with_alpha(hot_rim, 165)),
            (sun + tangent * flare_half, with_alpha(warm_rim, 0)),
        ];
        renderer.draw_colored_polyline_aa(&flare_pts, 2.0, false, true, true);

        // Crisp incandescent sun core perched on the horizon rim.
        let core_r = if self.dragging {
            5.6
        } else if self.hovered {
            5.0
        } else {
            4.5
        };
        renderer.draw_circle(
            sun,
            core_r + 1.8,
            Some(with_alpha(warm_rim, if self.dragging { 125 } else { 88 })),
            None,
        );
        renderer.draw_circle(
            sun,
            core_r,
            Some(Color32::from_rgb(255, 252, 245)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 255, 255, 235),
                1.0,
            )),
        );
    }

    fn render_tick_ruler(&self, renderer: &mut Renderer, t: f32, elevation_factor: f32) {
        let warm_tick = lerp_color(
            Color32::from_rgb(255, 196, 128),
            Color32::from_rgb(255, 238, 200),
            elevation_factor,
        );
        let dim_tick = Color32::from_rgb(176, 182, 196);

        let total_ticks = 48; // 6:00..18:00 in 15-minute steps
        for i in 0..=total_ticks {
            let tick_t = i as f32 / total_ticks as f32;
            let p = self.arc_point(tick_t);
            let is_major = i % 12 == 0;
            let is_hour = i % 4 == 0;

            let dist = (tick_t - t) / 0.14;
            let glow = (-dist * dist).exp();

            let (len, width, base_alpha, glow_alpha) = if is_major {
                (9.0, 1.15, 76.0, 165.0)
            } else if is_hour {
                (6.0, 0.95, 48.0, 130.0)
            } else {
                (3.8, 0.8, 26.0, 96.0)
            };

            let alpha = (base_alpha + glow * glow_alpha).clamp(0.0, 255.0).round() as u8;
            let color = with_alpha(lerp_color(dim_tick, warm_tick, glow), alpha);
            let y0 = p.y + 4.0;
            let y1 = (y0 + len).min(self.bounds.max.y - 14.0);
            if y1 > y0 + 0.5 {
                renderer.draw_polyline_aa(
                    &[Vec2::new(p.x, y0), Vec2::new(p.x, y1)],
                    StrokeStyle::new(color, width),
                );
            }
        }

        // Precision indicator hairline directly under the active sun while hovering/dragging.
        if self.hovered || self.dragging {
            let sun = self.arc_point(t);
            let alpha = if self.dragging { 220 } else { 135 };
            let y0 = sun.y + 3.0;
            let y1 = (y0 + 12.0).min(self.bounds.max.y - 13.5);
            if y1 > y0 {
                renderer.draw_polyline_aa(
                    &[Vec2::new(sun.x, y0), Vec2::new(sun.x, y1)],
                    StrokeStyle::new(with_alpha(Color32::from_rgb(255, 244, 218), alpha), 1.25),
                );
            }
        }
    }

    fn render_labels_and_pill(&self, renderer: &mut Renderer, t: f32) {
        // Aligned bottom hour markers ("06", "09", "12", "15", "18").
        let label_y = self.bounds.max.y - 14.0;
        let markers = [
            (0.0_f32, "06"),
            (0.25, "09"),
            (0.5, "12"),
            (0.75, "15"),
            (1.0, "18"),
        ];
        for (marker_t, text) in markers {
            let x = self.arc_point(marker_t).x;
            let dist = (marker_t - t) / 0.16;
            let glow = (-dist * dist).exp();
            let alpha = (105.0 + glow * 135.0).clamp(0.0, 255.0).round() as u8;
            let color = with_alpha(
                lerp_color(
                    Color32::from_rgb(196, 202, 214),
                    Color32::from_rgb(255, 240, 212),
                    glow,
                ),
                alpha,
            );
            renderer.draw_text(Vec2::new(x - 6.0, label_y), text, color, 9.5, None);
        }

        // Top-left frosted glass time + phase pill ("14:30 · 午后").
        let time_text = format_sky_time(self.time_hours);
        let phase = sky_phase_label(self.time_hours);
        let pill_text = format!("{time_text} · {phase}");
        let pill_w = if phase.chars().count() >= 4 {
            106.0
        } else {
            84.0
        };
        let pill = Rect::from_min_max(
            self.bounds.min + Vec2::new(8.0, 7.0),
            self.bounds.min + Vec2::new(8.0 + pill_w, 25.0),
        );
        renderer.draw_rounded_rect_aa(
            pill,
            CornerRadii::same(5.0),
            Some(Color32::from_rgba_unmultiplied(14, 17, 24, 168)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 255, 255, 42),
                1.0,
            )),
        );
        renderer.draw_text(
            pill.min + Vec2::new(6.5, 2.5),
            &pill_text,
            Color32::from_rgb(242, 245, 250),
            10.5,
            None,
        );
    }
}

fn sky_phase_label(time_hours: f32) -> &'static str {
    if time_hours < 7.25 {
        "日出"
    } else if time_hours < 9.5 {
        "清晨"
    } else if time_hours < 11.25 {
        "上午"
    } else if time_hours < 13.5 {
        "正午"
    } else if time_hours < 16.25 {
        "午后"
    } else if time_hours < 17.25 {
        "黄金时刻"
    } else {
        "日落"
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn with_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

fn tonemap_aces(rgb: [f32; 3]) -> Color32 {
    let ch = rgb.map(|v| {
        let v = (v * 0.72).max(0.0);
        let mapped = (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14);
        (mapped.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8
    });
    Color32::from_rgb(ch[0], ch[1], ch[2])
}

impl Widget for SkyArcControl {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(220.0, 112.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(constraints.max.x.min(320.0), 112.0))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        let next = theme.palette.border;
        if self.border_color != next {
            self.border_color = next;
            self.dirty = true;
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let bounds = self.bounds;
        if bounds.width() <= 4.0 || bounds.height() <= 4.0 {
            return;
        }

        let t = self.normalized_time();
        let sun = self.arc_point(t);
        let elevation_factor = (t * PI).sin().clamp(0.0, 1.0);
        let boost = if self.dragging {
            1.16
        } else if self.hovered {
            1.07
        } else {
            1.0
        };

        renderer.push_clip(bounds);
        self.render_sky_backdrop(renderer, elevation_factor);
        self.render_sun_bloom(renderer, sun, elevation_factor, boost);
        self.render_lower_horizon_mask(renderer, sun, elevation_factor);
        self.render_horizon_rim_and_sun(renderer, sun, elevation_factor, boost);
        self.render_tick_ruler(renderer, t, elevation_factor);
        self.render_labels_and_pill(renderer, t);

        // Subtle outer hairline border.
        let border = if self.dragging {
            Color32::from_rgba_unmultiplied(255, 226, 178, 96)
        } else if self.hovered {
            Color32::from_rgba_unmultiplied(255, 255, 255, 58)
        } else {
            self.border_color
        };
        renderer.draw_rounded_rect_aa(
            bounds,
            CornerRadii::same(CORNER_RADIUS),
            None,
            Some(StrokeStyle::new(border, 1.0)),
        );
        renderer.pop_clip();
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => match pointer.kind {
                PointerEventKind::Enter => {
                    if !self.hovered {
                        self.hovered = true;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Leave => {
                    if self.hovered {
                        self.hovered = false;
                        self.dirty = true;
                    }
                }
                PointerEventKind::Down
                    if pointer.button == PointerButton::Primary && self.contains(pointer.position) =>
                {
                    let now = Instant::now();
                    let is_double_click = self.last_click.is_some_and(|(prev_time, prev_pos)| {
                        now.saturating_duration_since(prev_time) <= DOUBLE_CLICK_MAX_INTERVAL
                            && (pointer.position - prev_pos).length_squared()
                                <= DOUBLE_CLICK_MAX_DISTANCE_SQ
                    });
                    if is_double_click {
                        self.last_click = None;
                        self.dragging = false;
                        self.set_time_and_emit(ctx, DEFAULT_SKY_TIME_HOURS);
                    } else {
                        self.last_click = Some((now, pointer.position));
                        self.dragging = true;
                        self.dirty = true;
                        ctx.capture_pointer();
                        self.update_from_pointer(ctx, pointer.position);
                    }
                    ctx.stop_propagation();
                }
                PointerEventKind::Move if self.dragging => {
                    self.update_from_pointer(ctx, pointer.position);
                    ctx.stop_propagation();
                }
                PointerEventKind::Up
                    if self.dragging && pointer.button == PointerButton::Primary =>
                {
                    self.update_from_pointer(ctx, pointer.position);
                    self.dragging = false;
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                PointerEventKind::Cancel if self.dragging => {
                    self.dragging = false;
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                _ => {}
            },
            UiEventKind::Wheel(wheel) if self.contains(wheel.position) => {
                let raw_delta = if wheel.delta.x.abs() > wheel.delta.y.abs() {
                    wheel.delta.x
                } else {
                    -wheel.delta.y
                };
                if raw_delta.abs() > f32::EPSILON {
                    let step = raw_delta.signum() * WHEEL_STEP_HOURS;
                    self.set_time_and_emit(ctx, self.time_hours + step);
                    ctx.stop_propagation();
                }
            }
            _ => {}
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: FocusPolicy::Click,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for SkyArcControl {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_lighting::DEFAULT_SKY_TIME_HOURS;
    use eui::{PointerEvent, UiWheelEvent};

    #[test]
    fn sky_arc_maps_horizontal_positions_and_clamps_time() {
        let mut arc = SkyArcControl::new(DEFAULT_SKY_TIME_HOURS, SkySettings::default());
        arc.layout(Vec2::ZERO, Vec2::new(232.0, 112.0));
        assert!((arc.time_hours() - 14.5).abs() < 1e-4);
        assert_eq!(format_sky_time(arc.time_hours()), "14:30");
        assert!((arc.hours_from_x(ARC_INSET_X) - 6.0).abs() < 1e-4);
        assert!((arc.hours_from_x(116.0) - 12.0).abs() < 1e-4);
        assert!((arc.hours_from_x(232.0 - ARC_INSET_X) - 18.0).abs() < 1e-4);
        let (elev_noon, rot_noon) = sky_time_to_elevation_and_rotation_deg(12.0);
        let (elev_morning, _) = sky_time_to_elevation_and_rotation_deg(7.0);
        assert!(elev_noon > elev_morning);
        assert!(rot_noon.abs() < 1e-4);
        arc.set_state(24.0, SkySettings::default());
        assert!((arc.time_hours() - 18.0).abs() < 1e-4);
        arc.set_state(2.0, SkySettings::default());
        assert!((arc.time_hours() - 6.0).abs() < 1e-4);
    }

    #[test]
    fn sky_arc_low_curvature_geometry_and_phase_labels() {
        let mut arc = SkyArcControl::new(12.0, SkySettings::default());
        arc.layout(Vec2::ZERO, Vec2::new(232.0, 112.0));
        let left = arc.arc_point(0.0);
        let mid = arc.arc_point(0.5);
        let right = arc.arc_point(1.0);
        assert!((left.y - right.y).abs() < 1e-3);
        assert!(mid.y < left.y - 12.0);
        assert!(mid.y > 40.0);

        assert_eq!(sky_phase_label(6.25), "日出");
        assert_eq!(sky_phase_label(8.5), "清晨");
        assert_eq!(sky_phase_label(10.5), "上午");
        assert_eq!(sky_phase_label(12.0), "正午");
        assert_eq!(sky_phase_label(14.5), "午后");
        assert_eq!(sky_phase_label(16.75), "黄金时刻");
        assert_eq!(sky_phase_label(17.75), "日落");
    }

    #[test]
    fn sky_arc_wheel_steps_and_double_click_resets() {
        let mut arc = SkyArcControl::new(12.0, SkySettings::default());
        arc.layout(Vec2::ZERO, Vec2::new(232.0, 112.0));
        let id = arc.id();
        let path = [id];

        let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
        let wheel_up = UiEvent {
            target: id,
            kind: UiEventKind::Wheel(UiWheelEvent {
                position: Vec2::new(116.0, 60.0),
                delta: Vec2::new(0.0, -1.0),
            }),
        };
        arc.handle_event(&mut ctx, &wheel_up);
        assert!(ctx.is_propagation_stopped());
        assert!((arc.time_hours() - 12.25).abs() < 1e-4);

        // First click moves to morning (~9:00); immediate second click resets to DEFAULT_SKY_TIME_HOURS.
        let click_pos = Vec2::new(66.0, 60.0);
        let down_event = UiEvent {
            target: id,
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Down,
                button: PointerButton::Primary,
                position: click_pos,
                pressed: true,
                modifiers: Default::default(),
            }),
        };
        let up_event = UiEvent {
            target: id,
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Up,
                button: PointerButton::Primary,
                position: click_pos,
                pressed: false,
                modifiers: Default::default(),
            }),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
        arc.handle_event(&mut ctx, &down_event);
        arc.handle_event(&mut ctx, &up_event);
        assert!(arc.time_hours() < 10.0);

        let mut ctx = EventContext::new(UiEventPhase::Target, id, id, &path);
        arc.handle_event(&mut ctx, &down_event);
        assert!(ctx.is_propagation_stopped());
        assert!((arc.time_hours() - DEFAULT_SKY_TIME_HOURS).abs() < 1e-4);
    }
}
