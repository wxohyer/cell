//! Document tabs exercise real project sessions rather than a parallel tab model.
use super::*;
use crate::{
    command::ProjectSelection, editor_registry::EditorKind,
    project_controller::ProjectAssetTemplate,
};
use eui::{TabView, UiAction, Widget, WidgetSurface};
use eui_winit::PlatformKind;

const SIZE: Vec2 = Vec2::new(1200., 800.);

#[path = "material_preview_tests.rs"]
mod material_preview;
#[path = "model_preview_tests.rs"]
mod model_preview;

struct Fixture {
    app: CellEditor,
    temporary: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        Self::with_create(
            ProjectController::create_project,
            [
                ProjectAssetTemplate::Scene,
                ProjectAssetTemplate::Ui,
                ProjectAssetTemplate::Blueprint,
            ],
        )
    }

    // Project-wide resource edits have a distinct history from v3 documents.
    #[cfg(feature = "memory-authoring-test")]
    fn resource_session() -> Self {
        Self::with_create(
            ProjectController::create_session_project_for_test,
            [ProjectAssetTemplate::Scene],
        )
    }

    fn with_create(
        create: fn(&mut ProjectController, ProjectSelection) -> ProjectControllerOutcome,
        templates: impl IntoIterator<Item = ProjectAssetTemplate>,
    ) -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_isolated_user_state_provider_for_test(temporary.path().join("user-state"));
        let outcome = create(
            &mut app.project_controller,
            ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("documents.cell")
                    .to_string_lossy()
                    .into_owned(),
            ),
        );
        settle(&mut app, Some(outcome));
        for template in templates {
            let outcome = app.project_controller.create_asset(None, template);
            settle(&mut app, Some(outcome));
        }
        Self { app, temporary }
    }
    fn document(&self, kind: EditorKind) -> (db::AssetId, String) {
        self.app
            .project_controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, k)| *k == kind)
            .map(|(id, title, _)| (id, title))
            .unwrap()
    }
    fn select(&mut self, kind: EditorKind) {
        let (id, _) = self.document(kind);
        self.app
            .handle_browser_action(ProjectBrowserAction::Explorer {
                source_id: "project".into(),
                action: ProjectExplorerAction::Select {
                    key: id.to_string(),
                },
            });
        settle(&mut self.app, None);
    }
}
fn settle(app: &mut CellEditor, initial: Option<ProjectControllerOutcome>) {
    if let Some(outcome) = initial {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while app.project_controller.has_pending_operation()
        || app.project_controller.has_pending_publication()
        || app.project_controller.has_pending_author_operation()
        || app.project_controller.document_work_pending_for_test()
    {
        if let Some(outcome) = app.project_controller.poll_async_without_publication() {
            // ProjectOpened may expose transient Busy while the existing authoring
            // activation retry drains a retained reader. Consume that receipt and
            // keep polling; never resubmit the project creation or edit command.
            let activation_pending = outcome.error_code
                == Some(
                    crate::project_controller::ProjectControllerErrorCode::Session(
                        cell_project::ProjectSessionErrorCode::Busy,
                    ),
                )
                && app.project_controller.has_pending_author_operation();
            assert!(
                outcome.error_code.is_none() || activation_pending,
                "{outcome:?}"
            );
            app.apply_project_outcome(outcome);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "tab fixture did not settle: author={} publication={} author_read={}",
            app.project_controller.has_pending_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.has_pending_author_operation(),
        );
        std::thread::yield_now();
    }
}
fn headers(app: &CellEditor) -> Vec<(String, String, String)> {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let grid = widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let mut result = Vec::new();
            grid.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<TabView>() {
                    result.extend(tabs.pages().iter().map(|page| {
                        (
                            page.key().unwrap().to_owned(),
                            page.title().to_owned(),
                            page.icon().unwrap().as_str().to_owned(),
                        )
                    }));
                }
            });
            result
        })
        .unwrap()
}

#[test]
fn scene_templates_follow_theme_across_open_tabs_without_changing_widget_ids() {
    let mut fixture = Fixture::new();
    fixture.select(EditorKind::Scene);
    let first_asset = fixture.document(EditorKind::Scene).0;
    let first = fixture.app.editor_documents.active_scene_ids().unwrap();
    let outcome = fixture
        .app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(&mut fixture.app, Some(outcome));
    let second_asset = fixture
        .app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, kind)| *kind == EditorKind::Scene && *id != first_asset)
        .unwrap()
        .0;
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let outcome = fixture
        .app
        .project_controller
        .open_document(project, second_asset);
    settle(&mut fixture.app, Some(outcome));
    let second = fixture.app.editor_documents.active_scene_ids().unwrap();
    assert_ne!(first.view_menu, second.view_menu);

    fixture.app.set_theme(eui::Theme::light()).unwrap();
    assert_eq!(
        fixture
            .app
            .editor_documents
            .active_scene_ids()
            .unwrap()
            .view_menu,
        second.view_menu
    );
    for id in [first.time_label, second.time_label] {
        assert_eq!(
            fixture
                .app
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Label>()
                        .unwrap()
                        .style()
                        .text_color
                }),
            Some(eui::Theme::light().palette.text)
        );
    }
    assert_eq!(
        fixture.app.editor_documents.command_for(&UiAction::new(
            second.import_button,
            UiActionKind::Activated
        )),
        Some((second_asset, "scene-import"))
    );
}
fn hierarchy(app: &CellEditor) -> String {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.ids.primary_side_bar, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::SideBarHost>()
                .unwrap()
                .active_key()
                .unwrap()
                .to_owned()
        })
        .unwrap()
}
fn tab_action(app: &mut CellEditor, key: String, kind: UiActionKind) {
    let mut frame = app.update(&eui::UiInputFrame::default(), SIZE);
    // A frame can schedule source reads or rebuild TabViews. Consume those receipts
    // before capturing the exact current widget that owns this synthetic input.
    settle(app, None);
    let closing = kind == UiActionKind::CloseRequested;
    let before_headers = closing.then(|| headers(app));
    let source = tab_source(app, &key).unwrap_or(app.editor_documents.tabs);
    let requested_key = key.clone();
    let action = UiAction::new(source, kind).with_value(UiActionValue::Selection {
        index: 0,
        key: Some(UiSelectionKey::Text(key)),
    });
    frame.actions = vec![action];
    app.process_frame(frame, SIZE);
    settle(app, None);
    if closing {
        eprintln!(
            "tab CloseRequested source={source:?} key={requested_key:?} before={before_headers:?} after={:?} active={:?} author={} publication={} scene_error={:?}",
            headers(app),
            app.project_controller.active_document(),
            app.project_controller.has_pending_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.scene_error(),
        );
    }
}

#[test]
fn project_single_selection_opens_named_icon_tabs_and_switches_hierarchy() {
    let mut fixture = Fixture::new();
    for (kind, icon) in [
        (EditorKind::Scene, cell_icons::builtin::resources::SCENE_3D),
        (EditorKind::Ui, cell_icons::builtin::resources::UI_SCENE),
        (
            EditorKind::Blueprint,
            cell_icons::builtin::resources::BLUEPRINT_SCENE,
        ),
    ] {
        fixture.select(kind);
        let (asset, name) = fixture.document(kind);
        assert_eq!(
            fixture.app.project_controller.active_document(),
            Some((asset, kind))
        );
        assert_eq!(hierarchy(&fixture.app), CellEditor::hierarchy_key(kind));
        let key = format!(
            "{}/{asset}",
            fixture.app.project_controller.current_project_id().unwrap()
        );
        assert!(headers(&fixture.app).contains(&(key.clone(), name, icon.as_str().to_owned())));
        let count = headers(&fixture.app).len();
        fixture.select(kind);
        assert_eq!(
            headers(&fixture.app).len(),
            count,
            "same resource must not duplicate its tab"
        );
    }
    assert_eq!(headers(&fixture.app).len(), 3);
    for kind in [EditorKind::Scene, EditorKind::Ui, EditorKind::Blueprint] {
        let (asset, _) = fixture.document(kind);
        let key = format!(
            "{}/{asset}",
            fixture.app.project_controller.current_project_id().unwrap()
        );
        tab_action(&mut fixture.app, key, UiActionKind::SelectionChanged);
        assert_eq!(
            fixture.app.project_controller.active_document(),
            Some((asset, kind))
        );
        assert_eq!(hierarchy(&fixture.app), CellEditor::hierarchy_key(kind));
    }
}

