use eui::*;
use math::Vec2;
const SIZE: Vec2 = Vec2::new(500.0, 200.0);
#[test]
fn cancelled_text_drag_does_not_keep_old_selection_anchor() {
    let mut input = TextInput::new();
    input.set_text("abcdefghijk");
    let id = input.id();
    let mut runtime = UiRuntime::new(UiScene::new(input));
    runtime.update(SIZE);
    runtime.pointer_moved(Vec2::new(15.0, 15.0));
    runtime.pointer_pressed();
    runtime.update(SIZE);
    runtime.pointer_left();
    runtime.update(SIZE);
    runtime.pointer_released();
    runtime.update(SIZE);
    runtime.pointer_moved(Vec2::new(65.0, 15.0));
    runtime.pointer_pressed();
    runtime.update(SIZE);
    runtime.pointer_released();
    runtime.update(SIZE);
    let selection = runtime
        .scene()
        .with_widget(id, |w| {
            w.as_any()
                .downcast_ref::<TextInput>()
                .unwrap()
                .selection_range()
        })
        .unwrap();
    assert_eq!(
        selection, None,
        "a fresh click should reset the cancelled drag anchor"
    );
}
