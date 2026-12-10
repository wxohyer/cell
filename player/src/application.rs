//! One application run, independent of author tabs and Project mutation ports.
use crate::{RunEntryKind, RuntimeInput};
use blueprint::{InstanceHandle, LocalSource, OwnerHandle, RuntimeObjectHandle, Value};
use blueprint_definition::BlueprintInputEvent;
use cell_runtime::{HostDispatcher, OwnerKind, RunObservation, RunSession, TickReport};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// Static adapters build a candidate from frozen bytes and return the exact live
/// source targets. Root checks bindings against this map before any Ready handler.
/// Adapters expose runtime state only; no author command is accepted here.
pub trait ApplicationHost<A>: HostDispatcher {
    fn prepare_asset(&mut self, owner: OwnerHandle, asset: &A) -> Result<Vec<LocalSource>, String>;
    fn prepare_binding_asset(
        &mut self,
        _owner: OwnerHandle,
        _asset: &A,
        _site: blueprint::BindingOwner,
    ) -> Result<Vec<blueprint::OwnerLocalSource>, String> {
        Err("宿主不支持正规实例绑定计划".into())
    }
    fn bind_binding_objects(
        &mut self,
        _owner: OwnerHandle,
        _objects: &[(blueprint::OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        Err("宿主不支持正规局部对象绑定".into())
    }
    fn declare_ui_slots(
        &mut self,
        _session: &mut RunSession,
        _owner: OwnerHandle,
    ) -> Result<(), String> {
        Ok(())
    }
    fn bind_instance(
        &mut self,
        _owner: OwnerHandle,
        _instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String>;
    /// Prepare owned runtime children before the root's Ready invocation can
    /// observe them. Failure is handled by the same candidate rollback as root
    /// preparation; this hook receives no author mutation port.
    fn prepare_runtime_children(
        &mut self,
        _session: &mut RunSession,
        _owner: OwnerHandle,
    ) -> Result<(), String> {
        Ok(())
    }
}

/// Install one frozen resource's exact local targets and behavior program. The
/// caller owns mount/start ordering so sibling interfaces can be prepared before
/// Ready. All host checks use the application dispatcher, including child UI/FX.
pub fn prepare_runtime_instance<I: RuntimeInput>(
    input: &I,
    key: I::Key,
    session: &mut RunSession,
    host: &mut impl ApplicationHost<I::Asset>,
    owner: OwnerHandle,
) -> Result<Option<InstanceHandle>, String> {
    prepare_runtime_instance_with_overrides(input, key, session, host, owner, Default::default())
}

pub fn prepare_runtime_instance_with_overrides<I: RuntimeInput>(
    input: &I,
    key: I::Key,
    session: &mut RunSession,
    host: &mut impl ApplicationHost<I::Asset>,
    owner: OwnerHandle,
    overrides: BTreeMap<blueprint_definition::VariableId, Value>,
) -> Result<Option<InstanceHandle>, String> {
    let asset = input.asset(key)?;
    let program = input.program(key).cloned();
    if program.is_none() && !overrides.is_empty() {
        return Err("静态资源没有可注入的行为变量".into());
    }
    let instance = if let Some(template) = input.binding_plan(key) {
        let program = program.ok_or("绑定计划缺少共享代码程序")?;
        let mut plan = template.clone();
        let expected = input.resource_reference(key)?;
        if plan.endpoint_source != expected
            || plan.binding_owner.project != input.project()
            || plan.binding_owner.asset != input.asset_identity(key)
            || program.definition_source != Some(plan.definition_source)
        {
            return Err("代码、宿主与绑定来源不匹配".into());
        }
        if !input.is_blueprint(key) {
            session
                .prepare_owner(owner, host)
                .map_err(|error| error.to_string())?;
            let sources = host.prepare_binding_asset(owner, asset, plan.binding_owner)?;
            if sources.len() > session.limits().objects {
                return Err("宿主局部目标映射超出预算".into());
            }
            let mut objects = Vec::new();
            for source in sources {
                if source.owner != plan.binding_owner
                    || objects.iter().any(|(existing, _)| *existing == source)
                {
                    return Err("宿主局部对象身份或重复映射无效".into());
                }
                let object = session
                    .register_binding_object(owner, source)
                    .map_err(|error| error.to_string())?;
                objects.push((source, object));
            }
            for binding in plan.bindings.values().copied() {
                if let blueprint::ResolvedBinding::Local(source) = binding
                    && !objects.iter().any(|(actual, _)| *actual == source)
                {
                    return Err("宿主未创建声明的局部目标".into());
                }
            }
            host.bind_binding_objects(owner, &objects)?;
            host.declare_ui_slots(session, owner)?;
        }
        for (id, value) in overrides {
            if !program.variables.contains_key(&id) {
                return Err("构造覆盖引用了未知代码变量".into());
            }
            plan.variable_bindings.remove(&id);
            plan.initial_values.insert(id, value);
        }
        Some(
            session
                .register_instance_plan(owner, program, plan, host)
                .map_err(|error| error.to_string())?,
        )
    } else {
        if program.is_some() {
            return Err("行为程序缺少实例绑定计划".into());
        }
        if !input.is_blueprint(key) {
            session
                .prepare_owner(owner, host)
                .map_err(|e| e.to_string())?;
            let sources = host.prepare_asset(owner, asset)?;
            if sources.len() > session.limits().objects {
                return Err("宿主局部目标映射超出预算".into());
            }
            let mut objects = Vec::new();
            for source in sources {
                if source.owner.project != input.project()
                    || source.owner.resource != input.asset_identity(key)
                {
                    return Err("宿主局部目标来源不匹配".into());
                }
                if objects.iter().any(|(existing, _)| *existing == source) {
                    return Err("宿主局部目标映射重复".into());
                }
                let object = session
                    .register_local_object(owner, source)
                    .map_err(|e| e.to_string())?;
                objects.push((source, object));
            }
            host.bind_objects(owner, &objects)?;
            host.declare_ui_slots(session, owner)?;
        }
        None
    };
    host.bind_instance(owner, instance)?;
    Ok(instance)
}

pub struct ApplicationRun<I: RuntimeInput = crate::RuntimeDescriptor> {
    session: RunSession,
    input: Arc<I>,
    application: OwnerHandle,
    root_owner: OwnerHandle,
    root_instance: Option<InstanceHandle>,
    normal_tick_started: bool,
    #[cfg(feature = "hosts")]
    blueprint_input: crate::blueprint_input::BlueprintInputRoutes,
}
// Covers every early preparation return after claiming a one-run installation.
struct RunAdmission<I: RuntimeInput> {
    input: Arc<I>,
    run: blueprint::RunId,
    armed: bool,
}
impl<I: RuntimeInput> Drop for RunAdmission<I> {
    fn drop(&mut self) {
        if self.armed {
            self.input.retire_run(self.run);
        }
    }
}
impl<I: RuntimeInput> Drop for ApplicationRun<I> {
    fn drop(&mut self) {
        self.input.retire_run(self.session.run_id());
    }
}
impl<I: RuntimeInput> ApplicationRun<I> {
    /// Preparation is transactional for runtime objects: failure stops and retires
    /// every candidate before returning. It never changes a Project resource.
    pub fn start(input: Arc<I>, host: &mut impl ApplicationHost<I::Asset>) -> Result<Self, String> {
        Self::start_with_debug_policies(input, host, Vec::new())
    }
    /// Install the complete exact-code policy batch before any instance or startup task.
    pub fn start_with_debug_policies(
        input: Arc<I>,
        host: &mut impl ApplicationHost<I::Asset>,
        policies: Vec<(blueprint::DefinitionSourceKey, blueprint::DebugPolicy)>,
    ) -> Result<Self, String> {
        Self::start_with_options(
            input,
            host,
            policies,
            Default::default(),
            Default::default(),
        )
    }
    /// Explicit budgets and diagnostic policy are supplied by the composition root.
    /// Ordinary players do not retain editor trace snapshots by default.
    pub fn start_with_options(
        input: Arc<I>,
        host: &mut impl ApplicationHost<I::Asset>,
        policies: Vec<(blueprint::DefinitionSourceKey, blueprint::DebugPolicy)>,
        limits: cell_runtime::RunLimits,
        capture: blueprint::DebugCapturePolicy,
    ) -> Result<Self, String> {
        let mut session = RunSession::new(limits, Default::default()).map_err(|e| e.to_string())?;
        input.admit_run(session.run_id())?;
        let mut admission = RunAdmission {
            input: input.clone(),
            run: session.run_id(),
            armed: true,
        };
        session
            .freeze_resources(input.resources().to_vec())
            .map_err(|e| e.to_string())?;
        let library_types = input.library_types()?;
        session
            .freeze_library_types(library_types, host)
            .map_err(|e| e.to_string())?;
        session
            .set_debug_source_policies(policies)
            .map_err(|error| error.to_string())?;
        session
            .set_debug_capture_policy(capture, cell_runtime::DebugHistoryLimits::default())
            .map_err(|error| error.to_string())?;
        let application = session
            .create_owner(OwnerKind::Application, None)
            .map_err(|e| e.to_string())?;
        let blueprint_input = input
            .program(input.root_key())
            .filter(|_| input.entry() == RunEntryKind::Blueprint)
            .into_iter()
            .flat_map(|program| &program.handlers)
            .filter(|handler| handler.target.is_none())
            .filter_map(|handler| BlueprintInputEvent::from_host_event(&handler.host_event))
            .collect::<Vec<_>>();
        let result = (|| {
            session
                .prepare_owner(application, host)
                .map_err(|e| e.to_string())?;
            if input.entry() != RunEntryKind::Blueprint {
                session
                    .mount_owner(application, host)
                    .map_err(|e| e.to_string())?;
            }
            let root_owner = match input.entry() {
                RunEntryKind::Blueprint => application,
                RunEntryKind::Ui => session
                    .create_owner(OwnerKind::Ui, Some(application))
                    .map_err(|e| e.to_string())?,
                RunEntryKind::Scene => session
                    .create_owner(OwnerKind::Scene, Some(application))
                    .map_err(|e| e.to_string())?,
                RunEntryKind::Prefab => session
                    .create_owner(OwnerKind::Prefab, Some(application))
                    .map_err(|e| e.to_string())?,
                RunEntryKind::Effect => session
                    .create_owner(OwnerKind::Effect, Some(application))
                    .map_err(|e| e.to_string())?,
            };
            let root_instance = prepare_runtime_instance(
                input.as_ref(),
                input.root_key(),
                &mut session,
                host,
                root_owner,
            )?;
            session
                .mount_owner(root_owner, host)
                .map_err(|e| e.to_string())?;
            host.prepare_runtime_children(&mut session, root_owner)?;
            if let Some(instance) = root_instance {
                session.start_startup(instance).map_err(|e| e.to_string())?;
            }
            if input.entry() == RunEntryKind::Blueprint && blueprint_input.is_empty() {
                session.seal_external_sources();
            }
            Ok((root_owner, root_instance))
        })();
        match result {
            Ok((root_owner, root_instance)) => {
                admission.armed = false;
                Ok(Self {
                    input,
                    session,
                    application,
                    root_owner,
                    root_instance,
                    normal_tick_started: false,
                    #[cfg(feature = "hosts")]
                    blueprint_input: crate::blueprint_input::BlueprintInputRoutes::new(
                        root_instance,
                        blueprint_input,
                    ),
                })
            }
            Err(error) => {
                // No candidate has been published to the application surface.
                // Retire queued startup work silently; cleanup handlers belong
                // to owners whose preparation was actually accepted.
                let _ = session.destroy_owner(application, host);
                session.stop(host);
                Err(error)
            }
        }
    }
    pub fn input(&self) -> &I {
        &self.input
    }
    pub fn root_key(&self) -> I::Key {
        self.input.root_key()
    }
    pub fn application_owner(&self) -> OwnerHandle {
        self.application
    }
    pub fn root_owner(&self) -> OwnerHandle {
        self.root_owner
    }
    pub fn root_instance(&self) -> Option<InstanceHandle> {
        self.root_instance
    }
    /// Arm the already registered startup invocations before the first normal
    /// tick. Selecting an actual child invocation also works for a UI/Scene root
    /// that has no behavior of its own; no synthetic root instance is introduced.
    pub fn debug_on_start(
        &mut self,
        host_generation: u64,
        host: &mut impl ApplicationHost<I::Asset>,
    ) -> Result<Option<cell_runtime::DebugTaskLease>, String> {
        if let Err(error) = self.input.validate_run(self.session.run_id()) {
            self.stop(host);
            return Err(error);
        }
        if self.normal_tick_started {
            return Err("启动调试必须在首次运行时间片之前请求".into());
        }
        self.session
            .arm_debug_startup()
            .map_err(|error| error.to_string())?;
        let targets = self
            .session
            .debug_targets(self.session.limits().tasks)
            .map_err(|error| error.to_string())?;
        let selected = targets
            .iter()
            .find(|target| Some(target.scope.instance) == self.root_instance)
            .or_else(|| targets.first());
        let Some(selected) = selected else {
            self.session.pause().map_err(|error| error.to_string())?;
            return Ok(None);
        };
        let lease = self
            .session
            .debug_pause(selected.task, host_generation)
            .map_err(|error| error.to_string())?;
        let report = self
            .session
            .debug_advance(&lease, host)
            .map_err(|error| error.to_string())?;
        if !matches!(report.state, cell_runtime::DebugTargetState::Paused)
            || report.install.is_some()
        {
            return Err("启动调试未停在首个执行边界".into());
        }
        Ok(report.lease)
    }
    pub fn session(&self) -> &RunSession {
        &self.session
    }
    /// Runtime hosts may schedule work and update runtime variables; they receive
    /// neither a Project writer nor author view lifetime through this accessor.
    pub fn session_mut(&mut self) -> &mut RunSession {
        &mut self.session
    }
    #[cfg(feature = "hosts")]
    pub fn has_blueprint_input(&self) -> bool {
        !self.blueprint_input.is_empty()
    }
    #[cfg(feature = "hosts")]
    pub fn blueprint_input_parts(
        &mut self,
    ) -> (
        &mut RunSession,
        &mut crate::blueprint_input::BlueprintInputRoutes,
    ) {
        (&mut self.session, &mut self.blueprint_input)
    }
    pub fn observe(&self) -> RunObservation {
        self.session.observe()
    }
    /// Whether the original ordinary tick path has been attempted. Preparation,
    /// observation and controlled debug steps do not set this existing marker.
    pub fn has_started_normal_tick(&self) -> bool {
        self.normal_tick_started
    }
    pub fn tick(
        &mut self,
        delta: Duration,
        host: &mut impl ApplicationHost<I::Asset>,
    ) -> Result<TickReport, String> {
        if let Err(error) = self.input.validate_run(self.session.run_id()) {
            self.stop(host);
            return Err(error);
        }
        self.normal_tick_started = true;
        let result = self.session.tick(delta, host).map_err(|e| e.to_string());
        if matches!(
            self.session.observe().state,
            cell_runtime::RunState::Stopped | cell_runtime::RunState::Faulted
        ) {
            self.input.retire_run(self.session.run_id());
        }
        result
    }
    /// Advance the shared domain/VM driver once. Editor and standalone players
    /// use the same drain, installation, Scene sampling and tick sequence.
    #[cfg(feature = "hosts")]
    pub fn drive_frame(
        &mut self,
        host: &mut crate::application_runtime_host::ApplicationRuntimeHost,
        delta: Duration,
        options: crate::driver::AdvanceOptions,
        epoch: Option<crate::functions::diagnostics::LibraryAdvanceEpoch>,
    ) -> Result<crate::driver::AdvanceReport, crate::driver::AdvanceError> {
        if let Err(message) = self.input.validate_run(self.session.run_id()) {
            // This method is generic over editor/runtime asset views, whereas
            // the supplied shared Host always dispatches neutral domain assets.
            self.session.stop(host);
            self.input.retire_run(self.session.run_id());
            return Err(crate::driver::AdvanceError {
                stage: crate::driver::AdvanceStage::Admission,
                message,
                tick_attempted: false,
                partial_tick: None,
            });
        }
        let outcome =
            crate::driver::advance_session(&mut self.session, host, delta, options, epoch);
        if match &outcome {
            Ok(report) => report.tick.is_some(),
            Err(error) => error.tick_attempted,
        } {
            self.normal_tick_started = true;
        }
        if matches!(
            self.session.observe().state,
            cell_runtime::RunState::Stopped | cell_runtime::RunState::Faulted
        ) {
            self.input.retire_run(self.session.run_id());
        }
        outcome
    }
    pub fn pause(&mut self) -> Result<(), String> {
        #[cfg(feature = "hosts")]
        self.blueprint_input.retire();
        self.session.pause().map_err(|e| e.to_string())
    }
    pub fn resume(&mut self) -> Result<(), String> {
        #[cfg(feature = "hosts")]
        self.blueprint_input.retire();
        self.session.resume().map_err(|e| e.to_string())
    }
    pub fn source_changed(&mut self) {
        self.session.mark_source_stale();
    }
    pub fn stop(&mut self, host: &mut impl ApplicationHost<I::Asset>) {
        self.session.stop(host);
        self.input.retire_run(self.session.run_id());
    }
}
