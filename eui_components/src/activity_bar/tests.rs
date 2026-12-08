use eui::{
    EventState, IconRef, IconRequestCollector, OverlayKind, OverlayPointerPolicy, PointerState,
    UiActionKind, UiInput, UiScene, Widget, WidgetSurface,
};

use super::*;

#[test]
fn refresh_audit_same_presentation_keeps_the_clean_mesh_and_actual_change_paints() {
    let mut bar = ActivityBar::new();
    bar.add_item(ActivityItem::new(
        "project",
        "Project",
        ActivityIcon::glyph("P"),
    ));
    let id = bar.id();
    let mut scene = UiScene::new(bar);
    let size = Vec2::new(48., 480.);
    scene.update(size, UiInput::default());
    scene.with_widget_mut_preserving_structure(id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<ActivityBar>()
                .unwrap()
                .set_item_presentation("project", "Project", ActivityIcon::glyph("P"))
        );
    });
    let unchanged = scene.update(size, UiInput::default());
    assert_eq!(unchanged.timings.layout_passes, 0);
    assert!(unchanged.timings.base_mesh_reused);
    scene.with_widget_mut_preserving_structure(id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<ActivityBar>()
                .unwrap()
                .set_item_presentation("project", "Files", ActivityIcon::glyph("F"))
        );
    });
    let changed = scene.update(size, UiInput::default());
    assert_eq!(changed.timings.layout_passes, 0);
    assert!(changed.mesh_changed);
    assert!(!changed.timings.base_mesh_reused);
    assert_eq!(
        scene.with_widget(id, |widget| widget
            .as_any()
            .downcast_ref::<ActivityBar>()
            .unwrap()
            .items[0]
            .label
            .clone()),
        Some("Files".into())
    );
}

fn item(key: &str, group: ActivityGroup) -> ActivityItem {
    ActivityItem::new(key, key, ActivityIcon::glyph("■")).with_group(group)
}

#[test]
fn icon_collection_prepares_visible_items_but_not_overflow_entries() {
    let mut bar = ActivityBar::new();
    for key in ["explorer", "search", "settings"] {
        bar.add_item(ActivityItem::new(
            key,
            key,
            ActivityIcon::Ref(IconRef::parse(format!("test/{key}")).unwrap()),
        ));
    }
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 96.0));
    let mut requests = IconRequestCollector::new(bar.bounds(), 2.0);
    bar.collect_icon_requests(&mut requests);
    assert_eq!(requests.len(), 1);
    assert_eq!(bar.overflow_keys.len(), 2);
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 192.0));
    let mut requests = IconRequestCollector::new(bar.bounds(), 2.0);
    bar.collect_icon_requests(&mut requests);
    assert_eq!(requests.len(), 3);
}

#[test]
fn standard_geometry_groups_primary_and_global_actions() {
    let mut bar = ActivityBar::new();
    bar.add_item(item("explorer", ActivityGroup::Primary));
    bar.add_item(item("search", ActivityGroup::Primary));
    bar.add_item(item("settings", ActivityGroup::Global));
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 240.0));

    assert_eq!(bar.bounds.width(), 48.0);
    assert_eq!(bar.item_bounds[0].unwrap().height(), 48.0);
    assert_eq!(bar.item_bounds[2].unwrap().max.y, 240.0);
}

#[test]
fn clicking_the_active_item_toggles_sidebar_visibility() {
    let mut bar = ActivityBar::new();
    bar.add_item(item("explorer", ActivityGroup::Primary));
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 120.0));
    bar.set_active_key(Some("explorer"));

    let actions = bar.activate_index(0);
    assert_eq!(actions[0].kind, UiActionKind::Collapsed);
    assert!(!bar.sidebar_visible());
    let actions = bar.activate_index(0);
    assert_eq!(actions[0].kind, UiActionKind::Expanded);
    assert!(bar.sidebar_visible());
}

#[test]
fn dragging_vertical_item_reorders_without_activating_it() {
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new("a", "A", ActivityIcon::glyph("A")));
    activity.add_item(ActivityItem::new("b", "B", ActivityIcon::glyph("B")));
    activity.add_item(ActivityItem::new("c", "C", ActivityIcon::glyph("C")));
    let id = activity.id();
    let size = Vec2::new(48.0, 260.0);
    let mut scene = UiScene::new(activity);
    scene.update(size, UiInput::default());
    let (start, target) = scene
        .with_widget(id, |widget| {
            let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
            let first = activity.item_bounds[0].unwrap();
            let third = activity.item_bounds[2].unwrap();
            ((first.min + first.max) * 0.5, (third.min + third.max) * 0.5)
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let move_frame = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(move_frame.actions.is_empty());
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .drag
                .is_some())
            .unwrap()
    );
    let drag_overlay = scene
        .with_widget(id, |widget| widget.overlay_descriptor())
        .flatten()
        .unwrap();
    assert_eq!(drag_overlay.kind, OverlayKind::DragPreview);
    assert!(!drag_overlay.portal);
    assert_eq!(
        drag_overlay.pointer_policy,
        OverlayPointerPolicy::PassThrough
    );
    let release = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert!(
        release
            .actions
            .iter()
            .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
    );
    assert!(!release.actions.iter().any(|action| {
        action.source == id && action.kind == UiActionKind::SelectionChanged
    }));
    let state = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .state()
        })
        .unwrap();
    assert_eq!(state.item_order, vec!["b", "c", "a"]);
    assert!(state.active_key.is_none());
}

