mod header_controls;
mod types;
mod view_stack;

#[cfg(test)]
#[path = "side_bar_refresh_tests.rs"]
mod refresh_tests;
#[cfg(test)]
mod tests;

pub use types::{
    SideBarHeaderAction, SideBarHostStyle, SideBarHostStylePatch, SideBarPage, SideBarPageInfo,
    SideBarView, SideBarViewAxis, SideBarViewPlacement,
};

use eui::WidgetSurface;
use eui::{
    IconRequestCollector, Renderer, TabBarVisibility, TabPage, TabView, Widget, WidgetId,
    WidgetInvalidation, WidgetRef, WidgetVisibility,
};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use crate::ActivityIcon;
use header_controls::HeaderControlLayout;
use types::side_bar_tab_style;
use view_stack::SideBarViewStack;


fn same_visual_theme(a: &eui::Theme, b: &eui::Theme) -> bool {
    a.mode == b.mode
        && a.density == b.density
        && a.palette == b.palette
        && a.metrics == b.metrics
        && a.typography == b.typography
}

pub struct SideBarHost {
    id: WidgetId,
    pages: Vec<SideBarPageInfo>,
    tabs: TabView,
    toolbar: Option<WidgetRef>,
    title_icon: Option<ActivityIcon>,
    view_axis: SideBarViewAxis,
    theme: eui::Theme,
    style: SideBarHostStyle,
    style_patch: SideBarHostStylePatch,
    bounds: Rect,
    visible: bool,
    maximize_button_enabled: bool,
    close_button_enabled: bool,
    maximized: bool,
    header_controls: HeaderControlLayout,
    hovered_header_action: Option<SideBarHeaderAction>,
    pressed_header_action: Option<SideBarHeaderAction>,
    pending_header_action: Option<SideBarHeaderAction>,
    overflow_menu_open: bool,
    hovered_overflow_item: Option<usize>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl SideBarHost {
    pub(crate) fn declarative_patch_state(&self) -> (SideBarHostStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }
    fn apply_resolved_style(&mut self, style: SideBarHostStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= self.style.preferred_width != style.preferred_width
            || self.style.title_height != style.title_height;
        self.style = style;
        self.dirty = true;
    }
    pub fn apply_style_patch(&mut self, patch: SideBarHostStylePatch) {
        self.style_patch.merge(patch);
        let mut style = self.style;
        patch.apply_to(&mut style);
        self.apply_resolved_style(style);
    }

    pub fn new() -> Self {
        let mut tabs = TabView::with_style(side_bar_tab_style(&eui::Theme::default()));
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        Self {
            id: Uuid::new_v4(),
            pages: Vec::new(),
            tabs,
            toolbar: None,
            title_icon: None,
            view_axis: SideBarViewAxis::Vertical,
            theme: eui::Theme::default(),
            style: SideBarHostStyle::default(),
            style_patch: SideBarHostStylePatch::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible: true,
            maximize_button_enabled: false,
            close_button_enabled: false,
            maximized: false,
            header_controls: HeaderControlLayout::default(),
            hovered_header_action: None,
            pressed_header_action: None,
            pending_header_action: None,
            overflow_menu_open: false,
            hovered_overflow_item: None,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn id(&self) -> WidgetId {
        self.id
    }

    pub fn add_page(
        &mut self,
        key: impl Into<String>,
        title: impl Into<String>,
        content: WidgetRef,
    ) -> bool {
        let index = self.pages.len();
        self.insert_page(index, SideBarPage::new(key, title, content))
    }

    pub fn insert_page(&mut self, index: usize, page: SideBarPage) -> bool {
        if page.key.is_empty() || self.pages.iter().any(|current| current.key == page.key) {
            return false;
        }
        let index = index.min(self.pages.len());
        let SideBarPage {
            key,
            title,
            icon,
            movable,
            mut views,
            applied_theme,
        } = page;
        if let Some(view) = views.first_mut()
            && view.icon.is_none()
        {
            view.icon = icon.clone();
        }
        let presentation_title = views
            .first()
            .map(|view| view.title.clone())
            .unwrap_or(title);
        let presentation_icon = views.first().and_then(|view| view.icon.clone()).or(icon);
        let mut stack = SideBarViewStack::new(views, self.view_axis);
        if applied_theme
            .as_ref()
            .is_some_and(|theme| same_visual_theme(theme, &self.theme))
        {
            stack.apply_theme(&self.theme);
        } else {
            self.theme.apply_to_subtree(&mut stack);
        }
        let mut tab = TabPage::new(presentation_title.clone(), stack);
        tab.set_icon(
            presentation_icon
                .as_ref()
                .and_then(ActivityIcon::icon_ref)
                .cloned(),
        );
        tab.set_key(Some(key.clone()));
        self.tabs.insert_page(index, tab);
        self.pages.insert(
            index,
            SideBarPageInfo {
                key,
                title: presentation_title,
                icon: presentation_icon,
                movable,
            },
        );
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn take_page(&mut self, key: &str) -> Option<SideBarPage> {
        if !self.page_is_movable(key) {
            return None;
        }
        self.remove_page(key)
    }

    /// Detach a page when its application context ends, including a fixed page.
    /// Interactive relocation uses `take_page` and respects the movable flag.
    pub fn remove_page(&mut self, key: &str) -> Option<SideBarPage> {
        let index = self.pages.iter().position(|page| page.key == key)?;
        let tab = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))?
            .id();
        let page = self.tabs.take_page(tab)?;
        let (_, title, _, _, _, mut content) = page.into_parts();
        let views = content
            .as_any_mut()
            .downcast_mut::<SideBarViewStack>()?
            .take_views();
        let info = self.pages.remove(index);
        self.layout_dirty = true;
        self.dirty = true;
        Some(SideBarPage {
            key: info.key,
            title,
            icon: info.icon,
            movable: info.movable,
            views,
            applied_theme: Some(self.theme),
        })
    }

    pub fn can_merge_into(&self, key: &str) -> bool {
        if !self.page_is_movable(key) {
            return false;
        }
        self.tabs
            .pages()
            .iter()
            .any(|page| page.key() == Some(key) && page.content().as_any().is::<SideBarViewStack>())
    }

    pub fn merge_page_into(
        &mut self,
        key: &str,
        mut page: SideBarPage,
        placement: SideBarViewPlacement,
    ) -> bool {
        if !page.movable || !self.page_is_movable(key) {
            return false;
        }
        let Some(target) = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|current| current.key() == Some(key))
        else {
            return false;
        };
        let Some(stack) = target
            .content_mut()
            .as_any_mut()
            .downcast_mut::<SideBarViewStack>()
        else {
            return false;
        };
        for view in &mut page.views {
            self.theme.apply_to_subtree(view.content.as_mut());
        }
        stack.insert_views(page.views, placement);
        self.sync_page_presentation(key);
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn view_count(&self, key: &str) -> Option<usize> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .map(|stack| stack.views.len())
    }

    fn page_presentation(&self, key: &str) -> Option<(String, Option<ActivityIcon>)> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.views.first())
            .map(|view| (view.title.clone(), view.icon.clone()))
    }

    fn sync_page_presentation(&mut self, key: &str) -> bool {
        let Some((title, icon)) = self.page_presentation(key) else {
            return false;
        };
        let Some(index) = self.pages.iter().position(|page| page.key == key) else {
            return false;
        };
        self.pages[index].title = title.clone();
        self.pages[index].icon = icon.clone();
        if let Some(page) = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(key))
        {
            page.set_title(title);
            page.set_icon(icon.as_ref().and_then(ActivityIcon::icon_ref).cloned());
        }
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn view_keys(&self, key: &str) -> Option<Vec<&str>> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .map(|stack| stack.views.iter().map(|view| view.key.as_str()).collect())
    }

    pub fn view_expanded(&self, container_key: &str, view_key: &str) -> Option<bool> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.view_expanded(view_key))
    }

    pub fn set_view_expanded(
        &mut self,
        container_key: &str,
        view_key: &str,
        expanded: bool,
    ) -> bool {
        let Some(current) = self.view_expanded(container_key, view_key) else {
            return false;
        };
        if current == expanded {
            return false;
        }
        let changed = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })
            .is_some_and(|stack| stack.set_view_expanded(view_key, expanded));
        if changed {
            self.layout_dirty = true;
            self.dirty = true;
        }
        changed
    }

    pub fn view_header_bounds(&self, container_key: &str, view_key: &str) -> Option<Rect> {
        self.tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| page.content().as_any().downcast_ref::<SideBarViewStack>())
            .and_then(|stack| stack.view_header_bounds(view_key))
    }

    pub fn view_content_bounds(&self, container_key: &str, view_key: &str) -> Option<Rect> {
        let stack = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(container_key))?
            .content()
            .as_any()
            .downcast_ref::<SideBarViewStack>()?;
        let index = stack.views.iter().position(|view| view.key == view_key)?;
        stack.layouts.get(index).map(|layout| layout.content)
    }

    pub(crate) fn view_header_at_target(
        &self,
        target: WidgetId,
        position: Vec2,
    ) -> Option<(&str, &str, &str, Option<&ActivityIcon>)> {
        let page = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.content().id() == target)?;
        let container_key = page.key()?;
        self.page_is_movable(container_key).then_some(())?;
        let stack = page.content().as_any().downcast_ref::<SideBarViewStack>()?;
        let (_, view) = stack.view_header_at(position)?;
        Some((
            container_key,
            view.key.as_str(),
            view.title.as_str(),
            view.icon.as_ref(),
        ))
    }

    pub(crate) fn cancel_view_interactions(&mut self) {
        // TabView's generic mutable page accessor also invalidates tab layout.
        // Cancelling a descendant's pointer state cannot change tab structure.
        self.tabs.visit_all_children_mut(&mut |content| {
            if let Some(stack) = content.as_any_mut().downcast_mut::<SideBarViewStack>() {
                stack.cancel_interaction();
            }
        });
    }

    pub(crate) fn take_view(&mut self, container_key: &str, view_key: &str) -> Option<SideBarView> {
        self.page_is_movable(container_key).then_some(())?;
        let view = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })?
            .take_view(view_key)?;
        self.sync_page_presentation(container_key);
        self.layout_dirty = true;
        self.dirty = true;
        Some(view)
    }

    pub(crate) fn insert_view(
        &mut self,
        container_key: &str,
        index: usize,
        mut view: SideBarView,
    ) -> bool {
        if !self.page_is_movable(container_key) {
            return false;
        }
        self.theme.apply_to_subtree(view.content.as_mut());
        let inserted = self
            .tabs
            .pages_mut()
            .iter_mut()
            .find(|page| page.key() == Some(container_key))
            .and_then(|page| {
                page.content_mut()
                    .as_any_mut()
                    .downcast_mut::<SideBarViewStack>()
            })
            .is_some_and(|stack| stack.insert_view(index, view));
        if inserted {
            self.sync_page_presentation(container_key);
            self.layout_dirty = true;
            self.dirty = true;
        }
        inserted
    }

    pub fn pages(&self) -> &[SideBarPageInfo] {
        &self.pages
    }

    pub fn page_is_movable(&self, key: &str) -> bool {
        self.pages
            .iter()
            .find(|page| page.key == key)
            .is_some_and(|page| page.movable)
    }

    pub fn active_key(&self) -> Option<&str> {
        self.tabs.active_key()
    }

    pub fn set_active_key(&mut self, key: &str) -> bool {
        let changed = self.tabs.active_key() != Some(key);
        if !self.tabs.set_active_key(key) {
            return false;
        }
        if changed {
            self.dirty = true;
        }
        true
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible != visible {
            self.visible = visible;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn set_toolbar(&mut self, toolbar: Option<WidgetRef>) {
        self.toolbar = toolbar;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn set_title_icon(&mut self, icon: Option<ActivityIcon>) {
        self.title_icon = icon;
        self.dirty = true;
    }

    pub fn view_axis(&self) -> SideBarViewAxis {
        self.view_axis
    }

    pub fn set_view_axis(&mut self, axis: SideBarViewAxis) {
        if self.view_axis == axis {
            return;
        }
        self.view_axis = axis;
        for page in self.tabs.pages_mut() {
            if let Some(stack) = page
                .content_mut()
                .as_any_mut()
                .downcast_mut::<SideBarViewStack>()
            {
                stack.set_axis(axis);
            }
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn tabs(&self) -> &TabView {
        &self.tabs
    }

    pub fn tabs_mut(&mut self) -> &mut TabView {
        self.dirty = true;
        &mut self.tabs
    }

    pub fn set_tab_bar_visibility(&mut self, visibility: TabBarVisibility) {
        if self.tabs.tab_bar_visibility() != visibility {
            self.tabs.set_tab_bar_visibility(visibility);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn tab_bar_bounds(&self) -> Rect {
        self.tabs.tab_bar_bounds()
    }

    pub fn content_bounds(&self) -> Rect {
        self.tabs.content_bounds()
    }

    pub fn page_tab_at(&self, position: Vec2) -> Option<(usize, &str)> {
        let (index, id) = self.tabs.tab_at(position)?;
        self.tabs
            .pages()
            .iter()
            .find(|page| page.id() == id)
            .and_then(TabPage::key)
            .filter(|key| self.page_is_movable(key))
            .map(|key| (index, key))
    }

    pub fn page_tab_bounds(&self, key: &str) -> Option<Rect> {
        let id = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))
            .map(TabPage::id)?;
        self.tabs.tab_bounds(id)
    }

    pub fn tab_id(&self) -> WidgetId {
        self.tabs.id()
    }

    pub fn style(&self) -> &SideBarHostStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut SideBarHostStyle {
        self.theme_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    fn title_icon_bounds(&self) -> Rect {
        let height = self.style.title_height.min(self.bounds.height());
        Rect::from_center_size(
            self.bounds.min + Vec2::new(20.0, height * 0.5),
            Vec2::splat(16.0),
        )
    }

    fn active_title(&self) -> &str {
        self.active_key()
            .and_then(|key| self.pages.iter().find(|page| page.key == key))
            .map(|page| page.title.as_str())
            .unwrap_or_default()
    }
}

impl Default for SideBarHost {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SideBarHost {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.tabs.preferred_size();
        let title_height = if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            self.style.title_height
        } else {
            0.0
        };
        Vec2::new(
            self.style.preferred_width.max(content.x),
            title_height + content.y,
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = if self.visible {
            Rect::from_min_max(origin, origin + max_size)
        } else {
            Rect::from_min_max(origin, origin)
        };
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        if !self.visible {
            // The collapsed geometry is settled even though retained pages do
            // not need arranging. Showing the host requests fresh layout.
            self.layout_dirty = false;
            return;
        }
        let title_height = if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            self.style.title_height.min(max_size.y).max(0.0)
        } else {
            0.0
        };
        self.layout_tabs_with_header_controls(
            Vec2::new(origin.x, origin.y + title_height),
            Vec2::new(max_size.x, (max_size.y - title_height).max(0.0)),
        );
        if let Some(toolbar) = &mut self.toolbar {
            let preferred = toolbar.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x * 0.5),
                preferred.y.min(self.style.title_height),
            );
            toolbar.layout(
                Vec2::new(origin.x + max_size.x - size.x - 6.0, origin.y),
                size,
            );
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            let title_bounds = Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    (self.bounds.min.y + self.style.title_height).min(self.bounds.max.y),
                ),
            );
            renderer.draw_rect(title_bounds, Some(self.style.title_background), None);
            let title_offset = if let Some(icon) = &self.title_icon {
                icon.render(renderer, self.title_icon_bounds(), 16.0, self.style.title);
                34.0
            } else {
                12.0
            };
            renderer.draw_text(
                title_bounds.min + Vec2::new(title_offset, 11.0),
                self.active_title(),
                self.style.title,
                11.0,
                Some((title_bounds.width() - title_offset - 12.0).max(0.0)),
            );
        }
        renderer.render_widget(&self.tabs);
        self.render_header_controls(renderer);
        if self.pages.is_empty() {
            let content = self.tabs.content_bounds();
            if content.width() > 0.0 && content.height() > 0.0 {
                let muted = Color32::from_rgba_unmultiplied(
                    self.style.title.r(),
                    self.style.title.g(),
                    self.style.title.b(),
                    150,
                );
                renderer.draw_text(
                    content.min + Vec2::new(12.0, 18.0),
                    "Drop a View here",
                    muted,
                    10.5,
                    Some((content.width() - 24.0).max(0.0)),
                );
            }
        }
        if let Some(toolbar) = &self.toolbar {
            renderer.render_widget(toolbar.as_ref());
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
        self.tabs.mark_clean();
        if let Some(toolbar) = &mut self.toolbar {
            toolbar.mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.visible {
            self.visit_all_children(visitor);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.visible {
            self.visit_all_children_mut(visitor);
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        // Dynamic page wrappers must use the latest scene theme even when the
        // host's own chrome has explicit style overrides.
        self.theme = *theme;
        if self.theme_managed {
            let mut style = SideBarHostStyle::from_theme(theme);
            self.style_patch.apply_to(&mut style);
            self.apply_resolved_style(style);
            self.tabs.set_style(side_bar_tab_style(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut eui::EventContext<'_>, event: &eui::UiEvent) {
        let _ = self.handle_header_and_overlay_event(ctx, event);
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            visibility: {

        if self.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    
},
            hit_test_visible: self.visible,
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

impl eui::BoundedSemanticsWidget for SideBarHost {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(1 + usize::from(self.toolbar.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        match index {
            0 => Some(&self.tabs),
            1 => self.toolbar.as_deref(),
            _ => None,
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        match index {
            0 => Some(&mut self.tabs),
            1 => {
                if let Some(toolbar) = &mut self.toolbar {
                    Some(toolbar.as_mut())
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

impl eui::WidgetSurface for SideBarHost {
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
        if self.visible
            && self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden
            && let Some(icon) = &self.title_icon
        {
            icon.collect_icon_request(collector, self.title_icon_bounds(), 16.0);
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.tabs);
        if let Some(toolbar) = &self.toolbar {
            visitor(toolbar.as_ref());
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.captures_header_or_menu_pointer(position)
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tabs);
        if let Some(toolbar) = &mut self.toolbar {
            visitor(toolbar.as_mut());
        }
    }
}

