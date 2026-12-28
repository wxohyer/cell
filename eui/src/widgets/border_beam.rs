//! 容器边框上的装饰性流光；内容、输入和语义仍由原有子控件负责。

#![allow(deprecated)]
mod config;
mod geometry;

pub use config::*;

use std::cell::RefCell;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{
    MotionTheme, Renderer, Theme,
    layout::{LayoutSupport, MeasureInput},
    widgets::widget::{
        EventContext, HitTestBehavior, LayoutConstraints, PointerEventKind, UiEvent, UiEventKind,
        UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetSemantics,
        WidgetUpdate,
    },
};

use super::{FrameContainer, visual::expand_rect};

/// 为一个内容子树添加流光边框，不占额外布局空间，不接管子树输入或作品状态。
#[deprecated(
    since = "0.2.0",
    note = "请迁移至 NodeDecorations + UiEffect::BorderBeam（如 XML `effect=\"border-beam(...)\"`），旧独立 BorderBeam 控件仅作兼容过渡保留"
)]
pub struct BorderBeam {
    id: WidgetId,
    content: WidgetRef,
    config: BorderBeamConfig,
    bounds: Rect,
    viewport: Option<Rect>,
    phase: f64,
    hovered: bool,
    motion_allowed: bool,
    primary: Color32,
    primary_hover: Color32,
    dirty: bool,
    layout_dirty: bool,
    geometry: RefCell<geometry::BeamGeometryCache>,
}

impl BorderBeam {
    /// 包裹唯一内容，默认以主题色每六秒顺时针绕行一周。
    pub fn new(content: WidgetRef) -> Self {
        let theme = Theme::default();
        Self {
            id: Uuid::new_v4(),
            content,
            config: BorderBeamConfig::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            viewport: None,
            phase: 0.0,
            hovered: false,
            motion_allowed: theme.motion.enabled && !theme.motion.reduced_motion,
            primary: theme.palette.accent,
            primary_hover: super::visual::lerp_color(theme.palette.accent, Color32::white(), 0.12),
            dirty: true,
            layout_dirty: true,
            geometry: RefCell::new(geometry::BeamGeometryCache::default()),
        }
    }

    /// 读取已通过资源预算和数值校验的配置。
    pub fn config(&self) -> &BorderBeamConfig {
        &self.config
    }

    /// 原子校验并静默替换装饰配置；无变化不失效，失败保留旧配置与动画相位。
    pub fn set_config(&mut self, config: BorderBeamConfig) -> Result<(), BorderBeamConfigError> {
        config.validate()?;
        if self.config != config {
            self.config = config;
            self.dirty = true;
        }
        Ok(())
    }

    /// 访问原有内容，不产生额外容器副本。
    pub fn content(&self) -> &WidgetRef {
        &self.content
    }

    /// 修改原有内容；调用方仍须通过内容本身的正式接口更新展示或业务状态。
    pub fn content_mut(&mut self) -> &mut WidgetRef {
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.content
    }

    /// 读取归一化动画相位，供诊断观察；停止、隐藏与减少动态效果时保持原相位。
    pub fn animation_phase(&self) -> f32 {
        self.phase as f32
    }

    /// 从直接 FrameContainer 内容继承四角与边框外扩，显式配置只覆盖对应字段。
    fn outline(&self) -> (Rect, CornerRadii) {
        let frame = self
            .content
            .as_any()
            .downcast_ref::<FrameContainer>()
            .map(FrameContainer::frame);
        let outset = self.config.outset.unwrap_or_else(|| {
            frame
                .and_then(|frame| frame.stroke())
                .map_or(0.0, |stroke| stroke.width.max(0.0))
        });
        let host = frame.map_or(self.bounds, |frame| {
            frame.layout_rects(self.content.bounds()).fill
        });
        let rect = expand_rect(host, outset);
        let radii = self
            .config
            .radius
            .map(CornerRadii::same)
            .or_else(|| frame.map(|frame| frame.rounding()))
            .unwrap_or(CornerRadii::ZERO);
        (rect, radii.normalized(rect.size()))
    }

