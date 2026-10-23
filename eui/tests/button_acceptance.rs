//! Button activation acceptance through the same UiRuntime path as physical input.
use eui::*;
use input::{UiInputCollector, UiInputKey};
use math::{CornerRadii, Vec2};
const SIZE: Vec2 = Vec2::new(360., 120.);
fn setup() -> (UiRuntime, WidgetId) {
    let button = Button::new("Execute");
    let id = button.id();
    let mut root = VBox::new();
    root.push(button);
    root.push(Button::new("Next"));
    let mut runtime = UiRuntime::new(UiScene::new(root));
    runtime.update(SIZE);
    (runtime, id)
}
fn activations(frame: &UiFrame, id: WidgetId) -> usize {
    frame
        .actions
        .iter()
        .filter(|a| a.source == id && a.kind == UiActionKind::Activated)
        .count()
}
fn key(
    r: &mut UiRuntime,
    input: &mut UiInputCollector,
    key: UiInputKey,
    down: bool,
    repeat: bool,
) -> UiFrame {
    input.key_input(key, down, repeat);
    r.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.))
}
fn edit(r: &mut UiRuntime, id: WidgetId, f: impl FnOnce(&mut Button)) {
    r.scene_mut()
        .with_widget_mut(id, |w| f(w.as_any_mut().downcast_mut::<Button>().unwrap()));
}
#[test]
fn space_releases_once_enter_presses_once_and_repeats_are_inert() {
    let (mut r, id) = setup();
    r.focus_widget(id);
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Space, true, false), id),
        0
    );
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Space, true, true), id),
        0
    );
    assert_eq!(
        activations(
            &key(&mut r, &mut input, UiInputKey::Space, false, false),
            id
        ),
        1
    );
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Enter, true, false), id),
        1
    );
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Enter, true, true), id),
        0
    );
    assert_eq!(
        activations(
            &key(&mut r, &mut input, UiInputKey::Enter, false, false),
            id
        ),
        0
    );
    assert_eq!(activations(&r.update(SIZE), id), 0);
}
#[test]
fn escape_focus_change_and_disable_retire_pending_space() {
    for cancel in 0..3 {
        let (mut r, id) = setup();
        r.focus_widget(id);
        r.update(SIZE);
        let mut input = UiInputCollector::default();
        key(&mut r, &mut input, UiInputKey::Space, true, false);
        match cancel {
            0 => {
                key(&mut r, &mut input, UiInputKey::Escape, true, false);
            }
            1 => {
                r.focus_next();
                r.update(SIZE);
            }
            _ => {
                edit(&mut r, id, |b| b.set_enabled(false));
                r.update(SIZE);
                edit(&mut r, id, |b| b.set_enabled(true));
            }
        }
        assert_eq!(
            activations(
                &key(&mut r, &mut input, UiInputKey::Space, false, false),
                id
            ),
            0,
            "cancel={cancel}"
        );
    }
}
#[test]
fn drag_outside_and_escape_cancel_pointer_activation() {
    for escape in [false, true] {
        let (mut r, id) = setup();
        let p = r
            .scene()
            .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
            .unwrap();
        r.pointer_moved(p);
        r.pointer_pressed();
        r.update(SIZE);
        if escape {
            let mut input = UiInputCollector::default();
            key(&mut r, &mut input, UiInputKey::Escape, true, false);
        } else {
            r.pointer_moved(Vec2::new(359., 119.));
        }
        r.pointer_released();
        assert_eq!(activations(&r.update(SIZE), id), 0, "escape={escape}");
    }
}
#[test]
fn loading_blocks_pointer_keys_semantics_and_cancels_armed_activation() {
    let (mut r, id) = setup();
    r.focus_widget(id);
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    key(&mut r, &mut input, UiInputKey::Space, true, false);
    edit(&mut r, id, |b| b.set_loading(true));
    assert_eq!(
        activations(
            &key(&mut r, &mut input, UiInputKey::Space, false, false),
            id
        ),
        0
    );
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Enter, true, false), id),
        0
    );
    r.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert_eq!(activations(&r.update(SIZE), id), 0);
    let p = r
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    r.pointer_moved(p);
    r.pointer_pressed();
    r.pointer_released();
    assert_eq!(activations(&r.update(SIZE), id), 0);
    edit(&mut r, id, |b| b.set_loading(false));
    r.perform_semantics_action(SemanticsActionRequest {
        target: id,
        action: SemanticsAction::Activate,
    });
    assert_eq!(activations(&r.update(SIZE), id), 1);
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    edit(&mut r, id, |b| b.set_loading(true));
    r.update(SIZE);
    edit(&mut r, id, |b| b.set_loading(false));
    r.pointer_released();
    assert_eq!(activations(&r.update(SIZE), id), 0);
}
#[test]
fn shape_block_and_tiny_available_size_obey_geometry_constraints() {
    let mut button = Button::new("Long content that cannot fit");
    button.set_shape(ButtonShape::Circle);
    button.set_size(ButtonSize::Large);
    assert_eq!(button.preferred_size(), Vec2::splat(40.));
    button.layout(Vec2::ZERO, Vec2::new(9., 7.));
    assert_eq!(button.bounds().size(), Vec2::new(9., 7.));
    button.set_shape(ButtonShape::Round);
    button.set_block(true);
    button.layout(Vec2::ZERO, Vec2::new(280., 40.));
    assert_eq!(button.bounds().size(), Vec2::new(280., 40.));
}

