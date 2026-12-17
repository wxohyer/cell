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

        // Each document import owns a folder. Use the actual browser locations
        // instead of depending on unrelated asset rename and move commands.
        let first_prefab = import_prefab(&mut app, "first.glb");
        let second_prefab = import_prefab(&mut app, "second.glb");
        let directory = prefab_directory(&app, second_prefab);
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
    // Mount and command receipts can still leave a paged catalog read or
    // recovery flush pending when the next setup step needs the directory.
    let settled = |app: &CellEditor| {
        !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_publication()
            && !app.project_controller.document_work_pending_for_test()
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
            "project author delivery did not settle: author={} publication={} mode={:?}",
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.production_authoring_mode(),
        );
        if settled(app) {
            present(app, &eui::UiInputFrame::default());
            if settled(app) {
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
            && !app.project_controller.document_work_pending_for_test()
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

fn import_prefab(app: &mut CellEditor, source: &str) -> db::AssetId {
    let imported = app
        .project_controller
        .scene_import_glb(CUBE_GLB.to_vec(), source.into());
    settle(app, Some(imported));
    app.project_controller.scene_selected_prefab().unwrap()
}

fn prefab_directory(app: &CellEditor, prefab: db::AssetId) -> ProjectBrowserLocation {
    let paths = resource_paths(app);
    let (parent, _) = paths[&prefab].as_str().rsplit_once('/').unwrap();
    ProjectBrowserLocation {
        source_id: "project".into(),
        entry_key: eui_project::entry_key(&cell_project::ProjectEntryRef::Folder {
            path: db::AssetPath::new(parent).unwrap(),
        }),
    }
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
    cursor: cell_project::ProjectEditCursor,
    history: cell_project::ProjectHistoryState,
}

fn author_mark(app: &CellEditor) -> AuthorMark {
    let snapshot = app.project_controller.scene_snapshot().unwrap();
    let (session, _) = app.project_controller.project_settings_source().unwrap();
    let cursor = session.author_cursor().unwrap().unwrap();
    assert_eq!(cursor.seq, snapshot.project_revision.value());
    AuthorMark {
        published: app
            .project_controller
            .document_state_for_test()
            .saved_through,
        document: snapshot.author_revision,
        cursor,
        history: app.project_controller.document_history_for_test(),
    }
}

fn assert_author_advance(app: &CellEditor, before: &AuthorMark, edits: u64) {
    // Undo/Redo restore the scene contents under a new document revision.
    let after = author_mark(app);
    assert_eq!(after.document, before.document + edits);
    assert_eq!(after.cursor.session, before.cursor.session);
    assert_eq!(after.cursor.seq, before.cursor.seq + edits);
    assert_eq!(after.published, before.published);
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
    let state = app.project_controller.document_state_for_test();
    assert_eq!(state.saved_through, state.author);
    assert!(!state.dirty && !state.save_in_flight && !state.publication_uncertain);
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
    begin_browser_entry_drag(app, entry(prefab), size)
}

fn begin_browser_entry_drag(
    app: &mut CellEditor,
    dragged: ProjectBrowserEntryRef,
    size: Vec2,
) -> UiInputCollector {
    let source = with_browser(app, |browser| browser.entry_bounds(&dragged)).unwrap();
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
        vec![dragged]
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
    input.middle_button(true);
    present(app, &input.next_frame_with_delta(None, 0.));
    input.pointer_moved(position + Vec2::new(32., 20.));
    let moved = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    assert!(
        moved.actions.iter().any(|action| matches!(
            ImageViewportAction::from_ui(action, app.scene_ui.viewport),
            Some(ImageViewportAction::Orbit(_))
        )),
        "the next gesture must reach the viewport after Browser release"
    );
    app.process_frame(moved, SIZE);
    input.middle_button(false);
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
    let first_directory = prefab_directory(&fixture.app, fixture.first_prefab);
    show_directory(&mut fixture.app, &first_directory, mode);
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
    show_directory(&mut fixture.app, &fixture.directory, mode);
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
    show_directory(&mut fixture.app, &first_directory, mode);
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
    // Dispatch B after navigating back to A, keeping the original target lease.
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
            .document_history_for_test()
            .undo_len,
        before.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
    let placed = snapshot.scene.clone();
    let placed_history = fixture.app.project_controller.document_history_for_test();
    let placed_author = author_mark(&fixture.app);
    assert_capture_released(&mut fixture.app);
    // Orbit may schedule a disposable Scene read. A real GUI Undo stays disabled until
    // that read drains; waiting must not add any author revision or history record.
    settle(&mut fixture.app, None);
    assert_eq!(author_mark(&fixture.app), placed_author);
    assert_eq!(
        fixture.app.project_controller.document_history_for_test(),
        placed_history
    );
    assert!(fixture.app.project_controller.can_undo());
    let undone = fixture
        .app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut fixture.app, Some(undone));
    let undone_history = fixture.app.project_controller.document_history_for_test();
    assert_eq!(undone_history.undo_len + 1, placed_history.undo_len);
    assert_eq!(undone_history.redo_len, placed_history.redo_len + 1);
    assert_author_advance(&fixture.app, &placed_author, 1);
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
    assert_author_advance(&fixture.app, &undone_author, 1);
    assert_eq!(
        fixture.app.project_controller.document_history_for_test(),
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
fn prefab_drop_on_docked_scene_controls_does_not_create_an_instance() {
    let mut fixture = Fixture::new("SceneToolRegionDrop", ProjectBrowserViewMode::Tiles);
    #[cfg(feature = "memory-authoring-test")]
    fixture
        .app
        .project_controller
        .hold_background_publication_for_test(true);
    settle(&mut fixture.app, None);
    for command in [
        "scene-menu-scene",
        "scene-menu-preview",
        "scene-display-toggle",
    ] {
        fixture.app.handle_scene_command(command);
    }
    let frame = fixture.app.update(&Default::default(), SIZE);
    fixture.app.process_frame(frame, SIZE);
    let ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let before = revision(&fixture.app);
    for id in [ids.scene_menu, ids.preview_tray, ids.display_panel] {
        let bounds = fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap();
        assert!(bounds.width() > 0. && bounds.height() > 0.);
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
        fixture.app.project_controller.document_history_for_test(),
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
            .document_history_for_test()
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
            .document_history_for_test()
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
            .document_history_for_test()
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
            .document_history_for_test()
            .undo_len,
        author_before.history.undo_len + 1
    );
    assert_eq!(resource_paths(&fixture.app), paths);
}

pub(super) fn drag_asset_to_effect(app: &mut CellEditor, asset: db::AssetId, key: &str) {
    // Opening an effect activates the timeline. Reveal the browser before hit testing.
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.panel, |widget| {
            let host = widget
                .as_any_mut()
                .downcast_mut::<eui_components::SideBarHost>()
                .unwrap();
            host.set_active_key("project");
            assert_eq!(host.active_key(), Some("project"));
        });
    app.request_project_browser_focus();
    present(app, &Default::default());
    let directory = prefab_directory(app, asset);
    show_directory(app, &directory, ProjectBrowserViewMode::List);
    let size = SIZE;
    app.refresh_scene_drop_target();
    assert!(
        with_browser(app, |browser| browser.entry_bounds(&entry(asset)))
            .is_some_and(|bounds| bounds.width() > 12. && bounds.height() > 12.),
        "asset {asset} must have a visible tile in {directory:?}"
    );
    let destination = center(
        app.particle_resource_drop_rows()
            .into_iter()
            .find(|row| row.0 == key)
            .expect("visible resource target")
            .2,
    );
    let mut input = begin_drag_sized(app, asset, size);
    let frame = release_frame_sized(app, &mut input, destination, size);
    app.process_frame(frame, size);
}

/// Measure CPU readiness and offscreen GPU preparation separately using one device.
#[test]
#[ignore = "set CELL_FX_QA_GLB to a GLB with a prefab"]
fn engine_editor_switch_latency() {
    use crate::ui::scene_tests::particle_acceptance_tests::{
        fresh_effect_project_with_prefab, pump, save,
    };
    use std::time::{Duration, Instant};
    let (_path, mut app, model, _, effect, prefab) = fresh_effect_project_with_prefab();
    let wait = |app: &mut CellEditor, id| {
        let start = Instant::now();
        let mut frames = 0;
        let mut peak = Duration::ZERO;
        loop {
            let t = Instant::now();
            pump(app);
            peak = peak.max(t.elapsed());
            frames += 1;
            let ready = if id == model {
                app.project_controller.model_preview_data(id).is_some()
                    && app.editor_documents.model_preview_ready(id)
            } else if id == effect {
                app.editor_documents.active_effect()
                    .and_then(|e| e.particle_preview_asset())
                    .is_some_and(|a| a.resources.iter().any(|r| {
                        matches!(&r.source, cell_3d::effects::EffectResourceSource::Asset(x) if x.asset == model)
                    }))
            } else {
                app.project_controller.scene_snapshot().is_some_and(|s| {
                    s.scene_asset == id
                        && s.current_versions.contains_key(&model)
                        && !s.projection.draws.is_empty()
                        && s.projection
                            .draws
                            .iter()
                            .all(|draw| s.draw_resources_are_ready(draw))
                })
            };
            if ready {
                return (frames, peak.as_secs_f64() * 1000.);
            }
            assert!(
                start.elapsed() < Duration::from_secs(90),
                "timeout {id} {:?} {:?}",
                app.project_controller.active_document(),
                app.project_controller.model_preview_error(id)
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    for _ in 0..3 {
        pump(&mut app);
    }
    drag_asset_to_effect(&mut app, model, "view");
    wait(&mut app, effect);
    save(&mut app);
    let scene = create_scene(&mut app);
    save(&mut app);
    open_scene(&mut app, scene);
    eprintln!("ENGINE model={model} prefab={prefab} scene={scene} effect={effect}");
    let target = app.project_controller.scene_drop_target_id().unwrap();
    let outcome = app
        .project_controller
        .scene_drop_resource(&target, entry(prefab));
    settle(&mut app, Some(outcome));
    save(&mut app);
    wait(&mut app, scene);
    const WIDTH: u32 = 1440;
    const HEIGHT: u32 = 1000;
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
    use std::sync::Arc;
    let context = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("adapter {:?}", adapter.get_info().name);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        let ctx = render::RenderContext::new(
            instance,
            device,
            queue,
            None,
            Some(wgpu::SurfaceConfiguration {
                color_space: wgpu::SurfaceColorSpace::Auto,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: FORMAT,
                width: WIDTH,
                height: HEIGHT,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Opaque,
                view_formats: vec![],
            }),
        );
        ctx
    });
    let ctx = &context;
    let mut gpu = render::UiMeshRenderer::new_with_format(ctx, FORMAT);
    gpu.update_viewport(ctx, WIDTH, HEIGHT);
    let mut prepare = |app: &mut CellEditor| {
        let uploads =
            render::core::upload_scheduler::UploadScheduler::shared(ctx.device_resources())
                .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        let mut bytes = 0;
        let mut dynamic = 0;
        let mut prepared_frames = 0usize;
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "Workbench GPU preparation did not settle"
            );
            let mut encoder =
                ctx.device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("CellEditor visual preparation frame"),
                    });
            let mut pins = ctx.device_resources().new_frame().unwrap();
            let mut budget =
                render::core::frame_resources::FrameResourceBudget::new(Default::default());
            app.encode_gpu_frame(&mut eui_winit::UiGpuFrame {
                resources: &mut budget,
                context: ctx,
                encoder: &mut encoder,
                pins: &mut pins,
                images: gpu.external_images_mut(),
                logical_size: SIZE,
                physical_size: (WIDTH, HEIGHT),
                scale_factor: 1.,
            });
            dynamic += budget.stats().dynamic_upload_reserved_bytes;
            uploads.collect_completed();
            let cap = budget.begin_upload_pump().unwrap();
            let report = uploads.pump(cap).unwrap();
            bytes += report.payload_bytes;
            budget
                .finish_upload_pump(
                    report.staging_bytes,
                    report.payload_bytes,
                    report.blocked.is_some(),
                )
                .unwrap();
            ctx.device_resources()
                .submit_tracked(encoder.finish(), pins)
                .unwrap();
            ctx.device()
                .poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(Duration::from_secs(20)),
                })
                .unwrap();
            uploads.collect_completed();
            prepared_frames += 1;
            let demand = app.gpu_frame_demand();
            // The final upload can complete before the first nonempty draw.
            // Do not count that partial frame as a finished switch.
            let rendered = if let Some(doc) = app.editor_documents.active_model_mut() {
                gpu.external_images_mut().get(doc.image()).is_some()
            } else if let Some(doc) = app.editor_documents.active_effect() {
                gpu.external_images_mut().get(doc.image()).is_some()
            } else {
                app.editor_documents.rendered_spatial_mesh_for_test()
            };
            if rendered
                && prepared_frames >= 2
                && !demand.cpu_preparation_pending
                && !demand.budget_deferred
                && uploads.work_status().queued_jobs == 0
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        (prepared_frames, bytes, dynamic)
    };
    let mut pages = [
        ("model", model),
        ("effect", effect),
        ("scene", scene),
        ("prefab", prefab),
    ];
    if std::env::var_os("CELL_SWITCH_REVERSE").is_some() {
        pages.reverse();
    }
    // After the first circuit, each block of three circuits exercises all
    // twelve directed transitions once, including scene -> model and prefab -> effect.
    let mut previous = "cold";
    for round in 0..7 {
        let order = match round % 3 {
            2 => [1, 0, 2, 1],
            0 if round > 0 => [3, 2, 0, 3],
            _ => [0, 1, 2, 3],
        };
        for index in order {
            let (label, id) = pages[index];
            let start = Instant::now();
            let opened = app.project_controller.handle(
                "project",
                ProjectExplorerAction::OpenPinned {
                    key: id.to_string(),
                },
            );
            assert!(opened.error_code.is_none(), "{opened:?}");
            app.apply_project_outcome(opened);
            let open = start.elapsed().as_secs_f64() * 1000.;
            let (frames, peak) = wait(&mut app, id);
            let cpu = start.elapsed().as_secs_f64() * 1000.;
            let (passes, bytes, dynamic) = prepare(&mut app);
            eprintln!(
                "SWITCH {round} {label} {:.2} open={open:.2} peak={peak:.2} frames={frames} cpu={cpu:.2} passes={passes} upload={bytes} dynamic={dynamic} from={previous}",
                start.elapsed().as_secs_f64() * 1000.
            );
            previous = label;
            settle(&mut app, None);
            pump(&mut app);
        }
    }
}

