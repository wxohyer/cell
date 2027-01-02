use eui::{CursorIcon, Label, PointerState, UiActionKind, UiInput, UiScene, Widget, WidgetExt};
use math::{Color32, Vec2};

use super::view_stack::SideBarViewStack;
use super::*;

#[test]
fn pages_inserted_after_light_theme_keep_themed_stacks_and_preserve_content_overrides() {
    let light = eui::Theme::light();
    let custom = Color32::from_rgb(37, 73, 109);
    let mut input = eui::TextInput::new();
    input.set_text("unsaved input");
    let input_id = input.id();
    let mut explicit = eui::TextInput::new();
    explicit.style_mut().background = custom;
    let explicit_id = explicit.id();
    let mut source = SideBarHost::new();
    source.insert_page(
        0,
        SideBarPage::new("moving", "Moving", Box::new(input)).with_view(SideBarView::new(
            "explicit",
            "Explicit",
            Box::new(explicit),
        )),
    );
    let page = source.take_page("moving").unwrap();

    let mut destination = SideBarHost::new();
    destination.add_page("target", "Target", Box::new(Label::new("target")));
    let id = destination.id();
    let mut scene = UiScene::new(destination);
    scene.set_theme(light).unwrap();
    scene
        .with_widget_mut(id, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            // An explicit host chrome does not own the child contents' theme.
            host.style_mut().background = custom;
            host.apply_theme(&light);
            assert!(host.insert_page(1, page));
            assert!(host.set_active_key("moving"));
        })
        .unwrap();
    scene.update(Vec2::new(300.0, 500.0), UiInput::default());
    scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert_eq!(host.style.background, custom);
            let page = host
                .tabs
                .pages()
                .iter()
                .find(|page| page.key() == Some("moving"))
                .unwrap();
            let stack = page
                .content()
                .as_any()
                .downcast_ref::<SideBarViewStack>()
                .unwrap();
            assert_eq!(stack.background, light.palette.surface);
            assert_eq!(stack.header_background, light.palette.surface);
            assert_eq!(stack.title, light.palette.text);
            assert_eq!(stack.views[0].content.id(), input_id);
            assert_eq!(stack.views[1].content.id(), explicit_id);
        })
        .unwrap();
    assert_eq!(
        scene.with_widget(input_id, |widget| {
            let input = widget.as_any().downcast_ref::<eui::TextInput>().unwrap();
            (input.text().to_owned(), input.style().background)
        }),
        Some(("unsaved input".to_owned(), light.palette.field))
    );
    assert_eq!(
        scene.with_widget(explicit_id, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .style()
            .background),
        Some(custom)
    );

    // Merging into an existing container and detaching one View use the
    // same destination theme without reconstructing the input itself.
    scene
        .with_widget_mut(id, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            let page = host.take_page("moving").unwrap();
            assert!(host.merge_page_into("target", page, SideBarViewPlacement::Top));
            let view = host.take_view("target", "moving").unwrap();
            assert!(host.insert_page(1, SideBarPage::from_view(view)));
            assert!(host.set_active_key("moving"));
        })
        .unwrap();
    scene.update(Vec2::new(300.0, 500.0), UiInput::default());
    scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            for page in host.tabs.pages() {
                let stack = page
                    .content()
                    .as_any()
                    .downcast_ref::<SideBarViewStack>()
                    .unwrap();
                assert_eq!(stack.background, light.palette.surface);
            }
        })
        .unwrap();
    assert_eq!(
        scene.with_widget(input_id, |widget| widget
            .as_any()
            .downcast_ref::<eui::TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("unsaved input".to_owned())
    );
}

