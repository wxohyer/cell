//! Bounded, platform-neutral staging of a `.cell` directory import request.
#[cfg(any(target_arch = "wasm32", test))]
use std::collections::BTreeSet;

#[cfg(any(target_arch = "wasm32", test))]
use cell_storage::{MemoryStorage, StorageScheme, VirtualPath};
use serde::{Deserialize, Serialize};

#[cfg(any(target_arch = "wasm32", test))]
use crate::{ProjectStoreError, ProjectStoreErrorCode};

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
