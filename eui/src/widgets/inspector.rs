//! UE 风格的对象属性检查器基础控件。
//!
//! `Inspector` 负责分类、属性名/编辑器双列布局和编辑事件；业务层只需要把当前
//! 选中对象转换成带稳定 key 的 [`InspectorCategory`]，再消费 [`InspectorEvent`]。

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::input_number::{InputNumber, InputNumberEvent, InputNumberStyle};
use super::switch::{Switch, SwitchEvent, SwitchStyle};
use super::text_input::{TextInput, TextInputStyle};
use super::{
    UiAction, UiActionKind, UiActionValue, UiPropertyValue,
    widget::{
        EventState, SemanticsRole, TextEditState, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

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

#[derive(Clone, Debug, PartialEq)]
pub struct InspectorProperty {
    pub key: String,
    pub label: String,
    pub value: InspectorValue,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: f64,
}

impl InspectorProperty {
    pub fn new(key: impl Into<String>, label: impl Into<String>, value: InspectorValue) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            value,
            min: None,
            max: None,
            step: 1.0,
        }
    }

    pub fn with_range(mut self, min: Option<f64>, max: Option<f64>) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn with_step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InspectorCategory {
    pub key: String,
    pub label: String,
    pub expanded: bool,
    pub properties: Vec<InspectorProperty>,
}

impl InspectorCategory {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            expanded: true,
            properties: Vec::new(),
        }
    }

    pub fn with_property(mut self, property: InspectorProperty) -> Self {
        self.properties.push(property);
        self
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum InspectorEvent {
    ValueChanged { key: String, value: InspectorValue },
    CategoryToggled { key: String, expanded: bool },
    Submitted { key: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectorResponse {
    pub events: Vec<InspectorEvent>,
}

impl InspectorResponse {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EditorFocus {
    category: usize,
    property: usize,
    component: usize,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
enum PropertyEditor {
    Text(TextInput),
    Number(InputNumber),
    Boolean(Switch),
    Vector2([InputNumber; 2]),
    Vector3([InputNumber; 3]),
    Choice {
        selected: usize,
        options: Vec<String>,
        bounds: Rect,
        hovered: bool,
        pressed: bool,
        dirty: bool,
    },
    ReadOnly,
}

#[derive(Clone, Debug)]
struct PropertyRow {
    property: InspectorProperty,
    bounds: Rect,
    editor: PropertyEditor,
}

#[derive(Clone, Debug)]
struct CategoryState {
    key: String,
    label: String,
    expanded: bool,
    header_bounds: Rect,
    rows: Vec<PropertyRow>,
}

#[derive(Clone, Debug)]
pub struct Inspector {
    id: WidgetId,
    title: String,
    subtitle: String,
    empty_message: String,
    categories: Vec<CategoryState>,
    style: InspectorStyle,
    bounds: Rect,
    content_bounds: Rect,
    active_editor: Option<EditorFocus>,
    pressed_category: Option<usize>,
    theme_managed: bool,
    dirty: bool,
}

/// 编辑器右侧面板采用 UE 的正式名称；底层实现仍是通用 Inspector。
pub type DetailsPanel = Inspector;

impl Inspector {
    pub fn new(title: impl Into<String>) -> Self {
        Self::themed(
            title.into(),
            InspectorStyle::from_theme(&Theme::default()),
            true,
        )
    }

    pub fn with_style(title: impl Into<String>, style: InspectorStyle) -> Self {
        Self::themed(title.into(), style, false)
    }

    fn themed(title: String, style: InspectorStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            title,
            subtitle: "检查并编辑当前选择".into(),
            empty_message: "未选择对象".into(),
            categories: Vec::new(),
            style,
            bounds: zero_rect(),
            content_bounds: zero_rect(),
            active_editor: None,
            pressed_category: None,
            theme_managed,
            dirty: true,
        }
    }

    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        self.subtitle = subtitle.into();
        self.dirty = true;
    }

    pub fn set_empty_message(&mut self, message: impl Into<String>) {
        self.empty_message = message.into();
        self.dirty = true;
    }

    pub fn set_categories(&mut self, categories: Vec<InspectorCategory>) {
        self.categories = categories
            .into_iter()
            .map(|category| CategoryState {
                key: category.key,
                label: category.label,
                expanded: category.expanded,
                header_bounds: zero_rect(),
                rows: category
                    .properties
                    .into_iter()
                    .map(|property| PropertyRow {
                        editor: editor_for(&property, &self.style),
                        property,
                        bounds: zero_rect(),
                    })
                    .collect(),
            })
            .collect();
        self.active_editor = None;
        self.pressed_category = None;
        self.dirty = true;
    }

    pub fn clear(&mut self) {
        self.set_categories(Vec::new());
    }

    pub fn categories_len(&self) -> usize {
        self.categories.len()
    }

    pub fn has_text_focus(&self) -> bool {
        let Some(focus) = self.active_editor else {
            return false;
        };
        self.categories
            .get(focus.category)
            .and_then(|category| category.rows.get(focus.property))
            .is_some_and(|row| {
                matches!(
                    row.editor,
                    PropertyEditor::Text(_)
                        | PropertyEditor::Number(_)
                        | PropertyEditor::Vector2(_)
                        | PropertyEditor::Vector3(_)
                )
            })
    }

    pub fn clear_focus(&mut self) {
        let _ = self.blur();
    }

    /// 结束当前编辑，并返回数值输入框在失焦时产生的提交事件。
    pub fn blur(&mut self) -> InspectorResponse {
        self.active_editor = None;
        self.dirty = true;
        let mut response = InspectorResponse::default();
        for (category_index, category) in self.categories.iter_mut().enumerate() {
            for (property_index, row) in category.rows.iter_mut().enumerate() {
                update_row(
                    row,
                    category_index,
                    property_index,
                    None,
                    false,
                    None,
                    None,
                    &mut response,
                );
            }
        }
        response
    }

    pub fn style(&self) -> &InspectorStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut InspectorStyle {
        self.theme_managed = false;
        self.dirty = true;
        &mut self.style
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> InspectorResponse {
        let mut response = InspectorResponse::default();
        let pointer = interaction.pointer;

        if let Some(pointer) = pointer
            && pointer.pressed
        {
            self.pressed_category = self
                .categories
                .iter()
                .position(|category| rect_contains(category.header_bounds, pointer.position));
            self.active_editor = self.editor_at(pointer.position);
        }

        if let Some(pointer) = pointer
            && pointer.released
            && let Some(index) = self.pressed_category.take()
            && self
                .categories
                .get(index)
                .is_some_and(|category| rect_contains(category.header_bounds, pointer.position))
        {
            let category = &mut self.categories[index];
            category.expanded = !category.expanded;
            response.events.push(InspectorEvent::CategoryToggled {
                key: category.key.clone(),
                expanded: category.expanded,
            });
            self.dirty = true;
        }

        for category_index in 0..self.categories.len() {
            if !self.categories[category_index].expanded {
                continue;
            }
            for property_index in 0..self.categories[category_index].rows.len() {
                let focus = self.active_editor.filter(|focus| {
                    focus.category == category_index && focus.property == property_index
                });
                let row = &mut self.categories[category_index].rows[property_index];
                update_row(
                    row,
                    category_index,
                    property_index,
                    focus,
                    interaction.focus_visible,
                    pointer,
                    interaction.text_edit.clone(),
                    &mut response,
                );
            }
        }
        response
    }

    fn editor_at(&self, position: Vec2) -> Option<EditorFocus> {
        for (category, category_state) in self.categories.iter().enumerate() {
            if !category_state.expanded {
                continue;
            }
            for (property, row) in category_state.rows.iter().enumerate() {
                match &row.editor {
                    PropertyEditor::Text(editor) if rect_contains(editor.bounds(), position) => {
                        return Some(EditorFocus {
                            category,
                            property,
                            component: 0,
                        });
                    }
                    PropertyEditor::Number(editor) if rect_contains(editor.bounds(), position) => {
                        return Some(EditorFocus {
                            category,
                            property,
                            component: 0,
                        });
                    }
                    PropertyEditor::Boolean(editor) if rect_contains(editor.bounds(), position) => {
                        return Some(EditorFocus {
                            category,
                            property,
                            component: 0,
                        });
                    }
                    PropertyEditor::Vector2(editors) => {
                        if let Some(component) = editors
                            .iter()
                            .position(|editor| rect_contains(editor.bounds(), position))
                        {
                            return Some(EditorFocus {
                                category,
                                property,
                                component,
                            });
                        }
                    }
                    PropertyEditor::Vector3(editors) => {
                        if let Some(component) = editors
                            .iter()
                            .position(|editor| rect_contains(editor.bounds(), position))
                        {
                            return Some(EditorFocus {
                                category,
                                property,
                                component,
                            });
                        }
                    }
                    PropertyEditor::Choice { bounds, .. } if rect_contains(*bounds, position) => {
                        return Some(EditorFocus {
                            category,
                            property,
                            component: 0,
                        });
                    }
                    PropertyEditor::ReadOnly
                    | PropertyEditor::Text(_)
                    | PropertyEditor::Number(_)
                    | PropertyEditor::Boolean(_)
                    | PropertyEditor::Choice { .. } => {}
                }
            }
        }
        None
    }
}

impl Widget for Inspector {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Properties")
    }

    fn apply_event_state(
        &mut self,
        mut interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        interaction.focus |= self.has_text_focus();
        let response = Inspector::update_interaction(self, interaction);
        let layout_requested = response
            .events
            .iter()
            .any(|event| matches!(event, InspectorEvent::CategoryToggled { .. }));
        let active_keys = self
            .categories
            .iter()
            .filter(|category| category.expanded)
            .map(|category| category.key.clone())
            .collect::<Vec<_>>();
        let actions = response
            .events
            .into_iter()
            .map(|event| match event {
                InspectorEvent::ValueChanged { key, value } => {
                    UiAction::new(self.id, UiActionKind::ValueChanged).with_value(
                        UiActionValue::Property {
                            key,
                            value: inspector_action_value(value),
                        },
                    )
                }
                InspectorEvent::CategoryToggled { key, expanded } => UiAction::new(
                    self.id,
                    if expanded {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                )
                .with_value(UiActionValue::Expansion {
                    key,
                    active_keys: active_keys.clone(),
                }),
                InspectorEvent::Submitted { key } => {
                    UiAction::new(self.id, UiActionKind::Submitted)
                        .with_value(UiActionValue::Text(key))
                }
            })
            .collect();
        WidgetUpdate {
            actions,
            layout_requested,
            ..WidgetUpdate::default()
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.min_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let content_min = origin + Vec2::new(0.0, self.style.header_height);
        self.content_bounds = Rect::from_min_max(content_min, self.bounds.max);
        let mut y = content_min.y;
        let editor_x = origin.x + self.style.label_width;
        let editor_width = (max_size.x - self.style.label_width - self.style.padding.x).max(40.0);

        for category in &mut self.categories {
            category.header_bounds = Rect::from_min_max(
                Vec2::new(origin.x, y),
                Vec2::new(self.bounds.max.x, y + self.style.category_height),
            );
            y += self.style.category_height;
            if !category.expanded {
                continue;
            }
            for row in &mut category.rows {
                row.bounds = Rect::from_min_max(
                    Vec2::new(origin.x, y),
                    Vec2::new(self.bounds.max.x, y + self.style.row_height),
                );
                let editor_origin = Vec2::new(editor_x, y + self.style.editor_margin_y);
                let editor_size = Vec2::new(
                    editor_width,
                    self.style.row_height - self.style.editor_margin_y * 2.0,
                );
                layout_editor(
                    &mut row.editor,
                    editor_origin,
                    editor_size,
                    self.style.vector_gap,
                );
                y += self.style.row_height;
            }
        }
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    self.bounds.min.y + self.style.header_height,
                ),
            ),
            Some(self.style.header_background),
            Some(StrokeStyle::new(self.style.border_color, 1.0)),
        );
        renderer.draw_text(
            self.bounds.min + self.style.title_offset,
            &self.title,
            self.style.title_color,
            self.style.title_font_size,
            Some(self.bounds.width() - self.style.padding.x * 2.0),
        );
        renderer.draw_text(
            self.bounds.min + self.style.subtitle_offset,
            &self.subtitle,
            self.style.muted_color,
            self.style.subtitle_font_size,
            Some(self.bounds.width() - self.style.padding.x * 2.0),
        );

        renderer.push_clip(self.content_bounds);
        if self.categories.is_empty() {
            renderer.draw_rounded_rect(
                Rect::from_min_max(
                    self.content_bounds.min + Vec2::new(self.style.padding.x, 20.0),
                    Vec2::new(
                        self.content_bounds.max.x - self.style.padding.x,
                        self.content_bounds.min.y + 104.0,
                    ),
                ),
                CornerRadii::same(6.0),
                Some(self.style.empty_background),
                Some(StrokeStyle::new(self.style.border_color, 1.0)),
            );
            renderer.draw_text(
                self.content_bounds.min + Vec2::new(self.style.padding.x + 14.0, 48.0),
                &self.empty_message,
                self.style.muted_color,
                12.0,
                Some(self.content_bounds.width() - self.style.padding.x * 2.0 - 28.0),
            );
        }

        for category in &self.categories {
            renderer.draw_rect(
                category.header_bounds,
                Some(self.style.category_background),
                Some(StrokeStyle::new(self.style.border_color, 1.0)),
            );
            renderer.draw_text(
                category.header_bounds.min + Vec2::new(self.style.padding.x, 6.0),
                if category.expanded { "▾" } else { "▸" },
                self.style.muted_color,
                11.0,
                None,
            );
            renderer.draw_text(
                category.header_bounds.min + Vec2::new(self.style.padding.x + 16.0, 6.0),
                &category.label,
                self.style.category_text_color,
                11.5,
                Some(category.header_bounds.width() - 36.0),
            );
            if !category.expanded {
                continue;
            }
            for row in &category.rows {
                renderer.draw_rect(
                    row.bounds,
                    Some(self.style.row_background),
                    Some(StrokeStyle::new(self.style.row_separator, 1.0)),
                );
                renderer.draw_text(
                    row.bounds.min + Vec2::new(self.style.padding.x, 9.0),
                    &row.property.label,
                    self.style.label_color,
                    11.0,
                    Some(self.style.label_width - self.style.padding.x * 2.0),
                );
                render_editor(renderer, row, &self.style);
            }
        }
        renderer.pop_clip();
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self
                .categories
                .iter()
                .any(|category| category.rows.iter().any(|row| editor_is_dirty(&row.editor)))
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        for category in &mut self.categories {
            for row in &mut category.rows {
                mark_editor_clean(&mut row.editor);
            }
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if !self.theme_managed {
            return;
        }
        self.style = InspectorStyle::from_theme(theme);
        for category in &mut self.categories {
            for row in &mut category.rows {
                apply_editor_style(&mut row.editor, &self.style);
            }
        }
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn inspector_action_value(value: InspectorValue) -> UiPropertyValue {
    match value {
        InspectorValue::Text(value) => UiPropertyValue::Text(value),
        InspectorValue::Number(value) => UiPropertyValue::Number(value),
        InspectorValue::Boolean(value) => UiPropertyValue::Boolean(value),
        InspectorValue::Vector2(value) => UiPropertyValue::Vector2(value),
        InspectorValue::Vector3(value) => UiPropertyValue::Vector3(value),
        InspectorValue::Choice { selected, options } => {
            UiPropertyValue::Choice { selected, options }
        }
        InspectorValue::ReadOnly(value) => UiPropertyValue::ReadOnly(value),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InspectorStyle {
    pub min_size: Vec2,
    pub padding: Vec2,
    pub header_height: f32,
    pub category_height: f32,
    pub row_height: f32,
    pub label_width: f32,
    pub editor_margin_y: f32,
    pub vector_gap: f32,
    pub background: Color32,
    pub header_background: Color32,
    pub category_background: Color32,
    pub row_background: Color32,
    pub empty_background: Color32,
    pub border_color: Color32,
    pub row_separator: Color32,
    pub title_color: Color32,
    pub category_text_color: Color32,
    pub label_color: Color32,
    pub value_color: Color32,
    pub muted_color: Color32,
    pub accent_color: Color32,
    pub title_offset: Vec2,
    pub subtitle_offset: Vec2,
    pub title_font_size: f32,
    pub subtitle_font_size: f32,
}

impl Default for InspectorStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl InspectorStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            min_size: Vec2::new(280.0, 480.0),
            padding: Vec2::new(12.0, 8.0),
            header_height: 64.0,
            category_height: 28.0,
            row_height: 34.0,
            label_width: 104.0,
            editor_margin_y: 3.0,
            vector_gap: 3.0,
            background: palette.surface,
            header_background: palette.surface,
            category_background: palette.elevated,
            row_background: palette.surface,
            empty_background: palette.canvas,
            border_color: palette.border,
            row_separator: palette.border,
            title_color: palette.text,
            category_text_color: palette.text,
            label_color: palette.muted,
            value_color: palette.text,
            muted_color: palette.muted,
            accent_color: palette.accent,
            title_offset: Vec2::new(14.0, 12.0),
            subtitle_offset: Vec2::new(14.0, 38.0),
            title_font_size: 15.0,
            subtitle_font_size: 10.5,
        }
    }
}

fn editor_for(property: &InspectorProperty, style: &InspectorStyle) -> PropertyEditor {
    match &property.value {
        InspectorValue::Text(value) => {
            let mut editor = TextInput::with_style(text_style(style));
            editor.set_text(value);
            PropertyEditor::Text(editor)
        }
        InspectorValue::Number(value) => {
            PropertyEditor::Number(number_editor(*value, property, style))
        }
        InspectorValue::Boolean(value) => {
            let mut editor = Switch::with_style(switch_style(style));
            editor.set_checked(*value);
            PropertyEditor::Boolean(editor)
        }
        InspectorValue::Vector2(values) => PropertyEditor::Vector2([
            number_editor(values[0], property, style),
            number_editor(values[1], property, style),
        ]),
        InspectorValue::Vector3(values) => PropertyEditor::Vector3([
            number_editor(values[0], property, style),
            number_editor(values[1], property, style),
            number_editor(values[2], property, style),
        ]),
        InspectorValue::Choice { selected, options } => PropertyEditor::Choice {
            selected: (*selected).min(options.len().saturating_sub(1)),
            options: options.clone(),
            bounds: zero_rect(),
            hovered: false,
            pressed: false,
            dirty: true,
        },
        InspectorValue::ReadOnly(_) => PropertyEditor::ReadOnly,
    }
}

fn apply_editor_style(editor: &mut PropertyEditor, style: &InspectorStyle) {
    match editor {
        PropertyEditor::Text(editor) => *editor.style_mut() = text_style(style),
        PropertyEditor::Number(editor) => *editor.style_mut() = number_style(style),
        PropertyEditor::Boolean(editor) => *editor.style_mut() = switch_style(style),
        PropertyEditor::Vector2(editors) => {
            for editor in editors {
                *editor.style_mut() = number_style(style);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors {
                *editor.style_mut() = number_style(style);
            }
        }
        PropertyEditor::Choice { dirty, .. } => *dirty = true,
        PropertyEditor::ReadOnly => {}
    }
}

fn number_editor(value: f64, property: &InspectorProperty, style: &InspectorStyle) -> InputNumber {
    let mut editor = InputNumber::with_style(number_style(style));
    editor.set_bounds(property.min, property.max);
    editor.set_step(property.step);
    editor.set_value(value);
    editor
}

fn text_style(style: &InspectorStyle) -> TextInputStyle {
    TextInputStyle {
        font_size: 11.0,
        padding: Vec2::new(7.0, 4.0),
        min_size: Vec2::new(80.0, 28.0),
        background: Color32::from_rgb(18, 20, 25),
        background_hover: Color32::from_rgb(23, 26, 32),
        background_focus: Color32::from_rgb(20, 25, 32),
        border_color: Color32::from_rgb(55, 61, 71),
        border_focus: style.accent_color,
        border_width: 1.0,
        corner_radii: CornerRadii::same(4.0),
        text_color: style.value_color,
        placeholder_color: style.muted_color,
        caret_color: Color32::white(),
        caret_width: 1.5,
        selection_color: Color32::from_rgba_unmultiplied(46, 144, 205, 150),
        ..TextInputStyle::default()
    }
}

fn number_style(style: &InspectorStyle) -> InputNumberStyle {
    InputNumberStyle {
        size: Vec2::new(80.0, 28.0),
        padding: Vec2::new(6.0, 3.0),
        font_size: 10.5,
        background_color: Color32::from_rgb(18, 20, 25),
        background_hover: Color32::from_rgb(18, 20, 25),
        background_focus: Color32::from_rgb(18, 20, 25),
        background_read_only: Color32::from_rgb(18, 20, 25),
        background_disabled: Color32::from_rgb(18, 20, 25),
        text_color: style.value_color,
        text_read_only: Color32::from_rgb(130, 136, 149),
        text_disabled: Color32::from_rgb(84, 88, 99),
        border_color: Color32::from_rgb(55, 61, 71),
        focused_border_color: style.accent_color,
        border_error: Color32::from_rgb(232, 75, 75),
        border_disabled: Color32::from_rgb(55, 61, 71),
        focus_ring_color: style.accent_color,
        focus_ring_width: 1.0,
        focus_ring_gap: 2.0,
        error_color: Color32::from_rgb(232, 75, 75),
        error_font_size: 10.0,
        error_gap: 4.0,
        drag_sensitivity: 8.0,
        drag_delta_color: style.value_color,
        corner_radii: CornerRadii::same(4.0),
        spinner_width: 18.0,
        ..Default::default()
    }
}

fn switch_style(style: &InspectorStyle) -> SwitchStyle {
    SwitchStyle {
        size: Vec2::new(38.0, 20.0),
        corner_radii: CornerRadii::same(10.0),
        knob_size: 14.0,
        knob_margin: 3.0,
        background_on: style.accent_color,
        background_on_hover: Color32::from_rgb(62, 162, 224),
        background_off: Color32::from_rgb(67, 72, 82),
        background_off_hover: Color32::from_rgb(79, 85, 96),
        ..Default::default()
    }
}

fn layout_editor(editor: &mut PropertyEditor, origin: Vec2, size: Vec2, gap: f32) {
    match editor {
        PropertyEditor::Text(editor) => editor.layout(origin, size),
        PropertyEditor::Number(editor) => editor.layout(origin, size),
        PropertyEditor::Boolean(editor) => {
            let preferred = editor.preferred_size();
            editor.layout(
                Vec2::new(origin.x + size.x - preferred.x, origin.y + 2.0),
                preferred,
            );
        }
        PropertyEditor::Vector2(editors) => {
            let width = ((size.x - gap) * 0.5).max(24.0);
            for (index, editor) in editors.iter_mut().enumerate() {
                editor.layout(
                    Vec2::new(origin.x + index as f32 * (width + gap), origin.y),
                    Vec2::new(width, size.y),
                );
            }
        }
        PropertyEditor::Vector3(editors) => {
            let width = ((size.x - gap * 2.0) / 3.0).max(24.0);
            for (index, editor) in editors.iter_mut().enumerate() {
                editor.layout(
                    Vec2::new(origin.x + index as f32 * (width + gap), origin.y),
                    Vec2::new(width, size.y),
                );
            }
        }
        PropertyEditor::Choice { bounds, .. } => {
            *bounds = Rect::from_min_max(origin, origin + size);
        }
        PropertyEditor::ReadOnly => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn update_row(
    row: &mut PropertyRow,
    category: usize,
    property: usize,
    focus: Option<EditorFocus>,
    focus_visible: bool,
    pointer: Option<super::PointerState>,
    text_edit: Option<TextEditState>,
    response: &mut InspectorResponse,
) {
    let key = row.property.key.clone();
    match &mut row.editor {
        PropertyEditor::Text(editor) => {
            let event = editor.update_interaction(EventState {
                pointer,
                focus: focus.is_some(),
                focus_visible: focus.is_some() && focus_visible,
                text_edit,
                ..Default::default()
            });
            if event.changed {
                let value = InspectorValue::Text(editor.text().to_owned());
                row.property.value = value.clone();
                response.events.push(InspectorEvent::ValueChanged {
                    key: key.clone(),
                    value,
                });
            }
            if event.submitted {
                response.events.push(InspectorEvent::Submitted { key });
            }
        }
        PropertyEditor::Number(editor) => {
            let event = editor.update_interaction(EventState {
                pointer,
                focus: focus.is_some(),
                focus_visible: focus.is_some() && focus_visible,
                text_edit,
                ..Default::default()
            });
            if !matches!(event, InputNumberEvent::None) {
                let value = InspectorValue::Number(editor.value());
                row.property.value = value.clone();
                response
                    .events
                    .push(InspectorEvent::ValueChanged { key, value });
            }
        }
        PropertyEditor::Boolean(editor) => {
            if let SwitchEvent::Toggled(value) = editor.update_interaction(EventState {
                pointer,
                focus: focus.is_some(),
                focus_visible: focus.is_some() && focus_visible,
                ..Default::default()
            }) {
                let value = InspectorValue::Boolean(value);
                row.property.value = value.clone();
                response
                    .events
                    .push(InspectorEvent::ValueChanged { key, value });
            }
        }
        PropertyEditor::Vector2(editors) => {
            let mut changed = false;
            for (component, editor) in editors.iter_mut().enumerate() {
                let active = focus.is_some_and(|focus| focus.component == component);
                changed |= !matches!(
                    editor.update_interaction(EventState {
                        pointer,
                        focus: active,
                        focus_visible: active && focus_visible,
                        text_edit: active.then(|| text_edit.clone()).flatten(),
                        ..Default::default()
                    }),
                    InputNumberEvent::None
                );
            }
            if changed {
                let value = InspectorValue::Vector2([editors[0].value(), editors[1].value()]);
                row.property.value = value.clone();
                response
                    .events
                    .push(InspectorEvent::ValueChanged { key, value });
            }
        }
        PropertyEditor::Vector3(editors) => {
            let mut changed = false;
            for (component, editor) in editors.iter_mut().enumerate() {
                let active = focus.is_some_and(|focus| focus.component == component);
                changed |= !matches!(
                    editor.update_interaction(EventState {
                        pointer,
                        focus: active,
                        focus_visible: active && focus_visible,
                        text_edit: active.then(|| text_edit.clone()).flatten(),
                        ..Default::default()
                    }),
                    InputNumberEvent::None
                );
            }
            if changed {
                let value = InspectorValue::Vector3([
                    editors[0].value(),
                    editors[1].value(),
                    editors[2].value(),
                ]);
                row.property.value = value.clone();
                response
                    .events
                    .push(InspectorEvent::ValueChanged { key, value });
            }
        }
        PropertyEditor::Choice {
            selected,
            options,
            bounds,
            hovered,
            pressed,
            dirty,
        } => {
            let inside = pointer.is_some_and(|pointer| rect_contains(*bounds, pointer.position));
            if *hovered != inside {
                *hovered = inside;
                *dirty = true;
            }
            if let Some(pointer) = pointer {
                if pointer.pressed && inside {
                    *pressed = true;
                    *dirty = true;
                }
                if pointer.released {
                    if *pressed && inside && !options.is_empty() {
                        *selected = (*selected + 1) % options.len();
                        let value = InspectorValue::Choice {
                            selected: *selected,
                            options: options.clone(),
                        };
                        row.property.value = value.clone();
                        *dirty = true;
                        response
                            .events
                            .push(InspectorEvent::ValueChanged { key, value });
                    }
                    *pressed = false;
                    *dirty = true;
                }
            }
        }
        PropertyEditor::ReadOnly => {
            let _ = (category, property);
        }
    }
}

fn render_editor(renderer: &mut Renderer<'_>, row: &PropertyRow, style: &InspectorStyle) {
    match &row.editor {
        PropertyEditor::Text(editor) => renderer.render_widget(editor),
        PropertyEditor::Number(editor) => renderer.render_widget(editor),
        PropertyEditor::Boolean(editor) => renderer.render_widget(editor),
        PropertyEditor::Vector2(editors) => {
            for editor in editors {
                renderer.render_widget(editor);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors {
                renderer.render_widget(editor);
            }
        }
        PropertyEditor::Choice {
            selected,
            options,
            bounds,
            hovered,
            ..
        } => {
            renderer.draw_rounded_rect(
                *bounds,
                CornerRadii::same(4.0),
                Some(if *hovered {
                    Color32::from_rgb(38, 43, 52)
                } else {
                    Color32::from_rgb(18, 20, 25)
                }),
                Some(StrokeStyle::new(style.border_color, 1.0)),
            );
            let value = options.get(*selected).map(String::as_str).unwrap_or("—");
            renderer.draw_text(
                bounds.min + Vec2::new(7.0, 7.0),
                value,
                style.value_color,
                10.5,
                Some(bounds.width() - 24.0),
            );
            renderer.draw_text(
                Vec2::new(bounds.max.x - 16.0, bounds.min.y + 7.0),
                "▾",
                style.muted_color,
                10.0,
                None,
            );
        }
        PropertyEditor::ReadOnly => {
            if let InspectorValue::ReadOnly(value) = &row.property.value {
                renderer.draw_text(
                    Vec2::new(style.label_width + row.bounds.min.x, row.bounds.min.y + 9.0),
                    value,
                    style.muted_color,
                    10.5,
                    Some(row.bounds.width() - style.label_width - style.padding.x),
                );
            }
        }
    }
}

fn editor_is_dirty(editor: &PropertyEditor) -> bool {
    match editor {
        PropertyEditor::Text(editor) => editor.is_dirty(),
        PropertyEditor::Number(editor) => editor.is_dirty(),
        PropertyEditor::Boolean(editor) => editor.is_dirty(),
        PropertyEditor::Vector2(editors) => editors.iter().any(Widget::is_dirty),
        PropertyEditor::Vector3(editors) => editors.iter().any(Widget::is_dirty),
        PropertyEditor::Choice { dirty, .. } => *dirty,
        PropertyEditor::ReadOnly => false,
    }
}

fn mark_editor_clean(editor: &mut PropertyEditor) {
    match editor {
        PropertyEditor::Text(editor) => editor.mark_clean(),
        PropertyEditor::Number(editor) => editor.mark_clean(),
        PropertyEditor::Boolean(editor) => editor.mark_clean(),
        PropertyEditor::Vector2(editors) => {
            for editor in editors {
                editor.mark_clean();
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors {
                editor.mark_clean();
            }
        }
        PropertyEditor::Choice { dirty, .. } => *dirty = false,
        PropertyEditor::ReadOnly => {}
    }
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::super::PointerState;
    use super::*;
    use crate::motion::MotionTheme;

    fn click(inspector: &mut Inspector, position: Vec2) -> InspectorResponse {
        inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        })
    }

    #[test]
    fn category_and_typed_editors_build_and_layout() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(vec![
            InspectorCategory::new("node", "节点")
                .with_property(InspectorProperty::new(
                    "node.title",
                    "标题",
                    InspectorValue::Text("Add".into()),
                ))
                .with_property(InspectorProperty::new(
                    "node.enabled",
                    "启用",
                    InspectorValue::Boolean(true),
                )),
        ]);
        inspector.layout(Vec2::ZERO, Vec2::new(288.0, 600.0));
        assert_eq!(inspector.categories_len(), 1);
        assert!(inspector.categories[0].rows[0].bounds.height() > 0.0);
    }

    #[test]
    fn theme_switch_preserves_editor_identity_value_and_focus() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(vec![InspectorCategory::new("node", "节点").with_property(
            InspectorProperty::new(
                "node.title",
                "标题",
                InspectorValue::Text("Original".into()),
            ),
        )]);
        let focus = EditorFocus {
            category: 0,
            property: 0,
            component: 0,
        };
        inspector.active_editor = Some(focus);
        let original_id = match &mut inspector.categories[0].rows[0].editor {
            PropertyEditor::Text(editor) => {
                editor.set_text("正在编辑");
                editor.id()
            }
            _ => unreachable!(),
        };

        inspector.apply_theme(&Theme::light());

        assert_eq!(inspector.active_editor, Some(focus));
        match &inspector.categories[0].rows[0].editor {
            PropertyEditor::Text(editor) => {
                assert_eq!(editor.id(), original_id);
                assert_eq!(editor.text(), "正在编辑");
                assert_eq!(editor.style().text_color, Theme::light().palette.text);
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn boolean_editor_emits_stable_property_key() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(vec![InspectorCategory::new("node", "节点").with_property(
            InspectorProperty::new("node.enabled", "启用", InspectorValue::Boolean(true)),
        )]);
        inspector.layout(Vec2::ZERO, Vec2::new(288.0, 600.0));
        let bounds = match &inspector.categories[0].rows[0].editor {
            PropertyEditor::Boolean(editor) => editor.bounds(),
            _ => panic!("expected boolean editor"),
        };
        let response = click(&mut inspector, bounds.min + bounds.size() * 0.5);
        assert!(response.events.iter().any(|event| matches!(
            event,
            InspectorEvent::ValueChanged {
                key,
                value: InspectorValue::Boolean(false)
            } if key == "node.enabled"
        )));
    }

    #[test]
    fn runtime_action_preserves_typed_property_value() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(vec![InspectorCategory::new("node", "节点").with_property(
            InspectorProperty::new("node.enabled", "启用", InspectorValue::Boolean(true)),
        )]);
        inspector.layout(Vec2::ZERO, Vec2::new(288.0, 600.0));
        let bounds = match &inspector.categories[0].rows[0].editor {
            PropertyEditor::Boolean(editor) => editor.bounds(),
            _ => panic!("expected boolean editor"),
        };
        let position = bounds.min + bounds.size() * 0.5;

        Widget::apply_event_state(
            &mut inspector,
            EventState {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        let output = Widget::apply_event_state(
            &mut inspector,
            EventState {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );

        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].kind, UiActionKind::ValueChanged);
        assert_eq!(
            output.actions[0].value,
            UiActionValue::Property {
                key: "node.enabled".to_owned(),
                value: UiPropertyValue::Boolean(false),
            }
        );
    }

    #[test]
    fn text_editor_accepts_text_edit_state() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(vec![InspectorCategory::new("node", "节点").with_property(
            InspectorProperty::new("node.title", "标题", InspectorValue::Text("Add".into())),
        )]);
        inspector.layout(Vec2::ZERO, Vec2::new(288.0, 600.0));
        let bounds = match &inspector.categories[0].rows[0].editor {
            PropertyEditor::Text(editor) => editor.bounds(),
            _ => panic!("expected text editor"),
        };
        inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position: bounds.max - Vec2::new(4.0, bounds.height() * 0.5),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        let response = inspector.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            text_edit: Some(TextEditState {
                insert: Some(" Node".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(response.events.iter().any(|event| matches!(
            event,
            InspectorEvent::ValueChanged {
                key,
                value: InspectorValue::Text(value)
            } if key == "node.title" && value == "Add Node"
        )));
    }
}
