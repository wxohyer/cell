//! Optional, window-owned input receipts. No text, clipboard, business values or
//! global history; at most 64 platform receipts are retained until a UI batch.
use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

const CAPACITY: usize = 64;
static NEXT_BATCH: AtomicU64 = AtomicU64::new(1);

/// Observation only: a GPU retry must not rename an unchanged CPU candidate.
/// The outer Option distinguishes no candidate from an untraced candidate.
#[derive(Default)]
pub(super) struct MeshProvenance {
    cpu_candidate: Option<Option<u64>>,
    prepared: Option<Option<u64>>,
}

impl MeshProvenance {
    pub(super) fn observe_cpu(&mut self, changed: bool, batch: Option<u64>) {
        if changed || self.cpu_candidate.is_none() {
            self.cpu_candidate = Some(batch);
        }
    }

    pub(super) fn preparation_succeeded(&mut self) {
        self.prepared = self.cpu_candidate;
    }

    pub(super) fn prepared_batch(&self) -> Option<u64> {
        self.prepared.flatten()
    }
}

#[derive(Clone, Copy)]
struct Receipt {
    kind: &'static str,
    at_ms: f64,
    first: usize,
    end: usize,
    actual_focus: bool,
}

#[derive(Default)]
pub(super) struct InputTrace {
    pending: VecDeque<Receipt>,
    dropped: usize,
    pub(super) batch: Option<u64>,
    pub(super) last_input_batch: Option<u64>,
    pub(super) frame: u64,
}

impl InputTrace {
    pub(super) fn enabled() -> bool {
        log::log_enabled!(target: "cell_input_trace", log::Level::Debug)
    }

    pub(super) fn received(
        &mut self,
        kind: &'static str,
        at_ms: f64,
        first: usize,
        end: usize,
        actual_focus: bool,
    ) {
        if Self::enabled() {
            self.push(Receipt {
                kind,
                at_ms,
                first,
                end,
                actual_focus,
            });
        }
    }

    fn push(&mut self, receipt: Receipt) {
        if self.pending.len() == CAPACITY {
            self.pending.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.pending.push_back(receipt);
    }

    pub(super) fn begin(&mut self, frame: &mut input::UiInputFrame) {
        if !Self::enabled() {
            self.batch = None;
            self.pending.clear();
            self.dropped = 0;
            return;
        }
        self.frame = self.frame.saturating_add(1);
        // This ID only names a diagnostic batch, not a persistent semantic identity.
        let batch = NEXT_BATCH.fetch_add(1, Ordering::Relaxed);
        self.batch = Some(batch);
        frame.set_diagnostic_batch(Some(batch));
        if !frame.events().is_empty() || !self.pending.is_empty() {
            self.last_input_batch = Some(batch);
        }
    }

    pub(super) fn log_received(
        &mut self,
        window: winit::window::WindowId,
        count: usize,
        now_ms: f64,
    ) {
        if !Self::enabled() {
            return;
        }
        eui::input_diagnostics::emit(
            "input_batch",
            format_args!(
                "window={window:?} frame={} mono_ms={now_ms:.3} events={count} dropped_receipts={}",
                self.frame, self.dropped
            ),
        );
        for receipt in self.pending.drain(..) {
            eui::input_diagnostics::emit(
                "os_received",
                format_args!(
                    "window={window:?} kind={} mono_ms={:.3} input_range={}..{} actual_focus={} batch_wait_ms={:.3}",
                    receipt.kind,
                    receipt.at_ms,
                    receipt.first,
                    receipt.end,
                    receipt.actual_focus,
                    (now_ms - receipt.at_ms).max(0.0)
                ),
            );
        }
        self.dropped = 0;
    }
}

pub(super) fn kind(event: &winit::event::WindowEvent) -> Option<&'static str> {
    use winit::event::WindowEvent as W;
    Some(match event {
        W::MouseInput {
            state: winit::event::ElementState::Pressed,
            ..
        } => "pointer_down",
        W::MouseInput { .. } => "pointer_up",
        W::KeyboardInput { event, .. } if event.state.is_pressed() => "key_down",
        W::KeyboardInput { .. } => "key_up",
        W::MouseWheel { .. } => "wheel",
        W::Focused(true) => "focus_gained",
        W::Focused(false) => "focus_lost",
        W::Ime(_) => "ime",
        W::CloseRequested => "close_requested",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_receipts_are_bounded_and_keep_latest_real_input_positions() {
        let mut trace = InputTrace::default();
        for index in 0..100 {
            trace.push(Receipt {
                kind: "pointer_down",
                at_ms: index as f64,
                first: index,
                end: index + 1,
                actual_focus: false,
            });
        }
        assert_eq!(trace.pending.len(), 64);
        assert_eq!(trace.dropped, 36);
        assert_eq!(trace.pending.front().unwrap().first, 36);
        assert_eq!(trace.pending.back().unwrap().end, 100);
        assert!(!trace.pending.back().unwrap().actual_focus);
    }

    #[test]
    fn retrying_unchanged_mesh_keeps_its_cpu_candidate_batch() {
        let mut provenance = MeshProvenance::default();
        provenance.observe_cpu(true, Some(10)); // A is produced; preparation defers.
        assert_eq!(provenance.prepared_batch(), None);
        provenance.observe_cpu(false, Some(20)); // B merely retries A.
        provenance.preparation_succeeded();
        assert_eq!(provenance.prepared_batch(), Some(10));
        provenance.observe_cpu(false, Some(30));
        provenance.preparation_succeeded();
        assert_eq!(provenance.prepared_batch(), Some(10));
        provenance.observe_cpu(true, Some(20)); // An actual B candidate replaces A.
        provenance.preparation_succeeded();
        assert_eq!(provenance.prepared_batch(), Some(20));

        let mut initially_untraced = MeshProvenance::default();
        initially_untraced.observe_cpu(false, None); // Initial mesh is also a candidate.
        initially_untraced.observe_cpu(false, Some(40));
        initially_untraced.preparation_succeeded();
        assert_eq!(initially_untraced.prepared_batch(), None);
    }
}
