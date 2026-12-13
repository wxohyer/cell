//! A read-only, source-driven inspection surface for live and captured values.

use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
};

use eui::{
    BoundedSemanticsWidget, Button, ButtonSize, Checkbox, Label, LayoutSupport, Renderer,
    SemanticsRole, TextInput, TextInputSize, TreeGrid, TreeGridColumn, TreeGridRow, UiAction,
    UiActionKind, UiActionValue, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
    WidgetSemantics,
};
use math::{Rect, Vec2};

mod model;
#[cfg(test)]
mod tests;

use model::{Comparison, MAX_READS, PAGE_SIZE, Rows};
pub use model::{
    VariableInspectorAction, VariableInspectorChildren, VariableInspectorContext,
    VariableInspectorContextKind, VariableInspectorModelError, VariableInspectorPage,
    VariableInspectorReadError, VariableInspectorRequest, VariableInspectorRow,
    VariableInspectorValue,
};
pub use uuid::Uuid;

/// Composes native controls with a virtual tree grid. Feed its child actions to
/// [Self::handle_action] and return authorized source results using [Self::apply_page].
pub struct VariableInspector {
    id: WidgetId,
    bounds: Rect,
    status: Label,
    search: TextInput,
    changed_only: Checkbox,
    grid: TreeGrid,
    details: Label,
    previous_button: Button,
    load_more: Button,
    context: Option<VariableInspectorContext>,
    retained: bool,
    error: Option<VariableInspectorReadError>,
    rows: Rows,
    expanded: HashMap<Uuid, bool>,
    previous: HashMap<Uuid, Comparison>,
    revealed_previous: Option<Uuid>,
    pending: HashMap<Uuid, VariableInspectorRequest>,
    read_errors: HashMap<Uuid, VariableInspectorReadError>,
    query: String,
    filter_changed: bool,
}

impl Default for VariableInspector {
    fn default() -> Self {
        Self::new()
    }
}

