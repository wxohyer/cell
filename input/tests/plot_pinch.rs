use input::{InputEvent, InputManager, UiInputCollector, UiInputEventKind};
use math::Vec2;
#[test]
fn pinch_preserves_arrival_position_and_drops_nonfinite_values() {
    let mut collector = UiInputCollector::default();
    collector.pointer_moved(Vec2::new(10., 20.));
    collector.pinch(0.25);
    collector.pointer_moved(Vec2::new(30., 40.));
    collector.pinch(-0.5);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.] {
        collector.pinch(bad);
    }
    let frame = collector.next_frame_with_delta(None, 0.0);
    let pinches: Vec<_> = frame
        .events()
        .iter()
        .filter_map(|e| {
            if let UiInputEventKind::Pinch(d) = e.kind {
                Some((d, e.pointer_position))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        pinches,
        vec![
            (0.25, Some(Vec2::new(10., 20.))),
            (-0.5, Some(Vec2::new(30., 40.)))
        ]
    );
    assert!(
        collector
            .next_frame_with_delta(None, 0.0)
            .events()
            .is_empty()
    );
}
#[test]
fn semantic_input_manager_forwards_pinch_to_the_ordered_ui_stream() {
    let mut manager = InputManager::new();
    for delta in [0.2, -0.3, f32::NAN, f32::INFINITY] {
        manager.handle_input_event(InputEvent::TouchpadPinch(delta));
    }
    let frame = manager.next_frame();
    let deltas: Vec<_> = frame
        .ui()
        .events()
        .iter()
        .filter_map(|e| {
            if let UiInputEventKind::Pinch(d) = e.kind {
                Some(d)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(deltas, vec![0.2, -0.3]);
    assert!(manager.next_frame().ui().events().is_empty());
}
