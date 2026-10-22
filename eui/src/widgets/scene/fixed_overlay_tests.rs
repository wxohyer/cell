//! Fixed overlays under scroll containers use scene coordinates for input/caret;
//! ordinary popups continue using their translated owner's coordinates.
use super::*;
use crate::{
    ColorPicker, Modal, UiActionKind, UiActionValue,
    widgets::{Button, ScrollView, SizeBox, TextInput, VBox},
};

fn scrolled_scene(content: WidgetRef) -> (UiScene, WidgetId, Vec2) {
    let mut spacer = SizeBox::new();
    spacer.set_width(Some(1200.0));
    spacer.set_height(Some(1200.0));
    let mut body = VBox::new();
    body.set_padding(Vec2::ZERO);
    body.set_spacing(0.0);
    body.add_child(content);
    body.push(spacer);
    let root = ScrollView::with_content(Box::new(body));
    let scroll = root.id();
    let mut scene = UiScene::new(root);
    let size = Vec2::new(700.0, 700.0);
    scene.render(size);
    scene.with_widget_mut_preserving_structure(scroll, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap()
            .set_scroll_offset(Vec2::new(40.0, 120.0));
    });
    scene.render(size);
    let offset = scene
        .widget(scroll)
        .unwrap()
        .as_any()
        .downcast_ref::<ScrollView>()
        .unwrap()
        .scroll_offset();
    assert!(offset.x > 0.0 && offset.y > 0.0);
    (scene, scroll, size)
}

fn pointer_frame(scene: &mut UiScene, size: Vec2, point: Vec2, down: bool) -> UiFrame {
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: down,
                released: !down,
            }),
            pointer_pressed: down,
            ..UiInput::default()
        },
    )
}

#[test]
fn fixed_overlay_scrolled_modal_routes_button_in_all_event_phases() {
    let button = Button::new("Confirm");
    let button_id = button.id();
    let modal = Modal::new(Box::new(button));
    let modal_id = modal.id();
    let (mut scene, _, size) = scrolled_scene(Box::new(modal));
    let bounds = scene.widget(button_id).unwrap().bounds();
    let point = (bounds.min + bounds.max) * 0.5;
    assert_eq!(scene.hit_test_widget(point), Some(button_id));
    let down = pointer_frame(&mut scene, size, point, true);
    for (widget, phase) in [
        (modal_id, UiEventPhase::Capture),
        (button_id, UiEventPhase::Target),
        (modal_id, UiEventPhase::Bubble),
    ] {
        assert!(down.ui_events.iter().any(|record| record.widget == widget && record.phase == phase
            && matches!(&record.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down && pointer.position == point)),
            "missing {phase:?} for {widget:?}: {:?}", down.ui_events);
    }
    let up = pointer_frame(&mut scene, size, point, false);
    assert!(
        up.actions
            .iter()
            .any(|action| action.source == button_id && action.kind == UiActionKind::Activated)
    );
    assert!(
        !up.actions
            .iter()
            .any(|action| action.kind == UiActionKind::Dismissed)
    );
}

#[test]
fn fixed_overlay_scrolled_modal_routes_inline_alpha_without_scroll_offset() {
    let mut picker = ColorPicker::new();
    picker.set_inline_palette(true);
    let picker_id = picker.id();
    let modal = Modal::new(Box::new(picker));
    let (mut scene, _, size) = scrolled_scene(Box::new(modal));
    let picker = scene
        .widget(picker_id)
        .unwrap()
        .as_any()
        .downcast_ref::<ColorPicker>()
        .unwrap();
    let bounds = picker.bounds();
    let style = picker.style();
    // The 40 px preview occupies the right side; target the alpha track midpoint.
    let point = Vec2::new(
        (bounds.min.x + bounds.max.x) * 0.5 - 20.0,
        bounds.min.y
            + style.popup_padding.y
            + style.palette_height
            + style.section_gap
            + style.bar_height
            + style.bar_gap
            + style.bar_height * 0.5,
    );
    assert_eq!(scene.hit_test_widget(point), Some(picker_id));
    let down = pointer_frame(&mut scene, size, point, true);
    assert!(
        down.actions.iter().any(|action| action.source == picker_id
            && action.kind == UiActionKind::ValueChanged
            && matches!(
                action.value,
                UiActionValue::Color {
                    rgba: [_, _, _, 128],
                    ..
                }
            )),
        "{:?}",
        down.actions
    );
    let up = pointer_frame(&mut scene, size, point, false);
    assert!(up.actions.iter().any(|action| action.source == picker_id
        && action.kind == UiActionKind::Completed
        && matches!(
            action.value,
            UiActionValue::Color {
                rgba: [_, _, _, 128],
                ..
            }
        )));
}

