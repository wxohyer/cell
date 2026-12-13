//! Blender F-Curve 三栏右键上下文菜单绘制与辅助几何。

use super::*;

impl BlueprintTimelinePanel {
    pub(super) fn render_context_menu(
        &self,
        r: &mut Renderer,
        s: &TimelinePanelState,
        menu: ContextMenuState,
    ) {
        let colors = self.colors;
        let mut mhits = self.menu_hits.borrow_mut();
        let mut mrects = self.menu_rects.borrow_mut();
        mhits.clear();
        mrects.clear();

        let sel_key = s.selected_float_key();
        let has_key = s.selected_key.is_some();
        let has_float_key = sel_key.is_some();
        let has_clipboard = s.copied_key.is_some();

        // 计算主菜单高度：Header + 3 items + sep + 3 submenus + sep + 2 items + sep + 1 item
        let total_h = MENU_HEADER_H + 9.0 * MENU_ITEM_H + 3.0 * MENU_SEP_H + 8.0;
        let max_x = (self.bounds.max.x - MENU_W - 6.0).max(self.bounds.min.x + 4.0);
        let max_y = (self.bounds.max.y - total_h - 6.0).max(self.bounds.min.y + 4.0);
        let ox = menu.anchor.x.clamp(self.bounds.min.x + 4.0, max_x);
        let oy = menu.anchor.y.clamp(self.bounds.min.y + 4.0, max_y);
        let main_rect = Rect::from_min_max(Vec2::new(ox, oy), Vec2::new(ox + MENU_W, oy + total_h));
        mrects.push(main_rect);

        // 阴影与面板背景
        draw_menu_panel_bg(colors, r, main_rect);

        // 标题栏 F-Curve
        r.draw_text(
            Vec2::new(main_rect.min.x + 12.0, main_rect.min.y + 5.0),
            "F-Curve",
            colors.muted(Color32::from_rgb(142, 148, 162)),
            11.0,
            None,
        );
        let mut y = main_rect.min.y + MENU_HEADER_H;
        draw_line(
            r,
            Vec2::new(main_rect.min.x + 6.0, y),
            Vec2::new(main_rect.max.x - 6.0, y),
            stroke(colors.border(Color32::from_rgb(52, 56, 66)), 1.0),
        );
        y += 3.0;

        let mut row_idx = 0usize;
        let mut submenu_trigger_y = y;

        let draw_row = |r: &mut Renderer,
                        mhits: &mut Vec<MenuHitRect>,
                        y: &mut f32,
                        row_idx: &mut usize,
                        label: &str,
                        shortcut: &str,
                        enabled: bool,
                        active_sub: bool,
                        action: MenuAction,
                        sub_trigger: Option<ContextSubmenu>| {
            let idx = *row_idx;
            *row_idx += 1;
            let row_rect = Rect::from_min_max(
                Vec2::new(main_rect.min.x + 4.0, *y),
                Vec2::new(main_rect.max.x - 4.0, *y + MENU_ITEM_H),
            );
            let hovered = menu.hovered_main == Some(idx) || active_sub;
            if hovered && enabled {
                r.draw_rounded_rect(
                    row_rect,
                    4.0,
                    Some(colors.selection(Color32::from_rgb(64, 96, 146))),
                    None,
                );
            }
            let fg = if !enabled {
                colors.muted(Color32::from_rgb(104, 110, 122))
            } else if hovered {
                colors.text(Color32::from_rgb(248, 250, 255))
            } else {
                colors.text(Color32::from_rgb(224, 228, 238))
            };
            r.draw_text(
                Vec2::new(row_rect.min.x + 10.0, row_rect.min.y + 5.0),
                label,
                fg,
                11.5,
                Some(row_rect.width() - 56.0),
            );
            if !shortcut.is_empty() {
                r.draw_text(
                    Vec2::new(row_rect.max.x - 42.0, row_rect.min.y + 5.5),
                    shortcut,
                    if hovered && enabled {
                        colors.text(Color32::from_rgb(220, 232, 252))
                    } else {
                        colors.muted(Color32::from_rgb(138, 144, 158))
                    },
                    10.5,
                    Some(40.0),
                );
            }
            if enabled {
                mhits.push(MenuHitRect {
                    rect: row_rect,
                    action,
                    is_submenu_trigger: sub_trigger,
                    main_row_index: Some(idx),
                });
            }
            *y += MENU_ITEM_H;
        };

        let draw_sep = |r: &mut Renderer, y: &mut f32| {
            let sy = *y + MENU_SEP_H * 0.5;
            draw_line(
                r,
                Vec2::new(main_rect.min.x + 8.0, sy),
                Vec2::new(main_rect.max.x - 8.0, sy),
                stroke(colors.border(Color32::from_rgb(52, 56, 66)), 1.0),
            );
            *y += MENU_SEP_H;
        };

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "复制",
            "⌘C",
            has_float_key,
            false,
            MenuAction::CopyKey,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "粘贴",
            "⌘V",
            !s.read_only && has_clipboard,
            false,
            MenuAction::PasteKey,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "粘贴翻转",
            "⇧⌘V",
            !s.read_only && has_clipboard,
            false,
            MenuAction::PasteKeyFlipped,
            None,
        );
        draw_sep(r, &mut y);

