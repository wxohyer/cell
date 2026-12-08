//! Canvas-local Timeline editor. Confirming delegates one normal Blueprint property edit.
use super::*;
use blueprint_editor::{MAX_TIMELINE_KEYS, NodeTemplate, TimelineCurve, TimelineKey};

#[derive(Clone, Copy)]
pub(super) struct TimelinePanel {
    bounds: Rect,
    plot: Rect,
    add: Rect,
    pub(super) input: Rect,
}

fn curve_geometry(curve: &TimelineCurve, plot: Rect) -> Vec<Vec2> {
    let keys = curve.keys();
    let (mut low, mut high) = (keys[0].value, keys[0].value);
    for key in keys {
        low = low.min(key.value);
        high = high.max(key.value);
    }
    let scale = high - low;
    keys.iter()
        .map(|key| {
            let y = if scale == 0.0 { 0.5 } else { (key.value - low) / scale };
            Vec2::new(
                plot.min.x + plot.width() * (key.time / curve.duration()) as f32,
                plot.max.y - plot.height() * y as f32,
            )
        })
        .collect()
}

fn key_at_cursor(curve: &TimelineCurve, time: f64) -> Result<TimelineCurve, &'static str> {
    let mut keys = curve.keys().to_vec();
    let index = keys.partition_point(|key| key.time < time);
    if keys.get(index).is_some_and(|key| key.time == time) {
        return Err("此位置已有关键帧");
    }
    if keys.len() == MAX_TIMELINE_KEYS {
        return Err("关键帧最多 64 个");
    }
    let value = if time == curve.duration() {
        keys.last().expect("nonempty curve").value
    } else {
        curve.sample(time).ok_or("预览时间无效")?
    };
    keys.insert(index, TimelineKey { time, value });
    TimelineCurve::new(curve.duration(), curve.looping(), keys)
}

impl View {
    pub(super) fn timeline_field_active(&self) -> bool {
        let Some(lease) = self.field.filter(|lease| lease.field == Field::Value) else {
            return false;
        };
        let state = self.state.borrow();
        state.context == Some(lease.context)
            && state.document.as_ref().and_then(|doc| doc.node(lease.node))
                .is_some_and(|node| node.template == NodeTemplate::Timeline)
    }

    pub(super) fn timeline_panel(&self) -> Option<TimelinePanel> {
        if !self.timeline_field_active() || self.bounds.width() < 260. || self.bounds.height() < 210. {
            return None;
        }
        let size = Vec2::new((self.bounds.width() - 36.).min(620.), (self.bounds.height() - 24.).min(330.));
        let origin = (self.bounds.min + self.bounds.max - size) * 0.5;
        let rect = |x0, y0, x1, y1| Rect::from_min_max(
            origin + Vec2::new(x0, y0), origin + Vec2::new(x1, y1),
        );
        Some(TimelinePanel {
            bounds: rect(0., 0., size.x, size.y),
            plot: rect(22., 56., size.x - 22., size.y - 108.),
            add: rect(size.x - 110., 14., size.x - 16., 39.),
            input: rect(16., size.y - 63., size.x - 16., size.y - 33.),
        })
    }

