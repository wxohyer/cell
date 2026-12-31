use super::{TreeGrid, TreeGridColumn, TreeGridError, TreeGridRow, TreeGridRowId, TreeGridStyle};
use crate::widgets::ScrollView;
use crate::{
    FontAtlas, PointerEventKind, Renderer, UiActionKind, UiActionValue, UiEventKind, UiEventPhase,
    UiFrame, UiRuntime, UiScene,
};
use input::{UiInputCollector, UiInputKey};
use math::{Rect, Vec2};

const VIEWPORT: Vec2 = Vec2::new(360.0, 164.0);

fn id(number: u128) -> TreeGridRowId {
    TreeGridRowId::from_u128(number)
}

fn member(number: u128, name: &str) -> TreeGridRow {
    TreeGridRow::new(id(number), [name, "Float = 12"])
}

fn mount(rows: Vec<TreeGridRow>) -> (UiRuntime, UiInputCollector) {
    let mut grid = TreeGrid::new(vec![
        TreeGridColumn::new("Name", 180.0),
        TreeGridColumn::new("Value", 140.0),
    ]);
    grid.set_rows(rows).unwrap();
    (
        UiRuntime::new(UiScene::new(grid)),
        UiInputCollector::default(),
    )
}

fn grid(runtime: &UiRuntime) -> &TreeGrid {
    runtime.scene().root().as_any().downcast_ref().unwrap()
}

fn change_grid(runtime: &mut UiRuntime, change: impl FnOnce(&mut TreeGrid)) {
    let widget = runtime.scene().root().id();
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(widget, |widget| {
            change(widget.as_any_mut().downcast_mut().unwrap());
        })
        .unwrap();
}

fn update(runtime: &mut UiRuntime, input: &mut UiInputCollector) -> UiFrame {
    runtime.update_with_input(VIEWPORT, &input.next_frame_with_delta(None, 0.0))
}

fn center(rect: Rect) -> Vec2 {
    (rect.min + rect.max) * 0.5
}

fn click(runtime: &mut UiRuntime, input: &mut UiInputCollector, position: Vec2) -> UiFrame {
    input.pointer_moved(position);
    input.primary_pressed();
    input.primary_released();
    update(runtime, input)
}

fn key(runtime: &mut UiRuntime, input: &mut UiInputCollector, key: UiInputKey) -> UiFrame {
    input.key_input(key.clone(), true, false);
    input.key_input(key, false, false);
    update(runtime, input)
}

fn action_rows(frame: &UiFrame, kind: UiActionKind) -> Vec<TreeGridRowId> {
    frame
        .actions
        .iter()
        .filter(|action| action.kind == kind)
        .map(|action| match &action.value {
            UiActionValue::Item { id, .. } => *id,
            value => panic!("expected stable row identity, got {value:?}"),
        })
        .collect()
}

#[test]
fn hover_action_uses_first_column_and_preserves_selection_and_expansion() {
    use cell_icons::IconRef;
    let (mut runtime, mut input) = mount(vec![
        member(1, "Empty group")
            .with_children(true)
            .with_icon(IconRef::from_static("test/group"))
            .with_hover_action("add", IconRef::from_static("test/plus")),
        member(2, "Leaf").with_hover_action("other", IconRef::from_static("test/plus")),
    ]);
    change_grid(&mut runtime, |tree| {
        tree.set_selected(Some(id(2)));
    });
    update(&mut runtime, &mut input);
    let first = grid(&runtime).row_bounds(id(1)).unwrap();
    let second = grid(&runtime).row_bounds(id(2)).unwrap();
    let requests = |runtime: &UiRuntime, clip| {
        let mut collector = crate::IconRequestCollector::new(clip, 1.);
        runtime.scene().root().collect_icon_requests(&mut collector);
        collector.len()
    };
    assert_eq!(requests(&runtime, first), 1);
    // 悬停第二列也显示首列的按钮。
    input.pointer_moved(Vec2::new(250., center(first).y));
    update(&mut runtime, &mut input);
    assert_eq!(requests(&runtime, first), 2);
    assert_eq!(requests(&runtime, second), 0);
    let tree = grid(&runtime);
    let row = tree.rows.get(id(1)).unwrap();
    let icons = tree.row_icons(row, first);
    let button = icons.action.unwrap().1;
    assert!(button.max.x <= 180. && button.min.x > 140.);
    assert!(icons.leading.unwrap().1.min.x >= tree.disclosure_bounds(row, first).unwrap().max.x);
    let point = center(button);
    input.pointer_moved(point);
    input.primary_pressed();
    let down = update(&mut runtime, &mut input);
    assert!(action_rows(&down, UiActionKind::Activated).is_empty());
    input.primary_released();
    let frame = update(&mut runtime, &mut input);
    assert_eq!(action_rows(&frame, UiActionKind::Activated), [id(1)]);
    assert!(frame.actions.iter().any(|action| matches!(
        &action.value, UiActionValue::Item { index: 0, id: row, key: Some(key) }
            if *row == id(1) && key == "add"
    )));
    assert!(action_rows(&frame, UiActionKind::SelectionChanged).is_empty());
    assert!(action_rows(&frame, UiActionKind::Expanded).is_empty());
    assert_eq!(grid(&runtime).selected(), Some(id(2)));
    assert_eq!(grid(&runtime).is_expanded(id(1)), Some(false));

    for end in [
        Vec2::new(point.x, center(second).y),
        Vec2::new(80., point.y),
    ] {
        input.pointer_moved(point);
        input.primary_pressed();
        input.pointer_moved(end);
        input.primary_released();
        let frame = update(&mut runtime, &mut input);
        assert!(action_rows(&frame, UiActionKind::Activated).is_empty());
        assert_eq!(grid(&runtime).selected(), Some(id(2)));
    }
    let leaf = Vec2::new(point.x, center(second).y);
    let frame = click(&mut runtime, &mut input, leaf);
    assert_eq!(action_rows(&frame, UiActionKind::Activated), [id(2)]);
    assert_eq!(requests(&runtime, first), 1);
    change_grid(&mut runtime, |tree| tree.set_enabled(false));
    let frame = click(&mut runtime, &mut input, point);
    assert!(action_rows(&frame, UiActionKind::Activated).is_empty());
    assert_eq!(requests(&runtime, first), 1);
}

