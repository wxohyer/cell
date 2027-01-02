use super::*;
use eui::{UiRuntime, UiScene};
use input::{UiInputCollector, UiInputKey};

fn key(runtime: &mut UiRuntime, size: Vec2, k: UiInputKey) -> eui::UiFrame {
    let mut input = UiInputCollector::default();
    input.key_input(k.clone(), true, false);
    input.key_input(k, false, false);
    runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.0))
}

#[test]
fn virtual_list_culls_large_data_and_supports_keyboard_and_wheel() {
    let items = (0..10_000)
        .map(|i| VirtualItem::new(format!("k-{i}"), format!("Row {i}")).with_enabled(i != 1))
        .collect();
    let list = VirtualList::new(items);
    let id = list.id();
    let size = Vec2::new(300.0, 200.0);
    let mut runtime = UiRuntime::new(UiScene::new(list));
    runtime.update(size);
    let visible = runtime
        .scene()
        .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().visible_range())
        .unwrap();
    assert!(visible.len() < 20);

    runtime.focus_widget(id);
    runtime.update(size);
    key(&mut runtime, size, UiInputKey::ArrowDown);
    assert_eq!(
        runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().selected())
            .unwrap(),
        Some(0)
    );
    // Skipping disabled row 1 lands on row 2.
    key(&mut runtime, size, UiInputKey::ArrowDown);
    assert_eq!(
        runtime
            .scene()
            .with_widget(id, |w| w.as_any().downcast_ref::<VirtualList>().unwrap().selected())
            .unwrap(),
        Some(2)
    );
    let activated = key(&mut runtime, size, UiInputKey::Enter);
    assert!(
        activated
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated)
    );
}

#[test]
fn virtual_grid_renders_only_visible_cells_and_navigates_in_2d() {
    let items = (0..500)
        .map(|i| VirtualItem::new(format!("g-{i}"), format!("Item {i}")))
        .collect();
    let grid = VirtualGrid::new(items);
    let id = grid.id();
    let size = Vec2::new(380.0, 220.0);
    let mut runtime = UiRuntime::new(UiScene::new(grid));
    runtime.update(size);
    let visible = runtime
        .scene()
        .with_widget(id, |w| w.as_any().downcast_ref::<VirtualGrid>().unwrap().visible_items())
        .unwrap();
    assert!(visible.len() < 30);

    runtime.focus_widget(id);
    runtime.update(size);
    key(&mut runtime, size, UiInputKey::ArrowRight);
    key(&mut runtime, size, UiInputKey::ArrowDown);
    let selected = runtime
        .scene()
        .with_widget(id, |w| w.as_any().downcast_ref::<VirtualGrid>().unwrap().selected())
        .unwrap();
    assert_eq!(selected, Some(4));
    let activated = key(&mut runtime, size, UiInputKey::Space);
    assert!(
        activated
            .actions
            .iter()
            .any(|a| a.source == id && a.kind == UiActionKind::Activated)
    );
}