        if menu.submenu == ContextSubmenu::HandleType {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "手柄类型 Handle Type",
            "V ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::HandleType,
            MenuAction::OpenSubmenu(ContextSubmenu::HandleType),
            Some(ContextSubmenu::HandleType),
        );
        if menu.submenu == ContextSubmenu::Interpolation {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "插值模式 Interpolation",
            "T ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::Interpolation,
            MenuAction::OpenSubmenu(ContextSubmenu::Interpolation),
            Some(ContextSubmenu::Interpolation),
        );
        if menu.submenu == ContextSubmenu::EasingType {
            submenu_trigger_y = y;
        }
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "缓动类型 Easing Type",
            "⌘E ►",
            !s.read_only && has_float_key,
            menu.submenu == ContextSubmenu::EasingType,
            MenuAction::OpenSubmenu(ContextSubmenu::EasingType),
            Some(ContextSubmenu::EasingType),
        );
        draw_sep(r, &mut y);

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "插入关键帧",
            "I",
            !s.read_only,
            false,
            MenuAction::InsertKeyAtClick,
            None,
        );
        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "复制关键帧 Duplicate",
            "⇧D",
            !s.read_only && has_key,
            false,
            MenuAction::DuplicateKey,
            None,
        );
        draw_sep(r, &mut y);

        draw_row(
            r,
            &mut mhits,
            &mut y,
            &mut row_idx,
            "删除关键帧",
            "Del",
            !s.read_only && has_key,
            false,
            MenuAction::DeleteKey,
            None,
        );

        // 渲染展开的子菜单
        match menu.submenu {
            ContextSubmenu::None => {}
            ContextSubmenu::HandleType => {
                let sub_w = 168.0;
                let sub_h = TimelineHandleType::ALL.len() as f32 * MENU_ITEM_H + 8.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(colors, r, sub_rect);
                let cur_ht = sel_key.map(|k| k.handle_right_type);
                for (i, ht) in TimelineHandleType::ALL.into_iter().enumerate() {
                    let ry = sub_rect.min.y + 4.0 + i as f32 * MENU_ITEM_H;
                    let item_r = Rect::from_min_max(
                        Vec2::new(sub_rect.min.x + 4.0, ry),
                        Vec2::new(sub_rect.max.x - 4.0, ry + MENU_ITEM_H),
                    );
                    draw_curve_menu_row(
                        colors,
                        r,
                        item_r,
                        menu.hovered_item == Some(MenuAction::SetHandleType(ht)),
                        cur_ht == Some(ht),
                    );
                    draw_handle_menu_icon(colors, r, item_r, ht);
                    r.draw_text(
                        Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                        &format!("{} ({})", ht.label(), ht.english_label()),
                        colors.text(Color32::from_rgb(230, 234, 244)),
                        11.0,
                        Some(item_r.width() - 30.0),
                    );
                    mhits.push(MenuHitRect {
                        rect: item_r,
                        action: MenuAction::SetHandleType(ht),
                        is_submenu_trigger: None,
                        main_row_index: None,
                    });
                }
            }
            ContextSubmenu::Interpolation => {
                // Blender 三栏插值菜单：Interpolation | Easing (by strength) | Dynamic Effects
                let col_w = 140.0;
                let sub_w = col_w * 3.0 + 16.0;
                let max_rows = TimelineInterpMode::EASING_GROUP.len();
                let sub_h = MENU_HEADER_H + max_rows as f32 * MENU_ITEM_H + 10.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(colors, r, sub_rect);
                let cur_mode = sel_key.map(|k| k.interp);

                let columns: [(&str, &[TimelineInterpMode]); 3] = [
                    ("插值", &TimelineInterpMode::INTERPOLATION_GROUP),
                    ("缓动 (按强度)", &TimelineInterpMode::EASING_GROUP),
                    ("动态效果", &TimelineInterpMode::DYNAMIC_GROUP),
                ];
                for (ci, (header, items)) in columns.into_iter().enumerate() {
                    let cx = sub_rect.min.x + 6.0 + ci as f32 * (col_w + 2.0);
                    r.draw_text(
                        Vec2::new(cx + 8.0, sub_rect.min.y + 5.0),
                        header,
                        colors.muted(Color32::from_rgb(144, 152, 168)),
                        10.5,
                        Some(col_w - 8.0),
                    );
                    draw_line(
                        r,
                        Vec2::new(cx + 4.0, sub_rect.min.y + MENU_HEADER_H),
                        Vec2::new(cx + col_w - 4.0, sub_rect.min.y + MENU_HEADER_H),
                        stroke(colors.border(Color32::from_rgb(52, 56, 66)), 1.0),
                    );
                    for (ri, &mode) in items.iter().enumerate() {
                        let ry = sub_rect.min.y + MENU_HEADER_H + 4.0 + ri as f32 * MENU_ITEM_H;
                        let item_r = Rect::from_min_max(
                            Vec2::new(cx, ry),
                            Vec2::new(cx + col_w - 2.0, ry + MENU_ITEM_H),
                        );
                        draw_curve_menu_row(
                            colors,
                            r,
                            item_r,
                            menu.hovered_item == Some(MenuAction::SetInterpMode(mode)),
                            cur_mode == Some(mode),
                        );
                        draw_curve_menu_icon(colors, r, item_r, mode, TimelineEasingType::EaseIn);
                        r.draw_text(
                            Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                            &format!("{} {}", mode.label(), mode.english_label()),
                            colors.text(Color32::from_rgb(230, 234, 244)),
                            11.0,
                            Some(item_r.width() - 30.0),
                        );
                        mhits.push(MenuHitRect {
                            rect: item_r,
                            action: MenuAction::SetInterpMode(mode),
                            is_submenu_trigger: None,
                            main_row_index: None,
                        });
                    }
                }
            }
            ContextSubmenu::EasingType => {
                let sub_w = 186.0;
                let sub_h = TimelineEasingType::ALL.len() as f32 * MENU_ITEM_H + 8.0;
                let sub_rect =
                    place_submenu_rect(self.bounds, main_rect, submenu_trigger_y, sub_w, sub_h);
                mrects.push(sub_rect);
                draw_menu_panel_bg(colors, r, sub_rect);
                let cur_easing = sel_key.map(|k| k.easing);
                for (i, easing) in TimelineEasingType::ALL.into_iter().enumerate() {
                    let ry = sub_rect.min.y + 4.0 + i as f32 * MENU_ITEM_H;
                    let item_r = Rect::from_min_max(
                        Vec2::new(sub_rect.min.x + 4.0, ry),
                        Vec2::new(sub_rect.max.x - 4.0, ry + MENU_ITEM_H),
                    );
                    draw_curve_menu_row(
                        colors,
                        r,
                        item_r,
                        menu.hovered_item == Some(MenuAction::SetEasingType(easing)),
                        cur_easing == Some(easing),
                    );
                    draw_curve_menu_icon(colors, r, item_r, TimelineInterpMode::Quad, easing);
                    r.draw_text(
                        Vec2::new(item_r.min.x + 27.0, item_r.min.y + 5.0),
                        &format!("{} ({})", easing.label(), easing.english_label()),
                        colors.text(Color32::from_rgb(230, 234, 244)),
                        11.0,
                        Some(item_r.width() - 30.0),
                    );
                    mhits.push(MenuHitRect {
                        rect: item_r,
                        action: MenuAction::SetEasingType(easing),
                        is_submenu_trigger: None,
                        main_row_index: None,
                    });
                }
            }
        }
    }
}

