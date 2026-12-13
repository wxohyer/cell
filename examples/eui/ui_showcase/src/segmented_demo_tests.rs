use super::*;
use eui::{
    SegmentId, SegmentedControl, SegmentedOrientation, SegmentedShape, SegmentedSize,
    SemanticsAction, SemanticsActionRequest, WidgetExt,
};
use input::{UiInputCollector, UiInputKey};

fn segmented<T>(app: &UiShowcase, name: &str, f: impl FnOnce(&SegmentedControl) -> T) -> T {
    app.declarative
        .runtime()
        .scene()
        .with_widget(app.declarative.output().id(name).unwrap(), |widget| {
            f(widget.as_any().downcast_ref::<SegmentedControl>().unwrap())
        })
        .unwrap()
}

fn drive(app: &mut UiShowcase, input: &mut UiInputCollector) -> UiFrame {
    let frame = EuiApplication::update(app, &input.next_frame_with_delta(None, 0.), INITIAL_SIZE);
    EuiApplication::process_frame(app, frame.clone(), INITIAL_SIZE);
    frame
}

fn setup() -> (UiShowcase, UiInputCollector) {
    let mut app = UiShowcase::build();
    app.navigate(3, "Navigation");
    let mut input = UiInputCollector::default();
    drive(&mut app, &mut input);
    (app, input)
}

fn reveal(app: &mut UiShowcase, input: &mut UiInputCollector, name: &str) {
    let id = app.declarative.output().id(name).unwrap();
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::ScrollIntoView,
        });
    let frame = drive(app, input);
    assert!(
        frame.actions.is_empty(),
        "scrolling must not select a segment"
    );
}

fn point(app: &UiShowcase, name: &str, index: Option<usize>) -> Vec2 {
    let id = app.declarative.output().id(name).unwrap();
    let scene = app.declarative.runtime().scene();
    let semantic = scene.semantics_tree().unwrap().find(id).unwrap().bounds;
    let point = scene
        .with_widget(id, |widget| {
            let bounds = if let Some(index) = index {
                let control = widget.as_any().downcast_ref::<SegmentedControl>().unwrap();
                control
                    .segment_bounds(control.segments()[index].id)
                    .unwrap()
            } else {
                widget.bounds()
            };
            (bounds.min + bounds.max) * 0.5 + semantic.min - widget.bounds().min
        })
        .unwrap();
    assert_eq!(scene.hit_test_widget(point), Some(id), "{name} {index:?}");
    point
}

fn click(
    app: &mut UiShowcase,
    input: &mut UiInputCollector,
    name: &str,
    index: Option<usize>,
) -> UiFrame {
    reveal(app, input, name);
    let p = point(app, name, index);
    input.pointer_moved(p);
    input.primary_pressed();
    input.primary_released();
    let frame = drive(app, input);
    drive(app, input);
    frame
}

fn selections(app: &UiShowcase, frame: &UiFrame, names: &[&str]) -> Vec<usize> {
    let ids: Vec<_> = names
        .iter()
        .map(|name| app.declarative.output().id(name).unwrap())
        .collect();
    frame
        .actions
        .iter()
        .filter_map(|action| {
            if ids.contains(&action.source) && action.kind == UiActionKind::SelectionChanged {
                if let UiActionValue::Selection { index, .. } = &action.value {
                    Some(*index)
                } else {
                    panic!("Segmented selection must keep its canonical payload")
                }
            } else {
                None
            }
        })
        .collect()
}

fn controlled_selections(app: &UiShowcase, frame: &UiFrame) -> Vec<usize> {
    selections(
        app,
        frame,
        &["segmented-demo-controlled", "segmented-demo-mirror"],
    )
}

fn assert_bound(app: &UiShowcase, index: usize) {
    assert_eq!(
        app.declarative.view_model()["segmented.value"],
        UiValue::Number(index as f64)
    );
    for name in ["segmented-demo-controlled", "segmented-demo-mirror"] {
        assert_eq!(
            segmented(app, name, SegmentedControl::selected_index),
            Some(index)
        );
    }
}

fn item_ids(app: &UiShowcase, name: &str) -> Vec<SegmentId> {
    segmented(app, name, |control| {
        control.segments().iter().map(|item| item.id).collect()
    })
}

fn tap(app: &mut UiShowcase, input: &mut UiInputCollector, key: UiInputKey) -> UiFrame {
    input.key_input(key.clone(), true, false);
    let down = drive(app, input);
    input.key_input(key, false, false);
    drive(app, input);
    down
}

