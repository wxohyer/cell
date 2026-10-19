//! Real pointer routing from the unified Browser into a Scene, backed by project transactions.
use super::*;
use crate::command::ProjectSelection;
use crate::project_controller::ProjectAssetTemplate;
use cell_project::ProjectAccessMode;
use eui_components::{ImageViewportAction, ProjectBrowserLocation, ProjectBrowserViewMode};
use eui_winit::PlatformKind;
use input::UiInputCollector;

const SIZE: Vec2 = Vec2::new(1440., 1000.);
const CUBE_GLB: &[u8] = include_bytes!("../../fixtures/two-material-cube.glb");

struct Fixture {
    app: CellEditor,
    _temporary: tempfile::TempDir,
    root: std::path::PathBuf,
    first_scene: db::AssetId,
    second_scene: db::AssetId,
    first_prefab: db::AssetId,
    second_prefab: db::AssetId,
    directory: ProjectBrowserLocation,
}

impl Fixture {
    fn new(name: &str, mode: ProjectBrowserViewMode) -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join(format!("{name}.cell"));
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_isolated_user_state_provider_for_test(temporary.path().join("user-state"));
        let opened = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                root.to_string_lossy().into_owned(),
            ));
        settle(&mut app, Some(opened));
        let first_scene = create_scene(&mut app);
        let second_scene = create_scene(&mut app);
        let first_prefab = import_prefab(&mut app, "first.glb", "A.prefab");
        let second_prefab = import_prefab(&mut app, "second.glb", "B.prefab");

        let created = app.project_controller.handle(
            "project",
            ProjectExplorerAction::CreateFolder {
                parent_key: app
                    .project_controller
                    .current_project_id()
                    .unwrap()
                    .to_string(),
            },
        );
        settle(&mut app, Some(created));
        let directory = ProjectBrowserLocation {
            source_id: "project".into(),
            entry_key: app
                .project_controller
                .model()
                .items
                .iter()
                .find(|item| {
                    item.kind == eui_components::ProjectExplorerItemKind::Folder
                        && item.label == "New Folder"
                })
                .unwrap()
                .key
                .clone(),
        };
        let moved = app.project_controller.handle(
            "project",
            ProjectExplorerAction::DropEntries {
                keys: vec![first_prefab.to_string(), second_prefab.to_string()],
                destination_key: directory.entry_key.clone(),
                copy: false,
            },
        );
        settle(&mut app, Some(moved));
        // The input tests compare one stable published baseline. Finish all setup
        // edits through the real SaveAll path before idle autosave can retire it.
        let saved = app.project_controller.save_project();
        settle(&mut app, Some(saved));
        assert!(!app.project_controller.has_pending_publication());
        assert_fully_published(&app);
        open_scene(&mut app, first_scene);
        show_directory(&mut app, &directory, mode);
        assert_eq!(
            app.project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .roots
                .len(),
            0
        );
        Self {
            app,
            _temporary: temporary,
            root,
            first_scene,
            second_scene,
            first_prefab,
            second_prefab,
            directory,
        }
    }
}

fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        present(app, &eui::UiInputFrame::default());
        assert!(
            std::time::Instant::now() < deadline,
            "project author delivery did not settle: author={} publication={} mode={:?}",
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.production_authoring_mode(),
        );
        if !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
        {
            present(app, &eui::UiInputFrame::default());
            if !app.project_controller.has_pending_operation()
                && !app.project_controller.has_pending_publication()
            {
                return;
            }
        }
        std::thread::yield_now();
    }
}

/// A positive drop starts from a fully delivered source lease. Negative tests
/// keep their own deliberately stale/busy windows and do not use this barrier.
fn settle_drop_source(app: &mut CellEditor) -> String {
    let ready = |app: &CellEditor| {
        !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.background_read_in_flight_for_test()
            && !app.project_controller.scene_residency_loading()
            && app.project_controller.scene_snapshot().is_some()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        present(app, &eui::UiInputFrame::default());
        assert!(
            std::time::Instant::now() < deadline,
            "positive drop source did not settle: {}; {}",
            drop_diagnostics(app),
            app.project_controller.source_busy_observation_for_test(),
        );
        if ready(app)
            && let Some(target) = app.project_controller.scene_drop_target_id()
            && app
                .scene_drop_configuration
                .as_ref()
                .is_some_and(|(configured, _)| configured == &target)
        {
            // Verify delivery/geometry remained current through the final real
            // frame, before any pointer gesture or immutable intent exists.
            present(app, &eui::UiInputFrame::default());
            if ready(app)
                && app.project_controller.scene_drop_target_id().as_ref() == Some(&target)
                && app
                    .scene_drop_configuration
                    .as_ref()
                    .is_some_and(|(configured, _)| configured == &target)
            {
                return target;
            }
        }
        std::thread::yield_now();
    }
}

