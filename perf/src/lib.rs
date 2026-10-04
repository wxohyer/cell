//! Low-overhead, application-neutral performance measurements for Cell.

use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

pub const REPORT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Distribution {
    pub samples: usize,
    pub min: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub mean: f64,
}

pub const COMMAND_REPORT_SCHEMA_VERSION: u32 = 1;

/// Microsecond fields for one formal Project Command. The fields are deliberately
/// separate so durable storage and UI queueing cannot disappear into a single number.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct CommandTimings {
    pub request_build_us: f64,
    pub queue_us: f64,
    pub local_prepare_compute_us: f64,
    pub apply_recheck_compute_us: f64,
    pub legacy_publication_compute_us: f64,
    pub storage_wait_us: f64,
    pub durable_fence_us: f64,
    pub authority_install_us: f64,
    pub receipt_view_us: f64,
    pub receipt_queue_us: f64,
    pub confirm_to_view_wall_us: f64,
    pub other_local_compute_us: f64,
    pub legacy_transaction_wall_us: f64,
    pub command_wall_us: f64,
}

impl CommandTimings {
    pub fn local_edit_compute_us(&self) -> f64 {
        self.request_build_us
            + self.local_prepare_compute_us
            + self.apply_recheck_compute_us
            + self.authority_install_us
            + self.receipt_view_us
            + self.other_local_compute_us
    }

