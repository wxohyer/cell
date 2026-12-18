//! 具有视口边界与运行作用域隔离能力的通用 EUI 消息浮层宿主。
//!
//! 既可用于锚定到画布/区域视口的局部屏幕消息（指针穿透），
//! 也可用于全局顶栏通知（如导入结果提示）。

use std::any::Any;

use eui::{
    BoundedSemanticsWidget, DeclarativeError, EventContext, LayoutParticipation, Message,
    OverlayDescriptor, OverlayPointerPolicy, OverlayWidget, Renderer, Theme, UiEvent, Widget,
    WidgetExt, WidgetFactoryRegistry, WidgetId, WidgetInvalidation, WidgetLayoutDescriptor,
    WidgetPolicy, WidgetSemantics,
};
use math::{Rect, Vec2};

/// 通用消息浮层宿主：支持局部视口裁剪、全局模式以及按作用域键隔离旧消息。
pub struct ScopedMessageHost<S: Copy + PartialEq + 'static = ()> {
    pub message: Message,
    pub viewport: Option<Rect>,
    global: bool,
    scope: Option<S>,
}

impl<S: Copy + PartialEq + 'static> ScopedMessageHost<S> {
    /// 创建锚定到局部视口的屏幕消息宿主（最多 8 条、顶部偏移 12px、指针穿透）。
    pub fn new_screen() -> Self {
        let mut message = Message::new();
        message.set_max_count(8);
        message.set_top(12.0);
        Self {
            message,
            viewport: None,
            global: false,
            scope: None,
        }
    }

    /// 创建全局视口消息宿主（自动铺满当前窗口视口）。
    pub fn new_global(max_count: usize, top: f32) -> Self {
        let mut message = Message::new();
        message.set_max_count(max_count);
        message.set_top(top);
        Self {
            message,
            viewport: None,
            global: true,
            scope: None,
        }
    }

    /// 读取当前绑定的展示作用域。
    pub fn scope(&self) -> Option<S> {
        self.scope
    }

    /// 切换展示作用域；仅作用域变化时清空上一作用域遗留消息。
    pub fn set_scope(&mut self, scope: Option<S>) {
        if self.scope != scope {
            self.message.destroy(None);
            self.scope = scope;
        }
    }

    /// 兼容既有蓝图运行消息命名。
    pub fn runtime_scope(&self) -> Option<S> {
        self.scope()
    }

    /// 兼容既有蓝图运行消息命名。
    pub fn set_runtime_scope(&mut self, scope: Option<S>) {
        self.set_scope(scope);
    }

    /// 在声明式工厂中注册一个局部屏幕消息标签。
    pub fn register_screen_tag(
        registry: &mut WidgetFactoryRegistry,
        tag: &'static str,
    ) -> Result<(), DeclarativeError> {
        registry.register(tag, |_, _| Ok(Box::new(Self::new_screen())))?;
        registry.register_layout_descriptor(
            tag,
            WidgetLayoutDescriptor {
                participation: Some(LayoutParticipation::Overlay),
                ..Default::default()
            },
        )?;
        Ok(())
    }

    /// 在声明式工厂中注册一个全局消息标签。
    pub fn register_global_tag(
        registry: &mut WidgetFactoryRegistry,
        tag: &'static str,
        max_count: usize,
        top: f32,
    ) -> Result<(), DeclarativeError> {
        registry.register(tag, move |_, _| {
            Ok(Box::new(Self::new_global(max_count, top)))
        })?;
        registry.register_layout_descriptor(
            tag,
            WidgetLayoutDescriptor {
                participation: Some(LayoutParticipation::Overlay),
                ..Default::default()
            },
        )?;
        Ok(())
    }
}

impl<S: Copy + PartialEq + 'static> Widget for ScopedMessageHost<S> {
    fn id(&self) -> WidgetId {
        self.message.id()
    }

    fn bounds(&self) -> Rect {
        self.message.bounds()
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }

    fn layout(&mut self, _: Vec2, _: Vec2) {}

    fn render(&self, _: &mut Renderer) {}

    fn apply_theme(&mut self, theme: &Theme) {
        self.message.apply_theme(theme);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.message.invalidation()
    }

    fn mark_clean(&mut self) {
        self.message.mark_clean();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.message.handle_event(ctx, event);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_participation: LayoutParticipation::Overlay,
            needs_frame: self.message.needs_frame(),
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_overlay(&self) -> Option<&dyn OverlayWidget> {
        Some(self)
    }

    fn as_overlay_mut(&mut self) -> Option<&mut dyn OverlayWidget> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }
}

impl<S: Copy + PartialEq + 'static> OverlayWidget for ScopedMessageHost<S> {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        self.message.overlay_descriptor().map(|mut descriptor| {
            if !self.global {
                descriptor.pointer_policy = OverlayPointerPolicy::PassThrough;
            }
            descriptor
        })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.global {
            self.message.set_available_bounds(viewport);
            return;
        }
        if let Some(bounds) = self.viewport {
            let min = Vec2::new(
                bounds.min.x.max(viewport.min.x),
                bounds.min.y.max(viewport.min.y),
            );
            let max = Vec2::new(
                bounds.max.x.min(viewport.max.x),
                bounds.max.y.min(viewport.max.y),
            );
            if max.x > min.x && max.y > min.y {
                self.message
                    .set_available_bounds(Rect::from_min_max(min, max));
                return;
            }
        }
        self.message.destroy(None);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.message.render_overlay(renderer);
    }
}

impl<S: Copy + PartialEq + 'static> BoundedSemanticsWidget for ScopedMessageHost<S> {
    fn semantics(&self) -> WidgetSemantics {
        self.message.semantics()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_replacement_and_clear_drop_previous_messages() {
        let mut host = ScopedMessageHost::<u64>::new_screen();
        host.set_scope(Some(1));
        host.message.info("first");
        host.set_scope(Some(1));
        assert_eq!(host.message.items().len(), 1);
        host.set_scope(Some(2));
        assert!(host.message.is_empty());
        host.message.info("second");
        host.set_scope(None);
        assert!(host.message.is_empty());
    }
}
