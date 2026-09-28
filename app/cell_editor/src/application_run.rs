//! One application run, independent of author tabs and Project mutation ports.
use crate::run_compile::{PreparedRunInput, RunEntryKind};
use crate::run_input::{FrozenAssetKey, FrozenRunAsset};
use blueprint::{
    CompiledBinding, InstanceHandle, LocalSource, OwnerHandle, RuntimeHandle, RuntimeObjectHandle,
    Value,
};
use cell_runtime::{HostDispatcher, OwnerKind, RunObservation, RunSession, TickReport};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

/// Static adapters build a candidate from frozen bytes and return the exact live
/// source targets. Root checks bindings against this map before any Ready handler.
/// Adapters expose runtime state only; no author command is accepted here.
pub trait ApplicationHost: HostDispatcher {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> Result<Vec<LocalSource>, String>;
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
}

pub struct ApplicationRun {
    input: Arc<PreparedRunInput>,
    session: RunSession,
    application: OwnerHandle,
    root_owner: OwnerHandle,
    root_instance: Option<InstanceHandle>,
}
impl ApplicationRun {
    /// Preparation is transactional for runtime objects: failure stops and retires
    /// every candidate before returning. It never changes a Project resource.
    pub fn start(
        input: Arc<PreparedRunInput>,
        host: &mut impl ApplicationHost,
    ) -> Result<Self, String> {
        let mut session =
            RunSession::new(Default::default(), Default::default()).map_err(|e| e.to_string())?;
        session
            .freeze_resources(input.resources.clone())
            .map_err(|e| e.to_string())?;
        let application = session
            .create_owner(OwnerKind::Application, None)
            .map_err(|e| e.to_string())?;
        let result = (|| {
            session
                .mount_owner(application, host)
                .map_err(|e| e.to_string())?;
            let root_owner = match input.entry {
                RunEntryKind::Blueprint => application,
                RunEntryKind::Ui => session
                    .create_owner(OwnerKind::Ui, Some(application))
                    .map_err(|e| e.to_string())?,
                RunEntryKind::Scene => session
                    .create_owner(OwnerKind::Scene, Some(application))
                    .map_err(|e| e.to_string())?,
            };
            let asset = input
                .frozen
                .assets
                .get(&input.frozen.root)
                .ok_or("冻结主资源缺失")?;
            let program = input.programs.get(&input.frozen.root).cloned();
            let mut resolved = BTreeMap::new();
            if input.entry != RunEntryKind::Blueprint {
                session
                    .prepare_owner(root_owner, host)
                    .map_err(|e| e.to_string())?;
                let sources = host.prepare_asset(root_owner, asset)?;
                if sources.len() > session.limits().objects {
                    return Err("宿主局部目标映射超出预算".into());
                }
                let mut objects = Vec::new();
                for source in sources {
                    if source.owner.project != input.frozen.project.into_raw()
                        || source.owner.resource != asset.key.asset.into_raw()
                    {
                        return Err("宿主局部目标来源不匹配".into());
                    }
                    if program
                        .as_ref()
                        .is_some_and(|program| source.owner != program.owner)
                    {
                        return Err("宿主局部目标定义不匹配".into());
                    }
                    if objects.iter().any(|(existing, _)| *existing == source) {
                        return Err("宿主局部目标映射重复".into());
                    }
                    let object = session
                        .register_local_object(root_owner, source)
                        .map_err(|e| e.to_string())?;
                    objects.push((source, object));
                }
                if let Some(program) = &program {
                    for (binding, value) in &program.bindings {
                        if let CompiledBinding::Local(source) = value {
                            let object = objects
                                .iter()
                                .find(|(candidate, _)| candidate == source)
                                .ok_or("宿主没有创建声明的局部目标")?
                                .1;
                            resolved.insert(*binding, Value::Handle(RuntimeHandle::Object(object)));
                        }
                    }
                }
                host.bind_objects(root_owner, &objects)?;
            }
            let root_instance = program
                .map(|program| {
                    session
                        .register_instance_with_bindings(
                            root_owner,
                            program,
                            Default::default(),
                            resolved,
                            host,
                        )
                        .map_err(|e| e.to_string())
                })
                .transpose()?;
            host.bind_instance(root_owner, root_instance)?;
            if root_owner != application {
                session
                    .mount_owner(root_owner, host)
                    .map_err(|e| e.to_string())?;
            }
            if let Some(instance) = root_instance {
                session.start_startup(instance).map_err(|e| e.to_string())?;
            }
            if input.entry == RunEntryKind::Blueprint {
                session.seal_external_sources();
            }
            Ok((root_owner, root_instance))
        })();
        match result {
            Ok((root_owner, root_instance)) => Ok(Self {
                input,
                session,
                application,
                root_owner,
                root_instance,
            }),
            Err(error) => {
                session.stop(host);
                Err(error)
            }
        }
    }
    pub fn frozen_input(&self) -> &crate::run_input::FrozenRunInput {
        &self.input.frozen
    }
    pub fn root_key(&self) -> FrozenAssetKey {
        self.input.frozen.root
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
    pub fn session(&self) -> &RunSession {
        &self.session
    }
    /// Runtime hosts may schedule work and update runtime variables; they receive
    /// neither a Project writer nor author view lifetime through this accessor.
    pub fn session_mut(&mut self) -> &mut RunSession {
        &mut self.session
    }
    pub fn observe(&self) -> RunObservation {
        self.session.observe()
    }
    pub fn tick(
        &mut self,
        delta: Duration,
        host: &mut impl ApplicationHost,
    ) -> Result<TickReport, String> {
        self.session.tick(delta, host).map_err(|e| e.to_string())
    }
    pub fn pause(&mut self) -> Result<(), String> {
        self.session.pause().map_err(|e| e.to_string())
    }
    pub fn resume(&mut self) -> Result<(), String> {
        self.session.resume().map_err(|e| e.to_string())
    }
    pub fn source_changed(&mut self) {
        self.session.mark_source_stale();
    }
    pub fn stop(&mut self, host: &mut impl ApplicationHost) {
        self.session.stop(host);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_run_tests.rs"]
mod tests;
