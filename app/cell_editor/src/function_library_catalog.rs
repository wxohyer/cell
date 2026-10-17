//! Authorized, bounded read-only projection of immutable project function packages.
//! This directory never opens raw project files or instantiates guest code.
use blueprint_editor::{FunctionPackageDocument, LibraryCatalogEntry, LibraryPackageSource};
use cell_project::{
    AuthorizedAssetEntry, ProjectAssetQuery, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionPortError,
    ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use std::collections::BTreeSet;

const MAX_LIBRARIES: usize = 32;
const MAX_DESCRIPTOR_BYTES: u64 = 16 * 1024 * 1024;
const OPERATION: &str = "read project function catalog";

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "function_library_catalog_tests.rs"]
mod service_tests;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ProjectFunctionPackage {
    pub name: String,
    pub relative_path: String,
    pub source: LibraryPackageSource,
    pub descriptor: FunctionPackageDocument,
    pub entries: Vec<LibraryCatalogEntry>,
}

fn error(code: Code, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, OPERATION, message)
}
fn check_context(context: &OperationContext) -> Result<(), ProjectSessionPortError> {
    context.check(0).map_err(|cause| {
        let code = if context.cancellation.is_cancelled() {
            Code::Cancelled
        } else {
            Code::BudgetExceeded
        };
        error(code, cause.to_string())
    })
}

/// Accepted imports already have real immutable Revision IDs in the accepted Catalog.
/// `saved_revision` here is that authority's current revision; it does not assert Head
/// publication. A dirty/identity-mismatched view cannot stand in for an exact package.
fn package_source(
    project: db::ProjectId,
    revision: ProjectRevision,
    metadata: &AuthorizedAssetEntry,
    author: &ProjectAuthorDocument,
) -> Result<LibraryPackageSource, ProjectSessionPortError> {
    if author.project != project
        || author.project_revision != revision
        || author.asset != metadata.asset
        || author.saved_revision != metadata.saved_revision
        || metadata.kind != blueprint_editor::function_package_kind()
        || author.document.dirty
    {
        return Err(error(
            Code::RevisionConflict,
            "函数包身份或作者状态在读取期间发生变化",
        ));
    }
    let exact = author
        .saved_revision
        .ok_or_else(|| error(Code::InvalidRequest, "函数包缺少真实的不可变版本身份"))?;
    Ok(LibraryPackageSource {
        project: project.into_raw(),
        asset: author.asset.into_raw(),
        revision: exact.into_raw(),
    })
}

