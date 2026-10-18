//! Run/Owner-qualified Scene and Prefab host. Frozen inputs are supplied by the
//! read-only preparation bridge; no author view, Project writer or history exists here.
use crate::{
    application_run::ApplicationHost,
    frozen_scene_input::PreparedSceneRuntimeInput,
    run_compile::{PreparedRunInput, frozen_reference},
    run_input::{FrozenAssetKey, FrozenRunAsset},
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
use scene_editor_frontend::runtime_overrides::RuntimeSceneState;
use scene_editor_frontend::scene_execution::{SceneRenderSnapshot, SceneRenderSource, SceneRunId};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::Arc,
};
#[path = "runtime_scene_host/audio.rs"]
mod audio;
mod library_animator;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuntimeSceneHostError {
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
enum Target {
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
pub(crate) struct RuntimeSceneRenderRef<'a> {
    owner: OwnerHandle,
    root: &'a SceneRecord,
    children: Vec<(OwnerHandle, &'a SceneRecord)>,
    projection: &'a cell_3d::projection::SceneProjection,
    epoch: u64,
    effect_ids: &'a BTreeMap<(OwnerHandle, u64), u64>,
}
#[derive(Clone, Debug)]
pub(crate) struct PresentationReceipt {
    owner: OwnerHandle,
    run: SceneRunId,
    epoch: u64,
    owners: Vec<OwnerHandle>,
}
impl RuntimeSceneRenderRef<'_> {
    pub(crate) fn presentation_receipt(&self) -> PresentationReceipt {
        PresentationReceipt {
            owner: self.owner,
            run: self.root.render,
            epoch: self.epoch,
            owners: std::iter::once(self.owner)
                .chain(self.children.iter().map(|(owner, _)| *owner))
                .collect(),
        }
    }
    pub(crate) fn waiting_animators(&self) -> usize {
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
pub(crate) struct ScenePreparationRequest {
    pub sequence: u64,
    pub key: FrozenAssetKey,
    pub context: OperationContext,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TaskKind {
    Load,
    Replace,
    Instantiate(OwnerHandle),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StaticPrefabChildPlan {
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
pub(crate) struct RuntimePrefabClosePlan {
    pub target: OwnerHandle,
    pub scope: InvocationScope,
    pub call: EffectCallId,
}
pub(crate) struct RuntimeInstallPlan {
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
    pub(crate) fn effect_identity(&self) -> DebugInstallIdentity {
        DebugInstallIdentity {
            scope: self.scope,
            call: self.call.clone(),
            ticket: Some(self.ticket),
        }
    }
}
impl RuntimePrefabClosePlan {
    pub(crate) fn effect_identity(&self) -> DebugInstallIdentity {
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
pub(crate) struct RuntimeSceneHost {
    audio: audio::AudioState,
    input: Arc<PreparedRunInput>,
    prepared: BTreeMap<FrozenAssetKey, Arc<PreparedSceneRuntimeInput>>,
    owners: BTreeMap<OwnerHandle, OwnerMeta>,
    records: BTreeMap<OwnerHandle, SceneRecord>,
    active: Option<OwnerHandle>,
    pending: VecDeque<Pending>,
    closing_prefabs: VecDeque<RuntimePrefabClosePlan>,
    next_sequence: u64,
    paused: bool,
    library_closing: bool,
    pub(crate) gate_effect_presentation: bool,
    debug_scope: Option<InvocationScope>,
    candidate: bool,
    diagnostics: VecDeque<String>,
    staged: BTreeMap<OwnerHandle, StagedOwner>,
    merged: BTreeMap<OwnerHandle, cell_3d::projection::SceneProjection>,
    render_epoch: u64,
    effect_ids: BTreeMap<(OwnerHandle, u64), u64>,
    next_effect_id: u64,
}
impl RuntimeSceneHost {
    pub(crate) fn new(input: Arc<PreparedRunInput>) -> Self {
        Self {
            audio: Default::default(),
            input,
            prepared: BTreeMap::new(),
            owners: BTreeMap::new(),
            records: BTreeMap::new(),
            active: None,
            pending: VecDeque::new(),
            closing_prefabs: VecDeque::new(),
            next_sequence: 0,
            paused: false,
            library_closing: false,
            gate_effect_presentation: false,
            debug_scope: None,
            candidate: false,
            diagnostics: VecDeque::new(),
            staged: BTreeMap::new(),
            merged: BTreeMap::new(),
            render_epoch: 0,
            effect_ids: BTreeMap::new(),
            next_effect_id: 0,
        }
    }
    pub(crate) fn effects_presented(&mut self, receipt: PresentationReceipt) {
        if self.active != Some(receipt.owner)
            || self.render_epoch != receipt.epoch
            || !self
                .records
                .get(&receipt.owner)
                .is_some_and(|record| record.render == receipt.run && record.mounted)
        {
            return;
        }
        for owner in receipt.owners {
            if let Some(record) = self.records.get_mut(&owner).filter(|record| record.mounted)
                && let Some(state) = &mut record.state
            {
                state.effects_presented();
            }
        }
    }
    pub(crate) fn supply_snapshot(&mut self, prepared: PreparedSceneRuntimeInput) -> Result<()> {
        let asset = self
            .input
            .frozen
            .assets
            .get(&prepared.key)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if prepared.source.project != self.input.frozen.project
            || prepared.source.project_revision != self.input.frozen.project_revision
            || prepared.source.scene_asset != prepared.key.asset
            || asset
                .author_revision
                .is_some_and(|revision| revision != prepared.source.author_revision)
            || !prepared
                .source
                .demand
                .covers(cell_3d::display::ResourceDemand::FULL)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let provenance = prepared
            .source
            .provenance
            .as_ref()
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if !matches_provenance(
            &provenance.author,
            asset,
            self.input.frozen.project_revision,
            self.input.frozen.author_cursor,
        ) || provenance.resources.iter().any(|(version, origin)| {
            prepared
                .versions
                .get(version)
                .and_then(|key| self.input.frozen.assets.get(key))
                .is_none_or(|asset| {
                    !matches_provenance(
                        origin,
                        asset,
                        self.input.frozen.project_revision,
                        self.input.frozen.author_cursor,
                    )
                })
        }) {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        if prepared
            .source
            .blocks
            .iter()
            .any(|(hash, bytes)| db::BlobId::for_bytes(bytes) != *hash)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let document = decode_scene(asset)?;
        let expected_domain = if asset.kind == db::AssetKind::Prefab {
            "cell.prefab"
        } else {
            "cell.scene"
        };
        if prepared
            .source
            .provenance
            .as_ref()
            .is_none_or(|source| source.root_domain != expected_domain)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        if document != prepared.source.scene
            || prepared
                .versions
                .values()
                .any(|key| !self.input.frozen.assets.contains_key(key))
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        if prepared
            .source
            .readiness
            .values()
            .any(|state| !matches!(state, scene_editor::SceneResourceReadiness::Ready))
        {
            return Err(RuntimeSceneHostError::NotReady);
        }
        self.check_source_budget(&prepared)?;
        self.prepared.insert(prepared.key, Arc::new(prepared));
        Ok(())
    }
    fn check_source_budget(&self, candidate: &PreparedSceneRuntimeInput) -> Result<()> {
        let mut budget = SourceAllocationBudget::default();
        for source in self
            .input
            .scenes
            .values()
            .chain(self.prepared.values())
            .chain(self.records.values().map(|record| &record.prepared))
        {
            budget.source(&source.source)?;
        }
        budget.source(&candidate.source)?;
        Ok(())
    }
    /// External renderer pins retain their own Arc; pruning cannot invalidate
    /// an in-flight submission or a previously borrowed immutable source.
    fn prune_prepared(&mut self) {
        let retained: BTreeSet<_> = self
            .records
            .values()
            .map(|record| record.prepared.key)
            .chain(self.pending.iter().map(|pending| pending.key))
            .chain(self.staged.values().map(|stage| match stage {
                StagedOwner::Static { plan, .. } => plan.key,
                StagedOwner::Dynamic { key, .. } => *key,
            }))
            .collect();
        self.prepared.retain(|key, _| retained.contains(key));
    }
    pub(crate) fn active_scene(&self) -> Option<OwnerHandle> {
        self.active
    }
    pub(crate) fn owner_asset(&self, owner: OwnerHandle) -> Result<FrozenAssetKey> {
        self.records
            .get(&owner)
            .map(|record| record.key)
            .ok_or(RuntimeSceneHostError::InvalidHandle)
    }
    pub(crate) fn render_source(&self, owner: OwnerHandle) -> Result<RuntimeSceneRenderRef<'_>> {
        let root = self
            .records
            .get(&owner)
            .filter(|record| record.mounted && record.state.is_some())
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let children = self
            .records
            .iter()
            .filter_map(|(child, record)| {
                (record.mounted
                    && self.merged.get(&owner).is_some_and(|projection|record.prefix.is_some_and(|prefix|projection.entities.iter().any(|entity|matches!(entity.id,ProjectedEntityId::Prefab {instance,..} if instance==prefix))))
                    && record.prefix.is_some()
                    && record.state.is_some()
                    && self
                        .owners
                        .get(child)
                        .is_some_and(|meta| meta.parent == Some(owner)))
                .then_some((*child, record))
            })
            .collect();
        let projection = self
            .merged
            .get(&owner)
            .unwrap_or_else(|| root.state.as_ref().unwrap().projection());
        Ok(RuntimeSceneRenderRef {
            owner,
            root,
            children,
            projection,
            epoch: self.render_epoch,
            effect_ids: &self.effect_ids,
        })
    }
    fn refresh_projection(&mut self) -> Result<()> {
        let mut merged = BTreeMap::new();
        for (owner, record) in &self.records {
            let Some(state) = record.state.as_ref().filter(|_| record.mounted) else {
                continue;
            };
            let mut projection = state.projection().clone();
            for (child, child_record) in &self.records {
                if !child_record.mounted
                    || self
                        .owners
                        .get(child)
                        .is_none_or(|meta| meta.parent != Some(*owner))
                {
                    continue;
                }
                if let (Some(prefix), Some(state)) =
                    (child_record.prefix, child_record.state.as_ref())
                {
                    append_prefab_projection(&mut projection, state.projection(), prefix)?;
                }
            }
            let limits = render::effects::EffectRenderLimits::default();
            let mut instances = 0usize;
            let mut particles = 0usize;
            let mut surfaces = 0usize;
            let mut volumes = 0usize;
            let mut volume_bytes = 0usize;
            let mut volume_ray_steps = 0usize;
            for (_, part) in self.records.iter().filter(|(part, record)| {
                record.mounted
                    && record.state.is_some()
                    && (**part == *owner
                        || self
                            .owners
                            .get(part)
                            .is_some_and(|meta| meta.parent == Some(*owner)))
            }) {
                for input in part.state.as_ref().unwrap().effect_inputs() {
                    instances = instances
                        .checked_add(1)
                        .ok_or(RuntimeSceneHostError::Budget)?;
                    particles = particles
                        .checked_add(input.frame.particles.len())
                        .ok_or(RuntimeSceneHostError::Budget)?;
                    surfaces = surfaces
                        .checked_add(input.frame.surfaces.len())
                        .ok_or(RuntimeSceneHostError::Budget)?;
                    volumes = volumes
                        .checked_add(input.frame.volumes.len())
                        .ok_or(RuntimeSceneHostError::Budget)?;
                    for volume in &input.frame.volumes {
                        volume_bytes = volume_bytes
                            .checked_add(std::mem::size_of::<cell_3d::effects::VolumeDraw>())
                            .and_then(|bytes| bytes.checked_add(volume.direct_heap_bytes()?))
                            .ok_or(RuntimeSceneHostError::Budget)?;
                        volume_ray_steps = volume_ray_steps
                            .checked_add(volume.ray_steps as usize)
                            .ok_or(RuntimeSceneHostError::Budget)?;
                    }
                }
            }
            check_effect_totals(
                instances,
                particles,
                surfaces,
                VolumeFrameUsage {
                    count: volumes,
                    bytes: volume_bytes,
                    ray_steps: volume_ray_steps,
                },
                limits,
            )?;
            merged.insert(*owner, projection);
        }
        let mut effect_ids = self.effect_ids.clone();
        let mut next_effect_id = self.next_effect_id;
        for (owner, record) in &self.records {
            if let Some(state) = record.state.as_ref().filter(|_| record.mounted) {
                for input in state.effect_inputs() {
                    allocate_effect_identity(
                        &mut effect_ids,
                        &mut next_effect_id,
                        *owner,
                        input.instance_id,
                    )?;
                }
            }
        }
        self.effect_ids = effect_ids;
        self.next_effect_id = next_effect_id;
        self.merged = merged;
        self.render_epoch = self.render_epoch.wrapping_add(1);
        Ok(())
    }
    fn application_owner(&self, mut owner: OwnerHandle) -> Result<OwnerHandle> {
        // Bounded ancestry also rejects an accidental owner cycle.
        for _ in 0..=self.owners.len() {
            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            if meta.kind == OwnerKind::Application {
                return Ok(owner);
            }
            owner = meta.parent.ok_or(RuntimeSceneHostError::InvalidHandle)?;
        }
        Err(RuntimeSceneHostError::InvalidHandle)
    }
    fn install_service_live(
        &self,
        session: &RunSession,
        kind: TaskKind,
        ticket: HostTaskHandle,
        owner: OwnerHandle,
    ) -> Result<()> {
        match kind {
            TaskKind::Load | TaskKind::Replace => {
                let observation = session.service_wait(ticket).map_err(runtime)?;
                if observation.application != owner {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                session
                    .validate_handle(RuntimeHandle::Owner(owner))
                    .map_err(runtime)?;
            }
            TaskKind::Instantiate(_) => {
                session
                    .validate_handle(RuntimeHandle::Instance(ticket.instance))
                    .map_err(runtime)?;
            }
        }
        Ok(())
    }
    fn prefab_target(&self, scope: &InvocationScope, value: &Value) -> Result<OwnerHandle> {
        let owner = match value {
            Value::Handle(RuntimeHandle::Owner(owner)) => *owner,
            Value::Handle(RuntimeHandle::Instance(instance)) => self
                .records
                .iter()
                .find(|(_, record)| record.instance == Some(*instance))
                .map(|(owner, _)| *owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?,
            _ => return Err(RuntimeSceneHostError::InvalidHandle),
        };
        let meta = self
            .owners
            .get(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if owner.run != scope.run
            || meta.kind != OwnerKind::Prefab
            || (owner != scope.owner && meta.parent != Some(scope.owner))
            || self
                .records
                .get(&owner)
                .is_none_or(|record| !record.mounted)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        Ok(owner)
    }
    pub(crate) fn take_prefab_close_plans(
        &mut self,
        session: &RunSession,
    ) -> Vec<RuntimePrefabClosePlan> {
        if session.observe().state != RunState::Running {
            return Vec::new();
        }
        self.closing_prefabs
            .drain(..)
            .filter(|plan| {
                session
                    .validate_handle(RuntimeHandle::Owner(plan.target))
                    .is_ok()
            })
            .collect()
    }
    pub(crate) fn pending_len(&self) -> usize {
        self.pending.len()
    }
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn defer_snapshot_for_test(&mut self, key: FrozenAssetKey) {
        self.prepared.remove(&key);
    }
    fn diagnose(&mut self, error: String) {
        if self.diagnostics.len() == 64 {
            self.diagnostics.pop_front();
        }
        self.diagnostics.push_back(error);
    }
    fn caller(&self, scope: &InvocationScope) -> Result<()> {
        scope.validate().map_err(runtime)?;
        let record = self.records.get(&scope.owner);
        if !self.owners.contains_key(&scope.owner)
            || record.is_some_and(|record| record.instance != Some(scope.instance))
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        Ok(())
    }
    fn resource_key(&self, resource: FrozenResourceRef) -> Result<FrozenAssetKey> {
        if !matches!(resource.kind, ResourceKind::Scene | ResourceKind::Prefab) {
            return Err(RuntimeSceneHostError::Unsupported);
        }
        self.input
            .frozen
            .assets
            .keys()
            .find(|key| {
                frozen_reference(&self.input.frozen, key.asset, key.pinned).ok() == Some(resource)
            })
            .copied()
            .ok_or(RuntimeSceneHostError::InvalidHandle)
    }
    fn object_target(
        &self,
        scope: &InvocationScope,
        value: &Value,
        kind: ObjectKind,
    ) -> Result<(OwnerHandle, Target)> {
        self.caller(scope)?;
        let Value::Handle(RuntimeHandle::Object(handle)) = value else {
            return Err(RuntimeSceneHostError::InvalidHandle);
        };
        // Private entity/Animator operations run in the receiver's invocation. Public
        // cross-owner calls are authorized by RunSession, never by this adapter.
        if handle.owner != scope.owner || handle.kind != kind {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let record = self
            .records
            .get(&handle.owner)
            .filter(|record| record.mounted)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let (actual, target) = record
            .objects
            .get(&handle.object)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if actual != handle {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        Ok((record.model_owner, *target))
    }
    fn state(&self, owner: OwnerHandle) -> Result<&RuntimeSceneState> {
        self.records
            .get(&owner)
            .and_then(|record| record.state.as_ref())
            .ok_or(RuntimeSceneHostError::InvalidHandle)
    }
    /// Resolve direct symbolic writes before any VM invocation. Computed handles
    /// remain guarded by RuntimeSceneState's same pose-driver rule at execution.
    pub(crate) fn validate_camera_pose_drivers(&self) -> std::result::Result<(), String> {
        self.validate_camera_pose_driver(self.input.frozen.root)
    }
    fn validate_camera_pose_driver(&self, key: FrozenAssetKey) -> std::result::Result<(), String> {
        let Some(prepared) = self
            .prepared
            .get(&key)
            .or_else(|| self.input.scenes.get(&key))
        else {
            return Ok(());
        };
        let scene = &prepared.source.scene;
        let Some(camera) = scene.main_camera.and_then(|id| scene.components.get(&id)) else {
            return Ok(());
        };
        let Some(entity) = scene.entities.get(&camera.entity) else {
            return Ok(());
        };
        let controlled = entity
            .components
            .iter()
            .filter_map(|id| scene.components.get(id))
            .filter_map(|component| {
                cell_3d::camera_controller::CameraControllerConfig::from_component(&component.kind)
            })
            .any(|config| config.enabled());
        if !controlled {
            return Ok(());
        }
        let (Some(program), Some(plan)) = (
            self.input.programs.get(&key),
            self.input.binding_plans.get(&key),
        ) else {
            return Ok(());
        };
        if statically_writes_camera(program, plan, camera.entity) {
            return Err(format!(
                "主相机实体 {} 同时由相机控制器与蓝图 Transform 写入驱动，请禁用其中一个驱动者",
                camera.entity
            ));
        }
        Ok(())
    }
    pub(crate) fn camera_controller_kind(
        &self,
    ) -> Option<cell_3d::camera_controller::CameraControllerKind> {
        let owner = self.active_scene()?;
        let state = self.state(owner).ok()?;
        let camera = state.source().scene.main_camera?;
        state.camera_controller_kind(ProjectedComponentId::Author(camera))
    }
    pub(crate) fn camera_navigation(
        &mut self,
        intents: Vec<math::camera_navigation::NavigationIntent>,
    ) -> Result<()> {
        let Some(owner) = self.active_scene() else {
            return Ok(());
        };
        let Some(camera) = self.state(owner)?.source().scene.main_camera else {
            return Ok(());
        };
        let paused = self.paused;
        self.mutate_state(owner, |state| {
            let mut changed = false;
            for intent in intents {
                if paused && intent != math::camera_navigation::NavigationIntent::Cancel {
                    continue;
                }
                changed |= state.camera_intent(ProjectedComponentId::Author(camera), intent)?;
            }
            Ok(changed)
        })
    }
    pub(crate) fn cancel_camera_navigation(&mut self) {
        // Lifecycle cancellation must survive stale render data and also retire
        // old/candidate owners. It clears input only; pose and epoch stay intact.
        for record in self.records.values_mut() {
            if let Some(state) = record.state.as_mut() {
                state.cancel_camera_navigation();
            }
        }
    }

    fn mutate_state(
        &mut self,
        owner: OwnerHandle,
        operation: impl FnOnce(&mut RuntimeSceneState) -> std::result::Result<bool, String>,
    ) -> Result<()> {
        self.mutate_state_with_error(
            owner,
            |state| operation(state).map_err(preparation),
            |error| error,
        )
    }
    fn mutate_state_with_error<E>(
        &mut self,
        owner: OwnerHandle,
        operation: impl FnOnce(&mut RuntimeSceneState) -> std::result::Result<bool, E>,
        host_error: impl Fn(RuntimeSceneHostError) -> E,
    ) -> std::result::Result<(), E> {
        let mut candidate = self.state(owner).map_err(&host_error)?.clone();
        if !operation(&mut candidate)? {
            return Ok(());
        }
        let previous = self
            .records
            .get_mut(&owner)
            .unwrap()
            .state
            .replace(candidate);
        if let Err(error) = self.refresh_projection() {
            self.records.get_mut(&owner).unwrap().state = previous;
            return Err(host_error(error));
        }
        Ok(())
    }
    pub(crate) fn needs_frame(&self) -> bool {
        if self.paused {
            return false;
        }
        self.records.iter().any(|(_, record)| {
            record.mounted
                && record.state.as_ref().is_some_and(|state| {
                    state.camera_navigation_active()
                        || (state.is_playing()
                            && (!state.effect_inputs().is_empty()
                                || self
                                    .records
                                    .values()
                                    .filter(|target| target.model_owner == record.model_owner)
                                    .flat_map(|target| target.targets.values())
                                    .any(|target| match target {
                                        Target::Animator(id) => {
                                            state.animator(*id).is_some_and(|animator| {
                                                animator.state()
                                                == cell_3d::runtime::AnimatorPlaybackState::Playing
                                                && animator.speed() > 0.
                                            })
                                        }
                                        _ => false,
                                    })))
                })
        })
    }
    pub(crate) fn animations_active(&self) -> bool {
        self.needs_frame()
    }
    fn source_plan(
        &self,
        key: FrozenAssetKey,
        document: &SceneDocument,
        prefix: Option<PrefabInstanceId>,
        projected: bool,
    ) -> Result<(SourceOwner, BTreeMap<LocalSource, Target>)> {
        let source = self
            .input
            .binding_plans
            .get(&key)
            .map(|plan| SourceOwner {
                project: plan.binding_owner.project,
                resource: plan.binding_owner.asset,
                definition: plan.definition_source.definition,
            })
            .or_else(|| self.input.programs.get(&key).map(|program| program.owner))
            .unwrap_or_else(|| SourceOwner {
                project: self.input.frozen.project.into_raw(),
                resource: key.asset.into_raw(),
                definition: NamespacedIdGenerator::new(key.asset.into_raw())
                    .derive("runtime/scene-static-definition"),
            });
        let entity = |id| {
            if projected {
                ProjectedEntityId::Prefab {
                    instance: prefix.unwrap(),
                    entity: id,
                }
            } else {
                ProjectedEntityId::Author(id)
            }
        };
        let component = |id| {
            if projected {
                ProjectedComponentId::Prefab {
                    instance: prefix.unwrap(),
                    component: id,
                }
            } else {
                ProjectedComponentId::Author(id)
            }
        };
        let mut targets = BTreeMap::new();
        for node in document.entities.keys() {
            targets.insert(
                LocalSource {
                    owner: source,
                    kind: ObjectKind::Entity,
                    object: node.into_raw(),
                },
                Target::Entity(entity(*node)),
            );
        }
        for node in document.components.values() {
            let (kind, target) = if matches!(node.kind, SceneComponentKind::AudioSource(_)) {
                (
                    ObjectKind::AudioSource,
                    Target::AudioSource(component(node.id)),
                )
            } else if matches!(node.kind, SceneComponentKind::Animator { .. }) {
                (ObjectKind::Animator, Target::Animator(component(node.id)))
            } else {
                (ObjectKind::Component, Target::Component(component(node.id)))
            };
            targets.insert(
                LocalSource {
                    owner: source,
                    kind,
                    object: node.id.into_raw(),
                },
                target,
            );
        }
        Ok((source, targets))
    }
    fn install_record(
        &mut self,
        owner: OwnerHandle,
        key: FrozenAssetKey,
        prepared: Arc<PreparedSceneRuntimeInput>,
        prefix: Option<PrefabInstanceId>,
        parent_model: Option<OwnerHandle>,
        document: &SceneDocument,
    ) -> Result<Vec<LocalSource>> {
        if self.records.contains_key(&owner) || self.records.len() >= 128 {
            return Err(RuntimeSceneHostError::Budget);
        }
        let (source, targets) = self.source_plan(key, document, prefix, parent_model.is_some())?;
        let state = if parent_model.is_none() {
            let mut state = RuntimeSceneState::new(prepared.source.clone()).map_err(preparation)?;
            if self.gate_effect_presentation {
                state
                    .defer_effect_animators_until_presented()
                    .map_err(preparation)?;
            }
            Some(state)
        } else {
            None
        };
        let keys = targets.keys().copied().collect();
        self.records.insert(
            owner,
            SceneRecord {
                key,
                prepared,
                source,
                model_owner: parent_model.unwrap_or(owner),
                prefix,
                state,
                render: SceneRunId::new().map_err(preparation)?,
                instance: None,
                targets,
                objects: BTreeMap::new(),
                mounted: false,
                children_prepared: parent_model.is_some(),
            },
        );
        Ok(keys)
    }
    pub(crate) fn static_child_plans(
        &self,
        parent: OwnerHandle,
    ) -> Result<Vec<StaticPrefabChildPlan>> {
        let record = self
            .records
            .get(&parent)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if record.children_prepared {
            return Ok(Vec::new());
        }
        let document = decode_scene(&self.input.frozen.assets[&record.key])?;
        let mut children = Vec::new();
        for component in document.components.values() {
            if let SceneComponentKind::PrefabInstance {
                prefab, instance, ..
            } = component.kind
            {
                let definition = record
                    .prepared
                    .source
                    .resources
                    .prefabs
                    .get(&prefab)
                    .ok_or(RuntimeSceneHostError::NotReady)?;
                if definition
                    .document
                    .scene
                    .components
                    .values()
                    .any(|component| {
                        matches!(component.kind, SceneComponentKind::PrefabInstance { .. })
                    })
                {
                    return Err(RuntimeSceneHostError::Unsupported);
                }
                let key = *record
                    .prepared
                    .versions
                    .get(&definition.version)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                children.push(StaticPrefabChildPlan { key, instance });
            }
        }
        Ok(children)
    }
    pub(crate) fn stage_static_child(
        &mut self,
        child: OwnerHandle,
        parent: OwnerHandle,
        plan: StaticPrefabChildPlan,
    ) -> Result<()> {
        if self.staged.contains_key(&child)
            || self.records.contains_key(&child)
            || child.run != parent.run
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let record = self
            .records
            .get(&parent)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if !record.mounted
            || !self
                .static_child_plans(parent)?
                .iter()
                .any(|actual| actual == &plan)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        self.staged
            .insert(child, StagedOwner::Static { parent, plan });
        Ok(())
    }
    pub(crate) fn children_ready(&mut self, parent: OwnerHandle) -> Result<()> {
        let plans = self.static_child_plans(parent)?;
        for plan in plans {
            if !self.records.iter().any(|(owner, record)| {
                self.owners
                    .get(owner)
                    .is_some_and(|meta| meta.parent == Some(parent))
                    && record.key == plan.key
                    && record.prefix == Some(plan.instance)
                    && record.mounted
            }) {
                return Err(RuntimeSceneHostError::NotReady);
            }
        }
        self.records
            .get_mut(&parent)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?
            .children_prepared = true;
        Ok(())
    }
    pub(crate) fn debug_install_ready(
        &self,
        session: &RunSession,
        identity: &DebugInstallIdentity,
    ) -> std::result::Result<bool, String> {
        if identity.scope.run != session.run_id() {
            return Err("Scene调试计划来自旧Run".into());
        }
        if let Some(pending) = self.pending.iter().find(|pending| {
            pending.scope == identity.scope
                && pending.call == identity.call
                && identity.ticket == Some(pending.ticket)
        }) {
            self.install_service_live(session, pending.kind, pending.ticket, pending.service_owner)
                .map_err(|error| error.to_string())?;
            return Ok(pending.failed.is_some()
                || pending.context.cancellation.is_cancelled()
                || self.prepared.contains_key(&pending.key));
        }
        Ok(self
            .closing_prefabs
            .iter()
            .any(|plan| plan.effect_identity() == *identity))
    }
    pub(crate) fn take_install_plans_for_debug(
        &mut self,
        session: &RunSession,
        identity: &DebugInstallIdentity,
    ) -> Vec<RuntimeInstallPlan> {
        if !session.debug_is_installing(identity) {
            return Vec::new();
        }
        let mut ready = Vec::new();
        let mut waiting = VecDeque::new();
        while let Some(pending) = self.pending.pop_front() {
            let matches = pending.scope == identity.scope
                && pending.call == identity.call
                && identity.ticket == Some(pending.ticket);
            if !matches {
                waiting.push_back(pending);
                continue;
            }
            if self
                .install_service_live(session, pending.kind, pending.ticket, pending.service_owner)
                .is_err()
            {
                pending.context.cancellation.cancel();
                continue;
            }
            let error = pending.failed.clone().or_else(|| {
                pending
                    .context
                    .cancellation
                    .is_cancelled()
                    .then(|| "navigation preparation cancelled".to_owned())
            });
            if error.is_none() && !self.prepared.contains_key(&pending.key) {
                waiting.push_back(pending);
                continue;
            }
            ready.push(RuntimeInstallPlan {
                service_owner: pending.service_owner,
                scope: pending.scope,
                call: pending.call,
                ticket: pending.ticket,
                key: pending.key,
                kind: pending.kind,
                context: pending.context,
                error,
            });
        }
        self.pending = waiting;
        ready
    }
    pub(crate) fn take_prefab_close_plans_for_debug(
        &mut self,
        session: &RunSession,
        identity: &DebugInstallIdentity,
    ) -> Vec<RuntimePrefabClosePlan> {
        if !session.debug_is_installing(identity) {
            return Vec::new();
        }
        let mut ready = Vec::new();
        let mut waiting = VecDeque::new();
        while let Some(plan) = self.closing_prefabs.pop_front() {
            if plan.effect_identity() == *identity {
                ready.push(plan);
            } else {
                waiting.push_back(plan);
            }
        }
        self.closing_prefabs = waiting;
        ready
    }
    /// Reject only the external work accepted by this actual VM effect. A
    /// caller's other application-lifetime requests keep their independent FIFO.
    pub(crate) fn cancel_debug_install(
        &mut self,
        identity: &DebugInstallIdentity,
    ) -> Vec<(TaskKind, HostTaskHandle)> {
        let mut rejected = Vec::new();
        self.pending.retain(|pending| {
            if pending.scope == identity.scope
                && pending.call == identity.call
                && identity.ticket == Some(pending.ticket)
            {
                pending.context.cancellation.cancel();
                rejected.push((pending.kind, pending.ticket));
                false
            } else {
                true
            }
        });
        self.closing_prefabs
            .retain(|plan| plan.effect_identity() != *identity);
        rejected
    }
    pub(crate) fn take_install_plans(&mut self, session: &RunSession) -> Vec<RuntimeInstallPlan> {
        if session.observe().state != RunState::Running {
            return Vec::new();
        }
        let mut result = Vec::new();
        let mut waiting = VecDeque::new();
        while let Some(pending) = self.pending.pop_front() {
            if self
                .install_service_live(session, pending.kind, pending.ticket, pending.service_owner)
                .is_err()
            {
                pending.context.cancellation.cancel();
                continue;
            }
            let terminal_error = pending.failed.clone().or_else(|| {
                pending
                    .context
                    .cancellation
                    .is_cancelled()
                    .then(|| "navigation preparation cancelled".to_string())
            });
            if let Some(error) = terminal_error {
                let _ = session;
                self.diagnose(error.clone());
                result.push(RuntimeInstallPlan {
                    service_owner: pending.service_owner,
                    scope: pending.scope,
                    call: pending.call,
                    ticket: pending.ticket,
                    key: pending.key,
                    kind: pending.kind,
                    context: pending.context,
                    error: Some(error),
                });
                continue;
            }
            if self.prepared.contains_key(&pending.key) {
                result.push(RuntimeInstallPlan {
                    service_owner: pending.service_owner,
                    scope: pending.scope,
                    call: pending.call,
                    ticket: pending.ticket,
                    key: pending.key,
                    kind: pending.kind,
                    context: pending.context,
                    error: None,
                });
            } else {
                waiting.push_back(pending)
            }
        }
        self.pending = waiting;
        result
    }
    pub(crate) fn validate_install_plan(
        &self,
        session: &RunSession,
        plan: &RuntimeInstallPlan,
    ) -> Result<()> {
        if (session.observe().state != RunState::Running
            && !session.debug_is_installing(&plan.effect_identity()))
            || (plan.context.cancellation.is_cancelled() && plan.error.is_none())
        {
            return Err(RuntimeSceneHostError::Paused);
        }
        if plan.error.is_none() && matches!(plan.kind, TaskKind::Load | TaskKind::Replace) {
            self.validate_camera_pose_driver(plan.key)
                .map_err(preparation)?;
        }
        self.install_service_live(session, plan.kind, plan.ticket, plan.service_owner)
    }
    pub(crate) fn stage_runtime_owner(
        &mut self,
        owner: OwnerHandle,
        plan: &RuntimeInstallPlan,
    ) -> Result<()> {
        if plan.error.is_some()
            || plan.context.cancellation.is_cancelled()
            || owner.run != plan.scope.run
            || !self.prepared.contains_key(&plan.key)
            || self.staged.contains_key(&owner)
            || self.records.contains_key(&owner)
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let prefix = match plan.kind {
            TaskKind::Instantiate(parent) => {
                if self
                    .records
                    .get(&parent)
                    .is_none_or(|record| !record.mounted || record.state.is_none())
                {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                Some(
                    NamespacedIdGenerator::new(owner.owner.into_raw())
                        .derive("runtime/prefab-instance"),
                )
            }
            _ => None,
        };
        self.staged.insert(
            owner,
            StagedOwner::Dynamic {
                key: plan.key,
                prefix,
            },
        );
        Ok(())
    }
    pub(crate) fn advance(&mut self, session: &RunSession, dt: f64) -> Result<bool> {
        let run_state = session.observe().state;
        self.library_closing = matches!(
            run_state,
            RunState::Stopped | RunState::Faulted | RunState::Completed
        );
        let active = run_state == RunState::Running;
        self.paused = !active;
        if !active {
            for record in self.records.values_mut() {
                if let Some(state) = record.state.as_mut() {
                    state.pause();
                }
            }
            return Ok(false);
        }
        let mut candidates = Vec::new();
        let mut changed = false;
        for (owner, record) in self.records.iter().filter(|(_, record)| record.mounted) {
            if let Some(state) = record.state.as_ref() {
                let mut candidate = state.clone();
                candidate.resume();
                changed |= candidate.advance(dt).map_err(preparation)?;
                candidates.push((*owner, candidate));
            }
        }
        if !changed {
            return Ok(false);
        }
        let previous = candidates
            .into_iter()
            .map(|(owner, state)| {
                (
                    owner,
                    self.records.get_mut(&owner).unwrap().state.replace(state),
                )
            })
            .collect::<Vec<_>>();
        if let Err(error) = self.refresh_projection() {
            for (owner, state) in previous {
                self.records.get_mut(&owner).unwrap().state = state;
            }
            return Err(error);
        }
        Ok(true)
    }
    pub(crate) fn take_preparation_requests(&mut self) -> Vec<ScenePreparationRequest> {
        self.pending
            .iter_mut()
            .filter_map(|pending| {
                if pending.requested
                    || self.prepared.contains_key(&pending.key)
                    || pending.failed.is_some()
                {
                    return None;
                }
                pending.requested = true;
                Some(ScenePreparationRequest {
                    sequence: pending.sequence,
                    key: pending.key,
                    context: pending.context.clone(),
                })
            })
            .collect()
    }
    pub(crate) fn deliver_preparation(
        &mut self,
        sequence: u64,
        result: std::result::Result<PreparedSceneRuntimeInput, String>,
    ) -> Result<bool> {
        let Some(pending) = self
            .pending
            .iter()
            .find(|pending| pending.sequence == sequence)
        else {
            return Ok(false);
        };
        if pending.context.cancellation.is_cancelled() {
            return Ok(false);
        }
        let key = pending.key;
        let outcome = match result {
            Ok(prepared) if prepared.key == key => self
                .supply_snapshot(prepared)
                .map_err(|error| error.to_string()),
            Ok(_) => Err(RuntimeSceneHostError::InvalidHandle.to_string()),
            Err(error) => Err(error),
        };
        if let Err(error) = outcome {
            self.pending
                .iter_mut()
                .find(|pending| pending.sequence == sequence)
                .unwrap()
                .failed = Some(error);
        }
        Ok(true)
    }
}
impl ApplicationHost<crate::run_input::FrozenRunAsset> for RuntimeSceneHost {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> std::result::Result<Vec<LocalSource>, String> {
        (|| -> Result<_> {
            let meta = self
                .owners
                .get(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            if !matches!(meta.kind, OwnerKind::Scene | OwnerKind::Prefab)
                || !matches!(asset.kind, db::AssetKind::Scene | db::AssetKind::Prefab)
            {
                return Err(RuntimeSceneHostError::Unsupported);
            }
            if self
                .input
                .frozen
                .assets
                .get(&asset.key)
                .is_none_or(|frozen| {
                    frozen.fingerprint != asset.fingerprint || frozen.bytes != asset.bytes
                })
            {
                return Err(RuntimeSceneHostError::InvalidHandle);
            }
            let document = decode_scene(asset)?;
            match self.staged.remove(&owner) {
                Some(StagedOwner::Static { parent, plan }) => {
                    if plan.key != asset.key {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    let prepared = self
                        .records
                        .get(&parent)
                        .ok_or(RuntimeSceneHostError::InvalidHandle)?
                        .prepared
                        .clone();
                    let definition = prepared
                        .source
                        .resources
                        .prefabs
                        .get(&asset.key.asset)
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    if definition.document.scene != document {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    self.install_record(
                        owner,
                        asset.key,
                        prepared,
                        Some(plan.instance),
                        Some(parent),
                        &document,
                    )
                }
                Some(StagedOwner::Dynamic { key, prefix }) => {
                    if key != asset.key {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    let prepared = self
                        .prepared
                        .get(&key)
                        .cloned()
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    self.install_record(owner, key, prepared, prefix, None, &document)
                }
                None => {
                    let prepared = self
                        .prepared
                        .get(&asset.key)
                        .cloned()
                        .ok_or(RuntimeSceneHostError::NotReady)?;
                    self.install_record(owner, asset.key, prepared, None, None, &document)
                }
            }
        })()
        .map_err(|error| error.to_string())
    }
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> std::result::Result<Vec<OwnerLocalSource>, String> {
        let plan = self
            .input
            .binding_plans
            .get(&asset.key)
            .ok_or("Scene正式绑定计划缺失")?;
        if plan.binding_owner != site
            || site.project != self.input.frozen.project.into_raw()
            || site.asset != asset.key.asset.into_raw()
        {
            return Err("Scene宿主绑定来源不匹配".into());
        }
        let document = decode_scene(asset).map_err(|error| error.to_string())?;
        if document
            .attachment
            .as_ref()
            .map(|attachment| attachment.slot_id)
            != Some(site.slot)
        {
            return Err("Scene宿主绑定Slot与冻结作者资源不匹配".into());
        }
        let sources = self.prepare_asset(owner, asset)?;
        Ok(sources
            .into_iter()
            .map(|source| OwnerLocalSource {
                owner: site,
                kind: source.kind,
                object: source.object,
            })
            .collect())
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        let record = self.records.get(&owner).ok_or("Scene宿主记录不存在")?;
        let site = self
            .input
            .binding_plans
            .get(&record.key)
            .ok_or("Scene正式绑定计划缺失")?
            .binding_owner;
        let mut bound_objects = Vec::new();
        for (source, object) in objects {
            if source.owner != site {
                return Err("Scene局部对象位点不匹配".into());
            }
            let actual = record
                .targets
                .keys()
                .find(|actual| actual.kind == source.kind && actual.object == source.object)
                .ok_or("Scene真实目标未准备")?;
            bound_objects.push((*actual, *object));
        }
        self.bind_objects(owner, &bound_objects)
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> std::result::Result<(), String> {
        (|| -> Result<()> {
            let record = self
                .records
                .get_mut(&owner)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?;
            let mut mapped = BTreeMap::new();
            for (source, object) in objects {
                let target = *record
                    .targets
                    .get(source)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                if source.owner != record.source
                    || object.owner != owner
                    || object.kind != source.kind
                    || mapped.insert(object.object, (*object, target)).is_some()
                {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
            }
            if mapped.len() != record.targets.len() {
                return Err(RuntimeSceneHostError::InvalidHandle);
            }
            record.objects = mapped;
            Ok(())
        })()
        .map_err(|error| error.to_string())
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> std::result::Result<(), String> {
        if instance.is_some_and(|instance| instance.owner != owner) {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        self.records
            .get_mut(&owner)
            .ok_or_else(|| RuntimeSceneHostError::InvalidHandle.to_string())?
            .instance = instance;
        Ok(())
    }
}
impl HostDispatcher for RuntimeSceneHost {
    fn authorize_library_call(
        &self,
        scope: &InvocationScope,
        binding: &blueprint::CompiledLibraryCall,
    ) -> std::result::Result<(), blueprint::LibraryCallError> {
        self.caller(scope).map_err(|e| {
            blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Permission,
                "cell.library.scope",
                e.to_string(),
            )
        })?;
        crate::builtin_function_libraries::authorize(&self.input.library_catalog, binding)
    }
    fn library_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &blueprint::CompiledLibraryCall,
        arguments: blueprint::NamedValues,
        _policy: cell_runtime::LibraryHostPolicy,
    ) -> std::result::Result<blueprint::NamedValues, blueprint::LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if call.invocation != scope.invocation {
            return Err(blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Protocol,
                "cell.library.scope",
                "library effect identity differs from caller",
            ));
        }
        crate::builtin_function_libraries::invoke(&self.input.library_catalog, binding, arguments)
    }

    fn debug_step_enter(&mut self, scope: &InvocationScope) -> std::result::Result<(), String> {
        if self.debug_scope.is_some() {
            return Err("重复Scene调试步作用域".into());
        }
        self.caller(scope).map_err(|error| error.to_string())?;
        self.debug_scope = Some(*scope);
        Ok(())
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        if self.debug_scope == Some(*scope) {
            self.debug_scope = None;
        }
    }
    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> std::result::Result<Option<DebugInstallIdentity>, String> {
        if let Some(pending) = self
            .pending
            .iter()
            .find(|pending| pending.scope == *scope && pending.call == *call)
        {
            return Ok(Some(DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: Some(pending.ticket),
            }));
        }
        Ok(self
            .closing_prefabs
            .iter()
            .find(|plan| plan.scope == *scope && plan.call == *call)
            .map(RuntimePrefabClosePlan::effect_identity))
    }

    fn safe_point_required(&self) -> bool {
        !self.pending.is_empty() || !self.closing_prefabs.is_empty()
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        matches!(
            operation,
            HostOperation::SceneLoad
                | HostOperation::SceneReplace
                | HostOperation::SceneInstantiatePrefab
                | HostOperation::SceneDestroyPrefab
                | HostOperation::SceneGetTransform
                | HostOperation::SceneGetPrefabInstance
                | HostOperation::SceneSetTransform
                | HostOperation::SceneSetActive
                | HostOperation::AnimatorGetPhase
                | HostOperation::AnimatorPlay
                | HostOperation::AnimatorPause
                | HostOperation::AnimatorResume
                | HostOperation::AnimatorStop
                | HostOperation::AnimatorSeek
                | HostOperation::AnimatorSetSpeed
                | HostOperation::AnimatorSetLoop
                | HostOperation::AudioPlay
                | HostOperation::AudioPlayOneShot
                | HostOperation::AudioPause
                | HostOperation::AudioResume
                | HostOperation::AudioStop
                | HostOperation::AudioSeek
                | HostOperation::AudioGetPosition
                | HostOperation::AudioSetVolume
                | HostOperation::AudioSetPitch
                | HostOperation::AudioFade
                | HostOperation::AudioIsPlaying
                | HostOperation::RuntimeLog
        )
        .then(|| {
            builtin_operation_specs()
                .into_iter()
                .find(|spec| spec.operation == operation)
        })
        .flatten()
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> std::result::Result<(), String> {
        if self.owners.contains_key(&owner) || parent.is_some_and(|parent| parent.run != owner.run)
        {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        self.owners.insert(owner, OwnerMeta { kind, parent });
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
        let meta = self
            .owners
            .get(&owner)
            .ok_or_else(|| RuntimeSceneHostError::InvalidHandle.to_string())?;
        if !matches!(meta.kind, OwnerKind::Scene | OwnerKind::Prefab) {
            return Ok(());
        }
        let record = self
            .records
            .get_mut(&owner)
            .ok_or_else(|| RuntimeSceneHostError::NotReady.to_string())?;
        if record.mounted || record.objects.len() != record.targets.len() {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        let render_root = meta.kind == OwnerKind::Scene
            || (meta.kind == OwnerKind::Prefab
                && self.input.trial_graph.is_some()
                && record.key == self.input.frozen.root
                && meta.parent.is_some_and(|parent| {
                    self.owners
                        .get(&parent)
                        .is_some_and(|owner| owner.kind == OwnerKind::Application)
                }));
        if render_root && self.active.is_some() && !self.candidate {
            return Err("SceneHost.SceneAlreadyMounted".into());
        }
        record.mounted = true;
        if render_root && !self.candidate {
            self.active = Some(owner)
        }
        self.refresh_projection()
            .map_err(|error| error.to_string())?;
        self.install_owner_audio(owner).map_err(|e| e.to_string())?;
        if !self.candidate {
            self.activate_owner_audio(owner);
        }
        Ok(())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.retire_owner_audio(owner);
        if let Some(record) = self.records.get(&owner)
            && record.state.is_none()
            && let Some(prefix) = record.prefix
        {
            let model = record.model_owner;
            if let Err(error) = self.mutate_state(model, |state| state.retire_prefab(prefix)) {
                self.diagnose(error.to_string());
            }
        }
        self.closing_prefabs.retain(|plan| plan.target != owner);
        self.records.remove(&owner);
        self.merged.remove(&owner);
        self.effect_ids
            .retain(|(identity, _), _| *identity != owner);
        self.owners.remove(&owner);
        self.staged.remove(&owner);
        if self.active == Some(owner) {
            self.active = None;
        }
        if let Err(error) = self.refresh_projection() {
            self.diagnose(error.to_string());
        }
        self.pending.retain(|pending| {
            let remove = pending.service_owner == owner
                || matches!(pending.kind,TaskKind::Instantiate(parent) if parent==owner);
            if remove {
                pending.context.cancellation.cancel();
            }
            !remove
        });
        self.prune_prepared();
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        _: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<_> {
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            if matches!(
                operation,
                HostOperation::AudioIsPlaying | HostOperation::AudioGetPosition
            ) {
                return self.audio_query(scope, operation, &args);
            }
            if operation == HostOperation::AnimatorGetPhase {
                let (model, target) =
                    self.object_target(scope, &args["target"], ObjectKind::Animator)?;
                let Target::Animator(id) = target else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let animator = self
                    .state(model)?
                    .animator(id)
                    .ok_or(RuntimeSceneHostError::NotReady)?;
                let sample = animator.sample();
                return Ok(BTreeMap::from([
                    ("seconds".into(), Value::Float(sample.seconds)),
                    (
                        "phase".into(),
                        Value::Float(if animator.duration() > 0. {
                            sample.seconds / animator.duration()
                        } else {
                            0.
                        }),
                    ),
                    ("cycles".into(), Value::Int(sample.cycles)),
                ]));
            }
            if operation == HostOperation::SceneGetPrefabInstance {
                let (_, target) =
                    self.object_target(scope, &args["target"], ObjectKind::Component)?;
                let Target::Component(ProjectedComponentId::Author(component)) = target else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let record = self
                    .records
                    .get(&scope.owner)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                let stored = record
                    .prepared
                    .source
                    .scene
                    .components
                    .get(&component)
                    .ok_or(RuntimeSceneHostError::InvalidHandle)?;
                let SceneComponentKind::PrefabInstance {
                    prefab, instance, ..
                } = stored.kind
                else {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                };
                let mut children = self.records.iter().filter(|(owner, child)| {
                    child.mounted
                        && child.children_prepared
                        && child.prefix == Some(instance)
                        && child.key.asset == prefab
                        && self
                            .owners
                            .get(owner)
                            .is_some_and(|meta| meta.parent == Some(scope.owner))
                });
                let child = *children.next().ok_or(RuntimeSceneHostError::NotReady)?.0;
                if children.next().is_some() {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                return Ok(BTreeMap::from([(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(child)),
                )]));
            }
            if operation != HostOperation::SceneGetTransform {
                return Err(RuntimeSceneHostError::Unsupported);
            }
            let (model, target) = self.object_target(scope, &args["target"], ObjectKind::Entity)?;
            let Target::Entity(entity) = target else {
                return Err(RuntimeSceneHostError::InvalidHandle);
            };
            let transform = self
                .state(model)?
                .get_transform(entity)
                .map_err(preparation)?;
            let radians = math::core::quaternion_to_euler_xyz_f64(transform.rotation)
                .ok_or(RuntimeSceneHostError::InvalidValue)?;
            Ok(BTreeMap::from([
                ("translation".into(), Value::Vector(transform.translation)),
                (
                    "rotation_euler_degrees".into(),
                    Value::Vector(radians.map(f64::to_degrees)),
                ),
                ("scale".into(), Value::Vector(transform.scale)),
            ]))
        })()
        .map_err(|error| error.to_string())
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostValues, String> {
        (|| -> Result<_> {
            if self.paused && self.debug_scope != Some(*scope) {
                return Err(RuntimeSceneHostError::Paused);
            }
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            if operation == HostOperation::RuntimeLog {
                self.caller(scope)?;
                self.diagnose(format!("{:?}", args["value"]));
                return Ok(BTreeMap::new());
            }
            if operation == HostOperation::SceneDestroyPrefab {
                self.caller(scope)?;
                let target = self.prefab_target(scope, &args["target"])?;
                if !self
                    .closing_prefabs
                    .iter()
                    .any(|plan| plan.target == target)
                {
                    self.closing_prefabs.push_back(RuntimePrefabClosePlan {
                        target,
                        scope: *scope,
                        call: call.clone(),
                    });
                }
                return Ok(BTreeMap::new());
            }
            if matches!(
                operation,
                HostOperation::AudioPlay
                    | HostOperation::AudioPlayOneShot
                    | HostOperation::AudioPause
                    | HostOperation::AudioResume
                    | HostOperation::AudioStop
                    | HostOperation::AudioSeek
                    | HostOperation::AudioSetVolume
                    | HostOperation::AudioSetPitch
                    | HostOperation::AudioFade
            ) {
                return self.audio_command(scope, operation, &args);
            }
            let kind = if matches!(
                operation,
                HostOperation::SceneSetTransform | HostOperation::SceneSetActive
            ) {
                ObjectKind::Entity
            } else {
                ObjectKind::Animator
            };
            let (model, target) = self.object_target(scope, &args["target"], kind)?;
            match (operation, target) {
                (HostOperation::SceneSetTransform, Target::Entity(entity)) => {
                    let translation = vector(&args["translation"])?;
                    let degrees = vector(&args["rotation_euler_degrees"])?;
                    let scale = vector(&args["scale"])?;
                    let rotation =
                        math::core::quaternion_from_euler_xyz_f64(degrees.map(f64::to_radians))
                            .ok_or(RuntimeSceneHostError::InvalidValue)?;
                    let transform = SceneTransform {
                        translation,
                        rotation,
                        scale,
                    };
                    transform.validate().map_err(preparation)?;
                    self.mutate_state(model, |state| state.set_transform(entity, transform))?;
                }
                (HostOperation::SceneSetActive, Target::Entity(entity)) => {
                    let Value::Bool(active) = args["value"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    self.mutate_state(model, |state| state.set_active(entity, active))?;
                }
                (HostOperation::AnimatorPlay, Target::Animator(animator)) => {
                    let Value::Name(ref name) = args["clip"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    let clip = self.resolve_clip(scope.owner, model, animator, name)?;
                    self.mutate_state(model, |state| state.animator_play(animator, clip, 0.))?;
                }
                (HostOperation::AnimatorPause, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_pause(animator))?;
                }
                (HostOperation::AnimatorResume, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_resume(animator))?;
                }
                (HostOperation::AnimatorStop, Target::Animator(animator)) => {
                    self.mutate_state(model, |state| state.animator_stop(animator))?;
                }
                (HostOperation::AnimatorSeek, Target::Animator(animator)) => {
                    let time = number(&args["time"])?;
                    self.mutate_state(model, |state| state.animator_seek(animator, time))?;
                }
                (HostOperation::AnimatorSetSpeed, Target::Animator(animator)) => {
                    let value = number(&args["value"])?;
                    self.mutate_state(model, |state| state.animator_set_speed(animator, value))?;
                }
                (HostOperation::AnimatorSetLoop, Target::Animator(animator)) => {
                    let Value::Bool(value) = args["value"] else {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    };
                    self.mutate_state(model, |state| state.animator_set_loop(animator, value))?;
                }
                _ => return Err(RuntimeSceneHostError::Unsupported),
            }
            Ok(BTreeMap::new())
        })()
        .map_err(|error| error.to_string())
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> std::result::Result<HostTaskHandle, String> {
        (|| -> Result<_> {
            if self.paused && self.debug_scope != Some(*scope) {
                return Err(RuntimeSceneHostError::Paused);
            }
            self.caller(scope)?;
            let spec = self
                .operation_spec(operation)
                .ok_or(RuntimeSceneHostError::Unsupported)?;
            check_args(&spec, &args)?;
            let Value::Resource(resource) = args["resource"] else {
                return Err(RuntimeSceneHostError::InvalidValue);
            };
            let key = self.resource_key(resource)?;
            let kind = match operation {
                HostOperation::SceneLoad if resource.kind == ResourceKind::Scene => {
                    if self.active.is_some() {
                        return Err(RuntimeSceneHostError::InvalidValue);
                    }
                    TaskKind::Load
                }
                HostOperation::SceneReplace if resource.kind == ResourceKind::Scene => {
                    TaskKind::Replace
                }
                HostOperation::SceneInstantiatePrefab if resource.kind == ResourceKind::Prefab => {
                    let parent = owner_value(&args["scene"])?;
                    if parent.run != scope.run
                        || self
                            .records
                            .get(&parent)
                            .is_none_or(|record| !record.mounted || record.state.is_none())
                    {
                        return Err(RuntimeSceneHostError::InvalidHandle);
                    }
                    TaskKind::Instantiate(parent)
                }
                _ => return Err(RuntimeSceneHostError::Unsupported),
            };
            if self.pending.len() >= 64 {
                return Err(RuntimeSceneHostError::Budget);
            }
            self.next_sequence = self
                .next_sequence
                .checked_add(1)
                .ok_or(RuntimeSceneHostError::Budget)?;
            let ticket = HostTaskHandle {
                instance: scope.instance,
                task: SystemIdGenerator.generate(),
                generation: 1,
            };
            let service_owner = match kind {
                TaskKind::Load | TaskKind::Replace => self.application_owner(scope.owner)?,
                TaskKind::Instantiate(_) => scope.owner,
            };
            self.pending.push_back(Pending {
                sequence: self.next_sequence,
                service_owner,
                scope: *scope,
                call: call.clone(),
                ticket,
                key,
                kind,
                context: OperationContext::default(),
                requested: false,
                failed: None,
            });
            Ok(ticket)
        })()
        .map_err(|error| error.to_string())
    }
    fn task_lifetime(&self, scope: &InvocationScope, operation: HostOperation) -> HostTaskLifetime {
        if matches!(
            operation,
            HostOperation::SceneLoad | HostOperation::SceneReplace
        ) && let Ok(owner) = self.application_owner(scope.owner)
        {
            return HostTaskLifetime::Application(owner);
        }
        HostTaskLifetime::Invocation
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: CancelDisposition,
    ) {
        if disposition == CancelDisposition::CancelWork {
            self.cancel_task(scope, ticket);
        }
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.pending.retain(|pending| {
            if pending.ticket == ticket && pending.scope == *scope {
                pending.context.cancellation.cancel();
                false
            } else {
                true
            }
        });
    }
}
impl RuntimeSceneHost {
    fn resolve_clip(
        &self,
        owner: OwnerHandle,
        model: OwnerHandle,
        animator: ProjectedComponentId,
        name: &str,
    ) -> Result<ResourceVersion> {
        let record = self
            .records
            .get(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let local = record
            .targets
            .iter()
            .find_map(|(source, target)| {
                (*target == Target::Animator(animator)).then_some(source.object)
            })
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let document = if record.state.is_none() {
            &record
                .prepared
                .source
                .resources
                .prefabs
                .get(&record.key.asset)
                .ok_or(RuntimeSceneHostError::InvalidHandle)?
                .document
                .scene
        } else {
            &record.prepared.source.scene
        };
        let component = document
            .components
            .get(&SceneComponentId::from_raw(local))
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let SceneComponentKind::Animator { clips, .. } = &component.kind else {
            return Err(RuntimeSceneHostError::InvalidHandle);
        };
        let source = self.state(model)?.source();
        let candidates = source
            .animations
            .iter()
            .filter(|(version, asset)| {
                clips.contains(&version.asset)
                    && asset.clip.name == name
                    && source.current_versions.get(&version.asset) == Some(*version)
            })
            .map(|(version, _)| *version)
            .collect::<Vec<_>>();
        if candidates.len() != 1 {
            return Err(RuntimeSceneHostError::InvalidValue);
        }
        Ok(candidates[0])
    }
    /// Called by the Composite only after candidate owners and children are fully
    /// installed. Replacement cleanup belongs to that same Composite safe point.
    pub(crate) fn commit_install(
        &mut self,
        plan: &RuntimeInstallPlan,
        owner: OwnerHandle,
    ) -> Result<HostValues> {
        if plan.context.cancellation.is_cancelled() || plan.error.is_some() {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        let record = self
            .records
            .get(&owner)
            .filter(|record| record.mounted && record.children_prepared && record.key == plan.key)
            .ok_or(RuntimeSceneHostError::NotReady)?;
        match plan.kind {
            TaskKind::Load | TaskKind::Replace => {
                self.active = Some(owner);
                self.activate_audio_tree(owner);
                Ok(BTreeMap::from([(
                    "scene".into(),
                    Value::Handle(RuntimeHandle::Owner(owner)),
                )]))
            }
            TaskKind::Instantiate(parent) => {
                if self
                    .owners
                    .get(&owner)
                    .is_none_or(|meta| meta.parent != Some(parent))
                    || record.prefix.is_none()
                {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                self.activate_audio_tree(owner);
                Ok(BTreeMap::from([(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(owner)),
                )]))
            }
        }
    }
    pub(crate) fn set_installing_candidate(&mut self, value: bool) {
        self.candidate = value;
    }
    pub(crate) fn synchronize_gate(&mut self, state: RunState) {
        self.library_closing = matches!(
            state,
            RunState::Stopped | RunState::Faulted | RunState::Completed
        );
        self.paused = state != RunState::Running;
        if let Some(engine) = self.audio.device.borrow_mut().existing() {
            engine.set_run_paused(self.paused);
        }
        for record in self.records.values_mut() {
            if let Some(model) = record.state.as_mut() {
                if self.paused {
                    model.pause()
                } else {
                    model.resume()
                }
            }
        }
    }
}
fn decode_scene(asset: &FrozenRunAsset) -> Result<SceneDocument> {
    match asset.kind {
        db::AssetKind::Scene => scene_editor::SceneProjectAdapter::new()
            .decode(&asset.bytes)
            .map_err(preparation),
        db::AssetKind::Prefab => scene_editor::PrefabProjectAdapter::new()
            .decode(&asset.bytes)
            .map(|document| document.scene)
            .map_err(preparation),
        _ => Err(RuntimeSceneHostError::Unsupported),
    }
}
fn vector(value: &Value) -> Result<[f64; 3]> {
    match value {
        Value::Vector(value) if value.iter().all(|value| value.is_finite()) => Ok(*value),
        _ => Err(RuntimeSceneHostError::InvalidValue),
    }
}
fn number(value: &Value) -> Result<f64> {
    value
        .as_f64()
        .filter(|value| value.is_finite())
        .ok_or(RuntimeSceneHostError::InvalidValue)
}
fn owner_value(value: &Value) -> Result<OwnerHandle> {
    match value {
        Value::Handle(RuntimeHandle::Owner(owner)) => Ok(*owner),
        _ => Err(RuntimeSceneHostError::InvalidHandle),
    }
}
fn check_args(spec: &HostOperationSpec, args: &HostValues) -> Result<()> {
    if args.len() != spec.inputs.len() {
        return Err(RuntimeSceneHostError::InvalidValue);
    }
    for parameter in &spec.inputs {
        let value = args
            .get(&parameter.name)
            .ok_or(RuntimeSceneHostError::InvalidValue)?;
        if !parameter.ty.can_cast_from(&value.value_type())
            || matches!(parameter.ty, ValueType::Handle) && !matches!(value, Value::Handle(_))
            || matches!(parameter.ty, ValueType::Resource) && !matches!(value, Value::Resource(_))
        {
            return Err(RuntimeSceneHostError::InvalidValue);
        }
    }
    Ok(())
}

/// A view-only namespace transform. The immutable authored Scene/Prefab body and
/// its root-only local_to_entity mapping are never extended or serialized.
fn append_prefab_projection(
    output: &mut cell_3d::projection::SceneProjection,
    source: &cell_3d::projection::SceneProjection,
    instance: PrefabInstanceId,
) -> Result<()> {
    let mut candidate = output.clone();
    append_prefab_projection_candidate(&mut candidate, source, instance)?;
    *output = candidate;
    Ok(())
}

fn append_prefab_projection_candidate(
    output: &mut cell_3d::projection::SceneProjection,
    source: &cell_3d::projection::SceneProjection,
    instance: PrefabInstanceId,
) -> Result<()> {
    use cell_3d::projection::*;
    if output.lights.len()
        + output.area_lights.len()
        + source.lights.len()
        + source.area_lights.len()
        > cell_3d::light::MAX_PUNCTUAL_LIGHTS
        || output.area_lights.len() + source.area_lights.len() > cell_3d::light::MAX_AREA_LIGHTS
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    let entity = |id| match id {
        ProjectedEntityId::Author(entity) => Ok(ProjectedEntityId::Prefab { instance, entity }),
        _ => Err(RuntimeSceneHostError::Unsupported),
    };
    let component = |id| match id {
        ProjectedComponentId::Author(component) => Ok(ProjectedComponentId::Prefab {
            instance,
            component,
        }),
        _ => Err(RuntimeSceneHostError::Unsupported),
    };
    for node in &source.entities {
        let mut node = node.clone();
        node.id = entity(node.id)?;
        node.parent = node.parent.map(entity).transpose()?;
        output.entities.push(node);
    }
    for draw in &source.draws {
        let mut draw = draw.clone();
        draw.id.component = component(draw.id.component)?;
        draw.entity = entity(draw.entity)?;
        if let Some(section) = &mut draw.section_plane {
            section.owner = entity(section.owner)?;
        }
        output.draws.push(draw);
    }
    for line in &source.lines {
        let mut line = line.clone();
        line.id.component = component(line.id.component)?;
        line.entity = entity(line.entity)?;
        output.lines.push(line);
    }
    for (key, value) in &source.generated {
        if output
            .generated
            .get(key)
            .is_some_and(|existing| existing.as_ref() != value.as_ref())
        {
            return Err(RuntimeSceneHostError::InvalidValue);
        }
        output.generated.insert(key.clone(), value.clone());
    }
    for cloud in &source.gaussians {
        let mut cloud = cloud.clone();
        cloud.entity = entity(cloud.entity)?;
        cloud.component = component(cloud.component)?;
        output.gaussians.push(cloud);
    }
    for light in &source.lights {
        let mut light = light.clone();
        light.id = match light.id {
            ProjectedLightId::Author(id) => ProjectedLightId::Author(component(id)?),
            ProjectedLightId::AreaSample {
                component: id,
                index,
            } => ProjectedLightId::AreaSample {
                component: component(id)?,
                index,
            },
            ProjectedLightId::Effect {
                component: id,
                layer,
            } => ProjectedLightId::Effect {
                component: component(id)?,
                layer,
            },
            ProjectedLightId::Model {
                component: id,
                model,
                node,
                light,
            } => ProjectedLightId::Model {
                component: component(id)?,
                model,
                node,
                light,
            },
        };
        output.lights.push(light);
    }
    for area in &source.area_lights {
        let mut area = area.clone();
        area.entity = entity(area.entity)?;
        area.component = component(area.component)?;
        output.area_lights.push(area);
    }
    for camera in &source.cameras {
        let mut camera = camera.clone();
        camera.entity = entity(camera.entity)?;
        camera.component = component(camera.component)?;
        output.cameras.push(camera);
    }
    output.bounds = match (output.bounds, source.bounds) {
        (None, other) => other,
        (other, None) => other,
        (Some(a), Some(b)) => Some(WorldBounds {
            min: std::array::from_fn(|i| a.min[i].min(b.min[i])),
            max: std::array::from_fn(|i| a.max[i].max(b.max[i])),
        }),
    };
    output.unique_primitives = output
        .draws
        .iter()
        .map(|draw| draw.geometry.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    output.model_nodes = output
        .model_nodes
        .checked_add(source.model_nodes)
        .ok_or(RuntimeSceneHostError::Budget)?;
    let limits = ProjectionLimits::default();
    if output.entities.len() > limits.max_expanded_entities
        || output.draws.len() > limits.max_draws
        || output.model_nodes > limits.max_model_nodes
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    let generated_components = output
        .draws
        .iter()
        .filter(|draw| matches!(draw.geometry, GeometrySourceKey::Generated(_)))
        .count()
        .checked_add(output.lines.len())
        .ok_or(RuntimeSceneHostError::Budget)?;
    let generated_bytes = output.generated.values().try_fold(0u64, |sum, geometry| {
        sum.checked_add(geometry.resident_bytes())
            .ok_or(RuntimeSceneHostError::Budget)
    })?;
    let line_segments = output.lines.iter().try_fold(0usize, |sum, line| {
        let Some(cell_3d::parametric::GeneratedCurve::Line(data)) =
            output.generated.get(&line.geometry).map(AsRef::as_ref)
        else {
            return Err(RuntimeSceneHostError::InvalidValue);
        };
        sum.checked_add(
            data.points()
                .len()
                .saturating_sub(usize::from(!data.closed())),
        )
        .ok_or(RuntimeSceneHostError::Budget)
    })?;
    if generated_components > 256 || generated_bytes > 128 * 1024 * 1024 || line_segments > 262_144
    {
        return Err(RuntimeSceneHostError::Budget);
    }
    Ok(())
}

fn matches_provenance(
    origin: &scene_editor::SceneSourceProvenance,
    asset: &FrozenRunAsset,
    project_revision: cell_project::ProjectRevision,
    cursor: Option<cell_project::ProjectEditCursor>,
) -> bool {
    match origin {
        scene_editor::SceneSourceProvenance::Author {
            project_revision: actual,
            document_revision,
            fingerprint,
            dirty,
            saved_revision,
            author_cursor,
        } => {
            asset.author_revision == Some(*document_revision)
                && *actual == project_revision
                && *fingerprint == asset.fingerprint
                && *dirty == asset.dirty
                && *saved_revision == asset.saved_revision
                && *author_cursor == cursor
        }
        scene_editor::SceneSourceProvenance::Published {
            revision,
            content_hash,
        } => {
            asset.author_revision.is_none()
                && asset.key.pinned.or(asset.saved_revision) == Some(*revision)
                && asset.fingerprint == *content_hash
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_scene_host/tests.rs"]
mod tests;

#[derive(Clone, Copy, Default)]
struct VolumeFrameUsage {
    count: usize,
    bytes: usize,
    ray_steps: usize,
}

fn check_effect_totals(
    instances: usize,
    particles: usize,
    surfaces: usize,
    volumes: VolumeFrameUsage,
    limits: render::effects::EffectRenderLimits,
) -> Result<()> {
    let frame_bytes = particles
        .checked_mul(std::mem::size_of::<cell_3d::effects::ParticleDraw>())
        .and_then(|bytes| {
            surfaces
                .checked_mul(std::mem::size_of::<cell_3d::effects::SurfaceDraw>())
                .and_then(|other| bytes.checked_add(other))
        })
        .and_then(|bytes| bytes.checked_add(volumes.bytes))
        .ok_or(RuntimeSceneHostError::Budget)?;
    if instances > limits.max_instances
        || particles > limits.max_particles
        || surfaces > limits.max_surfaces
        || volumes.count > limits.max_volumes
        || volumes.ray_steps > limits.max_volume_ray_steps as usize
        || frame_bytes as u64 > limits.max_frame_bytes
    {
        Err(RuntimeSceneHostError::Budget)
    } else {
        Ok(())
    }
}
fn allocate_effect_identity(
    ids: &mut BTreeMap<(OwnerHandle, u64), u64>,
    next: &mut u64,
    owner: OwnerHandle,
    local: u64,
) -> Result<u64> {
    if let Some(id) = ids.get(&(owner, local)) {
        return Ok(*id);
    }
    *next = next.checked_add(1).ok_or(RuntimeSceneHostError::Budget)?;
    ids.insert((owner, local), *next);
    Ok(*next)
}

/// Addresses identify genuine allocation sharing. Equal hashes in independent
/// allocations are charged independently, including decoded CPU payloads.
#[derive(Default)]
struct SourceAllocationBudget {
    sources: BTreeSet<usize>,
    allocations: BTreeSet<usize>,
    bytes: u64,
}
impl SourceAllocationBudget {
    const MAX_BYTES: u64 = 512 * 1024 * 1024;
    const MAX_SOURCES: usize = 256;
    fn charge(&mut self, bytes: u64) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or(RuntimeSceneHostError::Budget)?;
        if self.bytes > Self::MAX_BYTES {
            return Err(RuntimeSceneHostError::Budget);
        }
        Ok(())
    }
    fn allocation(&mut self, address: usize, bytes: u64) -> Result<()> {
        if self.allocations.insert(address) {
            self.charge(bytes)?;
        }
        Ok(())
    }
    fn descriptor<T: serde::Serialize>(&mut self, address: usize, value: &T) -> Result<()> {
        // Conservative allowance for descriptor strings, maps, and vectors,
        // separate from exact raw and sealed decoded payload lengths.
        let len = serde_json::to_vec(value).map_err(preparation)?.len() as u64;
        let bytes = len
            .checked_mul(4)
            .and_then(|n| n.checked_add(std::mem::size_of::<T>() as u64))
            .ok_or(RuntimeSceneHostError::Budget)?;
        self.allocation(address, bytes)
    }
    fn vector<T>(&mut self, value: &Vec<T>) -> Result<()> {
        if value.capacity() == 0 {
            return Ok(());
        }
        let bytes = (value.capacity() as u64)
            .checked_mul(std::mem::size_of::<T>() as u64)
            .ok_or(RuntimeSceneHostError::Budget)?;
        self.allocation(value.as_ptr() as usize, bytes)
    }
    fn source(&mut self, source: &Arc<scene_editor::SceneResourceSnapshot>) -> Result<()> {
        if !self.sources.insert(Arc::as_ptr(source) as usize) {
            return Ok(());
        }
        if self.sources.len() > Self::MAX_SOURCES {
            return Err(RuntimeSceneHostError::Budget);
        }
        self.descriptor(Arc::as_ptr(source) as usize, &source.scene)?;
        let slots = [
            source.resources.prefabs.len(),
            source.resources.models.len(),
            source.resources.gaussians.len(),
            source.projection.generated.len(),
            source.effects.len(),
            source.effect_models.len(),
            source.materials.len(),
            source.textures.len(),
            source.animations.len(),
            source.gaussians.len(),
            source.blocks.len(),
            source.current_versions.len(),
            source.readiness.len(),
            source
                .provenance
                .as_ref()
                .map_or(0, |proof| proof.resources.len()),
        ]
        .into_iter()
        .try_fold(0u64, |sum, count| sum.checked_add(count as u64))
        .ok_or(RuntimeSceneHostError::Budget)?;
        self.charge(
            slots
                .checked_mul(256)
                .and_then(|n| {
                    n.checked_add(std::mem::size_of::<scene_editor::SceneResourceSnapshot>() as u64)
                })
                .ok_or(RuntimeSceneHostError::Budget)?,
        )?;
        self.vector(&source.projection.entities)?;
        self.vector(&source.projection.draws)?;
        self.vector(&source.projection.lines)?;
        self.vector(&source.projection.gaussians)?;
        self.vector(&source.projection.lights)?;
        for entity in &source.projection.entities {
            if entity.name.capacity() > 0 {
                self.allocation(entity.name.as_ptr() as usize, entity.name.capacity() as u64)?;
            }
        }
        for draw in &source.projection.draws {
            if let Some(palette) = &draw.skin_palette {
                self.vector(palette)?;
            }
        }
        for (key, geometry) in &source.projection.generated {
            self.allocation(Arc::as_ptr(geometry) as usize, geometry.resident_bytes())?;
            if let Some(sealed) = source.prepared.generated(key) {
                self.allocation(Arc::as_ptr(&sealed) as usize, sealed.retained_bytes())?;
            }
        }
        for bytes in source.blocks.values() {
            self.allocation(bytes.as_ptr() as usize, bytes.len() as u64)?;
        }
        for value in source.resources.prefabs.values() {
            self.descriptor(Arc::as_ptr(value) as usize, &value.document)?;
        }
        for value in source.resources.models.values() {
            self.descriptor(Arc::as_ptr(value) as usize, &value.document)?;
            for primitive in value
                .document
                .meshes
                .iter()
                .flat_map(|mesh| &mesh.primitives)
            {
                let key = cell_3d::projection::PrimitiveKey {
                    model: value.version,
                    primitive: primitive.id.clone(),
                };
                if let Some(decoded) = source.prepared.primitive(&key, &value.document) {
                    self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
                }
            }
        }
        for (version, value) in &source.effect_models {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
            for primitive in value.meshes.iter().flat_map(|mesh| &mesh.primitives) {
                let key = cell_3d::projection::PrimitiveKey {
                    model: *version,
                    primitive: primitive.id.clone(),
                };
                if let Some(decoded) = source.prepared.primitive(&key, value) {
                    self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
                }
            }
        }
        for value in source.effects.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for value in source.materials.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for (version, value) in &source.textures {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
            if let Some(decoded) = source.prepared.mips(*version, value) {
                self.allocation(Arc::as_ptr(&decoded) as usize, decoded.retained_bytes())?;
            }
        }
        for value in source.animations.values() {
            self.descriptor(Arc::as_ptr(value) as usize, value.as_ref())?;
        }
        for value in source.gaussians.values() {
            self.allocation(Arc::as_ptr(value) as usize, value.retained_bytes())?;
        }
        Ok(())
    }
}

fn statically_writes_camera(
    program: &CompiledProgram,
    plan: &InstanceBindingPlan,
    entity: SceneEntityId,
) -> bool {
    program.graphs.values().any(|graph|graph.nodes.values().any(|node| {
        if !matches!(node.kind,NodeKind::HostCommand{operation:HostOperation::SceneSetTransform,..}) {return false;}
        let Some((source,_))=node.inputs.get("entity") else {return false;};
        let Some(source)=graph.nodes.get(source) else {return false;};
        let binding=match source.kind {
            NodeKind::GetBinding{binding,..}=>Some(binding),
            NodeKind::GetVariable{variable,..}=>plan.variable_bindings.get(&variable).copied(),
            _=>None,
        };
        matches!(binding.and_then(|id|plan.bindings.get(&id)),Some(ResolvedBinding::Local(local)) if local.kind==ObjectKind::Entity && local.object==entity.into_raw() && local.owner==plan.binding_owner)
    }))
}
