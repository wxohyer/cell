use super::*;

#[test]
fn realtime_canvas_repaint_keeps_the_author_state_clean() {
    let (views, mut host, _) = canvas_fixture();
    let viewport = Vec2::new(960., 720.);
    host.update(viewport, Default::default());
    let id = views.canvas_widget_id(&host).unwrap();
    let before = views.state.borrow().revision;

    assert!(views.request_canvas_repaint(&mut host));
    assert!(host.with_widget(id, |canvas| canvas.is_dirty()).unwrap());
    host.update(viewport, Default::default());
    assert!(!host.with_widget(id, |canvas| canvas.is_dirty()).unwrap());
    assert_eq!(views.state.borrow().revision, before);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn render_surface_inspector_confirms_once_and_updates_the_embedded_scene_in_place() {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectEditCursor, ProjectRevision};
    use cell_semantics::SemanticValue;
    const FIELD: &str = crate::inspector_schema::RENDER_SURFACE_FIELD;
    let (views, mut host, button) = canvas_fixture();
    let viewport = Vec2::new(960., 720.);
    host.set_surface_cache_enabled(false);
    host.update(viewport, Default::default());
    views.set_selection(Some(button));
    assert!(views.inspector_field(FIELD).is_none());
    let original = views.state.borrow().document.as_ref().unwrap().clone();
    views.set_selection(Some(original.root));
    let field = views.inspector_field(FIELD).unwrap();
    assert_eq!(field.value, "direct");
    assert!(!field.attribute.unwrap().resettable);
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), FIELD, "cached")
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 7 }]
        if edits.len() == 1 && edits[0].node == original.root
        && edits[0].property == FIELD && edits[0].value == SemanticValue::Text("cached".into())));
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
    assert!(host.surface_plans().is_empty());

    let before = original.nodes[&original.root].clone();
    drop(original);
    let mut after = before.clone();
    after
        .attributes
        .insert("render-surface".into(), "cached".into());
    let mut ids = SequenceIdGenerator::new(183_526_200);
    let cursor = ProjectEditCursor {
        session: ids.generate(),
        seq: 7,
    };
    let next = ProjectEditCursor { seq: 8, ..cursor };
    views.bind_author_cursor(Some(cursor));
    let receipt = crate::UiPropertyReceipt {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(7),
        before_revision: 7,
        after_revision: 8,
        before_cursor: cursor,
        after_cursor: next,
        nodes: vec![crate::UiPropertyNodePatch {
            before: before.clone(),
            after: after.clone(),
        }],
    };
    let inner_root = views
        .state
        .borrow()
        .preview
        .as_ref()
        .unwrap()
        .scene()
        .root()
        .id();
    assert!(views.apply_property_receipt(&receipt));
    views.invalidate_changed_views(&mut host);
    host.update(viewport, Default::default());
    assert!(
        host.surface_plans()
            .iter()
            .any(|plan| plan.owner == inner_root)
    );
    assert!(
        views
            .state
            .borrow()
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .surface_plans()
            .is_empty()
    );
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "cached");
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), FIELD)
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 8 }]
        if edits.len() == 1 && edits[0].property == FIELD && edits[0].value == SemanticValue::Null));
    let clear = crate::UiPropertyReceipt {
        before_revision: 8,
        after_revision: 9,
        before_cursor: next,
        after_cursor: ProjectEditCursor { seq: 9, ..cursor },
        nodes: vec![crate::UiPropertyNodePatch {
            before: after,
            after: before,
        }],
        ..receipt
    };
    assert!(views.apply_property_receipt(&clear));
    views.invalidate_changed_views(&mut host);
    host.update(viewport, Default::default());
    assert!(host.surface_plans().is_empty());
    assert_eq!(
        views
            .state
            .borrow()
            .preview
            .as_ref()
            .unwrap()
            .scene()
            .root()
            .id(),
        inner_root
    );
    assert_eq!(views.inspector_field(FIELD).unwrap().value, "direct");
}

