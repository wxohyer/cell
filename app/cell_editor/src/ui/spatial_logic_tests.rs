#![cfg(unix)]
use super::blueprint_tests::{create_asset, fixture, settle};
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::project_controller::ProjectAssetTemplate;
use crate::spatial_author_document::SceneAuthorSurface;
use cell_project::{ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus};
use cell_storage::OperationContext;
use std::sync::Arc;
pub(super) fn open(app: &mut CellEditor, asset: db::AssetId) {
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
    // Publish the initial owners independently of the later graph edits.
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
    assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
    let result = app
        .project_controller
        .consume_automation_result(project, generation, result);
    settle(app, Some(result));
    let saved = app.project_controller.save_project();
    settle(app, Some(saved));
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
fn toolbar_id(
    app: &mut CellEditor,
    action: crate::titlebar_toolbar::PrimaryAction,
) -> eui::WidgetId {
    app.sync_editor_titlebar();
    let toolbar = app.editor_titlebar.as_ref().unwrap().0;
    app.declarative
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
        .unwrap()
}
fn run_toolbar(app: &mut CellEditor, action: crate::titlebar_toolbar::PrimaryAction) {
    let id = toolbar_id(app, action);
    assert!(
        app.handle_editor_titlebar_action(&eui::UiAction::new(id, eui::UiActionKind::Activated))
    );
}

fn click_toolbar(app: &mut CellEditor, action: crate::titlebar_toolbar::PrimaryAction) {
    let button = toolbar_id(app, action);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(button, |w| w.bounds())
        .unwrap();
    assert!(bounds.width() > 0. && bounds.height() > 0.);
    let mut input = input::UiInputCollector::default();
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    let size = Vec2::new(1440., 1000.);
    input.primary_pressed();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), size);
    app.process_frame(frame, size);
    input.primary_released();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), size);
    app.process_frame(frame, size);
    settle(app, None);
}

pub(super) fn click_logic(app: &mut CellEditor) {
    click_toolbar(app, crate::titlebar_toolbar::PrimaryAction::SpatialLogic);
}

#[test]
fn effect_logic_toolbar_lazily_opens_one_editable_empty_graph() {
    use crate::titlebar_toolbar::PrimaryAction;
    let (temp, mut app, _) = fixture();
    let effect = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    // Publish both newly created resources before exercising the isolated toolbar save.
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert!(!app.project_controller.has_pending_publication());
    open(&mut app, effect);
    let before = author(&app, effect);
    let session = app.project_controller.automation_session().unwrap();
    let documents = session.document_session().unwrap();
    let undo_len = || {
        let baseline = documents.current_open_document(effect).unwrap().baseline;
        documents.document_history(baseline).unwrap().undo_len
    };
    let before_undo = undo_len();
    click_logic(&mut app);
    assert!(app.author_surface_is_blueprint());
    assert!(app.editor_documents.active_blueprint_views().is_some());
    let context = app
        .project_controller
        .blueprint_edit_context()
        .unwrap_or_else(|| {
            panic!(
                "missing effect context: {}",
                app.project_controller.blueprint_status()
            )
        });
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(snapshot.asset, effect);
    assert!(snapshot.document.nodes.is_empty());
    assert!(
        snapshot
            .author_definition
            .as_ref()
            .unwrap()
            .handlers
            .is_empty()
    );
    assert_eq!(snapshot.document_revision, before.document.revision + 1);
    assert_eq!(undo_len(), before_undo + 1);
    run_toolbar(&mut app, PrimaryAction::SpatialLogic);
    settle(&mut app, None);
    assert_eq!(
        app.project_controller.blueprint_edit_context(),
        Some(context)
    );
    assert_eq!(undo_len(), before_undo + 1);
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(150., 80.),
        },
    });
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        1
    );
    run_toolbar(&mut app, PrimaryAction::BlueprintUndo);
    settle(&mut app, None);
    assert!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .is_empty()
    );
    run_toolbar(&mut app, PrimaryAction::BlueprintRedo);
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        1
    );
    run_toolbar(&mut app, PrimaryAction::BlueprintSave);
    settle(&mut app, None);
    assert!(!app.project_controller.blueprint_snapshot().unwrap().dirty);
    drop(session);
    drop(app);
    let mut reopened = super::blueprint_tests::app(&temp);
    let result =
        reopened
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(result));
    open(&mut reopened, effect);
    click_logic(&mut reopened);
    let persisted = reopened.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(persisted.graph, context.graph);
    assert_eq!(persisted.document.nodes.len(), 1);
    assert!(!persisted.dirty);
}

