//! 有界只读详情网格；条目标签由本容器绘制，内容与额外区保留真实 Widget 的输入和身份。
use super::widget::estimate_text_size_with_options;
use super::{SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetSemantics};
use crate::{FontRequest, FontRole, Renderer, StrokeStyle, TextLayoutOptions, Theme};
use math::{Color32, Rect, Vec2};
use std::{collections::HashSet, error::Error, fmt};
use uuid::Uuid;

/// 条目占用的逻辑列数；Filled 填满当前行余下列。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptionSpan {
    Columns(usize),
    Filled,
}
impl Default for DescriptionSpan {
    fn default() -> Self {
        Self::Columns(1)
    }
}
/// 标签和值的排列关系。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DescriptionLayout {
    #[default]
    Horizontal,
    Vertical,
}
/// 三个间距预设；不改变应用数据。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DescriptionSize {
    #[default]
    Large,
    Medium,
    Small,
}
/// 输入配置不合法时原子拒绝，不交付半组条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DescriptionsError {
    EmptyKey,
    DuplicateKey(String),
    BudgetExceeded,
    InvalidConfig(&'static str),
}
impl fmt::Display for DescriptionsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey => write!(f, "Descriptions key cannot be empty"),
            Self::DuplicateKey(k) => write!(f, "duplicate Descriptions key '{k}'"),
            Self::BudgetExceeded => write!(f, "Descriptions budget exceeded"),
            Self::InvalidConfig(field) => write!(f, "invalid Descriptions {field}"),
        }
    }
}
impl Error for DescriptionsError {}

