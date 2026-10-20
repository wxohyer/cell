//! Bounded presentation of the shared Runtime's diagnostics. This changes no
//! instance-fault policy and never interprets captured business errors as faults.
use cell_runtime::{RunObservation, RunState, TickReport};
const MAX_LINES: usize = 8;
const MAX_LINE_CHARS: usize = 384;
#[derive(Default)]
pub(super) struct DiagnosticFeedback {
    pub(super) watermark: u64,
    pub(super) lines: Vec<String>,
    faults: u64,
    faulted_instances: usize,
    run_faulted: bool,
}
impl DiagnosticFeedback {
    pub(super) fn collect(
        &mut self,
        observation: &RunObservation,
        tick: Option<&TickReport>,
    ) -> Vec<String> {
        if observation.diagnostics_total < self.watermark {
            *self = Self::default();
        }
        self.faults = self
            .faults
            .saturating_add(tick.map_or(0, |t| t.faults as u64));
        self.faulted_instances = self.faulted_instances.max(observation.faulted_instances);
        self.run_faulted |= observation.state == RunState::Faulted;
        let first = observation
            .diagnostics_total
            .saturating_sub(observation.diagnostics.len() as u64);
        let mut fresh = observation
            .diagnostics
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                first.saturating_add(*index as u64).saturating_add(1) > self.watermark
            })
            .rev()
            .take(MAX_LINES)
            .map(|(_, error)| {
                let mut text = format!("{error}");
                if let Some(source) = &error.source {
                    text.push_str(&format!(
                        " [resource={}, graph={}]",
                        source.owner.resource, source.graph
                    ));
                }
                let shortened = text.chars().take(MAX_LINE_CHARS).collect::<String>();
                if shortened.len() < text.len() {
                    format!("{shortened}…")
                } else {
                    shortened
                }
            })
            .collect::<Vec<_>>();
        fresh.reverse();
        self.watermark = observation.diagnostics_total;
        for line in &fresh {
            if self.lines.len() == MAX_LINES {
                self.lines.remove(0);
            }
            self.lines.push(line.clone());
        }
        fresh
    }
    pub(super) fn failure(&self) -> Option<String> {
        if self.faults == 0 && self.faulted_instances == 0 && !self.run_faulted {
            return None;
        }
        let detail = self
            .lines
            .last()
            .map(String::as_str)
            .unwrap_or("运行实例发生未捕获故障");
        Some(format!(
            "项目执行失败：未捕获故障 {}，故障实例 {}，Run Faulted={}；{detail}",
            self.faults, self.faulted_instances, self.run_faulted
        ))
    }
}
