//! Disposable runtime projection of one authorized Scene baseline.
//!
//! The host cancels unconfirmed interaction drafts and consumes outstanding author-command
//! receipts before Start. This service accepts no Draft, Project writer, Widget, or wall clock.
//! Resource preparation uses its own read token; Stop never cancels author commands.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::scene_effects::{ExecutionAnimationSampling, SceneEffects};
use cell_3d::{
    asset::AssetRef,
    document::{PrefabInstanceId, SceneComponentKind, SceneDocument},
    projection::{ProjectedComponentId, ProjectedEntityId, ResourceVersion, SceneProjection},
    runtime::{PlaybackGroup, TimeSample},
};
use cell_storage::{OperationContext, OperationPriority};
use render::three_d::OrbitCamera;
use scene_editor::SceneResourceSnapshot;

static NEXT_RUN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SceneRunId(u64);
impl SceneRunId {
    pub fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SceneExecutionState {
    #[default]
    Stopped,
    Preparing,
    Running,
    Paused,
    Failed,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SceneAutoPlay {
    /// Preview each active Animator, without writing the author's autoplay flag.
    #[default]
    PreviewAutoPlay,
    /// Respect each Animator's authored autoplay flag.
    Authored,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneExecutionOptions {
    pub autoplay: SceneAutoPlay,
    /// Exact, per-instance choices. Absent entries use Animator.clips author order.
    pub clips: BTreeMap<ProjectedComponentId, ResourceVersion>,
}
#[derive(Clone)]
pub(crate) struct SceneExecutionStart {
    pub source: Arc<SceneResourceSnapshot>,
    pub observer: OrbitCamera,
    pub options: SceneExecutionOptions,
}
pub(crate) enum SceneExecutionControl {
    Start(SceneExecutionStart),
    Pause,
    Resume,
    Stop,
}
/// An independent high-priority read request. Completion must return this exact run identity.
#[derive(Clone, Debug)]
pub(crate) struct ScenePreparationTicket {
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
    source: Arc<SceneResourceSnapshot>,
    animation: ExecutionAnimationSampling,
    clock: PlaybackGroup,
    effects: SceneEffects,
    projection: SceneProjection,
}
impl Drop for Running {
    fn drop(&mut self) {
        self.read_cancellation.cancel();
    }
}
#[derive(Default)]
pub(crate) struct SceneExecutionSession {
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
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }
    pub fn frame_warning(&self) -> Option<&str> {
        self.running
            .as_ref()
            .and_then(|r| r.effects.warning.as_deref())
    }
    pub fn source(&self) -> Option<&Arc<SceneResourceSnapshot>> {
        self.running.as_ref().map(|r| &r.source)
    }
    pub fn projection(&self) -> Option<&SceneProjection> {
        self.running.as_ref().map(|r| &r.projection)
    }
    pub fn sample(&self) -> Option<TimeSample> {
        self.running.as_ref().map(|r| r.clock.sample())
    }
    pub fn effect_inputs(&self) -> Vec<render::effects::EffectRenderInput<'_>> {
        self.running
            .as_ref()
            .map_or_else(Vec::new, |r| r.effects.inputs())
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
                self.running.as_mut().unwrap().clock.playing = false;
                self.state = SceneExecutionState::Paused;
                Ok(None)
            }
            SceneExecutionControl::Resume => {
                if self.state != SceneExecutionState::Paused {
                    return Err("场景尚未暂停".into());
                }
                self.running.as_mut().unwrap().clock.playing = true;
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
        let id = NEXT_RUN
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| "场景运行身份已耗尽")?;
        let ticket = ScenePreparationTicket {
            run_id: SceneRunId(id),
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
                || !same_source(&preparing.start.source, &source)
            {
                return Err("准备期间场景或依赖已改变，请重新运行".into());
            }
            if !source.demand.covers(cell_3d::display::ResourceDemand::FULL) {
                return Err("运行画质资源尚未准备完整".into());
            }
            let (animation, diagnostics) = execution_animation(&source, &preparing.start.options)?;
            // Looping clocks are absolute. Individual Animator speeds/durations remain in the shared kernel.
            let mut clock = PlaybackGroup::new(1.).map_err(|e| e.to_string())?;
            clock.playing = true;
            let mut effects = SceneEffects::default();
            let projection = effects.sample_execution(&source, clock.sample(), true, &animation)?;
            Ok::<_, String>((
                Running {
                    read_cancellation: preparing.ticket.context.cancellation.clone(),
                    source,
                    animation,
                    clock,
                    effects,
                    projection,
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
        if !same_source(&running.source, &source) {
            return Err("运行资源不属于冻结的场景或依赖版本".into());
        }
        if source.residency_generation <= running.source.residency_generation {
            return Ok(false);
        }
        if !source.demand.covers(running.source.demand)
            || running
                .source
                .blocks
                .keys()
                .any(|blob| !source.blocks.contains_key(blob))
            || running.source.readiness.iter().any(|(version, state)| {
                matches!(state, scene_editor::SceneResourceReadiness::Ready)
                    && !source.resource_is_ready(*version)
            })
            || (running.source.readiness.is_empty()
                && source.readiness.iter().any(|(_, state)| {
                    !matches!(state, scene_editor::SceneResourceReadiness::Ready)
                }))
        {
            return Err("运行资源批次不能撤回已就绪的资源".into());
        }
        running.effects.refresh_resources(&source)?;
        running.source = source;
        Ok(true)
    }
    /// Advance only simulation. Camera/resize/readiness redraws do not call the evaluator while paused.
    /// A failed frame preserves the last complete projection, FX frame, and logical time.
    pub fn advance(&mut self, elapsed_seconds: f64) -> Result<bool, String> {
        if self.state != SceneExecutionState::Running {
            return Ok(false);
        }
        let running = self.running.as_mut().expect("Running owns its runtime");
        let mut next_clock = running.clock.clone();
        let next = next_clock
            .advance(elapsed_seconds)
            .map_err(|e| e.to_string())?;
        if next == running.clock.sample() {
            return Ok(false);
        }
        let projection =
            running
                .effects
                .sample_execution(&running.source, next, false, &running.animation)?;
        running.projection = projection;
        running.clock = next_clock;
        Ok(true)
    }
    /// Caller supplies a freshly authorized source after ProjectRevision changes. An unrelated
    /// project edit may continue; source/closure changes always terminate, never silently hot reload.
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
            .map(|r| same_source(&r.source, source))
            .or_else(|| {
                self.preparing.as_ref().map(|p| {
                    same_source(&p.start.source, source)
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
impl Drop for SceneExecutionSession {
    fn drop(&mut self) {
        self.stop();
    }
}
fn same_source(a: &SceneResourceSnapshot, b: &SceneResourceSnapshot) -> bool {
    a.project == b.project
        && a.scene_asset == b.scene_asset
        && a.author_revision == b.author_revision
        && a.scene == b.scene
        && a.current_versions == b.current_versions
        && a.resources
            .models
            .iter()
            .map(|(id, v)| (id, v.version))
            .eq(b.resources.models.iter().map(|(id, v)| (id, v.version)))
        && a.resources
            .prefabs
            .iter()
            .map(|(id, v)| (id, v.version))
            .eq(b.resources.prefabs.iter().map(|(id, v)| (id, v.version)))
        && a.effects.keys().eq(b.effects.keys())
        && a.effect_models.keys().eq(b.effect_models.keys())
        && a.animations.keys().eq(b.animations.keys())
        && a.materials.keys().eq(b.materials.keys())
        && a.textures.keys().eq(b.textures.keys())
}
fn execution_animation(
    snapshot: &SceneResourceSnapshot,
    options: &SceneExecutionOptions,
) -> Result<(ExecutionAnimationSampling, Vec<String>), String> {
    let mut sampling = ExecutionAnimationSampling::default();
    let mut diagnostics = Vec::new();
    let mut active = BTreeSet::new();
    inspect_document(
        snapshot,
        &snapshot.scene,
        None,
        options,
        &mut sampling,
        &mut diagnostics,
        &mut active,
    )?;
    for component in snapshot.scene.components.values() {
        if let SceneComponentKind::PrefabInstance {
            prefab, instance, ..
        } = &component.kind
        {
            if let Some(prefab) = snapshot.resources.prefabs.get(prefab) {
                inspect_document(
                    snapshot,
                    &prefab.document.scene,
                    Some(*instance),
                    options,
                    &mut sampling,
                    &mut diagnostics,
                    &mut active,
                )?;
            }
        }
    }
    if options.clips.keys().any(|id| !active.contains(id)) {
        return Err("指定的运行 Animator 不属于当前场景的激活实例".into());
    }
    if active.is_empty() && !snapshot.animations.is_empty() {
        diagnostics.push(
            "存在动画资源，但没有可验证的 Animator 关联；未猜测目标或同时播放所有片段".into(),
        );
    }
    Ok((sampling, diagnostics))
}
fn inspect_document(
    snapshot: &SceneResourceSnapshot,
    scene: &SceneDocument,
    instance: Option<PrefabInstanceId>,
    options: &SceneExecutionOptions,
    sampling: &mut ExecutionAnimationSampling,
    diagnostics: &mut Vec<String>,
    active: &mut BTreeSet<ProjectedComponentId>,
) -> Result<(), String> {
    for c in scene.components.values() {
        let entity = instance.map_or(ProjectedEntityId::Author(c.entity), |instance| {
            ProjectedEntityId::Prefab {
                instance,
                entity: c.entity,
            }
        });
        if !snapshot
            .projection
            .entities
            .iter()
            .any(|e| e.id == entity && e.active)
        {
            continue;
        }
        if let SceneComponentKind::Custom { type_name, .. } = &c.kind {
            return Err(format!("运行尚不支持组件 {type_name}，未执行场景"));
        }
        let SceneComponentKind::Animator {
            controller,
            clips,
            autoplay,
            speed,
        } = &c.kind
        else {
            continue;
        };
        if controller.is_some() {
            return Err("运行尚不支持 Animator Controller，未执行场景".into());
        }
        if !speed.is_finite() || *speed < 0. {
            return Err("Animator 速度无效".into());
        }
        let id = instance.map_or(ProjectedComponentId::Author(c.id), |instance| {
            ProjectedComponentId::Prefab {
                instance,
                component: c.id,
            }
        });
        active.insert(id);
        let valid = |v: ResourceVersion| {
            clips.contains(&v.asset)
                && snapshot
                    .animations
                    .get(&v)
                    .is_some_and(|a| a.clip.duration.is_finite() && a.clip.duration > 0.)
                && snapshot
                    .resolve_animator_renderer(
                        id,
                        AssetRef {
                            asset: v.asset,
                            revision: Some(v.revision),
                        },
                    )
                    .is_ok()
        };
        let selected = if let Some(&selected) = options.clips.get(&id) {
            if !valid(selected) {
                return Err("指定动画与运行 Animator/模型身份不匹配".into());
            }
            Some(selected)
        } else {
            clips
                .iter()
                .filter_map(|a| snapshot.current_versions.get(a).copied())
                .find(|v| valid(*v))
        };
        if let Some(selected) = selected {
            sampling.clips.insert(id, selected);
        } else if !clips.is_empty() {
            return Err("Animator 没有有效且唯一匹配模型的动画片段".into());
        } else {
            diagnostics.push("Animator 未指定动画片段".into());
        }
        if options.autoplay == SceneAutoPlay::Authored && !autoplay {
            sampling.held.insert(id);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "scene_execution/tests.rs"]
mod tests;
