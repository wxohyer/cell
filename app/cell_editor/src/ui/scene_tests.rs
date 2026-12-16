//! Scene input routing against real project transactions and immutable snapshots.
use super::*;
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use cell_3d::document::{SceneComponentKind, SceneEntityId};
use cell_project::ProjectEntryRef;
use eui::{UiAction, Widget};
use eui_winit::PlatformKind;
use input::{UiInputCollector, UiInputCommand, UiInputKey};

const SIZE: Vec2 = Vec2::new(1200., 800.);

#[path = "scene_stability_tests.rs"]
mod scene_stability;

#[path = "scene_transform_lifecycle_tests.rs"]
mod transform_lifecycle;

#[path = "effect_binding_tests.rs"]
mod effect_bindings;
#[path = "scene_material_tests.rs"]
mod material;

#[path = "scene_parametric_tests.rs"]
mod parametric;

pub(super) struct Fixture {
    // Keep the project and its user-state storage alive until after the app is dropped.
    pub(super) app: CellEditor,
    pub(super) _temporary: tempfile::TempDir,
    first: SceneEntityId,
    second: SceneEntityId,
}

impl Fixture {
    pub(super) fn new(name: &str) -> Self {
        Self::with_setup_publication(name, true)
    }

    fn new_with_unsaved_scene_edits(name: &str) -> Self {
        Self::with_setup_publication(name, false)
    }

    fn with_setup_publication(name: &str, publish_scene_edits: bool) -> Self {
        // The validation runner supplies the task-local TMPDIR; keep this
        // shared fixture portable instead of hard-coding a host filesystem.
        let temporary = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_product_user_state_provider_for_test(temporary.path().join("user-state"));
        let opened = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                temporary
                    .path()
                    .join(format!("{name}.cell"))
                    .to_string_lossy()
                    .into_owned(),
            ));
        settle(&mut app, Some(opened));
        let created = app
            .project_controller
            .create_asset(None, ProjectAssetTemplate::Scene);
        settle(&mut app, Some(created));
        let scene = app
            .project_controller
            .model()
            .items
            .iter()
            .find(|item| item.kind == eui_components::ProjectExplorerItemKind::Scene)
            .unwrap()
            .key
            .clone();
        let opened = app
            .project_controller
            .handle("project", ProjectExplorerAction::OpenPinned { key: scene });
        settle(&mut app, Some(opened));
        app.inspector_owner = InspectorOwner::Editor;

        if !publish_scene_edits {
            // Publish only the empty Scene/catalog baseline. The following real
            // Scene commands remain unsaved for preview-failure recovery tests.
            let saved = app.project_controller.save_project();
            settle(&mut app, Some(saved));
        }
        let first = create_entity(&mut app, [1., 0., 0.]);
        let second = create_entity(&mut app, [100., 0., 0.]);
        if publish_scene_edits {
            // Publish the fixture's catalog and author baseline explicitly. A later
            // document save must not be expected to publish unrelated setup edits.
            let saved = app.project_controller.save_project();
            settle(&mut app, Some(saved));
        }
        let selected = app.project_controller.select_scene_entity(first);
        settle(&mut app, Some(selected));
        app.refresh_scene_ui();
        queue_frame(&mut app, &eui::UiInputFrame::default(), Vec::new());
        settle(&mut app, None);
        assert_eq!(translation(&app, first), [1., 0., 0.]);
        assert_eq!(translation(&app, second), [100., 0., 0.]);
        Self {
            app,
            _temporary: temporary,
            first,
            second,
        }
    }
}

fn create_entity(app: &mut CellEditor, position: [f64; 3]) -> SceneEntityId {
    let created = app.project_controller.scene_create_entity();
    settle(app, Some(created));
    let entity = app.project_controller.scene_selected_entity().unwrap();
    let moved = app.project_controller.scene_set_translation(position);
    settle(app, Some(moved));
    entity
}

fn gaussian_splat_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [0_f32, 0., 0., 0.2, 0.1, 0.05] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[255, 128, 64, 220]);
    bytes.extend_from_slice(&[255, 128, 128, 128]);
    bytes
}

#[test]
fn gaussian_resource_drop_is_one_scene_transaction_and_loads_projection() {
    let mut fixture = Fixture::new("GaussianSceneDrop");
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let destination = ProjectEntryRef::Project { id: project };
    let imported = fixture.app.project_controller.import_gaussian_file(
        project,
        destination,
        "drop.splat".into(),
        gaussian_splat_bytes(),
    );
    settle(&mut fixture.app, Some(imported));
    // The toolbar save below publishes only Scene changes. Publish the newly
    // imported resource first and verify placement against its exact source.
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    assert_fully_published(&fixture.app);
    let gaussian = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Custom("gaussian-splat".into()))
        .unwrap()
        .id;
    let target = fixture
        .app
        .project_controller
        .scene_drop_target_id()
        .unwrap();
    let history_before_drop = fixture
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let dropped = fixture.app.project_controller.scene_drop_resource(
        &target,
        ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: gaussian.to_string(),
        },
    );
    settle(&mut fixture.app, Some(dropped));
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert!(snapshot.scene.components.values().any(|component| {
        matches!(component.kind, SceneComponentKind::GaussianRenderer { source } if source == gaussian)
    }));
    assert_eq!(snapshot.gaussians.len(), 1);
    assert_eq!(snapshot.projection.gaussians.len(), 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .document_history_for_test()
            .undo_len,
        history_before_drop + 1,
        "modern project placement adds one undo step and preserves existing history"
    );
    let undo = fixture
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut fixture.app, Some(undo));
    assert!(
        !fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .components
            .values()
            .any(|component| matches!(component.kind, SceneComponentKind::GaussianRenderer { .. }))
    );
    let redo = fixture
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut fixture.app, Some(redo));
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let path = fixture._temporary.path().join("GaussianSceneDrop.cell");
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let opened = fixture
        .app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
    settle(&mut fixture.app, Some(opened));
    let opened = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut fixture.app, Some(opened));
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.gaussians.len(), 1);
    assert_eq!(snapshot.projection.gaussians.len(), 1);
}

fn assert_fully_published(app: &CellEditor) {
    let state = app.project_controller.document_state_for_test();
    assert_eq!(state.saved_through, state.author);
    assert!(
        !state.dirty && !state.save_in_flight && !state.publication_uncertain,
        "{state:?}"
    );
}

pub(super) fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    // Descriptor publication is not completion of a first load. Drain its payload
    // queue too, so the next explicit UI gesture does not race the first read batch.
    let pending = |app: &CellEditor| {
        app.project_controller.has_pending_operation()
            || app.project_controller.has_pending_author_operation()
            || app.project_controller.has_pending_publication()
            || app.project_controller.document_work_pending_for_test()
            || app
                .project_controller
                .scene_snapshot()
                .is_some_and(|snapshot| {
                    snapshot
                        .readiness
                        .values()
                        .any(|state| matches!(state, scene_editor::SceneResourceReadiness::Pending))
                })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        // Poll even when the author lane is idle: recovery and disposable readers
        // share the Session gate, and completed receipts can still own the source.
        // Explicit fixture saves retain the production default authoring mode;
        // settling an edit must not silently autosave it or replay a Busy write.
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            let retrying_read = matches!(
                outcome.error_code,
                Some(
                    crate::project_controller::ProjectControllerErrorCode::Session(
                        cell_project::ProjectSessionErrorCode::Busy
                    )
                )
            ) && !outcome.discard_submitted_edit
                && (outcome
                    .status
                    .starts_with("project session edit cursor failed")
                    || outcome
                        .status
                        .starts_with("project session read author document failed"))
                && (app.project_controller.has_pending_author_operation()
                    || app.project_controller.has_pending_operation());
            assert!(
                outcome.error_code.is_none() || retrying_read,
                "{outcome:?}; author_pending={}; background_reads={}; selected={:?}; snapshot={:?}",
                app.project_controller.has_pending_author_operation(),
                app.project_controller.background_read_in_flight_for_test(),
                app.project_controller.scene_selected_entity(),
                app.project_controller
                    .scene_snapshot()
                    .map(|s| (s.author_revision, &s.readiness))
            );
            app.apply_project_outcome(outcome);
        }
        #[cfg(feature = "memory-first-authoring")]
        app.poll_recovery_prompt();

        let mut session_busy = false;
        let mut fully_published = false;
        #[cfg(feature = "memory-authoring-test")]
        if let Some((project, source, readonly, _)) = app.project_controller.recovery_ui_source() {
            let published = source.author_cursor().and_then(|cursor| match cursor {
                Some(cursor) if !readonly => source.session_is_fully_published(project, cursor),
                _ => Ok(false),
            });
            match published {
                Ok(published) => fully_published = published,
                Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {
                    session_busy = true;
                }
                Err(error)
                    if error.code() == cell_project::ProjectSessionErrorCode::Unsupported => {}
                Err(error) => panic!("Scene fixture Session probe failed: {error:?}"),
            }
        }
        // Browser thumbnails may await a GPU presentation which this author
        // boundary does not supply. Keep every other reason and all actual
        // thumbnail/source reads and queued writes in the existing drain gate.
        let recovery_pending = app.recovery_prompt_needs_frame();
        let mut background = app
            .project_controller
            .background_poll_observation_for_test();
        if fully_published
            && !pending(app)
            && !session_busy
            && !recovery_pending
            && background.needs_thumbnail_metadata_qualification()
        {
            // A real App idle turn services this metadata/cache entry. This
            // author-only fixture has no renderer; do not request GPU generation.
            app.project_controller
                .request_asset_thumbnail_cache_lookup();
            // Cache lookup may start real I/O. Keep the original drain gate.
            background = app
                .project_controller
                .background_poll_observation_for_test();
        }
        // After close there is no active source to probe for publication. A
        // native read can still own the old writer lease until its reply drains.
        let background_pending = (fully_published && background.blocks_author_boundary())
            || (!app.project_controller.has_open_project()
                && app.project_controller.background_read_in_flight_for_test());
        if !pending(app) && !session_busy && !background_pending && !recovery_pending {
            // A demand upgrade can install a complete cached plan without emitting
            // another outcome. Synchronize the document before handing off input.
            app.refresh_scene_ui();
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Scene fixture did not settle: author={}, publication={}, session_busy={session_busy}, background={background_pending}, recovery={recovery_pending}; {}; scene_status={}; active_status={}; residency={}",
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.source_busy_observation_for_test(),
            app.project_controller.scene_status(),
            app.project_controller.active_editor_status(),
            app.project_controller.scene_residency_loading(),
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn queue_frame(app: &mut CellEditor, input: &eui::UiInputFrame, actions: Vec<UiAction>) {
    // Capture the presented target before replaying this explicit, ordered action queue.
    // This exercises application routing independently of widget traversal order.
    let mut frame = app.update(input, SIZE);
    frame.actions = actions;
    app.process_frame(frame, SIZE);
}

/// Preserve the real collector -> EUI -> Scene action route for authoring regressions.
fn present_scene_input(app: &mut CellEditor, input: &mut UiInputCollector) -> Vec<UiAction> {
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    let actions = frame.actions.clone();
    app.process_frame(frame, SIZE);
    actions
}

fn focus_transform(app: &mut CellEditor, name: &str) -> WidgetId {
    let id = app.scene_ui.transform_control_id(name).unwrap();
    app.declarative.runtime_mut().scene_mut().request_focus(id);
    present_scene_input(app, &mut UiInputCollector::default());
    assert_eq!(app.declarative.runtime().scene().focused_widget(), Some(id));
    id
}

fn type_transform(app: &mut CellEditor, name: &str, value: f64) -> Vec<UiAction> {
    focus_transform(app, name);
    let mut input = UiInputCollector::default();
    input.command(UiInputCommand::SelectAll);
    input.insert_text(&value.to_string());
    input.key_input(UiInputKey::Enter, true, false);
    present_scene_input(app, &mut input)
}

fn transform_receipt(action: &UiAction, kind: UiActionKind) -> UiAction {
    UiAction::new(action.source, kind).with_value(action.value.clone())
}

fn position(app: &CellEditor, axis: usize, value: f64) -> UiAction {
    let name = ["scene-position-x", "scene-position-y", "scene-position-z"][axis];
    UiAction::new(
        app.scene_ui.transform_control_id(name).unwrap(),
        UiActionKind::ValueChanged,
    )
    .with_value(UiActionValue::Number(value))
}

fn selection(app: &CellEditor, entity: SceneEntityId) -> UiAction {
    UiAction::new(app.scene_ui.hierarchy, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(entity.to_string())),
        },
    )
}

