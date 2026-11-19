use super::super::*;
use super::ProjectSavedOpenPreview;
use crate::{ProjectStoreError, ProjectStoreErrorCode};
use cell_storage::{
    AsyncStorage, DesktopFsStorage, DesktopProjectMountIdentity, OperationContext, Storage,
    StorageScheme, VirtualPath,
};
use db::{BlobId, ProjectId};
use std::path::{Path, PathBuf};

const MAX_WAL_HEADERS: u64 = 8;
const MAX_BODY: u64 = 2 << 20;
const MAX_CATALOG: u64 = 512 << 10;
const MAX_HEAD: u64 = 16 << 10;

fn store_error(code: ProjectStoreErrorCode, error: impl std::fmt::Display) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(code, "read saved open preview", error)
}

pub(super) struct Source {
    layout: db::ProjectLayout,
    storage: DesktopFsStorage,
    identity: DesktopProjectMountIdentity,
    project: ProjectId,
    bootstrap: Vec<u8>,
    head: Vec<u8>,
}
fn read_control(storage: &DesktopFsStorage, name: &str, limit: u64) -> Result<Vec<u8>> {
    let path = VirtualPath::new(StorageScheme::Project, name).map_err(io)?;
    let metadata = storage.metadata(&path).map_err(io)?;
    require(
        !metadata.is_directory && metadata.len > 0 && metadata.len <= limit,
        "preview control size",
    )?;
    storage
        .read_if_length_matches(
            &path,
            metadata.len,
            &OperationContext::default().with_budget(limit),
        )
        .map_err(io)?
        .ok_or_else(|| invalid("preview control length changed"))
}
fn mount(root: &Path) -> Result<DesktopFsStorage> {
    DesktopFsStorage::builder()
        .mount_read_only(StorageScheme::Project, root)
        .build()
        .map_err(io)
}
impl Source {
    fn open(root: PathBuf) -> Result<Self> {
        let storage = mount(&root)?;
        let identity = storage
            .project_mount_identity()
            .map_err(io)?
            .ok_or_else(|| invalid("project mount has no stable directory identity"))?;
        let bootstrap = read_control(&storage, "project.json", 4096)?;
        // Use the regular topology + canonical bootstrap validator with bytes already
        // bounded by Storage. The layout callback never opens the path a second time.
        let workspace =
            db::ProjectWorkspace::open_with_manifest_reader(root, |_| Ok(bootstrap.clone()))
                .map_err(io)?;
        let head = read_control(&storage, crate::publication::PROJECT_HEAD_PATH, MAX_HEAD)?;
        let source = Self {
            layout: workspace.layout().clone(),
            storage,
            identity,
            project: workspace.manifest().project_id,
            bootstrap,
            head,
        };
        source.check_authority()?;
        Ok(source)
    }
    pub(super) fn check(&self) -> std::result::Result<(), ProjectStoreError> {
        self.check_authority()
            .map_err(|e| store_error(ProjectStoreErrorCode::Conflict, e))
    }
    fn check_authority(&self) -> Result<()> {
        // Opening the locator again detects replacement/retargeting, even with a byte-identical HEAD.
        let current = mount(self.layout.root())?;
        require(
            current.same_project_mount(&self.identity),
            "project directory changed",
        )?;
        require(
            read_control(&current, "project.json", 4096)? == self.bootstrap
                && read_control(&current, crate::publication::PROJECT_HEAD_PATH, MAX_HEAD)?
                    == self.head,
            "project bootstrap or HEAD changed",
        )?;
        require(
            crate::ProjectWriteLease::preview_has_no_live_writer(&self.layout, self.project)
                .map_err(io)?,
            "original project writer is active or unknown",
        )?;
        Ok(())
    }
}

pub(crate) async fn read(
    root: PathBuf,
) -> std::result::Result<Option<ProjectSavedOpenPreview>, ProjectStoreError> {
    let result = read_inner(root).await;
    result.map_err(|error| {
        let code = match error.code {
            crate::ProjectErrorCode::PermissionDenied => ProjectStoreErrorCode::PermissionDenied,
            crate::ProjectErrorCode::BudgetExceeded => ProjectStoreErrorCode::BudgetExceeded,
            _ => ProjectStoreErrorCode::InvalidRequest,
        };
        store_error(code, error)
    })
}