#[test]
fn imported_png_opens_a_real_image_preview_tab() {
    let mut fixture = Fixture::new();
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let outcome = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "checker.png".into(),
                bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
            }],
        },
    );
    settle(&mut fixture.app, Some(outcome));
    let asset = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Image)
        .unwrap()
        .id;
    image_show_browser_root(&mut fixture.app);
    image_double_click_asset(&mut fixture.app, asset);
    image_wait_preview(&mut fixture.app, asset);
    let key = format!("{project}/{asset}");
    assert!(
        headers(&fixture.app).contains(&(
            key.clone(),
            "checker.png".into(),
            cell_icons::builtin::resources::PROJECT_IDENTITY_THUMBNAIL
                .as_str()
                .into(),
        ))
    );
    let root = content_id(&fixture.app, &key);
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(root, |widget| widget
                .as_any()
                .downcast_ref::<eui_components::ViewportTools>()
                .is_some())
            .unwrap()
    );
    image_click_tool(&mut fixture.app, &key, "原始尺寸");
    let before = image_canvas_state(&fixture.app, &key).zoom();
    image_click_tool(&mut fixture.app, &key, "放大");
    assert!(image_canvas_state(&fixture.app, &key).zoom() > before);
    image_click_tool(&mut fixture.app, &key, "原始尺寸");
    assert_eq!(image_canvas_state(&fixture.app, &key).zoom(), 1.0);
}

#[test]
fn close_active_scene_chooses_neighbor_and_reopen_preserves_confirmed_draft() {
    let mut fixture = Fixture::new();
    fixture.select(EditorKind::Ui);
    fixture.select(EditorKind::Scene);
    let outcome = fixture.app.project_controller.scene_create_entity();
    settle(&mut fixture.app, Some(outcome));
    let entity = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let outcome = fixture
        .app
        .project_controller
        .scene_set_translation([7., 8., 9.]);
    settle(&mut fixture.app, Some(outcome));
    let (asset, _) = fixture.document(EditorKind::Scene);
    let neighbor = fixture.document(EditorKind::Ui).0;
    let source = fixture.app.project_controller.automation_session().unwrap();
    let confirmed_cursor = source.author_cursor().unwrap();
    let confirmed_revision = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    let key = format!(
        "{}/{asset}",
        fixture.app.project_controller.current_project_id().unwrap()
    );
    tab_action(&mut fixture.app, key, UiActionKind::CloseRequested);
    assert_eq!(
        headers(&fixture.app).len(),
        1,
        "Close must remove only the Scene tab: headers={:?} active={:?}",
        headers(&fixture.app),
        fixture.app.project_controller.active_document(),
    );
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((neighbor, EditorKind::Ui))
    );
    assert_eq!(source.author_cursor().unwrap(), confirmed_cursor);
    assert_eq!(
        fixture.app.project_controller.active_document().unwrap().1,
        EditorKind::Ui
    );
    assert_eq!(hierarchy(&fixture.app), "ui-hierarchy-view");
    fixture.select(EditorKind::Scene);
    assert_eq!(headers(&fixture.app).len(), 2);
    assert_eq!(source.author_cursor().unwrap(), confirmed_cursor);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        confirmed_revision
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .unwrap()
            .translation,
        [7., 8., 9.]
    );
}