fn translation(app: &CellEditor, entity: SceneEntityId) -> [f64; 3] {
    app.project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .transform(entity)
        .unwrap()
        .translation
}

fn revision(app: &CellEditor) -> u64 {
    // Draft/Command assertions concern this resource's authoritative version,
    // not the independently published project Head. Publication cannot advance
    // this counter, and a confirmed memory-first edit need not publish a Head.
    app.project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision
}

#[test]
fn scene_playback_rejection_uses_message_but_tool_hint_does_not() {
    use super::application_run_tests::project_notice;
    let mut app = CellEditor::new();
    app.handle_scene_command("scene-tool-move");
    assert!(project_notice(&app, "editor-operation").is_none());

    let expected = app.editor_documents.play_scene_animation().unwrap_err();
    app.handle_scene_command("scene-play");
    let (_, kind, text) = project_notice(&app, "editor-operation").unwrap();
    assert_eq!(kind, eui::MessageKind::Warning);
    assert_eq!(text, expected);
}

#[test]
fn scene_context_menu_creates_one_typed_light_and_rejects_replayed_action() {
    let mut fixture = Fixture::new("SceneContextCreate");
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let bounds = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.viewport, |widget| widget.bounds())
        .unwrap();
    let point = bounds.size() * 0.5;
    let before_revision = revision(&fixture.app);
    let before_entities = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities
        .len();
    let request = UiAction::new(ids.viewport, UiActionKind::ContextRequested).with_value(
        UiActionValue::Property {
            key: "image-viewport.context".into(),
            value: eui::widgets::UiPropertyValue::Vector2([point.x as f64, point.y as f64]),
        },
    );
    assert!(fixture.app.scene_create_action(&request));
    assert_eq!(revision(&fixture.app), before_revision);
    let (menu_id, item_id) = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.create_menu, |widget| {
            let menu = widget
                .as_any()
                .downcast_ref::<scene_editor_frontend::scene_create_menu::SceneCreateMenu>()
                .unwrap();
            (
                menu.menu_id(),
                menu.item_id(scene_editor_frontend::scene_create_menu::SceneCreateKind::Point),
            )
        })
        .unwrap();
    let select = UiAction::new(menu_id, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(item_id)),
        },
    );
    assert!(fixture.app.scene_create_action(&select));
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before_revision + 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .len(),
        before_entities + 1
    );
    assert!(!fixture.app.scene_create_action(&select));
    assert_eq!(revision(&fixture.app), before_revision + 1);
}

#[test]
fn scene_context_menu_focus_loss_retires_old_create_action() {
    let mut fixture = Fixture::new("SceneContextFocusLoss");
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let position = Vec2::new(100., 100.);
    let request = UiAction::new(ids.viewport, UiActionKind::ContextRequested).with_value(
        UiActionValue::Property {
            key: "image-viewport.context".into(),
            value: eui::widgets::UiPropertyValue::Vector2([position.x as f64, position.y as f64]),
        },
    );
    assert!(fixture.app.scene_create_action(&request));
    let (menu_id, item_id) = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.create_menu, |widget| {
            let menu = widget
                .as_any()
                .downcast_ref::<scene_editor_frontend::scene_create_menu::SceneCreateMenu>()
                .unwrap();
            (
                menu.menu_id(),
                menu.item_id(scene_editor_frontend::scene_create_menu::SceneCreateKind::Camera),
            )
        })
        .unwrap();
    let before = revision(&fixture.app);
    let mut input = UiInputCollector::default();
    input.focus_lost();
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![],
    );
    assert!(fixture.app.scene_create_lease.is_none());
    let old = UiAction::new(menu_id, UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(item_id)),
        },
    );
    assert!(!fixture.app.scene_create_action(&old));
    assert_eq!(revision(&fixture.app), before);
}

#[test]
fn actual_secondary_click_opens_scene_menu_and_camera_row_creates_once() {
    let mut fixture = Fixture::new("SceneActualContextMenu");
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let bounds = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.viewport, |widget| widget.bounds())
        .unwrap();
    let point = bounds.min + Vec2::new(bounds.width() * 0.7, bounds.height() * 0.7);
    let before = revision(&fixture.app);
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    input.secondary_pressed();
    let down = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(down, SIZE);
    input.secondary_released();
    let up = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(up, SIZE);
    assert!(fixture.app.scene_create_lease.is_some());
    let row = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.create_menu, |widget| {
            widget
                .as_any()
                .downcast_ref::<scene_editor_frontend::scene_create_menu::SceneCreateMenu>()
                .unwrap()
                .camera_row_bounds()
        })
        .flatten()
        .unwrap();
    input.pointer_moved((row.min + row.max) * 0.5);
    let hover = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(hover, SIZE);
    // Submenus open on a subsequent animation tick after the hover delay.
    let elapsed = eui::ContextMenuStyle::default().hover_delay;
    let tick = fixture
        .app
        .update(&input.next_frame_with_delta(None, elapsed), SIZE);
    fixture.app.process_frame(tick, SIZE);
    assert_eq!(
        revision(&fixture.app),
        before,
        "opening a submenu is view-only"
    );
    fn camera_leaf(node: &eui::SemanticsNode) -> Option<math::Rect> {
        if node.semantics.label.as_deref() == Some("添加相机")
            && node.semantics.expanded.is_none()
            && node.enabled
        {
            return Some(node.bounds);
        }
        node.children.iter().find_map(camera_leaf)
    }
    let tree = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .semantics_tree()
        .unwrap();
    let leaf = camera_leaf(&tree).expect("visible camera submenu leaf");
    input.pointer_moved((leaf.min + leaf.max) * 0.5);
    input.primary_pressed();
    let press = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(press, SIZE);
    input.primary_released();
    let release = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(release, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    let entity = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities[&entity]
            .components
            .iter()
            .any(|id| matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::Camera { .. }
            ))
    );
}

#[test]
fn scene_pan_uses_shift_middle_and_right_drag_does_not_open_menu() {
    let mut fixture = Fixture::new("SceneShiftMiddlePan");
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let bounds = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.viewport, |widget| widget.bounds())
        .unwrap();
    let point = bounds.min + Vec2::new(bounds.width() * 0.7, bounds.height() * 0.7);
    let mut input = UiInputCollector::default();
    let focus = fixture
        .app
        .editor_documents
        .active_scene_observer()
        .unwrap()
        .focus();
    input.pointer_moved(point);
    input.secondary_pressed();
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    input.pointer_moved(point + Vec2::new(65., 0.));
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    input.secondary_released();
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    assert_eq!(
        fixture
            .app
            .editor_documents
            .active_scene_observer()
            .unwrap()
            .focus(),
        focus
    );
    assert!(fixture.app.scene_create_lease.is_none());

    input.modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
    input.pointer_moved(point);
    input.middle_button(true);
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    input.pointer_moved(point + Vec2::new(65., 0.));
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    input.middle_button(false);
    let frame = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    fixture.app.process_frame(frame, SIZE);
    assert_ne!(
        fixture
            .app
            .editor_documents
            .active_scene_observer()
            .unwrap()
            .focus(),
        focus
    );
    assert!(fixture.app.scene_create_lease.is_none());
}

#[test]
fn scene_light_inspector_submits_one_typed_parameter_command() {
    let mut fixture = Fixture::new("SceneLightInspector");
    let created = fixture.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "点光源".into(),
            light: cell_3d::light::PunctualLight::Point {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建点光源",
        true,
    );
    settle(&mut fixture.app, Some(created));
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    let selected = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let component = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities[&selected]
        .components
        .iter()
        .copied()
        .find(|id| {
            matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::PointLight(_)
            )
        })
        .unwrap();
    for name in [
        "scene-param-color-r",
        "scene-param-color-g",
        "scene-param-color-b",
    ] {
        let id = fixture
            .app
            .scene_ui
            .component_control_id(component, name)
            .unwrap();
        inspector_number_bounds(&fixture.app, id, name);
    }
    let power = fixture
        .app
        .scene_ui
        .component_control_id(component, "scene-param-power")
        .unwrap();
    let before = revision(&fixture.app);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(power, UiActionKind::EditStarted),
            UiAction::new(power, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(125.)),
            UiAction::new(power, UiActionKind::EditConfirmed),
        ],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    assert!(matches!(
        &fixture.app.project_controller.scene_snapshot().unwrap().scene.components[&component].kind,
        SceneComponentKind::PointLight(light) if light.intensity_candela == 125.
    ));
    let before = revision(&fixture.app);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(power, UiActionKind::EditStarted),
            UiAction::new(power, UiActionKind::ValueChanged).with_value(UiActionValue::Number(-1.)),
            UiAction::new(power, UiActionKind::EditConfirmed),
        ],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
}

#[test]
fn light_parameter_drag_confirms_once_and_escape_blocks_held_reentry() {
    let mut fixture = Fixture::new("SceneLightParameterDraft");
    let created = fixture.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "点光源".into(),
            light: cell_3d::light::PunctualLight::Point {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建点光源",
        true,
    );
    settle(&mut fixture.app, Some(created));
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    let selected = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let component = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities[&selected]
        .components
        .iter()
        .copied()
        .find(|id| {
            matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::PointLight(_)
            )
        })
        .unwrap();
    let power = fixture
        .app
        .scene_ui
        .component_control_id(component, "scene-param-power")
        .unwrap();
    let action = |value| {
        UiAction::new(power, UiActionKind::ValueChanged).with_value(UiActionValue::Number(value))
    };
    let mut input = UiInputCollector::default();
    let before = revision(&fixture.app);
    input.primary_pressed();
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![UiAction::new(power, UiActionKind::EditStarted)],
    );
    for value in [110., 120., 125.] {
        queue_frame(
            &mut fixture.app,
            &input.next_frame_with_delta(None, 0.),
            vec![action(value)],
        );
        assert_eq!(revision(&fixture.app), before);
        assert!(
            matches!(fixture.app.editor_documents.active_scene_parameter_preview(),
            Some(SceneComponentKind::PointLight(light)) if light.intensity_candela == value)
        );
    }
    input.primary_released();
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![UiAction::new(power, UiActionKind::EditConfirmed)],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    assert!(
        matches!(&fixture.app.project_controller.scene_snapshot().unwrap().scene.components[&component].kind,
        SceneComponentKind::PointLight(light) if light.intensity_candela == 125.)
    );

    input.primary_pressed();
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![
            UiAction::new(power, UiActionKind::EditStarted),
            action(140.),
        ],
    );
    input.key_input(UiInputKey::Escape, true, false);
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![
            UiAction::new(power, UiActionKind::EditCancelled),
            action(150.),
        ],
    );
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![action(160.)],
    );
    input.primary_released();
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![action(170.)],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
}

#[test]
fn scene_camera_inspector_views_and_sets_explicit_main_camera() {
    let mut fixture = Fixture::new("SceneCameraInspector");
    let created = fixture.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateCamera {
            parent: None,
            name: "相机".into(),
            camera: cell_3d::document::SceneCamera::perspective_default(),
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建相机",
        true,
    );
    settle(&mut fixture.app, Some(created));
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    let selected = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let component = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities[&selected]
        .components
        .iter()
        .copied()
        .find(|id| {
            matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::Camera { .. }
            )
        })
        .unwrap();
    let view = fixture
        .app
        .scene_ui
        .component_control_id(component, "scene-param-view-camera")
        .unwrap();
    let main = fixture
        .app
        .scene_ui
        .component_control_id(component, "scene-param-main-camera")
        .unwrap();
    let before = revision(&fixture.app);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![UiAction::new(view, UiActionKind::Activated)],
    );
    assert_eq!(
        fixture.app.editor_documents.active_scene_view_camera(),
        Some(component)
    );
    assert_eq!(revision(&fixture.app), before);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![UiAction::new(main, UiActionKind::Activated)],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .main_camera,
        Some(component)
    );
}

