//! 具有稳定条目身份和受约束布局的即时单选控件。

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        CheckedState, EventContext, EventState, LayoutConstraints, PointerEventKind, SemanticsRole,
        UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId,
        WidgetInvalidation, WidgetSemantics, WidgetUpdate, estimate_text_size_with_options,
    },
};
use crate::widgets::widget::WidgetSurface;
use crate::{
    FontRequest, FontRole, FontWeight, IconRef, TextLayoutOptions,
    motion::{InteractionMotion, MotionTheme, SelectionPositionMotion, TransitionSpec},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

/// 分段条目的稳定身份；重排时保持选择与语义映射，不以标签或数组位置代替。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SegmentId(Uuid);
impl Default for SegmentId {
    fn default() -> Self {
        Self::new()
    }
}
impl SegmentId {
    /// 生成新的稳定分段身份。
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
    pub fn as_uuid(self) -> Uuid {
        self.0
    }
    pub fn from_uuid(value: Uuid) -> Self {
        Self(value)
    }
}

/// 分段控件的尺寸预设，用于推导留边、字体和最小尺寸。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentedSize {
    Small,
    #[default]
    Medium,
    Large,
}
impl SegmentedSize {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "small" => Some(Self::Small),
            "medium" | "default" => Some(Self::Medium),
            "large" => Some(Self::Large),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }
    fn apply(self, style: &mut SegmentedStyle) {
        let (height, font, padding, inset) = match self {
            // 14px 文字行高约 21px，Small 只能留 1px 上下内边距。
            Self::Small => (24., 14., 8., 1.),
            Self::Medium => (32., 14., 12., 2.),
            Self::Large => (40., 16., 12., 2.),
        };
        style.min_size = Vec2::new(0., height);
        style.min_segment_size = Vec2::new(0., height - 4.);
        style.control_padding = Vec2::new(2., inset);
        style.segment_padding = Vec2::new(padding, 0.);
        style.font_size = font;
        style.icon_size = font;
    }
}
/// 分段条目的排列方向，同时决定布局主轴和键盘导航方向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentedOrientation {
    #[default]
    Horizontal,
    Vertical,
}
impl SegmentedOrientation {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "horizontal" => Some(Self::Horizontal),
            "vertical" => Some(Self::Vertical),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}
/// 分段控件及选中背景的形状预设。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentedShape {
    #[default]
    Default,
    Round,
}
impl SegmentedShape {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "default" => Some(Self::Default),
            "round" => Some(Self::Round),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Round => "round",
        }
    }
}

/// 分段选项的展示与动作数据；稳定 ID 由调用方维护，不随翻译标签或当前位置变化。
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentItem {
    pub id: SegmentId,
    pub label: String,
    pub enabled: bool,
    pub icon: Option<IconRef>,
    pub semantics_label: Option<String>,
    /// 可选的应用动作载荷；省略时保持下标与稳定 ID 协议。
    pub selection_value: Option<UiActionValue>,
}
impl SegmentItem {
    /// 创建启用条目并生成稳定 ID，初始无图标和独立动作载荷。
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: SegmentId::new(),
            label: label.into(),
            enabled: true,
            icon: None,
            semantics_label: None,
            selection_value: None,
        }
    }
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.icon = Some(icon);
        self
    }
    pub fn with_semantics_label(mut self, label: impl Into<String>) -> Self {
        self.semantics_label = Some(label.into());
        self
    }
    /// 仅适配输出值，不改变项身份、选择规则或通用绑定的默认行为。
    pub fn with_selection_value(mut self, value: UiActionValue) -> Self {
        self.selection_value = Some(value);
        self
    }
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// 一次分段交互的选择结果，同时携带稳定身份与当前集合下标。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum SegmentedEvent {
    #[default]
    None,
    SelectionChanged {
        id: SegmentId,
        index: usize,
    },
}