#[test]
fn segmented_demo_theme_round_trip_preserves_items_and_layout_configuration() {
    let (mut app, mut input) = setup();
    let before = item_ids(&app, "segmented-demo-controlled");
    for (mode, density) in [
        (ThemeMode::Light, ThemeDensity::Comfortable),
        (ThemeMode::Dark, ThemeDensity::Compact),
        (ThemeMode::Light, ThemeDensity::Comfortable),
    ] {
        app.set_appearance(mode, density);
        drive(&mut app, &mut input);
        let density_bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.density_dropdown, |widget| widget.bounds())
            .unwrap();
        segmented(&app, "theme-selector", |control| {
            if mode == ThemeMode::Light {
                assert_eq!(
                    control.style().background,
                    eui::style::color_from_srgb(245, 245, 245)
                );
            }
            assert_eq!(control.segments().len(), 2);
            assert!(control.is_block());
            let track = control.control_bounds();
            assert!((track.width() - 88.).abs() < 0.001, "{track:?}");
            assert!((track.height() - 32.).abs() < 0.001, "{track:?}");
            assert!(track.max.x <= density_bounds.min.x + 0.001);
            let padding = control
                .style()
                .control_padding
                .x
                .max(0.)
                .min(track.width() * 0.5);
            let first = control.segment_bounds(control.segments()[0].id).unwrap();
            let second = control.segment_bounds(control.segments()[1].id).unwrap();
            assert!((first.width() - second.width()).abs() < 0.001);
            assert!((first.min.x - (track.min.x + padding)).abs() < 0.001);
            assert!((second.max.x - (track.max.x - padding)).abs() < 0.001);
            for (item, expected) in control.segments().iter().zip(["Dark", "Light"]) {
                assert_eq!(item.label, expected);
                assert_eq!(control.display_label(item.id), Some(expected));
            }
        });
        for (name, size) in [
            ("small", SegmentedSize::Small),
            ("medium", SegmentedSize::Medium),
            ("large", SegmentedSize::Large),
        ] {
            assert_eq!(
                segmented(
                    &app,
                    &format!("segmented-demo-{name}"),
                    SegmentedControl::size
                ),
                size
            );
        }
        assert!(segmented(
            &app,
            "segmented-demo-block",
            SegmentedControl::is_block
        ));
        assert_eq!(
            segmented(
                &app,
                "segmented-demo-vertical",
                SegmentedControl::orientation
            ),
            SegmentedOrientation::Vertical
        );
        assert_eq!(
            segmented(&app, "segmented-demo-round", SegmentedControl::shape),
            SegmentedShape::Round
        );
        assert!(!segmented(
            &app,
            "segmented-demo-disabled",
            SegmentedControl::is_enabled
        ));
        assert_eq!(
            segmented(
                &app,
                "segmented-demo-disabled",
                SegmentedControl::selected_index
            ),
            Some(1)
        );
        assert!(!segmented(
            &app,
            "segmented-demo-empty",
            WidgetExt::is_focusable
        ));
        assert!(!segmented(
            &app,
            "segmented-demo-all-disabled",
            WidgetExt::is_focusable
        ));
        segmented(&app, "segmented-demo-icon-only", |control| {
            assert!(
                control
                    .segments()
                    .iter()
                    .all(|item| item.icon.is_some() && item.semantics_label.is_some())
            );
        });
        assert_eq!(item_ids(&app, "segmented-demo-controlled"), before);
        assert_bound(&app, 0);
    }
}

#[test]
fn segmented_demo_number_binding_and_host_updates_preserve_real_change_counts() {
    let (mut app, mut input) = setup();
    let disabled = click(&mut app, &mut input, "segmented-demo-controlled", Some(1));
    assert!(controlled_selections(&app, &disabled).is_empty());
    assert_bound(&app, 0);
    let selected = click(&mut app, &mut input, "segmented-demo-controlled", Some(2));
    assert_eq!(controlled_selections(&app, &selected), vec![2]);
    assert_bound(&app, 2);
    for (name, value) in [("reset", 0), ("host-third", 2), ("reset", 0)] {
        let frame = click(
            &mut app,
            &mut input,
            &format!("segmented-demo-{name}"),
            None,
        );
        assert!(controlled_selections(&app, &frame).is_empty());
        assert_bound(&app, value);
    }
    assert_eq!(
        app.declarative.view_model()["segmented.events"],
        UiValue::Text("受控双分段 · Change 1 · 最后下标 2".into())
    );
    click(&mut app, &mut input, "segmented-demo-disable", None);
    for name in ["segmented-demo-controlled", "segmented-demo-mirror"] {
        assert!(!segmented(&app, name, SegmentedControl::is_enabled));
    }
    click(&mut app, &mut input, "segmented-demo-enable", None);
    let frame = click(&mut app, &mut input, "segmented-demo-mirror", Some(2));
    assert_eq!(controlled_selections(&app, &frame), vec![2]);
    assert_bound(&app, 2);
    assert_eq!(
        app.declarative.view_model()["segmented.events"],
        UiValue::Text("受控双分段 · Change 2 · 最后下标 2".into())
    );
}