#[test]
fn inspector_light_value_and_main_camera_survive_save_close_reopen() {
    let name = "SceneInspectorPersistence";
    let mut fixture = Fixture::new(name);
    let asset = fixture.app.project_controller.active_scene_asset().unwrap();
    let created = fixture.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateLightAt {
            parent: None,
            name: "点光源".into(),
            light: cell_3d::light::PunctualLight::Point {
                color_linear: [1.; 3],
                intensity_candela: 100.,
                range_meters: Some(10.),
            },
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建点光源",
        true,
    );
    settle(&mut fixture.app, Some(created));
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    let entity = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let point = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities[&entity]
        .components
        .iter()
        .copied()
        .find(|id| {
            matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::PointLight(_)
            )
        })
        .unwrap();
    let field = fixture
        .app
        .scene_ui
        .component_control_id(point, "scene-param-power")
        .unwrap();
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(field, UiActionKind::EditStarted),
            UiAction::new(field, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(345.)),
            UiAction::new(field, UiActionKind::EditConfirmed),
        ],
    );
    settle(&mut fixture.app, None);
    let created = fixture.app.project_controller.scene_submit_edit(
        scene_editor::SceneEditRequest::CreateCamera {
            parent: None,
            name: "相机".into(),
            camera: cell_3d::document::SceneCamera::perspective_default(),
            transform: cell_3d::document::SceneTransform::default(),
        },
        "创建相机",
        true,
    );
    settle(&mut fixture.app, Some(created));
    fixture.app.refresh_scene_ui();
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    let entity = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let camera = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities[&entity]
        .components
        .iter()
        .copied()
        .find(|id| {
            matches!(
                fixture
                    .app
                    .project_controller
                    .scene_snapshot()
                    .unwrap()
                    .scene
                    .components[id]
                    .kind,
                SceneComponentKind::Camera { .. }
            )
        })
        .unwrap();
    let button = fixture
        .app
        .scene_ui
        .component_control_id(camera, "scene-param-main-camera")
        .unwrap();
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![UiAction::new(button, UiActionKind::Activated)],
    );
    settle(&mut fixture.app, None);
    let expected = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let reopened = fixture
        .app
        .project_controller
        .open_project_path_with_access(
            &fixture._temporary.path().join(format!("{name}.cell")),
            "Inspector重开验收",
            cell_project::ProjectAccessMode::Writable,
        );
    settle(&mut fixture.app, Some(reopened));
    let opened = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: asset.to_string(),
        },
    );
    settle(&mut fixture.app, Some(opened));
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.scene, expected);
    assert_eq!(snapshot.scene.main_camera, Some(camera));
    assert!(matches!(&snapshot.scene.components[&point].kind,
        SceneComponentKind::PointLight(light) if light.intensity_candela==345.));
}

#[test]
fn scene_entity_active_checkbox_is_one_reversible_project_command() {
    let mut fixture = Fixture::new("SceneActiveInspector");
    let checkbox = fixture
        .app
        .declarative
        .output()
        .id("scene-entity-active")
        .unwrap();
    let before = revision(&fixture.app);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(checkbox, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(false)),
        ],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    assert!(
        !fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities[&fixture.first]
            .active
    );
    undo(&mut fixture.app);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities[&fixture.first]
            .active
    );
}

#[test]
fn scene_toolbar_save_does_not_publish_other_pending_assets() {
    let mut fixture = Fixture::new("IsolatedSceneSave");
    let app = &mut fixture.app;
    let created = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    settle(app, Some(created));
    let changed = app.project_controller.scene_set_translation([4., 0., 0.]);
    settle(app, Some(changed));
    let before = app.project_controller.document_state_for_test();
    assert!(before.dirty);
    let save = app.project_controller.scene_save();
    let outcomes =
        crate::project_controller::tests::drain_scene_tasks(&mut app.project_controller, save);
    assert!(
        outcomes
            .iter()
            .any(|o| o.status.contains("保存项目") && o.error_code.is_some()),
        "{outcomes:?}"
    );
    let after = app.project_controller.document_state_for_test();
    assert_eq!(after.saved_through, before.saved_through);
    assert_eq!(after.author, before.author);
    assert!(after.dirty);
    assert_eq!(translation(app, fixture.first), [4., 0., 0.]);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn gui_scene_coordinate_uses_session_acceptance_before_save() {
    let mut fixture = Fixture::new("SceneMemoryInput");
    let before = fixture.app.project_controller.document_state_for_test();
    assert_eq!(before.author, before.saved_through);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    let author_before = snapshot.author_revision;
    type_transform(&mut fixture.app, "scene-position-x", 3.5);
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.first), [3.5, 0., 0.]);
    let accepted = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(accepted.author_revision, author_before + 1);
    let edited = fixture.app.project_controller.document_state_for_test();
    assert_eq!(edited.author, before.author + 1);
    assert_eq!(edited.saved_through, before.saved_through);
    assert!(edited.dirty);
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    assert_eq!(translation(&fixture.app, fixture.first), [3.5, 0., 0.]);
    let published = fixture.app.project_controller.scene_snapshot().unwrap();
    let saved = fixture.app.project_controller.document_state_for_test();
    // SaveAll publishes its own project sequence, without another Scene edit.
    assert_eq!(saved.saved_through, edited.author + 1);
    assert_eq!(saved.author, saved.saved_through);
    assert!(!saved.dirty);
    assert_eq!(published.author_revision, author_before + 1);
}

fn undo(app: &mut CellEditor) {
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(app, Some(outcome));
}

#[test]
fn viewport_transform_keys_preview_commit_once_and_escape_discards() {
    let mut fixture = Fixture::new("ViewportTransformKeys");
    let app = &mut fixture.app;
    let viewport = app.editor_documents.active_scene_ids().unwrap().viewport;
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(viewport);
    queue_frame(app, &Default::default(), vec![]);
    app.editor_documents
        .prepare_gizmo_for_test(&app.declarative);

    let author = revision(app);
    let history = app.project_controller.document_history_for_test();
    let mut input = UiInputCollector::default();
    let mut keys = |app: &mut CellEditor, values: &[UiInputKey]| {
        for key in values {
            input.key_input(key.clone(), true, false);
            input.key_input(key.clone(), false, false);
        }
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    };
    let ch = |value: &str| UiInputKey::Character(value.into());
    keys(app, &[ch("g"), ch("x"), ch("2"), ch("."), ch("5")]);
    assert_eq!(
        app.editor_documents.scene_draft().unwrap().translation,
        [3.5, 0., 0.]
    );
    assert_eq!(translation(app, fixture.first), [1., 0., 0.]);
    assert_eq!(revision(app), author);
    assert_eq!(app.project_controller.document_history_for_test(), history);

    keys(app, &[UiInputKey::Enter]);
    settle(app, None);
    assert_eq!(translation(app, fixture.first), [3.5, 0., 0.]);
    assert_eq!(revision(app), author + 1);
    undo(app);
    assert_eq!(translation(app, fixture.first), [1., 0., 0.]);

    app.editor_documents
        .prepare_gizmo_for_test(&app.declarative);
    let author = revision(app);
    let history = app.project_controller.document_history_for_test();
    keys(app, &[ch("g"), ch("y"), ch("9")]);
    assert_eq!(
        app.editor_documents.scene_draft().unwrap().translation,
        [1., 9., 0.]
    );
    keys(app, &[UiInputKey::Escape]);
    settle(app, None);
    assert!(app.editor_documents.scene_draft().is_none());
    assert_eq!(translation(app, fixture.first), [1., 0., 0.]);
    // Outside a transform the same decimal key still cycles the viewport pivot.
    keys(app, &[ch(".")]);
    app.with_workbench_mut(|w| {
        assert!(
            w.chrome()
                .status_left
                .contains("变换枢轴已切换为：活动对象")
        );
    });
    assert_eq!(revision(app), author);
    assert_eq!(app.project_controller.document_history_for_test(), history);
}

fn focus_scene_duplicate_target(app: &mut CellEditor) {
    app.declarative
        .runtime_mut()
        .scene_mut()
        .request_focus(app.scene_ui.viewport);
    queue_frame(app, &Default::default(), vec![]);
    assert!(app.author_target().is_some());
}

#[test]
fn scene_basic_duplicate_native_menu_restores_activation_and_one_history_then_reopens() {
    let name = "SceneDuplicateMenu";
    let mut f = Fixture::new(name);
    focus_scene_duplicate_target(&mut f.app);
    let before = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let original = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let mut input = UiInputCollector::default();
    input.focus_lost();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    assert!(!f.app.declarative.runtime().scene().is_window_focused());
    assert!(f.app.basic_command_enabled(CellEditorCommand::Duplicate));
    assert!(f.app.queue_basic_menu(CellEditorCommand::Duplicate));
    // A redraw while the native menu still owns activation must retain the command.
    queue_frame(&mut f.app, &Default::default(), vec![]);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before
    );
    input.focus_gained();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    settle(&mut f.app, None);
    let duplicate = f.app.project_controller.scene_selected_entity().unwrap();
    assert_ne!(duplicate, f.first);
    let copied = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    assert_eq!(copied.entities.len(), original.entities.len() + 1);
    assert_eq!(copied.transform(duplicate), original.transform(f.first));
    assert!(copied.entities[&duplicate].name.ends_with(" Copy"));
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before + 1
    );
    undo(&mut f.app);
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        original
    );
    let redo = f
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut f.app, Some(redo));
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        copied
    );
    let scene = f.app.project_controller.active_scene_asset().unwrap();
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let opened = f.app.project_controller.open_project_path_with_access(
        &f._temporary.path().join(format!("{name}.cell")),
        "重开副本",
        cell_project::ProjectAccessMode::Writable,
    );
    settle(&mut f.app, Some(opened));
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        copied
    );
}

#[test]
fn scene_basic_duplicate_activation_restore_rejects_changed_selection_and_focus_cycle() {
    let mut f = Fixture::new("SceneDuplicateMenuStale");
    focus_scene_duplicate_target(&mut f.app);
    let before = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let mut input = UiInputCollector::default();
    input.focus_lost();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    assert!(f.app.queue_basic_menu(CellEditorCommand::Duplicate));
    let selected = f.app.project_controller.select_scene_entity(f.second);
    f.app.apply_project_outcome(selected);
    input.focus_gained();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    settle(&mut f.app, None);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before
    );
    f.app
        .with_workbench_mut(|w| assert!(w.chrome().status_left.contains("已取消编辑命令")));

    focus_scene_duplicate_target(&mut f.app);
    assert!(f.app.queue_basic_menu(CellEditorCommand::Duplicate));
    // An ordinary same-widget focus-away-and-back is never a native activation lease.
    input.focus_lost();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    input.focus_gained();
    queue_frame(&mut f.app, &input.next_frame_with_delta(None, 0.), vec![]);
    settle(&mut f.app, None);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before
    );
}

#[test]
fn scene_basic_duplicate_keyboard_uses_real_input_config_and_one_transaction() {
    use winit::{event::ElementState, keyboard::KeyCode};
    let mut f = Fixture::new("SceneDuplicateKeyboard");
    focus_scene_duplicate_target(&mut f.app);
    let before = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let mut input = input::InputManager::new();
    input
        .apply_config(CellEditorCommandRegistry::new().input_config())
        .unwrap();
    for key in [KeyCode::ControlLeft, KeyCode::KeyD] {
        input.handle_input_event(input::InputEvent::keyboard(key, ElementState::Pressed));
    }
    let input = input.next_frame();
    f.app.process_input(&input, SIZE);
    queue_frame(&mut f.app, input.ui(), vec![]);
    settle(&mut f.app, None);
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .len(),
        3
    );
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before + 1
    );
}

#[test]
fn scene_basic_duplicate_bound_targets_are_disabled_with_reason_without_history() {
    let mut f = Fixture::new("SceneDuplicateBindingGate");
    let owner = f.app.project_controller.active_scene_asset().unwrap();
    let before_logic = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .clone();
    let before_logic_revision = revision(&f.app);
    let before_logic_history = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    f.app
        .set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut f.app, None);
    let graph = f.app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(graph.asset, owner);
    assert!(graph.document.nodes.is_empty());
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().scene,
        before_logic
    );
    assert_eq!(revision(&f.app), before_logic_revision);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before_logic_history
    );
    let ready = f.app.project_controller.ensure_spatial_ready_handler();
    settle(&mut f.app, Some(ready));
    let context = f.app.project_controller.blueprint_edit_context().unwrap();
    let choice = f
        .app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .spatial_local_choices
        .iter()
        .find(|choice| choice.reference == scene_editor::entity_ref(context.asset, f.first))
        .unwrap()
        .clone();
    let bound = f.app.project_controller.create_spatial_local_reference(
        context,
        choice.label,
        choice.reference,
    );
    settle(&mut f.app, Some(bound));
    f.app
        .set_spatial_author_surface(crate::spatial_author_document::SceneAuthorSurface::Layout)
        .unwrap();
    settle(&mut f.app, None);
    let selected = f.app.project_controller.select_scene_entity(f.first);
    settle(&mut f.app, Some(selected));
    focus_scene_duplicate_target(&mut f.app);
    let before = f
        .app
        .project_controller
        .document_history_for_test()
        .undo_len;
    let reason = f
        .app
        .basic_command_disabled_reason(CellEditorCommand::Duplicate)
        .unwrap();
    assert!(reason.contains("场景逻辑绑定目标"), "{reason}");
    assert!(!f.app.basic_command_enabled(CellEditorCommand::Duplicate));
    assert!(f.app.queue_basic_menu(CellEditorCommand::Duplicate));
    f.app
        .with_workbench_mut(|w| assert!(w.chrome().status_left.contains("场景逻辑绑定目标")));
    settle(&mut f.app, None);
    assert_eq!(
        f.app
            .project_controller
            .document_history_for_test()
            .undo_len,
        before
    );
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .len(),
        2
    );
    let selected = f.app.project_controller.select_scene_entity(f.second);
    settle(&mut f.app, Some(selected));
    focus_scene_duplicate_target(&mut f.app);
    assert!(f.app.basic_command_enabled(CellEditorCommand::Duplicate));
}

