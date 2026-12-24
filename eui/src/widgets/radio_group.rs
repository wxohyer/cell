//! 单选组拥有稳定选项身份与唯一值；复用共享单选状态机，独立绘制圆形或按钮外观。
use crate::widgets::widget::{BoundedSemanticsWidget, WidgetExt};
use super::{
    EventContext, SegmentId, SegmentItem, SegmentedControl, UiActionValue, UiEvent, UiEventKind,
    UiKey, UiSelectionKey, Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use crate::{
    LayoutConstraints, Renderer, SemanticsAction, SemanticsBudget, SemanticsNode,
    SemanticsSelectOption, SemanticsSnapshotError, StrokeStyle, Theme,
};
use math::{CornerRadii, Rect, Vec2};
use uuid::Uuid;

pub use super::segmented::{SegmentedOrientation as RadioOrientation, SegmentedSize as RadioSize};

/// 单选项的稳定业务键；标签翻译或排序变化不改变选择身份。
#[derive(Clone, Debug, PartialEq)]
pub struct RadioOption {
    pub key: UiSelectionKey,
    pub label: String,
    pub enabled: bool,
}
impl RadioOption {
    /// 构造初始未选择的单选组；非法选项集合保留为空组。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: UiSelectionKey::Text(key.into()),
            label: label.into(),
            enabled: true,
        }
    }
    /// 使用类型化业务键创建选项。
    pub fn with_key(key: UiSelectionKey, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            enabled: true,
        }
    }
    /// 配置选项启用状态；不改变业务键。
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// 单选项的展示形态。
pub enum RadioOptionType {
    #[default]
    Default,
    Button,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// 按钮选中时采用描边或实底。
pub enum RadioButtonVariant {
    #[default]
    Outline,
    Solid,
}

/// 一个焦点入口、一组虚拟 Radio 与一个选中值；宿主赋值静默，用户变化发出稳定 key。
#[derive(Clone, Debug)]
pub struct RadioGroup {
    inner: SegmentedControl,
    options: Vec<RadioOption>,
    option_type: RadioOptionType,
    button_style: RadioButtonVariant,
    theme: Theme,
    hovered: Option<SegmentId>,
    focus_visible: bool,
}
impl RadioGroup {
    pub const MAX_OPTIONS: usize = 256;
    /// 构造初始未选择的单选组；非法选项集合保留为空组。
    pub fn new(options: impl IntoIterator<Item = RadioOption>) -> Self {
        let mut result = Self {
            inner: SegmentedControl::new(std::iter::empty::<String>()),
            options: vec![],
            option_type: RadioOptionType::Default,
            button_style: RadioButtonVariant::Outline,
            theme: Theme::default(),
            hovered: None,
            focus_visible: false,
        };
        result.set_options(options.into_iter().collect());
        result.restyle();
        result
    }
    /// 原子替换选项；重复 key 或超过预算时保留原组。合法重排保留仍存在的选中值。
    pub fn set_options(&mut self, options: Vec<RadioOption>) -> bool {
        if options.len() > Self::MAX_OPTIONS
            || options
                .iter()
                .any(|o| matches!(&o.key,UiSelectionKey::Text(k) if k.is_empty()))
            || options
                .iter()
                .enumerate()
                .any(|(i, o)| options[..i].iter().any(|p| p.key == o.key))
        {
            return false;
        }
        if self.options == options {
            return true;
        }
        let previous = self.value().cloned();
        let owner = self.id();
        let segments = options
            .iter()
            .enumerate()
            .map(|(index, o)| {
                let key = match &o.key {
                    UiSelectionKey::Text(s) => format!("text:{s}"),
                    UiSelectionKey::StableId(id) => format!("uuid:{id}"),
                };
                let mut item = SegmentItem::new(&o.label)
                    .with_enabled(o.enabled)
                    .with_selection_value(UiActionValue::Selection {
                        index,
                        key: Some(o.key.clone()),
                    });
                item.id = SegmentId::from_uuid(Uuid::new_v5(&owner, key.as_bytes()));
                item
            })
            .collect();
        self.options = options;
        self.inner.set_segments(segments);
        let selected = previous
            .and_then(|key| self.options.iter().position(|o| o.key == key))
            .map(|i| self.inner.segments()[i].id);
        self.inner.set_selection(selected);
        self.hovered = None;
        true
    }
    /// 切换受控模式；开启后用户仅输出意图，选中值由宿主投影。
    pub fn set_controlled(&mut self, controlled: bool) {
        self.inner.set_controlled(controlled);
    }
    /// 查询是否由宿主确认选中值。
    pub fn is_controlled(&self) -> bool {
        self.inner.is_controlled()
    }
    /// 返回当前选项快照。
    pub fn options(&self) -> &[RadioOption] {
        &self.options
    }
    /// 返回当前唯一选中键，未选择时为 None。
    pub fn value(&self) -> Option<&UiSelectionKey> {
        self.inner.selected_index().map(|i| &self.options[i].key)
    }
    /// 静默赋值；未知 key 保留旧值；None 清除选择。
    pub fn set_value(&mut self, key: Option<UiSelectionKey>) -> bool {
        let id = match key {
            None => None,
            Some(key) => {
                let Some(i) = self.options.iter().position(|o| o.key == key) else {
                    return false;
                };
                Some(self.inner.segments()[i].id)
            }
        };
        self.inner.set_selection(id);
        true
    }
    /// 查询整组启用状态。
    pub fn is_enabled(&self) -> bool {
        self.inner.is_enabled()
    }
    /// 静默切换整组门禁；禁用时退役按压与焦点提示。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.inner.set_enabled(enabled);
        if !enabled {
            self.hovered = None;
            self.focus_visible = false;
        }
    }
    /// 返回按钮尺寸预设。
    pub fn size(&self) -> RadioSize {
        self.inner.size()
    }
    /// 配置按钮尺寸；圆形选项保持标准 16 px 指示器与 14 px 标签。
    pub fn set_size(&mut self, size: RadioSize) {
        self.inner.set_size(size);
        self.restyle();
    }
    /// 返回选项排列方向。
    pub fn orientation(&self) -> RadioOrientation {
        self.inner.orientation()
    }
    /// 切换水平或垂直排列，请求重新布局。
    pub fn set_orientation(&mut self, orientation: RadioOrientation) {
        self.inner.set_orientation(orientation);
    }
    /// 查询是否填满父级可用宽度。
    pub fn is_block(&self) -> bool {
        self.inner.is_block()
    }
    /// 配置填满父宽策略；水平选项均分可用宽度。
    pub fn set_block(&mut self, block: bool) {
        self.inner.set_block(block);
    }
    /// 返回圆形或按钮展示类型。
    pub fn option_type(&self) -> RadioOptionType {
        self.option_type
    }
    /// 切换展示类型并重新计算尺寸。
    pub fn set_option_type(&mut self, kind: RadioOptionType) {
        self.option_type = kind;
        self.restyle();
    }
    /// 返回按钮的描边或实底风格。
    pub fn button_style(&self) -> RadioButtonVariant {
        self.button_style
    }
    /// 切换按钮选中风格。
    pub fn set_button_style(&mut self, style: RadioButtonVariant) {
        self.button_style = style;
        self.restyle();
    }
    /// 静默设置整组辅助功能名称。
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        self.inner.set_semantics_label(label);
    }
    /// 查询指定业务键在最近布局中的命中区域。
    pub fn option_bounds(&self, key: &UiSelectionKey) -> Option<Rect> {
        let i = self.options.iter().position(|o| &o.key == key)?;
        self.inner.segment_bounds(self.inner.segments()[i].id)
    }
    fn restyle(&mut self) {
        let mut style = crate::SegmentedStyle::from_theme_size(
            &self.theme,
            if self.option_type == RadioOptionType::Default {
                RadioSize::Medium
            } else {
                self.inner.size()
            },
        );
        style.control_padding = Vec2::ZERO;
        style.min_size.x = 0.;
        style.segment_padding.x = if self.option_type == RadioOptionType::Default {
            16.
        } else {
            15.
        };
        style.segment_spacing = if self.option_type == RadioOptionType::Default {
            8.
        } else {
            0.
        };
        self.inner.set_style(style);
    }
}
impl Widget for RadioGroup {
    fn id(&self) -> WidgetId {
        self.inner.id()
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == crate::UiEventPhase::Target {
            if let UiEventKind::Focus(f) = &event.kind {
                self.focus_visible = f.kind == crate::UiFocusEventKind::In
                    && f.origin == crate::FocusOrigin::Keyboard;
            }
            if let UiEventKind::Pointer(p) = &event.kind {
                let previous = self.hovered;
                self.hovered = if matches!(
                    p.kind,
                    crate::PointerEventKind::Leave | crate::PointerEventKind::Cancel
                ) {
                    None
                } else {
                    self.inner
                        .segments()
                        .iter()
                        .find(|s| {
                            s.enabled
                                && self.inner.segment_bounds(s.id).is_some_and(|b| {
                                    p.position.x >= b.min.x
                                        && p.position.x <= b.max.x
                                        && p.position.y >= b.min.y
                                        && p.position.y <= b.max.y
                                })
                        })
                        .map(|s| s.id)
                };
                if previous != self.hovered {
                    ctx.request_paint();
                }
            }
            if let UiEventKind::Key(k) = &event.kind
                && self.is_enabled()
                && ctx.is_focused()
                && k.modifiers == crate::UiModifiers::default()
                && matches!(k.key, UiKey::Home | UiKey::End)
            {
                    let candidate = if k.key == UiKey::Home {
                        self.options.iter().position(|o| o.enabled)
                    } else {
                        self.options.iter().rposition(|o| o.enabled)
                    };
                    if let Some(i) = candidate {
                        let target = self.inner.semantics_children().get(i).map(|n| n.id);
                        if let Some(target) = target
                            && let Some(update) = self
                                .inner
                                .perform_semantics_action(target, &SemanticsAction::Activate)
                        {
                            for action in update.actions {
                                ctx.emit_action_value(action.kind, action.value);
                            }
                        }
                        self.focus_visible = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                    return;
            }
        }
        if matches!(&event.kind,UiEventKind::Key(k) if k.modifiers!=crate::UiModifiers::default()) {
            return;
        }
        self.inner.handle_event(ctx, event);
        if ctx.phase() == crate::UiEventPhase::Target
            && ctx.is_focused()
            && matches!(&event.kind, UiEventKind::Key(k) if matches!(k.key,UiKey::ArrowLeft|UiKey::ArrowRight|UiKey::ArrowUp|UiKey::ArrowDown))
        {
            self.focus_visible = true;
            ctx.stop_propagation();
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.inner.preferred_size()
    }
    fn measure(&self, c: LayoutConstraints) -> Vec2 {
        self.inner.measure(c)
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.inner.layout(o, s);
    }
    fn bounds(&self) -> Rect {
        self.inner.bounds()
    }
    fn render(&self, r: &mut Renderer) {
        let p = self.theme.palette;
        let style = self.inner.style();
        let nodes = self.inner.semantics_children();
        for (i, item) in self.inner.segments().iter().enumerate() {
            let Some(b) = self.inner.segment_bounds(item.id) else {
                continue;
            };
            let label = self.inner.display_label(item.id).unwrap_or(&item.label);
            let enabled = self.is_enabled() && item.enabled;
            let selected = self.inner.selected() == Some(item.id);
            let hover = enabled && self.hovered == Some(item.id);
            let focused = self.focus_visible && nodes.get(i).is_some_and(|n| n.focused);
            let color = if enabled { p.text } else { p.muted };
            if self.option_type == RadioOptionType::Button {
                let solid = selected && self.button_style == RadioButtonVariant::Solid;
                let fill = if !enabled && selected {
                    p.border
                } else if !enabled {
                    p.surface
                } else if solid {
                    p.accent
                } else {
                    p.field
                };
                let border = if enabled && (selected || hover) {
                    p.accent
                } else {
                    p.border
                };
                r.draw_rounded_rect_aa(
                    b,
                    CornerRadii::same(0.),
                    Some(fill),
                    Some(StrokeStyle::new(border, 1.)),
                );
                let font = style.font_size;
                let text = super::widget::estimate_text_size(label, font);
                let foreground = if !enabled {
                    p.muted
                } else if solid {
                    self.theme.palette.on_accent
                } else if selected || hover {
                    p.accent
                } else {
                    color
                };
                r.draw_text(
                    Vec2::new(
                        b.min.x + (b.width() - text.x) * 0.5,
                        b.min.y + (b.height() - text.y) * 0.5,
                    ),
                    label,
                    foreground,
                    font,
                    None,
                );
            } else {
                let center = Vec2::new(b.min.x + 8., b.min.y + b.height() * 0.5);
                let border = if enabled && (selected || hover) {
                    p.accent
                } else {
                    p.border
                };
                let circle = Rect::from_center_size(center, Vec2::splat(16.));
                r.draw_rounded_rect_aa(
                    circle,
                    CornerRadii::same(8.),
                    Some(if !enabled {
                        p.surface
                    } else if selected {
                        p.accent
                    } else {
                        p.field
                    }),
                    Some(StrokeStyle::new(border, 1.)),
                );
                if selected {
                    r.draw_rounded_rect_aa(
                        Rect::from_center_size(center, Vec2::splat(8.)),
                        CornerRadii::same(4.),
                        Some(if enabled { p.on_accent } else { p.muted }),
                        None,
                    );
                }
                let text = super::widget::estimate_text_size(label, 14.);
                r.draw_text(
                    Vec2::new(b.min.x + 24., b.min.y + (b.height() - text.y) * 0.5),
                    label,
                    color,
                    14.,
                    None,
                );
            }
            if focused {
                let focus = if self.option_type == RadioOptionType::Default {
                    Rect::from_center_size(
                        Vec2::new(b.min.x + 8., b.min.y + b.height() * 0.5),
                        Vec2::splat(22.),
                    )
                } else {
                    Rect::from_min_max(b.min - Vec2::splat(3.), b.max + Vec2::splat(3.))
                };
                r.draw_rounded_rect_aa(
                    focus,
                    CornerRadii::same(if self.option_type == RadioOptionType::Default {
                        11.
                    } else {
                        2.
                    }),
                    None,
                    Some(StrokeStyle::new(p.accent, 1.)),
                );
            }
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.inner.invalidation()
    }
    fn mark_clean(&mut self) {
        self.inner.mark_clean();
    }
    fn apply_theme(&mut self, t: &Theme) {
        self.theme = *t;
        self.restyle();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.inner.is_focusable() { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            enabled: self.inner.is_enabled(),
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.inner.needs_frame(),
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

impl crate::widgets::widget::BoundedSemanticsWidget for RadioGroup {
    fn semantics(&self) -> WidgetSemantics {
        self.inner.semantics()
    }
    fn bounded_semantics(
        &self,
        b: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        self.inner.bounded_semantics(b)
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.inner.bounded_semantics_child_count()
    }
    fn bounded_select_options(
        &self,
        b: &mut SemanticsBudget,
    ) -> Result<Vec<SemanticsSelectOption>, SemanticsSnapshotError> {
        let mut values = self.inner.bounded_select_options(b)?;
        for (value, option) in values.iter_mut().zip(&self.options) {
            value.key = match &option.key {
                UiSelectionKey::Text(s) => b.copy_text(s)?,
                UiSelectionKey::StableId(id) => b.copy_text(&id.to_string())?,
            };
        }
        Ok(values)
    }
    fn semantics_children(&self) -> Vec<SemanticsNode> {
        self.inner.semantics_children()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target == self.inner.id()
            && let SemanticsAction::SetValue(key) = action
        {
            let index = self.options.iter().position(|option| match &option.key {
                UiSelectionKey::Text(s) => s == key,
                UiSelectionKey::StableId(id) => id.to_string() == *key,
            })?;
            return self.inner.perform_activate_index(index);
        }
        self.inner.perform_semantics_action(target, action)
    }
}

impl crate::widgets::widget::WidgetSurface for RadioGroup {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.inner.arrange_in_slot(r);
    }
}
