//! 可选光追生产者；授权、设备、帧提交和轮询由 Host 负责。
use crate::{render_recipe_data::RecipePreviewKey, trace_recipe_data::TraceRecipePreviewData};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use render::pathtrace::{
    TraceCapabilities,
    job::{RenderJob, Wake},
    tracer::{
        PresentedView, TraceDisplayProfile, TraceImage, TraceResolveBackground,
        TraceResolveFilters, TraceResolveTarget,
    },
};
use render::pathtrace::{TracePipelinePreparation, tracer::PathTracer};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
#[path = "model_oidn.rs"]
mod model_oidn;
#[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
pub use model_oidn::{configure_model_oidn, model_oidn_available, retired_model_oidn_bytes};
#[cfg(not(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32"))))]
pub fn retired_model_oidn_bytes() -> u64 {
    0
}
#[cfg(not(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32"))))]
pub fn model_oidn_available() -> bool {
    false
}

#[derive(Clone, Copy, Debug, Default)]
/// Host 对新光追任务及单批编码授予的准入额度，不代表剩余全局预算。
pub struct TraceRecipeAllowance {
    /// Host 仅在输入与旧/新任务 CPU 共存通过准入后授予。
    pub start_job: bool,
    /// Host 授予的公平计算轮次，最多编码一个有限 Core 批次。
    pub encode_batch: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceRecipeState {
    Empty,
    WaitingAdmission,
    Preparing,
    Running,
    Partial,
    Paused,
    Complete,
    Cancelled,
    Failed,
}
#[derive(Clone, Debug)]
/// 光追期望来源、工作 epoch/SPP 与已显示 front 来源的独立状态投影。
pub struct TraceRecipeStatus {
    pub state: TraceRecipeState,
    pub desired: Option<RecipePreviewKey>,
    /// 当前工作 epoch 实际完成的完整采样轮数，不是已显示图的 SPP。
    pub completed_spp: u32,
    pub target_spp: u32,
    pub working_epoch: Option<u32>,
    pub presented: Option<PresentedView>,
    /// 提供原始 front 图的配方；曝光/profile 使用当前 desired 输入。
    pub presented_source: Option<RecipePreviewKey>,
    pub error: Option<String>,
    pub retiring: bool,
}
#[derive(Clone, Copy, Debug, Default)]
/// 本次共享帧的批次、resolve、等待准入及实际采样像素反馈。
pub struct TraceRecipeFrameWork {
    pub encoded_batch: bool,
    pub resolved: bool,
    pub waiting_admission: bool,
    pub sampling_pixels: Option<u32>,
}
/// The host qualifies a scene before a GPU frame (and its scale factor) is
/// available. Only Model overrides sampling in that frame, never an authored recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ModelViewport {
    pub sample: [u32; 2],
    pub display: (u32, u32),
}

impl ModelViewport {
    // Fade in only on completed sweeps. Sharpening early noise or a
    // reduced interaction frame makes fine lines shimmer while orbiting.
    fn detail_strength(self, spp: u32) -> f32 {
        if self.sample != [self.display.0, self.display.1] {
            return 0.0;
        }
        0.40 * (spp.saturating_sub(4).min(12) as f32 / 12.0)
    }

