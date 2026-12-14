//! Camera-independent fixed-step water with per-view, depth-writing surfaces.
//! Work prepared for a dropped frame never replaces the accepted CPU state.
mod fields;
mod gpu;
mod quality;
pub use fields::{ShallowWaterField, WaterColumn};
mod simulation;

use crate::{
    RenderContext,
    core::{
        frame_resources::FrameResourceBudget,
        resource_budget::{ConsumerLease, FramePins},
    },
    effects::EffectRenderInput,
    three_d::{StaticCamera, StaticSceneView},
};
use cell_3d::asset::LocalId;
pub(crate) use gpu::PreparedFluid;
use simulation::{Batch, Pool};
use std::sync::{Arc, Mutex};

pub const MAX_SCENE_FLUID_SYSTEMS: usize = cell_3d::effects::MAX_FLUID_SYSTEMS;

/// Share only between cameras of the same playback. A receipt from either eye
/// accepts the candidate once. Separate playback sessions need distinct clocks.
#[derive(Clone, Default)]
pub struct FluidClock(Arc<Mutex<Pool>>);

#[derive(Default)]
pub struct SceneFluidRenderer {
    clock: FluidClock,
    ticket: Option<Arc<()>>,
    encoded: bool,
    more: bool,
    warning: Option<String>,
}

impl SceneFluidRenderer {
    pub fn with_clock(clock: FluidClock) -> Self {
        Self {
            clock,
            ..Self::default()
        }
    }
    pub fn clock(&self) -> FluidClock {
        self.clock.clone()
    }
    pub fn set_clock(&mut self, clock: FluidClock) {
        if !Arc::ptr_eq(&self.clock.0, &clock.0) {
            *self = Self::with_clock(clock);
        }
    }
    pub fn pending(&self) -> bool {
        self.more
    }
    /// Includes a staged removal of the last layer, even with no draw calls.
    pub fn awaiting_present(&self) -> bool {
        self.encoded
    }
    pub fn needs_redraw(&self) -> bool {
        self.encoded && self.more
    }
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    pub fn diagnostics(&self, instance: u64, system: &LocalId) -> Option<String> {
        let pool = self.clock.0.lock().ok()?;
        let l = pool
            .accepted
            .iter()
            .find(|l| l.instance == instance && l.draw.system == *system)?;
        let stats = l.sim.stats();
        let notice = self
            .warning()
            .map_or(String::new(), |text| format!(" · {text}"));
        Some(format!(
            "{}²  ·  {}/{} 步  ·  {:.2} m³  ·  {:.2} m/s  ·  示踪 {}{notice}",
            l.sim.n(),
            stats.step,
            l.target(),
            stats.volume,
            stats.max_speed,
            l.draw.definition.tracer_count
        ))
    }

    /// Called before the normal StaticSceneRenderer encode. None defers this
    /// frame without spending its remaining budget or advancing a solver.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        context: &RenderContext<'_>,
        inputs: &[EffectRenderInput<'_>],
        camera: StaticCamera,
        view: &mut StaticSceneView,
        resources: &mut FrameResourceBudget,
        pins: &mut FramePins,
        consumer: &ConsumerLease,
    ) -> Result<Option<bool>, String> {
        self.encoded = false;
        self.ticket = None;
        view.fluid = None;
        if inputs.iter().all(|i| i.frame.fluid.is_empty()) {
            let mut pool = self.clock.0.lock().map_err(|e| e.to_string())?;
            // Retiring the last visible layer is also subject to presentation.
            // A cancelled hide followed by a retry must preserve the prior step.
            if pool.accepted.is_empty() {
                *pool = Pool::default();
            } else {
                self.ticket = Some(pool.stage(&[])?.ticket.clone());
            }
            self.more = false;
            self.warning = None;
            return Ok(Some(false));
        }
        if view.owner_consumer() != consumer.id() {
            return Err("水面资源所属视图不匹配".into());
        }
        let mut replacements = Default::default();
        let mut requests = simulation::requests(inputs)?;
        let limits = quality::Limits::for_view(view.fluid_quality(), cfg!(target_arch = "wasm32"));
        let reduced = limits.apply(&mut requests, &mut replacements);
        let bytes = gpu::estimate(&requests);
        if bytes > resources.limits().upload_bytes || bytes > resources.limits().cpu_prepare_bytes {
            return Err("水面网格超过整帧预算".into());
        }
        if bytes > resources.upload_remaining() || bytes > resources.cpu_prepare_remaining() {
            return Ok(None);
        }
        resources
            .reserve_dynamic_upload(bytes)
            .map_err(|e| e.to_string())?;
        resources
            .report_cpu_prepared(bytes)
            .map_err(|e| e.to_string())?;
        let mut pool = self.clock.0.lock().map_err(|e| e.to_string())?;
        let Batch { ticket, layers } = pool.stage(&requests)?;
        let prepared = PreparedFluid::new(context, consumer, pins, camera, layers)?;
        let warning = layers
            .iter()
            .find_map(|l| l.error.map(|e| e.to_string()))
            .or_else(|| reduced.map(str::to_owned));
        if warning != self.warning
            && let Some(text) = &warning
        {
            log::warn!("{text}");
        }
        self.warning = warning;
        self.more = layers
            .iter()
            .any(|l| l.error.is_none() && l.sim.stats().step < l.target());
        self.ticket = Some(ticket.clone());
        view.fluid = Some(prepared);
        Ok(Some(true))
    }

    pub fn mark_encoded(&mut self, success: bool) {
        self.encoded = success && self.ticket.is_some();
    }
    pub fn presented(&mut self) {
        if std::mem::take(&mut self.encoded)
            && let Some(ticket) = self.ticket.take()
            && let Ok(mut pool) = self.clock.0.lock()
        {
            pool.accept(&ticket);
        }
    }
}

#[cfg(test)]
mod tests;
