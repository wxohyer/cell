#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandStatus, ProjectEntryRef, ProjectSessionCommandPort, ProjectSessionQueryPort,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::ThreeDResourceAdapter;
use std::{collections::BTreeMap, sync::Arc};

fn name(v: &str) -> SemanticName {
    if v.contains('.') {
        v.parse().unwrap()
    } else {
        format!("material.{v}").parse().unwrap()
    }
}
fn doc() -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.11, 0.2, 0.3, 0.4],
            metallic: 0.2,
            roughness: 0.6,
            emissive: [4., 0., 0.],
            normal_scale: 2.,
            occlusion_strength: 0.7,
        },
        alpha: AlphaMode::Blend,
        double_sided: true,
        textures: vec![],
    }))
}
fn request(a: AssetId, rev: u64, metallic: f64) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(998219).generate(),
        target: ThreeDResourceAdapter::material_root_ref(a),
        operation: name("material.pbr_parameters_set"),
        expected_revision: Some(rev),
        dry_run: false,
        arguments: BTreeMap::from([(
            name("material.parameters"),
            SemanticValue::Object(BTreeMap::from([
                (
                    name("base_color"),
                    SemanticValue::List([0.11, 0.2, 0.3, 0.4].map(SemanticValue::Number).to_vec()),
                ),
                (name("metallic"), SemanticValue::Number(metallic)),
                (name("roughness"), SemanticValue::Number(0.6)),
                (
                    name("emissive"),
                    SemanticValue::List([4., 0., 0.].map(SemanticValue::Number).to_vec()),
                ),
                (name("normal_scale"), SemanticValue::Number(2.)),
                (name("occlusion_strength"), SemanticValue::Number(0.7)),
            ])),
        )]),
    }
}
async fn author(s: &DesktopProjectSession, a: AssetId) -> cell_project::ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset: a,
            expected_project_revision: s.revision(),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn open(root: &std::path::Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    let s = DesktopProjectSession::open(root, mode).await.unwrap();
    s.register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    s
}
#[test]
fn project_prepare_cancel_noop_conflict_undo_redo_save_and_readonly_reopen() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("cell-material-actions-")
            .tempdir()
            .unwrap();
        let root = temporary.path().join("MaterialActions.cell");
        let project = SequenceIdGenerator::new(819120).generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Material actions"))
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
            SequenceIdGenerator::new(819120),
            "Material actions",
        )
        .await
        .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let s = open(&root, ProjectAccessMode::Writable).await;
        let imported = s
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project { id: project },
                    files: vec![cell_project::ProjectImportFile {
                        name: "Paint.cellmaterial".into(),
                        bytes: doc().encode().unwrap(),
                    }],
                },
                "Import material",
            )
            .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        let a = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Paint.cellmaterial").unwrap())
            .unwrap()
            .id;
        let before = author(&s, a).await;
        let history = s.history_state();
        let revision = s.revision();
        let noop = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.2),
            "No change".into(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(noop.is_none());
        assert_eq!(author(&s, a).await, before);
        assert_eq!(s.history_state(), history);
        let raw_noop = s
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, before.document.revision, 0.2),
                },
                "Raw no change",
            )
            .unwrap();
        assert_eq!(raw_noop.status, ProjectCommandStatus::Rejected);
        assert!(
            raw_noop
                .diagnostics
                .iter()
                .any(|d| d.message == ThreeDResourceAdapter::MATERIAL_NO_CHANGE_MESSAGE)
        );
        assert_eq!(s.revision(), revision);
        assert_eq!(s.history_state(), history);
        assert_eq!(author(&s, a).await, before);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change PBR".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(author(&s, a).await, before);
        assert_eq!(s.revision(), revision);
        assert_eq!(s.history_state(), history);
        drop(plan);
        assert_eq!(author(&s, a).await, before);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change PBR".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let stale = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.8),
            "Stale PBR".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let result = s.apply_prepared(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(s.history_state().undo_len, history.undo_len + 1);
        let changed = author(&s, a).await;
        assert!(changed.document.dirty);
        assert_eq!(changed.document.revision, before.document.revision + 1);
        let failure = s.apply_prepared(stale).await;
        assert!(
            failure.is_err()
                || failure
                    .as_ref()
                    .is_ok_and(|r| r.status != ProjectCommandStatus::Applied)
        );
        assert_eq!(author(&s, a).await, changed);
        for (command, expected) in [
            (ProjectCommand::Undo, &before.document),
            (ProjectCommand::Redo, &changed.document),
        ] {
            assert_eq!(
                s.execute_command(command, "History").unwrap().status,
                ProjectCommandStatus::Applied
            );
            let body = author(&s, a).await;
            assert_eq!(&body.document, expected);
        }
        assert_eq!(
            s.execute_command(ProjectCommand::Undo, "Undo for raw-equivalence")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let raw_baseline = author(&s, a).await;
        let raw = s
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, raw_baseline.document.revision, 0.9),
                },
                "Same PBR operation without preparation wrapper",
            )
            .unwrap();
        assert_eq!(raw.status, ProjectCommandStatus::Applied);
        let semantic = |r: &cell_project::ProjectCommandResult| {
            r.diff
                .changes
                .iter()
                .filter_map(|change| {
                    if let cell_project::ProjectChange::Semantic { diff, .. } = change {
                        Some(diff.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(semantic(&raw), semantic(&result));
        assert_eq!(author(&s, a).await.document.bytes, changed.document.bytes);
        assert_eq!(
            s.execute_command(
                ProjectCommand::CommitWorkingCopy {
                    asset: a,
                    message: "Save PBR".into()
                },
                "Save"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&s, a).await;
        assert!(!saved.document.dirty);
        drop(s);
        let writer = open(&root, ProjectAccessMode::Writable).await;
        let writer_history = writer.history_state();
        let restored_writer = author(&writer, a).await;
        assert_eq!(restored_writer.document.bytes, saved.document.bytes);
        assert_eq!(writer.history_state(), writer_history);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &writer,
            project,
            a,
            writer.revision(),
            request(a, restored_writer.document.revision, 0.3),
            "Edit reopened Material".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            writer.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            writer
                .execute_command(ProjectCommand::Undo, "Undo reopened edit")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            author(&writer, a).await.document.bytes,
            saved.document.bytes
        );
        drop(writer);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, a).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(restored.saved_revision, saved.saved_revision);
        assert!(!restored.document.dirty);
        let readonly_history = reopened.history_state();
        assert!(!readonly_history.can_undo && !readonly_history.can_redo);
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &reopened,
                project,
                a,
                reopened.revision(),
                request(a, restored.document.revision, 0.3),
                "Read only".into(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(author(&reopened, a).await, restored);
        assert_eq!(reopened.history_state(), readonly_history);
    });
}
