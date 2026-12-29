//! 视觉装饰容器：用 `Frame` 包裹一个子控件，绘制背景、描边和阴影。

use math::{Color32, CornerRadii, Rect, Stroke, Vec2};
use uuid::Uuid;

use crate::{
    frame::{Frame, FrameBrush, FrameRole, Margin, Shadow, SurfaceEffects},
    layout::{LayoutSupport, MeasureInput},
    renderer::{Renderer, StrokeStyle},
    style::{StyleOverride, Theme},
    widgets::widget::{LayoutConstraints, Widget, WidgetId, WidgetRef},
};

/// 选择不裁剪子内容，或按内容矩形、填充矩形裁剪。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameClip {
    #[default]
    None,
    ContentRect,
    FillRect,
}

/// 逐字段保存显式框架覆盖，仅覆盖已声明字段，保留其余主题继承。
#[derive(Clone, Copy, Debug, Default)]
struct FrameOverrides {
    inner_margin: StyleOverride<Margin>,
    outer_margin: StyleOverride<Margin>,
    fill: StyleOverride<Option<Color32>>,
    brush: StyleOverride<FrameBrush>,
    stroke: StyleOverride<Option<Stroke>>,
    rounding: StyleOverride<CornerRadii>,
    shadow: StyleOverride<Shadow>,
    effects: StyleOverride<Option<SurfaceEffects>>,
}

impl FrameOverrides {
    fn apply(self, mut frame: Frame) -> Frame {
        if let StyleOverride::Override(value) = self.inner_margin {
            frame = frame.with_inner_margin(value);
        }
        if let StyleOverride::Override(value) = self.outer_margin {
            frame = frame.with_outer_margin(value);
        }
        if let StyleOverride::Override(value) = self.fill {
            frame = frame.with_fill(value);
        }
        if let StyleOverride::Override(value) = self.brush {
            frame = frame.with_brush(value);
        }
        if let StyleOverride::Override(value) = self.stroke {
            frame = frame.with_stroke(value);
        }
        if let StyleOverride::Override(value) = self.rounding {
            frame = frame.with_rounding(value);
        }
        if let StyleOverride::Override(value) = self.shadow {
            frame = frame.with_shadow(value);
        }
        if let StyleOverride::Override(value) = self.effects {
            frame = frame.with_effects(value);
        }
        frame
    }
}

/// 用 [`Frame`] 装饰一个子控件，按框架边距排列内容，并管理裁剪和局部主题覆盖。
pub struct FrameContainer {
    id: WidgetId,
    frame: Frame,
    role: Option<FrameRole>,
    overrides: FrameOverrides,
    theme: Theme,
    clip: FrameClip,
    content: WidgetRef,
    bounds: Rect,
    fill_rect: Rect,
    content_rect: Rect,
    dirty: bool,
    layout_dirty: bool,
}

