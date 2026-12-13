//! Inspector 对齐选项的窄适配；通用交互、语义和绘制复用 EUI SegmentedControl。
use eui::{WidgetExt, WidgetSurface};
use eui::{
    EventContext, IconRef, LayoutConstraints, Renderer, SegmentItem, SegmentedControl,
    SegmentedSize, SegmentedStyle, Theme, UiActionValue, UiEvent, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Rect, Vec2};

/// 对齐值所属轴；Cross 表示没有共同的物理方向，仅显示相对含义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentAxis {
    Horizontal,
    Vertical,
    Cross,
}
/// 与作者 Slot 字段对应的展示值，不持有文档或执行命令。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentChoice {
    Start,
    Center,
    End,
    Stretch,
}
impl AlignmentChoice {
    pub const ALL: [Self; 4] = [Self::Start, Self::Center, Self::End, Self::Stretch];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Center => "Center",
            Self::End => "End",
            Self::Stretch => "Stretch",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.name().eq_ignore_ascii_case(value))
    }
}

fn choice_label(choice: AlignmentChoice) -> &'static str {
    match choice {
        AlignmentChoice::Start => "起点",
        AlignmentChoice::Center => "居中",
        AlignmentChoice::End => "终点",
        AlignmentChoice::Stretch => "拉伸",
    }
}

fn icon(axis: AlignmentAxis, choice: AlignmentChoice) -> Option<IconRef> {
    Some(IconRef::from_static(match (axis, choice) {
        (AlignmentAxis::Cross, _) => return None,
        (AlignmentAxis::Horizontal, AlignmentChoice::Start) => "cell/editor/align-left",
        (AlignmentAxis::Horizontal, AlignmentChoice::Center) => "cell/editor/align-center-x",
        (AlignmentAxis::Horizontal, AlignmentChoice::End) => "cell/editor/align-right",
        (AlignmentAxis::Horizontal, AlignmentChoice::Stretch) => "cell/editor/align-stretch-x",
        (AlignmentAxis::Vertical, AlignmentChoice::Start) => "cell/editor/align-top",
        (AlignmentAxis::Vertical, AlignmentChoice::Center) => "cell/editor/align-center-y",
        (AlignmentAxis::Vertical, AlignmentChoice::End) => "cell/editor/align-bottom",
        (AlignmentAxis::Vertical, AlignmentChoice::Stretch) => "cell/editor/align-stretch-y",
    }))
}
fn axis_label(axis: AlignmentAxis) -> &'static str {
    match axis {
        AlignmentAxis::Horizontal => "水平对齐",
        AlignmentAxis::Vertical => "垂直对齐",
        AlignmentAxis::Cross => "交叉对齐",
    }
}

