//! Zero-overhead real-hardware performance tracing & autoplay suite for desktop EUI apps.
//!
//! Controlled strictly by environment variables read once via `OnceLock`:
//! - `EUI_PERF_TRACE=1`: enable per-frame sampling and write JSON summary on exit.
//! - `EUI_PERF_TRACE_OUT=<path>`: output JSON path (default `/tmp/eui_perf_<ts>.json`).
//! - `EUI_PERF_AUTOPLAY=1`: drive the 4 fixed scenarios automatically and exit cleanly.
//!
//! When disabled (default), hot-path checks are a single `OnceLock::get().is_none()` branch
//! with zero heap allocation and zero file I/O.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use math::Vec2;
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};

pub const WARMUP_FRAMES: usize = 30;
pub const SAMPLE_FRAMES: usize = 120;

pub const SCENARIOS: [&str; 8] = [
    "S1_SurfaceHero",
    "S2_SurfaceGallery",
    "S3_Controls",
    "S4_TextInput",
    "S5_PureScroll",
    "S6_ScrollCrossBoundary",
    "S7_IdleZeroRedraw",
    "S8_LocalDamage",
];

#[derive(Clone, Debug)]
pub struct PerfTraceConfig {
    pub trace_enabled: bool,
    pub autoplay_enabled: bool,
    pub output_path: PathBuf,
}

static CONFIG: OnceLock<Option<PerfTraceConfig>> = OnceLock::new();
static START_INSTANT: OnceLock<Instant> = OnceLock::new();
static RECORDER: OnceLock<Mutex<PerfRecorder>> = OnceLock::new();

fn parse_truthy(var: &str) -> bool {
    std::env::var(var)
        .ok()
        .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes" | "YES"))
}

pub fn config() -> Option<&'static PerfTraceConfig> {
    CONFIG
        .get_or_init(|| {
            let trace_enabled = parse_truthy("EUI_PERF_TRACE");
            let autoplay_enabled = parse_truthy("EUI_PERF_AUTOPLAY");
            if !trace_enabled && !autoplay_enabled {
                return None;
            }
            START_INSTANT.get_or_init(Instant::now);
            let output_path = std::env::var("EUI_PERF_TRACE_OUT")
                .ok()
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    let ts = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    PathBuf::from(format!("/tmp/eui_perf_{ts}.json"))
                });
            Some(PerfTraceConfig {
                trace_enabled,
                autoplay_enabled,
                output_path,
            })
        })
        .as_ref()
}

#[inline]
pub fn enabled() -> bool {
    config().is_some_and(|c| c.trace_enabled)
}

#[inline]
pub fn autoplay_enabled() -> bool {
    config().is_some_and(|c| c.autoplay_enabled)
}

#[inline]
pub fn mark_process_start() {
    if config().is_some() {
        START_INSTANT.get_or_init(Instant::now);
    }
}

#[derive(Clone, Debug)]
pub enum PerfAutoplayEvent {
    CursorMove { logical: Vec2 },
    MouseDown { logical: Vec2, button: MouseButton },
    MouseUp { logical: Vec2, button: MouseButton },
    Scroll { delta_y: f32 },
}

impl PerfAutoplayEvent {
    pub fn cursor_move(logical: Vec2) -> Self {
        Self::CursorMove { logical }
    }

    pub fn left_down(logical: Vec2) -> Self {
        Self::MouseDown {
            logical,
            button: MouseButton::Left,
        }
    }

    pub fn left_up(logical: Vec2) -> Self {
        Self::MouseUp {
            logical,
            button: MouseButton::Left,
        }
    }

    pub fn scroll(delta_y: f32) -> Self {
        Self::Scroll { delta_y }
    }