impl FrameContainer {
    /// 构造一个新的帧容器，并包裹给定的子控件。
    pub fn new(frame: Frame, content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            frame,
            role: None,
            overrides: FrameOverrides::default(),
            theme: Theme::default(),
            clip: FrameClip::None,
            content,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            fill_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 按语义角色建立主题框架并接管内容子树，后续主题更新保留局部覆盖。
    pub fn themed(role: FrameRole, content: WidgetRef) -> Self {
        let theme = Theme::default();
        let mut container = Self::new(Frame::from_role(role, &theme), content);
        container.role = Some(role);
        container.theme = theme;
        container
    }

    /// 访问底层的帧配置。
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// 修改底层的帧配置，并标记需要重新绘制。
    pub fn frame_mut(&mut self) -> &mut Frame {
        self.role = None;
        self.overrides = FrameOverrides::default();
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.frame
    }

    /// 采用完整显式框架，清除主题角色与稀疏覆盖；边距或描边宽度变化才使布局失效。
    pub fn set_frame(&mut self, frame: Frame) {
        self.role = None;
        self.overrides = FrameOverrides::default();
        self.apply_frame(frame);
    }

    /// 比较框架几何与外观，仅在边距或描边宽度改变时请求重新布局。
    fn apply_frame(&mut self, frame: Frame) {
        if self.frame == frame {
            return;
        }
        let layout_changed = self.frame.inner_margin() != frame.inner_margin()
            || self.frame.outer_margin() != frame.outer_margin()
            || self.frame.stroke().map(|stroke| stroke.width)
                != frame.stroke().map(|stroke| stroke.width);
        self.frame = frame;
        self.dirty = true;
        self.layout_dirty |= layout_changed;
    }

    /// 以指定主题重建语义角色基线，再叠加逐字段显式覆盖。
    pub(crate) fn frame_for_theme(&self, theme: &Theme) -> Frame {
        self.role.map_or(self.frame, |role| {
            self.overrides.apply(Frame::from_role(role, theme))
        })
    }

    pub fn role(&self) -> Option<FrameRole> {
        self.role
    }

    /// 切换主题角色并清空旧局部覆盖；None 保留当前框架外观。
    pub fn set_role(&mut self, role: Option<FrameRole>) {
        if self.role == role {
            return;
        }
        self.role = role;
        self.overrides = FrameOverrides::default();
        let frame = role
            .map(|role| Frame::from_role(role, &self.theme))
            .unwrap_or(self.frame);
        self.apply_frame(frame);
    }

    pub fn clip(&self) -> FrameClip {
        self.clip
    }

    /// 切换子内容裁剪策略，仅请求重新绘制。
    pub fn set_clip(&mut self, clip: FrameClip) {
        if self.clip != clip {
            self.clip = clip;
            self.dirty = true;
        }
    }

    /// 设置内容内边距并记录该字段的主题覆盖，实际变化时重新布局。
    pub fn set_inner_margin(&mut self, margin: Margin) {
        if self.role.is_some() {
            self.overrides.inner_margin = StyleOverride::explicit(margin);
        }
        self.apply_frame(self.frame.with_inner_margin(margin));
    }

    /// 设置框架外边距并记录该字段的主题覆盖，实际变化时重新布局。
    pub fn set_outer_margin(&mut self, margin: Margin) {
        if self.role.is_some() {
            self.overrides.outer_margin = StyleOverride::explicit(margin);
        }
        self.apply_frame(self.frame.with_outer_margin(margin));
    }

    /// 设置可为空的填充色覆盖，同时恢复 brush 的继承；颜色变化只请求绘制。
    pub fn set_fill(&mut self, fill: Option<Color32>) {
        if self.role.is_some() {
            self.overrides.fill = StyleOverride::explicit(fill);
            self.overrides.brush = StyleOverride::Inherited;
        }
        self.apply_frame(self.frame.with_fill(fill));
    }

    /// 设置画刷覆盖，同时恢复 fill 的继承，不接管其他框架字段。
    pub fn set_brush(&mut self, brush: FrameBrush) {
        if self.role.is_some() {
            self.overrides.brush = StyleOverride::explicit(brush);
            self.overrides.fill = StyleOverride::Inherited;
        }
        self.apply_frame(self.frame.with_brush(brush));
    }

    /// 设置可为空的描边覆盖；描边宽度变化使布局失效，其他变化仅使绘制失效。
    pub fn set_stroke(&mut self, stroke: Option<Stroke>) {
        if self.role.is_some() {
            self.overrides.stroke = StyleOverride::explicit(stroke);
        }
        self.apply_frame(self.frame.with_stroke(stroke));
    }

    /// 设置局部圆角覆盖，仅在外观变化时请求绘制。
    pub fn set_rounding(&mut self, rounding: CornerRadii) {
        if self.role.is_some() {
            self.overrides.rounding = StyleOverride::explicit(rounding);
        }
        self.apply_frame(self.frame.with_rounding(rounding));
    }

    /// 设置局部阴影覆盖，仅在外观变化时请求绘制。
    pub fn set_shadow(&mut self, shadow: Shadow) {
        if self.role.is_some() {
            self.overrides.shadow = StyleOverride::explicit(shadow);
        }
        self.apply_frame(self.frame.with_shadow(shadow));
    }

    /// 设置局部表面视觉特效覆盖，仅在外观变化时请求绘制。
    pub fn set_effects(&mut self, effects: Option<SurfaceEffects>) {
        if self.role.is_some() {
            self.overrides.effects = StyleOverride::explicit(effects);
        }
        self.apply_frame(self.frame.with_effects(effects));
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
        self.layout_dirty = true;
    }

    fn total_margin_size(&self) -> Vec2 {
        let margin = self.frame.total_margin();
        Vec2::new(margin.horizontal(), margin.vertical())
    }

    fn layout_rect(&mut self, bounds: Rect, slot: bool) {
        if self.bounds != bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
        let rects = self.frame.layout_rects(bounds);
        let content_rect = rects.content;
        let size = Vec2::new(
            content_rect.width().max(0.0),
            content_rect.height().max(0.0),
        );
        let assigned = Rect::from_min_max(content_rect.min, content_rect.min + size);
        if slot {
            self.content.arrange_in_slot(assigned);
        } else {
            self.content.arrange(assigned);
        }
        if self.content_rect != content_rect {
            self.content_rect = content_rect;
            self.dirty = true;
        }
        if self.fill_rect != rects.fill {
            self.fill_rect = rects.fill;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }
}

impl Widget for FrameContainer {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let margin = self.total_margin_size();
        let content_constraints = LayoutConstraints::new(
            Vec2::new(
                (constraints.min.x - margin.x).max(0.0),
                (constraints.min.y - margin.y).max(0.0),
            ),
            Vec2::new(
                (constraints.max.x - margin.x).max(0.0),
                (constraints.max.y - margin.y).max(0.0),
            ),
        );
        let content = self.content.measure(content_constraints);
        constraints.constrain(Vec2::new(content.x + margin.x, content.y + margin.y))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_rect(Rect::from_min_max(origin, origin + max_size), false);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let fill_rect = self.fill_rect;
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

        let effects = self.frame.effects().filter(|e| !e.is_empty());
        let mut active_filter_layer = None;
        if let Some(effects) = effects {
            let solid_fill = match self.frame.brush() {
                FrameBrush::Solid(fill) => Some(fill),
                _ => None,
            };
            // DropShadow 必须在 LayerBlur 离屏层之外先绘制，避免外阴影被一起模糊裁剪
            if shadow.is_some() {
                renderer.draw_rounded_surface(
                    fill_rect,
                    self.frame.rounding(),
                    None,
                    None,
                    shadow,
                    Some(
                        SurfaceEffects::default()
                            .with_drop_shadow_show_behind(effects.drop_shadow_show_behind),
                    ),
                );
            }
            if let Some(layer_blur) = effects.layer_blur {
                active_filter_layer = renderer.begin_filter_layer(fill_rect, layer_blur);
            }
            let inner_effects = SurfaceEffects {
                drop_shadow_show_behind: true,
                layer_blur: None,
                ..effects
            };
            if matches!(self.frame.brush(), FrameBrush::Solid(_) | FrameBrush::None) {
                renderer.draw_rounded_surface(
                    fill_rect,
                    self.frame.rounding(),
                    solid_fill,
                    stroke,
                    None,
                    Some(inner_effects),
                );
            } else {
                // 非纯色画刷（九宫格 / SDF 九宫格）保留画刷底图，在其后挂载叠加特效
                match self.frame.brush() {
                    FrameBrush::NineSlice(brush) => {
                        if let Some(info) = renderer.image_info(brush.image) {
                            renderer.draw_nine_slice(
                                fill_rect,
                                &info,
                                brush.slice,
                                brush.tint,
                                false,
                                false,
                            );
                        }
                    }
                    FrameBrush::SdfNineSlice(brush) => {
                        if let Some(info) = renderer.image_info(brush.image) {
                            let range = if brush.distance_range.is_finite()
                                && brush.distance_range > 0.0
                            {
                                brush.distance_range
                            } else {
                                info.sdf_distance_range.unwrap_or(1.0)
                            };
                            if let Some(glow) = brush.glow.filter(|glow| glow.width > 0.0) {
                                renderer.draw_sdf_glow_nine_slice(
                                    fill_rect,
                                    &info,
                                    brush.slice,
                                    range,
                                    glow.width,
                                    glow.color,
                                );
                            }
                            renderer.draw_sdf_fill_nine_slice(
                                fill_rect,
                                &info,
                                brush.slice,
                                range,
                                brush.fill,
                            );
                            if let Some(stroke) = brush.stroke.filter(|stroke| stroke.width > 0.0) {
                                renderer.draw_sdf_stroke_nine_slice(
                                    fill_rect,
                                    &info,
                                    brush.slice,
                                    range,
                                    stroke,
                                );
                            }
                        }
                    }
                    _ => {}
                }
                renderer.draw_rounded_surface(
                    fill_rect,
                    self.frame.rounding(),
                    None,
                    stroke,
                    None,
                    Some(inner_effects),
                );
            }
        } else {
            let migration_route = crate::widgets::surface::classify_legacy_frame(&self.frame);
            let rounding = self.frame.rounding();
            let is_square = rounding.top_left <= f32::EPSILON
                && rounding.top_right <= f32::EPSILON
                && rounding.bottom_right <= f32::EPSILON
                && rounding.bottom_left <= f32::EPSILON;
            if migration_route == crate::widgets::surface::FrameMigrationRoute::ZeroDraw {
                // Layout-only invisible frame: zero draw calls.
            } else if migration_route
                == crate::widgets::surface::FrameMigrationRoute::FlatRectFastPath
                && is_square
            {
                // Pure axis-aligned flat solid rect (`mode == 0.0`) so opaque frames enter
                // Pass 1 Early-Z directly without analytic rounded-rect SDF tessellation.
                if fill_rect.width() > f32::EPSILON && fill_rect.height() > f32::EPSILON {
                    if let FrameBrush::Solid(fill) = self.frame.brush() {
                        if fill.a() > 0 {
                            renderer.draw_rect(fill_rect, Some(fill), None);
                        }
                    }
                    if stroke.is_some() {
                        renderer.draw_rect(fill_rect, None, stroke);
                    }
                }
            } else {
                if shadow.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        fill_rect,
                        self.frame.rounding(),
                        None,
                        None,
                        shadow,
                    );
                }
                match self.frame.brush() {
                    FrameBrush::None => {}
                    FrameBrush::Solid(fill) => renderer.draw_rounded_rect_with_shadow(
                        fill_rect,
                        self.frame.rounding(),
                        Some(fill),
                        None,
                        None,
                    ),
                    FrameBrush::NineSlice(brush) => {
                        if let Some(info) = renderer.image_info(brush.image) {
                            renderer.draw_nine_slice(
                                fill_rect,
                                &info,
                                brush.slice,
                                brush.tint,
                                false,
                                false,
                            );
                        }
                    }
                    FrameBrush::SdfNineSlice(brush) => {
                        if let Some(info) = renderer.image_info(brush.image) {
                            let range =
                                if brush.distance_range.is_finite() && brush.distance_range > 0.0 {
                                    brush.distance_range
                                } else {
                                    info.sdf_distance_range.unwrap_or(1.0)
                                };
                            if let Some(glow) = brush.glow.filter(|glow| glow.width > 0.0) {
                                renderer.draw_sdf_glow_nine_slice(
                                    fill_rect,
                                    &info,
                                    brush.slice,
                                    range,
                                    glow.width,
                                    glow.color,
                                );
                            }
                            renderer.draw_sdf_fill_nine_slice(
                                fill_rect,
                                &info,
                                brush.slice,
                                range,
                                brush.fill,
                            );
                            if let Some(stroke) = brush.stroke.filter(|stroke| stroke.width > 0.0) {
                                renderer.draw_sdf_stroke_nine_slice(
                                    fill_rect,
                                    &info,
                                    brush.slice,
                                    range,
                                    stroke,
                                );
                            }
                        }
                    }
                }
                if stroke.is_some() {
                    renderer.draw_rounded_rect_with_shadow(
                        fill_rect,
                        self.frame.rounding(),
                        None,
                        stroke,
                        None,
                    );
                }
            }
        }

