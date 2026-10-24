//! Current-format state loading and direct initial publication. Callers own the writer lease.
use crate::publication::ProjectPublisher;
use crate::staging::BorrowedStorage;
use crate::{ProjectCommitError, ProjectResourceState, ProjectRevision};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::AsyncStorage;

pub(crate) fn session_matches(
    bytes: &[u8],
    state: &ProjectResourceState,
    revision: ProjectRevision,
) -> Result<bool, ProjectCommitError> {
    crate::session_refs::matches(bytes, state, revision)
}
pub(crate) async fn preflight<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    preflight_with_read_admission(storage, None).await
}
pub(crate) async fn preflight_with_read_admission<S: AsyncStorage>(
    storage: &S,
    admission: Option<&crate::ProjectReadAdmissionHandle>,
) -> Result<(), ProjectCommitError> {
    crate::format_migration::ordinary_open_gate(storage).await?;
    let publisher =
        ProjectPublisher::with_head_read_admission(BorrowedStorage(storage), admission.cloned());
    validate_envelope_pair(storage, &publisher).await?;
    publisher.preflight().await?;
    crate::session_recovery::preflight(storage)
        .await
        .map_err(|e| ProjectCommitError::InvalidPlan(e.to_string()))?;
    Ok(())
}
pub(crate) async fn load<S: AsyncStorage>(
    storage: &S,
) -> Result<crate::history::StoredProjectResourceState, ProjectCommitError> {
    Ok(load_with_head_image(storage).await?.0)
}

/// Carry the exact Head that selected both saved and retained author metadata.
/// A later equivalent public record cannot prove the same retained authority.
pub(crate) async fn load_with_head_image<S: AsyncStorage>(
    storage: &S,
) -> Result<(crate::history::StoredProjectResourceState, db::BlobId), ProjectCommitError> {
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    let (head, head_bytes, catalog, session) = publisher
        .load_state_with_head_image()
        .await?
        .ok_or_else(|| ProjectCommitError::InvalidPlan("current project Head missing".into()))?;
    let stored = crate::session_refs::decode(storage, head.generation, &catalog, &session).await?;
    Ok((stored, db::BlobId::for_bytes(&head_bytes)))
}
pub(crate) async fn recover<S: AsyncStorage>(storage: &S) -> Result<(), ProjectCommitError> {
    preflight(storage).await?;
    ProjectPublisher::new(BorrowedStorage(storage))
        .recover()
        .await
}
pub(crate) async fn initialize<S: AsyncStorage>(
    storage: &S,
    revision: ProjectRevision,
    state: &ProjectResourceState,
) -> Result<(), ProjectCommitError> {
    state
        .validate()
        .map_err(|e| ProjectCommitError::InvalidPlan(e.to_string()))?;
    let publisher = ProjectPublisher::new(BorrowedStorage(storage));
    if publisher.head().await?.is_some() {
        return Err(ProjectCommitError::InvalidPlan(
            "cannot recreate a published project".into(),
        ));
    }
    let catalog = crate::publication::readable_json_bytes(&state.catalog)?;
    let session = crate::session_refs::persist_readable(storage, state, revision).await?;
    let prepared = publisher
        .prepare(
            SystemIdGenerator.generate(),
            None,
            revision.value(),
            &catalog,
            &session,
            &[],
        )
        .await?;
    publisher.publish(prepared).await?;
    Ok(())
}

/// Ordinary opens reject a valid but mismatched migration half-state before
/// writer admission. Only the explicit migration recovery command may repair it.
async fn validate_envelope_pair<S: AsyncStorage, T: AsyncStorage>(
    storage: &S,
    publisher: &ProjectPublisher<T>,
) -> Result<(), ProjectCommitError> {
    use cell_storage::{OperationContext, StorageError, StorageScheme, VirtualPath};
    let manifest_path = VirtualPath::new(StorageScheme::Project, "project.json")?;
    let bytes = match storage
        .read_async(&manifest_path, &OperationContext::default())
        .await
    {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound(_)) => return Ok(()), // metadata-only test/storage kernel
        Err(error) => return Err(error.into()),
    };
    let manifest: db::ProjectManifest = serde_json::from_slice(&bytes)?;
    manifest
        .validate()
        .map_err(|error| ProjectCommitError::InvalidPlan(error.to_string()))?;
    if let Some(head) = publisher.head().await? {
        let catalog: db::ResourceCatalog =
            serde_json::from_slice(&publisher.object(head.catalog_hash).await?)?;
        if catalog.project_id != manifest.project_id {
            return Err(ProjectCommitError::InvalidPlan(
                "Manifest and Head catalog belong to different projects".into(),
            ));
        }
        if manifest.format_version != head.schema_version
            || manifest.required_capabilities != head.required_capabilities
        {
            return Err(ProjectCommitError::InvalidPlan(
                "project envelope mismatch; explicit migration recovery required".into(),
            ));
        }
    }
    Ok(())
}