#[test]
fn registered_icons_follow_the_top_view_and_survive_host_transfers() {
    let explorer = eui::IconRef::from_static("test/explorer");
    let outline = eui::IconRef::from_static("test/outline");
    let content = Label::new("unsaved symbols");
    let content_id = content.id();
    let mut host = SideBarHost::new();
    host.insert_page(
        0,
        SideBarPage::new("explorer", "Explorer", Box::new(Label::new("files")))
            .with_icon(ActivityIcon::Ref(explorer.clone())),
    );
    host.insert_page(
        1,
        SideBarPage::new("outline", "Outline", Box::new(content))
            .with_icon(ActivityIcon::Ref(outline.clone())),
    );
    let page = host.take_page("outline").unwrap();
    assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
    assert_eq!(host.tabs().pages()[0].icon(), Some(&outline));
    assert_eq!(host.tabs().pages()[0].key(), Some("explorer"));
    host.layout(Vec2::ZERO, Vec2::new(280.0, 400.0));
    let target = host.tabs().pages()[0].content().id();
    let header = host.view_header_bounds("explorer", "outline").unwrap();
    let (_, key, _, header_icon) = host
        .view_header_at_target(target, (header.min + header.max) * 0.5)
        .unwrap();
    assert_eq!(key, "outline");
    assert_eq!(header_icon.and_then(ActivityIcon::icon_ref), Some(&outline));
    let view = host.take_view("explorer", "outline").unwrap();
    assert_eq!(view.content.id(), content_id);
    assert_eq!(host.tabs().pages()[0].icon(), Some(&explorer));
    let mut other = SideBarHost::new();
    assert!(other.insert_page(0, SideBarPage::from_view(view)));
    assert_eq!(other.tabs().pages()[0].icon(), Some(&outline));
    assert_eq!(
        other.pages()[0]
            .icon
            .as_ref()
            .and_then(ActivityIcon::icon_ref),
        Some(&outline)
    );
}

#[test]
fn pages_switch_by_stable_key_and_keep_the_default_tab_bar_hidden() {
    let mut host = SideBarHost::new();
    host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    host.add_page("search", "SEARCH", Box::new(Label::new("results")));

    assert!(host.set_active_key("search"));
    assert_eq!(host.active_key(), Some("search"));
    assert_eq!(
        host.tabs().tab_bar_visibility(),
        eui::TabBarVisibility::Hidden
    );
    assert_eq!(host.tabs().style().container.border_width, 0.0);
    assert!(host.tabs().style().container.border_color.is_none());
}

#[test]
fn pages_move_between_hosts_without_rebuilding_content() {
    let mut primary = SideBarHost::new();
    let mut secondary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));

    let page = primary.take_page("explorer").unwrap();
    assert!(secondary.insert_page(1, page));
    assert!(primary.pages().is_empty());
    assert_eq!(
        secondary
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["outline", "explorer"]
    );
}

#[test]
fn non_movable_page_rejects_take_merge_and_nested_view_moves() {
    let mut host = SideBarHost::new();
    assert!(
        host.insert_page(
            0,
            SideBarPage::new("project", "PROJECT", Box::new(Label::new("assets")))
                .with_movable(false),
        )
    );
    assert!(host.insert_page(
        1,
        SideBarPage::new("output", "OUTPUT", Box::new(Label::new("logs"))),
    ));

    assert!(!host.page_is_movable("project"));
    assert!(host.take_page("project").is_none());
    assert!(!host.can_merge_into("project"));
    assert!(host.take_view("project", "project").is_none());

    let output = host.take_page("output").unwrap();
    assert!(!host.merge_page_into("project", output, SideBarViewPlacement::Bottom));
    assert_eq!(host.pages().len(), 1);

    let locked = SideBarPage::new("locked", "LOCKED", Box::new(Label::new("locked")))
        .with_movable(false);
    assert!(!host.merge_page_into("project", locked, SideBarViewPlacement::Bottom));
    assert_eq!(host.view_count("project"), Some(1));
    let parked = host
        .remove_page("project")
        .expect("host can detach its fixed page");
    assert!(host.pages().is_empty());
    assert!(host.insert_page(0, parked));
    assert!(!host.page_is_movable("project"));
    assert_eq!(host.view_count("project"), Some(1));
}