        let clip = match self.clip {
            FrameClip::None => None,
            FrameClip::ContentRect => Some(self.content_rect),
            FrameClip::FillRect => Some(self.fill_rect),
        };
        if let Some(clip) = clip {
            renderer.push_clip(clip);
        }
        renderer.render_widget(self.content.as_ref());
        if clip.is_some() {
            renderer.pop_clip();
        }
        if let Some(layer_id) = active_filter_layer {
            renderer.end_filter_layer(layer_id);
        }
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
        self.content.mark_clean();
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(self.content.as_ref());
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(self.content.as_mut());
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if let Some(role) = self.role {
            self.apply_frame(self.overrides.apply(Frame::from_role(role, theme)));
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
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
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

impl crate::widgets::widget::BoundedSemanticsWidget for FrameContainer {

    fn bounded_semantics(
        &self,
        _budget: &mut crate::SemanticsBudget,
    ) -> Result<crate::WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(crate::WidgetSemantics::default())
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

impl crate::widgets::widget::WidgetSurface for FrameContainer {

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let margin = self.total_margin_size();
        let constraints = input.constraints.deflate(margin * 0.5);
        let child_input = MeasureInput {
            constraints,
            known_outer_size: [
                input.known_outer_size[0].map(|width| (width - margin.x).max(0.0)),
                input.known_outer_size[1].map(|height| (height - margin.y).max(0.0)),
            ],
        };
        let content = self.content.measure_with(child_input);
        input.constraints.constrain(content + margin)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout_rect(rect, true);
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::WidgetSurface;
    use super::*;
    use crate::widgets::{Label, Typography, TypographyEllipsis, WidgetInvalidation};
    use crate::{FontAtlas, NineSlice, NineSliceBrush, SdfBrush, SdfGlow, UiTextureAtlas};
    use std::{cell::RefCell, rc::Rc};

    struct MeasureProbe {
        id: WidgetId,
        inputs: Rc<RefCell<Vec<MeasureInput>>>,
        bounds: Rect,
    }

    impl Widget for MeasureProbe {
        fn id(&self) -> WidgetId {
            self.id
        }
        fn preferred_size(&self) -> Vec2 {
            Vec2::new(80.0, 24.0)
        }
        fn layout(&mut self, origin: Vec2, max_size: Vec2) {
            self.bounds = Rect::from_min_max(origin, origin + max_size);
        }
        fn bounds(&self) -> Rect {
            self.bounds
        }
        fn render(&self, _: &mut Renderer) {}
        fn mark_clean(&mut self) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
        fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
            if false {
                crate::widgets::widget::WidgetInvalidation::Layout
            } else {
                crate::widgets::widget::WidgetInvalidation::Clean
            }
        }
        fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
        fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
            Some(self)
        }
    }

impl crate::widgets::widget::WidgetSurface for MeasureProbe {
        fn measure_with(&self, input: MeasureInput) -> Vec2 {
            self.inputs.borrow_mut().push(input);
            input.constraints.constrain(self.preferred_size())
        }
}

    #[test]
    fn slot_measure_preserves_known_axes_through_host_frame_and_size_box() {
        use crate::{ApplicationLayerHost, SizeBox};

        let inputs = Rc::new(RefCell::new(Vec::new()));
        let mut sized = SizeBox::new().with_child(MeasureProbe {
            id: Uuid::new_v4(),
            inputs: inputs.clone(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        });
        sized.set_padding(Vec2::splat(5.0));
        let frame = FrameContainer::new(
            Frame::none().with_inner_margin(Margin::same(10.0)),
            Box::new(sized),
        );
        let host = ApplicationLayerHost::new(Box::new(frame));
        let input = MeasureInput {
            constraints: LayoutConstraints::new(Vec2::new(200.0, 0.0), Vec2::new(200.0, 400.0)),
            known_outer_size: [Some(200.0), None],
        };
        assert_eq!(host.measure_with(input), Vec2::new(200.0, 54.0));
        let inputs = inputs.borrow();
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].known_outer_size, [Some(170.0), None]);
        assert_eq!(inputs[0].constraints.max, Vec2::new(170.0, 370.0));
        assert_eq!(inputs[0].constraints.min, Vec2::new(170.0, 0.0));
    }