#[test]
fn same_frame_selection_cannot_retarget_an_older_coordinate_commit() {
    let mut fixture = Fixture::new("SceneQueuedCoordinate");
    let before = revision(&fixture.app);
    let value = position(&fixture.app, 0, 2.);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![transform_receipt(&value, UiActionKind::EditStarted)],
    );
    // B's selection may precede the already captured confirmation from A's input.
    let actions = vec![
        selection(&fixture.app, fixture.second),
        value.clone(),
        transform_receipt(&value, UiActionKind::EditConfirmed),
    ];
    queue_frame(&mut fixture.app, &Default::default(), actions);
    settle(&mut fixture.app, None);
    assert_eq!(
        fixture.app.project_controller.scene_selected_entity(),
        Some(fixture.second)
    );
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    assert_eq!(revision(&fixture.app), before);
}

#[test]
fn separately_confirmed_axes_create_separate_undo_steps() {
    let mut fixture = Fixture::new("SceneAxesConfirmed");
    let before = revision(&fixture.app);
    for (axis, value) in [("x", 2.), ("y", 3.), ("z", 4.)] {
        type_transform(&mut fixture.app, &format!("scene-position-{axis}"), value);
        settle(&mut fixture.app, None);
    }
    assert_eq!(translation(&fixture.app, fixture.first), [2., 3., 4.]);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    assert_eq!(revision(&fixture.app), before + 3);
    for expected in [[2., 3., 0.], [2., 0., 0.], [1., 0., 0.]] {
        undo(&mut fixture.app);
        assert_eq!(translation(&fixture.app, fixture.first), expected);
    }
    for _ in 0..3 {
        let redo = fixture
            .app
            .project_controller
            .handle("project", ProjectExplorerAction::Redo);
        settle(&mut fixture.app, Some(redo));
    }
    assert_eq!(translation(&fixture.app, fixture.first), [2., 3., 4.]);
}

#[test]
fn display_dock_resizes_viewport_when_open_and_never_changes_author_revision() {
    let mut fixture = Fixture::new("DisplayDock");
    let app = &mut fixture.app;
    let ids = app.editor_documents.active_scene_ids().unwrap();
    let before = revision(app);
    let arrange = |app: &mut CellEditor| {
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        app.scene_viewport_bounds().unwrap()
    };
    let full = arrange(app);
    app.handle_scene_command("scene-menu-view");
    arrange(app);
    queue_frame(
        app,
        &Default::default(),
        vec![UiAction::new(ids.display_toggle, UiActionKind::Activated)],
    );
    let viewport = arrange(app);
    let dock = app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.display_panel, |w| w.bounds())
        .unwrap();
    assert!(dock.width() > 0.);
    assert!(viewport.max.x <= dock.min.x && viewport.width() < full.width());
    queue_frame(
        app,
        &Default::default(),
        vec![UiAction::new(ids.display_reset, UiActionKind::Activated)],
    );
    assert_eq!(arrange(app).width(), full.width());
    assert_eq!(revision(app), before);
}

#[test]
fn dragging_coalesces_values_and_only_confirmation_creates_one_undo_step() {
    let mut fixture = Fixture::new("SceneDragRelease");
    let before = revision(&fixture.app);
    let value = position(&fixture.app, 0, 1.);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![transform_receipt(&value, UiActionKind::EditStarted)],
    );
    for value in [2., 3., 7.] {
        let action = position(&fixture.app, 0, value);
        queue_frame(&mut fixture.app, &Default::default(), vec![action]);
        assert!(!fixture.app.project_controller.has_pending_operation());
        assert_eq!(revision(&fixture.app), before);
        assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    }
    let value = position(&fixture.app, 0, 7.);
    let confirm = transform_receipt(&value, UiActionKind::EditConfirmed);
    queue_frame(&mut fixture.app, &Default::default(), vec![confirm.clone()]);
    // A repeated receipt has no live lease and cannot create a second command.
    queue_frame(&mut fixture.app, &Default::default(), vec![confirm]);
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.first), [7., 0., 0.]);
    assert_eq!(revision(&fixture.app), before + 1);
    undo(&mut fixture.app);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
}

#[test]
fn cancellation_and_selection_changes_discard_the_rest_of_a_coordinate_gesture() {
    let mut fixture = Fixture::new("SceneGestureCancel");
    let before = revision(&fixture.app);
    let value = position(&fixture.app, 0, 2.);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            transform_receipt(&value, UiActionKind::EditStarted),
            value.clone(),
            transform_receipt(&value, UiActionKind::EditCancelled),
        ],
    );
    for value in [3., 4., 5.] {
        let action = position(&fixture.app, 0, value);
        queue_frame(
            &mut fixture.app,
            &Default::default(),
            vec![
                action.clone(),
                transform_receipt(&action, UiActionKind::EditConfirmed),
            ],
        );
    }
    assert_eq!(revision(&fixture.app), before);
    let value = position(&fixture.app, 0, 6.);
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![transform_receipt(&value, UiActionKind::EditStarted), value],
    );
    let value = position(&fixture.app, 0, 7.);
    let actions = vec![
        selection(&fixture.app, fixture.second),
        value.clone(),
        transform_receipt(&value, UiActionKind::EditConfirmed),
    ];
    queue_frame(&mut fixture.app, &Default::default(), actions);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    // Only an intentional new control edit can acquire B's fresh author baseline.
    type_transform(&mut fixture.app, "scene-position-x", 102.);
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert_eq!(translation(&fixture.app, fixture.second), [102., 0., 0.]);
    assert_eq!(revision(&fixture.app), before + 1);
}

fn button_id(app: &CellEditor, name: &str) -> WidgetId {
    let ids = app.editor_documents.active_scene_ids().unwrap();
    match name {
        "scene-create-button" => ids.write_buttons[0],
        "scene-place-button" => ids.write_buttons[1],
        "scene-delete-button" => ids.write_buttons[2],
        "scene-save-button" => ids.write_buttons[3],
        "scene-import-button" => ids.import_button,
        _ => app
            .scene_ui
            .material_control_id(name)
            .or_else(|| app.declarative.output().id(name))
            .unwrap(),
    }
}

fn button_enabled(app: &CellEditor, name: &str) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(button_id(app, name), |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .is_enabled()
        })
        .unwrap()
}

fn coordinate_enabled(app: &CellEditor) -> bool {
    app.declarative
        .runtime()
        .scene()
        .with_widget(
            app.scene_ui
                .transform_control_id("scene-position-x")
                .unwrap(),
            |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .is_enabled()
            },
        )
        .unwrap()
}

#[test]
fn preview_failure_cancels_captured_input_but_keeps_project_recovery_available() {
    let mut fixture = Fixture::new_with_unsaved_scene_edits("ScenePreviewFailure");
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_dirty,
        "real Scene setup commands must remain unsaved before preview failure"
    );
    let before = revision(&fixture.app);
    let mut input = UiInputCollector::default();
    input.primary_pressed();
    let action = position(&fixture.app, 0, 2.);
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![
            transform_receipt(&action, UiActionKind::EditStarted),
            action,
        ],
    );
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);

    // Fail after begin_input captured the old owner. Both an earlier uncommitted drag and
    // already queued values must be cancelled, including actions from enabled old buttons.
    let mut queued = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    queued.actions = vec![position(&fixture.app, 0, 9.)];
    for name in [
        "scene-create-button",
        "scene-delete-button",
        "scene-save-button",
    ] {
        queued.actions.push(UiAction::new(
            button_id(&fixture.app, name),
            UiActionKind::Activated,
        ));
    }
    fixture
        .app
        .set_scene_preview_error(Some("injected GPU decode budget failure".into()));
    fixture.app.process_frame(queued, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .entities
            .len(),
        2
    );
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_dirty
    );
    assert!(!coordinate_enabled(&fixture.app));
    assert!(!button_enabled(&fixture.app, "scene-create-button"));
    assert!(!button_enabled(&fixture.app, "scene-delete-button"));
    assert!(!button_enabled(&fixture.app, "scene-save-button"));
    assert!(button_enabled(&fixture.app, "scene-import-button"));
    assert!(matches!(
        fixture.app.declarative.view_model().get("scene.status"),
        Some(UiValue::Text(message))
            if message.contains("画面保留上次成功结果") && message.contains("场景暂不可编辑")
    ));

    input.primary_released();
    let action = position(&fixture.app, 0, 10.);
    queue_frame(
        &mut fixture.app,
        &input.next_frame_with_delta(None, 0.),
        vec![action],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);

    // Use the real app command path: a broken preview must not trap project Undo/Redo.
    assert!(fixture.app.execute_command_id("edit.undo"));
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.second), [0., 0., 0.]);
    assert!(fixture.app.preview_error.is_some());
    assert!(!coordinate_enabled(&fixture.app));
    assert!(fixture.app.execute_command_id("edit.redo"));
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    let recovered_revision = revision(&fixture.app);

    // Recovery does not give a new owner to values captured while the preview was blocked.
    let mut queued = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    queued.actions = vec![position(&fixture.app, 0, 11.)];
    fixture.app.set_scene_preview_error(None);
    fixture.app.process_frame(queued, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), recovered_revision);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert!(coordinate_enabled(&fixture.app));
    assert!(button_enabled(&fixture.app, "scene-create-button"));

    type_transform(&mut fixture.app, "scene-position-x", 4.);
    settle(&mut fixture.app, None);
    assert_eq!(translation(&fixture.app, fixture.first), [4., 0., 0.]);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    assert_eq!(revision(&fixture.app), recovered_revision + 1);
}

#[test]
fn independent_scene_hierarchy_survives_switching_to_ui_document() {
    let mut fixture = Fixture::new("SceneIndependentHierarchy");
    let created = fixture
        .app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Ui);
    settle(&mut fixture.app, Some(created));
    let (asset, _, _) = fixture
        .app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == crate::editor_registry::EditorKind::Ui)
        .unwrap();
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let opened = fixture.app.project_controller.open_document(project, asset);
    settle(&mut fixture.app, Some(opened));
    assert!(fixture.app.project_controller.ui_editor_active());
    fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.scene_ui.hierarchy, |widget| {
            assert_eq!(
                widget
                    .as_any()
                    .downcast_ref::<eui::TreeView>()
                    .unwrap()
                    .roots()
                    .len(),
                2
            );
        })
        .unwrap();
}

