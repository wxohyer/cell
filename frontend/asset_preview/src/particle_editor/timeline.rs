//! 特效工作台的共用时间轴，按系统顺序展示粒子、烟火及其他轨道。
use super::hierarchy::{ParticleSelection, ParticleVisibilityFilter};
use super::ui_helpers::rect_contains;
use cell_3d::effects::EffectAsset;
use eui::{
    EventContext, PointerButton, PointerEventKind, Renderer, StrokeStyle, Theme, UiAction,
    UiActionKind, UiActionValue, UiEvent, UiEventKind, UiSelectionKey, Widget, WidgetId,
    WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

const LABEL_COL_WIDTH: f32 = 112.;
const RULER_HEIGHT: f32 = 20.;
const TRACK_HEIGHT: f32 = 22.;

#[derive(Clone, Debug, PartialEq)]
enum TrackKind {
    Fire,
    Fluid,
    Emitter,
    Surface,
    Volume,
}

#[derive(Clone, Debug, PartialEq)]
struct TimelineTrack {
    key: String,
    label: String,
    kind: TrackKind,
    window: [u32; 2],
    bursts: Vec<u32>,
    visible: bool,
    selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParticleTimelineAction {
    BeginScrub,
    Scrub(f64),
    FinishScrub { cancel: bool },
    Select(ParticleSelection),
}

/// 粒子多轨时间轴控件：点击轨道区拖拽时间轴，点击左侧轨道名选中对应节点。
pub struct ParticleTimelineWidget {
    id: WidgetId,
    bounds: Rect,
    duration_ticks: u32,
    tick_rate: u32,
    phase: f64,
    tracks: Vec<TimelineTrack>,
    scrubbing: bool,
    diagnostics: Option<String>,
    palette: eui::ThemePalette,
    dirty: bool,
}

impl ParticleTimelineWidget {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            duration_ticks: 120,
            tick_rate: 120,
            phase: 0.,
            tracks: Vec::new(),
            scrubbing: false,
            diagnostics: None,
            palette: Theme::default().palette,
            dirty: true,
        }
    }

    pub fn set_diagnostics(&mut self, info: Option<String>) {
        if self.diagnostics != info {
            self.diagnostics = info;
            self.dirty = true;
        }
    }

    pub fn sync_state(
        &mut self,
        asset: Option<&EffectAsset>,
        selected: &ParticleSelection,
        visibility: &ParticleVisibilityFilter,
        phase: f64,
    ) {
        let clamped_phase = phase.clamp(0., 1.);
        let (duration_ticks, tick_rate, tracks) = match asset {
            Some(a) => {
                let mut rows = Vec::new();
                let mut emitter_index = 0;
                for (i, system) in a.systems.iter().enumerate() {
                    if let Some(particles) = system.particles() {
                        for e in &particles.emitters {
                            rows.push(TimelineTrack {
                                key: format!("emitter:{}", e.id.as_str()),
                                label: super::hierarchy::emitter_name(a, &e.id),
                                kind: TrackKind::Emitter,
                                window: e.window,
                                bursts: e.bursts.iter().map(|b| b.tick).collect(),
                                visible: visibility.is_emitter_visible(&e.id, selected, a),
                                selected: *selected == ParticleSelection::Emitter(emitter_index),
                            });
                            emitter_index += 1;
                        }
                    } else {
                        rows.push(TimelineTrack {
                            key: ParticleSelection::System(i).key(a),
                            label: system.name.clone(),
                            kind: if system.fluid().is_some() {
                                TrackKind::Fluid
                            } else {
                                TrackKind::Fire
                            },
                            window: [0, a.duration_ticks],
                            bursts: system
                                .fluid()
                                .map(|f| f.pulse_interval_ticks)
                                .filter(|n| (12..=7200).contains(n))
                                .map(|n| {
                                    // 到达周期末尾时已回到零相位，单次播放则结束。
                                    (n..a.duration_ticks)
                                        .step_by(n as usize)
                                        .take(600)
                                        .collect()
                                })
                                .unwrap_or_default(),
                            visible: visibility.is_system_visible(i, selected, a),
                            selected: selected.system_index(a) == Some(i),
                        });
                    }
                }
                for (i, s) in a.surfaces.iter().enumerate() {
                    rows.push(TimelineTrack {
                        key: format!("surface:{}", s.id.as_str()),
                        label: s
                            .display_name
                            .as_deref()
                            .unwrap_or(s.id.as_str())
                            .to_owned(),
                        kind: TrackKind::Surface,
                        window: s.window,
                        bursts: Vec::new(),
                        visible: visibility.is_surface_visible(&s.id, selected, a),
                        selected: *selected == ParticleSelection::Surface(i),
                    });
                }
                for (i, v) in a.volumes.iter().enumerate() {
                    rows.push(TimelineTrack {
                        key: format!("volume:{}", v.id.as_str()),
                        label: v
                            .display_name
                            .as_deref()
                            .unwrap_or(v.id.as_str())
                            .to_owned(),
                        kind: TrackKind::Volume,
                        window: [0, a.duration_ticks],
                        bursts: Vec::new(),
                        visible: visibility.is_volume_visible(&v.id, selected, a),
                        selected: *selected == ParticleSelection::Volume(i),
                    });
                }
                (a.duration_ticks.max(1), a.tick_rate.max(1), rows)
            }
            None => (120, 120, Vec::new()),
        };

        if self.duration_ticks != duration_ticks
            || self.tick_rate != tick_rate
            || (self.phase - clamped_phase).abs() > 1e-4
            || self.tracks != tracks
        {
            self.duration_ticks = duration_ticks;
            self.tick_rate = tick_rate;
            self.phase = clamped_phase;
            self.tracks = tracks;
            self.dirty = true;
        }
    }

    pub fn parse_action(
        widget_id: WidgetId,
        asset: Option<&EffectAsset>,
        action: &UiAction,
    ) -> Option<ParticleTimelineAction> {
        if action.source != widget_id {
            return None;
        }
        match (&action.kind, &action.value) {
            (UiActionKind::EditStarted, _) => Some(ParticleTimelineAction::BeginScrub),
            (UiActionKind::EditConfirmed | UiActionKind::EditCancelled, _) => {
                Some(ParticleTimelineAction::FinishScrub {
                    cancel: action.kind == UiActionKind::EditCancelled,
                })
            }
            (UiActionKind::ValueChanged, UiActionValue::Number(phase)) if phase.is_finite() => {
                Some(ParticleTimelineAction::Scrub(phase.clamp(0., 1.)))
            }
            (
                UiActionKind::SelectionChanged,
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::Text(key)),
                    ..
                },
            ) => asset
                .and_then(|a| ParticleSelection::from_key(key, a))
                .map(ParticleTimelineAction::Select),
            _ => None,
        }
    }

    fn footer_height(&self) -> f32 {
        if self.diagnostics.is_some() && self.bounds.height() >= RULER_HEIGHT * 2. + TRACK_HEIGHT {
            RULER_HEIGHT
        } else {
            0.
        }
    }

    // Keep the selected track in view when a short dock cannot fit every system.
    fn visible_tracks(&self) -> std::ops::Range<usize> {
        let count = (((self.bounds.height() - RULER_HEIGHT - self.footer_height()) / TRACK_HEIGHT)
            .floor() as usize)
            .min(self.tracks.len());
        let start = self
            .tracks
            .iter()
            .position(|track| track.selected)
            .map_or(0, |index| (index + 1).saturating_sub(count));
        start..start + count
    }

    fn track_area(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(self.bounds.min.x + LABEL_COL_WIDTH, self.bounds.min.y),
            self.bounds.max - Vec2::new(8., 0.),
        )
    }

    fn emit_scrub(&self, ctx: &mut EventContext<'_>, x: f32) {
        let area = self.track_area();
        if area.width() <= 1. {
            return;
        }
        let ratio = ((x - area.min.x) / area.width()).clamp(0., 1.) as f64;
        ctx.emit_action_value(UiActionKind::ValueChanged, UiActionValue::Number(ratio));
    }
}