/// 描述列表的主题快照；完整显式样式由调用方拥有。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DescriptionsStyle {
    pub background: Color32,
    pub label_background: Color32,
    pub border_color: Color32,
    pub label_color: Color32,
    pub title_color: Color32,
    pub font_size: f32,
    pub title_font_size: f32,
    pub padding: Vec2,
    pub item_gap: f32,
    pub title_gap: f32,
    pub label_gap: f32,
    pub label_ratio: f32,
    pub border_width: f32,
}
impl DescriptionsStyle {
    /// 从当前主题取得标签、标题、边框与背景；不递归配置内容控件的样式。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: theme.palette.field,
            label_background: theme.palette.surface,
            border_color: theme.palette.border,
            label_color: theme.palette.muted,
            title_color: theme.palette.text,
            font_size: 14.,
            title_font_size: 16.,
            padding: Vec2::new(24., 16.),
            item_gap: 16.,
            title_gap: 20.,
            label_gap: 8.,
            label_ratio: 0.33,
            border_width: 1.,
        }
    }
    fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.title_font_size == other.title_font_size
            && self.padding == other.padding
            && self.item_gap == other.item_gap
            && self.title_gap == other.title_gap
            && self.label_gap == other.label_gap
            && self.label_ratio == other.label_ratio
            && self.border_width == other.border_width
    }
}
impl Default for DescriptionsStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 一个稳定键及其保留内容；描述项自身不承担编辑或提交语义。
pub struct DescriptionItem {
    id: WidgetId,
    key: String,
    label: String,
    content: WidgetRef,
    span: DescriptionSpan,
    bounds: Rect,
    label_bounds: Rect,
    label_region_bounds: Rect,
    content_bounds: Rect,
    label_text: String,
    style: DescriptionsStyle,
    vertical: bool,
    bordered: bool,
    dirty: bool,
    layout_dirty: bool,
}
impl DescriptionItem {
    /// 创建真实内容条目；key 由容器接纳时验证。
    pub fn new(key: impl Into<String>, label: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            id: Uuid::new_v4(),
            key: key.into(),
            label: label.into(),
            content,
            span: DescriptionSpan::default(),
            bounds: zero(),
            label_bounds: zero(),
            label_region_bounds: zero(),
            content_bounds: zero(),
            label_text: String::new(),
            style: DescriptionsStyle::default(),
            vertical: false,
            bordered: false,
            dirty: true,
            layout_dirty: true,
        }
    }
    /// 创建可按分配宽度换行的只读段落内容。
    pub fn text(
        key: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self::new(key, label, Box::new(super::Typography::paragraph(value)))
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    pub fn label(&self) -> &str {
        &self.label
    }
    /// 静默改变标签，超出单标签预算时拒绝；请求布局。
    pub fn set_label(&mut self, label: impl Into<String>) -> Result<(), DescriptionsError> {
        let label = label.into();
        if label.len() > Descriptions::MAX_LABEL_BYTES {
            return Err(DescriptionsError::BudgetExceeded);
        }
        if self.label != label {
            self.label = label;
            self.layout_dirty = true;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn span(&self) -> DescriptionSpan {
        self.span
    }
    /// 逻辑跨列只能为 1..64，实际超过当前列数时收敛到整行。
    pub fn set_span(&mut self, span: DescriptionSpan) -> Result<(), DescriptionsError> {
        if matches!(span,DescriptionSpan::Columns(n) if n==0||n>Descriptions::MAX_COLUMNS) {
            return Err(DescriptionsError::InvalidConfig("span"));
        }
        if self.span != span {
            self.span = span;
            self.layout_dirty = true;
            self.dirty = true;
        }
        Ok(())
    }
    pub fn with_span(mut self, span: DescriptionSpan) -> Result<Self, DescriptionsError> {
        self.set_span(span)?;
        Ok(self)
    }
    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }
    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }
    pub fn label_bounds(&self) -> Rect {
        self.label_bounds
    }
    /// 实际绘制标签背景与分隔线的区域，不包含值区域自己的留白。
    pub fn label_region_bounds(&self) -> Rect {
        self.label_region_bounds
    }
    pub fn content_bounds(&self) -> Rect {
        self.content_bounds
    }
    fn label_options(&self, width: f32) -> TextLayoutOptions {
        TextLayoutOptions {
            max_width: Some(width.max(0.)),
            line_height: 1.5,
            ..Default::default()
        }
    }
    fn measure_parts(
        &self,
        width: f32,
        style: DescriptionsStyle,
        layout: DescriptionLayout,
        bordered: bool,
        colon: bool,
        label_reference_width: f32,
    ) -> (f32, f32) {
        let (label_width, content_width, _) = cell_widths(
            width,
            style,
            layout == DescriptionLayout::Vertical,
            bordered,
            label_reference_width,
        );
        let label = if colon
            && !bordered
            && layout == DescriptionLayout::Horizontal
            && !self.label.is_empty()
        {
            format!("{}:", self.label)
        } else {
            self.label.clone()
        };
        (
            text_size(&label, style.font_size, label_width).y,
            safe(
                self.content
                    .measure(super::LayoutConstraints::loose(Vec2::new(
                        content_width,
                        f32::INFINITY,
                    )))
                    .y,
            ),
        )
    }
    fn required(&self, width: f32) -> f32 {
        let (label, content) = self.measure_parts(
            width,
            self.style,
            if self.vertical {
                DescriptionLayout::Vertical
            } else {
                DescriptionLayout::Horizontal
            },
            self.bordered,
            false,
            width,
        );
        cell_height(label, content, self.style, self.vertical, self.bordered)
    }

    fn configure(
        &mut self,
        style: DescriptionsStyle,
        layout: DescriptionLayout,
        bordered: bool,
        colon: bool,
    ) {
        let text = if colon
            && !bordered
            && layout == DescriptionLayout::Horizontal
            && !self.label.is_empty()
        {
            format!("{}:", self.label)
        } else {
            self.label.clone()
        };
        if self.style != style
            || self.vertical != (layout == DescriptionLayout::Vertical)
            || self.bordered != bordered
            || self.label_text != text
        {
            self.layout_dirty |= !self.style.same_layout(&style)
                || self.vertical != (layout == DescriptionLayout::Vertical)
                || self.bordered != bordered
                || self.label_text != text;
            self.style = style;
            self.vertical = layout == DescriptionLayout::Vertical;
            self.bordered = bordered;
            self.label_text = text;
            self.dirty = true;
        }
    }
    fn arrange(&mut self, r: Rect, shared_label_height: Option<f32>, label_reference_width: f32) {
        self.bounds = r;
        let (lw, cw, px) = cell_widths(
            r.width(),
            self.style,
            self.vertical,
            self.bordered,
            label_reference_width,
        );
        let py = if self.bordered {
            self.style
                .padding
                .y
                .min(r.height() / if self.vertical { 4. } else { 2. })
        } else {
            0.
        };
        let label_h = shared_label_height
            .unwrap_or_else(|| text_size(&self.label_text, self.style.font_size, lw).y)
            .min((r.height() - py * if self.vertical { 4. } else { 2. }).max(0.));
        let origin = r.min + Vec2::new(px, py);
        let h = (r.height() - py * 2.).max(0.);
        self.label_bounds = rect(
            origin,
            Vec2::new(lw, if self.vertical { label_h } else { h }),
        );
        // 带框标签和值各有自己的留白；背景边界与内容起点共用这一分区，不能靠绘制遮盖纠正。
        let content_origin = if self.bordered && self.vertical {
            let edge = (r.min.y + py * 2. + label_h).min(r.max.y);
            self.label_region_bounds = rect(r.min, Vec2::new(r.width(), (edge - r.min.y).max(0.)));
            Vec2::new(origin.x, (edge + py).min(r.max.y))
        } else if self.bordered {
            let edge = (r.min.x + px * 2. + lw).min(r.max.x);
            self.label_region_bounds = rect(r.min, Vec2::new((edge - r.min.x).max(0.), r.height()));
            Vec2::new((edge + px).min(r.max.x), origin.y)
        } else if self.vertical {
            self.label_region_bounds = zero();
            origin
                + Vec2::new(
                    0.,
                    label_h + self.style.label_gap.min((h - label_h).max(0.)),
                )
        } else {
            self.label_region_bounds = zero();
            origin + Vec2::new(lw + self.style.label_gap.min((r.width() - lw).max(0.)), 0.)
        };
        self.content_bounds = rect(
            content_origin,
            Vec2::new(cw, (r.max.y - py - content_origin.y).max(0.)),
        );
        if self.content.layout_support() == crate::layout::LayoutSupport::Slot {
            self.content.arrange_in_slot(self.content_bounds);
        } else {
            self.content
                .layout(self.content_bounds.min, self.content_bounds.size());
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
}
impl Widget for DescriptionItem {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240., self.required(240.))
    }
    fn measure(&self, c: super::LayoutConstraints) -> Vec2 {
        let w = if c.max.x.is_finite() {
            safe(c.max.x)
        } else {
            240.
        };
        c.constrain(Vec2::new(w, self.required(w)))
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.arrange(rect(o, s), None, s.x)
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        if self.bordered {
            r.draw_rounded_rect_aa(
                self.bounds,
                0.,
                Some(self.style.background),
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width,
                )),
            );
            r.draw_rounded_rect_aa(
                self.label_region_bounds,
                0.,
                Some(self.style.label_background),
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width,
                )),
            );
        }
        r.draw_text_with_request_and_options(
            self.label_bounds.min,
            &self.label_text,
            self.style.label_color,
            self.style.font_size,
            self.label_options(self.label_bounds.width()),
            &FontRequest::role(FontRole::Body),
        );
        r.render_widget(self.content.as_ref());
        r.pop_clip();
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(self.content.as_ref())
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(self.content.as_mut())
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.content.invalidation().max(if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        })
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.content.mark_clean();
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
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

