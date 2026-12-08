use std::any::Any;

use math::{Rect, Vec2};

use crate::{motion::MotionTheme, renderer::Renderer, style::Theme};

use super::{
    PointerEventKind, UiEventPhase,
    event_context::EventContext,
    interaction::EventState,
    runtime_update::WidgetUpdate,
    ui_event::{UiEvent, UiEventKind},
    widget_id::WidgetId,
};

/// 父布局在测量阶段提供的最小与最大逻辑尺寸；构造函数负责归一化区间。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutConstraints {
    pub min: Vec2,
    pub max: Vec2,
}

impl LayoutConstraints {
    pub fn new(min: Vec2, max: Vec2) -> Self {
        let min = Vec2::new(min.x.max(0.0), min.y.max(0.0));
        let max = Vec2::new(max.x.max(min.x), max.y.max(min.y));
        Self { min, max }
    }

    pub fn loose(max: Vec2) -> Self {
        Self::new(Vec2::ZERO, max)
    }

    pub fn tight(size: Vec2) -> Self {
        let size = Vec2::new(size.x.max(0.0), size.y.max(0.0));
        Self {
            min: size,
            max: size,
        }
    }

    pub fn constrain(self, size: Vec2) -> Vec2 {
        let size = Vec2::new(
            if size.x.is_finite() {
                size.x.max(0.0)
            } else {
                self.min.x
            },
            if size.y.is_finite() {
                size.y.max(0.0)
            } else {
                self.min.y
            },
        );
        Vec2::new(
            size.x.clamp(self.min.x, self.max.x),
            size.y.clamp(self.min.y, self.max.y),
        )
    }

    /// 移除对称留边，并保持归一化后的最小／最大尺寸边界。
    pub fn deflate(self, padding: Vec2) -> Self {
        let padding = Vec2::new(
            if padding.x.is_finite() {
                padding.x.max(0.0)
            } else {
                0.0
            },
            if padding.y.is_finite() {
                padding.y.max(0.0)
            } else {
                0.0
            },
        );
        let delta = padding * 2.0;
        Self::new(
            Vec2::new(
                (self.min.x - delta.x).max(0.0),
                (self.min.y - delta.y).max(0.0),
            ),
            Vec2::new(
                (self.max.x - delta.x).max(0.0),
                (self.max.y - delta.y).max(0.0),
            ),
        )
    }
}

/// 使控件当前状态呈现出来所需的最低刷新级别。
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum WidgetInvalidation {
    /// 缓存的布局与绘制输出仍然有效。
    #[default]
    Clean,
    /// 需要重新生成绘制几何，但现有布局边界仍然有效。
    Paint,
    /// 期望尺寸或排列后的边界可能变化，需要重新布局及绘制。
    Layout,
}

/// 指定行内表面及后代的命中参与方式；与可见性和启用状态相互独立。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HitTestBehavior {
    #[default]
    SelfAndChildren,
    ChildrenOnly,
    None,
}

impl WidgetInvalidation {
    pub fn needs_paint(self) -> bool {
        self >= Self::Paint
    }

    pub fn needs_layout(self) -> bool {
        self >= Self::Layout
    }
}

