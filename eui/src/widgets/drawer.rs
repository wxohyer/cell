//! 从窗口边缘滑入的抽屉浮层。
//!
//! `Drawer` 只负责通用的面板、遮罩、焦点作用域、关闭语义和进入/退出动效。
//! 表单、详情视图与应用命令仍由调用方作为任意子控件组合。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiOpenSource,
    visual::multiply_alpha,
    widget::{
        EventContext, LayoutParticipation, PointerEventKind, SemanticsRole, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetRef, WidgetSemantics, WidgetUpdate, WidgetVisibility,
        estimate_text_size,
    },
};
use crate::{
    Theme,
    frame::{Margin, Shadow},
    motion::{MotionTheme, OverlayMotion},
    renderer::{Renderer, StrokeStyle},
};

/// 抽屉从视口哪一侧进入。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DrawerPlacement {
    Left,
    #[default]
    Right,
    Top,
    Bottom,
}

impl DrawerPlacement {
    fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// 用户导致抽屉关闭的来源。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawerCloseSource {
    CloseButton,
    Mask,
    Escape,
    Programmatic,
}

/// 抽屉打开状态变化。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawerEvent {
    Opened,
    Closed(DrawerCloseSource),
}

/// 抽屉视觉与尺寸配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawerStyle {
    /// 左右抽屉使用宽度，上下抽屉使用高度。
    pub size: f32,
    pub min_size: f32,
    pub header_height: f32,
    pub content_padding: Vec2,
    pub background: Color32,
    pub mask_color: Color32,
    pub border_color: Color32,
    pub border_width: f32,
    pub title_color: Color32,
    pub title_font_size: f32,
    pub close_color: Color32,
    pub close_hover_background: Color32,
    pub close_size: f32,
    pub close_icon_size: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
}

impl Default for DrawerStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl DrawerStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            size: 378.0,
            min_size: 120.0,
            header_height: 56.0,
            content_padding: Vec2::splat(24.0),
            background: theme.palette.surface,
            mask_color: Color32::from_rgba_unmultiplied(0, 0, 0, 115),
            border_color: theme.palette.border,
            border_width: 1.0,
            title_color: theme.palette.text,
            title_font_size: 16.0,
            close_color: theme.palette.muted,
            close_hover_background: with_alpha(theme.palette.text, 20),
            close_size: 32.0,
            close_icon_size: 12.0,
            corner_radii: CornerRadii::ZERO,
            shadow: Some(Shadow {
                offset: Vec2::new(-4.0, 0.0),
                spread: 0.0,
                blur: 18.0,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 48),
            }),
        }
    }
}

