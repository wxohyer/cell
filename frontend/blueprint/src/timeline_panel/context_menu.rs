//! 基于标准 `eui::ContextMenu` 的 Blender F-Curve 上下文菜单构建。

use super::*;
use eui::{MenuItem, MenuItemId};

fn handle_type_items(
    sel_key: Option<TimelineFloatKey>,
    actions: &mut Vec<(MenuItemId, MenuAction)>,
) -> Vec<MenuItem> {
    let cur = sel_key.map(|k| k.handle_right_type);
    TimelineHandleType::ALL
        .into_iter()
        .map(|ht| {
            let item = MenuItem::radio(
                format!("{} ({})", ht.label(), ht.english_label()),
                "handle_type",
                cur == Some(ht),
            );
            actions.push((item.id, MenuAction::SetHandleType(ht)));
            item
        })
        .collect()
}

fn interp_mode_items(
    modes: &[TimelineInterpMode],
    cur: Option<TimelineInterpMode>,
    actions: &mut Vec<(MenuItemId, MenuAction)>,
) -> Vec<MenuItem> {
    modes
        .iter()
        .map(|&mode| {
            let item = MenuItem::radio(
                format!("{} {}", mode.label(), mode.english_label()),
                "interp_mode",
                cur == Some(mode),
            );
            actions.push((item.id, MenuAction::SetInterpMode(mode)));
            item
        })
        .collect()
}

fn interpolation_items(
    sel_key: Option<TimelineFloatKey>,
    actions: &mut Vec<(MenuItemId, MenuAction)>,
) -> Vec<MenuItem> {
    let cur = sel_key.map(|k| k.interp);
    let mut items = vec![MenuItem::group_heading("插值")];
    items.extend(interp_mode_items(
        &TimelineInterpMode::INTERPOLATION_GROUP,
        cur,
        actions,
    ));
    items.push(MenuItem::separator());
    items.push(
        MenuItem::new("缓动 (按强度)").with_children(interp_mode_items(
            &TimelineInterpMode::EASING_GROUP,
            cur,
            actions,
        )),
    );
    items.push(
        MenuItem::new("动态效果").with_children(interp_mode_items(
            &TimelineInterpMode::DYNAMIC_GROUP,
            cur,
            actions,
        )),
    );
    items
}

fn easing_type_items(
    sel_key: Option<TimelineFloatKey>,
    actions: &mut Vec<(MenuItemId, MenuAction)>,
) -> Vec<MenuItem> {
    let cur = sel_key.map(|k| k.easing);
    TimelineEasingType::ALL
        .into_iter()
        .map(|easing| {
            let item = MenuItem::radio(
                format!("{} ({})", easing.label(), easing.english_label()),
                "easing_type",
                cur == Some(easing),
            );
            actions.push((item.id, MenuAction::SetEasingType(easing)));
            item
        })
        .collect()
}

pub(super) fn build_context_menu_items(
    s: &TimelinePanelState,
    submenu: ContextSubmenu,
) -> (Vec<MenuItem>, Vec<(MenuItemId, MenuAction)>) {
    let sel_key = s.selected_float_key();
    let has_key = s.selected_key.is_some();
    let has_float_key = sel_key.is_some();
    let has_clipboard = s.copied_key.is_some();
    let editable = !s.read_only;
    let mut actions = Vec::new();

    match submenu {
        ContextSubmenu::HandleType => {
            let mut items = vec![MenuItem::group_heading("手柄类型 Handle Type")];
            let mut children = handle_type_items(sel_key, &mut actions);
            for item in &mut children {
                item.enabled = editable && has_float_key;
            }
            items.extend(children);
            return (items, actions);
        }
        ContextSubmenu::Interpolation => {
            let mut items = interpolation_items(sel_key, &mut actions);
            for item in &mut items {
                if item.is_actionable() {
                    item.enabled = editable && has_float_key;
                }
            }
            return (items, actions);
        }
        ContextSubmenu::EasingType => {
            let mut items = vec![MenuItem::group_heading("缓动类型 Easing Type")];
            let mut children = easing_type_items(sel_key, &mut actions);
            for item in &mut children {
                item.enabled = editable && has_float_key;
            }
            items.extend(children);
            return (items, actions);
        }
        ContextSubmenu::None => {}
    }

    fn push_cmd(
        items: &mut Vec<MenuItem>,
        actions: &mut Vec<(MenuItemId, MenuAction)>,
        label: &str,
        shortcut: &str,
        enabled: bool,
        danger: bool,
        action: MenuAction,
    ) {
        let mut item = MenuItem::new(label)
            .with_shortcut(shortcut)
            .with_danger(danger);
        item.enabled = enabled;
        actions.push((item.id, action));
        items.push(item);
    }

    let mut items = vec![MenuItem::group_heading("F-Curve")];
    push_cmd(
        &mut items,
        &mut actions,
        "复制",
        "⌘C",
        has_float_key,
        false,
        MenuAction::CopyKey,
    );
    push_cmd(
        &mut items,
        &mut actions,
        "粘贴",
        "⌘V",
        editable && has_clipboard,
        false,
        MenuAction::PasteKey,
    );
    push_cmd(
        &mut items,
        &mut actions,
        "粘贴翻转",
        "⇧⌘V",
        editable && has_clipboard,
        false,
        MenuAction::PasteKeyFlipped,
    );
    items.push(MenuItem::separator());

    let mut handle_sub = MenuItem::new("手柄类型 Handle Type")
        .with_shortcut("V")
        .with_children(handle_type_items(sel_key, &mut actions));
    handle_sub.enabled = editable && has_float_key;
    items.push(handle_sub);

    let mut interp_sub = MenuItem::new("插值模式 Interpolation")
        .with_shortcut("T")
        .with_children(interpolation_items(sel_key, &mut actions));
    interp_sub.enabled = editable && has_float_key;
    items.push(interp_sub);

    let mut easing_sub = MenuItem::new("缓动类型 Easing Type")
        .with_shortcut("⌘E")
        .with_children(easing_type_items(sel_key, &mut actions));
    easing_sub.enabled = editable && has_float_key;
    items.push(easing_sub);

    items.push(MenuItem::separator());
    push_cmd(
        &mut items,
        &mut actions,
        "插入关键帧",
        "I",
        editable,
        false,
        MenuAction::InsertKeyAtClick,
    );
    push_cmd(
        &mut items,
        &mut actions,
        "复制关键帧 Duplicate",
        "⇧D",
        editable && has_key,
        false,
        MenuAction::DuplicateKey,
    );
    items.push(MenuItem::separator());
    push_cmd(
        &mut items,
        &mut actions,
        "删除关键帧",
        "Del",
        editable && has_key,
        true,
        MenuAction::DeleteKey,
    );

    (items, actions)
}
