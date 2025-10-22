use std::any::Any;

use math::{Rect, Vec2};

use crate::renderer::Renderer;

use super::{event_context::EventContext, ui_event::UiEvent, widget_id::WidgetId};

/// 所有 UI 控件必须实现的基础接口。
pub trait Widget: Any {
    /// 控件唯一标识。
    fn id(&self) -> WidgetId;
    /// 返回在理想情况下的尺寸，用于布局。
    fn preferred_size(&self) -> Vec2;
    /// 根据父布局给出的矩形重新计算自身与子控件位置。
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    /// 控件在画布上的实际矩形。
    fn bounds(&self) -> Rect;
    /// 将绘制命令写入渲染器。
    fn render(&self, renderer: &mut Renderer);
    /// 控件当前是否需要重新生成几何。
    fn is_dirty(&self) -> bool;
    /// 渲染完成后清除脏标记。
    fn mark_clean(&mut self);
    /// 允许向下转型。
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// 处理从 UI 场景分发的事件，默认实现为空。
    fn handle_event(&mut self, _ctx: &mut EventContext<'_>, _event: &UiEvent) {}
}

/// 简化 Box<dyn Widget> 的类型别名。
pub type WidgetRef = Box<dyn Widget>;