fn transform_value(app: &CellEditor, name: &str, value: f64) -> UiAction {
    UiAction::new(
        app.scene_ui.transform_control_id(name).unwrap(),
        UiActionKind::ValueChanged,
    )
    .with_value(UiActionValue::Number(value))
}
fn transform(app: &CellEditor, entity: SceneEntityId) -> cell_3d::document::SceneTransform {
    *app.project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .transform(entity)
        .unwrap()
}
#[test]
fn full_trs_inspector_preserves_unedited_quaternion_and_each_confirmed_history_step() {
    let mut fixture = Fixture::new("SceneFullTrs");
    let original = cell_3d::document::SceneTransform {
        translation: [1., 2., 3.],
        rotation: [0., 0.6, 0., 0.8],
        scale: [-2., 3., 0.5],
    };
    let outcome = fixture.app.project_controller.scene_set_transform(original);
    settle(&mut fixture.app, Some(outcome));
    let before = revision(&fixture.app);
    for (name, value) in [("scene-position-y", 8.), ("scene-scale-z", -4.)] {
        type_transform(&mut fixture.app, name, value);
        settle(&mut fixture.app, None);
    }
    let edited = transform(&fixture.app, fixture.first);
    assert_eq!(edited.rotation, original.rotation);
    assert_eq!(edited.translation, [1., 8., 3.]);
    assert_eq!(edited.scale, [-2., 3., -4.]);
    assert_eq!(revision(&fixture.app), before + 2);
    let before = revision(&fixture.app);
    let displayed = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(
            fixture
                .app
                .scene_ui
                .transform_control_id("scene-rotation-y")
                .unwrap(),
            |w| {
                w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()
            },
        )
        .unwrap();
    type_transform(&mut fixture.app, "scene-rotation-y", displayed);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(transform(&fixture.app, fixture.first), edited);
    for (name, value) in [
        ("scene-position-x", -7.),
        ("scene-rotation-x", 30.),
        ("scene-rotation-y", 40.),
        ("scene-rotation-z", 50.),
        ("scene-scale-y", 0.25),
    ] {
        type_transform(&mut fixture.app, name, value);
        settle(&mut fixture.app, None);
    }
    assert_eq!(revision(&fixture.app), before + 5);
    let final_trs = transform(&fixture.app, fixture.first);
    assert_eq!(final_trs.translation, [-7., 8., 3.]);
    assert_eq!(final_trs.scale, [-2., 0.25, -4.]);
    let expected =
        math::core::quaternion_from_euler_xyz_f64([30., 40., 50.].map(f64::to_radians)).unwrap();
    for (i, expected) in expected.into_iter().enumerate() {
        assert!((final_trs.rotation[i] - expected).abs() < 1e-12);
    }
    for _ in 0..5 {
        undo(&mut fixture.app);
    }
    assert_eq!(transform(&fixture.app, fixture.first), edited);
    for _ in 0..5 {
        let redo = fixture
            .app
            .project_controller
            .handle("project", ProjectExplorerAction::Redo);
        settle(&mut fixture.app, Some(redo));
    }
    assert_eq!(transform(&fixture.app, fixture.first), final_trs);
    let before = revision(&fixture.app);
    type_transform(&mut fixture.app, "scene-scale-x", 0.);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(transform(&fixture.app, fixture.first), final_trs);
}

#[test]
fn rotation_and_scale_queued_input_cannot_retarget_on_selection_or_cancel() {
    for name in [
        "scene-rotation-x",
        "scene-rotation-y",
        "scene-rotation-z",
        "scene-scale-x",
        "scene-scale-y",
        "scene-scale-z",
    ] {
        let mut fixture = Fixture::new(name);
        let before = revision(&fixture.app);
        let original = transform(&fixture.app, fixture.first);
        let value = transform_value(&fixture.app, name, 35.);
        queue_frame(
            &mut fixture.app,
            &Default::default(),
            vec![transform_receipt(&value, UiActionKind::EditStarted)],
        );
        let actions = vec![
            selection(&fixture.app, fixture.second),
            value.clone(),
            transform_receipt(&value, UiActionKind::EditConfirmed),
        ];
        queue_frame(&mut fixture.app, &eui::UiInputFrame::default(), actions);
        settle(&mut fixture.app, None);
        assert_eq!(revision(&fixture.app), before);
        assert_eq!(transform(&fixture.app, fixture.first), original);
        assert_eq!(
            transform(&fixture.app, fixture.second).rotation,
            [0., 0., 0., 1.]
        );
        assert_eq!(transform(&fixture.app, fixture.second).scale, [1.; 3]);
        let outcome = fixture
            .app
            .project_controller
            .select_scene_entity(fixture.first);
        settle(&mut fixture.app, Some(outcome));
        let mut input = UiInputCollector::default();
        input.primary_pressed();
        let action = transform_value(&fixture.app, name, 12.);
        queue_frame(
            &mut fixture.app,
            &input.next_frame_with_delta(None, 0.),
            vec![
                transform_receipt(&action, UiActionKind::EditStarted),
                action.clone(),
            ],
        );
        assert_eq!(revision(&fixture.app), before);
        input.key_input(UiInputKey::Escape, true, false);
        queue_frame(
            &mut fixture.app,
            &input.next_frame_with_delta(None, 0.),
            vec![transform_receipt(&action, UiActionKind::EditCancelled)],
        );
        input.primary_released();
        queue_frame(
            &mut fixture.app,
            &input.next_frame_with_delta(None, 0.),
            vec![],
        );
        settle(&mut fixture.app, None);
        assert_eq!(transform(&fixture.app, fixture.first), original);
        assert_eq!(revision(&fixture.app), before);
    }
}

#[test]
fn linked_scale_and_transform_reset_use_one_transaction_and_undo() {
    let mut fixture = Fixture::new("TransformCompactControls");
    let original = cell_3d::document::SceneTransform {
        translation: [1., 2., 3.],
        scale: [-2., 3., 4.],
        ..Default::default()
    };
    let outcome = fixture.app.project_controller.scene_set_transform(original);
    settle(&mut fixture.app, Some(outcome));
    let before = revision(&fixture.app);
    let link = UiAction::new(
        fixture
            .app
            .declarative
            .output()
            .id("scene-scale-link")
            .unwrap(),
        UiActionKind::Activated,
    );
    queue_frame(&mut fixture.app, &Default::default(), vec![link]);
    assert_eq!(revision(&fixture.app), before, "link is a view preference");
    type_transform(&mut fixture.app, "scene-scale-y", 6.);
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    assert_eq!(transform(&fixture.app, fixture.first).scale, [-4., 6., 8.]);
    let menu = fixture
        .app
        .declarative
        .output()
        .id("scene-transform-menu")
        .unwrap();
    queue_frame(
        &mut fixture.app,
        &Default::default(),
        vec![
            UiAction::new(menu, UiActionKind::Activated)
                .with_value(UiActionValue::Text("reset-scale".into())),
        ],
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 2);
    assert_eq!(transform(&fixture.app, fixture.first).scale, [1.; 3]);
    assert_eq!(
        transform(&fixture.app, fixture.first).translation,
        original.translation
    );
    undo(&mut fixture.app);
    assert_eq!(transform(&fixture.app, fixture.first).scale, [-4., 6., 8.]);
    let expected = transform(&fixture.app, fixture.first);
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    let scene = fixture.app.project_controller.active_scene_asset().unwrap();
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let reopened = fixture
        .app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            fixture
                ._temporary
                .path()
                .join("TransformCompactControls.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut fixture.app, Some(reopened));
    let opened = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut fixture.app, Some(opened));
    assert_eq!(transform(&fixture.app, fixture.first), expected);
}

fn inspector_number_bounds(app: &CellEditor, id: WidgetId, name: &str) -> math::Rect {
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            let number = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            let style = number.style();
            let bounds = widget.bounds();
            // Shared InspectorRow uses compact 24px inputs. Require the full
            // styled height and editable space beside the spinner and prefix.
            assert!(number.is_enabled() && !number.is_read_only(), "{name}");
            assert!(
                bounds.height() >= style.size.y.max(24.)
                    && bounds.width()
                        >= style.spinner_width + 2. * style.padding.x + 2. * style.font_size,
                "{name}: {bounds:?}"
            );
            bounds
        })
        .unwrap()
}

#[test]
fn all_nine_transform_inputs_have_usable_arranged_geometry() {
    let mut fixture = Fixture::new("SceneTransformLayout");
    queue_frame(&mut fixture.app, &eui::UiInputFrame::default(), vec![]);
    for group in ["scene-position", "scene-rotation", "scene-scale"] {
        let bounds: Vec<_> = ["x", "y", "z"]
            .into_iter()
            .map(|axis| {
                let name = format!("{group}-{axis}");
                let id = fixture.app.scene_ui.transform_control_id(&name).unwrap();
                let bounds = inspector_number_bounds(&fixture.app, id, &name);
                assert!(bounds.width() >= 58., "{name}: {bounds:?}");
                assert!(
                    bounds.max.x <= SIZE.x && bounds.max.y < SIZE.y - 30.,
                    "{name}: {bounds:?}"
                );
                bounds
            })
            .collect();
        assert!(bounds.windows(2).all(|pair| pair[0].max.x < pair[1].min.x));
        assert!(
            bounds
                .windows(2)
                .all(|pair| (pair[0].min.y - pair[1].min.y).abs() < 1.)
        );
    }
    let menu = fixture
        .app
        .declarative
        .output()
        .id("scene-transform-menu")
        .unwrap();
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(menu, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::Dropdown>()
                .unwrap()
                .set_open(true);
        });
    queue_frame(&mut fixture.app, &Default::default(), vec![]);
    fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(menu, |widget| {
            let dropdown = widget.as_any().downcast_ref::<eui::Dropdown>().unwrap();
            let popup = dropdown.popup_bounds().unwrap();
            assert!(
                popup.min.y >= widget.bounds().max.y,
                "menu must escape its compact header: {popup:?}"
            );
            assert!(popup.max.x <= SIZE.x && popup.max.y <= SIZE.y);
        });
}

fn gizmo_action(app: &CellEditor, gesture: eui_components::ImageViewportGestureAction) -> UiAction {
    gesture.to_ui(app.scene_ui.viewport)
}
fn gizmo_frame(app: &mut CellEditor, gesture: eui_components::ImageViewportGestureAction) {
    let action = gizmo_action(app, gesture);
    queue_frame(app, &eui::UiInputFrame::default(), vec![action]);
}

#[test]
fn viewport_gizmo_draft_is_transient_and_release_commits_once_without_camera_motion() {
    use eui_components::{ImageViewportAction, ImageViewportGestureAction as G};
    let mut fixture = Fixture::new("GizmoRelease");
    let point = fixture
        .app
        .editor_documents
        .prepare_gizmo_for_test(&fixture.app.declarative);
    let before = revision(&fixture.app);
    let camera = fixture.app.editor_documents.scene_camera_for_test();
    gizmo_frame(
        &mut fixture.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    for delta in [10., 20., 35.] {
        gizmo_frame(
            &mut fixture.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(delta, 0.),
            },
        );
        let legacy = ImageViewportAction::PrimaryDrag(Vec2::new(10., 0.))
            .to_ui(fixture.app.scene_ui.viewport);
        queue_frame(
            &mut fixture.app,
            &eui::UiInputFrame::default(),
            vec![legacy],
        );
        assert_eq!(revision(&fixture.app), before);
        assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
        assert!(fixture.app.editor_documents.scene_draft().is_some());
        assert_eq!(fixture.app.editor_documents.scene_camera_for_test(), camera);
    }
    gizmo_frame(
        &mut fixture.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(45., 0.),
        },
    );
    settle(&mut fixture.app, None);
    assert_eq!(revision(&fixture.app), before + 1);
    let moved = translation(&fixture.app, fixture.first);
    assert_ne!(moved, [1., 0., 0.]);
    assert!(moved[1].abs() < 1e-9 && moved[2].abs() < 1e-9);
    assert_eq!(translation(&fixture.app, fixture.second), [100., 0., 0.]);
    assert!(fixture.app.editor_documents.scene_draft().is_none());
    undo(&mut fixture.app);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
}

#[test]
fn viewport_gizmo_draft_and_cancel_preserve_published_head_and_history() {
    use eui_components::ImageViewportGestureAction as G;
    let mut fixture = Fixture::new("GizmoPublicationFence");
    let point = fixture
        .app
        .editor_documents
        .prepare_gizmo_for_test(&fixture.app.declarative);
    let author = revision(&fixture.app);
    let published = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .project_revision;
    let history = fixture.app.project_controller.document_history_for_test();
    gizmo_frame(
        &mut fixture.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    for delta in [10., 20., 35.] {
        gizmo_frame(
            &mut fixture.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(delta, 0.),
            },
        );
        assert!(fixture.app.editor_documents.scene_draft().is_some());
        assert!(!fixture.app.project_controller.has_pending_publication());
        assert_eq!(revision(&fixture.app), author);
        assert_eq!(
            fixture
                .app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .project_revision,
            published
        );
        assert_eq!(
            fixture.app.project_controller.document_history_for_test(),
            history
        );
    }
    gizmo_frame(&mut fixture.app, G::Cancel);
    settle(&mut fixture.app, None);
    assert!(fixture.app.editor_documents.scene_draft().is_none());
    assert!(!fixture.app.project_controller.has_pending_publication());
    assert_eq!(revision(&fixture.app), author);
    assert_eq!(translation(&fixture.app, fixture.first), [1., 0., 0.]);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .project_revision,
        published
    );
    assert_eq!(
        fixture.app.project_controller.document_history_for_test(),
        history
    );
}

