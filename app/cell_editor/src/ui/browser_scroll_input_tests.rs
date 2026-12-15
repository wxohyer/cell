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
    let mut collector = input::UiInputCollector::default();
    for _ in 0..8 {
        let frame = fixture
            .app
            .update(&collector.next_frame_with_delta(None, 0.1), SIZE);
        fixture.app.process_frame(frame, SIZE);
    }

    let ui_before = fixture
        .app
        .editor_documents
        .active_ui_views()
        .and_then(|views| views.inspector_snapshot());

    fn asset_scroll(
        widget: &dyn Widget,
        asset_view: eui::WidgetId,
    ) -> Option<(eui::WidgetId, math::Rect)> {
        if let Some(scroll) = widget.as_any().downcast_ref::<eui::widgets::ScrollView>()
            && scroll
                .content()
                .is_some_and(|child| child.id() == asset_view)
        {
            assert!(scroll.vertical_scroll_range() >= 140.);
            return Some((scroll.id(), scroll.viewport_rect()));
        }
        let mut found = None;
        widget.visit_children(&mut |child| {
            if found.is_none() {
                found = asset_scroll(child, asset_view);
            }
        });
        found
    }
    let (scroll_id, bounds) = fixture
        .app
        .declarative
        .runtime()
        .scene()
        .with_widget(fixture.app.ids.project_browser, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            asset_scroll(widget, browser.asset_view_id()).expect("visible scrollable asset view")
        })
        .unwrap();
    let point = (bounds.min + bounds.max) * 0.5;
    let offset = |app: &CellEditor| {
        app.declarative
            .runtime()
            .scene()
            .with_widget(scroll_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap()
                    .scroll_offset()
                    .y
            })
            .unwrap()
    };
    // A pointer enter can update the scene hover controls. Deliver it before
    // measuring the six wheel inputs so the measured frames contain only scroll.
    collector.pointer_moved(point);
    image_present(
        &mut fixture.app,
        &collector.next_frame_with_delta(None, 1. / 60.),
    );
    image_present(
        &mut fixture.app,
        &collector.next_frame_with_delta(None, 1. / 60.),
    );
    for index in 0..6 {
        let previous = offset(&fixture.app);
        // The collector accepts a logical scroll offset. Start down from the top.
        let delta = if index % 2 == 0 { 140. } else { -140. };
        collector.scroll(Vec2::new(0., delta));
        let input = collector.next_frame_with_delta(None, 1. / 60.);
        let frame = fixture.app.update(&input, SIZE);
        let layouts = frame.timings.layout_passes;
        fixture.app.process_frame(frame, SIZE);
        assert_eq!(
            offset(&fixture.app),
            previous + delta,
            "wheel event {index} must scroll the browser"
        );
        assert_eq!(
            layouts, 0,
            "plain scrolling step {index} with active {kind:?} must not relayout the Workbench"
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
