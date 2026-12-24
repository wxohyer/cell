//! 模态窗口控件：阻止背景交互并提供弹窗内容区域。

use crate::geometry::rect_contains;
use crate::widgets::widget::{OverlayWidget, WidgetSurface};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind,
    widget::{
        EventContext, LayoutParticipation, PointerEventKind, SemanticsRole, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetRef, WidgetSemantics, WidgetUpdate, WidgetVisibility,
    },
};
use crate::{StyleOverride, renderer::Renderer, style::Theme};

/// 模态层的样式配置，控制遮罩颜色与内边距。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModalStyle {
    pub overlay_color: Color32,
    pub content_padding: Vec2,
    pub dismiss_on_background: bool,
    pub dismiss_on_escape: bool,
}

impl Default for ModalStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ModalStyle {
    /// 从主题解析模态遮罩的默认视觉参数，不修改控件状态。
    pub fn from_theme(_theme: &Theme) -> Self {
        Self {
            overlay_color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
            content_padding: Vec2::splat(32.0),
            dismiss_on_background: true,
            dismiss_on_escape: true,
        }
    }
}

/// 承载单个内容子树，向场景注册屏蔽背景交互的模态浮层与焦点作用域。
pub struct Modal {
    id: WidgetId,
    content: WidgetRef,
    style: ModalStyle,
    dismiss_on_background_override: StyleOverride<bool>,
    dismiss_on_escape_override: StyleOverride<bool>,
    bounds: Rect,
    content_bounds: Rect,
    visible: bool,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    background_pressed: bool,
}

impl Modal {
    /// 按默认主题创建初始可见的模态容器并接管内容。
    pub fn new(content: WidgetRef) -> Self {
        Self::themed(content, ModalStyle::from_theme(&Theme::default()), true)
    }

    /// 以显式遮罩与内边距接管内容子树，不自动跟随主题。
    pub fn with_style(content: WidgetRef, style: ModalStyle) -> Self {
        Self::themed(content, style, false)
    }

    fn themed(content: WidgetRef, style: ModalStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            style,
            dismiss_on_background_override: StyleOverride::Inherited,
            dismiss_on_escape_override: StyleOverride::Inherited,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible: true,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
            background_pressed: false,
        }
    }

    /// 替换模态内容子树，并请求布局与绘制。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 返回当前保留内容的不可变引用。
    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// 可变访问内容引用，不在此入口额外设置失效。
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        &mut self.content
    }

    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ModalStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ModalStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dismiss_on_background_override = StyleOverride::Inherited;
        self.dismiss_on_escape_override = StyleOverride::Inherited;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 返回控件当前可见状态。
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 返回对话框是否打开（与 `Drawer::is_open` 及 XML `open` 属性对齐）。
    pub fn is_open(&self) -> bool {
        self.visible
    }

    /// 静默切换可见性并清除背景按压标记，变化时重新布局。
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            self.layout_dirty = true;
            self.background_pressed = false;
        }
    }

    /// 静默切换对话框打开状态（与 `Drawer::set_open` 及 XML `open` 属性对齐）。
    pub fn set_open(&mut self, open: bool) {
        self.set_visible(open);
    }

    /// 静默覆盖背景点击关闭策略；保留其他主题字段，主题切换后仍保持该值。
    pub fn set_dismiss_on_background(&mut self, dismiss: bool) {
        self.dismiss_on_background_override = StyleOverride::explicit(dismiss);
        self.dirty |= self.style.dismiss_on_background != dismiss;
        self.style.dismiss_on_background = dismiss;
    }

    /// 静默覆盖 Escape 关闭策略；保留其他主题字段，主题切换后仍保持该值。
    pub fn set_dismiss_on_escape(&mut self, dismiss: bool) {
        self.dismiss_on_escape_override = StyleOverride::explicit(dismiss);
        self.dirty |= self.style.dismiss_on_escape != dismiss;
        self.style.dismiss_on_escape = dismiss;
    }
}