#[test]
fn pages_merge_as_ordered_views_inside_one_container() {
    let mut host = SideBarHost::new();
    host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let page = host.take_page("outline").unwrap();

    assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
    assert_eq!(host.pages().len(), 1);
    assert_eq!(host.view_count("explorer"), Some(2));
    assert_eq!(
        host.view_keys("explorer"),
        Some(vec!["outline", "explorer"])
    );
}

#[test]
fn outer_tab_presentation_tracks_the_top_view_without_changing_container_key() {
    let mut host = SideBarHost::new();
    host.insert_page(
        0,
        SideBarPage::new("explorer", "EXPLORER", Box::new(Label::new("files")))
            .with_icon(ActivityIcon::glyph("E")),
    );
    host.insert_page(
        1,
        SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
            .with_icon(ActivityIcon::glyph("O")),
    );
    let outline = host.take_page("outline").unwrap();
    assert!(host.merge_page_into("explorer", outline, SideBarViewPlacement::Top));

    let page = &host.pages()[0];
    assert_eq!(page.key, "explorer");
    assert_eq!(page.title, "OUTLINE");
    assert!(matches!(page.icon, Some(ActivityIcon::Glyph(ref icon)) if icon == "O"));
    assert_eq!(
        host.tabs()
            .pages()
            .iter()
            .find(|page| page.key() == Some("explorer"))
            .unwrap()
            .title(),
        "OUTLINE"
    );

    let moved = host.take_view("explorer", "outline").unwrap();
    let page = &host.pages()[0];
    assert_eq!(page.key, "explorer");
    assert_eq!(page.title, "EXPLORER");
    assert!(matches!(page.icon, Some(ActivityIcon::Glyph(ref icon)) if icon == "E"));
    assert_eq!(
        host.tabs()
            .pages()
            .iter()
            .find(|page| page.key() == Some("explorer"))
            .unwrap()
            .title(),
        "EXPLORER"
    );
    assert_eq!(moved.title, "OUTLINE");
}

#[test]
fn merged_view_header_click_collapses_and_reexpands_its_body() {
    let mut host = SideBarHost::new();
    host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let page = host.take_page("outline").unwrap();
    assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
    let id = host.id();
    let size = Vec2::new(260.0, 420.0);
    let mut scene = UiScene::new(host);
    scene.update(size, UiInput::default());
    let header = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .view_header_bounds("explorer", "outline")
                .unwrap()
        })
        .unwrap();
    let position = (header.min + header.max) * 0.5;
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    let (expanded, collapsed_height) = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            (
                host.view_expanded("explorer", "outline"),
                host.view_content_bounds("explorer", "outline")
                    .unwrap()
                    .height(),
            )
        })
        .unwrap();
    assert_eq!(expanded, Some(false));
    assert_eq!(collapsed_height, 0.0);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .view_expanded("explorer", "outline"))
            .unwrap(),
        Some(true)
    );
}

#[test]
fn merged_view_splitter_applies_release_position_without_a_move() {
    let mut host = SideBarHost::new();
    host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    host.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let page = host.take_page("outline").unwrap();
    assert!(host.merge_page_into("explorer", page, SideBarViewPlacement::Top));
    let id = host.id();
    let size = Vec2::new(260.0, 420.0);
    let mut scene = UiScene::new(host);
    scene.update(size, UiInput::default());
    let (before_upper, before_lower, splitter) = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            let upper = host.view_content_bounds("explorer", "outline").unwrap();
            let lower = host.view_content_bounds("explorer", "explorer").unwrap();
            (
                upper.height(),
                lower.height(),
                Vec2::new((upper.min.x + upper.max.x) * 0.5, upper.max.y),
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let target = splitter + Vec2::new(0.0, 60.0);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    let (after_upper, after_lower) = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            (
                host.view_content_bounds("explorer", "outline")
                    .unwrap()
                    .height(),
                host.view_content_bounds("explorer", "explorer")
                    .unwrap()
                    .height(),
            )
        })
        .unwrap();
    assert!(after_upper > before_upper);
    assert!(after_lower < before_lower);
}

