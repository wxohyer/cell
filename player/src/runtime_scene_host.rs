//! 运行时场景宿主门面：定义错误类型、场景记录、安装计划与宿主状态，并聚合生命周期、安装推进、宿主 trait 与投影辅助子模块。

//! Run/Owner-qualified Scene and Prefab host. Frozen inputs are supplied by the
//! read-only preparation bridge; no author view, Project writer or history exists here.
use crate::scene::execution::{SceneRenderSnapshot, SceneRenderSource, SceneRunId};
use crate::scene::runtime_overrides::RuntimeSceneState;
use crate::{
    ApplicationHost,
    prepared::{
        FrozenAssetKey, PlayerRunAsset as FrozenRunAsset, PreparedPlayerInput as PreparedRunInput,
        PreparedSceneRuntimeInput, RuntimeEntryPolicy, frozen_reference,
    },
};
use blueprint::*;
use cell_3d::{
    document::*,
    projection::{ProjectedComponentId, ProjectedEntityId, ResourceVersion},
};
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_runtime::{
    CancelDisposition, HostDispatcher, HostTaskLifetime, OwnerKind, RunSession, RunState,
};
use cell_storage::OperationContext;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::Arc,
};
#[path = "runtime_scene_host/audio.rs"]
mod audio;
mod library_animator;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeSceneHostError {
    Unsupported,
    InvalidHandle,
    InvalidValue,
    NotReady,
    Budget,
    Paused,
    Preparation(String),
    Runtime(String),
}
impl fmt::Display for RuntimeSceneHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SceneHost.{self:?}")
    }
}
type Result<T> = std::result::Result<T, RuntimeSceneHostError>;
fn runtime(error: impl fmt::Display) -> RuntimeSceneHostError {
    RuntimeSceneHostError::Runtime(error.to_string())
}
fn preparation(error: impl fmt::Display) -> RuntimeSceneHostError {
    RuntimeSceneHostError::Preparation(error.to_string())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Entity(ProjectedEntityId),
    AudioSource(ProjectedComponentId),
    Animator(ProjectedComponentId),
    Component(ProjectedComponentId),
}
struct OwnerMeta {
    kind: OwnerKind,
    parent: Option<OwnerHandle>,
}
struct SceneRecord {
    key: FrozenAssetKey,
    prepared: Arc<PreparedSceneRuntimeInput>,
    source: SourceOwner,
    /// Static Prefab owners borrow the one parent Scene state; dynamic Prefabs own a state.
    model_owner: OwnerHandle,
    prefix: Option<PrefabInstanceId>,
    state: Option<RuntimeSceneState>,
    render: SceneRunId,
    instance: Option<InstanceHandle>,
    targets: BTreeMap<LocalSource, Target>,
    objects: BTreeMap<cell_id::CellId, (RuntimeObjectHandle, Target)>,
    mounted: bool,
    children_prepared: bool,
}
impl SceneRenderSource for SceneRecord {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
        let state = self.state.as_ref()?;
        Some(SceneRenderSnapshot {
            run: self.render,
            source: state.source(),
            additional_sources: Vec::new(),
            projection: state.projection(),
            sample: state.sample(),
            sample_epoch: state.sample_epoch(),
            effect_inputs: state.effect_inputs(),
        })
    }
}
pub struct RuntimeSceneRenderRef<'a> {
    owner: OwnerHandle,
    root: &'a SceneRecord,
    children: Vec<(OwnerHandle, &'a SceneRecord)>,
    projection: &'a cell_3d::projection::SceneProjection,
    epoch: u64,
    effect_ids: &'a BTreeMap<(OwnerHandle, u64), u64>,
}
#[derive(Clone, Debug)]
pub struct PresentationReceipt {
    owner: OwnerHandle,
    run: SceneRunId,
    epoch: u64,
    owners: Vec<OwnerHandle>,
}
impl RuntimeSceneRenderRef<'_> {
    pub fn presentation_receipt(&self) -> PresentationReceipt {
        PresentationReceipt {
            owner: self.owner,
            run: self.root.render,
            epoch: self.epoch,
            owners: std::iter::once(self.owner)
                .chain(self.children.iter().map(|(owner, _)| *owner))
                .collect(),
        }
    }
    pub fn waiting_animators(&self) -> usize {
        std::iter::once(self.root)
            .chain(self.children.iter().map(|(_, record)| *record))
            .filter_map(|record| record.state.as_ref())
            .map(RuntimeSceneState::waiting_presentation_animators)
            .sum()
    }
}
impl SceneRenderSource for RuntimeSceneRenderRef<'_> {
    fn render_snapshot(&self) -> Option<SceneRenderSnapshot<'_>> {
        let state = self.root.state.as_ref()?;
        let mut effects = Vec::new();
        for (owner, record) in std::iter::once((self.owner, self.root)).chain(
            self.children
                .iter()
                .map(|(owner, record)| (*owner, *record)),
        ) {
            for mut input in record.state.as_ref()?.effect_inputs() {
                input.instance_id = *self.effect_ids.get(&(owner, input.instance_id))?;
                effects.push(input);
            }
        }
        Some(SceneRenderSnapshot {
            run: self.root.render,
            source: state.source(),
            additional_sources: self
                .children
                .iter()
                .filter_map(|(_, child)| child.state.as_ref().map(|state| state.source()))
                .collect(),
            projection: self.projection,
            sample: state.sample(),
            sample_epoch: self.epoch,
            effect_inputs: effects,
        })
    }
}