#[test]
fn hierarchy_menus_are_independent_and_old_project_tab_actions_are_rejected() {
    let mut fixture = Fixture::new();
    fixture.select(EditorKind::Scene);
    let active = fixture.app.project_controller.active_document();
    for (command, expected) in [
        ("view.scene-hierarchy", "scene-hierarchy-view"),
        ("view.model-hierarchy", "model-hierarchy-view"),
        ("view.ui-hierarchy", "ui-hierarchy-view"),
        ("view.blueprint-hierarchy", "blueprint-hierarchy-view"),
    ] {
        assert!(fixture.app.execute_command_id(command));
        assert_eq!(hierarchy(&fixture.app), expected);
        assert_eq!(
            fixture.app.project_controller.active_document(),
            active,
            "View commands only reveal their tool view"
        );
    }
    let old_key = headers(&fixture.app)[0].0.clone();
    // Resource creation leaves accepted changes that must be saved before switching projects.
    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    let outcome = fixture
        .app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            fixture
                .temporary
                .path()
                .join("replacement.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut fixture.app, Some(outcome));
    assert!(headers(&fixture.app).is_empty());
    let outcome = fixture
        .app
        .project_controller
        .create_asset(None, ProjectAssetTemplate::Scene);
    settle(&mut fixture.app, Some(outcome));
    fixture.select(EditorKind::Scene);
    let new_active = fixture.app.project_controller.active_document();
    let new_headers = headers(&fixture.app);
    for kind in [UiActionKind::SelectionChanged, UiActionKind::CloseRequested] {
        tab_action(&mut fixture.app, old_key.clone(), kind);
        assert_eq!(fixture.app.project_controller.active_document(), new_active);
        assert_eq!(headers(&fixture.app), new_headers);
    }
}

fn tab_source(app: &CellEditor, key: &str) -> Option<eui::WidgetId> {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let mut source = None;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<TabView>()
                    && tabs.pages().iter().any(|p| p.key() == Some(key))
                {
                    source = Some(child.id());
                }
            });
            source
        })
        .flatten()
}
fn content_id(app: &CellEditor, key: &str) -> eui::WidgetId {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let mut content = None;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<TabView>()
                    && let Some(page) = tabs.pages().iter().find(|p| p.key() == Some(key))
                {
                    content = Some(page.content().id());
                }
            });
            content.unwrap()
        })
        .unwrap()
}
fn open_asset(app: &mut CellEditor, asset: db::AssetId) -> String {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: ProjectExplorerAction::Select {
            key: asset.to_string(),
        },
    });
    settle(app, None);
    format!(
        "{}/{asset}",
        app.project_controller.current_project_id().unwrap()
    )
}
fn second_asset(
    app: &mut CellEditor,
    template: ProjectAssetTemplate,
    first: db::AssetId,
    kind: EditorKind,
) -> db::AssetId {
    let outcome = app.project_controller.create_asset(None, template);
    settle(app, Some(outcome));
    app.project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, k)| *id != first && *k == kind)
        .unwrap()
        .0
}
fn split_and_move(app: &mut CellEditor, key: &str) {
    app.declarative.runtime_mut().scene_mut().with_widget_mut(
        app.editor_documents.tabs,
        |widget| {
            let grid = widget
                .as_any_mut()
                .downcast_mut::<eui_components::WorkbenchViewGrid>()
                .unwrap();
            let source = grid
                .snapshot()
                .groups
                .iter()
                .find(|g| g.view_order.contains(&key.to_owned()))
                .unwrap()
                .key
                .clone();
            assert!(grid.split_group(
                &source,
                "right",
                eui_components::ViewDropDirection::Right,
                0.5
            ));
            assert!(grid.move_view(key, "right", 0));
        },
    );
    let mut frame = app.update(&eui::UiInputFrame::default(), SIZE);
    frame.actions = vec![
        UiAction::new(app.editor_documents.tabs, UiActionKind::Moved)
            .with_value(UiActionValue::Text("right".into())),
    ];
    app.process_frame(frame, SIZE);
    settle(app, None);
    let state = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap()
                .snapshot()
        })
        .unwrap();
    assert_eq!(state.groups.len(), 2);
    assert_eq!(state.active_group.as_deref(), Some("right"));
    assert_eq!(
        state
            .groups
            .iter()
            .find(|g| g.key == "right")
            .unwrap()
            .active_view
            .as_deref(),
        Some(key)
    );
}
fn assert_content_target(app: &CellEditor, key: &str, asset: db::AssetId) {
    let root = content_id(app, key);
    let point = app
        .declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| {
            let bounds = widget.bounds();
            assert!(bounds.width() > 0. && bounds.height() > 0.);
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    assert_eq!(
        app.editor_documents.document_at(&app.declarative, point),
        Some((app.project_controller.current_project_id().unwrap(), asset))
    );
}
#[test]
fn scene_split_preserves_distinct_viewports_documents_and_content_identity() {
    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Scene).0;
    let first_key = open_asset(&mut fixture.app, first);
    let outcome = fixture.app.project_controller.scene_create_entity();
    settle(&mut fixture.app, Some(outcome));
    let entity = fixture
        .app
        .project_controller
        .scene_selected_entity()
        .unwrap();
    let first_root = content_id(&fixture.app, &first_key);
    let first_viewport = fixture
        .app
        .editor_documents
        .active_scene_viewport()
        .unwrap();
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Scene,
        first,
        EditorKind::Scene,
    );
    let second_key = open_asset(&mut fixture.app, second);
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .is_none()
    );
    let second_root = content_id(&fixture.app, &second_key);
    let second_viewport = fixture
        .app
        .editor_documents
        .active_scene_viewport()
        .unwrap();
    assert_ne!(first_root, second_root);
    assert_ne!(first_viewport, second_viewport);
    let image = |id| {
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::ImageViewport>()
                    .unwrap()
                    .image_id()
            })
            .unwrap()
    };
    assert_ne!(image(first_viewport), image(second_viewport));
    split_and_move(&mut fixture.app, &second_key);
    assert_content_target(&fixture.app, &first_key, first);
    assert_content_target(&fixture.app, &second_key, second);
    assert_eq!(content_id(&fixture.app, &first_key), first_root);
    assert_eq!(content_id(&fixture.app, &second_key), second_root);
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((second, EditorKind::Scene))
    );
    tab_action(
        &mut fixture.app,
        first_key.clone(),
        UiActionKind::SelectionChanged,
    );
    assert!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(entity)
            .is_some()
    );
    assert_eq!(
        fixture.app.editor_documents.active_scene_viewport(),
        Some(first_viewport)
    );
    tab_action(&mut fixture.app, first_key, UiActionKind::CloseRequested);
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((second, EditorKind::Scene))
    );
    assert_eq!(content_id(&fixture.app, &second_key), second_root);
}
#[test]
fn ui_split_retains_independent_author_state_across_activation() {
    fn open_ui(app: &mut CellEditor, asset: db::AssetId) -> String {
        let key = open_asset(app, asset);
        // The fullscreen preview acquires geometry on its first non-empty layout slot.
        let frame = app.update(&Default::default(), SIZE);
        app.process_frame(frame, SIZE);
        settle(app, None);
        key
    }

    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Ui).0;
    // Asset creation changes the catalog. Complete setup before measuring
    // whether switching between two unchanged documents reuses their views.
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Ui,
        first,
        EditorKind::Ui,
    );
    let first_key = open_ui(&mut fixture.app, first);
    let first_root = content_id(&fixture.app, &first_key);
    let first_views = fixture.app.editor_documents.active_ui_views().unwrap();
    let first_generation = first_views.geometry_generation().unwrap();
    let second_key = open_ui(&mut fixture.app, second);
    let second_root = content_id(&fixture.app, &second_key);
    let second_views = fixture.app.editor_documents.active_ui_views().unwrap();
    assert_ne!(first_root, second_root);
    assert_ne!(
        first_generation,
        second_views.geometry_generation().unwrap()
    );
    assert_eq!(
        first_views.geometry_generation(),
        Some(first_generation),
        "opening another UI must not replace the first canvas document"
    );
    split_and_move(&mut fixture.app, &second_key);
    assert_content_target(&fixture.app, &first_key, first);
    assert_content_target(&fixture.app, &second_key, second);
    assert_eq!(content_id(&fixture.app, &first_key), first_root);
    assert_eq!(content_id(&fixture.app, &second_key), second_root);
    tab_action(
        &mut fixture.app,
        first_key.clone(),
        UiActionKind::SelectionChanged,
    );
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((first, EditorKind::Ui))
    );
    assert_eq!(
        fixture
            .app
            .editor_documents
            .active_ui_views()
            .unwrap()
            .geometry_generation(),
        first_views.geometry_generation()
    );
    assert_ne!(
        first_views.geometry_generation(),
        second_views.geometry_generation()
    );
    assert!(
        first_generation.same_instance(first_views.geometry_generation().unwrap()),
        "returning to an unchanged UI document must retain its preview instance"
    );
    tab_action(&mut fixture.app, first_key, UiActionKind::CloseRequested);
    assert!(
        first_views.geometry_generation().is_none(),
        "closing the document must release the preview even through retained sidebar handles"
    );
}

#[test]
fn ui_author_receipt_is_installed_once_before_sidebar_refresh() {
    let mut fixture = Fixture::new();
    let baseline = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(baseline));
    fixture.select(EditorKind::Ui);
    let root = fixture
        .app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let selection = fixture.app.project_controller.ui_select_node(root);
    settle(&mut fixture.app, Some(selection));
    let frame = fixture.app.update(&Default::default(), SIZE);
    fixture.app.process_frame(frame, SIZE);
    let views = fixture.app.editor_documents.active_ui_views().unwrap();
    let before = views.inspector_snapshot().unwrap().revision;
    let edit = fixture.app.project_controller.ui_set_property(
        "name",
        cell_semantics::SemanticValue::Text("Single install".into()),
    );
    assert!(edit.error_code.is_none());
    let results = crate::project_controller::tests::drain_scene_tasks(
        &mut fixture.app.project_controller,
        edit,
    );
    assert!(
        results.iter().all(|receipt| receipt.error_code.is_none()),
        "{results:?}"
    );
    fixture.app.editor_documents.sync(
        &mut fixture.app.declarative,
        &mut fixture.app.project_controller,
        false,
    );
    let installed = views.geometry_generation().unwrap();
    // Local property patches can reuse the preview instance. Verify installation
    // against the accepted revision before triggering the global refresh.
    let accepted = fixture
        .app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document_revision;
    assert_eq!(accepted, before + 1);
    assert_eq!(views.inspector_snapshot().unwrap().revision, accepted);
    fixture.app.refresh_scene_ui();
    assert!(
        installed.same_instance(views.geometry_generation().unwrap()),
        "the global sidebar refresh must not install the same author body again"
    );
    let saved = fixture.app.project_controller.ui_save();
    settle(&mut fixture.app, Some(saved));
    assert_eq!(
        fixture
            .app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes[&root]
            .name,
        "Single install"
    );
}