#[test]
fn segmented_demo_keyboard_wraps_skips_disabled_and_keeps_activation_single_selection() {
    let (mut app, mut input) = setup();
    let name = "segmented-demo-controlled";
    reveal(&mut app, &mut input, name);
    let id = app.declarative.output().id(name).unwrap();
    app.declarative.runtime_mut().focus_widget(id);
    drive(&mut app, &mut input);
    for (key, index) in [
        (UiInputKey::ArrowRight, 2),
        (UiInputKey::ArrowDown, 0),
        (UiInputKey::ArrowLeft, 2),
        (UiInputKey::ArrowUp, 0),
    ] {
        let frame = tap(&mut app, &mut input, key);
        assert_eq!(controlled_selections(&app, &frame), vec![index]);
        assert_bound(&app, index);
    }
    for key in [UiInputKey::Enter, UiInputKey::Home, UiInputKey::End] {
        let frame = tap(&mut app, &mut input, key);
        assert!(controlled_selections(&app, &frame).is_empty());
        assert_bound(&app, 0);
    }
    input.key_input(UiInputKey::Space, true, false);
    let down = drive(&mut app, &mut input);
    assert!(controlled_selections(&app, &down).is_empty());
    input.key_input(UiInputKey::Space, false, false);
    let up = drive(&mut app, &mut input);
    assert!(controlled_selections(&app, &up).is_empty());
    assert_bound(&app, 0);
}

#[test]
fn segmented_demo_drag_between_items_cancels_instead_of_retargeting_selection() {
    let (mut app, mut input) = setup();
    let name = "segmented-demo-controlled";
    reveal(&mut app, &mut input, name);
    let from = point(&app, name, Some(2));
    let to = point(&app, name, Some(0));
    input.pointer_moved(from);
    input.primary_pressed();
    let down = drive(&mut app, &mut input);
    assert!(controlled_selections(&app, &down).is_empty());
    input.pointer_moved(to);
    input.primary_released();
    let up = drive(&mut app, &mut input);
    assert!(controlled_selections(&app, &up).is_empty());
    assert_bound(&app, 0);
    assert_eq!(
        app.declarative.view_model()["segmented.events"],
        UiValue::Text("受控双分段 · Change 0 · 最后下标 —".into())
    );
    let fresh = click(&mut app, &mut input, name, Some(2));
    assert_eq!(controlled_selections(&app, &fresh), vec![2]);
    assert_bound(&app, 2);
}

#[test]
fn segmented_demo_dynamic_host_mutations_keep_survivor_ids_without_user_events() {
    let (mut app, mut input) = setup();
    let name = "segmented-demo-dynamic";
    let seed = item_ids(&app, name);
    let added = click(&mut app, &mut input, "segmented-demo-add", None);
    assert!(selections(&app, &added, &[name]).is_empty());
    let ids = item_ids(&app, name);
    assert_eq!(ids.len(), 4);
    assert_eq!(&ids[..3], &seed);
    let host = click(&mut app, &mut input, "segmented-demo-last", None);
    assert!(selections(&app, &host, &[name]).is_empty());
    assert_eq!(
        segmented(&app, name, SegmentedControl::selected),
        Some(ids[3])
    );
    let removed = click(&mut app, &mut input, "segmented-demo-remove", None);
    assert!(selections(&app, &removed, &[name]).is_empty());
    assert_eq!(item_ids(&app, name), seed);
    assert_eq!(
        segmented(&app, name, SegmentedControl::selected_index),
        Some(2)
    );
    for _ in 0..3 {
        let frame = click(&mut app, &mut input, "segmented-demo-remove", None);
        assert!(selections(&app, &frame, &[name]).is_empty());
    }
    assert!(item_ids(&app, name).is_empty());
    assert_eq!(segmented(&app, name, SegmentedControl::selected), None);
    click(&mut app, &mut input, "segmented-demo-restore", None);
    assert_eq!(item_ids(&app, name), seed);
    assert_eq!(
        segmented(&app, name, SegmentedControl::selected_index),
        Some(0)
    );
    let selected = click(&mut app, &mut input, name, Some(1));
    assert_eq!(selections(&app, &selected, &[name]), vec![1]);
    assert_eq!(
        app.declarative.view_model()["segmented.dynamic-state"],
        UiValue::Text("动态 3 项 · 当前 1 / Weekly · 用户 Change 1".into())
    );
    assert_eq!(
        app.declarative.view_model()["segmented.events"],
        UiValue::Text("受控双分段 · Change 0 · 最后下标 —".into())
    );
}

