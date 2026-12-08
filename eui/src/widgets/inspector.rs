//! 属性检查器控件门面：定义值、属性、分类、过滤与 Inspector 主结构，并拆分方法实现、Widget 接口、样式辅助与单元测试子模块。

//! UE 风格的 Details/Inspector 组合面板。
//!
//! 分类复用 [`Collapse`]，值编辑复用 EUI 标准控件，标签与只读值复用 [`Typography`]。
//! 应用持有模型所有权，通过稳定属性 key 交换变化。

use crate::widgets::widget::WidgetExt;
use std::collections::{BTreeMap, BTreeSet};

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    Collapse, CollapseItem, CollapseSize, CollapseStyle, ScrollView, Typography, TypographyStyle,
    TypographyTone, UiActionKind, UiActionValue, UiPropertyValue, VBox,
    inspector_composite::{HeaderUpdate, InspectorHeader, InspectorPropertyRow, RowUpdate},
    widget::{
        EventContext, EventState, LayoutConstraints, SemanticsRole, UiEvent, UiEventPhase, Widget,
        WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{layout::panel::ScrollbarStyle, renderer::Renderer, style::Theme};

/// 描述属性行可呈现的类型化值及选择项，实际模型由应用持有。
#[derive(Clone, Debug, PartialEq)]
pub enum InspectorValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    Vector2([f64; 2]),
    Vector3([f64; 3]),
    Choice {
        selected: usize,
        options: Vec<String>,
    },
    ReadOnly(String),
}

impl InspectorValue {
    fn matches_type(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }

    fn normalize_choice(&mut self) {
        if let Self::Choice { selected, options } = self {
            *selected = (*selected).min(options.len().saturating_sub(1));
        }
    }
}

/// 保存属性行的稳定 key、当前投影值、默认值及编辑限制。
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorProperty {
    pub key: String,
    pub label: String,
    pub description: Option<String>,
    pub value: InspectorValue,
    pub default_value: Option<InspectorValue>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
    pub favorite: bool,
    pub advanced: bool,
    pub enabled: bool,
}

impl InspectorProperty {
    /// 创建具有稳定 key 的属性投影，默认可编辑、非高级且未收藏。
    pub fn new(key: impl Into<String>, label: impl Into<String>, value: InspectorValue) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            description: None,
            value,
            default_value: None,
            min: None,
            max: None,
            step: 1.0,
            favorite: false,
            advanced: false,
            enabled: true,
        }
    }

    /// 附加属性说明文字，供标签下方展示及搜索匹配。
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// 记录默认值，供已修改筛选与重置操作比较。
    pub fn with_default(mut self, value: InspectorValue) -> Self {
        self.default_value = Some(value);
        self
    }

    /// 记录可选数字上下限，具体约束由生成的数字编辑器消费。
    pub fn with_range(mut self, min: Option<f64>, max: Option<f64>) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    /// 仅接受有限正步长；非法输入保留原步长。
    pub fn with_step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    /// 设置属性的初始收藏标记。
    pub fn with_favorite(mut self, favorite: bool) -> Self {
        self.favorite = favorite;
        self
    }

    /// 设置属性是否仅在显示高级项时出现。
    pub fn with_advanced(mut self, advanced: bool) -> Self {
        self.advanced = advanced;
        self
    }

    /// 设置该属性行的初始编辑可用性。
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// 仅在存在默认值且当前值不等于默认值时返回 true。
    pub fn is_modified(&self) -> bool {
        self.default_value
            .as_ref()
            .is_some_and(|default| default != &self.value)
    }
}

/// 保存具有稳定 key 的属性分类、展开状态和属性列表。
#[derive(Clone, Debug, PartialEq)]
pub struct InspectorCategory {
    pub key: String,
    pub label: String,
    pub expanded: bool,
    pub properties: Vec<InspectorProperty>,
}

impl InspectorCategory {
    /// 创建初始展开的空分类，保存应用稳定 key 与标题。
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            expanded: true,
            properties: Vec::new(),
        }
    }

    /// 按顺序追加属性投影。
    pub fn with_property(mut self, property: InspectorProperty) -> Self {
        self.properties.push(property);
        self
    }

    /// 设置分类初始展开状态。
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

/// 选择显示全部、已修改或收藏的属性。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InspectorFilter {
    #[default]
    All,
    Modified,
    Favorites,
}

/// 按稳定属性或分类 key 报告编辑、提交和展开状态变化。
#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    ValueChanged { key: String, value: InspectorValue },
    CategoryToggled { key: String, expanded: bool },
    Submitted { key: String },
}

/// 按顺序收集一次 Inspector 更新产生的事件。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorResponse {
    pub events: Vec<InspectorEvent>,
}

impl InspectorResponse {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// 组合筛选标题、可折叠分类与标准编辑器，保留属性投影并向应用报告变化。
pub struct Inspector {
    id: WidgetId,
    title: String,
    subtitle: String,
    empty_message: String,
    categories: Vec<InspectorCategory>,
    style: InspectorStyle,
    applied_style: InspectorStyle,
    theme: Theme,
    theme_managed: bool,
    declarative_managed: bool,
    header: InspectorHeader,
    scroll: ScrollView,
    empty: Typography,
    empty_visible: bool,
    search_query: String,
    filter: InspectorFilter,
    show_advanced: bool,
    locked: bool,
    active_editor: Option<(String, usize)>,
    bounds: Rect,
    dirty: bool,
    layout_dirty: bool,
}

pub type DetailsPanel = Inspector;


mod inspector_methods;
mod style_and_helpers;
mod widget_impl;

pub use style_and_helpers::InspectorStyle;
use style_and_helpers::{apply_scroll_style, collapse_style, contains, empty_style, multiply_alpha, zero_rect};
use widget_impl::{inspector_action_value, inspector_row_key, inspector_rows};
#[cfg(test)]
use widget_impl::inspector_event_action;

#[cfg(test)]
mod tests;
