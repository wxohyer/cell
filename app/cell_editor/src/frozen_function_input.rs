//! Verified external implementations from one authorized, frozen Project closure.
//! Local execution grants are revocable leases, never author/package data.
use crate::run_input::{FrozenAssetKey, FrozenRunInput};
use blueprint::{CompiledLibraryCall, LibraryCallError, LibraryCallErrorKind};
use blueprint_editor::{LibraryCatalogEntry, LibraryPackageSource};
use cell_blueprint_function::ImplementationRef;
use cell_blueprint_function_wasm::ValidatedModule;
use cell_storage::OperationContext;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const MAX_PACKAGES: usize = 32;
const MAX_DESCRIPTORS: usize = 16 * 1024 * 1024;
const MAX_ARCHIVES: usize = 64 * 1024 * 1024;
const MAX_MODULES: usize = 64 * 1024 * 1024;
const MAX_CALLABLES: usize = 4096;
const MAX_CATALOG_CALLABLES: usize = MAX_PACKAGES * 256;

#[derive(Clone, Debug)]
pub struct FunctionExecutionGrant(Arc<GrantState>);
#[derive(Debug)]
struct GrantState {
    active: AtomicBool,
    generation: u64,
}
impl FunctionExecutionGrant {
    /// Only the trusted application composition root grants local execution.
    pub(crate) fn approved() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let generation = NEXT
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |value| {
                value.checked_add(1)
            })
            .unwrap_or(0);
        Self(Arc::new(GrantState {
            active: AtomicBool::new(generation != 0),
            generation,
        }))
    }
    pub(crate) fn generation(&self) -> u64 {
        self.0.generation
    }
    pub fn is_active(&self) -> bool {
        self.0.active.load(Ordering::Acquire)
    }
    pub(crate) fn revoke(&self) {
        self.0.active.store(false, Ordering::Release);
    }
}

/// Session-local execution approval. It is deliberately absent from Project
/// documents and portable packages; revocation retires every cloned lease.
#[derive(Default)]
pub(crate) struct FunctionExecutionApprovals {
    grants: BTreeMap<(db::ProjectId, String), FunctionExecutionGrant>,
}
impl FunctionExecutionApprovals {
    pub(crate) fn approve(&mut self, project: db::ProjectId, digest: &str) -> Result<(), String> {
        if self.grants.len() >= 256 && !self.grants.contains_key(&(project, digest.into())) {
            return Err("本次应用会话的执行授权已达上限，请先撤销不再使用的授权".into());
        }
        self.grants
            .entry((project, digest.into()))
            .or_insert_with(FunctionExecutionGrant::approved);
        if self
            .grants
            .get(&(project, digest.into()))
            .is_none_or(|grant| !grant.is_active())
        {
            return Err("执行授权身份预算已耗尽".into());
        }
        Ok(())
    }
    pub(crate) fn for_project(
        &self,
        project: db::ProjectId,
    ) -> BTreeMap<String, FunctionExecutionGrant> {
        self.grants
            .iter()
            .filter(|((owner, _), grant)| *owner == project && grant.is_active())
            .map(|((_, digest), grant)| (digest.clone(), grant.clone()))
            .collect()
    }
    pub(crate) fn revoke_project(&mut self, project: db::ProjectId) {
        self.grants.retain(|(owner, _), grant| {
            if *owner == project {
                grant.revoke();
                false
            } else {
                true
            }
        });
    }
    pub(crate) fn revoke(&mut self, project: db::ProjectId, digest: &str) {
        if let Some(grant) = self.grants.remove(&(project, digest.into())) {
            grant.revoke();
        }
    }
}

fn source_key(
    source: blueprint_editor::LibraryPackageSource,
) -> (cell_id::CellId, cell_id::CellId, cell_id::CellId) {
    (source.project, source.asset, source.revision)
}

fn package_source(
    input: &FrozenRunInput,
    key: FrozenAssetKey,
) -> Result<LibraryPackageSource, String> {
    let asset = input.assets.get(&key).ok_or("函数包不在冻结闭包")?;
    let revision = key.pinned.ok_or("函数包来源必须固定确切版本")?;
    if asset.kind != blueprint_editor::function_package_kind()
        || asset.saved_revision != Some(revision)
        || asset.dirty
    {
        return Err("函数包的冻结资源身份或版本不匹配".into());
    }
    Ok(LibraryPackageSource {
        project: input.project.into_raw(),
        asset: key.asset.into_raw(),
        revision: revision.into_raw(),
    })
}