#[test]
fn sidebar_splitter_stationary_release_and_return_preserve_all_three_weights() {
    let views = [("first", 0.2), ("second", 2.0), ("third", 3.0)].map(|(key, weight)| {
        SideBarView::new(key, key, Box::new(Label::new(key))).with_weight(weight)
    });
    let mut scene = UiScene::new(SideBarViewStack::new(
        Vec::from(views),
        SideBarViewAxis::Vertical,
    ));
    let size = Vec2::new(260., 420.);
    scene.update(size, UiInput::default());
    let stack = |scene: &UiScene| {
        scene
            .root()
            .as_any()
            .downcast_ref::<SideBarViewStack>()
            .unwrap()
            .views
            .iter()
            .map(|view| view.weight)
            .collect::<Vec<_>>()
    };
    let start = {
        let stack = scene
            .root()
            .as_any()
            .downcast_ref::<SideBarViewStack>()
            .unwrap();
        let hit = stack.layouts[0].splitter_hit;
        (hit.min + hit.max) * 0.5
    };
    let pointer = |position, down, pressed, released| UiInput {
        pointer: Some(PointerState {
            position,
            pressed,
            released,
        }),
        pointer_pressed: down,
        ..Default::default()
    };
    let original = stack(&scene);
    scene.update(size, pointer(start, true, true, false));
    let click = scene.update(size, pointer(start, false, false, true));
    assert_eq!(stack(&scene), original);
    assert!(
        !click
            .actions
            .iter()
            .any(|action| action.kind == UiActionKind::Resized)
    );
    scene.update(size, pointer(start, true, true, false));
    scene.update(
        size,
        pointer(start + Vec2::new(0., 44.), false, true, false),
    );
    let moved = stack(&scene);
    assert!(moved[0] > original[0]);
    assert_eq!(moved[2], original[2]);
    let end = scene.update(size, pointer(start, false, false, true));
    assert_eq!(stack(&scene), original);
    assert_eq!(end.cursor_icon, Some(CursorIcon::NsResize));
}

#[test]
fn horizontal_view_stack_docks_left_right_and_resizes_widths() {
    let mut host = SideBarHost::new();
    host.set_view_axis(SideBarViewAxis::Horizontal);
    host.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
    host.add_page("output", "OUTPUT", Box::new(Label::new("output")));
    let output = host.take_page("output").unwrap();
    assert!(host.merge_page_into("terminal", output, SideBarViewPlacement::Right));
    let id = host.id();
    let size = Vec2::new(640.0, 260.0);
    let mut scene = UiScene::new(host);
    scene.update(size, UiInput::default());
    let (before_left, before_right, splitter) = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            let left = host.view_content_bounds("terminal", "terminal").unwrap();
            let right = host.view_content_bounds("terminal", "output").unwrap();
            (
                left.width(),
                right.width(),
                Vec2::new(left.max.x, (left.min.y + left.max.y) * 0.5),
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let target = splitter + Vec2::new(80.0, 0.0);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: target,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    let (after_left, after_right, left, right) = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            let left = host.view_content_bounds("terminal", "terminal").unwrap();
            let right = host.view_content_bounds("terminal", "output").unwrap();
            (left.width(), right.width(), left, right)
        })
        .unwrap();
    assert_eq!(left.max.x, right.min.x);
    assert_eq!(left.min.y, right.min.y);
    assert!(after_left > before_left);
    assert!(after_right < before_right);
}