    pub(crate) fn new(
        bounds: math::Vec2,
        dpr: f32,
        limit: u32,
        scale: f32,
        motion_batch: Option<u32>,
    ) -> Option<Self> {
        let (w, h) = (
            f64::from(bounds.x) * f64::from(dpr),
            f64::from(bounds.y) * f64::from(dpr),
        );
        if !w.is_finite()
            || !h.is_finite()
            || w <= 0.
            || h <= 0.
            || limit == 0
            || !(0. < scale && scale <= 1.)
        {
            return None;
        }
        // Accumulation and denoising use at least 60 bytes per pixel. Leave
        // headroom for the previous view, the scene and the displayed texture.
        const MAX_PIXELS: f64 = 3840. * 2160.;
        let fit = (f64::from(limit.min(8192)) / w.max(h))
            .min((MAX_PIXELS / (w * h)).sqrt())
            .min(1.);
        let physical = |v: f64| {
            let px = if fit < 1. {
                (v * fit).floor()
            } else {
                v.ceil()
            };
            px.max(1.) as u32
        };
        let display = (physical(w), physical(h));
        let (x, y) = (f64::from(display.0), f64::from(display.1));
        let mut factor = f64::from(scale);
        if let Some(batch) = motion_batch {
            // Leave room for filtering and UI in a motion frame. At 4K pixels
            // per batch allow four batches to avoid a postage-stamp preview.
            let quantum = render::core::gpu_work::GpuWorkPriority::Interactive.pixel_quantum();
            let pixels = batch.clamp(16_384, quantum / 2);
            factor = (factor * 0.5).min((f64::from(pixels) / (x * y)).sqrt());
        }
        let dim = |v: f64| {
            if motion_batch.is_some() {
                (v * factor).floor().max(1.) as u32
            } else {
                (v * factor).round().max(1.) as u32
            }
        };
        Some(Self {
            sample: [dim(x), dim(y)],
            display,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ModelResolve {
    spp: u32,
    exposure: f32,
    profile: TraceDisplayProfile,
    denoise: render::pathtrace::GpuDenoiseMode,
    background: TraceResolveBackground,
    shadow_opacity: f32,
}

/// 活动或退役光追 job，保持输入、发布来源及尚待消费批次回执。
struct Active {
    job: RenderJob,
    #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
    finish: model_oidn::FinalPass,
    /// 当前 resolve 参数和任务目标，可能不同于原始 front 来源。
    data: Arc<TraceRecipePreviewData>,
    publication: PublicationOwners,
    awaiting_batch_receipt: bool,
    /// 从首块采样到整图首次显示，合并期间的相机输入。
    model_sweep_in_progress: bool,
    sampling_size: [u32; 2],
    last_model_resolve: Option<(ModelResolve, Arc<AtomicBool>)>,
    _pipeline_ready: TracePipelinePreparation,
}

impl Active {
    fn worker_idle(&self) -> bool {
        #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
        {
            self.final_worker_bytes() == 0
        }
        #[cfg(not(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32"))))]
        {
            true
        }
    }
    fn retarget_sampling(
        &mut self,
        camera: render::pathtrace::input::TraceCamera,
        settings: render::pathtrace::tracer::TraceSettings,
        data: &Arc<TraceRecipePreviewData>,
        size: [u32; 2],
    ) {
        #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
        self.reset_final();
        let tag = self
            .publication
            .working
            .0
            .checked_add(1)
            .expect("Trace job view tag exhausted");
        self.model_sweep_in_progress = false;
        self.sampling_size = size;
        self.last_model_resolve = None;
        self.publication.working = (tag, data.clone());
        self.job.tracer.set_host_view_tag(tag);
        self.job.set_view(camera, settings, (size[0], size[1]));
    }

    fn current_presentation(&self) -> Option<PresentedView> {
        self.job
            .tracer
            .presented_view()
            .filter(|view| view.host_view_tag == self.publication.working.0)
    }
}

/// 可测试的视图侧不透明管线准备所有权；
/// 后台管线编译与物理预留归渲染器。
trait PipelinePreparationOwner {
    fn poll(&mut self) -> Result<bool, String>;
    fn cancel(&mut self);
    fn is_settled(&self) -> bool;
    fn is_cancelled(&self) -> bool;
}
impl PipelinePreparationOwner for TracePipelinePreparation {
    fn poll(&mut self) -> Result<bool, String> {
        TracePipelinePreparation::poll(self)
    }
    fn cancel(&mut self) {
        TracePipelinePreparation::cancel(self)
    }
    fn is_settled(&self) -> bool {
        TracePipelinePreparation::is_settled(self)
    }
    fn is_cancelled(&self) -> bool {
        TracePipelinePreparation::is_cancelled(self)
    }
}
/// 一个管线准备 owner 及其原输入、代际和设备 domain 保活记录。
struct PipelinePreparationEntry<P> {
    owner: P,
    data: Arc<TraceRecipePreviewData>,
    generation: u64,
    // 记录保持原 domain 存活，直到交接 Job 或退休。
    // CPU 生命周期测试没有 GPU domain；生产记录始终持有 Some。
    _domain_keepalive: Option<Arc<render::core::device_resources::DeviceResources>>,
    domain_identity: usize,
    wanted: bool,
    ready: bool,
}
impl<P> PipelinePreparationEntry<P> {
    fn matches(&self, generation: u64, data: Option<&Arc<TraceRecipePreviewData>>) -> bool {
        self.wanted
            && self.generation == generation
            && data.is_some_and(|data| Arc::ptr_eq(&self.data, data))
    }
}
/// 仅保留当前/退役两槽的异步管线准备状态，等待真实完成后再回收。
struct PipelinePreparations<P> {
    current: Option<PipelinePreparationEntry<P>>,
    retiring: Option<PipelinePreparationEntry<P>>,
}
impl<P> Default for PipelinePreparations<P> {
    fn default() -> Self {
        Self {
            current: None,
            retiring: None,
        }
    }
}
impl<P: PipelinePreparationOwner> PipelinePreparations<P> {
    fn slots(&self) -> usize {
        usize::from(self.current.is_some()) + usize::from(self.retiring.is_some())
    }
    fn can_start(&self, jobs: usize) -> bool {
        self.current.is_none()
            && jobs
                .checked_add(self.slots())
                .is_some_and(|slots| slots < 2)
    }
    fn unwant_current(&mut self) {
        if let Some(current) = &mut self.current {
            current.owner.cancel();
            current.wanted = false;
            current.ready = false;
        }
        if self.retiring.is_none() {
            self.retiring = self.current.take();
        }
    }
    fn pending(&self, generation: u64, data: Option<&Arc<TraceRecipePreviewData>>) -> bool {
        self.current
            .as_ref()
            .is_some_and(|entry| entry.matches(generation, data) && !entry.ready)
    }
    fn ready(&self, generation: u64, data: Option<&Arc<TraceRecipePreviewData>>) -> bool {
        self.current
            .as_ref()
            .is_some_and(|entry| entry.matches(generation, data) && entry.ready)
    }
    fn take_ready(
        &mut self,
        generation: u64,
        domain_identity: usize,
        data: &Arc<TraceRecipePreviewData>,
    ) -> Option<PipelinePreparationEntry<P>> {
        self.current.as_ref().filter(|entry| {
            entry.matches(generation, Some(data))
                && entry.domain_identity == domain_identity
                && entry.ready
                && !entry.owner.is_cancelled()
        })?;
        self.current.take()
    }
    fn poll(
        &mut self,
        generation: u64,
        data: Option<&Arc<TraceRecipePreviewData>>,
    ) -> Result<bool, String> {
        let mut changed = false;
        if let Some(retiring) = &mut self.retiring {
            // 过期失败属于旧视图，但仍须消费其完成结果。
            let _ = retiring.owner.poll();
            if retiring.owner.is_settled() {
                self.retiring = None;
                changed = true;
            }
        }
        if self
            .current
            .as_ref()
            .is_some_and(|entry| !entry.matches(generation, data))
        {
            self.unwant_current();
        }
        let Some(current) = &mut self.current else {
            return Ok(changed);
        };
        let result = current.owner.poll();
        if !current.wanted {
            if current.owner.is_settled() {
                self.current = None;
                changed = true;
            }
            return Ok(changed);
        }
        match result {
            Ok(true) if !current.owner.is_cancelled() => {
                changed |= !current.ready;
                current.ready = true;
                Ok(changed)
            }
            Ok(false) => Ok(changed),
            Ok(true) => {
                self.unwant_current();
                Err("Trace pipeline preparation was cancelled before Job creation".into())
            }
            Err(error) => {
                self.unwant_current();
                Err(error)
            }
        }
    }
}
fn batch_ready_once(awaiting: &mut bool, pending: bool, needs_encode: bool) -> bool {
    if *awaiting && !pending {
        *awaiting = false;
        needs_encode
    } else {
        false
    }
}
/// 固定三槽记录原始图来源；Core 最多允许一次发布在途。
struct PublicationOwners {
    working: (u64, Arc<TraceRecipePreviewData>),
    pending: Option<(u64, Arc<TraceRecipePreviewData>)>,
    front: Option<(u64, Arc<TraceRecipePreviewData>)>,
}
impl PublicationOwners {
    fn new(tag: u64, data: Arc<TraceRecipePreviewData>) -> Self {
        Self {
            working: (tag, data),
            pending: None,
            front: None,
        }
    }
    fn encoded(&mut self, publication_pending: bool) {
        if publication_pending && self.pending.is_none() {
            self.pending = Some(self.working.clone());
        }
    }
    fn retire(&mut self, publication_pending: bool, presented_tag: Option<u64>) {
        if !publication_pending {
            if let Some(pending) = self.pending.take() {
                if presented_tag == Some(pending.0) {
                    self.front = Some(pending);
                }
            }
        }
    }
}
// 终止失效会移除生产者 owner；
// GPU 仍引用的资源继续由 FramePins 与失效 device domain 负责。
fn retirement_drained(domain_valid: bool, pending: bool, publication_pending: bool) -> bool {
    !domain_valid || (!pending && !publication_pending)
}
#[derive(Clone, Copy, PartialEq)]
struct ModelSampling {
    bounces: u32,
    filter_glossy: f32,
    clamp_indirect: f32,
}

#[derive(Default)]
/// 有界光追生产者，管理输入、active/retiring job、回执与显示，不提交 GPU 队列。
pub struct TraceRecipePreview {
    interest: TraceRecipeInterest,
    model_camera: Option<render::pathtrace::input::TraceCamera>,
    model_viewport: Option<ModelViewport>,
    model_exposure: Option<f32>,
    model_display_profile: Option<TraceDisplayProfile>,
    model_denoise: render::pathtrace::GpuDenoiseMode,
    model_resolve_background: TraceResolveBackground,
    model_shadow_opacity: Option<f32>,
    model_sampling: Option<ModelSampling>,
    model_target: Option<u32>,
    #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
    final_requested: bool,
    active: Option<Active>,
    retiring: Option<Active>,
    paused: bool,
    cancelled: bool,
    error: Option<String>,
    pending_clear: bool,
    waiting_admission: bool,
    wake: Option<Wake>,
    last_encoded_batch: bool,
    pipelines: PipelinePreparations<TracePipelinePreparation>,
}
impl Drop for TraceRecipePreview {
    fn drop(&mut self) {
        // 渲染器保留后台任务及预留，直到真实编译完成。
        self.pipelines.unwant_current();
        if let Some(retiring) = &mut self.pipelines.retiring {
            retiring.owner.cancel();
        }
    }
}
impl TraceRecipePreview {
    fn effective_settings(
        &self,
        data: &TraceRecipePreviewData,
    ) -> render::pathtrace::tracer::TraceSettings {
        let mut settings = data.settings();
        // Only the transient model tab owns its source model as the preview asset.
        // Leave the authorized input and authored recipe previews unchanged.
        if data.key().version.asset == data.key().model.asset {
            settings.hide_rect_lights_from_camera = true;
            settings.adaptive_background = true;
            if let Some(sampling) = self.model_sampling {
                settings.max_bounces = sampling.bounces;
                settings.diffuse_bounces = sampling.bounces;
                settings.glossy_bounces = sampling.bounces;
                settings.roulette_start = sampling.bounces;
                settings.filter_glossy = sampling.filter_glossy;
                settings.clamp_indirect = sampling.clamp_indirect;
            }
            // Keep the first three hits, including the last possible OIDN guide fallback.
            if settings.max_bounces > 3 {
                settings.roulette_start = 2;
                settings.conservative_roulette = true;
            }
        }
        settings
    }

    pub(crate) fn model_sample_size(&self) -> Option<[u32; 2]> {
        self.model_viewport.map(|v| v.sample)
    }

    pub(crate) fn set_model_viewport(&mut self, viewport: ModelViewport) {
        self.model_viewport = Some(viewport);
        let (Some(camera), Some(data)) = (self.model_camera, self.interest.data()) else {
            return;
        };
        let settings = self.effective_settings(data);
        if let Some(active) = &mut self.active
            && !active.job.cancelled
            && active.sampling_size != viewport.sample
        {
            // Interrupt an unfinished large sweep as soon as navigation starts.
            // set_view drains in-flight work before resizing. Keep the external
            // resolved image until the new tag has a complete sweep.
            active.job.tracer.discard_pending_publication();
            active.retarget_sampling(camera, settings, data, viewport.sample);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    /// Configure the transient Model camera against the authorized producer input.
    /// Before a job exists, the same camera will be used to create it.
    pub(crate) fn set_model_camera(
        &mut self,
        camera: render::pathtrace::input::TraceCamera,
    ) -> bool {
        let Some(data) = self.interest.data().cloned() else {
            return false;
        };
        let moved = self
            .model_camera
            .replace(camera)
            .is_some_and(|old| old != camera);
        let settings = self.effective_settings(&data);
        if let Some(active) = &mut self.active
            && !active.job.cancelled
            && active.data.same_phase(&data)
            && active.job.camera != camera
            && (!active.model_sweep_in_progress || self.paused)
        {
            // Keep the completed front. An already encoded sweep for an obsolete
            // camera must not replace that front while the GPU receipts drain.
            active.job.tracer.discard_pending_publication();
            active.retarget_sampling(camera, settings, &data, active.sampling_size);
        }
        moved
    }

    pub(crate) fn set_model_exposure(&mut self, exposure: f32) {
        self.model_exposure = Some(exposure);
    }

    pub(crate) fn set_model_display_profile(&mut self, profile: Option<TraceDisplayProfile>) {
        self.model_display_profile = profile;
    }

    pub(crate) fn set_model_denoise(&mut self, mode: render::pathtrace::GpuDenoiseMode) {
        self.model_denoise = mode;
    }

    pub(crate) fn set_model_resolve_background(&mut self, background: TraceResolveBackground) {
        self.model_resolve_background = background;
    }

    pub(crate) fn set_model_shadow_opacity(&mut self, opacity: f32) {
        self.model_shadow_opacity = Some(opacity.clamp(0.0, 1.0));
    }

    pub(crate) fn set_model_target(&mut self, target: u32) {
        self.model_target = Some(target);
        if let Some(a) = &mut self.active
            && !a.job.cancelled
            && a.job.target_spp != target
        {
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            a.reset_final();
            a.job.target_spp = target;
            // Existing sweeps remain valid when extending the target. A lower
            // limit cannot undo samples that have already been accumulated.
            if a.job.completed_spp() > target {
                a.job.tracer.discard_pending_publication();
                a.job.reset(a.job.camera, a.job.settings);
                a.retarget_sampling(
                    a.job.camera,
                    a.job.settings,
                    &a.data.clone(),
                    a.sampling_size,
                );
            }
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    pub(crate) fn set_model_sampling(
        &mut self,
        controls: &crate::model_controls::ModelControlState,
    ) {
        let next = ModelSampling {
            bounces: u32::from(controls.trace_bounces.clamp(1, 32)),
            filter_glossy: controls.trace_filter_glossy.clamp(0.0, 1.0),
            clamp_indirect: controls.trace_clamp_indirect(),
        };
        if self.model_sampling == Some(next) {
            return;
        }
        self.model_sampling = Some(next);
        let Some(data) = self.interest.data().cloned() else {
            return;
        };
        let settings = self.effective_settings(&data);
        let camera = self.model_camera.unwrap_or_else(|| data.camera());
        if let Some(active) = &mut self.active
            && !active.job.cancelled
            && active.data.same_phase(&data)
            && active.job.settings != settings
        {
            active.job.tracer.discard_pending_publication();
            active.retarget_sampling(camera, settings, &data, active.sampling_size);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }

    pub fn set_data(&mut self, data: Option<Arc<TraceRecipePreviewData>>) -> Result<(), String> {
        let change = match self.interest.set_data(data) {
            Ok(change) => change,
            Err(error) => {
                self.error = Some(error.clone());
                self.pending_clear = true;
                self.retire_active();
                return Err(error);
            }
        };
        if change == TraceRecipeChange::Unchanged {
            return Ok(());
        }
        self.pipelines.unwant_current();
        self.model_camera = None;
        self.model_viewport = None;
        self.model_target = None;
        self.error = None;
        self.cancelled = false;
        self.waiting_admission = false;
        if let Some(data) = self.interest.data() {
            if let Err(error) = data.capability() {
                self.error = Some(error.clone());
                self.pending_clear = true;
                self.retire_active();
                return Err(error);
            }
        }
        match change {
            TraceRecipeChange::NewSource | TraceRecipeChange::Cleared => {
                self.pending_clear = true;
                self.retire_active();
            }
            TraceRecipeChange::SamplingView | TraceRecipeChange::DisplayOnly => {
                if let Some(data) = self.interest.data().cloned() {
                    let settings = self.effective_settings(&data);
                    if let Some(active) = &mut self.active
                        && active.data.same_phase(&data)
                    {
                        #[cfg(all(
                            feature = "pathtrace-denoise-oidn",
                            not(target_arch = "wasm32")
                        ))]
                        if active.job.target_spp != data.output().samples_per_pixel {
                            active.reset_final();
                        }
                        if change == TraceRecipeChange::SamplingView {
                            active.retarget_sampling(
                                data.camera(),
                                settings,
                                &data,
                                data.output().size,
                            );
                        }
                        active.job.target_spp = data.output().samples_per_pixel;
                        active.job.tile_pixels = data.output().batch_pixels;
                        active.data = data;
                    }
                }
            }
            TraceRecipeChange::Unchanged => {}
        }
        Ok(())
    }
    fn retire_active(&mut self) {
        self.pipelines.unwant_current();
        if self
            .active
            .as_ref()
            .is_some_and(|active| !active.job.domain.budget().is_valid())
        {
            self.active = None;
            return;
        }
        if let Some(active) = self.active.as_mut() {
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            active.stop_final();
            // 强制 reset 使已映射图沿不解码的退休路径排空。
            active.job.reset(active.job.camera, active.job.settings);
            active.job.cancel();
        }
        if self.retiring.is_none() {
            self.retiring = self.active.take();
        }
    }
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(active) = &mut self.active {
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            if paused {
                active.stop_final();
            }
            active.job.paused = paused;
        }
    }
    /// Host 唤醒只安排正常 poll/重绘循环，不授予 GPU 所有权。
    pub fn set_waker(&mut self, wake: Option<Wake>) {
        self.wake = wake.clone();
        for entry in self
            .pipelines
            .current
            .iter_mut()
            .chain(self.pipelines.retiring.iter_mut())
        {
            entry.owner.set_waker(wake.clone());
        }
        if let Some(active) = &mut self.active {
            active.job.set_waker(wake.clone());
        }
        if let Some(retiring) = &mut self.retiring {
            retiring.job.set_waker(wake);
        }
    }
    /// 为 Host 共享账本枚举保留 owner；多个 owner 可能共享 configured/prepared 阶段，
    /// 不能盲目叠加各自上界。
    pub fn retained_inputs(&self) -> Vec<&Arc<TraceRecipePreviewData>> {
        let mut owners: Vec<&Arc<TraceRecipePreviewData>> = Vec::with_capacity(9);
        for data in self.interest.data().into_iter().chain(
            self.active
                .iter()
                .chain(self.retiring.iter())
                .flat_map(|active| {
                    std::iter::once(&active.data)
                        .chain(std::iter::once(&active.publication.working.1))
                        .chain(active.publication.pending.iter().map(|(_, data)| data))
                        .chain(active.publication.front.iter().map(|(_, data)| data))
                }),
        ) {
            if !owners.iter().any(|old| Arc::ptr_eq(old, data)) {
                owners.push(data);
            }
        }
        for entry in self
            .pipelines
            .current
            .iter()
            .chain(self.pipelines.retiring.iter())
        {
            if !owners.iter().any(|old| Arc::ptr_eq(old, &entry.data)) {
                owners.push(&entry.data);
            }
        }
        owners
    }
    pub fn cancel(&mut self) {
        self.cancelled = true;
        self.pending_clear = true;
        self.retire_active();
    }
    pub fn invalidate(&mut self, reason: impl Into<String>) {
        let _ = self.interest.set_data(None);
        self.model_camera = None;
        self.model_viewport = None;
        self.model_target = None;
        self.error = Some(reason.into());
        self.pending_clear = true;
        self.retire_active();
    }
    /// Host 已轮询现有设备；闭包必须在回读数组分配前，
    /// 将其准入/登记到同一个来源与旧新任务 CPU 账本。
    pub fn retire_with_image_admission<G: Send + Sync + 'static>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        mut freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        let mut changed = false;
        match self
            .pipelines
            .poll(self.interest.generation(), self.interest.data())
        {
            Ok(value) => changed |= value,
            Err(error) => {
                self.error = Some(error.clone());
                self.pending_clear = true;
                self.retire_active();
                return Err(error);
            }
        }
        if let Some(old) = &mut self.retiring {
            // reset_pending 丢弃旧 map，不调用任何一个分配闭包。
            match old.job.retire_completed_with_owned_image_admission(
                |_| Err::<(), _>("retired Trace cannot allocate an image".into()),
                |_, ()| Err("retired Trace cannot publish an image".into()),
            ) {
                Ok(value) => changed |= value,
                Err(_) => {
                    old.job.submission_failed();
                }
            }
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            {
                changed |= old.poll_final();
            }
            let worker_done = old.worker_idle();
            if worker_done
                && retirement_drained(
                    old.job.domain.budget().is_valid(),
                    old.job.pending(),
                    old.job.tracer.publication_pending(),
                )
            {
                self.retiring = None;
                changed = true;
            }
        }
        if self
            .active
            .as_ref()
            .is_some_and(|active| !active.job.domain.budget().is_valid())
        {
            self.active = None;
            self.waiting_admission = false;
            self.pending_clear = true;
            let error = "Trace 设备域已失效，Host 必须提供有效设备域后重新提交输入".to_string();
            self.error = Some(error.clone());
            return Err(error);
        }
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.job.cancelled)
        {
            self.retire_active();
            return Ok(changed);
        }
        if let Some(active) = &mut self.active {
            match active.job.retire_completed_with_owned_image_admission(
                &mut admit,
                |image, guard| {
                    // 验证失败时也先释放图像数组，再归还它的准入凭据。
                    let admitted = (image, guard);
                    admitted.0.validate_diagnostics()?;
                    freeze(admitted.0, admitted.1)
                },
            ) {
                Ok(value) => changed |= value,
                #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
                Err(_) if active.recover_final_error() => changed = true,
                Err(error) => {
                    self.error = Some(error.clone());
                    self.pending_clear = true;
                    self.retire_active();
                    return Err(error);
                }
            }
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            {
                changed |= active.poll_final();
            }
            active.publication.retire(
                active.job.tracer.publication_pending(),
                active
                    .job
                    .tracer
                    .presented_view()
                    .map(|view| view.host_view_tag),
            );
            // 部分 tile 不提交完整 SPP，Core 可能返回 changed=false；
            // 真实回执仍驱动 Host 一次，继续下一个有限批次。
            changed |= batch_ready_once(
                &mut active.awaiting_batch_receipt,
                active.job.pending(),
                active.job.needs_encode(),
            );
        }
        Ok(changed)
    }
    pub(crate) fn waiting_for_admission(&self) -> bool {
        self.error.is_none()
            && !self.cancelled
            && self.interest.data().is_some()
            && !self.pipeline_preparing()
            && (self.waiting_admission
                || self
                    .active
                    .as_ref()
                    .is_none_or(|active| active.job.cancelled))
    }
    pub fn status(&self) -> TraceRecipeStatus {
        let active = self.active.as_ref().filter(|active| !active.job.cancelled);
        let presented = active.and_then(|a| {
            if self.model_camera.is_some() {
                a.current_presentation()
            } else {
                a.job.tracer.presented_view()
            }
        });
        let state = if self.error.is_some() {
            TraceRecipeState::Failed
        } else if self.cancelled {
            TraceRecipeState::Cancelled
        } else if self.interest.data().is_none() {
            TraceRecipeState::Empty
        } else if self.pipeline_preparing() {
            TraceRecipeState::Preparing
        } else if self.waiting_admission || active.is_none() {
            TraceRecipeState::WaitingAdmission
        } else if active.is_some_and(|a| a.job.is_complete()) {
            TraceRecipeState::Complete
        } else if self.paused {
            TraceRecipeState::Paused
        } else if presented.is_some() {
            TraceRecipeState::Partial
        } else if active.is_some_and(|a| {
            a.job.tracer.preparation_progress().0 < a.job.tracer.preparation_progress().1
        }) {
            TraceRecipeState::Preparing
        } else {
            TraceRecipeState::Running
        };
        TraceRecipeStatus {
            state,
            desired: self.interest.key().cloned(),
            completed_spp: active.map_or(0, |a| a.job.completed_spp()),
            target_spp: self.model_target.unwrap_or_else(|| {
                self.interest
                    .data()
                    .map_or(0, |data| data.output().samples_per_pixel)
            }),
            working_epoch: active.map(|a| a.job.tracer.epoch()),
            presented,
            presented_source: active
                .filter(|_| self.model_camera.is_none() || presented.is_some())
                .and_then(|a| a.publication.front.as_ref())
                .map(|(_, data)| data.key().clone()),
            error: self.error.clone(),
            retiring: self.retiring.is_some()
                || self.active.as_ref().is_some_and(|a| a.job.cancelled)
                || self.unwanted_pipeline_work(),
        }
    }
    fn pipeline_preparing(&self) -> bool {
        let jobs = usize::from(self.active.is_some()) + usize::from(self.retiring.is_some());
        self.active.is_none()
            && (self
                .pipelines
                .pending(self.interest.generation(), self.interest.data())
                || (self.unwanted_pipeline_work()
                    && !self.pipelines.can_start(jobs)
                    && !self
                        .pipelines
                        .ready(self.interest.generation(), self.interest.data())))
    }
    fn pipeline_ready(&self) -> bool {
        self.active.is_none()
            && self
                .pipelines
                .ready(self.interest.generation(), self.interest.data())
    }
    fn unwanted_pipeline_work(&self) -> bool {
        self.pipelines.retiring.is_some()
            || self
                .pipelines
                .current
                .as_ref()
                .is_some_and(|entry| !entry.wanted)
    }
    pub fn has_retiring_work(&self) -> bool {
        self.retiring.is_some() || self.active.as_ref().is_some_and(|a| a.job.cancelled)
    }
    pub fn presented_source_key(&self) -> Option<&RecipePreviewKey> {
        self.active
            .as_ref()
            .filter(|a| !a.job.cancelled)?
            .publication
            .front
            .as_ref()
            .map(|(_, data)| data.key())
    }
    pub fn has_pending_work(&self) -> bool {
        self.has_retiring_work()
            || self.pipeline_preparing()
            || self.pipeline_ready()
            || self.unwanted_pipeline_work()
            || self.active.as_ref().is_some_and(|a| {
                !a.worker_idle() || a.job.pending() || a.job.tracer.publication_pending()
            })
    }
    pub fn retained_job_count(&self) -> usize {
        usize::from(self.active.is_some())
            + usize::from(self.retiring.is_some())
            + self.pipelines.slots()
    }
    pub fn new_job_cpu_upper_bytes() -> u64 {
        // Compact4 包含三个场景缓冲句柄记录。
        // 此保守控制预留也包含有界回执/Arc 头部，不代表驱动 RSS。
        let job = std::mem::size_of::<Active>() as u64 + 64 * 1024;
        let preparation = TracePipelinePreparation::cpu_layout_upper_bytes()
            .ok()
            .and_then(|bytes| {
                bytes.checked_add(std::mem::size_of::<
                    PipelinePreparationEntry<TracePipelinePreparation>,
                >())
            })
            .and_then(|bytes| u64::try_from(bytes).ok())
            .filter(|bytes| *bytes <= 512 * 1024 * 1024)
            .unwrap_or(512 * 1024 * 1024 + 1);
        job.max(preparation)
    }
    /// 编码后立即查询，即使已记录批次后返回 Err 也必须查询。
    pub fn last_encode_had_batch(&self) -> bool {
        self.last_encoded_batch
    }
    pub(crate) fn has_admitted_snapshot(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.job.pending_snapshot_cpu_bytes() != 0)
    }
    pub fn retained_image_cpu_bytes(&self) -> Result<u64, String> {
        let a = self.active.as_ref().and_then(|a| a.job.image.as_ref());
        let b = self.retiring.as_ref().and_then(|a| a.job.image.as_ref());
        let mut total = 0u64;
        for image in a
            .into_iter()
            .chain(b.filter(|b| a.is_none_or(|a| !Arc::ptr_eq(a, b))))
        {
            total = total
                .checked_add(image.retained_layout_bytes()? as u64)
                .and_then(|n| n.checked_add(4 * std::mem::size_of::<usize>() as u64))
                .ok_or("Trace CPU image residency overflow")?;
        }
        // 数值型 admission 不是 RAII 预留，跨帧私有数组也必须进入 Host 的存量账本。
        for active in self.active.iter().chain(self.retiring.iter()) {
            total = total
                .checked_add(active.job.pending_snapshot_cpu_bytes())
                .ok_or("Trace pending snapshot residency overflow")?;
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            {
                total = total
                    .checked_add(active.final_worker_bytes())
                    .and_then(|n| n.checked_add(active.job.pending_denoised_cpu_bytes()))
                    .ok_or("Trace OIDN residency overflow")?;
            }
        }
        Ok(total)
    }
    pub fn needs_encode(&self) -> bool {
        self.error.is_none()
            && !self.cancelled
            && (self.pipeline_ready() || self.active.as_ref().is_some_and(|a| a.job.needs_encode()))
    }
    pub fn budget_deferred(&self) -> bool {
        self.waiting_admission
    }
    fn prepare_pipeline(
        &mut self,
        domain: &Arc<render::core::device_resources::DeviceResources>,
        data: &Arc<TraceRecipePreviewData>,
    ) -> Result<bool, String> {
        let domain_identity = Arc::as_ptr(domain) as usize;
        if self.pipelines.current.as_ref().is_some_and(|entry| {
            !entry.matches(self.interest.generation(), Some(data))
                || entry.domain_identity != domain_identity
        }) {
            self.pipelines.unwant_current();
        }
        if self.pipelines.current.is_none() {
            let jobs = usize::from(self.active.is_some()) + usize::from(self.retiring.is_some());
            if !self.pipelines.can_start(jobs) {
                self.waiting_admission = true;
                return Ok(false);
            }
            let mut owner = PathTracer::prepare_pipeline(
                domain.clone(),
                data.prepared(),
                render::pathtrace::TraceAbi::Compact4,
            )?;
            owner.set_waker(self.wake.clone());
            self.pipelines.current = Some(PipelinePreparationEntry {
                owner,
                data: data.clone(),
                generation: self.interest.generation(),
                _domain_keepalive: Some(domain.clone()),
                domain_identity,
                wanted: true,
                ready: false,
            });
            let owner_upper = self
                .pipelines
                .current
                .as_ref()
                .unwrap()
                .owner
                .retained_cpu_upper_bytes()?;
            if owner_upper > TracePipelinePreparation::cpu_layout_upper_bytes()? {
                return Err("Trace pipeline owner exceeds its pre-admitted control layout".into());
            }
        }
        self.pipelines
            .poll(self.interest.generation(), Some(data))?;
        self.waiting_admission = false;
        Ok(self.pipeline_ready())
    }
    /// 此处只编码，由窗口 Host 提交共享 encoder 并轮询。
    /// 本方法不创建 queue/device、不等待，也不从 CPU 读取像素。
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        allowance: TraceRecipeAllowance,
    ) -> Result<TraceRecipeFrameWork, String> {
        self.encode_with_batch_cap(frame, image, bounds, allowance, u32::MAX)
    }
    /// Host 公平调度 quantum 限制一个 tile，之后恢复原配方请求。
    pub fn encode_with_batch_cap(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        allowance: TraceRecipeAllowance,
        batch_cap: u32,
    ) -> Result<TraceRecipeFrameWork, String> {
        self.last_encoded_batch = false;
        let result = self.encode_inner(frame, image, bounds, allowance, batch_cap);
        if let Err(error) = &result {
            frame.images.unregister(image);
            self.error = Some(error.clone());
            self.retire_active();
        }
        result
    }
    fn encode_inner(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        allowance: TraceRecipeAllowance,
        batch_cap: u32,
    ) -> Result<TraceRecipeFrameWork, String> {
        let mut work = TraceRecipeFrameWork::default();
        if self.pending_clear {
            frame.images.unregister(image);
            self.pending_clear = false;
        }
        if self.active.as_ref().is_some_and(|active| {
            !Arc::ptr_eq(&active.job.domain, frame.context.device_resources())
        }) {
            self.pending_clear = true;
            frame.images.unregister(image);
            self.retire_active();
        }
        if self.error.is_some() || self.cancelled || self.interest.data().is_none() {
            if self.model_exposure.is_none() {
                frame.images.unregister(image);
            }
            return Ok(work);
        }
        if !frame.context.device_resources().budget().is_valid() {
            self.waiting_admission = false;
            return Err("Trace 设备域已失效，禁止在同一设备域重新启动".into());
        }
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.job.cancelled)
        {
            self.waiting_admission = true;
            work.waiting_admission = true;
            return Ok(work);
        }
        if self.active.is_none() {
            if !allowance.start_job {
                self.waiting_admission = true;
                work.waiting_admission = true;
                return Ok(work);
            }
            let capabilities = TraceCapabilities::from_device(frame.context.device());
            if !capabilities.supported {
                return Err(capabilities
                    .reason
                    .unwrap_or_else(|| "当前设备不支持 Trace".into()));
            }
            let data = self.interest.data().unwrap().clone();
            data.capability()?;
            if !self.prepare_pipeline(frame.context.device_resources(), &data)? {
                work.waiting_admission = self.waiting_admission;
                return Ok(work);
            }
            let sampling_size = self.model_sample_size().unwrap_or(data.output().size);
            let mut job = RenderJob::new(
                frame.context.device_resources().clone(),
                data.prepared().clone(),
                self.model_camera.unwrap_or_else(|| data.camera()),
                sampling_size[0],
                sampling_size[1],
                self.model_target.unwrap_or(data.output().samples_per_pixel),
            )?;
            // Model normally stays on the GPU. A final filter must explicitly
            // request an admitted snapshot, never an implicit export on cancel.
            job.set_viewport_presentation(self.model_camera.is_some());
            job.settings = self.effective_settings(&data);
            job.tile_pixels = data.output().batch_pixels;
            job.set_waker(self.wake.clone());
            job.tracer.set_host_view_tag(self.interest.generation());
            job.paused = self.paused;
            let pipeline_ready = self
                .pipelines
                .take_ready(
                    self.interest.generation(),
                    Arc::as_ptr(frame.context.device_resources()) as usize,
                    &data,
                )
                .ok_or("Trace pipeline Ready owner no longer belongs to this view/domain")?;
            self.active = Some(Active {
                job,
                #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
                finish: Default::default(),
                publication: PublicationOwners::new(self.interest.generation(), data.clone()),
                awaiting_batch_receipt: false,
                model_sweep_in_progress: false,
                sampling_size,
                last_model_resolve: None,
                _pipeline_ready: pipeline_ready.owner,
                data,
            });
        }
        self.waiting_admission = false;
        let active = self.active.as_mut().unwrap();
        // Finish one whole view even under continuous input. Once it is ready,
        // resolve it before starting the latest camera, without sampling it again.
        let next_camera = self.model_camera.filter(|camera| {
            *camera != active.job.camera && active.current_presentation().is_some()
        });
        let needs_batch = next_camera.is_none() && active.job.needs_encode();
        if allowance.encode_batch && needs_batch {
            if batch_cap == 0 {
                return Err("Trace GPU batch quantum must be positive".into());
            }
            let requested = active.job.tile_pixels;
            active.job.tile_pixels = requested.min(batch_cap);
            let encoded = active
                .job
                .encode_next(frame.encoder, frame.pins, frame.resources);
            active.job.tile_pixels = requested;
            #[cfg(all(feature = "pathtrace-denoise-oidn", not(target_arch = "wasm32")))]
            let encoded = match encoded {
                Err(_) if active.recover_final_error() => Ok(None),
                result => result,
            };
            if let Some(batch) = encoded? {
                self.last_encoded_batch = true;
                active.awaiting_batch_receipt = true;
                work.sampling_pixels = batch.sampling_tile().map(|tile| tile.count);
                if self.model_camera.is_some()
                    && work.sampling_pixels.is_some()
                    && active.job.completed_spp() == 0
                {
                    active.model_sweep_in_progress = true;
                }
                // 成功完成意味着已经提交；encoder 丢弃时，
                // 捕获的批次随之丢弃并标记 Abandoned。
                frame.encoder.on_submitted_work_done(move || {
                    batch.into_completion()();
                });
                work.encoded_batch = true;
            }
        } else if needs_batch {
            self.waiting_admission = true;
            work.waiting_admission = true;
        }
        let exposure = self
            .model_exposure
            .unwrap_or(active.data.output().exposure_ev);
        let display_profile = self
            .model_display_profile
            .unwrap_or_else(|| active.data.output().display_profile.into());
        active
            .publication
            .encoded(active.job.tracer.publication_pending());
        // Reset can preserve the old presentation tag while clearing the shared
        // HDR accumulation. Keep the resolved Model texture untouched until the
        // GPU confirms a complete sweep for the working view.
        if self.model_camera.is_some() && active.current_presentation().is_none() {
            return Ok(work);
        }
        if !active.job.tracer.has_presentation() {
            // Some transports invalidate the old HDR front on reset. Model can
            // still display its last resolved image until a new sweep is qualified.
            if self.model_exposure.is_none() {
                frame.images.unregister(image);
            }
            return Ok(work);
        }
        let size = bounds.size();
        if !size.x.is_finite() || !size.y.is_finite() || !frame.scale_factor.is_finite() {
            return Err("Trace 显示尺寸非有限".into());
        }
        if size.x <= 0. || size.y <= 0. {
            frame.images.unregister(image);
            return Ok(work);
        }
        let max = 2048u32.min(frame.context.device().limits().max_texture_dimension_2d) as f64;
        let w = f64::from(size.x) * f64::from(frame.scale_factor);
        let h = f64::from(size.y) * f64::from(frame.scale_factor);
        if w <= 0. || h <= 0. {
            return Err("Trace 显示缩放必须为正".into());
        }
        let factor = (max / w.max(h)).min(1.);
        let dimensions = self.model_viewport.map_or_else(
            || {
                (
                    (w * factor).ceil().max(1.) as u32,
                    (h * factor).ceil().max(1.) as u32,
                )
            },
            |viewport| viewport.display,
        );
        // Multiple tiles per physical frame must not trigger a full-resolution
        // denoise per tile. Display changes still resolve without new samples.
        let shadow_opacity = self.model_shadow_opacity.unwrap_or(1.0);
        let resolve = ModelResolve {
            spp: active.job.completed_spp(),
            exposure,
            profile: display_profile,
            denoise: self.model_denoise,
            background: self.model_resolve_background,
            shadow_opacity,
        };
        if self.model_camera.is_some()
            && active
                .last_model_resolve
                .as_ref()
                .is_some_and(|(previous, done)| {
                    *previous == resolve && done.load(Ordering::Acquire)
                })
            && frame
                .images
                .get(image)
                .is_some_and(|t| t.size() == dimensions)
        {
            return Ok(work);
        }
        let target = match frame.images.get(image) {
            Some(target) if target.size() == dimensions => target.clone(),
            _ => frame
                .images
                .create_target(
                    image,
                    dimensions.0,
                    dimensions.1,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
                .map_err(|e| e.to_string())?,
        };
        target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
        active.job.tracer.encode_resolve_filtered(
            frame.encoder,
            frame.pins,
            frame.resources,
            TraceResolveTarget {
                view: target.view(),
                format: target.format(),
                size: dimensions,
            },
            exposure,
            display_profile,
            TraceResolveFilters {
                denoise: self.model_denoise,
                sharpness: self
                    .model_viewport
                    .map_or(0.0, |v| v.detail_strength(resolve.spp)),
                background: self.model_resolve_background,
                shadow_opacity,
            },
        )?;
        if self.model_camera.is_some() {
            // An encoder may be abandoned before submission. Only a confirmed
            // resolve is safe to reuse, including display-only updates.
            let done = Arc::new(AtomicBool::new(false));
            active.last_model_resolve = Some((resolve, done.clone()));
            frame
                .encoder
                .on_submitted_work_done(move || done.store(true, Ordering::Release));
        }
        work.resolved = true;
        active.model_sweep_in_progress = false;
        if let Some(camera) = next_camera {
            self.set_model_camera(camera);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        Ok(work)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceRecipeChange {
    Unchanged,
    DisplayOnly,
    SamplingView,
    NewSource,
    Cleared,
}
/// 纯 CPU 兴趣归并器，不依赖窗口或 GPU 就绪状态。
#[derive(Default)]
pub struct TraceRecipeInterest {
    data: Option<Arc<TraceRecipePreviewData>>,
    generation: u64,
}
impl TraceRecipeInterest {
    pub fn data(&self) -> Option<&Arc<TraceRecipePreviewData>> {
        self.data.as_ref()
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn key(&self) -> Option<&RecipePreviewKey> {
        self.data.as_ref().map(|data| data.key())
    }
    pub fn set_data(
        &mut self,
        next: Option<Arc<TraceRecipePreviewData>>,
    ) -> Result<TraceRecipeChange, String> {
        if let (Some(old), Some(new)) = (&self.data, &next) {
            if old.key() == new.key() && !old.same_definition(new) {
                self.clear()?;
                return Err("相同 RecipePreviewKey 携带不同完整配方，Trace 来源已退休".into());
            }
            if Arc::ptr_eq(old, new) {
                return Ok(TraceRecipeChange::Unchanged);
            }
        } else if self.data.is_none() && next.is_none() {
            return Ok(TraceRecipeChange::Unchanged);
        }
        let change = match (&self.data, &next) {
            (_, None) => TraceRecipeChange::Cleared,
            (Some(old), Some(new)) if old.same_phase(new) => {
                if old.camera() != new.camera()
                    || old.settings() != new.settings()
                    || old.output().size != new.output().size
                {
                    TraceRecipeChange::SamplingView
                } else {
                    TraceRecipeChange::DisplayOnly
                }
            }
            _ => TraceRecipeChange::NewSource,
        };
        self.generation = self.generation.checked_add(1).ok_or("Trace 预览代次耗尽")?;
        self.data = next;
        Ok(change)
    }
    fn clear(&mut self) -> Result<(), String> {
        self.generation = self.generation.checked_add(1).ok_or("Trace 预览代次耗尽")?;
        self.data = None;
        Ok(())
    }
}
#[cfg(test)]
#[path = "trace_recipe_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "trace_recipe_pipeline_tests.rs"]
mod pipeline_tests;

#[cfg(all(test, target_os = "macos"))]
#[path = "trace_recipe_gpu_tests.rs"]
mod gpu_tests;
