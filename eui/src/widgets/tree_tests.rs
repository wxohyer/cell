use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt, WidgetSurface};
use input::UiModifiers;

use super::*;

fn selection_tree(multi_select: bool) -> TreeView {
    let mut tree = TreeView::new();
    for key in ["a", "b", "c", "d"] {
        let mut node = TreeNode::new(key).with_key(key);
        node.enabled = key != "b";
        tree.add_root(node);
    }
    tree.set_multi_select(multi_select);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    tree.mark_clean();
    tree
}

fn pointer_event(
    tree: &mut TreeView,
    kind: PointerEventKind,
    button: PointerButton,
    position: Vec2,
    modifiers: UiModifiers,
) -> super::super::widget::event_context::EventOutput {
    let id = tree.id();
    let path = [id];
    let mut context = EventContext::new(UiEventPhase::Target, id, id, &path);
    tree.handle_event(
        &mut context,
        &UiEvent {
            target: id,
            kind: UiEventKind::Pointer(super::super::widget::PointerEvent {
                kind,
                button,
                position,
                pressed: kind == PointerEventKind::Down,
                modifiers,
            }),
        },
    );
    context.finish().1
}

fn click_key(
    tree: &mut TreeView,
    key: &str,
    modifiers: UiModifiers,
) -> super::super::widget::event_context::EventOutput {
    let bounds = tree.row_bounds_for_key(key).unwrap();
    let position = (bounds.min + bounds.max) * 0.5;
    pointer_event(
        tree,
        PointerEventKind::Down,
        PointerButton::Primary,
        position,
        modifiers,
    );
    // 按住期间修饰键变化不能重新解释原手势。
    pointer_event(
        tree,
        PointerEventKind::Up,
        PointerButton::Primary,
        position,
        UiModifiers::default(),
    )
}

#[test]
fn row_button_emits_its_own_key_and_requires_release_on_the_same_button() {
    let mut tree = TreeView::new();
    tree.add_root(TreeNode::new("Part").with_key("part").with_row_action(
        IconRef::from_static("test/eye"),
        "Hide Part".into(),
        true,
    ));
    tree.layout(Vec2::ZERO, Vec2::new(180., 80.));
    let row = &tree.rows[0];
    let button = row_action_bounds(row, &tree.style);
    let inside = (button.min + button.max) * 0.5;
    let label = (row.bounds.min + row.bounds.max) * 0.5;
    let id = row.action.as_ref().unwrap().id;
    for (release, expected) in [(label, false), (inside, true)] {
        pointer_event(
            &mut tree,
            PointerEventKind::Down,
            PointerButton::Primary,
            inside,
            UiModifiers::default(),
        );
        let output = pointer_event(
            &mut tree,
            PointerEventKind::Up,
            PointerButton::Primary,
            release,
            UiModifiers::default(),
        );
        assert_eq!(
            output
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::Custom),
            expected
        );
        assert_eq!(tree.selected(), None);
    }
    let update = tree
        .perform_semantics_action(id, &crate::SemanticsAction::Activate)
        .unwrap();
    assert!(
        matches!(&update.actions[0].value,UiActionValue::Selection{key:Some(UiSelectionKey::Text(key)),..} if key=="part")
    );
    assert_eq!(
        tree.semantics_children()[0].children[0].semantics.role,
        SemanticsRole::Button
    );
}

#[test]
fn single_selection_stays_default_even_for_modified_clicks() {
    let mut tree = selection_tree(false);
    assert!(!tree.multi_select());
    click_key(&mut tree, "a", UiModifiers::default());
    let output = click_key(
        &mut tree,
        "c",
        UiModifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["c"]);
    assert_eq!(tree.primary_key(), Some("c"));
    assert!(matches!(
        output.actions.iter().find(|action| action.kind == UiActionKind::SelectionChanged).map(|action| &action.value),
        Some(UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. }) if key == "c"
    ));
}