    /// 判断动画是否有实际可见的装饰；滚动祖先裁剪由 Scene 的共享视口合同传入。
    fn beam_visible(&self) -> bool {
        if !self.config.enabled
            || !self.motion_allowed
            || self.config.size <= 1.0e-4
            || self.config.line_width <= 0.0
            || (self.config.hover_only && !self.hovered)
            || !self.content.visibility().is_visible()
        {
            return false;
        }
        let has_color = match &self.config.color {
            BorderBeamColor::Theme => self.primary.a() > 0 || self.primary_hover.a() > 0,
            BorderBeamColor::Solid(color) => color.a() > 0,
            BorderBeamColor::Gradient(stops) => stops.iter().any(|stop| stop.color.a() > 0),
        };
        if !has_color {
            return false;
        }
        let (rect, _) = self.outline();
        geometry::valid_rect(rect)
            && self
                .config
                .line_width
                .min(rect.width().min(rect.height()) * 0.5)
                > 1.0e-4
            && self
                .viewport
                .is_none_or(|viewport| geometry::intersects(rect, viewport))
    }

    /// 按同一 Slot 排列内容；流光外扩仅影响绘制，不改变测量和命中边界。
    fn arrange_content(&mut self, rect: Rect, slot: bool) {
        if !geometry::valid_bounds(rect) {
            return;
        }
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        if slot {
            self.content.arrange_in_slot(rect);
        } else {
            self.content.arrange(rect);
        }
        self.layout_dirty = false;
    }

    pub(crate) fn update_frame(&mut self, delta_seconds: f32, motion: MotionTheme) -> WidgetUpdate {
        let allowed = motion.enabled && !motion.reduced_motion;
        if self.motion_allowed != allowed {
            self.motion_allowed = allowed;
            self.dirty = true;
        }
        if self.beam_visible() && delta_seconds.is_finite() && delta_seconds > 0.0 {
            self.phase = (self.phase + f64::from(delta_seconds) / f64::from(self.config.duration))
                .rem_euclid(1.0);
            self.dirty = true;
        }
        WidgetUpdate::default()
    }
}

impl Widget for BorderBeam {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.content.preferred_size()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.content.measure(constraints)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        // 与 FrameContainer 一样接收父级分配的矩形；内容仍按其原有 arrange 合同排列。
        // 不能重新用子节点的固有尺寸缩小父级明确给出的 SizeBox 区域。
        self.arrange_content(Rect::from_min_max(origin, origin + max_size), false);
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(self.content.as_ref());
        if self.beam_visible() {
            let (rect, radii) = self.outline();
            renderer.push_clip(rect);
            self.render_beams(renderer, rect, radii);
            renderer.pop_clip();
        }
    }
    fn handle_event(&mut self, context: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = event.kind {
            let update = self.update_frame(delta_seconds, context.motion_theme());
            context.apply_widget_update(update);
            return;
        }
        // Enter/Leave 对祖先也单独路由；捕获 Move 能观察子控件，不消费其事件。
        if context.phase() == UiEventPhase::Bubble {
            return;
        }
        let previous = self.hovered;
        if let UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                PointerEventKind::Move => {
                    self.hovered = context.is_window_focused()
                        && geometry::contains(self.bounds, pointer.position);
                }
                PointerEventKind::Enter if event.target == self.id => {
                    self.hovered = context.is_window_focused();
                }
                PointerEventKind::Leave if event.target == self.id => self.hovered = false,
                PointerEventKind::Cancel => self.hovered = false,
                _ => {}
            }
        }
        if previous != self.hovered && self.config.hover_only {
            self.dirty = true;
            context.request_paint();
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.content.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }
    fn apply_theme(&mut self, theme: &Theme) {
        let hover = super::visual::lerp_color(theme.palette.accent, Color32::white(), 0.12);
        let motion = theme.motion.enabled && !theme.motion.reduced_motion;
        if self.primary != theme.palette.accent
            || self.primary_hover != hover
            || self.motion_allowed != motion
        {
            self.primary = theme.palette.accent;
            self.primary_hover = hover;
            self.motion_allowed = motion;
            self.dirty = true;
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
            needs_frame: self.beam_visible(),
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

impl crate::widgets::widget::OverlayWidget for BorderBeam {
    fn prepare_overlay(&mut self, viewport: Rect) {
        let before = self.beam_visible();
        self.viewport = Some(viewport);
        if before != self.beam_visible() {
            self.dirty = true;
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for BorderBeam {
    fn bounded_semantics(
        &self,
        _: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics::default())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0).then_some(self.content.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            Some(self.content.as_mut())
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for BorderBeam {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            Vec2::ZERO
        } else {
            self.content.measure_with(input)
        }
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange_content(rect, true);
    }
}
