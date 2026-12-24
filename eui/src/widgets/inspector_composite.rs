//! [`super::Inspector`] 使用的内部组合控件。

use crate::widgets::widget::OverlayWidget;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    Button, ButtonEvent, ButtonStyle, Checkbox, CheckboxEvent, InputNumber, InputNumberStyle,
    InspectorFilter, InspectorProperty, InspectorStyle, InspectorValue, SegmentId,
    SegmentedControl, SegmentedEvent, SegmentedStyle, Select, SelectStyle, Switch, SwitchStyle,
    TextInput, TextInputStyle, Typography, TypographyDecorations, TypographyStyle, TypographyTone,
    widget::{
        EventState, LayoutConstraints, SemanticsRole, UiEvent, UiEventKind, UiKey, Widget,
        WidgetId, WidgetInvalidation, WidgetSemantics,
    },
};
use crate::{
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 组合标题、搜索、筛选与锁定控件，并保留标题区的交互状态。
pub(super) struct InspectorHeader {
    id: WidgetId,
    title: Typography,
    subtitle: Typography,
    search: TextInput,
    filter: SegmentedControl,
    filter_ids: [SegmentId; 3],
    advanced: Checkbox,
    locked: Checkbox,
    bounds: Rect,
    style: InspectorStyle,
    search_focused: bool,
    dirty: bool,
    layout_dirty: bool,
}

/// 汇总标题区本次输入改变的筛选条件与锁定状态。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct HeaderUpdate {
    pub search_changed: bool,
    pub filter_changed: bool,
    pub advanced_changed: bool,
    pub locked_changed: bool,
}

impl HeaderUpdate {
    pub fn needs_rebuild(self) -> bool {
        self.search_changed || self.filter_changed || self.advanced_changed
    }
}

impl InspectorHeader {
    pub fn required_height(&self, width: f32) -> f32 {
        if width - self.style.padding.x * 2.0 < 270.0 {
            self.style.header_height + 34.0
        } else {
            self.style.header_height
        }
    }

