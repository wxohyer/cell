#![cfg(unix)]
use super::blueprint_tests::{create_asset, fixture, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use crate::spatial_author_document::SceneAuthorSurface;
use cell_project::{ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus};
use cell_storage::OperationContext;
use std::sync::Arc;
fn open(app: &mut CellEditor, asset: db::AssetId) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    });
    settle(app, None);
    assert_eq!(
        app.project_controller.active_document().map(|p| p.0),
        Some(asset)
    );
}
fn prefab(app: &mut CellEditor) -> db::AssetId {
    // This local bootstrap deliberately uses the durable author API.
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
    assert!(!app.project_controller.has_pending_publication());
    let session = app.project_controller.automation_session().unwrap();
    let project = session.manifest().project_id;
    let generation = app.project_controller.automation_generation();
    let result = pollster::block_on(session.execute_command(
        ProjectCommand::CreateAsset {
            parent: cell_project::ProjectEntryRef::Project { id: project },
            name: "Author.prefab".into(),
            kind: db::AssetKind::Prefab,
        },
        "创建真实 Prefab 作者资源".into(),
    ))
    .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Applied);
    let result = app
        .project_controller
        .consume_automation_result(project, generation, result);
    settle(app, Some(result));
    session
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Prefab)
        .unwrap()
        .id
}
fn author(app: &CellEditor, asset: db::AssetId) -> cell_project::ProjectAuthorDocument {
    let session = app.project_controller.automation_session().unwrap();
    let snapshot = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: snapshot.project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}
fn run_toolbar(app: &mut CellEditor, action: crate::titlebar_toolbar::PrimaryAction) {
    app.sync_editor_titlebar();
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    let id = app
        .declarative
        .runtime()
        .scene()
        .with_widget(toolbar, |widget| {
            widget
                .as_any()
                .downcast_ref::<crate::titlebar_toolbar::TitlebarToolbar>()
                .unwrap()
                .action_id(action)
                .unwrap()
        })
        .unwrap();
    assert!(
        app.handle_editor_titlebar_action(&eui::UiAction::new(id, eui::UiActionKind::Activated))
    );
}
#[test]
fn scene_and_prefab_logic_navigation_does_not_create_or_modify_author_documents() {
    let (_temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    let prefab = prefab(&mut app);
    for asset in [scene, prefab] {
        open(&mut app, asset);
        let before = author(&app, asset);
        let session = app.project_controller.automation_session().unwrap();
        let history = session.history_state().unwrap();
        app.set_spatial_author_surface(SceneAuthorSurface::Logic)
            .unwrap();
        settle(&mut app, None);
        assert!(app.author_surface_is_blueprint());
        assert_eq!(
            app.editor_documents.spatial_author_surface(),
            Some(SceneAuthorSurface::Logic)
        );
        assert!(app.editor_documents.active_blueprint_views().is_some());
        assert!(app.project_controller.blueprint_snapshot().is_none());
        assert_eq!(author(&app, asset), before);
        app.set_spatial_author_surface(SceneAuthorSurface::Layout)
            .unwrap();
        settle(&mut app, None);
        assert!(!app.author_surface_is_blueprint());
        assert_eq!(author(&app, asset), before);
        assert_eq!(session.history_state().unwrap(), history);
    }
}
#[test]
fn scene_and_prefab_graph_commands_keep_real_owner_and_pending_write_across_faces() {
    let (temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    let prefab = prefab(&mut app);
    let mut saved_bytes = std::collections::BTreeMap::new();
    for asset in [scene, prefab] {
        open(&mut app, asset);
        assert_eq!(
            app.project_controller.active_document().map(|p| p.0),
            Some(asset),
            "open exact owner"
        );
        let original = author(&app, asset);
        app.set_spatial_author_surface(SceneAuthorSurface::Logic)
            .unwrap();
        settle(&mut app, None);
        run_toolbar(
            &mut app,
            crate::titlebar_toolbar::PrimaryAction::SpatialEnsure,
        );
        settle(&mut app, None);
        assert_eq!(
            app.project_controller.active_document().map(|p| p.0),
            Some(asset),
            "Ready exact owner"
        );
        let snapshot = app
            .project_controller
            .blueprint_snapshot()
            .expect("full owned author graph");
        assert_eq!(snapshot.asset, asset);
        assert!(matches!(
            snapshot.graph,
            blueprint_editor::GraphTarget::Definition { .. }
        ));
        assert!(
            matches!(&app.editor_titlebar.as_ref().unwrap().1,crate::titlebar_toolbar::ToolbarOwner::Document {asset: owner, graph:Some(graph), spatial_surface:Some(SceneAuthorSurface::Logic),..} if *owner==asset && *graph==snapshot.graph)
        );
        let context = app.project_controller.blueprint_edit_context().unwrap();
        let count = snapshot.document.nodes.len();
        app.apply_blueprint_action(BlueprintEditAction {
            context,
            kind: BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Float,
                position: Vec2::new(150., 80.),
            },
        });
        assert!(app.project_controller.has_pending_author_operation());
        app.set_spatial_author_surface(SceneAuthorSurface::Layout)
            .unwrap();
        settle(&mut app, None);
        app.set_spatial_author_surface(SceneAuthorSurface::Logic)
            .unwrap();
        settle(&mut app, None);
        assert_eq!(
            app.project_controller
                .blueprint_snapshot()
                .unwrap()
                .document
                .nodes
                .len(),
            count + 1
        );
        let changed = author(&app, asset);
        if asset == prefab {
            let adapter = scene_editor::PrefabProjectAdapter::new();
            let before = adapter.decode(&original.document.bytes).unwrap();
            let after = adapter.decode(&changed.document.bytes).unwrap();
            assert_eq!(after.root, before.root);
            assert_eq!(after.scene.entities, before.scene.entities);
            assert_eq!(
                after.schema_version,
                cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
            );
            assert!(
                after
                    .scene
                    .attachment
                    .as_ref()
                    .and_then(|attachment| attachment.inline_definition())
                    .is_some()
            );
        } else {
            let adapter = scene_editor::SceneProjectAdapter::new();
            assert_eq!(
                adapter.decode(&changed.document.bytes).unwrap().entities,
                adapter.decode(&original.document.bytes).unwrap().entities
            );
        }
        run_toolbar(
            &mut app,
            crate::titlebar_toolbar::PrimaryAction::BlueprintSave,
        );
        settle(&mut app, None);
        assert!(!author(&app, asset).document.dirty);
        saved_bytes.insert(asset, author(&app, asset).document.bytes);
    }
    drop(app);
    let session = pollster::block_on(cell_project::DesktopProjectSession::open(
        temp.path().join("blueprint.cell"),
        cell_project::ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
        .unwrap();
    use cell_project::ProjectSessionQueryPort;
    for asset in [scene, prefab] {
        let document = pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 32 * 1024 * 1024,
            },
            OperationContext::default(),
        ))
        .unwrap();
        assert!(!document.document.dirty);
        assert_eq!(
            document.document.bytes, saved_bytes[&asset],
            "cold reopen preserves exact confirmed graph bytes"
        );
        let scene = if asset == prefab {
            scene_editor::PrefabProjectAdapter::new()
                .decode(&document.document.bytes)
                .unwrap()
                .scene
        } else {
            scene_editor::SceneProjectAdapter::new()
                .decode(&document.document.bytes)
                .unwrap()
        };
        assert_eq!(
            scene.schema_version,
            cell_3d::document::SCENE_DOCUMENT_SCHEMA_VERSION
        );
        assert!(
            scene
                .attachment
                .as_ref()
                .and_then(|attachment| attachment.inline_definition())
                .is_some()
        );
    }
}