impl crate::widgets::widget::BoundedSemanticsWidget for DescriptionItem {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label(self.label.clone())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1)
    }
    fn bounded_semantics_child(&self, i: usize) -> Option<&dyn Widget> {
        (i == 0).then(|| self.content.as_ref())
    }
    fn bounded_semantics_child_mut(&mut self, i: usize) -> Option<&mut dyn Widget> {
        if i == 0 {
            Some(self.content.as_mut())
        } else {
            None
        }
    }
    fn bounded_semantics_child_clip(&self, _: usize) -> Option<Rect> {
        Some(self.content_bounds)
    }
}

impl crate::widgets::widget::WidgetSurface for DescriptionItem {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.arrange(r, None, r.width())
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds)
    }
}

/// 只读字段容器；内容控件和 Extra 的行为仍由各自 Widget 拥有。
pub struct Descriptions {
    id: WidgetId,
    items: Vec<DescriptionItem>,
    title: String,
    extra: Option<WidgetRef>,
    column: usize,
    responsive: Vec<(f32, usize)>,
    layout: DescriptionLayout,
    size: DescriptionSize,
    bordered: bool,
    colon: bool,
    enabled: bool,
    style: DescriptionsStyle,
    theme_managed: bool,
    declarative_managed: bool,
    bounds: Rect,
    title_bounds: Rect,
    extra_bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}
