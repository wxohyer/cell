//! 运行时预制体/场景安装计划、静态子节点暂存、帧推进、动画片段解析与场景解码。

use super::*;

impl RuntimeSceneHost {
    pub(super) fn source_plan(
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
    pub(super) fn install_record(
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
    /// Distinct mounted owners even when several components share one frozen
    /// asset. Only autonomous clocks can safely run forward-only birth history.
    pub(crate) fn effect_child_plans(
        &mut self,
        owner: OwnerHandle,
    ) -> Result<
        Vec<(
            OwnerHandle,
            ProjectedComponentId,
            ResourceVersion,
            FrozenAssetKey,
        )>,
    > {
        let record = self
            .records
            .get(&owner)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if record.children_prepared || self.input.effects.is_empty() {
            return Ok(Vec::new());
        }
        let prepared = record.prepared.clone();
        let instances = cell_resources::scene_effects::SceneEffectView::new(&prepared.source)
            .effect_instances()
            .map_err(preparation)?;
        let mut plans = Vec::new();
        for instance in instances {
            let Some(&key) = prepared.versions.get(&instance.effect) else {
                if self
                    .input
                    .programs
                    .keys()
                    .any(|k| k.asset == instance.effect.asset)
                {
                    return Err(RuntimeSceneHostError::InvalidHandle);
                }
                continue;
            };
            if !self.input.programs.contains_key(&key) {
                continue;
            }
            if key.asset != instance.effect.asset
                || key
                    .pinned
                    .is_some_and(|rev| rev != instance.effect.revision)
                || !self.input.effects.contains_key(&key)
            {
                return Err(RuntimeSceneHostError::InvalidHandle);
            }
            if instance.animator.is_some() || instance.binding.phase_offset_ticks != 0 {
                self.diagnose(format!(
                    "特效 {:?} 使用机械时钟或相位偏移，保留原采样，不运行自主蓝图",
                    instance.component
                ));
                continue;
            }
            let parent = match instance.component {
                ProjectedComponentId::Author(_) => owner,
                ProjectedComponentId::Prefab { instance, .. } => self
                    .records
                    .iter()
                    .find(|(_, child)| {
                        child.model_owner == owner
                            && child.prefix == Some(instance)
                            && child.mounted
                    })
                    .map(|(id, _)| *id)
                    .ok_or(RuntimeSceneHostError::NotReady)?,
            };
            plans.push((parent, instance.component, instance.effect, key));
        }
        Ok(plans)
    }

    pub(crate) fn apply_effect_controls(
        &mut self,
        owner: OwnerHandle,
        updates: crate::runtime_effect_host::SceneControlBatch,
    ) -> Result<()> {
        if !self.records.contains_key(&owner) && updates.values().all(Option::is_none) {
            return Ok(());
        }
        self.mutate_state(owner, |state| state.set_effect_controls(updates))
    }

    pub fn static_child_plans(&self, parent: OwnerHandle) -> Result<Vec<StaticPrefabChildPlan>> {
        let record = self
            .records
            .get(&parent)
            .ok_or(RuntimeSceneHostError::InvalidHandle)?;
        if record.children_prepared {
            return Ok(Vec::new());
        }
        let document = self.decode_scene(&self.input.frozen.assets[&record.key])?;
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
    pub fn stage_static_child(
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
    pub fn children_ready(&mut self, parent: OwnerHandle) -> Result<()> {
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
    pub fn debug_install_ready(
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
    pub fn take_install_plans_for_debug(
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
    pub fn take_prefab_close_plans_for_debug(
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
    pub fn cancel_debug_install(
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
    pub fn take_install_plans(&mut self, session: &RunSession) -> Vec<RuntimeInstallPlan> {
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
    pub fn validate_install_plan(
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
    pub fn stage_runtime_owner(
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
    pub fn advance(&mut self, session: &RunSession, dt: f64) -> Result<bool> {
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
        // A service turn must not clone mounted scenes. Its candidate would
        // advance by zero, return false, and be discarded without publication.
        if dt == 0. {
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
    pub fn take_preparation_requests(&mut self) -> Vec<ScenePreparationRequest> {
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
    pub fn deliver_preparation(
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

impl RuntimeSceneHost {
    pub(super) fn resolve_clip(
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
    pub fn commit_install(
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
    pub fn set_installing_candidate(&mut self, value: bool) {
        self.candidate = value;
    }
    pub fn synchronize_gate(&mut self, state: RunState) {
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
impl RuntimeSceneHost {
    pub(super) fn decode_scene(&self, asset: &FrozenRunAsset) -> Result<SceneDocument> {
        if let Some(prepared) = self
            .prepared
            .get(&asset.key)
            .or_else(|| self.input.scenes.get(&asset.key))
        {
            return Ok(prepared.source.scene.clone());
        }
        for prepared in self.prepared.values().chain(self.input.scenes.values()) {
            if let Some(definition) = prepared.source.resources.prefabs.get(&asset.key.asset)
                && prepared.versions.get(&definition.version) == Some(&asset.key)
            {
                return Ok(definition.document.scene.clone());
            }
        }
        Err(RuntimeSceneHostError::NotReady)
    }
}