#[derive(Clone)]
pub struct ScenePreparationRequest {
    pub sequence: u64,
    pub key: FrozenAssetKey,
    pub context: OperationContext,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Load,
    Replace,
    Instantiate(OwnerHandle),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaticPrefabChildPlan {
    pub key: FrozenAssetKey,
    pub instance: PrefabInstanceId,
}
enum StagedOwner {
    Static {
        parent: OwnerHandle,
        plan: StaticPrefabChildPlan,
    },
    Dynamic {
        key: FrozenAssetKey,
        prefix: Option<PrefabInstanceId>,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimePrefabClosePlan {
    pub target: OwnerHandle,
    pub scope: InvocationScope,
    pub call: EffectCallId,
}
pub struct RuntimeInstallPlan {
    /// Work belongs to this live owner; scope is only the original return address.
    pub service_owner: OwnerHandle,
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub ticket: HostTaskHandle,
    pub key: FrozenAssetKey,
    pub kind: TaskKind,
    pub context: OperationContext,
    pub error: Option<String>,
}
impl RuntimeInstallPlan {
    pub fn effect_identity(&self) -> DebugInstallIdentity {
        DebugInstallIdentity {
            scope: self.scope,
            call: self.call.clone(),
            ticket: Some(self.ticket),
        }
    }
}
impl RuntimePrefabClosePlan {
    pub fn effect_identity(&self) -> DebugInstallIdentity {
        DebugInstallIdentity {
            scope: self.scope,
            call: self.call.clone(),
            ticket: None,
        }
    }
}
struct Pending {
    sequence: u64,
    service_owner: OwnerHandle,
    scope: InvocationScope,
    call: EffectCallId,
    ticket: HostTaskHandle,
    key: FrozenAssetKey,
    kind: TaskKind,
    context: OperationContext,
    requested: bool,
    failed: Option<String>,
}
pub struct RuntimeSceneHost {
    audio: audio::AudioState,
    input: Arc<PreparedRunInput>,
    preparation_failure: Option<String>,
    prepared: BTreeMap<FrozenAssetKey, Arc<PreparedSceneRuntimeInput>>,
    owners: BTreeMap<OwnerHandle, OwnerMeta>,
    records: BTreeMap<OwnerHandle, SceneRecord>,
    active: Option<OwnerHandle>,
    pending: VecDeque<Pending>,
    closing_prefabs: VecDeque<RuntimePrefabClosePlan>,
    next_sequence: u64,
    paused: bool,
    library_closing: bool,
    pub gate_effect_presentation: bool,
    debug_scope: Option<InvocationScope>,
    candidate: bool,
    diagnostics: VecDeque<String>,
    staged: BTreeMap<OwnerHandle, StagedOwner>,
    merged: BTreeMap<OwnerHandle, cell_3d::projection::SceneProjection>,
    render_epoch: u64,
    effect_ids: BTreeMap<(OwnerHandle, u64), u64>,
    next_effect_id: u64,
}

mod host_traits;
mod install_and_advance;
mod projection_helpers;
mod scene_lifecycle;

use cell_resources::scene_budget::SceneSourceBudget as SourceAllocationBudget;
use projection_helpers::{
    VolumeFrameUsage, allocate_effect_identity, append_prefab_projection, check_args,
    check_effect_totals, number, owner_value, source_budget_error, statically_writes_camera,
    vector,
};

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

#[cfg(test)]
mod first_presentation_tests;
