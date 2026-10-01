#![cfg(not(target_arch = "wasm32"))]
use blueprint_editor::behavior::behavior_owner_ref;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use db::{AssetKind, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{PrefabProjectAdapter, SceneProjectAdapter};
use std::{collections::BTreeMap, sync::Arc};

#[test]
fn desktop_scene_and_prefab_use_opaque_migration_commands_and_reopen_embedded_behavior() {
    pollster::block_on(async {
        for prefab in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("Embedded.cell");
            let seed = if prefab { 68_100_000 } else { 68_000_000 };
            let project = SequenceIdGenerator::new(seed).generate();
            let workspace =
                ProjectWorkspace::create(&root, ProjectManifest::new(project, "Embedded")).unwrap();
            let storage = DesktopFsStorage::builder()
                .mount(
                    StorageScheme::Project,
                    workspace.layout().resource_storage_root(),
                )
                .build()
                .unwrap();
            drop(
                ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Embedded")
                    .await
                    .unwrap(),
            );
            let session = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
                .await
                .unwrap();
            if prefab {
                session
                    .register_domain_adapter(Arc::new(PrefabProjectAdapter::new_behavior()))
                    .unwrap();
            } else {
                session
                    .register_domain_adapter(Arc::new(SceneProjectAdapter::new_behavior()))
                    .unwrap();
            }
            let bootstrap = ProjectSessionCommandPort::prepare_domain_migration(
                &session,
                Vec::new(),
                "初始化新项目行为格式".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assert_eq!(bootstrap.preview().target_epoch, 9);
            assert_eq!(
                ProjectSessionCommandPort::apply_domain_migration(&session, bootstrap)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            let plan = ProjectSessionCommandPort::prepare_command(
                &session,
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: if prefab {
                        "Engine.prefab"
                    } else {
                        "Lesson.scene"
                    }
                    .into(),
                    kind: if prefab {
                        AssetKind::Prefab
                    } else {
                        AssetKind::Scene
                    },
                },
                "创建行为资源".into(),
                session.revision(),
            )
            .await
            .unwrap();
            let asset = plan.affected_assets()[0];
            assert_eq!(
                ProjectSessionCommandPort::apply_prepared(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            let plan = ProjectSessionCommandPort::prepare_domain_migration(
                &session,
                vec![asset],
                "升级行为格式".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assert_eq!(plan.preview().target_epoch, 9);
            assert_eq!(
                ProjectSessionCommandPort::apply_domain_migration(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Validated
            );
            let document = ProjectSessionQueryPort::read_author_document(
                &session,
                ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: session.revision(),
                    max_bytes: 16 * 1024 * 1024,
                },
                Default::default(),
            )
            .await
            .unwrap();
            let request = SemanticActionRequest {
                request_id: SequenceIdGenerator::new(seed + 500).generate(),
                target: behavior_owner_ref(asset.into_raw()),
                operation: "behavior.event_handler_ensure".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "behavior.host_event".parse().unwrap(),
                    SemanticValue::Text(
                        if prefab {
                            "prefab.ready"
                        } else {
                            "scene.ready"
                        }
                        .into(),
                    ),
                )]),
                expected_revision: Some(document.document.revision),
                dry_run: false,
            };
            let plan = ProjectSessionCommandPort::prepare_command(
                &session,
                ProjectCommand::ApplySemanticAction { asset, request },
                "创建生命周期处理".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assert_eq!(
                ProjectSessionCommandPort::apply_prepared(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            let plan = ProjectSessionCommandPort::prepare_command(
                &session,
                ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "保存内嵌定义".into(),
                },
                "保存".into(),
                session.revision(),
            )
            .await
            .unwrap();
            assert_eq!(
                ProjectSessionCommandPort::apply_prepared(&session, plan)
                    .await
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            drop(session);
            let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::ReadOnly)
                .await
                .unwrap();
            if prefab {
                reopened
                    .register_domain_adapter(Arc::new(PrefabProjectAdapter::new_behavior()))
                    .unwrap();
            } else {
                reopened
                    .register_domain_adapter(Arc::new(SceneProjectAdapter::new_behavior()))
                    .unwrap();
            }
            let document = ProjectSessionQueryPort::read_author_document(
                &reopened,
                ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: reopened.revision(),
                    max_bytes: 16 * 1024 * 1024,
                },
                Default::default(),
            )
            .await
            .unwrap();
            assert!(
                std::str::from_utf8(&document.document.bytes)
                    .unwrap()
                    .starts_with("{\n  ")
            );
            let scene = if prefab {
                PrefabProjectAdapter::new_behavior()
                    .decode(&document.document.bytes)
                    .unwrap()
                    .scene
            } else {
                SceneProjectAdapter::new_behavior()
                    .decode(&document.document.bytes)
                    .unwrap()
            };
            assert_eq!(scene.schema_version, 6);
            assert_eq!(scene.behavior.unwrap().definition.handlers.len(), 1);
            assert!(!document.document.dirty);
        }
    });
}
