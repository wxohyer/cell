use super::*;
use scene_editor::{copy_scene_fragment, created_scene_entities};

async fn populated(f: &mut Fixture) -> (SceneEntityId, SceneEntityId, SceneEntityId) {
    let root = f.create(None, "Root").await;
    let child = f.create(Some(root), "Child").await;
    let prefab = f.prefab;
    f.apply(SceneEditRequest::InstantiatePrefab {
        parent: Some(child),
        prefab,
        name: "Instance".into(),
    })
    .await;
    let other = f.create(None, "Other").await;
    (root, child, other)
}

#[test]
fn fragment_copy_batch_duplicate_cut_paste_undo_redo_and_reopen_share_project_authority() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (root, child, other) = populated(&mut f).await;
        let before = f.document().await;
        let revision = f.session.revision();
        let history = f.session.history_state();
        let payload =
            copy_scene_fragment(f.target().project, f.scene, &before, &[root, child, other])
                .unwrap();
        assert_eq!(f.session.revision(), revision);
        assert_eq!(
            f.session.history_state(),
            history,
            "Copy cannot create author history"
        );
        let duplicated = f
            .apply(SceneEditRequest::CloneEntities {
                entities: vec![child, root, other],
            })
            .await;
        let clones = created_scene_entities(&duplicated, f.scene);
        assert_eq!(clones.len(), 2);
        assert_eq!(
            created_scene_entity(&duplicated, f.scene),
            None,
            "multiple roots have no implicit single selection"
        );
        let after_duplicate = f.document().await;
        assert_eq!(after_duplicate.entities.len(), before.entities.len() * 2);
        assert_eq!(
            after_duplicate.components.len(),
            before.components.len() * 2
        );
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, before);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, after_duplicate);

        let history = f.session.history_state();
        f.apply(SceneEditRequest::DeleteEntities {
            entities: vec![root, child, other],
        })
        .await;
        let after_cut = f.document().await;
        assert_eq!(after_cut.entities.len(), before.entities.len());
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(
            f.document().await,
            after_duplicate,
            "Undo restores exact identities and sibling order"
        );
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, after_cut);

        let history = f.session.history_state();
        let pasted = f
            .apply(SceneEditRequest::PasteFragment {
                payload,
                parent: None,
            })
            .await;
        let pasted_roots = created_scene_entities(&pasted, f.scene);
        assert_eq!(pasted_roots.len(), 2);
        assert!(pasted_roots.iter().all(|id| !before.entities.contains_key(id) && !after_cut.entities.contains_key(id)));
        let after_paste = f.document().await;
        assert_eq!(after_paste.entities.len(), before.entities.len() * 2);
        assert_eq!(after_paste.components.len(), before.components.len() * 2);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        let instances: Vec<_> = after_paste
            .components
            .values()
            .filter_map(|c| match &c.kind {
                SceneComponentKind::PrefabInstance {
                    prefab,
                    instance,
                    local_to_entity,
                    ..
                } => {
                    assert_eq!(*prefab, f.prefab);
                    assert_eq!(local_to_entity["root"], c.entity);
                    assert_eq!(
                        after_paste.entities[&c.entity]
                            .prefab_source
                            .as_ref()
                            .unwrap()
                            .instance,
                        *instance
                    );
                    Some(*instance)
                }
                _ => None,
            })
            .collect();
        assert_eq!(instances.len(), 2);
        assert_ne!(instances[0], instances[1]);
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, after_cut);
        execute(&f.session, ProjectCommand::Redo);
        assert_eq!(f.document().await, after_paste);

        f.apply(SceneEditRequest::Save {
            message: "Fragment roundtrip".into(),
        })
        .await;
        let saved = author(&f.session, f.scene).await;
        assert!(!saved.document.dirty);
        let directory = f.session.root().to_owned();
        drop(f.session);
        let reopened = DesktopProjectSession::open(&directory, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        register_adapters(&reopened);
        assert_eq!(
            author(&reopened, f.scene).await.document.bytes,
            saved.document.bytes
        );
        let history = reopened.history_state();
        let denied = prepare_scene_edit(
            &reopened,
            SceneEditTarget {
                project: reopened.manifest().project_id,
                scene: f.scene,
                expected_project_revision: reopened.revision(),
            },
            SceneEditRequest::DeleteEntities {
                entities: pasted_roots,
            },
            "ReadOnly delete",
            &mut f.ids,
            OperationContext::default(),
        )
        .await;
        assert!(matches!(denied, Err(error) if error.code() == Code::ReadOnly));
        assert_eq!(reopened.history_state(), history);
        assert_eq!(
            author(&reopened, f.scene).await.document.bytes,
            saved.document.bytes
        );
    });
}

