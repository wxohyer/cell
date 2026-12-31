use eui::{
    EventContext, OverlayDescriptor, OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy,
    OverlayWidget, PointerButton, PointerEventKind, Renderer, ShadowLevel, StrokeStyle,
    TabBarVisibility, ThemeMode, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase,
    UiKey, Widget,
};
use math::{Color32, CornerRadii, Rect, Vec2};

use super::SideBarHost;
use super::types::{SideBarHeaderAction, rect_contains};

const HEADER_BUTTON_SIZE: f32 = 22.0;
const HEADER_BUTTON_GAP: f32 = 2.0;
const HEADER_RIGHT_PADDING: f32 = 6.0;
const HEADER_LEFT_GAP: f32 = 4.0;
const OVERFLOW_MENU_MIN_WIDTH: f32 = 168.0;
const OVERFLOW_MENU_MAX_WIDTH: f32 = 240.0;
const OVERFLOW_MENU_ROW_HEIGHT: f32 = 26.0;
const OVERFLOW_MENU_PADDING: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HeaderControlLayout {
    pub(super) overflow: Option<Rect>,
    pub(super) maximize: Option<Rect>,
    pub(super) close: Option<Rect>,
}

impl HeaderControlLayout {
    pub(super) fn rect_for(self, action: SideBarHeaderAction) -> Option<Rect> {
        match action {
            SideBarHeaderAction::Overflow => self.overflow,
            SideBarHeaderAction::Maximize => self.maximize,
            SideBarHeaderAction::Close => self.close,
        }
    }

    pub(super) fn hit_test(self, position: Vec2) -> Option<SideBarHeaderAction> {
        for (action, rect) in [
            (SideBarHeaderAction::Overflow, self.overflow),
            (SideBarHeaderAction::Maximize, self.maximize),
            (SideBarHeaderAction::Close, self.close),
        ] {
            if rect.is_some_and(|r| rect_contains(r, position)) {
                return Some(action);
            }
        }
        None
    }
}