async fn read_inner(root: PathBuf) -> Result<Option<ProjectSavedOpenPreview>> {
    let mut b = Budget::hot().take_allowance(96, 12 << 20, 128 << 20, 32 << 20, 32 << 20)?;
    let source = Source::open(root)?;
    let storage = &source.storage;
    let project = source.project;
    let head: Head = decode(&source.head, Role::PublicationPlan, &mut b)?;
    head.validate()?;
    require(head.project == project, "bootstrap/HEAD project")?;
    if head.phase != Phase::Ready
        || head.root_view.last_sequence - head.root_view.covered_sequence > MAX_WAL_HEADERS
    {
        return Ok(None);
    }
    let published: PublishedCommit = codec::read(
        storage,
        &head.root_view.published_commit,
        project,
        Role::PublishedCommit,
        &mut b,
    )
    .await?;
    require(
        published.publication_generation > 0,
        "publication generation",
    )?;
    if published.catalog.length > MAX_CATALOG || published.owners.count > MAX_ACTIVE_AUTHORS as u64
    {
        return Ok(None);
    }
    if !unchanged_catalog(storage, &head, &published, &mut b).await? {
        return Ok(None);
    }
    // The checkpoint and every newer author cursor select this exact Catalog. The
    // principal comes from this provider, never from a declaration in the publication.
    let catalog: db::ResourceCatalog =
        codec::read(storage, &published.catalog, project, Role::Catalog, &mut b).await?;
    require(
        catalog.project_id == project && catalog.assets.len() as u64 == published.owners.count,
        "published Catalog project/owner count",
    )?;
    crate::history::reference_settings::reserve_decoded_catalog_native(&catalog, &mut b)?;
    crate::history::reference_dependencies::validate_catalog(&catalog, &mut b)?;
    let principal = crate::host::local_principal(project, "desktop");
    crate::external_plan::authorize_catalog(&catalog, &principal, "project.view", None)?;
    let settings: db::ProjectSettings = codec::read(
        storage,
        &published.settings,
        project,
        Role::Settings,
        &mut b,
    )
    .await?;
    load::cold_catalog::validate_settings(&settings, &mut b)?;
    load::cold_catalog::validate_settings_metadata(&settings, &catalog, &mut b)?;
    let Some(asset) = settings.main else {
        return Ok(None);
    };
    crate::external_plan::authorize_catalog(&catalog, &principal, "asset.view", Some(asset))
        .map_err(|cause| {
            ProjectCommandError::new(
                cause.code,
                "entrypoint target is unavailable or not authorized",
            )
        })?;
    let record = catalog
        .assets
        .get(&asset)
        .ok_or_else(|| invalid("published main is not active"))?;
    let owners = Index::load(storage, &published.owners, project, &mut b).await?;
    let selected = owners
        .get(&asset.to_string(), &mut b)?
        .ok_or_else(|| invalid("published main owner missing"))?;
    let owner: SavedOwner =
        codec::read(storage, selected, project, Role::SavedOwner, &mut b).await?;
    require(
        owner.owner == asset
            && record.current_revision == Some(owner.revision)
            && owner.updated_at <= record.updated_at,
        "published main exact revision/owner",
    )?;
    let revision = catalog
        .revisions
        .get(&owner.revision)
        .ok_or_else(|| invalid("published revision missing"))?;
    let raw = saved_content_reference(project, &owner, revision, &mut b)?;
    if raw.length > MAX_BODY
        || revision.blobs.len() != 1
        || catalog.dependencies.iter().any(|edge| edge.source == asset)
    {
        return Ok(None);
    }
    b.resident(raw.length)?;
    let bytes = codec::read_raw(storage, &raw, project, Role::RawBody, &mut b).await?;
    source.check_authority()?;
    Ok(Some(ProjectSavedOpenPreview {
        project,
        project_name: settings.name,
        publication_generation: published.publication_generation,
        asset,
        kind: record.kind.clone(),
        display_name: record.display_name.clone(),
        path: record.path.clone(),
        revision: owner.revision,
        author_revision: owner.author_revision,
        head: BlobId::for_bytes(&source.head),
        content: raw.digest,
        bytes,
        seal: source,
    }))
}

