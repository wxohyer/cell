use std::sync::Arc;

use cell_graphics::{SvgIcon, SvgIconOptions};
use eui::{IconRef, IconRequestCollector, Renderer};
use math::{Color32, Rect, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityGroup {
    Primary,
    Global,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActivityTarget {
    #[default]
    PrimarySideBar,
    Panel,
}

#[derive(Clone, Debug)]
pub enum ActivityIcon {
    Ref(IconRef),
    Glyph(String),
    Svg(Arc<SvgIcon>),
    SvgStroke { icon: Arc<SvgIcon>, width: f32 },
}

impl ActivityIcon {
    pub(super) fn same_presentation(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Ref(a), Self::Ref(b)) => a == b,
            (Self::Glyph(a), Self::Glyph(b)) => a == b,
            (Self::Svg(a), Self::Svg(b)) => Arc::ptr_eq(a, b),
            (Self::SvgStroke { icon: a, width: aw }, Self::SvgStroke { icon: b, width: bw }) => {
                Arc::ptr_eq(a, b) && aw == bw
            }
            _ => false,
        }
    }
    pub fn reference(icon: IconRef) -> Self {
        Self::Ref(icon)
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        match self {
            Self::Ref(icon) => Some(icon),
            _ => None,
        }
    }

    pub(crate) fn collect_icon_request(
        &self,
        collector: &mut IconRequestCollector,
        rect: Rect,
        size: f32,
    ) {
        if let Self::Ref(icon) = self {
            collector.request(
                icon,
                Rect::from_center_size((rect.min + rect.max) * 0.5, Vec2::splat(size)),
            );
        }
    }

    pub fn glyph(value: impl Into<String>) -> Self {
        Self::Glyph(value.into())
    }

    pub fn svg(icon: Arc<SvgIcon>) -> Self {
        Self::Svg(icon)
    }

    pub fn svg_stroke(icon: Arc<SvgIcon>, width: f32) -> Self {
        Self::SvgStroke {
            icon,
            width: width.max(0.1),
        }
    }

    pub(crate) fn render(&self, renderer: &mut Renderer, rect: Rect, size: f32, color: Color32) {
        let icon_rect = Rect::from_center_size((rect.min + rect.max) * 0.5, Vec2::splat(size));
        match self {
            Self::Ref(icon) => renderer.draw_icon(icon, icon_rect, color),
            Self::Glyph(symbol) => {
                let mut layout = renderer.layout_text(symbol, size, Vec2::ZERO, None);
                let offset = (icon_rect.min + icon_rect.max) * 0.5
                    - (layout.bounds.min + layout.bounds.max) * 0.5;
                for glyph in &mut layout.glyphs {
                    glyph.rect =
                        Rect::from_min_max(glyph.rect.min + offset, glyph.rect.max + offset);
                }
                layout.bounds =
                    Rect::from_min_max(layout.bounds.min + offset, layout.bounds.max + offset);
                renderer
                    .draw_text_layout(&layout, color)
                    .expect("layout created by this renderer");
            }
            Self::Svg(svg) => {
                let _ = renderer.draw_svg_icon(
                    svg,
                    icon_rect,
                    SvgIconOptions {
                        fill: Some(color),
                        ..SvgIconOptions::default()
                    },
                );
            }
            Self::SvgStroke { icon, width } => {
                let _ = renderer.draw_svg_icon(
                    icon,
                    icon_rect,
                    SvgIconOptions {
                        fill: None,
                        stroke_color: Some(color),
                        stroke_width: Some((*width).max(0.1)),
                        ..SvgIconOptions::default()
                    },
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityBadge {
    Dot,
    Count(u64),
}

#[derive(Clone, Debug)]
pub struct ActivityItem {
    pub key: String,
    pub label: String,
    pub keybinding: Option<String>,
    pub icon: ActivityIcon,
    pub badge: Option<ActivityBadge>,
    pub group: ActivityGroup,
    pub target: ActivityTarget,
    pub enabled: bool,
    pub visible: bool,
    pub pinned: bool,
    pub order: i32,
}

impl ActivityItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>, icon: ActivityIcon) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            keybinding: None,
            icon,
            badge: None,
            group: ActivityGroup::Primary,
            target: ActivityTarget::PrimarySideBar,
            enabled: true,
            visible: true,
            pinned: true,
            order: 0,
        }
    }

    pub fn with_group(mut self, group: ActivityGroup) -> Self {
        self.group = group;
        self
    }

    pub fn with_target(mut self, target: ActivityTarget) -> Self {
        self.target = target;
        self
    }

    pub fn with_badge(mut self, badge: ActivityBadge) -> Self {
        self.badge = Some(badge);
        self
    }

    pub fn with_keybinding(mut self, keybinding: impl Into<String>) -> Self {
        self.keybinding = Some(keybinding.into());
        self
    }

    pub fn with_order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ActivityBarState {
    pub active_key: Option<String>,
    pub sidebar_visible: bool,
    pub item_order: Vec<String>,
    pub hidden_items: Vec<String>,
    pub pinned_items: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActivityBarStyle {
    pub width: f32,
    pub item_height: f32,
    pub icon_size: f32,
    pub indicator_width: f32,
    pub background: Color32,
    pub hover_background: Color32,
    pub pressed_background: Color32,
    pub active_foreground: Color32,
    pub inactive_foreground: Color32,
    pub disabled_foreground: Color32,
    pub indicator: Color32,
    pub focus: Color32,
    pub badge_background: Color32,
    pub badge_foreground: Color32,
    pub popup_background: Color32,
    pub popup_hover: Color32,
    pub popup_border: Color32,
    pub popup_text: Color32,
}

impl ActivityBarStyle {
    pub fn from_theme(theme: &eui::Theme) -> Self {
        let active = theme.palette.accent;
        Self {
            width: 48.0,
            item_height: 48.0,
            icon_size: 24.0,
            indicator_width: 2.0,
            background: match theme.mode {
                eui::ThemeMode::Dark => theme.palette.field,
                eui::ThemeMode::Light => theme.palette.surface,
            },
            hover_background: theme.palette.elevated,
            pressed_background: theme.palette.field,
            active_foreground: active,
            inactive_foreground: theme.palette.muted,
            disabled_foreground: Color32::from_rgba_unmultiplied(
                theme.palette.muted.r(),
                theme.palette.muted.g(),
                theme.palette.muted.b(),
                90,
            ),
            indicator: active,
            focus: theme.palette.accent,
            badge_background: theme.palette.accent,
            badge_foreground: theme.palette.on_accent,
            popup_background: theme.palette.elevated,
            popup_hover: theme.palette.surface,
            popup_border: theme.palette.border,
            popup_text: theme.palette.text,
        }
    }
}

impl Default for ActivityBarStyle {
    fn default() -> Self {
        Self::from_theme(&eui::Theme::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActivityBarStylePatch {
    pub width: Option<f32>,
    pub item_height: Option<f32>,
    pub icon_size: Option<f32>,
}

impl ActivityBarStylePatch {
    pub(super) fn apply_to(self, style: &mut ActivityBarStyle) {
        if let Some(value) = self.width {
            style.width = value;
        }
        if let Some(value) = self.item_height {
            style.item_height = value;
        }
        if let Some(value) = self.icon_size {
            style.icon_size = value;
        }
    }

    pub(super) fn merge(&mut self, newer: Self) {
        if newer.width.is_some() {
            self.width = newer.width;
        }
        if newer.item_height.is_some() {
            self.item_height = newer.item_height;
        }
        if newer.icon_size.is_some() {
            self.icon_size = newer.icon_size;
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum ActivityPopup {
    Overflow,
    Context { key: String },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ActivityDragCandidate {
    pub(super) index: usize,
    pub(super) origin: Vec2,
}

#[derive(Clone, Debug)]
pub(super) struct ActivityDrag {
    pub(super) index: usize,
    pub(super) key: String,
    pub(super) label: String,
    pub(super) position: Vec2,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ActivityDropTarget {
    pub(super) index: usize,
    pub(super) marker_y: f32,
}

