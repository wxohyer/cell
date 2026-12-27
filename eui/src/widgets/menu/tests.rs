//! Menu 组件行为、布局、键盘与浮层交互单元测试。

use crate::widgets::widget::{OverlayWidget, WidgetSurface};
use super::*;
use crate::widgets::{PointerState, UiInput, UiScene};

fn sample_menu() -> Menu {
    let mut menu = Menu::new();
    menu.push(MenuEntry::item("home", "首页")).unwrap();
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("assets", "素材")
            .with_children([MenuEntry::item("models", "模型")])
            .opened(true),
    ))
    .unwrap();
    menu
}

#[test]
fn rejects_duplicate_keys_across_nested_entries() {
    let mut menu = sample_menu();
    let error = menu.push(MenuEntry::item("models", "重复")).unwrap_err();
    assert_eq!(error, MenuError::DuplicateKey("models".into()));
}

#[test]
fn click_selects_leaf_and_submenu_click_toggles_open() {
    let mut menu = sample_menu();
    menu.layout(Vec2::ZERO, Vec2::new(240.0, 400.0));
    let home = menu.rows[0].bounds;
    let point = Vec2::new(home.min.x + 10.0, home.min.y + 10.0);
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: point,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    let event = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: point,
            pressed: false,
            released: true,
        }),
        focus: true,
        focus_visible: true,
        ..Default::default()
    });
    assert_eq!(event.clicked.as_deref(), Some("home"));
    assert_eq!(menu.selected_key(), Some("home"));

    menu.layout(Vec2::ZERO, Vec2::new(240.0, 400.0));
    let submenu = menu
        .rows
        .iter()
        .find(|row| row.key.as_deref() == Some("assets"))
        .unwrap()
        .bounds;
    let point = Vec2::new(submenu.min.x + 10.0, submenu.min.y + 10.0);
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: point,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    let event = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: point,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });
    assert_eq!(event.open_changed, Some(("assets".into(), false)));
}

#[test]
fn registered_menu_icons_include_horizontal_popup_and_respect_clip() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "File")
            .with_icon_ref(IconRef::from_static("test/folder"))
            .with_children([MenuEntry::Item(
                NavigationMenuItem::new("open", "Open")
                    .with_icon_ref(IconRef::from_static("test/open")),
            )]),
    ))
    .unwrap();
    menu.layout(Vec2::ZERO, Vec2::new(400.0, 30.0));
    let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 300.0));
    assert_eq!(IconRequestCollector::collect(&menu, viewport, 2.0).len(), 1);
    let row = &menu.rows[0];
    assert!(row.icon_ref.is_some());
    assert!(
        row.bounds.width()
            >= estimate_text_size("File", menu.style.font_size).x
                + MENU_ICON_SIZE
                + menu.style.icon_gap
                + menu.style.item_padding.x * 2.0
    );
    assert!(menu.set_open("file", true));
    assert_eq!(IconRequestCollector::collect(&menu, viewport, 2.0).len(), 2);
    let popup_bounds = menu.horizontal_popup.as_ref().unwrap().bounds();
    let mut requests = IconRequestCollector::new(popup_bounds, 2.0);
    menu.collect_icon_requests(&mut requests);
    assert_eq!(
        requests.len(),
        1,
        "only detached popup intersects this clip"
    );
    menu.set_open("file", false);
    let mut requests = IconRequestCollector::new(popup_bounds, 2.0);
    menu.collect_icon_requests(&mut requests);
    assert!(
        requests.is_empty(),
        "closed popup must not prepare resources"
    );
}

#[test]
fn menu_resource_replaces_glyph_and_disabled_fallback_uses_disabled_color() {
    let entry = NavigationMenuItem::new("open", "")
        .with_icon("old")
        .with_icon_ref(IconRef::from_static("test/open"))
        .disabled();
    assert!(entry.icon.is_none());
    let mut menu = Menu::new();
    menu.push(MenuEntry::Item(entry)).unwrap();
    menu.layout(Vec2::ZERO, Vec2::new(260.0, 80.0));
    let rect = menu_icon_bounds(&menu.rows[0], &menu.style);
    let mut font = crate::font::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    menu.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(
        mesh.vertices.iter().any(|vertex| {
            vertex.color == menu.style.disabled_text_color
                && vertex.pos.x >= rect.min.x - 1.0
                && vertex.pos.x <= rect.max.x + 1.0
        }),
        "missing registered resources still render a disabled-color fallback"
    );
}

#[test]
fn managed_menu_follows_runtime_theme() {
    let mut menu = Menu::new();
    menu.apply_theme(&Theme::light());
    assert_eq!(menu.style().background, Theme::light().palette.surface);
    assert_eq!(
        menu.style().selected_text_color,
        Theme::light().palette.accent
    );
}

