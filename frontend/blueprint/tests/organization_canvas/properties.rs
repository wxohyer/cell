//! Real retained opening/confirmation controls, with the same typed value actions
//! emitted by the numeric fields and ColorPicker. No test writes a view Draft.
use super::*;
use eui::{UiAction, UiActionKind, UiActionValue, WidgetId};

fn find_widget(
    root: &dyn Widget,
    predicate: &dyn Fn(&dyn Widget) -> bool,
) -> Option<(WidgetId, Rect)> {
    if predicate(root) {
        return Some((root.id(), root.bounds()));
    }
    let mut found = None;
    root.visit_children(&mut |child| {
        if found.is_none() {
            found = find_widget(child, predicate);
        }
    });
    found
}
fn text_field(scene: &eui::UiScene, value: &str) -> (WidgetId, Rect) {
    find_widget(scene.root(), &|widget| {
        widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .is_some_and(|input| input.text() == value)
    })
    .expect("visible numeric Draft field")
}
fn button_id(scene: &eui::UiScene, label: &str) -> WidgetId {
    find_widget(scene.root(), &|widget| {
        widget
            .as_any()
            .downcast_ref::<eui::Button>()
            .is_some_and(|button| button.label() == label)
    })
    .unwrap()
    .0
}
fn replace_number(
    views: &BlueprintViews,
    scene: &mut eui::UiScene,
    before: &str,
    after: &str,
) -> WidgetId {
    scene.render(SIZE);
    let (id, bounds) = text_field(scene, before);
    assert!(bounds.width() >= 30. && bounds.height() >= 20.);
    assert!(
        bounds.min.x >= 0.
            && bounds.min.y >= 0.
            && bounds.max.x <= SIZE.x
            && bounds.max.y <= SIZE.y
    );
    let point = (bounds.min + bounds.max) * 0.5;
    pointer(
        views,
        scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        views,
        scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    assert!(
        views.handle_action(
            &UiAction::new(id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(after.into()))
        )
    );
    views.invalidate_changed_views(scene);
    scene.render(SIZE);
    assert_eq!(
        text_field(scene, after).0,
        id,
        "value changes retain the focused field identity"
    );
    assert!(
        views.take_edit_actions().is_empty(),
        "field input is only a Draft"
    );
    id
}
fn property_fixture(
    group: bool,
) -> (
    BlueprintViews,
    eui::UiScene,
    Arc<BlueprintEditor>,
    blueprint_editor::PresentationId,
) {
    let (mut doc, nodes) = document();
    let id = new_presentation_id();
    let operation = if group {
        OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "property-group".into(),
                members: nodes[..1].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        }
    } else {
        OrganizationOperation::PutComment {
            comment: CommentBox {
                id,
                title: "property-comment".into(),
                members: nodes[..1].to_vec(),
                position: [16., 36.],
                size: [400., 300.],
                color: [0.201, 0.403, 0.501, 0.219],
            },
        }
    };
    apply_organization(&mut doc, &operation).unwrap();
    let (views, mut scene, source) = fixture(doc, &[]);
    let geometry = views.canvas_geometry().unwrap();
    let point = geometry.origin
        + if group {
            Vec2::new(80., 96.)
        } else {
            Vec2::new(36., 46.)
        } * geometry.scale;
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    assert!(
        views.take_edit_actions().is_empty(),
        "picking a region cannot modify the author"
    );
    click(&views, &mut scene, "尺寸/颜色");
    assert!(
        views.has_unconfirmed_draft(&scene),
        "properties must be reachable from the retained toolbar"
    );
    assert!(
        views.has_active_interaction(&scene),
        "autosave must see a properties Draft"
    );
    assert!(views.take_edit_actions().is_empty());
    (views, scene, source, id)
}
fn next_context(mut context: BlueprintEditContext) -> BlueprintEditContext {
    context.document_revision += 1;
    context.project_revision =
        cell_project::ProjectRevision::new(context.project_revision.value() + 1);
    context
}

#[test]
fn comment_size_and_color_are_drafts_until_one_real_confirm() {
    let (views, mut scene, source, id) = property_fixture(false);
    let before = source.to_graph_data().unwrap();
    replace_number(&views, &mut scene, "400", "512");
    replace_number(&views, &mut scene, "300", "224");
    let picker = find_widget(scene.root(), &|widget| {
        widget.as_any().is::<eui::ColorPicker>()
    })
    .unwrap()
    .0;
    let rgba = [50, 100, 180, 127];
    assert!(
        views.handle_action(
            &UiAction::new(picker, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Color { rgba, source: None })
        )
    );
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(source.to_graph_data().unwrap(), before);
    let stale_apply = UiAction::new(button_id(&scene, "确认属性"), UiActionKind::Activated);
    click(&views, &mut scene, "确认属性");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutComment { comment },
    } = &edits[0].kind
    else {
        panic!("one typed comment update required")
    };
    let original = &source.presentation.comments[&id];
    assert_eq!(comment.id, id);
    assert_eq!(comment.size, [512., 224.]);
    assert_eq!(comment.color, rgba.map(|channel| f32::from(channel) / 255.));
    assert_eq!(
        (&comment.title, comment.position, &comment.members),
        (&original.title, original.position, &original.members)
    );
    assert_eq!(source.to_graph_data().unwrap(), before);
    assert!(!views.has_unconfirmed_draft(&scene));
    views.handle_action(&stale_apply);
    assert!(
        views.take_edit_actions().is_empty(),
        "duplicate confirmation cannot submit twice"
    );
}