#[test]
fn cell_marker_follows_theme_and_selection_without_replacing_rows() {
    let marker = crate::ThemedMarker {
        light: math::Color32::from_rgb(3, 77, 55),
        dark: math::Color32::from_rgb(88, 219, 91),
    };
    let (mut runtime, mut input) = mount(vec![member(1, "Speed").with_cell_marker(1, marker)]);
    change_grid(&mut runtime, |grid| {
        grid.set_selected(Some(id(1)));
    });
    for theme in [crate::Theme::light(), crate::Theme::default()] {
        runtime.set_theme(theme).unwrap();
        let frame = update(&mut runtime, &mut input);
        assert_eq!(grid(&runtime).selected(), Some(id(1)));
        assert_eq!(grid(&runtime).cell_marker(id(1), 0), None);
        assert!(
            frame
                .mesh
                .vertices
                .iter()
                .any(|vertex| { vertex.color == marker.color(theme.mode) && vertex.pos.x >= 180. })
        );
    }
}

#[test]
fn hundred_thousand_rows_paint_only_viewport_work_across_wheel_scroll() {
    const ROWS: u128 = 100_000;
    let (mut runtime, mut input) = mount(
        std::iter::once(member(1, "Members").with_expanded(true))
            .chain((2..=ROWS).map(|number| member(number, "Sample").with_parent(id(1))))
            .collect(),
    );
    update(&mut runtime, &mut input);
    let tree = grid(&runtime);
    let revision = tree.visible_index_revision();
    let body = tree.body_bounds();
    let row_height = tree.row_bounds(id(2)).unwrap().height();
    let max_scroll = tree.max_scroll_offset();
    let viewport_rows = (body.height() / row_height).ceil() as usize;
    let mut previous_offset = 0.0;

    for (label, expected_row, target_offset) in [
        ("first", 1, 0.0),
        ("middle", ROWS / 2, max_scroll * 0.5),
        ("last", ROWS, max_scroll),
    ] {
        if target_offset > 0.0 {
            input.pointer_moved(center(body));
            input.scroll(Vec2::new(0.0, target_offset - previous_offset));
            let frame = update(&mut runtime, &mut input);
            assert!(frame.wheel_consumed, "{label}");
            assert!(frame.mesh_changed, "{label}");
            assert_eq!(frame.timings.layout_passes, 0, "{label}");
        }
        let tree = grid(&runtime);
        let stats = tree.paint_stats();
        eprintln!(
            "{label}: visited={}, laid_out_cells={}, mounted_rows={}",
            stats.visited_rows, stats.laid_out_cells, stats.mounted_rows
        );
        assert_eq!(tree.visible_row_count(), ROWS as usize, "{label}");
        assert_eq!(tree.visible_index_revision(), revision, "{label}");
        assert_eq!(tree.body_bounds(), body, "{label}");
        assert_eq!(tree.scroll_offset(), target_offset, "{label}");
        assert!(tree.row_bounds(id(expected_row)).is_some(), "{label}");
        assert!(
            (viewport_rows.saturating_sub(1)..=viewport_rows + 5).contains(&stats.visited_rows),
            "{label}"
        );
        assert!(
            (viewport_rows..=stats.visited_rows * 2).contains(&stats.laid_out_cells),
            "{label}"
        );
        assert_eq!(stats.mounted_rows, 0, "{label}");
        runtime.scene().root().visit_children(&mut |child| {
            panic!("{label}: unexpected mounted child {}", child.type_name())
        });
        previous_offset = target_offset;
    }
    assert!(grid(&runtime).row_bounds(id(1)).is_none());
}

#[test]
fn tree_navigation_and_collapse_restore_visible_focus_and_clamp_scroll() {
    let (mut runtime, mut input) = mount(
        std::iter::once(member(1, "Members"))
            .chain((2..=35).map(|number| member(number, "Sample").with_parent(id(1))))
            .collect(),
    );
    update(&mut runtime, &mut input);
    let root = center(grid(&runtime).row_bounds(id(1)).unwrap());
    let clicked = click(&mut runtime, &mut input, root);
    assert_eq!(
        action_rows(&clicked, UiActionKind::SelectionChanged),
        [id(1)]
    );
    assert_eq!(grid(&runtime).focused_row(), Some(id(1)));

    let opened = key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(action_rows(&opened, UiActionKind::Expanded), [id(1)]);
    assert_eq!(grid(&runtime).visible_row_count(), 35);
    key(&mut runtime, &mut input, UiInputKey::ArrowDown);
    assert_eq!(grid(&runtime).focused_row(), Some(id(2)));
    key(&mut runtime, &mut input, UiInputKey::ArrowLeft);
    assert_eq!(grid(&runtime).focused_row(), Some(id(1)));
    let closed = key(&mut runtime, &mut input, UiInputKey::ArrowLeft);
    assert_eq!(action_rows(&closed, UiActionKind::Collapsed), [id(1)]);
    assert_eq!(grid(&runtime).visible_row_count(), 1);
    key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(grid(&runtime).focused_row(), Some(id(2)));
    key(&mut runtime, &mut input, UiInputKey::End);
    assert_eq!(grid(&runtime).focused_row(), Some(id(35)));
    assert!(grid(&runtime).row_bounds(id(35)).is_some());
    assert!(grid(&runtime).scroll_offset() > 0.0);

    change_grid(&mut runtime, |tree| {
        assert!(tree.set_expanded(id(1), false))
    });
    update(&mut runtime, &mut input);
    let tree = grid(&runtime);
    assert_eq!(tree.visible_row_count(), 1);
    assert_eq!(tree.focused_row(), Some(id(1)));
    assert_eq!(tree.scroll_offset(), 0.0);
    assert_eq!(tree.max_scroll_offset(), 0.0);
    let activated = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(action_rows(&activated, UiActionKind::Activated), [id(1)]);
}