    #[test]
    fn paint_only_frame_changes_do_not_request_layout() {
        let mut frame = FrameContainer::new(Frame::none(), Box::new(Label::new("content")));
        frame.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        frame.mark_clean();

        frame.set_fill(Some(Color32::from_rgb(20, 30, 40)));
        assert_eq!(frame.invalidation(), WidgetInvalidation::Paint);
        frame.mark_clean();

        frame.set_inner_margin(Margin::same(8.0));
        assert_eq!(frame.invalidation(), WidgetInvalidation::Layout);
    }

    #[test]
    fn constrained_frame_keeps_child_and_fill_rectangles_valid() {
        let mut frame = FrameContainer::new(
            Frame::none()
                .with_inner_margin(Margin::same(20.0))
                .with_outer_margin(Margin::same(20.0)),
            Box::new(Label::new("content")),
        );
        frame.layout(Vec2::ZERO, Vec2::new(10.0, 6.0));

        assert!(frame.content_rect.min.x <= frame.content_rect.max.x);
        assert!(frame.content_rect.min.y <= frame.content_rect.max.y);
        assert!(frame.fill_rect.min.x <= frame.fill_rect.max.x);
        assert!(frame.fill_rect.min.y <= frame.fill_rect.max.y);
    }

    #[test]
    fn frame_measure_tracks_expanded_wrapped_typography_height() {
        let mut paragraph = Typography::paragraph(
            "Expanded typography must reflow the owning frame instead of painting outside it. \
             Width-aware measurement keeps every wrapped line inside the parent container.",
        );
        paragraph.set_ellipsis(Some(TypographyEllipsis {
            rows: 1,
            expandable: true,
            collapsible: true,
            ..TypographyEllipsis::default()
        }));

        let mut frame = FrameContainer::new(
            Frame::none().with_inner_margin(Margin::same(8.0)),
            Box::new(paragraph),
        );
        let constraints = LayoutConstraints::loose(Vec2::new(220.0, f32::INFINITY));
        let collapsed = frame.measure(constraints);

        frame
            .content_mut()
            .as_any_mut()
            .downcast_mut::<Typography>()
            .unwrap()
            .set_expanded(true);
        let expanded = frame.measure(constraints);
        assert!(expanded.y > collapsed.y);

        frame.layout(Vec2::ZERO, expanded);
        let child_bounds = frame.content().bounds();
        assert!(child_bounds.max.x <= frame.content_rect.max.x + 0.5);
        assert!(child_bounds.max.y <= frame.content_rect.max.y + 0.5);
    }

