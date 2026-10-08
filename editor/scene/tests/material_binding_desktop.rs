#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

// Real filesystem and Desktop/DB reopen coverage for the current format baseline.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use cell_3d::document::{PrefabDocument, SceneDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator, SystemIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocument, ProjectAuthorDocumentRequest,
    ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectDomainQuery,
    ProjectEntryRef, ProjectResourceBlob, ProjectResourceBlobRequest, ProjectRevision,
    ProjectSessionQueryPort,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{PrefabProjectAdapter, SceneProjectAdapter, entity_ref, scene_root_ref};

#[derive(Clone, Debug, PartialEq)]
struct Images {
    author: ProjectAuthorDocument,
    saved: ProjectResourceBlob,
}

#[derive(Debug, Eq, PartialEq)]
enum DiskEntry {
    Directory,
    File(Vec<u8>),
}

fn disk_snapshot(root: &Path) -> BTreeMap<PathBuf, DiskEntry> {
    let mut result = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_owned();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                result.insert(relative, DiskEntry::Directory);
                pending.push(path);
            } else {
                assert!(kind.is_file(), "unexpected fixture file type: {path:?}");
                result.insert(relative, DiskEntry::File(std::fs::read(path).unwrap()));
            }
        }
    }
    result
}

fn disk_head(root: &Path) -> serde_json::Value {
    serde_json::from_slice(
        &std::fs::read(root.join(cell_project::publication::PROJECT_HEAD_PATH)).unwrap(),
    )
    .unwrap()
}

fn assert_current_head(root: &Path, revision: ProjectRevision) {
    let head = disk_head(root);
    assert_eq!(head["schema_version"], 1);
    assert_eq!(head["format_generation"], "cell-baseline-1");
    assert_eq!(head["generation"].as_u64(), Some(revision.value()));
}

async fn open(root: &Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    // This goes through ResourceRepository::open before opening the managed session.
    let session = DesktopProjectSession::open(root, mode).await.unwrap();
    session
        .register_domain_adapter(Arc::new(SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
        .unwrap();
    session
}

fn execute(session: &DesktopProjectSession, command: ProjectCommand) -> ProjectCommandResult {
    let result = session
        .execute_command(command, "Desktop material binding current baseline")
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    result
}

fn create_asset(session: &DesktopProjectSession, name: &str, kind: AssetKind) -> AssetId {
    execute(
        session,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: name.into(),
            kind,
        },
    );
    session
        .current_catalog()
        .asset_by_path(&AssetPath::new(name).unwrap())
        .unwrap()
        .id
}

fn action(
    session: &DesktopProjectSession,
    asset: AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    execute(
        session,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(
                    session.working_copy(asset).map_or(0, |copy| copy.revision),
                ),
                dry_run: false,
            },
        },
    );
}

fn translate(
    session: &DesktopProjectSession,
    asset: AssetId,
    target: SemanticRef,
    domain: &str,
    x: f64,
) {
    let arguments = [
        ("translation_x", x),
        ("translation_y", 0.),
        ("translation_z", 0.),
        ("rotation_x", 0.),
        ("rotation_y", 0.),
        ("rotation_z", 0.),
        ("rotation_w", 1.),
        ("scale_x", 1.),
        ("scale_y", 1.),
        ("scale_z", 1.),
    ]
    .into_iter()
    .map(|(key, value)| {
        (
            format!("{domain}.{key}").parse().unwrap(),
            SemanticValue::Number(value),
        )
    })
    .collect();
    action(
        session,
        asset,
        target,
        &format!("{domain}.transform_set"),
        arguments,
    );
}

fn save(session: &DesktopProjectSession, asset: AssetId) {
    execute(
        session,
        ProjectCommand::CommitWorkingCopy {
            asset,
            message: "Persist desktop author document".into(),
        },
    );
}

async fn images(session: &DesktopProjectSession, asset: AssetId) -> Images {
    let revision = session.revision();
    let project = session.manifest().project_id;
    let author = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision: revision,
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let saved = session
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project,
                asset,
                revision: author.saved_revision.unwrap(),
                role: "content".into(),
                max_bytes: 1024 * 1024,
                expected_project_revision: Some(revision),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(author.project_revision, revision);
    assert_eq!(saved.project_revision, revision);
    assert_eq!(author.asset, asset);
    assert_eq!(saved.asset, asset);
    Images { author, saved }
}

