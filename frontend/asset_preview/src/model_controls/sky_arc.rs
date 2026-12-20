//! Interactive MuTracer-style sun-arc control for procedural sky time-of-day.
use crate::model_lighting::{
    SKY_TIME_MAX_HOURS, SKY_TIME_MIN_HOURS, SkySettings, format_sky_time,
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

const ARC_INSET_X: f32 = 16.0;
const GROUND_RATIO: f32 = 0.28;
const CORNER_RADIUS: f32 = 6.0;

pub(super) struct SkyArcControl {
    id: WidgetId,
    bounds: Rect,
    time_hours: f32,
    sky: SkySettings,
    dragging: bool,
    dirty: bool,
    border_color: Color32,
}

impl SkyArcControl {
    pub(super) fn new(time_hours: f32, sky: SkySettings) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            time_hours: time_hours.clamp(SKY_TIME_MIN_HOURS, SKY_TIME_MAX_HOURS),
            sky,
            dragging: false,
            dirty: true,
            border_color: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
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

    fn arc_point(&self, t: f32) -> Vec2 {
        let t = t.clamp(0.0, 1.0);
        let left = self.bounds.min.x + ARC_INSET_X;
        let right = (self.bounds.max.x - ARC_INSET_X).max(left + 1.0);
        let horizon_y = self.bounds.min.y + self.bounds.height() * (1.0 - GROUND_RATIO);
        let apex_y = self.bounds.min.y + 18.0;
        let x = left + (right - left) * t;
        let arc_h = (horizon_y - apex_y).max(4.0);
        let y = horizon_y - (t * PI).sin() * arc_h;
        Vec2::new(x, y)
    }

    fn hours_from_x(&self, x: f32) -> f32 {
        let left = self.bounds.min.x + ARC_INSET_X;
        let right = (self.bounds.max.x - ARC_INSET_X).max(left + 1.0);
        let t = ((x - left) / (right - left)).clamp(0.0, 1.0);
        SKY_TIME_MIN_HOURS + t * (SKY_TIME_MAX_HOURS - SKY_TIME_MIN_HOURS)
    }

    fn update_from_pointer(&mut self, ctx: &mut EventContext<'_>, position: Vec2) {
        if !position.x.is_finite() {
            return;
        }
        let next = self.hours_from_x(position.x);
        if (next - self.time_hours).abs() > 1e-3 {
            self.time_hours = next;
            self.dirty = true;
            ctx.emit_action_value(
                UiActionKind::ValueChanged,
                UiActionValue::Number(f64::from(next)),
            );
        }
    }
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
        let mut preview_sky = self.sky;
        let (elev, _) = sky_time_to_elevation_and_rotation_deg(self.time_hours);
        preview_sky.set(crate::model_lighting::SkyField::Elevation, elev);
        let sample = preview_sky.sampler(0.03);
        let sky_top = tonemap_aces(sample([0.0, 0.92, 0.39]));
        let sky_mid = tonemap_aces(sample([0.0, 0.42, 0.91]));
        let sky_horizon = tonemap_aces(sample([0.0, 0.04, 0.999]));
        let ground_top = Color32::from_rgb(54, 47, 41);
        let ground_bottom = Color32::from_rgb(30, 27, 25);

        let horizon_y = bounds.min.y + bounds.height() * (1.0 - GROUND_RATIO);
        let sky_stop = (1.0 - GROUND_RATIO).clamp(0.1, 0.9);
        renderer.push_clip(bounds);
        renderer.draw_linear_gradient_rounded(
            bounds,
            &[
                (0.0, sky_top),
                (sky_stop * 0.55, sky_mid),
                (sky_stop, sky_horizon),
                ((sky_stop + 0.008).min(0.99), ground_top),
                (1.0, ground_bottom),
            ],
            180.0,
            CORNER_RADIUS,
        );

        // Subtle horizon line and 6:00 / 12:00 / 18:00 ticks.
        let horizon_color = Color32::from_rgba_unmultiplied(255, 255, 255, 52);
        renderer.draw_polyline_aa(
            &[
                Vec2::new(bounds.min.x, horizon_y),
                Vec2::new(bounds.max.x, horizon_y),
            ],
            StrokeStyle::new(horizon_color, 1.0),
        );
        for tick_t in [0.0_f32, 0.5, 1.0] {
            let p = self.arc_point(tick_t);
            renderer.draw_polyline_aa(
                &[Vec2::new(p.x, horizon_y - 3.0), Vec2::new(p.x, horizon_y + 4.0)],
                StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 90), 1.0),
            );
        }

        // Dashed sun arc across the sky dome.
        let dash_count = 24;
        let dash_color = Color32::from_rgba_unmultiplied(255, 255, 255, 145);
        for i in 0..dash_count {
            let t0 = i as f32 / dash_count as f32;
            let t1 = (i as f32 + 0.45) / dash_count as f32;
            renderer.draw_polyline_aa(
                &[self.arc_point(t0), self.arc_point(t1)],
                StrokeStyle::new(dash_color, 1.3),
            );
        }

        // Glowing sun disc along the arc.
        let t = ((self.time_hours - SKY_TIME_MIN_HOURS) / (SKY_TIME_MAX_HOURS - SKY_TIME_MIN_HOURS))
            .clamp(0.0, 1.0);
        let sun = self.arc_point(t);
        let core_r = if self.dragging { 9.0 } else { 7.5 };
        renderer.draw_circle(
            sun,
            core_r * 3.1,
            Some(Color32::from_rgba_unmultiplied(255, 246, 224, 24)),
            None,
        );
        renderer.draw_circle(
            sun,
            core_r * 1.9,
            Some(Color32::from_rgba_unmultiplied(255, 248, 232, 54)),
            None,
        );
        renderer.draw_circle(
            sun,
            core_r,
            Some(Color32::from_rgb(255, 250, 236)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                1.2,
            )),
        );

        // Top-left time pill ("14:30").
        let time_text = format_sky_time(self.time_hours);
        let pill = Rect::from_min_max(
            bounds.min + Vec2::new(8.0, 7.0),
            bounds.min + Vec2::new(50.0, 25.0),
        );
        renderer.draw_rounded_rect_aa(
            pill,
            CornerRadii::same(4.0),
            Some(Color32::from_rgba_unmultiplied(24, 30, 44, 155)),
            None,
        );
        renderer.draw_text(
            pill.min + Vec2::new(6.0, 2.5),
            &time_text,
            Color32::from_rgb(240, 244, 250),
            11.0,
            None,
        );

        // Bottom clock labels ("6:00", "12:00", "18:00").
        let label_y = horizon_y + 7.0;
        let label_color = Color32::from_rgba_unmultiplied(220, 224, 232, 195);
        renderer.draw_text(
            Vec2::new(bounds.min.x + 8.0, label_y),
            "6:00",
            label_color,
            10.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(bounds.min.x + bounds.width() * 0.5 - 15.0, label_y),
            "12:00",
            label_color,
            10.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(bounds.max.x - 36.0, label_y),
            "18:00",
            label_color,
            10.5,
            None,
        );

        // Subtle outer border.
        renderer.draw_rounded_rect_aa(
            bounds,
            CornerRadii::same(CORNER_RADIUS),
            None,
            Some(StrokeStyle::new(self.border_color, 1.0)),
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
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        match pointer.kind {
            PointerEventKind::Down
                if pointer.button == PointerButton::Primary
                    && pointer.position.x >= self.bounds.min.x
                    && pointer.position.x <= self.bounds.max.x
                    && pointer.position.y >= self.bounds.min.y
                    && pointer.position.y <= self.bounds.max.y =>
            {
                self.dragging = true;
                self.dirty = true;
                ctx.capture_pointer();
                self.update_from_pointer(ctx, pointer.position);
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
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_lighting::DEFAULT_SKY_TIME_HOURS;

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
}