impl VariableInspector {
    pub fn new() -> Self {
        let mut search = TextInput::new();
        search.set_placeholder("搜索已加载的名称或类型");
        search.set_size(TextInputSize::Small);
        let mut changed_only = Checkbox::new("仅变化");
        changed_only.set_enabled(false);
        let mut previous_button = Button::new("查看前值");
        previous_button.set_size(ButtonSize::Small);
        previous_button.set_enabled(false);
        let mut load_more = Button::new("加载更多");
        load_more.set_size(ButtonSize::Small);
        load_more.set_enabled(false);
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            status: Label::new("命中断点后可查看变量"),
            search,
            changed_only,
            grid: TreeGrid::new(columns(640.0)),
            details: Label::new(""),
            previous_button,
            load_more,
            context: None,
            retained: false,
            error: None,
            rows: Rows::default(),
            expanded: HashMap::new(),
            previous: HashMap::new(),
            revealed_previous: None,
            pending: HashMap::new(),
            read_errors: HashMap::new(),
            query: String::new(),
            filter_changed: false,
        }
    }

    /// Replaces the current view with parent-first rows. Invalid input keeps the
    /// current view intact. Sources supply a fresh ID when retiring a view.
    pub fn set_context(
        &mut self,
        context: VariableInspectorContext,
        rows: Vec<VariableInspectorRow>,
    ) -> Result<(), VariableInspectorModelError> {
        self.set_context_with_type_markers(context, rows, BTreeMap::new())
    }

    /// Attach optional type swatches by stable row ID. Only accepted rows receive markers.
    pub fn set_context_with_type_markers(
        &mut self,
        context: VariableInspectorContext,
        rows: Vec<VariableInspectorRow>,
        markers: BTreeMap<Uuid, eui::ThemedMarker>,
    ) -> Result<(), VariableInspectorModelError> {
        context.validate()?;
        let mut rows = Rows::new(rows)?;
        rows.attach_markers(0, markers);
        let same_session = self.context.as_ref().is_some_and(|prior| {
            prior.comparison_session == context.comparison_session
                && prior.kind != VariableInspectorContextKind::Fault
                && context.kind != VariableInspectorContextKind::Fault
        });
        let was_filtered = self.is_filtering();
        if !same_session {
            self.grid.set_selected(None);
            self.expanded.clear();
            self.previous.clear();
            self.filter_changed = false;
        } else if self
            .context
            .as_ref()
            .is_some_and(|prior| prior.capture != context.capture)
        {
            self.previous = self
                .rows
                .entries
                .iter()
                .filter_map(|row| row.comparison().map(|value| (row.id, value)))
                .collect();
        }
        self.expanded.retain(|id, _| rows.by_id.contains_key(id));
        self.context = Some(context);
        self.retained = false;
        self.error = None;
        self.rows = rows;
        self.pending.clear();
        self.read_errors.clear();
        self.revealed_previous = None;
        self.refresh(was_filtered || !same_session);
        Ok(())
    }

    /// Keeps the currently displayed capture with a stale label and retires its requests.
    pub fn retain(&mut self) {
        if self.context.is_some() && !self.retained {
            self.retained = true;
            self.pending.clear();
            self.read_errors.clear();
            self.refresh(false);
        }
    }

    /// Retires the context, in-flight reads, loaded rows and comparison baseline.
    pub fn clear(&mut self) {
        self.context = None;
        self.retained = false;
        self.error = None;
        self.rows = Rows::default();
        self.expanded.clear();
        self.previous.clear();
        self.revealed_previous = None;
        self.pending.clear();
        self.read_errors.clear();
        self.filter_changed = false;
        self.refresh(true);
    }

    /// Clears the capture and displays a fixed read error.
    pub fn set_error(&mut self, error: VariableInspectorReadError) {
        self.clear();
        self.error = Some(error);
        self.update_status();
    }

    pub fn grid(&self) -> &TreeGrid {
        &self.grid
    }

    pub fn search_id(&self) -> WidgetId {
        self.search.id()
    }

    pub fn changed_only_id(&self) -> WidgetId {
        self.changed_only.id()
    }

    pub fn load_more_id(&self) -> WidgetId {
        self.load_more.id()
    }

    pub fn previous_button_id(&self) -> WidgetId {
        self.previous_button.id()
    }

    /// Searches only loaded names and types. Related paths open temporarily.
    pub fn set_search(&mut self, query: &str) {
        self.search.set_text(query);
        let query = query.trim().to_lowercase();
        if self.query != query {
            self.query = query;
            self.refresh(true);
        }
    }

    pub fn set_changed_only(&mut self, value: bool) {
        let enabled = value
            && self
                .rows
                .entries
                .iter()
                .any(|row| self.comparison_for(row).is_some());
        if self.filter_changed != enabled {
            self.filter_changed = enabled;
            self.refresh(true);
        } else {
            self.changed_only.set_checked(enabled);
        }
    }

    /// Gets the prior value only when both versions are public, comparable, and changed.
    pub fn previous_value(&self, id: Uuid) -> Option<&VariableInspectorValue> {
        let row = self.rows.get(id)?;
        self.comparison_for(row)
            .map(|prior| &prior.value)
            .filter(|value| **value != row.value)
    }

    fn comparison_for(&self, row: &VariableInspectorRow) -> Option<&Comparison> {
        let scope = row.comparison_scope.filter(|_| row.value.is_comparable())?;
        self.previous
            .get(&row.id)
            .filter(|prior| prior.scope == scope && prior.type_name == row.type_name)
    }

    /// Starts one explicitly requested branch read. The caller uses the opaque
    /// identifiers to resolve the source's current authorization and lease.
    pub fn request_children(&mut self, parent: Uuid) -> Option<VariableInspectorRequest> {
        let context = self.context.as_ref()?.id;
        if !self.can_request(parent) {
            return None;
        }
        let cursor = self.rows.get(parent)?.read_cursor()?;
        let request = VariableInspectorRequest {
            id: Uuid::new_v4(),
            context,
            parent,
            cursor,
            limit: PAGE_SIZE.min(model::MAX_ROWS - self.rows.entries.len()),
        };
        self.pending.insert(parent, request);
        self.read_errors.remove(&parent);
        self.refresh(false);
        Some(request)
    }

    fn can_request(&self, parent: Uuid) -> bool {
        !self.retained
            && !self.rows.is_full()
            && self.pending.len() < MAX_READS
            && !self.pending.contains_key(&parent)
            && self.read_errors.get(&parent) != Some(&VariableInspectorReadError::BudgetExceeded)
            && self
                .rows
                .get(parent)
                .is_some_and(|row| row.read_cursor().is_some())
    }

    /// Returns Ok(false) for retired or already consumed requests. A matching
    /// malformed page is rejected atomically and may be retried.
    pub fn apply_page(
        &mut self,
        request: &VariableInspectorRequest,
        result: Result<VariableInspectorPage, VariableInspectorReadError>,
    ) -> Result<bool, VariableInspectorModelError> {
        self.apply_page_with_type_markers(request, result, BTreeMap::new())
    }

    /// Markers from a retired or rejected page cannot change the current view.
    pub fn apply_page_with_type_markers(
        &mut self,
        request: &VariableInspectorRequest,
        result: Result<VariableInspectorPage, VariableInspectorReadError>,
        markers: BTreeMap<Uuid, eui::ThemedMarker>,
    ) -> Result<bool, VariableInspectorModelError> {
        if self.retained
            || self
                .context
                .as_ref()
                .is_none_or(|context| context.id != request.context)
            || self.pending.get(&request.parent) != Some(request)
        {
            return Ok(false);
        }
        self.pending.remove(&request.parent);
        if matches!(result, Err(VariableInspectorReadError::PermissionDenied)) {
            self.set_error(VariableInspectorReadError::PermissionDenied);
            return Ok(true);
        }
        let applied = match result {
            Ok(page) => {
                let first = self.rows.entries.len();
                let result = self.rows.apply_page(*request, page);
                if let Err(error) = result {
                    self.read_errors.insert(
                        request.parent,
                        match error {
                            VariableInspectorModelError::BudgetExceeded => {
                                VariableInspectorReadError::BudgetExceeded
                            }
                            _ => VariableInspectorReadError::Failed,
                        },
                    );
                } else {
                    self.rows.attach_markers(first, markers);
                }
                result
            }
            Err(error) => {
                self.read_errors.insert(request.parent, error);
                Ok(())
            }
        };
        self.refresh(false);
        applied.map(|()| true)
    }

    /// Consumes standard EUI child actions. A host can handle returned intents
    /// after dispatch without reading platform input or forwarding widget events.
    pub fn handle_action(&mut self, action: &UiAction) -> Option<VariableInspectorAction> {
        if action.source == self.search.id()
            && let (UiActionKind::ValueChanged, UiActionValue::Text(query)) =
                (&action.kind, &action.value)
        {
            // The field may have received newer input in the same EUI dispatch.
            if self.search.text() == query {
                self.set_search(query);
            }
        }
        if action.source == self.changed_only.id()
            && let (UiActionKind::ValueChanged, UiActionValue::Bool(value)) =
                (&action.kind, &action.value)
        {
            if self.changed_only.is_checked() == *value {
                self.set_changed_only(*value);
            }
        }
        if action.kind == UiActionKind::Activated {
            if action.source == self.load_more.id() {
                return self
                    .selected_read_parent()
                    .and_then(|parent| self.request_children(parent))
                    .map(VariableInspectorAction::Read);
            }
            if action.source == self.previous_button.id() {
                let selected = self
                    .grid
                    .selected()
                    .filter(|id| self.previous_value(*id).is_some());
                self.revealed_previous = if self.revealed_previous == selected {
                    None
                } else {
                    selected
                };
                self.update_details();
            }
        }
        if action.source != self.grid.id() {
            return None;
        }
        let UiActionValue::Item { id, .. } = action.value else {
            return None;
        };
        let row = self.rows.get(id)?;
        match action.kind {
            UiActionKind::Expanded | UiActionKind::Collapsed => {
                let expanded = action.kind == UiActionKind::Expanded;
                if self.grid.is_expanded(id) != Some(expanded) {
                    return None;
                }
                if !self.is_filtering() {
                    self.expanded.insert(id, expanded);
                }
                if expanded && row.children == VariableInspectorChildren::Lazy {
                    return self.request_children(id).map(VariableInspectorAction::Read);
                }
            }
            UiActionKind::Activated if self.grid.selected() == Some(id) => {
                return self.request_children(id).map(VariableInspectorAction::Read);
            }
            UiActionKind::SelectionChanged if self.grid.selected() == Some(id) => {
                self.revealed_previous = None;
                self.update_details();
                return Some(VariableInspectorAction::SelectionChanged(Some(id)));
            }
            _ => {}
        }
        None
    }

    fn selected_read_parent(&self) -> Option<Uuid> {
        let mut selected = self.grid.selected();
        while let Some(row) = selected.and_then(|id| self.rows.get(id)) {
            if row.read_cursor().is_some() {
                return Some(row.id);
            }
            selected = row.parent;
        }
        None
    }

    fn is_filtering(&self) -> bool {
        self.filter_changed || !self.query.is_empty()
    }

    fn refresh(&mut self, mut reset_grid: bool) {
        let baseline = self
            .rows
            .entries
            .iter()
            .any(|row| self.comparison_for(row).is_some());
        self.changed_only.set_enabled(baseline);
        if self.filter_changed && !baseline {
            self.filter_changed = false;
            reset_grid = true;
        }
        self.changed_only.set_checked(self.filter_changed);
        let filtering = self.is_filtering();
        let mut matches = vec![!filtering; self.rows.entries.len()];
        let mut ancestors = vec![false; matches.len()];
        if filtering {
            for (index, row) in self.rows.entries.iter().enumerate().rev() {
                let search_match = self.query.is_empty()
                    || row.name.to_lowercase().contains(&self.query)
                    || row.type_name.to_lowercase().contains(&self.query);
                matches[index] |= ancestors[index]
                    || (search_match
                        && (!self.filter_changed || self.previous_value(row.id).is_some()));
                if matches[index]
                    && let Some(parent) = row.parent
                {
                    ancestors[self.rows.by_id[&parent]] = true;
                }
            }
        }
        let selection = self.grid.selected();
        if reset_grid || filtering {
            // TreeGrid normally keeps expanded state by ID. The filter's
            // expanded paths are a temporary projection of this view's state.
            self.grid.set_rows(Vec::new()).expect("empty rows");
        }
        let rows = self
            .rows
            .entries
            .iter()
            .enumerate()
            .filter(|(index, _)| matches[*index])
            .map(|(index, row)| {
                let mut value = row.value.text().to_owned();
                if self.previous_value(row.id).is_some() {
                    append_label(&mut value, "已变化");
                }
                if !self.retained {
                    if let Some(error) = self.read_errors.get(&row.id) {
                        append_label(&mut value, error.text());
                    } else if self.pending.contains_key(&row.id) {
                        append_label(&mut value, "读取中…");
                    } else if row.read_cursor().is_some() {
                        append_label(
                            &mut value,
                            if self.rows.is_full() {
                                "已达到查看器缓存上限"
                            } else {
                                "更多可读"
                            },
                        );
                    }
                }
                let expanded = ancestors[index]
                    || self
                        .expanded
                        .get(&row.id)
                        .copied()
                        .unwrap_or(row.default_expanded);
                let mut projected =
                    TreeGridRow::new(row.id, [row.name.clone(), value, row.type_name.clone()])
                        .with_expanded(expanded)
                        .with_children(!self.retained && row.read_cursor().is_some());
                if let Some(&marker) = self.rows.type_markers.get(&row.id) {
                    projected = projected.with_cell_marker(2, marker);
                }
                match row.parent {
                    Some(parent) => projected.with_parent(parent),
                    None => projected,
                }
            })
            .collect();
        self.grid
            .set_rows(rows)
            .expect("validated rows and complete ancestor paths");
        if (reset_grid || filtering)
            && let Some(selected) = selection
        {
            self.grid.set_selected(Some(selected));
        }
        self.update_status();
        self.update_details();
    }

    fn update_status(&mut self) {
        let mut status = match &self.context {
            Some(context) => {
                let mut heading = if self.retained {
                    String::from("上次暂停值")
                } else {
                    String::from(match context.kind {
                        VariableInspectorContextKind::Paused => "已暂停",
                        VariableInspectorContextKind::Waiting => "当前调用正在等待",
                        VariableInspectorContextKind::Fault => "故障时",
                    })
                };
                append_label(&mut heading, &context.reason);
                append_label(&mut heading, &context.instance);
                if let Some(frame) = &context.frame {
                    append_label(&mut heading, frame);
                }
                heading
            }
            None => String::from(
                self.error
                    .map_or("命中断点后可查看变量", VariableInspectorReadError::text),
            ),
        };
        if self.context.is_some() && self.is_filtering() {
            append_label(
                &mut status,
                &format!("仅筛选已加载的 {} 项", self.rows.entries.len()),
            );
            if self.grid.visible_row_count() == 0 {
                append_label(&mut status, "无匹配");
            }
        }
        self.status.set_text(status);
    }

    fn update_details(&mut self) {
        let readable = self.selected_read_parent();
        self.load_more
            .set_enabled(readable.is_some_and(|id| self.can_request(id)));
        let label = match readable.and_then(|id| self.rows.get(id)) {
            Some(row) if self.read_errors.contains_key(&row.id) => "重新读取",
            Some(row) if row.children == VariableInspectorChildren::Lazy => "读取子项",
            _ => "加载更多",
        };
        self.load_more.set_label(label);
        let selected = self.grid.selected();
        let previous = selected.and_then(|id| self.previous_value(id));
        let has_previous = previous.is_some();
        let reveal = has_previous && self.revealed_previous == selected;
        let mut details =
            selected
                .and_then(|id| self.rows.get(id))
                .map_or_else(String::new, |row| {
                    let mut text = row.name.clone();
                    append_label(&mut text, &row.type_name);
                    text
                });
        if reveal && let Some(value) = previous {
            append_label(&mut details, &format!("前值 {}", value.text()));
        }
        self.details.set_text(details);
        self.previous_button.set_enabled(has_previous);
        self.previous_button.set_label(if reveal {
            "隐藏前值"
        } else {
            "查看前值"
        });
    }

    fn children(&self) -> [&dyn Widget; 7] {
        [
            &self.status,
            &self.search,
            &self.changed_only,
            &self.grid,
            &self.details,
            &self.previous_button,
            &self.load_more,
        ]
    }

    fn children_mut(&mut self) -> [&mut dyn Widget; 7] {
        [
            &mut self.status,
            &mut self.search,
            &mut self.changed_only,
            &mut self.grid,
            &mut self.details,
            &mut self.previous_button,
            &mut self.load_more,
        ]
    }
}

