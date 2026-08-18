//! 视觉装饰容器：用 `Frame` 包裹一个子控件，绘制背景、描边和阴影。

use math::{Rect, Vec2};
use uuid::Uuid;

use crate::{
    frame::Frame,
    renderer::{Renderer, StrokeStyle},
    widgets::widget::{Widget, WidgetId, WidgetRef},
};

/// 装饰型容器控件，使用 [`Frame`] 为内部子控件绘制背景、描边与阴影。
///
/// 容器会根据外层框架的边距调整子控件布局，同时在渲染阶段负责
/// 绘制配置好的填充色、描边以及阴影效果。
pub struct FrameContainer {
    id: WidgetId,
    frame: Frame,
    content: WidgetRef,
    bounds: Rect,
    content_rect: Rect,
    dirty: bool,
}

impl FrameContainer {
    /// 构造一个新的帧容器，并包裹给定的子控件。
    pub fn new(frame: Frame, content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            frame,
            content,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
        }
    }

    /// 访问底层的帧配置。
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// 修改底层的帧配置，并标记需要重新绘制。
    pub fn frame_mut(&mut self) -> &mut Frame {
        self.dirty = true;
        &mut self.frame
    }

    /// 获取子控件的不可变引用。
    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// 获取子控件的可变引用。
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        &mut self.content
    }

    /// 替换当前包裹的子控件。
    pub fn set_content(&mut self, content: WidgetRef) {
        self.content = content;
        self.dirty = true;
    }

    fn total_margin_size(&self) -> Vec2 {
        let margin = self.frame.total_margin();
        Vec2::new(margin.horizontal(), margin.vertical())
    }
}

impl Widget for FrameContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.content.preferred_size();
        let margin = self.total_margin_size();
        Vec2::new(content.x + margin.x, content.y + margin.y)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );

        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        let content_rect = self.frame.content_rect_from_outer(new_bounds);
        let size = Vec2::new(
            (content_rect.width()).max(0.0),
            (content_rect.height()).max(0.0),
        );
        self.content.arrange(Rect::from_min_max(
            content_rect.min,
            content_rect.min + size,
        ));
        if self.content_rect.min != content_rect.min || self.content_rect.max != content_rect.max {
            self.content_rect = content_rect;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let fill_rect = self.frame.fill_rect(self.content_rect);
        let stroke = self
            .frame
            .stroke()
            .filter(|stroke| stroke.width > f32::EPSILON);
        let stroke = stroke.map(|stroke| StrokeStyle::new(stroke.color, stroke.width));
        let shadow = self.frame.shadow();
        let shadow = if shadow.color.a() > 0
            && (shadow.blur > 0.0
                || shadow.spread.abs() > f32::EPSILON
                || shadow.offset.length_squared() > f32::EPSILON)
        {
            Some(shadow)
        } else {
            None
        };

        if self.frame.fill().is_some() || stroke.is_some() || shadow.is_some() {
            renderer.draw_rounded_rect_with_shadow(
                fill_rect,
                self.frame.rounding(),
                self.frame.fill(),
                stroke,
                shadow,
            );
        }

        renderer.render_widget(self.content.as_ref());
    }

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        self.content.is_dirty()
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.content.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
