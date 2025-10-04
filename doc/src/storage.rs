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
        if !root.exists() {
            fs::create_dir_all(root)?;
        }
        let tmp_dir = TempDir::new_in(root.parent().unwrap_or_else(|| Path::new(".")))?;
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

        // Remove existing docs directory to avoid stale files
        if root.exists() {
            fs::remove_dir_all(root)?;
        }
        fs::create_dir_all(root.parent().unwrap_or_else(|| Path::new(".")))?;
        #[allow(deprecated)]
        let persistent_tmp = tmp_dir.into_path();
        fs::rename(&persistent_tmp, root)?;
        Ok(())
    }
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