impl Widget for Modal {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let pref = self.content.preferred_size();
        Vec2::new(
            pref.x + self.style.content_padding.x * 2.0,
            pref.y + self.style.content_padding.y * 2.0,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if !self.visible {
            self.bounds = Rect::from_min_max(origin, origin);
            self.content_bounds = Rect::from_min_max(origin, origin);
            self.dirty = false;
            self.layout_dirty = false;
            return;
        }

        let max_width = max_size.x.max(0.0);
        let max_height = max_size.y.max(0.0);
        let size = Vec2::new(max_width, max_height);
        self.bounds = Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));

        let available = Vec2::new(
            (size.x - self.style.content_padding.x * 2.0).max(0.0),
            (size.y - self.style.content_padding.y * 2.0).max(0.0),
        );
        let preferred = self.content.preferred_size();
        let content_size = Vec2::new(preferred.x.min(available.x), preferred.y.min(available.y));
        let content_origin = Vec2::new(
            origin.x + (size.x - content_size.x) * 0.5,
            origin.y + (size.y - content_size.y) * 0.5,
        );
        self.content.arrange(Rect::from_min_max(
            content_origin,
            content_origin + content_size,
        ));
        self.content_bounds = self.content.bounds();
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }
        renderer.draw_rect(self.bounds, Some(self.style.overlay_color), None);
        renderer.render_widget(self.content.as_ref());
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if self.visible {
            self.content.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.visible {
            visitor(self.content.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible {
            visitor(self.content.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ModalStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self.visible || ctx.current_target() != self.id {
            return;
        }

        if ctx.phase() != UiEventPhase::Target {
            return;
        }

        if let UiEventKind::Pointer(pointer) = &event.kind {
            let inside_content = rect_contains(self.content_bounds, pointer.position);
            match pointer.kind {
                PointerEventKind::Enter | PointerEventKind::Leave => {}
                PointerEventKind::Down => {
                    self.background_pressed = !inside_content;
                    if !inside_content {
                        ctx.stop_propagation();
                    }
                }
                PointerEventKind::Up => {
                    if self.background_pressed
                        && !inside_content
                        && self.style.dismiss_on_background
                    {
                        self.set_visible(false);
                        ctx.emit_action(UiActionKind::Dismissed);
                        ctx.stop_propagation();
                    }
                    self.background_pressed = false;
                }
                PointerEventKind::Move => {
                    if !inside_content {
                        ctx.stop_propagation();
                    }
                    if inside_content {
                        self.background_pressed = false;
                    }
                }
                PointerEventKind::Cancel => {
                    self.background_pressed = false;
                    ctx.release_pointer();
                }
            }
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            layout_participation: LayoutParticipation::Overlay,
            visibility: {

        if self.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            hit_test_visible: self.is_visible(),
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

impl crate::widgets::widget::OverlayWidget for Modal {

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::Modal,
            bounds: self.bounds,
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy {
                outside_pointer: false,
                escape: self.style.dismiss_on_escape,
                modal_background: self.style.dismiss_on_background,
                timeout: false,
            },
            focus_scope: true,
            portal: true,
            creates_stacking_context: true,
        })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.visible {
            self.arrange(viewport);
        }
    }

    fn dismiss_overlay(
        &mut self,
        reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.visible
            || match reason {
                super::overlay::OverlayDismissReason::Escape => !self.style.dismiss_on_escape,
                super::overlay::OverlayDismissReason::ModalBackground => {
                    !self.style.dismiss_on_background
                }
                _ => true,
            }
        {
            return None;
        }
        self.set_visible(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Modal {
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target == self.id && *action == crate::SemanticsAction::Dismiss {
            self.dismiss_overlay(super::overlay::OverlayDismissReason::Escape)
        } else {
            None
        }
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Dialog,
            actions: if self.style.dismiss_on_escape {
                vec![crate::SemanticsActionKind::Dismiss]
            } else {
                Vec::new()
            },
            ..Default::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Modal {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds())
    }
}


impl Modal {
    fn apply_resolved_style(&mut self, mut style: ModalStyle) {
        style.dismiss_on_background = self
            .dismiss_on_background_override
            .resolve(style.dismiss_on_background);
        style.dismiss_on_escape = self
            .dismiss_on_escape_override
            .resolve(style.dismiss_on_escape);
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ModalStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ModalStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.content_padding == other.content_padding
            && self.dismiss_on_background == other.dismiss_on_background
            && self.dismiss_on_escape == other.dismiss_on_escape
    }
}

impl Modal {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}