#[test]
fn released_gizmo_pose_survives_busy_and_old_snapshots_until_author_handoff() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoSnapshotHandoff");
    let point = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let before = revision(&f.app);
    // Full gesture frames consume completed writer receipts. Hold the actual
    // writer until this case has inspected the submitted, not-yet-handed-off pose.
    let release_writer = f.app.project_controller.pause_writer_for_test();
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    gizmo_frame(
        &mut f.app,
        G::Update {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(20., 0.),
        },
    );
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(45., 0.),
        },
    );
    let displayed = f.app.editor_documents.scene_visual_transform().unwrap_or_else(|| {
        let snapshot = f.app.project_controller.scene_snapshot().unwrap();
        panic!("released pose remains visible: selected={:?}; before={before}; revision={}; author={}; cursor={:?}; draft={:?}; pending={}; author_pending={}; publication={}; background_reads={}; recovery_pending={}; translation={:?}; can_modify={}; write_access={}",
            f.app.project_controller.scene_selected_entity(), revision(&f.app),
            snapshot.author_revision, f.app.project_controller.project_settings_source().map(|(session, _)| session.edit_cursor()),
            f.app.editor_documents.scene_draft(),
            f.app.project_controller.has_pending_operation(),
            f.app.project_controller.has_pending_author_operation(),
            f.app.project_controller.has_pending_publication(),
            f.app.project_controller.background_read_in_flight_for_test(),
            f.app.recovery_prompt_needs_frame(), translation(&f.app, f.first),
            f.app.project_controller.can_modify_project(),
            f.app.project_controller.has_project_write_access())
    });
    assert!(
        f.app.editor_documents.scene_draft().is_none(),
        "the pointer draft has ended"
    );
    assert_ne!(displayed.translation, [1., 0., 0.]);
    assert!(f.app.project_controller.has_pending_operation());
    assert!(!f.app.project_controller.can_modify_project());
    assert!(f.app.project_controller.has_project_write_access());
    // Do not poll the task here: model delivery is deliberately held across presentation frames.
    for _ in 0..4 {
        f.app.refresh_scene_ui();
        f.app
            .editor_documents
            .prepare_gizmo_for_test(&f.app.declarative);
        assert_eq!(revision(&f.app), before);
        assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
        assert_eq!(
            f.app.editor_documents.scene_visual_transform(),
            Some(displayed)
        );
    }
    // A duplicate release cannot enqueue a second transform while the first is submitted.
    let release = gizmo_action(
        &f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(90., 0.),
        },
    );
    let duplicate = f
        .app
        .editor_documents
        .scene_gesture_action(
            &f.app.declarative,
            &mut f.app.project_controller,
            &release,
            false,
        )
        .unwrap();
    assert_eq!(duplicate, ProjectControllerOutcome::default());
    assert_eq!(
        f.app.editor_documents.scene_visual_transform(),
        Some(displayed)
    );
    release_writer.send(()).unwrap();
    // Applied and the following snapshot query are separate asynchronous completions.
    release_writer.send(()).unwrap();
    let applied = f
        .app
        .project_controller
        .complete_pending_for_test(Default::default());
    assert!(applied.error_code.is_none(), "{applied:?}");
    f.app.apply_project_outcome(applied);
    if f.app.project_controller.has_pending_operation() {
        assert_eq!(
            f.app.editor_documents.scene_visual_transform(),
            Some(displayed)
        );
    }
    settle(&mut f.app, None);
    for (actual, expected) in translation(&f.app, f.first)
        .into_iter()
        .zip(displayed.translation)
    {
        assert!(
            (actual - expected).abs() < 1e-12,
            "serialized pose: {actual} != {expected}"
        );
    }
    assert_eq!(revision(&f.app), before + 1);
    assert!(f.app.editor_documents.scene_visual_transform().is_none());
    undo(&mut f.app);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    assert!(f.app.editor_documents.scene_visual_transform().is_none());
}

#[test]
fn submitted_pose_ignores_unrelated_warnings_but_honors_terminal_edit_retirement() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoSubmissionResult");
    let point = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let before = revision(&f.app);
    let release_writer = f.app.project_controller.pause_writer_for_test();
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(30., 0.),
        },
    );
    let displayed = f.app.editor_documents.scene_visual_transform().unwrap();
    f.app.apply_project_outcome(ProjectControllerOutcome {
        status: "unrelated user-state warning".into(),
        error_code: Some(crate::project_controller::ProjectControllerErrorCode::Internal),
        ..Default::default()
    });
    assert_eq!(
        f.app.editor_documents.scene_visual_transform(),
        Some(displayed)
    );
    f.app.apply_project_outcome(ProjectControllerOutcome {
        status: "injected terminal presentation retirement".into(),
        discard_submitted_edit: true,
        ..Default::default()
    });
    f.app.refresh_scene_ui();
    assert!(f.app.editor_documents.scene_visual_transform().is_none());
    // Retiring presentation never cancels or compensates an already submitted author command.
    release_writer.send(()).unwrap();
    settle(&mut f.app, None);
    for (actual, expected) in translation(&f.app, f.first)
        .into_iter()
        .zip(displayed.translation)
    {
        assert!(
            (actual - expected).abs() < 1e-12,
            "serialized pose: {actual} != {expected}"
        );
    }
    assert_eq!(revision(&f.app), before + 1);
}

#[test]
fn released_pose_survives_viewport_resize_but_cannot_leak_to_another_selection() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoSubmittedResize");
    let point = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let before = revision(&f.app);
    // This case examines the submitted, not-yet-handed-off pose. Keep the real
    // writer receipt pending instead of racing a fast native author completion.
    let release_writer = f.app.project_controller.pause_writer_for_test();
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(30., 0.),
        },
    );
    let displayed = f.app.editor_documents.scene_visual_transform().unwrap_or_else(|| {
        panic!("released pose missing before resize: selected={:?}; revision={}; author_pending={}; background_reads={}; translation={:?}",
            f.app.project_controller.scene_selected_entity(), revision(&f.app),
            f.app.project_controller.has_pending_author_operation(),
            f.app.project_controller.background_read_in_flight_for_test(), translation(&f.app, f.first))
    });
    f.app
        .declarative
        .runtime_mut()
        .update(SIZE + Vec2::new(120., 0.));
    f.app.editor_documents.validate_scene_gestures(
        &f.app.declarative,
        &f.app.project_controller,
        false,
    );
    f.app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    assert_eq!(
        f.app.editor_documents.scene_visual_transform(),
        Some(displayed)
    );
    // A blocked/inactive viewport must not retain a submitted object's presentation.
    f.app.editor_documents.validate_scene_gestures(
        &f.app.declarative,
        &f.app.project_controller,
        true,
    );
    assert!(f.app.editor_documents.scene_visual_transform().is_none());
    assert_eq!(revision(&f.app), before);
    release_writer.send(()).unwrap();
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before + 1);
    for (actual, expected) in translation(&f.app, f.first)
        .into_iter()
        .zip(displayed.translation)
    {
        assert!(
            (actual - expected).abs() < 1e-12,
            "author handoff pose: {actual} != {expected}"
        );
    }
    let selected = f.app.project_controller.select_scene_entity(f.second);
    settle(&mut f.app, Some(selected));
    assert_eq!(translation(&f.app, f.second), [100., 0., 0.]);
    assert!(f.app.editor_documents.scene_visual_transform().is_none());
}

#[test]
fn viewport_gizmo_cancel_and_owner_changes_reject_late_release() {
    use eui_components::{ImageViewportAction, ImageViewportGestureAction as G};
    for cause in [
        "escape",
        "selection",
        "revision",
        "layout",
        "dpr",
        "failure",
    ] {
        let mut f = Fixture::new(&format!("GizmoCancel{cause}"));
        let p = f
            .app
            .editor_documents
            .prepare_gizmo_for_test(&f.app.declarative);
        let before = revision(&f.app);
        let camera = f.app.editor_documents.scene_camera_for_test();
        gizmo_frame(
            &mut f.app,
            G::Begin {
                button: eui::PointerButton::Primary,
                position: p,
            },
        );
        gizmo_frame(
            &mut f.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: p + Vec2::new(30., 0.),
            },
        );
        match cause {
            "escape" => gizmo_frame(&mut f.app, G::Cancel),
            "selection" => {
                let outcome = f.app.project_controller.select_scene_entity(f.second);
                settle(&mut f.app, Some(outcome));
            }
            "revision" => {
                let outcome = f.app.project_controller.scene_set_translation([2., 0., 0.]);
                settle(&mut f.app, Some(outcome));
            }
            "layout" => {
                f.app
                    .update(&eui::UiInputFrame::default(), SIZE + Vec2::new(100., 0.));
            }
            "dpr" => {
                f.app.declarative.runtime_mut().set_scale_factor(2.);
            }
            "failure" => f
                .app
                .set_scene_preview_error(Some("injected GPU failure".into())),
            _ => unreachable!(),
        }
        let legacy =
            ImageViewportAction::PrimaryDrag(Vec2::new(40., 0.)).to_ui(f.app.scene_ui.viewport);
        queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![legacy]);
        gizmo_frame(
            &mut f.app,
            G::End {
                button: eui::PointerButton::Primary,
                position: p + Vec2::new(80., 0.),
            },
        );
        settle(&mut f.app, None);
        assert_eq!(
            revision(&f.app),
            before + u64::from(cause == "revision"),
            "{cause}"
        );
        assert_eq!(
            translation(&f.app, f.first),
            if cause == "revision" {
                [2., 0., 0.]
            } else {
                [1., 0., 0.]
            },
            "{cause}"
        );
        assert_eq!(translation(&f.app, f.second), [100., 0., 0.], "{cause}");
        assert_eq!(
            f.app.editor_documents.scene_camera_for_test(),
            camera,
            "{cause}"
        );
        assert!(f.app.editor_documents.scene_draft().is_none());
    }
}

#[test]
fn viewport_gizmo_click_without_motion_has_no_history_and_readonly_has_no_owner() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoNoop");
    let p = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let before = revision(&f.app);
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: p,
        },
    );
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: p,
        },
    );
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before);
    assert_eq!(translation(&f.app, f.first), [1., 0., 0.]);
    f.app.editor_documents.validate_scene_gestures(
        &f.app.declarative,
        &f.app.project_controller,
        true,
    );
    assert!(f.app.editor_documents.scene_draft().is_none());
}

#[test]
fn viewport_empty_drag_keeps_rotating_across_rendered_camera_changes() {
    use eui_components::{ImageViewportAction as A, ImageViewportGestureAction as G};
    let mut f = Fixture::new("GizmoCamera");
    f.app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: Vec2::new(20., 200.),
        },
    );
    let before = f.app.editor_documents.scene_camera_for_test();
    let action = A::PrimaryDrag(Vec2::new(10., 0.)).to_ui(f.app.scene_ui.viewport);
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![action]);
    let first = f.app.editor_documents.scene_camera_for_test();
    assert_ne!(before, first);
    f.app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let action = A::PrimaryDrag(Vec2::new(10., 0.)).to_ui(f.app.scene_ui.viewport);
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![action]);
    assert_ne!(first, f.app.editor_documents.scene_camera_for_test());
    assert!(f.app.editor_documents.scene_draft().is_none());
}

fn reveal_view_menu(app: &mut CellEditor) {
    let ids = app.editor_documents.active_scene_ids().unwrap();
    let open = app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.view_menu, |w| w.visibility().is_visible())
        .unwrap();
    if !open {
        app.handle_scene_command("scene-menu-view");
        queue_frame(app, &Default::default(), vec![]);
    }
}
fn transform_tool_button(app: &mut CellEditor, label: &str) -> WidgetId {
    reveal_view_menu(app);
    let ids = app.editor_documents.active_scene_ids().unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(ids.view_menu, |widget| {
            fn find(w: &dyn Widget, label: &str) -> Option<WidgetId> {
                if let Some(button) = w.as_any().downcast_ref::<eui::Button>()
                    && button.label().trim_start_matches("✓ ") == label
                {
                    return Some(w.id());
                }
                let mut result = None;
                w.visit_children(&mut |child| result = result.or_else(|| find(child, label)));
                result
            }
            find(widget, label).expect("transform tool button")
        })
        .unwrap()
}
fn selected_transform_tool(app: &mut CellEditor, label: &str) -> bool {
    let id = transform_tool_button(app, label);
    app.declarative
        .runtime()
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .label()
                .starts_with("✓ ")
        })
        .unwrap()
}

fn assert_visible_gizmo_hint(app: &CellEditor, required: &str) {
    let expected = app
        .editor_documents
        .scene_gizmo_hint()
        .expect("active Gizmo hint");
    assert!(expected.contains(required), "{expected}");
    assert_eq!(
        app.declarative.view_model().get("scene.transform-hint"),
        Some(&UiValue::Text(expected.clone()))
    );
    assert_eq!(
        app.declarative.view_model().get("scene.status"),
        Some(&UiValue::Text(expected))
    );
}