#[test]
fn effect_logic_toolbar_readonly_does_not_synthesize_an_attachment() {
    let (temp, mut app, _) = fixture();
    let effect = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    drop(app);
    let mut app = super::blueprint_tests::app(&temp);
    let opened = app.project_controller.open_project_path_with_access(
        &temp.path().join("blueprint.cell"),
        "只读打开特效",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut app, Some(opened));
    open(&mut app, effect);
    let before = author(&app, effect);
    click_logic(&mut app);
    assert!(app.author_surface_is_blueprint());
    assert!(app.project_controller.blueprint_edit_context().is_none());
    assert!(app.project_controller.blueprint_status().contains("只读"));
    let (operation, _, add) = app
        .editor_documents
        .spatial_operation_controls(&app.declarative);
    let scene = app.declarative.runtime().scene();
    scene
        .with_widget(operation, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            assert_eq!(
                select.options()[0].value(),
                ::blueprint::HostOperation::EffectSetEmitterEnabled.identifier()
            );
        })
        .unwrap();
    assert_eq!(
        scene.with_widget(add, |w| {
            w.as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .is_enabled()
        }),
        Some(false)
    );
    assert_eq!(author(&app, effect), before);
}

#[test]
fn effect_logic_remounts_particle_inspector_with_current_readonly_selection() {
    fn inspect(widget: &dyn eui::Widget, global_title: &mut bool, play_enabled: &mut Option<bool>) {
        if let Some(label) = widget.as_any().downcast_ref::<eui::Label>() {
            *global_title |= label.text().starts_with("全局设置 · ");
        }
        if let Some(select) = widget.as_any().downcast_ref::<eui::Select>()
            && select
                .options()
                .iter()
                .any(|o| o.value().ends_with(":periodic"))
        {
            *play_enabled = Some(select.is_enabled());
        }
        widget.visit_all_children(&mut |child| inspect(child, global_title, play_enabled));
    }
    let (_temp, mut app, _) = fixture();
    let effect = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    open(&mut app, effect);
    click_logic(&mut app);
    assert!(app.execute_command_id("view.particle-hierarchy"));
    settle(&mut app, None);
    let select = eui::UiAction::new(
        app.particle_workbench.hierarchy_tree_id_for_test(),
        eui::UiActionKind::SelectionChanged,
    )
    .with_value(eui::UiActionValue::Selection {
        index: 0,
        key: Some(eui::UiSelectionKey::Text("global".into())),
    });
    assert!(app.handle_particle_workbench_action(&select));
    settle(&mut app, None);
    let mut global_title = false;
    let mut play_enabled = None;
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.secondary_side_bar, |sidebar| {
            inspect(sidebar, &mut global_title, &mut play_enabled);
        })
        .unwrap();
    assert!(global_title);
    assert_eq!(play_enabled, Some(false));
}

