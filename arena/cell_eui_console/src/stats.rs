use std::collections::VecDeque;

use eui::{Renderer, StrokeStyle, Widget, WidgetId, WidgetInvalidation};
use eui_winit::HostFrameStats;
use math::{CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::theme::SrgbColor as Color32;

const SAMPLE_WINDOW: usize = 120;
const DISPLAY_UPDATE_MS: f64 = 250.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StatSnapshot {
    pub fps: f64,
    pub frame_interval_ms: f64,
    pub cpu_frame_ms: f64,
    pub ui_draw_calls: u64,
    pub ui_vertices: u64,
    pub ui_indices: u64,
    pub ui_primitive_ranges: u64,
    pub ui_submitted_triangles: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ActiveStatGroups {
    pub fps: bool,
    pub drawcalls: bool,
}

impl ActiveStatGroups {
    pub fn any(self) -> bool {
        self.fps || self.drawcalls
    }
}

#[derive(Debug, Default)]
pub struct StatController {
    active: ActiveStatGroups,
    intervals_ms: VecDeque<f64>,
    display_elapsed_ms: f64,
    snapshot: StatSnapshot,
    skip_next_interval: bool,
}

impl StatController {
    pub fn active(&self) -> ActiveStatGroups {
        self.active
    }

    pub fn snapshot(&self) -> StatSnapshot {
        self.snapshot
    }

    pub fn execute(&mut self, line: &str) -> Option<Result<String, String>> {
        let parts = line.split_whitespace().collect::<Vec<_>>();
        if parts
            .first()
            .is_none_or(|part| !part.eq_ignore_ascii_case("stat"))
        {
            return None;
        }
        let result = match parts.as_slice() {
            [_] => Ok(self.status_message()),
            [_, group] => self.set_group(group, None),
            [_, group, state] => {
                let enabled = match state.to_ascii_lowercase().as_str() {
                    "on" => Some(true),
                    "off" => Some(false),
                    _ => {
                        return Some(Err(
                            "用法：stat <fps|drawcalls> [on|off]，或 stat <all|none>".to_owned(),
                        ));
                    }
                };
                self.set_group(group, enabled)
            }
            _ => Err("用法：stat <fps|drawcalls|scene|all|none> [on|off]".to_owned()),
        };
        Some(result)
    }

    pub fn observe(&mut self, stats: HostFrameStats) -> Option<StatSnapshot> {
        if !self.active.any() {
            return None;
        }
        let skip_interval = self.skip_next_interval;
        self.skip_next_interval = false;
        if !skip_interval
            && stats.frame_interval_ms.is_finite()
            && (0.0..=1_000.0).contains(&stats.frame_interval_ms)
            && stats.frame_interval_ms > 0.0
        {
            self.intervals_ms.push_back(stats.frame_interval_ms);
            while self.intervals_ms.len() > SAMPLE_WINDOW {
                self.intervals_ms.pop_front();
            }
            self.display_elapsed_ms += stats.frame_interval_ms;
        }
        if self.display_elapsed_ms < DISPLAY_UPDATE_MS {
            return None;
        }
        self.display_elapsed_ms %= DISPLAY_UPDATE_MS;

        let frame_interval_ms = if self.intervals_ms.is_empty() {
            0.0
        } else {
            self.intervals_ms.iter().sum::<f64>() / self.intervals_ms.len() as f64
        };
        self.snapshot = StatSnapshot {
            fps: if frame_interval_ms > 0.0 {
                1_000.0 / frame_interval_ms
            } else {
                0.0
            },
            frame_interval_ms,
            cpu_frame_ms: stats.cpu_frame_ms,
            ui_draw_calls: stats.ui.draw_calls,
            ui_vertices: stats.ui.vertices,
            ui_indices: stats.ui.indices,
            ui_primitive_ranges: stats.ui.primitive_ranges,
            ui_submitted_triangles: stats.ui.submitted_triangles,
        };
        Some(self.snapshot)
    }

    fn set_group(&mut self, group: &str, explicit: Option<bool>) -> Result<String, String> {
        let group = group.to_ascii_lowercase();
        match group.as_str() {
            "fps" => {
                let enabled = explicit.unwrap_or(!self.active.fps);
                self.active.fps = enabled;
                if enabled {
                    self.reset_samples();
                }
                Ok(format!("STAT FPS {}", state_label(enabled)))
            }
            "drawcalls" => {
                let enabled = explicit.unwrap_or(!self.active.drawcalls);
                self.active.drawcalls = enabled;
                if enabled {
                    self.reset_samples();
                }
                Ok(format!("STAT DRAWCALLS {}", state_label(enabled)))
            }
            "scene" => Ok(
                "STAT SCENE unavailable：当前 Arena 未接入场景资源 Provider，未显示模拟数据"
                    .to_owned(),
            ),
            "all" if explicit != Some(false) => {
                self.active = ActiveStatGroups {
                    fps: true,
                    drawcalls: true,
                };
                self.reset_samples();
                Ok("STAT ALL enabled（scene provider unavailable）".to_owned())
            }
            "none" | "all" => {
                self.active = ActiveStatGroups::default();
                Ok("STAT ALL disabled".to_owned())
            }
            _ => Err(format!(
                "未知 stat 分组 `{group}`；可用：fps、drawcalls、scene、all、none"
            )),
        }
    }

    fn reset_samples(&mut self) {
        self.intervals_ms.clear();
        self.display_elapsed_ms = 0.0;
        self.snapshot = StatSnapshot::default();
        self.skip_next_interval = true;
    }

    fn status_message(&self) -> String {
        let mut active = Vec::new();
        if self.active.fps {
            active.push("fps");
        }
        if self.active.drawcalls {
            active.push("drawcalls");
        }
        let active = if active.is_empty() {
            "none".to_owned()
        } else {
            active.join(", ")
        };
        format!("STAT active: {active}；available: fps, drawcalls；scene: unavailable")
    }
}

fn state_label(enabled: bool) -> &'static str {
    if enabled { "enabled" } else { "disabled" }
}

pub struct StatOverlay {
    id: WidgetId,
    bounds: Rect,
    active: ActiveStatGroups,
    snapshot: StatSnapshot,
    dirty: bool,
}

impl StatOverlay {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            active: ActiveStatGroups::default(),
            snapshot: StatSnapshot::default(),
            dirty: true,
        }
    }

    pub fn set_stats(&mut self, active: ActiveStatGroups, snapshot: StatSnapshot) {
        if self.active != active || self.snapshot != snapshot {
            self.active = active;
            self.snapshot = snapshot;
            self.dirty = true;
        }
    }

    fn render_panel(
        &self,
        renderer: &mut Renderer,
        top: f32,
        height: f32,
        title: &str,
        rows: &[(&str, String)],
    ) {
        let rect = Rect::from_min_max(
            Vec2::new(self.bounds.min.x, top),
            Vec2::new(self.bounds.max.x, top + height),
        );
        renderer.draw_rounded_rect(
            rect,
            CornerRadii::same(3.0),
            Some(Color32::from_rgba_unmultiplied(10, 14, 18, 226)),
            Some(StrokeStyle::new(Color32::from_rgb(68, 82, 94), 1.0)),
        );
        renderer.draw_text(
            rect.min + Vec2::new(10.0, 8.0),
            title,
            Color32::from_rgb(84, 178, 230),
            10.0,
            None,
        );
        for (index, (label, value)) in rows.iter().enumerate() {
            let y = rect.min.y + 29.0 + index as f32 * 19.0;
            renderer.draw_text(
                Vec2::new(rect.min.x + 10.0, y),
                label,
                Color32::from_rgb(156, 165, 173),
                10.0,
                None,
            );
            renderer.draw_text(
                Vec2::new(rect.min.x + 132.0, y),
                value,
                Color32::from_rgb(232, 238, 242),
                10.5,
                None,
            );
        }
    }
}

