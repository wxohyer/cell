//! Static saved publication. No execution approval, engine, worker, or author write.
use crate::input::{FrozenRunInput, RunInputLimits, RunReadPolicy};
use blueprint::HostOperationSpec;
use cell_blueprint_function::{ExactCallableRef, ImplementationRef, LibraryTarget};
use cell_project::{
    ProjectEntryRef, ProjectRevision, ProjectSessionPort, SavedResourcePackageExport,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId, BlobId, ProjectId};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_PACKAGES: usize = 32;
const MAX_ARCHIVE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MODULE_BYTES: usize = 64 * 1024 * 1024;
#[doc(hidden)]
pub const MAX_REPORT_BYTES: usize = 4 * 1024 * 1024;
#[doc(hidden)]
pub const RELEASE_REPORT_SCHEMA: &str = "cell.run_release_report";
#[doc(hidden)]
pub const RELEASE_REPORT_VERSION: u32 = 1;

pub struct RunRelease {
    /// Existing CELLPKB1 resource package; the host may save it as .cellpack.
    pub cellpack: Vec<u8>,
    pub report: RunReleaseReport,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseVersion {
    pub asset: AssetId,
    pub revision: AssetRevisionId,
    pub kind: AssetKind,
    pub document: BlobId,
    pub document_bytes: u64,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseModule {
    pub path: String,
    pub digest: String,
    pub bytes: usize,
    pub profile: String,
    pub abi_version: u32,
    pub functions: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ReleaseFunctionPackage {
    pub source: blueprint_editor::LibraryPackageSource,
    pub package_digest: String,
    pub archive_digest: String,
    pub archive_bytes: u64,
    pub license_path: String,
    pub license_digest: BlobId,
    pub license_bytes: usize,
    pub modules: Vec<ReleaseModule>,
    /// All files, including license and data, were validated and remain in archive chunks.
    pub retained_files: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct RunReleaseReport {
    pub schema_id: String,
    pub schema_version: u32,
    pub project: ProjectId,
    pub project_revision: u64,
    pub root: ReleaseVersion,
    pub target: LibraryTarget,
    pub policy: &'static str,
    pub includes_unsaved_author_documents: bool,
    pub creates_execution_approval: bool,
    pub frozen_fingerprint: BlobId,
    pub compiler_fingerprint: BlobId,
    pub cellpack_digest: BlobId,
    pub cellpack_bytes: usize,
    pub exported_asset_count: usize,
    pub required_versions: Vec<ReleaseVersion>,
    /// Exact additional codec snapshots: current mirrors and ownership/reference closure.
    pub additional_saved_versions: Vec<ReleaseVersion>,
    pub ownership_companions: Vec<AssetId>,
    pub builtin_calls: Vec<ExactCallableRef>,
    pub external_packages: Vec<ReleaseFunctionPackage>,
    pub required_host_operations: Vec<String>,
    pub execution_note: &'static str,
}
impl RunReleaseReport {
    pub fn json(&self) -> Result<Vec<u8>, String> {
        if self.schema_id != RELEASE_REPORT_SCHEMA || self.schema_version != RELEASE_REPORT_VERSION
        {
            return Err("发布伴随报告身份或版本无效".into());
        }
        // The immutable report is serialized once into a bounded counter before
        // any output allocation, then into exactly the approved capacity.
        let mut count = ReportByteCount(0);
        serde_json::to_writer_pretty(&mut count, self).map_err(|e| e.to_string())?;
        let mut bytes = Vec::with_capacity(count.0);
        serde_json::to_writer_pretty(&mut bytes, self).map_err(|e| e.to_string())?;
        debug_assert_eq!(bytes.len(), count.0);
        Ok(bytes)
    }
}
#[doc(hidden)]
pub struct ReportByteCount(pub usize);
impl std::io::Write for ReportByteCount {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .filter(|n| *n <= MAX_REPORT_BYTES)
            .ok_or_else(|| std::io::Error::other("发布伴随报告超过 4 MiB"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn check(context: &OperationContext, bytes: u64) -> Result<(), String> {
    context.check(bytes).map_err(|e| e.to_string())
}
fn version(asset: &crate::input::FrozenRunAsset) -> Result<ReleaseVersion, String> {
    let revision = asset.key.pinned.ok_or("发布闭包包含非固定版本")?;
    if asset.author_revision.is_some() || asset.dirty || asset.saved_revision != Some(revision) {
        return Err("发布必须来自已保存的确切版本，不能采用作者草稿".into());
    }
    Ok(ReleaseVersion {
        asset: asset.key.asset,
        revision,
        kind: asset.kind.clone(),
        document: asset.fingerprint,
        document_bytes: asset.bytes.len() as u64,
    })
}
fn references_equal(
    a: &[cell_project::ProjectDomainAssetReference],
    b: &[cell_project::ProjectDomainAssetReference],
) -> bool {
    let keys = |refs: &[cell_project::ProjectDomainAssetReference]| {
        let mut keys: Vec<_> = refs
            .iter()
            .map(|r| (r.asset, r.pinned_revision, format!("{:?}", r.expected_kind)))
            .collect();
        keys.sort();
        keys
    };
    keys(a) == keys(b)
}
#[doc(hidden)]
pub fn verify_export(
    input: &FrozenRunInput,
    export: &SavedResourcePackageExport,
) -> Result<Vec<ReleaseVersion>, String> {
    if export.project != input.project
        || export.revision != input.project_revision
        || export.author_cursor != input.author_cursor
    {
        return Err("资源包不是同一冻结项目与发布修订".into());
    }
    let mut versions = BTreeMap::new();
    for v in &export.versions {
        if versions.insert((v.asset, v.revision), v).is_some() {
            return Err("资源包重复保存版本".into());
        }
    }
    for asset in input.assets.values() {
        let required = version(asset)?;
        let actual = versions
            .remove(&(required.asset, required.revision))
            .ok_or("资源包遗漏冻结保存版本")?;
        if actual.kind != required.kind
            || actual.document != required.document
            || actual.document_bytes != required.document_bytes
            || !references_equal(&actual.references, &asset.references)
        {
            return Err("资源包文档、引用或类型不同于实际编译闭包".into());
        }
        let roles: BTreeMap<_, _> = actual
            .blobs
            .iter()
            .map(|b| (b.role.as_str(), (b.blob, b.len)))
            .collect();
        if roles.len() != actual.blobs.len()
            || roles.len() != asset.blobs.len()
            || asset
                .blobs
                .iter()
                .any(|(role, b)| roles.get(role.as_str()) != Some(&(b.hash, b.bytes)))
        {
            return Err("资源包完整内容/辅助块角色不同于冻结清单".into());
        }
    }
    Ok(versions
        .values()
        .map(|v| ReleaseVersion {
            asset: v.asset,
            revision: v.revision,
            kind: v.kind.clone(),
            document: v.document,
            document_bytes: v.document_bytes,
        })
        .collect())
}

/// One shared budget covers compiled dependencies, saved current mirrors and
/// ownership companions. Sources always come from an actual exported version.
#[derive(Default)]
struct ArchiveBudget {
    packages: usize,
    archive_bytes: u64,
    module_bytes: usize,
    callables: usize,
}

async fn verify_archive_version(
    session: &dyn ProjectSessionPort,
    project: ProjectId,
    revision: ProjectRevision,
    actual: &cell_project::SavedResourcePackageVersion,
    target: LibraryTarget,
    context: &OperationContext,
    budget: &mut ArchiveBudget,
    supports_profile: fn(LibraryTarget, &str) -> bool,
) -> Result<
    (
        ReleaseFunctionPackage,
        Vec<blueprint_editor::LibraryCatalogEntry>,
    ),
    String,
> {
    if budget.packages >= MAX_PACKAGES
        || actual.document_bytes
            > blueprint_editor::function_package_document::FUNCTION_PACKAGE_DOCUMENT_BYTES as u64
    {
        return Err("发布函数包数量或描述文件超过预算".into());
    }
    budget.packages += 1;
    check(context, actual.document_bytes)?;
    let request = cell_project::ProjectSavedAuthorDocumentRequest {
        project,
        asset: actual.asset,
        revision: actual.revision,
        expected_project_revision: revision,
        max_bytes: actual.document_bytes,
    };
    let saved = crate::input::read_with_backoff(context, || {
        session.read_saved_author_document(request.clone(), context.clone())
    })
    .await
    .map_err(|e| e.to_string())?;
    if saved.project != project
        || saved.project_revision != revision
        || saved.asset != actual.asset
        || saved.revision != actual.revision
        || saved.kind != blueprint_editor::function_package_kind()
        || saved.kind != actual.kind
        || saved.hash != actual.document
        || saved.bytes.len() as u64 != actual.document_bytes
        || BlobId::for_bytes(&saved.bytes) != actual.document
        || !references_equal(&saved.references, &actual.references)
    {
        return Err("发布函数包保存文档不同于导出确切版本清单".into());
    }
    let document = blueprint_editor::decode_function_package_document(&saved.bytes)
        .map_err(|e| e.to_string())?;
    let roles: BTreeMap<_, _> = actual
        .blobs
        .iter()
        .map(|b| (b.role.as_str(), (b.blob, b.len)))
        .collect();
    if roles.len() != actual.blobs.len()
        || roles.len() != document.chunks.len() + 1
        || roles.get("content") != Some(&(actual.document, actual.document_bytes))
        || document
            .chunks
            .iter()
            .any(|chunk| roles.get(chunk.role.as_str()) != Some(&(chunk.blob, chunk.len)))
    {
        return Err("发布函数包完整分块角色不同于导出确切版本清单".into());
    }
    budget.archive_bytes = budget
        .archive_bytes
        .checked_add(document.archive_len)
        .filter(|n| *n <= MAX_ARCHIVE_BYTES)
        .ok_or("发布外部归档累计超过 64 MiB")?;
    check(context, budget.archive_bytes)?;
    let length = usize::try_from(document.archive_len).map_err(|_| "归档长度无法在目标平台表达")?;
    let mut archive = vec![0u8; length];
    for chunk in &document.chunks {
        let request = cell_project::ProjectResourceBlobRequest {
            project,
            asset: actual.asset,
            revision: actual.revision,
            role: chunk.role.clone(),
            max_bytes: chunk.len,
            expected_project_revision: Some(revision),
        };
        let read = crate::input::read_with_backoff(context, || {
            if let Some(documents) = session.document_session() {
                documents.read_document_blob(request.clone(), context.clone())
            } else {
                session.read_saved_publication_blob(request.clone(), context.clone())
            }
        })
        .await
        .map_err(|e| e.to_string())?;
        if read.project != project
            || read.project_revision != revision
            || read.asset != actual.asset
            || read.revision != actual.revision
            || read.role != chunk.role
            || read.blob != chunk.blob
            || read.bytes.len() as u64 != chunk.len
            || BlobId::for_bytes(&read.bytes) != chunk.blob
        {
            return Err("发布归档块身份不匹配".into());
        }
        let start = usize::try_from(chunk.offset).map_err(|_| "归档偏移溢出")?;
        let end = start
            .checked_add(read.bytes.len())
            .filter(|end| *end <= archive.len())
            .ok_or("归档分块越界")?;
        archive[start..end].copy_from_slice(&read.bytes);
    }
    // Full ZIP/path/ratio/index/file digests, exact library/type closure,
    // all modules and a separate nonempty license file are checked together.
    let package = document.read_archive(&archive).map_err(|e| e.to_string())?;
    let license = package
        .files()
        .get(&package.manifest().license)
        .ok_or("发布包缺少许可正文")?;
    let mut modules = Vec::new();
    for (path, module) in package.modules() {
        if !supports_profile(target, &module.section().profile) {
            return Err(format!(
                "目标未注册此函数 ABI：{}",
                module.section().profile
            ));
        }
        budget.module_bytes = budget
            .module_bytes
            .checked_add(module.bytes().len())
            .filter(|n| *n <= MAX_MODULE_BYTES)
            .ok_or("发布模块累计超过 64 MiB")?;
        for callable in &module.section().library.functions {
            blueprint_editor::function_library_contract::validate_wasm_callable_in_library(
                &module.section().library,
                callable,
                &module.section().profile,
            )
            .map_err(|e| e.to_string())?;
        }
        modules.push(ReleaseModule {
            path: path.clone(),
            digest: module.digest().into(),
            bytes: module.bytes().len(),
            profile: module.section().profile.clone(),
            abi_version: module.section().abi_version,
            functions: module
                .section()
                .entries
                .iter()
                .map(|e| e.function_id.clone())
                .collect(),
        });
    }
    let source = blueprint_editor::LibraryPackageSource {
        project: saved.project.into_raw(),
        asset: saved.asset.into_raw(),
        revision: saved.revision.into_raw(),
    };
    budget.callables = budget
        .callables
        .checked_add(document.library.functions.len())
        .filter(|n| *n <= 4096)
        .ok_or("发布外部合同数量超过预算")?;
    let entries = document
        .catalog_entries(source)
        .map_err(|e| e.to_string())?;
    Ok((
        ReleaseFunctionPackage {
            source,
            package_digest: package.digest().into(),
            archive_digest: document.archive_sha256,
            archive_bytes: document.archive_len,
            license_path: package.manifest().license.clone(),
            license_digest: BlobId::for_bytes(license),
            license_bytes: license.len(),
            modules,
            retained_files: package.files().keys().cloned().collect(),
        },
        entries,
    ))
}

/// Validate every actual encoded external version, including current mirrors
/// and recursive ownership/reference companions beyond the compiled input.
async fn validate_archives(
    prepared: &crate::compile::CompiledRunInput,
    session: &dyn ProjectSessionPort,
    export: &SavedResourcePackageExport,
    target: LibraryTarget,
    context: &OperationContext,
    supports_profile: fn(LibraryTarget, &str) -> bool,
) -> Result<Vec<ReleaseFunctionPackage>, String> {
    let mut packages = Vec::new();
    let mut implementations = Vec::new();
    let mut budget = ArchiveBudget::default();
    for actual in &export.versions {
        if actual.kind != blueprint_editor::function_package_kind() {
            continue;
        }
        let (report, entries) = verify_archive_version(
            session,
            export.project,
            export.revision,
            actual,
            target,
            context,
            &mut budget,
            supports_profile,
        )
        .await?;
        packages.push(report);
        implementations.extend(entries);
    }
    for program in prepared.programs.values() {
        for call in &program.required_library_calls {
            if matches!(
                call.reference().implementation,
                ImplementationRef::Wasm { .. }
            ) {
                let source = call.type_source().and_then(|s| s.package_source());
                if !implementations.iter().any(|e| {
                    e.reference == *call.reference()
                        && e.library.functions.iter().any(|f| f == call.spec())
                        && source.is_none_or(|source| e.package_source == Some(source))
                }) {
                    return Err("实际编译的外部调用不在完整已验证保存归档中".into());
                }
            }
        }
    }
    Ok(packages)
}

pub async fn publish_saved_main(
    session: &dyn ProjectSessionPort,
    expected: ProjectRevision,
    target: LibraryTarget,
    trusted_host_specs: &[HostOperationSpec],
    contracts: crate::PublishContracts<'_>,
    context: OperationContext,
) -> Result<RunRelease, String> {
    check(&context, 0)?;
    let input = Arc::new(
        crate::input::resolve_main(
            session,
            expected,
            RunReadPolicy::SavedPublished,
            RunInputLimits::default(),
            context.clone(),
        )
        .await
        .map_err(|e| e.to_string())?,
    );
    if input.policy != RunReadPolicy::SavedPublished || input.project_revision != expected {
        return Err("发布来源不是指定保存修订".into());
    }
    for asset in input.assets.values() {
        version(asset)?;
    }
    let prepared =
        crate::compile::prepare_run(input.clone(), trusted_host_specs, contracts.builtin_catalog)?;
    let mut builtins = BTreeMap::new();
    let mut hosts = BTreeSet::new();
    for program in prepared.programs.values() {
        program.validate()?;
        for spec in &program.required_specs {
            if !trusted_host_specs.contains(spec) {
                return Err("编译结果使用了未注册Host合同".into());
            }
            hosts.insert(format!("{:?}@{}", spec.operation, spec.version));
        }
        for call in &program.required_library_calls {
            if let ImplementationRef::Builtin { targets, .. } = &call.reference().implementation {
                if !targets.contains(&target) {
                    return Err("目标不在内置函数精确发行支持集合中".into());
                }
                (contracts.authorize_builtin)(&prepared.library_catalog, call)?;
                builtins.insert(format!("{:?}", call.reference()), call.reference().clone());
            }
        }
    }
    let assets: Vec<_> = input
        .assets
        .keys()
        .map(|k| k.asset)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let companions = session
        .resource_package_companions(&assets, expected)
        .map_err(|e| e.to_string())?;
    let export = cell_project::export_saved_resource_package(
        session,
        &[ProjectEntryRef::Asset {
            id: input.root.asset,
        }],
        expected,
        context.clone(),
    )
    .await
    .map_err(|e| e.to_string())?;
    let additional = verify_export(&input, &export)?;
    let external = validate_archives(
        &prepared,
        session,
        &export,
        target,
        &context,
        contracts.supports_function_profile,
    )
    .await?;
    // Recheck same immutable read baseline after archive/export, without saving
    // or replacing the caller's original expected revision.
    let snapshot = session
        .current_explorer_snapshot()
        .map_err(|e| e.to_string())?;
    if snapshot.project_id != input.project
        || snapshot.generation != expected.value()
        || session.author_cursor().map_err(|e| e.to_string())? != input.author_cursor
    {
        return Err("发布准备期间项目或作者读取游标变化，请重新准备".into());
    }
    check(&context, export.package.bytes.len() as u64)?;
    let required = input
        .assets
        .values()
        .map(version)
        .collect::<Result<Vec<_>, _>>()?;
    let root = version(input.assets.get(&input.root).ok_or("发布根缺失")?)?;
    let report = RunReleaseReport {
        schema_id: RELEASE_REPORT_SCHEMA.into(),
        schema_version: RELEASE_REPORT_VERSION,
        project: input.project,
        project_revision: expected.value(),
        root,
        target,
        policy: "SavedPublished",
        includes_unsaved_author_documents: false,
        creates_execution_approval: false,
        frozen_fingerprint: input.fingerprint,
        compiler_fingerprint: prepared.compiler_fingerprint,
        cellpack_digest: BlobId::for_bytes(&export.package.bytes),
        cellpack_bytes: export.package.bytes.len(),
        exported_asset_count: export.package.asset_count,
        required_versions: required,
        additional_saved_versions: additional,
        ownership_companions: companions,
        builtin_calls: builtins.into_values().collect(),
        external_packages: external,
        required_host_operations: hosts.into_iter().collect(),
        execution_note: "Only immutable saved bytes and static contracts were validated. Any required local execution approval and an actual run remain separate; unsaved author documents, secrets, caches and Runtime state are not exported. Package path/display/tags use the captured current catalog metadata, not fabricated historical metadata.",
    };
    report.json()?;
    Ok(RunRelease {
        cellpack: export.package.bytes,
        report,
    })
}
