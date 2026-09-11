//! Document tabs exercise real project sessions rather than a parallel tab model.
use super::*;
use crate::{
    command::ProjectSelection, editor_registry::EditorKind,
    project_controller::ProjectAssetTemplate,
};
use eui::{TabView, UiAction, Widget};
use eui_winit::PlatformKind;

const SIZE: Vec2 = Vec2::new(1200., 800.);

struct Fixture {
    app: CellEditor,
    temporary: tempfile::TempDir,
}
impl Fixture {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_user_state_root_for_test(temporary.path().join("user-state"));
        let outcome = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("documents.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
        settle(&mut app, Some(outcome));
        for template in [
            ProjectAssetTemplate::Scene,
            ProjectAssetTemplate::Ui,
            ProjectAssetTemplate::Blueprint,
        ] {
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
    for _ in 0..12 {
        if !app.project_controller.has_pending_operation() {
            return;
        }
        let outcome = app
            .project_controller
            .complete_pending_for_test(ProjectControllerOutcome::default());
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    panic!("project operation did not settle");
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
    let action = UiAction::new(
        tab_source(app, &key).unwrap_or(app.editor_documents.tabs),
        kind,
    )
    .with_value(UiActionValue::Selection {
        index: 0,
        key: Some(UiSelectionKey::Text(key)),
    });
    let mut frame = app.update(&eui::UiInputFrame::default(), SIZE);
    frame.actions = vec![action];
    app.process_frame(frame, SIZE);
    settle(app, None);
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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fixture
        .app
        .project_controller
        .image_preview(asset)
        .is_none()
    {
        let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
        fixture.app.process_frame(frame, SIZE);
        assert!(
            fixture
                .app
                .project_controller
                .image_preview_error(asset)
                .is_none(),
            "{:?}",
            fixture.app.project_controller.image_preview_error(asset)
        );
        assert!(
            std::time::Instant::now() < deadline,
            "image preview did not load"
        );
        std::thread::yield_now();
    }
    fixture
        .app
        .handle_browser_action(ProjectBrowserAction::Explorer {
            source_id: "project".into(),
            action: ProjectExplorerAction::OpenPinned {
                key: asset.to_string(),
            },
        });
    settle(&mut fixture.app, None);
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
    fn find_button(widget: &dyn Widget, label: &str) -> Option<eui::WidgetId> {
        if widget
            .as_any()
            .downcast_ref::<eui::Button>()
            .is_some_and(|button| button.label() == label)
        {
            return Some(widget.id());
        }
        let mut result = None;
        widget.visit_all_children(&mut |child| {
            if result.is_none() {
                result = find_button(child, label);
            }
        });
        result
    }
    let zoom_in = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| find_button(widget, "放大"))
        .flatten()
        .expect("image tab exposes zoom-in control");
    let reset = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(root, |widget| find_button(widget, "原始尺寸"))
        .flatten()
        .expect("image tab exposes original-size control");
    assert!(fixture.app.editor_documents.image_preview_action(
        &mut fixture.app.declarative,
        &UiAction::new(zoom_in, UiActionKind::Activated),
    ));
    assert!(fixture.app.editor_documents.image_preview_action(
        &mut fixture.app.declarative,
        &UiAction::new(reset, UiActionKind::Activated),
    ));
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
    let key = format!(
        "{}/{asset}",
        fixture.app.project_controller.current_project_id().unwrap()
    );
    tab_action(&mut fixture.app, key, UiActionKind::CloseRequested);
    assert_eq!(headers(&fixture.app).len(), 1);
    assert_eq!(
        fixture.app.project_controller.active_document().unwrap().1,
        EditorKind::Ui
    );
    assert_eq!(hierarchy(&fixture.app), "ui-hierarchy-view");
    fixture.select(EditorKind::Scene);
    assert_eq!(headers(&fixture.app).len(), 2);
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
                if let Some(tabs) = child.as_any().downcast_ref::<TabView>() {
                    if tabs.pages().iter().any(|p| p.key() == Some(key)) {
                        source = Some(child.id());
                    }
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
                if let Some(tabs) = child.as_any().downcast_ref::<TabView>() {
                    if let Some(page) = tabs.pages().iter().find(|p| p.key() == Some(key)) {
                        content = Some(page.content().id());
                    }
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
    let mut fixture = Fixture::new();
    let first = fixture.document(EditorKind::Ui).0;
    let first_key = open_asset(&mut fixture.app, first);
    let first_root = content_id(&fixture.app, &first_key);
    let first_views = fixture.app.editor_documents.active_ui_views().unwrap();
    let first_generation = first_views.geometry_generation().unwrap();
    let second = second_asset(
        &mut fixture.app,
        ProjectAssetTemplate::Ui,
        first,
        EditorKind::Ui,
    );
    let second_key = open_asset(&mut fixture.app, second);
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
    tab_action(&mut fixture.app, first_key, UiActionKind::SelectionChanged);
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
