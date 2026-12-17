//! One dispatcher for UI and Scene owners. Candidate installation and lifecycle
//! use the same RunSession regardless of the resource that requested them.
use crate::RuntimeInput;
use crate::{
    application::{
        ApplicationHost, prepare_runtime_instance, prepare_runtime_instance_with_overrides,
    },
    prepared::PlayerRunAsset as FrozenRunAsset,
    prepared::{PreparedPlayerInput as PreparedRunInput, RunEntryKind},
    runtime_effect_host::RuntimeEffectHost,
    runtime_scene_host::{RuntimeSceneHost, TaskKind},
    ui::host::{RuntimeUiHost, RuntimeUiPlan},
};
use blueprint::*;
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::Arc,
};
#[path = "application_runtime_host/blueprint.rs"]
pub(crate) mod blueprint_children;
mod effect_audio;
pub(crate) mod function_tasks;
pub(crate) mod library_diagnostics_host;
pub(crate) mod library_object_access;
pub(crate) mod library_public_number;
pub(crate) mod library_scene_animator;
pub(crate) mod library_sync_number;
pub(crate) mod library_ui_value;
pub(crate) mod sync_instance_factory;
pub use library_object_access::{
    PublicNumberAccessSnapshot, SceneAnimatorAccess, SceneAnimatorAccessSnapshot,
    UiValueAccessSnapshot,
};
pub use library_public_number::PublicNumberAccess;

/// Process-wide observation of the original Native helper supervisor. It grants
/// no execution and is not another Run budget. Unsupported is explicit on Web/non-Unix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeHelperDrainObservation {
    Unsupported,
    NotInitialized,
    State {
        active_jobs: usize,
        owned_credits: usize,
        quarantined: bool,
    },
}
impl NativeHelperDrainObservation {
    /// Quarantine is an execution prohibition, not evidence a child still lives.
    pub fn is_settled(self) -> Option<bool> {
        match self {
            Self::Unsupported => None,
            Self::NotInitialized => Some(true),
            Self::State {
                active_jobs,
                owned_credits,
                ..
            } => Some(active_jobs == 0 && owned_credits == 0),
        }
    }
}

#[cfg(test)]
mod native_helper_drain_tests {
    use super::NativeHelperDrainObservation as State;
    #[test]
    fn native_helper_drain_distinguishes_unsupported_uninitialized_ownership_and_sticky_quarantine()
    {
        assert_eq!(State::Unsupported.is_settled(), None);
        assert_eq!(State::NotInitialized.is_settled(), Some(true));
        assert_eq!(
            State::State {
                active_jobs: 1,
                owned_credits: 2,
                quarantined: false
            }
            .is_settled(),
            Some(false)
        );
        assert_eq!(
            State::State {
                active_jobs: 0,
                owned_credits: 1,
                quarantined: false
            }
            .is_settled(),
            Some(false)
        );
        assert_eq!(
            State::State {
                active_jobs: 0,
                owned_credits: 0,
                quarantined: true
            }
            .is_settled(),
            Some(true)
        );
    }
}

/// Product dispatch registration used by static release checks as well as runs.
/// This describes the shipped Native/Web adapters, without granting execution.
pub fn supports_function_release_profile(
    target: cell_blueprint_function::LibraryTarget,
    profile: &str,
) -> bool {
    cell_blueprint_function_wasm::section::is_sync_number_profile(profile)
        || function_tasks::supports_release_profile(target, profile)
}
use blueprint_children::{BlueprintInstance, BlueprintPlan, BlueprintPlanKind};

/// Host identity is captured while the owner is alive; `message.source` remains
/// the frozen code location, which can belong to a shared Blueprint Library.
#[derive(Clone, Debug)]
pub struct RuntimeOutput {
    pub message: RuntimeMessage,
    pub host_source: FrozenResourceRef,
    pub host_kind: OwnerKind,
}
impl Deref for RuntimeOutput {
    type Target = RuntimeMessage;
    fn deref(&self) -> &Self::Target {
        &self.message
    }
}

