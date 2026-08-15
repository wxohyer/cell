use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use cell_id::NamespacedIdGenerator;
use cell_permission::PrincipalId;
use cell_storage::{AsyncStorage, OperationContext};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AssetId, AssetImport, AssetKind, AssetPath, CanvasId, Document, DocumentId, DocumentNodeId,
    NodeKind, Point, Project, ProjectMetadata, ResourceError, ResourceRepository,
};

pub const DOCUMENT_SNAPSHOT_VERSION: u32 = 1;
pub const PROJECT_METADATA_SNAPSHOT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectMetadataSnapshot {
    pub schema_version: u32,
    pub metadata: ProjectMetadata,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentSnapshot {
    pub schema_version: u32,
    pub id: DocumentId,
    pub legacy_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub revision: u64,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub canvases: Vec<CanvasSnapshot>,
    pub metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CanvasSnapshot {
    pub id: CanvasId,
    pub legacy_id: Uuid,
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub nodes: Vec<DocumentNodeSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentNodeSnapshot {
    pub id: DocumentNodeId,
    pub legacy_id: Uuid,
    pub kind: NodeKind,
    pub position: Point,
    pub data: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyImportReport {
    pub metadata_asset: AssetId,
    pub document_assets: BTreeMap<Uuid, AssetId>,
}

#[derive(Debug, thiserror::Error)]
pub enum LegacyImportError {
    #[cfg(not(target_arch = "wasm32"))]
    #[error(transparent)]
    Legacy(#[from] crate::DocError),
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub struct LegacyProjectImporter;

impl LegacyProjectImporter {
    /// Loads the legacy directory without modifying it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(root: impl AsRef<Path>) -> Result<Project, LegacyImportError> {
        Ok(crate::ProjectLoader::load(root)?)
    }

    /// Imports a previously loaded legacy project with one atomic catalog publication.
    pub async fn import<S, G>(
        repository: &mut ResourceRepository<S, G>,
        project: &Project,
        author: PrincipalId,
        context: &OperationContext,
    ) -> Result<LegacyImportReport, LegacyImportError>
    where
        S: AsyncStorage,
        G: cell_id::IdGenerator,
    {
        let namespace = NamespacedIdGenerator::new(repository.catalog().project_id.into_raw());
        let metadata_asset = namespace.derive::<AssetId>("legacy:project-metadata");
        let metadata = ProjectMetadataSnapshot {
            schema_version: PROJECT_METADATA_SNAPSHOT_VERSION,
            metadata: project.metadata.clone(),
        };
        let mut imports = vec![AssetImport {
            id: metadata_asset,
            kind: AssetKind::Custom("cell.project-metadata+json".to_owned()),
            path: AssetPath::new("legacy/project-metadata.json")?,
            display_name: "Legacy project metadata".to_owned(),
            tags: BTreeSet::from(["legacy-import".to_owned()]),
            message: "Import legacy project metadata".to_owned(),
            bytes: serde_json::to_vec(&metadata)?,
        }];

        let mut document_assets = BTreeMap::new();
        for document in &project.documents {
            let asset_id =
                namespace.derive::<AssetId>(format!("legacy:document-asset:{}", document.id));
            let snapshot = document_snapshot(document, &namespace);
            imports.push(AssetImport {
                id: asset_id,
                kind: AssetKind::Document,
                path: AssetPath::new(format!("documents/{}.cell-document.json", document.id))?,
                display_name: document.name.clone(),
                tags: BTreeSet::from(["legacy-import".to_owned()]),
                message: "Import legacy document".to_owned(),
                bytes: serde_json::to_vec(&snapshot)?,
            });
            document_assets.insert(document.id, asset_id);
        }

        repository
            .import_assets_atomically(imports, author, context)
            .await?;
        Ok(LegacyImportReport {
            metadata_asset,
            document_assets,
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn load_and_import<S, G>(
        repository: &mut ResourceRepository<S, G>,
        legacy_root: impl AsRef<Path>,
        author: PrincipalId,
        context: &OperationContext,
    ) -> Result<LegacyImportReport, LegacyImportError>
    where
        S: AsyncStorage,
        G: cell_id::IdGenerator,
    {
        let project = Self::load(legacy_root)?;
        Self::import(repository, &project, author, context).await
    }
}

fn document_snapshot(document: &Document, namespace: &NamespacedIdGenerator) -> DocumentSnapshot {
    DocumentSnapshot {
        schema_version: DOCUMENT_SNAPSHOT_VERSION,
        id: namespace.derive(format!("legacy:document:{}", document.id)),
        legacy_id: document.id,
        name: document.name.clone(),
        description: document.description.clone(),
        revision: document.revision,
        created_at: document.created_at,
        updated_at: document.updated_at,
        canvases: document
            .canvases
            .iter()
            .map(|canvas| CanvasSnapshot {
                id: namespace.derive(format!("legacy:canvas:{}", canvas.id)),
                legacy_id: canvas.id,
                name: canvas.name.clone(),
                width: canvas.width,
                height: canvas.height,
                nodes: canvas
                    .nodes
                    .iter()
                    .map(|node| DocumentNodeSnapshot {
                        id: namespace.derive(format!("legacy:node:{}", node.id)),
                        legacy_id: node.id,
                        kind: node.kind.clone(),
                        position: node.position,
                        data: node.data.clone(),
                    })
                    .collect(),
            })
            .collect(),
        metadata: document.metadata.clone(),
    }
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::MemoryStorage;
    use tempfile::tempdir;

    use super::*;
    use crate::{Canvas, Node, ProjectId};

    fn legacy_project() -> Project {
        let mut project = Project::new("Legacy course");
        let mut document = Document::new("Lesson one");
        let mut canvas = Canvas::new("Root", 1920.0, 1080.0);
        canvas
            .nodes
            .push(Node::new(NodeKind::Blueprint, Point { x: 12.0, y: 24.0 }));
        document.canvases.push(canvas);
        project.add_document(document);
        project
    }

    #[test]
    fn legacy_directory_is_read_only_imported_with_typed_stable_ids() {
        pollster::block_on(async {
            let source = tempdir().unwrap();
            let project = legacy_project();
            crate::ProjectSaver::save(&project, source.path()).unwrap();
            let manifest_before = std::fs::read(source.path().join("manifest.ron")).unwrap();

            let loaded = LegacyProjectImporter::load(source.path()).unwrap();
            let mut author_ids = SequenceIdGenerator::new(100_000);
            let author = author_ids.generate();
            let mut repository = ResourceRepository::create(
                MemoryStorage::default(),
                SequenceIdGenerator::default(),
                loaded.metadata.name.clone(),
            )
            .await
            .unwrap();
            let report = LegacyProjectImporter::import(
                &mut repository,
                &loaded,
                author,
                &OperationContext::default(),
            )
            .await
            .unwrap();

            assert_eq!(report.document_assets.len(), 1);
            assert_eq!(repository.catalog().assets.len(), 2);
            let legacy_document_id = loaded.documents[0].id;
            let asset_id = report.document_assets[&legacy_document_id];
            let bytes = repository
                .load_current(asset_id, &OperationContext::default())
                .await
                .unwrap();
            let snapshot: DocumentSnapshot = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(snapshot.legacy_id, legacy_document_id);
            assert!(snapshot.id.to_string().starts_with("document:"));
            assert!(snapshot.canvases[0].id.to_string().starts_with("canvas:"));
            assert!(
                snapshot.canvases[0].nodes[0]
                    .id
                    .to_string()
                    .starts_with("docnode:")
            );
            assert_eq!(
                std::fs::read(source.path().join("manifest.ron")).unwrap(),
                manifest_before
            );
        });
    }

    #[test]
    fn deterministic_mapping_repeats_for_the_same_project_namespace() {
        let project = legacy_project();
        let mut ids = SequenceIdGenerator::new(7);
        let project_id: ProjectId = ids.generate();
        let namespace = NamespacedIdGenerator::new(project_id.into_raw());
        let first = document_snapshot(&project.documents[0], &namespace);
        let second = document_snapshot(&project.documents[0], &namespace);

        assert_eq!(first.id, second.id);
        assert_eq!(first.canvases[0].id, second.canvases[0].id);
        assert_eq!(
            first.canvases[0].nodes[0].id,
            second.canvases[0].nodes[0].id
        );
    }
}
