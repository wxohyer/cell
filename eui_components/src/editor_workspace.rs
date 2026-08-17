use eui::{Renderer, StrokeStyle, Widget, WidgetId, WidgetInvalidation, WidgetRef};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::theme::srgb;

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
    pub left_width: f32,
    pub compact_left_width: f32,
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
        Self {
            preferred_size: Vec2::new(1440.0, 900.0),
            menu_height: 24.0,
            shell_height: 62.0,
            tab_height: 28.0,
            status_height: 22.0,
            compact_breakpoint: 1200.0,
            left_width: 232.0,
            compact_left_width: 210.0,
            right_width: 320.0,
            compact_right_width: 290.0,
            background: srgb(18, 18, 18),
            chrome_background: srgb(32, 32, 32),
            panel_background: srgb(27, 27, 27),
            center_background: srgb(20, 20, 20),
            border: srgb(52, 52, 52),
            accent: srgb(22, 139, 210),
            text: srgb(210, 210, 210),
            muted_text: srgb(141, 141, 141),
            target_text: srgb(112, 188, 132),
        }
    }
}

pub struct EditorWorkspaceShell {
    id: WidgetId,
    bounds: Rect,
    style: EditorWorkspaceShellStyle,
    chrome: WorkspaceChrome,
    left: WorkspacePane,
    center: WorkspacePane,
    right: WorkspacePane,
    header_action: Option<WidgetRef>,
    center_accessory: Option<WidgetRef>,
    overlay: Option<WidgetRef>,
    modal: Option<WidgetRef>,
    dirty: bool,
}

impl EditorWorkspaceShell {
    pub fn new(left: WorkspacePane, center: WorkspacePane, right: WorkspacePane) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: EditorWorkspaceShellStyle::default(),
            chrome: WorkspaceChrome::default(),
            left,
            center,
            right,
            header_action: None,
            center_accessory: None,
            overlay: None,
            modal: None,
            dirty: true,
        }
    }

    pub fn with_style(mut self, style: EditorWorkspaceShellStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_chrome(mut self, chrome: WorkspaceChrome) -> Self {
        self.chrome = chrome;
        self
    }

    pub fn set_header_action(&mut self, action: Option<WidgetRef>) {
        self.header_action = action;
        self.dirty = true;
    }

    pub fn set_center_accessory(&mut self, accessory: Option<WidgetRef>) {
        self.center_accessory = accessory;
        self.dirty = true;
    }

    pub fn set_overlay(&mut self, overlay: Option<WidgetRef>) {
        self.overlay = overlay;
        self.dirty = true;
    }

    pub fn set_modal(&mut self, modal: Option<WidgetRef>) {
        self.modal = modal;
        self.dirty = true;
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
        self.dirty = true;
        &mut self.style
    }

    fn pane_widths(&self, width: f32) -> (f32, f32) {
        if width < self.style.compact_breakpoint {
            (
                self.style.compact_left_width,
                self.style.compact_right_width,
            )
        } else {
            (self.style.left_width, self.style.right_width)
        }
    }

    fn children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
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
        let (left_width, right_width) = self.pane_widths(max_size.x);
        let content_top = origin.y + self.style.shell_height;
        let pane_top = content_top + self.style.tab_height;
        let content_bottom = origin.y + max_size.y - self.style.status_height;
        let center_left = origin.x + left_width;
        let center_right = origin.x + max_size.x - right_width;
        let center_width = (center_right - center_left).max(320.0);

        self.left.content_mut().layout(
            Vec2::new(origin.x, pane_top),
            Vec2::new(left_width, (content_bottom - pane_top).max(0.0)),
        );
        self.center.content_mut().layout(
            Vec2::new(center_left, pane_top),
            Vec2::new(center_width, (content_bottom - pane_top).max(0.0)),
        );
        self.right.content_mut().layout(
            Vec2::new(center_right, pane_top),
            Vec2::new(right_width, (content_bottom - pane_top).max(0.0)),
        );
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
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let (left_width, right_width) = self.pane_widths(self.bounds.width());
        let content_top = self.bounds.min.y + self.style.shell_height;
        let pane_top = content_top + self.style.tab_height;
        let content_bottom = self.bounds.max.y - self.style.status_height;
        let center_left = self.bounds.min.x + left_width;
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
            Some(srgb(21, 21, 21)),
            None,
        );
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
        for (left, width) in [
            (self.bounds.min.x, self.left.tab_width),
            (center_left, self.center.tab_width),
            (center_right, self.right.tab_width),
        ] {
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
        for (x, title) in [
            (self.bounds.min.x, &self.left.title),
            (center_left, &self.center.title),
            (center_right, &self.right.title),
        ] {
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

    fn is_dirty(&self) -> bool {
        if self.dirty {
            return true;
        }
        let mut dirty = false;
        self.children(&mut |child| dirty |= child.is_dirty());
        dirty
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.children_mut(&mut |child| child.mark_clean());
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.children(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.children_mut(visitor);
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
    use eui::{Label, Widget};

    use super::*;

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
}
