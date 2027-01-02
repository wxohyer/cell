use eui::{
    BoundedSemanticsWidget, EventState, FontAtlas, IconRequestCollector, Label, Menu, MenuEntry,
    MenuMode, NavigationSubMenu, OverlayKind, OverlayWidget, PointerButton, PointerEvent,
    PointerEventKind, PointerState, Renderer, Theme, UiEventKind, UiEventPhase, UiInput, UiScene,
    WidgetExt, WidgetInvalidation, WidgetSurface,
};
use math::Color32;

use super::types::splitter_handle_centers;
use super::*;
use crate::shell::workbench_bar::{WorkbenchBarEdge, layout_control_icon_geometry};
use crate::{ActivityIcon, ActivityItem};

fn workbench() -> Workbench {
    Workbench::new(
        Box::new(Label::new("primary")),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(Label::new("panel")),
    )
}

#[test]
fn detached_drag_preview_declares_its_registered_icon_before_paint() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    workbench.side_bar_drag = Some(SideBarPageDrag {
        source: SideBarSlot::Secondary,
        source_container: None,
        key: "outline".to_owned(),
        title: "Outline".to_owned(),
        icon: Some(ActivityIcon::Ref(eui::IconRef::from_static("test/outline"))),
        position: Vec2::new(600.0, 240.0),
        grab_offset: Vec2::new(-14.0, -14.0),
        ghost_size: Vec2::new(120.0, 30.0),
    });
    let mut requests = IconRequestCollector::new(workbench.bounds(), 2.0);
    workbench.collect_icon_requests(&mut requests);
    assert_eq!(requests.len(), 1);
    workbench.side_bar_drag = None;
    let mut requests = IconRequestCollector::new(workbench.bounds(), 2.0);
    workbench.collect_icon_requests(&mut requests);
    assert!(requests.is_empty());
}

#[test]
fn default_layout_places_activity_primary_editor_secondary_and_bottom_panel() {
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    workbench.layout(Vec2::ZERO, Vec2::new(1440.0, 900.0));

    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::TitleBar).height(),
        35.0
    );
    assert_eq!(
        workbench
            .region_bounds(WorkbenchRegion::ActivityBar)
            .width(),
        48.0
    );
    assert_eq!(
        workbench
            .region_bounds(WorkbenchRegion::PrimarySideBar)
            .width(),
        260.0
    );
    assert_eq!(
        workbench
            .region_bounds(WorkbenchRegion::SecondarySideBar)
            .width(),
        300.0
    );
    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::Panel).height(),
        220.0
    );
    assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() >= 320.0);
}

#[test]
fn side_bar_pages_move_between_primary_and_secondary_hosts() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );

    assert!(workbench.move_side_bar_page(
        SideBarSlot::Primary,
        SideBarSlot::Secondary,
        "explorer",
        1,
    ));
    let primary = workbench
        .primary_side_bar()
        .as_any()
        .downcast_ref::<SideBarHost>()
        .unwrap();
    let secondary = workbench
        .secondary_side_bar()
        .as_any()
        .downcast_ref::<SideBarHost>()
        .unwrap();
    assert_eq!(
        primary
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["search"]
    );
    assert_eq!(
        secondary
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["outline", "explorer"]
    );
    assert_eq!(secondary.active_key(), Some("explorer"));
}

#[test]
fn non_movable_panel_page_rejects_move_merge_and_tab_drag_start() {
    let mut primary = SideBarHost::new();
    primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
    let mut panel = SideBarHost::new();
    panel.insert_page(
        0,
        SideBarPage::new("project", "PROJECT", Box::new(Label::new("assets"))).with_movable(false),
    );
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(panel),
    );
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

    assert!(!workbench.move_side_bar_page(SideBarSlot::Panel, SideBarSlot::Primary, "project", 0,));
    assert!(!workbench.merge_side_bar_page(
        SideBarSlot::Panel,
        SideBarSlot::Primary,
        "project",
        "search",
        SideBarViewPlacement::Bottom,
    ));
    assert!(!workbench.merge_side_bar_page(
        SideBarSlot::Primary,
        SideBarSlot::Panel,
        "search",
        "project",
        SideBarViewPlacement::Bottom,
    ));

    let panel = workbench
        .panel()
        .as_any()
        .downcast_ref::<SideBarHost>()
        .unwrap();
    assert_eq!(panel.pages().len(), 1);
    assert_eq!(panel.pages()[0].key, "project");
    let tab = panel.page_tab_bounds("project").unwrap();
    assert!(panel.page_tab_at((tab.min + tab.max) * 0.5).is_none());
}

#[test]
fn workbench_uses_activity_icons_for_primary_and_text_tabs_for_secondary() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.insert_page(
        0,
        crate::SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
            .with_icon(ActivityIcon::glyph("O")),
    );
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "explorer",
        "Explorer",
        ActivityIcon::glyph("E"),
    ));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Primary)
            .unwrap()
            .tabs()
            .tab_bar_visibility(),
        eui::TabBarVisibility::Hidden
    );
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .tabs()
            .tab_bar_visibility(),
        eui::TabBarVisibility::Visible
    );
    assert!(workbench.move_side_bar_page(
        SideBarSlot::Secondary,
        SideBarSlot::Primary,
        "outline",
        1,
    ));
    let activity = workbench
        .activity_bar()
        .unwrap()
        .as_any()
        .downcast_ref::<ActivityBar>()
        .unwrap();
    let outline = activity
        .items()
        .iter()
        .find(|item| item.key == "outline")
        .unwrap();
    assert!(outline.visible);
    assert!(matches!(outline.icon, ActivityIcon::Glyph(ref icon) if icon == "O"));
    assert_eq!(activity.active_key(), Some("outline"));
}

#[test]
fn activity_icon_can_move_its_primary_page_to_the_secondary_tab_host() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "explorer",
        "Explorer",
        ActivityIcon::glyph("E"),
    ));
    activity.add_item(ActivityItem::new(
        "search",
        "Search",
        ActivityIcon::glyph("S"),
    ));
    activity.set_active_key(Some("explorer"));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, destination) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let activity = workbench
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            let item = activity.item_bounds_for_key("explorer").unwrap();
            let secondary = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .tab_bar_bounds();
            (
                (item.min + item.max) * 0.5,
                (secondary.min + secondary.max) * 0.5,
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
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
                position: destination - Vec2::new(12.0, 0.0),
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
                position: destination,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let released = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: destination,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        released
            .actions
            .iter()
            .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
    );
    let (secondary_keys, primary_active, activity_active, explorer_visible) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let activity = workbench
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            (
                workbench
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>(),
                workbench
                    .side_bar_host(SideBarSlot::Primary)
                    .unwrap()
                    .active_key()
                    .map(str::to_owned),
                activity.active_key().map(str::to_owned),
                activity
                    .items()
                    .iter()
                    .find(|item| item.key == "explorer")
                    .unwrap()
                    .visible,
            )
        })
        .unwrap();
    assert!(secondary_keys.iter().any(|key| key == "explorer"));
    assert_eq!(primary_active.as_deref(), Some("search"));
    assert_eq!(activity_active.as_deref(), Some("search"));
    assert!(!explorer_visible);
}

#[test]
fn workbench_does_not_steal_activity_bar_internal_reordering() {
    let mut primary = SideBarHost::new();
    for key in ["explorer", "search", "source"] {
        primary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
    }
    let mut activity = ActivityBar::new();
    for key in ["explorer", "search", "source"] {
        activity.add_item(ActivityItem::new(
            key,
            key,
            ActivityIcon::glyph(key.chars().next().unwrap().to_string()),
        ));
    }
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(SideBarHost::new()),
        Box::new(SideBarHost::new()),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, target) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let activity = workbench
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            let first = activity.item_bounds_for_key("explorer").unwrap();
            let third = activity.item_bounds_for_key("source").unwrap();
            ((first.min + first.max) * 0.5, (third.min + third.max) * 0.5)
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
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
                position: target,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let released = scene.update(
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

    assert!(released.actions.iter().any(|action| {
        action.kind == UiActionKind::Moved
            && action.source
                == scene
                    .with_widget(id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Workbench>()
                            .unwrap()
                            .activity_bar()
                            .unwrap()
                            .id()
                    })
                    .unwrap()
    }));
    let order = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .state()
                .item_order
        })
        .unwrap();
    assert_eq!(order, vec!["search", "source", "explorer"]);
}

#[test]
fn left_right_and_bottom_hosts_move_pages_pairwise() {
    let mut primary = SideBarHost::new();
    primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
    let mut panel = SideBarHost::new();
    panel.add_page("bottom", "BOTTOM", Box::new(Label::new("bottom")));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );

    assert!(workbench.move_side_bar_page(
        SideBarSlot::Secondary,
        SideBarSlot::Panel,
        "secondary",
        1,
    ));
    assert!(workbench.move_side_bar_page(SideBarSlot::Panel, SideBarSlot::Primary, "bottom", 1,));
    assert!(workbench.move_side_bar_page(
        SideBarSlot::Primary,
        SideBarSlot::Secondary,
        "primary",
        0,
    ));
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Primary)
            .unwrap()
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["bottom"]
    );
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["primary"]
    );
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["secondary"]
    );
}

#[test]
fn tool_view_hosts_accept_pointer_drag_in_all_six_directions() {
    fn build(source: SideBarSlot, key: &str) -> Workbench {
        let mut primary = SideBarHost::new();
        let mut secondary = SideBarHost::new();
        let mut panel = SideBarHost::new();
        match source {
            SideBarSlot::Primary => {
                primary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
            }
            SideBarSlot::Secondary => {
                secondary.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
            }
            SideBarSlot::Panel => {
                panel.add_page(key, key.to_uppercase(), Box::new(Label::new(key)));
            }
        }
        let mut activity = ActivityBar::new();
        if source == SideBarSlot::Primary {
            activity.add_item(ActivityItem::new(
                key,
                key.to_uppercase(),
                ActivityIcon::glyph("P"),
            ));
        }
        let mut workbench = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        );
        workbench.set_activity_bar(Some(Box::new(activity)));
        workbench
    }

    fn drag_point(workbench: &Workbench, slot: SideBarSlot, key: &str) -> Vec2 {
        let bounds = match slot {
            SideBarSlot::Primary => workbench
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap()
                .item_bounds_for_key(key)
                .unwrap(),
            SideBarSlot::Secondary | SideBarSlot::Panel => workbench
                .side_bar_host(slot)
                .unwrap()
                .page_tab_bounds(key)
                .unwrap(),
        };
        (bounds.min + bounds.max) * 0.5
    }

    fn drop_point(workbench: &Workbench, slot: SideBarSlot) -> Vec2 {
        let bounds = match slot {
            SideBarSlot::Primary => workbench.region_bounds(WorkbenchRegion::ActivityBar),
            SideBarSlot::Secondary => workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
            SideBarSlot::Panel => workbench.region_bounds(WorkbenchRegion::Panel),
        };
        (bounds.min + bounds.max) * 0.5
    }

    for (source, target, key) in [
        (SideBarSlot::Primary, SideBarSlot::Secondary, "primary"),
        (SideBarSlot::Primary, SideBarSlot::Panel, "primary"),
        (SideBarSlot::Secondary, SideBarSlot::Primary, "secondary"),
        (SideBarSlot::Secondary, SideBarSlot::Panel, "secondary"),
        (SideBarSlot::Panel, SideBarSlot::Primary, "panel"),
        (SideBarSlot::Panel, SideBarSlot::Secondary, "panel"),
    ] {
        let mut scene = UiScene::new(build(source, key));
        let id = scene.root().id();
        let size = Vec2::new(1200.0, 800.0);
        scene.update(size, UiInput::default());
        let (start, destination) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    drag_point(workbench, source, key),
                    drop_point(workbench, target),
                )
            })
            .unwrap();
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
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
                    position: start + Vec2::new(8.0, 0.0),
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
                    position: destination,
                    pressed: true,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        let released = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: destination,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(
            released
                .actions
                .iter()
                .any(|action| action.source == id && action.kind == UiActionKind::Moved),
            "{source:?} -> {target:?} should emit a Workbench move"
        );
        let (source_contains, target_contains) = scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    workbench
                        .side_bar_host(source)
                        .unwrap()
                        .pages()
                        .iter()
                        .any(|page| page.key == key),
                    workbench
                        .side_bar_host(target)
                        .unwrap()
                        .pages()
                        .iter()
                        .any(|page| page.key == key),
                )
            })
            .unwrap();
        assert!(!source_contains, "{source:?} should release {key}");
        assert!(target_contains, "{target:?} should receive {key}");
    }
}

#[test]
fn editor_tabs_do_not_join_the_tool_view_drag_domain() {
    let mut primary = SideBarHost::new();
    primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
    let mut editor = SideBarHost::new();
    editor.set_tab_bar_visibility(eui::TabBarVisibility::Visible);
    editor.add_page("document", "DOCUMENT", Box::new(Label::new("document")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
    let mut panel = SideBarHost::new();
    panel.add_page("panel", "PANEL", Box::new(Label::new("panel")));
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(editor),
        Box::new(secondary),
        Box::new(panel),
    );
    let id = workbench.id();
    let mut scene = UiScene::new(workbench);
    let size = Vec2::new(1200.0, 800.0);
    scene.update(size, UiInput::default());
    let (start, destination) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let editor = workbench
                .editor()
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap();
            let document = editor.page_tab_bounds("document").unwrap();
            let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
            (
                (document.min + document.max) * 0.5,
                (panel.tab_bar_bounds().min + panel.tab_bar_bounds().max) * 0.5,
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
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
                position: destination,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let released = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: destination,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert!(
        !released
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Moved)
    );
    let (editor_contains, panel_keys) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let editor = workbench
                .editor()
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap();
            (
                editor.pages().iter().any(|page| page.key == "document"),
                workbench
                    .side_bar_host(SideBarSlot::Panel)
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap();
    assert!(editor_contains);
    assert_eq!(panel_keys, vec!["panel"]);
}

#[test]
fn a_page_can_merge_above_or_below_the_active_view_container() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    let mut panel = SideBarHost::new();
    panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
    panel.add_page("output", "OUTPUT", Box::new(Label::new("output")));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );

    assert!(workbench.merge_side_bar_page(
        SideBarSlot::Panel,
        SideBarSlot::Secondary,
        "terminal",
        "properties",
        SideBarViewPlacement::Top,
    ));
    assert!(workbench.merge_side_bar_page(
        SideBarSlot::Panel,
        SideBarSlot::Secondary,
        "output",
        "properties",
        SideBarViewPlacement::Bottom,
    ));
    let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
    assert_eq!(secondary.pages().len(), 1);
    assert_eq!(secondary.view_count("properties"), Some(3));
    assert_eq!(
        secondary.view_keys("properties"),
        Some(vec!["terminal", "properties", "output"])
    );
    assert!(workbench.layout_state.panel_visible);
    assert!(
        workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .pages()
            .is_empty()
    );
}

#[test]
fn a_merged_view_header_can_move_out_as_an_independent_primary_container() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("outline")));
    let outline = secondary.take_page("outline").unwrap();
    assert!(secondary.merge_page_into("properties", outline, SideBarViewPlacement::Bottom,));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "explorer",
        "Explorer",
        ActivityIcon::glyph("E"),
    ));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(SideBarHost::new()),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, destination) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let header = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .view_header_bounds("properties", "outline")
                .unwrap();
            let activity = workbench.region_bounds(WorkbenchRegion::ActivityBar);
            (
                (header.min + header.max) * 0.5,
                (activity.min + activity.max) * 0.5,
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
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
                position: destination,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let released = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: destination,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert!(
        released
            .actions
            .iter()
            .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
    );
    let (primary_pages, remaining_views) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (
                workbench
                    .side_bar_host(SideBarSlot::Primary)
                    .unwrap()
                    .pages()
                    .iter()
                    .map(|page| page.key.clone())
                    .collect::<Vec<_>>(),
                workbench
                    .side_bar_host(SideBarSlot::Secondary)
                    .unwrap()
                    .view_count("properties"),
            )
        })
        .unwrap();
    assert!(primary_pages.iter().any(|page| page == "outline"));
    assert_eq!(remaining_views, Some(1));
}

#[test]
fn primary_activity_presentation_tracks_top_view_and_container_remains_draggable() {
    let mut primary = SideBarHost::new();
    primary.insert_page(
        0,
        SideBarPage::new("explorer", "EXPLORER", Box::new(Label::new("files")))
            .with_icon(ActivityIcon::glyph("E")),
    );
    let mut secondary = SideBarHost::new();
    secondary.insert_page(
        0,
        SideBarPage::new("outline", "OUTLINE", Box::new(Label::new("symbols")))
            .with_icon(ActivityIcon::glyph("O")),
    );
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "explorer",
        "EXPLORER",
        ActivityIcon::glyph("E"),
    ));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(SideBarHost::new()),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));

    assert!(workbench.merge_side_bar_page(
        SideBarSlot::Secondary,
        SideBarSlot::Primary,
        "outline",
        "explorer",
        SideBarViewPlacement::Top,
    ));
    let primary_page = &workbench
        .side_bar_host(SideBarSlot::Primary)
        .unwrap()
        .pages()[0];
    assert_eq!(primary_page.key, "explorer");
    assert_eq!(primary_page.title, "OUTLINE");
    let activity = workbench
        .activity_bar()
        .unwrap()
        .as_any()
        .downcast_ref::<ActivityBar>()
        .unwrap();
    let item = activity
        .items()
        .iter()
        .find(|item| item.key == "explorer")
        .unwrap();
    assert_eq!(item.label, "OUTLINE");
    assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "O"));

    assert!(workbench.move_side_bar_view(
        SideBarSlot::Primary,
        "explorer",
        "outline",
        SideBarPageDropTarget {
            target: SideBarSlot::Secondary,
            mode: SideBarPageDropMode::Insert { index: 0 },
            bounds: zero_rect(),
            caret_x: None,
        },
    ));
    let primary_page = &workbench
        .side_bar_host(SideBarSlot::Primary)
        .unwrap()
        .pages()[0];
    assert_eq!(primary_page.key, "explorer");
    assert_eq!(primary_page.title, "EXPLORER");
    let activity = workbench
        .activity_bar()
        .unwrap()
        .as_any()
        .downcast_ref::<ActivityBar>()
        .unwrap();
    let item = activity
        .items()
        .iter()
        .find(|item| item.key == "explorer")
        .unwrap();
    assert_eq!(item.label, "EXPLORER");
    assert!(matches!(item.icon, ActivityIcon::Glyph(ref icon) if icon == "E"));
    assert!(workbench.move_side_bar_page(SideBarSlot::Primary, SideBarSlot::Panel, "explorer", 0,));
}