/// 保留节点的统一布局、绘制、路由输入及能力分发核心接口（24 方法）。
///
/// 具体控件拥有自身展示和临时交互状态；Scene 统一管理路径、焦点、捕获与浮层栈。
/// 低频协议（浮层、剪贴板、有界语义、表面扩展）拆分至独立能力 trait，由默认返回 `None`
/// 的分发入口按需暴露；只读策略聚合在 [`WidgetPolicy`] 中。
pub trait Widget: Any {
    /// 返回具体 Rust 类型名，供诊断与导出节点命名。
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
    /// 控件唯一标识。
    fn id(&self) -> WidgetId;
    /// 返回在理想情况下的尺寸，用于布局。
    fn preferred_size(&self) -> Vec2;
    /// 在给定约束下测量期望尺寸，不分配最终坐标。
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    /// 根据父布局给出的矩形重新计算自身与子控件位置。
    fn layout(&mut self, origin: Vec2, max_size: Vec2);
    /// 控件在画布上的实际矩形。
    fn bounds(&self) -> Rect;
    /// 将绘制命令写入渲染器。
    fn render(&self, renderer: &mut Renderer);
    /// 报告此节点自身的失效级别，不包含后代。
    fn invalidation(&self) -> WidgetInvalidation;
    /// 渲染完成后清除脏标记。
    fn mark_clean(&mut self);
    /// 按绘制顺序访问活动的结构子节点。
    fn visit_children(&self, _visitor: &mut dyn FnMut(&dyn Widget)) {}
    /// 按绘制顺序访问活动的结构子节点。
    fn visit_children_mut(&mut self, _visitor: &mut dyn FnMut(&mut dyn Widget)) {}
    /// 只应用此控件自身拥有的运行主题角色，并保留显式样式覆盖。
    fn apply_theme(&mut self, _theme: &Theme) {}
    /// 通过统一入口处理单个路由事件或帧推进事件（`UiEventKind::Frame`）。
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
    }
    /// 返回控件只读策略与高频状态标志快照。
    fn widget_policy(&self) -> super::capabilities::WidgetPolicy {
        super::capabilities::WidgetPolicy::DEFAULT
    }
    /// 允许向下转型。
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// 浮层能力分发入口。
    fn as_overlay(&self) -> Option<&dyn super::capabilities::OverlayWidget> {
        None
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn super::capabilities::OverlayWidget> {
        None
    }
    /// 剪贴板与文本编辑会话能力分发入口。
    fn as_clipboard(&self) -> Option<&dyn super::capabilities::ClipboardWidget> {
        None
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn super::capabilities::ClipboardWidget> {
        None
    }
    /// 语义与有界辅助功能能力分发入口。
    fn as_bounded_semantics(&self) -> Option<&dyn super::capabilities::BoundedSemanticsWidget> {
        None
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn super::capabilities::BoundedSemanticsWidget> {
        None
    }
    /// 布局 Slot、绘制包络、图标收集与滚轮滚动能力分发入口。
    fn as_surface(&self) -> Option<&dyn super::capabilities::WidgetSurface> {
        None
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn super::capabilities::WidgetSurface> {
        None
    }
}

/// 简化 `Box<dyn Widget>` 的类型别名。
pub type WidgetRef = Box<dyn Widget>;

/// 供控件 `handle_event` 复用的标准指针捕获与 `EventState` 归一化分发辅助函数。
pub fn dispatch_event_state(
    ctx: &mut EventContext<'_>,
    event: &UiEvent,
    apply: impl FnOnce(EventState, f32, MotionTheme) -> WidgetUpdate,
) {
    if ctx.phase() == UiEventPhase::Target
        && let UiEventKind::Pointer(pointer) = &event.kind
    {
        match pointer.kind {
            PointerEventKind::Down => ctx.capture_pointer(),
            PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
            PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
        }
    }
    if let Some(interaction) =
        EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
    {
        let update = apply(interaction, 0.0, ctx.motion_theme());
        ctx.apply_widget_update(update);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_constraints_normalize_and_constrain_each_axis() {
        let constraints = LayoutConstraints::new(Vec2::new(20.0, 10.0), Vec2::new(5.0, 40.0));
        assert_eq!(constraints.min, Vec2::new(20.0, 10.0));
        assert_eq!(constraints.max, Vec2::new(20.0, 40.0));
        assert_eq!(
            constraints.constrain(Vec2::new(100.0, 0.0)),
            Vec2::new(20.0, 10.0)
        );

        let tight = LayoutConstraints::tight(Vec2::new(64.0, 32.0));
        assert_eq!(tight.constrain(Vec2::ZERO), Vec2::new(64.0, 32.0));

        let inner = LayoutConstraints::new(Vec2::new(20.0, 12.0), Vec2::new(100.0, 80.0))
            .deflate(Vec2::new(8.0, 10.0));
        assert_eq!(inner.min, Vec2::new(4.0, 0.0));
        assert_eq!(inner.max, Vec2::new(84.0, 60.0));
        assert_eq!(
            constraints.constrain(Vec2::new(f32::NAN, f32::INFINITY)),
            constraints.min
        );
    }
}
