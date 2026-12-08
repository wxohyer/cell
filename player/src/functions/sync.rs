//! Exact certified sync implementations prepared from a verified package and local policy.
use super::FunctionExecutionGrant;
use blueprint::{CompiledLibraryCall, LibraryCallError, LibraryCallErrorKind};
use cell_blueprint_function::LibraryCatalogEntry;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-wasm-runtime"))]
pub use cell_blueprint_function_wasm::sync_reuse::PreparedSyncCode as PlatformCode;
#[cfg(all(not(target_arch = "wasm32"), not(feature = "native-wasm-runtime")))]
#[derive(Clone, Debug)]
pub struct PlatformCode;
#[cfg(all(not(target_arch = "wasm32"), not(feature = "native-wasm-runtime")))]
impl PlatformCode {
    pub fn compile(
        _certificate: &cell_blueprint_function_wasm::sync_policy::CertifiedSyncModule,
    ) -> Result<Self, String> {
        Err("当前构建未启用 native-wasm-runtime，无法准备外部同步 WASM 函数".into())
    }
}
#[cfg(target_arch = "wasm32")]
pub use cell_blueprint_function_wasm::sync_web::PreparedSyncCode as PlatformCode;
use cell_blueprint_function_wasm::{
    package::ValidatedPackage,
    sync_policy::{CertifiedSyncModule, SyncBudget},
};
use std::sync::Arc;
#[derive(Clone)]
pub struct PreparedSyncImplementation {
    pub entry: LibraryCatalogEntry,
    pub certificate: Arc<CertifiedSyncModule>,
    pub code: Arc<PlatformCode>,
    pub grant: FunctionExecutionGrant,
}
#[derive(Clone)]
pub struct PreparedSyncLibraries {
    pub reuse_mode: cell_blueprint_function_wasm::sync_execution::ReuseMode,
    pub implementations: Vec<PreparedSyncImplementation>,
}
impl Default for PreparedSyncLibraries {
    fn default() -> Self {
        Self {
            implementations: Vec::new(),
            reuse_mode: Default::default(),
        }
    }
}
impl PreparedSyncLibraries {
    /// Reuse is a local composition policy, never author/package data.
    pub fn with_reuse_mode(
        reuse_mode: cell_blueprint_function_wasm::sync_execution::ReuseMode,
    ) -> Self {
        Self {
            reuse_mode,
            implementations: Vec::new(),
        }
    }