#[test]
fn single_leaf_attribute_preflights_without_cloning_the_layout() {
    use ui_editor::owning_working::{author_work_stats, reset_author_work_stats, stop_author_work_stats};
    let (views, _, button) = canvas_fixture();
    views.set_selection(Some(button));
    let lease = inspector_lease(&views);
    reset_author_work_stats();
    let result = views.submit_inspector_field(lease, "attribute.enabled", "false");
    let work = author_work_stats();
    stop_author_work_stats();
    assert!(result.unwrap());
    assert_eq!(work.full_layout_clones, 0);
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, .. }] if edits.len() == 1 && edits[0].node == button));
}

#[test]
fn typed_input_attributes_preserve_whitespace_and_confirm_current_read_only_without_mutation() {
    let (views, _, node) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&node).unwrap().tag = "TextInput".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("read-only".into(), "true".into());
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 10);
    views.set_selection(Some(node));
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.read-only", "false")
            .unwrap()
    );
    let actions = views.drain_actions();
    let [
        UiAuthorAction::SetProperties {
            edits,
            revision: 10,
        },
    ] = actions.as_slice()
    else {
        panic!("one batch expected")
    };
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].property, "attribute.read-only");
    assert_eq!(
        edits[0].value,
        cell_semantics::SemanticValue::Text("false".into())
    );
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), "attribute.read-only")
            .unwrap()
    );
    assert!(matches!(views.drain_actions().as_slice(),
        [UiAuthorAction::SetProperties { edits, revision: 10 }]
        if edits.len() == 1 && edits[0].property == "attribute.read-only"
            && edits[0].value == cell_semantics::SemanticValue::Null));
    assert!(
        views
            .submit_inspector_field(
                inspector_lease(&views),
                "attribute.placeholder",
                "  多个值  "
            )
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Text("  多个值  ".into()))
    );
    assert!(
        !views
            .submit_inspector_field(inspector_lease(&views), "attribute.bind", "secret")
            .unwrap()
    );
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
    assert_eq!(views.state.borrow().revision, 10);
}

#[test]
fn common_multi_selection_attribute_is_one_batch_and_invalid_candidate_is_not_enqueued() {
    let (views, _, first) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&first).unwrap().tag = "Label".into();
    document
        .nodes
        .get_mut(&first)
        .unwrap()
        .attributes
        .insert("font-size".into(), "12".into());
    let mut other = ui_editor::layout_document::UiLayoutNode::new("Button");
    let second = other.id;
    other.attributes.insert("font-size".into(), "20".into());
    let slot = *document.layout(first).unwrap();
    document
        .nodes
        .get_mut(&document.root)
        .unwrap()
        .children
        .push(ui_editor::layout_document::ChildLink {
            public_slot: None,
            child: second,
            slot,
        });
    document.nodes.insert(second, other);
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 20);
    views.set_selections(Some(first), vec![first, second]);
    let fields = views.inspector_snapshot().unwrap().fields;
    assert!(
        fields
            .iter()
            .find(|field| field.key == "attribute.font-size")
            .unwrap()
            .mixed
    );
    assert!(!fields.iter().any(|field| field.key == "attribute.type"));
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "30")
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, revision: 20 }] if edits.len() == 2 && edits.iter().all(|edit| edit.property == "attribute.font-size"))
    );
    assert!(
        views
            .submit_inspector_field(inspector_lease(&views), "attribute.font-size", "-2")
            .is_err()
    );
    assert!(views.drain_actions().is_empty());
    assert!(Arc::ptr_eq(
        &original,
        views.state.borrow().document.as_ref().unwrap()
    ));
}

