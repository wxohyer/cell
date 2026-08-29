use eui::{
    Renderer, TabBarVisibility, TabPage, TabStyle, TabView, Widget, WidgetId, WidgetInvalidation,
    WidgetRef, WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::ActivityIcon;

#[derive(Clone, Debug)]
pub struct SideBarPageInfo {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
}

/// A movable Side Bar page with its retained widget content.
pub struct SideBarPage {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    content: WidgetRef,
}

impl SideBarPage {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            icon: None,
            content,
        }
    }

    pub fn with_icon(mut self, icon: ActivityIcon) -> Self {
        self.icon = Some(icon);
        self
    }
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
        let mut tabs = TabView::with_style(side_bar_tab_style(&eui::Theme::default()));
        tabs.set_tab_bar_visibility(TabBarVisibility::Hidden);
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
            content,
        } = page;
        let mut tab = TabPage::with_widget(title.clone(), content);
        tab.set_key(Some(key.clone()));
        self.tabs.insert_page(index, tab);
        self.pages
            .insert(index, SideBarPageInfo { key, title, icon });
        self.layout_dirty = true;
        self.dirty = true;
        true
    }

    pub fn take_page(&mut self, key: &str) -> Option<SideBarPage> {
        let index = self.pages.iter().position(|page| page.key == key)?;
        let tab = self
            .tabs
            .pages()
            .iter()
            .find(|page| page.key() == Some(key))?
            .id();
        let page = self.tabs.take_page(tab)?;
        let (_, title, _, _, _, content) = page.into_parts();
        let info = self.pages.remove(index);
        self.layout_dirty = true;
        self.dirty = true;
        Some(SideBarPage {
            key: info.key,
            title,
            icon: info.icon,
            content,
        })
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

    pub fn page_tab_at(&self, position: Vec2) -> Option<(usize, &str)> {
        let (index, id) = self.tabs.tab_at(position)?;
        self.tabs
            .pages()
            .iter()
            .find(|page| page.id() == id)
            .and_then(TabPage::key)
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
            return;
        }
        let title_height = if self.tabs.tab_bar_visibility() == TabBarVisibility::Hidden {
            self.style.title_height.min(max_size.y).max(0.0)
        } else {
            0.0
        };
        self.tabs.layout(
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
            renderer.draw_text(
                title_bounds.min + Vec2::new(12.0, 11.0),
                self.active_title(),
                self.style.title,
                11.0,
                Some((title_bounds.width() - 24.0).max(0.0)),
            );
        }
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
            *self.tabs.style_mut() = side_bar_tab_style(theme);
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

fn side_bar_tab_style(theme: &eui::Theme) -> TabStyle {
    let mut style = TabStyle::from_theme(theme);
    style.container.background = None;
    style.container.border_color = None;
    style.container.border_width = 0.0;
    style.container.corner_radii = CornerRadii::ZERO;
    style.outer_padding = Vec2::ZERO;
    style.content_padding = Vec2::ZERO;
    style.bar_content_gap = 0.0;
    style.tab_padding = Vec2::new(9.0, 5.0);
    style.tab_spacing = 2.0;
    style.font_size = 10.5;
    style.tab_min_width = 0.0;
    style.tab_bar_height = 35.0;
    style.tab_vertical_inset = 4.0;
    style.tab_corner_radii = CornerRadii::same(4.0);
    style.bar_background = theme.palette.surface;
    style.active_tab_color = theme.palette.field;
    style.inactive_tab_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.hover_tab_color = theme.palette.elevated;
    style.active_text_color = theme.palette.text;
    style.inactive_text_color = theme.palette.muted;
    style.hover_text_color = theme.palette.text;
    style
}

#[cfg(test)]
mod tests {
    use eui::Label;

    use super::*;

    #[test]
    fn pages_switch_by_stable_key_and_keep_the_default_tab_bar_hidden() {
        let mut host = SideBarHost::new();
        host.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        host.add_page("search", "SEARCH", Box::new(Label::new("results")));

        assert!(host.set_active_key("search"));
        assert_eq!(host.active_key(), Some("search"));
        assert_eq!(
            host.tabs().tab_bar_visibility(),
            eui::TabBarVisibility::Hidden
        );
        assert_eq!(host.tabs().style().container.border_width, 0.0);
        assert!(host.tabs().style().container.border_color.is_none());
    }

    #[test]
    fn pages_move_between_hosts_without_rebuilding_content() {
        let mut primary = SideBarHost::new();
        let mut secondary = SideBarHost::new();
        primary.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        secondary.add_page("outline", "OUTLINE", Box::new(Label::new("symbols")));

        let page = primary.take_page("explorer").unwrap();
        assert!(secondary.insert_page(1, page));
        assert!(primary.pages().is_empty());
        assert_eq!(
            secondary
                .pages()
                .iter()
                .map(|page| page.key.as_str())
                .collect::<Vec<_>>(),
            vec!["outline", "explorer"]
        );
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