/// Static catalog projection only. No code is compiled or executed here, and
/// every external source is pinned to the actual frozen Project resource.
pub(crate) fn catalog_from_frozen(
    input: &FrozenRunInput,
) -> Result<Vec<LibraryCatalogEntry>, String> {
    let mut entries = Vec::new();
    let mut descriptors = 0usize;
    let mut packages = 0usize;
    for (key, asset) in &input.assets {
        if asset.kind != blueprint_editor::function_package_kind() {
            continue;
        }
        packages += 1;
        descriptors = descriptors
            .checked_add(asset.bytes.len())
            .ok_or("函数包描述预算溢出")?;
        if packages > MAX_PACKAGES || descriptors > MAX_DESCRIPTORS {
            return Err("运行函数包目录超过预算".into());
        }
        let source = package_source(input, *key)?;
        let document = blueprint_editor::decode_function_package_document(&asset.bytes)
            .map_err(|e| e.to_string())?;
        entries.extend(
            document
                .catalog_entries(source)
                .map_err(|e| e.to_string())?,
        );
        if entries.len() > MAX_CATALOG_CALLABLES {
            return Err("运行函数库合同数量超过预算".into());
        }
    }
    Ok(entries)
}

/// Revalidate complete retained archives for only the WASM calls present in the
/// compiled closure. Reads reauthorize exact revision/role and never use latest.
pub(crate) async fn prepare_functions(
    prepared: &crate::run_compile::PreparedRunInput,
    session: &dyn cell_project::ProjectSessionQueryPort,
    grants: &BTreeMap<String, FunctionExecutionGrant>,
    context: OperationContext,
) -> Result<PreparedFunctionLibraries, String> {
    prepare_functions_with_sync(prepared, session, grants, context)
        .await
        .map(|(tasks, _)| tasks)
}
/// One archive validation/read path prepares both independent execution contracts.
pub(crate) async fn prepare_functions_with_sync(
    prepared: &crate::run_compile::PreparedRunInput,
    session: &dyn cell_project::ProjectSessionQueryPort,
    grants: &BTreeMap<String, FunctionExecutionGrant>,
    context: OperationContext,
) -> Result<
    (
        PreparedFunctionLibraries,
        crate::frozen_sync_input::PreparedSyncLibraries,
    ),
    String,
