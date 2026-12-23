use super::*;
use crate::widgets::widget::BoundedSemanticsWidget;
use crate::widgets::widget::PointerState;

#[test]
fn markers_follow_theme_in_selected_value_and_open_popup_without_replacing_options() {
    let marker = crate::ThemedMarker {
        light: Color32::from_rgb(2, 85, 47),
        dark: Color32::from_rgb(126, 235, 64),
    };
    let mut select = Select::from_options(vec![
        SelectOption::new("a", "Marked").with_marker(marker),
        SelectOption::new("b", "Plain"),
    ]);
    select.set_value(Some("a"));
    select.set_open(true);
    let ids = select.option_semantic_ids.clone();
    let mut font = crate::font::FontAtlas::default();
    for theme in [Theme::light(), Theme::default()] {
        select.apply_theme(&theme);
        select.layout(Vec2::ZERO, Vec2::new(180., 28.));
        let mut renderer = Renderer::new(&mut font, None);
        select.render(&mut renderer);
        render_select_popup(&select, &mut renderer);
        let mesh = renderer.into_mesh();
        let marked = |rect: Rect| {
            mesh.vertices
                .iter()
                .any(|v| v.color == marker.color(theme.mode) && rect_contains(rect, v.pos))
        };
        assert!(marked(select.field_bounds));
        assert!(marked(select.row_bounds[0].1));
        assert!(!marked(select.row_bounds[1].1));
        assert_eq!(select.option_semantic_ids, ids);
        assert_eq!(select.value(), Some("a"));
    }
}

#[test]
fn runtime_placeholder_keeps_theme_ownership_and_can_be_cleared() {
    let mut select = Select::default();
    select.mark_clean();
    select.set_placeholder_override(Some("多个值".into()));
    assert_eq!(select.invalidation(), WidgetInvalidation::Paint);
    let theme = Theme::light();
    select.apply_theme(&theme);
    assert_eq!(
        select.display_text(),
        (Cow::Borrowed("多个值"), theme.palette.muted)
    );
    assert_eq!(select.style().background, theme.palette.field);
    select.set_placeholder_override(None);
    assert_eq!(select.display_text().0, select.style().placeholder);
}