#[test]
fn tab_drop_uses_left_and_right_halves_for_precise_ordering() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("outline")));
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    let mut panel = SideBarHost::new();
    panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let tab = workbench
        .side_bar_host(SideBarSlot::Secondary)
        .unwrap()
        .page_tab_bounds("properties")
        .unwrap();
    let left = workbench
        .side_bar_drop_target_at(Vec2::new(tab.min.x + 1.0, (tab.min.y + tab.max.y) * 0.5))
        .unwrap();
    let right = workbench
        .side_bar_drop_target_at(Vec2::new(tab.max.x - 1.0, (tab.min.y + tab.max.y) * 0.5))
        .unwrap();
    let content = workbench
        .side_bar_host(SideBarSlot::Secondary)
        .unwrap()
        .content_bounds();
    let active_key = workbench
        .side_bar_host(SideBarSlot::Secondary)
        .unwrap()
        .active_key()
        .unwrap()
        .to_owned();
    let merge_top = workbench
        .side_bar_drop_target_at(content.min + Vec2::new(8.0, 8.0))
        .unwrap();

    assert!(matches!(
        left.mode,
        SideBarPageDropMode::Insert { index: 1 }
    ));
    assert!(matches!(
        right.mode,
        SideBarPageDropMode::Insert { index: 2 }
    ));
    assert!(matches!(
        merge_top.mode,
        SideBarPageDropMode::Merge {
            ref target_key,
            placement: SideBarViewPlacement::Top,
        } if target_key == &active_key
    ));
    assert!(workbench.perform_side_bar_drop(SideBarSlot::Panel, "terminal", left));
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Secondary)
            .unwrap()
            .pages()
            .iter()
            .map(|page| page.key.as_str())
            .collect::<Vec<_>>(),
        vec!["outline", "terminal", "properties"]
    );
}

#[test]
fn panel_content_drop_axis_follows_its_workbench_position() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    let mut panel = SideBarHost::new();
    panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );
    let size = Vec2::new(1200.0, 800.0);
    workbench.layout(Vec2::ZERO, size);
    let content = workbench
        .side_bar_host(SideBarSlot::Panel)
        .unwrap()
        .content_bounds();
    let left = workbench
        .side_bar_drop_target_at(Vec2::new(
            content.min.x + 8.0,
            (content.min.y + content.max.y) * 0.5,
        ))
        .unwrap();
    let right = workbench
        .side_bar_drop_target_at(Vec2::new(
            content.max.x - 8.0,
            (content.min.y + content.max.y) * 0.5,
        ))
        .unwrap();
    assert!(matches!(
        left.mode,
        SideBarPageDropMode::Merge {
            placement: SideBarViewPlacement::Left,
            ..
        }
    ));
    assert!(matches!(
        right.mode,
        SideBarPageDropMode::Merge {
            placement: SideBarViewPlacement::Right,
            ..
        }
    ));
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .view_axis(),
        SideBarViewAxis::Horizontal
    );
    assert!(workbench.perform_side_bar_drop(SideBarSlot::Secondary, "properties", left));
    workbench.layout(Vec2::ZERO, size);
    let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
    let properties = panel.view_content_bounds("terminal", "properties").unwrap();
    let terminal = panel.view_content_bounds("terminal", "terminal").unwrap();
    assert_eq!(properties.max.x, terminal.min.x);
    assert_eq!(properties.min.y, terminal.min.y);

    workbench.set_panel_position(WorkbenchPanelPosition::Left);
    workbench.layout(Vec2::ZERO, size);
    let content = workbench
        .side_bar_host(SideBarSlot::Panel)
        .unwrap()
        .content_bounds();
    let top = workbench
        .side_bar_drop_target_at(Vec2::new(
            (content.min.x + content.max.x) * 0.5,
            content.min.y + 8.0,
        ))
        .unwrap();
    let bottom = workbench
        .side_bar_drop_target_at(Vec2::new(
            (content.min.x + content.max.x) * 0.5,
            content.max.y - 8.0,
        ))
        .unwrap();
    assert!(matches!(
        top.mode,
        SideBarPageDropMode::Merge {
            placement: SideBarViewPlacement::Top,
            ..
        }
    ));
    assert!(matches!(
        bottom.mode,
        SideBarPageDropMode::Merge {
            placement: SideBarViewPlacement::Bottom,
            ..
        }
    ));
    assert_eq!(
        workbench
            .side_bar_host(SideBarSlot::Panel)
            .unwrap()
            .view_axis(),
        SideBarViewAxis::Vertical
    );
    let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
    let properties = panel.view_content_bounds("terminal", "properties").unwrap();
    let terminal = panel.view_content_bounds("terminal", "terminal").unwrap();
    assert_eq!(properties.min.x, terminal.min.x);
    assert!(properties.max.y < terminal.min.y);
}

#[test]
fn bottom_panel_tab_drag_moves_into_the_secondary_host() {
    let mut primary = SideBarHost::new();
    primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
    let mut panel = SideBarHost::new();
    panel.add_page("terminal", "TERMINAL", Box::new(Label::new("terminal")));
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, target) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let panel = workbench.side_bar_host(SideBarSlot::Panel).unwrap();
            let tab = panel.page_tab_bounds("terminal").unwrap();
            let secondary = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .tab_bar_bounds();
            (
                (tab.min + tab.max) * 0.5,
                (secondary.min + secondary.max) * 0.5,
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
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
                position: target,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let released = scene.update(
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
    assert!(
        released
            .actions
            .iter()
            .any(|action| { action.source == id && action.kind == UiActionKind::Moved })
    );
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .pages()
                .iter()
                .any(|page| page.key == "terminal"))
            .unwrap()
    );
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state()
                .panel_visible)
            .unwrap()
    );
}

#[test]
fn scrolled_workbench_panel_drag_uses_layout_coordinates_and_screen_overlay_bounds() {
    use eui::widgets::ScrollView;
    use eui::{SizeBox, TextInput, VBox};

    let mut primary = SideBarHost::new();
    primary.add_page("tools", "Tools", Box::new(Label::new("primary")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("inspector", "Inspector", Box::new(Label::new("secondary")));
    let mut input = TextInput::new();
    input.set_text("preserve after scrolling and dragging");
    let input_id = input.id();
    let icon = eui::IconRef::from_static("test/moving");
    let mut panel = SideBarHost::new();
    panel.insert_page(
        0,
        SideBarPage::new("moving", "Movable input", Box::new(input))
            .with_icon(ActivityIcon::Ref(icon.clone())),
    );
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "tools",
        "Tools",
        ActivityIcon::glyph("T"),
    ));
    activity.set_active_key(Some("tools"));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );
    workbench.apply_style_patch(WorkbenchStylePatch {
        preferred_size: Some(Vec2::new(1200.0, 280.0)),
        primary_min_size: Some(150.0),
        secondary_min_size: Some(150.0),
        panel_min_size: Some(72.0),
        editor_min_width: Some(160.0),
        editor_min_height: Some(60.0),
        ..WorkbenchStylePatch::default()
    });
    let mut layout = workbench.snapshot();
    layout.primary_side_bar_size = 210.0;
    layout.secondary_side_bar_size = 210.0;
    layout.panel_size = 86.0;
    layout.status_bar_visible = false;
    layout.layout_controls_visible = false;
    workbench.restore(&layout);
    workbench.set_activity_bar(Some(Box::new(activity)));
    let id = workbench.id();

    let spacer = |height| {
        let mut spacer = SizeBox::new();
        spacer.set_padding(Vec2::ZERO);
        spacer.set_height(Some(height));
        spacer
    };
    let mut column = VBox::new();
    column.set_padding(Vec2::ZERO);
    column.set_spacing(0.0);
    column.push(spacer(850.0));
    column.push(workbench);
    column.push(spacer(500.0));
    let mut scroll = ScrollView::with_content(Box::new(column));
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    let scroll_id = scroll.id();
    let size = Vec2::new(1200.0, 800.0);
    let offset = Vec2::new(0.0, 476.0);
    let mut scene = UiScene::new(scroll);
    let light = Theme::light();
    scene.set_theme(light).unwrap();
    scene.update(size, UiInput::default());
    scene
        .with_widget_mut_preserving_structure(scroll_id, |widget| {
            let scroll = widget.as_any_mut().downcast_mut::<ScrollView>().unwrap();
            assert!(scroll.vertical_scroll_range() >= offset.y);
            scroll.set_scroll_offset(offset);
        })
        .unwrap();
    scene.update(size, UiInput::default());

    let (local_start, local_target) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert_eq!(workbench.bounds().min.y, 850.0);
            assert!(workbench.layout_state.primary_side_bar_visible);
            let source = workbench
                .side_bar_host(SideBarSlot::Panel)
                .unwrap()
                .page_tab_bounds("moving")
                .unwrap();
            let destination = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .tab_bar_bounds();
            (
                (source.min + source.max) * 0.5,
                (destination.min + destination.max) * 0.5,
            )
        })
        .unwrap();
    let start = local_start - offset;
    let target = local_target - offset;
    let viewport = Rect::from_min_max(Vec2::ZERO, size);
    assert!(rect_contains(viewport, start));
    assert!(rect_contains(viewport, target));

    let down = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    assert!(
        down.ui_events.iter().any(|record| {
            record.widget == id
                && matches!(&record.event.kind,
            UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Down
                && pointer.position == local_start)
        }),
        "Workbench must receive the translated pointer position"
    );
    scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let candidate = workbench
                .side_bar_drag_candidate
                .as_ref()
                .expect("scrolled tab Down should establish a drag candidate");
            assert_eq!(candidate.source, SideBarSlot::Panel);
            assert_eq!(candidate.key, "moving");
            assert_eq!(candidate.origin, local_start);
            assert!(workbench.layout_state.primary_side_bar_visible);
        })
        .unwrap();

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
    let grab_offset = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let drag = workbench
                .side_bar_drag
                .as_ref()
                .expect("scrolled Move should start dragging");
            assert_eq!(drag.position, local_target);
            assert_eq!(
                workbench.side_bar_drop_target.as_ref().unwrap().target,
                SideBarSlot::Secondary
            );
            assert!(workbench.dragging_splitter.is_none());
            assert!(workbench.layout_state.primary_side_bar_visible);
            drag.grab_offset
        })
        .unwrap();
    let ghost = scene
        .overlay_manager()
        .entries()
        .iter()
        .find(|entry| entry.owner == id && entry.kind == OverlayKind::DragPreview)
        .expect("drag must register a global preview")
        .bounds;

    let released = scene.update(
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
    assert!(
        released
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Moved)
    );
    scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert!(
                !workbench
                    .side_bar_host(SideBarSlot::Panel)
                    .unwrap()
                    .pages()
                    .iter()
                    .any(|page| page.key == "moving")
            );
            let moved = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .pages()
                .iter()
                .find(|page| page.key == "moving")
                .unwrap();
            assert_eq!(
                moved.icon.as_ref().and_then(ActivityIcon::icon_ref),
                Some(&icon)
            );
            assert!(workbench.layout_state.primary_side_bar_visible);
            assert!(workbench.side_bar_drag.is_none());
            let page = workbench
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .tabs()
                .pages()
                .iter()
                .find(|page| page.key() == Some("moving"))
                .unwrap();
            let mut font = FontAtlas::default();
            let mut renderer = Renderer::new(&mut font, None);
            page.content().render(&mut renderer);
            assert_eq!(
                renderer.into_mesh().vertices.first().unwrap().color,
                light.palette.surface,
                "the newly created destination stack must retain the scene's light background"
            );
        })
        .unwrap();
    assert_eq!(
        scene.with_widget(input_id, |widget| widget
            .as_any()
            .downcast_ref::<TextInput>()
            .unwrap()
            .text()
            .to_owned()),
        Some("preserve after scrolling and dragging".to_owned())
    );
    assert_eq!(
        ghost.min,
        target - grab_offset,
        "global drag preview must include ancestor scroll translation"
    );
}

#[test]
fn scene_drag_moves_a_side_bar_tab_and_emits_a_moved_action() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    primary.add_page("search", "SEARCH", Box::new(Label::new("results")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, target) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
            let source = secondary.page_tab_bounds("outline").unwrap();
            let destination = workbench.region_bounds(WorkbenchRegion::PrimarySideBar);
            (
                (source.min + source.max) * 0.5,
                Vec2::new(
                    (destination.min.x + destination.max.x) * 0.5,
                    destination.min.y + 12.0,
                ),
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_drag_candidate
                .is_some())
            .unwrap(),
        "pointer down should create a side bar drag candidate"
    );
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
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_drag
                .is_some())
            .unwrap(),
        "pointer move should promote the candidate to a drag"
    );
    assert!(
        scene
            .with_widget(id, |widget| widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_drop_target
                .is_some())
            .unwrap(),
        "pointer move should expose a side bar drop target"
    );
    let frame = scene.update(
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

    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Moved)
    );
    let primary_pages = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_host(SideBarSlot::Primary)
                .unwrap()
                .pages()
                .iter()
                .map(|page| page.key.clone())
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert!(primary_pages.iter().any(|page| page == "outline"));
}

#[test]
fn side_bar_tab_drag_owns_pointer_before_splitter_hit_testing() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (start, splitter, secondary_size) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let secondary = workbench.side_bar_host(SideBarSlot::Secondary).unwrap();
            let tab = secondary.page_tab_bounds("properties").unwrap();
            let splitter = workbench
                .splitters
                .iter()
                .find(|splitter| splitter.kind == SplitterKind::Secondary)
                .unwrap();
            (
                (tab.min + tab.max) * 0.5,
                (splitter.hit.min + splitter.hit.max) * 0.5,
                workbench.layout_state.secondary_side_bar_size,
            )
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    scene.with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .hovered_splitter = Some(SplitterKind::Secondary);
    });
    let moved = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        !moved
            .actions
            .iter()
            .any(|action| { action.source == id && action.kind == UiActionKind::Resized })
    );
    let (view_dragging, splitter_dragging, splitter_hovered, current_size) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (
                workbench.side_bar_drag.is_some(),
                workbench.dragging_splitter.is_some(),
                workbench.hovered_splitter.is_some(),
                workbench.layout_state.secondary_side_bar_size,
            )
        })
        .unwrap();
    assert!(view_dragging);
    assert!(!splitter_dragging);
    assert!(!splitter_hovered);
    assert_eq!(current_size, secondary_size);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let property_still_secondary = scene
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .side_bar_host(SideBarSlot::Secondary)
                .unwrap()
                .pages()
                .iter()
                .any(|page| page.key == "properties")
        })
        .unwrap();
    assert!(property_still_secondary);
}

