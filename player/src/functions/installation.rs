//! Non-serializable permission context for one verified published installation.
//! It is minted by a trusted launch action, never decoded from a package.
use blueprint::{CompiledLibraryCall, RunId};
use blueprint_definition::LibraryPackageSource;
use cell_blueprint_function::{ExactCallableRef, ImplementationRef, LibraryCatalogEntry};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ApprovedImplementation {
    pub source: LibraryPackageSource,
    pub reference: ExactCallableRef,
    pub capabilities: BTreeSet<String>,
}
impl ApprovedImplementation {
    pub(crate) fn from_entry(entry: &LibraryCatalogEntry) -> Result<Self, String> {
        entry.validate()?;
        if !matches!(
            entry.reference.implementation,
            ImplementationRef::Wasm { .. }
        ) {
            return Err("发行执行租约只接收精确外部函数实现".into());
        }
        let spec = entry
            .library
            .functions
            .iter()
            .find(|s| s.id == entry.reference.identity.function_id)
            .ok_or("发行函数合同缺失")?;
        // Catalog validation checks structure and declared digest shape. Bind
        // the local lease to the actual ABI, including parameter defaults.
        let digest = cell_blueprint_function::contract_digest(&entry.library, &spec.id)
            .map_err(|error| error.to_string())?;
        if digest != entry.reference.identity.contract_digest {
            return Err("发行执行许可的实际合同与声明摘要不一致".into());
        }
        Ok(Self {
            source: entry
                .package_source
                .ok_or("发行执行许可缺少精确函数包来源")?,
            reference: entry.reference.clone(),
            capabilities: spec.capabilities.iter().cloned().collect(),
        })
    }
    pub(crate) fn matches_call(&self, call: &CompiledLibraryCall) -> bool {
        call.package_source() == Some(self.source)
            && call.reference() == &self.reference
            && call.spec().capabilities.len() == self.capabilities.len()
            && call
                .spec()
                .capabilities
                .iter()
                .all(|capability| self.capabilities.contains(capability))
    }
}
#[derive(Debug)]
struct InstallationState {
    content_id: [u8; 32],
    generation: u64,
    active: AtomicBool,
    run: Mutex<Option<RunId>>,
    allowed: Vec<ApprovedImplementation>,
}
#[derive(Clone, Debug)]
pub struct FunctionInstallationLease(Arc<InstallationState>);
impl FunctionInstallationLease {
    /// `allowed` comes from validated package implementations actually required
    /// by the verified content, after the local launch policy has approved them.
    pub fn new(content_id: [u8; 32], allowed: &[LibraryCatalogEntry]) -> Result<Self, String> {
        if allowed.len() > 4096 {
            return Err("发行许可条目超过预算".into());
        }
        let mut entries = Vec::new();
        for entry in allowed {
            let entry = ApprovedImplementation::from_entry(entry)?;
            if !entries.contains(&entry) {
                entries.push(entry);
            }
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let generation = NEXT
            .try_update(Ordering::AcqRel, Ordering::Acquire, |v| v.checked_add(1))
            .map_err(|_| "发行安装代次耗尽")?;
        Ok(Self(Arc::new(InstallationState {
            content_id,
            generation,
            active: AtomicBool::new(true),
            run: Mutex::new(None),
            allowed: entries,
        })))
    }
    pub fn content_id(&self) -> [u8; 32] {
        self.0.content_id
    }
    pub fn generation(&self) -> u64 {
        self.0.generation
    }
    pub fn is_active(&self) -> bool {
        self.0.active.load(Ordering::Acquire)
    }
    pub fn revoke(&self) {
        self.0.active.store(false, Ordering::Release);
    }
    pub(crate) fn same_installation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn approves(&self, entry: &ApprovedImplementation) -> bool {
        self.is_active() && self.0.allowed.contains(entry)
    }
    pub(crate) fn claim_run(&self, run: RunId) -> Result<(), String> {
        let mut current = self.0.run.lock().map_err(|_| "发行执行上下文已失效")?;
        if !self.is_active() {
            return Err("发行执行租约已撤销，请重新准备作品".into());
        }
        match *current {
            None => {
                *current = Some(run);
                Ok(())
            }
            Some(old) if old == run => Ok(()),
            Some(_) => Err("发行准备输入已绑定另一运行，不能复用许可".into()),
        }
    }
    pub(crate) fn validate_run(&self, run: RunId) -> Result<(), String> {
        let current = self.0.run.lock().map_err(|_| "发行执行上下文已失效")?;
        if self.is_active() && *current == Some(run) {
            Ok(())
        } else {
            Err("发行执行租约或运行代次已失效".into())
        }
    }
    pub(crate) fn retire_run(&self, run: RunId) {
        match self.0.run.lock() {
            Ok(current) if *current == Some(run) => self.revoke(),
            Err(_) => self.revoke(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::functions::FunctionExecutionGrant;
    use cell_blueprint_function::ImplementationRef;
    fn entry() -> LibraryCatalogEntry {
        let package = cell_blueprint_function_wasm::package::read_zip(include_bytes!(
            "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
        ))
        .unwrap();

        LibraryCatalogEntry {
            library: Arc::new(package.library().clone()),
            package_source: Some(LibraryPackageSource {
                project: cell_id::CellId::from_bytes([1; 16]).unwrap(),
                asset: cell_id::CellId::from_bytes([2; 16]).unwrap(),
                revision: cell_id::CellId::from_bytes([3; 16]).unwrap(),
            }),
            reference: package.callable_ref("lerp").unwrap(),
        }
    }
    #[test]
    fn exact_content_callable_capabilities_and_installation_are_not_transferable() {
        let entry = entry();
        let first = FunctionInstallationLease::new([1; 32], std::slice::from_ref(&entry)).unwrap();
        let second = FunctionInstallationLease::new([2; 32], std::slice::from_ref(&entry)).unwrap();
        let grant = FunctionExecutionGrant::approved_for_installation(&first, &entry).unwrap();
        assert!(grant.validate_installation(Some(&first), &entry).is_ok());
        assert!(grant.validate_installation(Some(&second), &entry).is_err());
        let same_content_new_install =
            FunctionInstallationLease::new([1; 32], std::slice::from_ref(&entry)).unwrap();
        assert_ne!(first.generation(), same_content_new_install.generation());
        assert!(
            grant
                .validate_installation(Some(&same_content_new_install), &entry)
                .is_err()
        );
        assert!(grant.validate_installation(None, &entry).is_err());
        assert!(
            FunctionExecutionGrant::approved()
                .validate_installation(Some(&first), &entry)
                .is_err()
        );
        let mut other_source = entry.clone();
        other_source.package_source.as_mut().unwrap().revision =
            cell_id::CellId::from_bytes([4; 16]).unwrap();
        assert!(
            grant
                .validate_installation(Some(&first), &other_source)
                .is_err()
        );
        assert!(FunctionExecutionGrant::approved_for_installation(&first, &other_source).is_err());
        first.revoke();
        assert!(!grant.is_active());
        assert!(FunctionExecutionGrant::approved_for_installation(&first, &entry).is_err());
    }

    #[test]
    fn changed_entry_or_contract_cannot_borrow_a_valid_grant() {
        let entry = entry();
        let lease = FunctionInstallationLease::new([1; 32], std::slice::from_ref(&entry)).unwrap();
        let grant = FunctionExecutionGrant::approved_for_installation(&lease, &entry).unwrap();
        assert!(grant.validate_node_host().is_err());

        let mut redirected = entry.clone();
        let ImplementationRef::Wasm { entry_key, .. } = &mut redirected.reference.implementation
        else {
            unreachable!()
        };
        *entry_key ^= 1;
        let mut altered = entry.clone();
        Arc::make_mut(&mut altered.library)
            .functions
            .iter_mut()
            .find(|spec| spec.id == "lerp")
            .unwrap()
            .inputs[0]
            .key = "different".into();

        for candidate in [redirected, altered] {
            candidate.validate().unwrap();
            assert!(
                grant
                    .validate_installation(Some(&lease), &candidate)
                    .is_err()
            );
            assert!(FunctionExecutionGrant::approved_for_installation(&lease, &candidate).is_err());
        }
        assert!(grant.validate_installation(Some(&lease), &entry).is_ok());
    }

    #[test]
    fn a_valid_changed_wasm_package_digest_cannot_reuse_the_installation() {
        let entry = entry();
        let lease = FunctionInstallationLease::new([1; 32], std::slice::from_ref(&entry)).unwrap();
        let grant = FunctionExecutionGrant::approved_for_installation(&lease, &entry).unwrap();
        assert!(grant.validate_installation(Some(&lease), &entry).is_ok());

        let mut changed = entry.clone();
        let ImplementationRef::Wasm { package_digest, .. } = &mut changed.reference.implementation
        else {
            panic!("fixture must contain a real WASM implementation");
        };
        let replacement = format!("sha256:{}", "a".repeat(64));
        assert_ne!(*package_digest, replacement);
        *package_digest = replacement;
        changed.validate().unwrap();
        assert!(grant.validate_installation(Some(&lease), &changed).is_err());
        assert!(FunctionExecutionGrant::approved_for_installation(&lease, &changed).is_err());
        assert!(grant.validate_installation(Some(&lease), &entry).is_ok());
    }

    #[test]
    fn a_valid_changed_wasm_module_digest_cannot_reuse_the_installation() {
        let entry = entry();
        let lease = FunctionInstallationLease::new([1; 32], std::slice::from_ref(&entry)).unwrap();
        let grant = FunctionExecutionGrant::approved_for_installation(&lease, &entry).unwrap();
        assert!(grant.validate_installation(Some(&lease), &entry).is_ok());

        let mut changed = entry.clone();
        let ImplementationRef::Wasm { module_digest, .. } = &mut changed.reference.implementation
        else {
            panic!("fixture must contain a real WASM implementation");
        };
        let replacement = format!("sha256:{}", "b".repeat(64));
        assert_ne!(*module_digest, replacement);
        *module_digest = replacement;
        changed.validate().unwrap();
        assert!(grant.validate_installation(Some(&lease), &changed).is_err());
        assert!(FunctionExecutionGrant::approved_for_installation(&lease, &changed).is_err());
        assert!(grant.validate_installation(Some(&lease), &entry).is_ok());
    }
}
