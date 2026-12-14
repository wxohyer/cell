//! 运行时场景宿主初始化、快照供给、投影刷新、相机导航与状态变更辅助。

use super::*;

impl RuntimeSceneHost {
    pub fn new(input: Arc<PreparedRunInput>) -> Self {
        Self {
            audio: Default::default(),
            input,
            preparation_failure: None,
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
    pub fn reject_prepared_input(&mut self, reason: String) {
        self.preparation_failure = Some(reason);
    }
    pub fn frozen_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    pub fn effects_presented(&mut self, receipt: PresentationReceipt) {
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
    pub fn supply_snapshot(&mut self, prepared: PreparedSceneRuntimeInput) -> Result<()> {
        if let Some(reason) = &self.preparation_failure {
            return Err(RuntimeSceneHostError::Preparation(reason.clone()));
        }
        let asset = self
            .input
            .frozen
            .assets
            .get(&prepared.key)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if asset.source.is_none() {
            return Err(RuntimeSceneHostError::Unsupported);
        }
        let identity = prepared
            .source
            .source_identity
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        let expected_kind = match asset.kind {
            db::AssetKind::Scene => cell_resources::scene::SceneRootKind::Scene,
            db::AssetKind::Prefab => cell_resources::scene::SceneRootKind::Prefab,
            _ => return Err(RuntimeSceneHostError::Unsupported),
        };
        if prepared.source.project != self.input.frozen.project
            || prepared.source.scene_asset != prepared.key.asset
            || prepared.source.root_kind != expected_kind
            || identity.content_hash != asset.fingerprint
            || !prepared
                .source
                .demand
                .covers(cell_3d::display::ResourceDemand::FULL)
            || identity.root.is_some_and(|root| {
                root.project != prepared.source.project
                    || root.asset != prepared.key.asset
                    || prepared
                        .key
                        .pinned
                        .is_some_and(|revision| root.revision != revision)
            })
        {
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
        if prepared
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
            .any(|state| !matches!(state, cell_resources::scene::SceneResourceReadiness::Ready))
        {
            return Err(RuntimeSceneHostError::NotReady);
        }
        self.check_source_budget(&prepared)?;
        self.prepared.insert(prepared.key, Arc::new(prepared));
        Ok(())
    }
    pub(super) fn check_source_budget(&self, candidate: &PreparedSceneRuntimeInput) -> Result<()> {
        let mut budget = SourceAllocationBudget::default();
        for source in self
            .input
            .scenes
            .values()
            .chain(self.prepared.values())
            .chain(self.records.values().map(|record| &record.prepared))
        {
            budget.source(&source.source).map_err(source_budget_error)?;
        }
        budget
            .source(&candidate.source)
            .map_err(source_budget_error)?;
        Ok(())
    }
    /// External renderer pins retain their own Arc; pruning cannot invalidate
    /// an in-flight submission or a previously borrowed immutable source.
    pub(super) fn prune_prepared(&mut self) {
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
    pub fn active_scene(&self) -> Option<OwnerHandle> {
        self.active
    }
    pub(crate) fn scenes_with_ui_surfaces(&self) -> impl Iterator<Item = OwnerHandle> + '_ {
        self.records.iter().filter_map(|(owner, record)| {
            (record.mounted
                && record.children_prepared
                && record
                    .state
                    .as_ref()
                    .is_some_and(|s| !s.projection().ui_surfaces.is_empty()))
            .then_some(*owner)
        })
    }
    pub(crate) fn local_ui_surfaces(
        &self,
        owner: OwnerHandle,
    ) -> Result<&[cell_3d::projection::ProjectedUiSurface]> {
        Ok(&self.state(owner)?.projection().ui_surfaces)
    }
    pub(crate) fn surface_in_scene(
        &self,
        display_owner: OwnerHandle,
        source_owner: OwnerHandle,
        id: cell_3d::projection::ProjectedComponentId,
    ) -> Option<cell_3d::projection::ProjectedComponentId> {
        use cell_3d::projection::ProjectedComponentId;
        if display_owner == source_owner {
            return Some(id);
        }
        if self.owners.get(&source_owner)?.parent != Some(display_owner) {
            return None;
        }
        let instance = self.records.get(&source_owner)?.prefix?;
        match id {
            ProjectedComponentId::Author(component) => Some(ProjectedComponentId::Prefab {
                instance,
                component,
            }),
            _ => None,
        }
    }
    pub fn owner_asset(&self, owner: OwnerHandle) -> Result<FrozenAssetKey> {
        self.records
            .get(&owner)
            .map(|record| record.key)
            .ok_or(RuntimeSceneHostError::InvalidHandle)
    }
    pub fn render_source(&self, owner: OwnerHandle) -> Result<RuntimeSceneRenderRef<'_>> {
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
    pub(super) fn refresh_projection(&mut self) -> Result<()> {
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
            let mut fire = 0usize;
            let mut fluid = 0usize;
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
                    fluid = fluid
                        .checked_add(input.frame.fluid.len())
                        .filter(|&count| count <= render::fluid_scene::MAX_SCENE_FLUID_SYSTEMS)
                        .ok_or(RuntimeSceneHostError::Budget)?;
                    fire = fire
                        .checked_add(input.frame.fire.len())
                        .filter(|&count| count <= render::fire_scene::MAX_SCENE_FIRE_SYSTEMS)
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
    pub(super) fn application_owner(&self, mut owner: OwnerHandle) -> Result<OwnerHandle> {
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
    pub(super) fn install_service_live(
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
    pub(super) fn prefab_target(&self, scope: &InvocationScope, value: &Value) -> Result<OwnerHandle> {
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
    pub fn take_prefab_close_plans(&mut self, session: &RunSession) -> Vec<RuntimePrefabClosePlan> {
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
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }
    #[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
    pub fn defer_snapshot_for_test(&mut self, key: FrozenAssetKey) {
        self.prepared.remove(&key);
    }
    pub(super) fn diagnose(&mut self, error: String) {
        if self.diagnostics.len() == 64 {
            self.diagnostics.pop_front();
        }
        self.diagnostics.push_back(error);
    }
    pub(super) fn caller(&self, scope: &InvocationScope) -> Result<()> {
        scope.validate().map_err(runtime)?;
        let record = self.records.get(&scope.owner);
        if !self.owners.contains_key(&scope.owner)
            || record.is_some_and(|record| record.instance != Some(scope.instance))
        {
            return Err(RuntimeSceneHostError::InvalidHandle);
        }
        Ok(())
    }
    pub(super) fn resource_key(&self, resource: FrozenResourceRef) -> Result<FrozenAssetKey> {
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
    pub(super) fn object_target(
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
    pub(super) fn state(&self, owner: OwnerHandle) -> Result<&RuntimeSceneState> {
        self.records
            .get(&owner)
            .and_then(|record| record.state.as_ref())
            .ok_or(RuntimeSceneHostError::InvalidHandle)
    }
    /// Resolve direct symbolic writes before any VM invocation. Computed handles
    /// remain guarded by RuntimeSceneState's same pose-driver rule at execution.
    pub fn validate_camera_pose_drivers(&self) -> std::result::Result<(), String> {
        self.validate_camera_pose_driver(self.input.frozen.root)
    }
    pub(super) fn validate_camera_pose_driver(&self, key: FrozenAssetKey) -> std::result::Result<(), String> {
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
    pub fn camera_controller_kind(
        &self,
    ) -> Option<cell_3d::camera_controller::CameraControllerKind> {
        let owner = self.active_scene()?;
        let state = self.state(owner).ok()?;
        let camera = state.source().scene.main_camera?;
        state.camera_controller_kind(ProjectedComponentId::Author(camera))
    }
    pub fn camera_navigation(
        &mut self,
        intents: Vec<math::camera_navigation::NavigationIntent>,
    ) -> Result<()> {
        if intents.is_empty() {
            return Ok(());
        }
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
    pub fn cancel_camera_navigation(&mut self) {
        // Lifecycle cancellation must survive stale render data and also retire
        // old/candidate owners. It clears input only; pose and epoch stay intact.
        for record in self.records.values_mut() {
            if let Some(state) = record.state.as_mut() {
                state.cancel_camera_navigation();
            }
        }
    }

    pub(super) fn mutate_state(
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
    pub(super) fn mutate_state_with_error<E>(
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
    pub fn needs_frame(&self) -> bool {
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
    pub fn animations_active(&self) -> bool {
        self.needs_frame()
    }
}