    pub fn new(
        title: impl Into<String>,
        subtitle: impl Into<String>,
        style: InspectorStyle,
    ) -> Self {
        let title = Typography::text(title);
        let subtitle = Typography::text(subtitle);
        let mut search = TextInput::new();
        search.set_placeholder("搜索属性名称、说明或 key");
        let filter = SegmentedControl::new(["全部", "已修改", "收藏"]);
        let filter_ids = [
            filter.segments()[0].id,
            filter.segments()[1].id,
            filter.segments()[2].id,
        ];
        let mut header = Self {
            id: Uuid::new_v4(),
            title,
            subtitle,
            search,
            filter,
            filter_ids,
            advanced: Checkbox::new("高级"),
            locked: Checkbox::new("锁定"),
            bounds: zero_rect(),
            style,
            search_focused: false,
            dirty: true,
            layout_dirty: true,
        };
        header.apply_style(style, &Theme::default());
        header
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title.set_text(title);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_subtitle(&mut self, subtitle: impl Into<String>) {
        self.subtitle.set_text(subtitle);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn search_query(&self) -> &str {
        self.search.text()
    }

    pub fn set_search_query(&mut self, query: impl Into<String>) {
        self.search.set_text(query);
        self.dirty = true;
    }

    pub fn filter(&self) -> InspectorFilter {
        match self.filter.selected() {
            Some(id) if id == self.filter_ids[1] => InspectorFilter::Modified,
            Some(id) if id == self.filter_ids[2] => InspectorFilter::Favorites,
            _ => InspectorFilter::All,
        }
    }
    pub(super) fn filter_widget_id(&self) -> WidgetId {
        self.filter.id()
    }

    pub fn set_filter(&mut self, filter: InspectorFilter) {
        self.filter.set_selected(
            self.filter_ids[match filter {
                InspectorFilter::All => 0,
                InspectorFilter::Modified => 1,
                InspectorFilter::Favorites => 2,
            }],
        );
        self.dirty = true;
    }

    pub fn show_advanced(&self) -> bool {
        self.advanced.is_checked()
    }

    pub fn set_show_advanced(&mut self, show: bool) {
        self.advanced.set_checked(show);
        self.dirty = true;
    }

    pub fn locked(&self) -> bool {
        self.locked.is_checked()
    }

    pub fn set_locked(&mut self, locked: bool) {
        self.locked.set_checked(locked);
        self.dirty = true;
    }

    pub fn has_text_focus(&self) -> bool {
        self.search_focused
    }

    pub fn clear_focus(&mut self) {
        self.search_focused = false;
        let _ = self.search.update_interaction(EventState::default());
        self.dirty = true;
    }

    pub fn manual_update(&mut self, interaction: EventState) -> HeaderUpdate {
        let before_search = self.search.text().to_owned();
        let before_filter = self.filter();
        let before_advanced = self.advanced.is_checked();
        let before_locked = self.locked.is_checked();

        if let Some(pointer) = interaction.pointer
            && pointer.pressed
        {
            self.search_focused = contains(self.search.bounds(), pointer.position);
        }
        let search_event = self.search.update_interaction(EventState {
            focus: self.search_focused,
            focus_visible: self.search_focused && interaction.focus_visible,
            text_edit: self
                .search_focused
                .then(|| interaction.text_edit.clone())
                .flatten(),
            pointer: interaction.pointer,
            ..EventState::default()
        });
        self.search_focused |= search_event.focus_requested;
        if let SegmentedEvent::SelectionChanged { .. } =
            self.filter.update_interaction(EventState {
                pointer: interaction.pointer,
                focus_visible: interaction.focus_visible,
                ..EventState::default()
            })
        {
            self.dirty = true;
        }
        if let CheckboxEvent::Changed(_) = self.advanced.update_interaction(EventState {
            pointer: interaction.pointer,
            ..EventState::default()
        }) {
            self.dirty = true;
        }
        if let CheckboxEvent::Changed(_) = self.locked.update_interaction(EventState {
            pointer: interaction.pointer,
            ..EventState::default()
        }) {
            self.dirty = true;
        }

        HeaderUpdate {
            search_changed: before_search != self.search.text(),
            filter_changed: before_filter != self.filter(),
            advanced_changed: before_advanced != self.advanced.is_checked(),
            locked_changed: before_locked != self.locked.is_checked(),
        }
    }

    pub fn apply_style(&mut self, style: InspectorStyle, theme: &Theme) {
        self.style = style;
        *self.title.style_mut() =
            typography_style(style.title_color, style.title_font_size, style, theme);
        *self.subtitle.style_mut() =
            typography_style(style.muted_color, style.subtitle_font_size, style, theme);
        *self.search.style_mut() = search_style(style, theme);
        *self.filter.style_mut() = filter_style(style, theme);
        *self.advanced.style_mut() = compact_checkbox_style(style, theme);
        *self.locked.style_mut() = compact_checkbox_style(style, theme);
        self.layout_dirty = true;
        self.dirty = true;
    }
}

impl Widget for InspectorHeader {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let width = self.style.min_size.x;
        Vec2::new(width, self.required_height(width))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let width = constraints.constrain(self.preferred_size()).x;
        constraints.constrain(Vec2::new(width, self.required_height(width)))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(
            origin,
            origin + Vec2::new(max_size.x, self.required_height(max_size.x).min(max_size.y)),
        );
        let inner_x = origin.x + self.style.padding.x;
        let inner_width = (self.bounds.width() - self.style.padding.x * 2.0).max(0.0);
        self.title.layout(
            Vec2::new(inner_x, origin.y + 8.0),
            Vec2::new(inner_width, 22.0),
        );
        self.subtitle.layout(
            Vec2::new(inner_x, origin.y + 31.0),
            Vec2::new(inner_width, 18.0),
        );
        self.search.layout(
            Vec2::new(inner_x, origin.y + 53.0),
            Vec2::new(inner_width, 30.0),
        );
        let option_y = origin.y + 88.0;
        let checkbox_width = 52.0;
        let gap = 5.0;
        if inner_width < 270.0 {
            self.filter
                .layout(Vec2::new(inner_x, option_y), Vec2::new(inner_width, 28.0));
            self.advanced.layout(
                Vec2::new(inner_x, option_y + 31.0),
                Vec2::new(checkbox_width, 28.0),
            );
            self.locked.layout(
                Vec2::new(inner_x + checkbox_width + gap, option_y + 31.0),
                Vec2::new(checkbox_width, 28.0),
            );
        } else {
            let filter_width = (inner_width - checkbox_width * 2.0 - gap * 2.0).max(126.0);
            self.filter.layout(
                Vec2::new(inner_x, option_y),
                Vec2::new(filter_width.min(inner_width), 28.0),
            );
            let advanced_x = inner_x + filter_width + gap;
            self.advanced.layout(
                Vec2::new(advanced_x, option_y),
                Vec2::new(checkbox_width, 28.0),
            );
            self.locked.layout(
                Vec2::new(advanced_x + checkbox_width + gap, option_y),
                Vec2::new(checkbox_width, 28.0),
            );
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            self.bounds,
            Some(self.style.header_background),
            Some(StrokeStyle::new(self.style.border_color, 1.0)),
        );
        renderer.render_widget(&self.title);
        renderer.render_widget(&self.subtitle);
        renderer.render_widget(&self.search);
        renderer.render_widget(&self.filter);
        renderer.render_widget(&self.advanced);
        renderer.render_widget(&self.locked);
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
        self.title.mark_clean();
        self.subtitle.mark_clean();
        self.search.mark_clean();
        self.filter.mark_clean();
        self.advanced.mark_clean();
        self.locked.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.title);
        visitor(&self.subtitle);
        visitor(&self.search);
        visitor(&self.filter);
        visitor(&self.advanced);
        visitor(&self.locked);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.title);
        visitor(&mut self.subtitle);
        visitor(&mut self.search);
        visitor(&mut self.filter);
        visitor(&mut self.advanced);
        visitor(&mut self.locked);
    }

    fn apply_theme(&mut self, _theme: &Theme) {}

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
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for InspectorHeader {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.measure(input.constraints);
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for InspectorHeader {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Details filters")
    }
}

/// 向 Inspector 汇报属性行的候选值、显式提交和收藏变化。
#[derive(Clone, Debug, Default)]
pub(super) struct RowUpdate {
    pub value: Option<InspectorValue>,
    pub submitted: bool,
    pub favorite_changed: bool,
    pub layout_changed: bool,
}

