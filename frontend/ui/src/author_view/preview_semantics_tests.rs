use super::*;
use ui_editor::layout_document::{LayoutBudget, LayoutDocument, UiLayoutNode};

fn fixture() -> (UiAuthorViews, eui::UiRuntime, UiNodeId, UiNodeId) {
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut document = LayoutDocument::new("AX", UiLayoutNode::new("OverlayPanel"));
    let root = document.root;
    let mut input = UiLayoutNode::new("TextInput");
    input.name = "account".into();
    input.text = "original".into();
    let node = document
        .add_node(
            root,
            0,
            input,
            document.default_slot(root, &registry).unwrap(),
            &registry,
            budget,
        )
        .unwrap();
    let mut password = UiLayoutNode::new("TextInput");
    password.name = "password".into();
    password.text = "secret".into();
    password.attributes.insert("password".into(), "true".into());
    let secret = document
        .add_node(
            root,
            1,
            password,
            document.default_slot(root, &registry).unwrap(),
            &registry,
            budget,
        )
        .unwrap();
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(document)), 7);
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.set_preview_host_window_focused(true);
    let scene = eui::UiScene::from_boxed(views.canvas_widget());
    let mut runtime = eui::UiRuntime::new(scene);
    runtime.update(Vec2::new(500., 300.));
    (views, runtime, node, secret)
}
fn virtual_target(views: &UiAuthorViews, runtime: &eui::UiRuntime, source: UiNodeId) -> WidgetId {
    let state = views.state.borrow();
    let preview = state.preview.as_ref().unwrap();
    let observation = preview.observe_automation().unwrap();
    let node = observation
        .nodes
        .iter()
        .find(|node| node.source == source)
        .unwrap();
    let canvas = views.canvas_widget_id(runtime.scene()).unwrap();
    runtime
        .scene()
        .with_widget(canvas, |widget| {
            virtual_id(
                widget.as_any().downcast_ref::<AuthorView>().unwrap(),
                &state,
                preview.geometry().unwrap().generation,
                node,
            )
        })
        .unwrap()
}

#[test]
fn native_preview_proxy_maps_clip_and_pan_zoom_and_protects_passwords() {
    let (views, mut runtime, node, secret) = fixture();
    {
        let mut s = views.state.borrow_mut();
        s.canvas.pan = Vec2::new(15., 9.);
        s.canvas.zoom = 1.5;
        s.epoch += 1;
    }
    runtime.update(Vec2::new(500., 300.));
    let id = virtual_target(&views, &runtime, node);
    let secret_id = virtual_target(&views, &runtime, secret);
    let tree = runtime.scene().semantics_tree().unwrap();
    let input = tree.find(id).unwrap();
    let password = tree.find(secret_id).unwrap();
    let inner = views.observe_preview_automation().unwrap();
    let entry = inner
        .nodes
        .iter()
        .find(|entry| entry.source == node)
        .unwrap();
    let (bounds, pan, zoom) = views.preview_canvas_transform();
    let uncut = Rect::from_min_max(
        bounds.min + pan + entry.bounds.min * zoom,
        bounds.min + pan + entry.bounds.max * zoom,
    );
    let clip = Rect::from_min_max(
        bounds.min + pan + entry.clip.min * zoom,
        bounds.min + pan + entry.clip.max * zoom,
    );
    assert_eq!(input.bounds, intersect(uncut, intersect(clip, bounds)));
    assert!(password.semantics.sensitive);
    assert!(password.semantics.value.is_none());
    assert!(password.semantics.text_selection.is_none());
    assert!(!format!("{tree:?}").contains("secret"));
}

#[test]
fn native_preview_proxy_routes_real_semantics_and_rejects_rebuilt_or_design_targets() {
    let (views, mut runtime, node, _) = fixture();
    let author = views.state.borrow().document.as_ref().unwrap().clone();
    let revision = views.state.borrow().revision;
    let id = virtual_target(&views, &runtime, node);
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: id,
        action: eui::SemanticsAction::SetValue("runtime only".into()),
    });
    runtime.update(Vec2::new(500., 300.));
    assert_eq!(
        views
            .observe_preview_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|entry| entry.source == node)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("runtime only")
    );
    assert!(views.drain_actions().is_empty());
    assert_eq!(views.state.borrow().revision, revision);
    assert_eq!(
        views.state.borrow().document.as_ref().unwrap().as_ref(),
        author.as_ref()
    );
    let old = virtual_target(&views, &runtime, node);
    views.set_document(Some(author.clone()), revision + 1);
    runtime.update(Vec2::new(500., 300.));
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: old,
        action: eui::SemanticsAction::SetValue("stale".into()),
    });
    runtime.update(Vec2::new(500., 300.));
    assert_eq!(
        views
            .observe_preview_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|entry| entry.source == node)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("original")
    );
    views.activate_titlebar_mode(UiAuthorMode::Design);
    runtime.update(Vec2::new(500., 300.));
    let tree = runtime.scene().semantics_tree().unwrap();
    assert!(tree.find(old).is_none());
}

