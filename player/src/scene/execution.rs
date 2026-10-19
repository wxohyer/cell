//! Read-only rendering contract for the application-owned runtime.
//!
//! Lifecycle, resource preparation and simulation belong to ApplicationRun and RuntimeSceneState.
//! Rendering receives an immutable sample and cannot advance or write author state.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use cell_3d::{projection::SceneProjection, runtime::TimeSample};
use cell_resources::scene::SceneRuntimeSnapshot as SceneResourceSnapshot;

static NEXT_RUN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneRunId(u64);
impl SceneRunId {
    /// Unique transient renderer identity, associated with the real Run/Owner by the Host.
    pub fn new() -> Result<Self, String> {
        NEXT_RUN
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map(Self)
            .map_err(|_| "场景运行身份已耗尽".into())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn value(self) -> u64 {
        self.0
    }
}

/// Immutable inputs from one committed runtime sample. This contains no writer,
/// author command port, wall clock or authority to advance the simulation.
pub struct SceneRenderSnapshot<'a> {
    pub run: SceneRunId,
    pub source: &'a Arc<SceneResourceSnapshot>,
    /// Exact frozen resource domains for dynamically composed child layers.
    pub additional_sources: Vec<&'a Arc<SceneResourceSnapshot>>,
    pub projection: &'a SceneProjection,
    pub sample: TimeSample,
    /// Includes runtime transforms/active/Animator control changes while time is paused.
    pub sample_epoch: u64,
    pub effect_inputs: Vec<render::effects::EffectRenderInput<'a>>,
}

pub trait SceneRenderSource {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>>;
}
