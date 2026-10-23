//! Explicit lossless maintenance for a backed-up, exclusively owned local project.
//! Run with the current reader; older binaries cannot read compressed publication objects.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use cell_project::{ProjectCommitError, ProjectWriteLease, publication::ProjectPublisher};
    use cell_storage::{DesktopFsStorage, StorageScheme};
    use db::ProjectWorkspace;
    let mut args = std::env::args_os().skip(1);
    let root = args
        .next()
        .ok_or("usage: compact_project <backed-up-project.cell>")?;
    let manifest = match args.next() {
        None => None,
        Some(flag) if flag == "--expect-manifest" => Some(std::path::PathBuf::from(
            args.next().ok_or("--expect-manifest requires a path")?,
        )),
        _ => return Err("unexpected argument".into()),
    };
    if args.next().is_some() {
        return Err("unexpected argument".into());
    }
    let workspace = ProjectWorkspace::open(std::path::PathBuf::from(root))?;
    let mut lease =
        ProjectWriteLease::acquire(workspace.layout(), workspace.manifest().project_id)?;
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, workspace.layout().root())
        .build()?;
    let publisher = ProjectPublisher::new(storage);
    if let Some(manifest) = manifest {
        // Snapshot validation happens after acquiring the same writer lease,
        // preventing edits between a host-side precheck and maintenance.
        pollster::block_on(verify_manifest(publisher.storage(), &manifest))?;
        lease.heartbeat()?;
        if let Some(error) = lease.health_error() {
            return Err(error.into());
        }
    }
    let report = pollster::block_on(async {
        let head = publisher
            .head()
            .await?
            .ok_or_else(|| ProjectCommitError::RecoveryRequired {
                path: ".cell/HEAD.json".into(),
                message: "project has no settled Head".into(),
            })?;
        publisher
            .compact_objects(&head, || {
                if let Some(message) = lease.health_error() {
                    return Err(ProjectCommitError::RecoveryRequired {
                        path: ".cell/session.lock".into(),
                        message,
                    });
                }
                lease
                    .heartbeat()
                    .map_err(|error| ProjectCommitError::RecoveryRequired {
                        path: ".cell/session.lock".into(),
                        message: error.to_string(),
                    })
            })
            .await
    })?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
async fn verify_manifest<S: cell_storage::AsyncStorage>(
    storage: &S,
    manifest_path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use cell_storage::{OperationContext, StorageScheme, VirtualPath};
    let metadata = std::fs::metadata(manifest_path)?;
    if metadata.len() > 16 * 1024 * 1024 {
        return Err("backup manifest is too large".into());
    }
    use std::io::Read;
    let mut image = Vec::new();
    std::fs::File::open(manifest_path)?
        .take(16 * 1024 * 1024 + 1)
        .read_to_end(&mut image)?;
    if image.len() > 16 * 1024 * 1024 {
        return Err("backup manifest grew beyond budget".into());
    }
    let manifest: serde_json::Value = serde_json::from_slice(&image)?;
    let files = manifest
        .get("files")
        .and_then(|v| v.as_object())
        .ok_or("invalid backup manifest")?;
    if files.is_empty() || files.len() > 100_000 {
        return Err("invalid manifest file count".into());
    }
    for (name, entry) in files {
        if !std::path::Path::new(name)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err("manifest path must be project relative".into());
        }
        let len = entry
            .get("bytes")
            .and_then(|v| v.as_u64())
            .ok_or("missing length")?;
        if len > db::publication_object_codec::MAX_OBJECT_BYTES {
            return Err("manifest file budget exceeded".into());
        }
        let hash: db::BlobId = format!(
            "blob:{}",
            entry
                .get("sha256")
                .and_then(|v| v.as_str())
                .ok_or("missing digest")?
        )
        .parse()?;
        let path = VirtualPath::new(StorageScheme::Project, name)?;
        let context = OperationContext::default().with_budget(len);
        let bytes = storage.read_async(&path, &context).await?;
        let logical = if name.starts_with(".cell/publication/objects/") {
            db::publication_object_codec::decode(bytes, hash, len)?
        } else {
            bytes
        };
        if logical.len() as u64 != len || db::BlobId::for_bytes(&logical) != hash {
            return Err(format!("project changed since backup: {name}").into());
        }
    }
    Ok(())
}
