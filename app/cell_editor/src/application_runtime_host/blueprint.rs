//! Pure Blueprint child lifecycles, installed through the same runtime safe point
//! and frozen resource closure as UI/Scene. No author state or Widget is retained.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

pub(super) struct BlueprintInstance {
    pub key: crate::run_input::FrozenAssetKey,
    pub instance: Option<InstanceHandle>,
    pub started: bool,
    pub pending: bool,
}
pub(super) struct BlueprintPlan {
    pub identity: DebugInstallIdentity,
    pub kind: BlueprintPlanKind,
}
pub(super) enum BlueprintPlanKind {
    Create(crate::run_input::FrozenAssetKey, HostTaskHandle),
    Start(OwnerHandle),
    Close(OwnerHandle),
}
impl ApplicationRuntimeHost {
    pub(super) fn blueprint_spec(operation: HostOperation) -> Option<HostOperationSpec> {
        matches!(
            operation,
            HostOperation::BlueprintCreate
                | HostOperation::BlueprintStart
                | HostOperation::BlueprintClose
        )
        .then(|| {
            builtin_operation_specs()
                .into_iter()
                .find(|s| s.operation == operation)
                .unwrap()
        })
    }
    fn enqueue_blueprint(&mut self, plan: BlueprintPlan) -> Result<(), String> {
        if self.blueprint_pending.len() >= 256 {
            return Err("蓝图实例安装请求超出预算".into());
        }
        self.blueprint_pending.push_back(plan);
        Ok(())
    }
    pub(super) fn blueprint_create(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        args: HostValues,
    ) -> Result<HostTaskHandle, String> {
        self.ui.effect_scope(scope).map_err(|e| e.to_string())?;
        let Some(Value::Resource(resource)) = args.get("resource") else {
            return Err("蓝图创建需要资源引用".into());
        };
        if args.len() != 1 || resource.kind != ResourceKind::Blueprint {
            return Err("蓝图创建仅接受 Blueprint 资源".into());
        }
        let key = self
            .input
            .frozen
            .assets
            .keys()
            .copied()
            .find(|key| {
                crate::run_compile::frozen_reference(&self.input.frozen, key.asset, key.pinned).ok()
                    == Some(*resource)
            })
            .ok_or("蓝图资源不在确切冻结闭包")?;
        if !self.input.programs.contains_key(&key) {
            return Err("子蓝图缺少已编译程序".into());
        }
        let ticket = HostTaskHandle {
            instance: scope.instance,
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        self.enqueue_blueprint(BlueprintPlan {
            identity: DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: Some(ticket),
            },
            kind: BlueprintPlanKind::Create(key, ticket),
        })?;
        Ok(ticket)
    }
    pub(super) fn blueprint_command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        args: HostValues,
    ) -> Result<HostValues, String> {
        self.ui.effect_scope(scope).map_err(|e| e.to_string())?;
        let owner = match args.get("instance") {
            Some(Value::Handle(RuntimeHandle::Owner(owner))) => *owner,
            Some(Value::Handle(RuntimeHandle::Instance(instance)))
                if self
                    .blueprint_instances
                    .get(&instance.owner)
                    .is_some_and(|r| r.instance == Some(*instance)) =>
            {
                instance.owner
            }
            _ => return Err("蓝图实例句柄无效".into()),
        };
        if args.len() != 1
            || owner.run != scope.run
            || !self.owners.get(&owner).is_some_and(|(kind, parent)| {
                *kind == OwnerKind::Blueprint
                    && (scope.owner == owner || *parent == Some(scope.owner))
            })
        {
            return Err("只能启动或关闭当前实例及其直接子蓝图".into());
        }
        let record = self
            .blueprint_instances
            .get(&owner)
            .ok_or("蓝图实例已退役")?;
        if record.pending || (operation == HostOperation::BlueprintStart && record.started) {
            return Err("蓝图实例已启动或生命周期操作尚未完成".into());
        }
        let kind = match operation {
            HostOperation::BlueprintStart => BlueprintPlanKind::Start(owner),
            HostOperation::BlueprintClose => BlueprintPlanKind::Close(owner),
            _ => return Err("不支持的蓝图生命周期操作".into()),
        };
        self.enqueue_blueprint(BlueprintPlan {
            identity: DebugInstallIdentity {
                scope: *scope,
                call: call.clone(),
                ticket: None,
            },
            kind,
        })?;
        self.blueprint_instances.get_mut(&owner).unwrap().pending = true;
        Ok(HostValues::new())
    }
    pub(super) fn pump_blueprints(
        &mut self,
        session: &mut RunSession,
        selected: Option<&DebugInstallIdentity>,
    ) -> Result<(), String> {
        let count = self.blueprint_pending.len();
        for _ in 0..count {
            let Some(plan) = self.blueprint_pending.pop_front() else {
                break;
            };
            if selected.is_some_and(|selected| {
                !session.debug_is_installing(selected) || *selected != plan.identity
            }) || (selected.is_none()
                && session.observe().state == RunState::Paused
                && !matches!(plan.kind, BlueprintPlanKind::Close(_)))
            {
                self.blueprint_pending.push_back(plan);
                continue;
            }
            let scope = plan.identity.scope;
            if session
                .validate_handle(RuntimeHandle::Instance(scope.instance))
                .is_err()
            {
                continue;
            }
            match plan.kind {
                BlueprintPlanKind::Create(key, ticket) => {
                    let input = self.input.clone();
                    let owner = match session.create_owner(OwnerKind::Blueprint, Some(scope.owner))
                    {
                        Ok(owner) => owner,
                        Err(e) => {
                            let _ = session.complete_host_task(ticket, Err(e.to_string()));
                            continue;
                        }
                    };
                    let result = (|| {
                        session
                            .prepare_owner(owner, self)
                            .map_err(|e| e.to_string())?;
                        self.blueprint_instances.insert(
                            owner,
                            BlueprintInstance {
                                key,
                                instance: None,
                                started: false,
                                pending: false,
                            },
                        );
                        let instance = prepare_runtime_instance(&input, key, session, self, owner)?
                            .ok_or("子蓝图没有行为实例")?;
                        Ok::<_, String>(instance)
                    })();
                    match result {
                        Ok(_) => {
                            let values = HostValues::from([(
                                "instance".into(),
                                Value::Handle(RuntimeHandle::Owner(owner)),
                            )]);
                            if let Err(e) = session.complete_host_task(ticket, Ok(values)) {
                                let _ = session.destroy_owner(owner, self);
                                return Err(e.to_string());
                            }
                        }
                        Err(e) => {
                            let _ = session.destroy_owner(owner, self);
                            let _ = session.complete_host_task(ticket, Err(e));
                        }
                    }
                }
                BlueprintPlanKind::Start(owner) => {
                    let result = (|| {
                        let instance = self
                            .blueprint_instances
                            .get(&owner)
                            .and_then(|r| r.instance)
                            .ok_or("蓝图实例已退役")?;
                        session
                            .mount_owner(owner, self)
                            .map_err(|e| e.to_string())?;
                        session.start_startup(instance).map_err(|e| e.to_string())?;
                        let record = self
                            .blueprint_instances
                            .get_mut(&owner)
                            .ok_or("蓝图实例已退役")?;
                        record.started = true;
                        record.pending = false;
                        Ok::<_, String>(())
                    })();
                    if let Err(e) = result {
                        let _ = session.destroy_owner(owner, self);
                        let _ = session.report_host_install_failure(scope, e);
                    }
                }
                BlueprintPlanKind::Close(owner) => {
                    session
                        .close_owner(owner, self)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn retire_blueprint(&mut self, owner: OwnerHandle) {
        self.blueprint_instances.remove(&owner);
        self.blueprint_pending.retain(|plan| plan.identity.scope.owner != owner && !matches!(plan.kind, BlueprintPlanKind::Start(target) | BlueprintPlanKind::Close(target) if target == owner));
    }
    pub(super) fn cancel_blueprint_install(
        &mut self,
        identity: &DebugInstallIdentity,
    ) -> Option<OwnerHandle> {
        let mut candidate = None;
        self.blueprint_pending.retain(|plan| {
            if plan.identity != *identity {
                return true;
            }
            if let BlueprintPlanKind::Start(owner) = plan.kind {
                candidate = Some(owner);
            }
            if let BlueprintPlanKind::Close(owner) = plan.kind {
                if let Some(record) = self.blueprint_instances.get_mut(&owner) {
                    record.pending = false;
                }
            }
            false
        });
        candidate
    }
}
