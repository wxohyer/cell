//! 从窗口边缘滑入的抽屉浮层。
//!
//! `Drawer` 只负责通用的面板、遮罩、焦点作用域、关闭语义和进入/退出动效。
//! 表单、详情视图与应用命令仍由调用方作为任意子控件组合。

use crate::geometry::rect_contains;
use crate::widgets::widget::{OverlayWidget, WidgetSurface};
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
    /// 从主题解析抽屉的默认视觉参数，不修改控件状态。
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
            // L3 窗口档的 alpha/blur，方向朝贴边反侧（默认右抽屉向左投）。
            shadow: Some(Shadow {
                offset: Vec2::new(-8.0, 0.0),
                ..theme.shadow(crate::ShadowLevel::Window)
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

    /// 按默认主题接管内容子树，创建初始关闭的抽屉。
    pub fn new(content: WidgetRef) -> Self {
        Self::themed(content, DrawerStyle::default(), true)
    }

    /// 以显式样式接管内容子树，创建不自动跟随主题的关闭抽屉。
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

    /// 返回当前标题文本。
    pub fn title(&self) -> &str {
        &self.title
    }

    /// 静默更新标题；变化时重新布局标题区与内容。
    pub fn set_title(&mut self, title: impl Into<String>) {
        let title = title.into();
        if self.title != title {
            self.title = title;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前保留内容的不可变引用。
    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// 可变访问或替换内容引用，并预先请求布局与绘制。
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.content
    }

    /// 可变访问内容，但不直接使 Drawer 失效。组合包装器借此调用子控件 setter，
    /// 由子控件自行检查无变化更新，并通过保留子树报告失效。
    pub fn content_mut_untracked(&mut self) -> &mut WidgetRef {
        &mut self.content
    }

    /// 替换整个内容子树，并请求布局与绘制。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &DrawerStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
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

    /// 改变抽屉停靠边缘，变化时重新排列面板与内容。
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

    /// 将尺寸归一为有限值且不小于非负最小尺寸，再按实际变化请求布局。
    pub fn set_size(&mut self, size: f32) {
        let size = finite_extent(size).max(self.style.min_size.max(0.0));
        if (self.style.size - size).abs() > f32::EPSILON {
            self.style.size = size;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前目标打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 改变目标打开状态并清除关闭按钮与遮罩按压，返回程序化来源的状态事件；不直接输出 Action。
    pub fn set_open(&mut self, open: bool) -> Option<DrawerEvent> {
        if self.open == open {
            return None;
        }
        let was_visible = self.visible_for_layout();
        self.open = open;
        self.close_pressed = false;
        self.mask_pressed = false;
        self.dirty = true;
        // 完全收起的 Drawer 不在活动控件索引内，也没有已准备的视口。
        // 打开它需要一次布局；反转进行中的过渡则无需重新布局。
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

    /// 设置是否绘制遮罩，仅在变化时请求绘制。
    pub fn set_mask(&mut self, mask: bool) {
        if self.mask != mask {
            self.mask = mask;
            self.dirty = true;
        }
    }

    /// 设置点击遮罩是否允许关闭，不改变当前打开状态。
    pub fn set_mask_closable(&mut self, closable: bool) {
        self.mask_closable = closable;
    }

    pub fn is_mask_closable(&self) -> bool {
        self.mask_closable
    }

    /// 设置 Escape 是否可关闭抽屉，不立即关闭。
    pub fn set_dismiss_on_escape(&mut self, dismiss: bool) {
        self.dismiss_on_escape = dismiss;
    }

    pub fn dismisses_on_escape(&self) -> bool {
        self.dismiss_on_escape
    }

    /// 设置标题关闭按钮可见性；变化时清理其悬停／按压并重新布局。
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

    /// 先内缩场景视口，再将 Drawer 贴到指定边缘，
    /// 供应用外壳为状态栏或安全区域留位。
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
        let hidden = 1.0 - self.motion.value().max(0.0);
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

    fn preferred_size(&self) -> Vec2 {
        let content = self.content.preferred_size();
        if self.placement.is_horizontal() {
            Vec2::new(self.style.size, content.y + self.style.header_height)
        } else {
            Vec2::new(content.x, self.style.size)
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let extent = Vec2::new(max_size.x.max(0.0), max_size.y.max(0.0));
        self.viewport_bounds = self
            .viewport_insets
            .shrink_rect_clamped(Rect::from_min_max(origin, origin + extent));
        if !self.visible_for_layout() {
            self.layout_dirty = false;
            return;
        }
        self.update_geometry();
        self.layout_dirty = false;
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

    fn invalidation(&self) -> super::widget::WidgetInvalidation {
        let content_invalidation = if self.visible_for_layout() {
            self.content.invalidation()
        } else {
            super::widget::WidgetInvalidation::Clean
        };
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
        if self.visible_for_layout() {
            self.content.mark_clean();
        }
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
        if ctx.current_target() != self.id || ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let update = self.update_frame_impl(*delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        if !self.visible_for_layout() {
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            layout_participation: LayoutParticipation::Overlay,
            visibility: {

        if self.visible_for_layout() {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            needs_frame: self.motion.needs_update(self.open),
            hit_test_visible: self.visible_for_layout(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Drawer {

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

        // 内容只在最终停靠位置排列一次；动画仅平移输出的面板网格，
        // 避免每个过渡帧都重新布局根节点与子内容。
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
}

impl crate::widgets::widget::BoundedSemanticsWidget for Drawer {

    fn semantics(&self) -> WidgetSemantics {
        let label = if self.title.is_empty() {
            "Drawer".to_owned()
        } else {
            self.title.clone()
        };
        WidgetSemantics::with_role(SemanticsRole::Dialog).with_label(label)
    }
}

impl crate::widgets::widget::WidgetSurface for Drawer {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn children_translation(&self) -> Vec2 {
        self.motion_offset()
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        rect_contains(self.animated_close_bounds(), position)
            || !rect_contains(self.panel_bounds(), position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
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


fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

impl Drawer {
    #[cfg(test)]
    pub(crate) fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.update_frame_impl(delta_seconds, motion_theme)
    }

    fn update_frame_impl(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        let was_visible = self.visible_for_layout();
        let changed = self.motion.update(self.open, delta_seconds, motion_theme);
        if changed {
            self.dirty = true;
        }
        WidgetUpdate {
            layout_requested: was_visible != self.visible_for_layout(),
            ..WidgetUpdate::default()
        }
    }

    fn apply_resolved_style(&mut self, style: DrawerStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: DrawerStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl DrawerStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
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
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{OverlayWidget, WidgetExt};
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

        assert!(drawer.set_open(true).is_some());
        assert!(drawer.needs_frame());
        assert_eq!(
            drawer.invalidation(),
            super::super::widget::WidgetInvalidation::Layout
        );

        drawer.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        drawer.mark_clean();
        let settled_content = drawer.content().bounds();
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

    #[test]
    fn drawer_expressive_preset_uses_spring_and_clears_animations_active_when_settled() {
        let mut root = Panel::new();
        let mut drawer = Drawer::new(Box::new(Button::new("Inside")));
        let drawer_id = drawer.id();
        let _ = drawer.set_open(false);
        root.push(drawer);

        let mut scene = UiScene::new(root);
        scene
            .set_theme(Theme::dark().with_motion_preset(crate::MotionPreset::Expressive))
            .unwrap();
        let size = Vec2::new(640.0, 400.0);
        let initial = scene.update(size, UiInput::default());
        assert!(!initial.animations_active);

        let _ = scene
            .widget_mut(drawer_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Drawer>())
            .unwrap()
            .set_open(true);
        assert!(scene.needs_frame());

        let mut frame = scene.update(
            size,
            UiInput {
                delta_seconds: 1.0 / 60.0,
                ..UiInput::default()
            },
        );
        assert!(frame.animations_active);

        let mut steps = 0;
        while frame.animations_active {
            frame = scene.update(
                size,
                UiInput {
                    delta_seconds: 1.0 / 60.0,
                    ..UiInput::default()
                },
            );
            steps += 1;
            assert!(steps < 300, "drawer expressive spring should settle");
        }
        assert!(!scene.needs_frame());
        assert!(!frame.animations_active);
    }
}