#[test]
fn multi_selection_toggle_emits_complete_ordered_set_and_can_clear_last_item() {
    let mut tree = selection_tree(true);
    click_key(&mut tree, "d", UiModifiers::default());
    let output = click_key(
        &mut tree,
        "a",
        UiModifiers {
            command: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "d"]);
    assert_eq!(tree.primary_key(), Some("a"));
    assert!(matches!(
        output.actions.iter().find(|action| action.kind == UiActionKind::SelectionChanged).map(|action| &action.value),
        Some(UiActionValue::SelectionSet { keys, primary: Some(UiSelectionKey::Text(primary)) })
            if keys == &vec![UiSelectionKey::Text("a".into()), UiSelectionKey::Text("d".into())] && primary == "a"
    ));
    click_key(
        &mut tree,
        "d",
        UiModifiers {
            control: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.primary_key(), Some("a"));
    let output = click_key(
        &mut tree,
        "a",
        UiModifiers {
            control: true,
            ..Default::default()
        },
    );
    assert!(tree.selected_keys().is_empty());
    assert_eq!(tree.selected(), None);
    assert!(output.actions.iter().any(|action| {
        action.kind == UiActionKind::SelectionChanged
            && matches!(&action.value,
            UiActionValue::SelectionSet { keys, primary: None } if keys.is_empty())
    }));
}

#[test]
fn shift_click_extends_from_fixed_anchor_and_skips_disabled_rows() {
    let mut tree = selection_tree(true);
    click_key(&mut tree, "a", UiModifiers::default());
    click_key(
        &mut tree,
        "d",
        UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "c", "d"]);
    assert_eq!(tree.primary_key(), Some("d"));
    click_key(
        &mut tree,
        "c",
        UiModifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "c"]);
    click_key(&mut tree, "b", UiModifiers::default());
    assert_eq!(tree.selected_keys(), ["a", "c"]);
}

