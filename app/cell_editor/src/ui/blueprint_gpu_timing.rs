//! Opt-in diagnostics only. Valid timestamp queries measure GPU execution;
//! submission completion also includes queueing and callback scheduling.
//! Keep disabled for the normal before/after benchmark protocol.
use render::RenderContext;
use serde::Serialize;
use std::time::{Duration, Instant};

fn timestamp_features() -> wgpu::Features {
    wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
}

pub(super) fn required_features(adapter: &wgpu::Adapter) -> wgpu::Features {
    // The current wgpu Metal backend produced zero encoder-timestamp samples
    // on the measured host. Do not treat its advertised support as valid timing.
    let required = timestamp_features();
    if adapter.get_info().backend != wgpu::Backend::Metal && adapter.features().contains(required) {
        required
    } else {
        wgpu::Features::empty()
    }
}

fn timestamp_interval_ms(begin: u64, end: u64, period_ns: f64) -> Result<f64, String> {
    if !period_ns.is_finite() || period_ns <= 0. {
        return Err("GPU reported an invalid timestamp period".into());
    }
    if begin == 0 || end <= begin {
        return Err(
            "GPU timestamp markers are zero, equal or reversed; this is not a valid measurement"
                .into(),
        );
    }
    let duration = (end - begin) as f64 * period_ns / 1_000_000.;
    if !duration.is_finite() || duration <= 0. {
        return Err("GPU timestamp interval is not a finite positive duration".into());
    }
    Ok(duration)
}

pub(super) struct GpuProbe {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    readback: wgpu::Buffer,
    period_ns: f64,
}

impl GpuProbe {
    pub(super) fn new(ctx: &RenderContext<'_>) -> Option<Self> {
        if ctx.device().adapter_info().backend == wgpu::Backend::Metal
            || !ctx.device().features().contains(timestamp_features())
        {
            return None;
        }
        Some(Self {
            queries: ctx.device().create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("Blueprint diagnostic GPU timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolved: ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("Blueprint diagnostic query resolve"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            readback: ctx.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("Blueprint diagnostic timestamp readback"),
                size: 16,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            period_ns: f64::from(ctx.queue().get_timestamp_period()),
        })
    }

    pub(super) fn begin(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.queries, 0);
    }

    pub(super) fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.write_timestamp(&self.queries, 1);
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.readback, 0, 16);
    }

    /// Call after the submission-completion observer. Mapping is read-only and
    /// happens outside the measured completion interval. All calls are serial:
    /// consume this result before beginning another use of these two queries.
    pub(super) fn read(&self, ctx: &RenderContext<'_>) -> Result<f64, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        let started = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(result) => {
                    result.map_err(|error| format!("timestamp readback map failed: {error}"))?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.readback.unmap();
                    return Err("timestamp readback callback disconnected".into());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if started.elapsed() > Duration::from_secs(20) {
                self.readback.unmap();
                return Err("timestamp readback map timed out after 20 seconds".into());
            }
            if let Err(error) = ctx.device().poll(wgpu::PollType::Poll) {
                self.readback.unmap();
                return Err(format!("timestamp readback poll failed: {error}"));
            }
            std::thread::yield_now();
        }
        let mapped = match self.readback.slice(..).get_mapped_range() {
            Ok(mapped) => mapped,
            Err(error) => {
                self.readback.unmap();
                return Err(format!("timestamp readback range failed: {error}"));
            }
        };
        let begin = u64::from_le_bytes(mapped[0..8].try_into().unwrap());
        let end = u64::from_le_bytes(mapped[8..16].try_into().unwrap());
        drop(mapped);
        self.readback.unmap();
        timestamp_interval_ms(begin, end, self.period_ns)
    }
}