#[test]
fn collapsed_host_leaves_no_hit_testable_geometry() {
    let mut host = SideBarHost::new();
    host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    host.set_visible(false);
    host.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));

    assert_eq!(host.bounds().size(), Vec2::ZERO);
    assert!(!host.hit_test_visible());
}

#[test]
fn hidden_host_settles_layout_during_host_updates_and_reflows_retained_content_on_show() {
    use crate::{Workbench, WorkbenchRegion};
    use eui::WidgetDecorationsExt;

    let mut content_panel = eui::DockPanel::new();
    content_panel.set_padding(eui::Insets::default()).unwrap();
    content_panel.set_center(Label::new("retained content"));
    let content = content_panel.surface(eui::SurfaceStyle::default());
    let content_id = content.id();
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(content));
    let primary_id = primary.id();
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(Label::new("panel")),
    );
    let workbench_id = workbench.id();
    let mut scene = UiScene::new(workbench);
    let size = Vec2::new(1200.0, 800.0);
    scene.update(size, UiInput::default());
    let original = scene.with_widget(content_id, Widget::bounds).unwrap();
    assert!(original.width() > 0.0 && original.height() > 0.0);

    scene.with_widget_mut(workbench_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .set_region_visible(WorkbenchRegion::PrimarySideBar, false);
    });
    scene.update(size, UiInput::default());
    assert_eq!(
        scene
            .with_widget(primary_id, Widget::bounds)
            .unwrap()
            .size(),
        Vec2::ZERO
    );

    for _ in 0..16 {
        // A Host can refresh presentation without user input or a geometry
        // change. Exercise tree invalidation instead of the idle fast path.
        scene.with_widget_mut_preserving_structure(workbench_id, |_| {});
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
    }
    assert_eq!(
        scene.with_widget(content_id, Widget::bounds),
        Some(original)
    );

    let resized = Vec2::new(1440.0, 1000.0);
    scene.update(resized, UiInput::default());
    assert_eq!(
        scene.with_widget(content_id, Widget::bounds),
        Some(original)
    );
    scene.with_widget_mut(workbench_id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .set_region_visible(WorkbenchRegion::PrimarySideBar, true);
    });
    let shown = scene.update(resized, UiInput::default());
    assert_eq!(shown.timings.layout_passes, 1);
    let expected = scene
        .with_widget(primary_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .view_content_bounds("explorer", "explorer")
                .unwrap()
        })
        .unwrap();
    assert_eq!(
        scene.with_widget(content_id, Widget::bounds),
        Some(expected)
    );
    assert!(expected.height() > original.height());
    assert_eq!(
        scene
            .update(resized, UiInput::default())
            .timings
            .layout_passes,
        0
    );
}