    pub(super) fn render_timeline(&self, r: &mut Renderer, panel: TimelinePanel) {
        r.draw_rounded_rect(
            panel.bounds, 8., Some(Color32::from_rgb(28, 30, 36)),
            Some(stroke(Color32::from_rgb(165, 99, 49), 1.)),
        );
        text(r, panel.bounds.min + Vec2::new(16., 15.), "Timeline · Float 轨", 15.);
        r.draw_rounded_rect(panel.add, 4., Some(Color32::from_rgb(66, 78, 98)), None);
        text(r, panel.add.min + Vec2::new(8., 5.), "+ 关键帧", 12.);
        r.draw_rect(panel.plot, Some(Color32::from_rgb(17, 20, 26)), None);

        if let Ok(curve) = TimelineCurve::parse(self.field_input.text()) {
            let axes = Color32::from_rgb(55, 59, 69);
            for i in 0..=4 {
                let fraction = i as f32 / 4.;
                let x = panel.plot.min.x + fraction * panel.plot.width();
                r.draw_polyline_aa(
                    &[Vec2::new(x, panel.plot.min.y), Vec2::new(x, panel.plot.max.y)],
                    stroke(axes, 1.),
                );
                if i < 4 {
                    text(r, Vec2::new(x + 2., panel.plot.max.y + 3.),
                         &format!("{:.2}", f64::from(fraction) * curve.duration()), 10.);
                }
            }
            let keys = curve_geometry(&curve, panel.plot);
            let accent = Color32::from_rgb(104, 180, 247);
            let mut line = Vec::with_capacity(keys.len() + 2);
            line.push(Vec2::new(panel.plot.min.x, keys[0].y));
            line.extend(keys.iter().copied());
            line.push(Vec2::new(panel.plot.max.x, keys[keys.len() - 1].y));
            r.draw_polyline_aa(&line, stroke(accent, 1.7));
            for key in keys {
                r.draw_circle(key, 3.5, Some(accent), None);
            }
            let time = self.timeline_cursor.clamp(0., curve.duration());
            let x = panel.plot.min.x + panel.plot.width() * (time / curve.duration()) as f32;
            r.draw_polyline_aa(
                &[Vec2::new(x, panel.plot.min.y), Vec2::new(x, panel.plot.max.y)],
                stroke(Color32::from_rgb(255, 170, 83), 1.6),
            );
            text(r, panel.bounds.min + Vec2::new(16., 37.),
                 &format!("{:.3}s · {:.4}   /   {:.3}s", time,
                          curve.sample(time).unwrap_or_default(), curve.duration()), 11.);
        }
        text(r, panel.input.min - Vec2::new(0., 16.), "v1;时长;clamp 或 loop;时间:值;…", 10.5);
        renderer_footer(r, panel, self.field_error.as_deref());
        r.render_widget(&self.field_input);
    }

    pub(super) fn handle_timeline_pointer(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) -> bool {
        let Some(panel) = self.timeline_panel() else { return false; };
        if let Some(pointer) = editor_input::pointer(event) {
            if pointer.phase == editor_input::PointerPhase::Begin && pointer.button == eui::PointerButton::Primary {
                if let Ok(curve) = TimelineCurve::parse(self.field_input.text()) {
                    if contains(panel.plot, pointer.position) {
                        let fraction = ((pointer.position.x - panel.plot.min.x) / panel.plot.width()).clamp(0., 1.);
                        self.timeline_cursor = f64::from(fraction) * curve.duration();
                        self.field_error = None;
                    } else if contains(panel.add, pointer.position) {
                        match key_at_cursor(&curve, self.timeline_cursor.clamp(0., curve.duration())) {
                            Ok(updated) => {
                                self.field_input.set_text(updated.encode());
                                self.field_input.clear_error();
                                self.field_error = None;
                            }
                            Err(error) => self.field_error = Some(error.into()),
                        }
                    }
                }
                ctx.request_focus_for(self.field_input.id());
                ctx.request_paint();
            }
            ctx.stop_propagation();
            return true;
        }
        if editor_input::wheel(event).is_some() {
            ctx.stop_propagation();
            return true;
        }
        false
    }
}

fn renderer_footer(r: &mut Renderer, panel: TimelinePanel, error: Option<&str>) {
    let label = error.unwrap_or("点曲线定位 · + 添加关键帧 · Enter 保存 · Esc 取消");
    r.draw_text(panel.input.min + Vec2::new(0., 35.), label,
                Color32::from_rgb(180, 186, 197), 10.5, Some(panel.input.width()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserting_a_key_preserves_the_curve_and_never_duplicates_a_time() {
        let curve = TimelineCurve::parse("v1;2;clamp;0:1;2:5").unwrap();
        assert!(key_at_cursor(&curve, 2.).is_err());
        let updated = key_at_cursor(&curve, 0.5).unwrap();
        assert_eq!(updated.keys()[1], TimelineKey { time: 0.5, value: 2. });
        assert_eq!(updated.sample(1.5), curve.sample(1.5));
        assert_eq!(curve.keys().len(), 2);
    }
}
