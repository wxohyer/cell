use crate::widgets::widget::WidgetSurface;
use super::*;

/// 初始尺寸和限制使用逻辑像素或整个 Splitter 的比例。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitterSize {
    Pixels(f32),
    Percent(f32),
}
impl SplitterSize {
    pub fn parse(text: &str) -> Result<Self, SplitterError> {
        let text = text.trim();
        let value = if let Some(percent) = text.strip_suffix('%') {
            Self::Percent(
                percent
                    .parse::<f32>()
                    .map_err(|_| SplitterError("invalid percentage"))?
                    / 100.,
            )
        } else {
            Self::Pixels(
                text.strip_suffix("px")
                    .unwrap_or(text)
                    .parse()
                    .map_err(|_| SplitterError("invalid size"))?,
            )
        };
        value.validate()?;
        Ok(value)
    }
    pub fn validate(self) -> Result<(), SplitterError> {
        match self {
            Self::Pixels(v) if v.is_finite() && v >= 0. => Ok(()),
            Self::Percent(v) if v.is_finite() && (0. ..=1.).contains(&v) => Ok(()),
            _ => Err(SplitterError(
                "size must be finite, nonnegative; percentage must be 0..100%",
            )),
        }
    }
    pub(super) fn resolve(self, total: f32) -> f32 {
        match self {
            Self::Pixels(v) => v,
            Self::Percent(v) => v * total,
        }
    }
}

/// 单面板初始尺寸、上下限、可调整与可折叠策略，进入 Splitter 前统一校验。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitterPanelConfig {
    pub default_size: Option<SplitterSize>,
    pub min: SplitterSize,
    pub max: Option<SplitterSize>,
    pub resizable: bool,
    pub collapsible: bool,
}
impl Default for SplitterPanelConfig {
    fn default() -> Self {
        Self {
            default_size: None,
            min: SplitterSize::Pixels(0.),
            max: None,
            resizable: true,
            collapsible: false,
        }
    }
}
impl SplitterPanelConfig {
    pub fn validate(&self) -> Result<(), SplitterError> {
        self.min.validate()?;
        if let Some(v) = self.max {
            v.validate()?;
        }
        if let Some(v) = self.default_size {
            v.validate()?;
        }
        if let Some(max) = self.max {
            let reversed = match (self.min, max) {
                (SplitterSize::Pixels(a), SplitterSize::Pixels(b))
                | (SplitterSize::Percent(a), SplitterSize::Percent(b)) => a > b,
                _ => false,
            };
            if reversed {
                return Err(SplitterError("panel min exceeds max"));
            }
        }
        Ok(())
    }
}

/// 保留单个正文的区域。排列尺寸与折叠状态只由 Splitter 拥有。
pub struct SplitterPanel {
    pub(super) id: WidgetId,
    pub(super) content: WidgetRef,
    pub(super) config: SplitterPanelConfig,
    pub(super) bounds: Rect,
    pub(super) collapsed: bool,
    pub(super) restore_size: f32,
}
impl SplitterPanel {
    /// 以 typed 正文创建保留面板，默认配置交由 Splitter 统一校验。
    pub fn new<W: Widget + 'static>(content: W) -> Self {
        Self::with_widget(Box::new(content))
    }
    /// 接管动态正文并为面板建立稳定身份，排列尺寸仍由 Splitter 决定。
    pub fn with_widget(content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            content,
            config: Default::default(),
            bounds: empty_rect(),
            collapsed: false,
            restore_size: 0.,
        }
    }
    /// 保存待使用配置；加入 Splitter 或修改正式配置时再统一校验。
    pub fn with_config(mut self, config: SplitterPanelConfig) -> Self {
        self.config = config;
        self
    }
    pub fn config(&self) -> SplitterPanelConfig {
        self.config
    }
    pub fn id(&self) -> WidgetId {
        self.id
    }
    pub fn content_id(&self) -> WidgetId {
        self.content.id()
    }
    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }
    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }
    fn active(&self) -> bool {
        !self.collapsed && self.bounds.width() > 0. && self.bounds.height() > 0.
    }
}
impl Widget for SplitterPanel {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        self.content.preferred_size()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.content.measure(constraints)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.active() {
            renderer.push_clip(self.bounds);
            renderer.render_widget(self.content.as_ref());
            renderer.pop_clip();
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        WidgetInvalidation::Clean
    }
    fn mark_clean(&mut self) {
        self.content.mark_clean();
    }
    fn visit_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        if self.active() {
            f(self.content.as_ref());
        }
    }
    fn visit_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        if self.active() {
            f(self.content.as_mut());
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
            visibility: {

        if self.active() {
            crate::WidgetVisibility::Visible
        } else {
            crate::WidgetVisibility::Collapsed
        }
    
},
            hit_test_behavior: crate::HitTestBehavior::ChildrenOnly,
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

impl crate::widgets::widget::BoundedSemanticsWidget for SplitterPanel {
    fn bounded_semantics(
        &self,
        _: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics::with_role(SemanticsRole::Group))
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, i: usize) -> Option<&dyn Widget> {
        (i == 0 && self.active()).then_some(self.content.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, i: usize) -> Option<&mut dyn Widget> {
        if i == 0 && self.active() {
            Some(self.content.as_mut())
        } else {
            None
        }
    }
    fn bounded_semantics_child_clip(&self, _: usize) -> Option<Rect> {
        Some(self.bounds)
    }
}

impl crate::widgets::widget::WidgetSurface for SplitterPanel {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.bounds = rect;
        if self.active() {
            self.content.arrange_in_slot(rect);
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn visit_all_children(&self, f: &mut dyn FnMut(&dyn Widget)) {
        f(self.content.as_ref());
    }
    fn visit_all_children_mut(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(self.content.as_mut());
    }
}