#[test]
fn public_set_size_reapplies_the_preset_even_when_size_metadata_matches() {
    for (size, height, horizontal_padding, font_size, corner_radius) in [
        (ButtonSize::Small, 24., 7., 14., 4.),
        (ButtonSize::Medium, 32., 15., 14., 6.),
        (ButtonSize::Large, 40., 15., 16., 8.),
    ] {
        let mut button = Button::new("Preset");
        button.set_size(size);
        // Taking ownership and overriding geometry does not change size metadata.
        let style = button.style_mut();
        style.font_size = 29.;
        style.padding = Vec2::new(21., 9.);
        style.min_size = Vec2::new(170., 60.);
        style.corner_radii = CornerRadii::same(17.);
        style.normal.text_color = math::Color32::from_rgb(0x12, 0x34, 0x56);
        let visual = style.normal;
        button.mark_clean();
        button.set_size(size);
        assert_eq!(button.size(), size);
        assert_eq!(button.style().min_size, Vec2::splat(height));
        assert_eq!(button.style().padding, Vec2::new(horizontal_padding, 0.));
        assert_eq!(button.style().font_size, font_size);
        assert_eq!(
            button.style().corner_radii,
            CornerRadii::same(corner_radius)
        );
        assert_eq!(button.style().normal, visual);
        assert_eq!(button.invalidation(), WidgetInvalidation::Layout);
        button.mark_clean();
        button.set_size(size);
        assert_eq!(button.invalidation(), WidgetInvalidation::Clean);
    }
}

#[test]
fn declarative_small_size_survives_theme_reapplication() {
    use std::collections::BTreeMap;
    let mut ui=DeclarativeUi::new_with_theme(
        r#"<Button id="button" type="dashed" size="small" shape="round" icon-placement="end" danger="true" ghost="true" block="true">Save</Button>"#,
        "", &WidgetFactoryRegistry::new(),BTreeMap::new(),Theme::light(),FontAtlas::default()).unwrap();
    let id = ui.output().id("button").unwrap();
    for theme in [Theme::light(), Theme::dark(), Theme::light()] {
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                let b = w.as_any().downcast_ref::<Button>().unwrap();
                assert_eq!(b.size(), ButtonSize::Small);
                assert_eq!(b.style().min_size.y, 24.);
                assert_eq!(b.kind(), ButtonKind::Dashed);
                assert_eq!(b.shape(), ButtonShape::Round);
                assert_eq!(b.icon_placement(), ButtonIconPlacement::End);
                assert!(b.is_danger() && b.is_ghost() && b.is_block());
            })
            .unwrap();
    }
}
#[test]
fn loading_preserves_focus_and_reduced_motion_can_settle() {
    let (mut r, id) = setup();
    r.set_theme(Theme::light().with_reduced_motion(true))
        .unwrap();
    r.focus_widget(id);
    r.update(SIZE);
    edit(&mut r, id, |b| b.set_loading(true));
    r.update(SIZE);
    assert!(
        r.scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Button>()
                .unwrap()
                .is_focused())
            .unwrap()
    );
    for _ in 0..4 {
        r.update(SIZE);
    }
    assert!(!r.needs_frame(), "reduced-motion loading must settle");
    edit(&mut r, id, |b| b.set_loading(false));
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    assert_eq!(
        activations(&key(&mut r, &mut input, UiInputKey::Enter, true, false), id),
        1
    );
}
#[test]
fn declarative_explicit_geometry_overrides_the_size_preset_across_themes() {
    use std::collections::BTreeMap;
    let mut ui=DeclarativeUi::new_with_theme(r#"<Button id="button" size="small" width="120" padding="20, 10" font-size="18">Wide</Button>"#,"",&WidgetFactoryRegistry::new(),BTreeMap::new(),Theme::light(),FontAtlas::default()).unwrap();
    let id = ui.output().id("button").unwrap();
    ui.runtime_mut().focus_widget(id);
    ui.runtime_mut().update(SIZE);
    let bounds = ui
        .runtime()
        .scene()
        .with_widget(id, |w| w.bounds())
        .unwrap();
    for theme in [Theme::light(), Theme::dark()] {
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                let b = w.as_any().downcast_ref::<Button>().unwrap();
                assert_eq!(b.style().min_size.x, 120.);
                assert_eq!(b.style().font_size, 18.);
                assert_eq!(b.style().padding, Vec2::new(10., 20.));
            })
            .unwrap();
        ui.runtime_mut().update(SIZE);
        assert_eq!(ui.runtime().scene().focused_widget(), Some(id));
        ui.runtime()
            .scene()
            .with_widget(id, |w| {
                assert_eq!(w.bounds(), bounds);
                assert!(w.as_any().downcast_ref::<Button>().unwrap().is_focused());
            })
            .unwrap();
    }
}
#[test]
fn window_focus_loss_cancels_an_armed_pointer_without_activation() {
    let (mut r, id) = setup();
    let p = r
        .scene()
        .with_widget(id, |w| (w.bounds().min + w.bounds().max) * 0.5)
        .unwrap();
    r.pointer_moved(p);
    r.pointer_pressed();
    r.update(SIZE);
    let mut input = UiInputCollector::default();
    input.focus_lost();
    assert_eq!(
        activations(
            &r.update_with_input(SIZE, &input.next_frame_with_delta(None, 0.)),
            id
        ),
        0
    );
    r.pointer_released();
    assert_eq!(activations(&r.update(SIZE), id), 0);
}
