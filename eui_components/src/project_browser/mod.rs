use std::collections::{BTreeMap, BTreeSet};

use eui::widgets::{PanelStyle, ScrollView};
use eui::{
    ContextMenu, EventContext, EventState, LayoutConstraints, MenuItem as ContextMenuItem,
    MenuItemId, PointerButton, PointerEventKind, Renderer, SemanticsRole, StrokeStyle, TextInput,
    Theme, TreeNode, TreeNodeIcon, TreeView, TreeViewState, TreeViewStyle, UiAction, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey, UiSelectionKey, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;
use web_time::{Duration, Instant};

use crate::{
    ProjectExplorerAction, ProjectExplorerImportFile, ProjectExplorerItem, ProjectExplorerItemKind,
    ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

const DEFAULT_SOURCE_ID: &str = "project";
const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(450);

mod asset_view;
mod commands;
mod model;
mod navigation;
mod projection;

use asset_view::ProjectAssetView;
use model::SourceData;
pub use model::{
    ProjectBrowserAction, ProjectBrowserEntryRef, ProjectBrowserLocation, ProjectBrowserModelError,
    ProjectBrowserSource, ProjectBrowserSourceCapabilities, ProjectBrowserSourceModel,
    ProjectBrowserSourceOrigin, ProjectBrowserState, ProjectBrowserStyle, ProjectBrowserStylePatch,
    ProjectBrowserViewMode,
};

pub struct ProjectBrowser {
    id: WidgetId,
    sources: BTreeMap<String, SourceData>,
    source_order: Vec<String>,
    state: ProjectBrowserState,
    source_tree_scroll: ScrollView,
    asset_scroll: ScrollView,
    tree_locations: BTreeMap<String, ProjectBrowserLocation>,
    tree_entries: BTreeMap<String, ProjectBrowserEntryRef>,
    style: ProjectBrowserStyle,
    style_patch: ProjectBrowserStylePatch,
    bounds: Rect,
    source_bounds: Rect,
    asset_bounds: Rect,
    toolbar_bounds: [Rect; 9],
    breadcrumb_hits: Vec<(Rect, ProjectBrowserLocation, String)>,
    hovered_toolbar: Option<usize>,
    pressed_toolbar: Option<usize>,
    hovered_breadcrumb: Option<usize>,
    pressed_breadcrumb: Option<usize>,
    rename_input: TextInput,
    rename_target: Option<ProjectBrowserEntryRef>,
    rename_was_focused: bool,
    pending_delete: Option<ProjectBrowserEntryRef>,
    context_menu: ContextMenu,
    context_rename: MenuItemId,
    context_delete: MenuItemId,
    context_target: Option<ProjectBrowserEntryRef>,
    context_pointer: Option<Vec2>,
    drag_entries: Vec<ProjectBrowserEntryRef>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ProjectBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectBrowser {
    pub fn new() -> Self {
        let style = ProjectBrowserStyle::default();
        let mut tree = TreeView::new();
        configure_tree_style(&mut tree, &Theme::default());
        let mut source_tree_scroll = ScrollView::with_content(Box::new(tree));
        configure_scroll_style(&mut source_tree_scroll, &Theme::default());
        let mut asset_scroll = ScrollView::with_content(Box::new(ProjectAssetView::new(style)));
        configure_scroll_style(&mut asset_scroll, &Theme::default());
        let mut context_menu = ContextMenu::themed();
        let context_rename = context_menu.add_item(ContextMenuItem::new("重命名"));
        let context_delete = context_menu.add_item(ContextMenuItem::new("删除"));
        Self {
            id: Uuid::new_v4(),
            sources: BTreeMap::new(),
            source_order: Vec::new(),
            state: ProjectBrowserState::default(),
            source_tree_scroll,
            asset_scroll,
            tree_locations: BTreeMap::new(),
            tree_entries: BTreeMap::new(),
            style,
            style_patch: ProjectBrowserStylePatch::default(),
            bounds: zero_rect(),
            source_bounds: zero_rect(),
            asset_bounds: zero_rect(),
            toolbar_bounds: [zero_rect(); 9],
            breadcrumb_hits: Vec::new(),
            hovered_toolbar: None,
            pressed_toolbar: None,
            hovered_breadcrumb: None,
            pressed_breadcrumb: None,
            rename_input: TextInput::new(),
            rename_target: None,
            rename_was_focused: false,
            pending_delete: None,
            context_menu,
            context_rename,
            context_delete,
            context_target: None,
            context_pointer: None,
            drag_entries: Vec::new(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    fn source_tree(&self) -> &TreeView {
        self.source_tree_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn source_tree_mut(&mut self) -> &mut TreeView {
        self.source_tree_scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn asset_view(&self) -> &ProjectAssetView {
        self.asset_scroll
            .content()
            .and_then(|content| content.as_any().downcast_ref::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    fn asset_view_mut(&mut self) -> &mut ProjectAssetView {
        self.asset_scroll
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    pub fn set_model(
        &mut self,
        model: ProjectExplorerModel,
    ) -> Result<(), ProjectBrowserModelError> {
        let label = model
            .items
            .iter()
            .find(|item| matches!(item.kind, ProjectExplorerItemKind::ProjectRoot))
            .map(|item| item.label.clone())
            .unwrap_or_else(|| model.title.clone());
        let source = if model.state == ProjectExplorerState::ReadOnly {
            ProjectBrowserSource::read_only_project(label)
        } else {
            ProjectBrowserSource::project(label)
        };
        self.upsert_source(ProjectBrowserSourceModel {
            source,
            explorer: model,
        })
    }

    /// Inserts or replaces one source without discarding the other mounted
    /// project, library, or package sources.
    pub fn apply_style_patch(&mut self, patch: ProjectBrowserStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        let style = self.style;
        self.asset_view_mut().style = style;
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn current_breadcrumbs(&self) -> Vec<(ProjectBrowserLocation, String)> {
        let Some(location) = self.state.current_location.clone() else {
            return Vec::new();
        };
        let Some(source) = self.sources.get(&location.source_id) else {
            return Vec::new();
        };
        let mut current = Some(location.entry_key.clone());
        let mut reversed = Vec::new();
        let mut visited = BTreeSet::new();
        while let Some(key) = current {
            if !visited.insert(key.clone()) {
                break;
            }
            let Some(item) = source.items.get(&key) else {
                break;
            };
            reversed.push((
                ProjectBrowserLocation {
                    source_id: location.source_id.clone(),
                    entry_key: key.clone(),
                },
                if matches!(item.kind, ProjectExplorerItemKind::ProjectRoot) {
                    source.source.label.clone()
                } else {
                    item.label.clone()
                },
            ));
            current = item.parent_key.clone();
        }
        reversed.reverse();
        reversed
    }

    fn body_message(&self) -> Option<&str> {
        let source = self.source_for_current_location().or_else(|| {
            self.source_order
                .first()
                .and_then(|id| self.sources.get(id))
        })?;
        (!matches!(
            source.explorer_state,
            ProjectExplorerState::Ready | ProjectExplorerState::ReadOnly
        ) && !source.message.is_empty())
        .then_some(source.message.as_str())
    }

    fn toolbar_enabled(&self, index: usize) -> bool {
        match index {
            0 => !self.state.back_stack.is_empty(),
            1 => !self.state.forward_stack.is_empty(),
            2 => self
                .current_location_item()
                .is_some_and(|(_, item)| item.parent_key.is_some()),
            3..=7 => true,
            8 => self.state.current_location.is_some(),
            _ => false,
        }
    }

    fn activate_toolbar(&mut self, index: usize) -> Option<UiAction> {
        if !self.toolbar_enabled(index) {
            return None;
        }
        match index {
            0 => {
                self.go_back();
                self.current_location_action()
            }
            1 => {
                self.go_forward();
                self.current_location_action()
            }
            2 => {
                self.go_up();
                self.current_location_action()
            }
            3 => {
                self.set_source_tree_visible(!self.state.source_tree_visible);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            4 => {
                self.set_asset_view_visible(!self.state.asset_view_visible);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            5 => {
                self.set_view_mode(ProjectBrowserViewMode::Tiles);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            6 => {
                self.set_view_mode(ProjectBrowserViewMode::List);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            7 => {
                self.set_maximized(!self.state.maximized);
                Some(
                    UiAction::new(self.id, UiActionKind::ViewChanged)
                        .with_value(UiActionValue::Bool(self.state.maximized)),
                )
            }
            8 => Some(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(UiActionValue::Text("refresh".into())),
            ),
            _ => None,
        }
    }

    fn current_location_action(&self) -> Option<UiAction> {
        let location = self.state.current_location.as_ref()?;
        Some(
            UiAction::new(self.id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(location.entry_key.clone())),
                },
            ),
        )
    }
}

impl Widget for ProjectBrowser {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(720.0, 300.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        let button = 26.0;
        let gap = 2.0;
        let y = origin.y + (self.style.header_height - button) * 0.5;
        for index in 0..3 {
            let x = origin.x + 6.0 + index as f32 * (button + gap);
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }
        for offset in 0..6 {
            let index = 3 + offset;
            let x = self.bounds.max.x - 6.0 - (6 - offset) as f32 * (button + gap) + gap;
            self.toolbar_bounds[index] = rect_xywh(x, y, button, button);
        }

        self.breadcrumb_hits.clear();
        let left = self.toolbar_bounds[2].max.x + 8.0;
        let right = self.toolbar_bounds[3].min.x - 8.0;
        let available = (right - left).max(0.0);
        let crumbs = self.current_breadcrumbs();
        let mut x = left;
        for (index, (location, label)) in crumbs.iter().enumerate() {
            if index > 0 {
                x += 10.0;
            }
            let desired = (label.chars().count() as f32 * 6.5 + 12.0).clamp(42.0, 130.0);
            let width = desired.min((left + available - x).max(0.0));
            if width <= 4.0 {
                break;
            }
            self.breadcrumb_hits.push((
                rect_xywh(x, y, width, button),
                location.clone(),
                label.clone(),
            ));
            x += width;
        }

        let rename_height = if self.rename_target.is_some() {
            30.0
        } else {
            0.0
        };
        if self.rename_target.is_some() {
            self.rename_input.layout(
                Vec2::new(origin.x + 8.0, origin.y + self.style.header_height + 2.0),
                Vec2::new((max_size.x - 16.0).max(0.0), 26.0),
            );
        }
        let content = Rect::from_min_max(
            Vec2::new(
                origin.x,
                origin.y + self.style.header_height + rename_height,
            ),
            self.bounds.max,
        );
        match (
            self.state.source_tree_visible,
            self.state.asset_view_visible,
        ) {
            (true, true) => {
                let source_width = self
                    .style
                    .source_width
                    .min((content.width() * 0.45).max(0.0))
                    .max(0.0);
                self.source_bounds = Rect::from_min_max(
                    content.min,
                    Vec2::new(content.min.x + source_width, content.max.y),
                );
                self.asset_bounds = Rect::from_min_max(
                    Vec2::new(self.source_bounds.max.x + 1.0, content.min.y),
                    content.max,
                );
            }
            (true, false) => {
                self.source_bounds = content;
                self.asset_bounds = zero_at(content.max);
            }
            (false, true) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = content;
            }
            (false, false) => {
                self.source_bounds = zero_at(content.min);
                self.asset_bounds = zero_at(content.min);
            }
        }
        if self.state.source_tree_visible {
            self.source_tree_scroll
                .layout(self.source_bounds.min, self.source_bounds.size());
        }
        if self.state.asset_view_visible {
            self.asset_scroll
                .layout(self.asset_bounds.min, self.asset_bounds.size());
        }
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn update_frame(
        &mut self,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        if self.rename_target.is_some() {
            if self.rename_was_focused && !self.rename_input.is_focused() {
                self.cancel_rename();
                return WidgetUpdate {
                    layout_requested: true,
                    ..WidgetUpdate::default()
                };
            }
            self.rename_was_focused |= self.rename_input.is_focused();
        }
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: eui::MotionTheme,
    ) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        if let Some(pointer) = interaction.pointer {
            let toolbar = self
                .toolbar_bounds
                .iter()
                .position(|bounds| rect_contains(*bounds, pointer.position));
            let breadcrumb = self
                .breadcrumb_hits
                .iter()
                .position(|(bounds, _, _)| rect_contains(*bounds, pointer.position));
            if self.hovered_toolbar != toolbar || self.hovered_breadcrumb != breadcrumb {
                self.hovered_toolbar = toolbar;
                self.hovered_breadcrumb = breadcrumb;
                self.dirty = true;
            }
            if pointer.pressed {
                self.pressed_toolbar = toolbar;
                self.pressed_breadcrumb = breadcrumb;
            }
            if pointer.released {
                let pressed_toolbar = self.pressed_toolbar.take();
                let pressed_breadcrumb = self.pressed_breadcrumb.take();
                if pressed_toolbar == toolbar
                    && let Some(index) = toolbar
                    && let Some(action) = self.activate_toolbar(index)
                {
                    output.layout_requested = true;
                    output.actions.push(action);
                } else if pressed_breadcrumb == breadcrumb
                    && let Some(index) = breadcrumb
                    && let Some((_, location, _)) = self.breadcrumb_hits.get(index).cloned()
                    && self.navigate_to(location)
                {
                    output.layout_requested = true;
                    if let Some(action) = self.current_location_action() {
                        output.actions.push(action);
                    }
                }
            }
        }
        output
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            if let UiEventKind::Pointer(pointer) = &event.kind
                && pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
            {
                self.context_pointer = Some(pointer.position);
            }
            if matches!(&event.kind, UiEventKind::Key(key) if key.key == UiKey::Escape)
                && self.rename_target.is_some()
            {
                self.cancel_rename();
                ctx.request_layout();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                self.bounds.min.y + self.style.header_height,
            ),
        );
        renderer.draw_rect(header, Some(self.style.header_background), None);
        renderer.draw_rect(
            rect_xywh(header.min.x, header.max.y - 1.0, header.width(), 1.0),
            Some(self.style.border),
            None,
        );
        let glyphs = ["‹", "›", "↑", "T", "A", "G", "L", "□", "↻"];
        for (index, (bounds, glyph)) in self.toolbar_bounds.iter().copied().zip(glyphs).enumerate()
        {
            let active = match index {
                3 => self.state.source_tree_visible,
                4 => self.state.asset_view_visible,
                5 => self.state.view_mode == ProjectBrowserViewMode::Tiles,
                6 => self.state.view_mode == ProjectBrowserViewMode::List,
                7 => self.state.maximized,
                _ => false,
            };
            let fill = if self.pressed_toolbar == Some(index) {
                Some(self.style.field)
            } else if self.hovered_toolbar == Some(index) || active {
                Some(self.style.elevated)
            } else {
                None
            };
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, None);
            renderer.draw_text(
                bounds.min + Vec2::new(7.0, 6.0),
                glyph,
                if self.toolbar_enabled(index) {
                    if active {
                        self.style.accent
                    } else {
                        self.style.muted
                    }
                } else {
                    self.style.border
                },
                11.0,
                Some((bounds.width() - 8.0).max(0.0)),
            );
        }
        for (index, (bounds, _, label)) in self.breadcrumb_hits.iter().enumerate() {
            if index > 0 {
                renderer.draw_text(
                    Vec2::new(bounds.min.x - 8.0, bounds.min.y + 6.0),
                    "›",
                    self.style.muted,
                    10.0,
                    Some(8.0),
                );
            }
            let fill = (self.hovered_breadcrumb == Some(index)).then_some(self.style.elevated);
            renderer.draw_rounded_rect(*bounds, CornerRadii::same(3.0), fill, None);
            renderer.draw_text(
                bounds.min + Vec2::new(6.0, 7.0),
                label,
                self.style.text,
                10.5,
                Some((bounds.width() - 12.0).max(0.0)),
            );
        }
        let rename_height = if self.rename_target.is_some() {
            renderer.render_widget(&self.rename_input);
            30.0
        } else {
            0.0
        };
        if !self.state.source_tree_visible && !self.state.asset_view_visible {
            renderer.draw_text(
                header.min + Vec2::new(14.0, self.style.header_height + rename_height + 20.0),
                "Source Tree 与 Asset View 均已隐藏",
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if let Some(message) = self.body_message() {
            renderer.draw_text(
                Vec2::new(
                    self.bounds.min.x + 14.0,
                    self.bounds.min.y + self.style.header_height + rename_height + 20.0,
                ),
                message,
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        if self.state.source_tree_visible {
            renderer.draw_rect(self.source_bounds, Some(self.style.source_background), None);
            renderer.render_widget(&self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            renderer.render_widget(&self.asset_scroll);
        }
        if self.state.source_tree_visible && self.state.asset_view_visible {
            renderer.draw_rect(
                rect_xywh(
                    self.source_bounds.max.x,
                    self.source_bounds.min.y,
                    1.0,
                    self.source_bounds.height(),
                ),
                Some(self.style.border),
                None,
            );
        }
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Browser")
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

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.state.source_tree_visible {
            visitor(&self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            visitor(&self.asset_scroll);
        }
        visitor(&self.context_menu);
        if self.rename_target.is_some() {
            visitor(&self.rename_input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.state.source_tree_visible {
            visitor(&mut self.source_tree_scroll);
        }
        if self.state.asset_view_visible {
            visitor(&mut self.asset_scroll);
        }
        visitor(&mut self.context_menu);
        if self.rename_target.is_some() {
            visitor(&mut self.rename_input);
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = ProjectBrowserStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            configure_tree_style(self.source_tree_mut(), theme);
            configure_scroll_style(&mut self.source_tree_scroll, theme);
            configure_scroll_style(&mut self.asset_scroll, theme);
            self.context_menu.apply_theme(theme);
            self.rename_input.apply_theme(theme);
            let style = self.style;
            self.asset_view_mut().style = style;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

fn validated_source_data(
    source_model: ProjectBrowserSourceModel,
) -> Result<(String, SourceData), ProjectBrowserModelError> {
    if source_model.source.id.trim().is_empty() {
        return Err(ProjectBrowserModelError::EmptySourceId);
    }
    let source_id = source_model.source.id.clone();
    let project_origin = matches!(
        &source_model.source.origin,
        ProjectBrowserSourceOrigin::Project
    );
    if (source_id == DEFAULT_SOURCE_ID) != project_origin {
        return Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
            source_id,
        ));
    }
    let mut items = BTreeMap::new();
    for item in source_model.explorer.items {
        if item.key.trim().is_empty() {
            return Err(ProjectBrowserModelError::EmptyEntryKey);
        }
        let key = item.key.clone();
        if items.insert(key.clone(), item).is_some() {
            return Err(ProjectBrowserModelError::DuplicateEntry(key));
        }
    }
    for item in items.values() {
        if let Some(parent) = &item.parent_key
            && !items.contains_key(parent)
        {
            return Err(ProjectBrowserModelError::MissingParent(parent.clone()));
        }
    }
    validate_parent_cycles(&items)?;
    Ok((
        source_id,
        SourceData {
            source: source_model.source,
            generation: source_model.explorer.generation,
            explorer_state: source_model.explorer.state,
            message: source_model.explorer.message,
            items,
        },
    ))
}

fn tree_projection_matches(left: &SourceData, right: &SourceData, include_assets: bool) -> bool {
    if left.source != right.source {
        return false;
    }
    let visible = |item: &&ProjectExplorerItem| {
        include_assets
            || matches!(
                item.kind,
                ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
            )
    };
    let mut left = left.items.values().filter(visible);
    let mut right = right.items.values().filter(visible);
    left.by_ref().eq(right.by_ref())
}

fn direct_children_match(left: &SourceData, right: &SourceData, parent: &str) -> bool {
    let direct = |item: &&ProjectExplorerItem| item.parent_key.as_deref() == Some(parent);
    let mut left = left.items.values().filter(direct);
    let mut right = right.items.values().filter(direct);
    left.by_ref().eq(right.by_ref())
}

fn is_descendant_of(
    items: &BTreeMap<String, ProjectExplorerItem>,
    candidate: &str,
    ancestor: &str,
) -> bool {
    let mut current = items
        .get(candidate)
        .and_then(|item| item.parent_key.as_deref());
    let mut visited = BTreeSet::new();
    while let Some(key) = current {
        if key == ancestor {
            return true;
        }
        if !visited.insert(key) {
            break;
        }
        current = items.get(key).and_then(|item| item.parent_key.as_deref());
    }
    false
}

fn tree_ui_key(source_id: &str, entry_key: &str) -> String {
    format!("{}:{source_id}{entry_key}", source_id.len())
}

fn validate_parent_cycles(
    items: &BTreeMap<String, ProjectExplorerItem>,
) -> Result<(), ProjectBrowserModelError> {
    let mut completed = BTreeSet::new();
    for start in items.keys() {
        if completed.contains(start) {
            continue;
        }
        let mut path = Vec::new();
        let mut visiting = BTreeSet::new();
        let mut current = Some(start.as_str());
        while let Some(key) = current {
            if completed.contains(key) {
                break;
            }
            if !visiting.insert(key.to_owned()) {
                return Err(ProjectBrowserModelError::Cycle(key.to_owned()));
            }
            path.push(key.to_owned());
            current = items.get(key).and_then(|item| item.parent_key.as_deref());
        }
        completed.extend(path);
    }
    Ok(())
}

fn build_source_node(
    source_id: &str,
    key: &str,
    source: &SourceData,
    children: &BTreeMap<Option<String>, Vec<String>>,
    locations: &mut BTreeMap<String, ProjectBrowserLocation>,
    entries: &mut BTreeMap<String, ProjectBrowserEntryRef>,
) -> TreeNode {
    let item = &source.items[key];
    let ui_key = tree_ui_key(source_id, key);
    entries.insert(
        ui_key.clone(),
        ProjectBrowserEntryRef {
            source_id: source_id.to_owned(),
            entry_key: key.to_owned(),
        },
    );
    if matches!(
        item.kind,
        ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
    ) {
        locations.insert(
            ui_key.clone(),
            ProjectBrowserLocation {
                source_id: source_id.to_owned(),
                entry_key: key.to_owned(),
            },
        );
    }
    let mut node = TreeNode::new(
        if matches!(item.kind, ProjectExplorerItemKind::ProjectRoot) {
            source.source.label.clone()
        } else {
            item.label.clone()
        },
    )
    .with_key(ui_key)
    .with_icon(TreeNodeIcon::glyph(match item.kind {
        ProjectExplorerItemKind::ProjectRoot => "▣",
        ProjectExplorerItemKind::Folder => "▱",
        _ => item_kind_glyph(&item.kind),
    }));
    node.enabled = source.source.capabilities.browse && item.capabilities.select;
    node.badge = item_badge(item.state).map(str::to_owned);
    for child in children
        .get(&Some(key.to_owned()))
        .cloned()
        .unwrap_or_default()
    {
        node.add_child(build_source_node(
            source_id, &child, source, children, locations, entries,
        ));
    }
    node
}

fn item_sort_key(item: &ProjectExplorerItem) -> (u8, String, &str) {
    let rank = match item.kind {
        ProjectExplorerItemKind::ProjectRoot => 0,
        ProjectExplorerItemKind::Folder => 1,
        _ => 2,
    };
    (rank, item.label.to_lowercase(), item.key.as_str())
}

fn item_kind_glyph(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "PRJ",
        ProjectExplorerItemKind::Folder => "DIR",
        ProjectExplorerItemKind::Blueprint => "B",
        ProjectExplorerItemKind::UiDocument => "U",
        ProjectExplorerItemKind::Scene => "S",
        ProjectExplorerItemKind::Prefab => "P",
        ProjectExplorerItemKind::Code => "</>",
        ProjectExplorerItemKind::Model => "3D",
        ProjectExplorerItemKind::Material => "M",
        ProjectExplorerItemKind::Texture | ProjectExplorerItemKind::Image => "I",
        ProjectExplorerItemKind::Font => "F",
        ProjectExplorerItemKind::Audio => "A",
        ProjectExplorerItemKind::Animation => "▶",
        ProjectExplorerItemKind::Document => "D",
        ProjectExplorerItemKind::Binary => "•",
        ProjectExplorerItemKind::Custom(_) => "C",
        ProjectExplorerItemKind::Loading => "…",
        ProjectExplorerItemKind::Error => "!",
    }
}

fn item_kind_label(kind: &ProjectExplorerItemKind) -> &'static str {
    match kind {
        ProjectExplorerItemKind::ProjectRoot => "Project",
        ProjectExplorerItemKind::Folder => "Folder",
        ProjectExplorerItemKind::Blueprint => "Blueprint",
        ProjectExplorerItemKind::UiDocument => "UI",
        ProjectExplorerItemKind::Scene => "Scene",
        ProjectExplorerItemKind::Prefab => "Prefab",
        ProjectExplorerItemKind::Code => "Code",
        ProjectExplorerItemKind::Model => "Model",
        ProjectExplorerItemKind::Material => "Material",
        ProjectExplorerItemKind::Texture => "Texture",
        ProjectExplorerItemKind::Image => "Image",
        ProjectExplorerItemKind::Font => "Font",
        ProjectExplorerItemKind::Audio => "Audio",
        ProjectExplorerItemKind::Animation => "Animation",
        ProjectExplorerItemKind::Document => "Document",
        ProjectExplorerItemKind::Binary => "Binary",
        ProjectExplorerItemKind::Custom(_) => "Custom",
        ProjectExplorerItemKind::Loading => "Loading",
        ProjectExplorerItemKind::Error => "Error",
    }
}

fn item_badge(state: ProjectExplorerItemState) -> Option<&'static str> {
    match state {
        ProjectExplorerItemState::Clean => None,
        ProjectExplorerItemState::Dirty => Some("●"),
        ProjectExplorerItemState::ReadOnly => Some("R"),
        ProjectExplorerItemState::Missing => Some("?"),
        ProjectExplorerItemState::Conflict | ProjectExplorerItemState::Error => Some("!"),
        ProjectExplorerItemState::Generated => Some("G"),
        ProjectExplorerItemState::Loading | ProjectExplorerItemState::Pending => Some("…"),
    }
}

fn selection_key(value: &UiActionValue) -> Option<String> {
    match value {
        UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(key)),
            ..
        } => Some(key.clone()),
        _ => None,
    }
}

fn configure_tree_style(tree: &mut TreeView, theme: &Theme) {
    let style = tree.style_mut();
    *style = TreeViewStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.focus_ring_width = 0.0;
    style.min_width = 0.0;
    style.indent = 8.0;
    style.row_height = 24.0;
}

fn configure_scroll_style(scroll: &mut ScrollView, theme: &Theme) {
    scroll.set_padding(Vec2::ZERO);
    scroll.set_allow_horizontal_scroll(false);
    scroll.set_allow_vertical_scroll(true);
    let style = scroll.style_mut();
    *style = PanelStyle::from_theme(theme);
    style.background = None;
    style.border_color = None;
    style.border_width = 0.0;
    style.corner_radii = CornerRadii::ZERO;
    style.shadow = None;
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn rect_xywh(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn zero_at(point: Vec2) -> Rect {
    Rect::from_min_max(point, point)
}

#[cfg(test)]
mod tests;