async fn prefab_root(session: &DesktopProjectSession, asset: AssetId) -> SemanticRef {
    session
        .query_domain(ProjectDomainQuery::new(asset))
        .await
        .unwrap()
        .snapshot
        .nodes
        .into_iter()
        .find(|node| node.reference.kind.as_str() == "prefab.entity")
        .unwrap()
        .reference
}

fn decode_scene(bytes: &[u8]) -> SceneDocument {
    SceneProjectAdapter::new().decode(bytes).unwrap()
}

fn decode_prefab(bytes: &[u8]) -> PrefabDocument {
    PrefabProjectAdapter::new().decode(bytes).unwrap()
}

fn assert_scene_identity(before: &SceneDocument, after: &SceneDocument) {
    assert_eq!(
        before.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(
        after.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    // Include full entity/component records, so IDs, ownership, order, and Transform
    // values are all preserved independently for the saved and dirty images.
    assert_eq!(after.name, before.name);
    assert_eq!(after.roots, before.roots);
    assert_eq!(after.entities, before.entities);
    assert_eq!(after.components, before.components);
}

fn assert_prefab_identity(before: &PrefabDocument, after: &PrefabDocument) {
    assert_eq!(
        before.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(
        after.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    assert_eq!(after.format_generation, before.format_generation);
    assert_eq!(after.schema_id, before.schema_id);
    assert_eq!(after.root, before.root);
    assert_scene_identity(&before.scene, &after.scene);
}

fn translation_x(bytes: &[u8], domain: &str) -> f64 {
    let scene = if domain == "scene" {
        decode_scene(bytes)
    } else {
        decode_prefab(bytes).scene
    };
    assert_eq!(
        scene.schema_version,
        cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
    );
    scene.transform(scene.roots[0]).unwrap().translation[0]
}

#[test]
fn current_scene_and_prefab_reopen_read_only_and_keep_editing_through_desktop() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("MaterialBindings.cell");
        let project = SequenceIdGenerator::new(81_000_000).generate();
        let workspace = ProjectWorkspace::create(
            &root,
            ProjectManifest::new(project, "Material bindings desktop"),
        )
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = ResourceRepository::create(
            storage,
            SequenceIdGenerator::new(81_000_000),
            "Material bindings desktop",
        )
        .await
        .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;

        let writer = open(&root, ProjectAccessMode::Writable).await;
        let scene = create_asset(&writer, "Main.scene", AssetKind::Scene);
        let prefab = create_asset(&writer, "Object.prefab", AssetKind::Prefab);
        action(
            &writer,
            scene,
            scene_root_ref(scene),
            "scene.entity_create",
            BTreeMap::from([(
                "scene.name".parse().unwrap(),
                SemanticValue::Text("Stable entity".into()),
            )]),
        );
        let scene_entity = decode_scene(&writer.working_copy(scene).unwrap().bytes).roots[0];
        let scene_target = entity_ref(scene, scene_entity);
        let prefab_target = prefab_root(&writer, prefab).await;
        translate(&writer, scene, scene_target.clone(), "scene", 1.);
        save(&writer, scene);
        translate(&writer, scene, scene_target.clone(), "scene", 2.);
        translate(&writer, prefab, prefab_target.clone(), "prefab", 3.);
        save(&writer, prefab);
        translate(&writer, prefab, prefab_target.clone(), "prefab", 4.);

        let old_scene = images(&writer, scene).await;
        let old_prefab = images(&writer, prefab).await;
        for image in [&old_scene, &old_prefab] {
            assert!(image.author.document.dirty);
            assert_ne!(image.author.document.bytes.as_slice(), image.saved.bytes);
        }
        assert_eq!(
            decode_scene(&old_scene.saved.bytes)
                .transform(scene_entity)
                .unwrap()
                .translation[0],
            1.
        );
        assert_eq!(
            decode_scene(&old_scene.author.document.bytes)
                .transform(scene_entity)
                .unwrap()
                .translation[0],
            2.
        );
        let prefab_definition = decode_prefab(&old_prefab.saved.bytes);
        assert_eq!(
            prefab_definition
                .scene
                .transform(prefab_definition.root)
                .unwrap()
                .translation[0],
            3.
        );
        assert_eq!(
            decode_prefab(&old_prefab.author.document.bytes)
                .scene
                .transform(prefab_definition.root)
                .unwrap()
                .translation[0],
            4.
        );
        let current_revision = writer.revision();
        assert_current_head(&root, current_revision);
        let current_scene = images(&writer, scene).await;
        let current_prefab = images(&writer, prefab).await;
        assert_scene_identity(
            &decode_scene(&old_scene.saved.bytes),
            &decode_scene(&current_scene.saved.bytes),
        );
        assert_scene_identity(
            &decode_scene(&old_scene.author.document.bytes),
            &decode_scene(&current_scene.author.document.bytes),
        );
        assert_prefab_identity(
            &decode_prefab(&old_prefab.saved.bytes),
            &decode_prefab(&current_prefab.saved.bytes),
        );
        assert_prefab_identity(
            &decode_prefab(&old_prefab.author.document.bytes),
            &decode_prefab(&current_prefab.author.document.bytes),
        );
        for (before, after) in [(&old_scene, &current_scene), (&old_prefab, &current_prefab)] {
            assert_eq!(
                after.author.document.revision,
                before.author.document.revision
            );
            assert!(after.author.document.dirty);
            assert_eq!(after.author.saved_revision, before.author.saved_revision);
        }
        let history_before_reopen = writer.history_state();
        assert!(history_before_reopen.can_undo);
        let current_catalog = writer.current_catalog();
        // Close the actual owner, including its lease heartbeat, before checking read-only I/O.
        drop(writer);
        let before_read_only = disk_snapshot(&root);
        let reader = open(&root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(reader.revision(), current_revision);
        assert_eq!(reader.current_catalog(), current_catalog);
        assert_eq!(images(&reader, scene).await, current_scene);
        assert_eq!(images(&reader, prefab).await, current_prefab);
        assert_eq!(prefab_root(&reader, prefab).await, prefab_target);
        // Read-only Desktop exposes no writable history operations; author/saved images
        // and the entire disk snapshot still have to stay byte-for-byte unchanged.
        assert!(!reader.history_state().can_undo);
        assert!(!reader.history_state().can_redo);
        assert_current_head(&root, current_revision);
        assert_eq!(disk_snapshot(&root), before_read_only);
        drop(reader);
        assert_eq!(disk_snapshot(&root), before_read_only);

        let writer = open(&root, ProjectAccessMode::Writable).await;
        assert_eq!(writer.revision(), current_revision);
        assert_eq!(writer.current_catalog(), current_catalog);
        assert_eq!(prefab_root(&writer, prefab).await, prefab_target);
        for (asset, target, domain, x) in [
            (scene, scene_target, "scene", 6.),
            (prefab, prefab_target, "prefab", 8.),
        ] {
            let before = images(&writer, asset).await;
            let revision = writer.revision();
            translate(&writer, asset, target, domain, x);
            let edited = images(&writer, asset).await;
            assert_eq!(writer.revision().value(), revision.value() + 1);
            assert_eq!(translation_x(&edited.author.document.bytes, domain), x);
            assert_eq!(edited.saved.bytes, before.saved.bytes);
            assert_current_head(&root, writer.revision());

            execute(&writer, ProjectCommand::Undo);
            assert_eq!(
                images(&writer, asset).await.author.document,
                before.author.document
            );
            assert_current_head(&root, writer.revision());
            execute(&writer, ProjectCommand::Redo);
            assert_eq!(
                images(&writer, asset).await.author.document,
                edited.author.document
            );
            assert_current_head(&root, writer.revision());
            save(&writer, asset);
            let saved = images(&writer, asset).await;
            assert!(!saved.author.document.dirty);
            assert_eq!(
                saved.saved.bytes.as_slice(),
                edited.author.document.bytes.as_slice()
            );
            assert_eq!(saved.author.document.bytes.as_slice(), saved.saved.bytes);
            assert_eq!(writer.revision().value(), revision.value() + 4);
            assert_current_head(&root, writer.revision());
        }
        let final_revision = writer.revision();
        let final_scene = images(&writer, scene).await;
        let final_prefab = images(&writer, prefab).await;
        assert_eq!(
            decode_scene(&final_scene.saved.bytes).roots,
            vec![scene_entity]
        );
        assert_eq!(
            decode_prefab(&final_prefab.saved.bytes).root,
            prefab_definition.root
        );
        drop(writer);
        let final_reader = open(&root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(final_reader.revision(), final_revision);
        assert_eq!(images(&final_reader, scene).await, final_scene);
        assert_eq!(images(&final_reader, prefab).await, final_prefab);
        assert_current_head(&root, final_revision);
    });
}
