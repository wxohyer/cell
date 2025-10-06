use eui::{
    Checkbox, CheckboxEvent, Panel, PanelStyle, RadioButton, RadioButtonEvent, UiRuntime, UiScene,
    Widget, WidgetId, Window,
};
use math::Vec2;

fn rect_center(rect: math::Rect) -> Vec2 {
    Vec2::new(
        (rect.min.x + rect.max.x) * 0.5,
        (rect.min.y + rect.max.y) * 0.5,
    )
}

fn find_window<'a>(panel: &'a Panel, id: WidgetId) -> &'a Window {
    panel
        .children()
        .iter()
        .find(|child| child.id() == id)
        .and_then(|child| child.as_ref().as_any().downcast_ref::<Window>())
        .expect("window not found")
}

fn find_checkbox<'a>(panel: &'a Panel, id: WidgetId) -> &'a Checkbox {
    panel
        .children()
        .iter()
        .find(|child| child.id() == id)
        .and_then(|child| child.as_ref().as_any().downcast_ref::<Checkbox>())
        .expect("checkbox not found")
}

fn find_radio_button<'a>(panel: &'a Panel, id: WidgetId) -> &'a RadioButton {
    panel
        .children()
        .iter()
        .find(|child| child.id() == id)
        .and_then(|child| child.as_ref().as_any().downcast_ref::<RadioButton>())
        .expect("radio button not found")
}

#[test]
fn window_drag_produces_move_event() {
    let mut root = Panel::new(PanelStyle::default());
    root.set_padding(0.0);
    root.set_spacing(0.0);
    let mut window = Window::new("Drag Window");
    window.set_position(Vec2::new(40.0, 40.0));
    window.set_size(Vec2::new(200.0, 160.0));
    let window_id = root.push(window);

    let mut runtime = UiRuntime::new(UiScene::new(root));
    let _ = runtime.update(Vec2::new(800.0, 600.0));

    let initial_position = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).position()
    };
    let title_bar = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).title_bar_bounds()
    };
    let start = rect_center(title_bar);

    runtime.pointer_moved(start);
    runtime.pointer_pressed();
    let _ = runtime.update(Vec2::new(800.0, 600.0));

    runtime.pointer_moved(start + Vec2::new(120.0, 80.0));
    let frame = runtime.update(Vec2::new(800.0, 600.0));
    assert!(
        frame
            .window_events
            .iter()
            .any(|(id, event)| *id == window_id && event.moved)
    );

    runtime.pointer_released();
    let _ = runtime.update(Vec2::new(800.0, 600.0));

    let final_position = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).position()
    };
    assert!(final_position.x > initial_position.x + 100.0);
    assert!(final_position.y > initial_position.y + 60.0);
}

#[test]
fn window_collapse_emits_event() {
    let mut root = Panel::new(PanelStyle::default());
    root.set_padding(0.0);
    root.set_spacing(0.0);
    let window_id = root.push(Window::new("Collapsible"));

    let mut runtime = UiRuntime::new(UiScene::new(root));
    let _ = runtime.update(Vec2::new(800.0, 600.0));

    let collapse_rect = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).collapse_button_bounds()
    };
    assert!(collapse_rect.width() > 0.0);
    let press_point = rect_center(collapse_rect);

    runtime.pointer_moved(press_point);
    runtime.pointer_pressed();
    let frame_press = runtime.update(Vec2::new(800.0, 600.0));
    runtime.pointer_released();
    let frame_release = runtime.update(Vec2::new(800.0, 600.0));

    let mut events = frame_press.window_events;
    events.extend(frame_release.window_events);

    let collapsed_state = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).is_collapsed()
    };

    assert!(
        events
            .iter()
            .any(|(id, event)| *id == window_id && event.collapsed == Some(true))
    );
    assert!(collapsed_state);
}

#[test]
fn window_close_hides_window() {
    let mut root = Panel::new(PanelStyle::default());
    root.set_padding(0.0);
    root.set_spacing(0.0);
    let window_id = root.push(Window::new("Closable"));

    let mut runtime = UiRuntime::new(UiScene::new(root));
    let _ = runtime.update(Vec2::new(800.0, 600.0));

    let close_rect = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).close_button_bounds()
    };
    assert!(close_rect.width() > 0.0);
    let click_point = rect_center(close_rect);

    runtime.pointer_moved(click_point);
    runtime.pointer_pressed();
    let frame_press = runtime.update(Vec2::new(800.0, 600.0));
    runtime.pointer_released();
    let frame_release = runtime.update(Vec2::new(800.0, 600.0));

    let mut events = frame_press.window_events;
    events.extend(frame_release.window_events);

    let open_state = {
        let scene = runtime.scene();
        find_window(scene.root(), window_id).is_open()
    };

    assert!(
        events
            .iter()
            .any(|(id, event)| *id == window_id && event.closed)
    );
    assert!(!open_state);
}

#[test]
fn checkbox_click_emits_changed_event() {
    let mut root = Panel::new(PanelStyle::default());
    root.set_padding(0.0);
    root.set_spacing(0.0);
    let checkbox_id = root.push(Checkbox::new("Accept"));

    let mut runtime = UiRuntime::new(UiScene::new(root));
    let _ = runtime.update(Vec2::new(400.0, 200.0));

    let click_point = {
        let scene = runtime.scene();
        rect_center(find_checkbox(scene.root(), checkbox_id).bounds())
    };

    runtime.pointer_moved(click_point);
    runtime.pointer_pressed();
    let _ = runtime.update(Vec2::new(400.0, 200.0));
    runtime.pointer_released();
    let frame_release = runtime.update(Vec2::new(400.0, 200.0));

    assert!(
        frame_release
            .checkbox_events
            .iter()
            .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(true))
    );

    let checked_state = {
        let scene = runtime.scene();
        find_checkbox(scene.root(), checkbox_id).is_checked()
    };
    assert!(checked_state);

    runtime.pointer_moved(click_point);
    runtime.pointer_pressed();
    let _ = runtime.update(Vec2::new(400.0, 200.0));
    runtime.pointer_released();
    let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

    assert!(
        frame_second_release
            .checkbox_events
            .iter()
            .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(false))
    );

    let unchecked_state = {
        let scene = runtime.scene();
        find_checkbox(scene.root(), checkbox_id).is_checked()
    };
    assert!(!unchecked_state);
}

#[test]
fn radio_button_selection_emits_event_once() {
    let mut root = Panel::new(PanelStyle::default());
    root.set_padding(0.0);
    root.set_spacing(0.0);
    let radio_id = root.push(RadioButton::new("Option"));

    let mut runtime = UiRuntime::new(UiScene::new(root));
    let _ = runtime.update(Vec2::new(400.0, 200.0));

    let click_point = {
        let scene = runtime.scene();
        rect_center(find_radio_button(scene.root(), radio_id).bounds())
    };

    runtime.pointer_moved(click_point);
    runtime.pointer_pressed();
    let _ = runtime.update(Vec2::new(400.0, 200.0));
    runtime.pointer_released();
    let frame_release = runtime.update(Vec2::new(400.0, 200.0));

    assert!(
        frame_release
            .radio_button_events
            .iter()
            .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
    );

    let selected_state = {
        let scene = runtime.scene();
        find_radio_button(scene.root(), radio_id).is_selected()
    };
    assert!(selected_state);

    runtime.pointer_moved(click_point);
    runtime.pointer_pressed();
    let _ = runtime.update(Vec2::new(400.0, 200.0));
    runtime.pointer_released();
    let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

    assert!(
        !frame_second_release
            .radio_button_events
            .iter()
            .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
    );
}
