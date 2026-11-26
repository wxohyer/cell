//! Bounded, platform-neutral validation of a complete saved `.cell` directory.
#[cfg(any(target_arch = "wasm32", test))]
use std::collections::BTreeSet;

#[cfg(any(target_arch = "wasm32", test))]
use cell_storage::{AsyncStorage, MemoryStorage, OperationContext, StorageScheme, VirtualPath};
#[cfg(any(target_arch = "wasm32", test))]
use db::{BlobId, ProjectManifest};
use serde::{Deserialize, Serialize};

#[cfg(any(target_arch = "wasm32", test))]
use crate::{ProjectAccessMode, ProjectResourceSession, ProjectStoreError, ProjectStoreErrorCode};

pub const PROJECT_IMPORT_MAX_FILES: usize = 20_000;
pub const PROJECT_IMPORT_MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const PROJECT_IMPORT_MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Picker hint only; the lifecycle validator still checks every submitted path and budget.
/// In particular do not read live desktop heartbeat files through browser File snapshots.
pub fn project_import_includes_path(name: &str) -> bool {
    (name == "project.json" || name.starts_with("Content/") || name.starts_with(".cell/"))
        && !name
            .split('/')
            .any(|part| part == ".DS_Store" || part.starts_with("._"))
        && !name.starts_with(".cell/session.lock")
        && !name.starts_with(".cell/session.reclaim-")
        && !name.starts_with(".cell/session.owner-")
        && !name.starts_with(".cell/journal/lease-heartbeats/")
        && name != ".cell/document-storage/reader-epoch"
        && !name.starts_with(".cell/document-storage/readers/")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectImportFileEntry {
    /// Relative to the selected project directory, including `.cell/` for internal state.
    pub relative_path: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectImportRequest {
    pub files: Vec<ProjectImportFileEntry>,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct ValidatedProjectImport {
    pub manifest: ProjectManifest,
    pub storage: MemoryStorage,
    pub paths: Vec<VirtualPath>,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) struct ProjectImportFiles {
    pub storage: MemoryStorage,
    pub paths: Vec<VirtualPath>,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn invalid(message: impl std::fmt::Display) -> ProjectStoreError {
    ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::InvalidRequest,
        "import project",
        message,
    )
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn stage_files(
    request: ProjectImportRequest,
) -> Result<ProjectImportFiles, ProjectStoreError> {
    if request.files.is_empty() || request.files.len() > PROJECT_IMPORT_MAX_FILES {
        return Err(invalid("项目文件数量为空或超过 20000 个文件的限制"));
    }
    let storage = MemoryStorage::default();
    let mut paths = Vec::new();
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for file in request.files {
        let name = file.relative_path;
        if name.len() > 1024
            || name.contains('\\')
            || name.contains(':')
            || name.chars().any(char::is_control)
            || name
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
        {
            return Err(invalid(format!("无效的项目相对路径：{name}")));
        }
        if !names.insert(name.clone()) {
            return Err(invalid(format!("项目包含重复路径：{name}")));
        }
        total = total.saturating_add(file.bytes.len() as u64);
        if file.bytes.len() as u64 > PROJECT_IMPORT_MAX_FILE_BYTES
            || total > PROJECT_IMPORT_MAX_BYTES
        {
            return Err(invalid(
                "项目超过导入大小限制（单文件 256 MiB，合计 512 MiB）",
            ));
        }
        // Host locks, Finder metadata and editor caches are not portable project state.
        if !project_import_includes_path(&name) {
            continue;
        }
        let path = VirtualPath::new(StorageScheme::Project, &name).map_err(invalid)?;
        storage
            .insert_read_only(path.clone(), file.bytes)
            .map_err(invalid)?;
        paths.push(path);
    }
    for name in &names {
        for (index, _) in name.match_indices('/') {
            if names.contains(&name[..index]) {
                return Err(invalid(format!(
                    "项目路径同时作为文件和目录：{}",
                    &name[..index]
                )));
            }
        }
    }
    Ok(ProjectImportFiles { storage, paths })
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) async fn validate(
    request: ProjectImportRequest,
) -> Result<ValidatedProjectImport, ProjectStoreError> {
    let ProjectImportFiles { storage, paths } = stage_files(request)?;
    let context = OperationContext::default().with_budget(PROJECT_IMPORT_MAX_FILE_BYTES);
    let manifest_path =
        VirtualPath::new(StorageScheme::Project, "project.json").map_err(invalid)?;
    let bytes = storage.read_async(&manifest_path, &context).await.map_err(|_| invalid("请选择完整的 .cell 项目文件夹，其中必须包含 project.json、Content 和隐藏的 .cell 目录"))?;
    let manifest: ProjectManifest = serde_json::from_slice(&bytes).map_err(invalid)?;
    manifest.validate().map_err(invalid)?;
    let session = ProjectResourceSession::open_with_system_ids(
        crate::staging::BorrowedStorage(&storage),
        ProjectAccessMode::ReadOnly,
    )
    .await
    .map_err(|error| {
        invalid(format!(
            "项目状态不完整或尚未保存完成，请在桌面端保存后重新导入：{error}"
        ))
    })?;
    let state = session.state();
    if manifest.project_id != state.catalog.project_id || manifest.entrypoints != state.entrypoints
    {
        return Err(invalid("project.json 与项目目录或入口身份不一致"));
    }
    for asset in state.catalog.assets.values() {
        if let Some(reference) = asset
            .current_revision
            .and_then(|id| state.catalog.revisions.get(&id))
            .and_then(|revision| revision.blobs.iter().find(|blob| blob.role == "content"))
        {
            let path = VirtualPath::new(
                StorageScheme::Project,
                format!("Content/{}", asset.path.as_str()),
            )
            .map_err(invalid)?;
            let bytes = storage.read_async(&path, &context).await.map_err(invalid)?;
            if bytes.len() as u64 != reference.len || BlobId::for_bytes(&bytes) != reference.blob {
                return Err(invalid(format!(
                    "Content 文件与保存版本不一致，请保存项目后重新导入：{path}"
                )));
            }
        }
    }
    // Validate every revision, including checkpoints/retired assets, before a browser write.
    let mut verified = BTreeSet::new();
    for revision in state.catalog.revisions.values() {
        for reference in &revision.blobs {
            let hex = reference.blob.hex();
            let path = VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/objects/{}/{hex}", &hex[..2]),
            )
            .map_err(invalid)?;
            let metadata = storage.metadata_async(&path).await.map_err(invalid)?;
            if metadata.len != reference.len {
                return Err(invalid(format!("资源长度不一致：{path}")));
            }
            if verified.insert(reference.blob) {
                let bytes = storage.read_async(&path, &context).await.map_err(invalid)?;
                if BlobId::for_bytes(&bytes) != reference.blob {
                    return Err(invalid(format!("资源校验失败：{path}")));
                }
            }
        }
    }
    drop(session);
    Ok(ValidatedProjectImport {
        manifest,
        storage,
        paths,
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    mod support {
        // Reuse the public package fixture in native and actual browser verification.
        use crate as cell_project;
        include!("../tests/support/project_import.rs");
    }

    #[test]
    fn complete_package_preserves_identity_and_ignores_host_locks() {
        pollster::block_on(async {
            let (manifest, mut request) = support::fixture().await;
            request.files.push(ProjectImportFileEntry {
                relative_path: ".cell/session.lock".into(),
                bytes: b"desktop lease".to_vec(),
            });
            let validated = validate(request).await.unwrap();
            assert_eq!(validated.manifest, manifest);
            assert!(
                validated
                    .storage
                    .metadata_async(
                        &VirtualPath::new(StorageScheme::Project, "Content/Assets/model.bin")
                            .unwrap()
                    )
                    .await
                    .is_ok()
            );
            assert!(
                !validated
                    .paths
                    .iter()
                    .any(|path| path.path() == ".cell/session.lock")
            );
        });
    }

    #[test]
    fn incomplete_corrupted_and_unsafe_packages_are_rejected() {
        pollster::block_on(async {
            let (_, request) = support::fixture().await;
            for path in [
                "../escape",
                "/absolute",
                "folder/../escape",
                "folder\\file",
                "project.json",
            ] {
                let mut invalid_request = request.clone();
                invalid_request.files.push(ProjectImportFileEntry {
                    relative_path: path.into(),
                    bytes: vec![],
                });
                assert_eq!(
                    validate(invalid_request).await.err().unwrap().code(),
                    ProjectStoreErrorCode::InvalidRequest
                );
            }
            for missing in [".cell/HEAD.json", "project.json"] {
                let mut incomplete = request.clone();
                incomplete
                    .files
                    .retain(|file| file.relative_path != missing);
                assert!(validate(incomplete).await.is_err());
            }
            let mut corrupt = request.clone();
            corrupt
                .files
                .iter_mut()
                .find(|file| file.relative_path.starts_with(".cell/objects/"))
                .unwrap()
                .bytes[0] ^= 1;
            assert!(validate(corrupt).await.is_err());
            let mut missing_blob = request;
            missing_blob
                .files
                .retain(|file| !file.relative_path.starts_with(".cell/objects/"));
            assert!(validate(missing_blob).await.is_err());
        });
    }
}