#[test]
fn keyboard_range_expands_and_contracts_through_enabled_rows() {
    let mut tree = selection_tree(true);
    tree.set_selected_keys(&["a".into()], None);
    let navigate = |tree: &mut TreeView, edit| {
        tree.update_interaction(EventState {
            focus: true,
            text_edit: Some(edit),
            ..Default::default()
        })
    };
    navigate(
        &mut tree,
        super::super::widget::TextEditState {
            move_down: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "c"]);
    navigate(
        &mut tree,
        super::super::widget::TextEditState {
            move_to_end: true,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "c", "d"]);
    navigate(
        &mut tree,
        super::super::widget::TextEditState {
            move_up: 1,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a", "c"]);
    navigate(
        &mut tree,
        super::super::widget::TextEditState {
            move_to_start: true,
            extend_selection: true,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["a"]);
    navigate(
        &mut tree,
        super::super::widget::TextEditState {
            move_down: 1,
            ..Default::default()
        },
    );
    assert_eq!(tree.selected_keys(), ["c"]);
}

#[test]
fn collapsed_selection_survives_and_removed_nodes_are_pruned() {
    let mut tree = TreeView::new();
    let mut root = TreeNode::new("Root").with_key("root");
    let child = root.add_child(TreeNode::new("Child").with_key("child"));
    let root_id = tree.add_root(root);
    tree.set_multi_select(true);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    tree.set_selected_keys(&["child".into(), "root".into()], Some("child"));
    tree.set_node_expanded(root_id, false);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    assert_eq!(tree.selected_keys(), ["root", "child"]);
    assert_eq!(tree.selected(), Some(child));
    let mut roots = tree.roots().to_vec();
    roots[0].children.clear();
    tree.set_roots(roots);
    assert_eq!(tree.selected_keys(), ["root"]);
    assert_eq!(tree.primary_key(), Some("root"));
}

#[test]
fn secondary_click_preserves_selected_group_but_replaces_for_another_target() {
    let mut tree = selection_tree(true);
    tree.set_selected_keys(&["a".into(), "c".into()], Some("a"));
    let bounds = tree.row_bounds_for_key("c").unwrap();
    let output = pointer_event(
        &mut tree,
        PointerEventKind::Down,
        PointerButton::Secondary,
        (bounds.min + bounds.max) * 0.5,
        UiModifiers::default(),
    );
    assert_eq!(tree.selected_keys(), ["a", "c"]);
    assert_eq!(tree.primary_key(), Some("a"));
    assert!(
        !output
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::SelectionChanged)
    );
    assert!(output.actions.iter().any(|action| matches!(&action.value,
        UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. }
            if action.kind == UiActionKind::ContextRequested && key == "c")));
    let bounds = tree.row_bounds_for_key("d").unwrap();
    pointer_event(
        &mut tree,
        PointerEventKind::Down,
        PointerButton::Secondary,
        (bounds.min + bounds.max) * 0.5,
        UiModifiers::default(),
    );
    assert_eq!(tree.selected_keys(), ["d"]);
}

#[test]
fn blank_click_emits_explicit_empty_selection_and_cancel_preserves_selection() {
    for multi in [false, true] {
        let mut tree = selection_tree(multi);
        tree.set_selected_keys(&["a".into(), "c".into()], Some("a"));
        let blank = tree.bounds.min + Vec2::splat(1.0);
        pointer_event(
            &mut tree,
            PointerEventKind::Down,
            PointerButton::Primary,
            blank,
            UiModifiers::default(),
        );
        tree.cancel_pointer_interaction();
        pointer_event(
            &mut tree,
            PointerEventKind::Up,
            PointerButton::Primary,
            blank,
            UiModifiers::default(),
        );
        assert_eq!(tree.primary_key(), Some("a"));
        pointer_event(
            &mut tree,
            PointerEventKind::Down,
            PointerButton::Primary,
            blank,
            UiModifiers::default(),
        );
        let output = pointer_event(
            &mut tree,
            PointerEventKind::Up,
            PointerButton::Primary,
            blank,
            UiModifiers::default(),
        );
        assert!(tree.selected_keys().is_empty());
        let value = &output
            .actions
            .iter()
            .find(|action| action.kind == UiActionKind::SelectionChanged)
            .unwrap()
            .value;
        if multi {
            assert!(
                matches!(value, UiActionValue::SelectionSet { keys, primary: None } if keys.is_empty())
            );
        } else {
            assert!(matches!(value, UiActionValue::Selection { key: None, .. }));
        }
    }
}

#[test]
fn multi_selection_semantics_and_setters_preserve_preferred_size_cache() {
    let mut tree = selection_tree(true);
    let preferred = tree.preferred_size();
    tree.set_selected_keys(
        &["d".into(), "a".into(), "missing".into(), "b".into()],
        None,
    );
    assert_eq!(tree.selected_keys(), ["a", "d"]);
    assert_eq!(tree.primary_key(), Some("a"));
    assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
    assert_eq!(tree.invalidation(), WidgetInvalidation::Paint);
    let semantics = tree.semantics_children();
    assert_eq!(
        semantics
            .iter()
            .filter(|node| node.semantics.selected == Some(true))
            .count(),
        2
    );
    assert_eq!(semantics.iter().filter(|node| node.focused).count(), 1);
    tree.set_multi_select(false);
    assert_eq!(tree.selected_keys(), ["a"]);
    tree.clear_selection();
    assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
    assert!(tree.selected_keys().is_empty());
}

#[test]
fn preferred_size_cache_survives_selection_and_invalidates_for_structure() {
    let mut tree = TreeView::new();
    let root = tree.add_root(TreeNode::new("root"));
    assert!(tree.cached_preferred_size.get().is_none());

    let preferred = tree.preferred_size();
    assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
    tree.set_selected(Some(root));
    assert_eq!(tree.cached_preferred_size.get(), Some(preferred));

    let _ = tree.roots_mut();
    assert!(tree.cached_preferred_size.get().is_none());
}

#[test]
fn rows_highlight_full_width_while_content_uses_vscode_indent() {
    let mut root = TreeNode::new("Root");
    root.add_child(TreeNode::new("Child"));
    let mut tree = TreeView::new();
    tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));

    assert_eq!(tree.style().indent, 8.0);
    assert_eq!(tree.rows[0].bounds.min.x, tree.rows[1].bounds.min.x);
    assert_eq!(tree.rows[1].content_x - tree.rows[0].content_x, 8.0);
    assert_eq!(tree.rows[1].parent, Some(tree.rows[0].id));
}

#[test]
fn sibling_indent_guides_are_continuous_across_nested_rows() {
    let mut root = TreeNode::new("Root");
    let mut folder = TreeNode::new("Folder");
    let mut nested_folder = TreeNode::new("Nested Folder");
    nested_folder.add_child(TreeNode::new("Deep File"));
    folder.add_child(nested_folder);
    folder.add_child(TreeNode::new("Sibling File"));
    root.add_child(folder);
    let mut tree = TreeView::new();
    tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(320.0, 200.0));

    let folder = &tree.rows[1];
    let nested = &tree.rows[2];
    let deep = &tree.rows[3];
    let sibling = &tree.rows[4];
    let guide = branch_guide(folder, tree.style()).unwrap();
    assert_eq!(guide[0].y, nested.bounds.min.y);
    assert_eq!(guide[1].y, sibling.bounds.max.y);
    let nested_guide = branch_guide(nested, tree.style()).unwrap();
    assert_eq!(nested_guide[0].x - guide[0].x, tree.style().indent);
    assert_eq!(nested_guide[1].y, deep.bounds.max.y);
    assert!(branch_guide(sibling, tree.style()).is_none());

    let (folder, nested, deep, sibling) = (folder.id, nested.id, deep.id, sibling.id);
    tree.set_selected(Some(deep));
    assert_eq!(tree.active_guide_owners, BTreeSet::from([nested]));
    tree.set_selected(Some(nested));
    assert_eq!(tree.active_guide_owners, BTreeSet::from([nested]));
    tree.set_node_expanded(nested, false);
    tree.rebuild_rows();
    assert_eq!(tree.active_guide_owners, BTreeSet::from([folder]));
    tree.set_selected(Some(sibling));
    assert_eq!(tree.active_guide_owners, BTreeSet::from([folder]));
    tree.clear_selection();
    assert!(tree.active_guide_owners.is_empty());
}