#[test]
fn select_assistive_actions_use_the_same_selection_event_and_stable_option_keys() {
    let mut select = Select::from_options(vec![
        SelectOption::new("a", "same label"),
        SelectOption::new("b", "same label"),
        SelectOption::new("off", "Disabled").with_disabled(true),
    ]);
    select.layout(Vec2::ZERO, Vec2::new(200., 28.));
    let id = select.id();
    let opened = select
        .perform_semantics_action(id, &crate::SemanticsAction::Expand)
        .unwrap();
    assert_eq!(opened.actions[0].kind, UiActionKind::Opened);
    let children = select.semantics_children();
    let b = children[1].id;
    let disabled = children[2].id;
    assert_eq!(children.len(), 3);
    assert!(!children[2].enabled);
    assert!(
        select
            .perform_semantics_action(disabled, &crate::SemanticsAction::Activate)
            .unwrap()
            .actions
            .is_empty()
    );
    assert_eq!(select.value(), None);
    select.set_option_items(vec![
        SelectOption::new("b", "translated"),
        SelectOption::new("a", "same label"),
    ]);
    assert_eq!(select.semantics_children()[0].id, b);
    let changed = select
        .perform_semantics_action(b, &crate::SemanticsAction::Activate)
        .unwrap();
    assert_eq!(changed.actions.len(), 1);
    assert_eq!(changed.actions[0].kind, UiActionKind::SelectionChanged);
    assert_eq!(
        changed.actions[0].value,
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text("b".into()))
        }
    );
    assert_eq!(select.value(), Some("b"));
    assert!(select.semantics_children().is_empty());
    assert!(
        select
            .perform_semantics_action(b, &crate::SemanticsAction::Activate)
            .is_none()
    );
    assert!(
        select
            .perform_semantics_action(id, &crate::SemanticsAction::SetValue("translated".into()))
            .is_none()
    );
    let update = select
        .perform_semantics_action(id, &crate::SemanticsAction::SetValue("a".into()))
        .unwrap();
    assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
    assert_eq!(select.value(), Some("a"));
}
#[test]
fn duplicate_option_values_do_not_duplicate_virtual_identity() {
    let mut select = Select::new(vec!["same".into(), "same".into()]);
    select.layout(Vec2::ZERO, Vec2::new(200., 28.));
    select.set_open(true);
    let nodes = select.semantics_children();
    assert_ne!(nodes[0].id, nodes[1].id);
    assert!(
        select
            .perform_semantics_action(
                select.id(),
                &crate::SemanticsAction::SetValue("same".into())
            )
            .is_none()
    );
    select.set_option_items(vec![SelectOption::new("same", "remaining row")]);
    let remaining = select.semantics_children()[0].id;
    assert!(!nodes.iter().any(|n| n.id == remaining));
    for old in nodes {
        assert!(
            select
                .perform_semantics_action(old.id, &crate::SemanticsAction::Activate)
                .is_none()
        );
    }
    assert_eq!(select.value(), None);
}
#[test]
fn select_semantics_operate_through_runtime_without_window_input() {
    let select = Select::from_options(vec![
        SelectOption::new("a", "First"),
        SelectOption::new("b", "Second"),
    ]);
    let id = select.id();
    let mut runtime = crate::UiRuntime::new(crate::UiScene::new(select));
    let size = Vec2::new(240., 200.);
    runtime.update(size);
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: id,
        action: crate::SemanticsAction::Activate,
    });
    let frame = runtime.update(size);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::Opened)
            .count(),
        1
    );
    let tree = runtime.scene().semantics_tree().unwrap();
    let second = tree.find(id).unwrap().children[1].id;
    runtime.perform_semantics_action(crate::SemanticsActionRequest {
        target: second,
        action: crate::SemanticsAction::Activate,
    });
    let frame = runtime.update(size);
    assert_eq!(
        frame
            .actions
            .iter()
            .filter(|a| a.kind == UiActionKind::SelectionChanged)
            .count(),
        1
    );
    assert_eq!(
        runtime
            .scene()
            .semantics_tree()
            .unwrap()
            .find(id)
            .unwrap()
            .semantics
            .value
            .as_deref(),
        Some("Second")
    );
}