fn verify_transform_tool_release(
    command: &str,
    label: &str,
    handle: Option<crate::scene_gizmo::Handle>,
) {
    use crate::scene_gizmo::Handle;
    use eui_components::{ImageViewportAction as A, ImageViewportGestureAction as G};
    let mut f = Fixture::new(&format!("Gizmo{label}Release"));
    f.app.handle_scene_command(command);
    assert!(selected_transform_tool(&mut f.app, label));
    let point = match handle {
        Some(handle) => f
            .app
            .editor_documents
            .prepare_gizmo_handle_for_test(&f.app.declarative, handle),
        None => f
            .app
            .editor_documents
            .prepare_gizmo_for_test(&f.app.declarative),
    };
    let before = revision(&f.app);
    let original = transform(&f.app, f.first);
    let unrelated = transform(&f.app, f.second);
    let camera = f.app.editor_documents.scene_camera_for_test();
    gizmo_frame(&mut f.app, G::Hover(point));
    assert!(
        f.app
            .editor_documents
            .scene_gizmo_hint()
            .is_some_and(|hint| hint.contains(label))
    );
    assert_visible_gizmo_hint(&f.app, label);
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: point,
        },
    );
    for delta in [Vec2::new(8., 3.), Vec2::new(18., 6.)] {
        let actions = vec![
            gizmo_action(
                &f.app,
                G::Update {
                    button: eui::PointerButton::Primary,
                    position: point + delta,
                },
            ),
            A::PrimaryDrag(delta).to_ui(f.app.scene_ui.viewport),
        ];
        queue_frame(&mut f.app, &eui::UiInputFrame::default(), actions);
        assert_eq!(revision(&f.app), before, "{command}");
        assert_eq!(transform(&f.app, f.first), original, "{command}");
        assert!(f.app.editor_documents.scene_draft().is_some(), "{command}");
        assert_eq!(
            f.app.editor_documents.scene_camera_for_test(),
            camera,
            "{command}"
        );
        assert_visible_gizmo_hint(&f.app, "松开提交，Esc 取消");
    }
    let draft = f.app.editor_documents.scene_draft().unwrap();
    assert_ne!(draft, original, "{command} must produce an actual draft");
    // Preserve ImageViewport's actual Up ordering: final old delta, End, then any activation.
    let actions = vec![
        A::PrimaryDrag(Vec2::new(7., 2.)).to_ui(f.app.scene_ui.viewport),
        gizmo_action(
            &f.app,
            G::End {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(25., 8.),
            },
        ),
        A::Activate(point).to_ui(f.app.scene_ui.viewport),
    ];
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), actions);
    settle(&mut f.app, None);
    let final_value = transform(&f.app, f.first);
    assert_eq!(revision(&f.app), before + 1, "{command}");
    assert_ne!(
        final_value, draft,
        "the final release coordinate must be applied"
    );
    match (command, handle) {
        ("scene-tool-rotate", _) | (_, Some(Handle::RotateAxis(_))) => {
            assert_ne!(final_value.rotation, original.rotation);
            assert_eq!(final_value.translation, original.translation);
            assert_eq!(final_value.scale, original.scale);
        }
        ("scene-tool-scale", _) | (_, Some(Handle::ScaleAxis(_))) => {
            assert_ne!(final_value.scale[0], original.scale[0]);
            assert_eq!(final_value.scale[1..], original.scale[1..]);
            assert_eq!(final_value.translation, original.translation);
            assert_eq!(final_value.rotation, original.rotation);
        }
        _ => {
            assert_ne!(final_value.translation, original.translation);
            assert_eq!(final_value.rotation, original.rotation);
            assert_eq!(final_value.scale, original.scale);
        }
    }
    assert_eq!(transform(&f.app, f.second), unrelated);
    assert_eq!(f.app.editor_documents.scene_camera_for_test(), camera);
    assert!(f.app.editor_documents.scene_draft().is_none());
    // A late duplicate End is harmless and never creates a second transaction.
    gizmo_frame(
        &mut f.app,
        G::End {
            button: eui::PointerButton::Primary,
            position: point + Vec2::new(30., 10.),
        },
    );
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before + 1);
    undo(&mut f.app);
    assert_eq!(
        transform(&f.app, f.first),
        original,
        "one Undo restores all components"
    );
}

#[test]
fn viewport_gizmo_rotate_release_commits_once_and_undo_restores_exact_trs() {
    verify_transform_tool_release("scene-tool-rotate", "旋转", None);
}

#[test]
fn viewport_gizmo_scale_release_commits_once_and_undo_restores_exact_trs() {
    verify_transform_tool_release("scene-tool-scale", "缩放", None);
}

#[test]
fn viewport_gizmo_universal_release_commits_once_and_undo_restores_exact_trs() {
    verify_transform_tool_release("scene-tool-universal", "通用变换", None);
}

#[test]
fn viewport_gizmo_universal_rotate_release_commits_once_and_undo_restores_exact_trs() {
    verify_transform_tool_release(
        "scene-tool-universal",
        "通用变换",
        Some(crate::scene_gizmo::Handle::RotateAxis(0)),
    );
}

#[test]
fn viewport_gizmo_universal_scale_release_commits_once_and_undo_restores_exact_trs() {
    verify_transform_tool_release(
        "scene-tool-universal",
        "通用变换",
        Some(crate::scene_gizmo::Handle::ScaleAxis(0)),
    );
}

#[test]
fn viewport_gizmo_tool_switch_cancels_draft_and_old_release_cannot_edit() {
    use eui_components::{ImageViewportAction as A, ImageViewportGestureAction as G};
    let mut f = Fixture::new("GizmoToolSwitch");
    let before = revision(&f.app);
    let original = transform(&f.app, f.first);
    let camera = f.app.editor_documents.scene_camera_for_test();
    for (from, to) in [
        ("rotate", "scale"),
        ("scale", "universal"),
        ("universal", "move"),
    ] {
        f.app.handle_scene_command(&format!("scene-tool-{from}"));
        let point = f
            .app
            .editor_documents
            .prepare_gizmo_for_test(&f.app.declarative);
        gizmo_frame(
            &mut f.app,
            G::Begin {
                button: eui::PointerButton::Primary,
                position: point,
            },
        );
        gizmo_frame(
            &mut f.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(18., 6.),
            },
        );
        assert!(f.app.editor_documents.scene_draft().is_some());
        f.app.handle_scene_command(&format!("scene-tool-{to}"));
        assert!(f.app.editor_documents.scene_draft().is_none());
        f.app
            .editor_documents
            .prepare_gizmo_for_test(&f.app.declarative);
        let actions = vec![
            A::PrimaryDrag(Vec2::new(20., 10.)).to_ui(f.app.scene_ui.viewport),
            gizmo_action(
                &f.app,
                G::End {
                    button: eui::PointerButton::Primary,
                    position: point + Vec2::new(40., 16.),
                },
            ),
        ];
        queue_frame(&mut f.app, &eui::UiInputFrame::default(), actions);
        settle(&mut f.app, None);
        assert_eq!(revision(&f.app), before, "{from} -> {to}");
        assert_eq!(transform(&f.app, f.first), original);
        assert_eq!(f.app.editor_documents.scene_camera_for_test(), camera);
    }
}

#[test]
fn viewport_gizmo_actual_toolbar_click_routes_tool_without_viewport_press() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoToolPointer");
    let before = revision(&f.app);
    let camera = f.app.editor_documents.scene_camera_for_test();
    let mut input = UiInputCollector::default();
    for label in ["旋转", "缩放", "通用变换", "平移"] {
        let id = transform_tool_button(&mut f.app, label);
        let point = f
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                assert!(w.is_enabled());
                (w.bounds().min + w.bounds().max) * 0.5
            })
            .unwrap();
        input.pointer_moved(point);
        input.primary_pressed();
        let down = f.app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        assert!(!down.actions.iter().any(|a| matches!(
            G::from_ui(a, f.app.scene_ui.viewport),
            Some(G::Begin { .. })
        )));
        f.app.process_frame(down, SIZE);
        input.primary_released();
        let up = f.app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        assert!(
            up.actions
                .iter()
                .any(|a| a.source == id && a.kind == UiActionKind::Activated),
            "{label}: {:?}",
            up.actions
        );
        f.app.process_frame(up, SIZE);
        assert!(selected_transform_tool(&mut f.app, label), "{label}");
    }
    assert_eq!(revision(&f.app), before);
    assert_eq!(f.app.editor_documents.scene_camera_for_test(), camera);
}

#[test]
fn viewport_gizmo_tools_stay_with_each_document_and_switch_cancels_old_draft() {
    use eui_components::ImageViewportGestureAction as G;
    let mut f = Fixture::new("GizmoDocumentTools");
    let project = f.app.project_controller.current_project_id().unwrap();
    let first_asset = f.app.project_controller.active_scene_asset().unwrap();
    f.app.handle_scene_command("scene-tool-rotate");
    let first_viewport = f.app.scene_ui.viewport;
    let p = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    gizmo_frame(
        &mut f.app,
        G::Begin {
            button: eui::PointerButton::Primary,
            position: p,
        },
    );
    gizmo_frame(
        &mut f.app,
        G::Update {
            button: eui::PointerButton::Primary,
            position: p + Vec2::new(18., 6.),
        },
    );
    let original = transform(&f.app, f.first);
    let catalog = f.app.project_controller.current_catalog_for_test().unwrap();
    let created = f
        .app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(&mut f.app, Some(created));
    let second_asset = f
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|a| a.kind == db::AssetKind::Scene && !catalog.assets.contains_key(&a.id))
        .unwrap()
        .id;
    let opened = f
        .app
        .project_controller
        .open_document(project, second_asset);
    settle(&mut f.app, Some(opened));
    create_entity(&mut f.app, [2., 0., 0.]);
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![]);
    assert_ne!(f.app.scene_ui.viewport, first_viewport);
    assert!(selected_transform_tool(&mut f.app, "平移"));
    f.app.handle_scene_command("scene-tool-scale");
    let revision_after_create = revision(&f.app);
    let late = G::End {
        button: eui::PointerButton::Primary,
        position: p + Vec2::new(40., 16.),
    }
    .to_ui(first_viewport);
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![late]);
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), revision_after_create);
    let opened = f.app.project_controller.open_document(project, first_asset);
    settle(&mut f.app, Some(opened));
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![]);
    assert_eq!(f.app.scene_ui.viewport, first_viewport);
    assert!(selected_transform_tool(&mut f.app, "旋转"));
    assert!(f.app.editor_documents.scene_draft().is_none());
    assert_eq!(transform(&f.app, f.first), original);
    let opened = f
        .app
        .project_controller
        .open_document(project, second_asset);
    settle(&mut f.app, Some(opened));
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![]);
    assert!(selected_transform_tool(&mut f.app, "缩放"));
}

#[test]
fn viewport_gizmo_readonly_buttons_and_stale_gestures_cannot_write() {
    use eui_components::ImageViewportGestureAction as G;
    let name = "GizmoReadonly";
    let mut f = Fixture::new(name);
    f.app.handle_scene_command("scene-tool-scale");
    let point = f
        .app
        .editor_documents
        .prepare_gizmo_for_test(&f.app.declarative);
    let scene = f.app.project_controller.active_scene_asset().unwrap();
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let opened = f.app.project_controller.open_project_path_with_access(
        &f._temporary.path().join(format!("{name}.cell")),
        "只读 Gizmo 回归",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut f.app, Some(opened));
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    let selected = f.app.project_controller.select_scene_entity(f.first);
    settle(&mut f.app, Some(selected));
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), vec![]);
    let before = revision(&f.app);
    let original = transform(&f.app, f.first);
    for label in ["平移", "旋转", "缩放", "通用变换"] {
        let id = transform_tool_button(&mut f.app, label);
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.is_enabled()),
            Some(false),
            "{label}"
        );
    }
    let id = transform_tool_button(&mut f.app, "旋转");
    let button_point = f
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    let mut input = UiInputCollector::default();
    input.pointer_moved(button_point);
    input.primary_pressed();
    let down = f.app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    f.app.process_frame(down, SIZE);
    input.primary_released();
    let up = f.app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert!(
        !up.actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated)
    );
    f.app.process_frame(up, SIZE);
    let actions = vec![
        gizmo_action(
            &f.app,
            G::Begin {
                button: eui::PointerButton::Primary,
                position: point,
            },
        ),
        gizmo_action(
            &f.app,
            G::Update {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(30., 10.),
            },
        ),
        gizmo_action(
            &f.app,
            G::End {
                button: eui::PointerButton::Primary,
                position: point + Vec2::new(40., 15.),
            },
        ),
    ];
    queue_frame(&mut f.app, &eui::UiInputFrame::default(), actions);
    settle(&mut f.app, None);
    assert_eq!(revision(&f.app), before);
    assert_eq!(transform(&f.app, f.first), original);
    assert!(f.app.editor_documents.scene_draft().is_none());
    assert!(f.app.editor_documents.scene_gizmo_hint().is_none());
}

