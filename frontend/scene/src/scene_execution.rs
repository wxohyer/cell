//! Disposable runtime projection of one authorized Scene baseline.
//!
//! The host cancels unconfirmed interaction drafts and consumes outstanding author-command
//! receipts before Start. This service accepts no Draft, Project writer, Widget, or wall clock.
//! Resource preparation uses its own read token; Stop never cancels author commands.
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use cell_3d::{
    projection::{ProjectedComponentId, ResourceVersion, SceneProjection},
    runtime::TimeSample,
};
use cell_storage::{OperationContext, OperationPriority};
use render::three_d::OrbitCamera;
use scene_editor::SceneResourceSnapshot;
use scene_view::runtime_overrides::{RuntimeSceneState, same_frozen_scene_source};

static NEXT_RUN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneRunId(u64);
impl SceneRunId {
    /// Unique transient renderer identity, associated with the real Run/Owner by the Host.
    pub fn new() -> Result<Self, String> {
        NEXT_RUN
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map(Self)
            .map_err(|_| "场景运行身份已耗尽".into())
    }
    #[cfg(test)]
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneExecutionState {
    #[default]
    Stopped,
    Preparing,
    Running,
    Paused,
    Failed,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneAutoPlay {
    /// Preview each active Animator, without writing the author's autoplay flag.
    #[default]
    PreviewAutoPlay,
    /// Respect each Animator's authored autoplay flag.
    Authored,
}
#[derive(Clone, Debug, Default)]
pub struct SceneExecutionOptions {
    pub autoplay: SceneAutoPlay,
    /// Exact, per-instance choices. Absent entries use Animator.clips author order.
    pub clips: BTreeMap<ProjectedComponentId, ResourceVersion>,
}
#[derive(Clone)]
pub struct SceneExecutionStart {
    pub source: Arc<SceneResourceSnapshot>,
    pub observer: OrbitCamera,
    pub options: SceneExecutionOptions,
}
pub enum SceneExecutionControl {
    Start(SceneExecutionStart),
    Pause,
    Resume,
    Stop,
}
/// An independent high-priority read request. Completion must return this exact run identity.
#[derive(Clone, Debug)]
pub struct ScenePreparationTicket {
    pub run_id: SceneRunId,
    pub project: db::ProjectId,
    pub scene: db::AssetId,
    pub revision: cell_project::ProjectRevision,
    pub context: OperationContext,
}
struct Preparing {
    ticket: ScenePreparationTicket,
    start: SceneExecutionStart,
}
struct Running {
    // Initial readiness does not end the run's progressive read lifetime.
    read_cancellation: cell_storage::CancellationToken,
    state: RuntimeSceneState,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.read_cancellation.cancel();
    }
}
#[derive(Default)]
pub struct SceneExecutionSession {
    state: SceneExecutionState,
    run_id: Option<SceneRunId>,
    preparing: Option<Preparing>,
    running: Option<Running>,
    pub observer: OrbitCamera,
    diagnostics: Vec<String>,
    error: Option<String>,
}
impl SceneExecutionSession {
    pub fn state(&self) -> SceneExecutionState {
        self.state
    }
    pub fn run_id(&self) -> Option<SceneRunId> {
        self.run_id
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn source(&self) -> Option<&Arc<SceneResourceSnapshot>> {
        self.running.as_ref().map(|r| r.state.source())
    }
    pub fn projection(&self) -> Option<&SceneProjection> {
        self.running.as_ref().map(|r| r.state.projection())
    }
    pub fn sample(&self) -> Option<TimeSample> {
        self.running.as_ref().map(|r| r.state.sample())
    }
    pub fn effect_inputs(&self) -> Vec<render::effects::EffectRenderInput<'_>> {
        self.running
            .as_ref()
            .map_or_else(Vec::new, |r| r.state.effect_inputs())
    }
    /// Shared GUI/Control/CLI use case. Start returns work for the existing ProjectTaskHost.
    pub fn control(
        &mut self,
        intent: SceneExecutionControl,
    ) -> Result<Option<ScenePreparationTicket>, String> {
        match intent {
            SceneExecutionControl::Start(start) => self.start(start).map(Some),
            SceneExecutionControl::Pause => {
                if self.state != SceneExecutionState::Running {
                    return Err("场景尚未运行".into());
                }
                self.running.as_mut().unwrap().state.pause();
                self.state = SceneExecutionState::Paused;
                Ok(None)
            }
            SceneExecutionControl::Resume => {
                if self.state != SceneExecutionState::Paused {
                    return Err("场景尚未暂停".into());
                }
                self.running.as_mut().unwrap().state.resume();
                self.state = SceneExecutionState::Running;
                Ok(None)
            }
            SceneExecutionControl::Stop => {
                self.stop();
                Ok(None)
            }
        }
    }
    pub fn start(&mut self, start: SceneExecutionStart) -> Result<ScenePreparationTicket, String> {
        if !matches!(
            self.state,
            SceneExecutionState::Stopped | SceneExecutionState::Failed
        ) {
            return Err("请先终止当前场景运行".into());
        }
        let id = SceneRunId::new()?;
        let ticket = ScenePreparationTicket {
            run_id: id,
            project: start.source.project,
            scene: start.source.scene_asset,
            revision: start.source.project_revision,
            context: OperationContext::default().with_priority(OperationPriority::High),
        };
        self.error = None;
        self.diagnostics.clear();
        self.observer = start.observer;
        self.run_id = Some(ticket.run_id);
        self.preparing = Some(Preparing {
            ticket: ticket.clone(),
            start,
        });
        self.state = SceneExecutionState::Preparing;
        Ok(ticket)
    }
    /// Returns false for a cancelled/obsolete completion, including a late failure from an older Run.
    /// Current preparation failures enter Failed and release all source/payload leases.
    pub fn complete_preparation(
        &mut self,
        run_id: SceneRunId,
        result: Result<Arc<SceneResourceSnapshot>, String>,
    ) -> Result<bool, String> {
        if self.state != SceneExecutionState::Preparing || self.run_id != Some(run_id) {
            return Ok(false);
        }
        let preparing = self
            .preparing
            .take()
            .expect("Preparing owns its read ticket");
        if preparing.ticket.context.cancellation.is_cancelled() {
            self.stop();
            return Ok(false);
        }
        let build = (|| {
            let source = result?;
            if source.project_revision != preparing.ticket.revision
                || !same_frozen_scene_source(&preparing.start.source, &source)
            {
                return Err("准备期间场景或依赖已改变，请重新运行".into());
            }
            if !source.demand.covers(cell_3d::display::ResourceDemand::FULL) {
                return Err("运行画质资源尚未准备完整".into());
            }
            let state = RuntimeSceneState::new_with_options(
                source,
                preparing.start.options.clips.clone(),
                preparing.start.options.autoplay == SceneAutoPlay::PreviewAutoPlay,
            )?;
            let diagnostics = state.diagnostics().to_vec();
            Ok::<_, String>((
                Running {
                    read_cancellation: preparing.ticket.context.cancellation.clone(),
                    state,
                },
                diagnostics,
            ))
        })();
        match build {
            Ok((running, diagnostics)) => {
                self.running = Some(running);
                self.diagnostics = diagnostics;
                self.state = SceneExecutionState::Running;
                Ok(true)
            }
            Err(error) => {
                preparing.ticket.context.cancellation.cancel();
                self.state = SceneExecutionState::Failed;
                self.error = Some(error.clone());
                Err(error)
            }
        }
    }
    /// Install a newer resident payload batch from the same immutable author/dependency baseline.
    /// Late generations are harmless; foreign baselines and residency loss leave the current Run
    /// completely untouched. FX frames were already evaluated, so only their ready bindings change.
    pub fn update_resources(&mut self, source: Arc<SceneResourceSnapshot>) -> Result<bool, String> {
        let Some(running) = self.running.as_mut() else {
            return Ok(false);
        };
        running.state.update_resources(source)
    }
    /// Advance only simulation. Camera/resize/readiness redraws do not call the evaluator while paused.
    /// A failed frame preserves the last complete projection, FX frame, and logical time.
    pub fn advance(&mut self, elapsed_seconds: f64) -> Result<bool, String> {
        if self.state != SceneExecutionState::Running {
            return Ok(false);
        }
        let running = self.running.as_mut().expect("Running owns its runtime");
        running.state.advance(elapsed_seconds)
    }
    /// Caller supplies a freshly authorized source after ProjectRevision changes. An unrelated
    /// project edit may continue; source/closure changes always terminate, never silently hot reload.
    #[cfg(test)]
    pub fn reauthorize(&mut self, source: &SceneResourceSnapshot) -> bool {
        if !matches!(
            self.state,
            SceneExecutionState::Preparing
                | SceneExecutionState::Running
                | SceneExecutionState::Paused
        ) {
            return false;
        }
        let matches = self
            .running
            .as_ref()
            .map(|r| same_frozen_scene_source(r.state.source(), source))
            .or_else(|| {
                self.preparing.as_ref().map(|p| {
                    same_frozen_scene_source(&p.start.source, source)
                        && p.ticket.revision == source.project_revision
                })
            })
            .unwrap_or(false);
        if !matches {
            self.stop();
        }
        matches
    }
    pub fn stop(&mut self) {
        if let Some(pending) = self.preparing.take() {
            pending.ticket.context.cancellation.cancel();
        }
        self.running = None;
        self.run_id = None;
        self.state = SceneExecutionState::Stopped;
        self.diagnostics.clear();
        self.error = None;
    }
}
impl SceneRenderSource for SceneExecutionSession {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
        let running = self.running.as_ref()?;
        let sample = running.state.sample();
        Some(SceneRenderSnapshot {
            run: self.run_id?,
            source: running.state.source(),
            additional_sources: Vec::new(),
            projection: running.state.projection(),
            sample,
            sample_epoch: running.state.sample_epoch(),
            effect_inputs: running.state.effect_inputs(),
        })
    }
}

/// Borrow-only adapter for an application-owned state. It owns no second
/// clock, simulation, effect evaluator or author document.
pub struct RuntimeSceneRenderSource<'a> {
    pub run: SceneRunId,
    pub state: &'a RuntimeSceneState,
}
impl<'a> RuntimeSceneRenderSource<'a> {
    pub fn new(run: SceneRunId, state: &'a RuntimeSceneState) -> Self {
        Self { run, state }
    }
}
impl SceneRenderSource for RuntimeSceneRenderSource<'_> {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
        Some(SceneRenderSnapshot {
            run: self.run,
            source: self.state.source(),
            additional_sources: Vec::new(),
            projection: self.state.projection(),
            sample: self.state.sample(),
            sample_epoch: self.state.sample_epoch(),
            effect_inputs: self.state.effect_inputs(),
        })
    }
}

impl Drop for SceneExecutionSession {
    fn drop(&mut self) {
        self.stop();
    }
}
#[cfg(test)]
#[path = "scene_execution/tests.rs"]
mod tests;
