//! Bounded App ownership of the existing certified backend. Never relabel a runtime.
use crate::functions::FunctionExecutionGrant;
use crate::functions::PlatformCode;
use blueprint::OwnerHandle;
use cell_blueprint_function_wasm::sync_execution::{
    CallIdentity, CallScope, ReuseMode, Statistics, SyncError,
};
#[cfg(not(target_arch = "wasm32"))]
use cell_blueprint_function_wasm::sync_reuse::NativeSyncRuntime as PlatformRuntime;
#[cfg(target_arch = "wasm32")]
use cell_blueprint_function_wasm::sync_web::WebSyncRuntime as PlatformRuntime;
use std::sync::Arc;

pub(crate) struct RuntimeLease {
    pub runtime: PlatformRuntime,
    scope: CallScope,
    owner: OwnerHandle,
    grant: FunctionExecutionGrant,
}
pub(crate) struct SyncInstanceFactory {
    mode: ReuseMode,
    idle: Option<RuntimeLease>,
    retired: Statistics,
}
pub fn sum(mut a: Statistics, b: Statistics) -> Statistics {
    a.instances_created = a.instances_created.saturating_add(b.instances_created);
    a.instances_reused = a.instances_reused.saturating_add(b.instances_reused);
    a.instances_discarded = a.instances_discarded.saturating_add(b.instances_discarded);
    a.calls_completed = a.calls_completed.saturating_add(b.calls_completed);
    a.idle_instances += b.idle_instances;
    a
}
impl SyncInstanceFactory {
    pub fn new(mode: ReuseMode) -> Self {
        Self {
            mode,
            idle: None,
            retired: Statistics::default(),
        }
    }
    pub fn discard(&mut self, mut lease: RuntimeLease) {
        lease.runtime.retire_idle();
        self.retired = sum(self.retired, lease.runtime.statistics());
    }
    pub fn retire(&mut self) {
        if let Some(lease) = self.idle.take() {
            self.discard(lease);
        }
    }
    pub fn retire_owner(&mut self, owner: OwnerHandle) {
        if self.idle.as_ref().is_some_and(|lease| lease.owner == owner) {
            self.retire();
        }
    }
    pub fn retire_revoked(&mut self) {
        if self
            .idle
            .as_ref()
            .is_some_and(|lease| !lease.grant.is_active())
        {
            self.retire();
        }
    }
    pub fn checkout(
        &mut self,
        code: Arc<PlatformCode>,
        identity: &CallIdentity,
        owner: OwnerHandle,
        grant: FunctionExecutionGrant,
    ) -> Result<RuntimeLease, SyncError> {
        let scope = identity.reuse_scope();
        if let Some(lease) = self.idle.take() {
            if self.mode == ReuseMode::QualifiedOneSlot
                && lease.scope == scope
                && lease.owner == owner
                && lease.grant.is_active()
            {
                return Ok(lease);
            }
            self.discard(lease);
        }
        Ok(RuntimeLease {
            runtime: PlatformRuntime::from_prepared(code, identity.clone(), self.mode)?,
            scope,
            owner,
            grant,
        })
    }
    pub fn finish(&mut self, lease: RuntimeLease, success: bool) {
        if success && lease.grant.is_active() && self.mode == ReuseMode::QualifiedOneSlot {
            // A synchronous call is exclusive; the slot was taken before guest entry.
            debug_assert!(self.idle.is_none());
            self.idle = Some(lease);
        } else {
            self.discard(lease);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn statistics(&self) -> Statistics {
        sum(
            self.retired,
            self.idle
                .as_ref()
                .map(|lease| lease.runtime.statistics())
                .unwrap_or_default(),
        )
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "sync_instance_factory_tests.rs"]
mod tests;
