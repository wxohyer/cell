//! 画布悬浮工具条（对齐/分布、缩放）与右键上下文菜单布局及命中逻辑。

use super::*;

impl AuthorView {
    pub(super) fn alignment_bar_layout(
        &self,
        s: &State,
    ) -> Option<(Rect, Vec<(UiAlignOp, Rect)>)> {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.read_only
            || s.busy
            || self.interaction.drag().is_some()
            || self.interaction.reorder_drag().is_some()
            || self.interaction.marquee().is_some_and(|m| m.active)
        {
            return None;
        }
        let geometry = s.preview.as_ref().and_then(|p| p.geometry())?;
        let movable_count = selected_move_roots(s)
            .into_iter()
            .filter(|(id, slot)| {
                matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
                    && geometry.nodes.get(id).is_some_and(|n| n.visible)
            })
            .count();
        if movable_count < 2 {
            return None;
        }
        let show_distribute = movable_count >= 3;
        let btn_w = 24.0;
        let btn_h = 22.0;
        let gap = 2.0;
        let pad_x = 5.0;
        let pad_y = 3.0;
        let sep_w = 7.0;
        let mut total_w = pad_x * 2.0
            + (UiAlignOp::ALIGN_OPS.len() as f32) * btn_w
            + ((UiAlignOp::ALIGN_OPS.len() - 1) as f32) * gap
            + sep_w;
        if show_distribute {
            total_w += sep_w
                + (UiAlignOp::DISTRIBUTE_OPS.len() as f32) * btn_w
                + ((UiAlignOp::DISTRIBUTE_OPS.len() - 1) as f32) * gap;
        }
        let bar_h = btn_h + pad_y * 2.0;
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE;
        let content_w = (self.bounds.max.x - content_min_x).max(0.0);
        if content_w < total_w + 8.0 || self.bounds.height() < CANVAS_RULER_SIZE + bar_h + 16.0 {
            return None;
        }
        let bar_min = Vec2::new(
            (content_min_x + (content_w - total_w) * 0.5).round(),
            (self.bounds.min.y + CANVAS_RULER_SIZE + 8.0).round(),
        );
        let bar_rect = Rect::from_min_max(bar_min, bar_min + Vec2::new(total_w, bar_h));
        let mut buttons = Vec::with_capacity(if show_distribute { 8 } else { 6 });
        let mut x = bar_min.x + pad_x;
        let y = bar_min.y + pad_y;
        for (i, op) in UiAlignOp::ALIGN_OPS.iter().copied().enumerate() {
            if i == 3 {
                x += sep_w;
            } else if i > 0 {
                x += gap;
            }
            buttons.push((
                op,
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + btn_w, y + btn_h)),
            ));
            x += btn_w;
        }
        if show_distribute {
            x += sep_w;
            for (i, op) in UiAlignOp::DISTRIBUTE_OPS.iter().copied().enumerate() {
                if i > 0 {
                    x += gap;
                }
                buttons.push((
                    op,
                    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + btn_w, y + btn_h)),
                ));
                x += btn_w;
            }
        }
        Some((bar_rect, buttons))
    }

    pub(super) fn hit_alignment_bar(&self, s: &State, screen_point: Vec2) -> Option<UiAlignOp> {
        let (bar_rect, buttons) = self.alignment_bar_layout(s)?;
        if screen_point.x < bar_rect.min.x
            || screen_point.x > bar_rect.max.x
            || screen_point.y < bar_rect.min.y
            || screen_point.y > bar_rect.max.y
        {
            return None;
        }
        buttons.into_iter().find_map(|(op, rect)| {
            (screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y)
                .then_some(op)
        })
    }


    /// 设计画布右下角的悬浮缩放控制条（- / 100% / + / 适应）。
    pub(super) fn zoom_bar_layout(
        &self,
        s: &State,
    ) -> Option<(Rect, [(ZoomBarButton, Rect); 4])> {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.document.is_none()
        {
            return None;
        }
        let pad_x = 5.0;
        let pad_y = 3.0;
        let btn_h = 22.0;
        let gap = 2.0;
        let sep_w = 7.0;
        let minus_w = 24.0;
        let pct_w = 50.0;
        let plus_w = 24.0;
        let fit_w = 36.0;
        let total_w = pad_x * 2.0 + minus_w + gap + pct_w + gap + plus_w + sep_w + fit_w;
        let bar_h = btn_h + pad_y * 2.0;
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE;
        let content_min_y = self.bounds.min.y + CANVAS_RULER_SIZE;
        if self.bounds.max.x - content_min_x < total_w + 16.0
            || self.bounds.max.y - content_min_y < bar_h + 16.0
        {
            return None;
        }
        let bar_max = Vec2::new(
            (self.bounds.max.x - 12.0).round(),
            (self.bounds.max.y - 12.0).round(),
        );
        let bar_min = bar_max - Vec2::new(total_w, bar_h);
        let bar_rect = Rect::from_min_max(bar_min, bar_max);
        let y = bar_min.y + pad_y;
        let mut x = bar_min.x + pad_x;
        let minus_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + minus_w, y + btn_h));
        x += minus_w + gap;
        let pct_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + pct_w, y + btn_h));
        x += pct_w + gap;
        let plus_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + plus_w, y + btn_h));
        x += plus_w + sep_w;
        let fit_rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + fit_w, y + btn_h));
        Some((
            bar_rect,
            [
                (ZoomBarButton::ZoomOut, minus_rect),
                (ZoomBarButton::ResetZoom, pct_rect),
                (ZoomBarButton::ZoomIn, plus_rect),
                (ZoomBarButton::FitCanvas, fit_rect),
            ],
        ))
    }

    pub(super) fn zoom_bar_contains(&self, s: &State, screen_point: Vec2) -> bool {
        let Some((bar_rect, _)) = self.zoom_bar_layout(s) else {
            return false;
        };
        screen_point.x >= bar_rect.min.x
            && screen_point.x <= bar_rect.max.x
            && screen_point.y >= bar_rect.min.y
            && screen_point.y <= bar_rect.max.y
    }

    pub(super) fn hit_zoom_bar(&self, s: &State, screen_point: Vec2) -> Option<ZoomBarButton> {
        let (bar_rect, buttons) = self.zoom_bar_layout(s)?;
        if screen_point.x < bar_rect.min.x
            || screen_point.x > bar_rect.max.x
            || screen_point.y < bar_rect.min.y
            || screen_point.y > bar_rect.max.y
        {
            return None;
        }
        buttons.into_iter().find_map(|(button, rect)| {
            (screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y)
                .then_some(button)
        })
    }


    /// 解析当前 Alt 间距测量模式下的（选中控件包围盒, 目标参考包围盒）。
    pub(super) fn open_context_menu(&mut self, s: &State, anchor: Vec2) {
        if !matches!(self.kind, Kind::Canvas)
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
        {
            self.interaction.clear();
            return;
        }
        let doc = s.document.as_ref();
        let non_root: Vec<UiNodeId> = doc
            .map(|d| {
                s.selected_nodes
                    .iter()
                    .copied()
                    .filter(|&id| id != d.root && d.nodes.contains_key(&id))
                    .collect()
            })
            .unwrap_or_default();
        let writable = !s.read_only && !s.busy;
        let mut items = Vec::new();

        if non_root.len() == 1 {
            let node = non_root[0];
            let is_visible = doc
                .and_then(|d| d.nodes.get(&node))
                .is_some_and(|n| n.visible);
            let (can_up, can_down) = doc
                .and_then(|d| {
                    let parent = d.parent_of(node)?;
                    let siblings = &d.nodes.get(&parent)?.children;
                    let idx = siblings.iter().position(|link| link.child == node)?;
                    Some((idx > 0, idx + 1 < siblings.len()))
                })
                .unwrap_or((false, false));

            items.push(CanvasContextItem {
                label: "复制节点".into(),
                action: CanvasContextAction::Clone(node),
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: if is_visible {
                    "隐藏控件".into()
                } else {
                    "显示控件".into()
                },
                action: CanvasContextAction::ToggleVisible {
                    visible: !is_visible,
                },
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "上移一层".into(),
                action: CanvasContextAction::MoveUp(node),
                enabled: writable && can_up,
                danger: false,
                separator_before: true,
            });
            items.push(CanvasContextItem {
                label: "下移一层".into(),
                action: CanvasContextAction::MoveDown(node),
                enabled: writable && can_down,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "置于顶层".into(),
                action: CanvasContextAction::BringToFront(node),
                enabled: writable && can_down,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "置于底层".into(),
                action: CanvasContextAction::SendToBack(node),
                enabled: writable && can_up,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "删除".into(),
                action: CanvasContextAction::Delete,
                enabled: writable,
                danger: true,
                separator_before: true,
            });
        } else if non_root.len() >= 2 {
            let any_visible = doc.is_some_and(|d| {
                non_root
                    .iter()
                    .any(|id| d.nodes.get(id).is_some_and(|n| n.visible))
            });
            items.push(CanvasContextItem {
                label: if any_visible {
                    "全部隐藏".into()
                } else {
                    "全部显示".into()
                },
                action: CanvasContextAction::ToggleVisible {
                    visible: !any_visible,
                },
                enabled: writable,
                danger: false,
                separator_before: false,
            });
            let movable_count = s
                .preview
                .as_ref()
                .and_then(|p| p.geometry())
                .map(|geometry| {
                    selected_move_roots(s)
                        .into_iter()
                        .filter(|(id, slot)| {
                            matches!(slot, StoredSlot::Anchor { .. } | StoredSlot::Canvas { .. })
                                && geometry.nodes.get(id).is_some_and(|n| n.visible)
                        })
                        .count()
                })
                .unwrap_or(0);
            if movable_count >= 2 {
                for (i, op) in UiAlignOp::ALIGN_OPS.iter().copied().enumerate() {
                    items.push(CanvasContextItem {
                        label: op.label().into(),
                        action: CanvasContextAction::Align(op),
                        enabled: writable,
                        danger: false,
                        separator_before: i == 0,
                    });
                }
                if movable_count >= 3 {
                    for (i, op) in UiAlignOp::DISTRIBUTE_OPS.iter().copied().enumerate() {
                        items.push(CanvasContextItem {
                            label: op.label().into(),
                            action: CanvasContextAction::Align(op),
                            enabled: writable,
                            danger: false,
                            separator_before: i == 0,
                        });
                    }
                }
            }
            items.push(CanvasContextItem {
                label: format!("删除选中 ({})", non_root.len()),
                action: CanvasContextAction::Delete,
                enabled: writable,
                danger: true,
                separator_before: true,
            });
        } else {
            items.push(CanvasContextItem {
                label: "适应画布".into(),
                action: CanvasContextAction::FitCanvas,
                enabled: true,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: "重置缩放 100%".into(),
                action: CanvasContextAction::ResetZoom,
                enabled: (s.canvas.zoom - 1.0).abs() > 0.001,
                danger: false,
                separator_before: false,
            });
            items.push(CanvasContextItem {
                label: if s.canvas.show_layout_bounds {
                    "隐藏布局边框".into()
                } else {
                    "显示布局边框".into()
                },
                action: CanvasContextAction::ToggleLayoutBounds,
                enabled: true,
                danger: false,
                separator_before: true,
            });
        }

        self.interaction = CanvasInteraction::ContextMenu(CanvasContextMenu {
            anchor,
            items,
            hovered_index: None,
        });
        self.local_dirty = true;
    }

    pub(super) fn context_menu_layout(&self) -> Option<(Rect, Vec<Rect>)> {
        let menu = self.interaction.context_menu()?;
        if menu.items.is_empty() {
            return None;
        }
        let menu_w = 156.0;
        let pad_x = 4.0;
        let pad_y = 4.0;
        let row_h = 24.0;
        let sep_h = 7.0;
        let mut total_h = pad_y * 2.0;
        for (i, item) in menu.items.iter().enumerate() {
            if item.separator_before && i > 0 {
                total_h += sep_h;
            }
            total_h += row_h;
        }
        let content_min_x = self.bounds.min.x + CANVAS_RULER_SIZE + 4.0;
        let content_min_y = self.bounds.min.y + CANVAS_RULER_SIZE + 4.0;
        let max_x = (self.bounds.max.x - menu_w - 4.0).max(content_min_x);
        let max_y = (self.bounds.max.y - total_h - 4.0).max(content_min_y);
        let origin = Vec2::new(
            menu.anchor.x.clamp(content_min_x, max_x).round(),
            menu.anchor.y.clamp(content_min_y, max_y).round(),
        );
        let menu_rect = Rect::from_min_max(origin, origin + Vec2::new(menu_w, total_h));
        let mut rows = Vec::with_capacity(menu.items.len());
        let mut y = origin.y + pad_y;
        for (i, item) in menu.items.iter().enumerate() {
            if item.separator_before && i > 0 {
                y += sep_h;
            }
            rows.push(Rect::from_min_max(
                Vec2::new(origin.x + pad_x, y),
                Vec2::new(origin.x + menu_w - pad_x, y + row_h),
            ));
            y += row_h;
        }
        Some((menu_rect, rows))
    }

    pub(super) fn hit_context_menu(&self, screen_point: Vec2) -> Option<usize> {
        let (menu_rect, rows) = self.context_menu_layout()?;
        if screen_point.x < menu_rect.min.x
            || screen_point.x > menu_rect.max.x
            || screen_point.y < menu_rect.min.y
            || screen_point.y > menu_rect.max.y
        {
            return None;
        }
        rows.iter().position(|rect| {
            screen_point.x >= rect.min.x
                && screen_point.x <= rect.max.x
                && screen_point.y >= rect.min.y
                && screen_point.y <= rect.max.y
        })
    }


}