fn create_scene(app: &mut CellEditor) -> db::AssetId {
    let before = app.project_controller.current_catalog_for_test().unwrap();
    let created = app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(app, Some(created));
    let catalog = app.project_controller.current_catalog_for_test().unwrap();
    let mut created = catalog.assets.values().filter(|asset| {
        asset.kind == db::AssetKind::Scene && !before.assets.contains_key(&asset.id)
    });
    let scene = created.next().unwrap().id;
    assert!(created.next().is_none());
    scene
}

fn import_prefab(app: &mut CellEditor, source: &str, name: &str) -> db::AssetId {
    let imported = app
        .project_controller
        .scene_import_glb(CUBE_GLB.to_vec(), source.into());
    settle(app, Some(imported));
    let prefab = app.project_controller.scene_selected_prefab().unwrap();
    let renamed = app.project_controller.handle(
        "project",
        ProjectExplorerAction::CommitRename {
            key: prefab.to_string(),
            name: name.into(),
        },
    );
    settle(app, Some(renamed));
    prefab
}

fn open_scene(app: &mut CellEditor, scene: db::AssetId) {
    let opened = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: scene.to_string(),
        },
    );
    settle(app, Some(opened));
    assert_eq!(app.project_controller.active_scene_asset(), Some(scene));
    app.inspector_owner = InspectorOwner::Editor;
    app.refresh_scene_ui();
}

fn with_browser<T>(app: &CellEditor, read: impl FnOnce(&ProjectBrowser) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.project_browser, |widget| {
            read(widget.as_any().downcast_ref::<ProjectBrowser>().unwrap())
        })
        .unwrap()
}

fn with_browser_mut<T>(app: &mut CellEditor, edit: impl FnOnce(&mut ProjectBrowser) -> T) -> T {
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_browser, |widget| {
            edit(
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap(),
            )
        })
        .unwrap()
}

fn show_directory(
    app: &mut CellEditor,
    directory: &ProjectBrowserLocation,
    mode: ProjectBrowserViewMode,
) {
    with_browser_mut(app, |browser| {
        assert!(
            browser.navigate_to(directory.clone()) || browser.current_location() == Some(directory)
        );
        browser.set_source_tree_visible(true);
        browser.set_asset_view_visible(true);
        browser.set_view_mode(mode);
    });
    app.persist_browser_state();
    present(app, &eui::UiInputFrame::default());
    present(app, &eui::UiInputFrame::default());
}

fn present(app: &mut CellEditor, input: &eui::UiInputFrame) {
    let frame = app.update(input, SIZE);
    app.process_frame(frame, SIZE);
}

fn entry(asset: db::AssetId) -> ProjectBrowserEntryRef {
    ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: asset.to_string(),
    }
}

fn resource_paths(app: &CellEditor) -> BTreeMap<db::AssetId, db::AssetPath> {
    app.project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .into_iter()
        .map(|(id, asset)| (id, asset.path))
        .collect()
}

fn revision(app: &CellEditor) -> u64 {
    app.project_controller
        .scene_snapshot()
        .unwrap()
        .project_revision
        .value()
}

#[derive(Debug, PartialEq)]
struct AuthorMark {
    published: u64,
    document: u64,
    cursor: Option<cell_project::ProjectEditCursor>,
    history: cell_project::ProjectHistoryState,
}

fn author_mark(app: &CellEditor) -> AuthorMark {
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    #[cfg(feature = "memory-first-authoring")]
    let cursor = {
        let (session, _) = app.project_controller.project_settings_source().unwrap();
        Some(session.edit_cursor().unwrap())
    };
    #[cfg(not(feature = "memory-first-authoring"))]
    let cursor = None;
    AuthorMark {
        published: snapshot.project_revision.value(),
        document: snapshot.author_revision,
        cursor,
        history: app.project_controller.history_state_for_test(),
    }
}

fn assert_author_advance(app: &CellEditor, before: &AuthorMark, edits: u64) {
    assert_author_transition(app, before, before.document + edits, edits);
}