    #[test]
    fn managed_frame_tracks_theme_and_preserves_explicit_overrides() {
        let mut frame = FrameContainer::themed(FrameRole::Surface, Box::new(Label::new("content")));
        let custom_fill = Color32::from_rgb(10, 20, 30);
        frame.set_fill(Some(custom_fill));
        frame.apply_theme(&Theme::light());

        assert_eq!(frame.role(), Some(FrameRole::Surface));
        assert_eq!(frame.frame().fill(), Some(custom_fill));
    }

    #[test]
    fn clip_changes_are_paint_only() {
        let mut frame = FrameContainer::new(Frame::none(), Box::new(Label::new("content")));
        frame.layout(Vec2::ZERO, Vec2::new(200.0, 80.0));
        frame.mark_clean();
        frame.set_clip(FrameClip::FillRect);

        assert_eq!(frame.invalidation(), WidgetInvalidation::Paint);
    }

    #[test]
    fn nine_slice_frame_uses_the_shared_grid_path() {
        let mut atlas = UiTextureAtlas::new(32, 32);
        let handle = atlas.insert_rgba8(16, 16, &[255; 16 * 16 * 4]);
        let brush = FrameBrush::NineSlice(NineSliceBrush {
            image: handle,
            slice: NineSlice::new(4.0, 4.0, 4.0, 4.0),
            tint: Color32::white(),
        });
        let mut frame =
            FrameContainer::new(Frame::none().with_brush(brush), Box::new(Label::new("")));
        frame.layout(Vec2::ZERO, Vec2::new(100.0, 60.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, Some(&atlas));
        frame.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 54);
    }