#[test]
fn fixed_overlay_scrolled_modal_caret_and_ime_use_scene_coordinates() {
    let mut input = TextInput::new();
    input.set_text("#11182780");
    let input_id = input.id();
    let modal = Modal::new(Box::new(input));
    let (mut scene, _, size) = scrolled_scene(Box::new(modal));
    let bounds = scene.widget(input_id).unwrap().bounds();
    let point = (bounds.min + bounds.max) * 0.5;
    assert_eq!(scene.hit_test_widget(point), Some(input_id));
    pointer_frame(&mut scene, size, point, true);
    pointer_frame(&mut scene, size, point, false);
    assert_eq!(scene.focused_widget(), Some(input_id));
    let frame = scene.update(
        size,
        UiInput {
            text_edit: Some(TextEditState {
                preedit: Some("色".into()),
                preedit_cursor: Some((1, 1)),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let caret = scene.widget(input_id).unwrap().ime_cursor_rect().unwrap();
    assert_eq!(
        frame.ime_position,
        Some(Vec2::new(caret.min.x, caret.max.y))
    );
    assert_eq!(
        scene
            .widget(input_id)
            .unwrap()
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .preedit(),
        "色"
    );
}

#[test]
fn fixed_overlay_nonfixed_color_popup_keeps_scrolled_owner_input_space() {
    let mut picker = ColorPicker::new();
    picker.set_open(true);
    let picker_id = picker.id();
    let (mut scene, scroll, size) = scrolled_scene(Box::new(picker));
    let offset = scene
        .widget(scroll)
        .unwrap()
        .as_any()
        .downcast_ref::<ScrollView>()
        .unwrap()
        .scroll_offset();
    let picker = scene
        .widget(picker_id)
        .unwrap()
        .as_any()
        .downcast_ref::<ColorPicker>()
        .unwrap();
    assert_eq!(overlay_owner_translation(picker, -offset), -offset);
    let popup = picker.popup_bounds().unwrap();
    let style = picker.style();
    // The 40 px preview occupies the right side; target the alpha track midpoint.
    let point = Vec2::new(
        (popup.min.x + popup.max.x) * 0.5 - 20.0,
        popup.min.y
            + style.popup_padding.y
            + style.palette_height
            + style.section_gap
            + style.bar_height
            + style.bar_gap
            + style.bar_height * 0.5,
    ) - offset;
    assert_eq!(scene.hit_test_widget(point), Some(picker_id));
    let down = pointer_frame(&mut scene, size, point, true);
    assert!(
        down.actions.iter().any(|action| action.source == picker_id
            && action.kind == UiActionKind::ValueChanged
            && matches!(
                action.value,
                UiActionValue::Color {
                    rgba: [_, _, _, 128],
                    ..
                }
            )),
        "{:?}",
        down.actions
    );
    pointer_frame(&mut scene, size, point, false);
    assert!(
        scene
            .widget(picker_id)
            .unwrap()
            .as_any()
            .downcast_ref::<ColorPicker>()
            .unwrap()
            .is_popup_visible()
    );
}
