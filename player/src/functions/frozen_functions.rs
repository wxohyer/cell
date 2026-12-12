//! Exact prepared external implementations, independent of Project discovery.
use super::FunctionExecutionGrant;
use blueprint::{CompiledLibraryCall, LibraryCallError, LibraryCallErrorKind};
use cell_blueprint_function::LibraryCatalogEntry;
use cell_blueprint_function_wasm::ValidatedModule;
use std::sync::Arc;

#[derive(Clone)]
pub struct PreparedFunctionImplementation {
    pub entry: LibraryCatalogEntry,
    pub module: Arc<ValidatedModule>,
    pub grant: FunctionExecutionGrant,
}

#[derive(Clone, Default)]
pub struct PreparedFunctionLibraries {
    pub implementations: Vec<PreparedFunctionImplementation>,
}
impl PreparedFunctionLibraries {
    pub fn is_empty(&self) -> bool {
        self.implementations.is_empty()
    }
    pub fn catalog(&self) -> Vec<LibraryCatalogEntry> {
        self.implementations
            .iter()
            .map(|entry| entry.entry.clone())
            .collect()
    }
    pub fn resolve(
        &self,
        binding: &CompiledLibraryCall,
    ) -> Result<&PreparedFunctionImplementation, LibraryCallError> {
        let source = binding.package_source().ok_or_else(|| {
            LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.package_source",
                "external Task lacks its compiler-resolved exact package source",
            )
        })?;
        let mut matches = self.implementations.iter().filter(|entry| {
            entry.entry.package_source == Some(source)
                && &entry.entry.reference == binding.reference()
                && entry
                    .entry
                    .library
                    .functions
                    .iter()
                    .any(|spec| spec == binding.spec())
        });
        let implementation = matches.next().ok_or_else(LibraryCallError::unavailable)?;
        if matches.next().is_some() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.package_source",
                "ambiguous duplicate exact Task implementation source",
            ));
        }
        if !binding.is_task() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.call_kind",
                "external implementation requires Task dispatch",
            ));
        }
        // Match the actual sealed contract as well as the package catalog.
        // The module has already verified this digest. No per-call hashing.
        let module = &implementation.module;
        let identity = &binding.reference().identity;
        if module.entry(&identity.function_id).is_none_or(|entry| {
            entry.contract_version != identity.contract_version
                || entry.contract_digest != identity.contract_digest
        }) || !module
            .section()
            .library
            .functions
            .iter()
            .any(|spec| spec == binding.spec())
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.module_contract",
                "Task contract differs from the verified module",
            ));
        }
        if !implementation.grant.is_active() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.execution_grant",
                "外部函数包的本次执行授权已失效",
            ));
        }
        implementation
            .grant
            .authorize_call(binding)
            .map_err(|message| {
                LibraryCallError::new(
                    LibraryCallErrorKind::Permission,
                    "cell.library.installation_grant",
                    &message,
                )
            })?;
        Ok(implementation)
    }
}