> {
    // The compiler already selected a precise author import. Preserve that
    // same Project/asset/revision when collecting the execution closure.
    let mut required = BTreeSet::new();
    for call in prepared
        .programs
        .values()
        .flat_map(|program| &program.required_library_calls)
    {
        if let ImplementationRef::Wasm {
            package_digest,
            module_digest,
            entry_key,
            ..
        } = &call.reference().implementation
        {
            let source = call
                .package_source()
                .ok_or("外部调用缺少已编译的确切项目包来源")?;
            if source.project != prepared.frozen.project.into_raw() {
                return Err("外部调用编译来源属于其他项目".into());
            }
            required.insert((
                package_digest.clone(),
                module_digest.clone(),
                *entry_key,
                source_key(source),
            ));
        }
    }
    if required.is_empty() {
        return Ok((PreparedFunctionLibraries::default(), Default::default()));
    }
    if required.len() > MAX_CALLABLES {
        return Err("外部函数运行调用集合超过预算".into());
    }
    let input = &prepared.frozen;
    let mut result = PreparedFunctionLibraries::default();
    let mut sync = crate::frozen_sync_input::PreparedSyncLibraries::default();
    let mut archive_bytes = 0usize;
    let mut module_bytes = 0usize;
    let mut modules = BTreeMap::<String, Arc<ValidatedModule>>::new();
    for (key, asset) in &input.assets {
        if asset.kind != blueprint_editor::function_package_kind() {
            continue;
        }
        let source = package_source(input, *key)?;
        let document = blueprint_editor::decode_function_package_document(&asset.bytes)
            .map_err(|e| e.to_string())?;
        if !required.iter().any(|(package, _, _, expected_source)| {
            package == &document.package_digest && *expected_source == source_key(source)
        }) {
            continue;
        }
        let grant = grants
            .get(&document.package_digest)
            .filter(|grant| grant.is_active())
            .ok_or_else(|| {
                format!(
                    "请先批准外部函数包“{}”的本项目执行：{}",
                    document.library.name, document.package_digest
                )
            })?
            .clone();
        archive_bytes = archive_bytes
            .checked_add(document.archive_len as usize)
            .ok_or("函数包归档预算溢出")?;
        if archive_bytes > MAX_ARCHIVES {
            return Err("冻结函数包归档累计超过 64 MiB".into());
        }
        context
            .check(document.archive_len)
            .map_err(|e| e.to_string())?;
        let mut archive = vec![0u8; document.archive_len as usize];
        for chunk in &document.chunks {
            context.check(0).map_err(|e| e.to_string())?;
            let bytes = input
                .read_payload(session, *key, &chunk.role, context.clone())
                .await
                .map_err(|e| e.to_string())?;
            if bytes.len() as u64 != chunk.len || db::BlobId::for_bytes(&bytes) != chunk.blob {
                return Err("函数包分块身份不同于冻结描述".into());
            }
            let start = chunk.offset as usize;
            archive[start..start + bytes.len()].copy_from_slice(&bytes);
        }
        let package = document.read_archive(&archive).map_err(|e| e.to_string())?;
        for entry in document
            .catalog_entries(source)
            .map_err(|e| e.to_string())?
        {
            let ImplementationRef::Wasm {
                package_digest,
                module_digest,
                entry_key,
                ..
            } = &entry.reference.implementation
            else {
                unreachable!()
            };
            if !required.contains(&(
                package_digest.clone(),
                module_digest.clone(),
                *entry_key,
                source_key(source),
            )) {
                continue;
            }
            if matches!(&entry.reference.implementation,ImplementationRef::Wasm{profile,..} if cell_blueprint_function_wasm::section::is_sync_number_profile(profile))
            {
                if !modules.contains_key(module_digest) {
                    let verified = package
                        .modules()
                        .values()
                        .find(|module| module.digest() == module_digest)
                        .ok_or("同步函数不在已核实包中")?;
                    module_bytes = module_bytes
                        .checked_add(verified.bytes().len())
                        .filter(|bytes| *bytes <= MAX_MODULES)
                        .ok_or("冻结模块累计超过64 MiB")?;
                    modules.insert(module_digest.clone(), Arc::new(verified.clone()));
                }
                sync.push(&package, entry, grant.clone()).await?;
                context.check(0).map_err(|e| e.to_string())?;
                continue;
            }
            let module = if let Some(module) = modules.get(module_digest) {
                module.clone()
            } else {
                let verified = package
                    .modules()
                    .values()
                    .find(|module| module.digest() == module_digest)
                    .ok_or("函数实现不在已核实包中")?;
                module_bytes = module_bytes
                    .checked_add(verified.bytes().len())
                    .ok_or("冻结模块预算溢出")?;
                if module_bytes > MAX_MODULES {
                    return Err("冻结运行模块累计超过 64 MiB".into());
                }
                let module = Arc::new(verified.clone());
                modules.insert(module_digest.clone(), module.clone());
                module
            };
            result.implementations.push(PreparedFunctionImplementation {
                entry,
                module,
                grant: grant.clone(),
            });
        }
    }
    for (package, module, entry, expected_source) in required {
        if !result.implementations.iter().any(|implementation| implementation.entry.package_source.is_some_and(|source|source_key(source)==expected_source) && matches!(&implementation.entry.reference.implementation,
            ImplementationRef::Wasm { package_digest,module_digest,entry_key,.. } if package_digest==&package && module_digest==&module && entry_key==&entry)) && !sync.implementations.iter().any(|implementation| implementation.entry.package_source.is_some_and(|source|source_key(source)==expected_source) && matches!(&implementation.entry.reference.implementation,
            ImplementationRef::Wasm {package_digest,module_digest,entry_key,..} if package_digest==&package && module_digest==&module && entry_key==&entry)) {
            return Err("外部函数实现闭包不完整".into());
        }
    }
    if result
        .implementations
        .iter()
        .any(|implementation| !implementation.grant.is_active())
        || sync
            .implementations
            .iter()
            .any(|implementation| !implementation.grant.is_active())
    {
        return Err("函数包执行授权在准备期间被撤销".into());
    }
    Ok((result, sync))
}

#[derive(Clone)]
pub(crate) struct PreparedFunctionImplementation {
    pub entry: LibraryCatalogEntry,
    pub module: Arc<ValidatedModule>,
    pub grant: FunctionExecutionGrant,
}

#[derive(Clone, Default)]
pub struct PreparedFunctionLibraries {
    pub(crate) implementations: Vec<PreparedFunctionImplementation>,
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
    pub(crate) fn resolve(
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
        if !implementation.grant.is_active() {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.execution_grant",
                "外部函数包的本次执行授权已失效",
            ));
        }
        Ok(implementation)
    }
}