    pub fn local_edit_compute_ms(&self) -> f64 {
        self.local_edit_compute_us() / 1_000.0
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CommandSample {
    pub command_id: String,
    pub project_id: String,
    pub document_id: String,
    pub operation: String,
    pub batch: usize,
    pub status: String,
    pub completed: bool,
    pub fallback_reason: Option<String>,
    pub timings: CommandTimings,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CommandReportSummary {
    pub requested: usize,
    pub completed: usize,
    pub incomplete: usize,
    pub local_edit_compute_ms: Option<Distribution>,
    pub command_wall_ms: Option<Distribution>,
    pub confirm_to_view_wall_ms: Option<Distribution>,
    pub legacy_transaction_wall_ms: Option<Distribution>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CommandPerformanceReport {
    #[serde(deserialize_with = "baseline_generation")]
    pub format_generation: String,
    #[serde(deserialize_with = "commandperformancereport_schema")]
    pub schema_id: String,
    #[serde(deserialize_with = "baseline_version")]
    pub schema: u32,
    pub scenario: String,
    pub profile: String,
    pub metadata: BTreeMap<String, String>,
    pub samples: Vec<CommandSample>,
    pub summary: CommandReportSummary,
}

impl CommandPerformanceReport {
    pub fn new(
        scenario: impl Into<String>,
        profile: impl Into<String>,
        metadata: BTreeMap<String, String>,
        requested: usize,
        samples: Vec<CommandSample>,
    ) -> Self {
        let completed = samples.iter().filter(|sample| sample.completed).count();
        let local_edit_compute_ms = Distribution::from_values(
            samples
                .iter()
                .filter(|sample| sample.completed)
                .map(|sample| sample.timings.local_edit_compute_ms()),
        );
        let command_wall_ms = Distribution::from_values(
            samples
                .iter()
                .filter(|sample| sample.completed)
                .map(|sample| sample.timings.command_wall_us / 1_000.0),
        );
        let confirm_to_view_wall_ms = Distribution::from_values(
            samples
                .iter()
                .filter(|sample| sample.completed)
                .map(|sample| sample.timings.confirm_to_view_wall_us / 1_000.0),
        );
        let legacy_transaction_wall_ms = Distribution::from_values(
            samples
                .iter()
                .filter(|sample| sample.completed)
                .map(|sample| sample.timings.legacy_transaction_wall_us / 1_000.0),
        );
        Self {
            format_generation: "cell-baseline-1".into(),
            schema_id: "cell.command_performance_report".into(),
            schema: COMMAND_REPORT_SCHEMA_VERSION,
            scenario: scenario.into(),
            profile: profile.into(),
            metadata,
            samples,
            summary: CommandReportSummary {
                requested,
                completed,
                incomplete: requested.saturating_sub(completed),
                local_edit_compute_ms,
                command_wall_ms,
                confirm_to_view_wall_ms,
                legacy_transaction_wall_ms,
            },
        }
    }

    pub fn is_complete(&self) -> bool {
        self.summary.requested == self.summary.completed
            && self.samples.len() == self.summary.requested
    }

    pub fn write_json(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        serde_json::to_writer_pretty(File::create(path)?, self).map_err(io::Error::other)
    }
}

impl Distribution {
    pub fn from_values(values: impl IntoIterator<Item = f64>) -> Option<Self> {
        let mut values = values
            .into_iter()
            .filter(|value| value.is_finite())
            .collect::<Vec<_>>();
        if values.is_empty() {
            return None;
        }
        values.sort_by(f64::total_cmp);
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        Some(Self {
            samples: values.len(),
            min: values[0],
            p50: percentile(&values, 0.50),
            p95: percentile(&values, 0.95),
            p99: percentile(&values, 0.99),
            max: *values.last().expect("distribution is non-empty"),
            mean,
        })
    }
}

fn percentile(sorted: &[f64], percentile: f64) -> f64 {
    let rank = (sorted.len() as f64 * percentile).ceil().max(1.0) as usize;
    let index = rank - 1;
    sorted[index.min(sorted.len() - 1)]
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct FrameSample {
    pub sequence: u64,
    pub frame_interval_ms: Option<f64>,
    pub frame_ms: f64,
    pub stages_ms: BTreeMap<String, f64>,
    pub counters: BTreeMap<String, u64>,
}

impl FrameSample {
    pub fn set_stage(&mut self, name: impl Into<String>, elapsed: Duration) {
        self.stages_ms.insert(name.into(), duration_ms(elapsed));
    }

    pub fn set_counter(&mut self, name: impl Into<String>, value: u64) {
        self.counters.insert(name.into(), value);
    }
}

pub fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReportSummary {
    pub frame_ms: Distribution,
    pub frame_interval_ms: Option<Distribution>,
    pub stages_ms: BTreeMap<String, Distribution>,
    #[serde(default)]
    pub action_samples: usize,
    #[serde(default)]
    pub action_frame_ms: Option<Distribution>,
    #[serde(default)]
    pub action_stages_ms: BTreeMap<String, Distribution>,
    /// CPU frame work that exceeded the nominal frame budget.
    pub over_60hz_percent: f64,
    pub over_120hz_percent: f64,
    /// Redraw intervals longer than the nominal cadence. This is not proof of a missed vsync.
    pub interval_over_60hz_percent: Option<f64>,
    pub interval_over_120hz_percent: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PerformanceReport {
    #[serde(deserialize_with = "baseline_generation")]
    pub format_generation: String,
    #[serde(deserialize_with = "performancereport_schema")]
    pub schema_id: String,
    #[serde(deserialize_with = "baseline_version")]
    pub schema: u32,
    pub scenario: String,
    pub profile: String,
    pub metadata: BTreeMap<String, String>,
    pub warmup_frames: usize,
    pub samples: Vec<FrameSample>,
    pub summary: ReportSummary,
}

impl PerformanceReport {
    pub fn new(
        scenario: impl Into<String>,
        profile: impl Into<String>,
        metadata: BTreeMap<String, String>,
        warmup_frames: usize,
        samples: Vec<FrameSample>,
    ) -> Option<Self> {
        let frame_ms = Distribution::from_values(samples.iter().map(|sample| sample.frame_ms))?;
        let mut stage_values = BTreeMap::<String, Vec<f64>>::new();
        for sample in &samples {
            for (name, value) in &sample.stages_ms {
                stage_values.entry(name.clone()).or_default().push(*value);
            }
        }
        let stages_ms = stage_values
            .into_iter()
            .filter_map(|(name, values)| {
                Distribution::from_values(values).map(|value| (name, value))
            })
            .collect();
        let action_samples = samples
            .iter()
            .filter(|sample| sample.counters.get("scenario.action").copied().unwrap_or(0) > 0)
            .collect::<Vec<_>>();
        let action_frame_ms =
            Distribution::from_values(action_samples.iter().map(|sample| sample.frame_ms));
        let mut action_stage_values = BTreeMap::<String, Vec<f64>>::new();
        for sample in &action_samples {
            for (name, value) in &sample.stages_ms {
                action_stage_values
                    .entry(name.clone())
                    .or_default()
                    .push(*value);
            }
        }
        let action_stages_ms = action_stage_values
            .into_iter()
            .filter_map(|(name, values)| {
                Distribution::from_values(values).map(|value| (name, value))
            })
            .collect();
        let action_sample_count = action_samples.len();
        let interval_values = samples
            .iter()
            .filter_map(|sample| sample.frame_interval_ms)
            .collect::<Vec<_>>();
        let frame_values = samples
            .iter()
            .map(|sample| sample.frame_ms)
            .collect::<Vec<_>>();
        let over_60hz_percent = over_budget_percent(&frame_values, 1_000.0 / 60.0);
        let over_120hz_percent = over_budget_percent(&frame_values, 1_000.0 / 120.0);
        let interval_over_60hz_percent = (!interval_values.is_empty())
            .then(|| over_budget_percent(&interval_values, 1_000.0 / 60.0));
        let interval_over_120hz_percent = (!interval_values.is_empty())
            .then(|| over_budget_percent(&interval_values, 1_000.0 / 120.0));
        Some(Self {
            format_generation: "cell-baseline-1".into(),
            schema_id: "cell.performance_report".into(),
            schema: REPORT_SCHEMA_VERSION,
            scenario: scenario.into(),
            profile: profile.into(),
            metadata,
            warmup_frames,
            samples,
            summary: ReportSummary {
                frame_ms,
                frame_interval_ms: Distribution::from_values(interval_values),
                stages_ms,
                action_samples: action_sample_count,
                action_frame_ms,
                action_stages_ms,
                over_60hz_percent,
                over_120hz_percent,
                interval_over_60hz_percent,
                interval_over_120hz_percent,
            },
        })
    }

    pub fn write_json(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        serde_json::to_writer_pretty(File::create(path)?, self).map_err(io::Error::other)
    }
}

fn over_budget_percent(values: &[f64], budget: f64) -> f64 {
    values.iter().filter(|value| **value > budget).count() as f64 / values.len() as f64 * 100.0
}

#[derive(Debug)]
pub struct FrameTimer {
    started: Instant,
    sample: FrameSample,
}

impl FrameTimer {
    pub fn new(sequence: u64) -> Self {
        Self {
            started: Instant::now(),
            sample: FrameSample {
                sequence,
                ..FrameSample::default()
            },
        }
    }

    pub fn stage(&mut self, name: impl Into<String>, started: Instant) {
        self.sample.set_stage(name, started.elapsed());
    }

    pub fn stage_duration(&mut self, name: impl Into<String>, elapsed: Duration) {
        self.sample.set_stage(name, elapsed);
    }

    pub fn frame_interval(&mut self, interval: Duration) {
        self.sample.frame_interval_ms = Some(duration_ms(interval));
    }

    pub fn counter(&mut self, name: impl Into<String>, value: usize) {
        self.sample.set_counter(name, value as u64);
    }

    pub fn finish(mut self) -> FrameSample {
        self.sample.frame_ms = duration_ms(self.started.elapsed());
        self.sample
    }
}

#[derive(Debug)]
pub struct PerfSession {
    scenario: String,
    output: PathBuf,
    warmup_frames: usize,
    max_samples: usize,
    observed_frames: usize,
    samples: Vec<FrameSample>,
    metadata: BTreeMap<String, String>,
    exported: bool,
}

impl PerfSession {
    /// Enables collection only when `CELL_PERF_OUTPUT` is set.
    pub fn from_env(scenario: impl Into<String>) -> Option<Self> {
        let output = env::var_os("CELL_PERF_OUTPUT").map(PathBuf::from)?;
        let scenario = env::var("CELL_PERF_SCENARIO").unwrap_or_else(|_| scenario.into());
        let warmup_frames = env_usize("CELL_PERF_WARMUP", 120);
        let max_samples = env_usize("CELL_PERF_FRAMES", 600).max(1);
        let metadata = BTreeMap::from([
            ("os".into(), env::consts::OS.into()),
            ("arch".into(), env::consts::ARCH.into()),
            (
                "build".into(),
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                }
                .into(),
            ),
        ]);
        Some(Self {
            scenario,
            output,
            warmup_frames,
            max_samples,
            observed_frames: 0,
            samples: Vec::with_capacity(max_samples),
            metadata,
            exported: false,
        })
    }

    pub fn metadata(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.metadata.insert(name.into(), value.into());
    }

    pub fn next_frame(&self) -> FrameTimer {
        FrameTimer::new(self.observed_frames as u64)
    }

    pub fn record(&mut self, sample: FrameSample) -> io::Result<bool> {
        if self.exported {
            return Ok(true);
        }
        self.observed_frames += 1;
        if self.observed_frames > self.warmup_frames {
            self.samples.push(sample);
        }
        if self.samples.len() >= self.max_samples {
            self.export()?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn export(&mut self) -> io::Result<()> {
        if self.exported || self.samples.is_empty() {
            return Ok(());
        }
        let profile = self
            .metadata
            .get("build")
            .cloned()
            .unwrap_or_else(|| "unknown".into());
        let Some(report) = PerformanceReport::new(
            self.scenario.clone(),
            profile,
            self.metadata.clone(),
            self.warmup_frames,
            self.samples.clone(),
        ) else {
            return Ok(());
        };
        report.write_json(&self.output)?;
        self.exported = true;
        Ok(())
    }
}

impl Drop for PerfSession {
    fn drop(&mut self) {
        if let Err(error) = self.export() {
            eprintln!("failed to export Cell performance report: {error}");
        }
    }
}

fn env_usize(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distributions_use_nearest_rank_percentiles() {
        let distribution = Distribution::from_values((1..=100).map(f64::from)).unwrap();
        assert_eq!(distribution.p50, 50.0);
        assert_eq!(distribution.p95, 95.0);
        assert_eq!(distribution.p99, 99.0);
        assert_eq!(distribution.mean, 50.5);
    }

    #[test]
    fn report_summarizes_stages_and_frame_budgets() {
        let samples = [5.0, 10.0, 20.0]
            .into_iter()
            .enumerate()
            .map(|(sequence, frame_ms)| FrameSample {
                sequence: sequence as u64,
                frame_interval_ms: None,
                frame_ms,
                stages_ms: BTreeMap::from([("ui.update".into(), frame_ms / 2.0)]),
                counters: if sequence == 2 {
                    BTreeMap::from([("scenario.action".into(), 1)])
                } else {
                    BTreeMap::new()
                },
            })
            .collect();
        let report =
            PerformanceReport::new("test", "release", BTreeMap::new(), 0, samples).unwrap();
        assert_eq!(report.summary.frame_ms.samples, 3);
        assert!((report.summary.over_60hz_percent - 100.0 / 3.0).abs() < 1.0e-10);
        assert_eq!(report.summary.stages_ms["ui.update"].max, 10.0);
        assert_eq!(report.summary.action_samples, 1);
        assert_eq!(report.summary.action_frame_ms.unwrap().p95, 20.0);
    }

    #[test]
    fn command_report_keeps_durable_and_view_boundaries_separate() {
        let timings = CommandTimings {
            request_build_us: 50.0,
            local_prepare_compute_us: 100.0,
            apply_recheck_compute_us: 25.0,
            authority_install_us: 40.0,
            receipt_view_us: 60.0,
            command_wall_us: 2_500.0,
            confirm_to_view_wall_us: 3_000.0,
            legacy_transaction_wall_us: 2_000.0,
            ..CommandTimings::default()
        };
        let sample = CommandSample {
            command_id: "command-1".into(),
            project_id: "project-1".into(),
            document_id: "document-1".into(),
            operation: "ui.property_set".into(),
            batch: 0,
            status: "applied".into(),
            completed: true,
            fallback_reason: None,
            timings,
        };
        let report = CommandPerformanceReport::new(
            "ui-property",
            "release",
            BTreeMap::new(),
            2,
            vec![sample],
        );

        assert!(!report.is_complete());
        assert_eq!(report.summary.completed, 1);
        assert_eq!(report.summary.incomplete, 1);
        assert_eq!(
            report.summary.local_edit_compute_ms.as_ref().unwrap().p50,
            0.275
        );
        assert_eq!(
            report.summary.confirm_to_view_wall_ms.as_ref().unwrap().p50,
            3.0
        );
    }

    #[test]
    fn command_report_marks_failed_or_missing_samples_incomplete() {
        let sample = CommandSample {
            command_id: "command-1".into(),
            project_id: "project-1".into(),
            document_id: "document-1".into(),
            operation: "scene.transform".into(),
            batch: 1,
            status: "conflict".into(),
            completed: false,
            fallback_reason: Some("revision_conflict".into()),
            timings: CommandTimings::default(),
        };
        let report = CommandPerformanceReport::new(
            "scene-property",
            "debug",
            BTreeMap::new(),
            1,
            vec![sample],
        );
        assert!(!report.is_complete());
        assert_eq!(report.summary.completed, 0);
        assert!(report.summary.local_edit_compute_ms.is_none());
    }
}

fn commandperformancereport_schema<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell.command_performance_report" {
        return Err(serde::de::Error::custom("unsupported Cell format identity"));
    }
    Ok(value)
}

fn baseline_generation<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell-baseline-1" {
        return Err(serde::de::Error::custom(
            "unsupported Cell format generation",
        ));
    }
    Ok(value)
}

fn performancereport_schema<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    if value != "cell.performance_report" {
        return Err(serde::de::Error::custom("unsupported Cell format identity"));
    }
    Ok(value)
}

fn baseline_version<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u32, D::Error> {
    let value = <u32 as serde::Deserialize>::deserialize(de)?;
    if value != 1 {
        return Err(serde::de::Error::custom("unsupported Cell format version"));
    }
    Ok(value)
}

#[cfg(test)]
mod baseline_codec_tests {
    use super::*;
    #[test]
    fn performance_reports_require_explicit_distinct_current_envelopes() {
        let command = CommandPerformanceReport::new("command", "debug", BTreeMap::new(), 0, vec![]);
        let frame = PerformanceReport::new(
            "frame",
            "debug",
            BTreeMap::new(),
            0,
            vec![FrameSample {
                sequence: 1,
                frame_ms: 1.0,
                frame_interval_ms: None,
                stages_ms: BTreeMap::new(),
                counters: BTreeMap::new(),
            }],
        )
        .unwrap();
        let command_json = serde_json::to_value(&command).unwrap();
        let frame_json = serde_json::to_value(&frame).unwrap();
        assert_eq!(
            serde_json::from_value::<CommandPerformanceReport>(command_json.clone()).unwrap(),
            command
        );
        assert_eq!(
            serde_json::from_value::<PerformanceReport>(frame_json.clone()).unwrap(),
            frame
        );
        for field in ["format_generation", "schema_id", "schema"] {
            let mut invalid = command_json.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<CommandPerformanceReport>(invalid).is_err());
            let mut invalid = frame_json.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<PerformanceReport>(invalid).is_err());
        }
        for (field, value) in [
            ("format_generation", serde_json::json!("old")),
            ("schema", serde_json::json!(2)),
        ] {
            let mut invalid = command_json.clone();
            invalid[field] = value.clone();
            assert!(serde_json::from_value::<CommandPerformanceReport>(invalid).is_err());
            let mut invalid = frame_json.clone();
            invalid[field] = value;
            assert!(serde_json::from_value::<PerformanceReport>(invalid).is_err());
        }
        let mut invalid = frame_json.clone();
        invalid["schema_id"] = command_json["schema_id"].clone();
        assert!(serde_json::from_value::<PerformanceReport>(invalid).is_err());
        let mut invalid = command_json;
        invalid["schema_id"] = frame_json["schema_id"].clone();
        assert!(serde_json::from_value::<CommandPerformanceReport>(invalid).is_err());
    }
}