#[test]
fn long_selected_label_stays_on_one_line_inside_its_text_slot() {
    let label = "A".repeat(60);
    let mut select = Select::from_options(vec![SelectOption::new("model", &label)]);
    select.set_selected(Some(0));
    select.layout(Vec2::new(10., 20.), Vec2::new(190., 28.));
    let mut font = crate::font::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    select.render(&mut renderer);
    assert_eq!(renderer.clip_rect(), None);
    let mesh = renderer.into_mesh();
    // 只有可见标签四边形进入网格；箭头使用独立于字体的几何，
    // 恢复祖先裁剪后再绘制。
    let (glyphs, chrome): (Vec<&cell_graphics::paint::GlyphQuad>, Vec<_>) =
        mesh.glyphs.iter().partition(|glyph| {
            glyph.clip_min.y == select.field_bounds.min.y
                && glyph.clip_max.y == select.field_bounds.max.y
        });
    assert!(
        chrome.is_empty(),
        "the chevron must not depend on a font glyph"
    );
    let arrow_points = |mesh: &cell_graphics::UiMesh| {
        mesh.vertices
            .iter()
            .filter(|v| v.color == select.style.icon_color)
            .map(|v| v.pos)
            .collect::<Vec<_>>()
    };
    let down = arrow_points(&mesh);
    assert!(!down.is_empty());
    let center_y = (select.field_bounds.min.y + select.field_bounds.max.y) * 0.5;
    let center_x = select.field_bounds.max.x - select.style.action_width * 0.5;
    let (mut lo, mut hi) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for p in &down {
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    }
    assert!(lo.x >= select.field_bounds.max.x - select.style.action_width);
    assert!(hi.x <= select.field_bounds.max.x);
    assert!(((lo.x + hi.x) * 0.5 - center_x).abs() < 0.5);
    assert!(((lo.y + hi.y) * 0.5 - center_y).abs() < 0.5);
    assert!(!glyphs.is_empty());
    assert!(glyphs.len() < label.chars().count());
    let first = &glyphs[0];
    assert!(glyphs.iter().all(|glyph| glyph.min.y == first.min.y));
    assert!(glyphs.iter().all(|glyph| {
        glyph.clip_min.y == select.field_bounds.min.y
            && glyph.clip_max.y == select.field_bounds.max.y
            && glyph.clip_max.x <= select.field_bounds.max.x - select.style.action_width
    }));
    assert!(glyphs.iter().all(|glyph| {
        glyph.max.x >= glyph.clip_min.x
            && glyph.min.x <= glyph.clip_max.x
            && glyph.max.y >= glyph.clip_min.y
            && glyph.min.y <= glyph.clip_max.y
    }));
    assert_eq!(
        select.selected_option().map(SelectOption::label),
        Some(label.as_str())
    );
    assert_eq!(select.value(), Some("model"));
    assert_eq!(select.semantics().value.as_deref(), Some(label.as_str()));
    select.set_open(true);
    let mut renderer = Renderer::new(&mut font, None);
    select.render(&mut renderer);
    let opened = renderer.into_mesh();
    let mut up = opened
        .vertices
        .iter()
        .filter(|v| v.color == select.style.icon_color)
        .map(|v| v.pos)
        .collect::<Vec<_>>();
    let mut reflected = down
        .into_iter()
        .map(|p| Vec2::new(p.x, 2. * center_y - p.y))
        .collect::<Vec<_>>();
    let order = |a: &Vec2, b: &Vec2| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y));
    up.sort_by(order);
    reflected.sort_by(order);
    assert_eq!(up.len(), reflected.len());
    assert!(
        up.iter()
            .zip(reflected)
            .all(|(a, b)| (a.x - b.x).abs() < 0.001 && (a.y - b.y).abs() < 0.001),
        "open and closed chevrons must be vertical mirrors around the same field center"
    );
}

fn keyboard(select: &mut Select, edit: TextEditState) -> SelectEvent {
    select.update_interaction(EventState {
        focus: true,
        text_edit: Some(edit),
        ..Default::default()
    })
}

#[test]
fn keyboard_navigation_skips_disabled_and_commits_only_on_enter() {
    let mut select = Select::from_options(vec![
        SelectOption::new("first", "First"),
        SelectOption::new("disabled", "Disabled").with_disabled(true),
        SelectOption::new("last", "Last"),
    ]);
    select.set_selected(Some(0));
    select.set_open(true);
    assert_eq!(
        keyboard(
            &mut select,
            TextEditState {
                move_down: usize::MAX,
                ..Default::default()
            }
        ),
        SelectEvent::None
    );
    assert_eq!(select.highlighted, Some(SelectRow::Option(2)));
    assert_eq!(select.value(), Some("first"));
    keyboard(
        &mut select,
        TextEditState {
            move_to_start: true,
            ..Default::default()
        },
    );
    assert_eq!(select.highlighted, Some(SelectRow::Option(0)));
    keyboard(
        &mut select,
        TextEditState {
            move_to_end: true,
            ..Default::default()
        },
    );
    keyboard(
        &mut select,
        TextEditState {
            move_up: 1,
            ..Default::default()
        },
    );
    assert_eq!(select.highlighted, Some(SelectRow::Option(0)));
    keyboard(
        &mut select,
        TextEditState {
            move_down: 1,
            ..Default::default()
        },
    );
    assert_eq!(
        keyboard(
            &mut select,
            TextEditState {
                submit: true,
                ..Default::default()
            }
        ),
        SelectEvent::Changed(2)
    );
    assert_eq!(select.value(), Some("last"));
    assert!(!select.is_open());
}