#[test]
fn side_bar_drag_ghost_is_painted_after_splitter_chrome() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page(
        "properties",
        "PROPERTIES",
        Box::new(Label::new("properties")),
    );
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(Label::new("panel")),
    );
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let splitter = workbench
        .splitters
        .iter()
        .find(|splitter| splitter.kind == SplitterKind::Secondary)
        .unwrap()
        .visual;
    let center = (splitter.min + splitter.max) * 0.5;
    workbench.hovered_splitter = Some(SplitterKind::Secondary);
    workbench.splitter_hover_highlighted = Some(SplitterKind::Secondary);
    workbench.side_bar_drag = Some(SideBarPageDrag {
        source: SideBarSlot::Secondary,
        source_container: None,
        key: "properties".to_owned(),
        title: "PROPERTIES".to_owned(),
        icon: None,
        position: center - Vec2::new(14.0, 29.0),
        grab_offset: Vec2::new(-14.0, -14.0),
        ghost_size: Vec2::new(120.0, 30.0),
    });
    let ghost = rect_xywh(center.x, center.y - 15.0, 120.0, 30.0);
    let splitter_color = workbench.style.splitter_hover;
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    workbench.render_overlay(&mut renderer);
    let mesh = renderer.into_mesh();
    let splitter_bounds =
        Rect::from_min_max(splitter.min - Vec2::splat(1.5), splitter.max + Vec2::splat(1.5));
    let splitter_vertex_last = mesh
        .vertices
        .iter()
        .enumerate()
        .filter(|(_, vertex)| {
            vertex.color == splitter_color && rect_contains(splitter_bounds, vertex.pos)
        })
        .map(|(index, _)| index as u32)
        .max()
        .unwrap();
    let splitter_index_pos = mesh
        .indices
        .iter()
        .rposition(|&idx| idx == splitter_vertex_last)
        .unwrap() as u32;
    let splitter_range_pos = mesh
        .draw_ranges
        .iter()
        .position(|range| {
            range.kind == cell_graphics::UiDrawKind::Geometry
                && splitter_index_pos >= range.start
                && splitter_index_pos < range.start + range.count
        })
        .unwrap();
    let ghost_center = (ghost.min + ghost.max) * 0.5;
    let ghost_half = ghost.size() * 0.5;
    let expected_ghost_fill = [
        f32::from(workbench.style.side_bar_background.r()) / 255.0,
        f32::from(workbench.style.side_bar_background.g()) / 255.0,
        f32::from(workbench.style.side_bar_background.b()) / 255.0,
        235.0 / 255.0,
    ];
    let ghost_surface_idx = mesh
        .surfaces
        .iter()
        .position(|entry| {
            let r = entry.instance.rect;
            (r[0] - ghost_center.x).abs() < 0.5
                && (r[1] - ghost_center.y).abs() < 0.5
                && (r[2] - ghost_half.x).abs() < 0.5
                && (r[3] - ghost_half.y).abs() < 0.5
                && entry
                    .instance
                    .fill_color
                    .iter()
                    .zip(expected_ghost_fill)
                    .all(|(a, b)| (a - b).abs() < 1e-3)
        })
        .expect("drag ghost must be emitted as an SDF Surface") as u32;
    let ghost_range_pos = mesh
        .draw_ranges
        .iter()
        .position(|range| {
            range.kind == cell_graphics::UiDrawKind::Surface
                && ghost_surface_idx >= range.start
                && ghost_surface_idx < range.start + range.count
        })
        .unwrap();
    assert!(ghost_range_pos > splitter_range_pos);
}

#[test]
fn moving_primary_right_moves_activity_to_outer_right_and_secondary_left() {
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    workbench.set_primary_side(WorkbenchSide::Right);
    workbench.layout(Vec2::ZERO, Vec2::new(1440.0, 900.0));

    let inset = workbench.style().content_horizontal_inset;
    let activity = workbench.region_bounds(WorkbenchRegion::ActivityBar);
    let primary = workbench.region_bounds(WorkbenchRegion::PrimarySideBar);
    let secondary = workbench.region_bounds(WorkbenchRegion::SecondarySideBar);
    let editor = workbench.region_bounds(WorkbenchRegion::Editor);
    assert_eq!(activity.max.x, 1440.0 - inset);
    assert_eq!(secondary.min.x, inset);
    assert_eq!(primary.max.x, activity.min.x);
    assert!(secondary.max.x < editor.min.x);
}

#[test]
fn hidden_right_side_regions_do_not_collapse_editor_to_window_origin() {
    let size = Vec2::new(1200.0, 800.0);
    let mut workbench = workbench();
    let inset = workbench.style().content_horizontal_inset;
    workbench.layout(Vec2::ZERO, size);
    let initial = workbench.region_bounds(WorkbenchRegion::Editor);

    workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
    workbench.layout(Vec2::ZERO, size);
    let without_secondary = workbench.region_bounds(WorkbenchRegion::Editor);
    assert!(without_secondary.width() > initial.width());
    assert_eq!(without_secondary.max.x, size.x - inset);

    workbench.set_primary_side(WorkbenchSide::Right);
    workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, true);
    workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
    workbench.layout(Vec2::ZERO, size);
    let without_right_primary = workbench.region_bounds(WorkbenchRegion::Editor);
    assert!(without_right_primary.width() >= workbench.style.editor_min_width);
    assert_eq!(
        without_right_primary.max.x,
        workbench.region_bounds(WorkbenchRegion::ActivityBar).min.x
    );
}

#[test]
fn outer_region_splitters_use_wide_gutters_and_axis_aligned_handles() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

    assert_eq!(workbench.style().splitter_size, 4.0);
    assert_eq!(workbench.style().splitter_hit_extend, 2.0);
    assert_eq!(
        workbench.style().splitter_style,
        WorkbenchSplitterStyle::Dots
    );
    assert_eq!(
        workbench.style().region_corner_radius,
        eui::TabStyle::from_theme(&Theme::default())
            .tab_corner_radii
            .top_left
    );
    assert_eq!(workbench.splitters.len(), 3);
    for splitter in &workbench.splitters {
        let centers = splitter_handle_centers(splitter.visual, splitter.cursor);
        match splitter.cursor {
            CursorIcon::EwResize => {
                assert_eq!(splitter.visual.width(), 4.0);
                assert_eq!(centers[0].x, centers[1].x);
                assert_eq!(centers[2].x, centers[1].x);
            }
            CursorIcon::NsResize => {
                assert_eq!(splitter.visual.height(), 4.0);
                assert_eq!(centers[0].y, centers[1].y);
                assert_eq!(centers[2].y, centers[1].y);
            }
            _ => unreachable!("workbench splitters only resize on one axis"),
        }
    }

    // 默认 Dots 样式绘制三点手柄。
    let handle_color = workbench.style().text;
    let hover_color = workbench.style().splitter_hover;
    let primary_sash = workbench
        .splitters
        .iter()
        .find(|s| s.kind == SplitterKind::Primary)
        .unwrap()
        .visual;
    let expected_centers: Vec<_> = workbench
        .splitters
        .iter()
        .flat_map(|splitter| splitter_handle_centers(splitter.visual, splitter.cursor))
        .collect();
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    let dots_mesh = renderer.into_mesh();
    assert!(expected_centers.iter().all(|center| {
        dots_mesh.vertices.iter().any(|vertex| {
            vertex.color == handle_color
                && (vertex.pos.x - center.x).abs() <= 1.0
                && (vertex.pos.y - center.y).abs() <= 1.0
                && vertex.clip_min.x <= center.x
                && vertex.clip_min.y <= center.y
                && vertex.clip_max.x >= center.x
                && vertex.clip_max.y >= center.y
        })
    }));

    // 显式切换到 Line 样式在 idle 状态下透明不绘制，悬停高亮时绘制居中的 1px 高亮线。
    workbench.style.splitter_style = WorkbenchSplitterStyle::Line;
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    let idle_mesh = renderer.into_mesh();
    let saved_splitters = std::mem::take(&mut workbench.splitters);
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    let without_splitters_mesh = renderer.into_mesh();
    workbench.splitters = saved_splitters;
    assert_eq!(
        idle_mesh.vertices.len(),
        without_splitters_mesh.vertices.len(),
        "Line splitters must not emit any vertices when idle"
    );

    workbench.splitter_hover_highlighted = Some(SplitterKind::Primary);
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    let hover_mesh = renderer.into_mesh();
    let primary_sash_bounds = Rect::from_min_max(
        primary_sash.min - Vec2::splat(1.5),
        primary_sash.max + Vec2::splat(1.5),
    );
    let accent_xs: Vec<f32> = hover_mesh
        .vertices
        .iter()
        .filter(|v| v.color == hover_color && rect_contains(primary_sash_bounds, v.pos))
        .map(|v| v.pos.x)
        .collect();
    assert!(!accent_xs.is_empty());
    let min_x = accent_xs.iter().copied().fold(f32::INFINITY, f32::min);
    let max_x = accent_xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let center_x = (primary_sash.min.x + primary_sash.max.x) * 0.5;
    assert!(((min_x + max_x) * 0.5 - center_x).abs() <= 0.1);
    assert!(
        max_x - min_x < primary_sash.width(),
        "rounded 1px Line bar should stay narrower than the 4px Dots gutter, got {}",
        max_x - min_x
    );
}

#[test]
fn panel_can_move_to_each_editor_edge_and_maximize() {
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    let origin = Vec2::new(17.0, 23.0);
    let size = Vec2::new(1200.0, 800.0);
    workbench.layout(origin, size);
    let bottom = workbench.region_bounds(WorkbenchRegion::Panel);
    assert!(bottom.width() > bottom.height());

    workbench.set_panel_position(WorkbenchPanelPosition::Left);
    workbench.layout(origin, size);
    let left = workbench.region_bounds(WorkbenchRegion::Panel);
    assert!(left.height() > left.width());
    assert!(left.max.x < workbench.region_bounds(WorkbenchRegion::Editor).min.x);

    let panel_id = workbench.panel().id();
    let layout_before_maximize = workbench.snapshot();
    let mut expected_maximized_layout = layout_before_maximize.clone();
    expected_maximized_layout.panel_maximized = true;
    let regions_before_maximize = [
        workbench.region_bounds(WorkbenchRegion::ActivityBar),
        workbench.region_bounds(WorkbenchRegion::PrimarySideBar),
        workbench.region_bounds(WorkbenchRegion::Editor),
        workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
        workbench.region_bounds(WorkbenchRegion::Panel),
    ];
    let expected_content = Rect::from_min_max(origin, origin + size);

    workbench.set_panel_maximized(true);
    workbench.layout(origin, size);

    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::Panel),
        expected_content
    );
    for region in [
        WorkbenchRegion::ActivityBar,
        WorkbenchRegion::PrimarySideBar,
        WorkbenchRegion::Editor,
        WorkbenchRegion::SecondarySideBar,
        WorkbenchRegion::TitleBar,
        WorkbenchRegion::StatusBar,
    ] {
        assert_eq!(workbench.region_bounds(region).size(), Vec2::ZERO);
    }
    assert!(workbench.splitters.is_empty());
    assert_eq!(workbench.panel().id(), panel_id);
    assert_eq!(workbench.layout_state(), &expected_maximized_layout);

    workbench.set_region_visible(WorkbenchRegion::Panel, false);
    workbench.layout(origin, size);
    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::Panel).size(),
        Vec2::ZERO
    );
    assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() > 0.0);
    assert!(workbench.layout_state().panel_maximized);

    workbench.set_region_visible(WorkbenchRegion::Panel, true);
    workbench.layout(origin, size);
    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::Panel),
        expected_content
    );

    workbench.set_panel_maximized(false);
    workbench.layout(origin, size);

    assert_eq!(workbench.layout_state(), &layout_before_maximize);
    assert_eq!(workbench.panel().id(), panel_id);
    assert_eq!(
        [
            workbench.region_bounds(WorkbenchRegion::ActivityBar),
            workbench.region_bounds(WorkbenchRegion::PrimarySideBar),
            workbench.region_bounds(WorkbenchRegion::Editor),
            workbench.region_bounds(WorkbenchRegion::SecondarySideBar),
            workbench.region_bounds(WorkbenchRegion::Panel),
        ],
        regions_before_maximize
    );
}

#[test]
fn snapshot_restore_round_trips_layout_without_touching_children() {
    let mut workbench = workbench();
    let primary_id = workbench.primary_side_bar().id();
    workbench.set_primary_side(WorkbenchSide::Right);
    workbench.set_panel_position(WorkbenchPanelPosition::Right);
    workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
    workbench.set_centered_layout(true);
    let snapshot = workbench.snapshot();

    workbench.reset_layout();
    assert_ne!(workbench.layout_state(), &snapshot);
    workbench.restore(&snapshot);
    assert_eq!(workbench.layout_state(), &snapshot);
    assert_eq!(workbench.primary_side_bar().id(), primary_id);
}

#[test]
fn layout_snapshot_round_trips_through_application_owned_json() {
    let mut workbench = workbench();
    workbench.set_primary_side(WorkbenchSide::Right);
    workbench.set_panel_position(WorkbenchPanelPosition::Left);
    workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
    let snapshot = workbench.snapshot();

    let json = serde_json::to_string(&snapshot).unwrap();
    let restored: WorkbenchLayoutState = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, snapshot);
}

#[test]
fn theme_managed_style_tracks_light_theme_without_dark_chrome_residue() {
    let light = Theme::light();
    let mut workbench = workbench();
    workbench.apply_theme(&light);

    assert_eq!(workbench.style().background, light.palette.surface);
    assert_eq!(workbench.style().title_background, light.palette.surface);
    assert_eq!(workbench.style().activity_background, light.palette.surface);
    assert_eq!(workbench.style().status_background, light.palette.surface);
    assert_eq!(
        workbench.style().layout_control_hover_background,
        light.palette.elevated
    );
}

#[test]
fn style_patch_survives_theme_changes_while_unspecified_fields_inherit() {
    let custom_title = Color32::from_rgb(12, 34, 56);
    let mut workbench = workbench();
    workbench.apply_style_patch(WorkbenchStylePatch {
        title_background: Some(custom_title),
        splitter_size: Some(3.0),
        ..WorkbenchStylePatch::default()
    });
    let light = Theme::light();
    workbench.apply_theme(&light);

    assert_eq!(workbench.style().title_background, custom_title);
    assert_eq!(workbench.style().splitter_size, 3.0);
    assert_eq!(workbench.style().background, light.palette.surface);
    assert_eq!(workbench.style().muted_text, light.palette.muted);
}

#[test]
fn activity_selection_drives_primary_sidebar_without_domain_services() {
    let mut sidebar = SideBarHost::new();
    sidebar.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
    sidebar.add_page("search", "SEARCH", Box::new(Label::new("results")));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "explorer",
        "Explorer",
        ActivityIcon::glyph("E"),
    ));
    activity.add_item(ActivityItem::new(
        "search",
        "Search",
        ActivityIcon::glyph("S"),
    ));
    activity.set_active_key(Some("search"));
    activity.set_sidebar_visible(false);
    let mut workbench = Workbench::new(
        Box::new(sidebar),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(Label::new("panel")),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    workbench
        .activity_bar_mut()
        .unwrap()
        .as_any_mut()
        .downcast_mut::<ActivityBar>()
        .unwrap()
        .set_sidebar_visible(false);

    assert!(workbench.sync_layout_from_activity());
    assert!(!workbench.layout_state.primary_side_bar_visible);
    let sidebar = workbench
        .primary_side_bar()
        .as_any()
        .downcast_ref::<SideBarHost>()
        .unwrap();
    assert_eq!(sidebar.active_key(), Some("search"));
}

#[test]
fn panel_target_activity_controls_panel_without_changing_primary_sidebar() {
    let mut primary = SideBarHost::new();
    primary.add_page("structure", "STRUCTURE", Box::new(Label::new("structure")));
    let mut panel = SideBarHost::new();
    panel.add_page("project", "PROJECT", Box::new(Label::new("assets")));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "structure",
        "Structure",
        ActivityIcon::glyph("S"),
    ));
    activity.add_item(
        ActivityItem::new("project", "Project", ActivityIcon::glyph("P"))
            .with_target(ActivityTarget::Panel),
    );
    activity.set_active_key(Some("project"));
    activity.set_sidebar_visible(false);
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(panel),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    workbench
        .activity_bar_mut()
        .unwrap()
        .as_any_mut()
        .downcast_mut::<ActivityBar>()
        .unwrap()
        .set_sidebar_visible(false);

    assert!(workbench.sync_layout_from_activity());
    assert!(!workbench.layout_state.panel_visible);
    assert!(workbench.layout_state.primary_side_bar_visible);
    let panel = workbench
        .panel()
        .as_any()
        .downcast_ref::<SideBarHost>()
        .unwrap();
    assert_eq!(panel.active_key(), Some("project"));

    workbench
        .activity_bar_mut()
        .unwrap()
        .as_any_mut()
        .downcast_mut::<ActivityBar>()
        .unwrap()
        .set_sidebar_visible(true);
    assert!(workbench.sync_layout_from_activity());
    assert!(workbench.layout_state.panel_visible);
    assert!(workbench.layout_state.primary_side_bar_visible);
}

#[test]
fn maximizing_panel_reveals_its_host_and_selects_its_activity_item() {
    let mut primary = SideBarHost::new();
    primary.add_page("structure", "STRUCTURE", Box::new(Label::new("structure")));
    let mut panel = SideBarHost::new();
    panel.add_page("project", "PROJECT", Box::new(Label::new("assets")));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "structure",
        "Structure",
        ActivityIcon::glyph("S"),
    ));
    activity.add_item(
        ActivityItem::new("project", "Project", ActivityIcon::glyph("P"))
            .with_target(ActivityTarget::Panel),
    );
    activity.set_active_key(Some("structure"));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(Label::new("secondary")),
        Box::new(panel),
    );
    workbench.set_activity_bar(Some(Box::new(activity)));
    workbench.set_region_visible(WorkbenchRegion::Panel, false);

    workbench.set_panel_maximized(true);

    assert!(workbench.layout_state().panel_visible);
    assert!(workbench.layout_state().panel_maximized);
    assert!(
        workbench
            .panel()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap()
            .is_visible()
    );
    let activity = workbench
        .activity_bar()
        .unwrap()
        .as_any()
        .downcast_ref::<ActivityBar>()
        .unwrap();
    assert_eq!(activity.active_key(), Some("project"));
    assert!(activity.sidebar_visible());
}

fn splitter_event(kind: PointerEventKind, position: Vec2) -> PointerEvent {
    PointerEvent {
        kind,
        position,
        button: PointerButton::Primary,
        pressed: matches!(kind, PointerEventKind::Down | PointerEventKind::Move),
        modifiers: Default::default(),
    }
}

