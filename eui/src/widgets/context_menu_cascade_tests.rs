//! 共享级联右键菜单的输入边界回归。
use super::*;
use crate::{
    UiFrame, UiRuntime, UiScene,
    layout::{AnchorAxis, AnchorPanel, AnchorSlot},
};
use input::{UiInputCollector, UiInputKey};

struct Fixture {
    runtime: UiRuntime,
    collector: UiInputCollector,
    size: Vec2,
    menu: WidgetId,
    deep: MenuItemId,
    other: MenuItemId,
    root_leaf: MenuItemId,
}
impl Fixture {
    fn new(origin: Vec2, size: Vec2) -> Self {
        let deep = MenuItem::new("Deep leaf");
        let deep_id = deep.id;
        let inner = MenuItem::new("Inner branch").with_children([deep]);
        let mut disabled = MenuItem::new("Disabled leaf");
        disabled.enabled = false;
        let first = MenuItem::new("First branch").with_children([
            inner,
            MenuItem::new("Child leaf"),
            disabled,
        ]);
        let other = MenuItem::new("Other leaf");
        let other_id = other.id;
        let second = MenuItem::new("Second branch").with_children([other]);
        let leaf = MenuItem::new("Root leaf");
        let root_leaf = leaf.id;
        let mut disabled_branch =
            MenuItem::new("Disabled branch").with_children([MenuItem::new("Never")]);
        disabled_branch.enabled = false;
        let mut menu = ContextMenu::themed();
        for item in [first, second, leaf, disabled_branch] {
            menu.add_item(item);
        }
        menu.set_visible(true);
        let id = menu.id();
        let mut host = AnchorPanel::new();
        host.push(
            menu,
            AnchorSlot {
                x: AnchorAxis::Point {
                    at: 0.,
                    offset: origin.x,
                },
                y: AnchorAxis::Point {
                    at: 0.,
                    offset: origin.y,
                },
                ..Default::default()
            },
        )
        .unwrap();
        let mut runtime = UiRuntime::new(UiScene::new(host));
        runtime.update(size);
        Self {
            runtime,
            collector: Default::default(),
            size,
            menu: id,
            deep: deep_id,
            other: other_id,
            root_leaf,
        }
    }
    fn read<T>(&self, level: usize, read: impl FnOnce(&ContextMenu) -> T) -> T {
        self.runtime
            .scene()
            .with_widget(self.menu, |widget| {
                let mut menu = widget.as_any().downcast_ref::<ContextMenu>().unwrap();
                for _ in 0..level {
                    menu = &menu
                        .submenu
                        .as_ref()
                        .expect("parent submenu must be open")
                        .1;
                }
                read(menu)
            })
            .unwrap()
    }
    fn row(&self, level: usize, index: usize) -> Rect {
        self.read(level, |menu| menu.item_bounds(index).unwrap())
    }
    fn panel(&self, level: usize) -> Rect {
        self.read(level, |menu| menu.bounds)
    }
    fn owner(&self, level: usize) -> Option<usize> {
        self.read(level, |menu| menu.submenu.as_ref().map(|(owner, _)| *owner))
    }
    fn frame(&mut self) -> UiFrame {
        self.runtime.update_with_input(
            self.size,
            &self.collector.next_frame_with_delta(None, 1. / 60.),
        )
    }
    fn move_to(&mut self, point: Vec2) -> UiFrame {
        self.collector.pointer_moved(point);
        let mut frame = self.frame();
        // 级联意图保持不变；真实运行时由帧调度推进默认悬停延迟和斜向容错窗口。
        for _ in 0..30 {
            frame.actions.extend(self.frame().actions);
        }
        frame
    }
    fn click(&mut self, point: Vec2) -> UiFrame {
        self.collector.pointer_moved(point);
        self.collector.primary_pressed();
        let mut down = self.frame();
        self.collector.primary_released();
        down.actions.extend(self.frame().actions);
        down
    }
    fn key(&mut self, key: UiInputKey) -> UiFrame {
        self.collector.key_input(key.clone(), true, false);
        let frame = self.frame();
        self.collector.key_input(key, false, false);
        self.frame();
        frame
    }
    fn center(&self, level: usize, index: usize) -> Vec2 {
        let row = self.row(level, index);
        (row.min + row.max) * 0.5
    }
    fn gap(&self, level: usize) -> Vec2 {
        let owner = self.owner(level).unwrap();
        let row = self.row(level, owner);
        let panel = self.panel(level);
        let child = self.panel(level + 1);
        let x = if child.max.x <= panel.min.x {
            (panel.min.x + row.min.x) * 0.5
        } else {
            (row.max.x + panel.max.x) * 0.5
        };
        Vec2::new(x, (row.min.y + row.max.y) * 0.5)
    }
    fn selected(&self, frame: &UiFrame, item: MenuItemId) {
        let selected = frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .collect::<Vec<_>>();
        assert_eq!(
            selected.len(),
            1,
            "exactly one leaf selection: {:?}",
            frame.actions
        );
        assert_eq!(selected[0].source, self.menu);
        assert!(
            matches!(selected[0].value,UiActionValue::Selection{key:Some(UiSelectionKey::StableId(id)),..} if id==item)
        );
    }
}