#[test]
fn keyboard_navigation_respects_filtered_empty_and_disabled_lists() {
    let mut select = Select::from_options(vec![
        SelectOption::new("one", "Visible one"),
        SelectOption::new("hidden", "Hidden"),
        SelectOption::new("two", "Visible two"),
        SelectOption::new("disabled", "Disabled").with_disabled(true),
    ]);
    select.set_show_search(true);
    select.set_open(true);
    keyboard(
        &mut select,
        TextEditState {
            insert: Some("Visible".into()),
            move_down: 1,
            ..Default::default()
        },
    );
    assert_eq!(select.highlighted, Some(SelectRow::Option(2)));
    keyboard(
        &mut select,
        TextEditState {
            delete: 1,
            insert: Some("Missing".into()),
            move_down: usize::MAX,
            ..Default::default()
        },
    );
    assert_eq!(select.highlighted, None);
    assert_eq!(select.selected(), None);
    keyboard(
        &mut select,
        TextEditState {
            delete: 1,
            insert: Some("Disabled".into()),
            move_to_end: true,
            ..Default::default()
        },
    );
    assert_eq!(select.highlighted, None);
    assert_eq!(select.selected(), None);
}

#[test]
fn keyboard_starts_at_the_edge_when_open_options_arrive_late() {
    for (up, expected) in [(false, 0), (true, 2)] {
        let mut select = Select::from_options(vec![]);
        select.set_open(true);
        select.set_option_items(vec![
            SelectOption::new("a", "A"),
            SelectOption::new("b", "B"),
            SelectOption::new("c", "C"),
        ]);
        assert_eq!(select.highlighted, None);
        keyboard(
            &mut select,
            TextEditState {
                move_up: usize::from(up),
                move_down: usize::from(!up),
                ..Default::default()
            },
        );
        assert_eq!(select.highlighted, Some(SelectRow::Option(expected)));
        assert_eq!(select.selected(), None);
    }
}

#[test]
fn stable_value_survives_option_reordering() {
    let mut select = Select::from_options(vec![
        SelectOption::new("desktop", "Desktop"),
        SelectOption::new("web", "Web"),
    ]);
    select.set_value(Some("web"));
    select.set_option_items(vec![
        SelectOption::new("web", "Browser"),
        SelectOption::new("desktop", "Desktop"),
    ]);
    assert_eq!(select.value(), Some("web"));
    assert_eq!(
        select.selected_option().map(SelectOption::label),
        Some("Browser")
    );
}

#[test]
fn disabled_option_cannot_be_selected() {
    let mut select = Select::from_options(vec![
        SelectOption::new("ready", "Ready"),
        SelectOption::new("soon", "Soon").with_disabled(true),
    ]);
    select.set_selected(Some(1));
    assert_eq!(select.selected(), None);
}

#[test]
fn search_filters_by_label_and_value() {
    let mut select = Select::from_options(vec![
        SelectOption::new("desktop", "桌面端"),
        SelectOption::new("web", "浏览器"),
    ]);
    select.set_show_search(true);
    select.set_open(true);
    select.apply_search_edit(&TextEditState {
        insert: Some("web".into()),
        ..Default::default()
    });
    assert_eq!(select.filtered_indices(), vec![1]);
}

