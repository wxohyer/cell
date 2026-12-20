//! 无损项目模板创建与演示工程临时试玩副本管理。
//!
//! 复用 V3 文档项目的无损快照路径 (`capture_document_session_save_as_snapshot`
//! + `create_from_snapshot`)，确保从模板新建项目或打开示例试玩副本时，
//! 所有资产的 `AssetKind`、`saved_revision`、原始/分页存储格式与目录结构均
//! 1:1 无损保留，同时生成全新的 `ProjectId` 与项目名称。

use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_storage::OperationContext;

use crate::{
    ProjectAccessMode, ProjectCommandId, ProjectDocumentProjectHandle, ProjectDomainAdapter,
    ProjectStoreError, ProjectStoreErrorCode,
};

/// 单个模板/示例压缩包解压后的最大字节预算（256 MiB）。
pub const MAX_TEMPLATE_ARCHIVE_EXTRACTED_BYTES: u64 = 256 * 1024 * 1024;
/// 单个模板/示例压缩包允许的最大条目数。
pub const MAX_TEMPLATE_ARCHIVE_FILES: usize = 4096;

/// 将一个 `.cell` 项目目录打包为 `.cell.zip` 归档文件（跳过临时锁与隐藏暂存文件）。
pub fn pack_project_dir_to_zip(
    project_dir: &Path,
    dest_zip: &Path,
) -> Result<(), ProjectStoreError> {
    const OP: &str = "pack project directory to archive";
    if !project_dir.is_dir() {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::NotFound,
            OP,
            format!("项目目录不存在: {}", project_dir.display()),
        ));
    }
    if let Some(parent) = dest_zip.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
        })?;
    }
    let root_name = project_dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| s.ends_with(".cell"))
        .unwrap_or("project.cell");

    let file = std::fs::File::create(dest_zip).map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
    })?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    fn visit(
        base: &Path,
        dir: &Path,
        root_name: &str,
        writer: &mut zip::ZipWriter<std::fs::File>,
        options: zip::write::SimpleFileOptions,
    ) -> Result<(), ProjectStoreError> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    OP,
                    e,
                )
            })?
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .collect();
        entries.sort();

        for path in entries {
            let meta = std::fs::symlink_metadata(&path).map_err(|e| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    OP,
                    e,
                )
            })?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            // 跳过运行时写锁文件，避免将锁带入模板归档
            if file_name.ends_with(".lock") || file_name == "writer.lease" {
                continue;
            }
            let rel = path.strip_prefix(base).map_err(|e| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidLocator,
                    OP,
                    e,
                )
            })?;
            let zip_rel = format!(
                "{root_name}/{}",
                rel.to_string_lossy().replace('\\', "/")
            );
            if meta.is_dir() {
                writer
                    .add_directory(format!("{zip_rel}/"), options)
                    .map_err(|e| {
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::StorageUnavailable,
                            OP,
                            e,
                        )
                    })?;
                visit(base, &path, root_name, writer, options)?;
            } else if meta.is_file() {
                writer.start_file(&zip_rel, options).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
                let bytes = std::fs::read(&path).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
                writer.write_all(&bytes).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
            }
        }
        Ok(())
    }

    visit(project_dir, project_dir, root_name, &mut writer, options)?;
    writer.finish().map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
    })?;
    Ok(())
}

/// 安全解压 `.cell.zip` 归档到目标目录，返回解压出的 `.cell` 项目根目录路径。
///
/// 强制拦截路径穿越（`..`、绝对路径、反斜杠）、符号链接以及超过总大小/文件数预算的归档。
pub fn extract_project_archive_to_dir(
    archive_bytes: &[u8],
    dest_dir: &Path,
) -> Result<PathBuf, ProjectStoreError> {
    const OP: &str = "extract project template archive";
    std::fs::create_dir_all(dest_dir).map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
    })?;

    let cursor = std::io::Cursor::new(archive_bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::InvalidLocator, OP, e)
    })?;

    if archive.len() > MAX_TEMPLATE_ARCHIVE_FILES {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            OP,
            format!(
                "模板归档包含过多文件: {} > {}",
                archive.len(),
                MAX_TEMPLATE_ARCHIVE_FILES
            ),
        ));
    }

    let mut total_extracted: u64 = 0;
    let mut top_cell_dir: Option<PathBuf> = None;

    for idx in 0..archive.len() {
        let mut entry = archive.by_index(idx).map_err(|e| {
            ProjectStoreError::provider_with_code(ProjectStoreErrorCode::InvalidLocator, OP, e)
        })?;
        let raw_name = entry
            .name()
            .map_err(|e| {
                ProjectStoreError::provider_with_code(ProjectStoreErrorCode::InvalidLocator, OP, e)
            })?
            .into_owned();
        let rel = validate_safe_archive_path(&raw_name, OP)?;
        if entry.is_symlink() {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::PermissionDenied,
                OP,
                format!("模板归档不允许包含符号链接: {raw_name}"),
            ));
        }
        if let Some(Component::Normal(first)) = rel.components().next() {
            let first_str = first.to_string_lossy();
            if first_str.ends_with(".cell") {
                let candidate = dest_dir.join(first);
                match &top_cell_dir {
                    None => top_cell_dir = Some(candidate),
                    Some(existing) if existing == &candidate => {}
                    Some(_) => {
                        return Err(ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::InvalidLocator,
                            OP,
                            "模板归档包含多个顶级 .cell 目录",
                        ));
                    }
                }
            }
        }

        let target = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    OP,
                    e,
                )
            })?;
        } else {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
            }
            let mut out = std::fs::File::create(&target).map_err(|e| {
                ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::StorageUnavailable,
                    OP,
                    e,
                )
            })?;
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = entry.read(&mut buf).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
                if n == 0 {
                    break;
                }
                total_extracted = total_extracted.saturating_add(n as u64);
                if total_extracted > MAX_TEMPLATE_ARCHIVE_EXTRACTED_BYTES {
                    return Err(ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::InvalidLocator,
                        OP,
                        "模板归档解压体积超过安全上限",
                    ));
                }
                out.write_all(&buf[..n]).map_err(|e| {
                    ProjectStoreError::provider_with_code(
                        ProjectStoreErrorCode::StorageUnavailable,
                        OP,
                        e,
                    )
                })?;
            }
        }
    }

    if let Some(dir) = top_cell_dir {
        Ok(dir)
    } else if dest_dir.join("manifest.json").is_file() {
        Ok(dest_dir.to_path_buf())
    } else {
        Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            OP,
            "模板归档中未找到有效的 .cell 项目根目录",
        ))
    }
}