fn append_label(text: &mut String, label: &str) {
    if !label.is_empty() {
        if !text.is_empty() {
            text.push_str(" · ");
        }
        text.push_str(label);
    }
}

fn columns(width: f32) -> Vec<TreeGridColumn> {
    let usable = (width - 10.0).max(0.0);
    let name_width = usable * if width < 420.0 { 0.52 } else { 0.43 };
    let type_width = if width < 420.0 { 0.0 } else { usable * 0.23 };
    vec![
        TreeGridColumn::new("名称", name_width),
        TreeGridColumn::new("当前值", usable - name_width - type_width),
        TreeGridColumn::new("类型", type_width),
    ]
}

impl Widget for VariableInspector {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 360.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        const INSET: f32 = 8.0;
        const GAP: f32 = 6.0;
        const STATUS: f32 = 24.0;
        const CONTROLS: f32 = 28.0;
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let (x, y) = (origin.x + INSET, origin.y + INSET);
        let width = (max_size.x - INSET * 2.0).max(0.0);
        let height = (max_size.y - INSET * 2.0).max(0.0);
        let status_height = height.min(STATUS);
        let controls_height = (height - status_height - GAP).clamp(0.0, CONTROLS);
        let stacked_footer = width < 380.0;
        let footer_target = if stacked_footer {
            2.0 * CONTROLS
        } else {
            CONTROLS
        };
        let footer_height =
            (height - status_height - controls_height - GAP * 3.0).clamp(0.0, footer_target);
        let grid_height =
            (height - status_height - controls_height - footer_height - GAP * 3.0).max(0.0);
        let checkbox_width = width.min(84.0);
        let search_width = (width - checkbox_width - GAP).max(0.0);
        self.status
            .layout(Vec2::new(x, y), Vec2::new(width, status_height));
        let controls_y = y + status_height + GAP;
        self.search.layout(
            Vec2::new(x, controls_y),
            Vec2::new(search_width, controls_height),
        );
        self.changed_only.layout(
            Vec2::new(x + width - checkbox_width, controls_y),
            Vec2::new(checkbox_width, controls_height),
        );
        self.grid.set_columns(columns(width));
        let grid_y = controls_y + controls_height + GAP;
        self.grid
            .layout(Vec2::new(x, grid_y), Vec2::new(width, grid_height));
        let footer_y = grid_y + grid_height + GAP;
        let button_gap = width.min(GAP);
        let button_width = ((width - button_gap) / 2.0).min(84.0);
        let details_height = footer_height.min(CONTROLS);
        let (details_width, button_y, button_height) = if stacked_footer {
            (
                width,
                footer_y + details_height,
                footer_height - details_height,
            )
        } else {
            (
                (width - 2.0 * (button_width + GAP)).max(0.0),
                footer_y,
                footer_height,
            )
        };
        self.details.layout(
            Vec2::new(x, footer_y),
            Vec2::new(details_width, details_height),
        );
        self.previous_button.layout(
            Vec2::new(x + width - 2.0 * button_width - button_gap, button_y),
            Vec2::new(button_width, button_height),
        );
        self.load_more.layout(
            Vec2::new(x + width - button_width, button_y),
            Vec2::new(button_width, button_height),
        );
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        for child in self.children() {
            renderer.push_clip(child.bounds());
            renderer.render_widget(child);
            renderer.pop_clip();
        }
        renderer.pop_clip();
    }

    fn invalidation(&self) -> WidgetInvalidation {
        self.children()
            .into_iter()
            .map(Widget::invalidation)
            .max()
            .unwrap_or(WidgetInvalidation::Clean)
    }

    fn mark_clean(&mut self) {
        for child in self.children_mut() {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in self.children() {
            visitor(child);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for child in self.children_mut() {
            visitor(child);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }
}

impl BoundedSemanticsWidget for VariableInspector {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("变量查看器")
    }
}