#[test]
fn navigation_context_menu_starts_closed_and_real_trigger_preserves_blocking_lifecycle() {
    use crate::native::NavigationContextPreview;
    fn context<T>(app: &UiShowcase, f: impl FnOnce(&NavigationContextPreview) -> T) -> T {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.navigation_native, |widget| {
                f(widget
                    .as_any()
                    .downcast_ref::<NavigationContextPreview>()
                    .unwrap())
            })
            .unwrap()
    }
    fn center(app: &UiShowcase, id: WidgetId) -> Vec2 {
        let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
        let b = tree.find(id).unwrap().bounds;
        (b.min + b.max) * 0.5
    }
    fn pointer_click(app: &mut UiShowcase, input: &mut UiInputCollector, p: Vec2) -> UiFrame {
        input.pointer_moved(p);
        input.primary_pressed();
        input.primary_released();
        let frame = drive(app, input);
        drive(app, input);
        frame
    }
    let (mut app, mut input) = setup();
    assert!(!context(&app, NavigationContextPreview::menu_visible));
    // No test-only dismiss is needed before the page's normal controls can be hit.
    reveal(&mut app, &mut input, "segmented-demo-controlled");
    point(&app, "segmented-demo-controlled", Some(2));
    reveal(&mut app, &mut input, "segmented-demo-add");
    point(&app, "segmented-demo-add", None);
    reveal(&mut app, &mut input, "navigation-native");
    let (trigger, menu) = context(&app, |preview| (preview.trigger_id(), preview.menu_id()));
    let p = center(&app, trigger);
    assert_eq!(
        app.declarative.runtime().scene().hit_test_widget(p),
        Some(trigger)
    );
    let opened = pointer_click(&mut app, &mut input, p);
    assert_eq!(
        opened
            .actions
            .iter()
            .filter(|a| a.source == trigger && a.kind == UiActionKind::Activated)
            .count(),
        1
    );
    assert!(context(&app, NavigationContextPreview::menu_visible));
    // The existing menu's BlockAll policy owns even the trigger's outside point.
    assert_eq!(
        app.declarative.runtime().scene().hit_test_widget(p),
        Some(menu)
    );
    tap(&mut app, &mut input, UiInputKey::Escape);
    assert!(!context(&app, NavigationContextPreview::menu_visible));
    assert_eq!(
        app.declarative.runtime().scene().hit_test_widget(p),
        Some(trigger)
    );

    pointer_click(&mut app, &mut input, p);
    assert!(context(&app, NavigationContextPreview::menu_visible));
    let (source_bounds, item) = context(&app, |preview| {
        (preview.menu_bounds(), preview.menu_item_bounds(1).unwrap())
    });
    let tree = app.declarative.runtime().scene().semantics_tree().unwrap();
    let global = tree.find(menu).unwrap().bounds;
    let selected_point = (item.min + item.max) * 0.5 + global.min - source_bounds.min;
    assert_eq!(
        app.declarative
            .runtime()
            .scene()
            .hit_test_widget(selected_point),
        Some(menu)
    );
    let selected = pointer_click(&mut app, &mut input, selected_point);
    assert!(selected.actions.iter().any(|a| a.source == menu
        && a.kind == UiActionKind::SelectionChanged
        && matches!(a.value, UiActionValue::Selection { index: 1, .. })));
    assert!(!context(&app, NavigationContextPreview::menu_visible));

    let p = center(&app, trigger);
    pointer_click(&mut app, &mut input, p);
    assert!(context(&app, NavigationContextPreview::menu_visible));
    assert_eq!(
        app.declarative.runtime().scene().hit_test_widget(p),
        Some(menu)
    );
    let outside = pointer_click(&mut app, &mut input, p);
    assert!(!context(&app, NavigationContextPreview::menu_visible));
    assert!(
        !outside
            .actions
            .iter()
            .any(|a| a.source == trigger && a.kind == UiActionKind::Activated)
    );
    assert_eq!(
        app.declarative.runtime().scene().hit_test_widget(p),
        Some(trigger)
    );
    pointer_click(&mut app, &mut input, p);
    assert!(context(&app, NavigationContextPreview::menu_visible));
    tap(&mut app, &mut input, UiInputKey::Escape);
    assert!(!context(&app, NavigationContextPreview::menu_visible));
}