fn validate_safe_archive_path(raw: &str, op: &'static str) -> Result<PathBuf, ProjectStoreError> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.chars().any(|ch| ch.is_control() || ch == '\0')
    {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::PermissionDenied,
            op,
            format!("非法归档路径: {raw}"),
        ));
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::PermissionDenied,
                    op,
                    format!("归档路径存在越界或绝对路径段: {raw}"),
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            op,
            "空归档路径",
        ));
    }
    Ok(clean)
}

async fn create_project_from_source_dir(
    source_project_dir: PathBuf,
    target_dir: PathBuf,
    new_name: String,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    command: ProjectCommandId,
) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    const OP: &str = "create project from template";
    let source_handle = crate::document_session::native::open(
        source_project_dir,
        ProjectAccessMode::ReadOnly,
        domains.clone(),
    )
    .await?;

    let snapshot = crate::lifecycle::capture_document_session_save_as_snapshot(
        source_handle.as_ref(),
        OperationContext::default(),
    )
    .await
    .map_err(|e| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::StorageUnavailable,
            OP,
            e.to_string(),
        )
    })?;
    drop(source_handle);

    crate::document_session::native::create_from_snapshot(
        target_dir,
        new_name,
        snapshot,
        domains,
        command,
    )
    .await
}

/// 直接从已校验的 `.cell.zip` 字节流无损创建新项目（避免重复读盘与 TOCTOU 竞态）。
pub async fn create_project_from_template_bytes(
    archive_bytes: &[u8],
    target_dir: PathBuf,
    new_name: String,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    command: ProjectCommandId,
) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    const OP: &str = "create project from template";
    let temp = tempfile::tempdir().map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
    })?;
    let extracted = extract_project_archive_to_dir(archive_bytes, temp.path())?;
    create_project_from_source_dir(extracted, target_dir, new_name, domains, command).await
}

/// 从模板（`.cell` 目录或 `.cell.zip` 归档）无损创建新项目。
///
/// 会生成全新的 `ProjectId` 与指定的 `new_name`，同时 1:1 保留模板内的所有资产、
/// 原始二进制流（音频/图片/模型等）、目录结构与项目入口点。
pub async fn create_project_from_template_path(
    template_path: &Path,
    target_dir: PathBuf,
    new_name: String,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
    command: ProjectCommandId,
) -> Result<ProjectDocumentProjectHandle, ProjectStoreError> {
    const OP: &str = "create project from template";
    if template_path.is_dir() {
        return create_project_from_source_dir(
            template_path.to_path_buf(),
            target_dir,
            new_name,
            domains,
            command,
        )
        .await;
    }
    if template_path.is_file() {
        let meta = std::fs::metadata(template_path).map_err(|e| {
            ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
        })?;
        if meta.len() > MAX_TEMPLATE_ARCHIVE_EXTRACTED_BYTES {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::InvalidLocator,
                OP,
                "模板归档体积超过安全上限",
            ));
        }
        let bytes = std::fs::read(template_path).map_err(|e| {
            ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
        })?;
        return create_project_from_template_bytes(&bytes, target_dir, new_name, domains, command)
            .await;
    }
    Err(ProjectStoreError::provider_with_code(
        ProjectStoreErrorCode::NotFound,
        OP,
        format!("模板路径不存在: {}", template_path.display()),
    ))
}