#[test]
fn new_scene_and_prefab_open_distinct_empty_graphs_without_editing_the_owner() {
    let (_temp, mut app, _) = fixture();
    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    let prefab = prefab(&mut app);
    let mut graphs = Vec::new();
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
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.asset, asset);
        assert!(snapshot.document.nodes.is_empty());
        assert!(app.project_controller.blueprint_edit_context().is_some());
        assert!(!graphs.contains(&snapshot.graph));
        graphs.push(snapshot.graph);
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
    let mut reopened = super::blueprint_tests::app(&temp);
    let result = reopened.project_controller.open_project_path_with_access(
        &temp.path().join("blueprint.cell"),
        "只读打开场景与预制体",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut reopened, Some(result));
    for asset in [scene, prefab] {
        open(&mut reopened, asset);
        let document = author(&reopened, asset);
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
    let provider = cell_project::DesktopProjectStoreProvider::new();
    let session = pollster::block_on(
        crate::project_controller::document_project::open_v3_session(
            &provider,
            cell_project::ProjectLocator::DesktopPath(temp.path().join("blueprint.cell")),
            cell_project::ProjectAccessMode::ReadOnly,
        ),
    )
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    let reopened = pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset: scene,
            expected_project_revision: session.current_project_revision().unwrap(),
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

#[test]
#[ignore = "exercises the Prefabs of CELL_PREFAB_PREVIEW_PROJECT on a temporary writable copy"]
fn document_project_prefab_logic_survives_save_and_reopen() {
    use cell_project::ProjectAccessMode;
    use std::time::{Duration, Instant};

    let temp = tempfile::tempdir().unwrap();
    let source = std::path::PathBuf::from(std::env::var_os("CELL_PREFAB_PREVIEW_PROJECT").unwrap());
    let clone = temp.path().join("Preview.cell");
    super::application_run_project_concurrency_tests::copy_project(&source, &clone).unwrap();
    let launch = |access| {
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            eui_winit::PlatformKind::MacOs,
        ));
        app.project_controller
            .set_product_user_state_provider_for_test(temp.path().join("state"));
        let result =
            app.project_controller
                .open_project_path_with_access(&clone, "打开验证副本", access);
        assert!(result.error_code.is_none(), "{result:?}");
        app.apply_project_outcome(result);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(preview) = app.project_controller.saved_open_preview() {
                let generation = preview.generation;
                app.project_controller
                    .mark_saved_preview_presented(generation);
            }
            if let Some(result) = app.project_controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
                app.apply_project_outcome(result);
            }
            let frame = app.update(&Default::default(), Vec2::new(1440., 1000.));
            app.process_frame(frame, Vec2::new(1440., 1000.));
            if app
                .project_controller
                .automation_session()
                .is_some_and(|s| {
                    s.current_catalog().is_ok_and(|catalog| {
                        catalog
                            .assets
                            .values()
                            .any(|record| record.kind == db::AssetKind::Prefab)
                    })
                })
            {
                break;
            }
            assert!(Instant::now() < deadline, "project directory did not load");
            std::thread::sleep(Duration::from_millis(2));
        }
        app
    };

    let mut app = launch(ProjectAccessMode::Writable);
    let prefabs: Vec<_> = app
        .project_controller
        .automation_session()
        .unwrap()
        .current_catalog()
        .unwrap()
        .assets
        .into_values()
        .filter(|record| record.kind == db::AssetKind::Prefab)
        .collect();
    let adapter = scene_editor::PrefabProjectAdapter::new();
    for record in &prefabs {
        open(&mut app, record.id);
        let scene = app.project_controller.scene_snapshot().unwrap_or_else(|| {
            panic!(
                "{}: {:?}",
                record.path.as_str(),
                app.project_controller.scene_error()
            )
        });
        assert_eq!(scene.scene_asset, record.id);
        assert_eq!(scene.root_kind, scene_editor::SceneRootKind::Prefab);
        eprintln!(
            "opened Prefab {} with {} entities",
            record.path.as_str(),
            scene.scene.entities.len()
        );
    }
    // Edit the course definition used by Main.scene. The import record pins a different
    // Prefab to its original conversion baseline.
    let asset = prefabs
        .iter()
        .find(|r| r.path.as_str() == "Models/FourStrokeEngine.prefab")
        .expect("course Prefab")
        .id;
    open(&mut app, asset);
    let original = adapter.decode(&author(&app, asset).document.bytes).unwrap();
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::SpatialEnsure,
    );
    settle(&mut app, None);
    let snapshot = app
        .project_controller
        .blueprint_snapshot()
        .unwrap_or_else(|| panic!("{}", app.project_controller.blueprint_status()));
    assert_eq!(snapshot.asset, asset);
    let count = snapshot.document.nodes.len();
    let graph = snapshot.graph;
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(150., 80.),
        },
    });
    let mut submitted = String::new();
    app.with_workbench_mut(|w| submitted = w.chrome().status_left.clone());
    settle(&mut app, None);
    let mut resolved = String::new();
    app.with_workbench_mut(|w| resolved = w.chrome().status_left.clone());
    assert_eq!(
        app.project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .len(),
        count + 1,
        "node edit: {submitted} -> {resolved}; {}",
        app.project_controller.blueprint_status()
    );
    run_toolbar(
        &mut app,
        crate::titlebar_toolbar::PrimaryAction::BlueprintSave,
    );
    settle(&mut app, None);
    assert!(!author(&app, asset).document.dirty);
    drop(app);

    let mut app = launch(ProjectAccessMode::ReadOnly);
    open(&mut app, asset);
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let snapshot = app
        .project_controller
        .blueprint_snapshot()
        .expect("reopened owner graph");
    assert_eq!(
        (
            snapshot.asset,
            snapshot.graph,
            snapshot.document.nodes.len()
        ),
        (asset, graph, count + 1)
    );
    let saved = adapter.decode(&author(&app, asset).document.bytes).unwrap();
    assert_eq!(saved.root, original.root);
    assert_eq!(saved.scene.entities, original.scene.entities);
    assert_eq!(saved.scene.components, original.scene.components);
}