#[test]
fn compact_rows_share_the_indicator_slot_and_inset_guides_after_the_root() {
    let mut root = TreeNode::new("Root");
    let mut folder = TreeNode::new("Folder").with_icon(TreeNodeIcon::glyph("F"));
    folder.add_child(TreeNode::new("Child").with_icon(TreeNodeIcon::glyph("C")));
    root.add_child(folder);
    root.add_child(TreeNode::new("Sibling").with_icon(TreeNodeIcon::glyph("S")));
    let style = TreeViewStyle {
        compact_indicators: true,
        icon_gap: 4.0,
        ..TreeViewStyle::default()
    };
    let mut tree = TreeView::with_style(style);
    tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(320.0, 200.0));

    let [root, folder, child, sibling] = tree.rows.as_slice() else {
        panic!("expanded tree should contain four rows");
    };
    assert!(branch_guide(root, &style).is_none());
    let guide = branch_guide(folder, &style).unwrap();
    let toggle = folder.toggle.unwrap();
    assert_eq!((toggle.min.x + toggle.max.x) * 0.5 - guide[0].x, 2.5);
    assert_eq!(guide[0].y, child.bounds.min.y);
    assert_eq!(guide[1].y, child.bounds.max.y);
    let child_icon = row_icon_bounds(child, &style);
    assert_eq!(child_icon.min.x - guide[0].x, 2.5);
    assert_eq!(child.text_origin.x - child_icon.max.x, 4.0);
    assert_eq!(row_icon_bounds(sibling, &style).min.x, toggle.min.x);
    assert_eq!(folder.text_origin.x, sibling.text_origin.x);
    assert!(folder.icon.is_none());
    assert!(sibling.icon.is_some());
}

#[test]
fn compact_branch_icon_keeps_toggle_and_selection_separate() {
    let mut branch = TreeNode::new("Branch").with_icon_beside_toggle(TreeNodeIcon::glyph("B"));
    branch.add_child(TreeNode::new("Child"));
    let id = branch.id;
    let style = TreeViewStyle::compact_from_theme(&Theme::default());
    let mut tree = TreeView::with_style(style);
    tree.add_root(branch);
    tree.add_root(TreeNode::new("Leaf").with_icon_beside_toggle(TreeNodeIcon::glyph("L")));
    tree.layout(Vec2::ZERO, Vec2::new(240., 120.));
    let row = &tree.rows[0];
    let toggle = row.toggle.unwrap();
    let icon = row_icon_bounds(row, &style);
    assert!(row.icon.is_some());
    assert_eq!(icon.min.x, toggle.max.x + style.icon_gap);
    assert_eq!(row.text_origin.x, icon.max.x + style.icon_gap);
    assert_eq!(tree.rows[2].text_origin.x, icon.min.x);

    let click = |tree: &mut TreeView, rect: Rect| {
        for kind in [PointerEventKind::Down, PointerEventKind::Up] {
            pointer_event(
                tree,
                kind,
                PointerButton::Primary,
                (rect.min + rect.max) * 0.5,
                UiModifiers::default(),
            );
        }
    };
    click(&mut tree, toggle);
    assert_eq!(tree.selected(), None);
    assert_eq!(tree.rows.len(), 2);
    assert!(tree.rows[0].icon.is_some());
    assert_eq!(row_icon_bounds(&tree.rows[0], &style), icon);
    click(&mut tree, icon);
    assert_eq!(tree.selected(), Some(id));
    assert_eq!(tree.rows.len(), 2);
    click(&mut tree, toggle);
    assert_eq!(tree.selected(), Some(id));
    assert_eq!(tree.rows.len(), 3);
}