#[test]
fn pointer_hits_body_rows_without_selecting_the_fixed_header() {
    let (mut runtime, mut input) = mount((1..=25).map(|number| member(number, "Sample")).collect());
    update(&mut runtime, &mut input);
    let first_row = grid(&runtime).row_bounds(id(1)).unwrap();
    let header = Vec2::new(center(first_row).x, first_row.min.y - 1.0);
    let first_click = click(&mut runtime, &mut input, center(first_row));
    assert_eq!(
        action_rows(&first_click, UiActionKind::SelectionChanged),
        [id(1)]
    );
    assert_eq!(
        runtime.scene().focused_widget(),
        Some(runtime.scene().root().id())
    );

    input.scroll(Vec2::new(0.0, first_row.height()));
    assert!(update(&mut runtime, &mut input).wheel_consumed);
    let header_click = click(&mut runtime, &mut input, header);
    assert!(action_rows(&header_click, UiActionKind::SelectionChanged).is_empty());
    assert_eq!(grid(&runtime).selected(), Some(id(1)));
    let second_click = click(&mut runtime, &mut input, center(first_row));
    assert_eq!(
        action_rows(&second_click, UiActionKind::SelectionChanged),
        [id(2)]
    );
    assert_eq!(grid(&runtime).selected(), Some(id(2)));
}

#[test]
fn focusing_with_pointer_selects_the_row_under_it_in_an_unfocused_scrolled_grid() {
    let (mut runtime, mut input) = mount((1..=25).map(|number| member(number, "Sample")).collect());
    update(&mut runtime, &mut input);
    let first = grid(&runtime).row_bounds(id(1)).unwrap();
    let point = Vec2::new(center(first).x, first.min.y + first.height() * 0.25);
    let offset = first.height() * 0.75 + 1.0;
    input.pointer_moved(point);
    input.scroll(Vec2::new(0.0, offset));
    assert!(update(&mut runtime, &mut input).wheel_consumed);
    assert!(runtime.scene().focused_widget().is_none());
    let second = grid(&runtime).row_bounds(id(2)).unwrap();
    assert!(point.y > second.min.y && point.y < second.max.y);

    let clicked = click(&mut runtime, &mut input, point);
    assert_eq!(
        action_rows(&clicked, UiActionKind::SelectionChanged),
        [id(2)]
    );
    assert_eq!(grid(&runtime).scroll_offset(), offset);
    assert_eq!(grid(&runtime).focused_row(), Some(id(2)));
}

#[test]
fn captured_pointer_release_in_the_same_row_outside_ancestor_clip_does_not_select_it() {
    let mut child = TreeGrid::with_style(
        vec![TreeGridColumn::new("Name", 180.0)],
        TreeGridStyle {
            header_height: 28.0,
            row_height: 24.0,
            ..TreeGridStyle::default()
        },
    );
    child
        .set_rows((1..=25).map(|number| member(number, "Sample")).collect())
        .unwrap();
    let mut scroll = ScrollView::with_content(Box::new(child));
    scroll.set_padding(Vec2::splat(4.0));
    scroll.set_allow_horizontal_scroll(false);
    let mut runtime = UiRuntime::new(UiScene::new(scroll));
    let mut input = UiInputCollector::default();
    update(&mut runtime, &mut input);

    let scroll = runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<ScrollView>()
        .unwrap();
    let child = scroll.content().unwrap();
    let child_id = child.id();
    let grid = child.as_any().downcast_ref::<TreeGrid>().unwrap();
    let clip = scroll.viewport_rect();
    let row = grid.row_bounds(id(6)).unwrap();
    let inside = Vec2::new(center(row).x, clip.max.y - 2.0);
    let outside = Vec2::new(inside.x, clip.max.y + 2.0);
    assert!(inside.y > row.min.y && outside.y < row.max.y);

    input.pointer_moved(inside);
    input.primary_pressed();
    let pressed = update(&mut runtime, &mut input);
    assert!(action_rows(&pressed, UiActionKind::SelectionChanged).is_empty());
    input.pointer_moved(outside);
    input.primary_released();
    let released = update(&mut runtime, &mut input);
    assert!(released.ui_events.iter().any(|record| {
        record.widget == child_id
            && record.phase == UiEventPhase::Target
            && matches!(&record.event.kind, UiEventKind::Pointer(event) if event.kind == PointerEventKind::Up)
    }));
    assert!(action_rows(&released, UiActionKind::SelectionChanged).is_empty());
    let clicked = click(&mut runtime, &mut input, inside);
    assert_eq!(
        action_rows(&clicked, UiActionKind::SelectionChanged),
        [id(6)]
    );
}