/// 拥有分段集合、稳定选择及局部按压／过渡状态的即时单选控件；布局文本和选中背景几何均为派生状态。
#[derive(Clone, Debug)]
pub struct SegmentedControl {
    id: WidgetId,
    segments: Vec<SegmentItem>,
    style: SegmentedStyle,
    size: SegmentedSize,
    orientation: SegmentedOrientation,
    shape: SegmentedShape,
    block: bool,
    semantics_label: Option<String>,
    bounds: Rect,
    control_bounds: Rect,
    segment_bounds: Vec<Rect>,
    display_labels: Vec<String>,
    text_origins: Vec<Vec2>,
    icon_bounds: Vec<Rect>,
    selected: Option<SegmentId>,
    controlled: bool,
    hovered: Option<SegmentId>,
    pressed: Option<SegmentId>,
    cursor: Option<SegmentId>,
    space_pressed: Option<SegmentId>,
    key_repeat: bool,
    legacy_pointer_down: bool,
    focused: bool,
    focus_visible: bool,
    enabled: bool,
    interaction_motion: InteractionMotion,
    indicator_min_x: SelectionPositionMotion,
    indicator_min_y: SelectionPositionMotion,
    indicator_max_x: SelectionPositionMotion,
    indicator_max_y: SelectionPositionMotion,
    indicator_target: Option<Rect>,
    theme_style: Option<fn(&crate::Theme, &mut SegmentedStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl SegmentedControl {
    /// 为标签生成稳定条目并创建主题管理的即时单选控件。
    pub fn new(labels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::from_items(labels.into_iter().map(SegmentItem::new))
    }
    /// 接管条目集合并协调重复 ID；默认选择首项，空集合保持无选择。
    pub fn from_items(items: impl IntoIterator<Item = SegmentItem>) -> Self {
        let mut segments: Vec<_> = items.into_iter().collect();
        unique_item_ids(&mut segments);
        let selected = segments.first().map(|s| s.id);
        Self {
            id: Uuid::new_v4(),
            segments,
            style: SegmentedStyle::from_theme(&Theme::default()),
            size: SegmentedSize::Medium,
            orientation: SegmentedOrientation::Horizontal,
            shape: SegmentedShape::Default,
            block: false,
            semantics_label: None,
            bounds: zero_rect(),
            control_bounds: zero_rect(),
            segment_bounds: Vec::new(),
            display_labels: Vec::new(),
            text_origins: Vec::new(),
            icon_bounds: Vec::new(),
            selected,
            controlled: false,
            hovered: None,
            pressed: None,
            cursor: None,
            space_pressed: None,
            key_repeat: false,
            legacy_pointer_down: false,
            focused: false,
            focus_visible: false,
            enabled: true,
            interaction_motion: InteractionMotion::default(),
            indicator_min_x: SelectionPositionMotion::default(),
            indicator_min_y: SelectionPositionMotion::default(),
            indicator_max_x: SelectionPositionMotion::default(),
            indicator_max_y: SelectionPositionMotion::default(),
            indicator_target: None,
            theme_managed: true,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }
    /// 为现有控件配置调用方完整拥有的显式样式并返回自身，后续默认主题不覆盖样式。
    pub fn with_style(mut self, style: SegmentedStyle) -> Self {
        self.set_style(style);
        self
    }
    /// 接管完整显式样式；应用时按布局字段差异区分 Layout 与 Paint，不产生选择 Action。
    pub fn set_style(&mut self, style: SegmentedStyle) {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.apply_resolved_style(style);
    }
    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &SegmentedStyle {
        &self.style
    }
    theme_style_setter!(SegmentedStyle);

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut SegmentedStyle {
        self.retire_press();
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
    /// 返回保留的分段条目集合。
    pub fn segments(&self) -> &[SegmentItem] {
        &self.segments
    }
    /// 退役按压并复位指示器动画后暴露条目切片；立即使 Layout 失效，后续布局会协调重复身份。
    pub fn segments_mut(&mut self) -> &mut [SegmentItem] {
        self.retire_press();
        self.indicator_target = None;
        self.indicator_min_x.snap_to(0.);
        self.indicator_min_y.snap_to(0.);
        self.indicator_max_x.snap_to(0.);
        self.indicator_max_y.snap_to(0.);
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.segments
    }
    /// 按稳定 ID 同步集合；默认沿邻项策略恢复失效选择，受控模式保留无选择。
    /// 这是宿主配置，不发出用户 SelectionChanged。
    pub fn set_segments(&mut self, mut segments: Vec<SegmentItem>) {
        unique_item_ids(&mut segments);
        if self.segments == segments {
            return;
        }
        let old_index = self.selected_index().unwrap_or(0);
        self.retire_press();
        self.segments = segments;
        if self.selected.is_some_and(|id| self.index_of(id).is_none())
            || (!self.controlled && self.selected.is_none())
        {
            self.selected = if self.controlled {
                None
            } else {
                self.segments
                    .get(old_index.min(self.segments.len().saturating_sub(1)))
                    .map(|s| s.id)
            };
        }
        self.cursor = self.default_cursor();
        self.hovered = None;
        self.indicator_target = None;
        self.indicator_min_x.snap_to(0.);
        self.indicator_min_y.snap_to(0.);
        self.indicator_max_x.snap_to(0.);
        self.indicator_max_y.snap_to(0.);
        self.dirty = true;
        self.layout_dirty = true;
    }
    /// 静默追加条目，冲突 ID 会重新生成；退役按压，必要时补默认选择并请求 Layout。
    pub fn push_segment(&mut self, mut segment: SegmentItem) {
        while self.index_of(segment.id).is_some() {
            segment.id = SegmentId::new();
        }
        self.retire_press();
        self.segments.push(segment);
        if !self.controlled && self.selected.is_none() {
            self.selected = self.segments.first().map(|s| s.id);
        }
        self.dirty = true;
        self.layout_dirty = true;
    }
    /// 按稳定 ID 静默移除条目；不存在则不动，选择恢复沿 set_segments 的规则执行。
    pub fn remove_segment(&mut self, id: SegmentId) {
        if let Some(index) = self.index_of(id) {
            let mut items = self.segments.clone();
            items.remove(index);
            self.set_segments(items);
        }
    }
    pub fn selected(&self) -> Option<SegmentId> {
        self.selected.filter(|id| self.index_of(*id).is_some())
    }
    /// 返回当前稳定选择在集合中的下标。
    pub fn selected_index(&self) -> Option<usize> {
        self.selected.and_then(|id| self.index_of(id))
    }
    /// 按稳定 ID 静默投影选择；无效 ID 忽略，有效变更退役按压并请求 Paint。
    pub fn set_selected(&mut self, id: SegmentId) {
        self.set_selection(Some(id));
    }
    /// 静默投影宿主值；None 表示未选择或混合值，不自动选中第一项。
    /// 无效 ID 不改变当前值；同值投影保留正在进行的交互。
    pub fn set_selection(&mut self, selected: Option<SegmentId>) {
        if selected.is_some_and(|id| self.index_of(id).is_none()) || self.selected == selected {
            return;
        }
        self.retire_press();
        self.selected = selected;
        self.cursor = self.default_cursor();
        self.dirty = true;
    }
    /// 受控模式只输出用户选择意图，选中外观由宿主确认后的投影决定。
    /// 默认关闭，保留基础控件即时更新自身选择的行为。
    pub fn set_controlled(&mut self, controlled: bool) {
        if self.controlled != controlled {
            self.retire_press();
            self.controlled = controlled;
        }
    }
    /// 查询是否由宿主确认选择投影。
    pub fn is_controlled(&self) -> bool {
        self.controlled
    }
    /// 按当前下标静默选择，越界返回 false；返回值表示选择是否变化。
    pub fn set_selected_index(&mut self, index: usize) -> bool {
        let Some(id) = self.segments.get(index).map(|s| s.id) else {
            return false;
        };
        let changed = self.selected() != Some(id);
        self.set_selected(id);
        changed
    }
    /// 静默更新指定条目门禁并退役按压、重选导航游标；不存在或同值返回 false，变化只请求 Paint。
    pub fn set_segment_enabled(&mut self, id: SegmentId, enabled: bool) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        if self.segments[index].enabled == enabled {
            return false;
        }
        self.retire_press();
        self.segments[index].enabled = enabled;
        self.cursor = self.default_cursor();
        self.dirty = true;
        true
    }
    /// 更换同尺寸图标仅重绘；图标出现或消失会重新测量内容。
    pub fn set_segment_icon(&mut self, id: SegmentId, icon: Option<IconRef>) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        if self.segments[index].icon == icon {
            return false;
        }
        self.retire_press();
        self.layout_dirty |= self.segments[index].icon.is_some() != icon.is_some();
        self.segments[index].icon = icon;
        self.dirty = true;
        true
    }
    /// 查询当前启用门禁。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 静默更新整体门禁；禁用时退役按压并清除悬停与焦点展示，不改变已选身份。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.retire_press();
            self.hovered = None;
            self.focused = false;
            self.focus_visible = false;
            self.interaction_motion.snap_to(false, false, false);
        }
    }
    pub fn size(&self) -> SegmentedSize {
        self.size
    }
    /// 应用尺寸预设并退役按压；变化请求 Layout 与重绘。
    pub fn set_size(&mut self, size: SegmentedSize) {
        if self.size != size {
            self.retire_press();
            self.size = size;
            size.apply(&mut self.style);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 返回当前排列方向。
    pub fn orientation(&self) -> SegmentedOrientation {
        self.orientation
    }
    /// 切换布局主轴并退役按压；变化请求 Layout 与重绘。
    pub fn set_orientation(&mut self, value: SegmentedOrientation) {
        if self.orientation != value {
            self.retire_press();
            self.orientation = value;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 返回当前形状预设。
    pub fn shape(&self) -> SegmentedShape {
        self.shape
    }
    /// 切换形状预设；变化只请求 Paint。
    pub fn set_shape(&mut self, value: SegmentedShape) {
        if self.shape != value {
            self.shape = value;
            self.dirty = true;
        }
    }
    /// 查询是否填满可用主轴。
    pub fn is_block(&self) -> bool {
        self.block
    }
    /// 切换是否填满可用主轴；变化退役按压并请求 Layout。
    pub fn set_block(&mut self, value: bool) {
        if self.block != value {
            self.retire_press();
            self.block = value;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }
    /// 返回独立辅助功能名称。
    pub fn semantics_label(&self) -> Option<&str> {
        self.semantics_label.as_deref()
    }
    /// 静默设置独立辅助功能名称；变化请求 Paint，不改显示标签或选择。
    pub fn set_semantics_label(&mut self, label: Option<String>) {
        if self.semantics_label != label {
            self.semantics_label = label;
            self.dirty = true;
        }
    }
    /// 返回实际可交互的控件表面边界。
    pub fn control_bounds(&self) -> Rect {
        self.control_bounds
    }
    /// 按稳定 ID 返回对应条目的当前布局边界。
    pub fn segment_bounds(&self, id: SegmentId) -> Option<Rect> {
        self.index_of(id)
            .and_then(|i| self.segment_bounds.get(i).copied())
    }
    /// 受约束布局后派生的可见文本；原始标签仍由 SegmentItem 保留。
    pub fn display_label(&self, id: SegmentId) -> Option<&str> {
        self.index_of(id)
            .and_then(|i| self.display_labels.get(i).map(String::as_str))
    }
    fn index_of(&self, id: SegmentId) -> Option<usize> {
        self.segments.iter().position(|s| s.id == id)
    }
    fn item_enabled(&self, id: SegmentId) -> bool {
        self.enabled && self.index_of(id).is_some_and(|i| self.segments[i].enabled)
    }
    fn default_cursor(&self) -> Option<SegmentId> {
        self.selected
            .filter(|id| self.item_enabled(*id))
            .or_else(|| {
                self.segments
                    .iter()
                    .find(|s| self.enabled && s.enabled)
                    .map(|s| s.id)
            })
    }
    /// 清理进行中的指针／键盘按压；保留旧入口的物理按下锁存，避免按住时宿主变更制造新按压。
    fn retire_press(&mut self) {
        if self.pressed.is_some() || self.space_pressed.is_some() {
            self.dirty = true;
        }
        self.pressed = None;
        self.space_pressed = None;
        // 保留旧入口的物理按下锁存，直到收到对应释放；
        // 宿主修改不能把已经按住的指针变成一次新 Down。
    }
    fn user_select(&mut self, id: SegmentId) -> SegmentedEvent {
        let Some(index) = self.index_of(id).filter(|_| self.item_enabled(id)) else {
            return SegmentedEvent::None;
        };
        self.cursor = Some(id);
        if self.selected == Some(id) {
            return SegmentedEvent::None;
        }
        if !self.controlled {
            self.selected = Some(id);
        }
        self.dirty = true;
        SegmentedEvent::SelectionChanged { id, index }
    }
    fn event_update(&self, event: SegmentedEvent) -> WidgetUpdate {
        match event {
            SegmentedEvent::None => WidgetUpdate::default(),
            SegmentedEvent::SelectionChanged { id, index } => WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                    self.segments[index]
                        .selection_value
                        .clone()
                        .unwrap_or_else(|| UiActionValue::Selection {
                            index,
                            key: Some(UiSelectionKey::StableId(id.as_uuid())),
                        }),
                ),
            ),
        }
    }
    fn emit_select(&mut self, ctx: &mut EventContext<'_>, id: SegmentId) {
        let event = self.user_select(id);
        ctx.apply_widget_update(self.event_update(event));
        ctx.request_paint();
    }
    fn move_cursor(&mut self, forward: bool) -> Option<SegmentId> {
        let count = self.segments.len();
        if count == 0 {
            return None;
        }
        let current = self
            .cursor
            .filter(|id| self.item_enabled(*id))
            .or_else(|| self.default_cursor());
        let index = current.and_then(|id| self.index_of(id)).unwrap_or(0);
        for step in 1..=count {
            let i = if forward {
                (index + step) % count
            } else {
                (index + count - (step % count)) % count
            };
            if self.segments[i].enabled {
                return Some(self.segments[i].id);
            }
        }
        None
    }
    fn text_size(&self, text: &str) -> Vec2 {
        estimate_text_size_with_options(
            text,
            positive(self.style.font_size),
            &FontRequest::role(FontRole::Ui),
            TextLayoutOptions::default(),
        )
    }
    fn content_size(&self, item: &SegmentItem) -> Vec2 {
        let text = self.text_size(&item.label);
        let icon = if item.icon.is_some() {
            positive(self.style.icon_size)
        } else {
            0.
        };
        let gap = if item.icon.is_some() && !item.label.is_empty() {
            positive(self.style.icon_gap)
        } else {
            0.
        };
        Vec2::new(text.x + icon + gap, text.y.max(icon))
    }
    fn segment_size(&self, item: &SegmentItem) -> Vec2 {
        let text = self.content_size(item);
        Vec2::new(
            (text.x + positive(self.style.segment_padding.x) * 2.)
                .max(positive(self.style.min_segment_size.x)),
            (text.y + positive(self.style.segment_padding.y) * 2.)
                .max(positive(self.style.min_segment_size.y)),
        )
    }
    fn compute_preferred(&self) -> Vec2 {
        let vertical = self.orientation == SegmentedOrientation::Vertical;
        let mut size = Vec2::ZERO;
        for s in &self.segments {
            let item = self.segment_size(s);
            if vertical {
                size.x = size.x.max(item.x);
                size.y += item.y;
            } else {
                size.x += item.x;
                size.y = size.y.max(item.y);
            }
        }
        let gaps =
            positive(self.style.segment_spacing) * self.segments.len().saturating_sub(1) as f32;
        if vertical {
            size.y += gaps;
        } else {
            size.x += gaps;
        }
        size += Vec2::new(
            positive(self.style.control_padding.x) * 2.,
            positive(self.style.control_padding.y) * 2.,
        );
        Vec2::new(
            size.x.max(positive(self.style.min_size.x)),
            size.y.max(positive(self.style.min_size.y)),
        )
    }
    fn item_at(&self, p: Vec2) -> Option<SegmentId> {
        if !contains(self.control_bounds, p) {
            return None;
        }
        self.segment_bounds
            .iter()
            .zip(&self.segments)
            .find_map(|(b, s)| contains(*b, p).then_some(s.id))
    }
    fn update_hovered(&mut self, p: Vec2) -> bool {
        let value = self.item_at(p).filter(|id| self.item_enabled(*id));
        if self.hovered != value {
            self.hovered = value;
            self.dirty = true;
            return true;
        }
        false
    }
    fn indicator_motion_active(&self) -> bool {
        self.indicator_min_x.is_active()
            || self.indicator_min_y.is_active()
            || self.indicator_max_x.is_active()
            || self.indicator_max_y.is_active()
    }
    fn normalized_indicator_rect(&self, rect: Rect) -> Option<(f32, f32, f32, f32)> {
        let width = self.control_bounds.width();
        let height = self.control_bounds.height();
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return None;
        }
        Some((
            (rect.min.x - self.control_bounds.min.x) / width,
            (rect.min.y - self.control_bounds.min.y) / height,
            (rect.max.x - self.control_bounds.min.x) / width,
            (rect.max.y - self.control_bounds.min.y) / height,
        ))
    }
    fn selection_indicator_bounds(&self) -> Option<Rect> {
        let target = self.target_indicator_bounds()?;
        let Some(_) = self.indicator_target else {
            return Some(target);
        };
        let width = self.control_bounds.width();
        let height = self.control_bounds.height();
        if width <= f32::EPSILON || height <= f32::EPSILON {
            return Some(target);
        }
        let min_x = self.control_bounds.min.x + self.indicator_min_x.value() * width;
        let min_y = self.control_bounds.min.y + self.indicator_min_y.value() * height;
        let max_x = (self.control_bounds.min.x + self.indicator_max_x.value() * width).max(min_x);
        let max_y = (self.control_bounds.min.y + self.indicator_max_y.value() * height).max(min_y);
        Some(Rect::from_min_max(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y)))
    }
    fn target_indicator_bounds(&self) -> Option<Rect> {
        self.segment_bounds.get(self.selected_index()?).copied()
    }
    fn snap_indicator(&mut self) {
        let rect = self.target_indicator_bounds();
        self.indicator_target = rect;
        if let Some((u_min_x, u_min_y, u_max_x, u_max_y)) =
            rect.and_then(|r| self.normalized_indicator_rect(r))
        {
            self.indicator_min_x.snap_to(u_min_x);
            self.indicator_min_y.snap_to(u_min_y);
            self.indicator_max_x.snap_to(u_max_x);
            self.indicator_max_y.snap_to(u_max_y);
        } else {
            self.indicator_min_x.snap_to(0.);
            self.indicator_min_y.snap_to(0.);
            self.indicator_max_x.snap_to(0.);
            self.indicator_max_y.snap_to(0.);
        }
    }
    fn fit_text(&self, text: &str, width: f32) -> String {
        if width <= 0. {
            return String::new();
        }
        if self.text_size(text).x <= width + 0.01 {
            return text.to_owned();
        }
        let suffix = "…";
        if self.text_size(suffix).x > width {
            return String::new();
        }
        let boundaries: Vec<_> = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let (mut lo, mut hi) = (0, boundaries.len().saturating_sub(1));
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self
                .text_size(&format!("{}{suffix}", &text[..boundaries[mid]]))
                .x
                <= width
            {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        format!("{}{suffix}", &text[..boundaries[lo]])
    }
    fn update_geometry(&mut self) {
        let previous_geometry = self.segment_bounds.clone();
        // 旧的可变切片在借用期间无法强制 ID 唯一；
        // 发布新几何或虚拟条目身份前先协调集合。
        unique_item_ids(&mut self.segments);
        if self.selected.is_some() && self.selected_index().is_none() {
            self.selected = if self.controlled {
                None
            } else {
                self.segments.first().map(|s| s.id)
            };
        }
        let natural = self.compute_preferred();
        let size = Vec2::new(
            if self.block {
                self.bounds.width().max(0.)
            } else {
                natural.x.min(self.bounds.width().max(0.))
            },
            natural.y.min(self.bounds.height().max(0.)),
        );
        let origin = self.bounds.min + Vec2::new(0., (self.bounds.height() - size.y).max(0.) * 0.5);
        let new = Rect::from_min_max(origin, origin + size);
        if self.control_bounds != new {
            self.retire_press();
            self.control_bounds = new;
        }
        self.segment_bounds.clear();
        self.text_origins.clear();
        self.icon_bounds.clear();
        self.display_labels.clear();
        if self.segments.is_empty() {
            self.snap_indicator();
            self.layout_dirty = false;
            return;
        }
        let padding = Vec2::new(
            positive(self.style.control_padding.x).min(size.x * 0.5),
            positive(self.style.control_padding.y).min(size.y * 0.5),
        );
        let inner = Rect::from_min_max(origin + padding, origin + size - padding);
        let vertical = self.orientation == SegmentedOrientation::Vertical;
        let main = if vertical {
            inner.height()
        } else {
            inner.width()
        };
        let count = self.segments.len();
        let gap = if count > 1 {
            positive(self.style.segment_spacing).min(main / (count - 1) as f32)
        } else {
            0.
        };
        let available = (main - gap * count.saturating_sub(1) as f32).max(0.);
        let desired: Vec<_> = self.segments.iter().map(|s| self.segment_size(s)).collect();
        let sum: f32 = desired
            .iter()
            .map(|s| if vertical { s.y } else { s.x })
            .sum();
        let shrink = if sum > available && sum > 0. {
            available / sum
        } else {
            1.
        };
        let mut cursor = if vertical { inner.min.y } else { inner.min.x };
        for (index, wanted) in desired.into_iter().enumerate() {
            cursor = cursor.min(if vertical { inner.max.y } else { inner.max.x });
            let extent = if !vertical && self.block {
                available / count as f32
            } else {
                (if vertical { wanted.y } else { wanted.x }) * shrink
            };
            let rect = if vertical {
                Rect::from_min_max(
                    Vec2::new(inner.min.x, cursor),
                    Vec2::new(inner.max.x, (cursor + extent).min(inner.max.y)),
                )
            } else {
                Rect::from_min_max(
                    Vec2::new(cursor, inner.min.y),
                    Vec2::new((cursor + extent).min(inner.max.x), inner.max.y),
                )
            };
            self.segment_bounds.push(rect);
            cursor += extent + gap;
            let item = &self.segments[index];
            let icon = if item.icon.is_some() {
                positive(self.style.icon_size).min(rect.height())
            } else {
                0.
            };
            let gap = if icon > 0. && !item.label.is_empty() {
                positive(self.style.icon_gap)
            } else {
                0.
            };
            let available =
                (rect.width() - positive(self.style.segment_padding.x) * 2. - icon - gap).max(0.);
            let display = self.fit_text(&item.label, available);
            let text = self.text_size(&display);
            let content_width = icon + gap + text.x;
            let x = rect.min.x + (rect.width() - content_width) * 0.5;
            self.icon_bounds.push(Rect::from_min_max(
                Vec2::new(x, rect.min.y + (rect.height() - icon) * 0.5),
                Vec2::new(x + icon, rect.min.y + (rect.height() + icon) * 0.5),
            ));
            self.text_origins.push(Vec2::new(
                x + icon + gap,
                rect.min.y + (rect.height() - text.y) * 0.5,
            ));
            self.display_labels.push(display);
        }
        if previous_geometry != self.segment_bounds {
            // 挂载、缩放或重排只建立新几何，不表示选择手势。
            self.snap_indicator();
        }
        self.layout_dirty = false;
    }
    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let interaction = self.interaction_motion.update(
            self.enabled && self.hovered.is_some(),
            self.enabled && (self.pressed.is_some() || self.space_pressed.is_some()),
            self.enabled && self.focus_visible,
            delta_seconds,
            theme,
        );
        let before = self.selection_indicator_bounds();
        let target = self.target_indicator_bounds();
        if !theme.enabled
            || theme.reduced_motion
            || self.indicator_target.is_none()
            || (before == target && !self.indicator_motion_active())
        {
            self.snap_indicator();
        } else if let Some((u_min_x, u_min_y, u_max_x, u_max_y)) =
            target.and_then(|r| self.normalized_indicator_rect(r))
        {
            let retarget = self.indicator_target != target;
            if retarget {
                // 直接改设物理目标，完整保留当前速度（Expressive 弹簧下支持中途丝滑折返）。
                self.indicator_target = target;
            }
            let timing = MotionTheme {
                selection: TransitionSpec::new(
                    0.3,
                    animation::Easing::Custom(0.645, 0.045, 0.355, 1.),
                ),
                ..theme
            };
            let dt = if retarget { 0. } else { delta_seconds };
            self.indicator_min_x.update(u_min_x, dt, timing);
            self.indicator_min_y.update(u_min_y, dt, timing);
            self.indicator_max_x.update(u_max_x, dt, timing);
            self.indicator_max_y.update(u_max_y, dt, timing);
        } else {
            self.snap_indicator();
        }
        let selection = before != self.selection_indicator_bounds();
        if interaction || selection {
            self.dirty = true;
        }
    }
    fn item_semantics_id(&self, id: SegmentId) -> WidgetId {
        Uuid::new_v5(&self.id, id.as_uuid().as_bytes())
    }
    fn item_accessible_label<'a>(&'a self, item: &'a SegmentItem) -> &'a str {
        item.semantics_label.as_deref().unwrap_or(&item.label)
    }
    fn radii(&self, rect: Rect, selected: bool) -> CornerRadii {
        if self.shape == SegmentedShape::Round {
            let diameter = if selected {
                rect.height().min(rect.width())
            } else {
                let row = self
                    .segment_bounds
                    .iter()
                    .map(|r| r.height())
                    .fold(0., f32::max)
                    + positive(self.style.control_padding.y) * 2.;
                row.min(rect.height()).min(rect.width())
            };
            CornerRadii::same(diameter * 0.5)
        } else if selected {
            self.style.selection_rounding
        } else {
            self.style.rounding
        }
    }

    /// 处理目标阶段的主指针事件：悬停、按下捕获、抬起提交与取消。
    fn handle_pointer_event(&mut self, ctx: &mut EventContext<'_>, p: &super::PointerEvent) {
        if p.button != super::PointerButton::Primary {
            return;
        }
        let target = self.item_at(p.position).filter(|id| self.item_enabled(*id));
        let active_pointer = !matches!(p.kind, PointerEventKind::Cancel | PointerEventKind::Leave);
        ctx.set_cursor_icon(if active_pointer && !self.enabled {
            crate::CursorIcon::NotAllowed
        } else if active_pointer && target.is_some() {
            crate::CursorIcon::Pointer
        } else {
            crate::CursorIcon::Default
        });
        if !self.enabled {
            self.retire_press();
            ctx.release_pointer();
            return;
        }
        match p.kind {
            PointerEventKind::Down => {
                self.retire_press();
                self.update_hovered(p.position);
                if let Some(id) = target {
                    self.pressed = Some(id);
                    self.cursor = Some(id);
                    self.dirty = true;
                    ctx.capture_pointer();
                    ctx.request_focus();
                    ctx.request_paint();
                }
            }
            PointerEventKind::Move | PointerEventKind::Enter => {
                if self.update_hovered(p.position) {
                    ctx.request_paint();
                }
            }
            PointerEventKind::Leave => {
                self.hovered = None;
                self.dirty = true;
                ctx.request_paint();
            }
            PointerEventKind::Up => {
                let pressed = self.pressed.take();
                self.update_hovered(p.position);
                ctx.release_pointer();
                if let Some(id) = pressed.filter(|id| Some(*id) == target) {
                    self.emit_select(ctx, id);
                }
                self.dirty = true;
                ctx.request_paint();
            }
            PointerEventKind::Cancel => {
                self.retire_press();
                self.hovered = None;
                ctx.release_pointer();
                ctx.request_paint();
            }
        }
    }

    /// 处理目标阶段的键盘事件：Escape 取消、方向键移动并选择、空格按下与释放提交。
    fn handle_key_event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        focused: bool,
        repeat: bool,
    ) {
        match &event.kind {
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                if self.pressed.is_some() || self.space_pressed.is_some() {
                    self.retire_press();
                    ctx.release_pointer();
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Key(key)
                if focused
                    && matches!(
                        key.key,
                        UiKey::ArrowLeft | UiKey::ArrowUp | UiKey::ArrowRight | UiKey::ArrowDown
                    ) =>
            {
                self.retire_press();
                ctx.release_pointer();
                if let Some(id) =
                    self.move_cursor(matches!(key.key, UiKey::ArrowRight | UiKey::ArrowDown))
                {
                    self.emit_select(ctx, id);
                }
                // 组合控件在 Bubble 阶段同步保留的子状态；
                // 此处已解释选择操作，祖先无需重复处理。
            }
            UiEventKind::Key(key) if key.key == UiKey::Space && focused => {
                if ctx.is_semantic_activation() {
                    if let Some(id) = self.cursor.or_else(|| self.default_cursor()) {
                        self.emit_select(ctx, id);
                    }
                } else if !repeat && self.space_pressed.is_none() {
                    self.space_pressed = self.cursor.or_else(|| self.default_cursor());
                    self.dirty = true;
                    ctx.request_paint();
                }
                ctx.stop_propagation();
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Space,
                pressed: false,
                ..
            } => {
                if let Some(id) = self.space_pressed.take() {
                    if focused {
                        self.emit_select(ctx, id);
                    }
                    ctx.request_paint();
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }
}

impl Widget for SegmentedControl {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let dt = if delta_seconds.is_finite() {
                delta_seconds.max(0.)
            } else {
                0.
            };
            self.advance_motion(dt, ctx.motion_theme());
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::KeyState {
            key: input::UiInputKey::Space,
            pressed: true,
            repeat,
            ..
        } = &event.kind
        {
            self.key_repeat = *repeat;
            return;
        }
        let repeat = if matches!(event.kind, UiEventKind::Key(_)) {
            std::mem::take(&mut self.key_repeat)
        } else {
            false
        };
        if let UiEventKind::Focus(focus) = &event.kind {
            self.focused = focus.kind == UiFocusEventKind::In;
            self.focus_visible = self.focused && focus.origin == super::FocusOrigin::Keyboard;
            if self.focused {
                self.cursor = self.pressed.or_else(|| self.default_cursor());
            } else {
                self.retire_press();
                self.cursor = None;
                ctx.release_pointer();
            }
            self.dirty = true;
            return;
        }
        if let UiEventKind::Pointer(p) = &event.kind {
            self.handle_pointer_event(ctx, p);
            return;
        }
        if !self.enabled {
            self.retire_press();
            return;
        }
        let focused = self.focused || ctx.is_focused();
        self.handle_key_event(ctx, event, focused, repeat);
    }
    fn preferred_size(&self) -> Vec2 {
        self.compute_preferred()
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let mut desired = self.compute_preferred();
        if self.block && constraints.max.x.is_finite() {
            desired.x = constraints.max.x;
        }
        constraints.constrain(desired)
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        if self.control_bounds.width() <= 0. || self.control_bounds.height() <= 0. {
            return;
        }
        renderer.push_clip(self.bounds);
        renderer.draw_rounded_rect_aa(
            self.control_bounds,
            self.radii(self.control_bounds, false),
            Some(self.style.background),
            self.style
                .border_color
                .map(|c| StrokeStyle::new(c, self.style.border_width)),
        );
        if let Some(rect) = self.selection_indicator_bounds() {
            let enabled = self.selected().is_some_and(|id| self.item_enabled(id));
            let a = if enabled { 1. } else { 0.55 };
            let v = self.style.visuals.selected;
            let shadow = self.style.selected_shadow.map(|s| crate::frame::Shadow {
                color: multiply_alpha(s.color, a),
                ..s
            });
            renderer.draw_rounded_rect_with_shadow(
                rect,
                self.radii(rect, true),
                Some(multiply_alpha(v.fill, a)),
                v.border.map(|c| {
                    StrokeStyle::new(multiply_alpha(c, a), self.style.segment_border_width)
                }),
                shadow,
            );
        }
        let sliding = self.indicator_motion_active()
            || self.indicator_target != self.target_indicator_bounds();
        for (i, item) in self.segments.iter().enumerate() {
            let Some(rect) = self.segment_bounds.get(i).copied() else {
                break;
            };
            let enabled = self.item_enabled(item.id);
            let selected = self.selected() == Some(item.id);
            let base = if selected {
                self.style.visuals.selected
            } else if enabled {
                self.style.visuals.normal
            } else {
                self.style.visuals.disabled
            };
            let v = if enabled && !selected {
                SegmentVisual::lerp(
                    SegmentVisual::lerp(
                        base,
                        self.style.visuals.hovered,
                        if self.hovered == Some(item.id) {
                            self.interaction_motion.hover()
                        } else {
                            0.
                        },
                    ),
                    self.style.visuals.pressed,
                    if self.pressed == Some(item.id) || self.space_pressed == Some(item.id) {
                        self.interaction_motion.press()
                    } else {
                        0.
                    },
                )
            } else {
                base
            };
            if !selected && !sliding && v.fill.a() > 0 {
                renderer.draw_rounded_rect_aa(
                    rect,
                    self.radii(rect, true),
                    Some(v.fill),
                    v.border
                        .map(|c| StrokeStyle::new(c, self.style.segment_border_width)),
                );
            }
            if i + 1 < self.segment_bounds.len() && self.style.divider_width > 0. {
                let half = positive(self.style.divider_width) * 0.5;
                let inset =
                    positive(self.style.divider_inset).min(rect.height().min(rect.width()) * 0.5);
                let divider = if self.orientation == SegmentedOrientation::Horizontal {
                    let x = rect.max.x + positive(self.style.segment_spacing) * 0.5;
                    Rect::from_min_max(
                        Vec2::new(x - half, rect.min.y + inset),
                        Vec2::new(x + half, rect.max.y - inset),
                    )
                } else {
                    let y = rect.max.y + positive(self.style.segment_spacing) * 0.5;
                    Rect::from_min_max(
                        Vec2::new(rect.min.x + inset, y - half),
                        Vec2::new(rect.max.x - inset, y + half),
                    )
                };
                renderer.draw_rect(divider, Some(self.style.divider_color), None);
            }
            let color = if selected && !enabled {
                multiply_alpha(v.text, 0.55)
            } else {
                v.text
            };
            renderer.push_clip(rect);
            if let (Some(icon), Some(bounds)) = (&item.icon, self.icon_bounds.get(i)) {
                renderer.draw_icon(icon, *bounds, color);
            }
            if let (Some(text), Some(origin)) =
                (self.display_labels.get(i), self.text_origins.get(i))
                && !text.is_empty()
            {
                let mut layout = renderer.layout_text_with_request(
                    text,
                    self.style.font_size,
                    *origin,
                    None,
                    &FontRequest::role(FontRole::Ui).with_weight(if selected {
                        self.style.selected_font_weight
                    } else {
                        FontWeight::REGULAR
                    }),
                );
                if let Some(first) = layout.glyphs.first() {
                    let (mut lo, mut hi) = (first.rect.min.y, first.rect.max.y);
                    for g in &layout.glyphs {
                        lo = lo.min(g.rect.min.y);
                        hi = hi.max(g.rect.max.y);
                    }
                    let dy = (rect.min.y + rect.max.y - lo - hi) * 0.5;
                    for g in &mut layout.glyphs {
                        g.rect.min.y += dy;
                        g.rect.max.y += dy;
                    }
                    layout.origin.y += dy;
                    layout.bounds.min.y += dy;
                    layout.bounds.max.y += dy;
                }
                let _ = renderer.draw_text_layout(&layout, color);
            }
            renderer.pop_clip();
        }
        renderer.pop_clip();
        if self.enabled
            && self.focus_visible
            && self.interaction_motion.focus() > 0.
            && let Some(rect) = self.cursor.and_then(|id| self.segment_bounds(id))
        {
            let amount =
                positive(self.style.focus_ring_gap) + positive(self.style.focus_ring_width) * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(rect, amount),
                expand_radii(self.radii(rect, true), amount),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.interaction_motion.focus()),
                    self.style.focus_ring_width,
                )),
            );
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
    }
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = SegmentedStyle::from_theme_size(theme, self.size);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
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
            focus_policy: if self.enabled && self.segments.iter().any(|s| s.enabled) {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: {
                self.interaction_motion.is_active()
                    || self.indicator_motion_active()
                    || self.indicator_target != self.target_indicator_bounds()
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for SegmentedControl {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            label: self
                .semantics_label
                .as_deref()
                .map(|s| budget.copy_text(s))
                .transpose()?,
            value: self
                .selected_index()
                .map(|i| budget.copy_text(self.item_accessible_label(&self.segments[i])))
                .transpose()?,
            actions: if self.is_enabled() && !self.segments.is_empty() {
                vec![crate::SemanticsActionKind::SetValue]
            } else {
                Vec::new()
            },
            ..Default::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
    fn bounded_select_options(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        crate::SemanticsBudget::reserve(
            &mut budget.options,
            self.segments.len(),
            budget.limits.options,
        )?;
        let mut options = Vec::with_capacity(self.segments.len());
        for item in &self.segments {
            options.push(crate::SemanticsSelectOption {
                owner: self.id,
                target: self
                    .segment_bounds(item.id)
                    .map(|_| self.item_semantics_id(item.id)),
                key: budget.copy_text(&item.id.as_uuid().to_string())?,
                label: budget.copy_text(self.item_accessible_label(item))?,
                enabled: self.item_enabled(item.id),
                selected: self.selected() == Some(item.id),
            });
        }
        Ok(options)
    }
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.segments
            .iter()
            .zip(&self.segment_bounds)
            .map(|(s, b)| crate::SemanticsNode {
                id: self.item_semantics_id(s.id),
                owner: self.id,
                clips_children: false,
                bounds: *b,
                enabled: self.item_enabled(s.id),
                focused: self.focused && self.cursor == Some(s.id),
                semantics: WidgetSemantics {
                    role: SemanticsRole::RadioButton,
                    label: Some(self.item_accessible_label(s).to_owned()),
                    checked: Some(if self.selected() == Some(s.id) {
                        CheckedState::True
                    } else {
                        CheckedState::False
                    }),
                    actions: if self.item_enabled(s.id) {
                        vec![
                            crate::SemanticsActionKind::Focus,
                            crate::SemanticsActionKind::Activate,
                        ]
                    } else {
                        Vec::new()
                    },
                    ..Default::default()
                },
                children: Vec::new(),
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target == self.id {
            if let crate::SemanticsAction::SetValue(key) = action {
                let idx = self
                    .segments
                    .iter()
                    .position(|s| s.id.as_uuid().to_string() == *key)?;
                return self.perform_activate_index(idx);
            }
            return None;
        }
        let id = self
            .segments
            .iter()
            .find(|s| self.item_semantics_id(s.id) == target)
            .map(|s| s.id)?;
        if !self.item_enabled(id) {
            return Some(WidgetUpdate::default());
        }
        self.retire_press();
        self.cursor = Some(id);
        self.dirty = true;
        match action {
            crate::SemanticsAction::Activate => {
                let event = self.user_select(id);
                Some(self.event_update(event))
            }
            crate::SemanticsAction::Focus => Some(WidgetUpdate::default()),
            _ => None,
        }
    }
}

impl SegmentedControl {
    pub(crate) fn perform_activate_index(&mut self, index: usize) -> Option<WidgetUpdate> {
        let id = self.segments.get(index)?.id;
        if !self.item_enabled(id) {
            return Some(WidgetUpdate::default());
        }
        self.retire_press();
        self.cursor = Some(id);
        self.dirty = true;
        let event = self.user_select(id);
        Some(self.event_update(event))
    }
}

impl crate::widgets::widget::WidgetSurface for SegmentedControl {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.update_geometry();
    }
    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        for (i, item) in self.segments.iter().enumerate() {
            if let (Some(icon), Some(rect)) = (&item.icon, self.icon_bounds.get(i)) {
                collector.request(icon, *rect);
            }
        }
    }
}
impl SegmentedControl {
    /// 为 InspectorHeader 保留的聚合状态兼容入口。按压在首次按下时锚定条目，
    /// 按住期间不能转移到其他条目。
    pub fn update_interaction(&mut self, interaction: EventState) -> SegmentedEvent {
        if !self.enabled {
            self.retire_press();
            self.hovered = None;
            self.focused = false;
            self.focus_visible = false;
            return SegmentedEvent::None;
        }
        if self.focused != interaction.focus || self.focus_visible != interaction.focus_visible {
            self.focused = interaction.focus;
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }
        if let Some(pointer) = interaction.pointer {
            self.update_hovered(pointer.position);
            if pointer.pressed && !self.legacy_pointer_down {
                self.pressed = self
                    .item_at(pointer.position)
                    .filter(|id| self.item_enabled(*id));
                self.dirty = true;
            }
            self.legacy_pointer_down = pointer.pressed && !pointer.released;
            if pointer.released {
                let id = self.pressed.take();
                self.dirty = true;
                if let Some(id) = id.filter(|id| self.item_at(pointer.position) == Some(*id)) {
                    return self.user_select(id);
                }
            }
        } else {
            self.hovered = None;
            self.retire_press();
            self.legacy_pointer_down = false;
        }
        SegmentedEvent::None
    }
}
fn positive(v: f32) -> f32 {
    if v.is_finite() { v.max(0.) } else { 0. }
}
fn unique_item_ids(items: &mut [SegmentItem]) {
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    for item in items {
        while !seen.insert(item.id) {
            item.id = SegmentId::new();
        }
    }
}
fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
fn contains(rect: Rect, p: Vec2) -> bool {
    rect.width() > 0.
        && rect.height() > 0.
        && p.x >= rect.min.x
        && p.x <= rect.max.x
        && p.y >= rect.min.y
        && p.y <= rect.max.y
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 单个分段在某状态下的视觉参数。
pub struct SegmentVisual {
    pub fill: Color32,
    pub text: Color32,
    pub border: Option<Color32>,
}

impl SegmentVisual {
    pub fn new(fill: Color32, text: Color32, border: Option<Color32>) -> Self {
        Self { fill, text, border }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            fill: lerp_color(from.fill, to.fill, amount),
            text: lerp_color(from.text, to.text, amount),
            border: match (from.border, to.border) {
                (Some(from), Some(to)) => Some(lerp_color(from, to, amount)),
                (from, to) => {
                    if amount < 0.5 {
                        from
                    } else {
                        to
                    }
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 所有交互状态对应的视觉配置集合。
pub struct SegmentVisualSet {
    pub normal: SegmentVisual,
    pub hovered: SegmentVisual,
    pub pressed: SegmentVisual,
    pub selected: SegmentVisual,
    pub disabled: SegmentVisual,
}

/// 分段控件的整体外观配置，包括圆角、留边、间距及各交互状态视觉集。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentedStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub rounding: CornerRadii,
    pub selection_rounding: CornerRadii,
    pub control_padding: Vec2,
    pub segment_padding: Vec2,
    pub segment_spacing: f32,
    pub segment_border_width: f32,
    pub divider_color: Color32,
    pub divider_width: f32,
    pub divider_inset: f32,
    pub min_segment_size: Vec2,
    pub min_size: Vec2,
    pub font_size: f32,
    /// 选中段文字字重；默认 Regular，工具栏类场景可设 Semibold 强化选中态。
    pub selected_font_weight: FontWeight,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub selected_shadow: Option<crate::frame::Shadow>,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub visuals: SegmentVisualSet,
}

impl SegmentedStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        Self::from_theme_size(theme, SegmentedSize::Medium)
    }
    pub fn from_theme_size(theme: &Theme, size: SegmentedSize) -> Self {
        let palette = theme.palette;
        let transparent = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        let normal = SegmentVisual::new(transparent, palette.muted, None);
        let hovered = SegmentVisual::new(multiply_alpha(palette.text, 0.08), palette.text, None);
        let pressed = SegmentVisual::new(multiply_alpha(palette.accent, 0.16), palette.text, None);
        let accent_ink = theme.accent_ink();
        let selected = SegmentVisual::new(
            if theme.mode == crate::ThemeMode::Light {
                palette.surface
            } else {
                palette.selection_surface()
            },
            if theme.mode == crate::ThemeMode::Dark {
                accent_ink
            } else {
                palette.text
            },
            None,
        );
        let disabled = SegmentVisual::new(transparent, multiply_alpha(palette.muted, 0.55), None);

        let mut style = Self {
            background: if theme.mode == crate::ThemeMode::Light {
                crate::style::color_from_srgb(245, 245, 245)
            } else {
                palette.field
            },
            border_color: None,
            border_width: 0.0,
            rounding: CornerRadii::same(theme.metrics.corner_radius),
            selection_rounding: CornerRadii::same((theme.metrics.corner_radius - 2.0).max(0.0)),
            control_padding: Vec2::splat(2.0),
            segment_padding: Vec2::new(10.0, 4.0),
            segment_spacing: 0.0,
            segment_border_width: 1.0,
            divider_color: multiply_alpha(palette.border, 0.65),
            divider_width: 0.0,
            divider_inset: 6.0,
            min_segment_size: Vec2::new(56.0, theme.metrics.control_height_compact),
            min_size: Vec2::new(160.0, theme.metrics.control_height),
            font_size: 14.0,
            selected_font_weight: FontWeight::REGULAR,
            icon_size: 14.0,
            icon_gap: 6.0,
            selected_shadow: Some(crate::frame::Shadow {
                offset: Vec2::new(0., 1.),
                spread: 0.,
                blur: 3.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 20),
            }),
            focus_ring_color: accent_ink,
            focus_ring_width: theme.metrics.focus_ring_width,
            focus_ring_gap: theme.metrics.focus_ring_gap,
            visuals: SegmentVisualSet {
                normal,
                hovered,
                pressed,
                selected,
                disabled,
            },
        };
        size.apply(&mut style);
        style
    }
}

impl Default for SegmentedStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl SegmentedControl {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: SegmentedStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: SegmentedStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl SegmentedStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.rounding == other.rounding
            && self.selection_rounding == other.selection_rounding
            && self.control_padding == other.control_padding
            && self.segment_padding == other.segment_padding
            && self.segment_spacing == other.segment_spacing
            && self.segment_border_width == other.segment_border_width
            && self.divider_width == other.divider_width
            && self.divider_inset == other.divider_inset
            && self.min_segment_size == other.min_segment_size
            && self.min_size == other.min_size
            && self.font_size == other.font_size
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl SegmentedControl {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.theme_managed && !self.declarative_managed
    }
}

#[cfg(test)]
mod tests;
