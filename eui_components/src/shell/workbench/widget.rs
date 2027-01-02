use super::WorkbenchSplitterStyle;
use eui::OverlayWidget;
use eui::widgets::widget::text_measure::active_font_measurement_stamp;
use eui::{
    CursorIcon, EventContext, EventState, IconRequestCollector, OverlayDescriptor,
    OverlayDismissPolicy, OverlayKind, OverlayPointerPolicy, PointerButton, PointerEventKind,
    Renderer, Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiKey,
    Widget, WidgetId, WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};

use crate::{ActivityBar, SideBarHeaderAction, SideBarHost};
use super::types::{
    SideBarPageDragCandidate, SideBarPageDragOutcome, SideBarSlot, WorkbenchGeometry,
    WorkbenchRegion, WorkbenchSide, WorkbenchStyle, color32_to_rgba, rect_contains, rect_xywh,
    zero_at, zero_rect,
};
use super::{Workbench, arrange_region};

#[derive(Clone, Copy)]
enum BoundedWorkbenchChild {
    Title,
    Exclusive,
    Auxiliary(WorkbenchRegion),
    Activity,
    Primary,
    Editor,
    Secondary,
    Panel,
    Bottom,
    Overlay,
    Modal,
}
impl Workbench {
    fn bounded_child_slot(&self, index: usize) -> Option<BoundedWorkbenchChild> {
        use BoundedWorkbenchChild::*;
        let mut slots = [None; 10];
        if self.exclusive_body.is_some() {
            slots[0] = Some(Title);
            slots[1] = Some(Exclusive);
            for (slot, region) in slots[2..].iter_mut().zip(self.visible_exclusive_regions()) {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0. && bounds.height() > 0. {
                    *slot = Some(Auxiliary(region));
                }
            }
        } else if self.editor_maximized {
            slots[0] = Some(Title);
            slots[1] = Some(Editor);
            slots[2] = self.overlay.is_some().then_some(Overlay);
            slots[3] = self.modal.is_some().then_some(Modal);
        } else {
            slots[0] = self.activity_bar.is_some().then_some(Activity);
            slots[1] = Some(Primary);
            slots[2] = Some(Editor);
            slots[3] = Some(Secondary);
            slots[4] = Some(Panel);
            slots[5] = Some(Title);
            slots[6] = Some(Bottom);
            slots[7] = self.overlay.is_some().then_some(Overlay);
            slots[8] = self.modal.is_some().then_some(Modal);
        }
        slots.into_iter().flatten().nth(index)
    }

    fn render_panel_surface(&self, renderer: &mut Renderer, rect: Rect, fill: Color32) {
        if rect.width() > 0.0 && rect.height() > 0.0 {
            let inst = self
                .style
                .panel_surface_style(fill)
                .build_instance(rect, 1.0, 0.0, Vec2::ZERO, 0.0, 0.0, 0.0, 1.0, false, 0.0);
            renderer.draw_surface(inst);
        }
    }

    fn render_panel_child(&self, renderer: &mut Renderer, rect: Rect, child: &dyn Widget) {
        let radius = self.style.region_corner_radius.max(0.0);
        if rect.width() > 0.0 && rect.height() > 0.0 && radius > 0.0 {
            renderer.render_clipped_rounded(rect, radius, |r| r.render_widget(child));
        } else {
            renderer.render_widget(child);
        }
    }

