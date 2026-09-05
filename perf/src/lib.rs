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
}