#[test]
fn scene_navigation_split_routes_to_owner_and_never_changes_author_revision() {
    use eui_components::{NavigationAxis as A, ViewNavigation, ViewNavigationModel};
    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Scene).0;
    let first_key = open_asset(&mut fixture.app, first);
    let first_ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let first_revision = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Scene,
        first,
        EditorKind::Scene,
    );
    let second_key = open_asset(&mut fixture.app, second);
    let second_ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    split_and_move(&mut fixture.app, &second_key);
    let second_revision = fixture
        .app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    let model = |app: &CellEditor, id| -> ViewNavigationModel {
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any().downcast_ref::<ViewNavigation>().unwrap().model()
            })
            .unwrap()
    };
    let click = |app: &mut CellEditor, id, axis: Option<A>| {
        let button = app
            .declarative
            .runtime()
            .scene()
            .with_widget(id, |w| {
                let nav = w.as_any().downcast_ref::<ViewNavigation>().unwrap();
                axis.map(|axis| nav.axis_button_id(axis))
                    .unwrap_or_else(|| nav.projection_button_id())
            })
            .unwrap();
        let mut frame = app.update(&eui::UiInputFrame::default(), SIZE);
        frame.actions = vec![UiAction::new(button, UiActionKind::Activated)];
        app.process_frame(frame, SIZE);
    };
    for ids in [first_ids, second_ids] {
        scene_editor_frontend::scene_document_view::SceneDocumentView::layout_command(
            ids,
            &mut fixture.app.declarative,
            "scene-axis-toggle",
        );
    }
    let second_initial = model(&fixture.app, second_ids.navigation);
    click(&mut fixture.app, first_ids.navigation, Some(A::PositiveY));
    assert_eq!(
        model(&fixture.app, first_ids.navigation).selected,
        Some(A::PositiveY)
    );
    assert!(model(&fixture.app, first_ids.navigation).orthographic);
    assert_eq!(model(&fixture.app, second_ids.navigation), second_initial);
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((second, EditorKind::Scene))
    );
    click(&mut fixture.app, first_ids.navigation, Some(A::PositiveY));
    assert_eq!(
        model(&fixture.app, first_ids.navigation).selected,
        Some(A::NegativeY)
    );
    click(&mut fixture.app, second_ids.navigation, Some(A::PositiveX));
    click(&mut fixture.app, second_ids.navigation, None);
    assert!(!model(&fixture.app, second_ids.navigation).orthographic);
    assert!(model(&fixture.app, first_ids.navigation).orthographic);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        second_revision
    );
    let mut frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
    frame.actions = vec![
        eui_components::ImageViewportAction::PrimaryDrag(Vec2::new(12., 3.))
            .to_ui(first_ids.viewport),
    ];
    fixture.app.process_frame(frame, SIZE);
    let rotated = model(&fixture.app, first_ids.navigation);
    assert!(!rotated.orthographic);
    assert_eq!(rotated.selected, None);
    tab_action(&mut fixture.app, first_key, UiActionKind::SelectionChanged);
    assert_eq!(
        fixture
            .app
            .project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        first_revision
    );
    assert_eq!(model(&fixture.app, first_ids.navigation), rotated);
    assert_eq!(
        model(&fixture.app, second_ids.navigation).selected,
        Some(A::PositiveX)
    );
}

fn image_present(app: &mut CellEditor, input: &eui::UiInputFrame) {
    let frame = app.update(input, SIZE);
    app.process_frame(frame, SIZE);
}

fn image_show_browser_root(app: &mut CellEditor) {
    let project = app.project_controller.current_project_id().unwrap();
    app.declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(app.ids.project_browser, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            browser.navigate_to(eui_components::ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: project.to_string(),
            });
            browser.set_source_tree_visible(true);
            browser.set_asset_view_visible(true);
            browser.set_view_mode(eui_components::ProjectBrowserViewMode::Tiles);
        });
    app.persist_browser_state();
    image_present(app, &eui::UiInputFrame::default());
    image_present(app, &eui::UiInputFrame::default());
}

fn image_click_point(app: &mut CellEditor, point: Vec2) {
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    image_present(app, &input.next_frame_with_delta(None, 0.0));
    input.primary_released();
    image_present(app, &input.next_frame_with_delta(None, 0.0));
    settle(app, None);
}

fn image_click_asset(app: &mut CellEditor, asset: db::AssetId) {
    let point = image_asset_point(app, asset);
    image_click_point(app, point);
}

fn image_double_click_asset(app: &mut CellEditor, asset: db::AssetId) {
    let point = image_asset_point(app, asset);
    let mut input = input::UiInputCollector::default();
    input.pointer_moved(point);
    input.primary_pressed();
    input.primary_released();
    input.primary_pressed();
    input.primary_released();
    // Keep both clicks in one ordered input frame. A complete debug workbench redraw
    // between the clicks can exceed the real 400 ms threshold under parallel testing.
    image_present(app, &input.next_frame_with_delta(None, 0.0));
    settle(app, None);
}

fn image_asset_point(app: &mut CellEditor, asset: db::AssetId) -> Vec2 {
    let entry = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: asset.to_string(),
    };
    let visible_bounds = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .entry_bounds(&entry)
            })
            .flatten()
    };
    let scroll = |app: &mut CellEditor, delta: f32| {
        let (browser_bounds, asset_view, before) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
                (
                    browser.bounds(),
                    browser.asset_view_id(),
                    browser.snapshot().asset_scroll_offset[1],
                )
            })
            .unwrap();
        let asset_bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(asset_view, |widget| widget.bounds())
            .unwrap();
        let point = Vec2::new(
            (asset_bounds.min.x + asset_bounds.max.x) * 0.5,
            browser_bounds.max.y - 16.0,
        );
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(point);
        input.scroll(Vec2::new(0.0, delta));
        image_present(app, &input.next_frame_with_delta(None, 0.0));
        let after = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.project_browser, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .snapshot()
                    .asset_scroll_offset[1]
            })
            .unwrap();
        (after - before).abs() > 0.01
    };
    if visible_bounds(app).is_none() {
        // The real root has six folders before assets. Scroll the actual Asset View;
        // its overscan interest list deliberately includes rows that cannot yet be clicked.
        scroll(app, -10_000.0);
        for _ in 0..16 {
            if visible_bounds(app).is_some() || !scroll(app, 160.0) {
                break;
            }
        }
    }
    let bounds = visible_bounds(app).unwrap_or_else(|| {
        let state = app.declarative.runtime().scene().with_widget(app.ids.project_browser, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            (browser.bounds(), browser.snapshot(), browser.visible_asset_entries())
        });
        panic!("image must be visible in the real Asset View after scrolling; browser={state:?}; target={:?}; model-state={:?}",
            app.project_controller.model().items.iter().find(|item| item.key == asset.to_string()),
            app.project_controller.model().state,
        );
    });
    (bounds.min + bounds.max) * 0.5
}

fn image_wait_preview(app: &mut CellEditor, asset: db::AssetId) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.project_controller.image_preview(asset).is_none() {
        image_present(app, &eui::UiInputFrame::default());
        assert!(
            app.project_controller.image_preview_error(asset).is_none(),
            "{:?}",
            app.project_controller.image_preview_error(asset)
        );
        assert!(
            std::time::Instant::now() < deadline,
            "active image preview did not load"
        );
        std::thread::yield_now();
    }
    image_present(app, &eui::UiInputFrame::default());
    image_present(app, &eui::UiInputFrame::default());
}

fn image_canvas_id(app: &CellEditor, key: &str) -> eui::WidgetId {
    let root = content_id(app, key);
    app.declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::ViewportTools>()
                .unwrap()
                .content_id()
        })
        .unwrap()
}

fn image_canvas_state(app: &CellEditor, key: &str) -> crate::image_view_state::ImageViewState {
    app.declarative
        .runtime()
        .scene()
        .with_widget(image_canvas_id(app, key), |widget| {
            widget
                .as_any()
                .downcast_ref::<crate::image_preview::ImagePreviewCanvas>()
                .unwrap()
                .view_state()
                .clone()
        })
        .unwrap()
}

fn image_click_tool(app: &mut CellEditor, key: &str, label: &str) {
    fn find(widget: &dyn Widget, label: &str) -> Option<math::Rect> {
        if widget
            .as_any()
            .downcast_ref::<eui::Button>()
            .is_some_and(|button| button.label() == label)
        {
            return Some(widget.bounds());
        }
        let mut result = None;
        widget.visit_all_children(&mut |child| {
            if result.is_none() {
                result = find(child, label);
            }
        });
        result
    }
    let root = content_id(app, key);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| find(widget, label))
        .flatten()
        .expect("image toolbar button");
    assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
    image_click_point(app, (bounds.min + bounds.max) * 0.5);
}

