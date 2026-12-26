#![cfg(feature = "floating-window")]
use eui::*;
use math::Vec2;

const HOST: Vec2 = Vec2::new(800., 600.);
fn read<T>(runtime: &UiRuntime, id: WidgetId, f: impl FnOnce(&Window) -> T) -> T {
    runtime
        .scene()
        .with_widget(id, |w| f(w.as_any().downcast_ref::<Window>().unwrap()))
        .unwrap()
}
fn setup() -> (UiRuntime, WidgetId, WidgetId) {
    let mut window = Window::new("Main");
    window.set_position(Vec2::new(40., 30.));
    window.set_size(Vec2::new(320., 240.));
    window.set_min_size(Vec2::new(100., 80.));
    window.set_maximizable(true);
    let id = window.id();
    let content = window.content().id();
    let mut runtime = UiRuntime::new(UiScene::new(window));
    runtime.update(HOST);
    (runtime, id, content)
}
fn click(runtime: &mut UiRuntime, point: Vec2, host: Vec2) -> UiFrame {
    runtime.pointer_moved(point);
    runtime.pointer_pressed();
    runtime.pointer_released();
    runtime.update(host)
}
fn maximize_point(runtime: &UiRuntime, id: WidgetId) -> Vec2 {
    read(runtime, id, |w| {
        let r = w.maximize_button_bounds();
        (r.min + r.max) * 0.5
    })
}
#[test]
fn maximize_tracks_host_and_restore_keeps_original_geometry_and_content_identity() {
    let (mut runtime, id, content) = setup();
    let original = read(&runtime, id, |w| (w.position(), w.size()));
    let p = maximize_point(&runtime, id);
    click(&mut runtime, p, HOST);
    assert!(read(&runtime, id, Window::is_maximized));
    assert_eq!(read(&runtime, id, Window::size), HOST);
    let larger = Vec2::new(1000., 700.);
    runtime.update(larger);
    assert_eq!(read(&runtime, id, Window::size), larger);
    assert_eq!(read(&runtime, id, |w| w.content().id()), content);
    let p = maximize_point(&runtime, id);
    click(&mut runtime, p, larger);
    assert!(!read(&runtime, id, Window::is_maximized));
    assert_eq!(read(&runtime, id, |w| (w.position(), w.size())), original);
    assert_eq!(read(&runtime, id, |w| w.content().id()), content);
}
#[test]
fn releasing_outside_and_focus_loss_cancel_maximize_press() {
    let (mut runtime, id, _) = setup();
    let p = maximize_point(&runtime, id);
    runtime.pointer_moved(p);
    runtime.pointer_pressed();
    runtime.update(HOST);
    runtime.pointer_moved(Vec2::new(5., 5.));
    runtime.pointer_released();
    runtime.update(HOST);
    assert!(!read(&runtime, id, Window::is_maximized));
    runtime.pointer_moved(p);
    runtime.pointer_pressed();
    runtime.update(HOST);
    let mut collector = input::UiInputCollector::default();
    collector.focus_lost();
    runtime.update_with_input(HOST, &collector.next_frame_with_delta(None, 0.));
    runtime.pointer_released();
    runtime.update(HOST);
    assert!(!read(&runtime, id, Window::is_maximized));
}
#[test]
fn restore_clamps_saved_geometry_to_smaller_host() {
    let (mut runtime, id, _) = setup();
    let p = maximize_point(&runtime, id);
    click(&mut runtime, p, HOST);
    let small = Vec2::new(240., 160.);
    runtime.update(small);
    let p = maximize_point(&runtime, id);
    click(&mut runtime, p, small);
    let (position, size) = read(&runtime, id, |w| (w.position(), w.size()));
    assert!(position.x >= 0. && position.y >= 0.);
    assert!(position.x + size.x <= small.x && position.y + size.y <= small.y);
    assert!(!read(&runtime, id, Window::is_maximized));
}

