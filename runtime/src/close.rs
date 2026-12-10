//! Synchronous lifecycle cleanup, outside normal business input and scheduling.
use crate::{bridge::RuntimeHost, *};
use blueprint::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub struct CloseReport {
    pub already_closed: bool,
    pub handlers: usize,
    pub steps: u64,
    pub faults: usize,
}
impl RunSession {
    /// Ready Owners deliver exact owner lifecycle handlers once before retirement.
    /// Preparing candidates retire silently. Paused runs still perform cleanup.
    /// Cleanup shares one frame-step / allocation budget across the entire subtree,
    /// rejects async nodes before their effects, and never runs the business queue.
    pub fn close_owner(
        &mut self,
        owner: OwnerHandle,
        host: &mut dyn HostDispatcher,
    ) -> RuntimeResult<CloseReport> {
        if self.cleanup_owner.is_some() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "recursive owner cleanup is forbidden",
            ));
        }
        if owner.run != self.run {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "foreign closing owner",
            ));
        }
        let Some(record) = self.owners.records.get(&owner.owner) else {
            return Ok(CloseReport {
                already_closed: true,
                ..Default::default()
            });
        };
        if record.handle != owner {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidHandle,
                "stale closing owner generation",
            ));
        }
        let descendants = self.owners.descendants(owner);
        let ready = descendants
            .iter()
            .filter(|handle| self.owners.records[&handle.owner].state == OwnerState::Ready)
            .copied()
            .collect::<BTreeSet<_>>();
        let ids = descendants
            .iter()
            .map(|handle| handle.owner)
            .collect::<BTreeSet<_>>();
        for handle in &descendants {
            self.owners.records.get_mut(&handle.owner).unwrap().state = OwnerState::Closing;
            self.bytes.retire_owner(*handle);
        }
        self.cancel_owner_work(&ids, host);
        let mut report = CloseReport::default();
        let mut allocated = 0usize;
        for handle in descendants
            .iter()
            .rev()
            .filter(|handle| ready.contains(handle))
        {
            let event = match self.owners.records[&handle.owner].kind {
                OwnerKind::Blueprint => "blueprint.closed",
                OwnerKind::Ui => "ui.unmount",
                OwnerKind::Scene => "scene.closed",
                OwnerKind::Prefab => "prefab.closed",
                OwnerKind::Effect => "effect.closed",
                OwnerKind::Application => continue,
            };
            self.cleanup_owner = Some(*handle);
            let instances = self
                .instances
                .values()
                .filter(|instance| instance.handle.owner == *handle)
                .map(|instance| instance.handle)
                .collect::<Vec<_>>();
            for instance in instances {
                let handlers = match self.host_handlers(instance, event, None) {
                    Ok(handlers) => handlers,
                    Err(error) => {
                        self.diagnose(error);
                        report.faults += 1;
                        continue;
                    }
                };
                let prepared = self.instances[&instance.instance].prepared.clone();
                for (_, handler) in handlers {
                    report.handlers += 1;
                    let scope = InvocationScope {
                        run: self.run,
                        owner: *handle,
                        instance,
                        invocation: SystemIdGenerator.generate(),
                        task: SystemIdGenerator.generate(),
                    };
                    let remaining = self
                        .limits
                        .frame_steps
                        .saturating_sub(report.steps as usize);
                    let result = (|| {
                        if remaining == 0 {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::Budget,
                                "synchronous close step budget exhausted",
                            ));
                        }
                        let mut limits = self.execution_limits;
                        limits.steps = limits.steps.min(remaining as u64);
                        let mut vm = ProgramInvocation::new_synchronous_prepared(
                            prepared.clone(),
                            handler.entry,
                            scope,
                            Default::default(),
                            limits,
                        )
                        .map_err(crate::instance::invocation_constructor_error)?;
                        let retained = vm.retained_bytes();
                        if self.live_bytes().saturating_add(retained) > self.limits.live_bytes {
                            return Err(RuntimeError::new(
                                RuntimeErrorKind::Budget,
                                "synchronous close live allocation exceeded",
                            ));
                        }
                        let step = {
                            let mut bridge = RuntimeHost {
                                session: self,
                                dispatcher: host,
                            };
                            vm.step(&mut bridge, remaining.min(u32::MAX as usize) as u32)
                        };
                        self.inflight_allocation = None;
                        report.steps += u64::from(step.steps_consumed.max(1));
                        allocated = allocated.saturating_add(vm.retained_bytes());
                        let state = step.state;
                        let failure = if allocated > self.limits.allocation_bytes_per_tick
                            || self.live_bytes().saturating_add(vm.retained_bytes())
                                > self.limits.live_bytes
                        {
                            Some("synchronous close allocation budget exceeded".into())
                        } else {
                            match state {InvocationState::Completed(_)=>None,InvocationState::Faulted(message)=>Some(message),_=>Some("synchronous cleanup cannot yield, suspend or queue lifecycle work".into())}
                        };
                        if let Some(message) = failure {
                            let source = vm.source_location();
                            let mut bridge = RuntimeHost {
                                session: self,
                                dispatcher: host,
                            };
                            vm.cancel(&mut bridge);
                            let mut error = RuntimeError::new(RuntimeErrorKind::Host, message);
                            error.source = source.map(Box::new);
                            error.library_error = vm.library_error().cloned().map(Box::new);
                            return Err(error);
                        }
                        Ok(())
                    })();
                    if let Err(mut error) = result {
                        error.scope = Some(Box::new(scope));
                        self.diagnose(error);
                        report.faults += 1;
                    }
                }
            }
        }
        self.cleanup_owner = Some(owner);
        let retired = self.destroy_owner(owner, host);
        self.cleanup_owner = None;
        retired?;
        Ok(report)
    }
}