#[test]
fn image_single_click_replaces_preview_double_click_pins_and_tabs_keep_independent_navigation() {
    let mut fixture = Fixture::new();
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let imported = fixture.app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: ["A-image.png", "B-image.png", "C-image.png"]
                .into_iter()
                .map(|name| eui_components::ProjectExplorerImportFile {
                    name: name.into(),
                    bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                })
                .collect(),
        },
    );
    settle(&mut fixture.app, Some(imported));
    image_show_browser_root(&mut fixture.app);
    let catalog_before = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let authority_before = fixture.app.project_controller.image_authority_for_test();
    let assets: Vec<_> = ["A-image.png", "B-image.png", "C-image.png"]
        .into_iter()
        .map(|name| {
            catalog_before
                .assets
                .values()
                .find(|asset| asset.display_name == name)
                .unwrap()
                .id
        })
        .collect();
    let keys: Vec<_> = assets
        .iter()
        .map(|asset| format!("{project}/{asset}"))
        .collect();
    let domain_headers = headers(&fixture.app);

    image_click_asset(&mut fixture.app, assets[0]);
    image_wait_preview(&mut fixture.app, assets[0]);
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((assets[0], EditorKind::Asset))
    );
    assert!(
        !fixture
            .app
            .project_controller
            .image_document_is_pinned(assets[0])
    );
    assert!(
        headers(&fixture.app)
            .iter()
            .any(|(key, title, _)| key == &keys[0] && title == "A-image.png · 预览")
    );
    image_click_tool(&mut fixture.app, &keys[0], "原始尺寸");
    image_click_tool(&mut fixture.app, &keys[0], "放大");
    let a_canvas = image_canvas_id(&fixture.app, &keys[0]);
    let a_state = image_canvas_state(&fixture.app, &keys[0]);
    assert_eq!(a_state.zoom(), 1.25);

    // Two genuine pointer clicks pin the same tab, preserving its existing view state.
    image_double_click_asset(&mut fixture.app, assets[0]);
    assert!(
        fixture
            .app
            .project_controller
            .image_document_is_pinned(assets[0])
    );
    assert!(
        headers(&fixture.app)
            .iter()
            .any(|(key, title, _)| key == &keys[0] && title == "A-image.png")
    );
    assert_eq!(image_canvas_id(&fixture.app, &keys[0]), a_canvas);
    assert_eq!(image_canvas_state(&fixture.app, &keys[0]), a_state);

    image_click_asset(&mut fixture.app, assets[1]);
    image_wait_preview(&mut fixture.app, assets[1]);
    image_click_tool(&mut fixture.app, &keys[1], "原始尺寸");
    image_click_tool(&mut fixture.app, &keys[1], "向右旋转");
    let b_canvas = image_canvas_id(&fixture.app, &keys[1]);
    assert_eq!(
        image_canvas_state(&fixture.app, &keys[1]).rotation_degrees(),
        90
    );
    assert_eq!(image_canvas_state(&fixture.app, &keys[0]), a_state);
    assert!(
        !fixture
            .app
            .project_controller
            .image_document_is_pinned(assets[1])
    );

    // Moving the temporary tab is a view operation. Repeated sync must not move it back or pin it.
    split_and_move(&mut fixture.app, &keys[1]);
    fixture.app.refresh_scene_ui();
    fixture.app.refresh_scene_ui();
    let group_before = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.editor_documents.tabs, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap()
                .snapshot()
                .groups
        })
        .unwrap();
    assert!(
        group_before
            .iter()
            .any(|group| group.key == "right" && group.view_order.contains(&keys[1]))
    );
    assert!(
        !fixture
            .app
            .project_controller
            .image_document_is_pinned(assets[1])
    );

    let a_split_state = image_canvas_state(&fixture.app, &keys[0]);
    assert_eq!(a_split_state.zoom(), a_state.zoom());
    assert_eq!(a_split_state.rotation_degrees(), a_state.rotation_degrees());

    image_click_asset(&mut fixture.app, assets[2]);
    image_wait_preview(&mut fixture.app, assets[2]);
    assert!(
        !headers(&fixture.app)
            .iter()
            .any(|(key, _, _)| key == &keys[1])
    );
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(b_canvas, |_| ())
            .is_none()
    );
    assert_eq!(image_canvas_state(&fixture.app, &keys[0]), a_split_state);
    assert!(
        headers(&fixture.app)
            .iter()
            .any(|(key, title, _)| key == &keys[2] && title.ends_with(" · 预览"))
    );
    let group_after = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.editor_documents.tabs, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::WorkbenchViewGrid>()
                .unwrap()
                .snapshot()
                .groups
        })
        .unwrap();
    assert!(
        group_after
            .iter()
            .any(|group| group.key == "right" && group.view_order.contains(&keys[2]))
    );
    for original in domain_headers {
        assert!(headers(&fixture.app).contains(&original));
    }

    // Closing an inactive pinned image removes its pin. Reopening it is a fresh temporary view.
    tab_action(
        &mut fixture.app,
        keys[0].clone(),
        UiActionKind::CloseRequested,
    );
    assert!(
        !fixture
            .app
            .project_controller
            .image_document_is_pinned(assets[0])
    );
    assert!(
        fixture
            .app
            .declarative
            .runtime()
            .scene()
            .with_widget(a_canvas, |_| ())
            .is_none()
    );
    image_click_asset(&mut fixture.app, assets[0]);
    image_wait_preview(&mut fixture.app, assets[0]);
    assert!(
        !headers(&fixture.app)
            .iter()
            .any(|(key, _, _)| key == &keys[2])
    );
    assert!(
        headers(&fixture.app)
            .iter()
            .any(|(key, title, _)| key == &keys[0] && title.ends_with(" · 预览"))
    );
    assert!(image_canvas_state(&fixture.app, &keys[0]).is_fit());
    assert_eq!(
        fixture.app.project_controller.image_authority_for_test(),
        authority_before
    );
    assert_eq!(
        fixture
            .app
            .project_controller
            .current_catalog_for_test()
            .unwrap(),
        catalog_before
    );

    let saved = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(saved));
    let next_project = fixture
        .app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            fixture
                .temporary
                .path()
                .join("next-images.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut fixture.app, Some(next_project));
    assert!(
        headers(&fixture.app).is_empty(),
        "project switch drops all old image widgets and transient tabs"
    );
}