#[test]
fn reset_reveals_css_source_and_theme_update_retains_preview_identity_and_author_revision() {
    let (views, _, node) = canvas_fixture();
    let mut document = (**views.state.borrow().document.as_ref().unwrap()).clone();
    document.nodes.get_mut(&node).unwrap().tag = "Label".into();
    document.nodes.get_mut(&node).unwrap().text = "Theme".into();
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .insert("font-size".into(), "34".into());
    document.stylesheet = "Label { font-size: 21; color: token(color.text); }".into();
    views.set_document(Some(Arc::new(document.clone())), 30);
    views.set_selection(Some(node));
    assert!(
        views
            .reset_inspector_attribute(inspector_lease(&views), "attribute.font-size")
            .unwrap()
    );
    assert!(
        matches!(views.drain_actions().as_slice(), [UiAuthorAction::SetProperties { edits, .. }] if edits[0].value == cell_semantics::SemanticValue::Null)
    );
    document
        .nodes
        .get_mut(&node)
        .unwrap()
        .attributes
        .remove("font-size");
    let original = Arc::new(document);
    views.set_document(Some(original.clone()), 31);
    views.set_selection(Some(node));
    let field = views
        .inspector_snapshot()
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.key == "attribute.font-size")
        .unwrap();
    assert_eq!(field.value, "21");
    assert_eq!(
        field.attribute.unwrap().source,
        crate::inspector_schema::UiInspectorValueSource::CssLiteral
    );
    let (widget, generation) = {
        let state = views.state.borrow();
        let geometry = state.preview.as_ref().unwrap().geometry().unwrap();
        (geometry.nodes[&node].widget, geometry.generation)
    };
    assert!(views.set_theme(eui::Theme::light()).unwrap());
    let state = views.state.borrow();
    let preview = state.preview.as_ref().unwrap();
    assert_eq!(preview.geometry().unwrap().nodes[&node].widget, widget);
    assert!(
        preview
            .geometry()
            .unwrap()
            .generation
            .same_instance(generation)
    );
    preview
        .scene()
        .with_widget(widget, |widget| {
            let label = widget.as_any().downcast_ref::<eui::Label>().unwrap();
            assert_eq!(label.style().font_size, 21.);
            assert_eq!(label.style().text_color, eui::Theme::light().palette.text);
        })
        .unwrap();
    assert_eq!(state.revision, 31);
    assert!(Arc::ptr_eq(&original, state.document.as_ref().unwrap()));
    drop(state);
    assert!(views.drain_actions().is_empty());
}

#[test]
fn canvas_uses_full_origin_independent_of_floating_toolbar() {
    let (views, _, _) = canvas_fixture();
    let mut canvas = AuthorView::new(Kind::Canvas, views.state.clone());
    canvas.arrange_in_slot(Rect::from_min_max(
        Vec2::new(20., 50.),
        Vec2::new(620., 450.),
    ));
    let state = views.state.borrow();
    assert_eq!(
        canvas.point(canvas.bounds.min + state.canvas.pan, &state),
        Vec2::ZERO
    );
    assert_eq!(state.canvas.origin, canvas.bounds.min);
}