fn assert_author_transition(app: &CellEditor, before: &AuthorMark, document: u64, edits: u64) {
    let after = author_mark(app);
    assert_eq!(after.document, document);
    match (before.cursor, after.cursor) {
        (Some(before_cursor), Some(after_cursor)) => {
            assert_eq!(after_cursor.session, before_cursor.session);
            assert_eq!(after_cursor.seq, before_cursor.seq + edits);
            assert_eq!(after.published, before.published);
        }
        (None, None) => assert_eq!(after.published, before.published + edits),
        _ => panic!("author cursor availability changed during the gesture"),
    }
}

fn drop_diagnostics(app: &CellEditor) -> String {
    let status = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.workbench, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .chrome()
                .status_left
                .clone()
        })
        .unwrap();
    format!(
        "author={:?}; pending={}; publication={}; target={:?}; configured={:?}; preview={:?}; status={status}",
        author_mark(app),
        app.project_controller.has_pending_operation(),
        app.project_controller.has_pending_publication(),
        app.project_controller.scene_drop_target_id(),
        app.scene_drop_configuration,
        app.preview_error,
    )
}

fn assert_fully_published(app: &CellEditor) {
    #[cfg(feature = "memory-first-authoring")]
    {
        let (session, _) = app.project_controller.project_settings_source().unwrap();
        assert!(
            session
                .session_is_fully_published(
                    session.manifest().project_id,
                    session.edit_cursor().unwrap(),
                )
                .unwrap()
        );
    }
    #[cfg(not(feature = "memory-first-authoring"))]
    assert!(!app.project_controller.has_pending_publication());
}

fn center(bounds: math::Rect) -> Vec2 {
    (bounds.min + bounds.max) * 0.5
}

fn assert_no_orbit(app: &CellEditor, frame: &UiFrame) {
    assert!(
        frame.actions.iter().all(|action| {
            ImageViewportAction::from_ui(action, app.scene_ui.viewport).is_none()
        }),
        "Browser capture must not emit viewport input: {:?}",
        frame.actions
    );
}

fn assert_browser_capture(app: &CellEditor, frame: &UiFrame, kind: eui::PointerEventKind) {
    let asset_view = with_browser(app, |browser| browser.asset_view_id());
    assert!(frame.ui_events.iter().any(|record| {
        record.phase == eui::UiEventPhase::Target
            && [app.ids.project_browser, asset_view].contains(&record.event.target)
            && matches!(record.event.kind, eui::UiEventKind::Pointer(event) if event.kind == kind)
    }), "captured {kind:?} must reach Browser outside its bounds: {:?}", frame.ui_events);
    assert_no_orbit(app, frame);
}

fn begin_drag(app: &mut CellEditor, prefab: db::AssetId) -> UiInputCollector {
    begin_drag_sized(app, prefab, SIZE)
}

fn begin_drag_sized(app: &mut CellEditor, prefab: db::AssetId, size: Vec2) -> UiInputCollector {
    let source = with_browser(app, |browser| browser.entry_bounds(&entry(prefab))).unwrap();
    let mut input = UiInputCollector::default();
    input.pointer_moved(center(source));
    input.primary_pressed();
    let pressed = app.update(&input.next_frame_with_delta(None, 0.), size);
    assert_no_orbit(app, &pressed);
    app.process_frame(pressed, size);
    input.pointer_moved(center(source) + Vec2::new(12., 0.));
    let moving = app.update(&input.next_frame_with_delta(None, 0.), size);
    assert_no_orbit(app, &moving);
    app.process_frame(moving, size);
    assert_eq!(
        with_browser(app, |browser| browser.drag_payload().to_vec()),
        vec![entry(prefab)]
    );
    input
}

fn release_frame(app: &mut CellEditor, input: &mut UiInputCollector, destination: Vec2) -> UiFrame {
    release_frame_sized(app, input, destination, SIZE)
}

fn release_frame_sized(
    app: &mut CellEditor,
    input: &mut UiInputCollector,
    destination: Vec2,
    size: Vec2,
) -> UiFrame {
    input.pointer_moved(destination);
    let moving = app.update(&input.next_frame_with_delta(None, 0.), size);
    assert_browser_capture(app, &moving, eui::PointerEventKind::Move);
    app.process_frame(moving, size);
    input.primary_released();
    let released = app.update(&input.next_frame_with_delta(None, 0.), size);
    assert_browser_capture(app, &released, eui::PointerEventKind::Up);
    released
}