pub(crate) async fn read_project_function_catalog(
    session: &dyn ProjectSessionQueryPort,
    project: db::ProjectId,
    expected_revision: ProjectRevision,
    context: OperationContext,
) -> Result<Vec<ProjectFunctionPackage>, ProjectSessionPortError> {
    check_context(&context)?;
    // Each package is immutable and its actual exact revision is checked below.
    // Unrelated node/property Draft confirmations must not invalidate this
    // directory read or force a full package-descriptor refresh.
    let kind = blueprint_editor::function_package_kind();
    let mut metadata = Vec::new();
    let mut cursor = None;
    let mut cursors = BTreeSet::new();
    let mut assets = BTreeSet::new();
    loop {
        check_context(&context)?;
        let mut query = ProjectAssetQuery::new(project);
        query.expected_revision = Some(expected_revision);
        query.kinds = vec![kind.clone()];
        query.limit = 16;
        query.cursor = cursor;
        let page = cell_project::retry_immutable_session_read(&context, OPERATION, || {
            session.query_assets(query.clone())
        })
        .await?;
        if page.project != project
            || page.project_revision != expected_revision
            || page.schema_version != cell_project::ASSET_QUERY_SCHEMA_VERSION
        {
            return Err(error(
                Code::RevisionConflict,
                "函数库目录返回了不匹配的项目或版本",
            ));
        }
        if page.assets.len() > 16 || metadata.len() + page.assets.len() > MAX_LIBRARIES {
            return Err(error(Code::BudgetExceeded, "项目函数包超过 32 个目录上限"));
        }
        for asset in page.assets {
            if asset.kind != kind || !assets.insert(asset.asset) {
                return Err(error(
                    Code::InvalidRequest,
                    "函数库目录返回了错误种类或重复资源",
                ));
            }
            metadata.push(asset);
        }
        cursor = page.next_cursor;
        let Some(next) = cursor.as_ref() else {
            break;
        };
        if metadata.len() == MAX_LIBRARIES {
            return Err(error(Code::BudgetExceeded, "项目函数包超过 32 个目录上限"));
        }
        if next.len() > 1024 || !cursors.insert(next.clone()) || cursors.len() > MAX_LIBRARIES {
            return Err(error(Code::InvalidRequest, "函数库目录分页游标无效"));
        }
    }
    let mut remaining = context
        .byte_budget
        .unwrap_or(MAX_DESCRIPTOR_BYTES)
        .min(MAX_DESCRIPTOR_BYTES);
    let mut packages = Vec::with_capacity(metadata.len());
    for metadata in metadata {
        check_context(&context)?;
        let max_bytes = remaining.min(
            blueprint_editor::function_package_document::FUNCTION_PACKAGE_DOCUMENT_BYTES as u64,
        );
        if max_bytes == 0 {
            return Err(error(Code::BudgetExceeded, "函数库描述超过累计读取预算"));
        }
        let author = cell_project::retry_immutable_session_read(&context, OPERATION, || {
            session.read_author_document(
                ProjectAuthorDocumentRequest {
                    project,
                    asset: metadata.asset,
                    expected_project_revision: expected_revision,
                    max_bytes,
                },
                context.clone().with_budget(max_bytes),
            )
        })
        .await?;
        let source = package_source(project, expected_revision, &metadata, &author)?;
        let len = author.document.bytes.len() as u64;
        if len > max_bytes {
            return Err(error(Code::BudgetExceeded, "函数库描述超过读取预算"));
        }
        remaining -= len;
        let descriptor = blueprint_editor::decode_function_package_document(&author.document.bytes)
            .map_err(|cause| {
                ProjectSessionPortError::from_command(OPERATION, cause.code, cause.message)
            })?;
        let entries = descriptor.catalog_entries(source).map_err(|cause| {
            ProjectSessionPortError::from_command(OPERATION, cause.code, cause.message)
        })?;
        packages.push(ProjectFunctionPackage {
            relative_path: metadata.relative_path.as_str().into(),
            name: metadata.display_name,
            source,
            descriptor,
            entries,
        });
    }
    check_context(&context)?;
    Ok(packages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn package_source_requires_real_matching_exact_identity_and_clean_image() {
        let mut ids = SequenceIdGenerator::new(761_000);
        let project = ids.generate();
        let asset = ids.generate();
        let exact = ids.generate();
        let revision = ProjectRevision::new(4);
        let mut metadata = AuthorizedAssetEntry {
            asset,
            kind: blueprint_editor::function_package_kind(),
            display_name: "Example".into(),
            relative_path: db::AssetPath::new("Example.cellfunclib").unwrap(),
            saved_revision: Some(exact),
        };
        let mut author = ProjectAuthorDocument {
            project,
            project_revision: revision,
            asset,
            saved_revision: Some(exact),
            references: vec![],
            document: cell_project::ProjectWorkingCopy {
                domain: "cell.blueprint_function_package".into(),
                revision: 0,
                bytes: Vec::new().into(),
                dirty: false,
            },
        };
        let source = package_source(project, revision, &metadata, &author).unwrap();
        assert_eq!(source.revision, exact.into_raw());
        assert_eq!(source.project, project.into_raw());
        assert_eq!(source.asset, asset.into_raw());
        author.document.dirty = true;
        assert!(package_source(project, revision, &metadata, &author).is_err());
        author.document.dirty = false;
        author.saved_revision = None;
        assert!(package_source(project, revision, &metadata, &author).is_err());
        metadata.saved_revision = None;
        assert!(package_source(project, revision, &metadata, &author).is_err());
        author.saved_revision = Some(exact);
        metadata.saved_revision = Some(ids.generate());
        assert!(package_source(project, revision, &metadata, &author).is_err());
    }
}