#[test]
fn fragment_cross_scene_copy_and_raw_semantic_command_preserve_the_same_author_content() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let (root, child, _) = populated(&mut f).await;
        let source_scene = f.scene;
        let source = f.document().await;
        let source_bytes = author(&f.session, source_scene).await.document.bytes;
        let payload =
            copy_scene_fragment(f.target().project, source_scene, &source, &[root, child]).unwrap();
        let project = f.target().project;
        execute(
            &f.session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Target.scene".into(),
                kind: AssetKind::Scene,
            },
        );
        f.scene = f
            .session
            .current_catalog()
            .asset_by_path(&AssetPath::new("Target.scene").unwrap())
            .unwrap()
            .id;
        let result = f
            .apply(SceneEditRequest::PasteFragment {
                payload: payload.clone(),
                parent: None,
            })
            .await;
        let root = created_scene_entity(&result, f.scene)
            .expect("one pasted root with descendants must be recoverable");
        let destination = f.document().await;
        assert_eq!(destination.entities.len(), 3);
        assert_eq!(destination.roots, vec![root]);
        assert_eq!(destination.entities[&root].children.len(), 1);
        assert_eq!(
            author(&f.session, source_scene)
                .await
                .document
                .bytes
                .as_slice(),
            source_bytes.as_slice(),
        );
        let revision = author(&f.session, f.scene).await.document.revision;
        let history = f.session.history_state();
        let direct = execute(
            &f.session,
            ProjectCommand::ApplySemanticAction {
                asset: f.scene,
                request: SemanticActionRequest {
                    request_id: f.ids.generate(),
                    target: scene_editor::scene_root_ref(f.scene),
                    operation: "scene.fragment_paste".parse().unwrap(),
                    arguments: [(
                        "scene.fragment".parse().unwrap(),
                        SemanticValue::Text(payload),
                    )]
                    .into(),
                    expected_revision: Some(revision),
                    dry_run: false,
                },
            },
        );
        let root2 = created_scene_entity(&direct, f.scene).unwrap();
        assert_ne!(root, root2);
        let actual = f.document().await;
        assert_eq!(actual.entities.len(), destination.entities.len() * 2);
        assert_eq!(actual.components.len(), destination.components.len() * 2);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        let names = |doc: &SceneDocument, start: SceneEntityId| {
            let mut names = Vec::new();
            let mut stack = vec![start];
            while let Some(id) = stack.pop() {
                names.push(doc.entities[&id].name.clone());
                stack.extend(doc.entities[&id].children.iter().rev().copied());
            }
            names
        };
        assert_eq!(
            names(&actual, root),
            names(&actual, root2),
            "GUI-prepared and headless Action preserve the same ordered subtree"
        );
        execute(&f.session, ProjectCommand::Undo);
        assert_eq!(f.document().await, destination);
    });
}

#[test]
fn fragment_bad_payload_wrong_project_and_stale_preparation_never_mutate_authority() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let root = f.create(None, "Root").await;
        let before = f.document().await;
        let payload = copy_scene_fragment(f.target().project, f.scene, &before, &[root]).unwrap();
        let mut foreign: serde_json::Value = serde_json::from_str(&payload).unwrap();
        let different_project: db::ProjectId = f.ids.generate();
        foreign["source_project"] = serde_json::to_value(different_project).unwrap();
        for bad in [
            "{}".to_owned(),
            serde_json::to_string(&foreign).unwrap(),
            "x".repeat(scene_editor::MAX_SCENE_FRAGMENT_BYTES + 1),
        ] {
            let target = f.target();
            assert!(
                f.prepare_at(
                    target,
                    SceneEditRequest::PasteFragment {
                        payload: bad,
                        parent: None
                    },
                    OperationContext::default()
                )
                .await
                .is_err()
            );
            assert_eq!(f.document().await, before);
        }
        let prepared = f
            .prepare(SceneEditRequest::PasteFragment {
                payload,
                parent: None,
            })
            .await
            .unwrap();
        f.create(None, "Later").await;
        let newer = author(&f.session, f.scene).await;
        let history = f.session.history_state();
        let stale = f.session.apply_prepared(prepared).await;
        assert!(
            stale.is_err()
                || stale.is_ok_and(|result| result.status != ProjectCommandStatus::Applied)
        );
        assert_eq!(author(&f.session, f.scene).await, newer);
        assert_eq!(f.session.history_state(), history);
    });
}