#[test]
fn collector_crosses_parent_padding_in_both_flyout_directions_over_many_frames() {
    for origin in [Vec2::new(60., 80.), Vec2::new(520., 80.)] {
        let mut f = Fixture::new(origin, Vec2::new(720., 420.));
        f.move_to(f.center(0, 0));
        assert_eq!(f.owner(0), Some(0));
        let root = f.panel(0);
        let child = f.panel(1);
        assert_eq!(
            child.min.x >= root.max.x,
            origin.x < 100.,
            "fixture must exercise right and left placement"
        );
        let gap = f.gap(0);
        for _ in 0..8 {
            let frame = f.move_to(gap);
            assert_eq!(
                f.owner(0),
                Some(0),
                "crossing parent padding must retain the flyout at {gap:?}"
            );
            assert!(
                !frame
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::SelectionChanged)
            );
        }
        f.move_to(f.center(1, 1));
        let leaf = f.read(1, |m| m.items[1].id);
        let point = f.center(1, 1);
        let clicked = f.click(point);
        f.selected(&clicked, leaf);
    }
}
#[test]
fn collector_crosses_nested_padding_and_padding_release_never_selects_retained_highlight() {
    let mut f = Fixture::new(Vec2::new(60., 80.), Vec2::new(720., 420.));
    f.move_to(f.center(0, 0));
    f.move_to(f.center(1, 0));
    assert_eq!(f.owner(1), Some(0));
    let gap = f.gap(1);
    for _ in 0..5 {
        f.move_to(gap);
        assert_eq!(f.owner(0), Some(0));
        assert_eq!(f.owner(1), Some(0));
    }
    let release = f.click(gap);
    assert!(
        !release
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::SelectionChanged)
    );
    f.move_to(f.center(2, 0));
    let leaf = f.center(2, 0);
    let frame = f.click(leaf);
    f.selected(&frame, f.deep);
    // 叶子项仅在实际命中时保留视觉高亮；点击其留白不能激活条目。
    let panel = f.panel(2);
    let row = f.row(2, 0);
    let padding = Vec2::new(
        (panel.min.x + row.min.x) * 0.5,
        (row.min.y + row.max.y) * 0.5,
    );
    let released = f.click(padding);
    assert!(
        !released
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::SelectionChanged)
    );
}
#[test]
fn union_holes_do_not_steal_a_real_ancestor_sibling_and_deepest_actual_panel_wins() {
    let mut f = Fixture::new(Vec2::new(230., 80.), Vec2::new(430., 420.));
    f.move_to(f.center(0, 0));
    assert!(f.panel(1).max.x <= f.panel(0).min.x);
    f.move_to(f.center(1, 0));
    assert_eq!(f.owner(1), Some(0));
    let grand = f.panel(2);
    let root = f.panel(0);
    assert!(
        grand.min.x >= root.min.x && grand.max.x <= root.max.x,
        "third panel must flip back over its ancestor"
    );
    let deep = f.center(2, 0);
    let selected = f.click(deep);
    f.selected(&selected, f.deep);
    let sibling = f.center(0, 1);
    assert!(!rect_contains(grand, sibling));
    assert!(
        rect_contains(f.read(1, ContextMenu::visible_bounds), sibling),
        "sibling must lie in child union AABB hole"
    );
    f.move_to(sibling);
    assert_eq!(
        f.owner(0),
        Some(1),
        "actual ancestor row must replace old child in the union hole"
    );
    let leaf = f.center(1, 0);
    let selected = f.click(leaf);
    f.selected(&selected, f.other);
}
#[test]
fn genuine_sibling_disabled_and_root_leaf_hits_keep_original_selection_rules() {
    let mut f = Fixture::new(Vec2::new(60., 80.), Vec2::new(720., 420.));
    f.move_to(f.center(0, 0));
    f.move_to(f.center(0, 1));
    assert_eq!(f.owner(0), Some(1));
    f.move_to(f.center(0, 3));
    assert_eq!(f.owner(0), None);
    let disabled = f.center(0, 3);
    let frame = f.click(disabled);
    assert!(
        !frame
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::SelectionChanged)
    );
    let root = f.center(0, 2);
    let selected = f.click(root);
    f.selected(&selected, f.root_leaf);
}
#[test]
fn outside_click_escape_and_keyboard_navigation_preserve_popup_contract() {
    for escape in [false, true] {
        let mut f = Fixture::new(Vec2::new(60., 80.), Vec2::new(720., 420.));
        f.move_to(f.center(0, 0));
        let frame = if escape {
            f.key(UiInputKey::Escape)
        } else {
            f.click(Vec2::new(700., 400.))
        };
        assert!(
            frame
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::Dismissed)
        );
        assert!(!f.read(0, ContextMenu::is_visible));
        assert_eq!(f.owner(0), None);
    }
    let mut f = Fixture::new(Vec2::new(60., 80.), Vec2::new(720., 420.));
    f.runtime.focus_widget(f.menu);
    f.runtime.update(f.size);
    f.key(UiInputKey::Home);
    f.key(UiInputKey::ArrowRight);
    assert_eq!(f.owner(0), Some(0));
    f.key(UiInputKey::ArrowRight);
    assert_eq!(f.owner(1), Some(0));
    let entered = f.key(UiInputKey::Enter);
    f.selected(&entered, f.deep);
    f.key(UiInputKey::ArrowLeft);
    assert_eq!(f.owner(1), None);
    f.key(UiInputKey::ArrowLeft);
    assert_eq!(f.owner(0), None);
}