#[test]
#[ignore = "checks original import pins on a temporary FourStroke project copy"]
fn document_project_prefab_import_pin_rejects_first_edit_without_dirtying() {
    use cell_id::IdGeneratorExt;
    use cell_project::{
        DesktopProjectStoreProvider, ProjectAccessMode, ProjectDocumentSource, ProjectLocator,
        ProjectStoreProvider,
    };

    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Pinned.cell");
        let source = std::env::var_os("CELL_PREFAB_PREVIEW_PROJECT").unwrap();
        super::application_run_project_concurrency_tests::copy_project(
            std::path::Path::new(&source),
            &path,
        )
        .unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
        crate::session_api::configure_product_provider(&provider).unwrap();
        let locator = ProjectLocator::DesktopPath(path);
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let state = session.state().unwrap();
        let listing = session
            .list_project_documents(ProjectDocumentSource::Author, None, 128)
            .await
            .unwrap();
        assert!(listing.next_after.is_none());
        let record = listing
            .assets
            .iter()
            .find(|a| {
                a.kind == db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
            })
            .unwrap();
        let imported = session
            .read_execution_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset: record.id,
                    expected_project_revision: listing.revision,
                    max_bytes: 8 << 20,
                },
                None,
                OperationContext::default(),
            )
            .await
            .unwrap();
        let owned = listing
            .assets
            .iter()
            .find(|a| {
                a.kind == db::AssetKind::Prefab
                    && imported.references.iter().any(|r| {
                        r.asset == a.id
                            && r.pinned_revision.is_some()
                            && r.pinned_revision == a.current_revision
                    })
            })
            .unwrap();
        let opened = session.open_document(owned.id).await.unwrap();
        assert_eq!(session.state().unwrap(), state);
        let old = opened.working.encode();
        let original_refs = opened.working.referenced_assets().to_vec();
        assert!(!original_refs.is_empty());
        let edit = ProjectCommand::ApplySemanticAction {
            asset: owned.id,
            request: cell_semantics::SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::behavior::behavior_owner_ref(owned.id.into_raw()),
                operation: "behavior.event_handler_ensure".parse().unwrap(),
                arguments: [(
                    "behavior.host_event".parse().unwrap(),
                    cell_semantics::SemanticValue::Text("prefab.ready".into()),
                )]
                .into(),
                expected_revision: Some(opened.baseline.document_revision()),
                dry_run: false,
            },
        };
        let failure = session
            .execute_document_command(opened.baseline, edit)
            .await
            .err()
            .expect("a revision pinned by the import record cannot be replaced");
        assert_eq!(
            failure.code(),
            cell_project::ProjectSessionErrorCode::RevisionConflict,
            "{failure}"
        );
        assert!(
            failure.provider_message().contains(record.path.as_str()),
            "{failure}"
        );
        assert_eq!(session.state().unwrap(), state);
        assert_eq!(
            session.document_history(opened.baseline).unwrap().undo_len,
            0
        );
        let current = session.current_open_document(owned.id).unwrap();
        assert_eq!(current.working.encode(), old);
        assert_eq!(current.working.referenced_assets(), original_refs);
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .open_saved_document(owned.id)
                .await
                .unwrap()
                .working
                .encode(),
            old
        );
        assert_eq!(
            reopened
                .open_document(owned.id)
                .await
                .unwrap()
                .working
                .encode(),
            old
        );
    });
}