impl Widget for StatOverlay {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(252.0, 260.0)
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

    fn render(&self, renderer: &mut Renderer) {
        if !self.active.any() {
            return;
        }
        let mut top = self.bounds.min.y;
        if self.active.fps {
            self.render_panel(
                renderer,
                top,
                96.0,
                "STAT FPS",
                &[
                    ("FPS", format!("{:.1}", self.snapshot.fps)),
                    (
                        "Frame interval",
                        format!("{:.2} ms", self.snapshot.frame_interval_ms),
                    ),
                    ("CPU frame", format!("{:.2} ms", self.snapshot.cpu_frame_ms)),
                ],
            );
            top += 104.0;
        }
        if self.active.drawcalls {
            self.render_panel(
                renderer,
                top,
                134.0,
                "STAT DRAWCALLS · EUI",
                &[
                    ("Draw calls", self.snapshot.ui_draw_calls.to_string()),
                    ("Vertices", compact_count(self.snapshot.ui_vertices)),
                    ("Indices", compact_count(self.snapshot.ui_indices)),
                    (
                        "Primitive ranges",
                        self.snapshot.ui_primitive_ranges.to_string(),
                    ),
                    (
                        "Triangles submitted",
                        compact_count(self.snapshot.ui_submitted_triangles),
                    ),
                ],
            );
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn compact_count(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{:.2} M", value as f64 / 1_000_000.0)
    } else if value >= 1_000 {
        format!("{:.1} K", value as f64 / 1_000.0)
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(interval_ms: f64) -> HostFrameStats {
        let mut frame = HostFrameStats {
            frame_interval_ms: interval_ms,
            cpu_frame_ms: 2.5,
            ..HostFrameStats::default()
        };
        frame.ui.draw_calls = 3;
        frame.ui.vertices = 1_000;
        frame.ui.indices = 1_500;
        frame.ui.primitive_ranges = 18;
        frame.ui.submitted_triangles = 500;
        frame
    }

    #[test]
    fn stat_commands_toggle_session_local_groups() {
        let mut stats = StatController::default();
        assert!(stats.execute("stat fps").unwrap().is_ok());
        assert!(stats.active().fps);
        assert!(stats.execute("stat drawcalls on").unwrap().is_ok());
        assert!(stats.active().drawcalls);
        assert!(stats.execute("stat none").unwrap().is_ok());
        assert!(!stats.active().any());
    }

    #[test]
    fn fps_uses_redraw_intervals_and_updates_at_display_cadence() {
        let mut stats = StatController::default();
        stats.execute("stat fps on").unwrap().unwrap();
        let mut snapshot = None;
        for _ in 0..20 {
            snapshot = stats.observe(frame(1000.0 / 60.0)).or(snapshot);
        }
        let snapshot = snapshot.expect("250 ms display cadence should publish");
        assert!((snapshot.fps - 60.0).abs() < 0.01);
        assert_eq!(snapshot.ui_draw_calls, 3);
    }

    #[test]
    fn scene_group_is_honest_when_no_provider_is_connected() {
        let mut stats = StatController::default();
        let message = stats.execute("stat scene").unwrap().unwrap();
        assert!(message.contains("unavailable"));
        assert!(!stats.active().any());
    }
}
