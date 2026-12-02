use super::{CellEditor, Workbench};
use eui::Widget;
use eui_components::WorkbenchBottomBar;
use std::time::{Duration, Instant};

/// Sample successful host submissions. The indicator follows the normal redraw
/// schedule, so an idle window can sleep even while the indicator is visible.
#[derive(Default)]
pub(super) struct FrameRate {
    start: Option<Instant>,
    intervals: u32,
    last_sample: Option<u32>,
    pending: Option<u32>,
}

impl FrameRate {
    fn submitted(&mut self, now: Instant) -> Option<u32> {
        let elapsed = now.duration_since(*self.start.get_or_insert(now));
        if elapsed.is_zero() {
            return None;
        }
        self.intervals += 1;
        if elapsed < Duration::from_millis(500) {
            return None;
        }
        let fps = (f64::from(self.intervals) / elapsed.as_secs_f64()).round() as u32;
        self.start = Some(now);
        self.intervals = 0;
        (self.last_sample.replace(fps) != Some(fps)).then_some(fps)
    }
}

impl CellEditor {
    pub(super) fn set_status_fps_visible(&mut self, visible: bool) {
        if self.status_fps.is_some() != visible {
            self.status_fps = visible.then(FrameRate::default);
            self.set_status_center_text(if visible {
                "FPS —".into()
            } else {
                String::new()
            });
        }
    }

    pub(super) fn observe_status_fps(&mut self) {
        if let Some(meter) = &mut self.status_fps
            && let Some(fps) = meter.submitted(Instant::now())
        {
            meter.pending = Some(fps);
        }
    }

    pub(super) fn publish_status_fps(&mut self) {
        if let Some(fps) = self
            .status_fps
            .as_mut()
            .and_then(|meter| meter.pending.take())
        {
            self.set_status_center_text(format!("FPS {fps}"));
        }
    }

    fn set_status_center_text(&mut self, text: String) {
        let scene = self.declarative.runtime_mut().scene_mut();
        let bar = scene
            .with_widget(self.ids.workbench, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .bottom_bar()
                    .id()
            })
            .unwrap();
        scene.with_widget_mut_preserving_structure(bar, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<WorkbenchBottomBar>()
                .unwrap()
                .set_center_text(text)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_only_changed_rates_on_half_second_boundaries() {
        let start = Instant::now();
        let mut meter = FrameRate::default();
        assert_eq!(meter.submitted(start), None);
        for i in 1..=60 {
            let rate = meter.submitted(start + Duration::from_secs_f64(f64::from(i) / 60.));
            assert_eq!(rate, (i == 30).then_some(60));
        }
        for i in 1..=15 {
            let rate = meter.submitted(start + Duration::from_secs_f64(1. + f64::from(i) / 30.));
            assert_eq!(rate, (i == 15).then_some(30));
        }
    }
}