impl SideBarHost {
    /// 启用或禁用页签栏右侧的最大化（`[ ]`）与关闭（`×`）控制按钮；
    /// 溢出菜单按钮（`…`）在页签栏可见且页签发生水平溢出时自动显示。
    pub fn set_header_controls(&mut self, maximize_enabled: bool, close_enabled: bool) {
        if self.maximize_button_enabled != maximize_enabled
            || self.close_button_enabled != close_enabled
        {
            self.maximize_button_enabled = maximize_enabled;
            self.close_button_enabled = close_enabled;
            self.hovered_header_action = None;
            self.pressed_header_action = None;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn maximize_button_enabled(&self) -> bool {
        self.maximize_button_enabled
    }

    pub fn close_button_enabled(&self) -> bool {
        self.close_button_enabled
    }

    pub fn is_maximized(&self) -> bool {
        self.maximized
    }

    pub fn set_maximized(&mut self, maximized: bool) {
        if self.maximized != maximized {
            self.maximized = maximized;
            self.dirty = true;
        }
    }

    pub fn has_overflow_button(&self) -> bool {
        self.header_controls.overflow.is_some()
    }

    pub fn is_overflow_menu_open(&self) -> bool {
        self.overflow_menu_open
    }

    pub fn close_overflow_menu(&mut self) {
        if self.overflow_menu_open || self.hovered_overflow_item.is_some() {
            self.overflow_menu_open = false;
            self.hovered_overflow_item = None;
            self.dirty = true;
        }
    }

    pub fn header_action_bounds(&self, action: SideBarHeaderAction) -> Option<Rect> {
        self.header_controls.rect_for(action)
    }

    pub fn overflow_menu_bounds(&self) -> Option<Rect> {
        if !self.overflow_menu_open || self.pages.is_empty() {
            return None;
        }
        let anchor = self.header_controls.overflow?;
        let max_title_chars = self
            .pages
            .iter()
            .map(|page| page.title.chars().count())
            .max()
            .unwrap_or(8);
        let width = (max_title_chars as f32 * 7.2 + 44.0)
            .clamp(OVERFLOW_MENU_MIN_WIDTH, OVERFLOW_MENU_MAX_WIDTH);
        let height =
            self.pages.len() as f32 * OVERFLOW_MENU_ROW_HEIGHT + OVERFLOW_MENU_PADDING * 2.0;
        let max_x = anchor.max.x.max(self.bounds.min.x + width);
        let min_x = (max_x - width).max(self.bounds.min.x + 4.0);
        let min_y = anchor.max.y + 4.0;
        Some(Rect::from_min_max(
            Vec2::new(min_x, min_y),
            Vec2::new(min_x + width, min_y + height),
        ))
    }

    pub fn overflow_menu_item_bounds(&self, index: usize) -> Option<Rect> {
        if index >= self.pages.len() {
            return None;
        }
        let menu = self.overflow_menu_bounds()?;
        let min_y = menu.min.y + OVERFLOW_MENU_PADDING + index as f32 * OVERFLOW_MENU_ROW_HEIGHT;
        Some(Rect::from_min_max(
            Vec2::new(menu.min.x + OVERFLOW_MENU_PADDING, min_y),
            Vec2::new(
                menu.max.x - OVERFLOW_MENU_PADDING,
                min_y + OVERFLOW_MENU_ROW_HEIGHT,
            ),
        ))
    }

    pub(crate) fn take_pending_header_action(&mut self) -> Option<SideBarHeaderAction> {
        self.pending_header_action.take()
    }

    pub(super) fn layout_tabs_with_header_controls(&mut self, origin: Vec2, max_size: Vec2) {
        if self.tabs.tab_bar_visibility() != TabBarVisibility::Visible || self.toolbar.is_some() {
            self.tabs.set_tab_bar_trailing_inset(0.0);
            self.tabs.layout(origin, max_size);
            self.header_controls = HeaderControlLayout::default();
            self.close_overflow_menu();
            return;
        }

        let base_count =
            usize::from(self.maximize_button_enabled) + usize::from(self.close_button_enabled);
        let base_trailing = trailing_inset_for_buttons(base_count);
        self.tabs.set_tab_bar_trailing_inset(base_trailing);
        self.tabs.layout(origin, max_size);

        let show_overflow = self.tabs.has_tab_overflow() && !self.pages.is_empty();
        if show_overflow {
            let total_trailing = trailing_inset_for_buttons(base_count + 1);
            self.tabs.set_tab_bar_trailing_inset(total_trailing);
            self.tabs.layout(origin, max_size);
        } else if self.overflow_menu_open {
            self.overflow_menu_open = false;
            self.hovered_overflow_item = None;
        }

        let bar = self.tabs.tab_bar_bounds();
        if bar.width() <= f32::EPSILON || bar.height() <= f32::EPSILON {
            self.header_controls = HeaderControlLayout::default();
            return;
        }

        // 按钮在 1px 底边线之上垂直居中，自右向左依次排布：[...], [ ], ×
        let center_y = bar.min.y + (bar.height() - 1.0).max(0.0) * 0.5;
        let top_y = (center_y - HEADER_BUTTON_SIZE * 0.5).round();
        let mut cursor_right = bar.max.x - HEADER_RIGHT_PADDING;
        let mut next_rect = || -> Option<Rect> {
            let min_x = cursor_right - HEADER_BUTTON_SIZE;
            if min_x < bar.min.x {
                return None;
            }
            let rect = Rect::from_min_max(
                Vec2::new(min_x, top_y),
                Vec2::new(cursor_right, top_y + HEADER_BUTTON_SIZE),
            );
            cursor_right = min_x - HEADER_BUTTON_GAP;
            Some(rect)
        };

        let close = if self.close_button_enabled {
            next_rect()
        } else {
            None
        };
        let maximize = if self.maximize_button_enabled {
            next_rect()
        } else {
            None
        };
        let overflow = if show_overflow { next_rect() } else { None };
        self.header_controls = HeaderControlLayout {
            overflow,
            maximize,
            close,
        };
    }

    pub(super) fn render_header_controls(&self, renderer: &mut Renderer) {
        if self.tabs.tab_bar_visibility() != TabBarVisibility::Visible || self.toolbar.is_some() {
            return;
        }
        let hover_bg = match self.theme.mode {
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 16),
        };
        let pressed_bg = match self.theme.mode {
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 36),
            ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 28),
        };
        let muted = self.theme.palette.muted;
        let active_fg = self.theme.palette.text;