#[test]
fn folder_chevron_points_down_when_open_and_right_when_closed() {
    let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(16.0, 16.0));
    let open = row_chevron(bounds, true, 16.0);
    let closed = row_chevron(bounds, false, 16.0);

    assert!(open[1].y > open[0].y && open[1].y > open[2].y);
    assert!(closed[1].x > closed[0].x && closed[1].x > closed[2].x);
}

#[test]
fn disclosure_button_follows_the_measured_label_center() {
    let mut root = TreeNode::new("UI Hierarchy");
    root.add_child(TreeNode::new("Child"));
    let mut tree = TreeView::new();
    {
        let style = tree.style_mut();
        style.row_height = 36.0;
        style.font_size = 12.0;
        style.text_padding.y = 1.5;
    }
    tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));

    let row = &tree.rows[0];
    let toggle = row.toggle.expect("folder disclosure");
    assert_eq!(
        (toggle.min.y + toggle.max.y) * 0.5,
        (row.bounds.min.y + row.bounds.max.y) * 0.5 + tree.style().text_padding.y
    );
    let measured_center =
        row.text_origin.y + estimate_text_size(&row.label, tree.style().font_size).y * 0.5;
    assert!(((toggle.min.y + toggle.max.y) * 0.5 - measured_center).abs() < 0.001);

    let chevron = row_chevron(toggle, true, tree.style().toggle_size);
    let ink_center = chevron.iter().fold(Vec2::ZERO, |sum, point| sum + *point) / 3.0;
    assert!((ink_center.y - (toggle.min.y + toggle.max.y) * 0.5).abs() < 0.001);
}

#[test]
fn expandable_and_leaf_rows_keep_independent_disclosure_and_icon_slots() {
    let mut root = TreeNode::new("Root");
    let mut folder = TreeNode::new("Folder").with_icon(TreeNodeIcon::glyph("FOLDER"));
    folder.add_child(TreeNode::new("Nested").with_icon(TreeNodeIcon::glyph("NESTED")));
    root.add_child(folder);
    root.add_child(TreeNode::new("File").with_icon(TreeNodeIcon::glyph("FILE")));
    let mut tree = TreeView::new();
    tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));

    let folder = &tree.rows[1];
    let nested = &tree.rows[2];
    let file = &tree.rows[3];
    let root = &tree.rows[0];
    assert!(folder.toggle.is_some());
    assert!(matches!(folder.icon, Some(TreeNodeIcon::Glyph(ref icon)) if icon == "FOLDER"));
    assert!(file.toggle.is_none());
    assert!(matches!(
        file.icon,
        Some(TreeNodeIcon::Glyph(ref icon)) if icon == "FILE"
    ));
    let toggle = folder.toggle.unwrap();
    let toggle_center = (toggle.min + toggle.max) * 0.5;
    let root_toggle = root.toggle.unwrap();
    let root_toggle_center = (root_toggle.min + root_toggle.max) * 0.5;
    let icon = row_icon_bounds(file, tree.style());
    let icon_center = (icon.min + icon.max) * 0.5;
    assert_eq!(folder.content_x, root_toggle_center.x);
    assert_eq!(
        icon_center.x - toggle_center.x,
        tree.style().toggle_size.max(tree.style().icon_size) + tree.style().icon_gap
    );
    assert!(row_icon_bounds(folder, tree.style()).min.x >= toggle.max.x);
    assert_eq!(folder.text_origin.x, file.text_origin.x);
    let nested_guide = branch_guide(folder, tree.style()).unwrap();
    let nested_icon = row_icon_bounds(nested, tree.style());
    assert_eq!(
        (nested_icon.min.x + nested_icon.max.x) * 0.5 - nested_guide[0].x,
        tree.style().indent
            + tree.style().toggle_size.max(tree.style().icon_size)
            + tree.style().icon_gap
    );
    assert_eq!(tree.style().row_corner_radius, 4.0);
    assert_eq!(tree.style().icon_gap, 3.0);
}

#[test]
fn expanded_icon_tracks_the_disclosure_state_and_falls_back_to_the_type_icon() {
    let closed = IconRef::from_static("test/folder");
    let open = IconRef::from_static("test/folder-open");
    let mut folder = TreeNode::new("Folder")
        .with_icon(TreeNodeIcon::Ref(closed.clone()))
        .with_expanded_icon(TreeNodeIcon::Ref(open.clone()));
    folder.add_child(TreeNode::new("File"));
    let mut tree = TreeView::new();
    let folder_id = tree.add_root(folder);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
    assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &open));
    tree.set_node_expanded(folder_id, false);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
    assert_eq!(tree.rows.len(), 1);
    assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &closed));
    tree.roots_mut()[0].expanded_icon = None;
    tree.set_node_expanded(folder_id, true);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
    assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &closed));
}

