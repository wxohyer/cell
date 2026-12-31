//! 时间轴与关键帧游标控件（`Timeline`）：刻度标尺、可拖拽播放头、多轨道与菱形关键帧标记。

use eui::{
    BoundedSemanticsWidget, EventContext, FocusPolicy, LayoutSupport, MeasureInput, PointerButton,
    PointerEventKind, Renderer, SemanticsBudget, SemanticsRole, SemanticsSnapshotError,
    StrokeStyle, Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey,
    Widget, WidgetId, WidgetInvalidation, WidgetPolicy, WidgetSemantics, WidgetSurface,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

fn mul_alpha(c: Color32, f: f32) -> Color32 {
    let [r, g, b, a] = c.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, (f32::from(a) * f.clamp(0.0, 1.0)).round() as u8)
}

fn contains(r: Rect, p: Vec2) -> bool {
    p.x >= r.min.x && p.x <= r.max.x && p.y >= r.min.y && p.y <= r.max.y
}

fn center_vertically(layout: &mut eui::font::TextLayout, cy: f32) {
    let ink = layout.glyphs.iter().fold(None::<(f32, f32)>, |acc, g| {
        Some(match acc {
            Some((t, b)) => (t.min(g.rect.min.y), b.max(g.rect.max.y)),
            None => (g.rect.min.y, g.rect.max.y),
        })
    });
    let tc = ink.map_or((layout.bounds.min.y + layout.bounds.max.y) * 0.5, |(t, b)| {
        (t + b) * 0.5
    });
    let dy = cy - tc;
    layout.origin.y += dy;
    layout.bounds.min.y += dy;
    layout.bounds.max.y += dy;
    for g in &mut layout.glyphs {
        g.rect.min.y += dy;
        g.rect.max.y += dy;
    }
}

fn shift_x(layout: &mut eui::font::TextLayout, dx: f32) {
    layout.origin.x += dx;
    layout.bounds.min.x += dx;
    layout.bounds.max.x += dx;
    for g in &mut layout.glyphs {
        g.rect.min.x += dx;
        g.rect.max.x += dx;
    }
}

/// 单个关键帧标记。
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineKeyframe {
    pub id: Uuid,
    pub frame: u32,
    pub label: Option<String>,
    pub color: Option<Color32>,
}

impl TimelineKeyframe {
    pub fn new(frame: u32) -> Self {
        Self {
            id: Uuid::new_v4(),
            frame,
            label: None,
            color: None,
        }
    }

    pub fn with_color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// 单条动画轨道。
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineTrack {
    pub id: Uuid,
    pub key: String,
    pub label: String,
    pub keyframes: Vec<TimelineKeyframe>,
}

impl TimelineTrack {
    pub fn new(
        key: impl Into<String>,
        label: impl Into<String>,
        keyframes: Vec<TimelineKeyframe>,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            label: label.into(),
            keyframes,
        }
    }
}

/// `Timeline` 主题化视觉样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineStyle {
    pub background: Color32,
    pub header_bg: Color32,
    pub ruler_bg: Color32,
    pub track_alt_bg: Color32,
    pub border: Color32,
    pub tick_color: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub playhead_color: Color32,
    pub keyframe_color: Color32,
    pub header_width: f32,
    pub ruler_height: f32,
    pub track_height: f32,
    pub corner_radius: f32,
    pub font_size: f32,
}

impl TimelineStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        Self {
            background: p.field,
            header_bg: p.surface,
            ruler_bg: p.shell,
            track_alt_bg: mul_alpha(p.surface, 0.35),
            border: p.border,
            tick_color: mul_alpha(p.muted, 0.5),
            text: p.text,
            muted: p.muted,
            playhead_color: p.accent,
            keyframe_color: p.warning,
            header_width: 120.0,
            ruler_height: 28.0,
            track_height: 30.0,
            corner_radius: theme.metrics.corner_radius,
            font_size: 11.5,
        }
    }
}