#[test]
fn click_candidate_still_activates_when_drag_threshold_is_not_crossed() {
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new("a", "A", ActivityIcon::glyph("A")));
    activity.add_item(ActivityItem::new("b", "B", ActivityIcon::glyph("B")));
    activity.set_active_key(Some("a"));
    let id = activity.id();
    let size = Vec2::new(48.0, 180.0);
    let mut scene = UiScene::new(activity);
    scene.update(size, UiInput::default());
    let target = scene
        .with_widget(id, |widget| {
            let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
            let bounds = activity.item_bounds_for_key("b").unwrap();
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let released = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert!(released.actions.iter().any(|action| {
        action.source == id && action.kind == UiActionKind::SelectionChanged
    }));
    assert_eq!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .active_key()
                .map(str::to_owned))
            .flatten()
            .as_deref(),
        Some("b")
    );
}

#[test]
fn overflow_keeps_the_active_item_visible() {
    let mut bar = ActivityBar::new();
    for key in ["one", "two", "three", "four"] {
        bar.add_item(item(key, ActivityGroup::Primary));
    }
    bar.set_active_key(Some("four"));
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 144.0));

    let active = bar
        .items
        .iter()
        .position(|item| item.key == "four")
        .unwrap();
    assert!(bar.item_bounds[active].is_some());
    assert!(bar.overflow_bounds.is_some());
    assert!(!bar.overflow_keys.is_empty());
}

#[test]
fn state_round_trip_restores_order_visibility_and_pin_status() {
    let mut bar = ActivityBar::new();
    bar.add_item(item("explorer", ActivityGroup::Primary));
    bar.add_item(item("search", ActivityGroup::Primary));
    bar.set_active_key(Some("search"));
    bar.set_visible("explorer", false);
    bar.set_pinned("search", false);
    let state = bar.state();

    let mut restored = ActivityBar::new();
    restored.add_item(item("explorer", ActivityGroup::Primary));
    restored.add_item(item("search", ActivityGroup::Primary));
    restored.restore_state(&state);

    assert_eq!(restored.state(), state);
}

#[test]
fn item_presentation_updates_without_changing_its_stable_key() {
    let mut bar = ActivityBar::new();
    bar.add_item(ActivityItem::new(
        "container",
        "OLD",
        ActivityIcon::glyph("O"),
    ));

    assert!(bar.set_item_presentation("container", "NEW", ActivityIcon::glyph("N")));

    let item = bar
        .items()
        .iter()
        .find(|item| item.key == "container")
        .unwrap();
    assert_eq!(item.key, "container");
    assert_eq!(item.label, "NEW");
    assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "N"));
}

#[test]
fn declarative_size_patch_keeps_activity_bar_theme_managed() {
    let mut bar = ActivityBar::new();
    bar.apply_style_patch(ActivityBarStylePatch {
        width: Some(52.0),
        item_height: Some(44.0),
        icon_size: Some(22.0),
    });
    let light = eui::Theme::light();
    bar.apply_theme(&light);

    assert_eq!(bar.style().width, 52.0);
    assert_eq!(bar.style().item_height, 44.0);
    assert_eq!(bar.style().icon_size, 22.0);
    assert_eq!(bar.style().background, light.palette.surface);
    assert_eq!(bar.style().inactive_foreground, light.palette.muted);
}

#[test]
fn secondary_click_opens_the_item_context_menu_through_the_scene() {
    let mut bar = ActivityBar::new();
    let id = bar.id();
    bar.add_item(item("explorer", ActivityGroup::Primary));
    let mut scene = UiScene::new(bar);
    scene.render(Vec2::new(48.0, 120.0));
    let pointer = PointerState {
        position: Vec2::new(24.0, 24.0),
        pressed: false,
        released: false,
    };
    scene.update(
        Vec2::new(48.0, 120.0),
        UiInput {
            pointer: Some(pointer),
            secondary_pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        Vec2::new(48.0, 120.0),
        UiInput {
            pointer: Some(pointer),
            secondary_pointer_released: true,
            ..UiInput::default()
        },
    );

    assert!(
        scene.with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<ActivityBar>()
                .is_some_and(|bar| matches!(bar.popup, Some(ActivityPopup::Context { .. })))
        }) == Some(true)
    );
}

#[test]
fn vertical_keyboard_navigation_activates_the_focused_item() {
    let mut bar = ActivityBar::new();
    bar.add_item(item("explorer", ActivityGroup::Primary));
    bar.add_item(item("search", ActivityGroup::Primary));
    bar.layout(Vec2::ZERO, Vec2::new(48.0, 120.0));
    bar.focused = Some(0);

    let update = bar.apply_event_state(EventState {
        focus: true,
        focus_visible: true,
        text_edit: Some(eui::TextEditState {
            move_down: 1,
            submit: true,
            ..eui::TextEditState::default()
        }),
        ..EventState::default()
    });

    assert_eq!(bar.active_key(), Some("search"));
    assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
}
