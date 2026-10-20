//! Shared resource exchange assembly. Core owns closure, preparation and author writes.
use cell_project::{
    ProjectEntryRef, ProjectPreparedCommand, ProjectRevision, ProjectSessionErrorCode,
    ProjectSessionPort, ProjectSessionPortError, ResourcePackageSourceEvidence,
};
use cell_storage::OperationContext;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub enum ResourcePackageSource {
    #[default]
    #[serde(rename = "author")]
    Author,
    #[serde(rename = "saved")]
    Saved,
}
impl<'de> Deserialize<'de> for ResourcePackageSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SourceVisitor;
        impl<'de> serde::de::Visitor<'de> for SourceVisitor {
            type Value = ResourcePackageSource;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("author or saved")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "author" => Ok(ResourcePackageSource::Author),
                    "saved" => Ok(ResourcePackageSource::Saved),
                    _ => Err(E::unknown_variant(value, &["author", "saved"])),
                }
            }
        }
        deserializer.deserialize_str(SourceVisitor)
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct ResourceExchangeReport {
    pub project: db::ProjectId,
    pub project_revision: ProjectRevision,
    pub source: ResourcePackageSource,
    pub asset_count: usize,
    pub bytes: u64,
    pub sha256: db::BlobId,
    pub creates_execution_approval: bool,
}
pub struct ResourceExchangeCandidate {
    pub bytes: Vec<u8>,
    pub report: ResourceExchangeReport,
    pub source: ResourcePackageSourceEvidence,
}
pub async fn export(
    session: &dyn ProjectSessionPort,
    selection: &[ProjectEntryRef],
    expected: ProjectRevision,
    source: ResourcePackageSource,
    context: OperationContext,
) -> Result<ResourceExchangeCandidate, ProjectSessionPortError> {
    let snapshot =
        cell_project::retry_immutable_session_read(&context, "export resource package", || {
            std::future::ready(session.current_explorer_snapshot())
        })
        .await?;
    let cursor =
        cell_project::retry_immutable_session_read(&context, "export resource package", || {
            std::future::ready(session.author_cursor())
        })
        .await?;
    if snapshot.generation != expected.value() {
        return Err(conflict());
    }
    let package = match source {
        ResourcePackageSource::Author => {
            cell_project::export_resource_package(session, selection, context).await?
        }
        ResourcePackageSource::Saved => {
            cell_project::export_saved_resource_package(session, selection, expected, context)
                .await?
                .package
        }
    };
    if package.source.project() != snapshot.project_id
        || package.source.project_revision() != expected
        || package.source.author_cursor() != cursor
    {
        return Err(conflict());
    }
    let report = ResourceExchangeReport {
        project: package.source.project(),
        project_revision: expected,
        source,
        asset_count: package.asset_count,
        bytes: package.bytes.len() as u64,
        sha256: db::BlobId::for_bytes(&package.bytes),
        creates_execution_approval: false,
    };
    Ok(ResourceExchangeCandidate {
        bytes: package.bytes,
        report,
        source: package.source,
    })
}
fn conflict() -> ProjectSessionPortError {
    ProjectSessionPortError::new(
        ProjectSessionErrorCode::RevisionConflict,
        "export resource package",
        "original package source changed",
    )
}

pub async fn prepare_import(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    context: OperationContext,
) -> Result<(cell_project::ImportRun, ProjectPreparedCommand), ProjectSessionPortError> {
    cell_project::prepare_resource_package_import(session, bytes, destination, expected, context)
        .await
}

/// Preparation failures preserve the original staging run when cleanup is unresolved.
pub async fn prepare_import_retained(
    session: &dyn ProjectSessionPort,
    bytes: &[u8],
    destination: ProjectEntryRef,
    expected: ProjectRevision,
    context: OperationContext,
) -> Result<
    (cell_project::ImportRun, ProjectPreparedCommand),
    cell_project::ResourcePackageImportError,
> {
    cell_project::prepare_resource_package_import_retained(
        session,
        bytes,
        destination,
        expected,
        context,
    )
    .await
}