/// 按属性值类型持有标准编辑控件或只读文本。
enum PropertyEditor {
    Text(Box<TextInput>),
    Number(Box<InputNumber>),
    Boolean(Box<Switch>),
    Vector2(Box<[InputNumber; 2]>),
    Vector3(Box<[InputNumber; 3]>),
    Choice(Box<Select>),
    ReadOnly(Box<Typography>),
}

/// 持有一行属性投影及其标签、编辑器、收藏和重置操作。
pub(super) struct InspectorPropertyRow {
    id: WidgetId,
    property: InspectorProperty,
    label: Typography,
    description: Option<Typography>,
    editor: PropertyEditor,
    favorite_button: Button,
    reset_button: Button,
    bounds: Rect,
    style: InspectorStyle,
    focused_component: Option<usize>,
    dirty: bool,
    layout_dirty: bool,
}

impl InspectorPropertyRow {
    pub fn new(property: InspectorProperty, style: InspectorStyle, theme: &Theme) -> Self {
        let label = Typography::text(property.label.clone());
        let description = property.description.as_ref().map(|description| {
            let mut text = Typography::text(description.clone());
            text.set_tone(TypographyTone::Secondary);
            text
        });
        let editor = editor_for(&property, style, theme);
        let favorite_button = Button::new(if property.favorite { "★" } else { "☆" });
        let reset_button = Button::new("↺");
        let mut row = Self {
            id: Uuid::new_v4(),
            property,
            label,
            description,
            editor,
            favorite_button,
            reset_button,
            bounds: zero_rect(),
            style,
            focused_component: None,
            dirty: true,
            layout_dirty: true,
        };
        row.apply_style(style, theme);
        row.refresh_actions();
        row
    }

    pub fn key(&self) -> &str {
        &self.property.key
    }

    pub fn current_value(&self) -> InspectorValue {
        editor_value(&self.editor)
    }

    /// 同步属性投影和对应标准编辑器，不将程序赋值冒充用户输入。
    pub fn set_value(&mut self, value: InspectorValue) -> bool {
        let layout_changed = set_editor_value(&mut self.editor, &value);
        self.property.value = value;
        self.refresh_actions();
        self.dirty = true;
        self.layout_dirty |= layout_changed;
        layout_changed
    }

    pub fn set_favorite(&mut self, favorite: bool) {
        self.property.favorite = favorite;
        self.favorite_button
            .set_label(if favorite { "★" } else { "☆" });
        self.dirty = true;
    }

    pub fn favorite(&self) -> bool {
        self.property.favorite
    }

    pub fn has_text_focus(&self) -> bool {
        self.focused_component.is_some()
            && matches!(
                self.editor,
                PropertyEditor::Text(_)
                    | PropertyEditor::Number(_)
                    | PropertyEditor::Vector2(_)
                    | PropertyEditor::Vector3(_)
            )
    }

    /// 结束当前编辑器焦点并返回可能产生的最终属性值与提交回执。
    pub fn clear_focus(&mut self) -> RowUpdate {
        self.focused_component = None;
        let before = self.current_value();
        update_editor_manual(&mut self.editor, EventState::default(), None);
        let after = self.current_value();
        RowUpdate {
            value: (before != after).then_some(after),
            ..RowUpdate::default()
        }
    }

    pub fn editor_component_at(&self, position: Vec2) -> Option<usize> {
        editor_component_at(&self.editor, position)
    }

    pub fn manual_update(&mut self, interaction: EventState, focused: bool) -> RowUpdate {
        if let Some(pointer) = interaction.pointer
            && pointer.pressed
        {
            self.focused_component = self.editor_component_at(pointer.position);
        } else if !focused {
            self.focused_component = None;
        }
        let before = self.current_value();
        let editor_event = update_editor_manual(
            &mut self.editor,
            EventState {
                focus: self.focused_component.is_some(),
                focus_visible: self.focused_component.is_some() && interaction.focus_visible,
                pointer: interaction.pointer,
                text_edit: self
                    .focused_component
                    .is_some()
                    .then(|| interaction.text_edit.clone())
                    .flatten(),
                activate: interaction.activate,
            },
            self.focused_component,
        );
        let favorite = self.favorite_button.update_interaction(EventState {
            pointer: interaction.pointer,
            ..EventState::default()
        });
        let reset = self.reset_button.update_interaction(EventState {
            pointer: interaction.pointer,
            ..EventState::default()
        });
        let mut update = RowUpdate {
            value: (before != self.current_value()).then(|| self.current_value()),
            submitted: editor_event.submitted,
            ..RowUpdate::default()
        };
        if favorite == ButtonEvent::Clicked {
            self.set_favorite(!self.favorite());
            update.favorite_changed = true;
        }
        if reset == ButtonEvent::Clicked
            && let Some(default) = self.property.default_value.clone()
            && default != self.current_value()
        {
            update.layout_changed = self.set_value(default.clone());
            update.value = Some(default);
        }
        self.refresh_actions();
        update
    }