#[test]
fn icon_collection_skips_clipped_rows_and_collapsed_descendants() {
    let mut root =
        TreeNode::new("Root").with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/root")));
    root.add_child(
        TreeNode::new("First").with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/first"))),
    );
    root.add_child(
        TreeNode::new("Second").with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/second"))),
    );
    let mut tree = TreeView::new();
    let id = tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
    let clip = tree.rows[1].bounds;
    let mut requests = IconRequestCollector::new(clip, 2.0);
    tree.collect_icon_requests(&mut requests);
    assert_eq!(requests.len(), 1);
    tree.set_node_expanded(id, false);
    tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
    let mut requests = IconRequestCollector::new(clip, 2.0);
    tree.collect_icon_requests(&mut requests);
    assert!(requests.is_empty());
}

#[test]
fn managed_tree_follows_theme_and_focus_motion_is_paint_only() {
    let mut tree = TreeView::new();
    tree.add_root(TreeNode::new("Root"));
    tree.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
    tree.mark_clean();
    tree.apply_theme(&Theme::light());
    assert_eq!(tree.style().background, Some(Theme::light().palette.field));
    tree.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
    tree.mark_clean();
    tree.update_interaction(EventState {
        focus: true,
        focus_visible: true,
        ..EventState::default()
    });
    tree.advance_motion(0.06, MotionTheme::default());
    assert_eq!(tree.invalidation(), WidgetInvalidation::Paint);
    assert!(tree.needs_frame());
}

#[test]
fn state_restores_selection_and_expansion_by_stable_key() {
    let mut root = TreeNode::new("Root").with_key("root");
    let child = root.add_child(TreeNode::new("Child").with_key("child"));
    let mut tree = TreeView::new();
    tree.add_root(root);
    tree.set_selected(Some(child));
    tree.set_node_expanded(tree.roots()[0].id, false);
    let state = TreeViewState {
        selected_key: Some("child".into()),
        expanded_keys: vec!["root".into()],
    };

    tree.restore_state(&state);

    assert_eq!(tree.selected(), Some(child));
    assert!(tree.roots()[0].expanded);
    assert_eq!(tree.state(), state);
}

#[test]
fn keyboard_navigation_and_submit_emit_activation() {
    let mut root = TreeNode::new("Root").with_key("root");
    root.add_child(TreeNode::new("Child").with_key("child"));
    let mut tree = TreeView::new();
    let root_id = tree.add_root(root);
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    tree.set_selected(Some(root_id));

    let moved = tree.update_interaction(EventState {
        focus: true,
        text_edit: Some(super::super::widget::TextEditState {
            move_down: 1,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(moved.selection_changed);
    let child = tree.selected().unwrap();

    let activated = tree.update_interaction(EventState {
        focus: true,
        text_edit: Some(super::super::widget::TextEditState {
            submit: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert_eq!(activated.activated, Some(child));
}

#[test]
fn secondary_click_selects_target_and_emits_context_action() {
    let mut tree = TreeView::new();
    tree.add_root(
        TreeNode::new("Root")
            .with_key("project-root")
            .with_tooltip("Project root"),
    );
    tree.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
    let id = tree.id();
    let path = [id];
    let mut context = EventContext::new(UiEventPhase::Target, id, id, &path);
    let position = (tree.rows[0].bounds.min + tree.rows[0].bounds.max) * 0.5;
    tree.handle_event(
        &mut context,
        &UiEvent {
            target: id,
            kind: UiEventKind::Pointer(super::super::widget::PointerEvent {
                kind: PointerEventKind::Down,
                button: PointerButton::Secondary,
                position,
                pressed: true,
                modifiers: UiModifiers::default(),
            }),
        },
    );
    let (_, output) = context.finish();

    assert_eq!(tree.tooltip_at(position), Some("Project root"));
    assert!(
        output
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::ContextRequested)
    );
    assert!(matches!(
        output.actions.last().map(|action| &action.value),
        Some(UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        }) if key == "project-root"
    ));
}

#[test]
fn long_tree_labels_are_ellipsized_without_wrapping() {
    let text = ellipsize_text("PlayerControllerWithAVeryLongName", 14.0, 90.0);
    assert!(text.ends_with('…'));
    assert!(estimate_text_size(&text, 14.0).x <= 90.0);
    assert!(!text.contains('\n'));
}