#[test]
fn row_drag_uses_scene_coordinates_through_a_scrolled_ancestor() {
    use std::{cell::Cell, rc::Rc};

    use super::TreeGridRowDragHandler;
    use crate::{OverlayKind, OverlayPointerPolicy, UiModifiers};

    type DropReceipt = (TreeGridRowId, Vec2, UiModifiers);

    struct DragHandler(Rc<Cell<Option<DropReceipt>>>);

    impl TreeGridRowDragHandler for DragHandler {
        fn drag_label(&self, row: TreeGridRowId) -> Option<&str> {
            (row == id(4)).then_some("Fourth")
        }

        fn drop_row(&mut self, row: TreeGridRowId, position: Vec2, modifiers: UiModifiers) {
            self.0.set(Some((row, position, modifiers)));
        }
    }

    let mut tree = TreeGrid::with_style(
        vec![TreeGridColumn::new("Name", 180.0)],
        TreeGridStyle {
            header_height: 28.0,
            row_height: 24.0,
            ..TreeGridStyle::default()
        },
    );
    tree.set_rows((1..=25).map(|number| member(number, "Sample")).collect())
        .unwrap();
    let receipt = Rc::new(Cell::new(None));
    tree.set_row_drag_handler(Some(Box::new(DragHandler(receipt.clone()))));
    let tree_id = tree.id;
    let mut scroll = ScrollView::with_content(Box::new(tree));
    scroll.set_allow_horizontal_scroll(false);
    let mut runtime = UiRuntime::new(UiScene::new(scroll));
    let mut input = UiInputCollector::default();
    update(&mut runtime, &mut input);
    let scroll_id = runtime.scene().root().id();
    runtime.scene_mut().with_widget_mut(scroll_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<ScrollView>()
            .unwrap()
            .set_scroll_offset(Vec2::new(0.0, 37.0));
    });
    update(&mut runtime, &mut input);
    let scroll = runtime
        .scene()
        .root()
        .as_any()
        .downcast_ref::<ScrollView>()
        .unwrap();
    let tree = scroll
        .content()
        .unwrap()
        .as_any()
        .downcast_ref::<TreeGrid>()
        .unwrap();
    let offset = scroll.scroll_offset();
    assert!(offset.y > 0.0);
    let start = center(tree.row_bounds(id(4)).unwrap()) - offset;
    let end = Vec2::new(VIEWPORT.x - 5.0, start.y + 10.0);
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(end);
    update(&mut runtime, &mut input);
    let overlay = runtime
        .scene()
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == tree_id && entry.kind == OverlayKind::DragPreview)
        .expect("drag preview leaves the scrolled viewport");
    assert_eq!(overlay.bounds.min, end + Vec2::splat(14.0));
    assert_eq!(overlay.pointer_policy, OverlayPointerPolicy::PassThrough);

    let modifiers = UiModifiers {
        alt: true,
        ..Default::default()
    };
    input.modifiers_input(modifiers);
    input.primary_released();
    let frame = update(&mut runtime, &mut input);
    assert_eq!(receipt.take(), Some((id(4), end, modifiers)));
    assert!(action_rows(&frame, UiActionKind::SelectionChanged).is_empty());
}

#[test]
fn replacing_reordered_and_renamed_rows_preserves_selection_and_focus_by_id() {
    let (mut runtime, mut input) = mount(vec![
        member(1, "First"),
        member(2, "Second"),
        member(3, "Third"),
    ]);
    update(&mut runtime, &mut input);
    let second_row = center(grid(&runtime).row_bounds(id(2)).unwrap());
    click(&mut runtime, &mut input, second_row);

    change_grid(&mut runtime, |tree| {
        tree.set_rows(vec![
            member(3, "Third"),
            member(1, "First"),
            member(2, "Renamed"),
        ])
        .unwrap();
    });
    update(&mut runtime, &mut input);
    assert_eq!(grid(&runtime).focused_row(), Some(id(2)));
    assert_eq!(grid(&runtime).selected(), Some(id(2)));
    assert_ne!(
        center(grid(&runtime).row_bounds(id(2)).unwrap()),
        second_row
    );
    let activated = key(&mut runtime, &mut input, UiInputKey::Enter);
    assert_eq!(action_rows(&activated, UiActionKind::Activated), [id(2)]);
}

#[test]
fn loading_children_keeps_the_lazy_branch_expanded() {
    let (mut runtime, mut input) = mount(vec![member(1, "Members").with_children(true)]);
    update(&mut runtime, &mut input);
    let tree = grid(&runtime);
    let row = tree.rows.get(id(1)).unwrap();
    let bounds = tree.row_bounds(id(1)).unwrap();
    let disclosure = center(tree.disclosure_bounds(row, bounds).unwrap());
    let expanded = click(&mut runtime, &mut input, disclosure);
    assert_eq!(action_rows(&expanded, UiActionKind::Expanded), [id(1)]);
    assert!(action_rows(&expanded, UiActionKind::SelectionChanged).is_empty());
    assert_eq!(grid(&runtime).visible_row_count(), 1);

    change_grid(&mut runtime, |tree| {
        tree.set_rows(vec![
            member(1, "Members"),
            member(2, "Loaded").with_parent(id(1)),
        ])
        .unwrap();
    });
    update(&mut runtime, &mut input);
    assert_eq!(grid(&runtime).visible_row_count(), 2);
    assert!(grid(&runtime).row_bounds(id(2)).is_some());
    assert_eq!(grid(&runtime).focused_row(), Some(id(1)));
    key(&mut runtime, &mut input, UiInputKey::ArrowRight);
    assert_eq!(grid(&runtime).focused_row(), Some(id(2)));
}

