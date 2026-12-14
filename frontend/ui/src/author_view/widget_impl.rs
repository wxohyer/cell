//! `AuthorView` 的 `Widget`、`BoundedSemanticsWidget` 与 `WidgetSurface` 协议实现。

use super::*;

impl Widget for AuthorView {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        if let Err(error) = (UiAuthorViews {
            state: self.state.clone(),
        })
        .set_theme(*theme)
        {
            self.state.borrow_mut().error = Some(error);
            return;
        }
        // 画布拖动的临时预览属于当前视图，不在共享的 UiAuthorViews 中。
        if let Some(preview) = &mut self.transient
            && let Err(error) = preview.set_theme(*theme)
        {
            self.state.borrow_mut().error = Some(error.to_string());
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(260., 500.)
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(palette) = &self.palette_controls {
            visitor(palette);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(palette) = &mut self.palette_controls {
            visitor(palette);
        }
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.local_dirty || self.painted_epochs != self.state.borrow().paint_epochs(self.kind) {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.local_dirty = false;
        self.painted_epochs = self.state.borrow().paint_epochs(self.kind);
        if let Some(palette) = &mut self.palette_controls {
            palette.mark_clean();
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        if let Some(palette) = &self.palette_controls {
            r.render_widget(palette);
            return;
        }
        let s = self.state.borrow();
        let style = CanvasStyle::new(&s.resources.theme);
        let background = if matches!(self.kind, Kind::Canvas) {
            style.background
        } else {
            style.panel
        };
        r.draw_rect(self.bounds, Some(background), None);
        r.push_clip(self.bounds);
        if !matches!(self.kind, Kind::Canvas) {
            let title = if matches!(self.kind, Kind::Hierarchy) {
                "层级 · UI"
            } else if matches!(self.kind, Kind::Palette) {
                "组件库 · UI"
            } else {
                "属性 · 布局"
            };
            let title = if s.busy {
                format!("{title} · 处理中")
            } else if s.read_only {
                format!("{title} · 只读")
            } else {
                title.into()
            };
            r.draw_text(
                self.bounds.min + Vec2::new(34., 9.),
                &title,
                style.title,
                13.,
                None,
            );
        }
        for (icon, bounds) in self.header_icons() {
            r.draw_icon(&icon, bounds, style.row_text);
        }
        let row_icons = self.hierarchy_row_icons(&s);
        let draw_row = |r: &mut Renderer, index: usize, label: &str, selected: bool| {
            let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
            let top = (y - 3.).max(self.bounds.min.y + 36.);
            let bottom = (y + 22.).min(self.bounds.max.y);
            if bottom <= top {
                return;
            }
            r.push_clip(Rect::from_min_max(
                Vec2::new(self.bounds.min.x + 4., top),
                Vec2::new(self.bounds.max.x - 4., bottom),
            ));
            if selected {
                r.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(self.bounds.min.x + 4., y - 3.),
                        Vec2::new(self.bounds.max.x - 4., y + 22.),
                    ),
                    Some(style.row_selection),
                    None,
                );
            }
            let icon = row_icons.get(index);
            if let Some(icon) = icon {
                r.draw_icon(icon, self.row_icon_bounds(index), style.row_text);
            }
            r.draw_text(
                Vec2::new(
                    self.bounds.min.x + if icon.is_some() { 34. } else { 12. },
                    y,
                ),
                &label.replace(['\n', '\r'], " "),
                style.row_text,
                12.,
                None,
            );
            r.pop_clip();
        };
        match self.kind {
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                for (i, (label, id)) in rows.iter().enumerate() {
                    draw_row(
                        r,
                        i,
                        label,
                        id.is_some_and(|id| s.selected_nodes.contains(&id)),
                    );
                }
                let n = rows.len();
                for (index, label) in AUTHOR_COMMANDS.iter().enumerate() {
                    let label = if hierarchy_command(&s, index).is_some() {
                        (*label).to_owned()
                    } else {
                        format!("{label} · 不可用")
                    };
                    draw_row(r, n + index, &label, self.keyboard_row == n + index);
                }
            }
            Kind::Palette => {
                for (i, tag) in s.resources.palette.iter().enumerate() {
                    draw_row(r, i, tag, self.keyboard_row == i);
                }
            }
            Kind::Canvas => r.render_live_region(|r| {
                let viewport = self.bounds;
                let design_mode = s.mode == UiAuthorMode::Design;
                let displayed = self
                    .transient
                    .as_ref()
                    .filter(|_| self.transient_revision == Some(s.revision))
                    .or_else(|| {
                        s.inspector_number_preview
                            .as_ref()
                            .filter(|p| p.revision == s.revision)
                            .map(|p| &p.preview)
                    })
                    .or(s.preview.as_ref());
                let overscroll = canvas_pan_overscroll(
                    s.canvas.pan,
                    viewport,
                    s.canvas.viewport,
                    s.canvas.zoom,
                    s.mode,
                );
                let render_pan = s.canvas.pan - overscroll;
                let stretch_bounds = Rect::from_min_max(
                    viewport.min + canvas_ruler_offset(s.mode),
                    viewport.max,
                );
                let stretch = CanvasStretchTransform::from_overscroll(stretch_bounds, overscroll);
                let to_screen = |rect: Rect| {
                    Rect::from_min_max(
                        viewport.min + render_pan + rect.min * s.canvas.zoom,
                        viewport.min + render_pan + rect.max * s.canvas.zoom,
                    )
                };
                let _ = r.render_stretched_clipped(
                    stretch_bounds,
                    stretch.pivot,
                    stretch.scale,
                    |r| {
                if design_mode {
                    // 画板衬底位于网格和作品下方，使用当前可见预览的实际根边界。
                    if let Some(document) = &s.document
                        && let Some(g) = displayed.and_then(|p| p.geometry())
                        && let Some(root) = g.nodes.get(&document.root)
                    {
                        style.draw_artboard(r, to_screen(root.actual_bounds));
                    }
                    if s.canvas.zoom.is_finite()
                        && s.canvas.zoom > 0.0
                        && viewport.width() > 0.0
                        && viewport.height() > 0.0
                    {
                        s.chrome.painted_canvas_grid.set(Some(PaintedUiCanvasGrid {
                            image: s.chrome.grid_image,
                            bounds: viewport,
                            view_origin: -render_pan / s.canvas.zoom,
                            zoom: s.canvas.zoom,
                            minor_color: style.minor,
                            major_color: style.major,
                            axis_color: style.axis,
                        }));
                        if s.chrome.gpu_grid_enabled.get() {
                            r.draw_external_image(s.chrome.grid_image, viewport, Color32::white());
                        } else {
                            self.render_canvas_grid(r, &s, &style);
                        }
                    } else {
                        s.chrome.painted_canvas_grid.set(None);
                    }
                } else {
                    s.chrome.painted_canvas_grid.set(None);
                }
                if let Some(p) = displayed {
                    let _ = r.render_scaled_translated_clipped(
                        viewport,
                        viewport.min + render_pan,
                        s.canvas.zoom,
                        |r| r.render_scene_root(p.scene()),
                    );
                    if design_mode && let Some(g) = p.geometry() {
                        if let Some(document) = &s.document {
                            if let Some(root) = g.nodes.get(&document.root) {
                                r.draw_rect(
                                    to_screen(root.actual_bounds),
                                    None,
                                    Some(StrokeStyle::new(style.root, 1.)),
                                );
                            }
                            let hover = (!s.canvas.show_layout_bounds)
                                .then(|| {
                                    self.hovered_layout_container(&s, p, g, self.layout_hover_point)
                                })
                                .flatten();
                            let mut draw_container = |id: UiNodeId| {
                                if id == document.root || s.selected_nodes.contains(&id) {
                                    return;
                                }
                                if let Some(node) = g.nodes.get(&id).filter(|node| node.visible) {
                                    r.push_clip(to_screen(node.clip_rect));
                                    Self::draw_dashed_rect(
                                        r,
                                        to_screen(node.actual_bounds),
                                        style.container,
                                    );
                                    r.pop_clip();
                                }
                            };
                            if s.canvas.show_layout_bounds {
                                for (&id, node) in &document.nodes {
                                    if Self::is_layout_container(&s, node) {
                                        draw_container(id);
                                    }
                                }
                            } else if let Some(id) = hover {
                                draw_container(id);
                            }
                        }
                        let content_clip = Rect::from_min_max(
                            viewport.min + canvas_ruler_offset(s.mode),
                            viewport.max,
                        );
                        if let Some(hover_id) = self.hovered_node
                            && !s.selected_nodes.contains(&hover_id)
                            && self.interaction.drag().is_none()
                            && self.interaction.reorder_drag().is_none()
                            && self.interaction.marquee().is_none_or(|m| !m.active)
                            && let Some(n) = g.nodes.get(&hover_id).filter(|node| node.visible)
                        {
                            r.push_clip(Rect::from_min_max(
                                viewport.min + render_pan + n.clip_rect.min * s.canvas.zoom,
                                viewport.min + render_pan + n.clip_rect.max * s.canvas.zoom,
                            ));
                            let b = Rect::from_min_max(
                                viewport.min + render_pan + n.actual_bounds.min * s.canvas.zoom,
                                viewport.min + render_pan + n.actual_bounds.max * s.canvas.zoom,
                            );
                            r.draw_rect(
                                b,
                                None,
                                Some(StrokeStyle::new(style.accent.with_alpha(135), 1.0)),
                            );
                            r.pop_clip();
                            if let Some(doc_node) =
                                s.document.as_ref().and_then(|d| d.nodes.get(&hover_id))
                            {
                                let label = format!(
                                    "{} · {:.0}×{:.0}",
                                    doc_node.name,
                                    n.actual_bounds.width().max(0.0),
                                    n.actual_bounds.height().max(0.0),
                                );
                                let layout = r.layout_text_with_font(
                                    &label,
                                    10.5,
                                    Vec2::ZERO,
                                    None,
                                    eui::FontId::default(),
                                );
                                let pill_w = layout.bounds.width().max(36.0) + 10.0;
                                let pill_h = 18.0;
                                let mut pill_min = Vec2::new(b.min.x, b.min.y - pill_h - 4.0);
                                if pill_min.y < content_clip.min.y + 4.0 {
                                    pill_min.y = (b.max.y + 4.0).min(
                                        (content_clip.max.y - pill_h - 4.0)
                                            .max(content_clip.min.y + 4.0),
                                    );
                                }
                                pill_min.x = pill_min.x.clamp(
                                    content_clip.min.x + 4.0,
                                    (content_clip.max.x - pill_w - 4.0)
                                        .max(content_clip.min.x + 4.0),
                                );
                                let pill = Rect::from_min_max(
                                    pill_min,
                                    pill_min + Vec2::new(pill_w, pill_h),
                                );
                                r.push_clip(content_clip);
                                r.draw_rect(
                                    pill,
                                    Some(style.label_fill.with_alpha(225)),
                                    Some(StrokeStyle::new(style.accent.with_alpha(150), 1.0)),
                                );
                                r.draw_text(
                                    pill.min + Vec2::new(5.0, 3.0),
                                    &label,
                                    style.label_text,
                                    10.5,
                                    None,
                                );
                                r.pop_clip();
                            }
                        }
                        let active_reorder_node = self
                            .interaction
                            .reorder_drag()
                            .filter(|d| d.active)
                            .map(|d| d.base.node);
                        let dup_accent = style.duplicate;
                        let dup_preview_nodes = self
                            .interaction
                            .drag()
                            .filter(|d| d.duplicate && !d.duplicate_preview_nodes.is_empty())
                            .map(|d| d.duplicate_preview_nodes.as_slice());
                        for n in s
                            .selected_nodes
                            .iter()
                            .filter(|id| Some(**id) != active_reorder_node)
                            .filter_map(|id| g.nodes.get(id))
                            .filter(|node| node.visible)
                        {
                            r.push_clip(Rect::from_min_max(
                                viewport.min + render_pan + n.clip_rect.min * s.canvas.zoom,
                                viewport.min + render_pan + n.clip_rect.max * s.canvas.zoom,
                            ));
                            let b = Rect::from_min_max(
                                viewport.min + render_pan + n.actual_bounds.min * s.canvas.zoom,
                                viewport.min + render_pan + n.actual_bounds.max * s.canvas.zoom,
                            );
                            if dup_preview_nodes.is_some() {
                                Self::draw_dashed_rect(r, b, style.accent.with_alpha(135));
                            } else {
                                r.draw_rect(b, None, Some(StrokeStyle::new(style.accent, 1.)));
                            }
                            r.pop_clip();
                        }
                        if let Some(pairs) = dup_preview_nodes {
                            for (_, clone_id) in pairs {
                                if let Some(n) = g.nodes.get(clone_id).filter(|node| node.visible) {
                                    r.push_clip(Rect::from_min_max(
                                        viewport.min
                                            + render_pan
                                            + n.clip_rect.min * s.canvas.zoom,
                                        viewport.min
                                            + render_pan
                                            + n.clip_rect.max * s.canvas.zoom,
                                    ));
                                    let b = Rect::from_min_max(
                                        viewport.min
                                            + render_pan
                                            + n.actual_bounds.min * s.canvas.zoom,
                                        viewport.min
                                            + render_pan
                                            + n.actual_bounds.max * s.canvas.zoom,
                                    );
                                    r.draw_rect(b, None, Some(StrokeStyle::new(dup_accent, 1.5)));
                                    r.pop_clip();
                                }
                            }
                        }
                        if s.selected_nodes.len() > 1 {
                            let mut union_rect: Option<Rect> = None;
                            let group_ids: Vec<UiNodeId> = if let Some(pairs) = dup_preview_nodes {
                                pairs.iter().map(|(_, clone_id)| *clone_id).collect()
                            } else {
                                s.selected_nodes.clone()
                            };
                            for n in group_ids
                                .iter()
                                .filter_map(|id| g.nodes.get(id))
                                .filter(|node| node.visible)
                            {
                                union_rect = Some(match union_rect {
                                    Some(acc) => Rect::from_min_max(
                                        Vec2::new(
                                            acc.min.x.min(n.actual_bounds.min.x),
                                            acc.min.y.min(n.actual_bounds.min.y),
                                        ),
                                        Vec2::new(
                                            acc.max.x.max(n.actual_bounds.max.x),
                                            acc.max.y.max(n.actual_bounds.max.y),
                                        ),
                                    ),
                                    None => n.actual_bounds,
                                });
                            }
                            if let Some(group_bounds) = union_rect {
                                r.push_clip(content_clip);
                                let is_dup_drag =
                                    self.interaction.drag().is_some_and(|d| d.duplicate);
                                let accent = if is_dup_drag {
                                    dup_accent
                                } else {
                                    style.accent
                                };
                                let screen_group = Rect::from_min_max(
                                    viewport.min + render_pan + group_bounds.min * s.canvas.zoom,
                                    viewport.min + render_pan + group_bounds.max * s.canvas.zoom,
                                );
                                Self::draw_dashed_rect(r, screen_group, accent.with_alpha(175));
                                if self.interaction.drag().is_some() {
                                    let label = if is_dup_drag {
                                        format!(
                                            "+ 复制 · {} 项 · X {:.0}  Y {:.0}",
                                            group_ids.len(),
                                            group_bounds.min.x,
                                            group_bounds.min.y,
                                        )
                                    } else {
                                        format!(
                                            "X {:.0}  Y {:.0} · {} 项",
                                            group_bounds.min.x,
                                            group_bounds.min.y,
                                            s.selected_nodes.len(),
                                        )
                                    };
                                    let layout = r.layout_text_with_font(
                                        &label,
                                        11.0,
                                        Vec2::ZERO,
                                        None,
                                        eui::FontId::default(),
                                    );
                                    let pill_w = layout.bounds.width().max(56.0) + 12.0;
                                    let pill_h = 20.0;
                                    let mut pill_min = Vec2::new(
                                        (screen_group.min.x + screen_group.max.x - pill_w) * 0.5,
                                        screen_group.max.y + 8.0,
                                    );
                                    if pill_min.y + pill_h > content_clip.max.y - 4.0 {
                                        pill_min.y = (screen_group.min.y - pill_h - 8.0)
                                            .max(content_clip.min.y + 4.0);
                                    }
                                    pill_min.x = pill_min.x.clamp(
                                        content_clip.min.x + 4.0,
                                        (content_clip.max.x - pill_w - 4.0)
                                            .max(content_clip.min.x + 4.0),
                                    );
                                    let pill = Rect::from_min_max(
                                        pill_min,
                                        pill_min + Vec2::new(pill_w, pill_h),
                                    );
                                    r.draw_rect(
                                        pill,
                                        Some(style.label_fill.with_alpha(235)),
                                        Some(StrokeStyle::new(accent.with_alpha(215), 1.0)),
                                    );
                                    r.draw_text(
                                        pill.min + Vec2::new(6.0, 4.0),
                                        &label,
                                        style.label_text,
                                        11.0,
                                        None,
                                    );
                                }
                                r.pop_clip();
                            }
                        }
                        if let Some(marquee) = self.interaction.marquee().filter(|m| m.active) {
                            r.push_clip(content_clip);
                            let world_rect = marquee.world_rect();
                            let accent = if marquee.mode == MarqueeMode::Toggle {
                                style.toggle
                            } else if marquee.contain_only {
                                style.contain
                            } else {
                                style.accent
                            };
                            let mut preview_count = 0usize;
                            if let Some(document) = &s.document {
                                if let Some(scope_id) = marquee.scope_parent
                                    && let Some(scope_geo) =
                                        g.nodes.get(&scope_id).filter(|n| n.visible)
                                {
                                    let sb = Rect::from_min_max(
                                        viewport.min
                                            + render_pan
                                            + scope_geo.actual_bounds.min * s.canvas.zoom,
                                        viewport.min
                                            + render_pan
                                            + scope_geo.actual_bounds.max * s.canvas.zoom,
                                    );
                                    Self::draw_dashed_rect(r, sb, accent.with_alpha(190));
                                    if let Some(scope_doc) = document.nodes.get(&scope_id) {
                                        let scope_label = format!("范围: {}", scope_doc.name);
                                        let layout = r.layout_text_with_font(
                                            &scope_label,
                                            10.5,
                                            Vec2::ZERO,
                                            None,
                                            eui::FontId::default(),
                                        );
                                        let pill_w = layout.bounds.width().max(40.0) + 10.0;
                                        let pill_h = 18.0;
                                        let pill_min = Vec2::new(
                                            sb.min.x.clamp(
                                                content_clip.min.x + 4.0,
                                                (content_clip.max.x - pill_w - 4.0)
                                                    .max(content_clip.min.x + 4.0),
                                            ),
                                            (sb.min.y - pill_h - 4.0).clamp(
                                                content_clip.min.y + 4.0,
                                                (content_clip.max.y - pill_h - 4.0)
                                                    .max(content_clip.min.y + 4.0),
                                            ),
                                        );
                                        let pill = Rect::from_min_max(
                                            pill_min,
                                            pill_min + Vec2::new(pill_w, pill_h),
                                        );
                                        r.draw_rect(
                                            pill,
                                            Some(style.label_fill.with_alpha(232)),
                                            Some(StrokeStyle::new(accent.with_alpha(200), 1.0)),
                                        );
                                        r.draw_text(
                                            pill.min + Vec2::new(5.0, 3.0),
                                            &scope_label,
                                            style.label_text,
                                            10.5,
                                            None,
                                        );
                                    }
                                }
                                let matched = marquee_matching_nodes(
                                    document,
                                    g,
                                    world_rect,
                                    marquee.scope_parent,
                                    marquee.contain_only,
                                );
                                preview_count = apply_marquee_selection(
                                    &marquee.initial_selection,
                                    &matched,
                                    marquee.mode,
                                )
                                .len();
                                for id in matched {
                                    if let Some(n) = g.nodes.get(&id).filter(|node| node.visible) {
                                        let b = Rect::from_min_max(
                                            viewport.min
                                                + render_pan
                                                + n.actual_bounds.min * s.canvas.zoom,
                                            viewport.min
                                                + render_pan
                                                + n.actual_bounds.max * s.canvas.zoom,
                                        );
                                        let will_deselect = marquee.mode == MarqueeMode::Toggle
                                            && marquee.initial_selection.contains(&id);
                                        if will_deselect {
                                            Self::draw_dashed_rect(
                                                r,
                                                b,
                                                style.deselect.with_alpha(220),
                                            );
                                        } else {
                                            r.draw_rect(
                                                b,
                                                None,
                                                Some(StrokeStyle::new(
                                                    accent.with_alpha(200),
                                                    1.25,
                                                )),
                                            );
                                        }
                                    }
                                }
                            }
                            let screen_rect = Rect::from_min_max(
                                viewport.min + render_pan + world_rect.min * s.canvas.zoom,
                                viewport.min + render_pan + world_rect.max * s.canvas.zoom,
                            );
                            r.draw_rect(
                                screen_rect,
                                Some(accent.with_alpha(38)),
                                Some(StrokeStyle::new(accent.with_alpha(220), 1.0)),
                            );
                            let mode_prefix = match (marquee.mode, marquee.contain_only) {
                                (MarqueeMode::Toggle, true) => "反选 · 包含 · ",
                                (MarqueeMode::Toggle, false) => "反选 · ",
                                (MarqueeMode::Add, true) => "加选 · 包含 · ",
                                (MarqueeMode::Add, false) => "加选 · ",
                                (MarqueeMode::Replace, true) => "包含 · ",
                                (MarqueeMode::Replace, false) => "",
                            };
                            let count_label = format!("{mode_prefix}已选 {preview_count} 项");
                            let layout = r.layout_text_with_font(
                                &count_label,
                                11.0,
                                Vec2::ZERO,
                                None,
                                eui::FontId::default(),
                            );
                            let pill_w = layout.bounds.width().max(48.0) + 12.0;
                            let pill_h = 20.0;
                            let pill_min = Vec2::new(
                                (marquee.pointer_screen.x + 12.0).clamp(
                                    content_clip.min.x + 4.0,
                                    (content_clip.max.x - pill_w - 4.0)
                                        .max(content_clip.min.x + 4.0),
                                ),
                                (marquee.pointer_screen.y + 14.0).clamp(
                                    content_clip.min.y + 4.0,
                                    (content_clip.max.y - pill_h - 4.0)
                                        .max(content_clip.min.y + 4.0),
                                ),
                            );
                            let pill =
                                Rect::from_min_max(pill_min, pill_min + Vec2::new(pill_w, pill_h));
                            r.draw_rect(
                                pill,
                                Some(style.label_fill.with_alpha(235)),
                                Some(StrokeStyle::new(accent.with_alpha(210), 1.0)),
                            );
                            r.draw_text(
                                pill.min + Vec2::new(6.0, 4.0),
                                &count_label,
                                style.label_text,
                                11.0,
                                None,
                            );
                            r.pop_clip();
                        }
                        if !self.guides.is_empty() {
                            r.push_clip(content_clip);
                            let guide_color = style.guide;
                            for guide in &self.guides {
                                let (start, end) = match guide.axis {
                                    GuideAxis::Vertical => {
                                        let x = viewport.min.x
                                            + render_pan.x
                                            + guide.pos * s.canvas.zoom;
                                        let y0 = viewport.min.y
                                            + render_pan.y
                                            + guide.span_start * s.canvas.zoom;
                                        let y1 = viewport.min.y
                                            + render_pan.y
                                            + guide.span_end * s.canvas.zoom;
                                        (Vec2::new(x, y0), Vec2::new(x, y1))
                                    }
                                    GuideAxis::Horizontal => {
                                        let y = viewport.min.y
                                            + render_pan.y
                                            + guide.pos * s.canvas.zoom;
                                        let x0 = viewport.min.x
                                            + render_pan.x
                                            + guide.span_start * s.canvas.zoom;
                                        let x1 = viewport.min.x
                                            + render_pan.x
                                            + guide.span_end * s.canvas.zoom;
                                        (Vec2::new(x0, y), Vec2::new(x1, y))
                                    }
                                };
                                r.draw_polyline_aa(
                                    &[start, end],
                                    StrokeStyle::new(guide_color, 1.0),
                                );
                            }
                            r.pop_clip();
                        }
                        if s.selected_nodes.len() == 1
                            && let Some(selected_id) = s.selected
                            && let Some(n) = g.nodes.get(&selected_id).filter(|node| node.visible)
                            && let Some(slot) = incoming(&s)
                        {
                            let is_dup_drag = self.interaction.drag().is_some_and(|d| d.duplicate);
                            let target_node = dup_preview_nodes
                                .and_then(|pairs| pairs.first())
                                .and_then(|(_, clone_id)| g.nodes.get(clone_id))
                                .filter(|node| node.visible)
                                .unwrap_or(n);
                            let handles = if is_dup_drag {
                                &[][..]
                            } else {
                                ResizeHandle::for_slot(slot)
                            };
                            let b = Rect::from_min_max(
                                viewport.min
                                    + render_pan
                                    + target_node.actual_bounds.min * s.canvas.zoom,
                                viewport.min
                                    + render_pan
                                    + target_node.actual_bounds.max * s.canvas.zoom,
                            );
                            if !handles.is_empty() || self.interaction.drag().is_some() {
                                let active_handle = self
                                    .interaction
                                    .drag()
                                    .and_then(|d| d.resize_handle)
                                    .or(self.hovered_resize_handle);
                                r.push_clip(content_clip);
                                for &handle in handles {
                                    if !handle.is_visible_for_size(b) {
                                        continue;
                                    }
                                    let rect = handle.screen_rect(b);
                                    let highlighted = active_handle == Some(handle);
                                    let fill = if highlighted {
                                        style.accent
                                    } else {
                                        style.handle_fill
                                    };
                                    let stroke = StrokeStyle::new(
                                        style.handle_stroke,
                                        if highlighted { 1.5 } else { 1.25 },
                                    );
                                    r.draw_rect(rect, Some(fill), Some(stroke));
                                }
                                if let Some(drag) = self.interaction.drag() {
                                    let label = if drag.resize {
                                        format!(
                                            "{:.0} × {:.0}",
                                            target_node.actual_bounds.width().max(0.0),
                                            target_node.actual_bounds.height().max(0.0)
                                        )
                                    } else if drag.duplicate {
                                        format!(
                                            "+ 复制 · X {:.0}  Y {:.0}",
                                            target_node.actual_bounds.min.x,
                                            target_node.actual_bounds.min.y
                                        )
                                    } else {
                                        format!(
                                            "X {:.0}  Y {:.0}",
                                            target_node.actual_bounds.min.x,
                                            target_node.actual_bounds.min.y
                                        )
                                    };
                                    let pill_border = if drag.duplicate {
                                        dup_accent.with_alpha(215)
                                    } else {
                                        style.accent.with_alpha(210)
                                    };
                                    let layout = r.layout_text_with_font(
                                        &label,
                                        11.0,
                                        Vec2::ZERO,
                                        None,
                                        eui::FontId::default(),
                                    );
                                    let pill_w = layout.bounds.width().max(42.0) + 12.0;
                                    let pill_h = 20.0;
                                    let mut pill_min = Vec2::new(
                                        (b.min.x + b.max.x - pill_w) * 0.5,
                                        b.max.y + 8.0,
                                    );
                                    if pill_min.y + pill_h > content_clip.max.y - 4.0 {
                                        pill_min.y =
                                            (b.min.y - pill_h - 8.0).max(content_clip.min.y + 4.0);
                                    }
                                    pill_min.x = pill_min.x.clamp(
                                        content_clip.min.x + 4.0,
                                        (content_clip.max.x - pill_w - 4.0)
                                            .max(content_clip.min.x + 4.0),
                                    );
                                    let pill = Rect::from_min_max(
                                        pill_min,
                                        pill_min + Vec2::new(pill_w, pill_h),
                                    );
                                    r.draw_rect(
                                        pill,
                                        Some(style.label_fill.with_alpha(235)),
                                        Some(StrokeStyle::new(pill_border, 1.0)),
                                    );
                                    r.draw_text(
                                        pill.min + Vec2::new(6.0, 4.0),
                                        &label,
                                        style.label_text,
                                        11.0,
                                        None,
                                    );
                                }
                                r.pop_clip();
                            }
                        }
                        self.render_linear_reorder_overlay(r, &s, &style, p, g);
                        self.render_distance_measurements(r, &s, &style, g);
                        self.render_inline_text_edit(r, &s, &style, g);
                    }
                } else {
                    draw_row(r, 1, "在 Project 中打开 UI 布局资源", false);
                }
                });
                if design_mode {
                    self.render_alignment_bar(r, &s, &style);
                    self.render_zoom_bar(r, &s, &style);
                    self.render_canvas_rulers_with_pan(r, &s, &style, render_pan);
                    self.render_context_menu(r, &s, &style);
                }
            }),
        }
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let eui::UiEventKind::Frame { delta_seconds } = event.kind {
            self.update_frame(delta_seconds, ctx.motion_theme());
            return;
        }
        if self.palette_controls.is_some() {
            return;
        }
        let before = {
            let s = self.state.borrow();
            (
                s.selected,
                s.selected_nodes.clone(),
                s.mode,
                s.canvas.pan,
                s.canvas.zoom,
                s.error.clone(),
            )
        };
        let local_before = (
            self.scroll,
            self.hovered_node,
            self.hovered_resize_handle,
            self.hovered_align_op,
            self.hovered_zoom_button,
            self.space_pan_held,
            self.alt_measure_held,
            self.guides.clone(),
            self.interaction.clone(),
        );
        self.process_event(ctx, event);
        let mut s = self.state.borrow_mut();
        let after = (
            s.selected,
            s.selected_nodes.clone(),
            s.mode,
            s.canvas.pan,
            s.canvas.zoom,
            s.error.clone(),
        );
        let local_after = (
            self.scroll,
            self.hovered_node,
            self.hovered_resize_handle,
            self.hovered_align_op,
            self.hovered_zoom_button,
            self.space_pan_held,
            self.alt_measure_held,
            self.guides.clone(),
            self.interaction.clone(),
        );
        let local_changed = local_before != local_after;
        if before != after {
            s.epoch = s.epoch.wrapping_add(1);
        }
        if local_changed {
            self.local_dirty = true;
        }
        if before != after || local_changed || self.painted_epochs != s.paint_epochs(self.kind) {
            ctx.request_paint();
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: if true {
                eui::FocusPolicy::Strong
            } else {
                eui::FocusPolicy::None
            },
            layout_support: LayoutSupport::Slot,
            needs_frame: {
                let s = self.state.borrow();
                matches!(self.kind, Kind::Canvas)
                    && s.surface == UiAuthorSurface::Layout
                    && ((s.mode == UiAuthorMode::Preview
                        && s.preview.as_ref().is_some_and(|p| p.scene().needs_frame()))
                        || (s.mode == UiAuthorMode::Design
                            && self.interaction.marquee().is_some_and(|m| m.active)))
            },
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

impl eui::BoundedSemanticsWidget for AuthorView {
    fn semantics(&self) -> eui::WidgetSemantics {
        let s = self.state.borrow();
        let (role, label, description) = match self.kind {
            Kind::Hierarchy => (
                eui::SemanticsRole::Tree,
                "UI 层级",
                "上下方向键选择节点；Home 和 End 选择首末节点",
            ),
            Kind::Palette => (
                eui::SemanticsRole::List,
                "UI 组件库",
                "上下方向键选择组件，Enter 添加到选中容器",
            ),
            Kind::Canvas => (eui::SemanticsRole::Group, "UI 画布", "UI 作者画布"),
        };
        eui::WidgetSemantics {
            role,
            label: Some(label.into()),
            description: Some(description.into()),
            read_only: s.read_only || s.busy,
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        if matches!(self.kind, Kind::Canvas) {
            return preview_semantics::children(self);
        }

        if self.palette_controls.is_some() {
            return Vec::new();
        }
        let s = self.state.borrow();
        let mut rows: Vec<_> = match self.kind {
            Kind::Hierarchy => self
                .rows(&s)
                .into_iter()
                .map(|(label, node)| {
                    (
                        format!("node:{node:?}"),
                        label,
                        None,
                        node == s.selected,
                        eui::SemanticsRole::TreeItem,
                    )
                })
                .collect(),
            Kind::Palette => s
                .resources
                .palette
                .iter()
                .enumerate()
                .map(|(index, tag)| {
                    (
                        format!(
                            "palette:{:?}:{:?}:{}:{tag}",
                            s.document.as_ref().map(|document| document.root),
                            s.selected,
                            s.revision
                        ),
                        tag.clone(),
                        None,
                        index == self.keyboard_row,
                        eui::SemanticsRole::Button,
                    )
                })
                .collect(),
            Kind::Canvas => Vec::new(),
        };
        let node_rows = rows.len();
        if matches!(self.kind, Kind::Hierarchy) {
            rows.extend(AUTHOR_COMMANDS.iter().enumerate().map(|(index, label)| {
                (
                    format!("command:{:?}:{}:{index}", s.selected, s.revision),
                    (*label).into(),
                    None,
                    self.keyboard_row == node_rows + index,
                    eui::SemanticsRole::Button,
                )
            }));
        }
        rows.into_iter()
            .enumerate()
            .map(|(index, (key, label, value, selected, role))| {
                let id = eui::virtual_semantics_id(self.id, &key);
                let y = self.bounds.min.y + 42. + index as f32 * 26. - self.scroll;
                let interactive = if matches!(self.kind, Kind::Hierarchy) {
                    index < node_rows || hierarchy_command(&s, index - node_rows).is_some()
                } else if matches!(self.kind, Kind::Palette) {
                    palette_command(&s, index).is_some()
                } else {
                    !s.read_only && !s.busy && !matches!(label.as_str(), "布局工具" | "移入规则")
                };
                eui::SemanticsNode {
                    id,
                    owner: self.id,
                    clips_children: false,
                    bounds: Rect::from_min_max(
                        Vec2::new(self.bounds.min.x, y),
                        Vec2::new(self.bounds.max.x, y + 26.),
                    ),
                    enabled: interactive,
                    focused: selected,
                    semantics: eui::WidgetSemantics {
                        role,
                        label: Some(label),
                        value,
                        selected: Some(selected),
                        read_only: s.read_only || s.busy,
                        actions: if interactive {
                            vec![
                                eui::SemanticsActionKind::Focus,
                                eui::SemanticsActionKind::Activate,
                            ]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                }
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &eui::SemanticsAction,
    ) -> Option<eui::WidgetUpdate> {
        if self.state.borrow().surface != UiAuthorSurface::Layout {
            return None;
        }
        if matches!(self.kind, Kind::Canvas) {
            return preview_semantics::perform(self, target, action);
        }

        if !matches!(
            action,
            eui::SemanticsAction::Focus | eui::SemanticsAction::Activate
        ) {
            return None;
        }
        let index = self
            .semantics_children()
            .iter()
            .position(|node| node.id == target && node.enabled)?;
        let state = self.state.clone();
        let mut s = state.borrow_mut();
        match self.kind {
            Kind::Hierarchy => {
                let rows = self.rows(&s);
                self.keyboard_row = index;
                if let Some((_, node)) = rows.get(index) {
                    Self::select(&mut s, *node, Default::default());
                } else if *action == eui::SemanticsAction::Activate {
                    let action = hierarchy_command(&s, index - rows.len())?;
                    s.actions.push(action);
                }
            }
            Kind::Palette => {
                self.keyboard_row = index;
                self.keyboard_revision = Some(s.revision);
                if *action == eui::SemanticsAction::Activate {
                    let command = palette_command(&s, index)?;
                    s.actions.push(command);
                }
            }
            _ => return None,
        }
        s.epoch = s.epoch.wrapping_add(1);
        self.reveal_row(index);
        Some(eui::WidgetUpdate {
            focus_requested: true,
            layout_requested: true,
            ..Default::default()
        })
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        None
    }
}

impl eui::WidgetSurface for AuthorView {
    fn collect_icon_requests(&self, collector: &mut eui::IconRequestCollector) {
        if self.palette_controls.is_some() {
            return;
        }
        for (icon, bounds) in self.header_icons() {
            collector.request(&icon, bounds);
        }
        let state = self.state.borrow();
        for (index, icon) in self.hierarchy_row_icons(&state).iter().enumerate() {
            let bounds = self.row_icon_bounds(index);
            if bounds.max.y > self.bounds.min.y + 36. && bounds.min.y < self.bounds.max.y {
                collector.request(icon, bounds);
            }
        }
        if matches!(self.kind, Kind::Canvas) {
            let displayed = self
                .transient
                .as_ref()
                .filter(|_| self.transient_revision == Some(state.revision))
                .or_else(|| {
                    state
                        .inspector_number_preview
                        .as_ref()
                        .filter(|p| p.revision == state.revision)
                        .map(|p| &p.preview)
                })
                .or(state.preview.as_ref());
            if let Some(preview) = displayed
                && state.canvas.zoom.is_finite()
                && state.canvas.zoom > 0.0
            {
                let inherited = collector.clip();
                let min = Vec2::new(
                    inherited.min.x.max(self.bounds.min.x),
                    inherited.min.y.max(self.bounds.min.y),
                );
                let max = Vec2::new(
                    inherited.max.x.min(self.bounds.max.x).max(min.x),
                    inherited.max.y.min(self.bounds.max.y).max(min.y),
                );
                let delta = self.bounds.min + state.canvas.pan;
                let source_clip = Rect::from_min_max(
                    (min - delta) / state.canvas.zoom,
                    (max - delta) / state.canvas.zoom,
                );
                if source_clip.min.x.is_finite()
                    && source_clip.min.y.is_finite()
                    && source_clip.max.x.is_finite()
                    && source_clip.max.y.is_finite()
                    && source_clip.width() > 0.0
                    && source_clip.height() > 0.0
                {
                    collector.collect_subtree(preview.scene().root(), source_clip);
                }
            }
        }
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.local_dirty = true;
        }
        if let Some(palette) = &mut self.palette_controls {
            palette.arrange_in_slot(rect);
        }
        if matches!(self.kind, Kind::Canvas) {
            let mut state = self.state.borrow_mut();
            state.canvas.origin = rect.min;
            state.canvas.bounds = rect;
            // 容器在最终布局前可能先产生尺寸为零的中间 Slot。确定正的最终尺寸前，
            // 保留内层视口及剪贴板租约；实际隐藏边界仍限制所有运行输入。
            if rect.width() > 0.0 && rect.height() > 0.0 {
                state.canvas.viewport_known = true;
                if state.canvas.size_mode == UiCanvasSizeMode::Fullscreen {
                    update_viewport(&mut state, Vec2::new(rect.width(), rect.height()));
                }
            }
        }
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
}