#[test]
fn side_bar_host_uses_connected_folder_tabs_and_dynamic_overflow_menu() {
    let mut host = SideBarHost::new();
    host.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
    host.set_header_controls(true, true);
    host.add_page("kimi", "Kimi Code", Box::new(Label::new("kimi")));
    host.add_page("codex", "Codex", Box::new(Label::new("codex")));

    let theme = eui::Theme::default();
    assert_eq!(
        host.tabs().style().appearance,
        eui::TabBarAppearance::ConnectedFolder
    );
    assert_eq!(host.tabs().style().bar_background, theme.palette.shell);
    assert_eq!(host.tabs().style().active_tab_color, theme.palette.surface);

    let id = host.id();
    let mut scene = UiScene::new(host);
    // Wide enough for both tabs + [ ] and x controls -> no "..." button.
    let wide = Vec2::new(420.0, 320.0);
    scene.update(wide, UiInput::default());
    scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert!(!host.has_overflow_button());
            assert!(host.header_action_bounds(SideBarHeaderAction::Overflow).is_none());
            assert!(host.header_action_bounds(SideBarHeaderAction::Maximize).is_some());
            assert!(host.header_action_bounds(SideBarHeaderAction::Close).is_some());
        })
        .unwrap();

    // Add more tabs so the strip overflows horizontally -> "..." appears dynamically.
    scene
        .with_widget_mut(id, |widget| {
            let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
            host.add_page("outline", "Outline Symbols", Box::new(Label::new("outline")));
            host.add_page("inspector", "Node Inspector", Box::new(Label::new("inspector")));
        })
        .unwrap();
    let narrow = Vec2::new(260.0, 320.0);
    scene.update(narrow, UiInput::default());
    let overflow_btn = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert!(host.has_overflow_button());
            assert!(!host.is_overflow_menu_open());
            let bounds = host
                .header_action_bounds(SideBarHeaderAction::Overflow)
                .expect("overflow button bounds");
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();

    // Click "..." to open the overflow dropdown menu.
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: overflow_btn,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: overflow_btn,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let item_point = scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert!(host.is_overflow_menu_open());
            let item = host
                .overflow_menu_item_bounds(3)
                .expect("fourth tab item in overflow menu");
            (item.min + item.max) * 0.5
        })
        .unwrap();

    // Click the 4th item ("inspector") in the overflow dropdown -> switches tab & closes menu.
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: item_point,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: item_point,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let host = widget.as_any().downcast_ref::<SideBarHost>().unwrap();
            assert_eq!(host.active_key(), Some("inspector"));
            assert!(!host.is_overflow_menu_open());
        })
        .unwrap();

    // Re-open overflow menu and press Escape -> menu dismisses cleanly.
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: overflow_btn,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.update(
        narrow,
        UiInput {
            pointer: Some(PointerState {
                position: overflow_btn,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(
        scene.with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .is_overflow_menu_open()
        }),
        Some(true)
    );
    scene.update(
        narrow,
        UiInput {
            cancel: true,
            ..UiInput::default()
        },
    );
    assert_eq!(
        scene.with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .is_overflow_menu_open()
        }),
        Some(false)
    );
}

#[test]
fn collapsed_bottom_vertical_view_draws_top_divider_and_skips_bottom_edge_border() {
    let mut stack = SideBarViewStack::new(
        vec![
            SideBarView::new("inspector", "INSPECTOR", Box::new(Label::new("props"))),
            SideBarView::new("hierarchy", "HIERARCHY", Box::new(Label::new("tree"))),
        ],
        SideBarViewAxis::Vertical,
    );
    assert!(stack.set_view_expanded("hierarchy", false));
    let bounds_size = Vec2::new(260.0, 420.0);
    stack.layout(Vec2::ZERO, bounds_size);

    let lower_header = stack.layouts[1].header;
    assert_eq!(lower_header.max.y, bounds_size.y);

    let mut font = eui::FontAtlas::default();
    let mut renderer = eui::Renderer::new(&mut font, None);
    stack.render(&mut renderer);
    let mesh = renderer.into_mesh();

    let border_color = stack.border;
    let border_quads: Vec<(f32, f32)> = mesh
        .vertices
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|quad| quad.iter().all(|v| v.color == border_color))
        .map(|quad| {
            let min_y = quad.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
            let max_y = quad.iter().map(|v| v.pos.y).fold(f32::NEG_INFINITY, f32::max);
            (min_y, max_y)
        })
        .collect();

    // Collapsed bottom header must have a 1px top divider separating it from the expanded body above.
    assert!(
        border_quads.iter().any(|&(min_y, max_y)| {
            (min_y - lower_header.min.y).abs() < 0.01
                && (max_y - (lower_header.min.y + 1.0)).abs() < 0.01
        }),
        "expected 1px top divider above collapsed bottom header, got {border_quads:?}"
    );
    // Collapsed bottom header flush with stack bottom must NOT draw a 1px border at bounds.max.y.
    assert!(
        !border_quads
            .iter()
            .any(|&(_, max_y)| (max_y - bounds_size.y).abs() < 0.01),
        "unexpected bottom border at stack bottom edge: {border_quads:?}"
    );
}