impl Default for Descriptions {
    fn default() -> Self {
        Self::new()
    }
}
impl Descriptions {
    pub const MAX_ITEMS: usize = 256;
    pub const MAX_COLUMNS: usize = 64;
    pub const MAX_LABEL_BYTES: usize = 4096;
    /// 容器拥有的标题/key/label 元数据预算；XML 快捷正文也计入此预算。
    pub const MAX_TEXT_BYTES: usize = 65536;
    /// 创建默认三列、横向、无边框、大尺寸的只读详情。
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            items: vec![],
            title: String::new(),
            extra: None,
            column: 3,
            responsive: vec![],
            layout: DescriptionLayout::Horizontal,
            size: DescriptionSize::Large,
            bordered: false,
            colon: true,
            enabled: true,
            style: DescriptionsStyle::default(),
            theme_managed: true,
            declarative_managed: false,
            bounds: zero(),
            title_bounds: zero(),
            extra_bounds: zero(),
            dirty: true,
            layout_dirty: true,
        }
    }
    /// 使用完整显式视觉快照，不再跟随默认主题。
    pub fn with_style(style: DescriptionsStyle) -> Self {
        let mut v = Self::new();
        v.style = style;
        v.theme_managed = false;
        v
    }
    pub fn items(&self) -> &[DescriptionItem] {
        &self.items
    }
    /// 按稳定 key 访问条目；修改由子节点失效向上传播。
    pub fn item_mut(&mut self, key: &str) -> Option<&mut DescriptionItem> {
        self.items.iter_mut().find(|i| i.key == key)
    }
    /// 原子替换条目；拒绝重复 key、重复真实 Widget ID、超预算或无效跨度。
    pub fn set_items(&mut self, mut items: Vec<DescriptionItem>) -> Result<(), DescriptionsError> {
        if items.len() > Self::MAX_ITEMS {
            return Err(DescriptionsError::BudgetExceeded);
        }
        let mut keys = HashSet::new();
        let mut ids = HashSet::from([self.id]);
        let mut bytes = self.title.len();
        for item in &items {
            if item.key.is_empty() {
                return Err(DescriptionsError::EmptyKey);
            }
            if !keys.insert(item.key.as_str()) {
                return Err(DescriptionsError::DuplicateKey(item.key.clone()));
            }
            if item.key.len() > Self::MAX_LABEL_BYTES || item.label.len() > Self::MAX_LABEL_BYTES {
                return Err(DescriptionsError::BudgetExceeded);
            }
            bytes = bytes.saturating_add(item.key.len() + item.label.len());
            let row_id = Uuid::new_v5(&self.id, format!("description:{}", item.key).as_bytes());
            if !ids.insert(row_id) || !ids.insert(item.content.id()) {
                return Err(DescriptionsError::InvalidConfig("duplicate child identity"));
            }
            if matches!(item.span,DescriptionSpan::Columns(n) if n==0||n>Self::MAX_COLUMNS) {
                return Err(DescriptionsError::InvalidConfig("span"));
            }
        }
        if bytes > Self::MAX_TEXT_BYTES {
            return Err(DescriptionsError::BudgetExceeded);
        }
        if self.extra.as_ref().is_some_and(|e| ids.contains(&e.id())) {
            return Err(DescriptionsError::InvalidConfig("duplicate extra identity"));
        }
        for item in &mut items {
            item.id = Uuid::new_v5(&self.id, format!("description:{}", item.key).as_bytes());
        }
        self.items = items;
        self.sync_items();
        self.invalidate_layout();
        Ok(())
    }
    /// 重排现有条目，保持全部内容与条目身份；缺失/重复 key 时不改变原顺序。
    pub fn reorder(&mut self, keys: &[&str]) -> Result<(), DescriptionsError> {
        if keys.len() != self.items.len() {
            return Err(DescriptionsError::InvalidConfig("reorder"));
        }
        let mut seen = HashSet::new();
        for key in keys {
            if !seen.insert(*key) || !self.items.iter().any(|i| i.key == *key) {
                return Err(DescriptionsError::InvalidConfig("reorder"));
            }
        }
        let mut old = std::mem::take(&mut self.items);
        self.items = keys
            .iter()
            .map(|key| {
                let index = old
                    .iter()
                    .position(|i| i.key == *key)
                    .expect("validated key");
                old.remove(index)
            })
            .collect();
        self.invalidate_layout();
        Ok(())
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    /// 静默替换标题；标题预算失败不改变原值。
    pub fn set_title(&mut self, title: impl Into<String>) -> Result<(), DescriptionsError> {
        let title = title.into();
        let bytes = self.items.iter().fold(title.len(), |a, i| {
            a.saturating_add(i.key.len() + i.label.len())
        });
        if title.len() > Self::MAX_LABEL_BYTES || bytes > Self::MAX_TEXT_BYTES {
            return Err(DescriptionsError::BudgetExceeded);
        }
        if title != self.title {
            self.title = title;
            self.invalidate_layout();
        }
        Ok(())
    }
    pub fn extra(&self) -> Option<&dyn Widget> {
        self.extra.as_deref()
    }
    /// 接管标题旁真实子控件，不伪造其 Action；重复身份时原子拒绝。
    pub fn set_extra(&mut self, extra: Option<WidgetRef>) -> Result<(), DescriptionsError> {
        if extra.as_ref().is_some_and(|e| {
            self.items
                .iter()
                .any(|i| i.content.id() == e.id() || i.id == e.id())
                || e.id() == self.id
        }) {
            return Err(DescriptionsError::InvalidConfig("extra identity"));
        }
        self.extra = extra;
        self.invalidate_layout();
        Ok(())
    }
    pub fn column(&self) -> usize {
        self.column
    }
    /// 配置固定列数并退出响应式规则；范围 1..64。
    pub fn set_column(&mut self, column: usize) -> Result<(), DescriptionsError> {
        if column == 0 || column > Self::MAX_COLUMNS {
            return Err(DescriptionsError::InvalidConfig("column"));
        }
        if self.column != column || !self.responsive.is_empty() {
            self.column = column;
            self.responsive.clear();
            self.invalidate_layout();
        }
        Ok(())
    }
    /// 配置基于自身可用宽度的有序断点；首项必须为0，宽度严格递增且有限。
    pub fn set_responsive_columns(
        &mut self,
        rules: Vec<(f32, usize)>,
    ) -> Result<(), DescriptionsError> {
        if rules.len() > 16
            || (!rules.is_empty() && rules[0].0 != 0.)
            || rules.iter().enumerate().any(|(i, (w, c))| {
                !w.is_finite()
                    || *w < 0.
                    || *c == 0
                    || *c > Self::MAX_COLUMNS
                    || (i > 0 && *w <= rules[i - 1].0)
            })
        {
            return Err(DescriptionsError::InvalidConfig("responsive columns"));
        }
        if self.responsive != rules {
            self.responsive = rules;
            self.invalidate_layout();
        }
        Ok(())
    }
    pub fn responsive_columns(&self) -> &[(f32, usize)] {
        &self.responsive
    }
    pub fn effective_columns(&self, width: f32) -> usize {
        self.responsive
            .iter()
            .rev()
            .find(|(w, _)| safe(width) >= *w)
            .map_or(self.column, |(_, c)| *c)
    }
    pub fn layout_kind(&self) -> DescriptionLayout {
        self.layout
    }
    /// 静默改变标签/值方向，保留真实子项与数据，仅请求布局。
    pub fn set_layout(&mut self, layout: DescriptionLayout) {
        if self.layout != layout {
            self.layout = layout;
            self.sync_items();
            self.invalidate_layout();
        }
    }
    pub fn size(&self) -> DescriptionSize {
        self.size
    }
    /// 静默选择留白预设；不修改内容文字或子控件自身字号。
    pub fn set_size(&mut self, size: DescriptionSize) {
        if self.size != size {
            self.size = size;
            self.sync_items();
            self.invalidate_layout();
        }
    }
    pub fn is_bordered(&self) -> bool {
        self.bordered
    }
    /// 静默切换边框及标签底色，重新计算单元格留白。
    pub fn set_bordered(&mut self, bordered: bool) {
        if self.bordered != bordered {
            self.bordered = bordered;
            self.sync_items();
            self.invalidate_layout();
        }
    }
    pub fn colon(&self) -> bool {
        self.colon
    }
    /// 静默设置无边框横排标签冒号；其他形态不额外绘制冒号。
    pub fn set_colon(&mut self, colon: bool) {
        if self.colon != colon {
            self.colon = colon;
            self.sync_items();
            self.invalidate_layout();
        }
    }
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 按统一 Widget 门禁启停整个子树，不发出条目编辑或业务 Action。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
    }
    pub fn style(&self) -> &DescriptionsStyle {
        &self.style
    }
    /// 完整接管样式并请求Layout；退出默认与声明式管理。
    pub fn style_mut(&mut self) -> &mut DescriptionsStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.invalidate_layout();
        &mut self.style
    }
    pub(crate) fn set_declarative_style(&mut self, style: DescriptionsStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_style(style);
    }
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
    fn invalidate_layout(&mut self) {
        self.layout_dirty = true;
        self.dirty = true;
    }
    fn effective_style(&self) -> DescriptionsStyle {
        let mut s = self.style;
        let scale = match self.size {
            DescriptionSize::Large => 1.,
            DescriptionSize::Medium => 0.75,
            DescriptionSize::Small => 0.5,
        };
        s.padding.x *= scale;
        s.padding.y *= scale;
        s.item_gap *= scale;
        sanitize(s)
    }
    fn sync_items(&mut self) {
        let s = self.effective_style();
        for i in &mut self.items {
            i.configure(s, self.layout, self.bordered, self.colon);
        }
    }
    fn apply_style(&mut self, style: DescriptionsStyle) {
        if self.style != style {
            self.layout_dirty |= !self.style.same_layout(&style);
            self.style = style;
            self.dirty = true;
            self.sync_items();
        }
    }
    /// 逻辑列基准同时供跨列标签测量和最终排列使用。
    fn column_metrics(&self, width: f32) -> (usize, f32, f32) {
        let cols = self.effective_columns(width);
        let s = self.effective_style();
        let gap = if self.bordered {
            0.
        } else {
            s.item_gap.min(width / cols.saturating_sub(1).max(1) as f32)
        };
        let unit = (width - gap * cols.saturating_sub(1) as f32).max(0.) / cols as f32;
        (cols, gap, unit)
    }
    fn plan(&self, width: f32) -> (Vec<(Rect, f32)>, f32, f32) {
        let width = safe(width);
        let s = self.effective_style();
        let (cols, gap, unit) = self.column_metrics(width);
        let mut groups: Vec<Vec<(usize, usize, usize)>> = vec![];
        let mut row = vec![];
        let mut used = 0;
        for (i, item) in self.items.iter().enumerate() {
            let span = match item.span {
                DescriptionSpan::Columns(n) => n.min(cols),
                DescriptionSpan::Filled => cols - used,
            };
            if used > 0 && used + span > cols {
                groups.push(std::mem::take(&mut row));
                used = 0;
            }
            let span = if item.span == DescriptionSpan::Filled {
                cols - used
            } else {
                span
            };
            row.push((i, used, span));
            used += span;
            if used == cols {
                groups.push(std::mem::take(&mut row));
                used = 0;
            }
        }
        if !row.is_empty() {
            groups.push(row)
        }
        let extra_size = self.extra.as_ref().map_or(Vec2::ZERO, |e| {
            e.measure(super::LayoutConstraints::loose(Vec2::new(
                width * 0.5,
                f32::INFINITY,
            )))
        });
        let title_width = if self.extra.is_some() {
            (width - extra_size.x - s.label_gap).max(0.)
        } else {
            width
        };
        let title_h = if self.title.is_empty() {
            0.
        } else {
            text_size(&self.title, s.title_font_size, title_width).y
        };
        let header = title_h.max(safe(extra_size.y));
        let mut y = if header > 0. {
            header + s.title_gap
        } else {
            0.
        };
        let mut result = vec![(zero(), 0.); self.items.len()];
        for row in groups {
            let parts: Vec<_> = row
                .iter()
                .map(|(i, _, span)| {
                    let width = unit * (*span as f32) + gap * span.saturating_sub(1) as f32;
                    self.items[*i].measure_parts(
                        width,
                        s,
                        self.layout,
                        self.bordered,
                        self.colon,
                        unit,
                    )
                })
                .collect();
            let label_height = parts.iter().map(|p| p.0).fold(0., f32::max);
            let content_height = parts.iter().map(|p| p.1).fold(0., f32::max);
            let height = cell_height(
                label_height,
                content_height,
                s,
                self.layout == DescriptionLayout::Vertical,
                self.bordered,
            );
            for (i, start, span) in row {
                result[i] = (
                    rect(
                        Vec2::new((unit + gap) * start as f32, y),
                        Vec2::new(
                            unit * span as f32 + gap * span.saturating_sub(1) as f32,
                            height,
                        ),
                    ),
                    label_height,
                );
            }
            y += height + gap;
        }
        if !self.items.is_empty() {
            y = (y - gap).max(0.);
        }
        (result, y, header)
    }
    fn arrange(&mut self, r: Rect) {
        self.sync_items();
        self.bounds = rect(r.min, r.size());
        let (plan, _, header) = self.plan(self.bounds.width());
        let s = self.effective_style();
        let extra = self.extra.as_ref().map_or(Vec2::ZERO, |e| {
            e.measure(super::LayoutConstraints::loose(Vec2::new(
                r.width() * 0.5,
                header,
            )))
        });
        let title_width = if self.extra.is_some() {
            (r.width() - extra.x - s.label_gap).max(0.)
        } else {
            r.width()
        };
        self.title_bounds = rect(r.min, Vec2::new(title_width, header));
        self.extra_bounds = rect(
            Vec2::new(r.max.x - extra.x, r.min.y),
            Vec2::new(extra.x, header),
        );
        if let Some(e) = &mut self.extra {
            if e.layout_support() == crate::layout::LayoutSupport::Slot {
                e.arrange_in_slot(self.extra_bounds)
            } else {
                e.layout(self.extra_bounds.min, self.extra_bounds.size())
            }
        }
        let (_, _, unit) = self.column_metrics(self.bounds.width());
        for (i, p) in self.items.iter_mut().zip(plan) {
            i.arrange(rect(p.0.min + r.min, p.0.size()), Some(p.1), unit);
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
}
impl Widget for Descriptions {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        let w = self.column as f32 * 240.;
        Vec2::new(w, self.plan(w).1)
    }
    fn measure(&self, c: super::LayoutConstraints) -> Vec2 {
        let w = if c.max.x.is_finite() {
            safe(c.max.x)
        } else {
            self.preferred_size().x
        };
        c.constrain(Vec2::new(w, self.plan(w).1))
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        let w = if s.x.is_finite() {
            safe(s.x)
        } else {
            self.preferred_size().x
        };
        self.arrange(rect(o, Vec2::new(w, self.plan(w).1)))
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        let s = self.effective_style();
        if !self.title.is_empty() {
            r.draw_text_with_request_and_options(
                self.title_bounds.min,
                &self.title,
                s.title_color,
                s.title_font_size,
                TextLayoutOptions {
                    max_width: Some(self.title_bounds.width()),
                    line_height: 1.5,
                    ..Default::default()
                },
                &FontRequest::role(FontRole::Body),
            );
        }
        if let Some(e) = &self.extra {
            r.render_widget(e.as_ref());
        }
        for i in &self.items {
            r.render_widget(i);
        }
        r.pop_clip();
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        if let Some(e) = &self.extra {
            v(e.as_ref())
        }
        for i in &self.items {
            v(i)
        }
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(e) = &mut self.extra {
            v(e.as_mut())
        }
        for i in &mut self.items {
            v(i)
        }
    }
    fn invalidation(&self) -> WidgetInvalidation {
        let own = if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        };
        self.items.iter().fold(
            self.extra
                .as_ref()
                .map_or(own, |e| own.max(e.invalidation())),
            |a, i| a.max(i.invalidation()),
        )
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(e) = &mut self.extra {
            e.mark_clean()
        }
        for i in &mut self.items {
            i.mark_clean()
        }
    }
    fn apply_theme(&mut self, t: &Theme) {
        if self.theme_managed {
            self.apply_style(DescriptionsStyle::from_theme(t));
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
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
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

impl crate::widgets::widget::BoundedSemanticsWidget for Descriptions {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label(self.title.clone())
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(self.items.len() + usize::from(self.extra.is_some()))
    }
    fn bounded_semantics_child(&self, i: usize) -> Option<&dyn Widget> {
        if self.extra.is_some() {
            if i == 0 {
                return self.extra.as_deref();
            }
            self.items.get(i - 1).map(|i| i as &dyn Widget)
        } else {
            self.items.get(i).map(|i| i as &dyn Widget)
        }
    }
    fn bounded_semantics_child_mut(&mut self, i: usize) -> Option<&mut dyn Widget> {
        if self.extra.is_some() {
            if i == 0 {
                return self.extra.as_mut().map(|e| e.as_mut() as &mut dyn Widget);
            }
            self.items.get_mut(i - 1).map(|i| i as &mut dyn Widget)
        } else {
            self.items.get_mut(i).map(|i| i as &mut dyn Widget)
        }
    }
}

impl crate::widgets::widget::WidgetSurface for Descriptions {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.arrange(r)
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}
fn zero() -> Rect {
    rect(Vec2::ZERO, Vec2::ZERO)
}
fn safe(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0., 1_000_000.)
    } else {
        0.
    }
}
fn rect(o: Vec2, s: Vec2) -> Rect {
    let o = Vec2::new(
        if o.x.is_finite() { o.x } else { 0. },
        if o.y.is_finite() { o.y } else { 0. },
    );
    Rect::from_min_max(o, o + Vec2::new(safe(s.x), safe(s.y)))
}
fn text_size(text: &str, font: f32, width: f32) -> Vec2 {
    if text.is_empty() {
        return Vec2::ZERO;
    }
    estimate_text_size_with_options(
        text,
        font,
        &FontRequest::role(FontRole::Body),
        TextLayoutOptions {
            max_width: Some(width.max(0.)),
            line_height: 1.5,
            ..Default::default()
        },
    )
}
fn sanitize(mut s: DescriptionsStyle) -> DescriptionsStyle {
    let finite = |v: f32, default: f32, min: f32, max: f32| {
        if v.is_finite() {
            v.clamp(min, max)
        } else {
            default
        }
    };
    s.font_size = finite(s.font_size, 14., 1., 96.);
    s.title_font_size = finite(s.title_font_size, 16., 1., 96.);
    s.padding.x = finite(s.padding.x, 24., 0., 128.);
    s.padding.y = finite(s.padding.y, 16., 0., 128.);
    s.item_gap = finite(s.item_gap, 16., 0., 128.);
    s.title_gap = finite(s.title_gap, 20., 0., 128.);
    s.label_gap = finite(s.label_gap, 8., 0., 128.);
    s.label_ratio = finite(s.label_ratio, 0.33, 0.05, 0.95);
    s.border_width = finite(s.border_width, 1., 0., 16.);
    s
}