fn queued_drop(app: &mut CellEditor, prefab: db::AssetId) -> UiFrame {
    let destination = center(app.scene_drop_bounds().unwrap());
    let mut input = begin_drag(app, prefab);
    let released = release_frame(app, &mut input, destination);
    assert_eq!(
        released
            .actions
            .iter()
            .filter(|action| {
                action.source == app.ids.project_browser
                    && action.kind == UiActionKind::Custom
                    && action.value == UiActionValue::Text("browser_external_drop".into())
            })
            .count(),
        1,
        "a real external drop must be queued before any rejection is tested"
    );
    released
}

fn reopen(fixture: &mut Fixture, access: ProjectAccessMode, mode: ProjectBrowserViewMode) {
    let closed = fixture.app.project_controller.close_project();
    settle(&mut fixture.app, Some(closed));
    let opened = fixture
        .app
        .project_controller
        .open_project_path_with_access(&fixture.root, "重新打开拖放测试项目", access);
    settle(&mut fixture.app, Some(opened));
    {
        let (session, _) = fixture
            .app
            .project_controller
            .project_settings_source()
            .unwrap();
        assert_eq!(session.access_mode().unwrap(), access);
    }
    open_scene(&mut fixture.app, fixture.first_scene);
    show_directory(&mut fixture.app, &fixture.directory, mode);
}

fn assert_capture_released(app: &mut CellEditor) {
    let position = center(app.scene_drop_bounds().unwrap());
    let before = revision(app);
    let mut input = UiInputCollector::default();
    input.pointer_moved(position + Vec2::new(8., 8.));
    let hovering = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert!(hovering.ui_events.iter().any(|record| {
        record.phase == eui::UiEventPhase::Target
            && record.event.target == app.scene_ui.viewport
            && matches!(record.event.kind, eui::UiEventKind::Pointer(event) if event.kind == eui::PointerEventKind::Move)
    }), "an unpressed move after Drop Up must already reach the viewport");
    assert_no_orbit(app, &hovering);
    app.process_frame(hovering, SIZE);
    input.pointer_moved(position);
    input.primary_pressed();
    present(app, &input.next_frame_with_delta(None, 0.));
    input.pointer_moved(position + Vec2::new(32., 20.));
    let moved = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert!(
        moved.actions.iter().any(|action| matches!(
            ImageViewportAction::from_ui(action, app.scene_ui.viewport),
            Some(ImageViewportAction::PrimaryDrag(_))
        )),
        "the next gesture must reach the viewport after Browser release"
    );
    app.process_frame(moved, SIZE);
    input.primary_released();
    present(app, &input.next_frame_with_delta(None, 0.));
    assert_eq!(revision(app), before, "Orbit is not an author edit");
}