    pub fn into_window_event(self, scale_factor: f64) -> WindowEvent {
        match self {
            Self::CursorMove { logical } => WindowEvent::CursorMoved {
                device_id: winit::event::DeviceId::dummy(),
                position: PhysicalPosition::new(
                    f64::from(logical.x) * scale_factor,
                    f64::from(logical.y) * scale_factor,
                ),
            },
            Self::MouseDown { button, .. } => WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Pressed,
                button,
            },
            Self::MouseUp { button, .. } => WindowEvent::MouseInput {
                device_id: winit::event::DeviceId::dummy(),
                state: ElementState::Released,
                button,
            },
            Self::Scroll { delta_y } => WindowEvent::MouseWheel {
                device_id: winit::event::DeviceId::dummy(),
                delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                    0.0,
                    f64::from(delta_y) * scale_factor,
                )),
                phase: winit::event::TouchPhase::Moved,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerfPhase {
    Warmup,
    Sample,
}

impl PerfPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Warmup => "warmup",
            Self::Sample => "sample",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PerfEnvInfo {
    pub adapter_name: String,
    pub backend: String,
    pub driver: String,
    pub driver_info: String,
    pub logical_size: [f32; 2],
    pub physical_size: [u32; 2],
    pub scale_factor: f32,
    pub refresh_rate_hz: Option<f64>,
    pub cold_start_ms: f64,
    pub pso_init_ms: f64,
    pub pipeline_cache_status: String,
    pub pipeline_cache_hit: bool,
    pub gpu_timestamps_feature_supported: bool,
    pub gpu_timestamps: bool,
}

pub const MAX_CONSECUTIVE_SKIPS: u64 = 1800;

#[derive(Clone, Debug, Default)]
pub struct FrameSample {
    pub frame_interval_ms: f64,
    pub cpu_frame_ms: f64,
    pub input_ms: f64,
    pub layout_ms: f64,
    pub interaction_ms: f64,
    pub mesh_build_ms: f64,
    pub process_frame_ms: f64,
    pub pack_upload_ms: f64,
    pub acquire_ms: f64,
    pub render_encode_submit_ms: f64,
    pub rebuilt: bool,
    pub early_z_active: bool,
    pub early_z_bypass_reason: &'static str,
    pub opaque_quad_count: u32,
    pub surface_count: u32,
    pub border_beam_count: u32,
    pub upload_bytes_total: u64,
    pub mesh_upload_bytes: u64,
    pub atlas_upload_bytes: u64,
    pub draw_calls: u64,
    pub vertices: u64,
    pub indices: u64,
    pub transform_only: bool,
    pub damage_partial: bool,
    pub damage_coverage_pct: f64,
    pub bundle_hits_total: u64,
    pub bundle_misses_total: u64,
}

struct ScenarioBucket {
    name: &'static str,
    samples: Vec<FrameSample>,
}

struct PerfRecorder {
    env: PerfEnvInfo,
    cold_start_recorded: bool,
    scenario_index: usize,
    phase: PerfPhase,
    phase_frame: usize,
    finished: bool,
    written: bool,
    skipped_frames: u64,
    consecutive_skips: u64,
    last_skip_reason: String,
    pending_frame: FrameSample,
    buckets: Vec<ScenarioBucket>,
}

impl Default for PerfRecorder {
    fn default() -> Self {
        Self {
            env: PerfEnvInfo::default(),
            cold_start_recorded: false,
            scenario_index: 0,
            phase: PerfPhase::Warmup,
            phase_frame: 0,
            finished: false,
            written: false,
            skipped_frames: 0,
            consecutive_skips: 0,
            last_skip_reason: String::new(),
            pending_frame: FrameSample::default(),
            buckets: SCENARIOS
                .iter()
                .map(|&name| ScenarioBucket {
                    name,
                    samples: Vec::with_capacity(SAMPLE_FRAMES),
                })
                .collect(),
        }
    }
}

fn with_recorder<R>(f: impl FnOnce(&mut PerfRecorder) -> R) -> Option<R> {
    if config().is_none() {
        return None;
    }
    let mutex = RECORDER.get_or_init(|| Mutex::new(PerfRecorder::default()));
    mutex.lock().ok().map(|mut guard| f(&mut guard))
}

pub fn record_env(env: PerfEnvInfo) {
    with_recorder(|rec| {
        rec.env = env;
    });
}

pub fn record_first_frame_presented() {
    with_recorder(|rec| {
        if !rec.cold_start_recorded {
            rec.cold_start_recorded = true;
            if let Some(start) = START_INSTANT.get() {
                rec.env.cold_start_ms = start.elapsed().as_secs_f64() * 1000.0;
            }
        }
    });
}

pub fn record_ui_stage(
    input_ms: f64,
    layout_ms: f64,
    interaction_ms: f64,
    mesh_build_ms: f64,
    process_frame_ms: f64,
    pack_upload_ms: f64,
    rebuilt: bool,
) {
    with_recorder(|rec| {
        rec.pending_frame.input_ms = input_ms;
        rec.pending_frame.layout_ms = layout_ms;
        rec.pending_frame.interaction_ms = interaction_ms;
        rec.pending_frame.mesh_build_ms = mesh_build_ms;
        rec.pending_frame.process_frame_ms = process_frame_ms;
        rec.pending_frame.pack_upload_ms = pack_upload_ms;
        rec.pending_frame.rebuilt = rebuilt;
    });
}

pub fn record_optimization_telemetry(
    transform_only: bool,
    damage_partial: bool,
    damage_coverage_pct: f64,
    bundle_hits_total: u64,
    bundle_misses_total: u64,
) {
    with_recorder(|rec| {
        rec.pending_frame.transform_only = transform_only;
        rec.pending_frame.damage_partial = damage_partial;
        rec.pending_frame.damage_coverage_pct = damage_coverage_pct;
        rec.pending_frame.bundle_hits_total = bundle_hits_total;
        rec.pending_frame.bundle_misses_total = bundle_misses_total;
    });
}

pub fn record_skipped_frame(reason: impl Into<String>) {
    let reason = reason.into();
    with_recorder(|rec| {
        rec.skipped_frames += 1;
        rec.consecutive_skips += 1;
        rec.last_skip_reason = reason;
        if autoplay_enabled() && !rec.finished && rec.consecutive_skips >= MAX_CONSECUTIVE_SKIPS {
            eprintln!(
                "[EUI_PERF_TRACE] aborting autoplay after {} consecutive skipped frames (last reason: {})",
                rec.consecutive_skips, rec.last_skip_reason
            );
            rec.finished = true;
        }
    });
}

pub fn record_presented_frame(
    frame_interval_ms: f64,
    cpu_frame_ms: f64,
    acquire_ms: f64,
    render_encode_submit_ms: f64,
    early_z_bypass_reason: &'static str,
    stats: &crate::app::HostFrameStats,
) {
    with_recorder(|rec| {
        rec.consecutive_skips = 0;
        if !rec.cold_start_recorded {
            rec.cold_start_recorded = true;
            if let Some(start) = START_INSTANT.get() {
                rec.env.cold_start_ms = start.elapsed().as_secs_f64() * 1000.0;
            }
        }
        let mut s = std::mem::take(&mut rec.pending_frame);
        s.frame_interval_ms = frame_interval_ms;
        s.cpu_frame_ms = cpu_frame_ms;
        s.acquire_ms = acquire_ms;
        s.render_encode_submit_ms = render_encode_submit_ms;
        s.early_z_active = stats.ui.early_z.gpu_early_z_active;
        s.early_z_bypass_reason = early_z_bypass_reason;
        s.opaque_quad_count = stats.ui.early_z.opaque_quad_count;
        s.surface_count = stats.ui.early_z.surface_count;
        s.border_beam_count = stats.ui.early_z.border_beam_count;
        s.mesh_upload_bytes = stats.ui.mesh_upload_bytes;
        s.atlas_upload_bytes = stats.ui.atlas_upload_bytes;
        s.upload_bytes_total = stats.ui.mesh_upload_bytes + stats.ui.atlas_upload_bytes;
        s.draw_calls = stats.ui.draw_calls;
        s.vertices = stats.ui.vertices;
        s.indices = stats.ui.indices;

        if !rec.finished && rec.phase == PerfPhase::Sample {
            if let Some(bucket) = rec.buckets.get_mut(rec.scenario_index) {
                bucket.samples.push(s);
            }
        }

        // Advance autoplay phase/scenario ONLY after a frame is genuinely presented.
        if autoplay_enabled() && !rec.finished {
            rec.phase_frame += 1;
            let limit = match rec.phase {
                PerfPhase::Warmup => WARMUP_FRAMES,
                PerfPhase::Sample => SAMPLE_FRAMES,
            };
            if rec.phase_frame >= limit {
                rec.phase_frame = 0;
                match rec.phase {
                    PerfPhase::Warmup => rec.phase = PerfPhase::Sample,
                    PerfPhase::Sample => {
                        rec.phase = PerfPhase::Warmup;
                        rec.scenario_index += 1;
                        if rec.scenario_index >= SCENARIOS.len() {
                            rec.finished = true;
                        }
                    }
                }
            }
        } else if !autoplay_enabled() && rec.phase == PerfPhase::Warmup {
            rec.phase_frame += 1;
            if rec.phase_frame >= WARMUP_FRAMES {
                rec.phase_frame = 0;
                rec.phase = PerfPhase::Sample;
            }
        }
    });
}

/// Peeks `(scenario_name, phase, phase_frame)` for the current autoplay step without advancing.
/// Progress only advances in `record_presented_frame` once a frame is actually presented.
pub fn current_autoplay_step() -> Option<(&'static str, PerfPhase, usize)> {
    if !autoplay_enabled() {
        return None;
    }
    with_recorder(|rec| {
        if rec.finished {
            return None;
        }
        Some((SCENARIOS[rec.scenario_index], rec.phase, rec.phase_frame))
    })
    .flatten()
}

pub fn autoplay_finished() -> bool {
    if !autoplay_enabled() {
        return false;
    }
    with_recorder(|rec| rec.finished).unwrap_or(false)
}

#[cfg(unix)]
fn peak_rss_mb() -> f64 {
    #[repr(C)]
    struct Rusage {
        ru_utime: [i64; 2],
        ru_stime: [i64; 2],
        ru_maxrss: i64,
        _rest: [i64; 13],
    }
    unsafe extern "C" {
        fn getrusage(who: i32, usage: *mut Rusage) -> i32;
    }
    const RUSAGE_SELF: i32 = 0;
    let mut usage = std::mem::MaybeUninit::<Rusage>::zeroed();
    let rc = unsafe { getrusage(RUSAGE_SELF, usage.as_mut_ptr()) };
    if rc != 0 {
        return 0.0;
    }
    let ru = unsafe { usage.assume_init() };
    #[cfg(target_os = "macos")]
    {
        ru.ru_maxrss as f64 / (1024.0 * 1024.0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        ru.ru_maxrss as f64 / 1024.0
    }
}

#[cfg(not(unix))]
fn peak_rss_mb() -> f64 {
    0.0
}

fn current_binary_bytes() -> u64 {
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .unwrap_or(0)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn stats_json(mut values: Vec<f64>) -> String {
    if values.is_empty() {
        return "{\"p50\":0,\"p95\":0,\"max\":0}".to_owned();
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = percentile(&values, 0.50);
    let p95 = percentile(&values, 0.95);
    let max = *values.last().unwrap_or(&0.0);
    format!("{{\"p50\":{p50:.3},\"p95\":{p95:.3},\"max\":{max:.3}}}")
}

fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

pub fn finish_and_write() {
    let Some(cfg) = config() else {
        return;
    };
    if !cfg.trace_enabled {
        return;
    }
    let json = with_recorder(|rec| {
        if rec.written {
            return None;
        }
        rec.written = true;
        let rss = peak_rss_mb();
        let bin_bytes = current_binary_bytes();
        let refresh = rec
            .env
            .refresh_rate_hz
            .map(|r| format!("{r:.2}"))
            .unwrap_or_else(|| "null".to_owned());

        let mut scenarios_json = Vec::new();
        for bucket in &rec.buckets {
            let n = bucket.samples.len();
            let dropped_16 = bucket
                .samples
                .iter()
                .filter(|s| s.frame_interval_ms > 16.67)
                .count();
            let dropped_8 = bucket
                .samples
                .iter()
                .filter(|s| s.frame_interval_ms > 8.33)
                .count();
            let zero_redraw = bucket.samples.iter().filter(|s| !s.rebuilt).count();
            let idle_zero_ratio = if n > 0 {
                zero_redraw as f64 / n as f64
            } else {
                0.0
            };
            let early_z_ratio = if n > 0 {
                bucket.samples.iter().filter(|s| s.early_z_active).count() as f64 / n as f64
            } else {
                0.0
            };
            let transform_only_ratio = if n > 0 {
                bucket.samples.iter().filter(|s| s.transform_only).count() as f64 / n as f64
            } else {
                0.0
            };
            let damage_partial_ratio = if n > 0 {
                bucket.samples.iter().filter(|s| s.damage_partial).count() as f64 / n as f64
            } else {
                0.0
            };
            let damage_cov_vals: Vec<f64> = bucket
                .samples
                .iter()
                .filter(|s| s.damage_partial)
                .map(|s| s.damage_coverage_pct)
                .collect();
            let dmg_cov = stats_json(damage_cov_vals);
            let (bundle_hits, bundle_misses) = match (bucket.samples.first(), bucket.samples.last())
            {
                (Some(first), Some(last)) => (
                    last.bundle_hits_total.saturating_sub(first.bundle_hits_total),
                    last.bundle_misses_total
                        .saturating_sub(first.bundle_misses_total),
                ),
                _ => (0, 0),
            };
            let bundle_hit_ratio = if bundle_hits + bundle_misses > 0 {
                bundle_hits as f64 / (bundle_hits + bundle_misses) as f64
            } else {
                0.0
            };

            let fi = stats_json(bucket.samples.iter().map(|s| s.frame_interval_ms).collect());
            let cpu = stats_json(bucket.samples.iter().map(|s| s.cpu_frame_ms).collect());
            let inp = stats_json(bucket.samples.iter().map(|s| s.input_ms).collect());
            let lay = stats_json(bucket.samples.iter().map(|s| s.layout_ms).collect());
            let inter = stats_json(bucket.samples.iter().map(|s| s.interaction_ms).collect());
            let mesh = stats_json(bucket.samples.iter().map(|s| s.mesh_build_ms).collect());
            let pf = stats_json(bucket.samples.iter().map(|s| s.process_frame_ms).collect());
            let pack = stats_json(bucket.samples.iter().map(|s| s.pack_upload_ms).collect());
            let acq = stats_json(bucket.samples.iter().map(|s| s.acquire_ms).collect());
            let enc = stats_json(bucket.samples.iter().map(|s| s.render_encode_submit_ms).collect());
            let bypass_reason = bucket
                .samples
                .iter()
                .find(|s| !s.early_z_active && !s.early_z_bypass_reason.is_empty())
                .map(|s| s.early_z_bypass_reason)
                .unwrap_or("none");
            let up = stats_json(bucket.samples.iter().map(|s| s.upload_bytes_total as f64).collect());
            let dc = stats_json(bucket.samples.iter().map(|s| s.draw_calls as f64).collect());
            let oq = stats_json(bucket.samples.iter().map(|s| s.opaque_quad_count as f64).collect());

            scenarios_json.push(format!(
                concat!(
                    "    \"{}\": {{\n",
                    "      \"sample_count\": {},\n",
                    "      \"dropped_over_16_67ms\": {},\n",
                    "      \"dropped_over_8_33ms\": {},\n",
                    "      \"idle_zero_redraw_ratio\": {:.4},\n",
                    "      \"early_z_active_ratio\": {:.4},\n",
                    "      \"early_z_bypass_reason\": \"{}\",\n",
                    "      \"transform_only_ratio\": {:.4},\n",
                    "      \"damage_partial_ratio\": {:.4},\n",
                    "      \"damage_coverage_pct\": {},\n",
                    "      \"render_bundle_hits\": {},\n",
                    "      \"render_bundle_misses\": {},\n",
                    "      \"render_bundle_hit_ratio\": {:.4},\n",
                    "      \"frame_interval_ms\": {},\n",
                    "      \"cpu_frame_ms\": {},\n",
                    "      \"input_ms\": {},\n",
                    "      \"layout_ms\": {},\n",
                    "      \"interaction_ms\": {},\n",
                    "      \"mesh_build_ms\": {},\n",
                    "      \"process_frame_ms\": {},\n",
                    "      \"pack_upload_ms\": {},\n",
                    "      \"acquire_ms\": {},\n",
                    "      \"render_encode_submit_ms\": {},\n",
                    "      \"upload_bytes_total\": {},\n",
                    "      \"draw_calls\": {},\n",
                    "      \"opaque_quad_count\": {}\n",
                    "    }}"
                ),
                bucket.name,
                n,
                dropped_16,
                dropped_8,
                idle_zero_ratio,
                early_z_ratio,
                escape_json(bypass_reason),
                transform_only_ratio,
                damage_partial_ratio,
                dmg_cov,
                bundle_hits,
                bundle_misses,
                bundle_hit_ratio,
                fi,
                cpu,
                inp,
                lay,
                inter,
                mesh,
                pf,
                pack,
                acq,
                enc,
                up,
                dc,
                oq
            ));
        }

        Some(format!(
            concat!(
                "{{\n",
                "  \"env\": {{\n",
                "    \"adapter_name\": \"{}\",\n",
                "    \"backend\": \"{}\",\n",
                "    \"driver\": \"{}\",\n",
                "    \"driver_info\": \"{}\",\n",
                "    \"logical_size\": [{:.1}, {:.1}],\n",
                "    \"physical_size\": [{}, {}],\n",
                "    \"scale_factor\": {:.2},\n",
                "    \"refresh_rate_hz\": {},\n",
                "    \"cold_start_ms\": {:.3},\n",
                "    \"pso_init_ms\": {:.3},\n",
                "    \"pipeline_cache_status\": \"{}\",\n",
                "    \"pipeline_cache_hit\": {},\n",
                "    \"gpu_timestamps_feature_supported\": {},\n",
                "    \"gpu_timestamps\": {},\n",
                "    \"peak_rss_mb\": {:.2},\n",
                "    \"binary_bytes\": {},\n",
                "    \"skipped_frames\": {},\n",
                "    \"last_skip_reason\": \"{}\"\n",
                "  }},\n",
                "  \"scenarios\": {{\n{}\n  }}\n",
                "}}\n"
            ),
            escape_json(&rec.env.adapter_name),
            escape_json(&rec.env.backend),
            escape_json(&rec.env.driver),
            escape_json(&rec.env.driver_info),
            rec.env.logical_size[0],
            rec.env.logical_size[1],
            rec.env.physical_size[0],
            rec.env.physical_size[1],
            rec.env.scale_factor,
            refresh,
            rec.env.cold_start_ms,
            rec.env.pso_init_ms,
            escape_json(&rec.env.pipeline_cache_status),
            rec.env.pipeline_cache_hit,
            rec.env.gpu_timestamps_feature_supported,
            rec.env.gpu_timestamps,
            rss,
            bin_bytes,
            rec.skipped_frames,
            escape_json(&rec.last_skip_reason),
            scenarios_json.join(",\n")
        ))
    })
    .flatten();

    if let Some(body) = json {
        if let Some(parent) = cfg.output_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::write(&cfg.output_path, body) {
            Ok(()) => eprintln!("[EUI_PERF_TRACE] wrote {}", cfg.output_path.display()),
            Err(err) => eprintln!(
                "[EUI_PERF_TRACE] failed to write {}: {err}",
                cfg.output_path.display()
            ),
        }
    }
}