/// 标签和值的文本区域共用测量与排列公式。带框横排四份x留白，纵排各行两份x留白。
fn cell_widths(
    width: f32,
    style: DescriptionsStyle,
    vertical: bool,
    bordered: bool,
    label_reference_width: f32,
) -> (f32, f32, f32) {
    let width = safe(width);
    let reference_width = if !vertical {
        safe(label_reference_width).min(width)
    } else {
        width
    };
    let padding = if bordered {
        style
            .padding
            .x
            .min(reference_width / if vertical { 2. } else { 4. })
    } else {
        0.
    };
    if vertical {
        let inner = (width - padding * 2.).max(0.);
        (inner, inner, padding)
    } else {
        let label_inner = (reference_width - padding * 4.).max(0.);
        let label = label_inner * style.label_ratio;
        let content =
            ((width - padding * 4.).max(0.) - label - if bordered { 0. } else { style.label_gap })
                .max(0.);
        (label, content, padding)
    }
}
/// 带框纵排的标签和值各占一行，各自具有上下留白；无框时才使用label_gap。
fn cell_height(
    label: f32,
    content: f32,
    style: DescriptionsStyle,
    vertical: bool,
    bordered: bool,
) -> f32 {
    if vertical {
        label
            + content
            + if bordered {
                style.padding.y * 4.
            } else {
                style.label_gap
            }
    } else {
        label.max(content) + if bordered { style.padding.y * 2. } else { 0. }
    }
}