#[test]
fn closing_imported_image_tabs_activates_and_reloads_hidden_pinned_neighbor() {
    let mut fixture = Fixture::new();
    let project = fixture.app.project_controller.current_project_id().unwrap();
    let import = |app: &mut CellEditor, names: &[&str]| {
        let outcome = app.project_controller.handle(
            "project",
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: names
                    .iter()
                    .map(|name| eui_components::ProjectExplorerImportFile {
                        name: (*name).into(),
                        bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
                    })
                    .collect(),
            },
        );
        settle(app, Some(outcome));
    };
    import(&mut fixture.app, &["A-kept.png"]);
    let original = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let a = original
        .assets
        .values()
        .find(|asset| asset.display_name == "A-kept.png")
        .unwrap()
        .id;
    image_show_browser_root(&mut fixture.app);
    image_double_click_asset(&mut fixture.app, a);
    image_wait_preview(&mut fixture.app, a);
    let original_pixels = fixture
        .app
        .project_controller
        .image_preview(a)
        .unwrap()
        .clone();
    let a_key = format!("{project}/{a}");

    import(&mut fixture.app, &["B-closed.png", "C-closed.png"]);
    let imported = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let closed: Vec<_> = ["B-closed.png", "C-closed.png"]
        .into_iter()
        .map(|name| {
            imported
                .assets
                .values()
                .find(|asset| asset.display_name == name)
                .unwrap()
                .id
        })
        .collect();
    // B remains pinned while C is the active temporary image.
    image_show_browser_root(&mut fixture.app);
    image_double_click_asset(&mut fixture.app, closed[0]);
    image_click_asset(&mut fixture.app, closed[1]);
    image_wait_preview(&mut fixture.app, closed[1]);
    assert!(
        !fixture
            .app
            .project_controller
            .image_document_is_pinned(closed[1])
    );
    let (region, _, _) = fixture.app.tool_view_owner("project").unwrap();
    fixture
        .app
        .with_workbench_mut(|workbench| workbench.set_region_visible(region, false));
    fixture.app.refresh_visible_images();
    assert!(!fixture.app.project_browser_surface_visible());
    assert!(!fixture.app.project_controller.set_visible_images(&[]));

    // Resource imports are project transactions. Closing the two preview tabs
    // must not undo an import or modify any previously accepted asset.
    let before = fixture.app.project_controller.image_authority_for_test();
    for id in &closed {
        tab_action(
            &mut fixture.app,
            format!("{project}/{id}"),
            UiActionKind::CloseRequested,
        );
    }
    assert_eq!(
        fixture.app.project_controller.image_authority_for_test(),
        before
    );
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((a, EditorKind::Asset))
    );
    image_wait_preview(&mut fixture.app, a);
    let preview = fixture.app.project_controller.image_preview(a).unwrap();
    assert_eq!(preview.source_size, original_pixels.source_size);
    assert_eq!(preview.preview.pixels, original_pixels.preview.pixels);
    let canvas_value = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(image_canvas_id(&fixture.app, &a_key), |widget| {
            widget.semantics().value.unwrap()
        })
        .unwrap();
    assert!(
        canvas_value.contains("PNG"),
        "neighbor canvas must contain decoded pixels: {canvas_value}"
    );
    assert!(!canvas_value.contains("正在读取"));
    let catalog = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    assert_eq!(catalog, imported);
    for asset in &closed {
        assert!(
            !headers(&fixture.app)
                .iter()
                .any(|(key, _, _)| key == &format!("{project}/{asset}"))
        );
    }
    assert!(fixture.app.project_controller.image_document_is_pinned(a));
    assert!(!fixture.app.project_controller.set_visible_images(&[]));

    // The imported batch is published independently of document history.
    use cell_project::{ProjectDocumentSource, ProjectStoreProvider};
    let reader = cell_project::DesktopProjectStoreProvider::with_user_state_root(
        fixture.temporary.path().join("reopen-state"),
    );
    crate::session_api::configure_product_provider(&reader).unwrap();
    let reopened = pollster::block_on(reader.open_document_project(
        cell_project::ProjectLocator::DesktopPath(fixture.temporary.path().join("documents.cell")),
        cell_project::ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    for asset in [a, closed[0], closed[1]] {
        let saved = pollster::block_on(
            reopened.read_project_document_metadata(ProjectDocumentSource::Saved, asset),
        )
        .unwrap();
        assert_eq!(
            saved.current_revision,
            imported.assets[&asset].current_revision
        );
        assert!(saved.current_revision.is_some());
    }
}

#[test]
fn image_and_asset_thumbnail_interest_tracks_the_actual_project_tool_surface() {
    use eui_components::{ProjectBrowserLocation, SideBarHost, SideBarPage};

    fn assert_visible_interest(app: &mut CellEditor, visible: &[db::AssetId]) {
        assert!(app.project_browser_surface_visible());
        app.refresh_visible_images();
        // Both setters are idempotent: false proves the production refresh already installed
        // exactly this interest. No test-only access to controller internals is needed.
        assert!(!app.project_controller.set_visible_images(visible));
        assert!(!app.project_controller.set_visible_asset_thumbnails(visible));
        assert!(!app.refresh_visible_images());
    }

    fn assert_hidden_interest(app: &mut CellEditor) {
        assert!(!app.project_browser_surface_visible());
        assert!(
            app.refresh_visible_images(),
            "hiding an interested surface must clear its requests"
        );
        assert!(
            !app.project_controller.set_visible_images(&[]),
            "image interest must already be empty"
        );
        assert!(
            !app.project_controller.set_visible_asset_thumbnails(&[]),
            "Model/Material interest must already be empty"
        );
        assert!(
            !app.refresh_visible_images(),
            "unchanged hidden state must remain idle"
        );
    }

    use cell_id::IdGeneratorExt;
    use cell_project::{
        ProjectCommand, ProjectDocumentResourceImport, ProjectEntryRef, ProjectImportFile,
    };

    let mut fixture = Fixture::new();
    let controller = &mut fixture.app.project_controller;
    let source = controller.automation_session().unwrap();
    let project = source.manifest().project_id;
    let session = source.document_session().unwrap();
    let mut ids = cell_id::SystemIdGenerator;
    let command = ids.generate();
    let baseline = session.current_revision().unwrap();
    // Publish real resources together at their final paths. v3 has no post-import
    // MoveEntries command. Preserve the original GLB dependencies by identity.
    let converted = pollster::block_on(scene_editor::prepare_document_glb_import(
        include_bytes!("../../fixtures/two-material-cube.glb"),
        "interest-model.glb",
        scene_editor::DocumentGltfImportTarget {
            project,
            command,
            directory: None,
        },
        cell_storage::OperationContext::default(),
    ))
    .unwrap();
    let ProjectCommand::ImportDocumentResources { mut resources } = converted.command else {
        panic!("GLB must yield resolved resources");
    };
    let image = ProjectDocumentResourceImport::raw_image(
        ProjectImportFile {
            name: "interest-image.png".into(),
            bytes: include_bytes!("../../fixtures/import-checker.png").to_vec(),
        },
        &ProjectEntryRef::Folder {
            path: db::AssetPath::new("Interest").unwrap(),
        },
        ids.generate(),
        ids.generate(),
    )
    .unwrap();
    let mut subjects = vec![image.asset.id];
    for (kind, path) in [
        (db::AssetKind::Material, "Interest/material"),
        (db::AssetKind::Model, "Interest/model"),
    ] {
        let resource = resources.iter_mut().find(|r| r.asset.kind == kind).unwrap();
        resource.asset.path = db::AssetPath::new(path).unwrap();
        subjects.push(resource.asset.id);
    }
    resources.push(image);
    let receipt = pollster::block_on(session.execute_project_command(
        baseline,
        command,
        ProjectCommand::ImportDocumentResources { resources },
    ))
    .unwrap();
    assert_eq!(
        receipt.status,
        cell_project::ProjectCommandStatus::Applied,
        "{receipt:?}"
    );
    let imported =
        controller.consume_automation_result(project, controller.automation_generation(), receipt);
    settle(&mut fixture.app, Some(imported));
    image_show_browser_root(&mut fixture.app);
    let folder = fixture
        .app
        .project_controller
        .model()
        .items
        .iter()
        .find(|item| {
            item.kind == eui_components::ProjectExplorerItemKind::Folder && item.label == "Interest"
        })
        .unwrap()
        .key
        .clone();
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(fixture.app.ids.project_browser, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            assert!(browser.navigate_to(ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: folder
            }));
            browser.set_source_tree_visible(true);
            browser.set_asset_view_visible(true);
        });
    // Navigation changes the widget's location; the application StateChanged effect queries
    // that directory and installs its authorized resource projection.
    fixture
        .app
        .handle_browser_action(ProjectBrowserAction::StateChanged);
    // Only this initial arrangement needs full UI frames. Subsequent assertions intentionally
    // retain old rectangles, as hidden retained widgets can still report visible-range geometry.
    image_present(&mut fixture.app, &eui::UiInputFrame::default());
    image_present(&mut fixture.app, &eui::UiInputFrame::default());
    fixture.app.inspector_owner = InspectorOwner::Editor;
    let visible = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.ids.project_browser, |widget| {
            widget
                .as_any()
                .downcast_ref::<ProjectBrowser>()
                .unwrap()
                .visible_asset_entries()
                .into_iter()
                .map(|entry| entry.entry_key.parse::<db::AssetId>().unwrap())
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(visible.len(), 3);
    assert!(subjects.iter().all(|subject| visible.contains(subject)));
    assert_visible_interest(&mut fixture.app, &visible);

    let (region, host_id, container) = fixture.app.tool_view_owner("project").unwrap();
    assert_eq!(region, WorkbenchRegion::Panel);
    fixture
        .app
        .with_workbench_mut(|workbench| workbench.set_region_visible(region, false));
    assert_eq!(
        fixture.app.declarative.runtime().scene().with_widget(
            fixture.app.ids.project_browser,
            |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ProjectBrowser>()
                    .unwrap()
                    .visible_asset_entries()
                    .len()
            }
        ),
        Some(3),
        "stale geometry alone cannot establish that the tool is visible"
    );
    assert_hidden_interest(&mut fixture.app);
    fixture
        .app
        .with_workbench_mut(|workbench| workbench.set_region_visible(region, true));
    assert_visible_interest(&mut fixture.app, &visible);

    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .set_view_expanded(&container, "project", false)
            );
        });
    assert_hidden_interest(&mut fixture.app);
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<SideBarHost>()
                    .unwrap()
                    .set_view_expanded(&container, "project", true)
            );
        });
    assert_visible_interest(&mut fixture.app, &visible);

    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            assert!(host.insert_page(
                1,
                SideBarPage::new(
                    "interest-other",
                    "Other tool",
                    Box::new(eui::Label::new("Other tool"))
                )
            ));
            host.set_active_key("interest-other");
        });
    assert_hidden_interest(&mut fixture.app);
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_active_key(&container);
        });
    assert_visible_interest(&mut fixture.app, &visible);

    let project_page = fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(host_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .take_page(&container)
                .unwrap()
        })
        .unwrap();
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(fixture.app.ids.secondary_side_bar, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            assert!(host.insert_page(host.pages().len(), project_page));
            host.set_active_key(&container);
        });
    fixture.app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::Panel, false);
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
    });
    assert_eq!(
        fixture.app.tool_view_owner("project").unwrap().0,
        WorkbenchRegion::SecondarySideBar
    );
    assert_visible_interest(&mut fixture.app, &visible);
    fixture.app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false)
    });
    assert_hidden_interest(&mut fixture.app);
    fixture.app.with_workbench_mut(|workbench| {
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true)
    });
    assert_visible_interest(&mut fixture.app, &visible);
    assert_eq!(
        fixture.app.inspector_owner,
        InspectorOwner::Editor,
        "thumbnail reads do not require the Project inspector owner"
    );
}