fn assert_success(mode: ProjectBrowserViewMode) {
    let mut fixture = Fixture::new("ScenePointerDrop", mode);
    // Gesture/Undo assertions compare the complete author mark; publication is
    // independent of those edits and is exercised by explicit Save below.
    #[cfg(feature = "memory-authoring-test")]
    fixture
        .app
        .project_controller
        .hold_background_publication_for_test(true);
    let settled_target = settle_drop_source(&mut fixture.app);
    let before = author_mark(&fixture.app);
    let paths = resource_paths(&fixture.app);
    let source = with_browser(&fixture.app, |browser| {
        browser.entry_bounds(&entry(fixture.first_prefab))
    })
    .unwrap();
    let mut click = UiInputCollector::default();
    click.pointer_moved(center(source));
    click.primary_pressed();
    present(&mut fixture.app, &click.next_frame_with_delta(None, 0.));
    click.primary_released();
    present(&mut fixture.app, &click.next_frame_with_delta(None, 0.));
    assert_eq!(
        with_browser(&fixture.app, |browser| browser.selected_entries().to_vec()),
        vec![entry(fixture.first_prefab)]
    );
    assert_eq!(
        fixture.app.project_controller.scene_selected_prefab(),
        Some(fixture.first_prefab)
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_drop_target_id()
            .as_ref(),
        Some(&settled_target),
        "view-only Browser selection must preserve the settled Scene target"
    );
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    let signal = dropped
        .actions
        .iter()
        .find(|action| {
            action.source == fixture.app.ids.project_browser
                && action.kind == UiActionKind::Custom
                && action.value == UiActionValue::Text("browser_external_drop".into())
        })
        .unwrap();
    let mut intents = with_browser_mut(&mut fixture.app, |browser| browser.actions_from_ui(signal));
    assert_eq!(
        intents.len(),
        1,
        "freeze the real pointer intent before replacing Browser projection"
    );
    let intent = intents.pop().unwrap();
    assert!(matches!(
        &intent,
        ProjectBrowserAction::Explorer {
            source_id,
            action: ProjectExplorerAction::DropOnTarget { keys, .. },
        } if source_id == "project" && keys == &vec![fixture.second_prefab.to_string()]
    ));
    let ProjectBrowserAction::Explorer {
        action: ProjectExplorerAction::DropOnTarget { target, .. },
        ..
    } = &intent
    else {
        unreachable!("checked real pointer drop intent")
    };
    let frozen_target = target.clone();
    assert_eq!(frozen_target, settled_target);
    assert_eq!(
        author_mark(&fixture.app),
        before,
        "interpreting the pointer intent does not edit the author"
    );
    // Restore A after interpretation, not by retaining an uninterpreted Widget event across
    // unrelated frames. The completed semantic intent still owns B's immutable entry.
    let selected = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::Select {
            key: fixture.first_prefab.to_string(),
        },
    );
    assert!(selected.error_code.is_none(), "{selected:?}");
    fixture.app.apply_project_outcome(selected);
    assert_eq!(
        fixture.app.project_controller.scene_selected_prefab(),
        Some(fixture.first_prefab)
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_drop_target_id()
            .as_ref(),
        Some(&frozen_target),
        "synchronous selection must not replace the completed intent's target"
    );
    assert_eq!(author_mark(&fixture.app), before);
    assert!(
        !fixture
            .app
            .project_controller
            .has_pending_author_operation()
    );
    assert!(!fixture.app.project_controller.has_pending_operation());
    assert!(!fixture.app.project_controller.has_pending_publication());
    // Dispatch the original immutable B intent before unrelated complete frames
    // can retire its lease. The original post-drop settle remains below.
    fixture.app.handle_browser_action(intent);
    settle(&mut fixture.app, None);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(
        snapshot.scene.roots.len(),
        1,
        "{}",
        drop_diagnostics(&fixture.app)
    );
    assert_eq!(snapshot.scene.entities.len(), 1);
    let entity = snapshot.scene.roots[0];
    assert_eq!(
        snapshot.scene.entities[&entity]
            .prefab_source
            .as_ref()
            .unwrap()
            .prefab,
        fixture.second_prefab
    );
    assert_eq!(
        snapshot.scene.transform(entity).unwrap().translation,
        [0., 0., 0.]
    );
    assert_eq!(snapshot.projection.draws.len(), 2);
    assert_eq!(snapshot.projection.unique_primitives, 2);
    assert_eq!(snapshot.resources.models.len(), 1);
    assert_eq!(snapshot.materials.len(), 2);
    assert_author_advance(&fixture.app, &before, 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .history_state_for_test()
            .undo_len,
        before.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
    let placed = snapshot.scene.clone();
    let placed_history = fixture.app.project_controller.history_state_for_test();
    let placed_author = author_mark(&fixture.app);
    assert_capture_released(&mut fixture.app);
    // Orbit may schedule a disposable Scene read. A real GUI Undo stays disabled until
    // that read drains; waiting must not add any author revision or history record.
    settle(&mut fixture.app, None);
    assert_eq!(author_mark(&fixture.app), placed_author);
    assert_eq!(
        fixture.app.project_controller.history_state_for_test(),
        placed_history
    );
    assert!(fixture.app.project_controller.can_undo());
    let undone = fixture
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut fixture.app, Some(undone));
    let undone_history = fixture.app.project_controller.history_state_for_test();
    assert_eq!(undone_history.undo_len + 1, placed_history.undo_len);
    assert_eq!(undone_history.redo_len, placed_history.redo_len + 1);
    assert_author_transition(&fixture.app, &placed_author, before.document, 1);
    let undone_author = author_mark(&fixture.app);

    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(
        resource_paths(&fixture.app),
        paths,
        "one Undo only removes the placed instance"
    );
    let redone = fixture
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Redo);
    settle(&mut fixture.app, Some(redone));
    assert_author_transition(&fixture.app, &undone_author, placed_author.document, 1);
    assert_eq!(
        fixture.app.project_controller.history_state_for_test(),
        placed_history
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene,
        placed
    );
    let saved = fixture.app.project_controller.scene_save();
    settle(&mut fixture.app, Some(saved));
    assert!(
        !fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_dirty
    );
    // Document Save does not publish the fixture's accepted CatalogRoot changes.
    let project_saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(project_saved));
    assert_fully_published(&fixture.app);
    reopen(&mut fixture, ProjectAccessMode::Writable, mode);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert!(!snapshot.author_dirty);
    assert_eq!(snapshot.scene, placed);
    assert_eq!(resource_paths(&fixture.app), paths);
}