#[test]
fn invalid_replacement_preserves_the_current_tree_and_interaction_state() {
    let (mut runtime, mut input) = mount(vec![member(1, "First"), member(2, "Second")]);
    update(&mut runtime, &mut input);
    let row = grid(&runtime).row_bounds(id(2)).unwrap();
    click(&mut runtime, &mut input, center(row));
    let revision = grid(&runtime).visible_index_revision();

    let duplicate = vec![member(10, "Duplicate"), member(10, "Duplicate")];
    let cycle = vec![
        member(10, "Root"),
        member(11, "Cycle A").with_parent(id(12)),
        member(12, "Cycle B").with_parent(id(11)),
    ];
    for (invalid, expected) in [
        (duplicate, TreeGridError::DuplicateId(id(10))),
        (cycle, TreeGridError::ParentCycle(id(11))),
    ] {
        change_grid(&mut runtime, |tree| {
            assert_eq!(tree.set_rows(invalid), Err(expected))
        });
        update(&mut runtime, &mut input);
        let tree = grid(&runtime);
        assert_eq!(tree.visible_index_revision(), revision);
        assert_eq!(tree.visible_row_count(), 2);
        assert_eq!(tree.focused_row(), Some(id(2)));
        assert_eq!(tree.selected(), Some(id(2)));
        assert_eq!(tree.row_bounds(id(2)), Some(row));
    }
}

#[test]
fn fractional_scroll_paints_body_glyphs_clipped_below_unchanged_header() {
    let (mut runtime, mut input) = mount((1..=25).map(|number| member(number, "Sample")).collect());
    let first = update(&mut runtime, &mut input);
    let bounds = grid(&runtime).body_bounds();
    let row = grid(&runtime).row_bounds(id(1)).unwrap();
    let first_body_glyph = first
        .mesh
        .glyphs
        .iter()
        .find(|glyph| glyph.min.y >= row.min.y && glyph.max.y <= row.max.y)
        .unwrap();
    let offset = (first_body_glyph.min.y + first_body_glyph.max.y) * 0.5 - bounds.min.y;
    input.pointer_moved(center(bounds));
    input.scroll(Vec2::new(0.0, offset));
    let scrolled = update(&mut runtime, &mut input);
    let header_glyphs = |frame: &UiFrame| {
        frame
            .mesh
            .glyphs
            .iter()
            .filter(|glyph| glyph.clip_min.y < bounds.min.y && glyph.max.y <= bounds.min.y)
            .map(|glyph| (glyph.min, glyph.max, glyph.clip_min, glyph.clip_max))
            .collect::<Vec<_>>()
    };

    let header = header_glyphs(&first);
    assert!(!header.is_empty());
    assert_eq!(header, header_glyphs(&scrolled));
    let body_glyphs = scrolled
        .mesh
        .glyphs
        .iter()
        .filter(|glyph| glyph.max.y > bounds.min.y);
    assert!(body_glyphs.clone().any(|glyph| glyph.min.y < bounds.min.y));
    for glyph in body_glyphs {
        assert!(glyph.clip_min.y >= bounds.min.y);
        assert!(glyph.clip_max.y <= bounds.max.y);
    }
}

#[test]
fn ancestor_clip_bounds_row_visits_and_text_paint() {
    let (mut runtime, mut input) = mount((1..=25).map(|number| member(number, "Sample")).collect());
    update(&mut runtime, &mut input);
    let tree = grid(&runtime);
    let row = tree.row_bounds(id(4)).unwrap();
    let ancestor = Rect::from_min_max(
        Vec2::new(row.min.x + 12.0, row.min.y + 1.0),
        Vec2::new(row.max.x - 12.0, row.max.y - 1.0),
    );
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    renderer.push_clip(ancestor);
    renderer.render_widget(runtime.scene().root());
    let mesh = renderer.into_mesh();

    assert_eq!(tree.paint_stats().visited_rows, 1);
    assert!(!mesh.glyphs.is_empty());
    for glyph in mesh.glyphs {
        assert!(glyph.clip_min.x >= ancestor.min.x && glyph.clip_max.x <= ancestor.max.x);
        assert!(glyph.clip_min.y >= ancestor.min.y && glyph.clip_max.y <= ancestor.max.y);
    }
}

#[test]
fn dragging_header_divider_resizes_adjacent_columns_and_sets_cursor() {
    use crate::CursorIcon;

    let (mut runtime, mut input) = mount((1..=5).map(|number| member(number, "Sample")).collect());
    update(&mut runtime, &mut input);
    let header = grid(&runtime).header_bounds();
    let divider = Vec2::new(180.0, center(header).y);

    input.pointer_moved(divider);
    let hovered = update(&mut runtime, &mut input);
    assert_eq!(hovered.cursor_icon, Some(CursorIcon::EwResize));
    assert!(action_rows(&hovered, UiActionKind::SelectionChanged).is_empty());

    input.primary_pressed();
    input.pointer_moved(Vec2::new(divider.x + 35.0, divider.y));
    let dragging = update(&mut runtime, &mut input);
    assert_eq!(dragging.cursor_icon, Some(CursorIcon::EwResize));
    assert!(dragging.mesh_changed);
    assert_eq!(grid(&runtime).column_width(0), Some(215.0));
    assert_eq!(grid(&runtime).column_width(1), Some(105.0));

    input.primary_released();
    let released = update(&mut runtime, &mut input);
    assert!(action_rows(&released, UiActionKind::SelectionChanged).is_empty());
    assert_eq!(grid(&runtime).column_width(0), Some(215.0));
    assert_eq!(grid(&runtime).column_width(1), Some(105.0));
}