impl Default for ParticleTimelineWidget {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ParticleTimelineWidget {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(400., 132.)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: eui::FocusPolicy::Click,
            ..Default::default()
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.scrubbing
            && (matches!(&event.kind, UiEventKind::Pointer(p) if p.kind == PointerEventKind::Cancel)
                || matches!(&event.kind, UiEventKind::Key(k) if k.key == eui::UiKey::Escape)
                || matches!(&event.kind, UiEventKind::Focus(f) if f.kind == eui::UiFocusEventKind::Out))
        {
            self.scrubbing = false;
            ctx.release_pointer();
            ctx.emit_action(UiActionKind::EditCancelled);
            ctx.stop_propagation();
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        match pointer.kind {
            PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                if !rect_contains(self.bounds, pointer.position)
                    || pointer.position.y >= self.bounds.max.y - self.footer_height()
                {
                    return;
                }
                let local_x = pointer.position.x - self.bounds.min.x;
                let local_y = pointer.position.y - self.bounds.min.y;
                if local_x < LABEL_COL_WIDTH && local_y >= RULER_HEIGHT {
                    let row = ((local_y - RULER_HEIGHT) / TRACK_HEIGHT).floor() as usize;
                    if let Some(row) = self.visible_tracks().nth(row)
                        && let Some(track) = self.tracks.get(row)
                    {
                        ctx.emit_action_value(
                            UiActionKind::SelectionChanged,
                            UiActionValue::Selection {
                                index: row,
                                key: Some(UiSelectionKey::Text(track.key.clone())),
                            },
                        );
                    }
                } else if local_x >= LABEL_COL_WIDTH {
                    self.scrubbing = true;
                    ctx.request_focus();
                    ctx.capture_pointer();
                    ctx.emit_action(UiActionKind::EditStarted);
                    self.emit_scrub(ctx, pointer.position.x);
                }
            }
            PointerEventKind::Move if self.scrubbing => {
                if pointer.pressed {
                    self.emit_scrub(ctx, pointer.position.x);
                } else {
                    self.scrubbing = false;
                    ctx.release_pointer();
                    ctx.emit_action(UiActionKind::EditConfirmed);
                }
            }
            PointerEventKind::Up if self.scrubbing && pointer.button == PointerButton::Primary => {
                self.scrubbing = false;
                self.emit_scrub(ctx, pointer.position.x);
                ctx.release_pointer();
                ctx.emit_action(UiActionKind::EditConfirmed);
            }
            _ => {}
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let palette = self.palette;
        if self.bounds.width() <= LABEL_COL_WIDTH + 16. || self.bounds.height() <= RULER_HEIGHT {
            return;
        }
        // Background
        renderer.draw_rect(
            self.bounds,
            Some(palette.field),
            Some(StrokeStyle::new(palette.border, 1.)),
        );
        let area = self.track_area();
        // Left label column divider
        renderer.draw_polyline(
            &[
                Vec2::new(area.min.x, self.bounds.min.y),
                Vec2::new(area.min.x, self.bounds.max.y),
            ],
            StrokeStyle::new(palette.border, 1.),
            false,
        );
        // Ruler background
        let ruler_rect = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(self.bounds.max.x, self.bounds.min.y + RULER_HEIGHT),
        );
        renderer.draw_rect(ruler_rect, Some(palette.elevated), None);
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 4.),
            "轨道 / 时间轴",
            palette.muted,
            10.,
            None,
        );

        let dur_sec = f64::from(self.duration_ticks) / f64::from(self.tick_rate.max(1));
        let tick_steps = 4usize;
        for i in 0..=tick_steps {
            let frac = i as f32 / tick_steps as f32;
            let x = area.min.x + area.width() * frac;
            renderer.draw_polyline(
                &[
                    Vec2::new(x, self.bounds.min.y + RULER_HEIGHT - 5.),
                    Vec2::new(x, self.bounds.max.y),
                ],
                StrokeStyle::new(palette.border, 1.),
                false,
            );
            let label = format!("{:.2}s", dur_sec * f64::from(frac));
            let text_x = if i == tick_steps { x - 28. } else { x + 3. };
            renderer.draw_text(
                Vec2::new(text_x, self.bounds.min.y + 4.),
                &label,
                palette.muted,
                9.5,
                None,
            );
        }

        // Tracks
        let dur_f = self.duration_ticks.max(1) as f32;
        for (row, track) in self.tracks[self.visible_tracks()].iter().enumerate() {
            let y0 = self.bounds.min.y + RULER_HEIGHT + row as f32 * TRACK_HEIGHT;
            let row_rect = Rect::from_min_max(
                Vec2::new(self.bounds.min.x, y0),
                Vec2::new(self.bounds.max.x, y0 + TRACK_HEIGHT),
            );
            if track.selected {
                renderer.draw_rect(row_rect, Some(palette.selection_surface()), None);
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(self.bounds.min.x, y0 + 2.),
                        Vec2::new(self.bounds.min.x + 3., y0 + TRACK_HEIGHT - 2.),
                    ),
                    Some(palette.accent),
                    None,
                );
            }
            let text_color = if !track.visible {
                palette.muted
            } else if track.selected {
                palette.accent
            } else {
                palette.text
            };
            renderer.draw_text(
                Vec2::new(self.bounds.min.x + 8., y0 + 5.),
                &truncate_label(&track.label, if track.label.is_ascii() { 16 } else { 9 }),
                text_color,
                10.5,
                None,
            );

            // Window bar
            let start_frac = (track.window[0] as f32 / dur_f).clamp(0., 1.);
            let end_frac = (track.window[1] as f32 / dur_f).clamp(start_frac, 1.);
            let bar_x0 = area.min.x + start_frac * area.width();
            let bar_x1 = (area.min.x + end_frac * area.width()).max(bar_x0 + 4.);
            let bar_rect = Rect::from_min_max(
                Vec2::new(bar_x0, y0 + 5.),
                Vec2::new(bar_x1, y0 + TRACK_HEIGHT - 5.),
            );
            let ink = match track.kind {
                TrackKind::Fluid => eui::ThemePalette::blend(palette.accent, palette.success, 0.45),
                TrackKind::Emitter => palette.accent,
                TrackKind::Surface => eui::ThemePalette::blend(palette.accent, palette.danger, 0.5),
                TrackKind::Volume | TrackKind::Fire => palette.warning,
            };
            let alpha = if track.visible { 190 } else { 55 };
            let bar_color = Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), alpha);
            renderer.draw_rounded_rect(
                bar_rect,
                CornerRadii::same(3.),
                Some(bar_color),
                track.selected.then(|| StrokeStyle::new(palette.text, 1.)),
            );

            // Burst diamond markers
            let cy = y0 + TRACK_HEIGHT * 0.5;
            for &tick in &track.bursts {
                let bx = area.min.x + (tick as f32 / dur_f).clamp(0., 1.) * area.width();
                let d = 4.2_f32;
                renderer.draw_polygon_aa(
                    &[
                        Vec2::new(bx, cy - d),
                        Vec2::new(bx + d, cy),
                        Vec2::new(bx, cy + d),
                        Vec2::new(bx - d, cy),
                    ],
                    Some(palette.warning),
                    Some(StrokeStyle::new(palette.field, 1.)),
                );
            }
        }

        // Playhead line + handle
        let px = area.min.x + (self.phase as f32).clamp(0., 1.) * area.width();
        renderer.draw_polyline(
            &[
                Vec2::new(px, self.bounds.min.y + 4.),
                Vec2::new(px, self.bounds.max.y),
            ],
            StrokeStyle::new(palette.danger, 1.5),
            false,
        );
        renderer.draw_polygon_aa(
            &[
                Vec2::new(px - 5., self.bounds.min.y + 2.),
                Vec2::new(px + 5., self.bounds.min.y + 2.),
                Vec2::new(px, self.bounds.min.y + 10.),
            ],
            Some(palette.danger),
            None,
        );
        if let Some(info) = &self.diagnostics
            && self.footer_height() > 0.
        {
            let origin = Vec2::new(self.bounds.min.x, self.bounds.max.y - self.footer_height());
            let footer = Rect::from_min_max(origin, self.bounds.max);
            renderer.push_clip(footer);
            renderer.draw_rect(footer, Some(palette.elevated), None);
            renderer.draw_text(origin + Vec2::new(8., 4.), info, palette.text, 10.5, None);
            renderer.pop_clip();
        }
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

    fn apply_theme(&mut self, theme: &Theme) {
        if self.palette != theme.palette {
            self.palette = theme.palette;
            self.dirty = true;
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

impl eui::WidgetSurface for ParticleTimelineWidget {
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

fn truncate_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiInput, UiScene};

    #[test]
    fn scrub_capture_can_cancel_and_release_outside_the_track() {
        let widget = ParticleTimelineWidget::new();
        let id = widget.id();
        let mut scene = UiScene::new(widget);
        let size = Vec2::new(520., 140.);
        scene.update(size, UiInput::default());
        let mut input = |x: f32, pressed: bool, released: bool, cancel: bool| {
            let frame = scene.update(
                size,
                UiInput {
                    pointer: Some(PointerState {
                        position: Vec2::new(x, 12.),
                        pressed,
                        released,
                    }),
                    pointer_pressed: pressed && !cancel,
                    cancel,
                    ..Default::default()
                },
            );
            frame
                .actions
                .iter()
                .filter_map(|a| ParticleTimelineWidget::parse_action(id, None, a))
                .collect::<Vec<_>>()
        };
        use ParticleTimelineAction::*;
        assert_eq!(
            input(312., true, false, false),
            vec![BeginScrub, Scrub(0.5)]
        );
        assert!(input(312., true, false, true).contains(&FinishScrub { cancel: true }));
        assert!(input(400., false, true, false).is_empty());
        assert_eq!(
            input(312., true, false, false),
            vec![BeginScrub, Scrub(0.5)]
        );
        let actions = input(540., false, true, false);
        assert!(actions.contains(&Scrub(1.)));
        assert_eq!(actions.last(), Some(&FinishScrub { cancel: false }));
    }

    #[test]
    fn fluid_pulses_follow_asset_ticks_without_prewarm() {
        use cell_3d::effects::ops::{self, SystemTemplate};
        let mut asset = ops::ParticlePreset::Fountain.build("mixed");
        let i = ops::add_system(&mut asset, SystemTemplate::FluidSystem).unwrap();
        let f = asset.systems[i].fluid_mut().unwrap();
        f.prewarm_steps = 300;
        f.pulse_interval_ticks = 120;
        asset.duration_ticks = 480;
        let mut timeline = ParticleTimelineWidget::new();
        timeline.sync_state(
            Some(&asset),
            &ParticleSelection::FluidBaffle(i),
            &Default::default(),
            0.4,
        );
        let track = timeline
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Fluid)
            .unwrap();
        assert_eq!(track.bursts, [120, 240, 360]);
        assert!(track.selected && track.visible);
        assert_eq!(track.key, ParticleSelection::System(i).key(&asset));
        asset.systems[i].fluid_mut().unwrap().pulse_interval_ticks = 0;
        timeline.sync_state(
            Some(&asset),
            &ParticleSelection::System(i),
            &Default::default(),
            0.4,
        );
        assert!(
            timeline
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Fluid)
                .unwrap()
                .bursts
                .is_empty()
        );
    }
}