/// 把领域对齐值映射为受控分段选项，保留原 SelectionChanged(Text) 提交协议。
/// None 表示混合值；用户意图不改当前投影，只有宿主命令结果同步后才更新高亮。
/// 与内部控件共享一个 WidgetId，不注册第二个输入/焦点节点。
pub struct AlignmentStripWidget {
    control: SegmentedControl,
    axis: AlignmentAxis,
}
impl AlignmentStripWidget {
    pub fn new(axis: AlignmentAxis) -> Self {
        let mut control = SegmentedControl::from_items(AlignmentChoice::ALL.map(|choice| {
            let label = choice_label(choice);
            let mut item = SegmentItem::new(if axis == AlignmentAxis::Cross {
                label
            } else {
                ""
            })
            .with_semantics_label(label)
            .with_selection_value(UiActionValue::Text(choice.name().into()));
            item.icon = icon(axis, choice);
            item
        }));
        control.set_size(SegmentedSize::Small);
        control.set_block(true);
        control.set_controlled(true);
        control.set_selection(None);
        control.set_semantics_label(Some(axis_label(axis).into()));
        let mut widget = Self { control, axis };
        widget.apply_theme(&Theme::default());
        widget
    }
    pub fn set_selected(&mut self, selected: Option<AlignmentChoice>) {
        let selected = selected.map(|choice| {
            self.control.segments()[AlignmentChoice::ALL
                .iter()
                .position(|c| *c == choice)
                .unwrap()]
            .id
        });
        self.control.set_selection(selected);
    }
    pub fn selected(&self) -> Option<AlignmentChoice> {
        self.control
            .selected_index()
            .map(|index| AlignmentChoice::ALL[index])
    }
    /// 实际正在展示的轴；无共同方向时返回 Cross。
    pub fn axis(&self) -> AlignmentAxis {
        self.axis
    }
    pub fn set_axis(&mut self, axis: AlignmentAxis) {
        if self.axis == axis {
            return;
        }
        if self.axis == AlignmentAxis::Cross || axis == AlignmentAxis::Cross {
            // 文本和图标互换需要重新测量，但不替换选项、选择值或 ID。
            for (item, choice) in self
                .control
                .segments_mut()
                .iter_mut()
                .zip(AlignmentChoice::ALL)
            {
                item.label = if axis == AlignmentAxis::Cross {
                    choice_label(choice).into()
                } else {
                    String::new()
                };
                item.icon = icon(axis, choice);
            }
        } else {
            for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
                let id = self.control.segments()[index].id;
                self.control.set_segment_icon(id, icon(axis, choice));
            }
        }
        self.axis = axis;
        self.control
            .set_semantics_label(Some(axis_label(axis).into()));
    }
    pub fn set_enabled(&mut self, enabled: bool) {
        self.control.set_enabled(enabled);
    }
}
impl Widget for AlignmentStripWidget {
    fn id(&self) -> WidgetId {
        self.control.id()
    }
    fn bounds(&self) -> Rect {
        self.control.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        self.control.preferred_size()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.control.measure(constraints)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.control
            .arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.control.handle_event(ctx, event);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.control.render(renderer);
    }
    fn apply_theme(&mut self, theme: &Theme) {
        let mut style = SegmentedStyle::from_theme_size(theme, SegmentedSize::Small);
        if theme.mode == eui::ThemeMode::Light {
            // 选中底板滑动期间，图标在轨道和底板上都应清晰可见。
            style.background = theme.palette.elevated;
            style.visuals.selected.fill = theme.palette.surface;
            style.visuals.selected.text = theme.palette.accent;
            style.visuals.selected.border = Some(theme.palette.accent);
            style.selected_shadow = None;
        }
        style.icon_size = 18.;
        style.min_size.x = 144.;
        self.control.set_style(style);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.control.invalidation()
    }
    fn mark_clean(&mut self) {
        self.control.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if self.control.is_focusable() { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            layout_support: self.control.layout_support(),
            enabled: self.control.is_enabled(),
            needs_frame: self.control.needs_frame(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for AlignmentStripWidget {
    fn semantics(&self) -> WidgetSemantics {
        self.control.semantics()
    }
    fn bounded_semantics(
        &self,
        budget: &mut eui::SemanticsBudget,
    ) -> Result<WidgetSemantics, eui::SemanticsSnapshotError> {
        self.control.bounded_semantics(budget)
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.control.bounded_semantics_child_count()
    }
    fn bounded_select_options(
        &self,
        budget: &mut eui::SemanticsBudget,
    ) -> Result<Vec<eui::SemanticsSelectOption>, eui::SemanticsSnapshotError> {
        self.control.bounded_select_options(budget)
    }
    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        self.control.semantics_children()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        self.control.perform_semantics_action(target, action)
    }
}

impl eui::WidgetSurface for AlignmentStripWidget {
    fn arrange_in_slot(&mut self, bounds: Rect) {
        self.control.arrange_in_slot(bounds);
    }
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        self.control.collect_icon_requests(collector);
    }
}

#[cfg(test)]
mod tests;