    /// 从已路由的目标子控件同步候选值与提交，避免重复分发输入。
    pub fn sync_after_routed_event(&mut self, target: WidgetId, event: &UiEvent) -> RowUpdate {
        let mut update = RowUpdate::default();
        if target == self.favorite_button.id() && is_primary_release(event) {
            self.set_favorite(!self.favorite());
            update.favorite_changed = true;
        }
        if target == self.reset_button.id()
            && is_primary_release(event)
            && let Some(default) = self.property.default_value.clone()
            && default != self.current_value()
        {
            update.layout_changed = self.set_value(default.clone());
            update.value = Some(default);
        }
        let current = self.current_value();
        if current != self.property.value {
            self.property.value = current.clone();
            update.value = Some(current);
        }
        update.submitted = self.owns_editor(target)
            && matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Enter);
        self.refresh_actions();
        update
    }

    pub fn owns_editor(&self, id: WidgetId) -> bool {
        editor_ids(&self.editor).contains(&id)
    }

    #[cfg(test)]
    pub fn editor_bounds(&self) -> Vec<Rect> {
        editor_rects(&self.editor)
    }

    #[cfg(test)]
    pub fn reset_button_bounds(&self) -> Rect {
        self.reset_button.bounds()
    }

    pub fn render_overlay_content(&self, renderer: &mut Renderer) {
        if let PropertyEditor::Choice(select) = &self.editor {
            select.render_overlay(renderer);
        }
    }

    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if let PropertyEditor::Choice(select) = &mut self.editor {
            select.set_available_bounds(bounds);
        }
    }

    /// 关闭属性编辑器的临时弹层，不替换属性投影。
    pub fn dismiss_transient(&mut self) {
        self.focused_component = None;
        if let PropertyEditor::Choice(select) = &mut self.editor {
            select.set_open(false);
        }
        self.dirty = true;
    }

    pub fn apply_style(&mut self, style: InspectorStyle, theme: &Theme) {
        self.style = style;
        *self.label.style_mut() =
            typography_style(style.label_color, style.label_font_size, style, theme);
        if let Some(description) = &mut self.description {
            *description.style_mut() =
                typography_style(style.muted_color, style.description_font_size, style, theme);
        }
        apply_editor_style(&mut self.editor, &self.property, style, theme);
        *self.favorite_button.style_mut() = action_button_style(style, theme);
        *self.reset_button.style_mut() = action_button_style(style, theme);
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn refresh_actions(&mut self) {
        self.favorite_button
            .set_label(if self.property.favorite { "★" } else { "☆" });
        self.reset_button.set_enabled(
            self.property.enabled
                && self.property.default_value.is_some()
                && self.property.is_modified(),
        );
    }
}

impl Widget for InspectorPropertyRow {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.style.min_size.x,
            self.style.row_height
                + if self.description.is_some() {
                    self.style.description_height
                } else {
                    0.0
                },
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let height = preferred.y.min(max_size.y.max(preferred.y));
        self.bounds = Rect::from_min_max(origin, origin + Vec2::new(max_size.x, height));
        let label_width = self.style.label_width.min(max_size.x * 0.48);
        let action_width = self.style.action_button_size.x;
        let actions_width = action_width * 2.0 + self.style.vector_gap;
        let editor_x = origin.x + label_width;
        let editor_width =
            (max_size.x - label_width - actions_width - self.style.padding.x).max(40.0);
        self.label.layout(
            origin + Vec2::new(self.style.padding.x, 7.0),
            Vec2::new((label_width - self.style.padding.x * 2.0).max(0.0), 20.0),
        );
        if let Some(description) = &mut self.description {
            description.layout(
                origin + Vec2::new(self.style.padding.x, 26.0),
                Vec2::new(
                    (label_width - self.style.padding.x * 2.0).max(0.0),
                    self.style.description_height,
                ),
            );
        }
        layout_editor(
            &mut self.editor,
            Vec2::new(editor_x, origin.y + self.style.editor_margin_y),
            Vec2::new(
                editor_width,
                (self.style.row_height - self.style.editor_margin_y * 2.0).max(0.0),
            ),
            self.style.vector_gap,
        );
        let action_y = origin.y + self.style.editor_margin_y;
        let favorite_x = self.bounds.max.x - actions_width;
        self.favorite_button.layout(
            Vec2::new(favorite_x, action_y),
            self.style.action_button_size,
        );
        self.reset_button.layout(
            Vec2::new(favorite_x + action_width + self.style.vector_gap, action_y),
            self.style.action_button_size,
        );
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(
            self.bounds,
            Some(self.style.row_background),
            Some(StrokeStyle::new(self.style.row_separator, 1.0)),
        );
        renderer.render_widget(&self.label);
        if let Some(description) = &self.description {
            renderer.render_widget(description);
        }
        render_editor(renderer, &self.editor);
        renderer.render_widget(&self.favorite_button);
        renderer.render_widget(&self.reset_button);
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
        self.label.mark_clean();
        if let Some(description) = &mut self.description {
            description.mark_clean();
        }
        mark_editor_clean(&mut self.editor);
        self.favorite_button.mark_clean();
        self.reset_button.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.label);
        if let Some(description) = &self.description {
            visitor(description);
        }
        visit_editor(&self.editor, visitor);
        visitor(&self.favorite_button);
        visitor(&self.reset_button);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.label);
        if let Some(description) = &mut self.description {
            visitor(description);
        }
        visit_editor_mut(&mut self.editor, visitor);
        visitor(&mut self.favorite_button);
        visitor(&mut self.reset_button);
    }

    fn apply_theme(&mut self, _theme: &Theme) {}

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
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for InspectorPropertyRow {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for InspectorPropertyRow {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label(self.property.label.clone())
    }
}