#[test]
fn partial_transform_picker_confirms_one_transaction_and_reopens_exact_author_nodes() {
    let (temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    let result = app.project_controller.scene_create_entity();
    settle(&mut app, Some(result));
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::SpatialEnsure,
    );
    settle(&mut app, None);
    let before = author(&app, scene);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
    let history_before = app
        .project_controller
        .automation_session()
        .unwrap()
        .history_state()
        .unwrap();
    let (target, _) = app
        .editor_documents
        .spatial_local_controls(&app.declarative);
    let (operation, component, add) = app
        .editor_documents
        .spatial_operation_controls(&app.declarative);
    for (id, index) in [(target, 0), (operation, 1), (component, 1)] {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_selected(Some(index));
            });
    }
    assert_eq!(
        author(&app, scene),
        before,
        "selection is only a view draft"
    );
    let result = app
        .editor_documents
        .action(
            &mut app.declarative,
            &mut app.project_controller,
            &eui::UiAction::new(add, eui::UiActionKind::Activated),
        )
        .unwrap();
    settle(&mut app, Some(result));
    let after = app.project_controller.blueprint_snapshot().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    {
        let before_cursor = snapshot
            .edit_cursor
            .expect("real memory-first author cursor");
        let after_cursor = after.edit_cursor.expect("real accepted author cursor");
        assert_eq!(after.project_revision, snapshot.project_revision);
        assert_eq!(after_cursor.session, before_cursor.session);
        assert_eq!(after_cursor.seq, before_cursor.seq + 1);
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    assert_eq!(
        after.project_revision.value(),
        snapshot.project_revision.value() + 1
    );
    assert_eq!(after.document_revision, snapshot.document_revision + 1);
    assert_eq!(
        app.project_controller
            .automation_session()
            .unwrap()
            .history_state()
            .unwrap()
            .undo_len,
        history_before.undo_len + 1
    );
    assert_eq!(
        after.document.nodes.len(),
        snapshot.document.nodes.len() + 4
    );
    assert_eq!(
        after.document.connections.len(),
        snapshot.document.connections.len() + 5
    );
    assert_eq!(
        after.author_definition.as_ref().unwrap().bindings.len(),
        snapshot.author_definition.as_ref().unwrap().bindings.len() + 1
    );
    assert!(
        app.editor_documents
            .action(
                &mut app.declarative,
                &mut app.project_controller,
                &eui::UiAction::new(add, eui::UiActionKind::Activated)
            )
            .is_none(),
        "old form source is retired"
    );
    let changed = author(&app, scene).document.bytes;
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::BlueprintUndo,
    );
    settle(&mut app, None);
    assert_eq!(author(&app, scene).document.bytes, before.document.bytes);
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::BlueprintRedo,
    );
    settle(&mut app, None);
    assert_eq!(author(&app, scene).document.bytes, changed);
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::BlueprintSave,
    );
    settle(&mut app, None);
    assert!(!author(&app, scene).document.dirty);
    drop(app);
    let session = pollster::block_on(cell_project::DesktopProjectSession::open(
        temp.path().join("blueprint.cell"),
        cell_project::ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    use cell_project::ProjectSessionQueryPort;
    let reopened = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset: scene,
            expected_project_revision: session.revision(),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    assert_eq!(reopened.document.bytes, changed);
    assert!(!reopened.document.dirty);
}

#[test]
fn local_target_picker_creates_one_owned_binding_and_node_and_rejects_old_form() {
    let (_temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    let prefab = prefab(&mut app);
    for asset in [scene, prefab] {
        open(&mut app, asset);
        if asset == scene {
            let result = app.project_controller.scene_create_entity();
            settle(&mut app, Some(result));
        }
        app.set_spatial_author_surface(SceneAuthorSurface::Logic)
            .unwrap();
        settle(&mut app, None);
        run_toolbar(
            &mut app,
            crate::titlebar_toolbar::PrimaryAction::SpatialEnsure,
        );
        settle(&mut app, None);
        let snapshot = app.project_controller.blueprint_snapshot().unwrap().clone();
        let history_before = app
            .project_controller
            .automation_session()
            .unwrap()
            .history_state()
            .unwrap();
        assert!(!snapshot.spatial_local_choices.is_empty());
        let before = author(&app, asset);
        let (select, add) = app
            .editor_documents
            .spatial_local_controls(&app.declarative);
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(select, |w| {
                w.as_any_mut()
                    .downcast_mut::<eui::Select>()
                    .unwrap()
                    .set_selected(Some(0))
            });
        assert_eq!(author(&app, asset), before, "picker selection is view-only");
        let result = app
            .editor_documents
            .action(
                &mut app.declarative,
                &mut app.project_controller,
                &eui::UiAction::new(add, eui::UiActionKind::Activated),
            )
            .unwrap();
        settle(&mut app, Some(result));
        let after = app.project_controller.blueprint_snapshot().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        {
            let before_cursor = snapshot
                .edit_cursor
                .expect("real memory-first author cursor");
            let after_cursor = after.edit_cursor.expect("real accepted author cursor");
            assert_eq!(after.project_revision, snapshot.project_revision);
            assert_eq!(after_cursor.session, before_cursor.session);
            assert_eq!(after_cursor.seq, before_cursor.seq + 1);
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        assert_eq!(
            after.project_revision.value(),
            snapshot.project_revision.value() + 1
        );
        assert_eq!(after.document_revision, snapshot.document_revision + 1);
        assert_eq!(
            app.project_controller
                .automation_session()
                .unwrap()
                .history_state()
                .unwrap()
                .undo_len,
            history_before.undo_len + 1
        );
        assert_eq!(
            after.document.nodes.len(),
            snapshot.document.nodes.len() + 1
        );
        let definition = after.author_definition.as_ref().unwrap();
        assert_eq!(
            definition.bindings.len(),
            snapshot.author_definition.as_ref().unwrap().bindings.len() + 1
        );
        assert!(
            after
                .document
                .nodes
                .iter()
                .any(|node| node.template == blueprint_editor::NodeTemplate::GetBinding)
        );
        let after_author = author(&app, asset);
        assert!(
            app.editor_documents
                .action(
                    &mut app.declarative,
                    &mut app.project_controller,
                    &eui::UiAction::new(add, eui::UiActionKind::Activated)
                )
                .is_none(),
            "old form source is retired at revision change"
        );
        assert_eq!(author(&app, asset), after_author);
        run_toolbar(
            &mut app,
            crate::titlebar_toolbar::PrimaryAction::BlueprintUndo,
        );
        settle(&mut app, None);
        assert_eq!(
            author(&app, asset).document.bytes,
            before.document.bytes,
            "one undo restores binding, slot and node atomically"
        );
    }
}