#[test]
fn dragging_primary_splitter_changes_state_and_emits_resize_action() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
    let splitter = workbench
        .splitters
        .iter()
        .find(|splitter| splitter.kind == SplitterKind::Primary)
        .unwrap()
        .visual;
    let start = (splitter.min + splitter.max) * 0.5;
    workbench.update_splitters(splitter_event(PointerEventKind::Down, start));
    let output = workbench.update_splitters(splitter_event(
        PointerEventKind::Move,
        start + Vec2::new(80.0, 0.0),
    ));

    assert_eq!(workbench.layout_state.primary_side_bar_size, 340.0);
    assert_eq!(output.actions[0].kind, UiActionKind::Resized);
    assert_eq!(output.cursor_icon, Some(CursorIcon::EwResize));
}

#[test]
fn dragging_a_splitter_past_the_snap_threshold_hides_its_region() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
    let splitter = workbench
        .splitters
        .iter()
        .find(|splitter| splitter.kind == SplitterKind::Primary)
        .unwrap()
        .visual;
    let start = (splitter.min + splitter.max) * 0.5;
    workbench.update_splitters(splitter_event(PointerEventKind::Down, start));
    let output = workbench.update_splitters(splitter_event(
        PointerEventKind::Move,
        start - Vec2::new(220.0, 0.0),
    ));

    assert!(!workbench.layout_state.primary_side_bar_visible);
    assert!(workbench.dragging_splitter.is_some());
    assert!(output.layout_requested);
    assert!(output.actions.iter().any(|action| {
        action.kind == UiActionKind::Resized
            && matches!(
                &action.value,
                UiActionValue::DockSize { size, .. } if *size == 0.0
            )
    }));
}

#[test]
fn collapsed_primary_splitter_can_be_dragged_back_out_from_the_activity_edge() {
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
    workbench.layout(Vec2::ZERO, Vec2::new(1400.0, 900.0));
    let splitter = workbench
        .splitters
        .iter()
        .find(|splitter| splitter.kind == SplitterKind::Primary)
        .copied()
        .unwrap();
    assert!(splitter.collapsed);
    let start = (splitter.hit.min + splitter.hit.max) * 0.5;
    workbench.update_splitters(splitter_event(PointerEventKind::Down, start));
    let moved = workbench.update_splitters(splitter_event(
        PointerEventKind::Move,
        start + Vec2::new(120.0, 0.0),
    ));
    workbench.update_splitters(splitter_event(
        PointerEventKind::Up,
        start + Vec2::new(120.0, 0.0),
    ));

    assert!(workbench.layout_state.primary_side_bar_visible);
    assert_eq!(
        workbench.layout_state.primary_side_bar_size,
        workbench.style.primary_min_size
    );
    assert!(moved.actions.iter().any(|action| {
        action.kind == UiActionKind::ViewChanged
            && action.value == UiActionValue::Text("primary-side-bar:true".to_owned())
    }));
}

#[test]
fn reopening_primary_rebuilds_its_content_in_the_same_pointer_frame() {
    let content = Label::new("primary content");
    let content_id = content.id();
    let mut primary = SideBarHost::new();
    primary.add_page("primary", "PRIMARY", Box::new(content));
    let mut workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(SideBarHost::new()),
        Box::new(SideBarHost::new()),
    );
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    workbench.set_region_visible(WorkbenchRegion::PrimarySideBar, false);
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    let collapsed = scene.update(size, UiInput::default());
    let start = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let splitter = workbench
                .splitters
                .iter()
                .find(|splitter| splitter.kind == SplitterKind::Primary)
                .unwrap();
            (splitter.hit.min + splitter.hit.max) * 0.5
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let opened = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: start + Vec2::new(140.0, 0.0),
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );

    let (host_visible, content_bounds) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (
                workbench
                    .side_bar_host(SideBarSlot::Primary)
                    .unwrap()
                    .is_visible(),
                scene
                    .with_widget(content_id, |content| content.bounds())
                    .unwrap(),
            )
        })
        .unwrap();
    assert!(host_visible);
    assert!(content_bounds.width() > 0.0);
    assert!(content_bounds.height() > 0.0);
    assert!(opened.mesh_changed);
    assert!(opened.mesh.vertices.len() > collapsed.mesh.vertices.len());
}

#[test]
fn primary_secondary_and_panel_remain_drop_targets_when_empty() {
    fn build() -> Workbench {
        let mut primary = SideBarHost::new();
        primary.add_page("primary", "PRIMARY", Box::new(Label::new("primary")));
        let mut secondary = SideBarHost::new();
        secondary.add_page("secondary", "SECONDARY", Box::new(Label::new("secondary")));
        let mut panel = SideBarHost::new();
        panel.add_page("panel", "PANEL", Box::new(Label::new("panel")));
        Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(secondary),
            Box::new(panel),
        )
    }

    for (source, target, key, region) in [
        (
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            "primary",
            WorkbenchRegion::PrimarySideBar,
        ),
        (
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
            "secondary",
            WorkbenchRegion::SecondarySideBar,
        ),
        (
            SideBarSlot::Panel,
            SideBarSlot::Secondary,
            "panel",
            WorkbenchRegion::Panel,
        ),
    ] {
        let mut workbench = build();
        assert!(workbench.move_side_bar_page(source, target, key, usize::MAX));
        workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
        let host = workbench.side_bar_host(source).unwrap();
        assert!(host.pages().is_empty());
        assert!(host.is_visible());
        let bounds = workbench.region_bounds(region);
        assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
        let drop = workbench
            .side_bar_drop_target_at((bounds.min + bounds.max) * 0.5)
            .unwrap();
        assert_eq!(drop.target, source);
        assert!(matches!(
            drop.mode,
            SideBarPageDropMode::Insert { index: 0 }
        ));
        assert!(workbench.move_side_bar_page(target, source, key, 0));
        assert!(
            workbench
                .side_bar_host(source)
                .unwrap()
                .pages()
                .iter()
                .any(|page| page.key == key)
        );
    }
}

#[test]
fn splitter_hover_clears_when_pointer_moves_into_child_content() {
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench());
    scene.update(size, UiInput::default());
    let splitter_center = {
        let workbench = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
        let splitter = workbench
            .splitters
            .iter()
            .find(|splitter| splitter.kind == SplitterKind::Primary)
            .unwrap();
        (splitter.hit.min + splitter.hit.max) * 0.5
    };

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter_center,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Workbench>()
            .unwrap()
            .hovered_splitter
            .is_some()
    );

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(size.x * 0.5, size.y * 0.5),
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        scene
            .root()
            .as_any()
            .downcast_ref::<Workbench>()
            .unwrap()
            .hovered_splitter
            .is_none()
    );
}

#[test]
fn title_layout_controls_toggle_primary_panel_and_secondary_regions() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let controls = workbench.title_bar.control_bounds();
    assert_eq!(controls[0].min.x, 11.0);
    assert!(controls[1].min.x > 1100.0);
    assert!(controls[2].min.x > controls[1].max.x);
    let center = (workbench.title_bar.control_bounds()[0].min
        + workbench.title_bar.control_bounds()[0].max)
        * 0.5;
    workbench.update_layout_controls(EventState {
        pointer: Some(PointerState {
            position: center,
            pressed: true,
            released: false,
        }),
        ..EventState::default()
    });
    let output = workbench.update_layout_controls(EventState {
        pointer: Some(PointerState {
            position: center,
            pressed: false,
            released: true,
        }),
        ..EventState::default()
    });

    assert!(!workbench.layout_state.primary_side_bar_visible);
    assert_eq!(output.actions[0].kind, UiActionKind::ViewChanged);
    assert!(output.layout_requested);
}

#[test]
fn exclusive_title_controls_request_auxiliary_toggles_without_changing_author_layout() {
    let mut workbench = workbench();
    workbench.set_exclusive_body(Some(Box::new(Label::new("Exclusive body"))));
    let author_layout = workbench.snapshot();
    workbench.set_exclusive_layout_controls(Some([false, false]));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());

    let controls = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            *workbench.title_bar.control_bounds()
        })
        .unwrap();
    assert_eq!(controls[0].width(), 0.0);
    assert!(controls[2].min.x > controls[1].max.x);
    for (bounds, action) in [
        (controls[1], "exclusive-panel"),
        (controls[2], "exclusive-secondary-side-bar"),
    ] {
        let position = (bounds.min + bounds.max) * 0.5;
        let input = |pressed: bool| UiInput {
            pointer: Some(PointerState {
                position,
                pressed,
                released: !pressed,
            }),
            pointer_pressed: pressed,
            ..UiInput::default()
        };
        assert!(scene.update(size, input(true)).actions.is_empty());
        let output = scene.update(size, input(false));
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].source, id);
        assert_eq!(output.actions[0].kind, UiActionKind::ViewChanged);
        assert_eq!(output.actions[0].value, UiActionValue::Text(action.into()));
        scene
            .with_widget(id, |widget| {
                let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
                assert_eq!(workbench.snapshot(), author_layout);
                assert!(workbench.splitters.is_empty());
            })
            .unwrap();
    }
}

#[test]
fn expanded_layout_control_uses_a_solid_codex_style_divider() {
    let bounds = rect_xywh(0.0, 0.0, 18.0, 18.0);

    for edge in [
        WorkbenchBarEdge::Left,
        WorkbenchBarEdge::Bottom,
        WorkbenchBarEdge::Right,
    ] {
        let geometry = layout_control_icon_geometry(bounds, edge, true);
        assert!(geometry.collapsed_indicator.is_none());
        let segment = geometry.divider;
        match edge {
            WorkbenchBarEdge::Left => {
                assert_eq!(segment, [Vec2::new(6.0, 0.0), Vec2::new(6.0, 18.0)]);
            }
            WorkbenchBarEdge::Bottom => {
                assert_eq!(segment, [Vec2::new(0.0, 12.0), Vec2::new(18.0, 12.0)]);
            }
            WorkbenchBarEdge::Right => {
                assert_eq!(segment, [Vec2::new(12.0, 0.0), Vec2::new(12.0, 18.0)]);
            }
        }
    }
}

#[test]
fn collapsed_layout_control_uses_a_short_solid_edge_indicator() {
    let bounds = rect_xywh(0.0, 0.0, 18.0, 18.0);

    let bottom = layout_control_icon_geometry(bounds, WorkbenchBarEdge::Bottom, false)
        .collapsed_indicator
        .expect("collapsed bottom panel should have an indicator");
    assert_eq!((bottom.min + bottom.max) * 0.5, Vec2::new(9.0, 12.0));
    assert_eq!(bottom.width(), 9.0);
    assert_eq!(bottom.height(), 2.0);

    let right = layout_control_icon_geometry(bounds, WorkbenchBarEdge::Right, false)
        .collapsed_indicator
        .expect("collapsed right side bar should have an indicator");
    assert_eq!((right.min + right.max) * 0.5, Vec2::new(12.0, 9.0));
    assert_eq!(right.width(), 2.0);
    assert_eq!(right.height(), 9.0);
}

#[test]
fn title_bar_drag_region_excludes_command_center_and_layout_controls() {
    let mut workbench = workbench();
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

    assert!(workbench.is_title_bar_drag_region(Vec2::new(120.0, 17.0)));
    assert!(!workbench.is_title_bar_drag_region(
        (workbench.title_bar.command_bounds().min + workbench.title_bar.command_bounds().max) * 0.5
    ));
    for bounds in workbench.title_bar.control_bounds() {
        let center = (bounds.min + bounds.max) * 0.5;
        assert!(workbench.is_title_bar_interactive_region(center));
        assert!(!workbench.is_title_bar_drag_region(center));
    }
}

#[test]
fn title_bar_menu_is_left_aligned_and_excluded_from_window_dragging() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件")
            .with_children([MenuEntry::item("file.open", "打开")]),
    ))
    .unwrap();
    let mut workbench = workbench();
    workbench.chrome_mut().application_name = "A deliberately long hidden name".into();
    workbench.set_title_bar_menu(Some(Box::new(menu)));
    workbench.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

    let bounds = workbench.title_bar_menu().unwrap().bounds();
    assert_eq!(
        bounds.min.x,
        workbench.title_bar.control_bounds()[0].max.x + 8.0
    );
    assert!(bounds.min.x < workbench.title_bar.command_bounds().min.x);
    assert!(bounds.max.x <= workbench.title_bar.command_bounds().min.x);
    assert!(!workbench.is_title_bar_drag_region((bounds.min + bounds.max) * 0.5));
}

#[test]
fn scene_routes_title_layout_control_click_to_workbench_action() {
    let workbench = workbench();
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let position = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (workbench.title_bar.control_bounds()[0].min
                + workbench.title_bar.control_bounds()[0].max)
                * 0.5
        })
        .unwrap();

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
    let frame = scene.update(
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
        frame.actions.len(),
        1,
        "control click must not reach another command"
    );
    assert!(frame.actions.iter().any(|action| {
        action.source == id
            && action.kind == UiActionKind::ViewChanged
            && action.value == UiActionValue::Text("primary-side-bar:false".to_owned())
    }));
    assert_eq!(
        scene.with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .layout_state()
                .primary_side_bar_visible
        }),
        Some(false)
    );
}

#[test]
fn scene_right_layout_controls_emit_only_their_own_actions() {
    let mut workbench = workbench();
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件")
            .with_children([MenuEntry::item("file.open", "打开")]),
    ))
    .unwrap();
    workbench.set_title_bar_menu(Some(Box::new(menu)));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let positions = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            [1, 2].map(|index| {
                let bounds = workbench.title_bar.control_bounds()[index];
                let position = (bounds.min + bounds.max) * 0.5;
                assert!(!workbench.is_title_bar_drag_region(position));
                position
            })
        })
        .unwrap();

    for (position, expected) in positions
        .into_iter()
        .zip(["panel:false", "secondary-side-bar:false"])
    {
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
        let frame = scene.update(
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
        assert_eq!(frame.actions.len(), 1);
        assert_eq!(frame.actions[0].source, id);
        assert_eq!(frame.actions[0].kind, UiActionKind::ViewChanged);
        assert_eq!(frame.actions[0].value, UiActionValue::Text(expected.into()));
    }
}

#[test]
fn scene_clears_layout_control_hover_when_pointer_enters_title_menu() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件")
            .with_children([MenuEntry::item("file.open", "打开")]),
    ))
    .unwrap();
    let mut workbench = workbench();
    workbench.set_title_bar_menu(Some(Box::new(menu)));
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let (right, menu) = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let bounds = workbench.title_bar.control_bounds()[2];
            let menu = workbench.title_bar_menu().unwrap().bounds();
            ((bounds.min + bounds.max) * 0.5, (menu.min + menu.max) * 0.5)
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: right,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(
        scene.with_widget(id, |widget| widget
            .as_any()
            .downcast_ref::<Workbench>()
            .unwrap()
            .title_bar
            .has_hovered_control()),
        Some(true)
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: menu,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(
        scene.with_widget(id, |widget| widget
            .as_any()
            .downcast_ref::<Workbench>()
            .unwrap()
            .title_bar
            .has_hovered_control()),
        Some(false)
    );
}

#[test]
fn narrow_windows_preserve_editor_before_requested_side_sizes() {
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    workbench.set_region_visible(WorkbenchRegion::Panel, false);
    workbench.layout(Vec2::ZERO, Vec2::new(760.0, 600.0));

    assert!(workbench.region_bounds(WorkbenchRegion::Editor).width() >= 320.0);
}