#[test]
fn tiles_pointer_drop_places_dragged_prefab_with_one_undo_and_survives_reopen() {
    assert_success(ProjectBrowserViewMode::Tiles);
}

#[test]
fn list_pointer_drop_places_dragged_prefab_with_one_undo_and_survives_reopen() {
    assert_success(ProjectBrowserViewMode::List);
}

#[test]
fn prefab_drop_on_any_floating_or_anchored_tool_region_does_not_create_an_instance() {
    let mut fixture = Fixture::new("SceneToolRegionDrop", ProjectBrowserViewMode::Tiles);
    // Isolate the no-author-edit contract from a background publication whose
    // wall-clock deadline can fall inside these real pointer gestures.
    #[cfg(feature = "memory-authoring-test")]
    fixture
        .app
        .project_controller
        .hold_background_publication_for_test(true);
    settle(&mut fixture.app, None);
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let regions = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.tools, |w| {
            w.as_any()
                .downcast_ref::<eui_components::ViewportTools>()
                .unwrap()
                .tool_region_bounds()
        })
        .unwrap();
    // Floating toolbar, transform strip, view strip, navigation, and display settings.
    assert_eq!(regions.len(), 5);
    let before = revision(&fixture.app);
    for bounds in regions {
        let mut input = begin_drag(&mut fixture.app, fixture.second_prefab);
        let frame = release_frame(&mut fixture.app, &mut input, center(bounds));
        fixture.app.process_frame(frame, SIZE);
        settle(&mut fixture.app, None);
        assert_eq!(revision(&fixture.app), before);
        assert!(
            fixture
                .app
                .project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .roots
                .is_empty()
        );
    }
}

#[test]
fn moving_command_toolbar_to_bottom_keeps_fixed_transform_tools_visible() {
    let mut fixture = Fixture::new("SceneFixedTools", ProjectBrowserViewMode::Tiles);
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let original = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.transform_tools, |w| w.bounds())
        .unwrap();
    let viewport = fixture.app.scene_viewport_bounds().unwrap();
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(ids.tools, |w| {
            let tools = w
                .as_any_mut()
                .downcast_mut::<eui_components::ViewportTools>()
                .unwrap();
            let mut state = tools.snapshot();
            state.offset = [12., (viewport.height() - 90.).max(12.)];
            tools.restore(&state).unwrap();
        });
    for _ in 0..3 {
        let frame = fixture.app.update(&Default::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
    }
    let moved = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(ids.transform_tools, |w| w.bounds())
        .unwrap();
    assert_eq!(moved, original);
    assert!(moved.max.y < viewport.max.y);
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(ids.tools, |w| {
            w.as_any_mut()
                .downcast_mut::<eui_components::ViewportTools>()
                .unwrap()
                .reset();
        });
    for _ in 0..3 {
        let frame = fixture.app.update(&Default::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
    }
    assert_eq!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(ids.transform_tools, |w| w.bounds()),
        Some(original)
    );
}

