//! Optional Native session observations; callbacks are Queue completion, not
//! screen/compositor timestamps. The fixed-capacity owner contains no App,
//! Scene, device domain or GPU handle. Controller code validates view identity.
use crate::cpu_budget::{CpuBudget, CpuOwned, host_cpu_budget};
use crate::cpu_resources::ARC_HEADER;
use serde::{Serialize, Serializer, ser::SerializeSeq};
use std::{
    io::{self, Write},
    mem::size_of,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

pub const CAPACITY: usize = 256;
const MAX_PATH_BYTES: usize = 4096;
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
static NEXT_SESSION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NavigationKind {
    Orbit,
    Pan,
    Zoom,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NavigationPhase {
    Preview,
    Full,
    Equivalent,
}
impl NavigationPhase {
    fn index(self) -> usize {
        match self {
            Self::Preview => 0,
            Self::Full => 1,
            Self::Equivalent => 2,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NavigationRenderMode {
    Trace,
    Raster,
    Split,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct NavigationView {
    pub camera_bits: [u32; 17],
    pub settings_bits: [u32; 20],
    pub size: [u32; 2],
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct NavigationRequest {
    pub kind: NavigationKind,
    pub scene: u64,
    pub job: u64,
    pub device: u64,
    pub material_tag: u64,
    pub epoch_fence: u32,
    pub buffer_abi: &'static str,
    pub render_mode: NavigationRenderMode,
    pub preview: NavigationView,
    pub full: NavigationView,
    pub requested_tile: u32,
    pub target_spp: u32,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct StageObservation {
    pub phase: NavigationPhase,
    pub epoch: u32,
    pub view: NavigationView,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct RegistrationObservation {
    pub publication: StageObservation,
    pub sequence: u64,
    pub output_size: [u32; 2],
    pub render_mode: NavigationRenderMode,
    pub exposure_bits: u32,
    pub display_profile: &'static str,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct NavigationToken {
    pub session: u64,
    pub sequence: u64,
    pub slot: u16,
    pub slot_generation: u64,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Pending,
    Completed,
    Superseded,
    Cancelled,
    Abandoned,
    NoOp,
    NotApplicable,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct RegistrationDetails {
    pub sequence: u64,
    pub output_size: [u32; 2],
    pub render_mode: NavigationRenderMode,
    pub exposure_bits: u32,
    pub display_profile: &'static str,
}
#[derive(Clone, Copy)]
struct Stage {
    observation: Option<StageObservation>,
    publication_at: Option<Instant>,
    registration: Option<RegistrationDetails>,
    registered_at: Option<Instant>,
    done_at: Option<Instant>,
    abandoned_at: Option<Instant>,
    guard_pending: bool,
    late_done: bool,
}
impl Stage {
    const EMPTY: Self = Self {
        observation: None,
        publication_at: None,
        registration: None,
        registered_at: None,
        done_at: None,
        abandoned_at: None,
        guard_pending: false,
        late_done: false,
    };
}
#[derive(Clone, Copy)]
struct Record {
    token: NavigationToken,
    request: NavigationRequest,
    started: Instant,
    latest_event: Instant,
    status: RequestStatus,
    reason: Option<&'static str>,
    superseded_at: Option<Instant>,
    cancelled_at: Option<Instant>,
    stages: [Stage; 3],
}
impl Record {
    fn phase_expected(&self, phase: NavigationPhase) -> bool {
        let equivalent = self.request.preview == self.request.full;
        match phase {
            NavigationPhase::Equivalent => equivalent,
            _ => !equivalent,
        }
    }
    fn expected_view(&self, phase: NavigationPhase) -> NavigationView {
        match phase {
            NavigationPhase::Preview => self.request.preview,
            _ => self.request.full,
        }
    }
    fn accepts_new_stage(&self) -> bool {
        matches!(
            self.status,
            RequestStatus::Pending | RequestStatus::NotApplicable
        )
    }
    fn visible(&self) -> bool {
        self.request.render_mode != NavigationRenderMode::Raster
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct StageSnapshot {
    pub expected: bool,
    pub registration_applicable: bool,
    pub observation: Option<StageObservation>,
    pub registration: Option<RegistrationDetails>,
    pub publication_observed_seconds: Option<f64>,
    pub registered_seconds: Option<f64>,
    pub ui_encoder_done_seconds: Option<f64>,
    pub abandoned_seconds: Option<f64>,
    pub guard_pending: bool,
    pub late_ui_encoder_done: bool,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct RecordSnapshot {
    pub token: NavigationToken,
    pub request: NavigationRequest,
    pub status: RequestStatus,
    pub reason: Option<&'static str>,
    pub start_relative_seconds: f64,
    pub superseded_relative_seconds: Option<f64>,
    pub cancelled_relative_seconds: Option<f64>,
    pub preview: StageSnapshot,
    pub full: StageSnapshot,
    pub equivalent: StageSnapshot,
}
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct LatencySummary {
    pub retained_reached_samples: u32,
    pub min_seconds: Option<f64>,
    pub mean_seconds: Option<f64>,
    pub max_seconds: Option<f64>,
    pub p50_seconds: Option<f64>,
    pub p95_seconds: Option<f64>,
    pub p99_seconds: Option<f64>,
}
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct PhaseSummary {
    pub publication_eligible: u32,
    pub registration_eligible: u32,
    pub publication_reached: u32,
    pub registration_reached: u32,
    pub ui_encoder_done_reached: u32,
    pub publication_missing_rate: Option<f64>,
    pub registration_missing_rate: Option<f64>,
    pub ui_encoder_done_missing_rate: Option<f64>,
    pub abandoned_stages: u32,
    pub start_to_publication_observed: LatencySummary,
    pub start_to_registered: LatencySummary,
    pub start_to_ui_encoder_done: LatencySummary,
}
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct StatusCounts {
    pub pending: u32,
    pub completed: u32,
    pub superseded: u32,
    pub cancelled: u32,
    pub abandoned: u32,
    pub no_op: u32,
    pub not_applicable: u32,
}
#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct NavigationSummary {
    pub attempted: u64,
    pub accepted_retained: u32,
    pub visible_attempted: u64,
    pub visible_retained: u32,
    pub visible_successful: u32,
    pub dropped_capacity: u64,
    pub no_op_count: u64,
    pub ignored_closed: u64,
    pub success_rate_retained: Option<f64>,
    /// Capacity-dropped outcomes are unknown, so this is a retained-success lower bound.
    pub success_lower_bound_all_visible_attempts: Option<f64>,
    pub status_counts: StatusCounts,
    pub preview: PhaseSummary,
    pub full: PhaseSummary,
    pub equivalent: PhaseSummary,
    /// Exact nearest-rank pXX, conditional on this session's retained final UI completions.
    pub conditional_success_start_to_ui_encoder_done: LatencySummary,
}

pub struct SnapshotRecords {
    values: [Option<RecordSnapshot>; CAPACITY],
    len: usize,
}
impl SnapshotRecords {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn iter(&self) -> impl Iterator<Item = &RecordSnapshot> {
        self.values[..self.len].iter().filter_map(Option::as_ref)
    }
}
impl Serialize for SnapshotRecords {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.len))?;
        for record in self.iter() {
            sequence.serialize_element(record)?;
        }
        sequence.end()
    }
}
#[derive(Serialize)]
pub struct ReportSnapshot {
    pub schema_id: &'static str,
    pub schema_version: u32,
    pub default_enabled: bool,
    pub session: u64,
    pub capacity: usize,
    pub profiler_layout: ProfilerLayout,
    pub closed: bool,
    pub complete: bool,
    pub valid: bool,
    pub clock_qualified: bool,
    pub truncated: bool,
    pub snapshot_relative_seconds: f64,
    pub closed_relative_seconds: Option<f64>,
    pub inconsistent_events: u64,
    pub stale_events: u64,
    pub duplicate_events: u64,
    pub late_events: u64,
    pub post_close_events: u64,
    pub latency_scope: &'static str,
    pub percentile_scope: &'static str,
    pub complete_scope: &'static str,
    pub camera_bit_fields: [&'static str; 17],
    pub settings_bit_fields: [&'static str; 20],
    pub summary: NavigationSummary,
    pub records: SnapshotRecords,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ProfilerLayout {
    pub record_slot_bytes: usize,
    pub records_bytes: usize,
    pub owner_and_arc_header_bytes: usize,
    pub path_capacity_bytes: usize,
    pub total_profiler_managed_bytes: usize,
}

fn profiler_layout(path: &PathBuf) -> ProfilerLayout {
    let record_slot_bytes = size_of::<Option<Record>>();
    let records_bytes = record_slot_bytes * CAPACITY;
    let owner_and_arc_header_bytes = size_of::<CpuOwned<Mutex<State>>>() + ARC_HEADER;
    ProfilerLayout {
        record_slot_bytes,
        records_bytes,
        owner_and_arc_header_bytes,
        path_capacity_bytes: path.capacity(),
        total_profiler_managed_bytes: records_bytes + owner_and_arc_header_bytes + path.capacity(),
    }
}

struct State {
    records: Box<[Option<Record>; CAPACITY]>,
    report_path: PathBuf,
    session: u64,
    origin: Instant,
    next_sequence: u64,
    len: usize,
    attempted: u64,
    visible_attempted: u64,
    dropped_capacity: u64,
    no_op_count: u64,
    ignored_closed: u64,
    inconsistent_events: u64,
    stale_events: u64,
    duplicate_events: u64,
    late_events: u64,
    post_close_events: u64,
    closed_at: Option<Instant>,
    export_attempted: bool,
}
fn seconds(now: Instant, since: Instant) -> f64 {
    now.saturating_duration_since(since).as_secs_f64()
}
fn ratio(numerator: u64, denominator: u64) -> Option<f64> {
    (denominator != 0).then(|| numerator as f64 / denominator as f64)
}
fn increment(value: &mut u64) {
    *value = value.saturating_add(1);
}
impl State {
    fn index(&mut self, token: NavigationToken) -> Option<usize> {
        let index = token.slot as usize;
        if token.session != self.session
            || index >= self.len
            || self.records[index].is_none_or(|record| record.token != token)
        {
            increment(&mut self.stale_events);
            return None;
        }
        Some(index)
    }
    fn valid_time(&mut self, now: Instant, since: Instant) -> bool {
        if now < since {
            increment(&mut self.inconsistent_events);
            false
        } else {
            true
        }
    }
    fn event_closed(&mut self) {
        if self.closed_at.is_some() {
            increment(&mut self.post_close_events);
        }
    }
    fn accept(
        &mut self,
        started: Instant,
        mut request: NavigationRequest,
    ) -> Option<NavigationToken> {
        increment(&mut self.attempted);
        if request.render_mode != NavigationRenderMode::Raster {
            increment(&mut self.visible_attempted);
        }
        if self.closed_at.is_some() {
            increment(&mut self.ignored_closed);
            return None;
        }
        if self.len == CAPACITY {
            increment(&mut self.dropped_capacity);
            return None;
        }
        let Some(sequence) = self.next_sequence.checked_add(1) else {
            increment(&mut self.dropped_capacity);
            increment(&mut self.inconsistent_events);
            return None;
        };
        self.next_sequence = sequence;
        let token = NavigationToken {
            session: self.session,
            sequence,
            slot: self.len as u16,
            slot_generation: sequence,
        };
        let invalid = request.buffer_abi.len() > 64 || started < self.origin;
        if request.buffer_abi.len() > 64 {
            request.buffer_abi = "invalid_bounded_metadata";
        }
        if invalid {
            increment(&mut self.inconsistent_events);
        }
        self.records[self.len] = Some(Record {
            token,
            request,
            started,
            latest_event: started,
            status: if invalid {
                RequestStatus::Cancelled
            } else if request.render_mode == NavigationRenderMode::Raster {
                RequestStatus::NotApplicable
            } else {
                RequestStatus::Pending
            },
            reason: invalid.then_some("invalid_metadata_or_clock"),
            superseded_at: None,
            cancelled_at: None,
            stages: [Stage::EMPTY; 3],
        });
        self.len += 1;
        Some(token)
    }
    fn stop(
        &mut self,
        token: NavigationToken,
        now: Instant,
        status: RequestStatus,
        reason: Option<&'static str>,
    ) {
        let Some(index) = self.index(token) else {
            return;
        };
        let mut record = self.records[index].unwrap();
        if !self.valid_time(now, record.latest_event) {
            return;
        }
        record.latest_event = now;
        self.event_closed();
        if status == RequestStatus::Superseded {
            record.superseded_at.get_or_insert(now);
        } else {
            record.cancelled_at.get_or_insert(now);
        }
        if record.status != RequestStatus::Completed && record.accepts_new_stage() {
            record.status = status;
            if status == RequestStatus::NoOp {
                increment(&mut self.no_op_count);
            }
            record.reason = reason.map(|reason| {
                if reason.len() <= 128 {
                    reason
                } else {
                    "reason_exceeds_bound"
                }
            });
        }
        self.records[index] = Some(record);
    }
    fn publication(
        &mut self,
        token: NavigationToken,
        now: Instant,
        observation: StageObservation,
    ) -> bool {
        let Some(index) = self.index(token) else {
            return false;
        };
        let mut record = self.records[index].unwrap();
        if !record.accepts_new_stage() || self.closed_at.is_some() {
            increment(&mut self.late_events);
            return false;
        }
        if !self.valid_time(now, record.latest_event) {
            return false;
        }
        if !record.phase_expected(observation.phase)
            || observation.view != record.expected_view(observation.phase)
        {
            increment(&mut self.inconsistent_events);
            return false;
        }
        let stage = &mut record.stages[observation.phase.index()];
        if stage.publication_at.is_some() {
            increment(&mut self.duplicate_events);
            return false;
        }
        stage.observation = Some(observation);
        stage.publication_at = Some(now);
        record.latest_event = now;
        self.records[index] = Some(record);
        true
    }
    fn register(
        &mut self,
        token: NavigationToken,
        now: Instant,
        observation: RegistrationObservation,
    ) -> bool {
        let Some(index) = self.index(token) else {
            return false;
        };
        let mut record = self.records[index].unwrap();
        if !record.visible() {
            return false;
        }
        if !record.accepts_new_stage() || self.closed_at.is_some() {
            increment(&mut self.late_events);
            return false;
        }
        let stage = &mut record.stages[observation.publication.phase.index()];
        let Some(published) = stage.publication_at else {
            increment(&mut self.inconsistent_events);
            return false;
        };
        if !self.valid_time(now, record.latest_event.max(published)) {
            return false;
        }
        if stage.observation != Some(observation.publication)
            || observation.render_mode != record.request.render_mode
            || observation.display_profile.len() > 64
        {
            increment(&mut self.inconsistent_events);
            return false;
        }
        if stage.registered_at.is_some() {
            increment(&mut self.duplicate_events);
            return false;
        }
        stage.registration = Some(RegistrationDetails {
            sequence: observation.sequence,
            output_size: observation.output_size,
            render_mode: observation.render_mode,
            exposure_bits: observation.exposure_bits,
            display_profile: observation.display_profile,
        });
        stage.registered_at = Some(now);
        stage.guard_pending = true;
        record.latest_event = now;
        self.records[index] = Some(record);
        true
    }
    fn finish(
        &mut self,
        token: NavigationToken,
        phase: NavigationPhase,
        registration: u64,
        now: Instant,
        completed: bool,
    ) {
        let Some(index) = self.index(token) else {
            return;
        };
        let mut record = self.records[index].unwrap();
        let stage = &mut record.stages[phase.index()];
        if !stage.guard_pending
            || stage
                .registration
                .is_none_or(|r| r.sequence != registration)
        {
            increment(&mut self.duplicate_events);
            return;
        }
        let Some(registered) = stage.registered_at else {
            increment(&mut self.inconsistent_events);
            return;
        };
        if !self.valid_time(now, record.latest_event.max(registered)) {
            return;
        }
        self.event_closed();
        stage.guard_pending = false;
        record.latest_event = now;
        if completed {
            stage.done_at = Some(now);
            // A timely Full completion does not invalidate this request's
            // already-registered Preview guard. Only actual termination (or a
            // different terminal outcome) makes its later callback late.
            stage.late_done = !matches!(
                record.status,
                RequestStatus::Pending | RequestStatus::Completed
            ) || record.superseded_at.is_some()
                || record.cancelled_at.is_some()
                || self.closed_at.is_some();
            if stage.late_done {
                increment(&mut self.late_events);
            } else if phase != NavigationPhase::Preview {
                record.status = RequestStatus::Completed;
            }
        } else {
            stage.abandoned_at = Some(now);
            if record.status == RequestStatus::Pending && phase != NavigationPhase::Preview {
                record.status = RequestStatus::Abandoned;
                record.reason = Some("ui_encoder_abandoned");
            }
        }
        self.records[index] = Some(record);
    }
    fn clock_qualified(&self, now: Instant) -> bool {
        now >= self.origin
            && self.closed_at.is_none_or(|closed| now >= closed)
            && self.records[..self.len]
                .iter()
                .flatten()
                .all(|record| now >= record.latest_event)
    }
    fn snapshot(&self, now: Instant) -> ReportSnapshot {
        let clock_qualified = self.clock_qualified(now);
        let records = SnapshotRecords {
            values: std::array::from_fn(|index| {
                self.records[index].map(|record| {
                    let stage = |phase: NavigationPhase| {
                        let progress = record.stages[phase.index()];
                        StageSnapshot {
                            expected: record.phase_expected(phase),
                            registration_applicable: record.phase_expected(phase)
                                && record.visible(),
                            observation: progress.observation,
                            registration: progress.registration,
                            publication_observed_seconds: progress
                                .publication_at
                                .map(|at| seconds(at, record.started)),
                            registered_seconds: progress
                                .registered_at
                                .map(|at| seconds(at, record.started)),
                            ui_encoder_done_seconds: progress
                                .done_at
                                .map(|at| seconds(at, record.started)),
                            abandoned_seconds: progress
                                .abandoned_at
                                .map(|at| seconds(at, record.started)),
                            guard_pending: progress.guard_pending,
                            late_ui_encoder_done: progress.late_done,
                        }
                    };
                    RecordSnapshot {
                        token: record.token,
                        request: record.request,
                        status: record.status,
                        reason: record.reason,
                        start_relative_seconds: seconds(record.started, self.origin),
                        superseded_relative_seconds: record
                            .superseded_at
                            .map(|at| seconds(at, self.origin)),
                        cancelled_relative_seconds: record
                            .cancelled_at
                            .map(|at| seconds(at, self.origin)),
                        preview: stage(NavigationPhase::Preview),
                        full: stage(NavigationPhase::Full),
                        equivalent: stage(NavigationPhase::Equivalent),
                    }
                })
            }),
            len: self.len,
        };
        let mut summary = NavigationSummary {
            attempted: self.attempted,
            accepted_retained: self.len as u32,
            visible_attempted: self.visible_attempted,
            dropped_capacity: self.dropped_capacity,
            no_op_count: self.no_op_count,
            ignored_closed: self.ignored_closed,
            ..Default::default()
        };
        let mut pending_guards = 0;
        for record in self.records[..self.len].iter().flatten() {
            if record.visible() {
                summary.visible_retained += 1;
            }
            let statuses = &mut summary.status_counts;
            match record.status {
                RequestStatus::Pending => statuses.pending += 1,
                RequestStatus::Completed => {
                    statuses.completed += 1;
                    summary.visible_successful += 1;
                }
                RequestStatus::Superseded => statuses.superseded += 1,
                RequestStatus::Cancelled => statuses.cancelled += 1,
                RequestStatus::Abandoned => statuses.abandoned += 1,
                RequestStatus::NoOp => statuses.no_op += 1,
                RequestStatus::NotApplicable => statuses.not_applicable += 1,
            }
            pending_guards += record
                .stages
                .iter()
                .filter(|stage| stage.guard_pending)
                .count();
        }
        summary.success_rate_retained = ratio(
            summary.visible_successful as u64,
            summary.visible_retained as u64,
        );
        summary.success_lower_bound_all_visible_attempts =
            ratio(summary.visible_successful as u64, summary.visible_attempted);
        summary.preview = phase_summary(self, NavigationPhase::Preview);
        summary.full = phase_summary(self, NavigationPhase::Full);
        summary.equivalent = phase_summary(self, NavigationPhase::Equivalent);
        summary.conditional_success_start_to_ui_encoder_done = latency(
            self.records[..self.len]
                .iter()
                .flatten()
                .filter(|record| record.status == RequestStatus::Completed)
                .filter_map(|record| {
                    record
                        .stages
                        .iter()
                        .filter_map(|stage| {
                            stage
                                .done_at
                                .filter(|_| !stage.late_done)
                                .map(|at| seconds(at, record.started))
                        })
                        .last()
                }),
        );
        ReportSnapshot {
            schema_id: "cell.raytrace_navigation_diagnostics",
            schema_version: 1,
            default_enabled: false,
            session: self.session,
            capacity: CAPACITY,
            profiler_layout: profiler_layout(&self.report_path),
            closed: self.closed_at.is_some(),
            complete: clock_qualified
                && self.closed_at.is_some()
                && summary.status_counts.pending == 0
                && pending_guards == 0
                && self.dropped_capacity == 0
                && self.inconsistent_events == 0,
            valid: clock_qualified && self.inconsistent_events == 0,
            clock_qualified,
            truncated: self.dropped_capacity != 0,
            snapshot_relative_seconds: seconds(now, self.origin),
            closed_relative_seconds: self.closed_at.map(|at| seconds(at, self.origin)),
            inconsistent_events: self.inconsistent_events,
            stale_events: self.stale_events,
            duplicate_events: self.duplicate_events,
            late_events: self.late_events,
            post_close_events: self.post_close_events,
            latency_scope: "Host-observed publication and external-image registration; UI encoder Queue callback is not compositor/scanout/input latency. Raster publications are hidden trace work, registration/UI endpoints not applicable.",
            percentile_scope: "Exact nearest-rank pXX of this session's retained reached-stage samples, conditional on timely successful endpoints; failures/missing/dropped remain in separate denominators. No extrapolation beyond 256 retained requests.",
            complete_scope: "Closed diagnostic session with no pending visible requests/guards, no capacity truncation or inconsistent events; terminal failures may remain. Not render success or screen-presentation completeness. Snapshot is frozen before file publication; later callbacks do not rewrite it.",
            camera_bit_fields: [
                "position_x",
                "position_y",
                "position_z",
                "target_x",
                "target_y",
                "target_z",
                "up_x",
                "up_y",
                "up_z",
                "fov_y",
                "projection_tag",
                "orthographic_half_height",
                "aspect_present",
                "aspect_ratio",
                "near",
                "far_present",
                "far",
            ],
            settings_bit_fields: [
                "mask_filter",
                "normal_filter",
                "sampling",
                "shadow_present",
                "shadow_height",
                "grounded_present",
                "capture_height",
                "radius",
                "ground_height",
                "center_x",
                "center_z",
                "seed",
                "max_bounces",
                "diffuse_bounces",
                "glossy_bounces",
                "roulette_start",
                "environment_rotation",
                "environment_intensity",
                "debug_mode",
                "background_mode",
            ],
            summary,
            records,
        }
    }
}
fn latency(values: impl Iterator<Item = f64>) -> LatencySummary {
    let mut retained = [0f64; CAPACITY];
    let mut count = 0;
    let mut total = 0.;
    for value in values.take(CAPACITY) {
        retained[count] = value;
        total += value;
        count += 1;
    }
    if count == 0 {
        return LatencySummary::default();
    }
    retained[..count].sort_unstable_by(f64::total_cmp);
    let percentile = |p: usize| Some(retained[(count * p).div_ceil(100).max(1) - 1]);
    LatencySummary {
        retained_reached_samples: count as u32,
        min_seconds: Some(retained[0]),
        mean_seconds: Some(total / count as f64),
        max_seconds: Some(retained[count - 1]),
        p50_seconds: percentile(50),
        p95_seconds: percentile(95),
        p99_seconds: percentile(99),
    }
}
fn phase_summary(state: &State, phase: NavigationPhase) -> PhaseSummary {
    let mut summary = PhaseSummary::default();
    for record in state.records[..state.len]
        .iter()
        .flatten()
        .filter(|record| record.phase_expected(phase))
    {
        summary.publication_eligible += 1;
        let stage = record.stages[phase.index()];
        summary.publication_reached += u32::from(stage.publication_at.is_some());
        if record.visible() {
            summary.registration_eligible += 1;
            summary.registration_reached += u32::from(stage.registered_at.is_some());
            summary.ui_encoder_done_reached +=
                u32::from(stage.done_at.is_some() && !stage.late_done);
        }
        summary.abandoned_stages += u32::from(stage.abandoned_at.is_some());
    }
    summary.publication_missing_rate = ratio(
        (summary.publication_eligible - summary.publication_reached) as u64,
        summary.publication_eligible as u64,
    );
    summary.registration_missing_rate = ratio(
        (summary.registration_eligible - summary.registration_reached) as u64,
        summary.registration_eligible as u64,
    );
    summary.ui_encoder_done_missing_rate = ratio(
        (summary.registration_eligible - summary.ui_encoder_done_reached) as u64,
        summary.registration_eligible as u64,
    );
    let values = |endpoint| {
        state.records[..state.len]
            .iter()
            .flatten()
            .filter(move |record| record.phase_expected(phase))
            .filter_map(move |record| {
                let stage = record.stages[phase.index()];
                match endpoint {
                    0 => stage.publication_at,
                    1 => stage.registered_at,
                    _ => stage.done_at.filter(|_| !stage.late_done),
                }
                .map(|at| seconds(at, record.started))
            })
    };
    summary.start_to_publication_observed = latency(values(0));
    summary.start_to_registered = latency(values(1));
    summary.start_to_ui_encoder_done = latency(values(2));
    summary
}

#[derive(Clone)]
pub struct NavigationDiagnostics {
    owner: Arc<CpuOwned<Mutex<State>>>,
}
impl NavigationDiagnostics {
    pub fn managed_bytes(path: &PathBuf) -> usize {
        profiler_layout(path).total_profiler_managed_bytes
    }
    pub fn new(path: PathBuf) -> Result<Self, String> {
        Self::with_budget(path, host_cpu_budget(), Instant::now())
    }
    fn with_budget(path: PathBuf, budget: &CpuBudget, origin: Instant) -> Result<Self, String> {
        if !path.is_absolute()
            || path.as_os_str().is_empty()
            || path.as_os_str().as_encoded_bytes().len() > MAX_PATH_BYTES
            || path.capacity() > MAX_PATH_BYTES * 2
        {
            return Err("navigation report path exceeds bounded metadata".into());
        }
        match std::fs::symlink_metadata(&path) {
            Ok(_) => return Err("navigation report requires a new output path".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
        let session = NEXT_SESSION
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| "navigation session identity exhausted")?;
        let bytes = Self::managed_bytes(&path);
        let mut phase = budget.reserve(bytes).map_err(|e| e.to_string())?;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(CAPACITY)
            .map_err(|_| "navigation slots allocation failed")?;
        if slots.capacity() != CAPACITY {
            return Err("navigation slots exceeded their declared capacity".into());
        }
        slots.resize(CAPACITY, None);
        let records = slots
            .into_boxed_slice()
            .try_into()
            .map_err(|_| "navigation fixed slot layout mismatch")?;
        let state = State {
            records,
            report_path: path,
            session,
            origin,
            next_sequence: 0,
            len: 0,
            attempted: 0,
            visible_attempted: 0,
            dropped_capacity: 0,
            no_op_count: 0,
            ignored_closed: 0,
            inconsistent_events: 0,
            stale_events: 0,
            duplicate_events: 0,
            late_events: 0,
            post_close_events: 0,
            closed_at: None,
            export_attempted: false,
        };
        Ok(Self {
            owner: Arc::new(
                phase
                    .own(Mutex::new(state), bytes)
                    .map_err(|e| e.to_string())?,
            ),
        })
    }
    fn state(&self) -> MutexGuard<'_, State> {
        match self.owner.lock() {
            Ok(state) => state,
            Err(error) => {
                let mut state = error.into_inner();
                increment(&mut state.inconsistent_events);
                state
            }
        }
    }
    pub fn accept_at(
        &self,
        started: Instant,
        request: NavigationRequest,
    ) -> Option<NavigationToken> {
        self.state().accept(started, request)
    }
    pub fn supersede_at(&self, token: NavigationToken, now: Instant) {
        self.state()
            .stop(token, now, RequestStatus::Superseded, Some("superseded"));
    }
    pub fn supersede_now(&self, token: NavigationToken) {
        let mut state = self.state();
        state.stop(
            token,
            Instant::now(),
            RequestStatus::Superseded,
            Some("superseded"),
        );
    }
    pub fn cancel_at(&self, token: NavigationToken, now: Instant, reason: &'static str) {
        self.state()
            .stop(token, now, RequestStatus::Cancelled, Some(reason));
    }
    pub fn cancel_now(&self, token: NavigationToken, reason: &'static str) {
        let mut state = self.state();
        state.stop(
            token,
            Instant::now(),
            RequestStatus::Cancelled,
            Some(reason),
        );
    }
    pub fn no_op_now(&self) {
        let mut state = self.state();
        increment(&mut state.attempted);
        increment(&mut state.no_op_count);
    }
    pub fn mark_no_op_now(&self, token: NavigationToken) {
        let mut state = self.state();
        state.stop(token, Instant::now(), RequestStatus::NoOp, Some("no_op"));
    }
    pub fn publication_observed_at(
        &self,
        token: NavigationToken,
        now: Instant,
        observation: StageObservation,
    ) -> bool {
        self.state().publication(token, now, observation)
    }
    pub fn publication_observed_now(
        &self,
        token: NavigationToken,
        observation: StageObservation,
    ) -> bool {
        let mut state = self.state();
        state.publication(token, Instant::now(), observation)
    }
    pub fn registered_at(
        &self,
        token: NavigationToken,
        now: Instant,
        observation: RegistrationObservation,
    ) -> Option<CompletionGuard> {
        if !self.state().register(token, now, observation) {
            return None;
        }
        Some(CompletionGuard {
            diagnostics: self.clone(),
            token,
            phase: observation.publication.phase,
            registration: observation.sequence,
            finished: false,
        })
    }
    pub fn registered_now(
        &self,
        token: NavigationToken,
        observation: RegistrationObservation,
    ) -> Option<CompletionGuard> {
        let mut state = self.state();
        if !state.register(token, Instant::now(), observation) {
            return None;
        }
        Some(CompletionGuard {
            diagnostics: self.clone(),
            token,
            phase: observation.publication.phase,
            registration: observation.sequence,
            finished: false,
        })
    }
    pub fn snapshot_at(&self, now: Instant) -> ReportSnapshot {
        self.state().snapshot(now)
    }
    pub fn snapshot_now(&self) -> ReportSnapshot {
        let state = self.state();
        state.snapshot(Instant::now())
    }
    pub fn close_snapshot_at(&self, now: Instant) -> ReportSnapshot {
        let mut state = self.state();
        // An invalid explicit clock is an invalid observation, not permission
        // to close a session before events that are already retained.
        if state.clock_qualified(now) {
            state.closed_at.get_or_insert(now);
        }
        state.snapshot(now)
    }
    pub fn close_snapshot_now(&self) -> ReportSnapshot {
        let mut state = self.state();
        let now = Instant::now();
        state.closed_at.get_or_insert(now);
        state.snapshot(now)
    }
    pub fn close_and_export_now(&self) -> Result<ReportSnapshot, String> {
        let _phase = host_cpu_budget()
            .reserve(size_of::<ReportSnapshot>() + MAX_OUTPUT_BYTES + MAX_PATH_BYTES)
            .map_err(|e| e.to_string())?;
        let (snapshot, path) = {
            let mut state = self.state();
            if state.export_attempted {
                return Err("navigation report export already attempted".into());
            }
            state.export_attempted = true;
            let now = Instant::now();
            state.closed_at.get_or_insert(now);
            (state.snapshot(now), state.report_path.clone())
        };
        if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        crate::snapshot::write_artifact_new(&path, |file| {
            let mut bounded = BoundedWriter {
                inner: file,
                written: 0,
            };
            serde_json::to_writer_pretty(&mut bounded, &snapshot).map_err(|e| e.to_string())?;
            bounded.write_all(b"\n").map_err(|e| e.to_string())
        })?;
        Ok(snapshot)
    }
}
pub struct CompletionGuard {
    diagnostics: NavigationDiagnostics,
    token: NavigationToken,
    phase: NavigationPhase,
    registration: u64,
    finished: bool,
}
impl CompletionGuard {
    pub fn complete_at(mut self, now: Instant) {
        self.finished = true;
        self.diagnostics
            .state()
            .finish(self.token, self.phase, self.registration, now, true);
    }
    pub fn complete_now(mut self) {
        self.finished = true;
        let mut state = self.diagnostics.state();
        state.finish(
            self.token,
            self.phase,
            self.registration,
            Instant::now(),
            true,
        );
    }
    pub fn abandon_at(mut self, now: Instant) {
        self.finished = true;
        self.diagnostics
            .state()
            .finish(self.token, self.phase, self.registration, now, false);
    }
}
impl Drop for CompletionGuard {
    fn drop(&mut self) {
        if !self.finished {
            let mut state = self.diagnostics.state();
            state.finish(
                self.token,
                self.phase,
                self.registration,
                Instant::now(),
                false,
            );
        }
    }
}
struct BoundedWriter<W> {
    inner: W,
    written: usize,
}
impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_OUTPUT_BYTES.saturating_sub(self.written) {
            return Err(io::Error::other("navigation report exceeds output budget"));
        }
        let count = self.inner.write(bytes)?;
        self.written += count;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    static PATH_SEQUENCE: AtomicU64 = AtomicU64::new(1);
    fn path() -> PathBuf {
        let sequence = PATH_SEQUENCE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .unwrap();
        PathBuf::from(format!(
            "/Volumes/App/codex/Cell-raytrace-qa/rt4k/cpu-navigation-{}-{sequence}.json",
            std::process::id()
        ))
    }
    fn at(origin: Instant, ms: u64) -> Instant {
        origin + Duration::from_millis(ms)
    }
    fn diagnostics(origin: Instant) -> NavigationDiagnostics {
        let path = path();
        NavigationDiagnostics::with_budget(
            path.clone(),
            &CpuBudget::new(NavigationDiagnostics::managed_bytes(&path)),
            origin,
        )
        .unwrap()
    }
    fn request(equivalent: bool, mode: NavigationRenderMode) -> NavigationRequest {
        let full = NavigationView {
            camera_bits: [7; 17],
            settings_bits: [11; 20],
            size: [256, 256],
        };
        let preview = if equivalent {
            full
        } else {
            NavigationView {
                size: [128, 128],
                settings_bits: [3; 20],
                ..full
            }
        };
        NavigationRequest {
            kind: NavigationKind::Orbit,
            scene: 2,
            job: 3,
            device: 4,
            material_tag: 5,
            epoch_fence: 9,
            buffer_abi: "compact4",
            render_mode: mode,
            preview,
            full,
            requested_tile: 262144,
            target_spp: 64,
        }
    }
    fn observation(request: NavigationRequest, phase: NavigationPhase) -> StageObservation {
        StageObservation {
            phase,
            epoch: 10,
            view: if phase == NavigationPhase::Preview {
                request.preview
            } else {
                request.full
            },
        }
    }
    fn registration(publication: StageObservation, sequence: u64) -> RegistrationObservation {
        RegistrationObservation {
            publication,
            sequence,
            output_size: [640, 480],
            render_mode: NavigationRenderMode::Trace,
            exposure_bits: 0f32.to_bits(),
            display_profile: "narkowicz-fit-srgb-v1",
        }
    }
    fn first(snapshot: &ReportSnapshot) -> &RecordSnapshot {
        snapshot.records.iter().next().unwrap()
    }

    #[test]
    fn staged_cycle_requires_encoder_callback_and_preserves_actual_configuration() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        let request = request(false, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let preview = observation(request, NavigationPhase::Preview);
        assert!(diagnostics.publication_observed_at(token, at(origin, 2), preview));
        let preview_guard = diagnostics
            .registered_at(token, at(origin, 4), registration(preview, 1))
            .unwrap();
        let registered = diagnostics.snapshot_at(at(origin, 5));
        assert_eq!(first(&registered).status, RequestStatus::Pending);
        assert!(first(&registered).preview.guard_pending);
        assert_eq!(registered.summary.preview.ui_encoder_done_reached, 0);
        preview_guard.complete_at(at(origin, 6));
        let full = observation(request, NavigationPhase::Full);
        diagnostics.publication_observed_at(token, at(origin, 10), full);
        let guard = diagnostics
            .registered_at(token, at(origin, 12), registration(full, 2))
            .unwrap();
        guard.complete_at(at(origin, 14));
        let finished = diagnostics.close_snapshot_at(at(origin, 20));
        assert!(finished.complete && finished.valid);
        assert_eq!(finished.summary.visible_successful, 1);
        assert_eq!(finished.summary.success_rate_retained, Some(1.));
        assert_eq!(first(&finished).full.observation, Some(full));
        assert_eq!(first(&finished).full.registration.unwrap().sequence, 2);
        assert_eq!(
            finished
                .summary
                .conditional_success_start_to_ui_encoder_done
                .p95_seconds,
            Some(0.014)
        );
        assert_eq!(
            first(&finished).preview.ui_encoder_done_seconds,
            Some(0.006)
        );
    }

    #[test]
    fn success_denominators_include_superseded_cancelled_and_pending_requests() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        let request = request(true, NavigationRenderMode::Trace);
        let completed = diagnostics.accept_at(origin, request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        diagnostics.publication_observed_at(completed, at(origin, 1), frame);
        diagnostics
            .registered_at(completed, at(origin, 2), registration(frame, 1))
            .unwrap()
            .complete_at(at(origin, 3));
        let superseded = diagnostics.accept_at(at(origin, 4), request).unwrap();
        diagnostics.publication_observed_at(superseded, at(origin, 5), frame);
        diagnostics.supersede_at(superseded, at(origin, 6));
        let cancelled = diagnostics.accept_at(at(origin, 7), request).unwrap();
        diagnostics.cancel_at(cancelled, at(origin, 8), "missing_job");
        diagnostics.accept_at(at(origin, 9), request).unwrap();
        let report = diagnostics.close_snapshot_at(at(origin, 10));
        assert!(!report.complete);
        assert_eq!(report.summary.accepted_retained, 4);
        assert_eq!(report.summary.status_counts.completed, 1);
        assert_eq!(report.summary.status_counts.superseded, 1);
        assert_eq!(report.summary.status_counts.cancelled, 1);
        assert_eq!(report.summary.status_counts.pending, 1);
        assert_eq!(report.summary.success_rate_retained, Some(0.25));
        assert_eq!(
            report.summary.equivalent.publication_missing_rate,
            Some(0.5)
        );
        assert_eq!(
            report.summary.equivalent.registration_missing_rate,
            Some(0.75)
        );
        assert_eq!(
            report
                .summary
                .conditional_success_start_to_ui_encoder_done
                .retained_reached_samples,
            1
        );
    }

    #[test]
    fn callback_before_supersede_remains_success_and_callback_after_it_is_late() {
        let origin = Instant::now();
        for callback_first in [true, false] {
            let diagnostics = diagnostics(origin);
            let request = request(true, NavigationRenderMode::Trace);
            let token = diagnostics.accept_at(origin, request).unwrap();
            let frame = observation(request, NavigationPhase::Equivalent);
            diagnostics.publication_observed_at(token, at(origin, 1), frame);
            let guard = diagnostics
                .registered_at(token, at(origin, 2), registration(frame, 1))
                .unwrap();
            if callback_first {
                guard.complete_at(at(origin, 3));
                diagnostics.supersede_at(token, at(origin, 4));
            } else {
                diagnostics.supersede_at(token, at(origin, 3));
                guard.complete_at(at(origin, 4));
            }
            let report = diagnostics.snapshot_at(at(origin, 5));
            assert_eq!(report.summary.visible_successful, u32::from(callback_first));
            assert_eq!(
                first(&report).equivalent.late_ui_encoder_done,
                !callback_first
            );
            assert_eq!(
                first(&report).status,
                if callback_first {
                    RequestStatus::Completed
                } else {
                    RequestStatus::Superseded
                }
            );
            assert!(first(&report).equivalent.ui_encoder_done_seconds.is_some());
        }

        // Full can complete while the same token's Preview guard is still in
        // flight. That later Preview callback is a reached stage, not a late
        // request, and must not move the original Full success timestamp.
        let diagnostics = diagnostics(origin);
        let request = request(false, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let preview = observation(request, NavigationPhase::Preview);
        diagnostics.publication_observed_at(token, at(origin, 1), preview);
        let preview_guard = diagnostics
            .registered_at(token, at(origin, 2), registration(preview, 1))
            .unwrap();
        let full = observation(request, NavigationPhase::Full);
        diagnostics.publication_observed_at(token, at(origin, 3), full);
        diagnostics
            .registered_at(token, at(origin, 4), registration(full, 2))
            .unwrap()
            .complete_at(at(origin, 5));
        preview_guard.complete_at(at(origin, 7));
        let report = diagnostics.close_snapshot_at(at(origin, 8));
        assert!(report.complete && report.valid);
        assert_eq!(report.summary.preview.ui_encoder_done_reached, 1);
        assert_eq!(report.summary.full.ui_encoder_done_reached, 1);
        assert!(!first(&report).preview.late_ui_encoder_done);
        assert_eq!(first(&report).full.ui_encoder_done_seconds, Some(0.005));
        assert_eq!(report.late_events, 0);
        assert_eq!(
            report
                .summary
                .conditional_success_start_to_ui_encoder_done
                .p95_seconds,
            Some(0.005)
        );
        diagnostics
            .state()
            .finish(token, NavigationPhase::Full, 2, at(origin, 9), true);
        let duplicate = diagnostics.snapshot_at(at(origin, 10));
        assert_eq!(duplicate.duplicate_events, 1);
        assert_eq!(first(&duplicate).full.ui_encoder_done_seconds, Some(0.005));
    }

    // Keep each ~337 KiB snapshot in a separate, non-inlined frame. Lexical
    // scopes/drop alone need not make the compiler reuse a test's stack slots.
    // This checks the real owned snapshot API without raising the test stack.
    #[inline(never)]
    fn assert_clock_snapshot(
        diagnostics: &NavigationDiagnostics,
        now: Instant,
        close: bool,
        expected: (bool, bool, bool),
    ) {
        let snapshot = if close {
            diagnostics.close_snapshot_at(now)
        } else {
            diagnostics.snapshot_at(now)
        };
        assert_eq!(snapshot.clock_qualified, expected.0);
        assert_eq!(snapshot.valid, expected.0);
        assert_eq!(snapshot.closed, expected.1);
        assert_eq!(snapshot.complete, expected.2);
        assert_eq!(snapshot.inconsistent_events, 0);
    }

    #[test]
    fn explicit_snapshot_clocks_before_origin_events_or_close_are_unqualified() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        assert_clock_snapshot(
            &diagnostics,
            origin - Duration::from_millis(1),
            false,
            (false, false, false),
        );

        let request = request(true, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        diagnostics.publication_observed_at(token, at(origin, 1), frame);
        diagnostics
            .registered_at(token, at(origin, 2), registration(frame, 1))
            .unwrap()
            .complete_at(at(origin, 3));
        assert_clock_snapshot(&diagnostics, at(origin, 2), false, (false, false, false));
        assert_clock_snapshot(&diagnostics, at(origin, 2), true, (false, false, false));
        assert_clock_snapshot(&diagnostics, at(origin, 4), false, (true, false, false));
        assert_clock_snapshot(&diagnostics, at(origin, 5), true, (true, true, true));
        assert_clock_snapshot(&diagnostics, at(origin, 4), false, (false, true, false));
    }

    #[test]
    fn abandoned_preview_keeps_full_eligible_and_final_abandon_is_a_failure() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        let request = request(false, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let preview = observation(request, NavigationPhase::Preview);
        diagnostics.publication_observed_at(token, at(origin, 1), preview);
        diagnostics
            .registered_at(token, at(origin, 2), registration(preview, 1))
            .unwrap()
            .abandon_at(at(origin, 3));
        let pending = diagnostics.snapshot_at(at(origin, 4));
        assert_eq!(first(&pending).status, RequestStatus::Pending);
        assert_eq!(pending.summary.preview.abandoned_stages, 1);
        let full = observation(request, NavigationPhase::Full);
        diagnostics.publication_observed_at(token, at(origin, 5), full);
        diagnostics
            .registered_at(token, at(origin, 6), registration(full, 2))
            .unwrap()
            .abandon_at(at(origin, 7));
        let failed = diagnostics.close_snapshot_at(at(origin, 8));
        assert_eq!(first(&failed).status, RequestStatus::Abandoned);
        assert_eq!(failed.summary.visible_successful, 0);
        assert_eq!(failed.summary.full.ui_encoder_done_missing_rate, Some(1.));
        assert!(
            failed
                .summary
                .conditional_success_start_to_ui_encoder_done
                .p99_seconds
                .is_none()
        );
    }

    #[test]
    fn stale_session_generation_and_non_monotonic_events_do_not_rewrite_records() {
        let origin = Instant::now();
        let first_owner = diagnostics(origin);
        let second_owner = diagnostics(origin);
        let request = request(true, NavigationRenderMode::Trace);
        let old = first_owner.accept_at(origin, request).unwrap();
        let current = second_owner.accept_at(origin, request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        assert!(!second_owner.publication_observed_at(old, at(origin, 1), frame));
        let mut corrupt = current;
        corrupt.slot_generation += 1;
        assert!(!second_owner.publication_observed_at(corrupt, at(origin, 1), frame));
        assert!(second_owner.publication_observed_at(current, at(origin, 3), frame));
        assert!(
            second_owner
                .registered_at(current, at(origin, 2), registration(frame, 1))
                .is_none()
        );
        let report = second_owner.snapshot_at(at(origin, 4));
        assert_eq!(report.stale_events, 2);
        assert!(!report.valid);
        assert_eq!(
            first(&report).equivalent.publication_observed_seconds,
            Some(0.003)
        );
        assert!(first(&report).equivalent.registered_seconds.is_none());
        assert_eq!(first(&report).token, current);
    }

    #[test]
    fn capacity_never_reuses_active_slots_and_reports_all_dropped_attempts() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        let request = request(true, NavigationRenderMode::Trace);
        let first = diagnostics.accept_at(origin, request).unwrap();
        for _ in 1..CAPACITY {
            diagnostics.accept_at(origin, request).unwrap();
        }
        for _ in 0..7 {
            assert!(diagnostics.accept_at(origin, request).is_none());
        }
        let report = diagnostics.close_snapshot_at(at(origin, 1));
        assert_eq!(report.records.len(), CAPACITY);
        assert_eq!(report.summary.attempted, CAPACITY as u64 + 7);
        assert_eq!(report.summary.dropped_capacity, 7);
        assert!(report.truncated && !report.complete);
        assert_eq!(report.records.iter().next().unwrap().token, first);
        assert_eq!(report.summary.status_counts.pending, CAPACITY as u32);
    }

    #[test]
    fn raster_publication_is_retained_but_not_a_visible_success_and_no_op_is_counted() {
        let origin = Instant::now();
        let diagnostics = diagnostics(origin);
        let request = request(true, NavigationRenderMode::Raster);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        assert!(diagnostics.publication_observed_at(token, at(origin, 1), frame));
        assert!(
            diagnostics
                .registered_at(token, at(origin, 2), registration(frame, 1))
                .is_none()
        );
        diagnostics.no_op_now();
        let report = diagnostics.close_snapshot_at(at(origin, 3));
        assert_eq!(report.summary.no_op_count, 1);
        assert_eq!(report.summary.visible_retained, 0);
        assert_eq!(report.summary.visible_successful, 0);
        assert_eq!(report.summary.equivalent.publication_reached, 1);
        assert_eq!(report.summary.equivalent.registration_eligible, 0);
        assert!(!first(&report).equivalent.registration_applicable);
        assert!(report.summary.success_rate_retained.is_none());
    }

    #[test]
    fn callback_guard_keeps_cpu_owner_and_drop_records_abandonment() {
        let origin = Instant::now();
        let path = path();
        let owned_path = path.clone();
        let bytes = NavigationDiagnostics::managed_bytes(&owned_path);
        let budget = CpuBudget::new(bytes);
        let diagnostics = NavigationDiagnostics::with_budget(owned_path, &budget, origin).unwrap();
        let request = request(true, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(origin, request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        assert!(diagnostics.publication_observed_now(token, frame));
        let guard = diagnostics
            .registered_now(token, registration(frame, 1))
            .unwrap();
        let snapshot = diagnostics.snapshot_now();
        assert_eq!(snapshot.profiler_layout.total_profiler_managed_bytes, bytes);
        assert_eq!(
            snapshot.profiler_layout.records_bytes,
            size_of::<[Option<Record>; CAPACITY]>()
        );
        drop(diagnostics);
        assert_eq!(budget.stats().unwrap().used, bytes);
        let retry_path = path.clone();
        assert_eq!(NavigationDiagnostics::managed_bytes(&retry_path), bytes);
        assert!(NavigationDiagnostics::with_budget(retry_path, &budget, origin).is_err());
        let callback_owner = guard.diagnostics.clone();
        drop(guard);
        assert_eq!(
            callback_owner
                .snapshot_now()
                .summary
                .status_counts
                .abandoned,
            1
        );
        assert_eq!(budget.stats().unwrap().used, bytes);
        drop(callback_owner);
        assert_eq!(budget.stats().unwrap().used, 0);
    }

    #[test]
    fn export_freezes_pending_state_and_never_overwrites_an_existing_report() {
        let path = path();
        let diagnostics = NavigationDiagnostics::new(path.clone()).unwrap();
        let request = request(true, NavigationRenderMode::Trace);
        let token = diagnostics.accept_at(Instant::now(), request).unwrap();
        let frame = observation(request, NavigationPhase::Equivalent);
        diagnostics.publication_observed_now(token, frame);
        let guard = diagnostics
            .registered_now(token, registration(frame, 1))
            .unwrap();
        let frozen = diagnostics.close_and_export_now().unwrap();
        assert!(frozen.closed && !frozen.complete);
        assert!(first(&frozen).equivalent.guard_pending);
        let bytes = std::fs::read(&path).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["complete"], false);
        assert_eq!(json["default_enabled"], false);
        guard.complete_now();
        assert_eq!(diagnostics.snapshot_now().post_close_events, 1);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(NavigationDiagnostics::new(path.clone()).is_err());
        assert!(diagnostics.close_and_export_now().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_file(&path).unwrap();
        assert!(NavigationDiagnostics::new(PathBuf::from("relative.json")).is_err());
        assert!(diagnostics.snapshot_now().closed);
    }
}