#[derive(Debug, Serialize)]
pub(super) struct Distribution {
    pub samples: usize,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

impl Distribution {
    fn from_samples(mut values: Vec<f64>) -> Self {
        assert!(!values.is_empty());
        values.sort_by(f64::total_cmp);
        let percentile = |fraction: f64| {
            values[((values.len() as f64 * fraction).ceil() as usize).saturating_sub(1)]
        };
        Self {
            samples: values.len(),
            median_ms: percentile(0.5),
            p95_ms: percentile(0.95),
            p99_ms: percentile(0.99),
            max_ms: *values.last().unwrap(),
        }
    }
}

#[derive(Debug, Serialize)]
pub(super) struct ClearOnlyReport {
    pub diagnostic: &'static str,
    pub warmup_frames: usize,
    pub timestamp_probe_enabled: bool,
    pub completion: Distribution,
    pub completion_method: &'static str,
    pub gpu_execution: Option<Distribution>,
    pub gpu_execution_method: Option<&'static str>,
    pub gpu_execution_unavailable_reason: Option<&'static str>,
}

/// Uses the same context, target and completion observer as the application
/// benchmark, but submits only one attachment clear. This separates the observed
/// scheduling floor from Blueprint/grid/composition GPU work. The observer must
/// return its elapsed wall time using the normal benchmark's nonblocking protocol.
pub(super) fn clear_only(
    ctx: &RenderContext<'_>,
    target: &wgpu::TextureView,
    probe: Option<&GpuProbe>,
    warmup: usize,
    samples: usize,
    mut observe: impl FnMut(&RenderContext<'_>, wgpu::SubmissionIndex) -> Result<Duration, String>,
) -> Result<ClearOnlyReport, String> {
    if samples == 0 || warmup.checked_add(samples).is_none() {
        return Err("clear-only probe requires a nonzero bounded sample count".into());
    }
    let mut completion = Vec::with_capacity(samples);
    let mut gpu = Vec::with_capacity(samples);
    for index in 0..warmup + samples {
        let mut encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Blueprint diagnostic clear-only submission"),
            });
        if let Some(probe) = probe {
            probe.begin(&mut encoder);
        }
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Blueprint diagnostic attachment clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        if let Some(probe) = probe {
            probe.end(&mut encoder);
        }
        let submission = ctx.queue().submit(Some(encoder.finish()));
        let elapsed = observe(ctx, submission)?;
        let gpu_ms = probe.map(|probe| probe.read(ctx)).transpose()?;
        if index >= warmup {
            completion.push(elapsed.as_secs_f64() * 1000.);
            if let Some(ms) = gpu_ms {
                gpu.push(ms);
            }
        }
    }
    Ok(ClearOnlyReport {
        diagnostic: "clear_only_completion_floor",
        warmup_frames: warmup,
        timestamp_probe_enabled: probe.is_some(),
        completion: Distribution::from_samples(completion),
        completion_method: "submission_callback_nonblocking_poll_wall_time",
        gpu_execution: (!gpu.is_empty()).then(|| Distribution::from_samples(gpu)),
        gpu_execution_method: probe.map(|_| "wgpu_encoder_timestamp_queries"),
        gpu_execution_unavailable_reason: if probe.is_some() {
            None
        } else if ctx.device().adapter_info().backend == wgpu::Backend::Metal {
            Some("current_wgpu_metal_backend_reported_zero_encoder_timestamps")
        } else {
            Some("optional_timestamp_features_not_enabled_or_supported")
        },
    })
}

#[test]
fn diagnostic_percentiles_use_nearest_rank_without_discarding_outliers() {
    let report = Distribution::from_samples((1..=100).rev().map(f64::from).collect());
    assert_eq!(report.samples, 100);
    assert_eq!(report.median_ms, 50.);
    assert_eq!(report.p95_ms, 95.);
    assert_eq!(report.p99_ms, 99.);
    assert_eq!(report.max_ms, 100.);
}

#[test]
fn timestamp_execution_duration_rejects_invalid_samples() {
    assert_eq!(timestamp_interval_ms(100, 250_100, 1.).unwrap(), 0.25);
    for (begin, end, period) in [
        (0, 0, 1.),
        (0, 1, 1.),
        (1, 1, 1.),
        (2, 1, 1.),
        (1, 2, 0.),
        (1, 2, -1.),
        (1, 2, f64::NAN),
        (1, 2, f64::INFINITY),
        (1, u64::MAX, f64::MAX),
    ] {
        assert!(timestamp_interval_ms(begin, end, period).is_err());
    }
}