    fn render_panel_corner_mask(&self, renderer: &mut Renderer, rect: Rect) {
        if rect.width() <= 0.0 || rect.height() <= 0.0 || self.style.background.a() < 255 {
            return;
        }
        let r = self
            .style
            .region_corner_radius
            .max(0.0)
            .min(rect.width() * 0.5)
            .min(rect.height() * 0.5);
        if r <= 0.5 {
            return;
        }
        // Children such as TabView push a tighter inner clip (e.g. content_bounds),
        // which bypasses single-rect rounded clip inheritance. Mask the four outer
        // corner spandrels back to the workbench backdrop before the SDF border draws
        // on top so all four panel corners stay crisp regardless of child clipping.
        let inset = (self.style.region_border_width * 0.5).clamp(0.0, 0.5);
        let r_mask = (r - inset).max(0.0);
        const ARC_STEPS: usize = 12;
        let fill = Some(self.style.background);
        let corners = [
            // Top-left
            (
                Vec2::new(rect.min.x, rect.min.y),
                Vec2::new(rect.min.x + r, rect.min.y + r),
                Vec2::new(rect.min.x, rect.min.y + r),
                Vec2::new(rect.min.x + r, rect.min.y),
                std::f32::consts::PI,
            ),
            // Top-right
            (
                Vec2::new(rect.max.x, rect.min.y),
                Vec2::new(rect.max.x - r, rect.min.y + r),
                Vec2::new(rect.max.x - r, rect.min.y),
                Vec2::new(rect.max.x, rect.min.y + r),
                1.5 * std::f32::consts::PI,
            ),
            // Bottom-right
            (
                Vec2::new(rect.max.x, rect.max.y),
                Vec2::new(rect.max.x - r, rect.max.y - r),
                Vec2::new(rect.max.x, rect.max.y - r),
                Vec2::new(rect.max.x - r, rect.max.y),
                0.0,
            ),
            // Bottom-left
            (
                Vec2::new(rect.min.x, rect.max.y),
                Vec2::new(rect.min.x + r, rect.max.y - r),
                Vec2::new(rect.min.x + r, rect.max.y),
                Vec2::new(rect.min.x, rect.max.y - r),
                std::f32::consts::FRAC_PI_2,
            ),
        ];
        let mut poly = Vec::with_capacity(ARC_STEPS + 4);
        for (corner, center, edge_start, edge_end, start_angle) in corners {
            poly.clear();
            poly.push(corner);
            poly.push(edge_start);
            for step in 0..=ARC_STEPS {
                let t = step as f32 / ARC_STEPS as f32;
                let angle = start_angle + std::f32::consts::FRAC_PI_2 * t;
                poly.push(Vec2::new(
                    center.x + r_mask * angle.cos(),
                    center.y + r_mask * angle.sin(),
                ));
            }
            poly.push(edge_end);
            renderer.draw_polygon_aa(&poly, fill, None);
        }
    }

    fn render_panel_border_surface(&self, renderer: &mut Renderer, rect: Rect) {
        if rect.width() > 0.0 && rect.height() > 0.0 && self.style.region_border_width > 0.0 {
            let inst = self
                .style
                .panel_border_surface_style()
                .build_instance(rect, 1.0, 0.0, Vec2::ZERO, 0.0, 0.0, 0.0, 1.0, false, 0.0);
            renderer.draw_surface(inst);
        }
    }

    fn has_visible_activity_bar(&self) -> bool {
        self.activity_bar.is_some()
            && self.geometry.activity_bar.width() > 0.0
            && self.geometry.activity_bar.height() > 0.0
    }

    fn has_visible_primary_side_bar(&self) -> bool {
        self.geometry.primary_side_bar.width() > 0.0 && self.geometry.primary_side_bar.height() > 0.0
    }

    /// Computes the unified outer frame covering ActivityBar + PrimarySideBar as a single
    /// VS Code-aligned panel when both are visible (or whichever one is currently visible).
    fn primary_frame_rect(&self) -> Rect {
        let has_activity = self.has_visible_activity_bar();
        let has_primary = self.has_visible_primary_side_bar();
        match (has_activity, has_primary) {
            (true, true) => {
                let a = self.geometry.activity_bar;
                let p = self.geometry.primary_side_bar;
                Rect::from_min_max(
                    Vec2::new(a.min.x.min(p.min.x), a.min.y.min(p.min.y)),
                    Vec2::new(a.max.x.max(p.max.x), a.max.y.max(p.max.y)),
                )
            }
            (false, true) => self.geometry.primary_side_bar,
            (true, false) => self.geometry.activity_bar,
            (false, false) => zero_rect(),
        }
    }