    #[test]
    fn sdf_frame_emits_fill_stroke_and_glow_grid_modes() {
        let mut atlas = UiTextureAtlas::new(32, 32);
        let handle = atlas.insert_sdf_rgba8(16, 16, &[128; 16 * 16 * 4], 12.0);
        let brush = FrameBrush::SdfNineSlice(SdfBrush {
            image: handle,
            slice: NineSlice::new(4.0, 4.0, 4.0, 4.0),
            distance_range: 0.0,
            fill: Color32::white(),
            stroke: Some(Stroke::new(2.0, Color32::from_rgb(20, 30, 40))),
            glow: Some(SdfGlow {
                color: Color32::from_rgba_unmultiplied(30, 60, 90, 120),
                width: 6.0,
            }),
        });
        let mut frame =
            FrameContainer::new(Frame::none().with_brush(brush), Box::new(Label::new("")));
        frame.layout(Vec2::ZERO, Vec2::new(100.0, 60.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, Some(&atlas));
        frame.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(mesh.vertices.len(), 48);
        assert_eq!(mesh.indices.len(), 162);
        assert!(mesh.vertices.iter().any(|vertex| vertex.mode == 6.0));
        assert!(mesh.vertices.iter().any(|vertex| vertex.mode == 7.0));
        assert!(mesh.vertices.iter().any(|vertex| vertex.mode == 8.0));
        assert!(mesh.vertices.iter().all(|vertex| vertex.data[0] == 12.0));
    }

    #[test]
    fn phase1_effects_emit_expected_modes_and_param_table() {
        let effects = SurfaceEffects::default()
            .with_drop_shadow_show_behind(false)
            .with_inner_shadow(Some(crate::InnerShadow {
                offset: Vec2::new(0.0, 2.0),
                spread: 0.0,
                blur: 8.0,
                color: Color32::from_rgba_unmultiplied(255, 255, 255, 120),
            }))
            .with_noise(Some(crate::NoiseEffect::default()))
            .with_texture(Some(crate::TextureEffect::default()));
        let mut frame = FrameContainer::new(
            Frame::none()
                .with_fill(Color32::from_rgb(30, 40, 50))
                .with_rounding(CornerRadii::new(4.0, 12.0, 8.0, 16.0))
                .with_shadow(Shadow {
                    offset: Vec2::new(0.0, 6.0),
                    spread: 0.0,
                    blur: 16.0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
                })
                .with_effects(effects),
            Box::new(Label::new("ok")),
        );
        frame.layout(Vec2::ZERO, Vec2::new(160.0, 90.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        frame.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert!(!mesh.effect_params.is_empty());
        for expected_mode in [
            cell_graphics::EFFECT_ROUNDED_FILL_MODE,
            cell_graphics::EFFECT_DROP_SHADOW_MODE,
            cell_graphics::EFFECT_INNER_SHADOW_MODE,
            cell_graphics::EFFECT_NOISE_MODE,
            cell_graphics::EFFECT_TEXTURE_MODE,
        ] {
            assert!(
                mesh.vertices.iter().any(|v| v.mode == expected_mode),
                "missing vertex mode {expected_mode}"
            );
        }
    }

    #[test]
    fn phase2_layer_blur_and_phase3_backdrop_emit_barriers() {
        let mut font = FontAtlas::default();

        // LayerBlur wraps children between BeginFilterLayer and EndFilterLayer
        let blur_effects = SurfaceEffects::default()
            .with_layer_blur(Some(crate::BlurEffect::Progressive {
                start: 0.0,
                end: 24.0,
                angle_deg: 180.0,
            }));
        let mut frame = FrameContainer::new(
            Frame::none()
                .with_fill(Color32::from_rgb(30, 40, 50))
                .with_effects(blur_effects),
            Box::new(Label::new("blur")),
        );
        frame.layout(Vec2::ZERO, Vec2::new(140.0, 60.0));
        let mut renderer = Renderer::new(&mut font, None);
        frame.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.filter_layers.len(), 1);
        assert!(
            mesh.draw_ranges
                .iter()
                .any(|r| r.kind == cell_graphics::UiDrawKind::BeginFilterLayer)
        );
        assert!(
            mesh.draw_ranges
                .iter()
                .any(|r| r.kind == cell_graphics::UiDrawKind::EndFilterLayer)
        );

        // Glass emits a sharp BackdropSnapshot and EFFECT_GLASS_MODE quad
        let glass_effects = SurfaceEffects::default().with_backdrop(Some(crate::BackdropEffect::Glass {
            refraction: 0.74,
            depth: 0.48,
            dispersion: 0.62,
            frost: 0.14,
            angle_deg: 315.0,
        }));
        let mut glass_frame = FrameContainer::new(
            Frame::none()
                .with_fill(Color32::from_rgba_unmultiplied(255, 255, 255, 40))
                .with_effects(glass_effects),
            Box::new(Label::new("glass")),
        );
        glass_frame.layout(Vec2::ZERO, Vec2::new(200.0, 120.0));
        let mut renderer = Renderer::new(&mut font, None);
        glass_frame.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert_eq!(mesh.backdrop_requests.len(), 1);
        assert!(mesh.backdrop_requests[0].need_sharp_src);
        assert!(
            mesh.draw_ranges
                .iter()
                .any(|r| r.kind == cell_graphics::UiDrawKind::BackdropSnapshot)
        );
        assert!(
            mesh.vertices
                .iter()
                .any(|v| v.mode == cell_graphics::EFFECT_GLASS_MODE)
        );
    }

    #[test]
    fn declarative_frame_enforces_glass_and_backdrop_blur_mutex() {
        let factories = crate::WidgetFactoryRegistry::new();
        let err = match crate::DeclarativeUi::new(
            r#"<Frame backdrop-blur-mode="uniform" backdrop-blur-radius="20" glass-enabled="true"><Label text="conflict"/></Frame>"#,
            "",
            &factories,
            std::collections::BTreeMap::new(),
            Color32::transparent(),
            crate::FontAtlas::default(),
        ) {
            Ok(_) => panic!("expected mutex error"),
            Err(err) => err,
        };
        assert!(
            err.to_string().contains("mutually exclusive"),
            "expected mutex error, got: {err}"
        );
    }

    #[test]
    fn scroll_translation_and_capture_split_keep_backdrop_and_filter_bounds_synced() {
        let mut font = crate::FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        let viewport = Rect::from_min_max(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        let delta = Vec2::new(0.0, -180.0);
        let card = Rect::from_min_max(Vec2::new(100.0, 300.0), Vec2::new(300.0, 420.0));

        let glass_effects = crate::SurfaceEffects::default()
            .with_layer_blur(Some(crate::BlurEffect::Uniform { radius: 10.0 }))
            .with_backdrop(Some(crate::BackdropEffect::Glass {
                refraction: 0.7,
                depth: 0.5,
                dispersion: 0.4,
                frost: 0.1,
                angle_deg: 315.0,
            }));

        renderer.render_translated_clipped(viewport, delta, |r| {
            let cap = r.begin_capture();
            let fid = r.begin_filter_layer(card, crate::BlurEffect::Uniform { radius: 10.0 });
            r.draw_rounded_surface(
                card,
                CornerRadii::same(20.0),
                Some(Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
                None,
                None,
                Some(glass_effects),
            );
            if let Some(id) = fid {
                r.end_filter_layer(id);
            }
            let captured = r.end_capture(cap);
            assert_eq!(captured.filter_layers.len(), 1);
            assert_eq!(captured.backdrop_requests.len(), 1);
            assert!(
                captured
                    .draw_ranges
                    .iter()
                    .any(|range| range.kind == cell_graphics::UiDrawKind::BackdropSnapshot)
            );
            assert!(
                captured
                    .draw_ranges
                    .iter()
                    .any(|range| range.kind == cell_graphics::UiDrawKind::BeginFilterLayer)
            );
            r.draw_mesh(&captured).unwrap();
        });

        let mesh = renderer.into_mesh();
        assert_eq!(mesh.filter_layers.len(), 1);
        assert_eq!(mesh.backdrop_requests.len(), 1);
        assert_eq!(mesh.filter_layers[0].bounds.min.y, card.min.y + delta.y);
        assert_eq!(mesh.filter_layers[0].bounds.max.y, card.max.y + delta.y);
        assert!(
            mesh.backdrop_requests[0].bounds.min.y <= card.min.y + delta.y + 0.01
                && mesh.backdrop_requests[0].bounds.max.y >= card.max.y + delta.y - 0.01,
            "backdrop bounds must translate with card on scroll: {:?}",
            mesh.backdrop_requests[0].bounds
        );
    }

    #[test]
    fn flat_unrounded_solid_frame_uses_flat_rect_fast_path_mode_zero() {
        let mut font = crate::FontAtlas::default();

        let mut flat = FrameContainer::new(
            Frame::none().with_fill(Color32::from_rgb(24, 28, 36)),
            Box::new(Label::new("")),
        );
        flat.layout(Vec2::ZERO, Vec2::new(200.0, 120.0));
        let mut renderer = Renderer::new(&mut font, None);
        flat.render(&mut renderer);
        let mesh = renderer.into_mesh();

        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices.len(), 6);
        assert!(
            mesh.vertices.iter().all(|v| v.mode == 0.0),
            "flat unrounded solid Frame must emit mode == 0.0 for Pass 1 Early-Z fast path"
        );

        // Rounded Frame must continue emitting analytic rounded-rect fill (mode == -1.0)
        let mut rounded = FrameContainer::new(
            Frame::none()
                .with_fill(Color32::from_rgb(24, 28, 36))
                .with_rounding(12.0),
            Box::new(Label::new("")),
        );
        rounded.layout(Vec2::ZERO, Vec2::new(200.0, 120.0));
        let mut renderer2 = Renderer::new(&mut font, None);
        rounded.render(&mut renderer2);
        let mesh2 = renderer2.into_mesh();
        assert!(
            mesh2.vertices.iter().all(|v| v.mode == -1.0),
            "rounded Frame must preserve analytic rounded-rect mode == -1.0"
        );

        // ZeroDraw Frame must emit zero vertices
        let mut empty = FrameContainer::new(Frame::none(), Box::new(Label::new("")));
        empty.layout(Vec2::ZERO, Vec2::new(200.0, 120.0));
        let mut renderer3 = Renderer::new(&mut font, None);
        empty.render(&mut renderer3);
        let mesh3 = renderer3.into_mesh();
        assert!(mesh3.vertices.is_empty());
    }
}
