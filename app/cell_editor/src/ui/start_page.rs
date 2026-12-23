//! 类 VS Code 的编辑器开始页面（Start / Recent），在无打开文档时自动显示，也可随时通过帮助菜单重新打开。

use super::*;
use cell_project::ProjectLocator;
use eui::{
    BoundedSemanticsWidget, CursorIcon, DeclarativeError, EventContext, FocusPolicy, FontRequest,
    FontRole, FontWeight, IconRef, IconRequestCollector, LayoutConstraints, LayoutParticipation,
    PointerButton, PointerEventKind, Renderer, SemanticsAction, SemanticsBudget,
    SemanticsSnapshotError, StrokeStyle, Theme, ThemePalette, UiAction, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey, Widget, WidgetFactoryRegistry,
    WidgetId, WidgetInvalidation, WidgetLayoutCapability, WidgetLayoutDescriptor, WidgetPolicy,
    WidgetSemantics, WidgetSurface, WidgetUpdate, WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::any::Any;
use uuid::Uuid;

const DEFAULT_RECENT_LIMIT: usize = 5;
const MAX_CONTENT_WIDTH: f32 = 760.0;
const ACTION_ROW_HEIGHT: f32 = 30.0;
const ACTION_ROW_GAP: f32 = 4.0;
const RECENT_ROW_HEIGHT: f32 = 28.0;
const RECENT_ROW_GAP: f32 = 2.0;
const ICON_SIZE: f32 = 16.0;
const ROW_PADDING_X: f32 = 8.0;
const DISMISS_BUTTON_WIDTH: f32 = 96.0;
const DISMISS_BUTTON_HEIGHT: f32 = 28.0;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct StartPageActionItem {
    pub(super) command: String,
    project_action: bool,
    pub(super) label: String,
    pub(super) icon: &'static str,
    pub(super) shortcut: Option<String>,
    pub(super) enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct StartPageRecentItem {
    pub(super) command: String,
    pub(super) name: String,
    pub(super) location: String,
    pub(super) is_current: bool,
    pub(super) enabled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StartPageTarget {
    Dismiss,
    Action(usize),
    Recent(usize),
    ToggleMore,
}

struct LayoutMetrics {
    content_left: f32,
    content_width: f32,
    top_padding: f32,
    header_y: f32,
    dismiss_rect: Option<Rect>,
    start_heading_y: f32,
    action_rects: Vec<Rect>,
    recent_heading_y: f32,
    recent_rects: Vec<Rect>,
    more_rect: Option<Rect>,
    empty_recent_y: Option<f32>,
    total_content_height: f32,
}

impl LayoutMetrics {
    fn action_icon_rect(&self, row: Rect) -> Rect {
        let min = Vec2::new(
            row.min.x + ROW_PADDING_X,
            row.min.y + (row.height() - ICON_SIZE) * 0.5,
        );
        Rect::from_min_max(min, min + Vec2::splat(ICON_SIZE))
    }
}

pub(super) struct StartPage {
    id: WidgetId,
    palette: ThemePalette,
    corner_radius: f32,
    actions: Vec<StartPageActionItem>,
    recent: Vec<StartPageRecentItem>,
    recent_expanded: bool,
    can_dismiss: bool,
    scroll_y: f32,
    hovered: Option<StartPageTarget>,
    pressed: Option<StartPageTarget>,
    bounds: Rect,
    dirty: bool,
}

impl StartPage {
    pub(super) fn new() -> Self {
        let theme = Theme::default();
        Self {
            id: Uuid::new_v4(),
            palette: theme.palette,
            corner_radius: theme.metrics.corner_radius,
            actions: Vec::new(),
            recent: Vec::new(),
            recent_expanded: false,
            can_dismiss: false,
            scroll_y: 0.0,
            hovered: None,
            pressed: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    pub(super) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
        registry.register("StartPage", |_element, _| Ok(Box::new(Self::new())))?;
        registry.register_layout_descriptor(
            "StartPage",
            WidgetLayoutDescriptor {
                capability: WidgetLayoutCapability::Slot,
                participation: Some(LayoutParticipation::Flow),
                ..Default::default()
            },
        )
    }

    pub(super) fn set_data(
        &mut self,
        actions: Vec<StartPageActionItem>,
        recent: Vec<StartPageRecentItem>,
        can_dismiss: bool,
    ) -> bool {
        if self.actions == actions && self.recent == recent && self.can_dismiss == can_dismiss {
            return false;
        }
        self.actions = actions;
        self.recent = recent;
        self.can_dismiss = can_dismiss;
        if self.recent.len() <= DEFAULT_RECENT_LIMIT {
            self.recent_expanded = false;
        }
        self.hovered = None;
        self.pressed = None;
        self.clamp_scroll();
        self.dirty = true;
        true
    }

    pub(super) fn set_can_dismiss(&mut self, can_dismiss: bool) -> bool {
        if self.can_dismiss == can_dismiss {
            return false;
        }
        self.can_dismiss = can_dismiss;
        if !can_dismiss && self.hovered == Some(StartPageTarget::Dismiss) {
            self.hovered = None;
        }
        if !can_dismiss && self.pressed == Some(StartPageTarget::Dismiss) {
            self.pressed = None;
        }
        self.dirty = true;
        true
    }

    fn visible_recent_count(&self) -> usize {
        if self.recent_expanded {
            self.recent.len()
        } else {
            self.recent.len().min(DEFAULT_RECENT_LIMIT)
        }
    }

    fn compute_layout(&self) -> LayoutMetrics {
        let width = self.bounds.width().max(0.0);
        let height = self.bounds.height().max(0.0);
        let horizontal_margin = if width > MAX_CONTENT_WIDTH + 72.0 {
            ((width - MAX_CONTENT_WIDTH) * 0.35).clamp(36.0, 120.0)
        } else {
            36.0f32.min((width * 0.08).max(16.0))
        };
        let content_width = (width - horizontal_margin * 2.0)
            .clamp(220.0, MAX_CONTENT_WIDTH)
            .min((width - 24.0).max(0.0));
        let content_left = self.bounds.min.x + horizontal_margin;
        let top_padding = if height < 460.0 { 26.0 } else { 48.0 };

        let mut y = self.bounds.min.y + top_padding - self.scroll_y;
        let header_y = y;
        let dismiss_rect = self.can_dismiss.then(|| {
            let right = (content_left + content_width).min(self.bounds.max.x - 16.0);
            let left = (right - DISMISS_BUTTON_WIDTH).max(content_left);
            Rect::from_min_max(
                Vec2::new(left, header_y + 2.0),
                Vec2::new(right, header_y + 2.0 + DISMISS_BUTTON_HEIGHT),
            )
        });
        y += 66.0;

        let start_heading_y = y;
        y += 32.0;

        let mut action_rects = Vec::with_capacity(self.actions.len());
        const COLUMN_GAP: f32 = 36.0;
        const MIN_COLUMN_WIDTH: f32 = 220.0;
        let split = content_width >= 2.0 * MIN_COLUMN_WIDTH + COLUMN_GAP
            && self.actions.iter().any(|item| item.project_action);
        let action_width = if split {
            (content_width - COLUMN_GAP) * 0.5
        } else {
            content_width.min(460.0)
        };
        let mut next_y = [y; 2];
        for item in &self.actions {
            let column = usize::from(split && item.project_action);
            let left = content_left + column as f32 * (action_width + COLUMN_GAP);
            let top = next_y[column];
            action_rects.push(Rect::from_min_max(
                Vec2::new(left - ROW_PADDING_X, top),
                Vec2::new(left + action_width, top + ACTION_ROW_HEIGHT),
            ));
            next_y[column] += ACTION_ROW_HEIGHT + ACTION_ROW_GAP;
        }
        y = next_y[0].max(next_y[1]);

        y += 26.0;
        let recent_heading_y = y;
        y += 32.0;

        let visible_recent = self.visible_recent_count();
        let mut recent_rects = Vec::with_capacity(visible_recent);
        let mut empty_recent_y = None;
        let mut more_rect = None;

        if self.recent.is_empty() {
            empty_recent_y = Some(y);
            y += 28.0;
        } else {
            for _ in 0..visible_recent {
                let rect = Rect::from_min_max(
                    Vec2::new(content_left - ROW_PADDING_X, y),
                    Vec2::new(content_left + content_width, y + RECENT_ROW_HEIGHT),
                );
                recent_rects.push(rect);
                y += RECENT_ROW_HEIGHT + RECENT_ROW_GAP;
            }
            if self.recent.len() > DEFAULT_RECENT_LIMIT {
                y += 4.0;
                more_rect = Some(Rect::from_min_max(
                    Vec2::new(content_left - ROW_PADDING_X, y),
                    Vec2::new(content_left + 120.0, y + 26.0),
                ));
                y += 26.0;
            }
        }

        let bottom_padding = 40.0;
        let total_content_height = (y + self.scroll_y - self.bounds.min.y) + bottom_padding;

        LayoutMetrics {
            content_left,
            content_width,
            top_padding,
            header_y,
            dismiss_rect,
            start_heading_y,
            action_rects,
            recent_heading_y,
            recent_rects,
            more_rect,
            empty_recent_y,
            total_content_height,
        }
    }

    fn max_scroll(&self) -> f32 {
        let layout = self.compute_layout();
        (layout.total_content_height - self.bounds.height()).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        self.scroll_y = self.scroll_y.clamp(0.0, max);
    }

    fn hit_test(&self, point: Vec2) -> Option<StartPageTarget> {
        if !contains_point(self.bounds, point) {
            return None;
        }
        let layout = self.compute_layout();
        if let Some(rect) = layout.dismiss_rect
            && contains_point(rect, point)
        {
            return Some(StartPageTarget::Dismiss);
        }
        for (index, rect) in layout.action_rects.iter().enumerate() {
            if self.actions[index].enabled && contains_point(*rect, point) {
                return Some(StartPageTarget::Action(index));
            }
        }
        for (index, rect) in layout.recent_rects.iter().enumerate() {
            if self.recent[index].enabled && contains_point(*rect, point) {
                return Some(StartPageTarget::Recent(index));
            }
        }
        if let Some(rect) = layout.more_rect
            && contains_point(rect, point)
        {
            return Some(StartPageTarget::ToggleMore);
        }
        None
    }

    fn activate_target(&mut self, ctx: &mut EventContext<'_>, target: StartPageTarget) {
        match target {
            StartPageTarget::Dismiss => {
                ctx.emit_action_value(
                    UiActionKind::Activated,
                    UiActionValue::Text("start.dismiss".into()),
                );
            }
            StartPageTarget::Action(index) => {
                if let Some(item) = self.actions.get(index)
                    && item.enabled
                {
                    ctx.emit_action_value(
                        UiActionKind::Activated,
                        UiActionValue::Text(item.command.clone()),
                    );
                }
            }
            StartPageTarget::Recent(index) => {
                if let Some(item) = self.recent.get(index)
                    && item.enabled
                {
                    ctx.emit_action_value(
                        UiActionKind::Activated,
                        UiActionValue::Text(item.command.clone()),
                    );
                }
            }
            StartPageTarget::ToggleMore => {
                self.recent_expanded = !self.recent_expanded;
                self.clamp_scroll();
                self.dirty = true;
                ctx.request_paint();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn action_items(&self) -> &[StartPageActionItem] {
        &self.actions
    }

    #[cfg(test)]
    pub(super) fn recent_items(&self) -> &[StartPageRecentItem] {
        &self.recent
    }

    #[cfg(test)]
    pub(super) fn visible_recent_len(&self) -> usize {
        self.visible_recent_count()
    }

    #[cfg(test)]
    pub(super) fn can_dismiss(&self) -> bool {
        self.can_dismiss
    }

    #[cfg(test)]
    pub(super) fn toggle_more_center(&self) -> Option<Vec2> {
        self.compute_layout()
            .more_rect
            .map(|r| (r.min + r.max) * 0.5)
    }

    #[cfg(test)]
    pub(super) fn action_center(&self, command: &str) -> Option<Vec2> {
        let layout = self.compute_layout();
        self.actions
            .iter()
            .position(|item| item.command == command)
            .and_then(|idx| layout.action_rects.get(idx))
            .map(|r| (r.min + r.max) * 0.5)
    }

    #[cfg(test)]
    pub(super) fn recent_center(&self, index: usize) -> Option<Vec2> {
        self.compute_layout()
            .recent_rects
            .get(index)
            .map(|r| (r.min + r.max) * 0.5)
    }

    #[cfg(test)]
    pub(super) fn dismiss_center(&self) -> Option<Vec2> {
        self.compute_layout()
            .dismiss_rect
            .map(|r| (r.min + r.max) * 0.5)
    }
}

fn contains_point(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

fn truncate_to_width(
    renderer: &mut Renderer,
    text: &str,
    font_size: f32,
    request: &FontRequest,
    max_width: f32,
) -> String {
    if max_width <= 12.0 {
        return String::new();
    }
    let full = renderer.layout_text_with_request(text, font_size, Vec2::ZERO, None, request);
    if full.bounds.width() <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        let layout =
            renderer.layout_text_with_request(&candidate, font_size, Vec2::ZERO, None, request);
        if layout.bounds.width() <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_owned()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

impl Widget for StartPage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                let target = if matches!(
                    pointer.kind,
                    PointerEventKind::Leave | PointerEventKind::Cancel
                ) {
                    None
                } else {
                    self.hit_test(pointer.position)
                };
                if self.hovered != target {
                    self.hovered = target;
                    self.dirty = true;
                    ctx.request_paint();
                }
                ctx.set_cursor_icon(if target.is_some() {
                    CursorIcon::Pointer
                } else {
                    CursorIcon::Default
                });
                if pointer.button != PointerButton::Primary {
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down => {
                        if let Some(hit) = target {
                            self.pressed = Some(hit);
                            self.dirty = true;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.request_paint();
                        }
                    }
                    PointerEventKind::Up => {
                        let activate = self.pressed.filter(|pressed| Some(*pressed) == target);
                        if self.pressed.is_some() {
                            self.pressed = None;
                            self.dirty = true;
                            ctx.release_pointer();
                            ctx.request_paint();
                        }
                        if let Some(hit) = activate {
                            self.activate_target(ctx, hit);
                        }
                    }
                    PointerEventKind::Cancel => {
                        if self.pressed.is_some() {
                            self.pressed = None;
                            self.dirty = true;
                            ctx.release_pointer();
                            ctx.request_paint();
                        }
                    }
                    _ => {}
                }
            }
            UiEventKind::Wheel(wheel) => {
                let max = self.max_scroll();
                if max > 0.0 && wheel.delta.y.abs() > 0.01 {
                    let next = (self.scroll_y - wheel.delta.y).clamp(0.0, max);
                    if (next - self.scroll_y).abs() > 0.01 {
                        self.scroll_y = next;
                        self.hovered = self.hit_test(wheel.position);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                }
            }
            UiEventKind::TouchpadScroll {
                position, delta, ..
            } => {
                let max = self.max_scroll();
                if max > 0.0 && delta.y.abs() > 0.01 {
                    let next = (self.scroll_y - delta.y).clamp(0.0, max);
                    if (next - self.scroll_y).abs() > 0.01 {
                        self.scroll_y = next;
                        self.hovered = self.hit_test(*position);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key) if key.key == UiKey::Escape && self.can_dismiss => {
                self.activate_target(ctx, StartPageTarget::Dismiss);
                ctx.stop_propagation();
            }
            _ => {}
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 480.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(Vec2::new(
            constraints
                .max
                .x
                .is_finite()
                .then_some(constraints.max.x)
                .unwrap_or(640.0),
            constraints
                .max
                .y
                .is_finite()
                .then_some(constraints.max.y)
                .unwrap_or(480.0),
        ))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + max_size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let palette = self.palette;
        renderer.draw_rect(self.bounds, Some(palette.canvas), None);
        renderer.push_clip(self.bounds);

        let layout = self.compute_layout();
        let _ = layout.top_padding;
        let row_radii = CornerRadii::same(self.corner_radius.max(5.0));
        let hover_bg = palette.elevated;
        let pressed_bg = with_alpha(palette.accent, 34);

        let title_font = FontRequest::role(FontRole::Ui).with_weight(FontWeight::SEMIBOLD);
        let section_font = FontRequest::role(FontRole::Ui).with_weight(FontWeight::SEMIBOLD);
        let medium_font = FontRequest::role(FontRole::Ui).with_weight(FontWeight::SEMIBOLD);
        let regular_font = FontRequest::role(FontRole::Ui).with_weight(FontWeight::REGULAR);

        // 1) 顶部品牌标题
        let title_layout = renderer.layout_text_with_request(
            "Cell Editor",
            24.0,
            Vec2::new(layout.content_left, layout.header_y),
            None,
            &title_font,
        );
        let _ = renderer.draw_text_layout(&title_layout, palette.text);

        let subtitle_layout = renderer.layout_text_with_request(
            "场景、UI 与蓝图一体化工作台",
            12.5,
            Vec2::new(layout.content_left, layout.header_y + 32.0),
            None,
            &regular_font,
        );
        let _ = renderer.draw_text_layout(&subtitle_layout, palette.muted);

        // 可选“返回编辑器”按钮（仅当后台存在已打开标签页时显示）
        if let Some(rect) = layout.dismiss_rect {
            let is_hovered = self.hovered == Some(StartPageTarget::Dismiss);
            let is_pressed = self.pressed == Some(StartPageTarget::Dismiss);
            let fill = if is_pressed {
                pressed_bg
            } else if is_hovered {
                hover_bg
            } else {
                palette.surface
            };
            renderer.draw_rounded_rect_aa(
                rect,
                row_radii,
                Some(fill),
                Some(StrokeStyle::new(
                    if is_hovered {
                        palette.accent
                    } else {
                        palette.border
                    },
                    1.0,
                )),
            );
            let mut btn_text = renderer.layout_text_with_request(
                "返回编辑器",
                12.0,
                Vec2::new(rect.min.x, rect.min.y),
                None,
                &medium_font,
            );
            let dx =
                rect.min.x + (rect.width() - btn_text.bounds.width()) * 0.5 - btn_text.bounds.min.x;
            let dy = rect.min.y + (rect.height() - btn_text.bounds.height()) * 0.5
                - btn_text.bounds.min.y;
            for glyph in &mut btn_text.glyphs {
                glyph.rect.min += Vec2::new(dx, dy);
                glyph.rect.max += Vec2::new(dx, dy);
            }
            let _ = renderer.draw_text_layout(
                &btn_text,
                if is_hovered {
                    palette.text
                } else {
                    palette.muted
                },
            );
        }

        // 2) “开始”区块
        let start_heading = renderer.layout_text_with_request(
            "开始",
            17.0,
            Vec2::new(layout.content_left, layout.start_heading_y),
            None,
            &section_font,
        );
        let _ = renderer.draw_text_layout(&start_heading, palette.text);

        for (index, (item, rect)) in self.actions.iter().zip(&layout.action_rects).enumerate() {
            let target = StartPageTarget::Action(index);
            let is_hovered = item.enabled && self.hovered == Some(target);
            let is_pressed = item.enabled && self.pressed == Some(target);
            if is_pressed {
                renderer.draw_rounded_rect_aa(*rect, row_radii, Some(pressed_bg), None);
            } else if is_hovered {
                renderer.draw_rounded_rect_aa(*rect, row_radii, Some(hover_bg), None);
            }
            let fg = if !item.enabled {
                with_alpha(palette.muted, 150)
            } else {
                palette.accent
            };
            let icon_rect = layout.action_icon_rect(*rect);
            renderer.draw_icon(&IconRef::from_static(item.icon), icon_rect, fg);

            let label_x = icon_rect.max.x + 10.0;
            let label_y = rect.min.y + (rect.height() - 16.0) * 0.5;
            let label_layout = renderer.layout_text_with_request(
                &item.label,
                13.5,
                Vec2::new(label_x, label_y),
                None,
                &medium_font,
            );
            let _ = renderer.draw_text_layout(&label_layout, fg);

            if let Some(shortcut) = &item.shortcut {
                let mut sc_layout = renderer.layout_text_with_request(
                    shortcut,
                    11.5,
                    Vec2::new(rect.max.x, rect.min.y + (rect.height() - 14.0) * 0.5),
                    None,
                    &regular_font,
                );
                let sc_dx = (rect.max.x - 10.0 - sc_layout.bounds.width()) - sc_layout.bounds.min.x;
                if sc_layout.bounds.min.x + sc_dx > label_x + label_layout.bounds.width() + 16.0 {
                    for glyph in &mut sc_layout.glyphs {
                        glyph.rect.min.x += sc_dx;
                        glyph.rect.max.x += sc_dx;
                    }
                    let _ = renderer.draw_text_layout(
                        &sc_layout,
                        if is_hovered {
                            palette.muted
                        } else {
                            with_alpha(palette.muted, 170)
                        },
                    );
                }
            }
        }

        // 3) “最近打开”区块
        let recent_heading = renderer.layout_text_with_request(
            "最近打开",
            17.0,
            Vec2::new(layout.content_left, layout.recent_heading_y),
            None,
            &section_font,
        );
        let _ = renderer.draw_text_layout(&recent_heading, palette.text);

        if let Some(empty_y) = layout.empty_recent_y {
            let empty_layout = renderer.layout_text_with_request(
                "暂无最近项目，点击上方「创建项目」或「打开项目」开始。",
                12.5,
                Vec2::new(layout.content_left, empty_y + 4.0),
                None,
                &regular_font,
            );
            let _ = renderer.draw_text_layout(&empty_layout, palette.muted);
        } else {
            for (index, rect) in layout.recent_rects.iter().enumerate() {
                let item = &self.recent[index];
                let target = StartPageTarget::Recent(index);
                let is_hovered = item.enabled && self.hovered == Some(target);
                let is_pressed = item.enabled && self.pressed == Some(target);
                if is_pressed {
                    renderer.draw_rounded_rect_aa(*rect, row_radii, Some(pressed_bg), None);
                } else if is_hovered {
                    renderer.draw_rounded_rect_aa(*rect, row_radii, Some(hover_bg), None);
                }
                let name_color = if !item.enabled {
                    with_alpha(palette.muted, 150)
                } else {
                    palette.accent
                };
                let text_y = rect.min.y + (rect.height() - 16.0) * 0.5;
                let max_name_width = (layout.content_width * 0.42).max(120.0);
                let display_name =
                    truncate_to_width(renderer, &item.name, 13.0, &medium_font, max_name_width);
                let name_layout = renderer.layout_text_with_request(
                    &display_name,
                    13.0,
                    Vec2::new(layout.content_left, text_y),
                    None,
                    &medium_font,
                );
                let _ = renderer.draw_text_layout(&name_layout, name_color);

                let mut next_x = layout.content_left + name_layout.bounds.width() + 14.0;
                if item.is_current {
                    let badge_w = 34.0;
                    let badge_h = 18.0;
                    let badge_y = rect.min.y + (rect.height() - badge_h) * 0.5;
                    let badge_rect = Rect::from_min_max(
                        Vec2::new(next_x - 4.0, badge_y),
                        Vec2::new(next_x - 4.0 + badge_w, badge_y + badge_h),
                    );
                    renderer.draw_rounded_rect_aa(
                        badge_rect,
                        CornerRadii::same(4.0),
                        Some(palette.selection_surface()),
                        Some(StrokeStyle::new(with_alpha(palette.accent, 90), 1.0)),
                    );
                    let mut badge_text = renderer.layout_text_with_request(
                        "当前",
                        10.5,
                        Vec2::new(badge_rect.min.x, badge_rect.min.y),
                        None,
                        &medium_font,
                    );
                    let bdx = badge_rect.min.x
                        + (badge_rect.width() - badge_text.bounds.width()) * 0.5
                        - badge_text.bounds.min.x;
                    let bdy = badge_rect.min.y
                        + (badge_rect.height() - badge_text.bounds.height()) * 0.5
                        - badge_text.bounds.min.y;
                    for glyph in &mut badge_text.glyphs {
                        glyph.rect.min += Vec2::new(bdx, bdy);
                        glyph.rect.max += Vec2::new(bdx, bdy);
                    }
                    let _ = renderer.draw_text_layout(&badge_text, palette.accent);
                    next_x = badge_rect.max.x + 10.0;
                }

                let remaining_width = (rect.max.x - 10.0 - next_x).max(0.0);
                if remaining_width > 24.0 && !item.location.is_empty() {
                    let display_path = truncate_to_width(
                        renderer,
                        &item.location,
                        12.5,
                        &regular_font,
                        remaining_width,
                    );
                    let path_layout = renderer.layout_text_with_request(
                        &display_path,
                        12.5,
                        Vec2::new(next_x, text_y + 0.5),
                        None,
                        &regular_font,
                    );
                    let _ = renderer.draw_text_layout(&path_layout, palette.muted);
                }
            }

            if let Some(rect) = layout.more_rect {
                let is_hovered = self.hovered == Some(StartPageTarget::ToggleMore);
                let is_pressed = self.pressed == Some(StartPageTarget::ToggleMore);
                if is_pressed {
                    renderer.draw_rounded_rect_aa(rect, row_radii, Some(pressed_bg), None);
                } else if is_hovered {
                    renderer.draw_rounded_rect_aa(rect, row_radii, Some(hover_bg), None);
                }
                let more_label = if self.recent_expanded {
                    "收起"
                } else {
                    "更多…"
                };
                let more_layout = renderer.layout_text_with_request(
                    more_label,
                    13.0,
                    Vec2::new(
                        layout.content_left,
                        rect.min.y + (rect.height() - 16.0) * 0.5,
                    ),
                    None,
                    &medium_font,
                );
                let _ = renderer.draw_text_layout(&more_layout, palette.accent);
            }
        }

        // 4) 可滚动时的细微右侧滚动条指示器
        let max_scroll = (layout.total_content_height - self.bounds.height()).max(0.0);
        if max_scroll > 1.0 && layout.total_content_height > 0.0 {
            let track_h = (self.bounds.height() - 12.0).max(20.0);
            let thumb_h = ((self.bounds.height() / layout.total_content_height) * track_h)
                .clamp(24.0, track_h);
            let ratio = (self.scroll_y / max_scroll).clamp(0.0, 1.0);
            let thumb_y = self.bounds.min.y + 6.0 + ratio * (track_h - thumb_h);
            let thumb_rect = Rect::from_min_max(
                Vec2::new(self.bounds.max.x - 8.0, thumb_y),
                Vec2::new(self.bounds.max.x - 3.0, thumb_y + thumb_h),
            );
            renderer.draw_rounded_rect_aa(
                thumb_rect,
                CornerRadii::same(2.5),
                Some(with_alpha(palette.muted, 95)),
                None,
            );
        }

        renderer.pop_clip();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.palette = theme.palette;
        self.corner_radius = theme.metrics.corner_radius;
        self.dirty = true;
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            focus_policy: FocusPolicy::Click,
            enabled: true,
            layout_support: eui::layout::LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }
}

impl BoundedSemanticsWidget for StartPage {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            label: Some("开始页面".into()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics(
        &self,
        budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            label: Some(budget.copy_text("开始页面")?),
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn perform_semantics_action(
        &mut self,
        _target: WidgetId,
        _action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        None
    }
}

impl WidgetSurface for StartPage {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.clamp_scroll();
            self.dirty = true;
        }
    }

    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        let layout = self.compute_layout();
        for (item, row) in self.actions.iter().zip(&layout.action_rects) {
            collector.request(
                &IconRef::from_static(item.icon),
                layout.action_icon_rect(*row),
            );
        }
    }
}

fn format_recent_location(locator: &ProjectLocator) -> String {
    match locator {
        ProjectLocator::DesktopPath(path) => path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.display().to_string())
            .unwrap_or_else(|| path.display().to_string()),
        ProjectLocator::BrowserProject(project) => format!("浏览器项目 · {project}"),
        ProjectLocator::RemoteProject(project) => project.clone(),
    }
}

impl CellEditor {
    fn editor_grid_has_views(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.editor_documents.tabs, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui_components::WorkbenchViewGrid>()
                    .is_some_and(|grid| {
                        grid.snapshot()
                            .groups
                            .iter()
                            .any(|group| !group.view_order.is_empty())
                    })
            })
            .unwrap_or(false)
    }

    pub(super) fn sync_start_page_visibility(&mut self) -> bool {
        let has_views = self.editor_grid_has_views();
        let show = !has_views || self.start_page_pinned;
        let target_state = if show {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        };
        let mut changed = false;
        let current_state = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.start_page_layer, |w| w.visibility());
        if current_state != Some(target_state) {
            self.declarative.runtime_mut().scene_mut().with_widget_mut(
                self.ids.start_page_layer,
                |w| {
                    if let Some(vis) = w.as_any_mut().downcast_mut::<eui::Visibility>() {
                        vis.set_visibility(target_state);
                    }
                },
            );
            changed = true;
        }
        let can_dismiss = has_views && self.start_page_pinned;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.start_page, |w| {
                if let Some(page) = w.as_any_mut().downcast_mut::<StartPage>() {
                    changed |= page.set_can_dismiss(can_dismiss);
                }
            });
        changed
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn open_start_page_drop(&mut self, path: &std::path::Path, position: Option<Vec2>) {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
            || self.project_switch_pending()
            || self.pending_settings_navigation.is_some()
            || self.runtime_modal_blocks_input()
            || self.ui_behavior_test_active()
        {
            return;
        }
        let scene = self.declarative.runtime().scene();
        if scene.with_widget(self.ids.start_page_layer, |w| w.visibility().is_visible())
            != Some(true)
        {
            return;
        }
        // Some desktop hosts report only the receiving window for a native drop.
        if let Some(point) = position
            && scene.with_widget(self.ids.start_page, |w| contains_point(w.bounds(), point))
                != Some(true)
        {
            return;
        }
        let Some(path) = path.to_str() else {
            self.with_workbench_mut(|w| {
                w.chrome_mut().status_left = "项目路径无法表示为有效文本".into()
            });
            return;
        };
        self.open_selected_project(ProjectSelection::NativePath(path.into()));
    }

    pub(super) fn sync_start_page(&mut self) -> bool {
        let context = self.command_context();
        let mut actions = vec![
            StartPageActionItem {
                project_action: false,
                command: CellEditorCommand::NewProject.id().into(),
                label: "创建项目…".into(),
                icon: "cell/actions/file-new",
                shortcut: CellEditorCommand::NewProject
                    .title_shortcut()
                    .map(str::to_owned),
                enabled: self.command_enabled(CellEditorCommand::NewProject, &context),
            },
            StartPageActionItem {
                project_action: false,
                command: CellEditorCommand::OpenProject.id().into(),
                label: "打开项目…".into(),
                icon: "cell/navigation/folder-open",
                shortcut: CellEditorCommand::OpenProject
                    .title_shortcut()
                    .map(str::to_owned),
                enabled: self.command_enabled(CellEditorCommand::OpenProject, &context),
            },
        ];
        if self.platform.kind == eui_winit::PlatformKind::Web {
            actions.push(StartPageActionItem {
                project_action: false,
                command: CellEditorCommand::ImportProject.id().into(),
                label: "导入项目…".into(),
                icon: "cell/navigation/folder-open",
                shortcut: None,
                enabled: self.command_enabled(CellEditorCommand::ImportProject, &context),
            });
        }
        if self.project_controller.has_open_project() {
            for (cmd, label, icon) in [
                (
                    CellEditorCommand::NewScene,
                    "创建场景",
                    "cell/resources/scene-3d",
                ),
                (
                    CellEditorCommand::NewUi,
                    "创建 UI",
                    "cell/resources/ui-scene",
                ),
                (
                    CellEditorCommand::NewBlueprint,
                    "创建蓝图",
                    "cell/resources/blueprint-scene",
                ),
                (
                    CellEditorCommand::ProjectSettings,
                    "项目设置…",
                    "cell/editor/settings",
                ),
            ] {
                actions.push(StartPageActionItem {
                    project_action: true,
                    command: cmd.id().into(),
                    label: label.into(),
                    icon,
                    shortcut: cmd.title_shortcut().map(str::to_owned),
                    enabled: self.command_enabled(cmd, &context),
                });
            }
        }
        actions.push(StartPageActionItem {
            project_action: false,
            command: "start.open-settings".into(),
            label: "系统设置…".into(),
            icon: "cell/editor/settings",
            shortcut: None,
            enabled: true,
        });
        actions.push(StartPageActionItem {
            project_action: false,
            command: CellEditorCommand::Documentation.id().into(),
            label: "Cell 文档".into(),
            icon: "cell/status/documentation",
            shortcut: None,
            enabled: self.command_enabled(CellEditorCommand::Documentation, &context),
        });

        let generation = self.project_controller.recent_projects_generation();
        let current_project = self.project_controller.current_project_id();
        let can_open = self.command_enabled(CellEditorCommand::OpenProject, &context);
        let recent = self
            .project_controller
            .recent_projects()
            .iter()
            .enumerate()
            .map(|(index, record)| StartPageRecentItem {
                command: format!("file.recent.{generation}.{index}"),
                name: record.name.clone(),
                location: format_recent_location(&record.locator),
                is_current: current_project == Some(record.project_id),
                enabled: can_open,
            })
            .collect::<Vec<_>>();

        let has_views = self.editor_grid_has_views();
        let can_dismiss = has_views && self.start_page_pinned;
        let mut changed = false;
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.start_page, |w| {
                if let Some(page) = w.as_any_mut().downcast_mut::<StartPage>() {
                    changed |= page.set_data(actions, recent, can_dismiss);
                }
            });
        changed |= self.sync_start_page_visibility();
        changed
    }

    pub(super) fn open_start_page(&mut self) {
        self.start_page_pinned = true;
        self.sync_start_page();
        self.declarative
            .runtime_mut()
            .scene_mut()
            .request_focus(self.ids.start_page);
    }

    pub(super) fn dismiss_start_page(&mut self) {
        if self.start_page_pinned {
            self.start_page_pinned = false;
            self.sync_start_page_visibility();
        }
    }

    pub(super) fn handle_start_page_action(&mut self, action: &UiAction) -> bool {
        if action.source != self.ids.start_page || action.kind != UiActionKind::Activated {
            return false;
        }
        let UiActionValue::Text(command) = &action.value else {
            return false;
        };
        let command = command.clone();
        match command.as_str() {
            "start.dismiss" => {
                self.dismiss_start_page();
                true
            }
            "start.open-settings" => {
                self.open_global_settings();
                true
            }
            _ => {
                let handled = self.execute_command_id(&command);
                if handled && !command.starts_with("help.") {
                    self.start_page_pinned = false;
                }
                self.sync_start_page();
                handled
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::project_picker::{FixedProjectPicker, ProjectSelectionResult};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectLifecycleCommands, ProjectStoreProvider,
    };
    use eui_winit::PlatformKind;

    const SIZE: Vec2 = Vec2::new(1280.0, 800.0);

    fn pump(app: &mut CellEditor) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while app.project_controller.current_project_id().is_none()
            && app.project_controller.needs_background_poll()
        {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            assert!(std::time::Instant::now() < deadline, "project task timeout");
            std::thread::yield_now();
        }
        if app.project_controller.current_project_id().is_some() {
            super::super::blueprint_tests::settle(app, None);
        }
        app.sync_command_states();
        present(app, &Default::default());
    }

    fn present(app: &mut CellEditor, input: &eui::UiInputFrame) {
        let frame = app.update(input, SIZE);
        app.process_frame(frame, SIZE);
    }

    fn click_point(app: &mut CellEditor, point: Vec2) {
        let mut collector = input::UiInputCollector::default();
        collector.pointer_moved(point);
        collector.primary_pressed();
        present(app, &collector.next_frame_with_delta(None, 0.0));
        collector.primary_released();
        present(app, &collector.next_frame_with_delta(None, 0.0));
        pump(app);
    }

    fn start_page_visible(app: &CellEditor) -> bool {
        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page_layer, |w| w.visibility().is_visible())
            .unwrap_or(false)
    }

    #[test]
    fn start_page_opens_a_dropped_project_without_a_picker() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let path = temp.path().join("拖放项目.cell");
        let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
        crate::session_api::configure_product_provider(&provider).unwrap();
        let session = pollster::block_on(
            ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                ProjectCreateRequest {
                    name: "拖放项目".into(),
                    locator: Some(ProjectLocator::DesktopPath(path.clone())),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![],
                },
            ),
        )
        .unwrap();
        let id = session.manifest().project_id;
        drop(session);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(FixedProjectPicker::new([ProjectSelectionResult::Cancelled])),
        );
        app.project_controller
            .set_product_user_state_provider_for_test(state);
        pump(&mut app);
        let point = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                (w.bounds().min + w.bounds().max) * 0.5
            })
            .unwrap();
        let mut input = input::InputManager::new();
        for (file, at) in [
            (path.clone(), Vec2::ZERO),
            (path.with_extension("cellapp"), point),
        ] {
            input.drop_file(file, Some(at));
            app.process_input(&input.next_frame(), SIZE);
            pump(&mut app);
            assert_eq!(app.project_controller.current_project_id(), None);
        }
        input.drop_file(path, Some(point));
        app.process_input(&input.next_frame(), SIZE);
        pump(&mut app);
        assert_eq!(app.project_controller.current_project_id(), Some(id));
    }

    #[test]
    fn start_page_requests_icons_inside_the_scrolled_workbench_clip() {
        let mut page = StartPage::new();
        page.actions.push(StartPageActionItem {
            project_action: false,
            command: CellEditorCommand::OpenProject.id().into(),
            label: "打开项目".into(),
            icon: "cell/navigation/folder-open",
            shortcut: None,
            enabled: true,
        });
        page.bounds = Rect::from_min_max(Vec2::new(312., 64.), Vec2::new(1120., 608.));
        let mut visible = IconRequestCollector::new(page.bounds, 2.);
        WidgetSurface::collect_icon_requests(&page, &mut visible);
        assert_eq!(visible.len(), 1);
        page.scroll_y = 240.;
        let mut clipped = IconRequestCollector::new(page.bounds, 2.);
        WidgetSurface::collect_icon_requests(&page, &mut clipped);
        assert!(clipped.is_empty());
    }

    #[test]
    fn start_page_shows_on_startup_lists_recent_projects_and_opens_on_click() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path().join("state");
        let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
        crate::session_api::configure_product_provider(&provider).unwrap();
        let mut records = Vec::new();
        for i in 0..7 {
            let path = temp.path().join(format!("workspace_{i}.cell"));
            let session = pollster::block_on(
                ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
                    ProjectCreateRequest {
                        name: format!("演示项目 {i}"),
                        locator: Some(ProjectLocator::DesktopPath(path.clone())),
                    },
                    ProjectDocumentInitialState {
                        main: None,
                        assets: vec![],
                    },
                ),
            )
            .unwrap();
            let record = cell_project::ProjectStoreRecord {
                project_id: session.manifest().project_id,
                name: session.manifest().name.clone(),
                locator: ProjectLocator::DesktopPath(path.canonicalize().unwrap()),
            };
            drop(session);
            pollster::block_on(provider.remember_recent_project(record.clone())).unwrap();
            records.push(record);
        }

        let picker = FixedProjectPicker::new([ProjectSelectionResult::Cancelled]);
        let mut app = CellEditor::new_with_platform_and_picker(
            PlatformCapabilities::for_platform(PlatformKind::Windows),
            Box::new(picker),
        );
        app.project_controller
            .set_product_user_state_provider_for_test(state);
        pump(&mut app);
        present(&mut app, &eui::UiInputFrame::default());

        assert!(start_page_visible(&app));
        // The project panel can leave “more” below the fold at 1280 × 800.
        let mut input = input::UiInputCollector::default();
        input.pointer_moved(SIZE * 0.5);
        input.scroll(Vec2::new(0., -SIZE.y));
        present(&mut app, &input.next_frame_with_delta(None, 0.0));
        let (total_recent, visible_recent, more_point) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                let page = w.as_any().downcast_ref::<StartPage>().unwrap();
                (
                    page.recent_items().len(),
                    page.visible_recent_len(),
                    page.toggle_more_center(),
                )
            })
            .unwrap();
        assert_eq!(total_recent, 7);
        assert_eq!(visible_recent, DEFAULT_RECENT_LIMIT);

        // 点击“更多…”展开全部最近项目
        click_point(&mut app, more_point.expect("more button must exist"));
        let expanded_recent = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                w.as_any()
                    .downcast_ref::<StartPage>()
                    .unwrap()
                    .visible_recent_len()
            })
            .unwrap();
        assert_eq!(expanded_recent, 7);

        // 点击第一条最近项目直接打开
        let first_recent_point = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                w.as_any()
                    .downcast_ref::<StartPage>()
                    .unwrap()
                    .recent_center(0)
            })
            .flatten()
            .expect("first recent item point");
        click_point(&mut app, first_recent_point);
        assert_eq!(
            app.project_controller.current_project_id(),
            Some(records.last().unwrap().project_id)
        );

        // 打开项目后，开始页面应出现快捷创建入口
        let has_new_scene = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                w.as_any()
                    .downcast_ref::<StartPage>()
                    .unwrap()
                    .action_items()
                    .iter()
                    .any(|a| a.command == "file.new-scene")
            })
            .unwrap();
        assert!(has_new_scene);

        // 点击“系统设置…”可打开全局设置弹窗
        let settings_point = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                w.as_any()
                    .downcast_ref::<StartPage>()
                    .unwrap()
                    .action_center("start.open-settings")
            })
            .flatten()
            .expect("settings link");
        click_point(&mut app, settings_point);
        let modal_id = app
            .declarative
            .output()
            .id("global-settings-modal")
            .unwrap();
        let modal_open = app
            .declarative
            .runtime()
            .scene()
            .with_widget(modal_id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Modal>()
                    .unwrap()
                    .is_visible()
            })
            .unwrap();
        assert!(modal_open);
    }

    #[test]
    fn start_page_hides_when_document_opens_and_can_reopen_and_dismiss() {
        let temp = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        app.project_controller
            .set_product_user_state_provider_for_test(temp.path().join("state"));
        let created = app
            .project_controller
            .create_project(ProjectSelection::NativePath(
                temp.path()
                    .join("start_toggle.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
        app.apply_project_outcome(created);
        pump(&mut app);
        assert!(start_page_visible(&app));

        app.declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                let page = w.as_any().downcast_ref::<StartPage>().unwrap();
                let left = page
                    .action_center(CellEditorCommand::NewProject.id())
                    .unwrap();
                let right = page
                    .action_center(CellEditorCommand::NewScene.id())
                    .unwrap();
                assert!(left.x < right.x);
                assert_eq!(left.y, right.y);
                let layout = page.compute_layout();
                for (index, item) in page.actions.iter().enumerate() {
                    let project = [
                        CellEditorCommand::NewScene,
                        CellEditorCommand::NewUi,
                        CellEditorCommand::NewBlueprint,
                        CellEditorCommand::ProjectSettings,
                    ]
                    .iter()
                    .any(|cmd| cmd.id() == item.command);
                    let center = page.action_center(&item.command).unwrap();
                    assert_eq!(center.x, if project { right.x } else { left.x });
                    let row = layout.action_rects[index];
                    let icon = layout.action_icon_rect(row);
                    assert_eq!(
                        page.hit_test(icon.min + Vec2::splat(4.0)),
                        item.enabled.then_some(StartPageTarget::Action(index))
                    );
                    assert!(row.max.y < layout.recent_heading_y);
                }

                let mut narrow = StartPage::new();
                narrow.actions = page.actions.clone();
                narrow.bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(400.0, 800.0));
                let rows = narrow.compute_layout().action_rects;
                assert!(rows.windows(2).all(|pair| pair[0].max.y < pair[1].min.y));
            })
            .unwrap();

        // 创建并打开一个场景文档后，开始页面自动隐藏
        let scene = app
            .project_controller
            .create_asset(None, crate::project_controller::ProjectAssetTemplate::Scene);
        app.apply_project_outcome(scene);
        pump(&mut app);
        let asset_id = app
            .project_controller
            .document_catalog()
            .unwrap()
            .into_iter()
            .find(|(_, _, kind)| *kind == EditorKind::Scene)
            .unwrap()
            .0;
        let project_id = app.project_controller.current_project_id().unwrap();
        let opened = app.project_controller.open_document(project_id, asset_id);
        app.apply_project_outcome(opened);
        pump(&mut app);
        present(&mut app, &eui::UiInputFrame::default());
        assert!(!start_page_visible(&app));

        // 通过帮助菜单命令重新打开开始页面，且显示“返回编辑器”按钮
        assert!(app.execute_command_id("help.start-page"));
        present(&mut app, &eui::UiInputFrame::default());
        assert!(start_page_visible(&app));
        let (can_dismiss, dismiss_pt) = app
            .declarative
            .runtime()
            .scene()
            .with_widget(app.ids.start_page, |w| {
                let page = w.as_any().downcast_ref::<StartPage>().unwrap();
                (page.can_dismiss(), page.dismiss_center())
            })
            .unwrap();
        assert!(can_dismiss);

        // 点击“返回编辑器”收起开始页面，回到已打开标签页
        click_point(&mut app, dismiss_pt.expect("dismiss button"));
        assert!(!start_page_visible(&app));
    }
}