pub(super) fn place_submenu_rect(bounds: Rect, main: Rect, trigger_y: f32, w: f32, h: f32) -> Rect {
    let right_x = main.max.x + 2.0;
    let x = if right_x + w <= bounds.max.x - 4.0 {
        right_x
    } else {
        (main.min.x - w - 2.0).max(bounds.min.x + 4.0)
    };
    let max_y = (bounds.max.y - h - 4.0).max(bounds.min.y + 4.0);
    let y = trigger_y.clamp(bounds.min.y + 4.0, max_y);
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + w, y + h))
}

pub(super) fn draw_menu_panel_bg(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    rect: Rect,
) {
    r.draw_rounded_rect(
        Rect::from_min_max(
            rect.min + Vec2::new(2.0, 3.0),
            rect.max + Vec2::new(2.0, 3.0),
        ),
        6.0,
        Some(colors.shadow(120)),
        None,
    );
    r.draw_rounded_rect(
        rect,
        6.0,
        Some(colors.surface(Color32::from_rgb(32, 34, 39))),
        Some(stroke(colors.border(Color32::from_rgb(66, 70, 82)), 1.0)),
    );
}

/// 悬停和当前关键帧设置分别显示，便于对照即将选择的类型。
pub(super) fn draw_curve_menu_row(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    row: Rect,
    hovered: bool,
    selected: bool,
) {
    if hovered || selected {
        let color = if hovered {
            colors.selection(Color32::from_rgb(60, 105, 161))
        } else {
            colors.elevated(Color32::from_rgb(48, 70, 103))
        };
        r.draw_rounded_rect(row, 4.0, Some(color), None);
    }
}