#[test]
fn native_preview_proxy_scrolls_inner_content_without_stealing_focus_and_disables_on_host_blur() {
    let registry = WidgetFactoryRegistry::default();
    let budget = LayoutBudget::default();
    let mut document = LayoutDocument::new("scroll", UiLayoutNode::new("ScrollView"));
    let root = document.root;
    let body = UiLayoutNode::new("VBox");
    let body_id = body.id;
    let slot = document.default_slot(root, &registry).unwrap();
    document
        .nodes
        .get_mut(&root)
        .unwrap()
        .children
        .push(ui_editor::layout_document::ChildLink {
            public_slot: None,
            child: body_id,
            slot,
        });
    document.nodes.insert(body_id, body);
    let mut last = body_id;
    for i in 0..30 {
        let mut child = UiLayoutNode::new("Label");
        child.name = format!("row{i}");
        child.text = format!("Row {i}");
        last = document
            .add_node(
                body_id,
                i,
                child,
                document.default_slot(body_id, &registry).unwrap(),
                &registry,
                budget,
            )
            .unwrap();
    }
    let views = UiAuthorViews::new();
    views.set_document(Some(Arc::new(document)), 0);
    views.activate_titlebar_mode(UiAuthorMode::Preview);
    views.set_preview_host_window_focused(true);
    let mut runtime = eui::UiRuntime::new(eui::UiScene::from_boxed(views.canvas_widget()));
    runtime.update(Vec2::new(200., 100.));
    {
        let mut s = views.state.borrow_mut();
        s.canvas.pan = Vec2::ZERO;
        s.canvas.zoom = 1.;
        s.epoch += 1;
    }
    runtime.update(Vec2::new(200., 100.));
    let before = views.observe_preview_automation().unwrap();
    assert!(
        !before
            .nodes
            .iter()
            .find(|n| n.source == last)
            .unwrap()
            .visible
    );
    let id = virtual_target(&views, &runtime, last);
    let focused = runtime.scene().focused_widget();
    let preview_focused = views.state.borrow().preview_input.focused;
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: id,
        action: eui::SemanticsAction::ScrollIntoView,
    });
    runtime.update(Vec2::new(200., 100.));
    assert!(
        views
            .observe_preview_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.source == last)
            .unwrap()
            .visible
    );
    assert_eq!(runtime.scene().focused_widget(), focused);
    assert_eq!(views.state.borrow().preview_input.focused, preview_focused);
    assert!(views.drain_actions().is_empty());
    views.set_preview_host_window_focused(false);
    runtime.update(Vec2::new(200., 100.));
    let id = virtual_target(&views, &runtime, last);
    assert!(
        !runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .enabled
    );
    views.set_document(None, 1);
    runtime.update(Vec2::new(200., 100.));
    assert!(runtime.scene().semantics_tree().unwrap().find(id).is_none());
}

#[test]
fn native_preview_proxy_first_edit_after_other_focus_survives_identical_remeasurement() {
    let (views, old_runtime, node, _) = fixture();
    drop(old_runtime);
    let mut root = eui::VBox::new();
    let other = root.push(eui::TextInput::new());
    root.push(AuthorView::new(Kind::Canvas, views.state.clone()));
    let mut runtime = eui::UiRuntime::new(eui::UiScene::new(root));
    let size = Vec2::new(600., 500.);
    runtime.update(size);
    runtime.focus_widget(other);
    runtime.update(size);
    assert_eq!(runtime.scene().focused_widget(), Some(other));
    let id = virtual_target(&views, &runtime, node);
    let before = views.observe_preview_automation().unwrap();
    {
        let mut state = views.state.borrow_mut();
        let viewport = state.canvas.viewport;
        let preview = state.preview.as_mut().unwrap();
        preview.with_scene_mut(|_| {});
        preview.arrange(viewport).unwrap();
    }
    let after = views.observe_preview_automation().unwrap();
    assert_ne!(
        before.generation, after.generation,
        "MCP lease stays strict"
    );
    assert_eq!(
        id,
        virtual_target(&views, &runtime, node),
        "Native object stays stable for identical bounds"
    );
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: id,
        action: eui::SemanticsAction::SetValue("first edit".into()),
    });
    runtime.update(size);
    assert_eq!(
        views
            .observe_preview_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.source == node)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("first edit")
    );
    assert!(views.drain_actions().is_empty());
    let old = virtual_target(&views, &runtime, node);
    views.set_zoom_factor(1.5);
    runtime.update(size);
    assert_ne!(old, virtual_target(&views, &runtime, node));
    runtime.perform_semantics_action(eui::SemanticsActionRequest {
        target: old,
        action: eui::SemanticsAction::SetValue("stale geometry".into()),
    });
    runtime.update(size);
    assert_eq!(
        views
            .observe_preview_automation()
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.source == node)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("first edit")
    );
}
