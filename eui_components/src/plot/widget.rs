use super::*;

impl Widget for Plot {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640., 400.)
    }
    fn measure(&self, c: LayoutConstraints) -> Vec2 {
        c.constrain(self.preferred_size())
    }
    fn layout(&mut self, o: Vec2, s: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(o, o + s));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn apply_theme(&mut self, t: &eui::Theme) {
        // 设计语言：安静网格（border 低 alpha）、坐标轴用 muted 只深一档，
        // 曲线与关键点说话；强调色与圆角直接取主题令牌。
        self.style.background = t.palette.surface;
        self.style.text = t.palette.text;
        self.style.grid = t.palette.border.with_alpha(72);
        self.style.axis = t.palette.muted.with_alpha(180);
        self.accent = t.palette.accent;
        self.corner_radius = t.metrics.overlay_corner_radius;
        self.dirty = true;
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, e: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        match &e.kind {
            UiEventKind::Frame { delta_seconds } => {
                let dt = if delta_seconds.is_finite() {
                    delta_seconds.clamp(0.0, 0.05)
                } else {
                    0.0
                };
                self.clock_seconds += dt as f64;
                if self.step_view_spring(dt as f64) {
                    self.notify_view = true;
                    ctx.request_paint();
                }
                self.advance_sampling();
                let mut anim_dirty = false;
                for s in &mut self.series {
                    if !s.visible {
                        continue;
                    }
                    if matches!(s.status, PlotStatus::Sampling) {
                        let prev_slow = s.sampling_elapsed >= 0.35;
                        s.sampling_elapsed += dt;
                        if !prev_slow && s.sampling_elapsed >= 0.35 {
                            anim_dirty = true;
                        }
                    } else {
                        s.sampling_elapsed = 0.0;
                    }
                    if let Some(morph) = &mut s.morph {
                        anim_dirty = true;
                        if !morph.step(dt) {
                            s.morph = None;
                        }
                    }
                }
                if anim_dirty {
                    self.dirty = true;
                    ctx.request_paint();
                }
                if std::mem::take(&mut self.notify_view) {
                    ctx.emit_action(UiActionKind::ViewChanged);
                }
            }
            UiEventKind::Pointer(p)
                if !finite(p.position) || p.kind == PointerEventKind::Cancel =>
            {
                self.cancel(ctx)
            }
            UiEventKind::Pointer(p) => match p.kind {
                PointerEventKind::Down if contains(self.plot_rect(), p.position) => {
                    if p.button == PointerButton::Primary
                        && let Some(btn_idx) = self.overlay_button_at(p.position)
                    {
                        let rect = self.plot_rect();
                        let center = (rect.min + rect.max) * 0.5;
                        let changed = match btn_idx {
                            0 => self.animate_zoom_at(1.25, center, 14.0),
                            1 => self.animate_zoom_at(0.8, center, 14.0),
                            _ => self.animate_reset_view(),
                        };
                        if changed == Ok(true) {
                            ctx.request_paint();
                            if self.mode == PlotViewMode::Controlled {
                                self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                            }
                        }
                        ctx.request_focus();
                        ctx.stop_propagation();
                        return;
                    }
                    if self.drag.is_none() {
                        let point = if p.button == PointerButton::Primary {
                            self.point_at(p.position).map(|(id, start)| GrabbedPoint {
                                id: id.to_owned(),
                                start,
                                last: start,
                                rect: self.plot_rect(),
                            })
                        } else {
                            None
                        };
                        if point.is_none() && self.pan_axes == PlotAxes::None {
                            return;
                        }
                        // 双击画布平滑复位视口（对齐原型：双击复位）。
                        if p.button == PointerButton::Primary && point.is_none() {
                            if let Some((t0, pos0)) = self.last_click
                                && (self.clock_seconds - t0) <= 0.35
                                && (p.position - pos0).length() <= 6.0
                            {
                                self.last_click = None;
                                if self.animate_reset_view() == Ok(true) {
                                    ctx.request_paint();
                                    if self.mode == PlotViewMode::Controlled {
                                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                                    }
                                }
                                ctx.request_focus();
                                ctx.stop_propagation();
                                return;
                            }
                            self.last_click = Some((self.clock_seconds, p.position));
                        }
                        ctx.set_cursor_icon(CursorIcon::Grabbing);
                        self.drag = Some(Drag {
                            origin: p.position,
                            initial: self.view,
                            button: p.button,
                            point,
                        });
                        self.hover = None;
                        ctx.request_paint();
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.emit_action(UiActionKind::Pressed);
                    }
                    ctx.stop_propagation();
                }
                PointerEventKind::Move | PointerEventKind::Up
                    if let Some(mut d) = self.drag.take() =>
                {
                    if p.kind == PointerEventKind::Up && p.button != d.button {
                        self.drag = Some(d);
                        ctx.stop_propagation();
                        return;
                    }
                    if let Some(point) = &mut d.point {
                        if p.kind == PointerEventKind::Move {
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        }
                        if d.initial != self.view || point.rect != self.plot_rect() {
                            self.drag = Some(d);
                            self.cancel(ctx);
                            return;
                        }
                        // Keep the initial grab offset even as the host replaces annotations.
                        if let (Some(start), Some(current)) = (
                            self.screen_to_world(d.origin),
                            self.screen_to_world(p.position),
                        ) {
                            point.request(
                                ctx,
                                PlotPoint::new(
                                    (point.start.x + (current.x - start.x))
                                        .clamp(self.view.x[0], self.view.x[1]),
                                    (point.start.y + (current.y - start.y))
                                        .clamp(self.view.y[0], self.view.y[1]),
                                ),
                            );
                        }
                    } else {
                        if p.kind == PointerEventKind::Move {
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        }
                        let changed = self
                            .pan_candidate(d.initial, p.position - d.origin)
                            .and_then(|v| self.request_view(v));
                        let candidate = self.pending_view.unwrap_or(self.view);
                        if changed == Ok(true) {
                            self.emit_view(ctx, candidate);
                        }
                    }
                    if p.kind == PointerEventKind::Up {
                        if contains(self.plot_rect(), p.position) {
                            ctx.set_cursor_icon(CursorIcon::Crosshair);
                        } else {
                            ctx.set_cursor_icon(CursorIcon::Default);
                        }
                        ctx.release_pointer();
                        ctx.emit_action(UiActionKind::Released);
                        ctx.request_paint();
                    } else {
                        self.drag = Some(d);
                    }
                    ctx.stop_propagation();
                }
                PointerEventKind::Move if contains(self.plot_rect(), p.position) => {
                    if let Some(btn_idx) = self.overlay_button_at(p.position) {
                        ctx.set_cursor_icon(CursorIcon::Pointer);
                        self.hovered_overlay = Some(btn_idx);
                        self.hover = None;
                    } else {
                        self.hovered_overlay = None;
                        if self.point_at(p.position).is_some() {
                            ctx.set_cursor_icon(CursorIcon::Pointer);
                        } else {
                            ctx.set_cursor_icon(CursorIcon::Crosshair);
                        }
                        self.hover = Some(p.position);
                    }
                    self.dirty = true;
                    ctx.request_paint();
                }
                PointerEventKind::Leave => {
                    ctx.set_cursor_icon(CursorIcon::Default);
                    self.hover = None;
                    self.hovered_overlay = None;
                    self.dirty = true;
                    ctx.request_paint();
                }
                _ => {}
            },
            UiEventKind::Zoom { position, factor } if self.accepts_wheel_input_at(*position) => {
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(*factor, *position, 18.0)
                } else {
                    self.zoom_at(*factor, *position)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Wheel(w) if self.accepts_wheel_input_at(w.position) && finite(w.delta) => {
                let factor = (-w.delta.y as f64 * 0.002).clamp(-2., 2.).exp();
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(factor, w.position, 18.0)
                } else {
                    self.zoom_at(factor, w.position)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Text(text)
                if ctx.is_focused() && matches!(text.text.as_str(), "+" | "=" | "-") =>
            {
                let factor = if text.text == "-" { 0.8 } else { 1.25 };
                let rect = self.plot_rect();
                let center = (rect.min + rect.max) * 0.5;
                let changed = if self.mode == PlotViewMode::Autonomous {
                    self.animate_zoom_at(factor, center, 16.0)
                } else {
                    self.zoom_at(factor, center)
                };
                if changed == Ok(true) {
                    ctx.request_paint();
                    if self.mode == PlotViewMode::Controlled {
                        self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                    }
                }
                ctx.stop_propagation();
            }
            UiEventKind::Key(k) if ctx.is_focused() => {
                let d = match k.key {
                    UiKey::ArrowLeft => Some(Vec2::new(32., 0.)),
                    UiKey::ArrowRight => Some(Vec2::new(-32., 0.)),
                    UiKey::ArrowUp => Some(Vec2::new(0., 32.)),
                    UiKey::ArrowDown => Some(Vec2::new(0., -32.)),
                    _ => None,
                };
                let changed =
                    if let Some(d) = d {
                        self.pan_pixels(d)
                    } else {
                        match k.key {
                            UiKey::Escape => {
                                self.cancel(ctx);
                                return;
                            }
                            UiKey::Home => {
                                let v = self.initial;
                                self.request_view(v)
                            }
                            UiKey::PageUp => self
                                .zoom_at(1.25, (self.plot_rect().min + self.plot_rect().max) * 0.5),
                            UiKey::PageDown => self
                                .zoom_at(0.8, (self.plot_rect().min + self.plot_rect().max) * 0.5),
                            _ => return,
                        }
                    };
                if changed == Ok(true) {
                    self.emit_view(ctx, self.pending_view.unwrap_or(self.view));
                }
                ctx.stop_propagation();
            }
            UiEventKind::Focus(f) if f.kind == UiFocusEventKind::Out => self.cancel(ctx),
            _ => {}
        }
    }
    fn render(&self, r: &mut Renderer) {
        self.paint(r);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            focus_policy: FocusPolicy::Strong,
            escape_cancels_pointer_capture: true,
            layout_support: LayoutSupport::Slot,
            needs_frame: self.notify_view
                || self.view_spring.is_some()
                || self
                    .series
                    .iter()
                    .any(|s| s.visible && (s.job.is_some() || s.morph.is_some())),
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

impl eui::BoundedSemanticsWidget for Plot {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            label: Some("函数曲线图".into()),
            description: Some(format!(
                "x {} 到 {}，y {} 到 {}。拖动平移，滚轮缩放；方向键平移，Page Up/Down缩放，Home复位。",
                self.view.x[0], self.view.x[1], self.view.y[0], self.view.y[1]
            )),
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for Plot {
    fn measure_with(&self, i: MeasureInput) -> Vec2 {
        i.constraints.constrain(Vec2::new(
            i.known_outer_size[0].unwrap_or(640.),
            i.known_outer_size[1].unwrap_or(400.),
        ))
    }
    fn arrange_in_slot(&mut self, r: Rect) {
        if self.bounds != r {
            let old_rect = self.plot_rect();
            let size_changed = self.bounds.size() != r.size();
            self.bounds = r;
            if size_changed {
                if self.aspect == PlotAspect::EqualUnits {
                    let new_rect = self.plot_rect();
                    let candidate = if old_rect.width() > 0. && old_rect.height() > 0. {
                        let pixels = if self.mode == PlotViewMode::Controlled {
                            self.accepted_pixels.unwrap_or(old_rect.size())
                        } else {
                            old_rect.size()
                        };
                        let scale = ((self.view.x[1] - self.view.x[0]) / pixels.x as f64)
                            .max((self.view.y[1] - self.view.y[0]) / pixels.y as f64);
                        let cx = self.view.x[0] * 0.5 + self.view.x[1] * 0.5;
                        let cy = self.view.y[0] * 0.5 + self.view.y[1] * 0.5;
                        PlotView::new(
                            [
                                cx - scale * new_rect.width() as f64 * 0.5,
                                cx + scale * new_rect.width() as f64 * 0.5,
                            ],
                            [
                                cy - scale * new_rect.height() as f64 * 0.5,
                                cy + scale * new_rect.height() as f64 * 0.5,
                            ],
                        )
                    } else {
                        self.normalized_view(self.view)
                    };
                    if let Ok(view) = candidate {
                        if self.mode == PlotViewMode::Controlled {
                            if view != self.view {
                                self.pending_view = Some(view);
                                self.notify_view = true;
                            }
                        } else {
                            let _ = self.install_view(view);
                        }
                    }
                }
                self.restart();
            }
            self.dirty = true;
        }
    }
    fn accepts_wheel_input(&self) -> bool {
        self.zoom_axes != PlotAxes::None
    }
    fn accepts_wheel_input_at(&self, p: Vec2) -> bool {
        self.accepts_wheel_input() && contains(self.plot_rect(), p)
    }
}