#[test]
fn exclusive_body_suspends_layout_paint_and_active_tree_but_preserves_editor_identity() {
    use std::{cell::Cell, rc::Rc};
    struct Probe {
        label: Label,
        bounds: Rect,
        layouts: Rc<Cell<usize>>,
        paints: Rc<Cell<usize>>,
    }
    impl Widget for Probe {
        fn id(&self) -> WidgetId {
            self.label.id()
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn preferred_size(&self) -> Vec2 {
            self.label.preferred_size()
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.layouts.set(self.layouts.get() + 1);
            self.bounds = Rect::from_min_max(origin, origin + size);
            self.label.layout(origin, size);
        }
        fn render(&self, renderer: &mut Renderer) {
            self.paints.set(self.paints.get() + 1);
            self.label.render(renderer);
        }
        fn mark_clean(&mut self) {
            self.label.mark_clean();
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> eui::WidgetInvalidation {
            if self.label.is_dirty() {
                eui::WidgetInvalidation::Layout
            } else {
                eui::WidgetInvalidation::Clean
            }
        }
    }
    let layouts = Rc::new(Cell::new(0));
    let paints = Rc::new(Cell::new(0));
    let probe = || {
        Box::new(Probe {
            label: Label::new("covered"),
            bounds: zero_rect(),
            layouts: layouts.clone(),
            paints: paints.clone(),
        }) as WidgetRef
    };
    let mut workbench = Workbench::new(probe(), probe(), probe(), probe());
    let size = Vec2::new(1200., 800.);
    workbench.layout(Vec2::ZERO, size);
    let before = workbench.layout_state().clone();
    let editor_id = workbench.editor.id();
    let editor_bounds = workbench.editor.bounds();
    let body = Probe {
        label: Label::new("running"),
        bounds: zero_rect(),
        layouts: Rc::new(Cell::new(0)),
        paints: Rc::new(Cell::new(0)),
    };
    let body_id = body.id();
    workbench.set_exclusive_body(Some(Box::new(body)));
    layouts.set(0);
    paints.set(0);
    workbench.layout(Vec2::ZERO, Vec2::new(1300., 900.));
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    assert_eq!(
        layouts.get(),
        0,
        "covered widgets must not be laid out even on resize"
    );
    assert_eq!(paints.get(), 0, "covered widgets must not be painted");
    assert_eq!(
        workbench.editor.bounds(),
        editor_bounds,
        "old geometry is retained, not visibility"
    );
    let mut active = Vec::new();
    workbench.visit_children(&mut |child| active.push(child.id()));
    assert_eq!(active, vec![workbench.title_bar.id(), body_id]);
    let mut all = Vec::new();
    workbench.visit_all_children(&mut |child| all.push(child.id()));
    assert!(all.contains(&editor_id));
    assert!(all.contains(&body_id));
    assert_eq!(
        workbench.exclusive_body.as_ref().unwrap().bounds().max,
        Vec2::new(1300., 900.)
    );
    assert_eq!(
        workbench.exclusive_body.as_ref().unwrap().bounds().min.y,
        workbench.title_bar.bounds().max.y
    );
    assert_eq!(workbench.set_exclusive_body(None).unwrap().id(), body_id);
    workbench.layout(Vec2::ZERO, size);
    assert_eq!(workbench.editor.id(), editor_id);
    assert_eq!(workbench.editor.bounds(), editor_bounds);
    assert_eq!(workbench.layout_state(), &before);
    assert_eq!(layouts.get(), 4);
}

#[test]
fn exclusive_body_keeps_title_above_maximized_panel_and_restores_maximization() {
    let mut workbench = workbench();
    workbench.set_panel_maximized(true);
    workbench.layout(Vec2::ZERO, Vec2::new(1200., 800.));
    assert_eq!(workbench.title_bar.bounds().height(), 0.);
    workbench.set_exclusive_body(Some(Box::new(Label::new("running"))));
    workbench.layout(Vec2::ZERO, Vec2::new(1200., 800.));
    assert_eq!(workbench.title_bar.bounds().height(), 35.);
    assert!(workbench.layout_state().panel_maximized);
    workbench.set_exclusive_body(None);
    workbench.layout(Vec2::ZERO, Vec2::new(1200., 800.));
    assert_eq!(workbench.title_bar.bounds().height(), 0.);
    assert!(workbench.layout_state().panel_maximized);
}

#[test]
fn exclusive_auxiliary_area_is_the_only_live_attachment_and_restores_original_dock() {
    use std::{cell::Cell, rc::Rc};
    struct Probe {
        id: WidgetId,
        bounds: Rect,
        color: Color32,
        layouts: Rc<Cell<usize>>,
        paints: Rc<Cell<usize>>,
    }
    impl Widget for Probe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn mark_clean(&mut self) {}
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(100., 100.)
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn layout(&mut self, origin: Vec2, size: Vec2) {
            self.layouts.set(self.layouts.get() + 1);
            self.bounds = Rect::from_min_max(origin, origin + size);
        }
        fn render(&self, renderer: &mut Renderer) {
            self.paints.set(self.paints.get() + 1);
            renderer.draw_rect(self.bounds, Some(self.color), None);
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> eui::WidgetInvalidation {
            if false {
                eui::WidgetInvalidation::Layout
            } else {
                eui::WidgetInvalidation::Clean
            }
        }
    }
    let authors: Vec<_> = (0..4)
        .map(|_| (Rc::new(Cell::new(0)), Rc::new(Cell::new(0))))
        .collect();
    let probe = |index: usize| {
        Box::new(Probe {
            id: WidgetId::new_v4(),
            bounds: zero_rect(),
            color: Color32::from_rgb(0, 240, 0),
            layouts: authors[index].0.clone(),
            paints: authors[index].1.clone(),
        }) as WidgetRef
    };
    let mut workbench = Workbench::new(probe(0), probe(1), probe(2), probe(3));
    let mut style = workbench.style;
    style.title_background = Color32::from_rgb(0, 0, 240);
    workbench = workbench.with_style(style);
    let size = Vec2::new(1200., 800.);
    workbench.layout(Vec2::ZERO, size);
    let before = workbench.layout_state().clone();
    let editor_id = workbench.editor.id();
    let editor_bounds = workbench.editor.bounds();
    let panel_id = workbench.panel.id();
    let runtime = Probe {
        id: WidgetId::new_v4(),
        bounds: zero_rect(),
        color: Color32::from_rgb(240, 0, 0),
        layouts: Rc::new(Cell::new(0)),
        paints: Rc::new(Cell::new(0)),
    };
    let runtime_id = runtime.id();
    workbench.set_exclusive_body(Some(Box::new(runtime)));
    assert_eq!(workbench.exclusive_auxiliary_region(), None);
    assert!(!workbench.set_exclusive_auxiliary_region(Some(WorkbenchRegion::Editor)));
    assert!(workbench.set_exclusive_auxiliary_region(Some(WorkbenchRegion::Panel)));
    assert_eq!(workbench.invalidation(), WidgetInvalidation::Layout);
    for (layout, paint) in &authors {
        layout.set(0);
        paint.set(0);
    }
    workbench.layout(Vec2::ZERO, size);
    let runtime_bounds = workbench.exclusive_body.as_ref().unwrap().bounds();
    let auxiliary_bounds = workbench.region_bounds(WorkbenchRegion::Panel);
    assert_eq!(auxiliary_bounds.height(), before.panel_size);
    assert!(runtime_bounds.max.y < auxiliary_bounds.min.y);
    assert_eq!(runtime_bounds.min.y, workbench.title_bar.bounds().max.y);
    let mut active = Vec::new();
    workbench.visit_children(&mut |widget| active.push(widget.id()));
    assert_eq!(active, [workbench.title_bar.id(), runtime_id, panel_id]);
    let mut mutable = Vec::new();
    workbench.visit_children_mut(&mut |widget| mutable.push(widget.id()));
    assert_eq!(mutable, active);
    assert_eq!(
        authors
            .iter()
            .map(|counters| counters.0.get())
            .collect::<Vec<_>>(),
        [0, 0, 0, 1]
    );
    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    workbench.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert_eq!(
        authors
            .iter()
            .map(|counters| counters.1.get())
            .collect::<Vec<_>>(),
        [0, 0, 0, 1]
    );
    let runtime_vertex = mesh
        .vertices
        .iter()
        .rposition(|vertex| vertex.color == Color32::from_rgb(240, 0, 0))
        .unwrap();
    let title_vertex = mesh
        .vertices
        .iter()
        .rposition(|vertex| vertex.color == Color32::from_rgb(0, 0, 240))
        .unwrap();
    assert!(
        title_vertex > runtime_vertex,
        "runtime paint cannot cover the title-bar controls"
    );
    workbench.set_region_visible(WorkbenchRegion::Panel, false);
    workbench.layout(Vec2::ZERO, size);
    active.clear();
    workbench.visit_children(&mut |widget| active.push(widget.id()));
    assert_eq!(active, [workbench.title_bar.id(), runtime_id]);
    assert_eq!(workbench.region_bounds(WorkbenchRegion::Panel).height(), 0.);
    assert_eq!(
        workbench.exclusive_body.as_ref().unwrap().bounds().max,
        size
    );
    workbench.set_region_visible(WorkbenchRegion::Panel, true);
    workbench.layout(Vec2::ZERO, size);
    assert_eq!(
        workbench.region_bounds(WorkbenchRegion::Panel),
        auxiliary_bounds
    );
    workbench.set_exclusive_body(None);
    assert_eq!(workbench.exclusive_auxiliary_region(), None);
    workbench.layout(Vec2::ZERO, size);
    assert_eq!(workbench.editor.id(), editor_id);
    assert_eq!(workbench.editor.bounds(), editor_bounds);
    assert_eq!(workbench.layout_state(), &before);
}

#[test]
fn exclusive_auxiliary_respects_side_and_panel_placement_without_using_maximized_state() {
    for region in [
        WorkbenchRegion::Panel,
        WorkbenchRegion::PrimarySideBar,
        WorkbenchRegion::SecondarySideBar,
    ] {
        for panel in [
            WorkbenchPanelPosition::Bottom,
            WorkbenchPanelPosition::Left,
            WorkbenchPanelPosition::Right,
        ] {
            for side in [WorkbenchSide::Left, WorkbenchSide::Right] {
                let mut workbench = workbench();
                workbench.set_region_visible(region, true);
                workbench.set_panel_position(panel);
                workbench.set_primary_side(side);
                workbench.set_panel_maximized(true);
                let size = Vec2::new(1200., 800.);
                workbench.layout(Vec2::ZERO, size);
                let before = workbench.layout_state().clone();
                workbench.set_exclusive_body(Some(Box::new(Label::new("running"))));
                workbench.set_exclusive_auxiliary_region(Some(region));
                workbench.layout(Vec2::ZERO, size);
                assert_eq!(
                    workbench.title_bar.bounds().height(),
                    workbench.style.title_bar_height
                );
                let run = workbench.exclusive_body.as_ref().unwrap().bounds();
                let auxiliary = workbench.region_bounds(region);
                assert!(
                    run.width() > 0.
                        && run.height() > 0.
                        && auxiliary.width() > 0.
                        && auxiliary.height() > 0.
                );
                let placement = match region {
                    WorkbenchRegion::Panel => panel,
                    WorkbenchRegion::PrimarySideBar => {
                        if side == WorkbenchSide::Left {
                            WorkbenchPanelPosition::Left
                        } else {
                            WorkbenchPanelPosition::Right
                        }
                    }
                    _ => {
                        if side == WorkbenchSide::Left {
                            WorkbenchPanelPosition::Right
                        } else {
                            WorkbenchPanelPosition::Left
                        }
                    }
                };
                match placement {
                    WorkbenchPanelPosition::Bottom => assert!(run.max.y < auxiliary.min.y),
                    WorkbenchPanelPosition::Left => assert!(auxiliary.max.x < run.min.x),
                    WorkbenchPanelPosition::Right => assert!(run.max.x < auxiliary.min.x),
                }
                assert_eq!(workbench.layout_state(), &before);
                workbench.set_exclusive_body(None);
                workbench.layout(Vec2::ZERO, size);
                assert_eq!(workbench.title_bar.bounds().height(), 0.);
                assert_eq!(workbench.layout_state(), &before);
            }
        }
    }
}

#[test]
fn status_text_updates_only_paint_and_same_text_reuses_the_mesh() {
    let workbench = workbench();
    let id = workbench.id();
    let mut scene = UiScene::new(workbench);
    let size = Vec2::new(1200., 800.);
    let initial = scene.update(size, UiInput::default());
    for text in [
        "Preview ready",
        "A substantially longer background resource status",
    ] {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            assert!(
                widget
                    .as_any_mut()
                    .downcast_mut::<Workbench>()
                    .unwrap()
                    .set_status_left(text)
            );
        });
        let changed = scene.update(size, UiInput::default());
        assert_eq!(changed.timings.layout_passes, 0);
        assert!(!changed.timings.base_mesh_reused);
        assert!(changed.mesh.glyphs.len() > initial.mesh.glyphs.len());
        scene.with_widget_mut_preserving_structure(id, |widget| {
            assert!(
                !widget
                    .as_any_mut()
                    .downcast_mut::<Workbench>()
                    .unwrap()
                    .set_status_left(text)
            );
        });
        let repeated = scene.update(size, UiInput::default());
        assert_eq!(repeated.timings.layout_passes, 0);
        assert!(repeated.timings.base_mesh_reused);
        assert_eq!(changed.mesh.glyphs, repeated.mesh.glyphs);
    }
}

#[test]
fn center_status_can_change_and_disappear_without_a_layout_pass() {
    let workbench = workbench();
    let id = workbench.bottom_bar().id();
    let size = Vec2::new(1200., 800.);
    let mut scene = UiScene::new(workbench);
    let initial = scene.update(size, UiInput::default());
    for (text, changed) in [
        ("FPS 60", true),
        ("FPS 60", false),
        ("FPS 30", true),
        ("", true),
    ] {
        scene.with_widget_mut_preserving_structure(id, |w| {
            assert_eq!(
                w.as_any_mut()
                    .downcast_mut::<crate::WorkbenchBottomBar>()
                    .unwrap()
                    .set_center_text(text.to_owned()),
                changed
            );
        });
        let frame = scene.update(size, UiInput::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert_eq!(frame.timings.base_mesh_reused, !changed);
        if text.is_empty() {
            assert_eq!(frame.mesh.glyphs, initial.mesh.glyphs);
        } else {
            assert!(frame.mesh.glyphs.len() > initial.mesh.glyphs.len());
        }
    }
}

#[test]
fn bounded_inspector_ancestor_slots_preserve_active_workbench_and_sidebar_structure() {
    use eui::{Button, UiRuntime, VBox, Widget};
    let mut rows = VBox::new();
    let root = rows.id();
    let button = rows.push(Button::new("Confirm"));
    let mut sidebar = crate::SideBarHost::new();
    assert!(sidebar.add_page("blueprint", "Blueprint", Box::new(rows)));
    assert!(sidebar.set_active_key("blueprint"));
    let canvas = Label::new("canvas");
    let canvas_id = canvas.id();
    let mut grid = crate::WorkbenchViewGrid::new();
    assert!(grid.add_group("main"));
    assert!(grid.add_view(
        "main",
        crate::WorkbenchView::new("document", "Document", Box::new(canvas))
    ));
    let shell = Workbench::new(
        Box::new(Label::new("primary")),
        Box::new(grid),
        Box::new(sidebar),
        Box::new(Label::new("panel")),
    );
    let shell_id = shell.id();
    let mut runtime = UiRuntime::new(UiScene::new(shell));
    runtime.update(Vec2::new(1200., 800.));
    assert_eq!(
        runtime
            .scene()
            .with_widget_bounded(canvas_id, Default::default(), |widget| widget.id())
            .unwrap(),
        canvas_id
    );
    let snapshot = runtime
        .scene()
        .semantics_subtree_bounded(root, Default::default())
        .unwrap();
    assert!(snapshot.nodes.iter().any(|node| node.id == button));
    assert!(snapshot.nodes.iter().all(|node| node.id != shell_id));
    for mode in 0..3 {
        runtime.scene_mut().with_widget_mut(shell_id, |widget| {
            let shell = widget.as_any_mut().downcast_mut::<Workbench>().unwrap();
            shell.set_editor_maximized(mode == 1);
            shell.set_exclusive_body(
                (mode == 2).then(|| Box::new(Label::new("run")) as eui::WidgetRef),
            );
            let mut expected = Vec::new();
            shell.visit_children(&mut |child| expected.push(child.id()));
            let count = shell.bounded_semantics_child_count().unwrap();
            let actual: Vec<_> = (0..count)
                .map(|index| shell.bounded_semantics_child(index).unwrap().id())
                .collect();
            assert_eq!(actual, expected);
            for (index, id) in actual.into_iter().enumerate() {
                assert_eq!(shell.bounded_semantics_child_mut(index).unwrap().id(), id);
            }
            assert!(shell.bounded_semantics_child(count).is_none());
        });
        runtime.update(Vec2::new(1200., 800.));
        if mode != 0 {
            assert!(
                runtime
                    .scene()
                    .semantics_subtree_bounded(root, Default::default())
                    .is_err()
            );
        }
    }
}

#[test]
fn independent_output_panel_survives_real_input_and_project_activity_reselects_then_toggles() {
    fn pointer(
        scene: &mut UiScene,
        size: Vec2,
        position: Vec2,
        down: bool,
        up: bool,
    ) -> eui::UiFrame {
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: down,
                    released: up,
                }),
                pointer_pressed: down,
                ..UiInput::default()
            },
        )
    }
    fn click(scene: &mut UiScene, size: Vec2, point: Vec2) -> eui::UiFrame {
        pointer(scene, size, point, true, false);
        pointer(scene, size, point, false, true)
    }
    fn panel_state(scene: &UiScene, root: WidgetId) -> (String, bool) {
        scene
            .with_widget(root, |widget| {
                let w = widget.as_any().downcast_ref::<Workbench>().unwrap();
                (
                    w.panel()
                        .as_any()
                        .downcast_ref::<SideBarHost>()
                        .unwrap()
                        .active_key()
                        .unwrap()
                        .to_owned(),
                    w.layout_state().panel_visible,
                )
            })
            .unwrap()
    }
    let document = eui::Button::new("Documents");
    let document_id = document.id();
    let mut log = crate::LogView::new();
    log.set_rows((1..=9).map(|n| {
        crate::LogEntry::new(
            n,
            crate::LogKind::Info,
            format!("console original line {n}: 7"),
        )
    }));
    log.set_follow_tail(false);
    let log_id = log.id();
    let mut panel = SideBarHost::new();
    let panel_id = panel.id();
    panel.add_page("project", "PROJECT", Box::new(document));
    panel.add_page("run-output", "OUTPUT", Box::new(log));
    assert!(panel.set_active_key("project"));
    let mut primary = SideBarHost::new();
    primary.add_page("structure", "STRUCTURE", Box::new(Label::new("author")));
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "structure",
        "Structure",
        ActivityIcon::glyph("S"),
    ));
    activity.add_item(
        ActivityItem::new("project", "Project", ActivityIcon::glyph("P"))
            .with_target(ActivityTarget::Panel),
    );
    activity.set_active_key(Some("project"));
    let editor = Label::new("editor background");
    let editor_id = editor.id();
    let mut w = Workbench::new(
        Box::new(primary),
        Box::new(editor),
        Box::new(Label::new("secondary")),
        Box::new(panel),
    );
    w.set_activity_bar(Some(Box::new(activity)));
    let root = w.id();
    let size = Vec2::new(1710.0, 896.0);
    let mut scene = UiScene::new(w);
    scene.update(size, UiInput::default());
    assert_eq!(panel_state(&scene, root), ("project".into(), true));

    // Same programmatic operation as View -> Output; Output has no ActivityItem.
    scene.with_widget_mut(panel_id, |widget| {
        assert!(
            widget
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .unwrap()
                .set_active_key("run-output")
        );
    });
    scene.update(size, UiInput::default());
    let background = scene
        .with_widget(editor_id, |widget| {
            let bounds = widget.bounds();
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    // The editor Label does not consume the event. Its real Bubble reaches Workbench.
    pointer(&mut scene, size, background, false, false);
    assert_eq!(
        panel_state(&scene, root),
        ("run-output".into(), true),
        "an unrelated background Bubble must preserve the independent Output page"
    );
    let point = scene
        .with_widget(log_id, |widget| {
            let log = widget.as_any().downcast_ref::<crate::LogView>().unwrap();
            log.bounds().min
                + Vec2::new(
                    log.style().message_offset + 10.0,
                    log.style().content_padding + log.style().row_height * 0.5,
                )
        })
        .unwrap();
    pointer(&mut scene, size, point, false, false);
    assert_eq!(panel_state(&scene, root), ("run-output".into(), true));
    let clicked = click(&mut scene, size, point);
    assert!(!clicked.actions.iter().any(|a| a.source == document_id));
    assert_eq!(panel_state(&scene, root), ("run-output".into(), true));
    let selected = scene
        .with_widget(log_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<crate::LogView>()
                .unwrap()
                .selected_original_text(4096)
        })
        .unwrap();
    assert!(selected.is_some_and(|text| text.contains("console original line")));
    scene.request_focus_next(); // Tab traverses the active tree, not the hidden Project page.
    scene.update(size, UiInput::default());
    assert_eq!(panel_state(&scene, root), ("run-output".into(), true));

    let project_activity = scene
        .with_widget(root, |widget| {
            let bar = widget
                .as_any()
                .downcast_ref::<Workbench>()
                .unwrap()
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            let r = bar.item_bounds_for_key("project").unwrap();
            (r.min + r.max) * 0.5
        })
        .unwrap();
    let selected_project = click(&mut scene, size, project_activity);
    assert_eq!(panel_state(&scene, root), ("project".into(), true));
    assert!(
        selected_project
            .actions
            .iter()
            .any(|a| a.kind == UiActionKind::SelectionChanged)
    );
    click(&mut scene, size, project_activity);
    assert_eq!(panel_state(&scene, root), ("project".into(), false));
    click(&mut scene, size, project_activity);
    assert_eq!(panel_state(&scene, root), ("project".into(), true));

    // A real panel tab selection is independent too, even with Project highlighted.
    let output_tab = scene
        .with_widget(panel_id, |widget| {
            let tabs = widget
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap()
                .tabs();
            let page = tabs
                .pages()
                .iter()
                .find(|p| p.key() == Some("run-output"))
                .unwrap();
            let r = tabs.tab_bounds(page.id()).unwrap();
            (r.min + r.max) * 0.5
        })
        .unwrap();
    click(&mut scene, size, output_tab);
    pointer(&mut scene, size, point, false, false);
    assert_eq!(panel_state(&scene, root), ("run-output".into(), true));

    // Existing programmatic ActivityBar choices still synchronize on the next input.
    scene.with_widget_mut(root, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .activity_bar_mut()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<ActivityBar>()
            .unwrap()
            .set_active_key(Some("structure"));
    });
    pointer(&mut scene, size, point, false, false);
    scene
        .with_widget(root, |widget| {
            let w = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert_eq!(
                w.primary_side_bar()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .active_key(),
                Some("structure")
            );
            assert!(w.layout_state().primary_side_bar_visible);
            assert_eq!(
                w.panel()
                    .as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .active_key(),
                Some("run-output")
            );
        })
        .unwrap();
}

