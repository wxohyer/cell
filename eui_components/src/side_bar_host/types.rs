use eui::{TabStyle, Widget, WidgetRef};
use math::{Color32, CornerRadii, Rect, Vec2};

use crate::ActivityIcon;

#[derive(Clone, Debug)]
pub struct SideBarPageInfo {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    pub movable: bool,
}

/// A Side Bar page with its retained widget content.
pub struct SideBarPage {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    pub movable: bool,
    pub(super) views: Vec<SideBarView>,
    pub(super) applied_theme: Option<eui::Theme>,
}

/// One collapsible View inside a Side Bar View Container.
pub struct SideBarView {
    pub key: String,
    pub title: String,
    pub icon: Option<ActivityIcon>,
    pub(super) content: WidgetRef,
    pub(super) expanded: bool,
    pub(super) weight: f32,
}

impl SideBarView {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            icon: None,
            content,
            expanded: true,
            weight: 1.0,
        }
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }

    pub fn with_icon(mut self, icon: ActivityIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight.max(0.01);
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SideBarViewPlacement {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SideBarViewAxis {
    #[default]
    Vertical,
    Horizontal,
}

impl SideBarPage {
    pub fn new(key: impl Into<String>, title: impl Into<String>, content: WidgetRef) -> Self {
        let key = key.into();
        let title = title.into();
        Self {
            key: key.clone(),
            title: title.clone(),
            icon: None,
            movable: true,
            views: vec![SideBarView::new(key, title, content)],
            applied_theme: None,
        }
    }

    pub fn with_icon(mut self, icon: ActivityIcon) -> Self {
        self.icon = Some(icon.clone());
        if let Some(view) = self.views.first_mut() {
            view.icon = Some(icon);
        }
        self
    }

    pub fn with_view(mut self, view: SideBarView) -> Self {
        if !self.views.iter().any(|current| current.key == view.key) {
            self.views.push(view);
            self.applied_theme = None;
        }
        self
    }

    pub fn with_movable(mut self, movable: bool) -> Self {
        self.movable = movable;
        self
    }

    pub fn from_view(view: SideBarView) -> Self {
        Self {
            key: view.key.clone(),
            title: view.title.clone(),
            icon: view.icon.clone(),
            movable: true,
            views: vec![view],
            applied_theme: None,
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq)]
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

/// Field overrides layered over the host and its themed internal tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SideBarHostStylePatch {
    pub preferred_width: Option<f32>,
    pub title_height: Option<f32>,
    pub background: Option<Color32>,
    pub title_background: Option<Color32>,
    pub border: Option<Color32>,
    pub title: Option<Color32>,
}
impl SideBarHostStylePatch {
    pub(super) fn merge(&mut self, patch: Self) {
        macro_rules! fields { ($($field:ident),+) => { $(if patch.$field.is_some() { self.$field = patch.$field; })+ }; }
        fields!(
            preferred_width,
            title_height,
            background,
            title_background,
            border,
            title
        );
    }
    pub(super) fn apply_to(self, style: &mut SideBarHostStyle) {
        macro_rules! fields { ($($field:ident),+) => { $(if let Some(value) = self.$field { style.$field = value; })+ }; }
        fields!(
            preferred_width,
            title_height,
            background,
            title_background,
            border,
            title
        );
    }
}


pub(super) fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn side_bar_tab_style(theme: &eui::Theme) -> TabStyle {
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
    style.active_tab_color = theme.palette.selection_surface();
    style.inactive_tab_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.hover_tab_color = theme.palette.elevated;
    style.active_text_color = match theme.mode {
        eui::ThemeMode::Dark => theme.palette.accent,
        eui::ThemeMode::Light => theme.palette.text,
    };
    style.inactive_text_color = theme.palette.muted;
    style.hover_text_color = theme.palette.text;
    style
}