// Follow only the authority-bearing metadata commitments. Never apply a frame, decode a
// HistoryEntry, enumerate results, or infer policy stability from the name of an operation.
async fn unchanged_catalog(
    storage: &DesktopFsStorage,
    head: &Head,
    published: &PublishedCommit,
    b: &mut Budget,
) -> Result<bool> {
    let project = head.project;
    let view = &head.root_view;
    let cp: Checkpoint =
        codec::read(storage, &view.checkpoint, project, Role::Checkpoint, b).await?;
    require(
        cp.epoch == view.wal_epoch
            && cp.covered_sequence == view.covered_sequence
            && cp.covered_frame_id == view.covered_frame_id,
        "checkpoint exact HEAD boundary",
    )?;
    let state: StateRoot = codec::read(storage, &cp.state, project, Role::StateRoot, b).await?;
    require(
        state.cursor.session == cp.epoch
            && state.saved_through.session == cp.epoch
            && state.saved_through.seq <= state.cursor.seq,
        "checkpoint cursor/epoch",
    )?;
    if state.catalog != published.catalog {
        return Ok(false);
    }
    if let Some(reference) = &cp.save_proof {
        let frame: WalFrame = codec::read(storage, reference, project, Role::WalFrame, b).await?;
        require(
            matches!(frame.kind, WalKind::Save)
                && frame.epoch == cp.epoch
                && frame.sequence <= cp.covered_sequence
                && frame.sequence == state.expired_result_snapshots_through
                && frame
                    .save
                    .is_some_and(|save| save.published_commit == view.published_commit)
                && (frame.sequence != cp.covered_sequence
                    || (Some(reference.digest) == cp.covered_frame_id && frame.state == cp.state)),
            "checkpoint does not select this physical publication",
        )?;
    } else {
        require(
            published.parent.is_none() && state.expired_result_snapshots_through == 0,
            "missing physical Save proof",
        )?;
    }
    let mut next = view.wal_tip.clone();
    let mut newer_source = None;
    for sequence in (cp.covered_sequence..view.last_sequence).rev() {
        let reference = next.take().ok_or_else(|| invalid("short WAL chain"))?;
        let frame: WalFrame = codec::read(storage, &reference, project, Role::WalFrame, b).await?;
        if frame.save.is_some() || matches!(frame.kind, WalKind::Save) {
            return Ok(false);
        }
        require(
            frame.sequence == sequence + 1
                && frame.epoch == cp.epoch
                && frame.from.session == cp.epoch
                && frame.to.session == cp.epoch
                && match frame.kind {
                    WalKind::ResultOnly => frame.from == frame.to,
                    _ => frame.from.seq.checked_add(1) == Some(frame.to.seq),
                },
            "WAL cursor/epoch/sequence",
        )?;
        if let Some((expected, cursor)) = newer_source {
            require(
                frame.state == expected && frame.to == cursor,
                "WAL exact state chain",
            )?;
        }
        let target: StateRoot =
            codec::read(storage, &frame.state, project, Role::StateRoot, b).await?;
        require(
            target.cursor == frame.to && target.saved_through == state.saved_through,
            "WAL target cursor/saved boundary",
        )?;
        if target.catalog != published.catalog {
            return Ok(false);
        }
        if sequence == cp.covered_sequence {
            require(
                frame.source == cp.state
                    && frame.from == state.cursor
                    && frame.previous == cp.covered_frame_id,
                "WAL exact checkpoint source",
            )?;
        } else {
            let digest = frame
                .previous
                .ok_or_else(|| invalid("WAL previous digest missing"))?;
            let path = crate::publication::resource_object_path(digest).map_err(io)?;
            let meta = storage.metadata_async(&path).await.map_err(io)?;
            require(
                !meta.is_directory && meta.len > 0 && meta.len <= CONTROL_BYTES,
                "previous WAL size",
            )?;
            next = Some(ObjectRef {
                role: Role::WalFrame,
                version: VERSION,
                project,
                digest,
                length: meta.len,
            });
        }
        newer_source = Some((frame.source, frame.from));
    }
    Ok(true)
}