#[test]
fn queued_drop_rejects_changed_scene_and_busy_author_transaction() {
    let mut fixture = Fixture::new("SceneStaleDrop", ProjectBrowserViewMode::Tiles);
    let paths = resource_paths(&fixture.app);
    let before = revision(&fixture.app);
    let author_before = author_mark(&fixture.app);
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    open_scene(&mut fixture.app, fixture.second_scene);
    fixture.app.process_frame(dropped, SIZE);
    settle(&mut fixture.app, None);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(author_mark(&fixture.app).cursor, author_before.cursor);
    assert_eq!(
        fixture.app.project_controller.history_state_for_test(),
        author_before.history
    );
    open_scene(&mut fixture.app, fixture.first_scene);
    show_directory(
        &mut fixture.app,
        &fixture.directory,
        ProjectBrowserViewMode::Tiles,
    );
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    settle(&mut fixture.app, None);
    let before_create = author_mark(&fixture.app);
    let writer = fixture.app.project_controller.pause_writer_for_test();
    let created = fixture.app.project_controller.scene_create_entity();
    assert!(created.error_code.is_none(), "{created:?}");
    assert!(fixture.app.project_controller.has_pending_operation());
    fixture.app.apply_project_outcome(created);
    fixture.app.process_frame(dropped, SIZE);
    writer.send(()).unwrap();
    settle(&mut fixture.app, None);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(snapshot.scene.roots.len(), 1);
    assert!(
        snapshot
            .scene
            .entities
            .values()
            .all(|entity| entity.prefab_source.is_none())
    );
    assert_author_advance(&fixture.app, &before_create, 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .history_state_for_test()
            .undo_len,
        before_create.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
}

#[test]
fn read_only_project_pointer_drag_cannot_place_or_move_resources() {
    let mut fixture = Fixture::new("SceneReadOnlyDrop", ProjectBrowserViewMode::List);
    let initialized = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(initialized));
    assert_fully_published(&fixture.app);
    let old_writable_drop = queued_drop(&mut fixture.app, fixture.second_prefab);
    reopen(
        &mut fixture,
        ProjectAccessMode::ReadOnly,
        ProjectBrowserViewMode::List,
    );
    assert!(!fixture.app.project_controller.can_modify_project());
    assert!(
        fixture
            .app
            .project_controller
            .scene_drop_target_id()
            .is_none()
    );
    let before = revision(&fixture.app);
    let author_before = author_mark(&fixture.app);
    let paths = resource_paths(&fixture.app);
    let destination = center(fixture.app.scene_viewport_bounds().unwrap());
    fixture.app.process_frame(old_writable_drop, SIZE);
    settle(&mut fixture.app, None);
    let source = with_browser(&fixture.app, |browser| {
        browser.entry_bounds(&entry(fixture.second_prefab))
    })
    .unwrap();
    let mut input = UiInputCollector::default();
    input.pointer_moved(center(source));
    input.primary_pressed();
    let pressed = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert_no_orbit(&fixture.app, &pressed);
    fixture.app.process_frame(pressed, SIZE);
    input.pointer_moved(destination);
    let moving = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert_no_orbit(&fixture.app, &moving);
    fixture.app.process_frame(moving, SIZE);
    assert!(with_browser(&fixture.app, |browser| browser
        .drag_payload()
        .is_empty()));
    input.primary_released();
    let released = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert_no_orbit(&fixture.app, &released);
    fixture.app.process_frame(released, SIZE);
    settle(&mut fixture.app, None);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(author_mark(&fixture.app), author_before);
    assert_eq!(resource_paths(&fixture.app), paths);
}

#[test]
fn queued_drop_is_rejected_when_scene_preview_fails() {
    let mut fixture = Fixture::new("ScenePreviewDrop", ProjectBrowserViewMode::Tiles);
    let before = revision(&fixture.app);
    let author_before = author_mark(&fixture.app);
    let paths = resource_paths(&fixture.app);
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    fixture
        .app
        .set_scene_preview_error(Some("forced preview failure after pointer release".into()));
    fixture.app.process_frame(dropped, SIZE);
    settle(&mut fixture.app, None);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(author_mark(&fixture.app), author_before);
    assert_eq!(resource_paths(&fixture.app), paths);
    fixture.app.set_scene_preview_error(None);
    settle(&mut fixture.app, None);
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    fixture.app.process_frame(dropped, SIZE);
    settle(&mut fixture.app, None);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .len(),
        1,
        "{}",
        drop_diagnostics(&fixture.app)
    );
    assert_author_advance(&fixture.app, &author_before, 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .history_state_for_test()
            .undo_len,
        author_before.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
}

#[test]
fn maximized_browser_rejects_a_drop_queued_for_the_hidden_scene() {
    let mut fixture = Fixture::new("SceneHiddenDrop", ProjectBrowserViewMode::List);
    let before = revision(&fixture.app);
    let paths = resource_paths(&fixture.app);
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    fixture
        .app
        .handle_browser_action(ProjectBrowserAction::MaximizeRequested { maximized: true });
    assert!(fixture.app.scene_drop_bounds().is_none());
    fixture.app.process_frame(dropped, SIZE);
    settle(&mut fixture.app, None);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(resource_paths(&fixture.app), paths);
}