/// Use the production context-menu intent route, including the Browser's target lookup.
fn browser_delete_menu(app: &mut CellEditor, asset: db::AssetId, enabled: bool) {
    image_show_browser_root(app);
    settle(app, None);
    let actions =
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(app.ids.project_browser, |w| {
                let browser = w.as_any_mut().downcast_mut::<ProjectBrowser>().unwrap();
                let opened = browser.actions_from_ui(
                    &UiAction::new(browser.asset_view_id(), UiActionKind::ContextRequested)
                        .with_value(eui::UiActionValue::Selection {
                            index: 0,
                            key: Some(eui::UiSelectionKey::Text(asset.to_string())),
                        }),
                );
                assert!(opened.iter().any(|action| matches!(action,
                    ProjectBrowserAction::Explorer {action: ProjectExplorerAction::ContextRequested {key}, ..} if key == &asset.to_string()
                )), "context menu did not open on {asset}: {opened:?}");
                let mut choice = None;
                browser.visit_children(&mut |child| {
                    if let Some(menu) = child.as_any().downcast_ref::<eui::ContextMenu>() {
                        assert!(menu.is_visible(), "the real browser must open the context menu");
                        let item = menu
                            .items()
                            .iter()
                            .find(|item| item.label == "删除")
                            .unwrap();
                        assert_eq!(item.enabled, enabled);
                        choice = Some((menu.id(), item.id));
                    }
                });
                let (menu, item) = choice.unwrap();
                browser.actions_from_ui(
                    &UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
                        eui::UiActionValue::Selection {
                            index: 0,
                            key: Some(eui::UiSelectionKey::StableId(item)),
                        },
                    ),
                )
            })
            .unwrap();
    assert_eq!(
        actions
            .iter()
            .filter(|action| matches!(
                action,
                ProjectBrowserAction::Explorer {
                    action: ProjectExplorerAction::DeleteConfirmed { .. },
                    ..
                }
            ))
            .count(),
        usize::from(enabled)
    );
    for action in actions {
        app.handle_browser_action(action);
    }
    settle(app, None);
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn browser_delete_menu_once_undo_redo_and_saved_reopen() {
    let mut fixture = Fixture::resource_session();
    let (asset, _) = fixture.document(EditorKind::Scene);
    // Start with a published asset. Otherwise an empty cold-open directory
    // could also mean the scene never made it into the Saved selection.
    let baseline = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(baseline));
    let has_asset = |app: &CellEditor| {
        app.project_controller
            .document_catalog()
            .unwrap()
            .iter()
            .any(|(id, _, _)| *id == asset)
    };
    browser_delete_menu(&mut fixture.app, asset, true);
    assert!(
        !has_asset(&fixture.app),
        "one menu click must delete immediately"
    );
    fixture
        .app
        .handle_explorer_action("project", ProjectExplorerAction::Undo);
    settle(&mut fixture.app, None);
    assert!(
        has_asset(&fixture.app),
        "one undo restores the same resource identity"
    );
    fixture
        .app
        .handle_explorer_action("project", ProjectExplorerAction::Redo);
    settle(&mut fixture.app, None);
    assert!(!has_asset(&fixture.app));
    let outcome = fixture.app.project_controller.save_project();
    settle(&mut fixture.app, Some(outcome));
    // A fresh read-only session checks publication independently of retained UI readers.
    use cell_project::ProjectStoreProvider;
    let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
        fixture.temporary.path().join("reopen-state"),
    );
    crate::session_api::configure_product_provider(&provider).unwrap();
    let reopened = pollster::block_on(provider.open_project(
        cell_project::ProjectLocator::DesktopPath(fixture.temporary.path().join("documents.cell")),
        cell_project::ProjectAccessMode::ReadOnly,
    ))
    .unwrap();
    let snapshot = reopened.current_explorer_snapshot().unwrap();
    assert!(
        !snapshot
            .entries
            .iter()
            .any(|entry| entry.key == cell_project::ProjectEntryRef::Asset { id: asset }),
        "saved deletion must survive reopening"
    );
}

#[test]
fn document_browser_project_edits_cannot_consume_document_history() {
    let mut fixture = Fixture::new();
    let (scene, _) = fixture.document(EditorKind::Scene);
    let (ui, _) = fixture.document(EditorKind::Ui);
    open_asset(&mut fixture.app, ui);
    let root = fixture
        .app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let create = fixture
        .app
        .project_controller
        .ui_create_widget("Button", Some(root));
    settle(&mut fixture.app, Some(create));
    let history = fixture.app.project_controller.document_history_for_test();
    assert!(history.undo_len > 0);
    let before = fixture.app.project_controller.document_state_for_test();
    // V3 的目录编辑已支持 DeleteEntries。删除另一个资源只推进项目序号，
    // 不应占用当前 UI 文档的撤销栈，也不应隐式保存。
    browser_delete_menu(&mut fixture.app, scene, true);
    let after = fixture.app.project_controller.document_state_for_test();
    assert_eq!(after.author, before.author + 1);
    assert_eq!(after.saved_through, before.saved_through);
    assert_eq!(
        fixture.app.project_controller.active_document(),
        Some((ui, EditorKind::Ui))
    );
    assert_eq!(
        fixture.app.project_controller.document_history_for_test(),
        history
    );
    assert!(
        !fixture
            .app
            .project_controller
            .document_catalog()
            .unwrap()
            .iter()
            .any(|(id, _, _)| *id == scene)
    );
}

/// Reflow is ambient view maintenance; unchanged constraints must not dirty the
/// Scene merely to discover that a setter would have returned false.
fn assert_document_reflow_idle(app: &mut CellEditor, size: Vec2) {
    for _ in 0..3 {
        app.declarative
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        app.editor_documents.reflow(&mut app.declarative);
    }
    app.declarative
        .runtime_mut()
        .scene_mut()
        .update(size, Default::default());
    for _ in 0..3 {
        assert!(!app.editor_documents.reflow(&mut app.declarative));
        let frame = app
            .declarative
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
    }
}

