use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use chrono::Utc;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use uuid::Uuid;

use crate::error::DocError;
use crate::model::{Document, Project, ProjectMetadata};

const MANIFEST_FILE: &str = "manifest.ron";
const DOCS_DIR: &str = "docs";

#[derive(Debug)]
pub struct ProjectLoader;

impl ProjectLoader {
    pub fn load(root: impl AsRef<Path>) -> Result<Project, DocError> {
        let root = root.as_ref();
        let manifest_path = root.join(MANIFEST_FILE);
        if !manifest_path.exists() {
            return Err(DocError::MissingManifest(manifest_path));
        }

        let manifest_str = fs::read_to_string(&manifest_path)?;
        let manifest: Manifest = ron::from_str(&manifest_str)?;

        let mut documents = Vec::new();
        for entry in manifest.documents {
            let doc_path = root.join(&entry.path);
            let doc_content = fs::read_to_string(&doc_path)?;
            let mut document: Document = ron::from_str(&doc_content)?;
            document.updated_at = entry.updated_at;
            documents.push(document);
        }

        Ok(Project {
            metadata: manifest.metadata,
            documents,
        })
    }
}

#[derive(Debug)]
pub struct ProjectSaver;

impl ProjectSaver {
    pub fn save(project: &Project, root: impl AsRef<Path>) -> Result<(), DocError> {
        let root = root.as_ref();
        let parent = root
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let tmp_dir = TempDir::new_in(parent)?;
        let tmp_root = tmp_dir.path().to_path_buf();
        fs::create_dir_all(tmp_root.join(DOCS_DIR))?;

        // Write documents first
        let mut doc_entries = Vec::new();
        for document in &project.documents {
            let file_name = format!("{}.ron", document.id);
            let relative_path = Path::new(DOCS_DIR).join(&file_name);
            let full_path = tmp_root.join(&relative_path);
            let pretty = PrettyConfig::new()
                .separate_tuple_members(true)
                .enumerate_arrays(true);
            let mut file = File::create(&full_path)?;
            let serialized = ron::ser::to_string_pretty(&document, pretty)?;
            file.write_all(serialized.as_bytes())?;
            doc_entries.push(DocumentEntry {
                id: document.id,
                name: document.name.clone(),
                path: relative_path.to_string_lossy().to_string(),
                updated_at: document.updated_at,
            });
        }

        // Write manifest
        let manifest = Manifest {
            metadata: ProjectMetadata {
                updated_at: Utc::now(),
                ..project.metadata.clone()
            },
            documents: doc_entries,
        };

        let manifest_path = tmp_root.join(MANIFEST_FILE);
        let pretty = PrettyConfig::new()
            .separate_tuple_members(true)
            .enumerate_arrays(true);
        let mut manifest_file = File::create(&manifest_path)?;
        let manifest_string = ron::ser::to_string_pretty(&manifest, pretty)?;
        manifest_file.write_all(manifest_string.as_bytes())?;

        install_project_directory(&tmp_dir, root, parent)?;
        Ok(())
    }
}

fn install_project_directory(staged: &TempDir, root: &Path, parent: &Path) -> Result<(), DocError> {
    if !root.exists() {
        fs::rename(staged.path(), root)?;
        return Ok(());
    }

    // Keep the previous project on the same filesystem until the staged
    // replacement is installed successfully. This makes ordinary rename
    // failures recoverable instead of deleting the last good copy first.
    let backup_dir = TempDir::new_in(parent)?;
    let previous_root = backup_dir.path().join("previous");
    fs::rename(root, &previous_root)?;

    if let Err(install_error) = fs::rename(staged.path(), root) {
        if let Err(restore_error) = fs::rename(&previous_root, root) {
            return Err(std::io::Error::new(
                install_error.kind(),
                format!(
                    "failed to install staged project ({install_error}); \
                     failed to restore previous project ({restore_error})"
                ),
            )
            .into());
        }
        return Err(install_error.into());
    }

    Ok(())
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    metadata: ProjectMetadata,
    documents: Vec<DocumentEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DocumentEntry {
    id: Uuid,
    name: String,
    path: String,
    updated_at: chrono::DateTime<Utc>,
}