#[test]
fn header_column_resize_clamps_to_min_width_and_escape_reverts() {
    let mut tree = TreeGrid::new(vec![
        TreeGridColumn::new("Name", 180.0).with_min_width(60.0),
        TreeGridColumn::new("Value", 140.0).with_min_width(50.0),
    ]);
    tree.set_rows(vec![member(1, "Alpha")]).unwrap();
    let mut runtime = UiRuntime::new(UiScene::new(tree));
    let mut input = UiInputCollector::default();
    update(&mut runtime, &mut input);

    let y = center(grid(&runtime).header_bounds()).y;
    input.pointer_moved(Vec2::new(180.0, y));
    input.primary_pressed();
    input.pointer_moved(Vec2::new(10.0, y));
    update(&mut runtime, &mut input);
    assert_eq!(grid(&runtime).column_width(0), Some(60.0));
    assert_eq!(grid(&runtime).column_width(1), Some(260.0));

    input.pointer_moved(Vec2::new(350.0, y));
    update(&mut runtime, &mut input);
    assert_eq!(grid(&runtime).column_width(0), Some(270.0));
    assert_eq!(grid(&runtime).column_width(1), Some(50.0));

    // Escape cancels pointer capture and restores pre-drag column widths.
    key(&mut runtime, &mut input, UiInputKey::Escape);
    assert_eq!(grid(&runtime).column_width(0), Some(180.0));
    assert_eq!(grid(&runtime).column_width(1), Some(140.0));
}

#[test]
fn set_columns_preserves_user_resized_column_ratios_across_layout_updates() {
    let (mut runtime, mut input) = mount(vec![member(1, "Alpha")]);
    update(&mut runtime, &mut input);
    let y = center(grid(&runtime).header_bounds()).y;
    input.pointer_moved(Vec2::new(180.0, y));
    input.primary_pressed();
    input.pointer_moved(Vec2::new(240.0, y));
    input.primary_released();
    update(&mut runtime, &mut input);
    assert_eq!(grid(&runtime).column_width(0), Some(240.0));
    assert_eq!(grid(&runtime).column_width(1), Some(80.0));

    // Same total width & titles: keeps exact user widths untouched.
    change_grid(&mut runtime, |tree| {
        tree.set_columns(vec![
            TreeGridColumn::new("Name", 180.0),
            TreeGridColumn::new("Value", 140.0),
        ]);
    });
    assert_eq!(grid(&runtime).column_width(0), Some(240.0));
    assert_eq!(grid(&runtime).column_width(1), Some(80.0));

    // Container resized to 400 total usable width: scales 3:1 ratio proportionally.
    change_grid(&mut runtime, |tree| {
        tree.set_columns(vec![
            TreeGridColumn::new("Name", 220.0),
            TreeGridColumn::new("Value", 180.0),
        ]);
    });
    assert_eq!(grid(&runtime).column_width(0), Some(300.0));
    assert_eq!(grid(&runtime).column_width(1), Some(100.0));

    // Different column schema resets customization.
    change_grid(&mut runtime, |tree| {
        tree.set_columns(vec![
            TreeGridColumn::new("Key", 120.0),
            TreeGridColumn::new("Value", 200.0),
        ]);
    });
    assert_eq!(grid(&runtime).column_width(0), Some(120.0));
    assert_eq!(grid(&runtime).column_width(1), Some(200.0));
}

#[test]
fn inline_editor_holds_the_row_identity_and_cancels_without_a_virtual_selection() {
    use crate::{TextInput, Widget};
    let (mut ui, mut input) = mount((1..=25).map(|n| member(n, "row")).collect());
    update(&mut ui, &mut input);
    let host = grid(&ui).id();
    change_grid(&mut ui, |g| {
        g.set_selected(Some(id(25)));
    });
    let revision = grid(&ui).visible_index_revision();
    for anchor in [Some(id(25)), None] {
        let edit = TextInput::new();
        let field = edit.id();
        ui.scene_mut()
            .with_widget_mut(host, |w| {
                w.as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_inline_editor(anchor, Some(Box::new(edit)));
            })
            .unwrap();
        ui.scene_mut().request_focus(field);
        update(&mut ui, &mut input);
        let bounds = ui.scene().with_widget(field, |w| w.bounds()).unwrap();
        let body = grid(&ui).body_bounds();
        assert!(
            bounds.height() > 0. && bounds.min.y >= body.min.y && bounds.max.y <= body.max.y,
            "editor {anchor:?}: {bounds:?} in {body:?}"
        );
        if let Some(row) = anchor {
            assert_eq!(grid(&ui).row_bounds(row).unwrap().min.y, bounds.min.y);
        } else {
            assert_eq!(body.min.y, bounds.min.y);
        }
        assert_eq!(ui.scene().navigation_modal_scope(), None);
        assert_eq!(ui.scene().focused_widget(), Some(field));
        let frame = key(&mut ui, &mut input, UiInputKey::Escape);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == host && a.kind == UiActionKind::EditCancelled)
                .count(),
            1
        );
        ui.scene_mut()
            .with_widget_mut(host, |w| {
                w.as_any_mut()
                    .downcast_mut::<TreeGrid>()
                    .unwrap()
                    .set_inline_editor(None, None);
            })
            .unwrap();
        update(&mut ui, &mut input);
        assert_eq!(grid(&ui).visible_index_revision(), revision);
        assert_eq!(grid(&ui).selected(), Some(id(25)));
        assert!(ui.scene().with_widget(field, |_| ()).is_none());
    }
}

