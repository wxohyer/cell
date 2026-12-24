use std::collections::{BTreeMap, BTreeSet};

use eui::layout::{
    Splitter, SplitterCollapseIconMode, SplitterOrientation, SplitterPanel, SplitterPanelConfig,
    SplitterSize, SplitterStyle,
};
use eui::widgets::{PanelStyle, ScrollView};
use eui::{
    Breadcrumb, BreadcrumbItem, ContextMenu, EventContext, EventState, IconRef,
    IconRequestCollector, LayoutConstraints, MenuItem as ContextMenuItem,
    PointerButton, PointerEventKind, Renderer, SemanticsRole, StrokeStyle, Theme,
    TreeNode, TreeNodeIcon, TreeView, TreeViewState, TreeViewStyle, UiAction, UiActionKind,
    UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiSelectionKey, Widget, WidgetId,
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
mod dragging;
mod inline_rename;
mod intents;
mod interaction;
mod layout;
mod model;
mod navigation;
mod projection;
mod reducer;
mod render;
mod state;

use asset_view::{ProjectAssetThumbnail, ProjectAssetView};
pub use dragging::{ProjectBrowserDropTarget, ProjectBrowserDropTargetError};
use model::SourceData;
pub use model::{
    ProjectBrowserAction, ProjectBrowserAssetTemplate, ProjectBrowserEntryRef,
    ProjectBrowserLocation, ProjectBrowserModelError, ProjectBrowserSource,
    ProjectBrowserSourceCapabilities, ProjectBrowserSourceModel, ProjectBrowserSourceOrigin,
    ProjectBrowserState, ProjectBrowserStyle, ProjectBrowserStylePatch, ProjectBrowserViewMode,
};
use render::{toolbar_icon, toolbar_icon_bounds};
use state::{
    BrowserGestureState, ProjectBrowserContextMenu, ProjectBrowserDragState,
    ProjectBrowserGeometry, ProjectBrowserModel, ProjectBrowserPanes, ProjectBrowserRename,
    ProjectBrowserStyleState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BrowserPane {
    SourceTree,
    Assets,
}

pub struct ProjectBrowser {
    id: WidgetId,
    model: ProjectBrowserModel,
    geometry: ProjectBrowserGeometry,
    style: ProjectBrowserStyleState,
    panes: ProjectBrowserPanes,
    gesture: BrowserGestureState,
    rename: ProjectBrowserRename,
    context: ProjectBrowserContextMenu,
    drag_state: ProjectBrowserDragState,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for ProjectBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ProjectBrowser {
    pub(crate) fn declarative_patch_state(&self) -> (ProjectBrowserStylePatch, bool) {
        (self.style.patch, !self.style.theme_managed)
    }

    pub fn new() -> Self {
        let style = ProjectBrowserStyle::default();
        let mut tree = TreeView::new();
        configure_tree_style(&mut tree, &Theme::default());
        let mut source_tree_scroll = ScrollView::with_content(Box::new(tree));
        configure_scroll_style(&mut source_tree_scroll, &Theme::default());
        let mut asset_scroll = ScrollView::with_content(Box::new(ProjectAssetView::new(style)));
        configure_scroll_style(&mut asset_scroll, &Theme::default());
        let mut splitter = Splitter::new();
        splitter.set_orientation(SplitterOrientation::Horizontal);
        splitter.set_collapse_icon_mode(SplitterCollapseIconMode::Hidden);
        configure_splitter_style(&mut splitter, &Theme::default());
        splitter
            .push_panel(SplitterPanel::new(source_tree_scroll).with_config(SplitterPanelConfig {
                default_size: Some(SplitterSize::Pixels(style.source_width)),
                min: SplitterSize::Pixels(layout::SOURCE_MIN_WIDTH),
                max: None,
                resizable: true,
                collapsible: true,
            }))
            .expect("source ScrollView supports exact slots");
        splitter
            .push_panel(SplitterPanel::new(asset_scroll).with_config(SplitterPanelConfig {
                default_size: None,
                min: SplitterSize::Pixels(layout::ASSET_MIN_WIDTH),
                max: None,
                resizable: true,
                collapsible: true,
            }))
            .expect("asset ScrollView supports exact slots");
        let mut context_menu = ContextMenu::themed();
        let context_create = Uuid::new_v4();
        let context_create_items = std::array::from_fn(|_| Uuid::new_v4());
        let context_import_resources = context_menu.add_item(ContextMenuItem::new("导入资源…"));
        let context_export_package = context_menu.add_item(ContextMenuItem::new("导出资源…"));
        let context_reveal = Uuid::new_v4();
        let context_rename = context_menu.add_item(ContextMenuItem::new("重命名"));
        let context_delete = context_menu.add_item(ContextMenuItem::new("删除"));
        Self {
            id: Uuid::new_v4(),
            model: ProjectBrowserModel::new(),
            geometry: ProjectBrowserGeometry::new(),
            style: ProjectBrowserStyleState::new(style),
            panes: ProjectBrowserPanes {
                splitter,
                source_width_dirty: true,
                breadcrumb: Breadcrumb::new(Vec::new()),
                active_pane: BrowserPane::Assets,
                hovered_toolbar: None,
            },
            gesture: BrowserGestureState::Idle,
            rename: ProjectBrowserRename::new(),
            context: ProjectBrowserContextMenu {
                menu: context_menu,
                create: context_create,
                create_folder: Uuid::new_v4(),
                create_items: context_create_items,
                import_resources: context_import_resources,
                export_package: context_export_package,
                reveal: context_reveal,
                rename: context_rename,
                delete: context_delete,
                target: None,
                entries: Vec::new(),
                pointer: None,
            },
            drag_state: ProjectBrowserDragState::new(),
            dirty: true,
            layout_dirty: true,
        }
    }

    fn source_tree(&self) -> &TreeView {
        self.panes
            .source_tree_scroll()
            .content()
            .and_then(|content| content.as_any().downcast_ref::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn source_tree_mut(&mut self) -> &mut TreeView {
        self.panes
            .source_tree_scroll_mut()
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<TreeView>())
            .expect("ProjectBrowser source content must remain a TreeView")
    }

    fn asset_view(&self) -> &ProjectAssetView {
        self.panes
            .asset_scroll()
            .content()
            .and_then(|content| content.as_any().downcast_ref::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    fn asset_view_mut(&mut self) -> &mut ProjectAssetView {
        self.panes
            .asset_scroll_mut()
            .content_mut()
            .and_then(|content| content.as_any_mut().downcast_mut::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    // Decoded pixels never change row geometry or Widget identity.
    fn asset_view_mut_preserving_layout(&mut self) -> &mut ProjectAssetView {
        self.panes
            .asset_scroll_mut()
            .content_mut_preserving_layout()
            .and_then(|content| content.as_any_mut().downcast_mut::<ProjectAssetView>())
            .expect("ProjectBrowser asset content must remain ProjectAssetView")
    }

    /// Installs a disposable decoded thumbnail for one Asset View entry.
    /// The caller owns source identity and invalidation; this widget never reads project bytes.
    /// Invalid dimensions or RGBA lengths remove a previous thumbnail for the entry.
    pub fn set_image_thumbnail(
        &mut self,
        entry_key: impl Into<String>,
        pixels: std::sync::Arc<[u8]>,
        width: u32,
        height: u32,
    ) {
        let key = entry_key.into();
        let thumbnail = ProjectAssetThumbnail {
            pixels,
            width,
            height,
        };
        if self.asset_view().thumbnail_would_change(&key, &thumbnail) {
            self.asset_view_mut_preserving_layout()
                .set_thumbnail(key, thumbnail);
            self.dirty = true;
        }
    }

    /// Retains only thumbnails present in the caller's current authorized cache snapshot.
    /// Call this when source, revision, permission, or cache residency changes; an empty slice
    /// clears all decoded images. Entry keys are scoped to the current Asset View source.
    pub fn retain_image_thumbnails(&mut self, entry_keys: &[String]) {
        if self.asset_view().thumbnails_would_be_removed(entry_keys) {
            self.asset_view_mut_preserving_layout()
                .retain_thumbnails(entry_keys);
            self.dirty = true;
        }
    }

    /// Current Asset View entries in the viewport, plus one row of overscan on either side.
    /// This reads a bounded item slice, without scanning a source or deciding resource types.
    /// Hidden or unavailable Asset Views and views without a viewport return no entries.
    pub fn visible_asset_entries(&self) -> Vec<ProjectBrowserEntryRef> {
        if !self.model.state.asset_view_visible
            || self.body_message().is_some()
            || self.geometry.asset_bounds.width() <= 0.0
            || self.geometry.asset_bounds.height() <= 0.0
        {
            return Vec::new();
        }
        let Some(location) = self.model.state.current_location.as_ref() else {
            return Vec::new();
        };
        let viewport = self.panes.asset_scroll().viewport_rect();
        if viewport.width() <= 0.0 || viewport.height() <= 0.0 {
            return Vec::new();
        }
        let offset = self.panes.asset_scroll().scroll_offset();
        let clip = Rect::from_min_max(viewport.min + offset, viewport.max + offset);
        let view = self.asset_view();
        view.items[view.visible_range(clip, 1)]
            .iter()
            .map(|item| ProjectBrowserEntryRef {
                source_id: location.source_id.clone(),
                entry_key: item.key.clone(),
            })
            .collect()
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
        self.style.patch.merge(patch);
        patch.apply_to(&mut self.style.style);
        let style = self.style.style;
        self.asset_view_mut().style = style;
        self.panes.source_width_dirty = true;
        self.layout_dirty = true;
        self.dirty = true;
    }

    fn current_breadcrumbs(&self) -> Vec<(ProjectBrowserLocation, String)> {
        let Some(location) = self.model.state.current_location.clone() else {
            return Vec::new();
        };
        let Some(source) = self.model.sources.get(&location.source_id) else {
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
            self.model.source_order
                .first()
                .and_then(|id| self.model.sources.get(id))
        })?;
        (!matches!(
            source.explorer_state,
            ProjectExplorerState::Ready | ProjectExplorerState::ReadOnly
        ) && !source.message.is_empty())
        .then_some(source.message.as_str())
    }

    fn toolbar_enabled(&self, index: usize) -> bool {
        match index {
            0 => !self.model.state.back_stack.is_empty(),
            1 => !self.model.state.forward_stack.is_empty(),
            2 => self
                .current_location_item()
                .is_some_and(|(_, item)| item.parent_key.is_some()),
            3..=7 => true,
            8 => self.model.state.current_location.is_some(),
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
                self.set_source_tree_visible(!self.model.state.source_tree_visible);
                Some(UiAction::new(self.id, UiActionKind::ViewChanged))
            }
            4 => {
                self.set_asset_view_visible(!self.model.state.asset_view_visible);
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
                self.set_maximized(!self.model.state.maximized);
                Some(
                    UiAction::new(self.id, UiActionKind::ViewChanged)
                        .with_value(UiActionValue::Bool(self.model.state.maximized)),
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
        let location = self.model.state.current_location.as_ref()?;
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
        self.layout_browser(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.geometry.bounds
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.handle_browser_event(ctx, event);
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_browser(renderer);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        // ScrollView moves its content without layout. The sibling inline
        // editor must explicitly follow that transform (or cancel offscreen),
        // including scrolling performed through the public widget mutation API.
        let rename_moved = self.rename.target.is_some()
            && self.geometry.bounds.width() > 0.0
            && self.inline_rename_geometry().map(|(rect, _)| rect)
                != Some(self.rename.input.bounds());
        if self.layout_dirty || rename_moved {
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
        self.visit_children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.panes.breadcrumb);
        if self.model.state.source_tree_visible || self.model.state.asset_view_visible {
            visitor(&self.panes.splitter);
        }
        visitor(&self.context.menu);
        if self.rename.target.is_some() {
            visitor(&self.rename.input);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.panes.breadcrumb);
        if self.model.state.source_tree_visible || self.model.state.asset_view_visible {
            visitor(&mut self.panes.splitter);
        }
        visitor(&mut self.context.menu);
        if self.rename.target.is_some() {
            visitor(&mut self.rename.input);
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.style.theme_managed {
            self.style.style = ProjectBrowserStyle::from_theme(theme);
            self.style.patch.apply_to(&mut self.style.style);
            configure_splitter_style(&mut self.panes.splitter, theme);
            configure_tree_style(self.source_tree_mut(), theme);
            configure_scroll_style(self.panes.source_tree_scroll_mut(), theme);
            configure_scroll_style(self.panes.asset_scroll_mut(), theme);
            self.context.menu.apply_theme(theme);
            *self.rename.input.style_mut() = eui::TextInputStyle::from_theme(theme);
            let style = self.style.style;
            self.asset_view_mut().style = style;
            self.asset_view_mut().dark_palette =
                (theme.mode == eui::ThemeMode::Dark).then_some(theme.palette);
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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: if false { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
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


impl eui::OverlayWidget for ProjectBrowser {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        self.drag_preview()
            .map(|(_, bounds, _)| crate::project_drag::preview_descriptor(bounds))
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        self.render_drag_overlay(renderer);
    }
}


impl eui::BoundedSemanticsWidget for ProjectBrowser {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Group).with_label("Project Browser")
    }
}


impl eui::WidgetSurface for ProjectBrowser {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if let Some((item, bounds, _)) = self.drag_preview() {
            collector.request(
                &item_kind_icon(&item.kind),
                render::drag_icon_bounds(bounds),
            );
        }
        for (index, bounds) in self.geometry.toolbar_bounds.iter().copied().enumerate() {
            if let Some(icon) = toolbar_icon(index) {
                collector.request(&icon, toolbar_icon_bounds(bounds));
            }
        }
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
    let mut children_by_parent: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, item) in &items {
        if let Some(parent) = &item.parent_key {
            children_by_parent
                .entry(parent.clone())
                .or_default()
                .push(key.clone());
        }
    }
    Ok((
        source_id,
        SourceData {
            source: source_model.source,
            generation: source_model.explorer.generation,
            explorer_state: source_model.explorer.state,
            message: source_model.explorer.message,
            items,
            children_by_parent,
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
    let left_keys = left.children_by_parent.get(parent).map(Vec::as_slice).unwrap_or(&[]);
    let right_keys = right.children_by_parent.get(parent).map(Vec::as_slice).unwrap_or(&[]);
    left_keys.len() == right_keys.len()
        && left_keys
            .iter()
            .zip(right_keys.iter())
            .all(|(lk, rk)| lk == rk && left.items.get(lk) == right.items.get(rk))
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
    .with_icon(TreeNodeIcon::Ref(item_kind_icon(&item.kind)));
    if matches!(item.kind, ProjectExplorerItemKind::Folder) {
        node.expanded_icon = Some(TreeNodeIcon::Ref(IconRef::from_static(
            "cell/navigation/folder-open",
        )));
    }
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

fn item_kind_icon(kind: &ProjectExplorerItemKind) -> IconRef {
    // References do not load the builtin pack; the application owns registration.
    IconRef::from_static(match kind {
        ProjectExplorerItemKind::ProjectRoot
        | ProjectExplorerItemKind::Texture
        | ProjectExplorerItemKind::Image => "cell/resources/project-identity-thumbnail",
        ProjectExplorerItemKind::Folder => "cell/navigation/folder",
        ProjectExplorerItemKind::Blueprint => "cell/resources/blueprint-scene",
        ProjectExplorerItemKind::UiDocument => "cell/resources/ui-scene",
        ProjectExplorerItemKind::Scene => "cell/resources/scene-3d",
        ProjectExplorerItemKind::Model => "cell/resources/model",
        ProjectExplorerItemKind::Prefab => "cell/resources/prefab",
        ProjectExplorerItemKind::Custom(kind) if kind == "cell.effect" => {
            "cell/resources/particle-system"
        }
        ProjectExplorerItemKind::Material => "cell/editor/details",
        ProjectExplorerItemKind::Audio => "cell/resources/audio",
        ProjectExplorerItemKind::Animation => "cell/resources/animation",
        ProjectExplorerItemKind::Code
        | ProjectExplorerItemKind::Font
        | ProjectExplorerItemKind::Document
        | ProjectExplorerItemKind::Binary
        | ProjectExplorerItemKind::Custom(_) => "cell/actions/file-new",
        ProjectExplorerItemKind::Loading => "cell/status/info",
        ProjectExplorerItemKind::Error => "cell/status/error",
    })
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

fn configure_splitter_style(splitter: &mut Splitter, theme: &Theme) {
    let mut style = SplitterStyle::from_theme(theme);
    style.bar_size = 1.0;
    style.trigger_size = 6.0;
    style.grip_size = 0.0;
    splitter.set_style(style);
}

fn configure_tree_style(tree: &mut TreeView, theme: &Theme) {
    let style = tree.style_mut();
    *style = TreeViewStyle::compact_from_theme(theme);
    style.corner_radii = CornerRadii::ZERO;
    style.focus_ring_width = 0.0;
    style.min_width = 0.0;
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
    style.scrollbar.overlay = true;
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
mod drag_tests;
#[cfg(test)]
mod interaction_tests;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod tests;