mod world_ui;
pub struct ApplicationRuntimeHost {
    world_mounts: Vec<world_ui::WorldMount>,
    function_tasks: function_tasks::FunctionTaskHost,
    sync_number: library_sync_number::SyncNumberHost,
    diagnostics: crate::functions::diagnostics::DiagnosticState,
    object_access: library_object_access::ObjectLibraryAccess,
    builtin_advance: crate::functions::diagnostics::BuiltinAdvanceBudget,
    pub scene_preview: bool,
    ui: RuntimeUiHost,
    pub scene_host: RuntimeSceneHost,
    pub effect_host: RuntimeEffectHost,
    effect_audio: effect_audio::Tracks,
    owners: BTreeMap<OwnerHandle, (OwnerKind, Option<OwnerHandle>)>,
    messages: std::collections::VecDeque<RuntimeOutput>,
    message_bytes: usize,
    blueprint_instances: BTreeMap<OwnerHandle, BlueprintInstance>,
    blueprint_pending: std::collections::VecDeque<BlueprintPlan>,
    // Hold admission credits until every domain and task owner has retired.
    input: Arc<PreparedRunInput>,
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
    pub fn new(input: Arc<PreparedRunInput>, ui: RuntimeUiHost) -> Result<Self, String> {
        input.validate_installation()?;
        let mut scene_host = RuntimeSceneHost::new(input.clone());
        for source in input.scenes.values() {
            scene_host
                .supply_snapshot(source.as_ref().clone())
                .map_err(|e| e.to_string())?;
        }
        scene_host.validate_camera_pose_drivers()?;
        Ok(Self {
            function_tasks: {
                let tasks = function_tasks::FunctionTaskHost::new(input.function_libraries.clone());
                #[cfg(all(unix, not(target_arch = "wasm32")))]
                let tasks = {
                    let mut tasks = tasks;
                    tasks.native_helper = input.native_helper.clone();
                    tasks
                };
                tasks
            },
            sync_number: library_sync_number::SyncNumberHost::new(&input)?,
            diagnostics: Default::default(),
            object_access: library_object_access::ObjectLibraryAccess::for_input(&input),
            builtin_advance: Default::default(),
            effect_host: RuntimeEffectHost::new(input.clone()),
            effect_audio: Default::default(),
            input,
            world_mounts: Vec::new(),
            scene_preview: false,
            ui,
            scene_host,
            owners: BTreeMap::new(),
            messages: Default::default(),
            message_bytes: 0,
            blueprint_instances: Default::default(),
            blueprint_pending: Default::default(),
        })
    }
    /// Immutable prepared input; no author data or writable resource authority.
    pub fn prepared_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn output_queue_len_for_test(&self) -> usize {
        self.messages.len()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn output_queue_bytes_for_test(&self) -> usize {
        self.message_bytes
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn blueprint_child_for_test(
        &self,
        owner: OwnerHandle,
    ) -> Option<BlueprintChildObservation> {
        self.blueprint_instances
            .get(&owner)
            .map(|child| BlueprintChildObservation {
                instance: child.instance,
                started: child.started,
            })
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn blueprint_child_count_for_test(&self) -> usize {
        self.blueprint_instances.len()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn blueprint_pending_count_for_test(&self) -> usize {
        self.blueprint_pending.len()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn blueprint_pending_identity_for_test(
        &self,
        index: usize,
    ) -> Option<&DebugInstallIdentity> {
        self.blueprint_pending.get(index).map(|p| &p.identity)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn blueprint_children_unstarted_for_test(&self) -> bool {
        self.blueprint_instances
            .values()
            .all(|child| !child.started)
    }
    pub fn pending_len(&self) -> usize {
        self.ui.pending_len()
            + self.scene_host.pending_len()
            + self.blueprint_pending.len()
            + self.function_tasks.len()
    }
    pub fn set_runtime_progress_waker(&mut self, wake: Option<crate::platform::RuntimeWaker>) {
        self.function_tasks.set_completion_waker(wake);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn library_receipt_ready_for_test(&self) -> bool {
        self.function_tasks.scalar_receipt_ready_for_test()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_library_tasks(&self) -> usize {
        self.function_tasks.len()
    }
    pub fn pending_external_library_tasks(&self) -> usize {
        self.function_tasks.pending_external_len()
    }
    /// Does not invoke a helper provider, initialize a backend, clear quarantine,
    /// cancel tasks, or retire any caller-owned credit.
    pub fn native_helper_drain_state(&self) -> NativeHelperDrainObservation {
        #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
        {
            match function_tasks::native::drain_state() {
                None => NativeHelperDrainObservation::NotInitialized,
                Some(state) => NativeHelperDrainObservation::State {
                    active_jobs: state.active_jobs,
                    owned_credits: state.owned_credits,
                    quarantined: state.quarantined,
                },
            }
        }
        #[cfg(not(all(unix, not(target_arch = "wasm32"), feature = "native-wasm-runtime")))]
        {
            NativeHelperDrainObservation::Unsupported
        }
    }
    pub fn take_outputs(&mut self) -> Vec<RuntimeOutput> {
        self.message_bytes = 0;
        self.messages.drain(..).collect()
    }
    pub fn output_source(
        &self,
        owner: OwnerHandle,
    ) -> Result<(FrozenResourceRef, OwnerKind), String> {
        let (kind, _) = self.owners.get(&owner).ok_or("运行输出 Owner 已失效")?;
        let key = match kind {
            OwnerKind::Blueprint => {
                self.blueprint_instances
                    .get(&owner)
                    .ok_or("子蓝图来源已退役")?
                    .key
            }
            OwnerKind::Ui => self.ui.owner_asset(owner).map_err(|e| e.to_string())?,
            OwnerKind::Scene | OwnerKind::Prefab => self
                .scene_host
                .owner_asset(owner)
                .map_err(|e| e.to_string())?,
            OwnerKind::Effect => self.effect_host.owner_asset(owner)?,
            OwnerKind::Application if self.input.entry == RunEntryKind::Blueprint => {
                self.input.frozen.root
            }
            OwnerKind::Application => return Err("运行输出缺少资源宿主".into()),
        };
        Ok((
            self.input
                .frozen
                .assets
                .get(&key)
                .ok_or("运行输出宿主不在冻结资源中")?
                .source
                .ok_or("运行输出宿主没有可绑定领域来源")?,
            *kind,
        ))
    }
    pub fn retire_revoked_sync_instances(&mut self) {
        self.sync_number.retire_revoked();
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn sync_instance_statistics(
        &self,
    ) -> cell_blueprint_function_wasm::sync_execution::Statistics {
        self.sync_number.statistics()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn sync_last_metrics(
        &self,
    ) -> Option<&cell_blueprint_function_wasm::sync_execution::CallMetrics> {
        self.sync_number.last_metrics()
    }
    pub fn synchronize_gate(
        &mut self,
        state: RunState,
    ) -> Result<(), crate::ui::host::RuntimeUiHostError> {
        self.function_tasks.synchronize_gate(state);
        self.sync_number.synchronize_gate(state);
        self.ui.synchronize_gate(state)?;
        self.scene_host.synchronize_gate(state);
        self.effect_host.synchronize_gate(state);
        Ok(())
    }
    /// UI's candidate builder emits the same owner metadata as the dispatcher.
    /// Mirror it before any VM invocation resumes, and retire closed UI identities.
    pub fn synchronize_ui_owners(&mut self) -> Result<(), String> {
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
            self.function_tasks.retire_owner(owner);
            self.sync_number.retire_owner(owner);
            self.world_mounts
                .retain(|m| m.owner != owner && m.scene != owner);
            self.diagnostics.retire_owner(owner);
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
    pub fn debug_install_ready(
        &self,
        session: &RunSession,
        identity: &DebugInstallIdentity,
    ) -> Result<bool, String> {
        if self
            .blueprint_pending
            .iter()
            .any(|plan| plan.identity == *identity)
        {
            return Ok(true);
        }
        let ui = self
            .ui
            .debug_install_identity(&identity.scope, &identity.call)?;
        if ui.as_ref() == Some(identity) {
            return Ok(true);
        }
        self.scene_host.debug_install_ready(session, identity)
    }
    pub fn pump_debug_install(
        &mut self,
        session: &mut RunSession,
        identity: &DebugInstallIdentity,
    ) -> Result<(), String> {
        if !session.debug_is_installing(identity) || !self.debug_install_ready(session, identity)? {
            return Err("调试安装许可或准备状态不匹配".into());
        }
        let result = self.pump_selected(session, Some(identity));
        if let Err(error) = &result {
            if let Some(candidate) = self.cancel_blueprint_install(identity) {
                let _ = session.destroy_owner(candidate, self);
            }
            for (kind, ticket) in self.scene_host.cancel_debug_install(identity) {
                let _ = self.complete_scene_task(session, kind, ticket, Err(error.clone()));
            }
            for candidate in self.ui.cancel_debug_install(identity) {
                let _ = session.destroy_owner(candidate, self);
            }
        }
        result
    }
    /// Accept async algorithm receipts even while Paused; never advances the VM.
    pub fn drain_library_completions(&mut self, session: &mut RunSession) -> Result<(), String> {
        self.function_tasks
            .synchronize_gate(session.observe().state);
        self.drain_builtin_diagnostics(session)?;
        self.drain_public_number_tasks(session)?;
        self.drain_external_progress(session)?;
        self.function_tasks.drain(session)?;
        for (scope, call, failure) in self.function_tasks.take_progress_finished() {
            self.diagnostics.finish(scope, &call, failure);
        }
        Ok(())
    }
    pub fn pump(&mut self, session: &mut RunSession) -> Result<(), String> {
        self.synchronize_gate(session.observe().state)
            .map_err(|error| error.to_string())?;
        self.effect_host.pump_completions(session)?;
        if session.observe().state == RunState::Running {
            self.effect_audio
                .sync(&mut self.effect_host, &self.input.frozen, &self.scene_host)?;
        }
        self.scene_host
            .pump_audio(session, self.effect_audio.active())
            .map_err(|e| e.to_string())?;
        self.pump_selected(session, None)
    }
    pub fn pump_selected(
        &mut self,
        session: &mut RunSession,
        identity: Option<&DebugInstallIdentity>,
    ) -> Result<(), String> {
        self.effect_host
            .flush_scene_controls(&mut self.scene_host)?;
        self.pump_blueprints(session, identity)?;
        let ui_plans = match identity {
            Some(identity) => self.ui.take_plans_for_debug(session, identity),
            None => self.ui.take_plans(session),
        };
        for plan in ui_plans {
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
                        input.as_ref(),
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
                            self.prepare_runtime_children(session, plan.owner)?;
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
        let scene_plans = match identity {
            Some(identity) => self
                .scene_host
                .take_install_plans_for_debug(session, identity),
            None => self.scene_host.take_install_plans(session),
        };
        for plan in scene_plans {
            if let Err(error) = self.scene_host.validate_install_plan(session, &plan) {
                plan.context.cancellation.cancel();
                let _ = self.complete_scene_task(
                    session,
                    plan.kind,
                    plan.ticket,
                    Err(error.to_string()),
                );
                continue;
            }
            if let Some(error) = &plan.error {
                plan.context.cancellation.cancel();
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
                let instance =
                    prepare_runtime_instance(input.as_ref(), plan.key, session, self, owner)?;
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
                    if plan.kind == TaskKind::Replace
                        && let Some(old) = old
                    {
                        session.close_owner(old, self).map_err(|e| e.to_string())?;
                    }
                    let _ = self.complete_scene_task(session, plan.kind, plan.ticket, Ok(values));
                }
                Err(error) => {
                    plan.context.cancellation.cancel();
                    let _ = session.destroy_owner(owner, self);
                    let _ = self.complete_scene_task(session, plan.kind, plan.ticket, Err(error));
                }
            }
        }
        let close_plans = match identity {
            Some(identity) => self
                .scene_host
                .take_prefab_close_plans_for_debug(session, identity),
            None => self.scene_host.take_prefab_close_plans(session),
        };
        for plan in close_plans {
            session
                .close_owner(plan.target, self)
                .map_err(|e| e.to_string())?;
        }
        if identity.is_none() {
            for owner in self
                .scene_host
                .scenes_with_ui_surfaces()
                .collect::<Vec<_>>()
            {
                self.prepare_world_ui(session, owner)?;
            }
            self.ui.pump_plots(session).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn complete_scene_task(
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

impl ApplicationHost<crate::prepared::PlayerRunAsset> for ApplicationRuntimeHost {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        match &asset.kind {
            db::AssetKind::Scene | db::AssetKind::Prefab => {
                self.scene_host.prepare_asset(owner, asset)
            }
            db::AssetKind::Custom(name) if name == "cell.effect" => {
                self.effect_host.prepare_asset(owner, asset)
            }
            _ => self.ui.prepare_asset(owner, asset),
        }
    }
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> Result<Vec<OwnerLocalSource>, String> {
        match &asset.kind {
            db::AssetKind::Scene | db::AssetKind::Prefab => {
                self.scene_host.prepare_binding_asset(owner, asset, site)
            }
            db::AssetKind::Custom(name) if name == "cell.effect" => {
                self.effect_host.prepare_binding_asset(owner, asset, site)
            }
            _ => self.ui.prepare_binding_asset(owner, asset, site),
        }
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        match self.owners.get(&owner).map(|(kind, _)| *kind) {
            Some(OwnerKind::Scene | OwnerKind::Prefab) => {
                self.scene_host.bind_binding_objects(owner, objects)
            }
            Some(OwnerKind::Effect) => self.effect_host.bind_binding_objects(owner, objects),
            _ => self.ui.bind_binding_objects(owner, objects),
        }
    }
    fn declare_ui_slots(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        if self
            .owners
            .get(&owner)
            .is_some_and(|(kind, _)| *kind == OwnerKind::Ui)
        {
            let (source, slots) = self
                .ui
                .public_slot_declarations(owner)
                .map_err(|error| error.to_string())?;
            let handles = session
                .declare_public_slots(owner, source, slots)
                .map_err(|error| error.to_string())?;
            self.ui
                .bind_public_slots(owner, &handles)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        match self.owners.get(&owner).map(|(kind, _)| *kind) {
            Some(OwnerKind::Scene | OwnerKind::Prefab) => {
                self.scene_host.bind_objects(owner, objects)
            }
            Some(OwnerKind::Effect) => self.effect_host.bind_objects(owner, objects),
            _ => self.ui.bind_objects(owner, objects),
        }
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        if let Some(record) = self.blueprint_instances.get_mut(&owner) {
            record.instance = instance;
            return Ok(());
        }
        match self.owners.get(&owner).map(|(kind, _)| *kind) {
            Some(OwnerKind::Scene | OwnerKind::Prefab) => {
                self.scene_host.bind_instance(owner, instance)
            }
            Some(OwnerKind::Effect) => self.effect_host.bind_instance(owner, instance),
            _ => self.ui.bind_instance(owner, instance),
        }
    }
    fn prepare_runtime_children(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        let kind = self
            .owners
            .get(&owner)
            .map(|(kind, _)| *kind)
            .ok_or("运行Owner不存在")?;
        if kind == OwnerKind::Ui {
            let input = self.input.clone();
            for plan in self
                .ui
                .static_child_plans(owner)
                .map_err(|error| error.to_string())?
            {
                let overrides = plan.overrides.clone();
                let child = session
                    .create_owner(OwnerKind::Ui, Some(owner))
                    .map_err(|error| error.to_string())?;
                let result = (|| {
                    self.ui
                        .stage_static_child(child, owner, &plan)
                        .map_err(|error| error.to_string())?;
                    let instance = prepare_runtime_instance_with_overrides(
                        input.as_ref(),
                        plan.key,
                        session,
                        self,
                        child,
                        overrides,
                    )?;
                    session
                        .mount_owner(child, self)
                        .map_err(|error| error.to_string())?;
                    self.prepare_runtime_children(session, child)?;
                    if let Some(instance) = instance {
                        session
                            .start_startup(instance)
                            .map_err(|error| error.to_string())?;
                    }
                    Ok::<(), String>(())
                })();
                if let Err(error) = result {
                    let _ = session.destroy_owner(child, self);
                    return Err(error);
                }
            }
            return self
                .ui
                .children_ready(owner)
                .map_err(|error| error.to_string());
        }
        if !matches!(kind, OwnerKind::Scene | OwnerKind::Prefab) {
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
            let instance =
                prepare_runtime_instance(input.as_ref(), plan.key, session, self, child)?;
            session
                .mount_owner(child, self)
                .map_err(|e| e.to_string())?;
            if let Some(instance) = instance {
                session.start_startup(instance).map_err(|e| e.to_string())?;
            }
        }
        for (parent, component, version, key) in self
            .scene_host
            .effect_child_plans(owner)
            .map_err(|e| e.to_string())?
        {
            let child = session
                .create_owner(OwnerKind::Effect, Some(parent))
                .map_err(|e| e.to_string())?;
            let prepared = (|| {
                let instance = prepare_runtime_instance(input.as_ref(), key, session, self, child)?
                    .ok_or("特效蓝图缺少运行实例")?;
                self.effect_host
                    .bind_scene(child, owner, component, version)?;
                session
                    .mount_owner(child, self)
                    .map_err(|e| e.to_string())?;
                session.start_startup(instance).map_err(|e| e.to_string())
            })();
            if let Err(error) = prepared {
                let _ = session.destroy_owner(child, self);
                return Err(error);
            }
        }
        self.scene_host
            .children_ready(owner)
            .map_err(|e| e.to_string())?;
        self.prepare_world_ui(session, owner)
    }
}
impl HostDispatcher for ApplicationRuntimeHost {
    fn authorize_library_type_closure(
        &self,
        run: blueprint::RunId,
        candidate: &cell_runtime::LibraryTypeClosureCandidate,
    ) -> Result<(), blueprint::LibraryCallError> {
        self.input.validate_run(run).map_err(|message| {
            LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.installation_grant",
                message,
            )
        })?;
        crate::frozen_library_types::authorize(&self.input, candidate)
    }
    fn authorize_library_call(
        &self,
        scope: &InvocationScope,
        binding: &blueprint::CompiledLibraryCall,
    ) -> std::result::Result<(), blueprint::LibraryCallError> {
        self.input.validate_run(scope.run).map_err(|message| {
            LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.installation_grant",
                message,
            )
        })?;
        scope.validate().map_err(|m| {
            blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Protocol,
                "cell.library.scope",
                m,
            )
        })?;
        if !self.owners.contains_key(&scope.owner) {
            return Err(blueprint::LibraryCallError::new(
                blueprint::LibraryCallErrorKind::Permission,
                "cell.library.scope",
                "library caller is not live",
            ));
        }
        match binding.reference().implementation {
            cell_blueprint_function::ImplementationRef::Builtin { .. } => {
                if binding.spec().host_context.is_some() {
                    match binding.spec().host_context {
                        Some(cell_blueprint_function::HostContextSpec::BoundObject {
                            object_kind: cell_blueprint_function::HostContextObjectKind::UiWidget,
                        }) => self.authorize_ui_value(scope, binding),
                        Some(cell_blueprint_function::HostContextSpec::BoundObject {
                            object_kind: cell_blueprint_function::HostContextObjectKind::Animator,
                        }) => self.authorize_scene_animator(scope, binding),
                        Some(cell_blueprint_function::HostContextSpec::UiPublicPropertyNumber) => {
                            self.authorize_public_number(scope, binding)
                        }
                        None => unreachable!(),
                    }
                } else {
                    crate::functions::builtin::authorize(&self.input.library_catalog, binding)
                }
            }
            cell_blueprint_function::ImplementationRef::Wasm { .. } => {
                if binding.is_sync_number_wasm() {
                    return self.sync_number.authorize(scope, binding);
                }
                self.function_tasks.authorize(binding)
            }
        }
    }
    fn library_sync_number(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        input: f64,
        meter: LibrarySyncMeter,
    ) -> Result<f64, LibraryCallError> {
        if let Err(error) = self.authorize_library_call(scope, binding) {
            self.sync_number.retire_instances();
            return Err(error);
        }
        let Some(deadline) = self.builtin_advance.work_deadline() else {
            self.sync_number.retire_instances();
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Timeout,
                "cell.sync.advance_expired",
                "original application advance has no remaining work admission",
            ));
        };
        self.sync_number
            .invoke(scope, call, binding, input, meter, deadline)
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
        if matches!(
            binding.reference().implementation,
            cell_blueprint_function::ImplementationRef::Wasm { .. }
        ) {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.call_kind",
                "external WASM requires Task dispatch",
            ));
        }
        if binding.spec().host_context.is_some() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.ui_proof",
                "bound object function requires a Runtime object context",
            ));
        }
        crate::functions::builtin::invoke(&self.input.library_catalog, binding, arguments)
    }

    fn library_bound_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
        context: &cell_runtime::LibraryObjectContext<'_>,
        _policy: cell_runtime::LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        match binding.spec().host_context {
            Some(cell_blueprint_function::HostContextSpec::BoundObject {
                object_kind: cell_blueprint_function::HostContextObjectKind::UiWidget,
            }) => self.invoke_ui_value(scope, call, binding, arguments, context),
            Some(cell_blueprint_function::HostContextSpec::BoundObject {
                object_kind: cell_blueprint_function::HostContextObjectKind::Animator,
            }) => self.invoke_scene_animator(scope, call, binding, arguments, context),
            Some(cell_blueprint_function::HostContextSpec::UiPublicPropertyNumber) | None => {
                Err(LibraryCallError::new(
                    LibraryCallErrorKind::Permission,
                    "cell.library.object_context",
                    "function declares no bound object context",
                ))
            }
        }
    }

    fn library_public_number_function(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
        context: &cell_runtime::LibraryPublicNumberContext<'_>,
    ) -> Result<NamedValues, LibraryCallError> {
        self.invoke_public_number(scope, call, binding, arguments, context)
    }

    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if matches!(
            binding.reference().implementation,
            cell_blueprint_function::ImplementationRef::Builtin { .. }
        ) {
            if binding.spec().host_context
                == Some(cell_blueprint_function::HostContextSpec::UiPublicPropertyNumber)
            {
                return self
                    .function_tasks
                    .begin_public_number(scope, call, binding, arguments);
            }
            self.authorize_library_observations(scope, call, binding)?;
            return self
                .function_tasks
                .begin_builtin(scope, call, binding, arguments);
        }
        if matches!(&binding.reference().implementation,cell_blueprint_function::ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::HOST_TASK_WASM_PROFILE)
        {
            self.authorize_library_observations(scope, call, binding)?;
        }
        self.function_tasks.begin(scope, call, binding, arguments)
    }

    fn authorize_library_observations(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        self.authorize_builtin_diagnostics(scope, call, binding)
    }

    fn publish_library_observation(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        source: &SourceLocation,
        observation: cell_runtime::LibraryObservation,
    ) -> Result<(), LibraryCallError> {
        self.publish_builtin_diagnostic(scope, call, source, observation)
    }

    fn debug_step_enter(&mut self, scope: &InvocationScope) -> Result<(), String> {
        self.ui.debug_step_enter(scope)?;
        if let Err(error) = self.scene_host.debug_step_enter(scope) {
            self.ui.debug_step_leave(scope);
            return Err(error);
        }
        self.function_tasks.debug_enter(*scope);
        self.sync_number.debug_enter(*scope);
        Ok(())
    }
    fn debug_step_leave(&mut self, scope: &InvocationScope) {
        self.function_tasks.debug_leave(*scope);
        self.sync_number.debug_leave(*scope);
        self.ui.debug_step_leave(scope);
        self.scene_host.debug_step_leave(scope);
    }
    fn debug_install_identity(
        &self,
        scope: &InvocationScope,
        call: &EffectCallId,
    ) -> Result<Option<DebugInstallIdentity>, String> {
        if let Some(plan) = self
            .blueprint_pending
            .iter()
            .find(|p| p.identity.scope == *scope && p.identity.call == *call)
        {
            return Ok(Some(plan.identity.clone()));
        }
        match self.ui.debug_install_identity(scope, call)? {
            Some(identity) => Ok(Some(identity)),
            None => self.scene_host.debug_install_identity(scope, call),
        }
    }

    fn publish_messages(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        self.publish_bounded_runtime_messages(scope, call, messages)
            .map_err(|error| error.message)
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
        self.cancel_function_task(scope, ticket, disposition);
        self.blueprint_pending
            .retain(|p| !(p.identity.scope == *scope && p.identity.ticket == Some(ticket)));
        self.ui
            .cancel_task_with_disposition(scope, ticket, disposition);
        self.scene_host
            .cancel_task_with_disposition(scope, ticket, disposition);
    }
    fn safe_point_required(&self) -> bool {
        self.blueprint_pending
            .iter()
            .any(|p| !matches!(p.kind, BlueprintPlanKind::Create(_, _)))
            || self.ui.safe_point_required()
            || self.scene_host.safe_point_required()
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec> {
        Self::blueprint_spec(operation).or_else(|| {
            self.ui
                .operation_spec(operation)
                .or_else(|| self.scene_host.operation_spec(operation))
                .or_else(|| self.effect_host.operation_spec(operation))
        })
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
        self.input.validate_run(owner.run)?;
        self.object_access.bind_run(owner.run)?;
        self.ui.prepare_owner(owner, kind, parent)?;
        self.scene_host.prepare_owner(owner, kind, parent)?;
        self.effect_host.prepare_owner(owner, kind, parent)?;
        self.owners.insert(owner, (kind, parent));
        Ok(())
    }
    fn mount_owner(&mut self, owner: OwnerHandle) -> Result<(), String> {
        match self.owners.get(&owner).ok_or("运行 Owner 未准备")?.0 {
            OwnerKind::Blueprint => Ok(()),
            OwnerKind::Scene | OwnerKind::Prefab => self.scene_host.mount_owner(owner),
            OwnerKind::Effect => self.effect_host.mount_owner(owner),
            _ => self.ui.mount_owner(owner),
        }
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.world_mounts
            .retain(|m| m.owner != owner && m.scene != owner);
        self.diagnostics.retire_owner(owner);
        self.function_tasks.retire_owner(owner);
        self.sync_number.retire_owner(owner);
        self.retire_blueprint(owner);
        self.ui.retire_owner(owner);
        self.scene_host.retire_owner(owner);
        self.effect_audio.retire(owner);
        self.effect_host.retire_owner(owner);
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
        } else if self.effect_host.operation_spec(operation).is_some() {
            self.effect_host.query(scope, call, operation, arguments)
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
        if matches!(
            operation,
            HostOperation::BlueprintStart | HostOperation::BlueprintClose
        ) {
            return self.blueprint_command(scope, call, operation, arguments);
        }
        if self.ui.operation_spec(operation).is_some() {
            self.ui.command(scope, call, operation, arguments)
        } else if self.effect_host.operation_spec(operation).is_some() {
            self.effect_host.command(scope, call, operation, arguments)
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
        if operation == HostOperation::BlueprintCreate {
            return self.blueprint_create(scope, call, arguments);
        }
        if self.scene_preview
            && matches!(
                operation,
                HostOperation::SceneLoad | HostOperation::SceneReplace
            )
        {
            return Err("场景预览不允许切换全局场景；请使用运行项目".into());
        }
        if self.ui.operation_spec(operation).is_some() {
            self.ui.begin_task(scope, call, operation, arguments)
        } else {
            self.scene_host
                .begin_task(scope, call, operation, arguments)
        }
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.cancel_function_task(scope, ticket, cell_runtime::CancelDisposition::CancelWork);
        self.blueprint_pending
            .retain(|p| !(p.identity.scope == *scope && p.identity.ticket == Some(ticket)));
        self.ui.cancel_task(scope, ticket);
        self.scene_host.cancel_task(scope, ticket);
    }
}

#[cfg(test)]
mod fixture;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug)]
pub struct BlueprintChildObservation {
    pub instance: Option<InstanceHandle>,
    pub started: bool,
}
