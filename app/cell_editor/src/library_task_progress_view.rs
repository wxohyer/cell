//! Disposable, clock-bounded projection of Runtime-accepted diagnostics.
//! This module never grants permission, runs a task, or writes author data.
use crate::library_diagnostics::{DiagnosticProgressSnapshot, MAX_PROGRESS_ROWS, ProgressPhase};
use blueprint::RunId;
use std::time::Duration;
use web_time::Instant;

const PROJECTION_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(super) struct LibraryTaskProgressView {
    run: Option<RunId>,
    latest: Option<DiagnosticProgressSnapshot>,
    shown: Option<DiagnosticProgressSnapshot>,
    projected_at: Option<Instant>,
    pending: bool,
    controls_changed: bool,
}
impl LibraryTaskProgressView {
    pub(super) fn begin(&mut self, run: RunId) {
        if self.run != Some(run) {
            self.reset(Some(run));
        }
    }
    pub(super) fn stop(&mut self) {
        self.reset(None);
    }
    fn reset(&mut self, run: Option<RunId>) {
        self.run = run;
        self.latest = None;
        self.shown = None;
        self.projected_at = None;
        self.pending = true;
        self.controls_changed = true;
    }
    pub(super) fn set(&mut self, snapshot: Option<DiagnosticProgressSnapshot>) {
        let Some(mut snapshot) = snapshot else {
            if self.latest.take().is_some() || self.shown.is_some() {
                self.shown = None;
                self.controls_changed = true;
                self.projected_at = None;
                self.pending = true;
            }
            return;
        };
        if self.run != Some(snapshot.run) {
            return;
        }
        if let Some(old) = self.latest.as_ref() {
            if snapshot.grant_generation < old.grant_generation
                || (snapshot.grant_generation == old.grant_generation
                    && snapshot.generation < old.generation)
            {
                return;
            }
            if snapshot.grant_generation == old.grant_generation {
                // Natural completion can withdraw permission without another
                // progress event. A duplicate stamp may only remove authority.
                if snapshot.generation == old.generation {
                    if old.enabled && !snapshot.enabled {
                        self.latest.as_mut().unwrap().enabled = false;
                        self.disable_shown();
                    }
                    return;
                }
                if !old.enabled {
                    snapshot.enabled = false;
                }
            }
        }
        snapshot.rows.retain(|row| {
            row.scope.run == snapshot.run && row.total > 0 && row.completed <= row.total
        });
        snapshot.rows.truncate(MAX_PROGRESS_ROWS);
        for row in &mut snapshot.rows {
            row.label = crate::output_service::bounded_text(&row.label, 256).0;
        }
        if !snapshot.enabled {
            self.disable_shown();
        }
        self.latest = Some(snapshot);
        self.pending = true;
    }
    fn disable_shown(&mut self) {
        if let Some(shown) = self.shown.as_mut()
            && shown.enabled
        {
            shown.enabled = false;
            self.controls_changed = true;
        }
    }
    pub(super) fn take_controls_changed(&mut self) -> bool {
        std::mem::take(&mut self.controls_changed)
    }
    pub(super) fn needs_frame(&self) -> bool {
        self.pending || self.controls_changed
    }
    pub(super) fn frame_due(&self, now: Instant) -> bool {
        self.controls_changed
            || (self.pending
                && self
                    .projected_at
                    .is_none_or(|last| now.duration_since(last) >= PROJECTION_INTERVAL))
    }
    /// The first visible frame catches up to the latest accepted snapshot. Only the
    /// disposable display throttle is reset; Run/grant filtering remains in `set`.
    pub(super) fn project_on_reveal(&mut self, now: Instant) -> bool {
        self.projected_at = None;
        self.project(now)
    }
    pub(super) fn project(&mut self, now: Instant) -> bool {
        if !self.pending
            || self
                .projected_at
                .is_some_and(|last| now.duration_since(last) < PROJECTION_INTERVAL)
        {
            return false;
        }
        self.shown = self.latest.clone();
        self.controls_changed = true;
        self.projected_at = Some(now);
        self.pending = false;
        true
    }
    pub(super) fn shown(&self) -> Option<&DiagnosticProgressSnapshot> {
        self.shown.as_ref()
    }
    pub(super) fn text(&self) -> String {
        let Some(snapshot) = self.shown.as_ref() else {
            return String::new();
        };
        snapshot
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let phase = match row.phase {
                    ProgressPhase::Working if row.completed < row.total => "计算中",
                    ProgressPhase::Working | ProgressPhase::AwaitingAcceptance => {
                        "计算完成，等待输出接纳"
                    }
                    ProgressPhase::Accepted => "输出已接纳",
                    ProgressPhase::Failed(blueprint::LibraryCallErrorKind::Cancelled) => "已取消",
                    ProgressPhase::Failed(_) => "失败，查看错误记录",
                };
                let label: String = row
                    .label
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                let prefix = if snapshot.rows.len() > 1 {
                    format!("任务 {} · ", index + 1)
                } else {
                    String::new()
                };
                format!("{prefix}{label}  {}/{} · {phase}", row.completed, row.total)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_diagnostics::DiagnosticProgressRow;
    use blueprint::{
        EffectCallId, InstanceHandle, InvocationScope, OwnerHandle, SourceLocation, SourceOwner,
    };
    use cell_id::IdGeneratorExt;
    #[test]
    fn cancelled_work_is_terminal_without_inventing_an_error_log() {
        let run = cell_id::SystemIdGenerator.generate();
        let mut data = snapshot(run, 1);
        data.rows[0].phase = ProgressPhase::Failed(blueprint::LibraryCallErrorKind::Cancelled);
        let mut view = LibraryTaskProgressView::default();
        view.begin(run);
        view.set(Some(data));
        view.project(Instant::now());
        assert!(view.text().ends_with("已取消"));
        assert!(!view.text().contains("查看错误记录"));
    }
    pub(super) fn snapshot(run: RunId, generation: u64) -> DiagnosticProgressSnapshot {
        let mut ids = cell_id::SystemIdGenerator;
        let owner = OwnerHandle {
            run,
            owner: ids.generate(),
            generation: 1,
        };
        let invocation = ids.generate();
        DiagnosticProgressSnapshot {
            run,
            enabled: true,
            grant_generation: 1,
            generation,
            rows: vec![DiagnosticProgressRow {
                scope: InvocationScope {
                    run,
                    owner,
                    instance: InstanceHandle {
                        owner,
                        instance: ids.generate(),
                        generation: 1,
                    },
                    invocation,
                    task: ids.generate(),
                },
                call: EffectCallId {
                    invocation,
                    frame: ids.generate(),
                    node: "sha256_chain".into(),
                    ordinal: 1,
                },
                source: SourceLocation {
                    owner: SourceOwner {
                        project: ids.generate::<db::ProjectId>().into_raw(),
                        resource: ids.generate::<db::AssetId>().into_raw(),
                        definition: ids.generate(),
                    },
                    graph: ids.generate(),
                    node: None,
                    pin: None,
                    port: None,
                },
                label: "迭代轮数".into(),
                completed: 1,
                total: 10,
                phase: ProgressPhase::Working,
            }],
        }
    }
    #[test]
    fn merges_real_counts_at_ten_hz_and_never_infers_output_success() {
        let run = cell_id::SystemIdGenerator.generate();
        let mut view = LibraryTaskProgressView::default();
        view.begin(run);
        view.set(Some(snapshot(run, 1)));
        let now = Instant::now();
        assert!(view.project(now));
        let mut next = snapshot(run, 2);
        next.rows[0].completed = 10;
        view.set(Some(next));
        assert!(!view.project(now + Duration::from_millis(99)));
        assert_eq!(view.shown().unwrap().rows[0].completed, 1);
        assert!(view.project(now + Duration::from_millis(100)));
        assert!(view.text().contains("10/10 · 计算完成，等待输出接纳"));
        assert!(!view.text().contains("输出已接纳"));
        let mut accepted = snapshot(run, 3);
        accepted.rows[0].phase = ProgressPhase::Accepted;
        view.set(Some(accepted));
        assert!(view.project(now + Duration::from_millis(200)));
        assert!(view.text().contains("输出已接纳"));
    }
    #[test]
    fn run_switch_stop_and_stale_generation_cannot_reuse_old_rows() {
        let a = cell_id::SystemIdGenerator.generate();
        let b = cell_id::SystemIdGenerator.generate();
        let mut view = LibraryTaskProgressView::default();
        let now = Instant::now();
        view.begin(a);
        view.set(Some(snapshot(a, 5)));
        assert!(view.project(now));
        view.take_controls_changed();
        view.set(Some(snapshot(a, 4)));
        assert!(!view.needs_frame());
        view.begin(b);
        view.set(Some(snapshot(a, 6)));
        assert!(view.project(now));
        assert!(view.shown().is_none());
        view.set(Some(snapshot(b, 1)));
        assert!(view.project(now + PROJECTION_INTERVAL));
        assert_eq!(view.shown().unwrap().run, b);
        view.stop();
        view.set(Some(snapshot(b, 2)));
        assert!(view.project(now));
        assert!(view.shown().is_none());
    }
    #[test]
    fn display_is_bounded_and_filters_foreign_or_invalid_rows() {
        let run = cell_id::SystemIdGenerator.generate();
        let mut snapshot = snapshot(run, 1);
        snapshot.rows[0].label = "字".repeat(300);
        let row = snapshot.rows[0].clone();
        snapshot.rows = vec![row; 20];
        let mut foreign = snapshot.rows[0].clone();
        foreign.scope.run = cell_id::SystemIdGenerator.generate();
        snapshot.rows.insert(0, foreign);
        let mut view = LibraryTaskProgressView::default();
        view.begin(run);
        view.set(Some(snapshot));
        view.project(Instant::now());
        assert_eq!(view.shown().unwrap().rows.len(), 8);
        assert!(
            view.shown()
                .unwrap()
                .rows
                .iter()
                .all(|row| row.label.len() <= 256)
        );
    }
    #[test]
    fn same_stamp_withdrawal_is_immediate_and_requires_a_new_grant_to_enable_again() {
        let run = cell_id::SystemIdGenerator.generate();
        let mut view = LibraryTaskProgressView::default();
        let now = Instant::now();
        view.begin(run);
        view.set(Some(snapshot(run, 1)));
        view.project(now);
        view.take_controls_changed();
        let mut withdrawn = snapshot(run, 1);
        withdrawn.enabled = false;
        view.set(Some(withdrawn));
        assert!(
            !view.shown().unwrap().enabled,
            "permission withdrawal must not wait for 10Hz numeric projection"
        );
        assert!(view.take_controls_changed());
        assert!(!view.project(now + Duration::from_millis(1)));
        view.set(Some(snapshot(run, 2)));
        view.project(now + PROJECTION_INTERVAL);
        assert!(
            !view.shown().unwrap().enabled,
            "a new progress generation cannot restore the same withdrawn grant"
        );
        let mut fresh = snapshot(run, 3);
        fresh.grant_generation = 2;
        view.set(Some(fresh));
        view.project(now + PROJECTION_INTERVAL * 2);
        assert!(view.shown().unwrap().enabled);
    }
    #[test]
    fn host_frame_demand_waits_for_numeric_deadline_but_not_permission_cleanup() {
        let run = cell_id::SystemIdGenerator.generate();
        let now = Instant::now();
        let mut view = LibraryTaskProgressView::default();
        assert!(!view.frame_due(now));
        view.begin(run);
        view.set(Some(snapshot(run, 1)));
        assert!(view.frame_due(now));
        view.project(now);
        view.take_controls_changed();
        assert!(!view.frame_due(now));
        view.set(Some(snapshot(run, 2)));
        assert!(view.needs_frame());
        assert!(!view.frame_due(now + Duration::from_millis(99)));
        assert!(view.frame_due(now + PROJECTION_INTERVAL));
        let mut withdrawn = snapshot(run, 2);
        withdrawn.enabled = false;
        view.set(Some(withdrawn));
        assert!(
            view.frame_due(now + Duration::from_millis(1)),
            "withdrawal may not wait for the numeric deadline"
        );
        view.take_controls_changed();
        view.stop();
        assert!(view.frame_due(now + Duration::from_millis(1)));
    }
    #[test]
    fn reveal_projects_latest_accepted_progress_immediately_then_restores_numeric_throttle() {
        let run = cell_id::SystemIdGenerator.generate();
        let now = Instant::now();
        let mut view = LibraryTaskProgressView::default();
        view.begin(run);
        view.set(Some(snapshot(run, 1)));
        assert!(view.project(now));
        view.take_controls_changed();
        view.set(Some(snapshot(run, 2)));
        assert!(!view.project(now + Duration::from_millis(1)));
        assert!(view.project_on_reveal(now + Duration::from_millis(1)));
        assert_eq!(view.shown().unwrap().generation, 2);
        view.take_controls_changed();
        view.set(Some(snapshot(run, 3)));
        assert!(!view.project(now + Duration::from_millis(2)));
        assert!(view.project(now + Duration::from_millis(101)));
        assert_eq!(view.shown().unwrap().generation, 3);
    }
}