#[test]
fn v3_resource_move_drag_cut_and_saved_reopen() {
    exercise_v3_resource_move(CUBE_GLB.to_vec(), "Cube.glb", true);
}

#[test]
#[ignore = "requires the external R21 GLB; set CELL_V3_MOVE_TEST_ENGINE_GLB"]
fn v3_resource_move_four_stroke_dependency_closure() {
    let path = std::env::var_os("CELL_V3_MOVE_TEST_ENGINE_GLB").unwrap();
    exercise_v3_resource_move(std::fs::read(path).unwrap(), "FourStroke.glb", false);
}

fn exercise_v3_resource_move(bytes: Vec<u8>, source_name: &str, pointer: bool) {
    use crate::ui::blueprint_tests::{app, settle as settle_editor};
    use eui_components::ProjectExplorerItemKind;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Resource Move.cell");
    let selection = || ProjectSelection::NativePath(path.to_str().unwrap().into());
    let mut app = app(&temp);
    let created = app.project_controller.create_project(selection());
    settle_editor(&mut app, Some(created));

    let independent =
        super::blueprint_tests::create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    let child = |app: &CellEditor, parent: &str| {
        app.project_controller
            .model()
            .items
            .iter()
            .find(|item| {
                item.kind == ProjectExplorerItemKind::Folder
                    && item.parent_key.as_deref() == Some(parent)
            })
            .unwrap()
            .clone()
    };
    let root_id = app.project_controller.current_project_id().unwrap();
    let root_key = eui_project::entry_key(&cell_project::ProjectEntryRef::Project { id: root_id });
    let reference = |entry_key: &str| ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: entry_key.into(),
    };
    let location = |entry_key: &str| ProjectBrowserLocation {
        source_id: "project".into(),
        entry_key: entry_key.into(),
    };
    app.handle_explorer_action(
        "project",
        ProjectExplorerAction::CreateFolder {
            parent_key: root_key.clone(),
        },
    );
    settle_editor(&mut app, None);
    let parent = child(&app, &root_key);
    let (_, destination) = app
        .project_controller
        .scene_import_target(&reference(&parent.key))
        .unwrap();
    let imported = app.project_controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(bytes, source_name.into()),
        Some(destination),
    );
    settle_editor(&mut app, Some(imported));
    let prefab = app.project_controller.scene_selected_prefab().unwrap();
    let source_folder = prefab_directory(&app, prefab);
    show_directory(&mut app, &source_folder, ProjectBrowserViewMode::List);
    settle_editor(&mut app, None);
    app.handle_explorer_action(
        "project",
        ProjectExplorerAction::CreateFolder {
            parent_key: source_folder.entry_key.clone(),
        },
    );
    settle_editor(&mut app, None);
    let empty = child(&app, &source_folder.entry_key);
    show_directory(
        &mut app,
        &location(&parent.key),
        ProjectBrowserViewMode::List,
    );
    settle_editor(&mut app, None);

    let before = app.project_controller.current_catalog_for_test().unwrap();
    let model = before
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Model)
        .unwrap();
    let model_id = model.id;
    let import_leaf = before.assets[&prefab]
        .path
        .as_str()
        .rsplit_once('/')
        .unwrap()
        .0
        .rsplit('/')
        .next()
        .unwrap();
    let folder_ref = |path: &str| {
        eui_project::entry_key(&cell_project::ProjectEntryRef::Folder {
            path: db::AssetPath::new(path).unwrap(),
        })
    };
    let moved_key = folder_ref(import_leaf);
    let moved_empty_key = folder_ref(&format!("{import_leaf}/{}", empty.label));
    let cut = reference(&model_id.to_string());

    if pointer {
        let root_point =
            center(with_browser(&app, |view| view.entry_bounds(&reference(&root_key))).unwrap());
        let mut drag =
            begin_browser_entry_drag(&mut app, reference(&source_folder.entry_key), SIZE);
        let release = release_frame(&mut app, &mut drag, root_point);
        assert!(release.actions.iter().any(|action| matches!(&action.value,
            UiActionValue::Text(value) if value == "browser_drop")));
        app.process_frame(release, SIZE);
    } else {
        app.handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::DropEntries {
                keys: vec![source_folder.entry_key.clone()],
                destination_key: root_key.clone(),
                copy: false,
            },
        });
    }
    settle_editor(&mut app, None);
    let check = |app: &CellEditor, model_path: Option<&str>| {
        let got = app.project_controller.current_catalog_for_test().unwrap();
        assert_eq!(got.assets.len(), before.assets.len());
        assert!(
            !before.dependencies.is_empty(),
            "imported model must exercise its companions"
        );
        assert_eq!(
            got.dependencies
                .iter()
                .map(|edge| (
                    edge.source,
                    edge.target,
                    edge.pinned_revision,
                    edge.role.as_str()
                ))
                .collect::<std::collections::BTreeSet<_>>(),
            before
                .dependencies
                .iter()
                .map(|edge| (
                    edge.source,
                    edge.target,
                    edge.pinned_revision,
                    edge.role.as_str()
                ))
                .collect::<std::collections::BTreeSet<_>>(),
        );
        for (id, asset) in &before.assets {
            let moved = &got.assets[id];
            if *id == independent {
                assert_eq!(asset.path, moved.path);
                continue;
            }
            let default_path = asset.path.as_str().split_once('/').unwrap().1;
            let expected = if *id == model_id {
                model_path.unwrap_or(default_path)
            } else {
                default_path
            };
            assert_eq!(moved.path.as_str(), expected);
            assert_eq!(moved.id, asset.id);
            assert_eq!(moved.current_revision, asset.current_revision);
        }
        assert_eq!(child(app, &moved_key).key, moved_empty_key);
        assert!(
            !app.project_controller
                .model()
                .items
                .iter()
                .any(|item| item.key == source_folder.entry_key || item.key == empty.key)
        );
    };
    show_directory(
        &mut app,
        &location(&moved_key),
        ProjectBrowserViewMode::List,
    );
    settle_editor(&mut app, None);
    check(&app, None);

    // Edit a *different*, active document after the folder move. Exercise
    // the real global shortcut, not a direct call to ProjectCommand::Undo.
    super::blueprint_tests::open(&mut app, independent);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(crate::blueprint_actions::BlueprintEditAction {
        context,
        kind: crate::blueprint_actions::BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Float,
            position: Vec2::new(150., 80.),
        },
    });
    settle_editor(&mut app, None);
    let graph = |app: &CellEditor| {
        let port = app.project_controller.application_run_source().unwrap().0;
        let docs = port.document_session().unwrap();
        let doc = docs.current_open_document(independent).unwrap();
        (
            doc.working.encode(),
            docs.document_history(doc.baseline).unwrap(),
        )
    };
    let edited = graph(&app);
    assert!(edited.1.can_undo);
    let focus = |app: &mut CellEditor| {
        app.request_project_browser_focus();
        present(app, &Default::default());
        assert_eq!(
            app.declarative.runtime().scene().focused_widget(),
            Some(with_browser(app, |b| b.asset_view_id()))
        );
    };
    focus(&mut app);
    assert!(
        app.history_command_title(CellEditorCommand::Undo)
            .contains("移动")
    );
    {
        use winit::{event::ElementState, keyboard::KeyCode};
        let mut manager = input::InputManager::new();
        manager
            .apply_config(CellEditorCommandRegistry::new().input_config())
            .unwrap();
        for key in [KeyCode::ControlLeft, KeyCode::KeyZ] {
            manager.handle_input_event(input::InputEvent::keyboard(key, ElementState::Pressed));
        }
        let frame = manager.next_frame_with_delta(0.);
        assert_eq!(
            app.commands.triggered_command(&frame),
            Some(CellEditorCommand::Undo)
        );
        app.process_input(&frame, SIZE);
        present(&mut app, frame.ui());
    }
    settle_editor(&mut app, None);
    assert_eq!(graph(&app), edited);
    assert_eq!(
        app.project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets[&model_id]
            .path,
        model.path
    );
    assert_eq!(child(&app, &source_folder.entry_key).key, empty.key);
    focus(&mut app);
    assert!(app.execute_command_id(CellEditorCommand::Redo.id()));
    settle_editor(&mut app, None);
    check(&app, None);
    assert_eq!(graph(&app), edited);

    // Drop the complete dependency closure, including its explicit empty
    // child. Close and reopen between save and restore to exclude RAM history.
    let save = app.project_controller.save_project();
    settle_editor(&mut app, Some(save));
    app.handle_explorer_action(
        "project",
        ProjectExplorerAction::DeleteConfirmed {
            key: moved_key.clone(),
        },
    );
    settle_editor(&mut app, None);
    assert!(
        !app.project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets
            .contains_key(&model_id)
    );
    let save = app.project_controller.save_project();
    settle_editor(&mut app, Some(save));
    let close = app.project_controller.close_project();
    settle_editor(&mut app, Some(close));
    let reopen = app.project_controller.open_project(selection());
    settle_editor(&mut app, Some(reopen));
    assert!(
        app.project_controller
            .resource_history()
            .unwrap()
            .undo
            .is_none()
    );
    let batches = app.trash_native_items();
    assert_eq!(batches.len(), 1);
    let restore = &batches[0].children.as_ref().unwrap()[0].command;
    assert!(app.execute_command_id(restore));
    settle_editor(&mut app, None);
    let save = app.project_controller.save_project();
    settle_editor(&mut app, Some(save));
    show_directory(
        &mut app,
        &location(&moved_key),
        ProjectBrowserViewMode::List,
    );
    settle_editor(&mut app, None);
    check(&app, None);
    let cut_outcome = app.project_controller.copy_entries(vec![cut], true);
    assert!(cut_outcome.error_code.is_none(), "{cut_outcome:?}");
    let paste = app
        .project_controller
        .paste_entries(Some(&reference(&parent.key)));
    settle_editor(&mut app, Some(paste));
    let model_leaf = model.path.as_str().rsplit('/').next().unwrap();
    let pasted_path = format!("{}/{model_leaf}", parent.label);
    check(&app, Some(&pasted_path));

    let saved = app.project_controller.save_project();
    settle_editor(&mut app, Some(saved));
    let closed = app.project_controller.close_project();
    settle_editor(&mut app, Some(closed));
    let reopened = app.project_controller.open_project(selection());
    settle_editor(&mut app, Some(reopened));
    show_directory(
        &mut app,
        &location(&moved_key),
        ProjectBrowserViewMode::List,
    );
    settle_editor(&mut app, None);
    check(&app, Some(&pasted_path));
}

