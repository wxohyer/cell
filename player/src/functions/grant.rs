//! Local host policy lease. Packages contain no constructor or serialized grant.
use super::{FunctionInstallationLease, installation::ApprovedImplementation};
use blueprint::CompiledLibraryCall;
use cell_blueprint_function::LibraryCatalogEntry;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

#[derive(Clone, Debug)]
pub struct FunctionExecutionGrant(Arc<GrantState>);
#[derive(Debug)]
struct GrantState {
    active: AtomicBool,
    generation: u64,
    installation: Option<(FunctionInstallationLease, ApprovedImplementation)>,
}
impl FunctionExecutionGrant {
    /// Only the trusted application composition root grants local execution.
    pub fn approved() -> Self {
        Self::mint(None)
    }
    /// A release grant is scoped to the exact installed content and callable.
    pub fn approved_for_installation(
        lease: &FunctionInstallationLease,
        entry: &LibraryCatalogEntry,
    ) -> Result<Self, String> {
        let approved = ApprovedImplementation::from_entry(entry)?;
        if !lease.approves(&approved) {
            return Err("该精确函数不在本次发行安装许可中".into());
        }
        Ok(Self::mint(Some((lease.clone(), approved))))
    }
    fn mint(installation: Option<(FunctionInstallationLease, ApprovedImplementation)>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let generation = NEXT
            .try_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_add(1)
            })
            .unwrap_or(0);
        Self(Arc::new(GrantState {
            active: AtomicBool::new(generation != 0),
            generation,
            installation,
        }))
    }
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
    pub fn is_active(&self) -> bool {
        self.0.active.load(Ordering::Acquire)
            && self
                .0
                .installation
                .as_ref()
                .is_none_or(|(lease, _)| lease.is_active())
    }
    pub(crate) fn validate_node_host(&self) -> Result<(), String> {
        if !self.is_active() || self.0.installation.is_some() {
            return Err(
                "node execution requires an active local grant, not a package lease".into(),
            );
        }
        Ok(())
    }
    pub(crate) fn validate_installation(
        &self,
        expected: Option<&FunctionInstallationLease>,
        entry: &LibraryCatalogEntry,
    ) -> Result<(), String> {
        match (&self.0.installation, expected) {
            (None, None) => Ok(()),
            (Some((lease, approved)), Some(expected))
                if self.is_active()
                    && lease.same_installation(expected)
                    && approved == &ApprovedImplementation::from_entry(entry)? =>
            {
                Ok(())
            }
            _ => Err("函数执行许可不属于本次内容、实现或安装代次".into()),
        }
    }
    pub(crate) fn authorize_call(&self, call: &CompiledLibraryCall) -> Result<(), String> {
        if !self.is_active() {
            return Err("函数执行许可已撤销".into());
        }
        if self
            .0
            .installation
            .as_ref()
            .is_some_and(|(_, entry)| !entry.matches_call(call))
        {
            return Err("发行许可与精确函数来源、实现或能力不匹配".into());
        }
        Ok(())
    }
    pub fn revoke(&self) {
        self.0.active.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_invalidates_every_clone_but_never_an_independent_grant() {
        let first = FunctionExecutionGrant::approved();
        let retained = first.clone();
        let second = FunctionExecutionGrant::approved();
        assert_ne!(first.generation(), second.generation());
        assert!(first.is_active() && retained.is_active() && second.is_active());
        retained.revoke();
        retained.revoke();
        assert!(!first.is_active());
        assert!(!retained.is_active());
        assert!(second.is_active());
    }
}