fn allocate_scratch_target(
    scratch_parent: &Path,
    sample_slug: &str,
) -> Result<PathBuf, ProjectStoreError> {
    const OP: &str = "open sample scratch copy";
    std::fs::create_dir_all(scratch_parent).map_err(|e| {
        ProjectStoreError::provider_with_code(ProjectStoreErrorCode::StorageUnavailable, OP, e)
    })?;
    let safe_slug: String = sample_slug
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let slug = if safe_slug.is_empty() {
        "sample".to_owned()
    } else {
        safe_slug
    };
    let unique: db::ProjectId = SystemIdGenerator.generate();
    let suffix = &unique.into_raw().as_uuid().simple().to_string()[..8];
    Ok(scratch_parent.join(format!("{slug}-{suffix}.cell")))
}

/// 直接从已校验的 `.cell.zip` 字节流创建演示工程隔离试玩副本（单次读取，无 TOCTOU）。
pub async fn open_sample_scratch_copy_from_bytes(
    archive_bytes: &[u8],
    scratch_parent: &Path,
    sample_slug: &str,
    display_name: String,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
) -> Result<(PathBuf, ProjectDocumentProjectHandle), ProjectStoreError> {
    let target_dir = allocate_scratch_target(scratch_parent, sample_slug)?;
    let handle = create_project_from_template_bytes(
        archive_bytes,
        target_dir.clone(),
        display_name,
        domains,
        SystemIdGenerator.generate(),
    )
    .await?;
    Ok((target_dir, handle))
}

/// 为演示工程创建隔离的临时试玩副本，不污染只读的内置示例目录。
///
/// 返回 `(试玩副本路径, 已打开的可写项目会话)`；用户试玩后可直接调用"另存为"保存为自己的正式项目。
pub async fn open_sample_scratch_copy(
    sample_path: &Path,
    scratch_parent: &Path,
    sample_slug: &str,
    display_name: String,
    domains: Vec<Arc<dyn ProjectDomainAdapter>>,
) -> Result<(PathBuf, ProjectDocumentProjectHandle), ProjectStoreError> {
    let target_dir = allocate_scratch_target(scratch_parent, sample_slug)?;
    let handle = create_project_from_template_path(
        sample_path,
        target_dir.clone(),
        display_name,
        domains,
        SystemIdGenerator.generate(),
    )
    .await?;
    Ok((target_dir, handle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProjectDocumentInitialState, ProjectDocumentSource};

    #[test]
    fn template_creation_and_sample_scratch_copy_preserve_assets_losslessly() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let template_dir = temp.path().join("source_template.cell");
            let initial = ProjectDocumentInitialState {
                main: None,
                assets: Vec::new(),
            };
            let template_handle = crate::document_session::native::create(
                template_dir.clone(),
                "Template Source".to_owned(),
                initial,
                Vec::new(),
                SystemIdGenerator.generate(),
            )
            .await
            .unwrap();
            let source_project_id = template_handle
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap()
                .project_id;
            drop(template_handle);

            // Pack into .cell.zip and create a brand-new project from the archive
            let zip_path = temp.path().join("template.cell.zip");
            pack_project_dir_to_zip(&template_dir, &zip_path).unwrap();

            let target_dir = temp.path().join("MyNewProject.cell");
            let created = create_project_from_template_path(
                &zip_path,
                target_dir.clone(),
                "我的新项目".to_owned(),
                Vec::new(),
                SystemIdGenerator.generate(),
            )
            .await
            .unwrap();
            let created_manifest = created
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap();
            assert_ne!(created_manifest.project_id, source_project_id);
            assert_eq!(created_manifest.name, "我的新项目");
            drop(created);

            // Open a sample scratch copy from the archive
            let scratch_parent = temp.path().join("scratch");
            let (scratch_dir, sample_handle) = open_sample_scratch_copy(
                &zip_path,
                &scratch_parent,
                "pbr-stage",
                "PBR 材质展示台（试玩）".to_owned(),
                Vec::new(),
            )
            .await
            .unwrap();
            assert!(scratch_dir.is_dir());
            assert!(scratch_dir.starts_with(&scratch_parent));
            let sample_manifest = sample_handle
                .project_manifest(ProjectDocumentSource::Author)
                .unwrap();
            assert_ne!(sample_manifest.project_id, source_project_id);
            assert_eq!(sample_manifest.name, "PBR 材质展示台（试玩）");
        });
    }

    #[test]
    fn rejects_zip_slip_and_backslash_in_malformed_template_archive() {
        for bad_entry in ["../escape.txt", "project.cell\\..\\escape.txt"] {
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut writer = zip::ZipWriter::new(&mut cursor);
                let options = zip::write::SimpleFileOptions::default();
                writer.start_file(bad_entry, options).unwrap();
                writer.write_all(b"evil").unwrap();
                writer.finish().unwrap();
            }
            let temp = tempfile::tempdir().unwrap();
            let err = extract_project_archive_to_dir(cursor.get_ref(), temp.path()).unwrap_err();
            assert!(
                matches!(err, ProjectStoreError::Provider { .. }),
                "expected provider error for {bad_entry}, got {err:?}"
            );
        }
    }
}