/// Exercise extracted files, not the live session that produced them. The
/// writable clone includes the selected Reader epoch and its companion record.
fn check_extracted_effect_project(folder: &str, expected_nodes: usize) {
    let root = std::path::PathBuf::from(std::env::var_os("CELL_FX_ACCEPTANCE_DIR").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("Blueprint.cell");
    super::application_run_project_concurrency_tests::copy_project(
        &root.join(folder).join("blueprint.cell"),
        &project,
    )
    .unwrap();
    let launch = || {
        let mut editor = super::blueprint_tests::app(&temp);
        let result =
            editor
                .project_controller
                .open_project(crate::command::ProjectSelection::NativePath(
                    project.to_string_lossy().into_owned(),
                ));
        settle(&mut editor, Some(result));
        let effect = editor
            .project_controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Effect)
            .expect("particle system in the extracted project")
            .0;
        open(&mut editor, effect);
        click_logic(&mut editor);
        assert!(editor.author_surface_is_blueprint());
        let snapshot = editor.project_controller.blueprint_snapshot().unwrap();
        assert_eq!(snapshot.asset, effect);
        assert_eq!(snapshot.document.nodes.len(), expected_nodes);
        assert_eq!(snapshot.document.connections.len(), expected_nodes);
        if expected_nodes > 0 {
            assert!(
                snapshot
                    .document
                    .nodes
                    .iter()
                    .any(|node| node.template == blueprint_editor::NodeTemplate::Timeline)
            );
        }
        let graph = snapshot.graph;
        (editor, effect, graph)
    };
    let (mut editor, effect, graph) = launch();
    if expected_nodes == 0 {
        run_toolbar(
            &mut editor,
            crate::titlebar_toolbar::PrimaryAction::BlueprintSave,
        );
        settle(&mut editor, None);
    }
    assert!(!author(&editor, effect).document.dirty);
    drop(editor);

    let (mut editor, reopened_effect, reopened_graph) = launch();
    assert_eq!((effect, graph), (reopened_effect, reopened_graph));
    if expected_nodes > 0 {
        use super::blueprint_tests::{advance_trial, wait_application_trial};
        let entry = editor
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .author_definition
            .as_ref()
            .unwrap()
            .handlers
            .iter()
            .find(|h| h.host_event == "effect.ready" && h.target.is_none())
            .unwrap()
            .entry;
        let selected = editor.project_controller.blueprint_select_node(Some(entry));
        settle(&mut editor, Some(selected));
        editor.try_current_graph().unwrap();
        wait_application_trial(&mut editor);
        let sample = |app: &CellEditor| {
            let shared = app.application_run_ui.shared.borrow();
            let live = shared.as_ref().unwrap();
            let owner = live.run.root_owner();
            let host = &live.host.effect_host;
            let frame = host.sample_frame(owner).unwrap();
            assert!(!frame.particles.is_empty());
            let (_, controls) = host.sample_controls(owner).unwrap();
            controls
        };
        advance_trial(&mut editor, 0.10);
        let first = sample(&editor);
        advance_trial(&mut editor, 0.10);
        assert_ne!(sample(&editor), first, "Timeline did not drive the emitter");
        editor.stop_application_run();
    }
    assert!(!author(&editor, effect).document.dirty);
}