#[test]
fn semantic_controls_keep_ids_across_maximize_and_close_once() {
    let (mut runtime, id, _) = setup();
    let semantic_id = |runtime: &UiRuntime, label: &str| {
        read(runtime, id, |w| {
            w.semantics_children()
                .into_iter()
                .find(|n| n.semantics.label.as_deref() == Some(label))
                .unwrap()
                .id
        })
    };
    let max = semantic_id(&runtime, "最大化");
    let close = semantic_id(&runtime, "关闭");
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: max,
        action: SemanticsAction::Activate,
    });
    runtime.update(HOST);
    assert!(read(&runtime, id, Window::is_maximized));
    assert_eq!(semantic_id(&runtime, "还原"), max);
    assert_eq!(semantic_id(&runtime, "关闭"), close);
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: max,
        action: SemanticsAction::Activate,
    });
    runtime.update(HOST);
    assert!(!read(&runtime, id, Window::is_maximized));
    runtime.perform_semantics_action(SemanticsActionRequest {
        target: close,
        action: SemanticsAction::Activate,
    });
    let frame = runtime.update(HOST);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.source == id && a.kind == UiActionKind::Closed)
            .count(),
        1
    );
    assert!(runtime.update(HOST).actions.is_empty());
}
#[test]
fn maximized_window_ignores_title_drag_and_resize_gestures() {
    let (mut runtime, id, _) = setup();
    let p = maximize_point(&runtime, id);
    click(&mut runtime, p, HOST);
    let title = read(&runtime, id, |w| {
        w.title_bar_bounds().min + Vec2::new(80., 12.)
    });
    let corner = read(&runtime, id, |w| {
        let r = w.resize_handle_bounds();
        (r.min + r.max) * 0.5
    });
    for start in [title, corner] {
        runtime.pointer_moved(start);
        runtime.pointer_pressed();
        runtime.update(HOST);
        runtime.pointer_moved(start - Vec2::new(40., 30.));
        runtime.update(HOST);
        runtime.pointer_released();
        runtime.update(HOST);
        assert_eq!(
            read(&runtime, id, |w| (w.position(), w.size())),
            (Vec2::ZERO, HOST)
        );
    }
}

#[test]
fn default_window_is_single_surface_ghost_chrome_without_maximize_control() {
    let window = Window::new("Default");
    let id = window.id();
    let mut runtime = UiRuntime::new(UiScene::new(window));
    runtime.update(HOST);
    read(&runtime, id, |w| {
        assert!(!w.is_maximized());
        assert_eq!(w.maximize_button_bounds().width(), 0.);
        assert!(
            w.semantics_children()
                .iter()
                .all(|n| n.semantics.label.as_deref() != Some("最大化"))
        );
        // 单表面工具窗默认：本体与标题栏同色、幽灵装饰、内容留边独立。
        let style = w.style();
        assert_eq!(style.background, style.title_bar_color);
        assert!(style.transparent_idle_chrome);
        assert_eq!(style.title_bar_height, 38.0);
        assert_eq!(style.button_size, Vec2::new(26.0, 26.0));
        assert_eq!(style.content_padding, Some(Vec2::new(16.0, 14.0)));
        assert_eq!(style.padding.x, 8.0);
    });
}
#[test]
fn focused_input_and_compact_content_survive_programmatic_maximize_restore() {
    let mut window = Window::new("A very long Main title that exceeds the available title region");
    window.set_subtitle("测试界面 very long subtitle");
    window.set_maximizable(true);
    window.set_collapsible(false);
    window.set_size(Vec2::new(320., 240.));
    window.style_mut().content_padding = Some(Vec2::new(1., 1.));
    window.content_mut().set_padding(0.);
    let input = TextInput::new();
    let child = input.id();
    window.content_mut().add_child(Box::new(input));
    let id = window.id();
    let mut runtime = UiRuntime::new(UiScene::new(window));
    runtime.update(HOST);
    runtime.focus_widget(child);
    for maximized in [true, false] {
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Window>()
                .unwrap()
                .set_maximized(maximized)
        });
        runtime.update(HOST);
        assert_eq!(runtime.scene().focused_widget(), Some(child));
        assert!(
            runtime
                .scene()
                .with_widget(child, |w| w.as_any().is::<TextInput>())
                .unwrap()
        );
        read(&runtime, id, |w| {
            assert_eq!(w.content_bounds().min.x - w.bounds().min.x, 1.);
            assert!(w.maximize_button_bounds().max.x <= w.close_button_bounds().min.x);
        });
    }
}

#[test]
fn compact_window_resize_chrome_takes_priority_over_content() {
    let mut window = Window::new("Main");
    window.set_position(Vec2::new(40., 30.));
    window.set_size(Vec2::new(320., 240.));
    window.set_min_size(Vec2::new(100., 80.));
    window.set_maximizable(true);
    window.style_mut().content_padding = Some(Vec2::new(1., 1.));
    window.content_mut().set_padding(0.);
    let mut content = SizeBox::new().with_child(TextInput::new());
    content.set_width(Some(400.));
    content.set_height(Some(400.));
    window.content_mut().add_child(Box::new(content));
    let id = window.id();
    let mut runtime = UiRuntime::new(UiScene::new(window));
    runtime.update(HOST);
    let start = read(&runtime, id, |w| {
        let r = w.resize_handle_bounds();
        (r.min + r.max) * 0.5
    });
    runtime.pointer_moved(start);
    runtime.pointer_pressed();
    runtime.update(HOST);
    runtime.pointer_moved(start - Vec2::new(40., 30.));
    runtime.update(HOST);
    runtime.pointer_released();
    runtime.update(HOST);
    assert_eq!(read(&runtime, id, Window::size), Vec2::new(280., 210.));
}