/// 补充记录子编辑器的显式提交，供属性行统一转换为回执。
#[derive(Clone, Copy, Debug, Default)]
struct EditorManualEvent {
    submitted: bool,
}

fn editor_for(
    property: &InspectorProperty,
    style: InspectorStyle,
    theme: &Theme,
) -> PropertyEditor {
    match &property.value {
        InspectorValue::Text(value) => {
            let mut editor = TextInput::with_style(text_style(style, theme));
            editor.set_text(value);
            editor.set_enabled(property.enabled);
            PropertyEditor::Text(Box::new(editor))
        }
        InspectorValue::Number(value) => {
            PropertyEditor::Number(Box::new(number_editor(*value, property, style, theme)))
        }
        InspectorValue::Boolean(value) => {
            let mut editor = Switch::with_style(switch_style(style, theme));
            editor.set_checked(*value);
            editor.set_enabled(property.enabled);
            PropertyEditor::Boolean(Box::new(editor))
        }
        InspectorValue::Vector2(values) => PropertyEditor::Vector2(Box::new([
            number_editor(values[0], property, style, theme),
            number_editor(values[1], property, style, theme),
        ])),
        InspectorValue::Vector3(values) => PropertyEditor::Vector3(Box::new([
            number_editor(values[0], property, style, theme),
            number_editor(values[1], property, style, theme),
            number_editor(values[2], property, style, theme),
        ])),
        InspectorValue::Choice { selected, options } => {
            let mut editor = Select::new(options.clone());
            *editor.style_mut() = select_style(style, theme);
            editor.set_selected(Some(*selected));
            editor.set_enabled(property.enabled);
            PropertyEditor::Choice(Box::new(editor))
        }
        InspectorValue::ReadOnly(value) => {
            let mut editor = Typography::text(value.clone());
            editor.set_tone(TypographyTone::Secondary);
            editor.set_decorations(TypographyDecorations {
                code: true,
                ..TypographyDecorations::default()
            });
            PropertyEditor::ReadOnly(Box::new(editor))
        }
    }
}

fn apply_editor_style(
    editor: &mut PropertyEditor,
    property: &InspectorProperty,
    style: InspectorStyle,
    theme: &Theme,
) {
    match editor {
        PropertyEditor::Text(editor) => *editor.style_mut() = text_style(style, theme),
        PropertyEditor::Number(editor) => *editor.style_mut() = number_style(style, theme),
        PropertyEditor::Boolean(editor) => *editor.style_mut() = switch_style(style, theme),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter_mut() {
                *editor.style_mut() = number_style(style, theme);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter_mut() {
                *editor.style_mut() = number_style(style, theme);
            }
        }
        PropertyEditor::Choice(editor) => *editor.style_mut() = select_style(style, theme),
        PropertyEditor::ReadOnly(editor) => {
            *editor.style_mut() =
                typography_style(style.muted_color, style.value_font_size, style, theme);
        }
    }
    set_editor_enabled(editor, property.enabled);
}

fn set_editor_enabled(editor: &mut PropertyEditor, enabled: bool) {
    match editor {
        PropertyEditor::Text(editor) => editor.set_enabled(enabled),
        PropertyEditor::Number(editor) => editor.set_enabled(enabled),
        PropertyEditor::Boolean(editor) => editor.set_enabled(enabled),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter_mut() {
                editor.set_enabled(enabled);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter_mut() {
                editor.set_enabled(enabled);
            }
        }
        PropertyEditor::Choice(editor) => editor.set_enabled(enabled),
        PropertyEditor::ReadOnly(editor) => editor.set_disabled(!enabled),
    }
}

fn editor_value(editor: &PropertyEditor) -> InspectorValue {
    match editor {
        PropertyEditor::Text(editor) => InspectorValue::Text(editor.text().to_owned()),
        PropertyEditor::Number(editor) => InspectorValue::Number(editor.value()),
        PropertyEditor::Boolean(editor) => InspectorValue::Boolean(editor.checked()),
        PropertyEditor::Vector2(editors) => {
            InspectorValue::Vector2([editors[0].value(), editors[1].value()])
        }
        PropertyEditor::Vector3(editors) => {
            InspectorValue::Vector3([editors[0].value(), editors[1].value(), editors[2].value()])
        }
        PropertyEditor::Choice(editor) => InspectorValue::Choice {
            selected: editor.selected().unwrap_or(0),
            options: editor
                .options()
                .iter()
                .map(|option| option.label().to_owned())
                .collect(),
        },
        PropertyEditor::ReadOnly(editor) => {
            InspectorValue::ReadOnly(editor.text_content().to_owned())
        }
    }
}