#[test]
fn activity_initial_and_programmatic_choices_propagate_before_visibility_acknowledges_them() {
    for target in [ActivityTarget::PrimarySideBar, ActivityTarget::Panel] {
        let mut primary = SideBarHost::new();
        primary.add_page("first", "FIRST", Box::new(Label::new("first")));
        primary.add_page("second", "SECOND", Box::new(Label::new("second")));
        let mut panel = SideBarHost::new();
        panel.add_page("first", "FIRST", Box::new(Label::new("first")));
        panel.add_page("second", "SECOND", Box::new(Label::new("second")));
        let mut activity = ActivityBar::new();
        for key in ["first", "second"] {
            activity.add_item(
                ActivityItem::new(key, key, ActivityIcon::glyph("A")).with_target(target),
            );
        }
        activity.set_active_key(Some("second"));
        let mut w = Workbench::new(
            Box::new(primary),
            Box::new(Label::new("editor")),
            Box::new(Label::new("secondary")),
            Box::new(panel),
        );
        w.set_activity_bar(Some(Box::new(activity)));
        let root = w.id();
        let size = Vec2::new(1200.0, 800.0);
        let mut scene = UiScene::new(w);
        scene.update(size, UiInput::default());
        let point = scene
            .with_widget(root, |widget| {
                let r = widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .region_bounds(WorkbenchRegion::Editor);
                (r.min + r.max) * 0.5
            })
            .unwrap();
        let move_input = UiInput {
            pointer: Some(PointerState {
                position: point,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        };
        scene.update(size, move_input.clone());
        let selected = |scene: &UiScene| {
            scene
                .with_widget(root, |widget| {
                    let w = widget.as_any().downcast_ref::<Workbench>().unwrap();
                    let host = match target {
                        ActivityTarget::PrimarySideBar => w.primary_side_bar(),
                        ActivityTarget::Panel => w.panel(),
                    };
                    host.as_any()
                        .downcast_ref::<SideBarHost>()
                        .unwrap()
                        .active_key()
                        .unwrap()
                        .to_owned()
                })
                .unwrap()
        };
        assert_eq!(selected(&scene), "second");
        scene.with_widget_mut(root, |widget| {
            let w = widget.as_any_mut().downcast_mut::<Workbench>().unwrap();
            w.activity_bar_mut()
                .unwrap()
                .as_any_mut()
                .downcast_mut::<ActivityBar>()
                .unwrap()
                .set_active_key(Some("first"));
            let other = match target {
                ActivityTarget::PrimarySideBar => WorkbenchRegion::Panel,
                ActivityTarget::Panel => WorkbenchRegion::PrimarySideBar,
            };
            w.set_region_visible(other, false);
        });
        scene.update(size, move_input);
        assert_eq!(selected(&scene), "first");
    }
}

#[test]
fn workbench_splitters_capture_large_moves_and_apply_the_release_point() {
    let window = Vec2::new(1400.0, 900.0);
    for (kind, step) in [
        (SplitterKind::Primary, Vec2::new(70.0, -95.0)),
        (SplitterKind::Secondary, Vec2::new(-70.0, 95.0)),
        (SplitterKind::Panel, Vec2::new(110.0, -50.0)),
    ] {
        let mut scene = UiScene::new(workbench());
        scene.update(window, UiInput::default());
        let root = |scene: &UiScene| {
            let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
            (
                widget.size_for_splitter(kind),
                widget.hovered_splitter,
                widget.dragging_splitter,
            )
        };
        let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
        let start = widget
            .splitters
            .iter()
            .find(|s| s.kind == kind)
            .unwrap()
            .visual;
        let start = (start.min + start.max) * 0.5;
        let size_before = root(&scene).0;
        let along = if kind == SplitterKind::Panel {
            -step.y
        } else {
            step.x.abs()
        };
        for (point, down, up) in [
            (start, true, false),
            (start + step, false, false),
            (start + step * 2.0, false, true),
        ] {
            scene.update(
                window,
                UiInput {
                    pointer: Some(PointerState {
                        position: point,
                        pressed: !up,
                        released: up,
                    }),
                    pointer_pressed: down,
                    ..UiInput::default()
                },
            );
            assert_eq!(
                root(&scene).0,
                size_before
                    + along
                        * if down {
                            0.0
                        } else if up {
                            2.0
                        } else {
                            1.0
                        }
            );
        }
        assert!(root(&scene).2.is_none());
        scene.update(
            window,
            UiInput {
                pointer: Some(PointerState {
                    position: start,
                    pressed: false,
                    released: false,
                }),
                ..UiInput::default()
            },
        );
        assert_eq!(root(&scene).1, None);
    }
}

#[test]
fn workbench_splitter_can_reverse_a_collapse_and_cancel_capture() {
    let window = Vec2::new(1400.0, 900.0);
    let mut workbench = workbench();
    workbench.set_activity_bar(Some(Box::new(ActivityBar::new())));
    let mut scene = UiScene::new(workbench);
    scene.update(window, UiInput::default());
    let start = {
        let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
        let sash = widget
            .splitters
            .iter()
            .find(|s| s.kind == SplitterKind::Primary)
            .unwrap()
            .visual;
        (sash.min + sash.max) * 0.5
    };
    let feed = |scene: &mut UiScene, position, pointer_pressed, released: bool| {
        scene.update(
            window,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: !released,
                    released,
                }),
                pointer_pressed,
                ..UiInput::default()
            },
        );
    };
    feed(&mut scene, start, true, false);
    feed(&mut scene, start - Vec2::new(235.0, 0.0), false, false);
    assert!(
        !scene
            .root()
            .as_any()
            .downcast_ref::<Workbench>()
            .unwrap()
            .layout_state
            .primary_side_bar_visible
    );
    feed(&mut scene, start + Vec2::new(85.0, 0.0), false, false);
    let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
    assert!(widget.layout_state.primary_side_bar_visible);
    assert_eq!(widget.layout_state.primary_side_bar_size, 345.0);
    scene.retire_display_input();
    let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
    assert!(widget.dragging_splitter.is_none());
    assert!(widget.hovered_splitter.is_none());
    feed(&mut scene, start, false, true);
    let widget = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
    assert_eq!(widget.layout_state.primary_side_bar_size, 345.0);
}

#[test]
fn workbench_splitter_release_outside_clamped_handle_clears_highlight() {
    let window = Vec2::new(1400.0, 900.0);
    let mut scene = UiScene::new(workbench());
    scene.update(window, UiInput::default());
    let start = {
        let root = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
        let sash = root
            .splitters
            .iter()
            .find(|s| s.kind == SplitterKind::Primary)
            .unwrap()
            .visual;
        (sash.min + sash.max) * 0.5
    };
    scene.update(
        window,
        UiInput {
            pointer_pressed: true,
            pointer: Some(PointerState {
                position: start,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    // Simulate a quickly released drag whose last position arrived with Up.
    let result = scene.update(
        window,
        UiInput {
            pointer: Some(PointerState {
                position: start + Vec2::new(600.0, -40.0),
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let root = scene.root().as_any().downcast_ref::<Workbench>().unwrap();
    assert_eq!(
        root.size_for_splitter(SplitterKind::Primary),
        root.style.primary_max_size
    );
    assert!(root.dragging_splitter.is_none() && root.hovered_splitter.is_none());
    assert!(result.actions.iter().any(|action| matches!(
        action.value,
        UiActionValue::DockSize { size, .. } if size == root.style.primary_max_size
    )));
}

#[test]
fn primary_splitter_tracks_fast_drag_into_tree_and_collapses_one_pixel_below_minimum() {
    use eui::{TreeNode, TreeView, UiRuntime};
    use input::UiInputCollector;

    fn root(runtime: &UiRuntime) -> &Workbench {
        runtime.scene().root().as_any().downcast_ref().unwrap()
    }
    fn primary_sash(runtime: &UiRuntime) -> Rect {
        root(runtime)
            .splitters
            .iter()
            .find(|sash| sash.kind == SplitterKind::Primary)
            .unwrap()
            .visual
    }
    let mut tree = TreeView::new();
    let tree_id = tree.id();
    tree.add_root(TreeNode::new("Engine").with_key("engine"));
    let mut primary = SideBarHost::new();
    primary.add_page("scene-hierarchy-view", "Scene Hierarchy", Box::new(tree));
    let mut shell = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(SideBarHost::new()),
        Box::new(SideBarHost::new()),
    );
    shell.set_activity_bar(Some(Box::new(ActivityBar::new())));
    let shell_id = shell.id();
    let mut runtime = UiRuntime::new(UiScene::new(shell));
    let mut input = UiInputCollector::default();
    let frame = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
        runtime.update_with_input(
            Vec2::new(1400., 900.),
            &input.next_frame_with_delta(None, 0.),
        )
    };
    frame(&mut runtime, &mut input);
    let row = runtime
        .scene()
        .with_widget(tree_id, |widget| {
            widget
                .as_any()
                .downcast_ref::<TreeView>()
                .unwrap()
                .row_bounds_for_key("engine")
                .unwrap()
        })
        .unwrap();
    let start = Vec2::new(
        (primary_sash(&runtime).min.x + primary_sash(&runtime).max.x) * 0.5,
        (row.min.y + row.max.y) * 0.5,
    );
    let width = root(&runtime).geometry.primary_side_bar.width();
    let minimum = root(&runtime).style.primary_min_size;
    let point_for = |width_requested| start + Vec2::new(width_requested - width, 0.);
    let inside_tree = point_for(minimum + 15.);
    assert!(rect_contains(row, inside_tree));

    // Send Down and a large Move before the next application frame.
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(inside_tree);
    let moved = frame(&mut runtime, &mut input);
    assert!(moved.ui_events.iter().any(|event| event.widget == tree_id && event.phase == UiEventPhase::Target
        && matches!(event.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Enter)));
    assert!(moved.ui_events.iter().any(|event| event.widget == shell_id && event.phase == UiEventPhase::Target
        && matches!(event.event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Move && pointer.position == inside_tree)));
    assert_eq!(
        root(&runtime).geometry.primary_side_bar.width(),
        minimum + 15.
    );
    input.pointer_moved(point_for(minimum));
    frame(&mut runtime, &mut input);
    assert_eq!(root(&runtime).geometry.primary_side_bar.width(), minimum);
    assert!(root(&runtime).layout_state.primary_side_bar_visible);

    input.pointer_moved(point_for(minimum - 1.));
    frame(&mut runtime, &mut input);
    assert!(
        !root(&runtime).layout_state.primary_side_bar_visible,
        "one more inward pixel should collapse the sidebar while still held"
    );
    assert!(root(&runtime).dragging_splitter.is_some());
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert!(!root(&runtime).layout_state.primary_side_bar_visible);
    assert!(root(&runtime).dragging_splitter.is_none());
    assert_eq!(root(&runtime).hovered_splitter, None);

    let edge = primary_sash(&runtime);
    let start = Vec2::new((edge.min.x + edge.max.x) * 0.5, start.y);
    input.pointer_moved(start);
    input.primary_pressed();
    input.pointer_moved(start + Vec2::new(minimum + 20., 0.));
    frame(&mut runtime, &mut input);
    input.pointer_moved(start + Vec2::new(minimum - 1., 0.));
    frame(&mut runtime, &mut input);
    assert!(!root(&runtime).layout_state.primary_side_bar_visible);
    input.pointer_moved(start + Vec2::new(minimum + 20., 0.));
    input.primary_released();
    frame(&mut runtime, &mut input);
    assert_eq!(
        root(&runtime).geometry.primary_side_bar.width(),
        minimum + 20.
    );
    assert!(root(&runtime).dragging_splitter.is_none());
    assert_eq!(root(&runtime).hovered_splitter, Some(SplitterKind::Primary));
    input.pointer_moved(inside_tree - Vec2::new(25., 0.));
    frame(&mut runtime, &mut input);
    assert_eq!(root(&runtime).hovered_splitter, None);
}

#[test]
fn region_reuses_its_assigned_rect_until_content_needs_layout() {
    let rect = rect_xywh(50., 20., 180., 200.);
    let mut label = Label::new("short");
    arrange_region(&mut label, rect, None);
    label.mark_clean();
    let original = label.bounds();
    assert!(original.width() > 0.);
    arrange_region(&mut label, rect, Some(rect));
    assert!(
        !label.is_dirty(),
        "a clean region should not be laid out again"
    );

    label.set_text("a much wider label");
    arrange_region(&mut label, rect, Some(rect));
    assert!(label.bounds().width() > original.width());

    label.mark_clean();
    let moved = rect_xywh(60., 30., 180., 200.);
    arrange_region(&mut label, moved, Some(rect));
    assert_eq!(label.bounds().min, moved.min);
}

#[test]
fn captured_workbench_move_burst_arranges_once_and_keeps_every_resize() {
    use eui::{ApplicationLayerHost, UiRuntime};
    use input::UiInputCollector;

    let size = Vec2::new(1400., 900.);
    for (kind, step) in [
        (SplitterKind::Primary, Vec2::new(1., 0.)),
        (SplitterKind::Secondary, Vec2::new(-1., 0.)),
        (SplitterKind::Panel, Vec2::new(0., -1.)),
    ] {
        let shell = workbench();
        let id = shell.id();
        let mut runtime = UiRuntime::new(UiScene::new(ApplicationLayerHost::new(Box::new(shell))));
        let mut input = UiInputCollector::default();
        let frame = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
            runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.))
        };
        frame(&mut runtime, &mut input);
        let (start, base, region) = runtime
            .scene()
            .with_widget(id, |widget| {
                let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let sash = shell
                    .splitters
                    .iter()
                    .find(|sash| sash.kind == kind)
                    .unwrap();
                (
                    (sash.visual.min + sash.visual.max) * 0.5,
                    shell.size_for_splitter(kind),
                    shell.ui_region_for_splitter(kind),
                )
            })
            .unwrap();
        input.pointer_moved(start);
        input.primary_pressed();
        frame(&mut runtime, &mut input);

        let expected = (1..=28)
            .map(|index| (start + step * index as f32, base + index as f32))
            .collect::<Vec<_>>();
        for &(position, _) in &expected {
            input.pointer_moved(position);
        }
        let moved = frame(&mut runtime, &mut input);
        assert_eq!(moved.timings.layout_passes, 1, "{kind:?}");
        let points = moved
            .ui_events
            .iter()
            .filter_map(|record| match record.event.kind {
                UiEventKind::Pointer(pointer)
                    if record.widget == id
                        && record.phase == UiEventPhase::Target
                        && pointer.kind == PointerEventKind::Move =>
                {
                    Some(pointer.position)
                }
                _ => None,
            });
        assert!(points.eq(expected.iter().map(|(position, _)| *position)));
        let resizes = moved.actions.iter().map(|action| {
            assert_eq!(action.source, id);
            assert_eq!(action.kind, UiActionKind::Resized);
            let UiActionValue::DockSize {
                region: target,
                size,
            } = action.value
            else {
                panic!("expected resize action");
            };
            assert_eq!(target, region);
            size
        });
        assert!(resizes.eq(expected.iter().map(|(_, size)| *size)));
        assert_eq!(
            moved.cursor_icon,
            Some(if kind == SplitterKind::Panel {
                CursorIcon::NsResize
            } else {
                CursorIcon::EwResize
            })
        );

        input.primary_released();
        let released = frame(&mut runtime, &mut input);
        assert!(released.actions.is_empty());
        runtime
            .scene()
            .with_widget(id, |widget| {
                let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
                let sash = shell
                    .splitters
                    .iter()
                    .find(|sash| sash.kind == kind)
                    .unwrap();
                assert!(rect_contains(sash.hit, expected.last().unwrap().0));
                assert_eq!(shell.hovered_splitter, Some(kind));
                assert!(shell.dragging_splitter.is_none());
            })
            .unwrap();
    }
}

#[test]
fn captured_workbench_burst_preserves_collapse_wheel_and_cancel_boundaries() {
    use eui::{UiRuntime, UiWheelEvent};
    use input::UiInputCollector;

    let size = Vec2::new(1400., 900.);
    let mut shell = workbench();
    shell.set_activity_bar(Some(Box::new(ActivityBar::new())));
    let id = shell.id();
    let mut runtime = UiRuntime::new(UiScene::new(shell));
    let mut input = UiInputCollector::default();
    let frame = |runtime: &mut UiRuntime, input: &mut UiInputCollector| {
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.))
    };
    frame(&mut runtime, &mut input);
    let (start, width, min) = runtime
        .scene()
        .with_widget(id, |widget| {
            let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let sash = shell
                .splitters
                .iter()
                .find(|sash| sash.kind == SplitterKind::Primary)
                .unwrap();
            (
                (sash.visual.min + sash.visual.max) * 0.5,
                shell.geometry.primary_side_bar.width(),
                shell.style.primary_min_size,
            )
        })
        .unwrap();
    input.pointer_moved(start);
    input.primary_pressed();
    frame(&mut runtime, &mut input);

    let point = |next: f32| start + Vec2::new(next - width, 0.);
    for next in [width - 1., width - 2., min, min - 1., min + 2., min + 3.] {
        input.pointer_moved(point(next));
    }
    input.scroll(Vec2::new(0., 9.));
    input.pointer_moved(point(min + 4.));
    input.pointer_moved(point(min + 5.));
    input.focus_lost();
    let burst = frame(&mut runtime, &mut input);

    let changes = burst
        .actions
        .iter()
        .filter(|action| action.kind == UiActionKind::ViewChanged)
        .map(|action| &action.value)
        .collect::<Vec<_>>();
    assert_eq!(
        changes,
        [
            &UiActionValue::Text("primary-side-bar:false".into()),
            &UiActionValue::Text("primary-side-bar:true".into()),
        ]
    );
    let targets = burst
        .ui_events
        .iter()
        .filter(|record| record.phase == UiEventPhase::Target);
    let events = targets
        .map(|record| (record.widget, &record.event.kind))
        .collect::<Vec<_>>();
    let wheel = events
        .iter()
        .position(|(widget, kind)| {
            *widget == id
                && matches!(kind, UiEventKind::Wheel(UiWheelEvent { position, .. })
            if *position == point(min + 3.))
        })
        .expect("wheel must hit the sash in the newly settled geometry");
    assert!(matches!(events[wheel + 1].1, UiEventKind::Pointer(pointer)
        if pointer.kind == PointerEventKind::Move && pointer.position == point(min + 4.)));
    assert!(
        events[wheel + 1..]
            .iter()
            .any(|(widget, kind)| *widget == id
                && matches!(kind, UiEventKind::Pointer(pointer)
            if pointer.kind == PointerEventKind::Cancel && pointer.position == point(min + 5.)))
    );
    runtime
        .scene()
        .with_widget(id, |widget| {
            let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert_eq!(shell.geometry.primary_side_bar.width(), min + 5.);
            assert!(shell.layout_state.primary_side_bar_visible);
            assert!(shell.dragging_splitter.is_none());
            assert!(shell.hovered_splitter.is_none());
        })
        .unwrap();
}

#[test]
fn exclusive_navigation_and_inspector_share_space_and_retire_together() {
    let mut workbench = workbench();
    let primary = WorkbenchRegion::PrimarySideBar;
    let secondary = WorkbenchRegion::SecondarySideBar;
    workbench.set_region_visible(primary, true);
    workbench.set_region_visible(secondary, true);
    workbench.set_exclusive_body(Some(Box::new(Label::new("running"))));
    workbench.set_exclusive_primary_sidebar(true);
    workbench.set_exclusive_auxiliary_region(Some(secondary));
    workbench.layout(Vec2::ZERO, Vec2::new(1280., 720.));
    let body = workbench.exclusive_body.as_ref().unwrap().bounds();
    assert!(workbench.region_bounds(primary).max.x < body.min.x);
    assert!(body.max.x < workbench.region_bounds(secondary).min.x);
    assert_eq!(workbench.visible_exclusive_regions().count(), 2);
    workbench.set_exclusive_auxiliary_region(Some(primary));
    assert_eq!(workbench.visible_exclusive_regions().count(), 1);
    workbench.set_exclusive_body(None);
    assert_eq!(workbench.visible_exclusive_regions().count(), 0);
}

#[test]
fn scene_routes_command_center_hover_and_click_to_workbench_action() {
    let workbench = workbench();
    let id = workbench.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());
    let position = scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            (workbench.title_bar.command_bounds().min + workbench.title_bar.command_bounds().max)
                * 0.5
        })
        .unwrap();

    let hover = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert_eq!(hover.cursor_icon, Some(CursorIcon::Pointer));
    assert!(
        scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Workbench>()
                    .unwrap()
                    .title_bar
                    .has_hovered_command_center()
            })
            .unwrap()
    );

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
    let frame = scene.update(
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

    assert!(frame.actions.iter().any(|action| {
        action.source == id
            && action.kind == UiActionKind::Activated
            && action.value == UiActionValue::Text("command-center".to_owned())
    }));
}