#[test]
fn viewport_gizmo_preview_failure_disables_tools_and_recovery_preserves_selection() {
    let mut f = Fixture::new("GizmoPreviewToolReadiness");
    f.app.handle_scene_command("scene-tool-rotate");
    let before = revision(&f.app);
    f.app
        .set_scene_preview_error(Some("injected preview failure".into()));
    for label in ["平移", "旋转", "缩放", "通用变换"] {
        let id = transform_tool_button(&mut f.app, label);
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.is_enabled()),
            Some(false),
            "{label}"
        );
    }
    assert!(selected_transform_tool(&mut f.app, "旋转"));
    f.app.set_scene_preview_error(None);
    for label in ["平移", "旋转", "缩放", "通用变换"] {
        let id = transform_tool_button(&mut f.app, label);
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.is_enabled()),
            Some(true),
            "{label}"
        );
    }
    assert!(selected_transform_tool(&mut f.app, "旋转"));
    assert_eq!(revision(&f.app), before);
}

#[test]
fn scene_outline_selection_is_read_only_and_hover_respects_tool_regions() {
    let name = "SceneOutlineReadOnly";
    let mut f = Fixture::new(name);
    let scene = f.app.project_controller.active_scene_asset().unwrap();
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let opened = f.app.project_controller.open_project_path_with_access(
        &f._temporary.path().join(format!("{name}.cell")),
        "轮廓只读验收",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut f.app, Some(opened));
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    let selection = f.app.project_controller.select_scene_entity(f.first);
    settle(&mut f.app, Some(selection));
    queue_frame(&mut f.app, &Default::default(), vec![]);
    let before = revision(&f.app);
    assert!(!f.app.project_controller.has_project_write_access());
    assert_eq!(
        f.app.editor_documents.scene_highlight_for_test().unwrap().0,
        Some(f.first)
    );
    let ids = f.app.editor_documents.active_scene_ids().unwrap();
    let bounds = f
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.viewport, |w| w.bounds())
        .unwrap();
    let point = bounds.min + Vec2::new(16., 16.);
    f.app
        .editor_documents
        .update_scene_hover(&f.app.declarative, Some(point));
    assert_eq!(
        f.app.editor_documents.scene_highlight_for_test().unwrap().1,
        Some((point - bounds.min, bounds))
    );
    let outside = bounds.min - Vec2::new(0., 2.);
    f.app
        .editor_documents
        .update_scene_hover(&f.app.declarative, Some(outside));
    assert_eq!(
        f.app.editor_documents.scene_highlight_for_test().unwrap().1,
        None
    );
    assert_eq!(revision(&f.app), before);
}

#[test]
fn visual_payload_revision_installs_through_both_scene_document_sync_paths() {
    use cell_3d::display::ResourceDemand;
    let mut f = Fixture::new("SceneDisplayPayloadUpgrade");
    let before = revision(&f.app);
    let before_author = f
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    assert_eq!(
        f.app.editor_documents.scene_demand_for_test(),
        Some(ResourceDemand {
            pbr_maps: true,
            ..ResourceDemand::UNLIT
        })
    );
    assert!(
        f.app
            .project_controller
            .set_scene_resource_demand(ResourceDemand::FULL)
    );
    settle(&mut f.app, None);
    f.app.refresh_scene_ui();
    assert_eq!(
        f.app.editor_documents.scene_demand_for_test(),
        Some(ResourceDemand::FULL)
    );
    assert!(
        f.app
            .project_controller
            .set_scene_resource_demand(ResourceDemand::UNLIT)
    );
    // Lower quality must retain the high-quality payloads and schedule no author reload.
    for _ in 0..8 {
        if !f.app.project_controller.has_pending_operation() {
            break;
        }
        let outcome = f
            .app
            .project_controller
            .complete_pending_for_test(ProjectControllerOutcome::default());
        assert!(outcome.error_code.is_none(), "{outcome:?}");
    }
    assert_eq!(
        f.app.project_controller.scene_snapshot().unwrap().demand,
        ResourceDemand::FULL
    );
    assert_eq!(
        f.app.editor_documents.scene_demand_for_test(),
        Some(ResourceDemand::FULL)
    );
    f.app.editor_documents.validate_scene_gestures(
        &f.app.declarative,
        &f.app.project_controller,
        false,
    );
    assert_eq!(
        f.app.editor_documents.scene_demand_for_test(),
        Some(ResourceDemand::FULL)
    );
    assert_eq!(revision(&f.app), before);
    assert_eq!(
        f.app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        before_author
    );
}

#[test]
fn scene_read_only_display_controls_stay_enabled_and_do_not_mutate_author_state() {
    let name = "SceneReadOnlyDisplay";
    let mut f = Fixture::new(name);
    let scene = f.app.project_controller.active_scene_asset().unwrap();
    let saved = f.app.project_controller.scene_save();
    settle(&mut f.app, Some(saved));
    let closed = f.app.project_controller.close_project();
    settle(&mut f.app, Some(closed));
    let opened = f.app.project_controller.open_project_path_with_access(
        &f._temporary.path().join(format!("{name}.cell")),
        "只读显示设置",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut f.app, Some(opened));
    let opened = f.app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(&mut f.app, Some(opened));
    queue_frame(&mut f.app, &Default::default(), vec![]);
    assert!(!f.app.project_controller.has_project_write_access());
    f.app.handle_scene_command("scene-menu-scene");
    f.app.handle_scene_command("scene-display-toggle");
    queue_frame(&mut f.app, &Default::default(), vec![]);
    let before = f.app.project_controller.scene_snapshot().unwrap().clone();
    let widgets = f.app.editor_documents.scene_display_ids_for_test().unwrap();
    let ids = f.app.editor_documents.active_scene_ids().unwrap();
    for (id, label) in
        ids.write_buttons
            .into_iter()
            .zip(["创建实体", "放置 Prefab", "删除选中", "保存场景"])
    {
        f.app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                let button = w.as_any().downcast_ref::<eui::Button>().unwrap();
                assert_eq!(button.label(), label);
                assert!(!button.is_enabled(), "{label}");
            })
            .unwrap();
    }
    for key in ["preset", "shading", "quality"] {
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(widgets[key], |w| w.is_enabled()),
            Some(true),
            "{key}"
        );
    }
    f.app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(widgets["panel"], |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Collapse>()
                .unwrap()
                .set_expanded("display", true)
        });
    let preset = UiAction::new(widgets["preset"], UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 2,
            key: Some(UiSelectionKey::Text("studio".into())),
        },
    );
    queue_frame(&mut f.app, &Default::default(), vec![preset]);
    settle(&mut f.app, None);
    for key in [
        "lighting",
        "exposure",
        "studio_intensity",
        "environment",
        "environment_intensity",
        "rotation",
        "background",
        "shadows",
    ] {
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(widgets[key], |w| w.is_enabled()),
            Some(true),
            "{key}"
        );
    }
    let exposure = UiAction::new(widgets["exposure"], UiActionKind::ValueChanged)
        .with_value(UiActionValue::Number(1.5));
    queue_frame(&mut f.app, &Default::default(), vec![exposure]);
    settle(&mut f.app, None);
    let request = f
        .app
        .editor_documents
        .scene_display_request_for_test()
        .unwrap();
    assert_eq!(
        request.lighting,
        cell_3d::display::LightingSource::StudioLights
    );
    assert!(request.studio_ibl);
    assert!((request.exposure - 2f32.powf(1.5)).abs() < 1e-5);
    let after = f.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(after.scene, before.scene);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.author_revision, before.author_revision);
    assert_eq!(after.author_dirty, before.author_dirty);
    for id in ids.write_buttons {
        assert_eq!(
            f.app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |w| w.is_enabled()),
            Some(false)
        );
    }
}

#[test]
fn inactive_scene_display_sync_preserves_idle_mesh_and_restores_on_activation() {
    let (_temporary, mut app, blueprint) = super::blueprint_tests::fixture();
    let scene = super::blueprint_tests::create_asset(&mut app, ProjectAssetTemplate::Scene);
    super::blueprint_tests::open(&mut app, scene);
    app.editor_documents
        .set_scene_display_preset(cell_3d::display::DisplayPreset::AssetStudio)
        .unwrap();
    app.handle_scene_command("scene-display-toggle");
    app.editor_documents
        .sync_scene_display_widgets(&mut app.declarative);
    super::blueprint_tests::open(&mut app, blueprint);
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
    }
    for _ in 0..8 {
        app.editor_documents
            .sync_scene_display_widgets(&mut app.declarative);
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        assert_eq!(frame.timings.layout_passes, 0);
    }
    super::blueprint_tests::open(&mut app, scene);
    app.editor_documents
        .sync_scene_display_widgets(&mut app.declarative);
    let ids = app.editor_documents.scene_display_ids_for_test().unwrap();
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(ids["preset"], |w| {
                w.as_any()
                    .downcast_ref::<eui::Select>()
                    .unwrap()
                    .value()
                    .map(str::to_owned)
            }),
        Some(Some("studio".into()))
    );
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
    }
    for _ in 0..8 {
        app.editor_documents
            .sync_scene_display_widgets(&mut app.declarative);
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(SIZE, Default::default());
        assert!(!frame.mesh_changed);
        assert_eq!(frame.timings.layout_passes, 0);
    }
}

#[test]
fn color_picker_field_and_preset_lifecycles_only_confirm_one_project_transaction() {
    use eui::widgets::UiColorSource;
    use eui::{UiActionKind, UiActionValue};
    for source in [None, Some(UiColorSource::Preset(0))] {
        for cancel in [false, true] {
            let mut f = Fixture::new("ColorPickerParameterLifecycle");
            let outcome = f.app.project_controller.scene_submit_edit(
                scene_editor::SceneEditRequest::CreateLightAt {
                    parent: None,
                    name: "Color lifecycle light".into(),
                    light: cell_3d::light::PunctualLight::Point {
                        color_linear: [1.; 3],
                        intensity_candela: 100.,
                        range_meters: Some(10.),
                    },
                    transform: Default::default(),
                },
                "创建颜色测试灯",
                true,
            );
            settle(&mut f.app, Some(outcome));
            f.app.refresh_scene_ui();
            queue_frame(&mut f.app, &Default::default(), vec![]);
            let entity = f.app.project_controller.scene_selected_entity().unwrap();
            let component = f
                .app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .entities[&entity]
                .components
                .iter()
                .copied()
                .find(|id| {
                    matches!(
                        f.app
                            .project_controller
                            .scene_snapshot()
                            .unwrap()
                            .scene
                            .components[id]
                            .kind,
                        SceneComponentKind::PointLight(_)
                    )
                })
                .unwrap();
            let field = f
                .app
                .scene_ui
                .component_control_id(component, "scene-param-color-picker")
                .unwrap();
            let before = f
                .app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .clone();
            let history = f
                .app
                .project_controller
                .document_history_for_test()
                .undo_len;
            queue_frame(
                &mut f.app,
                &Default::default(),
                vec![UiAction::new(field, UiActionKind::EditStarted)],
            );
            for rgba in [[200, 20, 40, 255], [30, 150, 240, 255]] {
                queue_frame(
                    &mut f.app,
                    &Default::default(),
                    vec![
                        UiAction::new(field, UiActionKind::ValueChanged)
                            .with_value(UiActionValue::Color { rgba, source }),
                    ],
                );
                assert_eq!(
                    f.app.project_controller.scene_snapshot().unwrap().scene,
                    before,
                    "source={source:?}, cancel={cancel}"
                );
                assert_eq!(
                    f.app
                        .project_controller
                        .document_history_for_test()
                        .undo_len,
                    history
                );
                assert!(f.app.scene_parameter_draft.is_some());
            }
            queue_frame(
                &mut f.app,
                &Default::default(),
                vec![UiAction::new(
                    field,
                    if cancel {
                        UiActionKind::EditCancelled
                    } else {
                        UiActionKind::EditConfirmed
                    },
                )],
            );
            settle(&mut f.app, None);
            assert_eq!(
                f.app
                    .project_controller
                    .document_history_for_test()
                    .undo_len,
                history + usize::from(!cancel)
            );
            let after = &f.app.project_controller.scene_snapshot().unwrap().scene;
            if cancel {
                assert_eq!(after, &before);
            } else {
                assert_ne!(after, &before);
            }
            assert!(f.app.scene_parameter_draft.is_none());
        }
    }
}

#[path = "particle_acceptance_tests.rs"]
pub(super) mod particle_acceptance_tests;