#[test]
fn unchanged_scene_document_reflow_keeps_layout_and_mesh_clean() {
    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Scene).0;
    open_asset(&mut fixture.app, first);
    assert_document_reflow_idle(&mut fixture.app, SIZE);
}

#[test]
fn split_scene_document_reflow_tracks_each_width_and_settles_after_resize_and_activation() {
    fn viewport_width(app: &CellEditor, key: &str) -> (f32, f32) {
        fn find(w: &dyn Widget) -> Option<f32> {
            if w.as_any().is::<eui_components::ImageViewport>() {
                return Some(w.bounds().width());
            }
            let mut result = None;
            w.visit_children(&mut |c| result = result.or_else(|| find(c)));
            result
        }
        app.declarative
            .runtime()
            .scene()
            .with_widget(content_id(app, key), |w| {
                (w.bounds().width(), find(w).expect("scene viewport"))
            })
            .unwrap()
    }
    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Scene).0;
    let first_key = open_asset(&mut fixture.app, first);
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Scene,
        first,
        EditorKind::Scene,
    );
    let second_key = open_asset(&mut fixture.app, second);
    split_and_move(&mut fixture.app, &second_key);
    let mut widths = Vec::new();
    for size in [Vec2::new(1800., 900.), Vec2::new(1200., 800.)] {
        assert_document_reflow_idle(&mut fixture.app, size);
        let mut current = Vec::new();
        for key in [&first_key, &second_key] {
            let (root, viewport) = viewport_width(&fixture.app, key);
            assert!(
                (viewport - root).abs() < 0.5,
                "viewport width {viewport} must follow root width {root} for {key} at {size:?}"
            );
            current.push(viewport);
        }
        widths.push(current);
    }
    assert_ne!(
        widths[0], widths[1],
        "both split groups must follow their actual width"
    );
    tab_action(&mut fixture.app, first_key, UiActionKind::SelectionChanged);
    assert_document_reflow_idle(&mut fixture.app, SIZE);
    tab_action(&mut fixture.app, second_key, UiActionKind::SelectionChanged);
    assert_document_reflow_idle(&mut fixture.app, SIZE);
}

#[test]
fn stale_scene_menu_cannot_open_layout_in_the_next_document() {
    let mut fixture = super::scene_tests::Fixture::new("SceneStaleMenu");
    let first = fixture.app.project_controller.active_scene_asset().unwrap();
    let first_key = open_asset(&mut fixture.app, first);
    let first_ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    fixture.app.handle_scene_command("scene-menu-view");
    let stale_display = UiAction::new(first_ids.display_toggle, UiActionKind::Activated);
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Scene,
        first,
        EditorKind::Scene,
    );
    let second_key = open_asset(&mut fixture.app, second);
    let second_ids = fixture.app.editor_documents.active_scene_ids().unwrap();
    let app = &mut fixture.app;
    let mut frame = app.update(&Default::default(), SIZE);
    frame.actions = vec![stale_display];
    app.process_frame(frame, SIZE);
    assert!(app.scene_focus_owner.is_none());
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(second_ids.display_panel, |w| w.visibility()),
        Some(eui::WidgetVisibility::Collapsed)
    );

    app.handle_scene_command("scene-focus");
    assert!(app.scene_focus_owner.is_some());
    tab_action(app, first_key, UiActionKind::SelectionChanged);
    assert!(app.scene_focus_owner.is_none());
    tab_action(app, second_key, UiActionKind::SelectionChanged);
}

#[test]
fn browser_scroll_interest_does_not_rebind_inspector_or_render_the_frame_twice() {
    use eui_components::{ProjectBrowserLocation, ProjectExplorerItemKind};
    let mut fixture = Fixture::new();
    let ui_asset = fixture.document(EditorKind::Ui).0;
    open_asset(&mut fixture.app, ui_asset);
    let selection = fixture.app.project_controller.active_document();
    let authority = fixture
        .app
        .project_controller
        .current_catalog_for_test()
        .unwrap();
    let mut model = fixture.app.project_controller.model().clone();
    let root = model
        .items
        .iter()
        .find(|item| item.kind == ProjectExplorerItemKind::ProjectRoot)
        .unwrap()
        .key
        .clone();
    let template = model
        .items
        .iter()
        .find(|item| item.kind == ProjectExplorerItemKind::UiDocument)
        .unwrap()
        .clone();
    for index in 0..120u128 {
        let mut item = template.clone();
        // View-only unknown entries deliberately have no source bytes or read
        // authority; scrolling must not manufacture a source read for them.
        item.key = db::AssetId::from_bytes((0x5343_524f_4c4c_0000u128 + index).to_be_bytes())
            .unwrap()
            .to_string();
        item.label = format!("Scroll view item {index:03}");
        item.parent_key = Some(root.clone());
        model.items.push(item);
    }
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(fixture.app.ids.project_browser, |widget| {
            let browser = widget
                .as_any_mut()
                .downcast_mut::<ProjectBrowser>()
                .unwrap();
            browser.set_model(model).unwrap();
            let mut state = browser.snapshot();
            state.current_location = Some(ProjectBrowserLocation {
                source_id: "project".into(),
                entry_key: root,
            });
            state.asset_view_visible = true;
            browser.restore(&state);
        });
    fixture.app.browser_thumbnail_projection = None;
    fixture.app.sync_project_browser_thumbnails();
    assert_document_reflow_idle(&mut fixture.app, SIZE);
    fixture.app.refresh_visible_images();
    fixture.app.sync_project_browser_thumbnails();
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .update(SIZE, Default::default());
    // Settle the actual Host pipeline too: direct UiScene updates alone do not
    // consume legitimate TitleBar/document projection work from opening the UI.
    for _ in 0..8 {
        let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
    }
    let old_interest = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.ids.project_browser, |w| {
            resource_browser::visible_asset_interest(
                w.as_any().downcast_ref::<ProjectBrowser>().unwrap(),
            )
        })
        .unwrap();
    fn scroll_assets(widget: &mut dyn Widget, done: &mut bool) {
        if *done {
            return;
        }
        if let Some(scroll) = widget
            .as_any_mut()
            .downcast_mut::<eui::widgets::ScrollView>()
        {
            if scroll.content().is_some_and(|content| {
                content.bounds().height() > scroll.viewport_rect().height() + 100.
            }) {
                scroll.set_scroll_offset(Vec2::new(0., 500.));
                *done = true;
                return;
            }
        }
        widget.visit_all_children_mut(&mut |child| scroll_assets(child, done));
    }
    let mut scrolled = false;
    fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(fixture.app.ids.project_browser, |w| {
            scroll_assets(w, &mut scrolled);
        });
    assert!(scrolled);
    let frame = fixture
        .app
        .declarative
        .runtime_mut()
        .scene_mut()
        .update(SIZE, Default::default());
    let new_interest = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.ids.project_browser, |w| {
            resource_browser::visible_asset_interest(
                w.as_any().downcast_ref::<ProjectBrowser>().unwrap(),
            )
        })
        .unwrap();
    assert_ne!(
        old_interest, new_interest,
        "cross a real visible row boundary"
    );
    let displayed_mesh = frame.mesh.clone();
    let output = fixture.app.process_frame(frame, SIZE);
    assert!(
        std::sync::Arc::ptr_eq(&displayed_mesh, &output.mesh),
        "interest-only scrolling must not call the full Workbench refresh and render again"
    );
    assert_eq!(fixture.app.project_controller.active_document(), selection);
    assert_eq!(
        fixture
            .app
            .project_controller
            .current_catalog_for_test()
            .unwrap(),
        authority
    );
}

#[path = "browser_scroll_input_tests.rs"]
mod browser_scroll_input_tests;

#[path = "cold_preview_completion_tests.rs"]
mod cold_preview_completion_tests;