impl Default for TimelineStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 多轨道关键帧时间轴控件。
pub struct Timeline {
    id: WidgetId,
    tracks: Vec<TimelineTrack>,
    total_frames: u32,
    fps: u32,
    current_frame: u32,
    scrubbing: bool,
    scrub_start_frame: u32,
    style: TimelineStyle,
    theme_managed: bool,
    enabled: bool,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl Timeline {
    pub fn new(tracks: Vec<TimelineTrack>, total_frames: u32, fps: u32) -> Self {
        Self {
            id: Uuid::new_v4(),
            tracks,
            total_frames: total_frames.max(1),
            fps: fps.max(1),
            current_frame: 0,
            scrubbing: false,
            scrub_start_frame: 0,
            style: TimelineStyle::default(),
            theme_managed: true,
            enabled: true,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn current_frame(&self) -> u32 {
        self.current_frame
    }

    pub fn set_current_frame(&mut self, frame: u32) {
        let clamped = frame.min(self.total_frames);
        if self.current_frame != clamped {
            self.current_frame = clamped;
            self.dirty = true;
        }
    }

    pub fn total_frames(&self) -> u32 {
        self.total_frames
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.scrubbing = false;
            }
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &TimelineStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TimelineStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn lane_rect(&self) -> Rect {
        let x0 = (self.bounds.min.x + self.style.header_width).min(self.bounds.max.x);
        Rect::from_min_max(Vec2::new(x0, self.bounds.min.y), self.bounds.max)
    }

    fn frame_to_x(&self, frame: u32) -> f32 {
        let lane = self.lane_rect();
        let pad = 10.0;
        let span = (lane.width() - pad * 2.0).max(1.0);
        lane.min.x + pad + (frame as f32 / self.total_frames as f32).clamp(0.0, 1.0) * span
    }

    fn x_to_frame(&self, x: f32) -> u32 {
        let lane = self.lane_rect();
        let pad = 10.0;
        let span = (lane.width() - pad * 2.0).max(1.0);
        let t = ((x - lane.min.x - pad) / span).clamp(0.0, 1.0);
        (t * self.total_frames as f32).round() as u32
    }

    fn timecode(&self) -> String {
        let sec = self.current_frame / self.fps;
        let rem = self.current_frame % self.fps;
        format!("{sec:02}:{rem:02} · F{}/{}", self.current_frame, self.total_frames)
    }
}

impl Widget for Timeline {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                let lane = self.lane_rect();
                match pointer.kind {
                    PointerEventKind::Down
                        if pointer.button == PointerButton::Primary
                            && contains(lane, pointer.position) =>
                    {
                        ctx.request_focus();
                        // 若点击关键帧菱形则直接跳帧并发出 Activated
                        for (ti, track) in self.tracks.iter().enumerate() {
                            let ty = self.bounds.min.y
                                + self.style.ruler_height
                                + ti as f32 * self.style.track_height
                                + self.style.track_height * 0.5;
                            if (pointer.position.y - ty).abs() <= self.style.track_height * 0.45 {
                                for kf in &track.keyframes {
                                    let kx = self.frame_to_x(kf.frame);
                                    if (pointer.position.x - kx).abs() <= 7.0 {
                                        self.current_frame = kf.frame;
                                        ctx.emit_action_value(
                                            UiActionKind::Activated,
                                            UiActionValue::Item {
                                                index: ti,
                                                id: kf.id,
                                                key: Some(track.key.clone()),
                                            },
                                        );
                                        ctx.emit_action_value(
                                            UiActionKind::ValueChanged,
                                            UiActionValue::Number(f64::from(self.current_frame)),
                                        );
                                        self.dirty = true;
                                        ctx.request_paint();
                                        ctx.stop_propagation();
                                        return;
                                    }
                                }
                            }
                        }
                        self.scrubbing = true;
                        self.scrub_start_frame = self.current_frame;
                        ctx.capture_pointer();
                        ctx.emit_action(UiActionKind::EditStarted);
                        let next = self.x_to_frame(pointer.position.x);
                        if next != self.current_frame {
                            self.current_frame = next;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Number(f64::from(next)),
                            );
                        }
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Move if self.scrubbing => {
                        let next = self.x_to_frame(pointer.position.x);
                        if next != self.current_frame {
                            self.current_frame = next;
                            ctx.emit_action_value(
                                UiActionKind::ValueChanged,
                                UiActionValue::Number(f64::from(next)),
                            );
                            self.dirty = true;
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Up
                        if self.scrubbing && pointer.button == PointerButton::Primary =>
                    {
                        let next = self.x_to_frame(pointer.position.x);
                        self.current_frame = next;
                        self.scrubbing = false;
                        ctx.release_pointer();
                        if next != self.scrub_start_frame {
                            ctx.emit_action_value(
                                UiActionKind::EditConfirmed,
                                UiActionValue::Number(f64::from(next)),
                            );
                        }
                        self.dirty = true;
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                    PointerEventKind::Cancel if self.scrubbing => {
                        self.current_frame = self.scrub_start_frame;
                        self.scrubbing = false;
                        ctx.release_pointer();
                        ctx.emit_action(UiActionKind::EditCancelled);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    _ => {}
                }
            }
            UiEventKind::Key(key) if ctx.is_focused() => match key.key {
                UiKey::Escape if self.scrubbing => {
                    self.current_frame = self.scrub_start_frame;
                    self.scrubbing = false;
                    ctx.release_pointer();
                    ctx.emit_action(UiActionKind::EditCancelled);
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                UiKey::ArrowLeft => {
                    let step = if key.modifiers.shift { 10 } else { 1 };
                    let next = self.current_frame.saturating_sub(step);
                    if next != self.current_frame {
                        self.current_frame = next;
                        ctx.emit_action_value(
                            UiActionKind::ValueChanged,
                            UiActionValue::Number(f64::from(next)),
                        );
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                }
                UiKey::ArrowRight => {
                    let step = if key.modifiers.shift { 10 } else { 1 };
                    let next = (self.current_frame + step).min(self.total_frames);
                    if next != self.current_frame {
                        self.current_frame = next;
                        ctx.emit_action_value(
                            UiActionKind::ValueChanged,
                            UiActionValue::Number(f64::from(next)),
                        );
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                }
                UiKey::Home => {
                    self.set_current_frame(0);
                    ctx.emit_action_value(UiActionKind::ValueChanged, UiActionValue::Number(0.0));
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                UiKey::End => {
                    let end = self.total_frames;
                    self.set_current_frame(end);
                    ctx.emit_action_value(
                        UiActionKind::ValueChanged,
                        UiActionValue::Number(f64::from(end)),
                    );
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let h = self.style.ruler_height + (self.tracks.len().max(1) as f32) * self.style.track_height;
        Vec2::new(620.0, h)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let pref = self.preferred_size();
        let w = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            pref.x
        };
        let h = pref.y.min(if max_size.y.is_finite() {
            max_size.y.max(0.0)
        } else {
            pref.y
        });
        let next = Rect::from_min_max(origin, origin + Vec2::new(w, h));
        if self.bounds != next || self.layout_dirty {
            self.bounds = next;
            self.layout_dirty = false;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let s = &self.style;
        let radii = CornerRadii::same(s.corner_radius);
        renderer.draw_rounded_rect_aa(
            self.bounds,
            radii,
            Some(s.background),
            Some(StrokeStyle::new(s.border, 1.0)),
        );
        renderer.push_clip(self.bounds);

        let lane = self.lane_rect();
        // 左侧轨道头背景
        renderer.draw_rect(
            Rect::from_min_max(self.bounds.min, Vec2::new(lane.min.x, self.bounds.max.y)),
            Some(s.header_bg),
            None,
        );
        // 标尺底色
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(lane.min.x, self.bounds.min.y),
                Vec2::new(lane.max.x, self.bounds.min.y + s.ruler_height),
            ),
            Some(s.ruler_bg),
            None,
        );
        // 标尺时间码
        let tc = self.timecode();
        let mut tcl = renderer.layout_text(&tc, s.font_size - 0.5, Vec2::ZERO, None);
        let tdx = self.bounds.min.x + 8.0 - tcl.bounds.min.x;
        shift_x(&mut tcl, tdx);
        center_vertically(&mut tcl, self.bounds.min.y + s.ruler_height * 0.5);
        let _ = renderer.draw_text_layout(&tcl, s.muted);

        // 刻度线
        let major_step = (self.total_frames / 6).max(1);
        let mut f = 0u32;
        while f <= self.total_frames {
            let x = self.frame_to_x(f);
            renderer.draw_polyline_aa(
                &[
                    Vec2::new(x, self.bounds.min.y + s.ruler_height - 10.0),
                    Vec2::new(x, self.bounds.min.y + s.ruler_height),
                ],
                StrokeStyle::new(s.tick_color, 1.0),
            );
            let mut fl = renderer.layout_text(&format!("{f}"), 10.5, Vec2::ZERO, None);
            let label_w = fl.bounds.width();
            let target_x = if x + 3.0 + label_w > lane.max.x - 4.0 {
                (x - 3.0 - label_w).max(lane.min.x + 2.0)
            } else {
                x + 3.0
            };
            let fdx = target_x - fl.bounds.min.x;
            shift_x(&mut fl, fdx);
            center_vertically(&mut fl, self.bounds.min.y + 9.0);
            let _ = renderer.draw_text_layout(&fl, s.muted);
            f = f.saturating_add(major_step);
        }

        // 轨道行与关键帧菱形
        for (i, track) in self.tracks.iter().enumerate() {
            let y0 = self.bounds.min.y + s.ruler_height + i as f32 * s.track_height;
            let y1 = y0 + s.track_height;
            let cy = (y0 + y1) * 0.5;
            if i % 2 == 1 {
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(lane.min.x, y0), Vec2::new(lane.max.x, y1)),
                    Some(s.track_alt_bg),
                    None,
                );
            }
            renderer.draw_polyline_aa(
                &[
                    Vec2::new(self.bounds.min.x, y0),
                    Vec2::new(self.bounds.max.x, y0),
                ],
                StrokeStyle::new(mul_alpha(s.border, 0.7), 1.0),
            );
            let mut ll = renderer.layout_text(&track.label, 12.0, Vec2::ZERO, None);
            let ldx = self.bounds.min.x + 10.0 - ll.bounds.min.x;
            shift_x(&mut ll, ldx);
            center_vertically(&mut ll, cy);
            let _ = renderer.draw_text_layout(&ll, s.text);

            for kf in &track.keyframes {
                let x = self.frame_to_x(kf.frame);
                let color = kf.color.unwrap_or(s.keyframe_color);
                let r = 5.0;
                renderer.draw_polygon(
                    &[
                        Vec2::new(x, cy - r),
                        Vec2::new(x + r, cy),
                        Vec2::new(x, cy + r),
                        Vec2::new(x - r, cy),
                    ],
                    Some(color),
                    None,
                );
            }
        }

        // 头与轨道区竖分隔线
        renderer.draw_polyline_aa(
            &[
                Vec2::new(lane.min.x, self.bounds.min.y),
                Vec2::new(lane.min.x, self.bounds.max.y),
            ],
            StrokeStyle::new(s.border, 1.0),
        );

        // 播放头游标
        let px = self.frame_to_x(self.current_frame);
        renderer.draw_polyline_aa(
            &[
                Vec2::new(px, self.bounds.min.y + 4.0),
                Vec2::new(px, self.bounds.max.y),
            ],
            StrokeStyle::new(s.playhead_color, 1.8),
        );
        renderer.draw_polygon(
            &[
                Vec2::new(px - 6.0, self.bounds.min.y + 2.0),
                Vec2::new(px + 6.0, self.bounds.min.y + 2.0),
                Vec2::new(px + 6.0, self.bounds.min.y + 10.0),
                Vec2::new(px, self.bounds.min.y + 16.0),
                Vec2::new(px - 6.0, self.bounds.min.y + 10.0),
            ],
            Some(s.playhead_color),
            None,
        );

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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let next = TimelineStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: if self.enabled {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for Timeline {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                input.constraints.max.x.max(0.0)
            } else {
                pref.x
            },
            pref.y.min(if input.constraints.max.y.is_finite() {
                input.constraints.max.y.max(0.0)
            } else {
                pref.y
            }),
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect || self.layout_dirty {
            self.bounds = rect;
            self.layout_dirty = false;
            self.dirty = true;
        }
    }
}

impl BoundedSemanticsWidget for Timeline {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Slider,
            value: Some(self.timecode()),
            value_min: Some(0.0),
            value_max: Some(f64::from(self.total_frames)),
            value_step: Some(1.0),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Slider,
            value: Some(budget.copy_text(&self.timecode())?),
            value_min: Some(0.0),
            value_max: Some(f64::from(self.total_frames)),
            value_step: Some(1.0),
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiRuntime, UiScene};
    use input::{UiInputCollector, UiInputKey};

    #[test]
    fn keyboard_scrubs_playhead_and_clamps_range() {
        let tl = Timeline::new(
            vec![TimelineTrack::new(
                "pos",
                "Position",
                vec![TimelineKeyframe::new(0), TimelineKeyframe::new(30)],
            )],
            60,
            30,
        );
        let id = tl.id();
        let size = Vec2::new(620.0, 80.0);
        let mut rt = UiRuntime::new(UiScene::new(tl));
        rt.update(size);
        rt.focus_widget(id);
        rt.update(size);

        let mut c = UiInputCollector::default();
        c.key_input(UiInputKey::End, true, false);
        c.key_input(UiInputKey::End, false, false);
        let f = rt.update_with_input(size, &c.next_frame_with_delta(None, 0.016));
        assert!(f.actions.iter().any(|a| a.source == id
            && a.kind == UiActionKind::ValueChanged
            && a.value == UiActionValue::Number(60.0)));
    }
}