/// 从视口边缘滑入、可承载任意单个子树的通用抽屉。
pub struct Drawer {
    id: WidgetId,
    content: WidgetRef,
    title: String,
    style: DrawerStyle,
    placement: DrawerPlacement,
    viewport_bounds: Rect,
    viewport_insets: Margin,
    panel_bounds: Rect,
    content_bounds: Rect,
    close_bounds: Rect,
    open: bool,
    mask: bool,
    mask_closable: bool,
    dismiss_on_escape: bool,
    closable: bool,
    close_hovered: bool,
    close_pressed: bool,
    mask_pressed: bool,
    motion: OverlayMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Drawer {
    pub const DEFAULT_SIZE: f32 = 378.0;
    pub const LARGE_SIZE: f32 = 736.0;

    pub fn new(content: WidgetRef) -> Self {
        Self::themed(content, DrawerStyle::default(), true)
    }

    pub fn with_style(content: WidgetRef, style: DrawerStyle) -> Self {
        Self::themed(content, style, false)
    }

    fn themed(content: WidgetRef, style: DrawerStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            title: String::new(),
            style,
            placement: DrawerPlacement::Right,
            viewport_bounds: zero_rect(),
            viewport_insets: Margin::ZERO,
            panel_bounds: zero_rect(),
            content_bounds: zero_rect(),
            close_bounds: zero_rect(),
            open: false,
            mask: true,
            mask_closable: true,
            dismiss_on_escape: true,
            closable: true,
            close_hovered: false,
            close_pressed: false,
            mask_pressed: false,
            motion: OverlayMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title != title {
            self.title = title;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    pub fn content_mut(&mut self) -> &mut WidgetRef {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.content
    }

    /// Mutably accesses content without invalidating the Drawer. Composite
    /// wrappers use this for child setters that perform their own no-op check
    /// and report invalidation through the retained subtree.
    pub fn content_mut_untracked(&mut self) -> &mut WidgetRef {
        &mut self.content
    }

    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn style(&self) -> &DrawerStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut DrawerStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn placement(&self) -> DrawerPlacement {
        self.placement
    }

    pub fn set_placement(&mut self, placement: DrawerPlacement) {
        if self.placement != placement {
            self.placement = placement;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn size(&self) -> f32 {
        self.style.size
    }

    pub fn set_size(&mut self, size: f32) {
        let size = finite_extent(size).max(self.style.min_size.max(0.0));
        if (self.style.size - size).abs() > f32::EPSILON {
            self.style.size = size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) -> Option<DrawerEvent> {
        if self.open == open {
            return None;
        }
        let was_visible = self.visible_for_layout();
        self.open = open;
        self.close_pressed = false;
        self.mask_pressed = false;
        self.dirty = true;
        // A fully collapsed Drawer is absent from the active widget index and
        // has no prepared viewport. Opening it needs exactly one layout pass;
        // reversing an active transition does not.
        self.layout_dirty |= open && !was_visible;
        Some(if open {
            DrawerEvent::Opened
        } else {
            DrawerEvent::Closed(DrawerCloseSource::Programmatic)
        })
    }

    pub fn is_masked(&self) -> bool {
        self.mask
    }

    pub fn set_mask(&mut self, mask: bool) {
        if self.mask != mask {
            self.mask = mask;
            self.dirty = true;
        }
    }

    pub fn set_mask_closable(&mut self, closable: bool) {
        self.mask_closable = closable;
    }

    pub fn is_mask_closable(&self) -> bool {
        self.mask_closable
    }

    pub fn set_dismiss_on_escape(&mut self, dismiss: bool) {
        self.dismiss_on_escape = dismiss;
    }

    pub fn dismisses_on_escape(&self) -> bool {
        self.dismiss_on_escape
    }

    pub fn set_closable(&mut self, closable: bool) {
        if self.closable != closable {
            self.closable = closable;
            self.close_hovered = false;
            self.close_pressed = false;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn is_closable(&self) -> bool {
        self.closable
    }

    pub fn panel_bounds(&self) -> Rect {
        translated_rect(self.panel_bounds, self.motion_offset())
    }

    pub fn content_bounds(&self) -> Rect {
        translated_rect(self.content_bounds, self.motion_offset())
    }

    /// Insets the scene viewport before attaching the Drawer to its placement
    /// edge. Application shells use this to preserve status bars or safe areas.
    pub fn set_viewport_insets(&mut self, insets: Margin) {
        if self.viewport_insets != insets {
            self.viewport_insets = insets;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn viewport_insets(&self) -> Margin {
        self.viewport_insets
    }

    fn visible_for_layout(&self) -> bool {
        self.open || self.motion.value() > 0.0 || self.motion.is_active()
    }

    fn close(&mut self, source: DrawerCloseSource) -> WidgetUpdate {
        self.open = false;
        self.close_pressed = false;
        self.mask_pressed = false;
        self.dirty = true;
        WidgetUpdate::default().with_action(
            UiAction::new(self.id, UiActionKind::Closed).with_value(UiActionValue::OpenSource(
                match source {
                    DrawerCloseSource::CloseButton => UiOpenSource::Content,
                    DrawerCloseSource::Mask => UiOpenSource::Outside,
                    DrawerCloseSource::Escape => UiOpenSource::Escape,
                    DrawerCloseSource::Programmatic => UiOpenSource::Programmatic,
                },
            )),
        )
    }

    fn header_height(&self) -> f32 {
        if self.closable || !self.title.is_empty() {
            self.style
                .header_height
                .max(0.0)
                .min(self.panel_bounds.height())
        } else {
            0.0
        }
    }

    fn update_geometry(&mut self) {
        let viewport = self.viewport_bounds;
        let requested = finite_extent(self.style.size).max(self.style.min_size.max(0.0));
        self.panel_bounds = match self.placement {
            DrawerPlacement::Left => {
                let width = requested.min(viewport.width());
                Rect::from_min_max(
                    viewport.min,
                    Vec2::new(viewport.min.x + width, viewport.max.y),
                )
            }
            DrawerPlacement::Right => {
                let width = requested.min(viewport.width());
                Rect::from_min_max(
                    Vec2::new(viewport.max.x - width, viewport.min.y),
                    viewport.max,
                )
            }
            DrawerPlacement::Top => {
                let height = requested.min(viewport.height());
                Rect::from_min_max(
                    viewport.min,
                    Vec2::new(viewport.max.x, viewport.min.y + height),
                )
            }
            DrawerPlacement::Bottom => {
                let height = requested.min(viewport.height());
                Rect::from_min_max(
                    Vec2::new(viewport.min.x, viewport.max.y - height),
                    viewport.max,
                )
            }
        };

        let header_height = self.header_height();
        let body_min = Vec2::new(
            self.panel_bounds.min.x + self.style.content_padding.x,
            self.panel_bounds.min.y + header_height + self.style.content_padding.y,
        );
        let body_max = Vec2::new(
            (self.panel_bounds.max.x - self.style.content_padding.x).max(body_min.x),
            (self.panel_bounds.max.y - self.style.content_padding.y).max(body_min.y),
        );
        self.content_bounds = Rect::from_min_max(body_min, body_max);
        self.content.arrange(self.content_bounds);

        self.close_bounds = if self.closable && header_height > 0.0 {
            let size = self.style.close_size.max(0.0).min(header_height);
            let min = Vec2::new(
                self.panel_bounds.max.x - self.style.content_padding.x - size,
                self.panel_bounds.min.y + (header_height - size) * 0.5,
            );
            Rect::from_min_max(min, min + Vec2::splat(size))
        } else {
            zero_rect()
        };
    }

    fn motion_offset(&self) -> Vec2 {
        let hidden = 1.0 - self.motion.value().clamp(0.0, 1.0);
        match self.placement {
            DrawerPlacement::Left => Vec2::new(-self.panel_bounds.width() * hidden, 0.0),
            DrawerPlacement::Right => Vec2::new(self.panel_bounds.width() * hidden, 0.0),
            DrawerPlacement::Top => Vec2::new(0.0, -self.panel_bounds.height() * hidden),
            DrawerPlacement::Bottom => Vec2::new(0.0, self.panel_bounds.height() * hidden),
        }
    }

    fn animated_close_bounds(&self) -> Rect {
        translated_rect(self.close_bounds, self.motion_offset())
    }

    fn render_close(&self, renderer: &mut Renderer) {
        if !self.closable || self.close_bounds.width() <= 0.0 {
            return;
        }
        if self.close_hovered || self.close_pressed {
            renderer.draw_rounded_rect(
                self.close_bounds,
                CornerRadii::same(6.0),
                Some(self.style.close_hover_background),
                None,
            );
        }
        let center = (self.close_bounds.min + self.close_bounds.max) * 0.5;
        let half = self.style.close_icon_size.max(0.0) * 0.5;
        let stroke = StrokeStyle::new(self.style.close_color, 1.5);
        renderer.draw_polyline(
            &[
                Vec2::new(center.x - half, center.y - half),
                Vec2::new(center.x + half, center.y + half),
            ],
            stroke,
            false,
        );
        renderer.draw_polyline(
            &[
                Vec2::new(center.x + half, center.y - half),
                Vec2::new(center.x - half, center.y + half),
            ],
            stroke,
            false,
        );
    }

    fn placement_shadow(&self) -> Option<Shadow> {
        self.style.shadow.map(|mut shadow| {
            let extent = shadow.offset.x.abs().max(shadow.offset.y.abs());
            shadow.offset = match self.placement {
                DrawerPlacement::Left => Vec2::new(extent, 0.0),
                DrawerPlacement::Right => Vec2::new(-extent, 0.0),
                DrawerPlacement::Top => Vec2::new(0.0, extent),
                DrawerPlacement::Bottom => Vec2::new(0.0, -extent),
            };
            shadow
        })
    }
}

impl Widget for Drawer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        let label = if self.title.is_empty() {
            "Drawer".to_owned()
        } else {
            self.title.clone()
        };
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(label)
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.content.preferred_size();
        if self.placement.is_horizontal() {
            Vec2::new(self.style.size, content.y + self.style.header_height)
        } else {
            Vec2::new(content.x, self.style.size)
        }
    }

    fn layout_participation(&self) -> LayoutParticipation {
        LayoutParticipation::Overlay
    }

    fn visibility(&self) -> WidgetVisibility {
        if self.visible_for_layout() {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let extent = Vec2::new(max_size.x.max(0.0), max_size.y.max(0.0));
        self.viewport_bounds = self
            .viewport_insets
            .shrink_rect_clamped(Rect::from_min_max(origin, origin + extent));
        self.update_geometry();
    }

    fn bounds(&self) -> Rect {
        if self.mask {
            self.viewport_bounds
        } else {
            self.panel_bounds()
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_overlay(renderer);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.visible_for_layout() {
            return;
        }
        let progress = self.motion.value().clamp(0.0, 1.0);
        if self.mask {
            renderer.draw_rect(
                self.viewport_bounds,
                Some(multiply_alpha(self.style.mask_color, progress)),
                None,
            );
        }
        if progress <= f32::EPSILON {
            return;
        }

        // The content is arranged once at its settled edge position. Animation
        // only translates the emitted panel mesh, avoiding a full root layout
        // and child reflow on every transition frame.
        renderer.render_translated_clipped(
            self.viewport_bounds,
            self.motion_offset(),
            |renderer| {
                let border = (self.style.border_width > 0.0).then_some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width,
                ));
                renderer.draw_rounded_rect_with_shadow(
                    self.panel_bounds,
                    self.style.corner_radii,
                    Some(self.style.background),
                    border,
                    self.placement_shadow(),
                );

                let header_height = self.header_height();
                if header_height > 0.0 {
                    let header = Rect::from_min_max(
                        self.panel_bounds.min,
                        Vec2::new(
                            self.panel_bounds.max.x,
                            self.panel_bounds.min.y + header_height,
                        ),
                    );
                    renderer.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(
                                header.min.x,
                                header.max.y - self.style.border_width.max(1.0),
                            ),
                            header.max,
                        ),
                        Some(self.style.border_color),
                        None,
                    );
                    if !self.title.is_empty() {
                        let text_size = estimate_text_size(&self.title, self.style.title_font_size);
                        renderer.draw_text(
                            Vec2::new(
                                header.min.x + self.style.content_padding.x,
                                header.min.y + (header.height() - text_size.y).max(0.0) * 0.5,
                            ),
                            &self.title,
                            self.style.title_color,
                            self.style.title_font_size,
                            None,
                        );
                    }
                    self.render_close(renderer);
                }

                renderer.push_clip(self.content_bounds);
                renderer.render_widget(self.content.as_ref());
                renderer.pop_clip();
            },
        );
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible_for_layout()
            .then_some(super::overlay::OverlayDescriptor {
                kind: super::overlay::OverlayKind::Drawer,
                bounds: self.bounds(),
                pointer_policy: if self.mask {
                    super::overlay::OverlayPointerPolicy::BlockAll
                } else {
                    super::overlay::OverlayPointerPolicy::BlockWithin
                },
                dismiss_policy: super::overlay::OverlayDismissPolicy {
                    escape: self.dismiss_on_escape,
                    ..super::overlay::OverlayDismissPolicy::MANUAL
                },
                focus_scope: true,
                portal: true,
                creates_stacking_context: true,
            })
    }

    fn dismiss_overlay(
        &mut self,
        reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if reason == super::overlay::OverlayDismissReason::Escape
            && self.dismiss_on_escape
            && self.open
        {
            Some(self.close(DrawerCloseSource::Escape))
        } else {
            None
        }
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.visible_for_layout() {
            self.arrange(viewport);
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty || self.motion.is_active() || self.content.is_dirty()
    }

    fn invalidation(&self) -> super::widget::WidgetInvalidation {
        let content_invalidation = self.content.invalidation();
        if self.layout_dirty || content_invalidation.needs_layout() {
            super::widget::WidgetInvalidation::Layout
        } else if self.dirty || self.motion.is_active() || content_invalidation.needs_paint() {
            super::widget::WidgetInvalidation::Paint
        } else {
            super::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.content.mark_clean();
    }

    fn needs_frame(&self) -> bool {
        self.motion.needs_update(self.open)
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        let was_visible = self.visible_for_layout();
        let changed = self.motion.update(self.open, delta_seconds, motion_theme);
        if changed {
            self.dirty = true;
        }
        WidgetUpdate {
            // Translation is paint-only. A closing transition requests layout
            // once, when it becomes fully collapsed, so overlay/focus indexes
            // drop the Drawer without relaying out every animation sample.
            layout_requested: was_visible != self.visible_for_layout(),
            ..WidgetUpdate::default()
        }
    }

    fn hit_test_visible(&self) -> bool {
        self.visible_for_layout()
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds())
    }

    fn children_translation(&self) -> Vec2 {
        self.motion_offset()
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        rect_contains(self.animated_close_bounds(), position)
            || !rect_contains(self.panel_bounds(), position)
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.visible_for_layout() {
            visitor(self.content.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible_for_layout() {
            visitor(self.content.as_mut());
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let size = self.style.size;
            let min_size = self.style.min_size;
            self.style = DrawerStyle::from_theme(theme);
            self.style.size = size;
            self.style.min_size = min_size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.visible_for_layout()
            || ctx.current_target() != self.id
            || ctx.phase() != UiEventPhase::Target
        {
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        let in_close =
            self.closable && rect_contains(self.animated_close_bounds(), pointer.position);
        let in_panel = rect_contains(self.panel_bounds(), pointer.position);
        let hovered_changed = self.close_hovered != in_close;
        if hovered_changed {
            self.close_hovered = in_close;
            self.dirty = true;
            ctx.request_paint();
        }

        match pointer.kind {
            PointerEventKind::Enter | PointerEventKind::Leave => {}
            PointerEventKind::Down => {
                self.close_pressed = in_close;
                self.mask_pressed = self.mask && !in_panel;
                if self.close_pressed || self.mask_pressed {
                    ctx.capture_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            PointerEventKind::Move => {
                if self.close_pressed || self.mask_pressed {
                    ctx.stop_propagation();
                }
            }
            PointerEventKind::Up => {
                let close = self.close_pressed && in_close;
                let mask = self.mask_pressed && !in_panel && self.mask_closable;
                self.close_pressed = false;
                self.mask_pressed = false;
                ctx.release_pointer();
                if close || mask {
                    let update = self.close(if close {
                        DrawerCloseSource::CloseButton
                    } else {
                        DrawerCloseSource::Mask
                    });
                    ctx.apply_widget_update(update);
                    ctx.request_layout();
                    ctx.stop_propagation();
                } else {
                    ctx.request_paint();
                }
            }
            PointerEventKind::Cancel => {
                self.close_pressed = false;
                self.mask_pressed = false;
                ctx.release_pointer();
                ctx.request_paint();
            }
        }
    }
}

fn finite_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn translated_rect(rect: Rect, delta: Vec2) -> Rect {
    Rect::from_min_max(rect.min + delta, rect.max + delta)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

impl Drawer {
    fn apply_resolved_style(&mut self, style: DrawerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: DrawerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DrawerStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.size == other.size
            && self.min_size == other.min_size
            && self.header_height == other.header_height
            && self.content_padding == other.content_padding
            && self.border_width == other.border_width
            && self.title_font_size == other.title_font_size
            && self.close_size == other.close_size
            && self.close_icon_size == other.close_icon_size
            && self.corner_radii == other.corner_radii
    }
}

impl Drawer {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Theme,
        widgets::{Button, Panel, UiInput, UiScene, VBox, widget::PointerState},
    };

    fn opened_drawer(placement: DrawerPlacement) -> Drawer {
        let mut drawer = Drawer::new(Box::new(Button::new("Save")));
        drawer.set_title("Details");
        drawer.set_placement(placement);
        drawer.set_open(true);
        drawer.motion.snap_to(true);
        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        drawer
    }

    #[test]
    fn all_placements_attach_to_the_requested_viewport_edge() {
        for placement in [
            DrawerPlacement::Left,
            DrawerPlacement::Right,
            DrawerPlacement::Top,
            DrawerPlacement::Bottom,
        ] {
            let drawer = opened_drawer(placement);
            let panel = drawer.panel_bounds();
            match placement {
                DrawerPlacement::Left => assert_eq!(panel.min.x, 0.0),
                DrawerPlacement::Right => assert_eq!(panel.max.x, 1000.0),
                DrawerPlacement::Top => assert_eq!(panel.min.y, 0.0),
                DrawerPlacement::Bottom => assert_eq!(panel.max.y, 700.0),
            }
            if placement.is_horizontal() {
                assert_eq!(panel.width(), Drawer::DEFAULT_SIZE);
            } else {
                assert_eq!(panel.height(), Drawer::DEFAULT_SIZE);
            }
        }
    }

    #[test]
    fn viewport_insets_preserve_application_chrome() {
        let mut drawer = opened_drawer(DrawerPlacement::Bottom);
        drawer.set_viewport_insets(Margin::new(0.0, 0.0, 0.0, 22.0));
        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));

        assert_eq!(drawer.panel_bounds().max.y, 678.0);
        assert_eq!(drawer.bounds().max.y, 678.0);
    }

    #[test]
    fn externally_opened_drawer_requests_a_frame_and_animates_without_relayout() {
        let mut drawer = Drawer::new(Box::new(Button::new("Content")));
        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        drawer.mark_clean();
        let settled_content = drawer.content().bounds();

        assert!(drawer.set_open(true).is_some());
        assert!(drawer.needs_frame());
        assert_eq!(
            drawer.invalidation(),
            super::super::widget::WidgetInvalidation::Layout
        );

        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        drawer.mark_clean();
        let start = drawer.panel_bounds().min.x;
        let first = drawer.update_frame(1.0 / 60.0, MotionTheme::default());
        let entered = drawer.panel_bounds().min.x;

        assert!(!first.layout_requested);
        assert!(entered < start);
        assert!(entered > 1000.0 - Drawer::DEFAULT_SIZE);
        assert_eq!(drawer.content().bounds(), settled_content);
        assert_eq!(
            drawer.invalidation(),
            super::super::widget::WidgetInvalidation::Paint
        );
    }

    #[test]
    fn closing_drawer_requests_layout_only_when_it_becomes_collapsed() {
        let mut drawer = opened_drawer(DrawerPlacement::Right);
        drawer.mark_clean();
        assert!(drawer.set_open(false).is_some());
        assert!(drawer.needs_frame());

        let first = drawer.update_frame(1.0 / 60.0, MotionTheme::default());
        assert!(!first.layout_requested);
        assert_eq!(drawer.visibility(), WidgetVisibility::Visible);

        let finished = drawer.update_frame(1.0, MotionTheme::default());
        assert!(finished.layout_requested);
        assert_eq!(drawer.visibility(), WidgetVisibility::Collapsed);
        assert!(!drawer.needs_frame());
    }

    #[test]
    fn scene_exposes_drawer_target_changed_after_the_previous_frame() {
        let drawer = Drawer::new(Box::new(Button::new("Content")));
        let drawer_id = drawer.id();
        let mut root = Panel::new();
        root.push(drawer);
        let mut scene = UiScene::new(root);
        let size = Vec2::new(640.0, 360.0);
        scene.update(size, UiInput::default());
        assert!(!scene.needs_frame());

        scene.with_widget_mut(drawer_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Drawer>()
                .unwrap()
                .set_open(true);
        });
        assert!(scene.needs_frame());

        let frame = scene.update(
            size,
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        assert!(frame.animations_active);
    }

    #[test]
    fn drawer_is_a_modal_portal_and_escape_emits_a_closed_action() {
        let mut drawer = opened_drawer(DrawerPlacement::Right);
        let overlay = drawer.overlay_descriptor().unwrap();
        assert_eq!(overlay.kind, super::super::overlay::OverlayKind::Drawer);
        assert!(overlay.portal);
        assert!(overlay.focus_scope);
        assert_eq!(
            overlay.pointer_policy,
            super::super::overlay::OverlayPointerPolicy::BlockAll
        );

        let update = drawer
            .dismiss_overlay(super::super::overlay::OverlayDismissReason::Escape)
            .unwrap();
        assert!(!drawer.is_open());
        assert_eq!(update.actions.len(), 1);
        assert_eq!(update.actions[0].kind, UiActionKind::Closed);
        assert_eq!(
            update.actions[0].value,
            UiActionValue::OpenSource(UiOpenSource::Escape)
        );
    }

    #[test]
    fn mask_click_closes_without_activating_background_content() {
        let mut background = Button::new("Background");
        let background_id = background.id();
        background.layout(Vec2::new(20.0, 20.0), Vec2::new(120.0, 32.0));
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.push(background);
        let drawer = opened_drawer(DrawerPlacement::Right);
        let drawer_id = drawer.id();
        root.push(drawer);
        let mut scene = UiScene::new(root);
        let size = Vec2::new(1000.0, 700.0);
        scene.update(size, UiInput::default());
        let position = Vec2::new(40.0, 30.0);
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

        assert!(
            frame.actions.iter().any(|action| {
                action.source == drawer_id && action.kind == UiActionKind::Closed
            })
        );
        assert!(!frame.actions.iter().any(|action| {
            action.source == background_id && action.kind == UiActionKind::Activated
        }));
    }

    #[test]
    fn unmasked_drawer_only_blocks_its_panel() {
        let mut drawer = opened_drawer(DrawerPlacement::Right);
        drawer.set_mask(false);
        let overlay = drawer.overlay_descriptor().unwrap();
        assert_eq!(overlay.bounds, drawer.panel_bounds());
        assert_eq!(
            overlay.pointer_policy,
            super::super::overlay::OverlayPointerPolicy::BlockWithin
        );
    }

    #[test]
    fn focus_is_trapped_inside_and_restored_after_escape() {
        let mut root = Panel::new();
        let outside = root.push(Button::new("Outside"));
        let mut content = VBox::new();
        let first_inside = content.push(Button::new("First inside"));
        content.push(Button::new("Second inside"));
        let mut drawer = Drawer::new(Box::new(content));
        let drawer_id = drawer.id();
        let _ = drawer.set_open(false);
        root.push(drawer);

        let mut scene = UiScene::new(root);
        scene
            .set_theme(Theme::dark().with_reduced_motion(true))
            .unwrap();
        let size = Vec2::new(640.0, 360.0);
        scene.update(size, UiInput::default());
        scene.request_focus(outside);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(outside));

        let _ = scene
            .widget_mut(drawer_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
            .unwrap()
            .set_open(true);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first_inside));

        scene.request_focus(outside);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(first_inside));

        let frame = scene.update(
            size,
            UiInput {
                cancel: true,
                ..UiInput::default()
            },
        );
        assert!(frame.actions.iter().any(|action| {
            action.source == drawer_id
                && action.kind == UiActionKind::Closed
                && action.value == UiActionValue::OpenSource(UiOpenSource::Escape)
        }));
        assert_eq!(scene.focused_widget(), Some(outside));
    }

    #[test]
    fn managed_style_tracks_theme_without_resetting_runtime_size() {
        let mut drawer = Drawer::new(Box::new(Button::new("Content")));
        drawer.set_size(512.0);
        drawer.apply_theme(&Theme::light());
        assert_eq!(drawer.style().background, Theme::light().palette.surface);
        assert_eq!(drawer.size(), 512.0);

        let custom_style = DrawerStyle {
            background: Color32::from_rgb(255, 0, 255),
            ..DrawerStyle::default()
        };
        let mut custom = Drawer::with_style(Box::new(Button::new("Content")), custom_style);
        custom.apply_theme(&Theme::light());
        assert_eq!(custom.style().background, Color32::from_rgb(255, 0, 255));
    }
}
