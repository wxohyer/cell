use eui::*;
use eui_components::{CommandInput, CommandSuggestion};
use math::Vec2;
const SIZE: Vec2 = Vec2::new(600., 300.);
fn setup(suggestions: bool) -> (UiRuntime, WidgetId, WidgetId, WidgetId, WidgetId) {
    let before = Button::new("Before");
    let before_id = before.id();
    let mut command = CommandInput::new();
    if suggestions {
        command.set_text("he");
        command.set_suggestions(vec![CommandSuggestion::from_value("hello")]);
    }
    let id = command.id();
    let focus = command.auto_complete().input_id();
    let after = Button::new("After");
    let after_id = after.id();
    let mut column = VBox::new();
    column.push(before);
    column.push(command);
    column.push(after);
    let mut runtime = UiRuntime::new(UiScene::new(column));
    runtime.update(SIZE);
    runtime.focus_widget(focus);
    runtime.update(SIZE);
    (runtime, id, focus, before_id, after_id)
}
fn tab(r: &mut UiRuntime, back: bool) -> UiFrame {
    if back {
        r.focus_previous();
    } else {
        r.focus_next();
    }
    r.update(SIZE)
}
#[test]
fn tab_with_a_highlighted_completion_accepts_once_and_keeps_focus() {
    let (mut r, id, focus, _, after) = setup(true);
    let frame = tab(&mut r, false);
    assert_eq!(r.scene().focused_widget(), Some(focus));
    r.scene().with_widget(id, |w| {
        assert_eq!(
            w.as_any().downcast_ref::<CommandInput>().unwrap().text(),
            "hello"
        )
    });
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    tab(&mut r, false);
    assert_eq!(r.scene().focused_widget(), Some(after));
}
#[test]
fn tab_without_candidates_moves_forward_and_shift_tab_moves_back() {
    let (mut r, _, focus, before, after) = setup(false);
    tab(&mut r, false);
    assert_eq!(r.scene().focused_widget(), Some(after));
    r.focus_widget(focus);
    r.update(SIZE);
    tab(&mut r, true);
    assert_eq!(r.scene().focused_widget(), Some(before));
}