fn set_editor_value(editor: &mut PropertyEditor, value: &InspectorValue) -> bool {
    match (editor, value) {
        (PropertyEditor::Text(editor), InspectorValue::Text(value)) => editor.set_text(value),
        (PropertyEditor::Number(editor), InspectorValue::Number(value)) => editor.set_value(*value),
        (PropertyEditor::Boolean(editor), InspectorValue::Boolean(value)) => {
            editor.set_checked(*value);
        }
        (PropertyEditor::Vector2(editors), InspectorValue::Vector2(values)) => {
            editors[0].set_value(values[0]);
            editors[1].set_value(values[1]);
        }
        (PropertyEditor::Vector3(editors), InspectorValue::Vector3(values)) => {
            for (editor, value) in editors.iter_mut().zip(values) {
                editor.set_value(*value);
            }
        }
        (PropertyEditor::Choice(editor), InspectorValue::Choice { selected, options }) => {
            let layout_changed = !editor
                .options()
                .iter()
                .map(|item| item.label())
                .eq(options.iter().map(String::as_str));
            if layout_changed {
                // Positional selection is Inspector's public value, while Select's option IDs
                // follow the labels rather than retargeting an old semantic action by index.
                editor.set_options(options.clone());
            }
            editor.set_selected(Some(*selected));
            return layout_changed;
        }
        (PropertyEditor::ReadOnly(editor), InspectorValue::ReadOnly(value)) => {
            editor.set_text(value);
        }
        _ => unreachable!("Inspector only applies values of the mounted editor's type"),
    }
    false
}

fn update_editor_manual(
    editor: &mut PropertyEditor,
    interaction: EventState,
    component: Option<usize>,
) -> EditorManualEvent {
    let mut submitted = false;
    match editor {
        PropertyEditor::Text(editor) => {
            submitted = editor.update_interaction(interaction).submitted;
        }
        PropertyEditor::Number(editor) => {
            let _ = editor.update_interaction(interaction);
        }
        PropertyEditor::Boolean(editor) => {
            let _ = editor.update_interaction(interaction);
        }
        PropertyEditor::Vector2(editors) => {
            for (index, editor) in editors.iter_mut().enumerate() {
                let active = component == Some(index);
                let _ = editor.update_interaction(EventState {
                    focus: active,
                    focus_visible: active && interaction.focus_visible,
                    pointer: interaction.pointer,
                    text_edit: active.then(|| interaction.text_edit.clone()).flatten(),
                    ..EventState::default()
                });
            }
        }
        PropertyEditor::Vector3(editors) => {
            for (index, editor) in editors.iter_mut().enumerate() {
                let active = component == Some(index);
                let _ = editor.update_interaction(EventState {
                    focus: active,
                    focus_visible: active && interaction.focus_visible,
                    pointer: interaction.pointer,
                    text_edit: active.then(|| interaction.text_edit.clone()).flatten(),
                    ..EventState::default()
                });
            }
        }
        PropertyEditor::Choice(editor) => {
            let _ = editor.update_interaction(interaction);
        }
        PropertyEditor::ReadOnly(_) => {}
    }
    EditorManualEvent { submitted }
}

fn editor_component_at(editor: &PropertyEditor, position: Vec2) -> Option<usize> {
    match editor {
        PropertyEditor::Text(editor) if contains(editor.bounds(), position) => Some(0),
        PropertyEditor::Number(editor) if contains(editor.bounds(), position) => Some(0),
        PropertyEditor::Boolean(editor) if contains(editor.bounds(), position) => Some(0),
        PropertyEditor::Vector2(editors) => editors
            .iter()
            .position(|editor| contains(editor.bounds(), position)),
        PropertyEditor::Vector3(editors) => editors
            .iter()
            .position(|editor| contains(editor.bounds(), position)),
        PropertyEditor::Choice(editor) if contains(editor.bounds(), position) => Some(0),
        _ => None,
    }
}

fn editor_ids(editor: &PropertyEditor) -> Vec<WidgetId> {
    match editor {
        PropertyEditor::Text(editor) => vec![editor.id()],
        PropertyEditor::Number(editor) => vec![editor.id()],
        PropertyEditor::Boolean(editor) => vec![editor.id()],
        PropertyEditor::Vector2(editors) => editors.iter().map(Widget::id).collect(),
        PropertyEditor::Vector3(editors) => editors.iter().map(Widget::id).collect(),
        PropertyEditor::Choice(editor) => vec![editor.id()],
        PropertyEditor::ReadOnly(editor) => vec![editor.id()],
    }
}

#[cfg(test)]
fn editor_rects(editor: &PropertyEditor) -> Vec<Rect> {
    match editor {
        PropertyEditor::Text(editor) => vec![editor.bounds()],
        PropertyEditor::Number(editor) => vec![editor.bounds()],
        PropertyEditor::Boolean(editor) => vec![editor.bounds()],
        PropertyEditor::Vector2(editors) => editors.iter().map(Widget::bounds).collect(),
        PropertyEditor::Vector3(editors) => editors.iter().map(Widget::bounds).collect(),
        PropertyEditor::Choice(editor) => vec![editor.bounds()],
        PropertyEditor::ReadOnly(editor) => vec![editor.bounds()],
    }
}

