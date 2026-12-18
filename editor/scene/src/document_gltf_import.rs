//! Resolve the shared conversion graph into one author command for a document project.

use std::collections::BTreeMap;

use cell_3d_tools::{BlobSink, ImportError, ImportFuture, SourceResolver};
use cell_id::{CellId, IdGenerator, NamespacedIdGenerator};
use cell_project::{
    ImportAssetIdentity, ImportAssetTarget, ImportDocumentContext,
    PROJECT_DOCUMENT_IMPORT_MAX_ASSETS, PROJECT_DOCUMENT_IMPORT_MAX_BYTES,
    PROJECT_DOCUMENT_RESOURCE_MAX_BYTES, ProjectCommand, ProjectCommandId,
    ProjectDocumentBlobImport, ProjectDocumentResourceImport, ProjectDomainAdapter,
    ProjectSessionErrorCode, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use db::{
    AssetId, AssetImport, AssetKind, AssetPath, AssetRevisionId, BlobId, BlobReference, ProjectId,
};

use crate::{
    GltfImportError, GltfImportProfile, ImportRecordAdapter, MAX_GLTF_INPUT_BYTES,
    MAX_SELF_CONTAINED_GLB_BYTES, PrefabProjectAdapter, ThreeDResourceAdapter,
    glb_import::{NoExternalDependencies, check_context, declares_node_animation, validate_input},
    import_sink::sink_error,
    static_import::{convert_gltf, gltf_candidates},
};

pub struct DocumentGltfImportTarget {
    pub project: ProjectId,
    pub command: ProjectCommandId,
    pub directory: Option<AssetPath>,
}

#[derive(Debug, serde::Serialize)]
pub struct ImportedGltfAsset {
    pub id: AssetId,
    pub kind: AssetKind,
    pub path: AssetPath,
    pub display_name: String,
    pub revision: AssetRevisionId,
}

pub struct PreparedDocumentGltfImport {
    pub command: ProjectCommand,
    pub prefab: AssetId,
    pub assets: Vec<ImportedGltfAsset>,
}

/// Convert one self-contained GLB 2.0 (up to 64 MiB). The returned command has
/// no side effects until it is executed on the same project at the original baseline.
pub async fn prepare_document_glb_import(
    bytes: &[u8],
    source_name: &str,
    target: DocumentGltfImportTarget,
    context: OperationContext,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    validate_input(bytes, source_name, true)?;
    prepare_document_gltf_import_inner(
        bytes,
        source_name,
        &mut NoExternalDependencies,
        MAX_SELF_CONTAINED_GLB_BYTES,
        target,
        context,
    )
    .await
}

/// Convert a glTF/GLB package through the caller's authorized bounded resolver.
pub async fn prepare_document_gltf_import(
    bytes: &[u8],
    source_name: &str,
    resolver: &mut impl SourceResolver,
    target: DocumentGltfImportTarget,
    context: OperationContext,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    validate_input(bytes, source_name, false)?;
    prepare_document_gltf_import_inner(
        bytes,
        source_name,
        resolver,
        MAX_GLTF_INPUT_BYTES,
        target,
        context,
    )
    .await
}

async fn prepare_document_gltf_import_inner(
    bytes: &[u8],
    source_name: &str,
    resolver: &mut impl SourceResolver,
    input_budget: u64,
    target: DocumentGltfImportTarget,
    context: OperationContext,
) -> Result<PreparedDocumentGltfImport, GltfImportError> {
    check_context(&context, bytes.len() as u64)?;
    let namespace = format!("{}:{}", target.project, target.command);
    let ids = NamespacedIdGenerator::new(*target.command.as_raw());
    let root = ids.derive_raw(format!("{namespace}/gltf"));
    let ids = NamespacedIdGenerator::new(root);
    let mut local_ids = SourceObjectIds { ids, next: 0 };
    let mut options = GltfImportProfile::Standard.options(namespace, source_name, input_budget);
    options.limits.max_output_bytes = options
        .limits
        .max_output_bytes
        .min(PROJECT_DOCUMENT_IMPORT_MAX_BYTES as u64);
    options.limits.max_assets = options
        .limits
        .max_assets
        .min(PROJECT_DOCUMENT_IMPORT_MAX_ASSETS - 1);
    let mut sink = DocumentBlobSink::default();
    let draft = convert_gltf(
        bytes,
        &options,
        resolver,
        &mut sink,
        &mut local_ids,
        &context,
        declares_node_animation(bytes),
    )
    .await?;
    if draft.statistics.output_bytes != sink.bytes
        || draft.statistics.output_blobs != sink.chunks
        || draft.statistics.output_assets != draft.assets.len() as u64 + 1
    {
        return Err(invalid(
            "converter output statistics do not match retained results",
        ));
    }
    let candidates = gltf_candidates(draft, &options)?;
    let identities: BTreeMap<_, _> = candidates
        .iter()
        .map(|candidate| {
            let key = candidate.key.as_str();
            (
                candidate.key.clone(),
                (
                    ids.derive(format!("asset/{key}")),
                    ids.derive(format!("revision/{key}")),
                ),
            )
        })
        .collect();
    let mut uses = BTreeMap::<_, usize>::new();
    let mut total = 0;
    for block in candidates.iter().flat_map(|candidate| &candidate.blocks) {
        *uses.entry(block.blob).or_default() += 1;
        total += block.len;
    }
    if total > options.limits.max_output_bytes {
        return Err(ImportError::Budget("candidate blob bytes").into());
    }
    let folder = format!("import-{}", root.as_uuid().simple());
    let directory = match target.directory {
        Some(path) => format!("{}/{folder}", path.as_str()),
        None => folder,
    };
    let resources = ThreeDResourceAdapter::new();
    let prefab_adapter = PrefabProjectAdapter::new();
    let record = ImportRecordAdapter::new();
    let mut inputs = Vec::with_capacity(candidates.len());
    let mut assets = Vec::with_capacity(candidates.len());
    let mut prefab = None;
    for candidate in candidates {
        check_context(&context, total)?;
        let (asset, revision) = identities[&candidate.key];
        let identity = ImportAssetIdentity {
            asset,
            revision: Some(revision),
        };
        let bindings = candidate
            .bindings
            .into_iter()
            .map(|(slot, binding)| {
                let ImportAssetTarget::Candidate { key, pinned } = binding else {
                    return Err(invalid("unexpected non-local glTF candidate binding"));
                };
                let &(asset, revision) = identities
                    .get(&key)
                    .ok_or_else(|| invalid("unresolved glTF candidate binding"))?;
                Ok((
                    slot,
                    ImportAssetIdentity {
                        asset,
                        revision: pinned.then_some(revision),
                    },
                ))
            })
            .collect::<Result<_, GltfImportError>>()?;
        let manifest: Vec<_> = candidate
            .blocks
            .into_iter()
            .map(|block| BlobReference {
                role: block.role,
                blob: block.blob,
                len: block.len,
            })
            .collect();
        let adapter: &dyn ProjectDomainAdapter = match candidate.kind {
            AssetKind::Prefab => {
                if prefab.replace(asset).is_some() {
                    return Err(invalid("converter produced multiple Prefabs"));
                }
                &prefab_adapter
            }
            AssetKind::Custom(_) => &record,
            _ => &resources,
        };
        let bytes = adapter
            .prepare_import_document(
                &candidate.document,
                &ImportDocumentContext {
                    destination_project: Some(target.project),
                    identity,
                    kind: &candidate.kind,
                    blobs: &manifest,
                    bindings: &bindings,
                },
            )
            .map_err(sink_error)?;
        let resource_bytes = manifest
            .iter()
            .try_fold(bytes.len() as u64, |sum, block| sum.checked_add(block.len));
        if resource_bytes.is_none_or(|bytes| bytes > PROJECT_DOCUMENT_RESOURCE_MAX_BYTES as u64) {
            return Err(document_import_budget(format!(
                "资源“{}”的正文与附件合计超过 {} MiB",
                candidate.display_name,
                PROJECT_DOCUMENT_RESOURCE_MAX_BYTES >> 20
            )));
        }
        total += bytes.len() as u64;
        if total > options.limits.max_output_bytes {
            return Err(document_import_budget(format!(
                "转换后的资源批次超过 {} MiB，请拆分模型后再导入",
                options.limits.max_output_bytes >> 20
            )));
        }
        let blobs = manifest
            .into_iter()
            .map(|reference| {
                let remaining = uses
                    .get_mut(&reference.blob)
                    .ok_or_else(|| invalid("unknown converter block role"))?;
                *remaining -= 1;
                let bytes = if *remaining == 0 {
                    sink.blobs.remove(&reference.blob)
                } else {
                    sink.blobs.get(&reference.blob).cloned()
                }
                .filter(|bytes| bytes.len() as u64 == reference.len)
                .ok_or_else(|| invalid("converter references an unavailable block"))?;
                Ok(ProjectDocumentBlobImport { reference, bytes })
            })
            .collect::<Result<_, GltfImportError>>()?;
        let path = AssetPath::new(format!("{directory}/{}", candidate.path.as_str()))
            .map_err(|error| GltfImportError::InvalidInput(error.to_string()))?;
        assets.push(ImportedGltfAsset {
            id: asset,
            kind: candidate.kind.clone(),
            path: path.clone(),
            display_name: candidate.display_name.clone(),
            revision,
        });
        inputs.push(ProjectDocumentResourceImport {
            asset: AssetImport {
                id: asset,
                kind: candidate.kind,
                path,
                display_name: candidate.display_name,
                tags: Default::default(),
                message: format!("Import {source_name}"),
                bytes,
            },
            revision,
            blobs,
        });
    }
    check_context(&context, total)?;
    Ok(PreparedDocumentGltfImport {
        command: ProjectCommand::ImportDocumentResources { resources: inputs },
        prefab: prefab.ok_or_else(|| invalid("converter did not produce a Prefab"))?,
        assets,
    })
}

#[derive(Default)]
struct DocumentBlobSink {
    blobs: BTreeMap<BlobId, Vec<u8>>,
    bytes: u64,
    chunks: u64,
}

impl BlobSink for DocumentBlobSink {
    fn emit<'a>(&'a mut self, bytes: &'a [u8]) -> ImportFuture<'a, BlobId> {
        Box::pin(async move {
            let blob = BlobId::for_bytes(bytes);
            self.bytes += bytes.len() as u64;
            self.chunks += 1;
            self.blobs.entry(blob).or_insert_with(|| bytes.to_vec());
            Ok(blob)
        })
    }
}

struct SourceObjectIds {
    ids: NamespacedIdGenerator,
    next: u64,
}

impl IdGenerator for SourceObjectIds {
    fn next_raw(&mut self) -> CellId {
        let id = self.ids.derive_raw(format!("source-object/{}", self.next));
        self.next += 1;
        id
    }
}

fn document_import_budget(message: String) -> GltfImportError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::BudgetExceeded,
        "prepare document glTF import",
        message,
    )
    .into()
}

fn invalid(message: &str) -> GltfImportError {
    ImportError::Invalid(message.into()).into()
}