#[test]
fn viewport_preset_arranges_preview_and_invalidates_drag_lease_without_document_edit() {
    let (views, mut scene, id) = canvas_fixture();
    let size = Vec2::new(600., 400.);
    let old = views.geometry_generation().unwrap();
    let original = views.state.borrow().document.clone().unwrap();
    scene.update(size, pointer(Vec2::new(40., 39.), true, false));
    views.drain_actions();
    scene.update(size, pointer(Vec2::new(65., 54.), false, false));
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_some()
    );
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::CycleCanvasSize));
    views.invalidate_changed_views(&mut scene);
    scene.update(size, eui::UiInput::default());
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<AuthorView>()
            .unwrap()
            .interaction.drag()
            .is_none()
    );
    assert_ne!(views.geometry_generation(), Some(old));
    {
        let s = views.state.borrow();
        assert_eq!(s.canvas.viewport, Vec2::new(1024., 768.));
        assert_eq!(
            s.preview.as_ref().unwrap().geometry().unwrap().viewport,
            s.canvas.viewport
        );
        assert!(Arc::ptr_eq(&original, s.document.as_ref().unwrap()));
        assert_eq!(s.document.as_ref().unwrap().layout(id), original.layout(id));
    }
    assert!(views.drain_actions().is_empty());
    let lease = views.geometry_generation();
    assert!(views.activate_titlebar_action(UiAuthorToolbarAction::ZoomIn));
    assert_eq!(views.geometry_generation(), lease);
    assert_eq!(views.state.borrow().canvas.viewport, Vec2::new(1024., 768.));
}
#[test]
fn rebinding_existing_sidebar_source_keeps_layout_mesh_and_identity_clean() {
    for kind in [Kind::Hierarchy, Kind::Palette] {
        let (views, _, _) = canvas_fixture();
        let view = AuthorView::new(kind, views.state.clone());
        let id = view.id;
        let mut scene = eui::UiScene::new(view);
        let size = Vec2::new(400., 600.);
        scene.update(size, Default::default());
        for _ in 0..3 {
            views.rebind_sidebars(&mut scene, &[id]);
            let frame = scene.update(size, Default::default());
            assert_eq!(
                frame.timings.layout_passes, 0,
                "same source sidebar must not request layout"
            );
            assert!(
                !frame.mesh_changed,
                "same source sidebar must not invalidate mesh"
            );
            assert_eq!(
                frame.timings.tree_nodes_visited, 0,
                "same source binding must not invalidate the structural index or rescan the tree"
            );
            scene
                .with_widget(id, |widget| {
                    assert!(Rc::ptr_eq(
                        &widget.as_any().downcast_ref::<AuthorView>().unwrap().state,
                        &views.state
                    ))
                })
                .unwrap();
        }
    }
}
#[test]
fn palette_is_a_separate_accessible_view_and_rebind_discards_old_input() {
    let (views, _, _) = canvas_fixture();
    let palette = AuthorView::new(Kind::Palette, views.state.clone());
    let hierarchy = AuthorView::new(Kind::Hierarchy, views.state.clone());
    assert_eq!(palette.semantics_children().len(), 0);
    assert_eq!(
        hierarchy.semantics_children().len(),
        hierarchy.rows(&views.state.borrow()).len() + 3
    );
    let mut hierarchy = hierarchy;
    let id = hierarchy.id;
    hierarchy.keyboard_revision = Some(views.state.borrow().revision);
    let mut scene = eui::UiScene::new(hierarchy);
    let (next, _, _) = canvas_fixture();
    let old_palette_target = palette.palette_controls.as_ref().unwrap().id();
    let mut next_palette = AuthorView::new(Kind::Palette, next.state.clone());
    next_palette.id = palette.id;
    assert!(
        next_palette
            .perform_semantics_action(old_palette_target, &eui::SemanticsAction::Activate)
            .is_none()
    );
    next.rebind_sidebars(&mut scene, &[id]);
    scene
        .with_widget(id, |widget| {
            let view = widget.as_any().downcast_ref::<AuthorView>().unwrap();
            assert!(Rc::ptr_eq(&view.state, &next.state));
            assert!(view.keyboard_revision.is_none());
        })
        .unwrap();
    assert!(!views.state.borrow().chrome.view_ids.contains(&id));
    assert_eq!(
        next.state
            .borrow()
            .chrome
            .view_ids
            .iter()
            .filter(|candidate| **candidate == id)
            .count(),
        1
    );
    let canvas = next.canvas_widget();
    assert!(matches!(
        canvas.as_any().downcast_ref::<AuthorView>().unwrap().kind,
        Kind::Canvas
    ));
    assert!(Rc::ptr_eq(
        &canvas.as_any().downcast_ref::<AuthorView>().unwrap().state,
        &next.state
    ));
}

#[test]
fn palette_uses_author_registry_and_defaults_to_root() {
    let (views, _, _) = canvas_fixture();
    let root = views.state.borrow().document.as_ref().unwrap().root;
    assert_eq!(
        views.state.borrow().resources.palette,
        ui_editor::layout_document::author_widget_tags(
            &ui_editor::layout_document::author_registry()
        )
    );
    let mut scene = eui::UiScene::new(AuthorView::new(Kind::Palette, views.state.clone()));
    // 搜索框、插入目标提示条和首个 Collapse 标题下方的第一张卡片。
    scene.update(
        Vec2::new(260., 500.),
        pointer(Vec2::new(30., 114.), true, false),
    );
    scene.update(
        Vec2::new(260., 500.),
        pointer(Vec2::new(30., 114.), false, true),
    );
    assert!(
        matches!(views.drain_actions().as_slice(),[UiAuthorAction::Create{parent,..}] if *parent==root)
    );
}
