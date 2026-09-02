#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use cell_storage::DesktopFsStorage;
use cell_storage::{OperationContext, Storage, StorageError, StorageScheme, VirtualPath};
use chrono::Utc;
use ron::ser::PrettyConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::DocError;
use crate::model::{Document, Project, ProjectMetadata};

const MANIFEST_FILE: &str = "manifest.ron";
const DOCS_DIR: &str = "docs";

#[derive(Debug)]
pub struct ProjectLoader;

impl ProjectLoader {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(root: impl AsRef<Path>) -> Result<Project, DocError> {
        let root = root.as_ref();
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root)
            .build()?;
        match Self::load_from_storage(&storage) {
            Err(DocError::Storage(StorageError::NotFound(_))) => {
                Err(DocError::MissingManifest(root.join(MANIFEST_FILE)))
            }
            result => result,
        }
    }

    pub fn load_from_storage(storage: &impl Storage) -> Result<Project, DocError> {
        let context = OperationContext::default();
        let manifest_bytes = storage.read(&manifest_path()?, &context)?;
        let manifest: Manifest = ron::de::from_bytes(&manifest_bytes)?;

        let mut documents = Vec::with_capacity(manifest.documents.len());
        for entry in manifest.documents {
            let path = VirtualPath::new(StorageScheme::Project, &entry.path)?;
            let bytes = storage.read(&path, &context)?;
            let mut document: Document = ron::de::from_bytes(&bytes)?;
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
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save(project: &Project, root: impl AsRef<Path>) -> Result<(), DocError> {
        let storage = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, root.as_ref())
            .build()?;
        Self::save_to_storage(project, &storage)
    }

    pub fn save_to_storage(project: &Project, storage: &impl Storage) -> Result<(), DocError> {
        let context = OperationContext::default();
        let pretty = PrettyConfig::new()
            .separate_tuple_members(true)
            .enumerate_arrays(true);
        let mut doc_entries = Vec::with_capacity(project.documents.len());

        // Documents are immutable, content-addressed values. A failed write only leaves an
        // unreferenced value; the old manifest and every file it references remain valid.
        for document in &project.documents {
            let serialized = ron::ser::to_string_pretty(document, pretty.clone())?;
            let digest = hex::encode(Sha256::digest(serialized.as_bytes()));
            let relative_path = format!("{DOCS_DIR}/{}-{digest}.ron", document.id);
            let path = VirtualPath::new(StorageScheme::Project, &relative_path)?;
            storage.write_atomic(&path, serialized.as_bytes(), &context)?;
            doc_entries.push(DocumentEntry {
                id: document.id,
                name: document.name.clone(),
                path: relative_path,
                updated_at: document.updated_at,
            });
        }

        let manifest = Manifest {
            metadata: ProjectMetadata {
                updated_at: Utc::now(),
                ..project.metadata.clone()
            },
            documents: doc_entries,
        };
        let manifest_string = ron::ser::to_string_pretty(&manifest, pretty)?;
        storage.write_atomic(&manifest_path()?, manifest_string.as_bytes(), &context)?;
        storage.flush(StorageScheme::Project)?;
        Ok(())
    }
}

fn manifest_path() -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, MANIFEST_FILE)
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

#[cfg(test)]
mod tests {
    use cell_storage::{MemoryStorage, Storage};

    use super::*;

    #[test]
    fn memory_storage_roundtrip_uses_the_same_legacy_codec() {
        let storage = MemoryStorage::default();
        let mut project = Project::new("Memory legacy");
        project.add_document(Document::new("Document"));
        ProjectSaver::save_to_storage(&project, &storage).unwrap();

        let loaded = ProjectLoader::load_from_storage(&storage).unwrap();
        assert_eq!(loaded.metadata.name, "Memory legacy");
        assert_eq!(loaded.documents.len(), 1);
        assert_eq!(
            storage
                .list(&VirtualPath::new(StorageScheme::Project, DOCS_DIR).unwrap())
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn manifest_switches_only_after_content_addressed_documents_exist() {
        let storage = MemoryStorage::default();
        let mut project = Project::new("Atomic legacy");
        let document = Document::new("Document");
        let id = document.id;
        project.add_document(document);
        ProjectSaver::save_to_storage(&project, &storage).unwrap();
        let old_manifest = storage
            .read(&manifest_path().unwrap(), &OperationContext::default())
            .unwrap();

        project.get_document_mut(&id).unwrap().description = Some("changed".into());
        storage.inject_next_write_failure();
        assert!(ProjectSaver::save_to_storage(&project, &storage).is_err());
        assert_eq!(
            storage
                .read(&manifest_path().unwrap(), &OperationContext::default())
                .unwrap(),
            old_manifest
        );
        assert!(
            ProjectLoader::load_from_storage(&storage)
                .unwrap()
                .get_document(&id)
                .unwrap()
                .description
                .is_none()
        );
    }
}