#[test]
fn multi_select_toggles_items_keeps_popup_open_and_emits_selection_set() {
    let mut select = Select::from_options(vec![
        SelectOption::new("a", "Alpha"),
        SelectOption::new("b", "Beta"),
        SelectOption::new("c", "Gamma"),
        SelectOption::new("d", "Disabled").with_disabled(true),
    ]);
    select.set_multiple(true);
    select.set_allow_clear(true);
    select.layout(Vec2::ZERO, Vec2::new(220.0, 28.0));
    select.set_open(true);

    assert_eq!(select.commit(0), SelectEvent::Changed(0));
    assert!(select.is_open());
    assert_eq!(select.selected_values(), vec!["a"]);

    let ev = select.commit(2);
    assert_eq!(ev, SelectEvent::Changed(2));
    assert!(select.is_open());
    assert_eq!(select.selected_values(), vec!["a", "c"]);
    assert_eq!(select.display_text().0.as_ref(), "Alpha, Gamma");

    let update = select.event_update(ev);
    assert_eq!(update.actions.len(), 1);
    assert_eq!(update.actions[0].kind, UiActionKind::SelectionChanged);
    assert_eq!(
        update.actions[0].value,
        UiActionValue::SelectionSet {
            keys: vec![
                UiSelectionKey::Text("a".into()),
                UiSelectionKey::Text("c".into()),
            ],
            primary: Some(UiSelectionKey::Text("c".into())),
        }
    );

    // Disabled option cannot be toggled
    assert_eq!(select.commit(3), SelectEvent::None);

    // Re-clicking toggles off
    assert_eq!(select.commit(0), SelectEvent::Changed(0));
    assert_eq!(select.selected_values(), vec!["c"]);
    assert_eq!(select.display_text().0.as_ref(), "Gamma");

    // set_option_items preserves remaining selected values
    select.set_values(&["a", "b", "c"]);
    assert_eq!(
        select.display_text().0.as_ref(),
        "已选 3 项 · Alpha、Beta、Gamma"
    );
    select.set_option_items(vec![
        SelectOption::new("c", "Gamma2"),
        SelectOption::new("a", "Alpha2"),
    ]);
    assert_eq!(select.selected_values(), vec!["c", "a"]);

    // Clear empties all selections
    assert_eq!(select.clear_selection(), SelectEvent::Cleared);
    assert!(select.selected_indices().is_empty());
}

#[test]
fn select_opens_only_once_per_press() {
    let mut select = Select::new(vec!["A".into()]);
    select.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
    let pressed = EventState {
        pointer: Some(PointerState {
            position: Vec2::new(10.0, 10.0),
            pressed: true,
            released: false,
        }),
        ..Default::default()
    };
    assert_eq!(
        select.update_interaction(pressed.clone()),
        SelectEvent::Opened
    );
    assert_eq!(select.update_interaction(pressed), SelectEvent::None);
    assert!(select.is_open());
}

#[test]
fn select_popup_auto_clamps_to_viewport_and_scrolls_to_bottom_option() {
    let options: Vec<String> = (0..18).map(|i| format!("Font {i}")).collect();
    let mut select = Select::new(options);
    select.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 220.0)));
    select.layout(Vec2::new(10.0, 10.0), Vec2::new(200.0, 30.0));
    select.set_open(true);

    let popup = select.popup_bounds().expect("popup should be open");
    assert!(
        popup.max.y <= 220.0,
        "popup must clamp within viewport height"
    );
    assert!(
        select.is_popup_scrollable(),
        "overflowing popup must enable scrolling"
    );
    assert!(
        select.popup_scrollbar_metrics().is_some(),
        "scrollable popup must expose scrollbar metrics"
    );

    // Wheel scroll to the bottom and verify the last option becomes reachable
    let center = Vec2::new(
        (popup.min.x + popup.max.x) * 0.5,
        (popup.min.y + popup.max.y) * 0.5,
    );
    for _ in 0..20 {
        select.scroll_popup(center, -120.0);
    }
    assert!(
        select
            .row_bounds
            .iter()
            .any(|(row, _)| *row == SelectRow::Option(17)),
        "bottom-most option must be reachable after scrolling"
    );
}

#[test]
fn select_popup_expands_width_for_long_options_and_omits_scrollbar_when_space_suffices() {
    let mut select = Select::new(vec![
        "Regular".into(),
        "Microsoft YaHei Semibold Extra Wide Label".into(),
        "Bold".into(),
    ]);
    select.set_available_bounds(Rect::from_min_max(Vec2::ZERO, Vec2::new(500.0, 400.0)));
    select.layout(Vec2::new(10.0, 10.0), Vec2::new(96.0, 28.0));
    select.set_open(true);

    let popup = select.popup_bounds().expect("popup should be open");
    assert_eq!(
        select.visible_rows, 3,
        "all rows should be visible when vertical space suffices"
    );
    assert!(
        !select.is_popup_scrollable(),
        "scrollbar must stay hidden when all rows fit"
    );
    assert!(select.popup_scrollbar_metrics().is_none());
    assert!(
        popup.width() > 96.0 && popup.width() <= 500.0,
        "popup width should expand beyond narrow trigger to fit option labels: {:?}",
        popup
    );
}