        for (action, rect) in [
            (SideBarHeaderAction::Overflow, self.header_controls.overflow),
            (SideBarHeaderAction::Maximize, self.header_controls.maximize),
            (SideBarHeaderAction::Close, self.header_controls.close),
        ] {
            let Some(rect) = rect else { continue };
            let is_pressed = self.pressed_header_action == Some(action);
            let is_hovered = self.hovered_header_action == Some(action);
            let is_open_overflow =
                action == SideBarHeaderAction::Overflow && self.overflow_menu_open;
            if is_pressed {
                renderer.draw_rounded_rect_aa(
                    rect,
                    CornerRadii::same(4.0),
                    Some(pressed_bg),
                    None,
                );
            } else if is_hovered || is_open_overflow {
                renderer.draw_rounded_rect_aa(rect, CornerRadii::same(4.0), Some(hover_bg), None);
            }
            let icon_color = if is_pressed || is_hovered || is_open_overflow {
                active_fg
            } else {
                muted
            };
            match action {
                SideBarHeaderAction::Overflow => draw_overflow_dots(renderer, rect, icon_color),
                SideBarHeaderAction::Maximize => {
                    draw_maximize_icon(renderer, rect, icon_color, self.maximized)
                }
                SideBarHeaderAction::Close => draw_close_icon(renderer, rect, icon_color),
            }
        }
    }

    pub(super) fn handle_header_and_overlay_event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
    ) -> bool {
        if self.overflow_menu_open {
            if let UiEventKind::Key(key) = &event.kind
                && key.key == UiKey::Escape
            {
                self.close_overflow_menu();
                ctx.request_paint();
                ctx.stop_propagation();
                return true;
            }
            if let UiEventKind::Pointer(pointer) = &event.kind {
                if let Some(menu_bounds) = self.overflow_menu_bounds()
                    && rect_contains(menu_bounds, pointer.position)
                {
                    let hovered = (0..self.pages.len()).find(|&idx| {
                        self.overflow_menu_item_bounds(idx)
                            .is_some_and(|r| rect_contains(r, pointer.position))
                    });
                    if self.hovered_overflow_item != hovered {
                        self.hovered_overflow_item = hovered;
                        ctx.request_paint();
                    }
                    if pointer.button == PointerButton::Primary
                        && pointer.kind == PointerEventKind::Up
                        && let Some(idx) = hovered
                    {
                        if let Some(key) = self.pages.get(idx).map(|p| p.key.clone()) {
                            self.set_active_key(&key);
                            ctx.request_layout();
                        }
                        self.close_overflow_menu();
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                    return true;
                }
                if pointer.kind == PointerEventKind::Down
                    && self
                        .header_controls
                        .overflow
                        .is_none_or(|r| !rect_contains(r, pointer.position))
                {
                    self.close_overflow_menu();
                    ctx.request_paint();
                } else if pointer.kind == PointerEventKind::Move
                    && self.hovered_overflow_item.is_some()
                {
                    self.hovered_overflow_item = None;
                    ctx.request_paint();
                }
            }
        }

        let UiEventKind::Pointer(pointer) = &event.kind else {
            return false;
        };
        if ctx.phase() == UiEventPhase::Capture
            && self.hovered_header_action.is_some()
            && matches!(
                pointer.kind,
                PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
            )
            && self.header_controls.hit_test(pointer.position).is_none()
        {
            self.hovered_header_action = None;
            if pointer.kind == PointerEventKind::Cancel {
                self.pressed_header_action = None;
            }
            self.dirty = true;
            ctx.request_paint();
            return false;
        }

        let hit = self.header_controls.hit_test(pointer.position);
        if hit.is_none()
            && self.pressed_header_action.is_none()
            && self.hovered_header_action.is_none()
        {
            return false;
        }

        match pointer.kind {
            PointerEventKind::Move | PointerEventKind::Enter => {
                if self.hovered_header_action != hit {
                    self.hovered_header_action = hit;
                    self.dirty = true;
                    ctx.request_paint();
                }
                if hit.is_some() {
                    ctx.stop_propagation();
                    return true;
                }
            }
            PointerEventKind::Leave | PointerEventKind::Cancel => {
                if self.hovered_header_action.is_some() || self.pressed_header_action.is_some() {
                    self.hovered_header_action = None;
                    self.pressed_header_action = None;
                    self.dirty = true;
                    ctx.request_paint();
                }
                if pointer.kind == PointerEventKind::Cancel {
                    ctx.release_pointer();
                }
            }
            PointerEventKind::Down if pointer.button == PointerButton::Primary => {
                if let Some(action) = hit {
                    self.pressed_header_action = Some(action);
                    self.hovered_header_action = Some(action);
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return true;
                }
            }
            PointerEventKind::Up if pointer.button == PointerButton::Primary => {
                if let Some(pressed) = self.pressed_header_action.take() {
                    ctx.release_pointer();
                    if hit == Some(pressed) {
                        match pressed {
                            SideBarHeaderAction::Overflow => {
                                self.overflow_menu_open = !self.overflow_menu_open;
                                self.hovered_overflow_item = None;
                                self.dirty = true;
                                ctx.request_paint();
                            }
                            SideBarHeaderAction::Maximize => {
                                self.close_overflow_menu();
                                self.pending_header_action = Some(SideBarHeaderAction::Maximize);
                                self.dirty = true;
                                ctx.emit_action_value(
                                    UiActionKind::Custom,
                                    UiActionValue::Text("side-bar-maximize-toggle".to_owned()),
                                );
                                ctx.request_paint();
                            }
                            SideBarHeaderAction::Close => {
                                self.close_overflow_menu();
                                self.pending_header_action = Some(SideBarHeaderAction::Close);
                                self.dirty = true;
                                ctx.emit_action_value(
                                    UiActionKind::Custom,
                                    UiActionValue::Text("side-bar-close".to_owned()),
                                );
                                ctx.request_paint();
                            }
                        }
                    } else {
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    // Allow Workbench bubble handler to process Maximize/Close pending actions;
                    // Overflow is fully handled locally inside SideBarHost.
                    if pressed == SideBarHeaderAction::Overflow {
                        ctx.stop_propagation();
                    }
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    pub(super) fn captures_header_or_menu_pointer(&self, position: Vec2) -> bool {
        if self
            .overflow_menu_bounds()
            .is_some_and(|menu| rect_contains(menu, position))
        {
            return true;
        }
        self.header_controls.hit_test(position).is_some()
    }
}

impl OverlayWidget for SideBarHost {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let bounds = self.overflow_menu_bounds()?;
        Some(OverlayDescriptor {
            kind: OverlayKind::Dropdown,
            bounds,
            pointer_policy: OverlayPointerPolicy::BlockWithin,
            dismiss_policy: OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        let Some(menu) = self.overflow_menu_bounds() else {
            return;
        };
        let palette = self.theme.palette;
        let radius = self.theme.metrics.overlay_corner_radius.min(6.0);
        let shadow = self.theme.shadow(ShadowLevel::Popup);
        renderer.draw_rounded_rect_with_shadow(
            menu,
            CornerRadii::same(radius),
            Some(palette.surface),
            Some(StrokeStyle::new(palette.border, 1.0)),
            Some(shadow),
        );
        let active_key = self.active_key();
        let hover_bg = match self.theme.mode {
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            ThemeMode::Light => Color32::from_rgba_unmultiplied(0, 0, 0, 14),
        };
        for (idx, page) in self.pages.iter().enumerate() {
            let Some(row) = self.overflow_menu_item_bounds(idx) else {
                continue;
            };
            let is_active = active_key == Some(page.key.as_str());
            let is_hovered = self.hovered_overflow_item == Some(idx);
            if is_hovered {
                renderer.draw_rounded_rect_aa(row, CornerRadii::same(4.0), Some(hover_bg), None);
            }
            if is_active {
                let dot_center = Vec2::new(row.min.x + 11.0, (row.min.y + row.max.y) * 0.5);
                renderer.draw_circle(dot_center, 2.5, Some(palette.accent), None);
            }
            let text_color = if is_active || is_hovered {
                palette.text
            } else if self.tabs.is_tab_overflowed(idx) {
                palette.text
            } else {
                palette.muted
            };
            renderer.draw_text(
                Vec2::new(row.min.x + 22.0, row.min.y + 6.5),
                &page.title,
                text_color,
                11.5,
                Some((row.width() - 28.0).max(0.0)),
            );
        }
    }
}

fn trailing_inset_for_buttons(count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    HEADER_LEFT_GAP
        + count as f32 * HEADER_BUTTON_SIZE
        + count.saturating_sub(1) as f32 * HEADER_BUTTON_GAP
        + HEADER_RIGHT_PADDING
}

fn draw_overflow_dots(renderer: &mut Renderer, rect: Rect, color: Color32) {
    let center = (rect.min + rect.max) * 0.5;
    let gap = 4.2;
    for offset in [-gap, 0.0, gap] {
        renderer.draw_circle(
            Vec2::new(center.x + offset, center.y),
            1.25,
            Some(color),
            None,
        );
    }
}

fn draw_maximize_icon(renderer: &mut Renderer, rect: Rect, color: Color32, maximized: bool) {
    let center = (rect.min + rect.max) * 0.5;
    let half = 5.0;
    let arm = 3.2;
    let stroke = StrokeStyle::new(color, 1.35);
    let x0 = center.x - half;
    let x1 = center.x + half;
    let y0 = center.y - half;
    let y1 = center.y + half;
    if !maximized {
        // Outward corner brackets `[ ]` (VS Code Maximize Secondary Side Bar).
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x0, y0 + arm),
                Vec2::new(x0, y0),
                Vec2::new(x0 + arm, y0),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x1 - arm, y0),
                Vec2::new(x1, y0),
                Vec2::new(x1, y0 + arm),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x0, y1 - arm),
                Vec2::new(x0, y1),
                Vec2::new(x0 + arm, y1),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x1 - arm, y1),
                Vec2::new(x1, y1),
                Vec2::new(x1, y1 - arm),
            ],
            stroke,
        );
    } else {
        // Inward corner brackets (VS Code Restore Secondary Side Bar).
        let ix0 = center.x - 1.5;
        let ix1 = center.x + 1.5;
        let iy0 = center.y - 1.5;
        let iy1 = center.y + 1.5;
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x0, iy0),
                Vec2::new(ix0, iy0),
                Vec2::new(ix0, y0),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(ix1, y0),
                Vec2::new(ix1, iy0),
                Vec2::new(x1, iy0),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(x0, iy1),
                Vec2::new(ix0, iy1),
                Vec2::new(ix0, y1),
            ],
            stroke,
        );
        renderer.draw_polyline_aa(
            &[
                Vec2::new(ix1, y1),
                Vec2::new(ix1, iy1),
                Vec2::new(x1, iy1),
            ],
            stroke,
        );
    }
}

fn draw_close_icon(renderer: &mut Renderer, rect: Rect, color: Color32) {
    let center = (rect.min + rect.max) * 0.5;
    let half = 4.6;
    let stroke = StrokeStyle::new(color, 1.35);
    renderer.draw_polyline_aa(
        &[
            Vec2::new(center.x - half, center.y - half),
            Vec2::new(center.x + half, center.y + half),
        ],
        stroke,
    );
    renderer.draw_polyline_aa(
        &[
            Vec2::new(center.x - half, center.y + half),
            Vec2::new(center.x + half, center.y - half),
        ],
        stroke,
    );
}