#[test]
fn group_size_confirmation_preserves_real_members_identity_and_parent() {
    let (views, mut scene, source, id) = property_fixture(true);
    let before = source.to_graph_data().unwrap();
    replace_number(&views, &mut scene, "240", "360");
    replace_number(&views, &mut scene, "110", "150");
    assert_eq!(source.to_graph_data().unwrap(), before);
    click(&views, &mut scene, "确认属性");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::Collapse { group },
    } = &edits[0].kind
    else {
        panic!("one typed group presentation update required")
    };
    let mut expected = source.presentation.groups[&id].clone();
    expected.size = [360., 150.];
    assert_eq!(*group, expected);
    assert_eq!(source.to_graph_data().unwrap(), before);
    assert!(!views.has_unconfirmed_draft(&scene));
}

#[test]
fn properties_cancel_discards_size_color_and_retires_old_control_events() {
    for group in [false, true] {
        let (views, mut scene, source, _) = property_fixture(group);
        let before = source.to_graph_data().unwrap();
        let width = replace_number(&views, &mut scene, if group { "240" } else { "400" }, "512");
        if !group {
            replace_number(&views, &mut scene, "0.219", "0.8");
        }
        let old_apply = UiAction::new(button_id(&scene, "确认属性"), UiActionKind::Activated);
        click(&views, &mut scene, "取消属性");
        assert!(!views.has_unconfirmed_draft(&scene));
        assert!(!views.has_active_interaction(&scene));
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(source.to_graph_data().unwrap(), before);
        click(&views, &mut scene, "尺寸/颜色");
        assert!(views.has_unconfirmed_draft(&scene));
        views.handle_action(&old_apply);
        views.handle_action(
            &UiAction::new(width, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text("999".into())),
        );
        click(&views, &mut scene, "确认属性");
        assert!(
            views.take_edit_actions().is_empty(),
            "a reopened unchanged form cannot inherit retired Draft actions"
        );
        assert!(!views.has_unconfirmed_draft(&scene));
    }
}

#[test]
fn changed_property_target_keeps_draft_and_rejects_confirmation_without_rebase() {
    for group in [false, true] {
        let (views, mut scene, source, id) = property_fixture(group);
        let field = replace_number(&views, &mut scene, if group { "240" } else { "400" }, "512");
        let context = next_context(views.canvas_geometry().unwrap().context);
        let mut changed = (*source).clone();
        if group {
            changed.presentation.groups.get_mut(&id).unwrap().size[0] += 10.;
        } else {
            changed.presentation.comments.get_mut(&id).unwrap().color[0] += 0.1;
        }
        let changed = Arc::new(changed);
        let before = changed.to_graph_data().unwrap();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(changed.clone(), context, None, "conflict".into());
        views.invalidate_changed_views(&mut scene);
        scene.render(SIZE);
        assert_eq!(
            text_field(&scene, "512").0,
            field,
            "conflict must retain both text and field identity"
        );
        assert!(views.confirm_organization_properties().is_err());
        assert!(views.has_unconfirmed_draft(&scene));
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(changed.to_graph_data().unwrap(), before);
        click(&views, &mut scene, "取消属性");
        assert!(!views.has_unconfirmed_draft(&scene));
        assert!(views.take_edit_actions().is_empty());
    }
}

#[test]
fn unrelated_node_scalar_update_renews_only_verified_property_readset() {
    let (views, mut scene, source, _) = property_fixture(false);
    let field = replace_number(&views, &mut scene, "400", "512");
    let context = next_context(views.canvas_geometry().unwrap().context);
    let mut changed = (*source).clone();
    changed.nodes[2].property = NodeProperty::Float(18.);
    let changed = Arc::new(changed);
    views.set_edit_context(Some(context), false, false);
    views.sync_author_snapshot(changed.clone(), context, None, "disjoint".into());
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    assert_eq!(text_field(&scene, "512").0, field);
    click(&views, &mut scene, "确认属性");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].context, context,
        "only an unchanged target proves revision renewal"
    );
    assert_eq!(changed.nodes[2].property, NodeProperty::Float(18.));
}

#[test]
fn unchanged_float_color_and_invalid_size_or_color_never_submit() {
    for group in [false, true] {
        let (views, mut scene, source, _) = property_fixture(group);
        let before = source.to_graph_data().unwrap();
        click(&views, &mut scene, "确认属性");
        assert!(
            views.take_edit_actions().is_empty(),
            "opening ColorPicker cannot quantize author floats"
        );
        assert!(!views.has_unconfirmed_draft(&scene));
        let mut invalid = vec![
            (if group { "240" } else { "400" }, "0"),
            (if group { "240" } else { "400" }, "NaN"),
            (if group { "110" } else { "300" }, "10000001"),
        ];
        if !group {
            invalid.extend([("0.201", "1.1"), ("0.219", "-0.1")]);
        }
        for (before_value, bad) in invalid {
            click(&views, &mut scene, "尺寸/颜色");
            replace_number(&views, &mut scene, before_value, bad);
            click(&views, &mut scene, "确认属性");
            assert!(
                views.has_unconfirmed_draft(&scene),
                "invalid candidate must remain editable"
            );
            assert!(views.take_edit_actions().is_empty());
            assert_eq!(source.to_graph_data().unwrap(), before);
            click(&views, &mut scene, "取消属性");
        }
    }
}
