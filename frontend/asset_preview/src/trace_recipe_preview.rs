//! Optional Trace producer. Host owns authorization, device, frame submission and polling.
use crate::{render_recipe_data::RecipePreviewKey, trace_recipe_data::TraceRecipePreviewData};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use render::pathtrace::{
    TraceCapabilities,
    job::{RenderJob, Wake},
    tracer::{PresentedView, TraceImage, TraceResolveTarget},
};
#[cfg(target_arch = "wasm32")]
use render::pathtrace::{TracePipelinePreparation, tracer::PathTracer};
use std::sync::Arc;
#[path = "trace_recipe_static_display.rs"]
mod static_display;

#[derive(Clone, Copy, Debug, Default)]
pub struct TraceRecipeAllowance {
    /// Host grants this only after admitting input+old/new job CPU coexistence.
    pub start_job: bool,
    /// Host's fair compute turn; at most one finite Core batch is encoded.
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
pub struct TraceRecipeStatus {
    pub state: TraceRecipeState,
    pub desired: Option<RecipePreviewKey>,
    /// Actual completed sweeps of the current working epoch, not front-image SPP.
    pub completed_spp: u32,
    pub target_spp: u32,
    pub working_epoch: Option<u32>,
    pub presented: Option<PresentedView>,
    /// Recipe that supplied the raw front; exposure/profile use the desired input.
    pub presented_source: Option<RecipePreviewKey>,
    pub error: Option<String>,
    pub retiring: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct TraceRecipeFrameWork {
    pub encoded_batch: bool,
    pub resolved: bool,
    pub waiting_admission: bool,
    pub sampling_pixels: Option<u32>,
}
struct Active {
    job: RenderJob,
    /// Current resolve parameters and job target; may differ from raw front source.
    data: Arc<TraceRecipePreviewData>,
    publication: PublicationOwners,
    awaiting_batch_receipt: bool,
    controlled_readback_generation: Option<u64>,
    static_display: static_display::StaticDisplay,
    #[cfg(target_arch = "wasm32")]
    _pipeline_ready: TracePipelinePreparation,
}

/// Testable view ownership of the renderer's opaque preparation. The renderer,
/// rather than this view, owns the underlying Promise and physical reservation.
#[cfg(any(target_arch = "wasm32", test))]
trait PipelinePreparationOwner {
    fn poll(&mut self) -> Result<bool, String>;
    fn cancel(&mut self);
    fn is_settled(&self) -> bool;
    fn is_cancelled(&self) -> bool;
}
#[cfg(target_arch = "wasm32")]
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
#[cfg(any(target_arch = "wasm32", test))]
struct PipelinePreparationEntry<P> {
    owner: P,
    data: Arc<TraceRecipePreviewData>,
    generation: u64,
    // The record keeps the original domain alive until Job handoff/retirement.
    // CPU lifecycle tests have no GPU domain; production entries always hold Some.
    _domain_keepalive: Option<Arc<render::core::device_resources::DeviceResources>>,
    domain_identity: usize,
    wanted: bool,
    ready: bool,
}
#[cfg(any(target_arch = "wasm32", test))]
impl<P> PipelinePreparationEntry<P> {
    fn matches(&self, generation: u64, data: Option<&Arc<TraceRecipePreviewData>>) -> bool {
        self.wanted
            && self.generation == generation
            && data.is_some_and(|data| Arc::ptr_eq(&self.data, data))
    }
}
#[cfg(any(target_arch = "wasm32", test))]
struct PipelinePreparations<P> {
    current: Option<PipelinePreparationEntry<P>>,
    retiring: Option<PipelinePreparationEntry<P>>,
}
#[cfg(any(target_arch = "wasm32", test))]
impl<P> Default for PipelinePreparations<P> {
    fn default() -> Self {
        Self {
            current: None,
            retiring: None,
        }
    }
}
#[cfg(any(target_arch = "wasm32", test))]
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
            // A stale failure belongs to its old view, but still consume settlement.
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
/// Fixed three-slot raw-source provenance. Core permits one publication in flight.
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
// Terminal invalidation removes the Producer owner. FramePins and the invalid
// device domain retain responsibility for resources still referenced by the GPU.
fn retirement_drained(domain_valid: bool, pending: bool, publication_pending: bool) -> bool {
    !domain_valid || (!pending && !publication_pending)
}
#[derive(Default)]
pub struct TraceRecipePreview {
    interest: TraceRecipeInterest,
    active: Option<Active>,
    retiring: Option<Active>,
    paused: bool,
    cancelled: bool,
    error: Option<String>,
    pending_clear: bool,
    waiting_admission: bool,
    wake: Option<Wake>,
    last_encoded_batch: bool,
    #[cfg(target_arch = "wasm32")]
    pipelines: PipelinePreparations<TracePipelinePreparation>,
}
#[cfg(target_arch = "wasm32")]
impl Drop for TraceRecipePreview {
    fn drop(&mut self) {
        // Render keeps its detached task/reservation until the real Promise settles.
        self.pipelines.unwant_current();
        if let Some(retiring) = &mut self.pipelines.retiring {
            retiring.owner.cancel();
        }
    }
}
impl TraceRecipePreview {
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
        #[cfg(target_arch = "wasm32")]
        self.pipelines.unwant_current();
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
                if let (Some(active), Some(data)) = (&mut self.active, self.interest.data()) {
                    if active.data.same_phase(data) {
                        if change == TraceRecipeChange::SamplingView {
                            active.publication.working = (self.interest.generation(), data.clone());
                            active
                                .job
                                .tracer
                                .set_host_view_tag(self.interest.generation());
                            active.job.set_view(
                                data.camera(),
                                data.settings(),
                                (data.output().size[0], data.output().size[1]),
                            );
                        }
                        if active.data.controlled_plan().is_none() {
                            active.job.target_spp = data.output().samples_per_pixel;
                            active.job.tile_pixels = data.output().batch_pixels;
                        }
                        active.data = data.clone();
                    }
                }
            }
            TraceRecipeChange::Unchanged => {}
        }
        Ok(())
    }
    fn retire_active(&mut self) {
        #[cfg(target_arch = "wasm32")]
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
            // A forced reset routes any already mapped image through no-decode retirement.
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
            active.job.paused = paused;
        }
    }
    /// The Host wake schedules its usual poll/redraw loop; it grants no GPU ownership.
    pub fn set_waker(&mut self, wake: Option<Wake>) {
        self.wake = wake.clone();
        #[cfg(target_arch = "wasm32")]
        for entry in self
            .pipelines
            .current
            .iter_mut()
            .chain(self.pipelines.retiring.iter_mut())
        {
            entry.owner.set_waker(wake.clone());
        }
        if let Some(active) = &mut self.active {
            if active.data.controlled_plan().is_none() {
                active.job.set_waker(wake.clone());
            }
        }
        if let Some(retiring) = &mut self.retiring {
            if retiring.data.controlled_plan().is_none() {
                retiring.job.set_waker(wake);
            }
        }
    }
    /// Enumerates retained owners for the Host's shared ledger. Owners can share
    /// the same configured/prepared phase; do not blindly sum their upper bounds.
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
        #[cfg(target_arch = "wasm32")]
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
        self.error = Some(reason.into());
        self.pending_clear = true;
        self.retire_active();
    }
    /// Host has already polled the existing device. The closures must admit/register
    /// readback arrays in the same source/old-new CPU ledger before allocation.
    pub fn retire_with_image_admission<G>(
        &mut self,
        mut admit: impl FnMut(usize) -> Result<G, String>,
        mut freeze: impl FnMut(TraceImage, G) -> Result<Arc<TraceImage>, String>,
    ) -> Result<bool, String> {
        let mut changed = false;
        #[cfg(target_arch = "wasm32")]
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
            // reset_pending discards old maps without calling either closure.
            match old.job.retire_completed_with_image_admission(
                |_| Err::<(), _>("retired Trace cannot allocate an image".into()),
                |_, ()| Err("retired Trace cannot publish an image".into()),
            ) {
                Ok(value) => changed |= value,
                Err(_) => {
                    old.job.submission_failed();
                }
            }
            if retirement_drained(
                old.job.domain.budget().is_valid(),
                old.job.pending(),
                old.job.tracer.publication_pending(),
            ) {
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
            match active
                .job
                .retire_completed_with_image_admission(&mut admit, |image, guard| {
                    image.validate_diagnostics()?;
                    freeze(image, guard)
                }) {
                Ok(value) => changed |= value,
                Err(error) => {
                    self.error = Some(error.clone());
                    self.pending_clear = true;
                    self.retire_active();
                    return Err(error);
                }
            }
            if active.data.controlled_plan().is_some() {
                match static_display::retire(active) {
                    Ok(value) => changed |= value,
                    Err(error) => {
                        self.error = Some(error.clone());
                        self.pending_clear = true;
                        self.retire_active();
                        return Err(error);
                    }
                }
            } else {
                active.publication.retire(
                    active.job.tracer.publication_pending(),
                    active
                        .job
                        .tracer
                        .presented_view()
                        .map(|view| view.host_view_tag),
                );
            }
            // A partial tile commits no whole SPP, so Core may return changed=false.
            // Its actual receipt still advances the Host once to the next finite batch.
            changed |= batch_ready_once(
                &mut active.awaiting_batch_receipt,
                active.job.pending(),
                active.job.needs_encode(),
            );
        }
        Ok(changed)
    }
    pub fn status(&self) -> TraceRecipeStatus {
        let active = self.active.as_ref().filter(|active| !active.job.cancelled);
        let presented = active.and_then(|a| {
            if a.data.controlled_plan().is_some() {
                a.static_display.presented().then(|| PresentedView {
                    size: (a.data.output().size[0], a.data.output().size[1]),
                    epoch: a.job.tracer.epoch(),
                    camera: a.job.camera,
                    settings: a.job.settings,
                    host_view_tag: a.publication.working.0,
                })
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
            target_spp: self
                .interest
                .data()
                .map_or(0, |data| data.output().samples_per_pixel),
            working_epoch: active.map(|a| a.job.tracer.epoch()),
            presented,
            presented_source: active
                .and_then(|a| a.publication.front.as_ref())
                .map(|(_, data)| data.key().clone()),
            error: self.error.clone(),
            retiring: self.retiring.is_some()
                || self.active.as_ref().is_some_and(|a| a.job.cancelled)
                || self.unwanted_pipeline_work(),
        }
    }
    fn pipeline_preparing(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            let jobs = usize::from(self.active.is_some()) + usize::from(self.retiring.is_some());
            return self.active.is_none()
                && (self
                    .pipelines
                    .pending(self.interest.generation(), self.interest.data())
                    || (self.unwanted_pipeline_work()
                        && !self.pipelines.can_start(jobs)
                        && !self
                            .pipelines
                            .ready(self.interest.generation(), self.interest.data())));
        }
        #[cfg(not(target_arch = "wasm32"))]
        false
    }
    fn pipeline_ready(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return self.active.is_none()
            && self
                .pipelines
                .ready(self.interest.generation(), self.interest.data());
        #[cfg(not(target_arch = "wasm32"))]
        false
    }
    fn unwanted_pipeline_work(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return self.pipelines.retiring.is_some()
            || self
                .pipelines
                .current
                .as_ref()
                .is_some_and(|entry| !entry.wanted);
        #[cfg(not(target_arch = "wasm32"))]
        false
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
                a.job.pending() || a.job.tracer.publication_pending() || a.static_display.pending()
            })
    }
    pub fn retained_job_count(&self) -> usize {
        let jobs = usize::from(self.active.is_some()) + usize::from(self.retiring.is_some());
        #[cfg(target_arch = "wasm32")]
        return jobs + self.pipelines.slots();
        #[cfg(not(target_arch = "wasm32"))]
        jobs
    }
    pub fn new_job_cpu_upper_bytes() -> u64 {
        // Compact4 has three scene-buffer handle records. This conservative
        // control reserve also covers bounded receipts/Arc headers, not driver RSS.
        let job = std::mem::size_of::<Active>() as u64 + 64 * 1024;
        #[cfg(target_arch = "wasm32")]
        {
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
            return job.max(preparation);
        }
        #[cfg(not(target_arch = "wasm32"))]
        job
    }
    /// Query immediately after encode, including Err after a batch was recorded.
    pub fn last_encode_had_batch(&self) -> bool {
        self.last_encoded_batch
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
        Ok(total)
    }
    pub fn needs_encode(&self) -> bool {
        self.error.is_none()
            && !self.cancelled
            && (self.pipeline_ready()
                || self.active.as_ref().is_some_and(|a| {
                    a.job.needs_encode()
                        || (a.data.controlled_plan().is_some()
                            && a.job.image.is_some()
                            && !a.static_display.presented())
                }))
    }
    pub fn has_controlled_pending_work(&self) -> bool {
        self.active.as_ref().is_some_and(|active| {
            active.data.controlled_plan().is_some()
                && (active.job.pending() || active.static_display.pending())
        })
    }
    /// Only the static CPU-image display needs fitting in the UI. Ordinary Core
    /// presentation already resolves into the viewport with its own letterbox.
    pub fn controlled_display_aspect_ratio(&self) -> Option<f32> {
        let data = self.interest.data()?;
        data.controlled_plan()?;
        Some(data.output().size[0] as f32 / data.output().size[1] as f32)
    }
    /// Host polls the submitted domain until the actual map is consumed. NoWake
    /// remains callback-free; retiring work keeps its ticket until drained.
    pub fn controlled_readback_demand(&self) -> eui_winit::FrameDemand {
        let generation = self
            .active
            .iter()
            .chain(self.retiring.iter())
            .filter(|active| active.job.pending())
            .filter_map(|active| active.controlled_readback_generation)
            .max();
        eui_winit::FrameDemand {
            gpu_readback_pending: generation.is_some(),
            gpu_readback_generation: generation.unwrap_or(0),
            ..Default::default()
        }
    }
    pub fn budget_deferred(&self) -> bool {
        self.waiting_admission
    }
    #[cfg(target_arch = "wasm32")]
    fn prepare_web_pipeline(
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
    /// Only encoding: the window Host submits the shared encoder and polls it.
    /// This method never creates a queue/device, waits, or CPU-reads pixels.
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        allowance: TraceRecipeAllowance,
    ) -> Result<TraceRecipeFrameWork, String> {
        self.encode_with_batch_cap(frame, image, bounds, allowance, u32::MAX)
    }
    /// Host fair-scheduler quantum caps one tile; the Recipe request is restored.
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
            frame.images.unregister(image);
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
            #[cfg(target_arch = "wasm32")]
            if !self.prepare_web_pipeline(frame.context.device_resources(), &data)? {
                work.waiting_admission = self.waiting_admission;
                return Ok(work);
            }
            let mut job = if let Some(plan) = data.controlled_plan() {
                plan.create_job(
                    frame.context.device_resources().clone(),
                    render::pathtrace::TraceAbi::Compact4,
                    Some(render::core::frame_resources::FrameResourceLimits {
                        cpu_prepare_bytes: 32768,
                        upload_bytes: 32768,
                    }),
                )?
            } else {
                let mut job = RenderJob::new(
                    frame.context.device_resources().clone(),
                    data.prepared().clone(),
                    data.camera(),
                    data.output().size[0],
                    data.output().size[1],
                    data.output().samples_per_pixel,
                )?;
                job.settings = data.settings();
                job.tile_pixels = data.output().batch_pixels;
                job.set_waker(self.wake.clone());
                job.tracer.set_host_view_tag(self.interest.generation());
                job
            };
            job.paused = self.paused;
            #[cfg(target_arch = "wasm32")]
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
                publication: PublicationOwners::new(self.interest.generation(), data.clone()),
                awaiting_batch_receipt: false,
                static_display: Default::default(),
                controlled_readback_generation: None,
                #[cfg(target_arch = "wasm32")]
                _pipeline_ready: pipeline_ready.owner,
                data,
            });
        }
        self.waiting_admission = false;
        let active = self.active.as_mut().unwrap();
        if allowance.encode_batch && active.job.needs_encode() {
            if batch_cap == 0 {
                return Err("Trace GPU batch quantum must be positive".into());
            }
            let encoded = if active.data.controlled_plan().is_some() {
                let limits = render::core::frame_resources::FrameResourceLimits {
                    cpu_prepare_bytes: 32768,
                    upload_bytes: 32768,
                };
                if batch_cap < active.job.tile_pixels
                    || frame.resources.stats().upload_pump_calls != 0
                    || frame.resources.cpu_prepare_remaining() < limits.cpu_prepare_bytes
                    || frame.resources.upload_remaining() < limits.upload_bytes
                {
                    work.waiting_admission = true;
                    self.waiting_admission = true;
                    return Ok(work);
                }
                let mut qualified = active.job.new_static_recipe_frame()?;
                let result = active
                    .job
                    .encode_next(frame.encoder, frame.pins, &mut qualified);
                let stats = qualified.stats();
                frame
                    .resources
                    .report_cpu_prepared(stats.cpu_prepared_bytes)
                    .map_err(|e| e.to_string())?;
                frame
                    .resources
                    .reserve_dynamic_upload(stats.dynamic_upload_reserved_bytes)
                    .map_err(|e| e.to_string())?;
                let signals = qualified.take_readback_signals();
                if !signals.is_empty() {
                    active.controlled_readback_generation = Some(
                        eui_winit::FrameDemand::allocate_readback_generation()
                            .map_err(|e| e.to_string())?,
                    );
                }
                result
            } else {
                let requested = active.job.tile_pixels;
                active.job.tile_pixels = requested.min(batch_cap);
                let result = active
                    .job
                    .encode_next(frame.encoder, frame.pins, frame.resources);
                active.job.tile_pixels = requested;
                result
            };
            if let Some(batch) = encoded? {
                self.last_encoded_batch = true;
                active.awaiting_batch_receipt = true;
                work.sampling_pixels = batch.sampling_tile().map(|tile| tile.count);
                // Successful completion implies submission happened. If the encoder
                // is discarded the captured batch is dropped and marks Abandoned.
                let host_notify = active
                    .data
                    .controlled_plan()
                    .is_some()
                    .then(|| self.wake.clone())
                    .flatten();
                frame.encoder.on_submitted_work_done(move || {
                    batch.into_completion()();
                    if let Some(notify) = host_notify {
                        notify();
                    }
                });
                work.encoded_batch = true;
            }
        } else if active.job.needs_encode() {
            self.waiting_admission = true;
            work.waiting_admission = true;
        }
        if active.data.controlled_plan().is_some() {
            let display = static_display::encode(active, frame, image, bounds, self.wake.clone())?;
            work.resolved |= display.resolved;
            work.waiting_admission |= display.waiting_admission;
            return Ok(work);
        }
        active
            .publication
            .encoded(active.job.tracer.publication_pending());
        if !active.job.tracer.has_presentation() {
            frame.images.unregister(image);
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
        let dimensions = (
            (w * factor).ceil().max(1.) as u32,
            (h * factor).ceil().max(1.) as u32,
        );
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
        active.job.tracer.encode_resolve_profile(
            frame.encoder,
            frame.pins,
            frame.resources,
            TraceResolveTarget {
                view: target.view(),
                format: target.format(),
                size: dimensions,
            },
            active.data.output().exposure_ev,
            active.data.output().display_profile,
        )?;
        work.resolved = true;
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
/// CPU-only interest reducer, independent of window/GPU readiness.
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