#[test]
fn inline_editor_tracks_row_moves_on_expand_set_rows_and_scroll() {
    use crate::{TextInput, Widget};
    let rows = vec![
        TreeGridRow::new(id(1), ["group", "dir"]).with_expanded(false),
        TreeGridRow::new(id(2), ["child-a", "leaf"]).with_parent(id(1)),
        TreeGridRow::new(id(3), ["child-b", "leaf"]).with_parent(id(1)),
        TreeGridRow::new(id(4), ["target", "leaf"]),
        TreeGridRow::new(id(5), ["tail-1", "leaf"]),
        TreeGridRow::new(id(6), ["tail-2", "leaf"]),
        TreeGridRow::new(id(7), ["tail-3", "leaf"]),
        TreeGridRow::new(id(8), ["tail-4", "leaf"]),
        TreeGridRow::new(id(9), ["tail-5", "leaf"]),
        TreeGridRow::new(id(10), ["tail-6", "leaf"]),
        TreeGridRow::new(id(11), ["tail-7", "leaf"]),
        TreeGridRow::new(id(12), ["tail-8", "leaf"]),
    ];
    let (mut ui, mut input) = mount(rows);
    update(&mut ui, &mut input);
    let host = grid(&ui).id();
    let edit = TextInput::new();
    let field = edit.id();
    ui.scene_mut()
        .with_widget_mut(host, |w| {
            w.as_any_mut()
                .downcast_mut::<TreeGrid>()
                .unwrap()
                .set_inline_editor(Some(id(4)), Some(Box::new(edit)));
        })
        .unwrap();
    update(&mut ui, &mut input);
    let y_initial = ui.scene().with_widget(field, |w| w.bounds().min.y).unwrap();

    // 1. 展开上方分支：目标行从第 1 行下移到第 3 行，内联编辑器必须同步下移。
    change_grid(&mut ui, |g| {
        assert!(g.set_expanded(id(1), true));
    });
    let y_after_expand = ui.scene().with_widget(field, |w| w.bounds().min.y).unwrap();
    assert!(
        y_after_expand > y_initial,
        "expanding ancestor above inline row must move inline editor down: {y_initial} -> {y_after_expand}"
    );
    assert_eq!(grid(&ui).row_bounds(id(4)).unwrap().min.y, y_after_expand);

    // 2. 通过 set_rows 改变目标行顺序：内联编辑器必须同步跟随新位置。
    change_grid(&mut ui, |g| {
        g.set_rows(vec![
            TreeGridRow::new(id(4), ["target", "leaf"]),
            TreeGridRow::new(id(5), ["tail-1", "leaf"]),
            TreeGridRow::new(id(6), ["tail-2", "leaf"]),
            TreeGridRow::new(id(7), ["tail-3", "leaf"]),
            TreeGridRow::new(id(8), ["tail-4", "leaf"]),
            TreeGridRow::new(id(9), ["tail-5", "leaf"]),
            TreeGridRow::new(id(10), ["tail-6", "leaf"]),
            TreeGridRow::new(id(11), ["tail-7", "leaf"]),
            TreeGridRow::new(id(12), ["tail-8", "leaf"]),
            TreeGridRow::new(id(13), ["tail-9", "leaf"]),
            TreeGridRow::new(id(14), ["tail-10", "leaf"]),
        ])
        .unwrap();
    });
    let y_after_set_rows = ui.scene().with_widget(field, |w| w.bounds().min.y).unwrap();
    assert_eq!(
        y_after_set_rows,
        grid(&ui).body_bounds().min.y,
        "moving target row to index 0 via set_rows must move inline editor to top"
    );

    // 3. 滚动列表：内联编辑器必须随滚动偏移移动，不得停留在旧坐标。
    change_grid(&mut ui, |g| {
        assert!(g.set_scroll_offset(10.0));
    });
    let y_after_scroll = ui.scene().with_widget(field, |w| w.bounds().min.y).unwrap();
    assert!(
        (y_after_scroll - (y_after_set_rows - 10.0)).abs() < 1e-3,
        "scrolling must shift inline editor by -scroll_offset: {y_after_set_rows} -> {y_after_scroll}"
    );
}

#[test]
fn color_only_theme_switch_is_paint_only_while_metric_change_triggers_layout() {
    use crate::{Theme, Widget, WidgetInvalidation};
    let (mut ui, mut input) = mount((1..=6).map(|n| member(n, "row")).collect());
    update(&mut ui, &mut input);
    assert_eq!(grid(&ui).invalidation(), WidgetInvalidation::Clean);

    // 仅颜色变化（Dark -> Light，尺寸度量一致）只应触发 Paint，不得触发 Layout。
    change_grid(&mut ui, |g| {
        g.apply_theme(&Theme::light());
    });
    assert_eq!(grid(&ui).invalidation(), WidgetInvalidation::Paint);
    update(&mut ui, &mut input);

    // 重复应用同一主题不得产生任何失效。
    change_grid(&mut ui, |g| {
        g.apply_theme(&Theme::light());
    });
    assert_eq!(grid(&ui).invalidation(), WidgetInvalidation::Clean);

    // 改变行高度量必须触发 Layout。
    let mut taller = Theme::light();
    taller.metrics.control_height_compact += 4.0;
    change_grid(&mut ui, |g| {
        g.apply_theme(&taller);
    });
    assert_eq!(grid(&ui).invalidation(), WidgetInvalidation::Layout);
}