#[test]
fn secondary_side_bar_header_controls_maximize_restore_and_close() {
    let mut primary = SideBarHost::new();
    primary.add_page("explorer", "Explorer", Box::new(Label::new("files")));
    let mut secondary = SideBarHost::new();
    secondary.add_page("kimi", "Kimi Code", Box::new(Label::new("kimi")));
    secondary.add_page("codex", "Codex", Box::new(Label::new("codex")));
    let mut panel = SideBarHost::new();
    panel.add_page("terminal", "Terminal", Box::new(Label::new("term")));
    let workbench = Workbench::new(
        Box::new(primary),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(panel),
    );
    let id = workbench.id();
    let size = Vec2::new(1280.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());

    let (initial_secondary, max_btn) = scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let host = wb.side_bar_host(SideBarSlot::Secondary).unwrap();
            let btn = host
                .header_action_bounds(crate::SideBarHeaderAction::Maximize)
                .expect("secondary sidebar should expose maximize button");
            (
                wb.region_bounds(WorkbenchRegion::SecondarySideBar),
                (btn.min + btn.max) * 0.5,
            )
        })
        .unwrap();

    // Click [ ] maximize button -> Secondary Side Bar fills content between Title Bar and Status Bar.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: max_btn,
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
                position: max_btn,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let (restore_btn, close_btn) = scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert!(wb.is_secondary_side_bar_maximized());
            assert!(wb.region_bounds(WorkbenchRegion::TitleBar).height() > 0.0);
            assert!(wb.region_bounds(WorkbenchRegion::StatusBar).height() > 0.0);
            assert_eq!(
                wb.region_bounds(WorkbenchRegion::SecondarySideBar).width(),
                size.x - wb.style().content_horizontal_inset * 2.0
            );
            assert_eq!(wb.region_bounds(WorkbenchRegion::Editor).size(), Vec2::ZERO);
            assert_eq!(
                wb.region_bounds(WorkbenchRegion::PrimarySideBar).size(),
                Vec2::ZERO
            );
            assert_eq!(wb.region_bounds(WorkbenchRegion::Panel).size(), Vec2::ZERO);
            let host = wb.side_bar_host(SideBarSlot::Secondary).unwrap();
            assert!(host.is_maximized());
            let max_r = host
                .header_action_bounds(crate::SideBarHeaderAction::Maximize)
                .unwrap();
            let close_r = host
                .header_action_bounds(crate::SideBarHeaderAction::Close)
                .unwrap();
            ((max_r.min + max_r.max) * 0.5, (close_r.min + close_r.max) * 0.5)
        })
        .unwrap();

    // Click [ ] again -> restores exact previous layout.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: restore_btn,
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
                position: restore_btn,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert!(!wb.is_secondary_side_bar_maximized());
            assert_eq!(
                wb.region_bounds(WorkbenchRegion::SecondarySideBar),
                initial_secondary
            );
            assert!(wb.region_bounds(WorkbenchRegion::Editor).width() > 0.0);
        })
        .unwrap();

    // Re-maximize, then click x close button -> hides Secondary Side Bar and clears maximized flag.
    scene.with_widget_mut(id, |widget| {
        widget
            .as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .set_secondary_side_bar_maximized(true);
    });
    scene.update(size, UiInput::default());
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: close_btn,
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
                position: close_btn,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            assert!(!wb.layout_state().secondary_side_bar_visible);
            assert!(!wb.is_secondary_side_bar_maximized());
            assert!(wb.region_bounds(WorkbenchRegion::Editor).width() > 0.0);
        })
        .unwrap();
}

#[test]
fn secondary_side_bar_tab_drag_shows_caret_dims_source_suppresses_noop_and_cancels_on_escape() {
    let mut secondary = SideBarHost::new();
    secondary.add_page("kimi", "Kimi Code", Box::new(Label::new("kimi")));
    secondary.add_page("codex", "Codex", Box::new(Label::new("codex")));
    secondary.add_page("notes", "Notes", Box::new(Label::new("notes")));
    let workbench = Workbench::new(
        Box::new(SideBarHost::new()),
        Box::new(Label::new("editor")),
        Box::new(secondary),
        Box::new(SideBarHost::new()),
    );
    let id = workbench.id();
    let size = Vec2::new(1280.0, 800.0);
    let mut scene = UiScene::new(workbench);
    scene.update(size, UiInput::default());

    let (kimi_center, kimi_right, notes_right) = scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let host = wb.side_bar_host(SideBarSlot::Secondary).unwrap();
            let kimi = host.page_tab_bounds("kimi").unwrap();
            let notes = host.page_tab_bounds("notes").unwrap();
            (
                (kimi.min + kimi.max) * 0.5,
                Vec2::new(kimi.max.x - 2.0, (kimi.min.y + kimi.max.y) * 0.5),
                Vec2::new(notes.max.x - 2.0, (notes.min.y + notes.max.y) * 0.5),
            )
        })
        .unwrap();

    // Press on Kimi Code tab and drag slightly right (still a no-op slot) -> dimmed source, no-op suppressed.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: kimi_center,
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
                position: kimi_right,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let host = wb.side_bar_host(SideBarSlot::Secondary).unwrap();
            assert!(wb.side_bar_drag.is_some());
            assert!(host.tabs().dragged_tab().is_some());
            assert!(
                wb.side_bar_drop_target.is_none(),
                "dragging onto own adjacent slot should be suppressed as no-op"
            );
        })
        .unwrap();

    // Drag over right half of Notes tab -> crisp insertion caret appears.
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: notes_right,
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let target = wb
                .side_bar_drop_target
                .as_ref()
                .expect("drop target over Notes tab");
            assert!(target.caret_x.is_some());
            assert!(matches!(target.mode, SideBarPageDropMode::Insert { index: 3 }));
        })
        .unwrap();

    // Press Escape -> cancels drag, clears source dimming, preserves original tab order.
    scene.update(
        size,
        UiInput {
            cancel: true,
            ..UiInput::default()
        },
    );
    scene
        .with_widget(id, |widget| {
            let wb = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let host = wb.side_bar_host(SideBarSlot::Secondary).unwrap();
            assert!(wb.side_bar_drag.is_none());
            assert!(wb.side_bar_drop_target.is_none());
            assert!(host.tabs().dragged_tab().is_none());
            assert_eq!(
                host.pages().iter().map(|p| p.key.as_str()).collect::<Vec<_>>(),
                vec!["kimi", "codex", "notes"]
            );
        })
        .unwrap();
}

#[test]
fn splitter_hover_delay_and_double_click_reset() {
    let mut wb = workbench();
    wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let default_primary = WorkbenchLayoutState::default().primary_side_bar_size;
    wb.set_splitter_size(SplitterKind::Primary, default_primary + 80.0);
    wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

    let sash = wb
        .splitters
        .iter()
        .find(|s| s.kind == SplitterKind::Primary)
        .unwrap()
        .visual;
    let center = (sash.min + sash.max) * 0.5;
    let mut ptr = PointerEvent {
        kind: PointerEventKind::Move,
        position: center,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    };
    wb.update_splitters(ptr);
    assert_eq!(wb.hovered_splitter, Some(SplitterKind::Primary));
    assert_eq!(wb.splitter_hover_highlighted, None);
    let after = web_time::Instant::now() + web_time::Duration::from_millis(300);
    assert!(wb.advance_splitter_hover(after));
    assert_eq!(wb.splitter_hover_highlighted, Some(SplitterKind::Primary));

    // Double-click resets the primary side bar back to its default size.
    ptr.kind = PointerEventKind::Down;
    ptr.pressed = true;
    wb.update_splitters(ptr);
    let reset_update = wb.update_splitters(ptr);
    assert!(reset_update.layout_requested);
    assert_eq!(wb.layout_state().primary_side_bar_size, default_primary);
}

#[test]
fn workbench_shortcuts_toggle_regions_and_escape_restores_maximized() {
    let mut wb = workbench();
    let initial_primary = wb.layout_state().primary_side_bar_visible;
    let initial_panel = wb.layout_state().panel_visible;
    let initial_secondary = wb.layout_state().secondary_side_bar_visible;

    wb.handle_key_chord(WorkbenchKeyChord::primary('b'));
    assert_eq!(wb.layout_state().primary_side_bar_visible, !initial_primary);

    wb.handle_key_chord(WorkbenchKeyChord::primary('j'));
    assert_eq!(wb.layout_state().panel_visible, !initial_panel);

    wb.handle_key_chord(WorkbenchKeyChord::primary_alt('b'));
    assert_eq!(wb.layout_state().secondary_side_bar_visible, !initial_secondary);

    wb.set_secondary_side_bar_maximized(true);
    assert!(wb.layout_state().secondary_side_bar_maximized);
    wb.handle_shortcut(WorkbenchShortcut::Escape);
    assert!(!wb.layout_state().secondary_side_bar_maximized);

    wb.set_keymap(WorkbenchKeymap::disabled());
    let before = wb.layout_state().primary_side_bar_visible;
    wb.handle_key_chord(WorkbenchKeyChord::primary('b'));
    assert_eq!(wb.layout_state().primary_side_bar_visible, before);
}

#[test]
fn status_bar_structured_items_collapse_lowest_priority_when_narrow() {
    let mut bar = WorkbenchBottomBar::new();
    bar.set_items(vec![
        crate::StatusBarItem::new("branch", "main", crate::StatusBarAlignment::Left).with_priority(100),
        crate::StatusBarItem::new("warnings", "0 warnings", crate::StatusBarAlignment::Left).with_priority(10),
        crate::StatusBarItem::new("encoding", "UTF-8", crate::StatusBarAlignment::Right)
            .with_priority(80)
            .with_tooltip("Select Encoding")
            .with_action("encoding.pick"),
    ]);
    let wide = bar.layout_items(Vec2::ZERO, 600.0, 22.0);
    assert_eq!(wide.len(), 3);
    let narrow = bar.layout_items(Vec2::ZERO, 120.0, 22.0);
    let ids: Vec<_> = narrow.iter().map(|(id, _)| id.as_str()).collect();
    assert!(ids.contains(&"branch"));
    assert!(!ids.contains(&"warnings"));
}