#[test]
fn v3_resource_copy_only_remaps_selected_ids_and_reuses_shared_dependencies() {
    use crate::ui::blueprint_tests::{app, settle as settle_editor};
    let temp = tempfile::tempdir().unwrap();
    let mut editor = app(&temp);
    let file = temp.path().join("Resource Copy.cell");
    let created = editor
        .project_controller
        .create_project(ProjectSelection::NativePath(file.to_str().unwrap().into()));
    settle_editor(&mut editor, Some(created));
    let imported = editor
        .project_controller
        .scene_import_glb(CUBE_GLB.to_vec(), "Cube.glb".into());
    settle_editor(&mut editor, Some(imported));
    let prefab = editor.project_controller.scene_selected_prefab().unwrap();
    let save = editor.project_controller.save_project();
    settle_editor(&mut editor, Some(save));
    let before = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    // The browser's projected dependency index covers import outputs,
    // not the asset slots stored in the actual prefab document.
    let linked = |app: &CellEditor, asset| {
        let port = app.project_controller.workbench_layout_source().unwrap();
        let docs = port.document_session().unwrap();
        let context = cell_storage::OperationContext::default();
        let request = cell_project::ProjectAuthorDocumentRequest {
            project: docs.manifest().project_id,
            asset,
            expected_project_revision: docs.current_revision().unwrap(),
            max_bytes: 32 << 20,
        };
        let mut refs = pollster::block_on(cell_project::retry_immutable_session_read(
            &context,
            "read prefab copy references",
            || docs.read_execution_document(request.clone(), None, context.clone()),
        ))
        .unwrap()
        .references;
        refs.sort_by_key(|r| (r.asset, r.pinned_revision));
        refs
    };
    let shared = linked(&editor, prefab);
    assert!(!shared.is_empty(), "fixture must reference companion assets");
    assert!(shared.iter().all(|r| before.assets.contains_key(&r.asset)));
    let clip = editor
        .project_controller
        .copy_entries(vec![entry(prefab)], false);
    assert!(clip.error_code.is_none(), "{clip:?}");
    let paste = editor.project_controller.paste_entries(None);
    settle_editor(&mut editor, Some(paste));
    let after = editor
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    assert_eq!(after.assets.len(), before.assets.len() + 1);
    let copy = *after
        .assets
        .keys()
        .find(|id| !before.assets.contains_key(*id))
        .unwrap();
    assert_eq!(linked(&editor, prefab), shared);
    assert_eq!(linked(&editor, copy), shared);
    assert!(
        editor
            .project_controller
            .resource_history()
            .unwrap()
            .undo
            .unwrap()
            .contains("复制")
    );
    let undo = editor
        .project_controller
        .execute_resource_action(cell_project::ProjectCommand::Undo, "撤销复制".into());
    settle_editor(&mut editor, Some(undo));
    assert_eq!(
        editor
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets,
        before.assets
    );
    let redo = editor
        .project_controller
        .execute_resource_action(cell_project::ProjectCommand::Redo, "重做复制".into());
    settle_editor(&mut editor, Some(redo));
    assert_eq!(
        editor
            .project_controller
            .current_catalog_for_test()
            .unwrap()
            .assets,
        after.assets
    );
    assert_eq!(linked(&editor, copy), shared);
}