#[test]
fn sort_and_filter_preserve_hierarchy_and_use_natural_numeric_order() {
    use super::TreeGridSortOrder;
    let rows = vec![
        TreeGridRow::new(id(1), ["group-a", "2"]).with_expanded(true),
        TreeGridRow::new(id(2), ["beta", "10"]).with_parent(id(1)),
        TreeGridRow::new(id(3), ["alpha", "3"]).with_parent(id(1)),
        TreeGridRow::new(id(4), ["group-b", "1"]).with_expanded(false),
        TreeGridRow::new(id(5), ["hidden-match", "99"]).with_parent(id(4)),
    ];
    let (mut ui, mut input) = mount(rows);
    update(&mut ui, &mut input);

    // Ascending numeric sort on column 1 puts id(3)="3" before id(2)="10", and id(4)="1" before id(1)="2".
    change_grid(&mut ui, |g| {
        assert_eq!(g.toggle_sort(1), TreeGridSortOrder::Ascending);
    });
    assert_eq!(
        grid(&ui).sort_state(),
        Some((1, TreeGridSortOrder::Ascending))
    );
    assert_eq!(grid(&ui).rows.visible, vec![3, 0, 2, 1]);

    // Descending reverses sibling order while keeping parent-child grouping intact.
    change_grid(&mut ui, |g| {
        assert_eq!(g.toggle_sort(1), TreeGridSortOrder::Descending);
    });
    assert_eq!(grid(&ui).rows.visible, vec![0, 1, 2, 3]);

    // Filter matching a collapsed child keeps its ancestor chain visible.
    change_grid(&mut ui, |g| {
        g.set_filter("HIDDEN-MATCH");
    });
    assert_eq!(grid(&ui).visible_row_count(), 2);
    assert!(grid(&ui).row_bounds(id(4)).is_some());
    assert!(grid(&ui).row_bounds(id(5)).is_some());

    // Clear filter and sort restores default visible count.
    change_grid(&mut ui, |g| {
        g.clear_filter();
        assert_eq!(g.toggle_sort(1), TreeGridSortOrder::None);
    });
    assert_eq!(grid(&ui).sort_state(), None);
    assert_eq!(grid(&ui).visible_row_count(), 4);
}

#[test]
fn clicking_header_column_toggles_sort_without_stealing_divider_drag() {
    use super::TreeGridSortOrder;
    let (mut ui, mut input) = mount(vec![
        TreeGridRow::new(id(1), ["zeta", "2"]),
        TreeGridRow::new(id(2), ["alpha", "1"]),
    ]);
    update(&mut ui, &mut input);
    let header = grid(&ui).header_bounds();
    let click_pt = Vec2::new(header.min.x + 30.0, (header.min.y + header.max.y) * 0.5);

    click(&mut ui, &mut input, click_pt);
    assert_eq!(
        grid(&ui).sort_state(),
        Some((0, TreeGridSortOrder::Ascending))
    );
    assert_eq!(grid(&ui).rows.visible, vec![1, 0]);

    click(&mut ui, &mut input, click_pt);
    assert_eq!(
        grid(&ui).sort_state(),
        Some((0, TreeGridSortOrder::Descending))
    );
    assert_eq!(grid(&ui).rows.visible, vec![0, 1]);
}

#[test]
fn horizontal_scroll_and_frozen_columns_pin_leading_column_and_clip_scrolled_cells() {
    use crate::widgets::widget::{Widget, WidgetSurface};
    let mut tree = TreeGrid::new(vec![
        TreeGridColumn::new("Name", 120.0),
        TreeGridColumn::new("ColA", 140.0),
        TreeGridColumn::new("ColB", 140.0),
        TreeGridColumn::new("ColC", 140.0),
    ]);
    tree.set_rows(vec![TreeGridRow::new(id(1), ["root", "a", "b", "c"])])
        .unwrap();
    tree.set_frozen_columns(1);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 180.0));

    assert_eq!(tree.frozen_columns(), 1);
    assert_eq!(tree.frozen_column_width(), 120.0);
    assert_eq!(tree.total_column_width(), 540.0);
    assert_eq!(tree.max_horizontal_scroll_offset(), 240.0);
    assert!(!tree.set_horizontal_scroll_offset(f32::NAN));
    assert!(tree.set_horizontal_scroll_offset(200.0));
    assert_eq!(tree.horizontal_scroll_offset(), 200.0);

    let rects = tree.column_rects(tree.row_viewport());
    // Column 0 stays pinned at [0, 120].
    assert_eq!(rects[0].0, 0);
    assert_eq!(rects[0].1.min.x, 0.0);
    assert_eq!(rects[0].1.max.x, 120.0);
    // Column 1 is scrolled out completely; columns 2 and 3 occupy [120, 300].
    assert!(rects.iter().all(|(col, _)| *col != 1));
    assert!(rects.iter().any(|(col, r)| *col == 2 && r.min.x == 120.0 && r.max.x == 200.0));
    assert!(rects.iter().any(|(col, r)| *col == 3 && r.min.x == 200.0 && r.max.x == 300.0));

    // Wheel delta.x scrolls horizontally and clamps to max offset.
    assert!(tree.handle_scroll(Vec2::new(100.0, 0.0)));
    assert_eq!(tree.horizontal_scroll_offset(), 240.0);
    // Header divider between frozen column 0 and non-adjacent column 2 cannot be resized.
    let header_y = (tree.header_bounds().min.y + tree.header_bounds().max.y) * 0.5;
    assert_eq!(tree.divider_hit(Vec2::new(120.0, header_y)), None);
    // Divider between adjacent scrolled columns 2 and 3 remains resizable.
    let col2_right = tree
        .column_rects(tree.header_content_bounds())
        .into_iter()
        .find(|(col, _)| *col == 2)
        .unwrap()
        .1
        .max
        .x;
    assert_eq!(tree.divider_hit(Vec2::new(col2_right, header_y)), Some((2, 3)));
}
