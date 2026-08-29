use eui::{
    Renderer, TabBarVisibility, TabPage, TabView, Widget, WidgetId, WidgetInvalidation, WidgetRef,
    WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideBarPageInfo {
    pub key: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug)]
pub struct SideBarHostStyle {
    pub preferred_width: f32,
    pub title_height: f32,
    pub background: Color32,
    pub title_background: Color32,
    pub border: Color32,
    pub title: Color32,
}

impl SideBarHostStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        Self {
            preferred_width: 260.0,
            title_height: 35.0,
            background: theme.palette.surface,
            title_background: theme.palette.surface,
            border: theme.palette.border,
            title: theme.palette.text,
        }
    }
}

impl Default for SideBarHostStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

pub struct SideBarHost {
    id: WidgetId,
    pages: Vec<SideBarPageInfo>,
    tabs: TabView,
    toolbar: Option<WidgetRef>,
    style: SideBarHostStyle,
    bounds: Rect,
    visible: bool,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl SideBarHost {
    pub fn new() -> Self {
        let mut tabs = TabView::new();
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
        {
            let style = tabs.style_mut();
            style.outer_padding = Vec2::ZERO;
            style.content_padding = Vec2::ZERO;
            style.bar_content_gap = 0.0;
            style.container.background = None;
            style.container.border_color = None;
            style.container.border_width = 0.0;
            style.container.corner_radii = CornerRadii::ZERO;
        }
        Self {
            id: Uuid::new_v4(),
            pages: Vec::new(),
            tabs,
            toolbar: None,
            style: SideBarHostStyle::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            visible: true,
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
        let key = key.into();
        if key.is_empty() || self.pages.iter().any(|page| page.key == key) {
            return false;
        }
        let title = title.into();
        let mut page = TabPage::with_widget(title.clone(), content);
        page.set_key(Some(key.clone()));
        self.tabs.push_page(page);
        self.pages.push(SideBarPageInfo { key, title });
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn pages(&self) -> &[SideBarPageInfo] {
        &self.pages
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

    pub fn tabs(&self) -> &TabView {
        &self.tabs
    }

    pub fn tabs_mut(&mut self) -> &mut TabView {
        self.dirty = true;
        &mut self.tabs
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

    fn visibility(&self) -> WidgetVisibility {
        if self.visible {
            WidgetVisibility::Visible
        } else {
            WidgetVisibility::Collapsed
        }
    }

    fn hit_test_visible(&self) -> bool {
        self.visible
    }

    fn preferred_size(&self) -> Vec2 {
        let content = self.tabs.preferred_size();
        Vec2::new(
            self.style.preferred_width.max(content.x),
            self.style.title_height + content.y,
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
            return;
        }
        let title_height = self.style.title_height.min(max_size.y).max(0.0);
        self.tabs.layout(
            Vec2::new(origin.x, origin.y + title_height),
            Vec2::new(max_size.x, (max_size.y - title_height).max(0.0)),
        );
        if let Some(toolbar) = &mut self.toolbar {
            let preferred = toolbar.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x * 0.5),
                preferred.y.min(title_height),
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
        let title_bounds = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                self.bounds.max.x,
                (self.bounds.min.y + self.style.title_height).min(self.bounds.max.y),
            ),
        );
        renderer.draw_rect(title_bounds, Some(self.style.title_background), None);
        renderer.draw_text(
            title_bounds.min + Vec2::new(12.0, 11.0),
            self.active_title(),
            self.style.title,
            11.0,
            Some((title_bounds.width() - 24.0).max(0.0)),
        );
        renderer.render_widget(&self.tabs);
        if let Some(toolbar) = &self.toolbar {
            renderer.render_widget(toolbar.as_ref());
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
            || self.tabs.is_dirty()
            || self
                .toolbar
                .as_ref()
                .is_some_and(|toolbar| toolbar.is_dirty())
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
        visitor(&self.tabs);
        if let Some(toolbar) = &self.toolbar {
            visitor(toolbar.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.tabs);
        if let Some(toolbar) = &mut self.toolbar {
            visitor(toolbar.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.theme_managed {
            self.style = SideBarHostStyle::from_theme(theme);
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

#[cfg(test)]
mod tests {
    use eui::Label;

    use super::*;

    #[test]
    fn pages_switch_by_stable_key_and_keep_the_tab_bar_hidden() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("search", "SEARCH", Box::new(Label::new("results")));

        assert!(host.set_active_key("search"));
        assert_eq!(host.active_key(), Some("search"));
        assert_eq!(host.tabs().tab_bar_visibility(), TabBarVisibility::Hidden);
        assert_eq!(host.tabs().style().container.border_width, 0.0);
        assert!(host.tabs().style().container.border_color.is_none());
    }

    #[test]
    fn collapsed_host_leaves_no_hit_testable_geometry() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.set_visible(false);
        host.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));

        assert_eq!(host.bounds().size(), Vec2::ZERO);
        assert!(!host.hit_test_visible());
    }
}
