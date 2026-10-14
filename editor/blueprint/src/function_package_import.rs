//! GUI/Agent/CLI share this bounded preparation path; Project owns acceptance.
use crate::function_package_document::*;
use cell_project::*;
use cell_storage::OperationContext;
use db::AssetPath;
use std::collections::BTreeMap;

/// Keep the cancellation handle with the frozen plan until acceptance resolves.
/// A dispatched unknown outcome must be reconciled, never cancelled or retried blindly.
pub struct FunctionPackageImportCandidate {
    pub run: ImportRun,
    pub prepared: ProjectPreparedCommand,
}
const OPERATION: &str = "prepare function package import";
fn error(message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(ProjectSessionErrorCode::InvalidRequest, OPERATION, message)
}
fn convert(e: ProjectCommandError) -> ProjectSessionPortError {
    ProjectSessionPortError::from_command(OPERATION, e.code, e.message)
}

/// Validate a selected `.cellfn` without running guest code, then stage the original
/// archive in bounded chunks. `path` is a relative `.cellfunclib` resource path.
/// Returning a plan creates no accepted author edit and publishes no Head.
pub async fn prepare_function_package_import(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    path: AssetPath,
    display_name: String,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<FunctionPackageImportCandidate, ProjectSessionPortError> {
    context
        .check(bytes.len() as u64)
        .map_err(|e| error(e.to_string()))?;
    if !path.as_str().ends_with(".cellfunclib") {
        return Err(error(
            "function package resource path must end in .cellfunclib",
        ));
    }
    let document = FunctionPackageDocument::from_archive(bytes).map_err(convert)?;
    let encoded = encode_function_package_document(&document).map_err(convert)?;
    let run = session
        .begin_import(
            ImportBudget {
                chunk_bytes: FUNCTION_PACKAGE_CHUNK_BYTES as u64,
                total_bytes: FUNCTION_PACKAGE_ARCHIVE_BYTES as u64,
                chunks: 4,
            },
            expected_revision,
            context.clone(),
        )
        .await?;
    let prepared = async {
        let mut blobs = Vec::with_capacity(document.chunks.len());
        for chunk in &document.chunks {
            let data = &bytes[chunk.offset as usize..(chunk.offset + chunk.len) as usize];
            let blob = session
                .stage_import_blob(&run, data, context.clone())
                .await?;
            blobs.push(ImportCandidateBlob {
                role: chunk.role.clone(),
                blob,
            });
        }
        let graph = ImportCandidateGraph {
            assets: vec![ImportCandidateAsset {
                key: CandidateAssetKey::new("function-package").map_err(convert)?,
                kind: function_package_kind(),
                path,
                display_name,
                tags: Default::default(),
                document: encoded,
                blobs,
                bindings: BTreeMap::new(),
            }],
            ..Default::default()
        };
        let seal = session.seal_import(&run, context.clone()).await?;
        session
            .prepare_import_graph(
                seal,
                graph,
                destination,
                "导入外部函数包".into(),
                expected_revision,
                context,
            )
            .await
    }
    .await;
    match prepared {
        Ok(prepared) => Ok(FunctionPackageImportCandidate { run, prepared }),
        Err(failure) => {
            if let Err(cleanup) = session
                .cancel_import(&run, OperationContext::default())
                .await
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::RecoveryRequired,
                    OPERATION,
                    format!(
                        "{}; import staging cleanup also failed: {}",
                        failure.provider_message(),
                        cleanup.provider_message()
                    ),
                ));
            }
            Err(failure)
        }
    }
}
