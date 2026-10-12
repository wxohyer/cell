//! Native windowless shared-RenderJob host. No Window, Surface or Arena.
use crate::recipe_render_cli::{self as inspect, Inspection, Mode, Options, OutputFormat};
use crate::{recipe_render_exr, recipe_render_png};
#[path = "recipe_render_oidn.rs"]
mod oidn;
use cell_3d::render_recipe::RecipeDenoise;
use cell_storage::CancellationToken;
use render::{
    DeviceResources,
    core::{
        device_profile::{GpuRequirements, for_adapter},
        frame_resources::{FrameResourceBudget, FrameResourceLimits},
        resource_budget::{DeviceBudgetLimits, FramePins},
    },
    pathtrace::{
        RendererManagedPlan, StaticRecipeProfileEvidence, TraceAbi, job::RenderJob,
        tracer::TraceImage,
    },
};
use serde::Serialize;
use std::{
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
const CPU_CAP: u64 = 512 * 1024 * 1024;
const FRAME_CPU: u64 = 16 * 1024 * 1024;
const FRAME_UPLOAD: u64 = 16 * 1024 * 1024;
pub const RENDER_SCHEMA: &str = "cell.render_recipe_render_report";
pub const RENDER_SCHEMA_VERSION: u32 = 1;
#[derive(Debug)]
pub struct RenderResult {
    pub report_path: PathBuf,
    pub warnings: Vec<String>,
}
pub struct RenderFailure {
    message: String,
    retained_job: Option<RenderJob>,
    retained_denoise: Option<oidn::DenoiseWork>,
    // Covered Job/worker/source owners above drop first. Direct public failure
    // Drop still does not prove asynchronous callback retirement (Missing).
    managed_admission: Option<inspect::ManagedCliAdmission>,
}
impl std::fmt::Debug for RenderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderFailure")
            .field("message", &self.message)
            .field("gpu_unsettled", &self.retained_job.is_some())
            .field("denoise_unsettled", &self.denoise_unsettled())
            .field("managed_cpu_owner_held", &self.managed_admission.is_some())
            .finish()
    }
}
impl std::fmt::Display for RenderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RenderFailure {}
impl RenderFailure {
    pub fn gpu_unsettled(&self) -> bool {
        self.retained_job.is_some()
    }
    pub fn denoise_unsettled(&self) -> bool {
        self.retained_denoise
            .as_ref()
            .is_some_and(oidn::DenoiseWork::unfinished)
    }
    pub fn retained_denoise_known_peak_bytes(&self) -> Option<u64> {
        self.retained_denoise
            .as_ref()
            .map(oidn::DenoiseWork::admitted_peak_bytes)
    }
    /// Retires the original work only; does not replay a sample or a Project command.
    pub fn retry_drain(&mut self) -> Result<(), String> {
        let denoise = drain_denoise(&mut self.retained_denoise);
        let gpu = if let Some(job) = &mut self.retained_job {
            cancel_and_drain(job)
        } else {
            Ok(())
        };
        if gpu.is_ok() {
            self.retained_job = None;
        }
        match (denoise, gpu) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(a), Err(b)) => Err(format!("{a}; {b}")),
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }
}
fn drain_denoise(slot: &mut Option<oidn::DenoiseWork>) -> Result<(), String> {
    let Some(work) = slot.as_mut() else {
        return Ok(());
    };
    let result = work.try_drain(Duration::from_secs(5));
    let unfinished = work.unfinished();
    if !unfinished {
        *slot = None;
    }
    match result {
        Ok(true) => Ok(()),
        Ok(false) => Err("OIDN cancellation did not settle within 5 seconds; original worker/raw/charge retained".into()),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GpuErrorKind {
    Validation,
    OutOfMemory,
    Internal,
}
#[derive(Clone, Copy)]
struct ErrorRecord {
    kind: GpuErrorKind,
    bytes: [u8; 512],
    len: usize,
}
impl std::fmt::Write for ErrorRecord {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for ch in s.chars() {
            let n = ch.len_utf8();
            if n > self.bytes.len() - self.len {
                break;
            }
            ch.encode_utf8(&mut self.bytes[self.len..self.len + n]);
            self.len += n;
        }
        Ok(())
    }
}
#[derive(Default)]
struct GpuErrors {
    first: std::sync::Mutex<Option<ErrorRecord>>,
    failed: std::sync::atomic::AtomicBool,
}
impl GpuErrors {
    fn record(&self, kind: GpuErrorKind, args: std::fmt::Arguments<'_>) {
        let mut first = self
            .first
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if first.is_none() {
            let mut record = ErrorRecord {
                kind,
                bytes: [0; 512],
                len: 0,
            };
            let _ = std::fmt::write(&mut record, args);
            *first = Some(record);
        }
        self.failed
            .store(true, std::sync::atomic::Ordering::Release);
    }
    fn error(&self, error: &wgpu::Error) {
        let kind = match error {
            wgpu::Error::Validation { .. } => GpuErrorKind::Validation,
            wgpu::Error::OutOfMemory { .. } => GpuErrorKind::OutOfMemory,
            wgpu::Error::Internal { .. } => GpuErrorKind::Internal,
        };
        self.record(kind, format_args!("{error}"));
    }
    fn check(&self) -> Result<(), String> {
        if !self.failed.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        let first = self
            .first
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let record = first.as_ref().ok_or("GPU error flag has no record")?;
        let message = std::str::from_utf8(&record.bytes[..record.len])
            .map_err(|_| "GPU error UTF8 record invalid")?;
        Err(format!("GPU {:?}: {message}", record.kind))
    }
}
async fn pop_scopes(
    scopes: &mut Option<[wgpu::ErrorScopeGuard; 3]>,
    errors: &GpuErrors,
) -> Result<(), String> {
    if let Some(scopes) = scopes.take() {
        for scope in scopes.into_iter().rev() {
            if let Some(error) = scope.pop().await {
                errors.error(&error);
            }
        }
    }
    errors.check()
}
fn cli_device_limits() -> DeviceBudgetLimits {
    DeviceBudgetLimits {
        max_physical_bytes: 512 * 1024 * 1024,
        max_resources: 1024,
        max_consumers: 8,
        max_inflight_frames: 1,
        max_frame_pins: 1024,
    }
}
fn cli_frame_limits() -> FrameResourceLimits {
    FrameResourceLimits {
        cpu_prepare_bytes: FRAME_CPU,
        upload_bytes: FRAME_UPLOAD,
    }
}
fn gpu_error_handler(errors: Arc<GpuErrors>) -> impl Fn(wgpu::Error) + Send + Sync + 'static {
    move |error| errors.error(&error)
}
fn arc_owner_bytes<T>() -> Result<u64, String> {
    let (layout, _) = std::alloc::Layout::new::<[std::sync::atomic::AtomicUsize; 2]>()
        .extend(std::alloc::Layout::new::<T>())
        .map_err(|_| "Host Arc layout overflow")?;
    u64::try_from(layout.pad_to_align().size())
        .map_err(|_| "Host Arc layout conversion overflow".into())
}
fn arc_factory_bytes<A, R>(_: impl FnOnce(A) -> R) -> Result<u64, String> {
    arc_owner_bytes::<R>()
}
fn caller_known_reserve(plan: &RendererManagedPlan) -> Result<u64, String> {
    let direct = std::mem::size_of::<RenderJob>()
        .checked_add(std::mem::size_of::<FramePins>())
        .and_then(|n| n.checked_add(std::mem::size_of::<FrameResourceBudget>()))
        .and_then(|n| n.checked_add(3 * std::mem::size_of::<wgpu::ErrorScopeGuard>()))
        .ok_or("Host public header overflow")?;
    [
        plan.known_heap_reserve_bytes(),
        FRAME_CPU,
        FRAME_UPLOAD,
        direct as u64,
        arc_owner_bytes::<GpuErrors>()?,
        arc_factory_bytes(gpu_error_handler)?,
    ]
    .into_iter()
    .try_fold(0u64, |n, b| {
        n.checked_add(b).ok_or("caller reserve overflow".into())
    })
}
fn same_limits(a: DeviceBudgetLimits, b: DeviceBudgetLimits) -> bool {
    (
        a.max_physical_bytes,
        a.max_resources,
        a.max_consumers,
        a.max_inflight_frames,
        a.max_frame_pins,
    ) == (
        b.max_physical_bytes,
        b.max_resources,
        b.max_consumers,
        b.max_inflight_frames,
        b.max_frame_pins,
    )
}
fn validate_qualified_plan(
    prospective: &RendererManagedPlan,
    qualified: &RendererManagedPlan,
) -> Result<(), String> {
    if prospective.known().abi() != qualified.known().abi()
        || !same_limits(
            prospective.known().device_limits(),
            qualified.known().device_limits(),
        )
        || prospective.known_heap_reserve_bytes() != qualified.known_heap_reserve_bytes()
        || prospective.known().readback_capacity() != qualified.known().readback_capacity()
        || qualified.profile_evidence() != StaticRecipeProfileEvidence::QualifiedActiveJob
        || qualified.known().fixed_no_wake_frame_limits() != Some(cli_frame_limits())
    {
        return Err("qualified renderer plan differs from prospective reservation".into());
    }
    Ok(())
}
#[derive(Clone)]
struct CpuLedger {
    base: u64,
    peak: u64,
    managed: Option<scene_editor::resource_cache::ManagedCacheScope>,
}
impl CpuLedger {
    fn new(source: u64) -> Result<Self, String> {
        let headers = std::mem::size_of::<RenderJob>()
            + std::mem::size_of::<FramePins>()
            + std::mem::size_of::<FrameResourceBudget>()
            + std::mem::size_of::<GpuErrors>()
            + 5 * std::mem::size_of::<usize>()
            + 3 * std::mem::size_of::<wgpu::ErrorScopeGuard>();
        let base = source
            .checked_add(FRAME_CPU)
            .and_then(|n| n.checked_add(FRAME_UPLOAD))
            .and_then(|n| n.checked_add(headers as u64))
            .ok_or("render CPU base overflow")?;
        if base > CPU_CAP {
            return Err("render CPU source/frame budget exceeded".into());
        }
        Ok(Self {
            base,
            peak: base,
            managed: None,
        })
    }
    fn from_prepared_with_reserve(
        peak: u64,
        actual_reserve: u64,
        expected_reserve: u64,
    ) -> Result<Self, String> {
        if actual_reserve != expected_reserve {
            return Err("prepared renderer reserve identity mismatch".into());
        }
        if peak > CPU_CAP || expected_reserve > peak {
            return Err("prepared renderer reserve exceeds admitted peak".into());
        }
        Ok(Self {
            base: peak,
            peak,
            managed: None,
        })
    }
    fn attach_managed_scope(
        mut self,
        scope: scene_editor::resource_cache::ManagedCacheScope,
    ) -> Result<Self, String> {
        self.managed = Some(scope);
        self.cover_total(self.base)?;
        Ok(self)
    }
    fn cover_total(&mut self, total: u64) -> Result<(), String> {
        if let Some(scope) = &self.managed {
            let snapshot = scope.snapshot().map_err(|e| e.to_string())?;
            let amount = total
                .checked_sub(snapshot.control_reserve_bytes)
                .ok_or("CLI total omitted managed domain control")?;
            scope.grow_cover(amount).map_err(|e| e.to_string())?;
            self.peak = self.peak.max(
                scope
                    .snapshot()
                    .map_err(|e| e.to_string())?
                    .peak_reserved_bytes,
            );
        }
        Ok(())
    }
    /// Original numeric phase facade, now backed by the same private CLI scope.
    /// Known typed allocations only; not complete private-heap lifecycle accounting.
    fn reserve_owned_heap(&mut self, bytes: u64) -> Result<(), String> {
        let next = self
            .base
            .checked_add(bytes)
            .ok_or("owned heap reservation overflow")?;
        if next > CPU_CAP {
            return Err("owned heap reservation exceeds CPU budget".into());
        }
        self.cover_total(next)?;
        self.base = next;
        self.peak = self.peak.max(next);
        Ok(())
    }
    fn admit(&mut self, bytes: &[u64]) -> Result<(), String> {
        let total = bytes
            .iter()
            .try_fold(self.base, |n, b| n.checked_add(*b))
            .ok_or("render CPU ledger overflow")?;
        if total > CPU_CAP {
            return Err("render CPU coexistence budget exceeded".into());
        }
        self.cover_total(total)?;
        self.peak = self.peak.max(total);
        Ok(())
    }
}
fn validate_output(input: &crate::trace_recipe_input::TraceRecipeInput) -> Result<(), String> {
    validate_output_selected(input, None)
}
fn validate_output_selected(
    input: &crate::trace_recipe_input::TraceRecipeInput,
    library: Option<&std::path::Path>,
) -> Result<(), String> {
    validate_output_profile_selected(input.output(), input.settings(), library)?;
    render::pathtrace::validate_scene_settings(input.prepared().as_ref(), input.settings())
}
fn validate_output_profile(
    output: &cell_3d::render_recipe::RecipeOutput,
    settings: render::pathtrace::tracer::TraceSettings,
) -> Result<(), String> {
    validate_output_profile_selected(output, settings, None)
}
fn validate_output_profile_selected(
    output: &cell_3d::render_recipe::RecipeOutput,
    settings: render::pathtrace::tracer::TraceSettings,
    library: Option<&std::path::Path>,
) -> Result<(), String> {
    if output.denoise == RecipeDenoise::Off {
        if library.is_some() {
            return Err(
                "denoise=off rejects --oidn-library; author settings were not replaced".into(),
            );
        }
    } else {
        let path = library.ok_or(
            "saved OIDN output requires --oidn-library; author settings were not replaced",
        )?;
        if !path.is_absolute() || path.as_os_str().len() > 8192 {
            return Err("OIDN library selector must be an absolute bounded path".into());
        }
        if !cfg!(feature = "pathtrace-denoise-oidn") {
            return Err("saved OIDN output requires pathtrace-denoise-oidn feature; author settings were not replaced".into());
        }
        if settings.debug_mode != 0 {
            return Err(
                "saved OIDN output supports Beauty only; author settings were not replaced".into(),
            );
        }
    }
    TraceImage::readback_layout_bytes_with_catcher(
        output.size[0],
        output.size[1],
        settings.debug_mode,
        settings.shadow_catcher.is_some(),
    )?;
    recipe_render_png::estimate(output.size[0], output.size[1])?;
    Ok(())
}
/// Reject known minimum readback/export coexistence before creating a GPU instance.
/// This does not replace per-receipt actual capacity admission.
#[cfg(all(test))]
fn preflight_output(
    input: &crate::trace_recipe_input::TraceRecipeInput,
    ledger: &mut CpuLedger,
) -> Result<(), String> {
    preflight_output_container(input, ledger, OutputFormat::Png)
}
fn preflight_output_container(
    input: &crate::trace_recipe_input::TraceRecipeInput,
    ledger: &mut CpuLedger,
    format: OutputFormat,
) -> Result<(), String> {
    let output = input.output();
    let settings = input.settings();
    let image = TraceImage::readback_layout_bytes_with_catcher(
        output.size[0],
        output.size[1],
        settings.debug_mode,
        settings.shadow_catcher.is_some(),
    )? as u64;
    let image = image
        .checked_add(2 * std::mem::size_of::<usize>() as u64)
        .ok_or("readback Arc layout overflow")?;
    // Shared RenderJob reads back after its first sweep and at the target. For
    // more than one SPP the old image remains until final receipt replacement.
    let images = if output.samples_per_pixel > 1 {
        image.checked_mul(2).ok_or("readback overlap overflow")?
    } else {
        image
    };
    ledger
        .admit(&[images])
        .map_err(|e| format!("render preflight readback before GPU: {e}"))?;
    if format == OutputFormat::Exr {
        if settings.debug_mode != 0 || settings.shadow_catcher.is_some() {
            return Err("linear EXR currently supports Beauty without shadow catcher; author settings were not replaced".into());
        }
        let exr = recipe_render_exr::estimate(output.size[0], output.size[1])?;
        return ledger
            .admit(&[image, exr.scratch_bytes as u64])
            .map_err(|e| format!("render EXR preflight export before GPU: {e}"));
    }
    let rgba = u64::from(output.size[0])
        .checked_mul(u64::from(output.size[1]))
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| n.checked_add(std::mem::size_of::<Vec<u8>>() as u64))
        .ok_or("RGBA export forecast overflow")?;
    let png = recipe_render_png::estimate(output.size[0], output.size[1])?;
    // Report reserve is already part of factory caller/base; no free allowance
    // is inferred from sharing a source or cache Arc.
    ledger
        .admit(&[image, rgba, png.scratch_bytes as u64])
        .map_err(|e| format!("render preflight export before GPU: {e}"))
}
fn cancel_and_drain(job: &mut RenderJob) -> Result<(), String> {
    let domain = Arc::clone(job.cleanup_device_resources());
    if !domain.budget().is_valid() {
        job.submission_failed();
        return Ok(());
    }
    // Reset turns outstanding readback into retire-without-decode. Cancel keeps
    // the original submitted work alive; no new sample or snapshot is encoded.
    job.reset(job.camera, job.settings);
    job.cancel();
    let grace = Instant::now() + Duration::from_secs(5);
    while job.pending() || domain.has_pending_frames() {
        #[cfg(all(test))]
        test_hooks::observe_poll(&domain);
        domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| format!("cancel drain device poll failed: {e}"))?;
        job.retire_completed_with_image_admission(
            |_| {
                #[cfg(all(test))]
                test_hooks::record_image_admission();
                Ok(())
            },
            |_, ()| Err("cancelled readback unexpectedly decoded".into()),
        )?;
        if Instant::now() >= grace {
            return Err(
                "cancel drain did not settle within 5 seconds; GPU receipts may remain pending"
                    .into(),
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Ok(())
}
fn pump_inner(
    job: &mut RenderJob,
    ledger: &mut CpuLedger,
    inspection: &Inspection,
    cancel: &CancellationToken,
    errors: &GpuErrors,
) -> Result<(), String> {
    let domain = Arc::clone(job.cleanup_device_resources());
    loop {
        errors.check()?;
        #[cfg(all(test))]
        test_hooks::drift_profile(job);
        #[cfg(all(test))]
        test_hooks::replace_owner_before_guard(job);
        job.validate_static_recipe_for_new_work()?;
        inspect::checkpoint(cancel, inspection.deadline)?;
        #[cfg(all(test))]
        test_hooks::observe_poll(&domain);
        domain
            .device()
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        let old = job
            .image
            .as_ref()
            .map(|i| i.retained_layout_bytes())
            .transpose()?
            .unwrap_or(0) as u64;
        let updated_peak = std::cell::Cell::new(ledger.peak);
        let base = ledger.base;
        let managed_scope = ledger.managed.clone();
        job.retire_completed_with_image_admission(
            |bytes| {
                #[cfg(all(test))]
                test_hooks::record_image_admission();
                #[cfg(all(test))]
                if test_hooks::should_refuse_readback() {
                    return Err("injected CPU image admission refusal".into());
                }
                let mut next = CpuLedger {
                    base,
                    peak: updated_peak.get(),
                    managed: managed_scope.clone(),
                };
                next.admit(&[old, bytes as u64, 2 * std::mem::size_of::<usize>() as u64])?;
                updated_peak.set(next.peak);
                Ok(bytes)
            },
            |image, forecast| {
                image.validate_diagnostics()?;
                let actual = image.retained_layout_bytes()?;
                #[cfg(all(test))]
                test_hooks::record_image_decode();
                if actual > forecast {
                    return Err("CPU image actual capacity exceeds admitted forecast".into());
                }
                let mut next = CpuLedger {
                    base,
                    peak: updated_peak.get(),
                    managed: managed_scope.clone(),
                };
                next.admit(&[old, actual as u64, 2 * std::mem::size_of::<usize>() as u64])?;
                updated_peak.set(next.peak);
                Ok(Arc::new(image))
            },
        )?;
        ledger.peak = updated_peak.get();
        if job.is_complete() {
            return Ok(());
        }
        if job.needs_encode() && domain.has_submission_capacity() {
            #[cfg(all(test))]
            test_hooks::record_encode_attempt();
            let mut encoder =
                domain
                    .device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Cell Recipe CLI bounded batch"),
                    });
            let mut pins = domain.new_frame().map_err(|e| e.to_string())?;
            let mut frame = job.new_static_recipe_frame()?;
            if let Some(batch) = job.encode_next_with_image_admission(
                &mut encoder,
                &mut pins,
                &mut frame,
                |bytes| ledger.admit(&[old, bytes as u64]),
            )? {
                if let Err(error) = domain.submit_tracked(encoder.finish(), pins) {
                    drop(batch);
                    job.submission_failed();
                    return Err(error.to_string());
                }
                // This callback is registered only after successful tracked submit.
                #[cfg(all(test))]
                let sampling = batch.sampling_tile().is_some();
                let _readback_signals = frame.take_readback_signals();
                #[cfg(all(test))]
                let mapped = !_readback_signals.is_empty();
                // The test hook observes the actual submitted receipt before
                // its callback can synchronously consume an already finished batch.
                #[cfg(all(test))]
                test_hooks::after_submit(job, sampling, mapped, errors);
                domain
                    .queue()
                    .on_submitted_work_done(batch.into_completion());
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EnvironmentWitness {
    Black,
    BuiltinNeutral,
    Texture {
        asset: db::AssetId,
        revision: db::AssetRevisionId,
        content_hash: db::BlobId,
        mip_fingerprint: db::BlobId,
    },
}
fn environment_witness(input: &crate::trace_recipe_input::TraceRecipeInput) -> EnvironmentWitness {
    match input.source().environment_provenance() {
        crate::render_recipe_input::RecipeEnvironmentProvenance::Black => EnvironmentWitness::Black,
        crate::render_recipe_input::RecipeEnvironmentProvenance::BuiltinNeutral => {
            EnvironmentWitness::BuiltinNeutral
        }
        crate::render_recipe_input::RecipeEnvironmentProvenance::Texture {
            version,
            content_hash,
            mip_fingerprint,
        } => EnvironmentWitness::Texture {
            asset: version.asset,
            revision: version.revision,
            content_hash: *content_hash,
            mip_fingerprint: *mip_fingerprint,
        },
    }
}
#[derive(Serialize)]
struct RenderReport<'a> {
    format_generation: String,
    schema_id: String,
    schema_version: u32,
    mode: &'static str,
    status: &'static str,
    project: db::ProjectId,
    recipe_asset: db::AssetId,
    project_revision: cell_project::ProjectRevision,
    author_revision: u64,
    author_cursor: Option<cell_project::ProjectEditCursor>,
    saved_revision: Option<db::AssetRevisionId>,
    author_content_hash: db::BlobId,
    definition: &'a cell_3d::render_recipe::AuthorRecipeDefinition,
    model_asset: db::AssetId,
    model_revision: db::AssetRevisionId,
    environment: EnvironmentWitness,
    sources: inspect::Sources<'a>,
    requested_abi: &'static str,
    actual_abi: &'static str,
    gpu_adapter_name: &'a str,
    gpu_backend: &'a str,
    gpu_validation_verified: bool,
    gpu_error_scopes_verified: [&'static str; 3],
    gpu_physical_limit_bytes: u64,
    gpu_current_physical_bytes: u64,
    gpu_pending_frames: usize,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
    completed_spp: u32,
    min_spp: u32,
    max_spp: u32,
    mean_spp: f64,
    invalid_samples: u64,
    image_file: &'static str,
    image_bytes: u64,
    image_sha256: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    png_encoding: Option<&'static str>,
    image_encoding: &'static str,
    image_color_space: &'static str,
    image_alpha_encoding: &'static str,
    display_transform_applied: bool,
    managed_cpu_peak_bytes: u64,
    cpu_budget_contract: &'static str,
    settled_cache_upper_bytes: u64,
    permission_verified_at_unix_ms: u64,
    permission_is_future_token: bool,
    wall_seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    denoise: Option<&'a oidn::DenoiseReport>,
}
struct Bounded<W> {
    inner: W,
    count: usize,
}
impl<W: Write> Write for Bounded<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let next = self
            .count
            .checked_add(bytes.len())
            .ok_or_else(|| std::io::Error::other("render report overflow"))?;
        if next > inspect::MAX_REPORT_BYTES {
            return Err(std::io::Error::other("render report exceeds 1MiB"));
        }
        self.inner.write_all(bytes)?;
        self.count = next;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn encode_render_report(report: &RenderReport<'_>) -> Result<Vec<u8>, String> {
    let mut count = Bounded {
        inner: std::io::sink(),
        count: 0,
    };
    serde_json::to_writer(&mut count, report).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count.count)
        .map_err(|_| "render report allocation failed")?;
    serde_json::to_writer(
        Bounded {
            inner: &mut bytes,
            count: 0,
        },
        report,
    )
    .map_err(|e| e.to_string())?;
    Ok(bytes)
}
pub async fn render_recipe(
    options: Options,
    cancel: CancellationToken,
) -> Result<RenderResult, RenderFailure> {
    let failure = |message: String| RenderFailure {
        message,
        retained_job: None,
        retained_denoise: None,
        managed_admission: None,
    };
    let prospective = RendererManagedPlan::static_recipe(options.abi, cli_device_limits())
        .map_err(|e| failure(e.to_string()))?;
    let reserve = caller_known_reserve(&prospective).map_err(failure)?;
    let mut managed = inspect::ManagedCliAdmission::new(reserve).map_err(failure)?;
    let mut slot = None;
    let mut validation = None;
    let mut denoise = None;
    let errors = Arc::new(GpuErrors::default());
    match render_recipe_inner(
        options,
        cancel,
        &mut slot,
        &mut validation,
        &mut denoise,
        errors.clone(),
        &mut managed,
    )
    .await
    {
        Ok(result) => Ok(result),
        Err(mut message) => {
            if let Err(error) = drain_denoise(&mut denoise) {
                message = format!("{message}; {error}");
            }
            if let Some(job) = &mut slot {
                match cancel_and_drain(job) {
                    Ok(()) => slot = None,
                    Err(error) => message = format!("{message}; {error}"),
                }
            }
            if let Err(error) = pop_scopes(&mut validation, &errors).await {
                message = format!("{message}; {error}");
            }
            Err(RenderFailure {
                message,
                retained_job: slot,
                retained_denoise: denoise,
                managed_admission: Some(managed),
            })
        }
    }
}
async fn render_recipe_inner(
    options: Options,
    cancel: CancellationToken,
    slot: &mut Option<RenderJob>,
    validation: &mut Option<[wgpu::ErrorScopeGuard; 3]>,
    denoise: &mut Option<oidn::DenoiseWork>,
    errors: Arc<GpuErrors>,
    managed: &mut inspect::ManagedCliAdmission,
) -> Result<RenderResult, String> {
    if options.mode != Mode::Render {
        return Err("render entry requires --mode render".into());
    }
    let limits = cli_device_limits();
    let prospective =
        RendererManagedPlan::static_recipe(options.abi, limits).map_err(|e| e.to_string())?;
    let reserved = caller_known_reserve(&prospective)?;
    if reserved != managed.original_renderer_reserve {
        return Err("CLI initial renderer reserve identity mismatch".into());
    }
    let inspection =
        inspect::prepare_recipe_with_admission(options, cancel.clone(), managed).await?;
    let _deadline = inspect::DeadlineGuard::new(
        inspection
            .deadline
            .saturating_duration_since(Instant::now()),
        cancel.clone(),
    )?;
    validate_output_selected(
        inspection.input(),
        inspection.options.oidn_library.as_deref(),
    )?;
    let stats = inspection.input.statistics();
    let mut ledger = CpuLedger::from_prepared_with_reserve(
        stats.managed_peak_bytes,
        stats.reserved_managed_owner_bytes,
        reserved,
    )?
    .attach_managed_scope(
        inspection
            .managed_scope
            .clone()
            .ok_or("strict CLI inspection lost its managed scope")?,
    )?;
    let format = inspection.options.format;
    preflight_output_container(inspection.input(), &mut ledger, format)?;
    if let Some(library) = &inspection.options.oidn_library {
        // Known control and cold Worker inline are reserved before any worker/native setup.
        ledger.reserve_owned_heap(oidn::DenoiseWork::startup_known_bytes()?)?;
        *denoise = Some(oidn::DenoiseWork::start(
            library.clone(),
            inspection.input.output().denoise,
            ledger.peak,
        )?);
        let ready = denoise
            .as_mut()
            .unwrap()
            .wait_ready(&cancel, inspection.deadline)?;
        if ready != oidn::DenoiseWork::initial_worker_inline_bytes() {
            return Err("OIDN startup unexpectedly owns image buffers before admission".into());
        }
    }
    // Recheck with the retained native worker's actual known control reserve.
    preflight_output_container(inspection.input(), &mut ledger, format)?;
    #[cfg(all(test))]
    test_hooks::before_gpu();
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    let slots = match inspection.options.abi {
        TraceAbi::Compact4 => 4,
        TraceAbi::Extended8 => 8,
    };
    let profile = for_adapter(
        &adapter,
        GpuRequirements {
            required_compute_storage_buffers: slots,
            preferred_compute_storage_buffers: slots,
        },
    )?;
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("Cell Recipe CLI"),
            required_limits: profile.limits,
            ..Default::default()
        })
        .await
        .map_err(|e| e.to_string())?;
    device.on_uncaptured_error(Arc::new(gpu_error_handler(errors.clone())));
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    *validation = Some([
        device.push_error_scope(wgpu::ErrorFilter::Validation),
        device.push_error_scope(wgpu::ErrorFilter::OutOfMemory),
        device.push_error_scope(wgpu::ErrorFilter::Internal),
    ]);
    let info = adapter.get_info();
    let backend = format!("{:?}", info.backend);
    let domain = DeviceResources::new(instance, device, queue, limits);
    let input = inspection.input();
    let output = input.output();
    *slot = Some(if input.render_plan().is_controlled() {
        input
            .render_plan()
            .create_job(domain, inspection.options.abi, Some(cli_frame_limits()))?
    } else {
        let mut job = RenderJob::new_with_abi(
            domain,
            input.prepared().clone(),
            input.camera(),
            output.size[0],
            output.size[1],
            output.samples_per_pixel,
            inspection.options.abi,
        )?;
        job.settings = input.settings();
        job.tile_pixels = output.batch_pixels;
        job.presentation_enabled = false;
        job.qualify_static_recipe_profile_with_no_wake_frames(cli_frame_limits())?;
        job
    });
    let job = slot.as_mut().ok_or("render job missing")?;
    if job.actual_abi() != inspection.options.abi {
        return Err("requested GPU ABI was not selected".into());
    }
    let qualified = job.qualified_renderer_managed_plan()?;
    validate_qualified_plan(&prospective, &qualified)?;
    #[cfg(all(test))]
    test_hooks::record_qualified_plan(&qualified);
    pump_inner(job, &mut ledger, &inspection, &cancel, &errors)?;
    job.validate_static_recipe_for_export()?;
    pop_scopes(validation, &errors).await?;
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    let raw_image = job
        .image
        .as_ref()
        .ok_or("completed job missing image")?
        .clone();
    let image = raw_image.as_ref();
    image.validate_diagnostics()?;
    if image.invalid_samples != 0
        || image.samples.iter().any(|s| *s != output.samples_per_pixel)
        || image.min_spp() != output.samples_per_pixel
    {
        return Err("render image failed completed-SPP/invalid-sample checks".into());
    }
    let filtered = if let Some(work) = denoise.as_mut() {
        let forecast = work.prepare(
            raw_image.clone(),
            job.snapshot_serial,
            &cancel,
            inspection.deadline,
        )?;
        ledger.admit(&[forecast.phase_bytes(work.worker_inline_bytes())?])?;
        let output = work.run_after_admission(ledger.peak, &cancel, inspection.deadline)?;
        Some(output)
    } else {
        None
    };
    // A returned derived image only becomes export input after the worker joined.
    *denoise = None;
    let raw_overlap = if filtered.is_some() {
        oidn::image_arc_bytes(&raw_image, false)?
    } else {
        0
    };
    let image = filtered
        .as_ref()
        .map_or(raw_image.as_ref(), |output| output.image.as_ref());
    let image_bytes = if filtered.is_some() {
        oidn::image_arc_bytes(image, false)?
    } else {
        image.retained_layout_bytes()? as u64
    };
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    job.validate_static_recipe_for_export()?;
    let rgba = if format == OutputFormat::Png {
        let (rgba, ()) = image.tone_mapped_rgba8_profile_admitted(
            output.exposure_ev,
            output.display_profile,
            |n| ledger.admit(&[raw_overlap, image_bytes, n as u64]),
        )?;
        ledger.admit(&[raw_overlap, image_bytes, rgba.capacity() as u64])?;
        if rgba.capacity() > rgba.len() {
            return Err("tone-map actual RGBA capacity exceeds admitted length".into());
        }
        Some(rgba)
    } else {
        recipe_render_exr::validate_image(image)?;
        None
    };
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    let out = inspection
        .report_path
        .parent()
        .ok_or("render output parent missing")?;
    inspect::verify_current(&inspection, &cancel).await?;
    std::fs::create_dir(out).map_err(|e| format!("cannot create new render output: {e}"))?;
    let (partial_name, image_name, image_encoding, color_space, alpha_encoding) = match format {
        OutputFormat::Png => (
            "image.partial.png",
            "image.png",
            "rgba8-filter0-zlib-stored-v1",
            "srgb-encoded-rec709",
            "straight",
        ),
        OutputFormat::Exr => (
            "image.partial.exr",
            "image.exr",
            "rgba32f-scanline-uncompressed-v1",
            "scene-linear-rec709",
            "associated",
        ),
    };
    let partial = out.join(partial_name);
    let target = out.join(image_name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)
        .map_err(|e| e.to_string())?;
    let (image_bytes_written, image_sha256) = if let Some(rgba) = &rgba {
        let receipt = recipe_render_png::write_rgba8(
            &mut file,
            &rgba,
            output.size[0],
            output.size[1],
            &|| cancel.is_cancelled() || Instant::now() >= inspection.deadline,
            |n| ledger.admit(&[raw_overlap, image_bytes, rgba.capacity() as u64, n as u64]),
        )?;
        (receipt.bytes, receipt.sha256)
    } else {
        let receipt = recipe_render_exr::write_trace_image(
            &mut file,
            image,
            &|| cancel.is_cancelled() || Instant::now() >= inspection.deadline,
            |n| ledger.admit(&[raw_overlap, image_bytes, n as u64]),
        )?;
        (receipt.bytes, receipt.sha256)
    };
    file.flush()
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    let verified = inspect::verify_current(&inspection, &cancel).await?;
    inspect::publication_checkpoint(
        &inspection.options.project,
        out,
        &cancel,
        inspection.deadline,
    )?;
    let mut sha256 = String::with_capacity(64);
    for b in image_sha256 {
        use std::fmt::Write as _;
        write!(&mut sha256, "{b:02x}").map_err(|e| e.to_string())?;
    }
    let key = input.source().author_key();
    let abi = match job.actual_abi() {
        TraceAbi::Compact4 => "compact4",
        TraceAbi::Extended8 => "extended8",
    };
    let usage = job.cleanup_device_resources().budget().usage_summary();
    let (gpu_current_physical_bytes, gpu_pending_frames) =
        (usage.physical_bytes, usage.submitted_frames);
    let report = RenderReport {
        format_generation: "cell-baseline-1".into(),
        schema_id: RENDER_SCHEMA.into(),
        schema_version: RENDER_SCHEMA_VERSION,
        mode: "render",
        status: "completed",
        project: key.project,
        recipe_asset: key.asset,
        project_revision: key.project_revision,
        author_revision: key.author_revision,
        author_cursor: key.author_cursor,
        saved_revision: key.saved_revision,
        author_content_hash: key.content_hash,
        definition: input.source().definition(),
        model_asset: input.source().model().root.asset,
        model_revision: input.source().model().root.revision,
        environment: environment_witness(input),
        sources: inspect::Sources(input.source().published_sources()),
        requested_abi: abi,
        actual_abi: abi,
        gpu_adapter_name: &info.name,
        gpu_backend: &backend,
        gpu_validation_verified: true,
        gpu_error_scopes_verified: ["validation", "out_of_memory", "internal"],
        gpu_physical_limit_bytes: job
            .cleanup_device_resources()
            .budget()
            .limits()
            .max_physical_bytes,
        gpu_current_physical_bytes,
        gpu_pending_frames,
        source_origin: input.source_origin(),
        prepared_origin: input.prepared_origin(),
        completed_spp: job.completed_spp(),
        min_spp: image.min_spp(),
        max_spp: image.samples.iter().copied().max().unwrap_or(0),
        mean_spp: image.mean_spp(),
        invalid_samples: image.invalid_samples,
        image_file: image_name,
        image_bytes: image_bytes_written,
        image_sha256: &sha256,
        png_encoding: (format == OutputFormat::Png).then_some(image_encoding),
        image_encoding,
        image_color_space: color_space,
        image_alpha_encoding: alpha_encoding,
        display_transform_applied: format == OutputFormat::Png,
        managed_cpu_peak_bytes: ledger.peak,
        cpu_budget_contract: "known_renderer_subset_reserved_before_trace_prepare; incomplete_loader_and_lifetime_bounds; entire_512Mi_cpu_acceptance_open",
        settled_cache_upper_bytes: inspection.settled_cache_upper,
        permission_verified_at_unix_ms: verified.unix_ms,
        permission_is_future_token: false,
        wall_seconds: inspection.started.elapsed().as_secs_f64(),
        denoise: filtered.as_ref().map(|output| &output.report),
    };
    let bytes = encode_render_report(&report)?;
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    let report_partial = out.join("report.partial.json");
    let report_target = out.join("report.json");
    let mut report_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&report_partial)
        .map_err(|e| e.to_string())?;
    report_file
        .write_all(&bytes)
        .and_then(|_| report_file.flush())
        .and_then(|_| report_file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(report_file);
    inspect::verify_current(&inspection, &cancel).await?;
    inspect::publication_checkpoint(
        &inspection.options.project,
        out,
        &cancel,
        inspection.deadline,
    )?;
    errors.check()?;
    inspect::checkpoint(&cancel, inspection.deadline)?;
    job.validate_static_recipe_for_export()?;
    let mut warnings = vec![];
    if let Some(warning) = inspect::publish_report(&partial, &target, |p| std::fs::remove_file(p))?
    {
        warnings.push(warning);
    }
    inspect::checkpoint(&cancel, inspection.deadline)
        .map_err(|e| format!("{image_name} published but render success report absent: {e}"))?;
    errors
        .check()
        .map_err(|e| format!("{image_name} published but render success report absent: {e}"))?;
    job.validate_static_recipe_for_export()
        .map_err(|e| format!("{image_name} published but render success report absent: {e}"))?;
    match inspect::publish_report(&report_partial, &report_target, |p| std::fs::remove_file(p)) {
        Ok(Some(warning)) => warnings.push(warning),
        Ok(None) => (),
        Err(error) => {
            return Err(format!(
                "{image_name} published but render success report absent: {error}; no completed render receipt"
            ));
        }
    }
    Ok(RenderResult {
        report_path: report_target,
        warnings,
    })
}
#[cfg(test)]
mod test_hooks {
    use super::{DeviceResources, GpuErrorKind, GpuErrors, RenderJob};
    use render::pathtrace::tracer::PathTracer;
    use std::{cell::RefCell, rc::Rc, sync::Arc};
    thread_local! {
        pub(super) static QUALIFIED_PLANS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
        pub(super) static DRIFT_PROFILE:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
        pub(super) static OWNER_PROBE:RefCell<Option<Rc<RefCell<OwnerProbe>>>>=const {RefCell::new(None)};
        pub(super) static IMAGE_ADMISSIONS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
        pub(super) static IMAGE_DECODES:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
        pub(super) static GPU_STARTS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};
        pub(super) static INJECT_GPU_ERROR:std::cell::Cell<Option<GpuErrorKind>>=const {std::cell::Cell::new(None)};
        pub(super) static REFUSE_READBACK:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};
        pub(super) static AFTER_SUBMIT:std::cell::RefCell<Option<Box<dyn FnMut(&RenderJob,bool,bool)->bool>>>=std::cell::RefCell::new(None);
    }
    pub(super) enum OwnerReplacement {
        Domain(Arc<DeviceResources>),
        Tracer(PathTracer),
    }
    pub(super) struct OwnerProbe {
        pub replacement: Option<OwnerReplacement>,
        pub spare: Arc<DeviceResources>,
        pub original: Option<Arc<DeviceResources>>,
        // Keep the displaced whole tracer until real original receipts settle.
        pub old_tracer: Option<PathTracer>,
        pub armed: bool,
        pub replaced: bool,
        pub original_polls: usize,
        pub wrong_polls: usize,
        pub after_fault_submissions: usize,
        pub after_fault_encode_attempts: usize,
    }
    pub(super) struct OwnerProbeGuard;
    impl Drop for OwnerProbeGuard {
        fn drop(&mut self) {
            AFTER_SUBMIT.with(|hook| {
                hook.borrow_mut().take();
            });
            OWNER_PROBE.with(|probe| {
                probe.borrow_mut().take();
            });
        }
    }
    pub(super) fn install_owner_probe(probe: Rc<RefCell<OwnerProbe>>) -> OwnerProbeGuard {
        OWNER_PROBE.with(|slot| {
            assert!(slot.borrow_mut().replace(probe).is_none());
        });
        OwnerProbeGuard
    }
    pub(super) fn replace_owner_before_guard(job: &mut RenderJob) {
        OWNER_PROBE.with(|slot| {
            let probe = slot.borrow().clone();
            let Some(probe) = probe else {
                return;
            };
            let mut probe = probe.borrow_mut();
            if !probe.armed || probe.replaced {
                return;
            }
            assert!(job.pending());
            let original = probe
                .original
                .as_ref()
                .expect("observed submitted original domain");
            assert!(Arc::ptr_eq(job.cleanup_device_resources(), original));
            match probe
                .replacement
                .take()
                .expect("one real owner replacement")
            {
                OwnerReplacement::Domain(domain) => {
                    job.domain = domain;
                }
                OwnerReplacement::Tracer(tracer) => {
                    probe.old_tracer = Some(std::mem::replace(&mut job.tracer, tracer));
                }
            }
            assert!(Arc::ptr_eq(
                job.cleanup_device_resources(),
                probe.original.as_ref().unwrap()
            ));
            probe.replaced = true;
        });
    }
    pub(super) fn observe_poll(domain: &Arc<DeviceResources>) {
        OWNER_PROBE.with(|slot| {
            let probe = slot.borrow().clone();
            let Some(probe) = probe else {
                return;
            };
            let mut probe = probe.borrow_mut();
            if !probe.replaced {
                return;
            }
            if Arc::ptr_eq(domain, probe.original.as_ref().unwrap()) {
                probe.original_polls += 1;
            } else {
                assert!(Arc::ptr_eq(domain, &probe.spare));
                probe.wrong_polls += 1;
            }
        });
    }
    pub(super) fn record_encode_attempt() {
        OWNER_PROBE.with(|slot| {
            if let Some(probe) = slot.borrow().as_ref() {
                let mut probe = probe.borrow_mut();
                if probe.replaced {
                    probe.after_fault_encode_attempts += 1;
                }
            }
        });
    }
    pub(super) fn record_image_admission() {
        IMAGE_ADMISSIONS.with(|count| count.set(count.get() + 1));
    }
    pub(super) fn record_qualified_plan(plan: &super::RendererManagedPlan) {
        use render::pathtrace::{RendererManagedMissingBound, StaticRecipeProfileEvidence};
        assert_eq!(
            plan.profile_evidence(),
            StaticRecipeProfileEvidence::QualifiedActiveJob
        );
        assert_eq!(plan.missing().iter().count(), 11);
        assert_eq!(
            plan.known().fixed_no_wake_frame_limits(),
            Some(super::cli_frame_limits())
        );
        assert!(
            !plan
                .missing()
                .contains(RendererManagedMissingBound::FixedFrameAndSignalNoWakeNotProven)
        );
        assert!(
            plan.missing()
                .contains(RendererManagedMissingBound::SourceLoaderPhaseBeforeFactoryAdmission)
        );
        assert!(
            plan.missing()
                .contains(RendererManagedMissingBound::NativeDriverAndExternalActors)
        );
        let super::RendererManagedPlan::Incomplete(_) = plan;
        QUALIFIED_PLANS.with(|count| count.set(count.get() + 1));
    }
    pub(super) fn drift_profile(job: &mut RenderJob) {
        DRIFT_PROFILE.with(|drift| {
            if drift.replace(false) {
                job.tile_pixels = job.tile_pixels.checked_add(1).unwrap();
            }
        });
    }
    pub(super) fn record_image_decode() {
        IMAGE_DECODES.with(|count| count.set(count.get() + 1));
    }
    pub(super) fn before_gpu() {
        GPU_STARTS.with(|starts| starts.set(starts.get() + 1));
    }
    pub(super) fn should_refuse_readback() -> bool {
        REFUSE_READBACK.with(|flag| flag.replace(false))
    }
    pub(super) fn after_submit(job: &RenderJob, sampling: bool, mapped: bool, errors: &GpuErrors) {
        OWNER_PROBE.with(|slot| {
            if let Some(probe) = slot.borrow().as_ref() {
                let mut probe = probe.borrow_mut();
                if probe.replaced {
                    probe.after_fault_submissions += 1;
                }
            }
        });
        AFTER_SUBMIT.with(|hook| {
            let mut callback = hook.borrow_mut().take();
            if let Some(run) = callback.as_mut() {
                if !run(job, sampling, mapped) {
                    *hook.borrow_mut() = callback;
                }
            }
        });
        INJECT_GPU_ERROR.with(|kind| {
            if let Some(kind) = kind.take() {
                errors.record(kind, format_args!("injected pending GPU error record"));
            }
        });
    }
}
#[cfg(test)]
#[path = "recipe_render_job_cli_tests.rs"]
mod tests;
