//! Real Project Browser input must preserve the active author surface layout.
use super::*;

#[test]
fn browser_real_input_scroll_with_scene_keeps_layout_clean() {
    exercise_browser_real_input_scroll(EditorKind::Scene);
}

#[test]
fn browser_real_input_scroll_with_ui_button_inspector_keeps_layout_clean() {
    exercise_browser_real_input_scroll(EditorKind::Ui);
}

fn exercise_browser_real_input_scroll(kind: EditorKind) {
    use eui_components::{ProjectBrowserLocation, ProjectExplorerItemKind};
    let mut fixture = Fixture::new();
    let ui_asset = fixture.document(kind).0;
    open_asset(&mut fixture.app, ui_asset);
    if kind == EditorKind::Ui {
        let root = fixture
            .app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .root;
        let outcome = fixture
            .app
            .project_controller
            .ui_create_widget("Button", Some(root));
        settle(&mut fixture.app, Some(outcome));
        let button = fixture
            .app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap()
            .nodes
            .values()
            .find(|node| node.tag == "Button")
            .unwrap()
            .id;
        let outcome = fixture.app.project_controller.ui_select_node(button);
        settle(&mut fixture.app, Some(outcome));
        for _ in 0..3 {
            let frame = fixture.app.update(&eui::UiInputFrame::default(), SIZE);
            fixture.app.process_frame(frame, SIZE);
        }
        let views = fixture.app.editor_documents.active_ui_views().unwrap();
        assert!(views.fit_canvas());
        views.invalidate_changed_views(fixture.app.declarative.runtime_mut().scene_mut());
        fixture.app.refresh_scene_ui();
        assert!(views.inspector_snapshot().unwrap().fields.len() > 4);
    }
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
            if kind == EditorKind::Ui {
                state.view_mode = eui_components::ProjectBrowserViewMode::List;
            }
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

    let ui_before = fixture
        .app
        .editor_documents
        .active_ui_views()
        .and_then(|views| views.inspector_snapshot());

    fn scroll_viewport(widget: &dyn Widget, found: &mut Option<math::Rect>) {
        if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>() {
            if scroll.content().is_some_and(|content| {
                content.bounds().height() > scroll.viewport_rect().height() + 100.
            }) {
                *found = Some(scroll.viewport_rect());
                return;
            }
        }
        widget.visit_all_children(&mut |child| scroll_viewport(child, found));
    }
    let bounds = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.ids.project_browser, |widget| {
            let mut found = None;
            scroll_viewport(widget, &mut found);
            found.expect("tall asset view")
        })
        .unwrap();
    let point = (bounds.min + bounds.max) * 0.5;
    let mut collector = input::UiInputCollector::default();
    collector.pointer_moved(point);
    for index in 0..6 {
        collector.scroll(Vec2::new(0., if index % 2 == 0 { -140. } else { 140. }));
        let input = collector.next_frame_with_delta(None, 1. / 60.);
        let frame = fixture.app.update(&input, SIZE);
        let layouts = frame.timings.layout_passes;
        fixture.app.process_frame(frame, SIZE);
        assert_eq!(
            layouts, 0,
            "plain scrolling with active {kind:?} must not relayout the Workbench"
        );
    }
    if let Some(before) = ui_before {
        let after = fixture
            .app
            .editor_documents
            .active_ui_views()
            .unwrap()
            .inspector_snapshot()
            .unwrap();
        assert_eq!(
            (
                after.root,
                after.revision,
                after.selected,
                after.selected_nodes,
                after.geometry
            ),
            (
                before.root,
                before.revision,
                before.selected,
                before.selected_nodes,
                before.geometry
            ),
            "Browser scroll must not retarget or reinstall the UI author/Inspector"
        );
    }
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