#[test]
#[ignore = "requires the extracted CELL_FX_ACCEPTANCE_DIR; works on a private copy"]
fn extracted_fx_empty_creates_and_reopens_graph() {
    check_extracted_effect_project("01-create-empty", 0);
}

#[test]
#[ignore = "requires the extracted CELL_FX_ACCEPTANCE_DIR; works on a private copy"]
fn extracted_fx_timeline_opens_existing_graph() {
    check_extracted_effect_project("02-timeline-demo", 4);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
#[ignore = "requires CELL_FX_INCOMPLETE_DIR (original) and CELL_FX_ACCEPTANCE_DIR (complete)"]
fn incomplete_fx_archive_is_not_a_revision_conflict() {
    use cell_project::{
        DesktopProjectStoreProvider, ProjectAccessMode, ProjectLocator, ProjectStoreErrorCode,
        ProjectStoreProvider,
    };
    let temp = tempfile::tempdir().unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
    crate::session_api::configure_product_provider(&provider).unwrap();
    for (folder, epoch) in [("01-create-empty", 1u64), ("02-timeline-demo", 2u64)] {
        let clone = |env: &str| {
            let source = std::path::PathBuf::from(std::env::var_os(env).unwrap())
                .join(folder)
                .join("blueprint.cell");
            let dest = temp.path().join(format!("{folder}-{env}.cell"));
            super::application_run_project_concurrency_tests::copy_project(&source, &dest).unwrap();
            dest
        };
        let missing = clone("CELL_FX_INCOMPLETE_DIR");
        let restored = clone("CELL_FX_ACCEPTANCE_DIR");
        let marker = format!(".cell/document-storage/readers/{epoch:016x}.lock");
        let locked = std::fs::File::open(restored.join(&marker)).unwrap();
        locked.try_lock().unwrap();
        for mode in [ProjectAccessMode::ReadOnly, ProjectAccessMode::Writable] {
            let reject = |path| {
                pollster::block_on(
                    provider.open_document_project(ProjectLocator::DesktopPath(path), mode),
                )
                .err()
                .expect("incomplete or exclusively locked project must not open")
            };
            let error = reject(missing.clone());
            assert_eq!(error.code(), ProjectStoreErrorCode::StorageUnavailable);
            assert!(error.to_string().contains(&marker));
            assert!(!missing.join(&marker).exists());
            assert_eq!(
                reject(restored.clone()).code(),
                ProjectStoreErrorCode::Conflict
            );
        }
    }
}

#[test]
fn effect_system_hierarchy_drafts_cancel_and_apply_as_one_command() {
    use crate::titlebar_toolbar::PrimaryAction;
    use cell_3d::asset::{AssetData, AssetDocument};
    fn find(widget: &dyn eui::Widget, label: &str) -> Option<eui::WidgetId> {
        if let Some(button) = widget.as_any().downcast_ref::<eui::Button>()
            && button.label() == label
        {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find(child, label);
            }
        });
        found
    }
    fn activate(app: &mut CellEditor, label: &str) {
        let id = find(app.declarative.runtime().scene().root(), label)
            .unwrap_or_else(|| panic!("missing hierarchy button {label}"));
        assert!(app.handle_particle_workbench_action(&eui::UiAction::new(
            id,
            eui::UiActionKind::Activated
        )));
    }
    let (_temp, mut app, _) = fixture();
    let asset = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    open(&mut app, asset);
    let before = author(&app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let documents = session.document_session().unwrap();
    let undo_len = || {
        let baseline = documents.current_open_document(asset).unwrap().baseline;
        documents.document_history(baseline).unwrap().undo_len
    };
    let undo = undo_len();
    activate(&mut app, "+ 烟火模拟");
    // Independent fields now live in the resource context menu. The
    // hierarchy shortcut next to fire emitters creates a native curve.
    activate(&mut app, "+曲线");
    assert!(matches!(
        app.particle_workbench.selection_for_test(),
        asset_preview::particle_editor::ParticleSelection::Path(_)
    ));
    activate(&mut app, "+ 流体系统");
    assert!(app.particle_workbench.has_open_draft());
    assert_eq!(author(&app, asset), before);
    run_toolbar(&mut app, PrimaryAction::ParticleCancelDraft);
    assert!(!app.particle_workbench.has_open_draft());
    assert_eq!(undo_len(), undo);
    activate(&mut app, "+ 粒子系统");
    activate(&mut app, "+ 烟火模拟");
    activate(&mut app, "+碰撞体");
    activate(&mut app, "+ 流体系统");
    let mut input = input::UiInputCollector::default();
    let size = Vec2::new(1440., 1000.);
    for focused in [false, true] {
        if focused {
            input.focus_gained();
        } else {
            input.focus_lost();
        }
        let frame = app.update(&input.next_frame_with_delta(None, 0.), size);
        app.process_frame(frame, size);
        assert!(app.particle_workbench.has_open_draft());
        let staged = app
            .editor_documents
            .active_effect()
            .unwrap()
            .particle_preview_asset()
            .unwrap();
        assert!(staged.systems[2].fire().is_some());
        assert_eq!(undo_len(), undo);
    }
    assert_eq!(author(&app, asset), before);
    run_toolbar(&mut app, PrimaryAction::ParticleApply);
    settle(&mut app, None);
    let accepted = author(&app, asset);
    assert_eq!(accepted.document.revision, before.document.revision + 1);
    assert_eq!(undo_len(), undo + 1);
    let AssetData::Effect(effect) = AssetDocument::decode(&accepted.document.bytes)
        .unwrap()
        .data
    else {
        panic!("expected effect document")
    };
    assert_eq!(effect.systems.len(), 4);
    assert_eq!(
        effect.systems[3].fluid().unwrap().preset,
        cell_3d::effects::FluidPreset::Ripples
    );
    assert_eq!(effect.emitter_count(), 2);
    let fire = effect.systems[2].fire().unwrap();
    assert!(
        fire.objects
            .iter()
            .any(|object| matches!(object.kind, cell_3d::effects::FireObjectKind::Collider(_)))
    );
}

#[test]
fn effect_logic_toolbar_returns_to_3d_layout_surface() {
    use crate::titlebar_toolbar::PrimaryAction;
    let (_temp, mut app, _) = fixture();
    let effect = create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    open(&mut app, effect);
    assert_eq!(
        app.editor_documents.spatial_author_surface(),
        Some(SceneAuthorSurface::Layout)
    );
    assert!(!app.author_surface_is_blueprint());

    click_logic(&mut app);
    assert_eq!(
        app.editor_documents.spatial_author_surface(),
        Some(SceneAuthorSurface::Logic)
    );
    assert!(app.author_surface_is_blueprint());

    click_toolbar(&mut app, PrimaryAction::SpatialLayout);
    assert_eq!(
        app.editor_documents.spatial_author_surface(),
        Some(SceneAuthorSurface::Layout)
    );
    assert!(!app.author_surface_is_blueprint());
}
