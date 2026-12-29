use eui::WidgetSurface;
use eui::{
    CursorIcon, EventContext, PointerButton, PointerEvent, PointerEventKind, Renderer, StrokeStyle,
    Theme, UiAction, UiActionKind, UiActionValue, UiDockRegion, UiEvent, UiEventKind, UiEventPhase,
    Widget, WidgetId, WidgetInvalidation, WidgetRef, WidgetUpdate, WidgetVisibility,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{ActivityBar, SideBarHost};

pub struct WorkspacePane {
    pub title: String,
    pub tab_width: f32,
    content: WidgetRef,
}

impl WorkspacePane {
    pub fn new(title: impl Into<String>, content: WidgetRef) -> Self {
        Self {
            title: title.into(),
            tab_width: 96.0,
            content,
        }
    }

    pub fn with_tab_width(mut self, width: f32) -> Self {
        self.tab_width = width.max(0.0);
        self
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceChrome {
    pub menu_text: String,
    pub title: String,
    pub target: String,
    pub status_left: String,
    pub status_right: String,
}

impl Default for WorkspaceChrome {
    fn default() -> Self {
        Self {
            menu_text: "File    Edit    Window    Tools    Help".to_owned(),
            title: "Cell Workspace".to_owned(),
            target: String::new(),
            status_left: String::new(),
            status_right: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorWorkspaceShellStyle {
    pub preferred_size: Vec2,
    pub menu_height: f32,
    pub shell_height: f32,
    pub tab_height: f32,
    pub status_height: f32,
    pub compact_breakpoint: f32,
    pub activity_bar_width: f32,
    pub left_width: f32,
    pub compact_left_width: f32,
    pub left_min_width: f32,
    pub left_max_width: f32,
    pub splitter_size: f32,
    pub splitter_hit_extend: f32,
    pub splitter_color: Color32,
    pub splitter_hover_color: Color32,
    pub splitter_active_color: Color32,
    pub right_width: f32,
    pub compact_right_width: f32,
    pub background: Color32,
    pub chrome_background: Color32,
    pub panel_background: Color32,
    pub center_background: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub text: Color32,
    pub muted_text: Color32,
    pub target_text: Color32,
}

impl Default for EditorWorkspaceShellStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl EditorWorkspaceShellStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            preferred_size: Vec2::new(1440.0, 900.0),
            menu_height: 24.0,
            shell_height: 62.0,
            tab_height: 28.0,
            status_height: 22.0,
            compact_breakpoint: 1200.0,
            activity_bar_width: 48.0,
            left_width: 232.0,
            compact_left_width: 210.0,
            left_min_width: 160.0,
            left_max_width: 480.0,
            splitter_size: 4.0,
            splitter_hit_extend: 3.0,
            splitter_color: theme.palette.border,
            splitter_hover_color: theme.palette.accent,
            splitter_active_color: theme.palette.accent,
            right_width: 320.0,
            compact_right_width: 290.0,
            background: theme.palette.canvas,
            chrome_background: theme.palette.surface,
            panel_background: theme.palette.surface,
            center_background: theme.palette.canvas,
            border: theme.palette.border,
            accent: theme.palette.accent,
            text: theme.palette.text,
            muted_text: theme.palette.muted,
            target_text: theme.palette.success,
        }
    }
}

#[derive(Clone, Copy)]
struct SidebarDrag {
    grab_offset: f32,
    original_width: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditorWorkspaceShellStylePatch {
    pub menu_height: Option<f32>,
    pub shell_height: Option<f32>,
    pub tab_height: Option<f32>,
    pub status_height: Option<f32>,
    pub left_width: Option<f32>,
    pub right_width: Option<f32>,
    pub splitter_size: Option<f32>,
    pub background: Option<Color32>,
    pub chrome_background: Option<Color32>,
    pub border: Option<Color32>,
}

impl EditorWorkspaceShellStylePatch {
    pub(crate) fn apply_to(self, style: &mut EditorWorkspaceShellStyle) {
        if let Some(value) = self.menu_height {
            style.menu_height = value.max(0.0);
        }
        if let Some(value) = self.shell_height {
            style.shell_height = value.max(0.0);
        }
        if let Some(value) = self.tab_height {
            style.tab_height = value.max(20.0);
        }
        if let Some(value) = self.status_height {
            style.status_height = value.max(0.0);
        }
        if let Some(value) = self.left_width {
            style.left_width = value.max(120.0);
        }
        if let Some(value) = self.right_width {
            style.right_width = value.max(120.0);
        }
        if let Some(value) = self.splitter_size {
            style.splitter_size = value.max(1.0);
        }
        if let Some(value) = self.background {
            style.background = value;
        }
        if let Some(value) = self.chrome_background {
            style.chrome_background = value;
        }
        if let Some(value) = self.border {
            style.border = value;
        }
    }

    pub(crate) fn merge(&mut self, newer: Self) {
        if newer.menu_height.is_some() {
            self.menu_height = newer.menu_height;
        }
        if newer.shell_height.is_some() {
            self.shell_height = newer.shell_height;
        }
        if newer.tab_height.is_some() {
            self.tab_height = newer.tab_height;
        }
        if newer.status_height.is_some() {
            self.status_height = newer.status_height;
        }
        if newer.left_width.is_some() {
            self.left_width = newer.left_width;
        }
        if newer.right_width.is_some() {
            self.right_width = newer.right_width;
        }
        if newer.splitter_size.is_some() {
            self.splitter_size = newer.splitter_size;
        }
        if newer.background.is_some() {
            self.background = newer.background;
        }
        if newer.chrome_background.is_some() {
            self.chrome_background = newer.chrome_background;
        }
        if newer.border.is_some() {
            self.border = newer.border;
        }
    }
}

pub struct EditorWorkspaceShell {
    id: WidgetId,
    bounds: Rect,
    style: EditorWorkspaceShellStyle,
    style_patch: EditorWorkspaceShellStylePatch,
    chrome: WorkspaceChrome,
    left: WorkspacePane,
    activity_bar: Option<WidgetRef>,
    left_width_override: Option<f32>,
    side_splitter_bounds: Rect,
    side_splitter_hovered: bool,
    sidebar_drag: Option<SidebarDrag>,
    center: WorkspacePane,
    right: WorkspacePane,
    header_action: Option<WidgetRef>,
    center_accessory: Option<WidgetRef>,
    overlay: Option<WidgetRef>,
    modal: Option<WidgetRef>,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl EditorWorkspaceShell {
    pub fn new(left: WorkspacePane, center: WorkspacePane, right: WorkspacePane) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: EditorWorkspaceShellStyle::default(),
            style_patch: EditorWorkspaceShellStylePatch::default(),
            chrome: WorkspaceChrome::default(),
            left,
            activity_bar: None,
            left_width_override: None,
            side_splitter_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            side_splitter_hovered: false,
            sidebar_drag: None,
            center,
            right,
            header_action: None,
            center_accessory: None,
            overlay: None,
            modal: None,
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn with_style(mut self, style: EditorWorkspaceShellStyle) -> Self {
        self.style = style;
        self.theme_managed = false;
        self
    }

    pub(crate) fn declarative_patch_state(&self) -> (EditorWorkspaceShellStylePatch, bool) {
        (self.style_patch, !self.theme_managed)
    }

    pub fn apply_style_patch(&mut self, patch: EditorWorkspaceShellStylePatch) {
        self.style_patch.merge(patch);
        patch.apply_to(&mut self.style);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn with_chrome(mut self, chrome: WorkspaceChrome) -> Self {
        self.chrome = chrome;
        self
    }

    pub fn set_header_action(&mut self, action: Option<WidgetRef>) {
        self.header_action = action;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_activity_bar(&mut self, activity_bar: Option<WidgetRef>) {
        self.activity_bar = activity_bar;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_center_accessory(&mut self, accessory: Option<WidgetRef>) {
        self.center_accessory = accessory;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_overlay(&mut self, overlay: Option<WidgetRef>) {
        self.overlay = overlay;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn set_modal(&mut self, modal: Option<WidgetRef>) {
        self.modal = modal;
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn chrome(&self) -> &WorkspaceChrome {
        &self.chrome
    }

    pub fn chrome_mut(&mut self) -> &mut WorkspaceChrome {
        self.dirty = true;
        &mut self.chrome
    }

    pub fn style(&self) -> &EditorWorkspaceShellStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut EditorWorkspaceShellStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn pane_widths(&self, width: f32) -> (f32, f32) {
        let (left, right) = if width < self.style.compact_breakpoint {
            (
                self.style.compact_left_width,
                self.style.compact_right_width,
            )
        } else {
            (self.style.left_width, self.style.right_width)
        };
        (
            self.left_width_override
                .unwrap_or(left)
                .clamp(self.style.left_min_width, self.style.left_max_width),
            right,
        )
    }

    fn side_splitter_hit_bounds(&self) -> Rect {
        Rect::from_min_max(
            self.side_splitter_bounds.min,
            Vec2::new(
                self.side_splitter_bounds.max.x + self.style.splitter_hit_extend,
                self.side_splitter_bounds.max.y,
            ),
        )
    }

    fn set_sidebar_width(&mut self, width: Option<f32>) -> WidgetUpdate {
        let previous = self.pane_widths(self.bounds.width()).0;
        self.left_width_override = width;
        let size = self.pane_widths(self.bounds.width()).0;
        if (size - previous).abs() <= f32::EPSILON {
            return WidgetUpdate::default();
        }
        self.dirty = true;
        self.layout_dirty = true;
        WidgetUpdate {
            layout_requested: true,
            ..WidgetUpdate::default().with_action(
                UiAction::new(self.id, UiActionKind::Resized).with_value(UiActionValue::DockSize {
                    region: UiDockRegion::Left,
                    size,
                }),
            )
        }
    }

    fn update_side_splitter(&mut self, pointer: &PointerEvent) -> WidgetUpdate {
        let hit = !matches!(
            pointer.kind,
            PointerEventKind::Cancel | PointerEventKind::Leave
        ) && self.captures_pointer_before_children(pointer.position);
        if self.side_splitter_hovered != hit {
            self.side_splitter_hovered = hit;
            self.dirty = true;
        }
        let mut output = WidgetUpdate::default();
        match pointer.kind {
            PointerEventKind::Down if hit && self.sidebar_drag.is_none() => {
                self.sidebar_drag = Some(SidebarDrag {
                    grab_offset: pointer.position.x - self.side_splitter_bounds.min.x,
                    original_width: self.left_width_override,
                });
                self.dirty = true;
            }
            PointerEventKind::Move | PointerEventKind::Up => {
                if let Some(drag) = self.sidebar_drag
                    && (pointer.pressed || pointer.kind == PointerEventKind::Up)
                    && pointer.position.x.is_finite()
                {
                    let activity_width = self
                        .activity_bar
                        .as_ref()
                        .map(|_| self.style.activity_bar_width)
                        .unwrap_or(0.);
                    let width = (pointer.position.x
                        - self.bounds.min.x
                        - activity_width
                        - drag.grab_offset)
                        .clamp(self.style.left_min_width, self.style.left_max_width);
                    if (self.pane_widths(self.bounds.width()).0 - width).abs() > f32::EPSILON {
                        output = self.set_sidebar_width(Some(width));
                    }
                }
                if pointer.kind == PointerEventKind::Up && self.sidebar_drag.take().is_some() {
                    self.dirty = true;
                }
            }
            PointerEventKind::Cancel => {
                if let Some(drag) = self.sidebar_drag.take() {
                    output = self.set_sidebar_width(drag.original_width);
                    self.dirty = true;
                }
            }
            _ => {}
        }
        if hit || self.sidebar_drag.is_some() {
            output.cursor_icon = Some(CursorIcon::EwResize);
        }
        output
    }

    fn sync_activity_navigation(&mut self) -> bool {
        let Some(activity) = self
            .activity_bar
            .as_ref()
            .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
        else {
            return false;
        };
        let active_key = activity.active_key().map(str::to_owned);
        let visible = activity.sidebar_visible();
        let Some(sidebar) = self
            .left
            .content_mut()
            .as_any_mut()
            .downcast_mut::<SideBarHost>()
        else {
            return false;
        };
        let mut changed = sidebar.is_visible() != visible;
        sidebar.set_visible(visible);
        if let Some(key) = active_key {
            changed |= sidebar.active_key() != Some(key.as_str());
            sidebar.set_active_key(&key);
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        changed
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(activity_bar) = &self.activity_bar {
            visitor(activity_bar.as_ref());
        }
        visitor(self.left.content());
        visitor(self.center.content());
        visitor(self.right.content());
        if let Some(child) = &self.header_action {
            visitor(child.as_ref());
        }
        if let Some(child) = &self.center_accessory {
            visitor(child.as_ref());
        }
        if let Some(child) = &self.overlay {
            visitor(child.as_ref());
        }
        if let Some(child) = &self.modal {
            visitor(child.as_ref());
        }
    }

    fn children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(activity_bar) = &mut self.activity_bar {
            visitor(activity_bar.as_mut());
        }
        visitor(self.left.content_mut());
        visitor(self.center.content_mut());
        visitor(self.right.content_mut());
        if let Some(child) = &mut self.header_action {
            visitor(child.as_mut());
        }
        if let Some(child) = &mut self.center_accessory {
            visitor(child.as_mut());
        }
        if let Some(child) = &mut self.overlay {
            visitor(child.as_mut());
        }
        if let Some(child) = &mut self.modal {
            visitor(child.as_mut());
        }
    }
}

impl Widget for EditorWorkspaceShell {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.preferred_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        let (configured_left_width, right_width) = self.pane_widths(max_size.x);
        let activity_bar_width = self
            .activity_bar
            .as_ref()
            .map(|_| self.style.activity_bar_width)
            .unwrap_or(0.0);
        let left_width = if self.left.content().visibility() == WidgetVisibility::Collapsed {
            0.0
        } else {
            configured_left_width
        };
        let content_top = origin.y + self.style.shell_height;
        let pane_top = content_top + self.style.tab_height;
        let left_owns_title = self.left.content().as_any().is::<SideBarHost>();
        let left_pane_top = if left_owns_title {
            content_top
        } else {
            pane_top
        };
        let content_bottom = origin.y + max_size.y - self.style.status_height;
        let left_origin_x = origin.x + activity_bar_width;
        let center_left = left_origin_x + left_width;
        let splitter_size = if left_width > 0.0 {
            self.style.splitter_size
        } else {
            0.0
        };
        let center_left = center_left + splitter_size;
        let center_right = origin.x + max_size.x - right_width;
        let center_width = (center_right - center_left).max(320.0);

        if left_width > 0.0 {
            self.left.content_mut().layout(
                Vec2::new(left_origin_x, left_pane_top),
                Vec2::new(left_width, (content_bottom - left_pane_top).max(0.0)),
            );
        }
        if let Some(activity_bar) = &mut self.activity_bar {
            activity_bar.layout(
                Vec2::new(origin.x, content_top),
                Vec2::new(activity_bar_width, (content_bottom - content_top).max(0.0)),
            );
        }
        self.side_splitter_bounds = if splitter_size > 0.0 {
            Rect::from_min_max(
                Vec2::new(left_origin_x + left_width, content_top),
                Vec2::new(center_left, content_bottom),
            )
        } else {
            Rect::from_min_max(
                Vec2::new(center_left, content_top),
                Vec2::new(center_left, content_bottom),
            )
        };
        self.center.content_mut().layout(
            Vec2::new(center_left, pane_top),
            Vec2::new(center_width, (content_bottom - pane_top).max(0.0)),
        );
        if right_width > 0.0 {
            self.right.content_mut().layout(
                Vec2::new(center_right, pane_top),
                Vec2::new(right_width, (content_bottom - pane_top).max(0.0)),
            );
        }
        if let Some(action) = &mut self.header_action {
            action.layout(
                Vec2::new(origin.x + max_size.x - 90.0, origin.y + 31.0),
                Vec2::new(78.0, 24.0),
            );
        }
        if let Some(accessory) = &mut self.center_accessory {
            accessory.layout(
                Vec2::new(center_right - 248.0, content_top + 3.0),
                Vec2::new(238.0, 22.0),
            );
        }
        if let Some(overlay) = &mut self.overlay {
            let preferred = overlay.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x.max(0.0)),
                preferred.y.min((content_bottom - content_top).max(0.0)),
            );
            overlay.layout(
                Vec2::new(origin.x + max_size.x - size.x - 12.0, content_top + 12.0),
                size,
            );
        }
        if let Some(modal) = &mut self.modal {
            modal.layout(origin, max_size);
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let (configured_left_width, right_width) = self.pane_widths(self.bounds.width());
        let activity_bar_width = self
            .activity_bar
            .as_ref()
            .map(|_| self.style.activity_bar_width)
            .unwrap_or(0.0);
        let left_width = if self.left.content().visibility() == WidgetVisibility::Collapsed {
            0.0
        } else {
            configured_left_width
        };
        let content_top = self.bounds.min.y + self.style.shell_height;
        let pane_top = content_top + self.style.tab_height;
        let left_owns_title = self.left.content().as_any().is::<SideBarHost>();
        let content_bottom = self.bounds.max.y - self.style.status_height;
        let left_origin_x = self.bounds.min.x + activity_bar_width;
        let center_left = left_origin_x + left_width;
        let splitter_size = if left_width > 0.0 {
            self.style.splitter_size
        } else {
            0.0
        };
        let center_left = center_left + splitter_size;
        let center_right = self.bounds.max.x - right_width;

        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        renderer.draw_rect(
            Rect::from_min_max(
                self.bounds.min,
                Vec2::new(
                    self.bounds.max.x,
                    self.bounds.min.y + self.style.menu_height,
                ),
            ),
            Some(self.style.chrome_background),
            None,
        );
        if splitter_size > 0.0 {
            let splitter_color = if self.sidebar_drag.is_some() {
                self.style.splitter_active_color
            } else if self.side_splitter_hovered {
                self.style.splitter_hover_color
            } else {
                self.style.splitter_color
            };
            renderer.draw_rect(self.side_splitter_bounds, Some(splitter_color), None);
            let center = (self.side_splitter_bounds.min + self.side_splitter_bounds.max) * 0.5;
            let handle_color = if self.sidebar_drag.is_some() || self.side_splitter_hovered {
                self.style.text.with_alpha(210)
            } else {
                self.style.muted_text.with_alpha(170)
            };
            for offset in [-4.5, 0.0, 4.5] {
                renderer.draw_circle(
                    Vec2::new(center.x, center.y + offset),
                    1.2,
                    Some(handle_color),
                    None,
                );
            }
        }
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x,
                    self.bounds.min.y + self.style.menu_height,
                ),
                Vec2::new(self.bounds.max.x, content_top),
            ),
            Some(self.style.chrome_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        for (left, right, background) in [
            (self.bounds.min.x, center_left, self.style.panel_background),
            (center_left, center_right, self.style.center_background),
            (center_right, self.bounds.max.x, self.style.panel_background),
        ] {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left, content_top),
                    Vec2::new(right, content_bottom),
                ),
                Some(background),
                Some(StrokeStyle::new(self.style.border, 1.0)),
            );
            renderer.draw_rect(
                Rect::from_min_max(Vec2::new(left, content_top), Vec2::new(right, pane_top)),
                Some(self.style.chrome_background),
                Some(StrokeStyle::new(self.style.border, 1.0)),
            );
        }
        renderer.draw_rect(
            Rect::from_min_max(
                Vec2::new(self.bounds.min.x, content_bottom),
                self.bounds.max,
            ),
            Some(self.style.chrome_background),
            Some(StrokeStyle::new(self.style.border, 1.0)),
        );
        let mut active_tabs = vec![
            (center_left, self.center.tab_width),
            (center_right, self.right.tab_width),
        ];
        if !left_owns_title {
            active_tabs.insert(0, (left_origin_x, self.left.tab_width));
        }
        for (left, width) in active_tabs {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(left, pane_top - 1.0),
                    Vec2::new(left + width, pane_top),
                ),
                Some(self.style.accent),
                None,
            );
        }

        renderer.draw_text(
            self.bounds.min + Vec2::new(12.0, 7.0),
            &self.chrome.menu_text,
            self.style.muted_text,
            10.0,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 42.0, self.bounds.min.y + 7.0),
            "Cell",
            self.style.muted_text,
            9.5,
            None,
        );
        renderer.draw_rounded_rect(
            Rect::from_min_max(
                self.bounds.min + Vec2::new(10.0, 32.0),
                self.bounds.min + Vec2::new(32.0, 54.0),
            ),
            CornerRadii::same(2.0),
            Some(self.style.accent),
            None,
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(14.0, 38.0),
            ">_",
            self.style.background,
            10.5,
            None,
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(42.0, 38.0),
            &self.chrome.title,
            self.style.text,
            12.5,
            None,
        );
        if !self.chrome.target.is_empty() {
            renderer.draw_text(
                self.bounds.min + Vec2::new(185.0, 39.0),
                &self.chrome.target,
                self.style.target_text,
                10.0,
                None,
            );
        }
        let mut pane_titles = vec![
            (center_left, &self.center.title),
            (center_right, &self.right.title),
        ];
        if !left_owns_title {
            pane_titles.insert(0, (left_origin_x, &self.left.title));
        }
        for (x, title) in pane_titles {
            renderer.draw_text(
                Vec2::new(x + 10.0, content_top + 8.0),
                title,
                self.style.text,
                11.0,
                None,
            );
        }
        renderer.draw_text(
            Vec2::new(self.bounds.min.x + 10.0, content_bottom + 6.0),
            &self.chrome.status_left,
            self.style.muted_text,
            9.5,
            None,
        );
        renderer.draw_text(
            Vec2::new(self.bounds.max.x - 178.0, content_bottom + 6.0),
            &self.chrome.status_right,
            self.style.muted_text,
            9.5,
            None,
        );

        if let Some(activity_bar) = &self.activity_bar {
            renderer.render_widget(activity_bar.as_ref());
        }
        renderer.render_widget(self.left.content());
        renderer.render_widget(self.center.content());
        renderer.render_widget(self.right.content());
        if let Some(child) = &self.header_action {
            renderer.render_widget(child.as_ref());
        }
        if let Some(child) = &self.center_accessory {
            renderer.render_widget(child.as_ref());
        }
        if let Some(child) = &self.overlay {
            renderer.render_widget(child.as_ref());
        }
        if let Some(child) = &self.modal {
            renderer.render_widget(child.as_ref());
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, _event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &_event.kind
            && pointer.button == PointerButton::Primary
        {
            let was_dragging = self.sidebar_drag.is_some();
            ctx.apply_widget_update(self.update_side_splitter(pointer));
            if !was_dragging && self.sidebar_drag.is_some() {
                ctx.capture_pointer();
            } else if was_dragging && self.sidebar_drag.is_none() {
                ctx.release_pointer();
            }
        } else if ctx.phase() == UiEventPhase::Bubble && self.sync_activity_navigation() {
            ctx.request_layout();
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
        self.layout_dirty = false;
        self.children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = EditorWorkspaceShellStyle::from_theme(theme);
            self.style_patch.apply_to(&mut self.style);
            self.dirty = true;
            self.layout_dirty = true;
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
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for EditorWorkspaceShell {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.side_splitter_bounds.width() > 0.0
            && rect_contains(self.side_splitter_hit_bounds(), position)
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use eui::{Label, Widget};

    use super::*;

    fn pointer(kind: PointerEventKind, position: Vec2, pressed: bool) -> PointerEvent {
        PointerEvent {
            kind,
            position,
            pressed,
            button: PointerButton::Primary,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn refresh_audit_status_and_splitter_hover_paint_but_resize_relayouts_panes() {
        let center = Label::new("center");
        let center_id = center.id();
        let shell = EditorWorkspaceShell::new(
            WorkspacePane::new("Left", Box::new(Label::new("left"))),
            WorkspacePane::new("Center", Box::new(center)),
            WorkspacePane::new("Right", Box::new(Label::new("right"))),
        );
        let id = shell.id();
        let size = Vec2::new(1000., 700.);
        let mut scene = eui::UiScene::new(shell);
        scene.update(size, eui::UiInput::default());
        let before = scene.with_widget(center_id, Widget::bounds).unwrap();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<EditorWorkspaceShell>()
                .unwrap()
                .chrome_mut()
                .status_left = "latest status".into();
        });
        let status = scene.update(size, eui::UiInput::default());
        assert_eq!(status.timings.layout_passes, 0);
        assert!(status.mesh_changed);
        let start = scene
            .with_widget(id, |widget| {
                let shell = widget
                    .as_any()
                    .downcast_ref::<EditorWorkspaceShell>()
                    .unwrap();
                (shell.side_splitter_bounds.min + shell.side_splitter_bounds.max) * 0.5
            })
            .unwrap();
        scene.with_widget_mut_preserving_structure(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<EditorWorkspaceShell>()
                .unwrap()
                .update_side_splitter(&pointer(PointerEventKind::Move, start, false));
        });
        let hover = scene.update(size, eui::UiInput::default());
        assert_eq!(hover.timings.layout_passes, 0);
        assert!(hover.mesh_changed);
        assert_eq!(scene.with_widget(center_id, Widget::bounds), Some(before));
        for (kind, delta) in [(PointerEventKind::Down, 0.), (PointerEventKind::Move, 80.)] {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<EditorWorkspaceShell>()
                    .unwrap()
                    .update_side_splitter(&pointer(kind, start + Vec2::new(delta, 0.), true));
            });
            let resized = scene.update(size, eui::UiInput::default());
            if delta > 0. {
                assert_eq!(resized.timings.layout_passes, 1);
            }
        }
        assert!(scene.with_widget(center_id, Widget::bounds).unwrap().min.x > before.min.x);
    }

    #[test]
    fn shell_places_three_panes_and_overlay_in_the_widget_tree() {
        let left = Label::new("left");
        let left_id = left.id();
        let center = Label::new("center");
        let center_id = center.id();
        let right = Label::new("right");
        let right_id = right.id();
        let overlay = Label::new("overlay");
        let overlay_id = overlay.id();
        let mut shell = EditorWorkspaceShell::new(
            WorkspacePane::new("Left", Box::new(left)),
            WorkspacePane::new("Center", Box::new(center)),
            WorkspacePane::new("Right", Box::new(right)),
        );
        shell.set_overlay(Some(Box::new(overlay)));
        shell.layout(Vec2::ZERO, Vec2::new(1440.0, 900.0));

        let mut ids = Vec::new();
        shell.visit_children(&mut |child| ids.push(child.id()));
        assert!(ids.contains(&left_id));
        assert!(ids.contains(&center_id));
        assert!(ids.contains(&right_id));
        assert!(ids.contains(&overlay_id));
    }

    #[test]
    fn shell_synchronizes_activity_selection_and_sidebar_visibility() {
        let mut sidebar = SideBarHost::new();
        sidebar.add_page("explorer", "EXPLORER", Box::new(Label::new("files")));
        sidebar.add_page("search", "SEARCH", Box::new(Label::new("results")));
        let mut activity = ActivityBar::new();
        activity.add_item(crate::ActivityItem::new(
            "explorer",
            "Explorer",
            crate::ActivityIcon::glyph("E"),
        ));
        activity.add_item(crate::ActivityItem::new(
            "search",
            "Search",
            crate::ActivityIcon::glyph("S"),
        ));
        activity.set_active_key(Some("search"));
        activity.set_sidebar_visible(false);

        let mut shell = EditorWorkspaceShell::new(
            WorkspacePane::new("Explorer", Box::new(sidebar)),
            WorkspacePane::new("Editor", Box::new(Label::new("editor"))),
            WorkspacePane::new("Inspector", Box::new(Label::new("inspector"))),
        );
        shell.set_activity_bar(Some(Box::new(activity)));

        assert!(shell.sync_activity_navigation());
        let sidebar = shell
            .left
            .content()
            .as_any()
            .downcast_ref::<SideBarHost>()
            .unwrap();
        assert_eq!(sidebar.active_key(), Some("search"));
        assert!(!sidebar.is_visible());
    }

    #[test]
    fn shell_splitter_resizes_the_sidebar_and_reports_the_clamped_width() {
        let mut shell = EditorWorkspaceShell::new(
            WorkspacePane::new("Explorer", Box::new(Label::new("files"))),
            WorkspacePane::new("Editor", Box::new(Label::new("editor"))),
            WorkspacePane::new("Inspector", Box::new(Label::new("inspector"))),
        );
        shell.layout(Vec2::ZERO, Vec2::new(1000.0, 700.0));
        let start = (shell.side_splitter_bounds.min + shell.side_splitter_bounds.max) * 0.5;
        let end = start + Vec2::new(80., 0.);
        // Crossing the bar with an already pressed button must leave the sidebar alone.
        shell.update_side_splitter(&pointer(PointerEventKind::Move, start, true));
        assert!(shell.sidebar_drag.is_none());
        shell.update_side_splitter(&pointer(PointerEventKind::Down, start, true));
        let moved = shell.update_side_splitter(&pointer(PointerEventKind::Move, end, true));
        assert_eq!(moved.cursor_icon, Some(CursorIcon::EwResize));
        let cancelled = shell.update_side_splitter(&pointer(PointerEventKind::Cancel, end, false));
        assert!(shell.sidebar_drag.is_none());
        assert!(shell.left_width_override.is_none());
        assert!(cancelled.layout_requested);
        assert!(
            shell
                .update_side_splitter(&pointer(PointerEventKind::Up, end, false))
                .actions
                .is_empty()
        );
        shell.update_side_splitter(&pointer(PointerEventKind::Down, start, true));
        let output = shell.update_side_splitter(&pointer(PointerEventKind::Up, end, false));
        assert!(shell.sidebar_drag.is_none());
        assert!(shell.left_width_override.is_some_and(|width| width > 232.0));
        assert_eq!(output.actions[0].kind, UiActionKind::Resized);
        assert_eq!(
            shell.left_width_override,
            Some(shell.style.compact_left_width + 80.)
        );
    }
}
