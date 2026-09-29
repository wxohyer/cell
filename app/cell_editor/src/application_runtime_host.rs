//! One dispatcher for UI and Scene owners. Candidate installation and lifecycle
//! use the same RunSession regardless of the resource that requested them.
use crate::{
    application_run::{
        ApplicationHost, prepare_runtime_instance, prepare_runtime_instance_with_overrides,
    },
    run_compile::PreparedRunInput,
    run_input::FrozenRunAsset,
    runtime_scene_host::{RuntimeSceneHost, TaskKind},
    runtime_ui_host::{RuntimeUiHost, RuntimeUiPlan},
};
use blueprint::*;
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::Arc,
};

pub(crate) struct ApplicationRuntimeHost {
    input: Arc<PreparedRunInput>,
    ui: RuntimeUiHost,
    pub(crate) scene_host: RuntimeSceneHost,
    owners: BTreeMap<OwnerHandle, (OwnerKind, Option<OwnerHandle>)>,
    messages: std::collections::VecDeque<RuntimeMessage>,
    message_bytes: usize,
}
impl Deref for ApplicationRuntimeHost {
    type Target = RuntimeUiHost;
    fn deref(&self) -> &Self::Target {
        &self.ui
    }
}
impl DerefMut for ApplicationRuntimeHost {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.ui
    }
}
impl ApplicationRuntimeHost {
    pub(crate) fn new(input: Arc<PreparedRunInput>, ui: RuntimeUiHost) -> Result<Self, String> {
        let mut scene_host = RuntimeSceneHost::new(input.clone());
        for source in input.scenes.values() {
            scene_host
                .supply_snapshot(source.as_ref().clone())
                .map_err(|e| e.to_string())?;
        }
        Ok(Self {
            input,
            ui,
            scene_host,
            owners: BTreeMap::new(),
            messages: Default::default(),
            message_bytes: 0,
        })
    }
    pub(crate) fn pending_len(&self) -> usize {
        self.ui.pending_len() + self.scene_host.pending_len()
    }
    pub(crate) fn take_messages(&mut self) -> Vec<RuntimeMessage> {
        self.message_bytes = 0;
        self.messages.drain(..).collect()
    }
    pub(crate) fn synchronize_gate(
        &mut self,
        state: RunState,
    ) -> Result<(), crate::runtime_ui_host::RuntimeUiHostError> {
        self.ui.synchronize_gate(state)?;
        self.scene_host.synchronize_gate(state);
        Ok(())
    }
    /// UI's candidate builder emits the same owner metadata as the dispatcher.
    /// Mirror it before any VM invocation resumes, and retire closed UI identities.
    fn synchronize_ui_owners(&mut self) -> Result<(), String> {
        let metadata = self.ui.owner_metadata();
        let closed = self
            .owners
            .iter()
            .filter_map(|(owner, (kind, _))| {
                (*kind == OwnerKind::Ui && !metadata.iter().any(|(live, _, _)| live == owner))
                    .then_some(*owner)
            })
            .collect::<Vec<_>>();
        for owner in closed {
            self.scene_host.retire_owner(owner);
            self.owners.remove(&owner);
        }
        for (owner, kind, parent) in metadata {
            if let Some(old) = self.owners.get(&owner) {
                if *old != (kind, parent) {
                    return Err("运行 Owner 元数据冲突".into());
                }
            } else {
                self.scene_host.prepare_owner(owner, kind, parent)?;
                self.owners.insert(owner, (kind, parent));
            }
        }
        Ok(())
    }
    pub(crate) fn pump(&mut self, session: &mut RunSession) -> Result<(), String> {
        for plan in self.ui.take_plans(session) {
            let scope = plan.scope();
            if session
                .validate_handle(RuntimeHandle::Instance(scope.instance))
                .is_err()
            {
                continue;
            }
            match plan {
                RuntimeUiPlan::Create(plan) => {
                    let input = self.input.clone();
                    let owner = match session.create_owner(OwnerKind::Ui, Some(plan.scope.owner)) {
                        Ok(owner) => owner,
                        Err(error) => {
                            let _ = session.complete_host_task(plan.ticket, Err(error.to_string()));
                            continue;
                        }
                    };
                    let result = prepare_runtime_instance_with_overrides(
                        &input,
                        plan.key,
                        session,
                        self,
                        owner,
                        plan.overrides,
                    );
                    match result {
                        Ok(_) => {
                            let values = HostValues::from([(
                                "instance".into(),
                                Value::Handle(RuntimeHandle::Owner(owner)),
                            )]);
                            if let Err(error) = session.complete_host_task(plan.ticket, Ok(values))
                            {
                                let _ = session.destroy_owner(owner, self);
                                return Err(error.to_string());
                            }
                        }
                        Err(error) => {
                            let _ = session.destroy_owner(owner, self);
                            let _ = session.complete_host_task(plan.ticket, Err(error));
                        }
                    }
                }
                RuntimeUiPlan::Mount(plan) => {
                    let result = self
                        .ui
                        .begin_mount_plan(&plan)
                        .map_err(|e| e.to_string())
                        .and_then(|_| {
                            session
                                .mount_owner(plan.owner, self)
                                .map_err(|e| e.to_string())?;
                            if let Some(instance) = self
                                .ui
                                .behavior_instance(plan.owner)
                                .map_err(|e| e.to_string())?
                            {
                                session.start_startup(instance).map_err(|e| e.to_string())?;
                            }
                            Ok(())
                        });
                    self.ui.end_mount_plan();
                    if let Err(error) = result {
                        let _ = session.destroy_owner(plan.owner, self);
                        // The deferred command has a definite failed result.
                        // Retire its continuation without stopping unrelated
                        // owners or publishing the rejected candidate.
                        let _ = session.report_host_install_failure(plan.scope, error);
                    }
                }
                RuntimeUiPlan::Close(plan) => {
                    session
                        .close_owner(plan.owner, self)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        self.synchronize_ui_owners()?;
        for plan in self.scene_host.take_install_plans(session) {
            if self
                .scene_host
                .validate_install_plan(session, &plan)
                .is_err()
            {
                continue;
            }
            if let Some(error) = &plan.error {
                let _ =
                    self.complete_scene_task(session, plan.kind, plan.ticket, Err(error.clone()));
                continue;
            }
            let old = self.scene_host.active_scene();
            let parent = match plan.kind {
                TaskKind::Instantiate(parent) => parent,
                _ => self
                    .owners
                    .iter()
                    .find_map(|(owner, (kind, _))| {
                        (*kind == OwnerKind::Application && owner.run == plan.scope.run)
                            .then_some(*owner)
                    })
                    .ok_or("应用 Owner 缺失")?,
            };
            if plan.kind == TaskKind::Load && old.is_some() {
                let _ = self.complete_scene_task(
                    session,
                    plan.kind,
                    plan.ticket,
                    Err("已有场景，请使用 Replace".into()),
                );
                continue;
            }
            let kind = if matches!(plan.kind, TaskKind::Instantiate(_)) {
                OwnerKind::Prefab
            } else {
                OwnerKind::Scene
            };
            let owner = match session.create_owner(kind, Some(parent)) {
                Ok(owner) => owner,
                Err(error) => {
                    let _ = self.complete_scene_task(
                        session,
                        plan.kind,
                        plan.ticket,
                        Err(error.to_string()),
                    );
                    continue;
                }
            };
            self.scene_host.set_installing_candidate(true);
            let input = self.input.clone();
            let result = (|| {
                self.scene_host
                    .stage_runtime_owner(owner, &plan)
                    .map_err(|e| e.to_string())?;
                let instance = prepare_runtime_instance(&input, plan.key, session, self, owner)?;
                session
                    .mount_owner(owner, self)
                    .map_err(|e| e.to_string())?;
                self.prepare_runtime_children(session, owner)?;
                if let Some(instance) = instance {
                    session.start_startup(instance).map_err(|e| e.to_string())?;
                }
                self.scene_host
                    .commit_install(&plan, owner)
                    .map_err(|e| e.to_string())
            })();
            self.scene_host.set_installing_candidate(false);
            match result {
                Ok(values) => {
                    if plan.kind == TaskKind::Replace {
                        if let Some(old) = old {
                            session.close_owner(old, self).map_err(|e| e.to_string())?;
                        }
                    }
                    let _ = self.complete_scene_task(session, plan.kind, plan.ticket, Ok(values));
                }
                Err(error) => {
                    let _ = session.destroy_owner(owner, self);
                    let _ = self.complete_scene_task(session, plan.kind, plan.ticket, Err(error));
                }
            }
        }
        for plan in self.scene_host.take_prefab_close_plans(session) {
            session
                .close_owner(plan.target, self)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn complete_scene_task(
        &mut self,
        session: &mut RunSession,
        kind: TaskKind,
        ticket: HostTaskHandle,
        result: Result<HostValues, String>,
    ) -> Result<(), String> {
        match kind {
            TaskKind::Load | TaskKind::Replace => session
                .complete_service_task(ticket, result)
                .map(|_| ())
                .map_err(|e| e.to_string()),
            TaskKind::Instantiate(_) => session
                .complete_host_task(ticket, result)
                .map_err(|e| e.to_string()),
        }
    }
}
impl ApplicationHost for ApplicationRuntimeHost {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        match asset.kind {
            db::AssetKind::Scene | db::AssetKind::Prefab => {
                self.scene_host.prepare_asset(owner, asset)
            }
            _ => self.ui.prepare_asset(owner, asset),
        }
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        if self
            .owners
            .get(&owner)
            .is_some_and(|(kind, _)| matches!(kind, OwnerKind::Scene | OwnerKind::Prefab))
        {
            self.scene_host.bind_objects(owner, objects)
        } else {
            self.ui.bind_objects(owner, objects)
        }
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        if self
            .owners
            .get(&owner)
            .is_some_and(|(kind, _)| matches!(kind, OwnerKind::Scene | OwnerKind::Prefab))
        {
            self.scene_host.bind_instance(owner, instance)
        } else {
            self.ui.bind_instance(owner, instance)
        }
    }
    fn prepare_runtime_children(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        if !self
            .owners
            .get(&owner)
            .is_some_and(|(kind, _)| matches!(kind, OwnerKind::Scene | OwnerKind::Prefab))
        {
            return Ok(());
        }
        let input = self.input.clone();
        for plan in self
            .scene_host
            .static_child_plans(owner)
            .map_err(|e| e.to_string())?
        {
            let child = session
                .create_owner(OwnerKind::Prefab, Some(owner))
                .map_err(|e| e.to_string())?;
            self.scene_host
                .stage_static_child(child, owner, plan)
                .map_err(|e| e.to_string())?;
            let instance = prepare_runtime_instance(&input, plan.key, session, self, child)?;
            session
                .mount_owner(child, self)
                .map_err(|e| e.to_string())?;
            if let Some(instance) = instance {
                session.start_startup(instance).map_err(|e| e.to_string())?;
            }
        }
        self.scene_host
            .children_ready(owner)
            .map_err(|e| e.to_string())
    }
}
impl HostDispatcher for ApplicationRuntimeHost {
    fn publish_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        let bytes = messages
            .iter()
            .try_fold(0usize, |n, m| n.checked_add(m.byte_len()))
            .ok_or("运行消息容量溢出")?;
        if self
            .messages
            .len()
            .checked_add(messages.len())
            .is_none_or(|n| n > 256)
            || self
                .message_bytes
                .checked_add(bytes)
                .is_none_or(|n| n > 1024 * 1024)
            || messages
                .iter()
                .any(|m| &m.scope != scope || &m.call != call || m.validate().is_err())
        {
            return Err("运行消息超出显示预算或来源不匹配".into());
        }
        self.message_bytes += bytes;
        self.messages.extend(messages);
        Ok(())
    }
    fn task_lifetime(
        &self,
        scope: &InvocationScope,
        operation: HostOperation,
    ) -> cell_runtime::HostTaskLifetime {
        self.scene_host.task_lifetime(scope, operation)
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: cell_runtime::CancelDisposition,
    ) {
        self.ui
            .cancel_task_with_disposition(scope, ticket, disposition);
        self.scene_host
            .cancel_task_with_disposition(scope, ticket, disposition);
    }
    fn safe_point_required(&self) -> bool {
        self.ui.safe_point_required() || self.scene_host.safe_point_required()
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        self.ui
            .operation_spec(operation)
            .or_else(|| self.scene_host.operation_spec(operation))
    }
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        kind: OwnerKind,
        parent: Option<OwnerHandle>,
    ) -> Result<(), String> {
        if self.owners.contains_key(&owner) {
            return Err("运行 Owner 已注册".into());
        }
        self.ui.prepare_owner(owner, kind, parent)?;
        self.scene_host.prepare_owner(owner, kind, parent)?;
        self.owners.insert(owner, (kind, parent));
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> Result<(), String> {
        match self.owners.get(&owner).ok_or("运行 Owner 未准备")?.0 {
            OwnerKind::Scene | OwnerKind::Prefab => self.scene_host.mount_owner(owner),
            _ => self.ui.mount_owner(owner),
        }
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.ui.retire_owner(owner);
        self.scene_host.retire_owner(owner);
        self.owners.remove(&owner);
    }
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        if self.ui.operation_spec(operation).is_some() {
            self.ui.query(scope, call, operation, arguments)
        } else {
            self.scene_host.query(scope, call, operation, arguments)
        }
    }
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String> {
        if self.ui.operation_spec(operation).is_some() {
            self.ui.command(scope, call, operation, arguments)
        } else {
            self.scene_host.command(scope, call, operation, arguments)
        }
    }
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostTaskHandle, String> {
        if self.ui.operation_spec(operation).is_some() {
            self.ui.begin_task(scope, call, operation, arguments)
        } else {
            self.scene_host
                .begin_task(scope, call, operation, arguments)
        }
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.ui.cancel_task(scope, ticket);
        self.scene_host.cancel_task(scope, ticket);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_runtime_navigation_tests.rs"]
mod navigation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_runtime_host_tests.rs"]
mod tests;