/// 图标直接展示 Cell 实际使用的插值或缓动曲线。
pub(super) fn draw_curve_menu_icon(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    row: Rect,
    interp: TimelineInterpMode,
    easing: TimelineEasingType,
) {
    let mut first = TimelineFloatKey::with_interp(0.0, 0.0, interp);
    first.easing = easing;
    let keys = [first, TimelineFloatKey::linear(1.0, 1.0)];
    let base = row.min + Vec2::new(7.0, 17.0);
    let mut previous = base;
    for step in 1..=16 {
        let t = f64::from(step) / 16.0;
        let y = sample_float_keys(&keys, t).clamp(-0.25, 1.25) as f32;
        let point = base + Vec2::new(14.0 * t as f32, -10.0 * y);
        draw_line(
            r,
            previous,
            point,
            stroke(colors.accent(Color32::from_rgb(154, 203, 248)), 1.15),
        );
        previous = point;
    }
}

/// 标出关键帧及两侧控制点，区分对齐、折线和自动手柄。
pub(super) fn draw_handle_menu_icon(
    colors: crate::blueprint_theme::CanvasColors,
    r: &mut Renderer,
    row: Rect,
    kind: TimelineHandleType,
) {
    let center = row.min + Vec2::new(14.0, 12.0);
    let (left, right) = match kind {
        TimelineHandleType::Free => (Vec2::new(-7., 4.), Vec2::new(7., 2.)),
        TimelineHandleType::Aligned => (Vec2::new(-7., 5.), Vec2::new(7., -5.)),
        TimelineHandleType::Vector => (Vec2::new(-7., 5.), Vec2::new(7., 5.)),
        TimelineHandleType::Auto => (Vec2::new(-6., 3.), Vec2::new(6., -3.)),
        TimelineHandleType::AutoClamped => (Vec2::new(-7., 0.), Vec2::new(7., 0.)),
    };
    let color = colors.tint(handle_type_color(kind));
    draw_line(r, center + left, center, stroke(color, 1.0));
    draw_line(r, center, center + right, stroke(color, 1.0));
    for point in [center + left, center, center + right] {
        r.draw_rounded_rect(
            Rect::from_min_max(point - Vec2::splat(1.5), point + Vec2::splat(1.5)),
            1.0,
            Some(color),
            None,
        );
    }
}