#[test]
fn escape_does_not_hijack_in_capture_or_with_modal_or_overlay() {
    let mut wb = workbench();
    let wb_id = wb.id();
    let path = [wb_id];
    let esc_event = eui::UiEvent {
        kind: UiEventKind::Key(eui::UiKeyEvent {
            key: eui::UiKey::Escape,
            repeat_count: 0,
            modifiers: Default::default(),
        }),
        target: wb_id,
    };

    wb.set_editor_maximized(true);
    assert!(wb.editor_maximized());

    // Capture phase must NOT steal Escape from focused children/popups.
    let mut capture_ctx = eui::EventContext::new(UiEventPhase::Capture, wb_id, wb_id, &path);
    wb.handle_event(&mut capture_ctx, &esc_event);
    assert!(wb.editor_maximized());
    assert!(!capture_ctx.is_propagation_stopped());

    // Open modal blocks handle_escape_cascade and Bubble/Target Escape.
    wb.set_modal(Some(Box::new(eui::Label::new("Modal"))));
    let mut bubble_ctx = eui::EventContext::new(UiEventPhase::Bubble, wb_id, wb_id, &path);
    wb.handle_event(&mut bubble_ctx, &esc_event);
    assert!(wb.editor_maximized());
    assert!(!wb.handle_escape_cascade());

    // Open overlay also blocks Escape cascade.
    wb.set_modal(None);
    wb.set_overlay(Some(Box::new(eui::Label::new("Overlay"))));
    let mut bubble_ctx = eui::EventContext::new(UiEventPhase::Bubble, wb_id, wb_id, &path);
    wb.handle_event(&mut bubble_ctx, &esc_event);
    assert!(wb.editor_maximized());
    assert!(!wb.handle_escape_cascade());

    // Once modal and overlay are closed, Bubble Escape restores maximized editor.
    wb.set_overlay(None);
    let mut bubble_ctx = eui::EventContext::new(UiEventPhase::Bubble, wb_id, wb_id, &path);
    wb.handle_event(&mut bubble_ctx, &esc_event);
    assert!(!wb.editor_maximized());
    assert!(bubble_ctx.is_propagation_stopped());
}

#[test]
fn runtime_key_state_dispatches_workbench_shortcuts_and_frame_ticks_hover() {
    let mut wb = workbench();
    wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let wb_id = wb.id();
    let path = [wb_id];

    let initial_primary = wb.layout_state().primary_side_bar_visible;
    let initial_panel = wb.layout_state().panel_visible;
    let initial_secondary = wb.layout_state().secondary_side_bar_visible;

    let ctrl_b = eui::UiEvent {
        kind: UiEventKind::KeyState {
            key: eui::UiInputKey::Character("b".to_owned()),
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers {
                control: true,
                ..Default::default()
            },
        },
        target: wb_id,
    };
    let mut ctx = eui::EventContext::new(UiEventPhase::Bubble, wb_id, wb_id, &path);
    wb.handle_event(&mut ctx, &ctrl_b);
    assert_eq!(wb.layout_state().primary_side_bar_visible, !initial_primary);
    assert!(ctx.is_propagation_stopped());

    let ctrl_j = eui::UiEvent {
        kind: UiEventKind::KeyState {
            key: eui::UiInputKey::Character("j".to_owned()),
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers {
                command: true,
                ..Default::default()
            },
        },
        target: wb_id,
    };
    let mut ctx = eui::EventContext::new(UiEventPhase::Target, wb_id, wb_id, &path);
    wb.handle_event(&mut ctx, &ctrl_j);
    assert_eq!(wb.layout_state().panel_visible, !initial_panel);

    let ctrl_alt_b = eui::UiEvent {
        kind: UiEventKind::KeyState {
            key: eui::UiInputKey::Character("b".to_owned()),
            pressed: true,
            repeat: false,
            modifiers: eui::UiModifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
        },
        target: wb_id,
    };
    let mut ctx = eui::EventContext::new(UiEventPhase::Bubble, wb_id, wb_id, &path);
    wb.handle_event(&mut ctx, &ctrl_alt_b);
    assert_eq!(wb.layout_state().secondary_side_bar_visible, !initial_secondary);

    // Pending hover deadline is exposed until promoted.
    let sash = wb
        .splitters
        .iter()
        .find(|s| s.kind == SplitterKind::Primary)
        .unwrap()
        .visual;
    let ptr = PointerEvent {
        kind: PointerEventKind::Move,
        position: (sash.min + sash.max) * 0.5,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    };
    wb.update_splitters(ptr);
    assert!(wb.pending_splitter_hover_deadline().is_some());
    assert!(wb.advance_splitter_hover(wb.pending_splitter_hover_deadline().unwrap()));
    assert!(wb.pending_splitter_hover_deadline().is_none());
}

#[test]
fn status_bar_exposes_tooltip_on_hover() {
    let mut bar = WorkbenchBottomBar::new();
    bar.set_items(vec![
        crate::StatusBarItem::new("encoding", "UTF-8", crate::StatusBarAlignment::Right)
            .with_tooltip("Select Encoding"),
    ]);
    bar.layout(Vec2::ZERO, Vec2::new(600.0, 22.0));
    let item_rect = bar.layout_items(Vec2::ZERO, 600.0, 22.0)[0].1;
    let center = (item_rect.min + item_rect.max) * 0.5;
    assert_eq!(bar.tooltip_at(center), Some("Select Encoding"));
    assert_eq!(bar.hovered_tooltip(), None);

    let bar_id = bar.id();
    let path = [bar_id];
    let mut ctx = eui::EventContext::new(UiEventPhase::Target, bar_id, bar_id, &path);
    bar.handle_event(
        &mut ctx,
        &eui::UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind: PointerEventKind::Move,
                position: center,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }),
            target: bar_id,
        },
    );
    assert_eq!(bar.hovered_tooltip(), Some("Select Encoding"));
}

#[test]
fn workbench_panels_render_via_surface_with_synced_radii_and_borders() {
    let mut wb = workbench();
    wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let expected_radius = eui::TabStyle::from_theme(&Theme::default())
        .tab_corner_radii
        .top_left;
    assert_eq!(wb.style().region_corner_radius, expected_radius);

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    wb.render(&mut renderer);
    let mesh = renderer.into_mesh();

    // 4 visible panels emit 4 backing fill Surfaces + 4 border-only Surfaces.
    assert_eq!(mesh.surfaces.len(), 8);
    let regions = [
        (
            wb.region_bounds(WorkbenchRegion::PrimarySideBar),
            wb.style().side_bar_background,
        ),
        (
            wb.region_bounds(WorkbenchRegion::Editor),
            wb.style().editor_background,
        ),
        (
            wb.region_bounds(WorkbenchRegion::SecondarySideBar),
            wb.style().side_bar_background,
        ),
        (
            wb.region_bounds(WorkbenchRegion::Panel),
            wb.style().panel_background,
        ),
    ];
    let to_rgba = |c: Color32| {
        [
            f32::from(c.r()) / 255.0,
            f32::from(c.g()) / 255.0,
            f32::from(c.b()) / 255.0,
            f32::from(c.a()) / 255.0,
        ]
    };
    for (idx, (rect, fill)) in regions.iter().enumerate() {
        let center = (rect.min + rect.max) * 0.5;
        let half = rect.size() * 0.5;
        let backing = &mesh.surfaces[idx].instance;
        assert_eq!(backing.rect, [center.x, center.y, half.x, half.y]);
        assert_eq!(backing.corner_radii, [expected_radius; 4]);
        assert_eq!(backing.fill_color, to_rgba(*fill));
        assert_eq!(backing.shape_cfg[1], 0.0);

        let border = &mesh.surfaces[idx + 4].instance;
        assert_eq!(border.rect, [center.x, center.y, half.x, half.y]);
        assert_eq!(border.corner_radii, [expected_radius; 4]);
        assert!(border.is_outer_corner_mask());
        assert_eq!(border.fill_color, to_rgba(wb.style().background));
        assert_eq!(border.shape_cfg[1], wb.style().region_border_width);
        assert_eq!(border.stroke_color, to_rgba(wb.style().border));
    }

    // Rounded panel corners use analytic SDF masking with zero extra CPU polygon vertices.
    let rounded_vertex_count = mesh.vertices.len();
    wb.apply_style_patch(WorkbenchStylePatch {
        region_corner_radius: Some(0.0),
        ..WorkbenchStylePatch::default()
    });
    let mut renderer = Renderer::new(&mut font, None);
    wb.render(&mut renderer);
    let square_mesh = renderer.into_mesh();
    assert_eq!(
        rounded_vertex_count,
        square_mesh.vertices.len(),
        "rounded panel corners must not emit extra CPU tessellated mask polygons"
    );
    wb.apply_style_patch(WorkbenchStylePatch {
        region_corner_radius: Some(expected_radius),
        ..WorkbenchStylePatch::default()
    });

    // Hiding a panel removes its backing and border Surfaces.
    wb.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
    wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let mut renderer = Renderer::new(&mut font, None);
    wb.render(&mut renderer);
    assert_eq!(renderer.into_mesh().surfaces.len(), 6);

    // Zero border width emits only backing fill Surfaces.
    wb.apply_style_patch(WorkbenchStylePatch {
        region_border_width: Some(0.0),
        ..WorkbenchStylePatch::default()
    });
    let mut renderer = Renderer::new(&mut font, None);
    wb.render(&mut renderer);
    assert_eq!(renderer.into_mesh().surfaces.len(), 3);

    // Switching theme updates panel_surface theme colors and light-theme flag.
    let light = Theme::light();
    wb.apply_theme(&light);
    assert!(wb.style().panel_surface.shadow.is_light_theme);
    assert_eq!(
        wb.style().panel_surface.fill_color,
        to_rgba(light.palette.surface)
    );
}

#[test]
fn activity_bar_and_primary_side_bar_share_unified_surface_frame_with_vertical_divider() {
    use crate::ActivityBarStyle;
    let dark = Theme::dark();
    let light = Theme::light();
    assert_eq!(ActivityBarStyle::from_theme(&dark).background, dark.palette.surface);
    assert_eq!(ActivityBarStyle::from_theme(&light).background, light.palette.surface);

    let mut font = FontAtlas::default();
    for side in [WorkbenchSide::Left, WorkbenchSide::Right] {
        let mut wb = Workbench::new(
            Box::new(Label::new("Primary")),
            Box::new(Label::new("Editor")),
            Box::new(Label::new("Secondary")),
            Box::new(Label::new("Panel")),
        );
        wb.set_activity_bar(Some(Box::new(ActivityBar::new())));
        wb.set_primary_side(side);
        wb.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));

        let activity = wb.region_bounds(WorkbenchRegion::ActivityBar);
        let primary = wb.region_bounds(WorkbenchRegion::PrimarySideBar);
        let unified = Rect::from_min_max(
            Vec2::new(activity.min.x.min(primary.min.x), activity.min.y.min(primary.min.y)),
            Vec2::new(activity.max.x.max(primary.max.x), activity.max.y.max(primary.max.y)),
        );

        let mut renderer = Renderer::new(&mut font, None);
        wb.render(&mut renderer);
        let mesh = renderer.into_mesh();

        // Unified fill + border Surfaces span the full ActivityBar + PrimarySideBar union.
        let unified_center = (unified.min + unified.max) * 0.5;
        let unified_half = unified.size() * 0.5;
        let unified_surfaces: Vec<_> = mesh
            .surfaces
            .iter()
            .filter(|s| {
                (s.instance.rect[0] - unified_center.x).abs() < 0.01
                    && (s.instance.rect[1] - unified_center.y).abs() < 0.01
                    && (s.instance.rect[2] - unified_half.x).abs() < 0.01
                    && (s.instance.rect[3] - unified_half.y).abs() < 0.01
            })
            .collect();
        assert_eq!(
            unified_surfaces.len(),
            2,
            "expected unified fill + border Surface for ActivityBar+PrimarySideBar on {side:?}"
        );
        assert_eq!(unified_surfaces[0].instance.shape_cfg[1], 0.0);
        assert_eq!(
            unified_surfaces[1].instance.shape_cfg[1],
            wb.style().region_border_width
        );

        // No standalone border Surface on PrimarySideBar alone when ActivityBar is attached.
        let primary_center = (primary.min + primary.max) * 0.5;
        let primary_half = primary.size() * 0.5;
        let standalone_primary_surfaces = mesh
            .surfaces
            .iter()
            .filter(|s| {
                (s.instance.rect[0] - primary_center.x).abs() < 0.01
                    && (s.instance.rect[1] - primary_center.y).abs() < 0.01
                    && (s.instance.rect[2] - primary_half.x).abs() < 0.01
                    && (s.instance.rect[3] - primary_half.y).abs() < 0.01
            })
            .count();
        assert_eq!(standalone_primary_surfaces, 0);

        // Crisp 1px vertical divider sits on the exact inner seam between ActivityBar and PrimarySideBar.
        let bw = wb.style().region_border_width;
        let expected_x0 = match side {
            WorkbenchSide::Left => activity.max.x - bw,
            WorkbenchSide::Right => activity.min.x,
        };
        let expected_x1 = expected_x0 + bw;
        let expected_y0 = unified.min.y + bw;
        let expected_y1 = unified.max.y - bw;
        let border_color = wb.style().border;
        let has_divider = mesh.vertices.as_chunks::<4>().0.iter().any(|quad| {
            let min_x = quad.iter().map(|v| v.pos.x).fold(f32::INFINITY, f32::min);
            let max_x = quad.iter().map(|v| v.pos.x).fold(f32::NEG_INFINITY, f32::max);
            let min_y = quad.iter().map(|v| v.pos.y).fold(f32::INFINITY, f32::min);
            let max_y = quad.iter().map(|v| v.pos.y).fold(f32::NEG_INFINITY, f32::max);
            (min_x - expected_x0).abs() < 0.01
                && (max_x - expected_x1).abs() < 0.01
                && (min_y - expected_y0).abs() < 0.01
                && (max_y - expected_y1).abs() < 0.01
                && quad.iter().all(|v| v.color == border_color)
        });
        assert!(
            has_divider,
            "expected 1px vertical divider between ActivityBar and PrimarySideBar on {side:?}"
        );
    }
}

#[test]
fn hovering_activity_bar_keeps_workbench_border_and_uses_vscode_highlight() {
    use crate::ActivityBarStyle;
    let dark = Theme::dark();
    let style = ActivityBarStyle::from_theme(&dark);
    assert_eq!(style.active_foreground, dark.palette.text);
    assert_eq!(style.indicator, dark.palette.accent);

    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "scenes",
        "Scenes",
        ActivityIcon::glyph("S"),
    ));
    activity.set_active_key(Some("scenes"));
    let activity_id = activity.id();

    let mut wb = workbench();
    wb.set_activity_bar(Some(Box::new(activity)));
    let wb_id = wb.id();
    let size = Vec2::new(1200.0, 800.0);
    let mut scene = UiScene::new(wb);
    let idle = scene.update(size, UiInput::default());

    let (item_center, inset, activity_bounds, primary_bounds) = scene
        .with_widget(wb_id, |w| {
            let wb = w.as_any().downcast_ref::<Workbench>().unwrap();
            let bar = wb
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            let r = bar.item_bounds_for_key("scenes").unwrap();
            (
                (r.min + r.max) * 0.5,
                wb.style().content_horizontal_inset,
                wb.region_bounds(WorkbenchRegion::ActivityBar),
                wb.region_bounds(WorkbenchRegion::PrimarySideBar),
            )
        })
        .unwrap();
    assert!(inset > 0.0);
    assert_eq!(activity_bounds.min.x, inset);

    // Hover over the ActivityBar item -> tooltip overlay must NOT portal-lift ActivityBar above the border.
    let hovered = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: item_center,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    let overlay = scene
        .with_widget(activity_id, |w| w.overlay_descriptor())
        .flatten()
        .expect("hovering an activity item should expose a tooltip overlay");
    assert!(!overlay.portal, "ActivityBar tooltip must not use portal: true");

    // Workbench unified primary frame border Surface must remain intact and drawn after ActivityBar.
    let unified = Rect::from_min_max(
        Vec2::new(activity_bounds.min.x, activity_bounds.min.y),
        Vec2::new(primary_bounds.max.x, primary_bounds.max.y),
    );
    let uc = (unified.min + unified.max) * 0.5;
    let uh = unified.size() * 0.5;
    let has_unified_border = |mesh: &cell_graphics::UiMesh| {
        mesh.surfaces.iter().any(|s| {
            (s.instance.rect[0] - uc.x).abs() < 0.01
                && (s.instance.rect[1] - uc.y).abs() < 0.01
                && (s.instance.rect[2] - uh.x).abs() < 0.01
                && (s.instance.rect[3] - uh.y).abs() < 0.01
                && s.instance.shape_cfg[1] > 0.0
        })
    };
    assert!(has_unified_border(&idle.mesh));
    assert!(has_unified_border(&hovered.mesh));

    // Collapsing PrimarySideBar leaves a clean splitter_size gutter between ActivityBar and Editor,
    // and clears ActivityBar's active indicator just like VS Code.
    scene.with_widget_mut(wb_id, |w| {
        w.as_any_mut()
            .downcast_mut::<Workbench>()
            .unwrap()
            .set_region_visible(WorkbenchRegion::PrimarySideBar, false);
    });
    scene.update(size, UiInput::default());
    scene
        .with_widget(wb_id, |w| {
            let wb = w.as_any().downcast_ref::<Workbench>().unwrap();
            let act = wb.region_bounds(WorkbenchRegion::ActivityBar);
            let editor = wb.region_bounds(WorkbenchRegion::Editor);
            assert_eq!(editor.min.x - act.max.x, wb.style().splitter_size);
            let bar = wb
                .activity_bar()
                .unwrap()
                .as_any()
                .downcast_ref::<ActivityBar>()
                .unwrap();
            assert!(!bar.sidebar_visible());
        })
        .unwrap();
}