#[test]
fn horizontal_submenu_uses_a_detached_popup_and_emits_leaf_command() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.style_mut().background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    menu.style_mut().popup_background = Color32::from_rgba_unmultiplied(20, 24, 31, 255);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件").with_children([
            MenuEntry::item("file.open", "打开"),
            MenuEntry::item("file.save", "保存"),
        ]),
    ))
    .unwrap();
    menu.layout(Vec2::ZERO, Vec2::new(400.0, 28.0));
    let trigger = menu.rows[0].bounds;
    let trigger_point = (trigger.min + trigger.max) * 0.5;

    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: trigger_point,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    let opened = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: trigger_point,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });
    assert_eq!(opened.open_changed, Some(("file".into(), true)));
    assert!(menu.overlay_descriptor().is_some());
    assert_eq!(
        menu.horizontal_popup.as_ref().unwrap().style().background,
        menu.style().popup_background
    );
    assert_eq!(
        menu.horizontal_popup
            .as_ref()
            .unwrap()
            .style()
            .background
            .a(),
        255
    );

    let leaf = menu.horizontal_popup.as_ref().unwrap().rows[0].bounds;
    let leaf_point = (leaf.min + leaf.max) * 0.5;
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: leaf_point,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: leaf_point,
            pressed: false,
            released: false,
        }),
        ..Default::default()
    });
    let activated = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: leaf_point,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });
    assert_eq!(activated.clicked.as_deref(), Some("file.open"));
    assert!(menu.overlay_descriptor().is_none());
}

#[test]
fn horizontal_popup_activates_leaf_on_release_when_host_consumed_press() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件")
            .with_children([MenuEntry::item("file.new", "创建项目")]),
    ))
    .unwrap();
    menu.layout(Vec2::ZERO, Vec2::new(400.0, 28.0));
    let trigger = menu.rows[0].bounds;
    let trigger_point = (trigger.min + trigger.max) * 0.5;
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: trigger_point,
            pressed: true,
            released: false,
        }),
        ..Default::default()
    });
    menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: trigger_point,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });

    let leaf = menu.horizontal_popup.as_ref().unwrap().rows[0].bounds;
    let activated = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: (leaf.min + leaf.max) * 0.5,
            pressed: false,
            released: true,
        }),
        ..Default::default()
    });

    assert_eq!(activated.clicked.as_deref(), Some("file.new"));
    assert!(menu.overlay_descriptor().is_none());
}

#[test]
fn horizontal_menu_uses_content_width_in_a_wider_title_bar_slot() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.push(MenuEntry::sub_menu("file", "文件")).unwrap();
    menu.push(MenuEntry::sub_menu("edit", "编辑")).unwrap();
    menu.layout(Vec2::ZERO, Vec2::new(500.0, 28.0));

    assert!(menu.bounds().width() < 500.0);
    assert_eq!(menu.bounds().width(), menu.preferred_size().x);
}

#[test]
fn scene_routes_horizontal_popup_leaf_back_to_the_menu_command_source() {
    let mut menu = Menu::new();
    menu.set_mode(MenuMode::Horizontal);
    menu.set_selectable(false);
    menu.push(MenuEntry::SubMenu(
        NavigationSubMenu::new("file", "文件")
            .with_children([MenuEntry::item("file.open", "打开")]),
    ))
    .unwrap();
    let menu_id = menu.id();
    let mut scene = UiScene::new(menu);
    let size = Vec2::new(480.0, 240.0);
    scene.update(size, UiInput::default());
    let trigger = scene.widget(menu_id).unwrap().bounds();
    let trigger_position = Vec2::new(trigger.min.x + 20.0, trigger.min.y + 14.0);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: trigger_position,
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
                position: trigger_position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let popup = scene
        .widget(menu_id)
        .and_then(|widget| widget.as_any().downcast_ref::<Menu>())
        .and_then(Menu::popup_bounds)
        .expect("horizontal submenu should open as a scene overlay");
    assert_eq!(scene.overlay_manager().entries().len(), 1);

    let item_position = Vec2::new(popup.min.x + 18.0, popup.min.y + 18.0);
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: item_position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let selected = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: item_position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    assert!(selected.actions.iter().any(|action| {
        action.source == menu_id
            && action.kind == UiActionKind::Activated
            && action.value == UiActionValue::Text("file.open".into())
    }));
}

#[test]
fn menu_hover_animates_via_interaction_motion_and_sleeps() {
    let mut menu = sample_menu();
    menu.layout(Vec2::ZERO, Vec2::new(200.0, 120.0));
    let row_center = (menu.rows[0].bounds.min + menu.rows[0].bounds.max) * 0.5;

    let _ = menu.update_interaction(EventState {
        pointer: Some(PointerState {
            position: row_center,
            pressed: false,
            released: false,
        }),
        ..EventState::default()
    });
    menu.advance_motion(0.0, MotionTheme::default());
    assert!(menu.widget_policy().needs_frame);

    assert!(menu.advance_motion(0.05, MotionTheme::default()));
    assert!(menu.hover_motion.hover() > 0.0 && menu.hover_motion.hover() < 1.0);

    menu.advance_motion(0.2, MotionTheme::default());
    assert_eq!(menu.hover_motion.hover(), 1.0);
    assert!(!menu.widget_policy().needs_frame);

    // 减少动效瞬切且不常驻重绘
    let _ = menu.update_interaction(EventState::default());
    menu.advance_motion(0.0, MotionTheme::reduced());
    assert_eq!(menu.hover_motion.hover(), 0.0);
    assert!(!menu.widget_policy().needs_frame);
}
