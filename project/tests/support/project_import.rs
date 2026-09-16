use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAccessMode, ProjectImportFileEntry, ProjectImportRequest, ProjectResourceSession,
    ProjectResourceState,
};
use cell_storage::{AsyncStorage, MemoryStorage, OperationContext, StorageScheme, VirtualPath};
use db::{
    AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference, ProjectManifest,
    ResourceCatalog,
};

pub async fn fixture() -> (ProjectManifest, ProjectImportRequest) {
    let mut ids = SystemIdGenerator;
    let manifest = ProjectManifest::new(ids.generate(), "Portable project");
    let asset = ids.generate();
    let revision = ids.generate();
    let bytes = b"portable model and texture bytes".to_vec();
    let blob = BlobId::for_bytes(&bytes);
    let mut catalog = ResourceCatalog::new(manifest.project_id, &manifest.name);
    let now = chrono::Utc::now();
    catalog.assets.insert(
        asset,
        AssetRecord {
            id: asset,
            kind: AssetKind::Binary,
            path: AssetPath::new("Assets/model.bin").unwrap(),
            display_name: "model.bin".into(),
            tags: Default::default(),
            current_revision: Some(revision),
            created_at: now,
            updated_at: now,
        },
    );
    catalog.revisions.insert(
        revision,
        AssetRevision {
            id: revision,
            asset_id: asset,
            parent: None,
            author: ids.generate(),
            created_at: now,
            message: "Original desktop revision".into(),
            blobs: vec![BlobReference {
                role: "content".into(),
                blob,
                len: bytes.len() as u64,
            }],
        },
    );
    let storage = MemoryStorage::default();
    let context = OperationContext::default();
    for (name, data) in [
        (
            "project.json".into(),
            serde_json::to_vec(&manifest).unwrap(),
        ),
        ("Content/Assets/model.bin".into(), bytes.clone()),
        (
            format!(".cell/objects/{}/{}", &blob.hex()[..2], blob.hex()),
            bytes,
        ),
    ] {
        storage
            .write_atomic_async(
                &VirtualPath::new(StorageScheme::Project, name).unwrap(),
                &data,
                &context,
            )
            .await
            .unwrap();
    }
    let session = ProjectResourceSession::create_with_system_ids(
        storage,
        ProjectResourceState::new(catalog, Default::default()).unwrap(),
        ProjectAccessMode::Writable,
    )
    .await
    .unwrap();
    let mut pending = vec![VirtualPath::new(StorageScheme::Project, "").unwrap()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in session.storage().list_async(&directory).await.unwrap() {
            if entry.is_directory {
                pending.push(entry.path);
            } else {
                files.push(ProjectImportFileEntry {
                    relative_path: entry.path.path().into(),
                    bytes: session
                        .storage()
                        .read_async(&entry.path, &context)
                        .await
                        .unwrap(),
                });
            }
        }
    }
    (manifest, ProjectImportRequest { files })
}