    fn render_activity_primary_divider(&self, renderer: &mut Renderer, frame_rect: Rect) {
        let bw = self.style.region_border_width;
        if !self.has_visible_activity_bar() || !self.has_visible_primary_side_bar() || bw <= 0.0 {
            return;
        }
        let (x0, x1) = match self.layout_state.primary_side {
            WorkbenchSide::Left => (
                self.geometry.activity_bar.max.x - bw,
                self.geometry.activity_bar.max.x,
            ),
            WorkbenchSide::Right => (
                self.geometry.activity_bar.min.x,
                self.geometry.activity_bar.min.x + bw,
            ),
        };
        let y0 = frame_rect.min.y + bw;
        let y1 = frame_rect.max.y - bw;
        if y1 > y0 && x1 > x0 {
            renderer.draw_rect(
                Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x1, y1)),
                Some(self.style.border),
                None,
            );
        }
    }

    fn drop_target_surface_style(&self, accent: Color32) -> eui::SurfaceStyle {
        let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 38);
        let mut surface = self.style.panel_surface;
        surface.radii = eui::SurfaceCornerRadii::all(self.style.region_corner_radius.max(0.0));
        surface.fill_color = color32_to_rgba(fill);
        surface.stroke = eui::SurfaceStroke {
            width: 2.0,
            align: eui::StrokeAlign::Inside,
            color: color32_to_rgba(accent),
            gradient_strength: 0.0,
        };
        surface
    }

    fn drag_ghost_surface_style(&self) -> eui::SurfaceStyle {
        let bg = Color32::from_rgba_unmultiplied(
            self.style.side_bar_background.r(),
            self.style.side_bar_background.g(),
            self.style.side_bar_background.b(),
            235,
        );
        let mut surface = self.style.panel_surface;
        surface.radii = eui::SurfaceCornerRadii::all(6.0);
        surface.fill_color = color32_to_rgba(bg);
        surface.stroke = eui::SurfaceStroke {
            width: 1.0,
            align: eui::StrokeAlign::Inside,
            color: color32_to_rgba(self.style.border),
            gradient_strength: 0.0,
        };
        surface.shadow.offset = [0.0, 6.0];
        surface.shadow.blur_radius = 16.0;
        surface.shadow.strength = 88.0 / 255.0;
        surface
    }
}
impl Widget for Workbench {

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
            self.layout_dirty = true;
        }
        if self.exclusive_body.is_some() {
            self.arranged_font = None;
            // Runtime chrome keeps the title bar even when the covered panel was maximized.
            let title_height = self.style.title_bar_height.min(max_size.y.max(0.));
            self.geometry.title_bar = rect_xywh(origin.x, origin.y, max_size.x, title_height);
            self.title_bar
                .layout(self.geometry.title_bar.min, self.geometry.title_bar.size());
            let title = self.geometry.title_bar;
            self.geometry = WorkbenchGeometry::default();
            self.geometry.title_bar = title;
            let content =
                Rect::from_min_max(origin + Vec2::new(0., title_height), origin + max_size);
            let runtime = self.arrange_exclusive_content(content);
            if let Some(body) = self.exclusive_body.as_mut() {
                body.layout(runtime.min, runtime.size());
            }
            return;
        }
        let font = active_font_measurement_stamp();
        // A descendant collapse can request root layout on every animation frame.
        // An unchanged sidebar slot keeps its own settled child geometry.
        let previous = (font.is_some() && self.arranged_font == font).then_some(self.geometry);
        let splitter_previous = previous.filter(|_| self.dragging_splitter.is_some());
        let sidebar_previous = |owner| {
            previous.filter(|_| {
                !eui::layout::layout_request_affects_region(
                    self.id,
                    owner,
                    self.dragging_splitter.is_some(),
                )
            })
        };
        let primary_previous = sidebar_previous(self.primary_side_bar.id());
        let secondary_previous = sidebar_previous(self.secondary_side_bar.id());
        self.normalize_layout_state();
        let panel_fills_workbench = self.layout_state.panel_maximized
            && self.layout_state.panel_visible
            && !self.editor_maximized;
        let title_height = if (self.layout_state.title_bar_visible || self.editor_maximized)
            && !panel_fills_workbench
        {
            self.style.title_bar_height.min(max_size.y)
        } else {
            0.0
        };
        let status_height = if self.layout_state.status_bar_visible
            && !panel_fills_workbench
            && !self.editor_maximized
        {
            self.style
                .status_bar_height
                .min((max_size.y - title_height).max(0.0))
        } else {
            0.0
        };
        self.geometry.title_bar = if panel_fills_workbench {
            zero_at(origin)
        } else {
            rect_xywh(origin.x, origin.y, max_size.x, title_height)
        };
        self.geometry.status_bar = if panel_fills_workbench {
            zero_at(origin)
        } else {
            rect_xywh(
                origin.x,
                origin.y + max_size.y - status_height,
                max_size.x,
                status_height,
            )
        };
        self.sync_bars_from_layout();
        let horizontal_inset = if panel_fills_workbench || self.editor_maximized {
            0.0
        } else {
            self.style
                .content_horizontal_inset
                .max(0.0)
                .min(max_size.x * 0.5)
        };
        let content = Rect::from_min_max(
            Vec2::new(origin.x + horizontal_inset, origin.y + title_height),
            Vec2::new(
                origin.x + max_size.x - horizontal_inset,
                origin.y + max_size.y - status_height,
            ),
        );
        self.arrange_content(content);
        self.refresh_splitter_hover();

        if let Some(activity) = &mut self.activity_bar {
            if let Some(bar) = activity.as_any_mut().downcast_mut::<ActivityBar>() {
                bar.set_indicator_on_right(self.layout_state.primary_side == WorkbenchSide::Right);
            }
            arrange_region(
                activity.as_mut(),
                self.geometry.activity_bar,
                splitter_previous.map(|g| g.activity_bar),
            );
        }
        arrange_region(
            self.primary_side_bar.as_mut(),
            self.geometry.primary_side_bar,
            primary_previous.map(|g| g.primary_side_bar),
        );
        arrange_region(
            self.editor.as_mut(),
            self.geometry.editor,
            splitter_previous.map(|g| g.editor),
        );
        arrange_region(
            self.secondary_side_bar.as_mut(),
            self.geometry.secondary_side_bar,
            secondary_previous.map(|g| g.secondary_side_bar),
        );
        arrange_region(
            self.panel.as_mut(),
            self.geometry.panel,
            splitter_previous.map(|g| g.panel),
        );
        arrange_region(
            &mut self.title_bar,
            self.geometry.title_bar,
            splitter_previous.map(|g| g.title_bar),
        );
        arrange_region(
            &mut self.bottom_bar,
            self.geometry.status_bar,
            splitter_previous.map(|g| g.status_bar),
        );
        self.arranged_font = font;
        if let Some(overlay) = &mut self.overlay {
            let preferred = overlay.preferred_size();
            let size = Vec2::new(
                preferred.x.min(max_size.x.max(0.0)),
                preferred.y.min(max_size.y.max(0.0)),
            );
            overlay.layout(
                Vec2::new(
                    origin.x + max_size.x - size.x - 12.0,
                    origin.y + title_height + 12.0,
                ),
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
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if let Some(body) = &self.exclusive_body {
            renderer.render_widget(body.as_ref());
            for region in self.visible_exclusive_regions() {
                let bounds = self.region_bounds(region);
                if bounds.width() > 0. && bounds.height() > 0. {
                    let color = if region == WorkbenchRegion::Panel {
                        self.style.panel_background
                    } else {
                        self.style.side_bar_background
                    };
                    self.render_panel_surface(renderer, bounds, color);
                    if let Some(widget) = self.exclusive_auxiliary_widget(region) {
                        self.render_panel_child(renderer, bounds, widget);
                    }
                    self.render_panel_border_surface(renderer, bounds);
                }
            }
            renderer.render_widget(&self.title_bar);
            return;
        }
        if self.editor_maximized {
            renderer.render_widget(&self.title_bar);
            renderer.render_widget(self.editor.as_ref());
            if let Some(child) = &self.overlay {
                renderer.render_widget(child.as_ref());
            }
            if let Some(child) = &self.modal {
                renderer.render_widget(child.as_ref());
            }
            return;
        }
        let has_activity = self.has_visible_activity_bar();
        let has_primary = self.has_visible_primary_side_bar();
        let primary_frame = self.primary_frame_rect();
        let primary_fill = if has_primary {
            self.style.side_bar_background
        } else {
            self.style.activity_background
        };
        for (rect, color) in [
            (primary_frame, primary_fill),
            (self.geometry.editor, self.style.editor_background),
            (
                self.geometry.secondary_side_bar,
                self.style.side_bar_background,
            ),
            (self.geometry.panel, self.style.panel_background),
        ] {
            self.render_panel_surface(renderer, rect, color);
        }
        renderer.render_widget(&self.title_bar);
        renderer.render_widget(&self.bottom_bar);
        if primary_frame.width() > 0.0 && primary_frame.height() > 0.0 {
            let radius = self.style.region_corner_radius.max(0.0);
            let render_primary_unit = |r: &mut Renderer| {
                if has_activity
                    && let Some(child) = &self.activity_bar
                {
                    r.render_widget(child.as_ref());
                }
                if has_primary {
                    r.render_widget(self.primary_side_bar.as_ref());
                }
            };
            if radius > 0.0 {
                renderer.render_clipped_rounded(primary_frame, radius, render_primary_unit);
            } else {
                render_primary_unit(renderer);
            }
        }
        self.render_panel_child(renderer, self.geometry.editor, self.editor.as_ref());
        self.render_panel_child(
            renderer,
            self.geometry.secondary_side_bar,
            self.secondary_side_bar.as_ref(),
        );
        self.render_panel_child(renderer, self.geometry.panel, self.panel.as_ref());
        // ActivityBar and PrimarySideBar form a single unified panel separated by a
        // crisp 1px vertical divider; mask all four outer corners of each panel frame
        // and draw its SDF rounded border on top.
        self.render_activity_primary_divider(renderer, primary_frame);
        for rect in [
            primary_frame,
            self.geometry.editor,
            self.geometry.secondary_side_bar,
            self.geometry.panel,
        ] {
            self.render_panel_corner_mask(renderer, rect);
            self.render_panel_border_surface(renderer, rect);
        }
        if let Some(target) = &self.side_bar_drop_target {
            let accent = self.style.splitter_active;
            if let Some(caret_x) = target.caret_x {
                let top = target.bounds.min.y + 3.0;
                let bottom = (target.bounds.max.y - 2.0).max(top + 4.0);
                let cx = caret_x.round();
                let halo = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 56);
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(cx - 2.5, top), Vec2::new(cx + 2.5, bottom)),
                    Some(halo),
                    None,
                );
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(cx - 1.0, top), Vec2::new(cx + 1.0, bottom)),
                    Some(accent),
                    None,
                );
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(cx - 2.5, top), Vec2::new(cx + 2.5, top + 2.0)),
                    Some(accent),
                    None,
                );
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(cx - 2.5, bottom - 2.0),
                        Vec2::new(cx + 2.5, bottom),
                    ),
                    Some(accent),
                    None,
                );
            } else {
                let inst = self.drop_target_surface_style(accent).build_instance(
                    target.bounds,
                    1.0,
                    0.0,
                    Vec2::ZERO,
                    0.0,
                    0.0,
                    0.0,
                    1.0,
                    false,
                    0.0,
                );
                renderer.draw_surface(inst);
            }
        }
        // 按 splitter_style 绘制分割条：默认 Dots 样式绘制三点手柄；Line 样式在空闲时透明不绘制，仅悬停/拖拽时绘制 1px 高亮线。
        for splitter in &self.splitters {
            let active = self
                .dragging_splitter
                .is_some_and(|drag| drag.kind == splitter.kind);
            let hovered = self.splitter_hover_highlighted == Some(splitter.kind);
            if splitter.collapsed && !active && !hovered {
                continue;
            }
            match self.style.splitter_style {
                WorkbenchSplitterStyle::Line => {
                    if active || hovered {
                        let color = if active {
                            self.style.splitter_active
                        } else {
                            self.style.splitter_hover
                        };
                        let bar = match splitter.cursor {
                            CursorIcon::NsResize => {
                                let cy = (splitter.visual.min.y + splitter.visual.max.y) * 0.5;
                                Rect::from_min_max(
                                    Vec2::new(splitter.visual.min.x, cy - 0.5),
                                    Vec2::new(splitter.visual.max.x, cy + 0.5),
                                )
                            }
                            _ => {
                                let cx = (splitter.visual.min.x + splitter.visual.max.x) * 0.5;
                                Rect::from_min_max(
                                    Vec2::new(cx - 0.5, splitter.visual.min.y),
                                    Vec2::new(cx + 0.5, splitter.visual.max.y),
                                )
                            }
                        };
                        let radius = (bar.width().min(bar.height()) * 0.5).max(0.0);
                        renderer.draw_rounded_rect(
                            bar,
                            CornerRadii::same(radius),
                            Some(color),
                            None,
                        );
                    }
                }
                WorkbenchSplitterStyle::Dots => {
                    if active || hovered {
                        let color = if active {
                            self.style.splitter_active
                        } else {
                            self.style.splitter_hover
                        };
                        let radius = (splitter.visual.width().min(splitter.visual.height()) * 0.5)
                            .max(0.0);
                        renderer.draw_rounded_rect(
                            splitter.visual,
                            CornerRadii::same(radius),
                            Some(color),
                            None,
                        );
                    }
                    if !splitter.collapsed {
                        self.render_splitter_handle(renderer, splitter, self.style.text);
                    }
                }
            }
        }
        if let Some(child) = &self.overlay {
            renderer.render_widget(child.as_ref());
        }
        if let Some(child) = &self.modal {
            renderer.render_widget(child.as_ref());
        }
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Capture {
            self.prepare_activity_event(ctx.target());
        }
        if self.exclusive_body.is_some() {
            if self.exclusive_layout_controls().is_some() {
                self.handle_layout_control_pointer(ctx, event);
            }
            return;
        }
        if matches!(event.kind, UiEventKind::Frame { .. })
            && self.splitter_hover_started.is_some()
            && matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            && self.advance_splitter_hover(web_time::Instant::now())
        {
            ctx.request_paint();
        }
        if matches!(ctx.phase(), UiEventPhase::Target | UiEventPhase::Bubble)
            && self.overlay.is_none()
            && self.modal.is_none()
        {
            if let UiEventKind::Key(key) = &event.kind
                && key.key == UiKey::Escape
                && self.keymap.escape_enabled
                && self.handle_escape_cascade()
            {
                ctx.release_pointer();
                ctx.request_layout();
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            if let UiEventKind::KeyState {
                key: eui::UiInputKey::Character(text),
                pressed: true,
                repeat: false,
                modifiers,
            } = &event.kind
                && (modifiers.command || modifiers.control)
                && let Some(ch) = text.chars().next()
                && text.chars().count() == 1
            {
                let chord = super::WorkbenchKeyChord::new(
                    ch,
                    modifiers.command || modifiers.control,
                    modifiers.alt,
                    modifiers.shift,
                );
                let update = self.handle_key_chord(chord);
                if update.layout_requested || !update.actions.is_empty() {
                    ctx.apply_widget_update(update);
                    ctx.request_paint();
                    ctx.stop_propagation();
                    return;
                }
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && ctx.phase() == UiEventPhase::Target
            && (self.dragging_splitter.is_some()
                || (pointer.kind == PointerEventKind::Down
                    && self
                        .splitters
                        .iter()
                        .any(|splitter| rect_contains(splitter.hit, pointer.position))))
        {
            // A resize owns the entire gesture, even after leaving its hot zone.
            // Retire a stale title candidate before it can steal the next Move.
            self.side_bar_drag_candidate = None;
            self.side_bar_drag = None;
            self.side_bar_drop_target = None;
            match pointer.kind {
                PointerEventKind::Down => {
                    self.cancel_side_bar_view_interactions();
                    ctx.capture_pointer();
                }
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
            let drag_before = self.dragging_splitter;
            let update = self.update_splitters(*pointer);
            let deferred_surface = if pointer.kind == PointerEventKind::Move
                && update.layout_requested
                && !update
                    .actions
                    .iter()
                    .any(|action| action.kind == UiActionKind::ViewChanged)
                && let (Some(before), Some(after)) = (drag_before, self.dragging_splitter)
                && before.was_collapsed == after.was_collapsed
            {
                self.pending_splitter_hit(after.kind)
            } else {
                None
            };
            ctx.apply_widget_update(update);
            if let Some(hit) = deferred_surface {
                ctx.coalesce_captured_move_layout_in(hit);
            }
            if pointer.kind == PointerEventKind::Move && !pointer.pressed {
                ctx.release_pointer();
            }
            ctx.stop_propagation();
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && pointer.kind == PointerEventKind::Down
            && ctx.phase() == UiEventPhase::Capture
            && self.side_bar_drag_candidate.is_none()
            && let Some((source, container, key, title, icon)) =
                self.side_bar_view_header_at(ctx.target(), pointer.position)
        {
            let width = (title.chars().count() as f32 * 7.2 + 28.0).clamp(88.0, 240.0);
            self.side_bar_drag_candidate = Some(SideBarPageDragCandidate {
                source,
                source_container: Some(container),
                source_tab_id: None,
                key,
                title,
                icon,
                origin: pointer.position,
                grab_offset: Vec2::new(width * 0.5, 15.0),
                ghost_size: Vec2::new(width, 30.0),
            });
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && ctx.phase() == UiEventPhase::Capture
        {
            let activity_dragged_key = self
                .activity_bar
                .as_ref()
                .and_then(|widget| widget.as_any().downcast_ref::<ActivityBar>())
                .and_then(ActivityBar::dragged_key)
                .map(str::to_owned);
            if let Some(key) = activity_dragged_key
                && self
                    .side_bar_host(SideBarSlot::Primary)
                    .is_some_and(|host| host.pages().iter().any(|page| page.key == key))
            {
                self.clear_competing_drag_interactions();
                self.side_bar_drop_target = self
                    .side_bar_drop_target_at(pointer.position)
                    .filter(|target| target.target != SideBarSlot::Primary);
                match pointer.kind {
                    PointerEventKind::Move => ctx.request_paint(),
                    PointerEventKind::Up => {
                        let Some(target) = self.side_bar_drop_target.take() else {
                            // The pointer is still over the Activity Bar or its
                            // own Primary host. Leave the Up event to
                            // ActivityBar so its internal reorder can finish.
                            ctx.request_paint();
                            return;
                        };
                        let moved = self.perform_side_bar_drop(SideBarSlot::Primary, &key, target);
                        if let Some(activity) = self
                            .activity_bar
                            .as_mut()
                            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
                        {
                            activity.cancel_drag();
                        }
                        ctx.release_pointer();
                        if moved {
                            ctx.request_layout();
                            ctx.emit_action_value(
                                UiActionKind::Moved,
                                UiActionValue::Text("activity-side-bar-page".to_owned()),
                            );
                        } else {
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                        return;
                    }
                    PointerEventKind::Cancel => {
                        self.side_bar_drop_target = None;
                        ctx.request_paint();
                    }
                    PointerEventKind::Down | PointerEventKind::Enter | PointerEventKind::Leave => {}
                }
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            let side_bar_drag_owns_pointer = self.side_bar_drag.is_some()
                || (self.side_bar_drag_candidate.is_some()
                    && matches!(
                        pointer.kind,
                        PointerEventKind::Move | PointerEventKind::Cancel
                    ))
                || (ctx.phase() == UiEventPhase::Target
                    && self.side_bar_drag_candidate.is_some()
                    && pointer.kind == PointerEventKind::Up);
            if side_bar_drag_owns_pointer
                && matches!(ctx.phase(), UiEventPhase::Capture | UiEventPhase::Target)
            {
                self.clear_competing_drag_interactions();
                match self.update_side_bar_page_drag(ctx.target(), pointer.kind, pointer.position) {
                    SideBarPageDragOutcome::Dragging => {
                        ctx.capture_pointer();
                        ctx.set_cursor_icon(CursorIcon::Grabbing);
                        ctx.request_paint();
                    }
                    SideBarPageDragOutcome::Moved => {
                        ctx.release_pointer();
                        ctx.request_layout();
                        ctx.emit_action_value(
                            UiActionKind::Moved,
                            UiActionValue::Text("side-bar-page".to_owned()),
                        );
                    }
                    SideBarPageDragOutcome::None => {
                        if matches!(
                            pointer.kind,
                            PointerEventKind::Up | PointerEventKind::Cancel
                        ) {
                            ctx.release_pointer();
                        } else {
                            ctx.request_paint();
                        }
                    }
                }
                ctx.stop_propagation();
                return;
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
        {
            if ctx.phase() == UiEventPhase::Capture
                && self.dragging_splitter.is_none()
                && matches!(
                    pointer.kind,
                    PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Cancel
                )
            {
                // Clear before the new child can consume its pointer event.
                self.clear_splitter_hover();
            }
            if self.handle_layout_control_pointer(ctx, event) {
                return;
            }
            if ctx.phase() == UiEventPhase::Target {
                match pointer.kind {
                    PointerEventKind::Down => ctx.capture_pointer(),
                    PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                    PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
                }
                ctx.apply_widget_update(self.update_splitters(*pointer));
            }
        }
        if ctx.phase() == UiEventPhase::Bubble {
            if self.sync_changed_activity_selection() {
                ctx.request_layout();
            }
            if let Some(action) = self
                .secondary_side_bar
                .as_any_mut()
                .downcast_mut::<SideBarHost>()
                .and_then(SideBarHost::take_pending_header_action)
            {
                match action {
                    SideBarHeaderAction::Maximize => {
                        self.toggle_secondary_side_bar_maximized();
                        ctx.request_layout();
                        ctx.emit_action_value(
                            UiActionKind::ViewChanged,
                            UiActionValue::Text(format!(
                                "secondary-side-bar-maximized:{}",
                                self.layout_state.secondary_side_bar_maximized
                            )),
                        );
                    }
                    SideBarHeaderAction::Close => {
                        self.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
                        ctx.request_layout();
                        ctx.emit_action_value(
                            UiActionKind::ViewChanged,
                            UiActionValue::Text("secondary-side-bar:false".to_owned()),
                        );
                    }
                    SideBarHeaderAction::Overflow => {}
                }
            }
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && (ctx.phase() == UiEventPhase::Bubble
                || (ctx.phase() == UiEventPhase::Target && self.side_bar_drag.is_some()))
        {
            match self.update_side_bar_page_drag(ctx.target(), pointer.kind, pointer.position) {
                SideBarPageDragOutcome::Dragging => {
                    ctx.capture_pointer();
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                    ctx.request_paint();
                }
                SideBarPageDragOutcome::Moved => {
                    ctx.release_pointer();
                    ctx.request_layout();
                    ctx.emit_action_value(
                        UiActionKind::Moved,
                        UiActionValue::Text("side-bar-page".to_owned()),
                    );
                }
                SideBarPageDragOutcome::None => {
                    if matches!(
                        pointer.kind,
                        PointerEventKind::Up | PointerEventKind::Cancel
                    ) {
                        ctx.release_pointer();
                    }
                }
            }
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
            let mut style = WorkbenchStyle::from_theme(theme);
            style.apply_patch(&self.style_patch);
            self.apply_resolved_style(style);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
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
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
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

impl Workbench {
    fn handle_layout_control_pointer(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) -> bool {
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return false;
        };
        if pointer.button != PointerButton::Primary || self.dragging_splitter.is_some() {
            return false;
        }
        let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        else {
            return false;
        };
        if ctx.phase() == UiEventPhase::Capture
            && (self.title_bar.has_hovered_control()
                || self.title_bar.has_hovered_command_center())
            && matches!(
                pointer.kind,
                PointerEventKind::Move | PointerEventKind::Leave | PointerEventKind::Cancel
            )
        {
            // A child can stop bubbling, so clear stale chrome hover before
            // dispatching the move into the newly hovered child.
            ctx.apply_widget_update(self.update_layout_controls(interaction));
            return false;
        }
        if ctx.phase() != UiEventPhase::Target
            || !(self.title_bar.contains_layout_control(pointer.position)
                || self.title_bar.has_hovered_control()
                || self.title_bar.has_pressed_control()
                || self.title_bar.contains_command_center(pointer.position)
                || self.title_bar.has_hovered_command_center()
                || self.title_bar.has_pressed_command_center())
        {
            return false;
        }
        match pointer.kind {
            PointerEventKind::Down => ctx.capture_pointer(),
            PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
            PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
        }
        self.clear_splitter_hover();
        ctx.apply_widget_update(self.update_layout_controls(interaction));
        ctx.stop_propagation();
        true
    }
}

impl eui::OverlayWidget for Workbench {

    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let drag = self.side_bar_drag.as_ref()?;
        let origin = drag.position - drag.grab_offset;
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: rect_xywh(origin.x, origin.y, drag.ghost_size.x, drag.ghost_size.y),
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        let (Some(drag), Some(descriptor)) = (&self.side_bar_drag, self.overlay_descriptor())
        else {
            return;
        };
        let ghost = descriptor.bounds;
        let inst = self.drag_ghost_surface_style().build_instance(
            ghost,
            1.0,
            0.0,
            Vec2::ZERO,
            0.0,
            0.0,
            0.0,
            1.0,
            false,
            0.0,
        );
        renderer.draw_surface(inst);
        let text_x = if let Some(icon) = &drag.icon {
            let icon_bounds = rect_xywh(
                ghost.min.x + 8.0,
                ghost.min.y + (ghost.height() - 16.0) * 0.5,
                16.0,
                16.0,
            );
            icon.render(renderer, icon_bounds, 16.0, self.style.text);
            ghost.min.x + 28.0
        } else {
            ghost.min.x + 12.0
        };
        let text_y = ghost.min.y + (ghost.height() - 12.0) * 0.5;
        renderer.draw_text(
            Vec2::new(text_x, text_y),
            &drag.title,
            self.style.text,
            11.5,
            Some((ghost.max.x - text_x - 10.0).max(0.0)),
        );
    }
}

impl eui::BoundedSemanticsWidget for Workbench {

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(
            (0..10)
                .take_while(|index| self.bounded_child_slot(*index).is_some())
                .count(),
        )
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        use BoundedWorkbenchChild::*;
        Some(match self.bounded_child_slot(index)? {
            Title => &self.title_bar,
            Exclusive => self.exclusive_body.as_deref()?,
            Auxiliary(region) => self.exclusive_auxiliary_widget(region)?,
            Activity => self.activity_bar.as_deref()?,
            Primary => self.primary_side_bar.as_ref(),
            Editor => self.editor.as_ref(),
            Secondary => self.secondary_side_bar.as_ref(),
            Panel => self.panel.as_ref(),
            Bottom => &self.bottom_bar,
            Overlay => self.overlay.as_deref()?,
            Modal => self.modal.as_deref()?,
        })
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        use BoundedWorkbenchChild::*;
        Some(match self.bounded_child_slot(index)? {
            Title => &mut self.title_bar,
            Exclusive => self.exclusive_body.as_mut()?.as_mut(),
            Auxiliary(region) => self.exclusive_auxiliary_widget_mut(region)?,
            Activity => self.activity_bar.as_mut()?.as_mut(),
            Primary => self.primary_side_bar.as_mut(),
            Editor => self.editor.as_mut(),
            Secondary => self.secondary_side_bar.as_mut(),
            Panel => self.panel.as_mut(),
            Bottom => &mut self.bottom_bar,
            Overlay => self.overlay.as_mut()?.as_mut(),
            Modal => self.modal.as_mut()?.as_mut(),
        })
    }
}

impl eui::WidgetSurface for Workbench {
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
        if let (Some(drag), Some(descriptor)) = (&self.side_bar_drag, self.overlay_descriptor())
            && let Some(icon) = &drag.icon
        {
            let ghost = descriptor.bounds;
            icon.collect_icon_request(
                collector,
                rect_xywh(ghost.min.x + 7.0, ghost.min.y + 5.0, 20.0, 20.0),
                16.0,
            );
        }
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.splitters
            .iter()
            .any(|splitter| rect_contains(splitter.hit, position))
            || self.title_bar.contains_layout_control(position)
            || self.title_bar.contains_command_center(position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.all_children(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.all_children_mut(visitor);
    }
}