    /// Frozen application-session execution policy; unrelated to author revisions or grants.
    pub fn reuse_mode(&self) -> cell_blueprint_function_wasm::sync_execution::ReuseMode {
        self.reuse_mode
    }
    pub async fn push(
        &mut self,
        package: &ValidatedPackage,
        entry: LibraryCatalogEntry,
        grant: FunctionExecutionGrant,
    ) -> Result<(), String> {
        if self.implementations.len() >= 64 {
            return Err("冻结同步函数模块超过64个准备预算".into());
        }
        let certificate = Arc::new(
            CertifiedSyncModule::validate(
                package,
                &entry.reference.identity.function_id,
                SyncBudget::default(),
            )
            .map_err(|e| e.to_string())?,
        );
        use sha2::{Digest, Sha256};
        let module_digest = format!("sha256:{:x}", Sha256::digest(certificate.original_bytes()));
        if !matches!(&entry.reference.implementation,cell_blueprint_function::ImplementationRef::Wasm{package_digest,module_digest:actual,entry_key:0,abi_version:1,profile}
            if package_digest==certificate.original_package_digest()&&actual==&module_digest&&cell_blueprint_function_wasm::section::is_sync_number_profile(profile))
        {
            return Err("同步函数冻结实现与原包完整身份不同".into());
        }
        if entry.reference.identity.contract_digest != certificate.contract_digest() {
            return Err("同步函数冻结合同摘要不同于原包".into());
        }
        let code =
            if let Some(existing) = self.implementations.iter().find(|existing| {
                existing.certificate.binding_digest() == certificate.binding_digest()
            }) {
                existing.code.clone()
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                let compiled = PlatformCode::compile(&certificate).map_err(|e| e.to_string())?;
                #[cfg(target_arch = "wasm32")]
                let compiled = PlatformCode::compile(&certificate)
                    .await
                    .map_err(|e| e.to_string())?;
                Arc::new(compiled)
            };
        self.implementations.push(PreparedSyncImplementation {
            entry,
            certificate,
            code,
            grant,
        });
        Ok(())
    }
    pub fn resolve(
        &self,
        binding: &CompiledLibraryCall,
    ) -> Result<&PreparedSyncImplementation, LibraryCallError> {
        let implementation = self
            .implementations
            .iter()
            .find(|entry| {
                binding.package_source().is_some()
                    && entry.entry.package_source == binding.package_source()
                    && &entry.entry.reference == binding.reference()
                    && entry
                        .entry
                        .library
                        .functions
                        .iter()
                        .any(|spec| spec == binding.spec())
            })
            .ok_or_else(LibraryCallError::unavailable)?;
        if !binding.is_sync_number_wasm() {
            return Err(LibraryCallError::unavailable());
        }
        if !implementation.grant.is_active() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.execution_grant",
                "同步函数包当前执行授权已失效",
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

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_blueprint_function::{sync_number::*, *};
    use cell_blueprint_function_wasm::{
        ModuleEntry, ModuleSection, package::PackageFile, section::SYNC_NUMBER_PROFILE, sync_guest,
    };
    fn source(project: u8, asset: u8, revision: u8) -> blueprint_definition::LibraryPackageSource {
        blueprint_definition::LibraryPackageSource {
            project: cell_id::CellId::from_bytes([project; 16]).unwrap(),
            asset: cell_id::CellId::from_bytes([asset; 16]).unwrap(),
            revision: cell_id::CellId::from_bytes([revision; 16]).unwrap(),
        }
    }
    fn package() -> ValidatedPackage {
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        library.functions[0].inputs.truncate(1);
        let section = ModuleSection {
            schema_version: 1,
            abi_version: 1,
            profile: SYNC_NUMBER_PROFILE.into(),
            entries: vec![ModuleEntry {
                function_id: "lerp".into(),
                contract_version: "1.0.0".into(),
                contract_digest: contract_digest(&library, "lerp").unwrap(),
                entry_key: 0,
            }],
            library,
        };
        let module = sync_guest::generate(
            &section,
            &SyncNumberProgram::new(vec![SyncNumberOp::Input]).unwrap(),
        )
        .unwrap();
        cell_blueprint_function_wasm::pack::pack_library(
            vec![PackageFile::new("code/number.wasm", module.bytes().clone())],
            PackageFile::new("license.txt", b"exact-source regression".to_vec()),
            vec![],
        )
        .unwrap()
    }
    fn entry(
        package: &ValidatedPackage,
        source: blueprint_definition::LibraryPackageSource,
    ) -> LibraryCatalogEntry {
        let module = package.modules().values().next().unwrap();
        let spec = &module.section().entries[0];
        LibraryCatalogEntry {
            library: Arc::new(package.library().clone()),
            package_source: Some(source),
            reference: ExactCallableRef {
                identity: CallableIdentity {
                    library: package.library().identity(),
                    function_id: spec.function_id.clone(),
                    contract_version: spec.contract_version.clone(),
                    contract_digest: spec.contract_digest.clone(),
                },
                implementation: ImplementationRef::Wasm {
                    package_digest: package.digest().into(),
                    module_digest: module.digest().into(),
                    entry_key: 0,
                    abi_version: 1,
                    profile: SYNC_NUMBER_PROFILE.into(),
                },
            },
        }
    }
    fn call(
        entry: &LibraryCatalogEntry,
        source: Option<blueprint_definition::LibraryPackageSource>,
    ) -> CompiledLibraryCall {
        CompiledLibraryCall::new(
            entry.reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            Default::default(),
        )
        .unwrap()
        .with_package_source(source)
        .unwrap()
    }
    #[test]
    fn same_digest_sync_sources_are_selected_exactly_without_retargeting_or_recompiling() {
        let package = package();
        let first = entry(&package, source(1, 2, 3));
        let second = entry(&package, source(1, 4, 5));
        let first_grant = FunctionExecutionGrant::approved();
        let second_grant = FunctionExecutionGrant::approved();
        let mut prepared = PreparedSyncLibraries::default();
        pollster::block_on(prepared.push(&package, first.clone(), first_grant.clone())).unwrap();
        pollster::block_on(prepared.push(&package, second.clone(), second_grant.clone())).unwrap();
        assert!(
            Arc::ptr_eq(
                &prepared.implementations[0].code,
                &prepared.implementations[1].code
            ),
            "only original-package/policy-verified immutable compiled code can be shared"
        );
        assert_eq!(
            prepared
                .resolve(&call(&second, second.package_source))
                .unwrap()
                .entry
                .package_source,
            second.package_source
        );
        assert_eq!(
            prepared
                .resolve(&call(&first, first.package_source))
                .unwrap()
                .entry
                .package_source,
            first.package_source
        );
        assert!(prepared.resolve(&call(&second, None)).is_err());
        for wrong in [source(6, 4, 5), source(1, 6, 5), source(1, 4, 6)] {
            assert!(
                prepared.resolve(&call(&second, Some(wrong))).is_err(),
                "every exact identity field matters"
            );
        }
        second_grant.revoke();
        assert_eq!(
            prepared
                .resolve(&call(&second, second.package_source))
                .err()
                .unwrap()
                .kind,
            LibraryCallErrorKind::Permission
        );
        assert!(
            prepared
                .resolve(&call(&first, first.package_source))
                .is_ok(),
            "a revoked source cannot silently bind another active duplicate"
        );
    }
}