#[test]
fn navigating_after_scene_layout_reauthorizes_prefab_drop() {
    let mut fixture = Fixture::new("SceneNavigateDrop", ProjectBrowserViewMode::Tiles);
    let before = author_mark(&fixture.app);
    let original_target = fixture.app.scene_drop_configuration.clone();
    assert!(
        original_target.is_some(),
        "establish a rendered Scene target before navigation"
    );
    let root = ProjectBrowserLocation {
        source_id: "project".into(),
        entry_key: fixture
            .app
            .project_controller
            .current_project_id()
            .unwrap()
            .to_string(),
    };
    show_directory(&mut fixture.app, &root, ProjectBrowserViewMode::Tiles);
    show_directory(
        &mut fixture.app,
        &fixture.directory,
        ProjectBrowserViewMode::Tiles,
    );
    assert_eq!(
        fixture.app.scene_drop_configuration, original_target,
        "navigation should preserve the Scene identity and viewport geometry"
    );
    let dropped = queued_drop(&mut fixture.app, fixture.second_prefab);
    fixture.app.process_frame(dropped, SIZE);
    settle(&mut fixture.app, None);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(
        snapshot.scene.roots.len(),
        1,
        "{}",
        drop_diagnostics(&fixture.app)
    );
    assert_eq!(
        snapshot.scene.entities[&snapshot.scene.roots[0]]
            .prefab_source
            .as_ref()
            .unwrap()
            .prefab,
        fixture.second_prefab
    );
    assert_author_advance(&fixture.app, &before, 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .history_state_for_test()
            .undo_len,
        before.history.undo_len + 1
    );
}

#[test]
fn viewport_resize_cancels_old_gesture_and_new_drag_still_places_prefab() {
    let mut fixture = Fixture::new("SceneResizeDrop", ProjectBrowserViewMode::Tiles);
    let before = revision(&fixture.app);
    let author_before = author_mark(&fixture.app);
    let paths = resource_paths(&fixture.app);
    let old_bounds = fixture.app.scene_drop_bounds().unwrap();
    let resized = Vec2::new(SIZE.x + 400., SIZE.y);
    // Release in the overlap: an unchanged old target would incorrectly accept this gesture.
    let destination = center(old_bounds);
    let mut input = begin_drag(&mut fixture.app, fixture.second_prefab);
    input.pointer_moved(destination);
    input.primary_released();
    let released = fixture
        .app
        .update(&input.next_frame_with_delta(None, 0.), resized);
    assert_no_orbit(&fixture.app, &released);
    assert!(
        released
            .actions
            .iter()
            .all(|action| { action.value != UiActionValue::Text("browser_external_drop".into()) }),
        "resizing must cancel the old gesture before its Up is interpreted"
    );
    fixture.app.process_frame(released, resized);
    settle(&mut fixture.app, None);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .roots
            .is_empty()
    );
    assert_eq!(revision(&fixture.app), before);
    assert_eq!(author_mark(&fixture.app), author_before);
    assert_eq!(resource_paths(&fixture.app), paths);
    assert!(with_browser(&fixture.app, |browser| browser
        .drag_payload()
        .is_empty()));

    let stable = fixture.app.update(&eui::UiInputFrame::default(), resized);
    fixture.app.process_frame(stable, resized);
    let mut input = begin_drag_sized(&mut fixture.app, fixture.second_prefab, resized);
    let destination = center(fixture.app.scene_drop_bounds().unwrap());
    let released = release_frame_sized(&mut fixture.app, &mut input, destination, resized);
    assert_eq!(
        released
            .actions
            .iter()
            .filter(|action| {
                action.source == fixture.app.ids.project_browser
                    && action.kind == UiActionKind::Custom
                    && action.value == UiActionValue::Text("browser_external_drop".into())
            })
            .count(),
        1,
        "a new gesture after resize must have a fresh target"
    );
    fixture.app.process_frame(released, resized);
    settle(&mut fixture.app, None);
    let snapshot = fixture.app.project_controller.scene_snapshot().unwrap();
    assert_eq!(
        snapshot.scene.roots.len(),
        1,
        "{}",
        drop_diagnostics(&fixture.app)
    );
    assert_eq!(
        snapshot.scene.entities[&snapshot.scene.roots[0]]
            .prefab_source
            .as_ref()
            .unwrap()
            .prefab,
        fixture.second_prefab
    );
    assert_author_advance(&fixture.app, &author_before, 1);
    assert_eq!(
        fixture
            .app
            .project_controller
            .history_state_for_test()
            .undo_len,
        author_before.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
}