fn layout_editor(editor: &mut PropertyEditor, origin: Vec2, size: Vec2, gap: f32) {
    match editor {
        PropertyEditor::Text(editor) => editor.layout(origin, size),
        PropertyEditor::Number(editor) => editor.layout(origin, size),
        PropertyEditor::Boolean(editor) => {
            let preferred = editor.preferred_size();
            editor.layout(
                Vec2::new(origin.x + (size.x - preferred.x).max(0.0), origin.y + 2.0),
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
        PropertyEditor::Choice(editor) => editor.layout(origin, size),
        PropertyEditor::ReadOnly(editor) => editor.layout(origin, size),
    }
}

fn render_editor(renderer: &mut Renderer<'_>, editor: &PropertyEditor) {
    match editor {
        PropertyEditor::Text(editor) => renderer.render_widget(editor.as_ref()),
        PropertyEditor::Number(editor) => renderer.render_widget(editor.as_ref()),
        PropertyEditor::Boolean(editor) => renderer.render_widget(editor.as_ref()),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter() {
                renderer.render_widget(editor);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter() {
                renderer.render_widget(editor);
            }
        }
        PropertyEditor::Choice(editor) => renderer.render_widget(editor.as_ref()),
        PropertyEditor::ReadOnly(editor) => renderer.render_widget(editor.as_ref()),
    }
}

fn mark_editor_clean(editor: &mut PropertyEditor) {
    match editor {
        PropertyEditor::Text(editor) => editor.mark_clean(),
        PropertyEditor::Number(editor) => editor.mark_clean(),
        PropertyEditor::Boolean(editor) => editor.mark_clean(),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter_mut() {
                editor.mark_clean();
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter_mut() {
                editor.mark_clean();
            }
        }
        PropertyEditor::Choice(editor) => editor.mark_clean(),
        PropertyEditor::ReadOnly(editor) => editor.mark_clean(),
    }
}

fn visit_editor(editor: &PropertyEditor, visitor: &mut dyn FnMut(&dyn Widget)) {
    match editor {
        PropertyEditor::Text(editor) => visitor(editor.as_ref()),
        PropertyEditor::Number(editor) => visitor(editor.as_ref()),
        PropertyEditor::Boolean(editor) => visitor(editor.as_ref()),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter() {
                visitor(editor);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter() {
                visitor(editor);
            }
        }
        PropertyEditor::Choice(editor) => visitor(editor.as_ref()),
        PropertyEditor::ReadOnly(editor) => visitor(editor.as_ref()),
    }
}

fn visit_editor_mut(editor: &mut PropertyEditor, visitor: &mut dyn FnMut(&mut dyn Widget)) {
    match editor {
        PropertyEditor::Text(editor) => visitor(editor.as_mut()),
        PropertyEditor::Number(editor) => visitor(editor.as_mut()),
        PropertyEditor::Boolean(editor) => visitor(editor.as_mut()),
        PropertyEditor::Vector2(editors) => {
            for editor in editors.iter_mut() {
                visitor(editor);
            }
        }
        PropertyEditor::Vector3(editors) => {
            for editor in editors.iter_mut() {
                visitor(editor);
            }
        }
        PropertyEditor::Choice(editor) => visitor(editor.as_mut()),
        PropertyEditor::ReadOnly(editor) => visitor(editor.as_mut()),
    }
}

fn number_editor(
    value: f64,
    property: &InspectorProperty,
    style: InspectorStyle,
    theme: &Theme,
) -> InputNumber {
    let mut editor = InputNumber::with_style(number_style(style, theme));
    editor.set_bounds(property.min, property.max);
    editor.set_step(property.step);
    editor.set_value(value);
    editor.set_enabled(property.enabled);
    editor
}

fn typography_style(
    color: Color32,
    font_size: f32,
    style: InspectorStyle,
    theme: &Theme,
) -> TypographyStyle {
    let mut target = TypographyStyle::from_theme(
        theme,
        super::TypographyVariant::Text,
        TypographyTone::Default,
    );
    target.color = color;
    target.font_size = font_size;
    target.line_height = 1.35;
    target.margin_top = 0.0;
    target.margin_bottom = 0.0;
    target.inline_padding = Vec2::ZERO;
    target.corner_radii = CornerRadii::same(style.control_corner_radius);
    target
}

fn search_style(style: InspectorStyle, theme: &Theme) -> TextInputStyle {
    let mut target = TextInputStyle::from_theme(theme);
    target.min_size = Vec2::new(120.0, 30.0);
    target.font_size = style.value_font_size;
    target.padding = Vec2::new(8.0, 4.0);
    target.background = style.empty_background;
    target.background_hover = style.row_background;
    target.background_focus = style.empty_background;
    target.border_color = style.border_color;
    target.border_focus = style.accent_color;
    target.text_color = style.value_color;
    target.placeholder_color = style.muted_color;
    target.corner_radii = CornerRadii::same(style.control_corner_radius);
    target
}

fn text_style(style: InspectorStyle, theme: &Theme) -> TextInputStyle {
    let mut target = search_style(style, theme);
    target.min_size = Vec2::new(80.0, style.row_height - style.editor_margin_y * 2.0);
    target
}

fn number_style(style: InspectorStyle, theme: &Theme) -> InputNumberStyle {
    let mut target = InputNumberStyle::from_theme(theme);
    target.size = Vec2::new(80.0, style.row_height - style.editor_margin_y * 2.0);
    target.font_size = style.value_font_size;
    target.padding = Vec2::new(6.0, 3.0);
    target.background_color = style.empty_background;
    target.background_hover = style.row_background;
    target.background_focus = style.empty_background;
    target.background_read_only = style.row_background;
    target.background_disabled = style.background;
    target.text_color = style.value_color;
    target.text_read_only = style.muted_color;
    target.text_disabled = style.muted_color;
    target.border_color = style.border_color;
    target.focused_border_color = style.accent_color;
    target.focus_ring_color = style.accent_color;
    target.corner_radii = CornerRadii::same(style.control_corner_radius);
    target.spinner_width = 18.0;
    target
}

fn switch_style(style: InspectorStyle, theme: &Theme) -> SwitchStyle {
    let mut target = SwitchStyle::from_theme(theme);
    target.size = Vec2::new(38.0, 20.0);
    target.corner_radii = CornerRadii::same(10.0);
    target.knob_size = 14.0;
    target.knob_margin = 3.0;
    target.background_on = style.accent_color;
    target
}

fn select_style(style: InspectorStyle, theme: &Theme) -> SelectStyle {
    let mut target = SelectStyle::from_theme(theme);
    target.size = Vec2::new(100.0, style.row_height - style.editor_margin_y * 2.0);
    target.font_size = style.value_font_size;
    target.background = style.empty_background;
    target.disabled_background = style.background;
    target.border = style.border_color;
    target.focus_border = style.accent_color;
    target.text_color = style.value_color;
    target.placeholder_color = style.muted_color;
    target.disabled_text_color = style.muted_color;
    target.popup_background = style.row_background;
    target.popup_border = style.border_color;
    target.accent_color = style.accent_color;
    target.corner_radii = CornerRadii::same(style.control_corner_radius);
    target
}

fn filter_style(style: InspectorStyle, theme: &Theme) -> SegmentedStyle {
    let mut target = SegmentedStyle::from_theme(theme);
    target.min_segment_size = Vec2::new(42.0, 26.0);
    target.min_size = Vec2::new(126.0, 28.0);
    // 实际 Slot 为 126×28；使用紧凑内边距，使 SegmentedControl
    // 遵守尺寸约束时三个中文标签仍可读。
    target.segment_padding = Vec2::new(2.0, 0.0);
    target.font_size = style.subtitle_font_size;
    // 筛选器使用 Segmented 的轨道令牌；empty_background
    // 只属于 Inspector 的其他字段和空白区域。
    target.border_color = Some(style.border_color);
    target.focus_ring_color = style.accent_color;
    target
}

fn compact_checkbox_style(style: InspectorStyle, theme: &Theme) -> super::CheckboxStyle {
    let mut target = super::CheckboxStyle::from_theme(theme);
    target.min_size = Vec2::new(48.0, 28.0);
    target.box_size = Vec2::new(14.0, 14.0);
    target.font_size = style.subtitle_font_size;
    target.padding = Vec2::new(2.0, 2.0);
    target.spacing = 4.0;
    target
}

fn action_button_style(style: InspectorStyle, theme: &Theme) -> ButtonStyle {
    let mut target = ButtonStyle::from_theme(theme);
    target.min_size = style.action_button_size;
    target.padding = Vec2::ZERO;
    target.font_size = 13.0;
    target.corner_radii = CornerRadii::same(style.control_corner_radius);
    target.normal.background = Color32::transparent();
    target.normal.border_color = None;
    target.normal.text_color = style.muted_color;
    target.hover.background = style.empty_background;
    target.hover.text_color = style.value_color;
    target.focus.background = style.empty_background;
    target.focus.text_color = style.value_color;
    target.pressed.background = style.category_background;
    target.disabled.background = Color32::transparent();
    target.disabled.border_color = None;
    target.disabled.text_color = multiply_alpha(style.muted_color, 0.35);
    target
}

fn multiply_alpha(color: Color32, alpha: f32) -> Color32 {
    let [red, green, blue, source_alpha] = color.to_rgba();
    Color32::from_rgba_unmultiplied(
        red,
        green,
        blue,
        (f32::from(source_alpha) * alpha.clamp(0.0, 1.0)).round() as u8,
    )
}

fn is_primary_release(event: &UiEvent) -> bool {
    matches!(
        &event.kind,
        UiEventKind::Pointer(pointer)
            if pointer.kind == super::PointerEventKind::Up
                && pointer.button == super::PointerButton::Primary
    )
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod segmented_filter_compatibility_tests {
    use super::*;
    #[test]
    fn compact_filter_keeps_all_chinese_labels_in_real_header_and_legacy_selection() {
        let mut header = InspectorHeader::new("Details", "Node", InspectorStyle::default());
        header.layout(Vec2::ZERO, Vec2::new(248., 200.));
        assert_eq!(header.filter.style().min_segment_size, Vec2::new(42., 26.));
        assert!(header.filter.bounds().height() <= 28.);
        for (id, label) in header
            .filter_ids
            .into_iter()
            .zip(["全部", "已修改", "收藏"])
        {
            assert_eq!(header.filter.display_label(id), Some(label));
        }
        let rect = header.filter.segment_bounds(header.filter_ids[1]).unwrap();
        let p = (rect.min + rect.max) * 0.5;
        for released in [false, true] {
            let update = header.manual_update(EventState {
                pointer: Some(super::super::PointerState {
                    position: p,
                    pressed: !released,
                    released,
                }),
                ..Default::default()
            });
            assert_eq!(update.filter_changed, released);
        }
        assert_eq!(header.filter(), InspectorFilter::Modified);
        assert_eq!(header.filter.selected(), Some(header.filter_ids[1]));
    }

    #[test]
    fn light_filter_uses_segmented_track_background() {
        let theme = Theme::light();
        let style = InspectorStyle::from_theme(&theme);
        assert_eq!(
            filter_style(style, &theme).background,
            crate::style::color_from_srgb(245, 245, 245)
        );
    }
}
