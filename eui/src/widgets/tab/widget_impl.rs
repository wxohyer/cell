//! TabView 对 Widget、BoundedSemanticsWidget 与 WidgetSurface 接口的实现。

use super::*;

impl Widget for TabView {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            if self.advance_motion(*delta_seconds, ctx.motion_theme()) {
                ctx.request_paint();
            }
            return;
        }
        if matches!(&event.kind, UiEventKind::Pointer(pointer) if pointer.kind == PointerEventKind::Cancel)
        {
            self.reset_transient_tab_state();
            self.dirty = true;
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }
        if !self.enabled {
            return;
        }
        if matches!(&event.kind, UiEventKind::Key(key) if key.key == super::super::widget::UiKey::Escape) {
            self.reset_transient_tab_state();
            self.dirty = true;
            ctx.release_pointer();
            ctx.request_paint();
            return;
        }

        let handled_key = if let UiEventKind::Key(key) = &event.kind {
            if ctx.phase() != UiEventPhase::Target
                || !ctx.is_focused()
                || key.modifiers.shift
                || key.modifiers.control
                || key.modifiers.alt
                || key.modifiers.command
            {
                return;
            }
            self.tab_bar_visibility == TabBarVisibility::Visible
                && self.pages.iter().any(|page| page.enabled)
                && matches!(
                    key.key,
                    super::super::widget::UiKey::ArrowLeft
                        | super::super::widget::UiKey::ArrowRight
                        | super::super::widget::UiKey::ArrowUp
                        | super::super::widget::UiKey::ArrowDown
                        | super::super::widget::UiKey::Home
                        | super::super::widget::UiKey::End
                        | super::super::widget::UiKey::Enter
                        | super::super::widget::UiKey::Space
                )
        } else {
            false
        };
        if let UiEventKind::Wheel(wheel) = &event.kind {
            if ctx.phase() == UiEventPhase::Target && self.accepts_wheel_input_at(wheel.position) {
                // 水平页签栏也接收普通鼠标滚轮。
                let delta = if wheel.delta.x.abs() >= wheel.delta.y.abs() {
                    wheel.delta.x
                } else {
                    wheel.delta.y
                };
                if delta.is_finite() && self.tab_scroll.set_offset(self.tab_scroll.offset + delta) {
                    self.reveal_active_tab = false;
                    self.reset_transient_tab_state();
                    self.dirty = true;
                    self.layout_dirty = true;
                    ctx.request_layout();
                }
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state_impl(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
            if handled_key {
                ctx.stop_propagation();
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        let mut width = self.style.outer_padding.x * 2.0 + self.style.content_padding.x * 2.0;
        let mut height = self.style.outer_padding.y * 2.0 + self.style.content_padding.y * 2.0;

        let mut tab_width = 0.0;
        let mut tab_height = 0.0;
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            tab_width = self.style.outer_padding.x * 2.0;
            tab_height = self.style.tab_bar_height;
            for (index, page) in self.pages.iter().enumerate() {
                let label_size = estimate_text_size(&page.title, self.style.font_size);
                tab_height = tab_height
                    .max(label_size.y + self.style.tab_padding.y * 2.0)
                    .max(self.style.tab_bar_height);
                let close_extra = if page.closable && !page.pinned {
                    self.style.close_button_size.x + self.style.close_button_padding
                } else {
                    0.0
                };
                let width_needed = self.style.constrain_tab_width(
                    label_size.x
                        + tab_icon_space(page)
                        + self.style.tab_padding.x * 2.0
                        + close_extra,
                );
                tab_width += width_needed;
                if index + 1 < self.pages.len() {
                    tab_width += self.style.tab_spacing;
                }
            }
        }

        if !self.pages.is_empty() && self.tab_bar_visibility == TabBarVisibility::Visible {
            height += tab_height + self.style.bar_content_gap;
        }

        if let Some(page) = self.active_page() {
            let preferred = page.content().preferred_size();
            width = width.max(tab_width.max(
                self.style.outer_padding.x * 2.0 + self.style.content_padding.x * 2.0 + preferred.x,
            ));
            height += preferred.y;
        }

        Vec2::new(width.max(120.0), height.max(tab_height + 60.0))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(0.0);
        let height = max_size.y.max(0.0);
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.bounds = new_bounds;
        }

        let mut layouts = Vec::with_capacity(self.pages.len());
        let mut cursor_x = origin.x + self.style.outer_padding.x;
        let bar_min_y = origin.y + self.style.outer_padding.y;
        let mut bar_height = if self.tab_bar_visibility == TabBarVisibility::Visible {
            self.style.tab_bar_height
        } else {
            0.0
        };
        let mut label_sizes: Vec<Vec2> = Vec::with_capacity(self.pages.len());
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            for page in &self.pages {
                let label_size = estimate_text_size(&page.title, self.style.font_size);
                bar_height = bar_height
                    .max(label_size.y + self.style.tab_padding.y * 2.0)
                    .max(self.style.tab_bar_height);
                label_sizes.push(label_size);
            }
        }
        let bar_max_y =
            (bar_min_y + bar_height).min(origin.y + height - self.style.outer_padding.y);
        let new_bar_bounds = Rect::from_min_max(
            Vec2::new(cursor_x, bar_min_y),
            Vec2::new(origin.x + width - self.style.outer_padding.x, bar_max_y),
        );
        let bar_width_changed = self.tab_bar_bounds.width() != new_bar_bounds.width();
        if self.tab_bar_bounds.min != new_bar_bounds.min
            || self.tab_bar_bounds.max != new_bar_bounds.max
        {
            self.tab_bar_bounds = new_bar_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.tab_bar_bounds = new_bar_bounds;
        }

        let tab_widths = self
            .pages
            .iter()
            .zip(label_sizes.iter())
            .map(|(page, label_size)| {
                let close_extra = if page.closable && !page.pinned {
                    self.style.close_button_size.x + self.style.close_button_padding
                } else {
                    0.0
                };
                self.style.constrain_tab_width(
                    label_size.x
                        + tab_icon_space(page)
                        + self.style.tab_padding.x * 2.0
                        + close_extra,
                )
            })
            .collect::<Vec<_>>();
        let strip_bounds = self.tab_strip_bounds();
        let viewport_width = strip_bounds.width().max(0.0);
        let total_width = tab_widths.iter().sum::<f32>()
            + self.style.tab_spacing * tab_widths.len().saturating_sub(1) as f32;
        self.total_tabs_width = total_width;
        self.tab_scroll.max_scroll = (total_width - viewport_width).max(0.0);
        self.tab_scroll.clamp_offset();
        if (self.reveal_active_tab || self.reveal_focused_tab || bar_width_changed)
            && let Some(active) = (if self.reveal_focused_tab {
                self.focused_index()
            } else {
                self.active
            })
            .filter(|index| *index < tab_widths.len())
        {
            let start = tab_widths.iter().take(active).sum::<f32>()
                + self.style.tab_spacing * active as f32;
            let end = start + tab_widths[active];
            if end > self.tab_scroll.offset + viewport_width {
                self.tab_scroll.set_offset(end - viewport_width);
            } else if start < self.tab_scroll.offset {
                self.tab_scroll.set_offset(start);
            }
        }
        self.reveal_active_tab = false;
        self.reveal_focused_tab = false;
        cursor_x = self.tab_bar_bounds.min.x - self.tab_scroll.offset;
        for (index, page) in self.pages.iter().enumerate().take(label_sizes.len()) {
            let tab_width = tab_widths[index];
            let tab_max_x = cursor_x + tab_width;
            let vertical_inset = self
                .style
                .tab_vertical_inset
                .max(0.0)
                .min(self.tab_bar_bounds.height() * 0.5);
            let bottom_inset = match self.style.appearance {
                TabBarAppearance::Classic => vertical_inset,
                TabBarAppearance::ConnectedFolder => 0.0,
            };
            let tab_bounds = Rect::from_min_max(
                Vec2::new(cursor_x, self.tab_bar_bounds.min.y + vertical_inset),
                Vec2::new(tab_max_x, self.tab_bar_bounds.max.y - bottom_inset),
            );
            let mut text_area_min = tab_bounds.min.x + self.style.tab_padding.x;
            let mut text_area_max = tab_bounds.max.x - self.style.tab_padding.x;
            let close_visible = page.closable
                && !page.pinned
                && tab_bounds.width()
                    >= self.style.tab_padding.x * 2.0
                        + self.style.close_button_size.x
                        + self.style.close_button_padding;
            if close_visible {
                text_area_max -= self.style.close_button_size.x + self.style.close_button_padding;
            }
            let icon_rect = if page.icon.is_some()
                && text_area_max - text_area_min >= TAB_ICON_SIZE
                && tab_bounds.height() >= TAB_ICON_SIZE
            {
                let rect = Rect::from_min_max(
                    Vec2::new(
                        text_area_min,
                        tab_bounds.min.y + (tab_bounds.height() - TAB_ICON_SIZE) * 0.5,
                    ),
                    Vec2::new(
                        text_area_min + TAB_ICON_SIZE,
                        tab_bounds.min.y + (tab_bounds.height() + TAB_ICON_SIZE) * 0.5,
                    ),
                );
                text_area_min += TAB_ICON_SIZE + TAB_ICON_GAP;
                Some(rect)
            } else {
                None
            };
            let available_width = (text_area_max - text_area_min).max(0.0);
            let display_title =
                ellipsize_tab_title(&page.title, self.style.font_size, available_width);
            let label_size = estimate_text_size(&display_title, self.style.font_size);
            let text_x = match self.style.appearance {
                TabBarAppearance::Classic => {
                    text_area_min + (available_width - label_size.x).max(0.0) * 0.5
                }
                TabBarAppearance::ConnectedFolder => text_area_min,
            };
            let text_origin = Vec2::new(
                text_x,
                tab_bounds.min.y + (tab_bounds.height() - label_size.y).max(0.0) * 0.5,
            );
            let text_clip = Rect::from_min_max(
                Vec2::new(
                    text_area_min.max(strip_bounds.min.x),
                    tab_bounds.min.y.max(strip_bounds.min.y),
                ),
                Vec2::new(
                    text_area_max
                        .min(strip_bounds.max.x)
                        .max(text_area_min.max(strip_bounds.min.x)),
                    tab_bounds.max.y.min(strip_bounds.max.y),
                ),
            );

            let close_rect = if close_visible {
                let close_max_x = tab_bounds.max.x - self.style.tab_padding.x;
                let close_min_x = close_max_x - self.style.close_button_size.x;
                let close_min_y = tab_bounds.min.y
                    + (tab_bounds.height() - self.style.close_button_size.y).max(0.0) * 0.5;
                let close_max_y = close_min_y + self.style.close_button_size.y;
                Some(Rect::from_min_max(
                    Vec2::new(close_min_x, close_min_y),
                    Vec2::new(close_max_x, close_max_y),
                ))
            } else {
                None
            };

            layouts.push(TabLayout {
                bounds: tab_bounds,
                icon_rect,
                text_origin,
                display_title,
                text_clip,
                close_rect,
            });
            cursor_x = tab_bounds.max.x + self.style.tab_spacing;
        }

        let layouts_changed = self.layouts.len() != layouts.len()
            || self.layouts.iter().zip(layouts.iter()).any(|(a, b)| {
                a.bounds != b.bounds
                    || a.icon_rect != b.icon_rect
                    || a.text_origin != b.text_origin
                    || a.text_clip != b.text_clip
                    || a.close_rect != b.close_rect
            });
        if layouts_changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.layouts = layouts;

        let content_min_y = if self.tab_bar_visibility == TabBarVisibility::Visible {
            self.tab_bar_bounds.max.y + self.style.bar_content_gap
        } else {
            origin.y + self.style.outer_padding.y + self.style.content_padding.y
        };
        let content_min = Vec2::new(
            origin.x + self.style.outer_padding.x + self.style.content_padding.x,
            content_min_y,
        );
        let content_max = Vec2::new(
            origin.x + width - self.style.outer_padding.x - self.style.content_padding.x,
            origin.y + height - self.style.outer_padding.y - self.style.content_padding.y,
        );
        let new_content_bounds = Rect::from_min_max(content_min, content_max);
        if self.content_bounds.min != new_content_bounds.min
            || self.content_bounds.max != new_content_bounds.max
        {
            self.content_bounds = new_content_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        } else {
            self.content_bounds = new_content_bounds;
        }

        let content_size = Vec2::new(
            (content_max.x - content_min.x).max(0.0),
            (content_max.y - content_min.y).max(0.0),
        );

        if let Some(page) = self.active_page_mut() {
            page.content
                .arrange(Rect::from_min_max(content_min, content_min + content_size));
        }
        self.layout_dirty = false;

        // 布局可以更新子内容，但仅在几何变化时标脏。
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        draw_container_background(renderer, self.bounds, &self.style.container);

        let tab_strip_bounds = self.tab_strip_bounds();
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            if self.style.appearance == TabBarAppearance::ConnectedFolder {
                if self.tab_bar_bounds.width() > 0.0
                    && self.tab_bar_bounds.height() > 0.0
                    && self.style.bar_background.a() > 0
                {
                    let top_radii = CornerRadii::new(
                        self.style.tab_corner_radii.top_left.max(0.0),
                        self.style.tab_corner_radii.top_right.max(0.0),
                        0.0,
                        0.0,
                    );
                    renderer.draw_surface(flat_surface_instance(
                        self.tab_bar_bounds,
                        top_radii,
                        Some(self.style.bar_background),
                        None,
                    ));
                }
            } else {
                renderer.draw_rect(self.tab_bar_bounds, Some(self.style.bar_background), None);
            }
            if self.style.appearance == TabBarAppearance::ConnectedFolder
                && self.tab_bar_bounds.height() >= 1.0
            {
                // 底部 1px 分隔线：跳过活动页签及其外展内凹圆角所占区间，避免在活动页签底部透出细线。
                let y0 = self.tab_bar_bounds.max.y - 1.0;
                let y1 = self.tab_bar_bounds.max.y;
                let active_gap = self
                    .active
                    .and_then(|idx| self.layouts.get(idx))
                    .map(|layout| {
                        let b = layout.bounds;
                        let r_fillet = self
                            .style
                            .active_fillet_radius
                            .max(0.0)
                            .min(b.height() * 0.45);
                        let at_left = b.min.x <= self.tab_bar_bounds.min.x + 0.5;
                        let at_right = b.max.x >= self.tab_bar_bounds.max.x - 0.5;
                        let min_x = if at_left {
                            self.tab_bar_bounds.min.x
                        } else {
                            (b.min.x - r_fillet).max(self.tab_bar_bounds.min.x)
                        }
                        .min(tab_strip_bounds.max.x);
                        let max_x = if at_right {
                            tab_strip_bounds.max.x
                        } else {
                            (b.max.x + r_fillet).min(tab_strip_bounds.max.x)
                        }
                        .max(min_x);
                        (min_x, max_x)
                    });
                if let Some((gap_min_x, gap_max_x)) = active_gap {
                    if gap_min_x > self.tab_bar_bounds.min.x {
                        renderer.draw_rect(
                            Rect::from_min_max(
                                Vec2::new(self.tab_bar_bounds.min.x, y0),
                                Vec2::new(gap_min_x, y1),
                            ),
                            Some(self.style.bar_border_color),
                            None,
                        );
                    }
                    if self.tab_bar_bounds.max.x > gap_max_x {
                        renderer.draw_rect(
                            Rect::from_min_max(
                                Vec2::new(gap_max_x, y0),
                                Vec2::new(self.tab_bar_bounds.max.x, y1),
                            ),
                            Some(self.style.bar_border_color),
                            None,
                        );
                    }
                } else {
                    renderer.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(self.tab_bar_bounds.min.x, y0),
                            self.tab_bar_bounds.max,
                        ),
                        Some(self.style.bar_border_color),
                        None,
                    );
                }
            }
            renderer.push_clip(tab_strip_bounds);
        }
        let cull_tabs = self.tab_bar_visibility == TabBarVisibility::Visible
            && !renderer.is_recording_widgets();
        if self.style.appearance == TabBarAppearance::ConnectedFolder {
            // Pass 1: 绘制非活动页签（悬停柔光底面、相邻非活动页签间的细微竖线、悬停淡入关闭按钮）。
            for (index, page) in self.pages.iter().enumerate().take(self.layouts.len()) {
                if self.active == Some(index) {
                    continue;
                }
                let layout = &self.layouts[index];
                if cull_tabs {
                    if layout.bounds.max.x < tab_strip_bounds.min.x {
                        continue;
                    }
                    if layout.bounds.min.x > tab_strip_bounds.max.x {
                        break;
                    }
                }
                let hover_t = if self.dragged_tab.is_some() {
                    0.0
                } else {
                    self.tab_hover_factor(index)
                };
                let is_dragged = self.dragged_tab == Some(page.id);
                let mut text_color = if hover_t > 0.0 {
                    super::super::visual::lerp_color(
                        self.style.inactive_text_color,
                        self.style.hover_text_color,
                        hover_t,
                    )
                } else {
                    self.style.inactive_text_color
                };
                if !self.enabled || !page.enabled || is_dragged {
                    text_color = super::super::visual::multiply_alpha(text_color, 0.42);
                }
                if hover_t > 0.0 {
                    let hover_rect = Rect::from_min_max(
                        layout.bounds.min,
                        Vec2::new(
                            layout.bounds.max.x,
                            (self.tab_bar_bounds.max.y - 1.0).max(layout.bounds.min.y),
                        ),
                    );
                    let hover_fill = super::super::visual::lerp_color(
                        Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                        self.style.hover_tab_color,
                        hover_t,
                    );
                    if hover_rect.width() > 0.0 && hover_rect.height() > 0.0 && hover_fill.a() > 0 {
                        renderer.draw_surface(flat_surface_instance(
                            hover_rect,
                            self.style.tab_corner_radii,
                            Some(hover_fill),
                            None,
                        ));
                    }
                }
                // 相邻非活动页签且两侧均未悬停时绘制 1px 居中竖向分隔线。
                if index + 1 < self.pages.len()
                    && self.active != Some(index + 1)
                    && self.hovered_tab != Some(index)
                    && self.hovered_tab != Some(index + 1)
                {
                    let div_h = (layout.bounds.height() * 0.46).clamp(10.0, 16.0);
                    let div_y0 = layout.bounds.min.y + (layout.bounds.height() - div_h) * 0.5;
                    let div_x = (layout.bounds.max.x - 0.5).round();
                    renderer.draw_rect(
                        Rect::from_min_max(
                            Vec2::new(div_x, div_y0),
                            Vec2::new(div_x + 1.0, div_y0 + div_h),
                        ),
                        Some(self.style.divider_color),
                        None,
                    );
                }
                let mut close_alpha = self.close_button_visibility_alpha(index, hover_t);
                if is_dragged {
                    close_alpha *= 0.42;
                }
                self.render_tab_foreground(renderer, index, page, layout, text_color, close_alpha);
            }
            // Pass 2: 顶层绘制活动页签（顶部圆角 + 底部外展内凹圆角 + 连续 1px 轮廓线，覆盖底边线无缝衔接画布）。
            if let Some(active_index) = self.active
                && active_index < self.layouts.len()
                && active_index < self.pages.len()
            {
                let page = &self.pages[active_index];
                let layout = &self.layouts[active_index];
                let in_view = !cull_tabs
                    || (layout.bounds.max.x + self.style.active_fillet_radius
                        >= tab_strip_bounds.min.x
                        && layout.bounds.min.x - self.style.active_fillet_radius
                            <= tab_strip_bounds.max.x);
                if in_view {
                    let is_dragged = self.dragged_tab == Some(page.id);
                    self.render_connected_folder_active_chrome(renderer, layout.bounds);
                    let mut text_color = self.style.active_text_color;
                    if !self.enabled || !page.enabled || is_dragged {
                        text_color = super::super::visual::multiply_alpha(text_color, 0.42);
                    }
                    let mut close_alpha = self.close_button_visibility_alpha(active_index, 0.0);
                    if is_dragged {
                        close_alpha *= 0.42;
                    }
                    self.render_tab_foreground(
                        renderer,
                        active_index,
                        page,
                        layout,
                        text_color,
                        close_alpha,
                    );
                }
            }
        } else {
            for (index, page) in self.pages.iter().enumerate().take(self.layouts.len()) {
                let layout = &self.layouts[index];
                if cull_tabs {
                    if layout.bounds.max.x < self.tab_bar_bounds.min.x {
                        continue;
                    }
                    if layout.bounds.min.x > self.tab_bar_bounds.max.x {
                        break;
                    }
                }
                let is_dragged = self.dragged_tab == Some(page.id);
                let mut color = self.style.inactive_tab_color;
                let mut text_color = self.style.inactive_text_color;
                let hover_t = if self.active == Some(index) {
                    color = self.style.active_tab_color;
                    text_color = self.style.active_text_color;
                    0.0
                } else if self.dragged_tab.is_some() {
                    0.0
                } else {
                    let t = self.tab_hover_factor(index);
                    if t > 0.0 {
                        color = super::super::visual::lerp_color(
                            self.style.inactive_tab_color,
                            self.style.hover_tab_color,
                            t,
                        );
                        text_color = super::super::visual::lerp_color(
                            self.style.inactive_text_color,
                            self.style.hover_text_color,
                            t,
                        );
                    }
                    t
                };
                if !self.enabled || !page.enabled || is_dragged {
                    text_color = super::super::visual::multiply_alpha(text_color, 0.42);
                }
                if layout.bounds.width() > 0.0 && layout.bounds.height() > 0.0 && color.a() > 0 {
                    renderer.draw_surface(flat_surface_instance(
                        layout.bounds,
                        self.style.tab_corner_radii,
                        Some(color),
                        None,
                    ));
                }
                let mut close_alpha = self.close_button_visibility_alpha(index, hover_t);
                if is_dragged {
                    close_alpha *= 0.42;
                }
                self.render_tab_foreground(renderer, index, page, layout, text_color, close_alpha);
            }
        }
        if self.tab_bar_visibility == TabBarVisibility::Visible {
            renderer.pop_clip();
        }

        if let Some(page) = self.active_page() {
            let bounds = self.content_bounds;
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                renderer.push_clip(bounds);
                renderer.render_widget(page.content());
                renderer.pop_clip();
            } else {
                renderer.render_widget(page.content());
            }
        }
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(page) = self.active_page_mut() {
            page.content_mut().mark_clean();
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(page) = self.active_page() {
            visitor(page.content());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(page) = self.active_page_mut() {
            visitor(page.content_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(TabStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled
                && self.tab_bar_visibility == TabBarVisibility::Visible
                && self.pages.iter().any(|page| page.enabled)
            {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            needs_frame: self.hover_motion.is_active() || self.close_hover_motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for TabView {

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if self.tab_bar_visibility == TabBarVisibility::Hidden {
            return Vec::new();
        }
        self.pages
            .iter()
            .enumerate()
            .filter_map(|(index, page)| {
                let bounds = self.tab_bounds(page.id())?;
                Some(crate::SemanticsNode {
                    id: page.id().as_uuid(),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.enabled && page.enabled,
                    focused: self.focused && self.focused_tab == Some(page.id),
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Tab,
                        label: Some(page.title.clone()),
                        selected: Some(self.active == Some(index)),
                        actions: if self.enabled && page.enabled {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: Vec::new(),
                })
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled
            || self.tab_bar_visibility == TabBarVisibility::Hidden
            || !matches!(
                action,
                crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
            )
        {
            return None;
        }
        let id = self
            .pages
            .iter()
            .find(|page| page.id().as_uuid() == target && page.enabled)?
            .id();
        let index = self.pages.iter().position(|page| page.id == id)?;
        self.focused = true;
        self.focus_visible = true;
        self.focus_tab_index(index);
        if *action == crate::SemanticsAction::Focus {
            return Some(WidgetUpdate {
                layout_requested: self.layout_dirty,
                ..Default::default()
            });
        }
        let previous = self.active;
        self.set_active(id);
        self.reveal_active_tab = true;
        self.dirty = true;
        self.layout_dirty = true;
        Some(WidgetUpdate {
            layout_requested: true,
            ..self.event_update(if previous == self.active {
                TabEvent::None
            } else {
                TabEvent::Selected(id)
            })
        })
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::TabList,
            value: self.active_page().map(|page| page.title.clone()),
            ..WidgetSemantics::default()
        }
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.active_page().is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 {
            self.active_page().map(|page| page.content())
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 {
            self.active_page_mut().map(|page| page.content_mut())
        } else {
            None
        }
    }
}

impl crate::widgets::widget::WidgetSurface for TabView {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if self.tab_bar_visibility == TabBarVisibility::Hidden {
            return;
        }
        let clip = collector.clip();
        for (page, layout) in self.pages.iter().zip(&self.layouts) {
            if let (Some(icon), Some(rect)) = (page.icon(), layout.icon_rect)
                && rect.max.x > clip.min.x.max(self.tab_bar_bounds.min.x)
                && rect.min.x < clip.max.x.min(self.tab_bar_bounds.max.x)
                && rect.max.y > clip.min.y.max(self.tab_bar_bounds.min.y)
                && rect.min.y < clip.max.y.min(self.tab_bar_bounds.max.y)
            {
                collector.request(icon, rect);
            }
        }
    }

    fn accepts_wheel_input_at(&self, position: Vec2) -> bool {
        let strip = self.tab_strip_bounds();
        self.tab_bar_visibility == TabBarVisibility::Visible
            && strip.width() > f32::EPSILON
            && strip.height() > f32::EPSILON
            && self.tab_scroll.max_scroll > f32::EPSILON
            && rect_contains(strip, position)
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for page in &self.pages {
            visitor(page.content());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for page in &mut self.pages {
            visitor(page.content_mut());
        }
    }

    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.content_bounds())
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.tab_bar_visibility == TabBarVisibility::Visible
            && rect_contains(self.tab_bar_bounds(), position)
    }
}

impl TabView {
    fn tab_hover_factor(&self, index: usize) -> f32 {
        if self.hovered_tab == Some(index)
            || (self.hovered_tab.is_none() && self.last_hovered_tab == Some(index))
        {
            self.hover_motion.hover()
        } else {
            0.0
        }
    }

    fn close_button_visibility_alpha(&self, index: usize, hover_t: f32) -> f32 {
        match self.style.close_button_visibility {
            TabCloseButtonVisibility::Always => 1.0,
            TabCloseButtonVisibility::ActiveOrHover => {
                if self.active == Some(index)
                    || self.pressed_close == Some(index)
                    || self.hovered_close == Some(index)
                {
                    1.0
                } else {
                    hover_t.clamp(0.0, 1.0)
                }
            }
            TabCloseButtonVisibility::HoverOnly => {
                if self.pressed_close == Some(index) || self.hovered_close == Some(index) {
                    1.0
                } else if self.active == Some(index) {
                    if self.hovered_tab == Some(index) {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    hover_t.clamp(0.0, 1.0)
                }
            }
        }
    }

    fn render_connected_folder_active_chrome(&self, renderer: &mut Renderer, bounds: Rect) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let fill = self.style.active_tab_color;
        let border = self.style.active_border_color;
        let stroke_w = if border.a() > 0 { 1.0 } else { 0.0 };

        let r_fillet = self
            .style
            .active_fillet_radius
            .max(0.0)
            .min(bounds.height() * 0.45);
        let r_top_l = self
            .style
            .tab_corner_radii
            .top_left
            .max(0.0)
            .min(bounds.width() * 0.5)
            .min(bounds.height() * 0.5);
        let r_top_r = self
            .style
            .tab_corner_radii
            .top_right
            .max(0.0)
            .min(bounds.width() * 0.5)
            .min(bounds.height() * 0.5);

        let at_top_edge = bounds.min.y <= self.tab_bar_bounds.min.y + 0.5;
        let at_left_edge = bounds.min.x <= self.tab_bar_bounds.min.x + 0.5;
        let at_right_edge = bounds.max.x >= self.tab_bar_bounds.max.x - 0.5;
        let has_left_ear = r_fillet > 0.5 && !at_left_edge;
        let has_right_ear = r_fillet > 0.5 && !at_right_edge;
        let ear_r = r_fillet + stroke_w;

        // 1) Active tab body fill via analytic SDF Surface (zero CPU corner tessellation).
        // Extend max.y past the tab_strip_bounds clip so the bottom SDF AA feather never
        // produces a faint hairline seam at the junction with the content area.
        if fill.a() > 0 {
            let fill_rect = Rect::from_min_max(
                bounds.min,
                Vec2::new(bounds.max.x, bounds.max.y + 2.0),
            );
            renderer.draw_surface(flat_surface_instance(
                fill_rect,
                CornerRadii::new(r_top_l, r_top_r, 0.0, 0.0),
                Some(fill),
                None,
            ));
        }

        // 2) Continuous 1px analytic SDF contour around the active tab body.
        // Flush edges extend outside the clip rect so overlapping outer panel borders never
        // double-stroke; the bottom edge extends past max.y so no bottom stroke appears.
        if border.a() > 0 && !(at_top_edge && at_left_edge && at_right_edge) {
            let stroke_rect = Rect::from_min_max(
                Vec2::new(
                    if at_left_edge {
                        bounds.min.x - 2.0
                    } else {
                        bounds.min.x
                    },
                    if at_top_edge {
                        bounds.min.y - 2.0
                    } else {
                        bounds.min.y
                    },
                ),
                Vec2::new(
                    if at_right_edge {
                        bounds.max.x + 2.0
                    } else {
                        bounds.max.x
                    },
                    bounds.max.y + 2.0,
                ),
            );
            let stroke_tl = if at_left_edge {
                0.0
            } else if at_top_edge {
                r_top_l + 1.0
            } else {
                r_top_l
            };
            let stroke_tr = if at_right_edge {
                0.0
            } else if at_top_edge {
                r_top_r + 1.0
            } else {
                r_top_r
            };
            let stroke_clip_max_y = if has_left_ear || has_right_ear {
                (bounds.max.y - ear_r).max(bounds.min.y)
            } else {
                bounds.max.y
            };
            let stroke_clip = Rect::from_min_max(
                bounds.min,
                Vec2::new(bounds.max.x, stroke_clip_max_y),
            );
            if stroke_clip.width() > 0.0 && stroke_clip.height() > 0.0 {
                renderer.push_clip(stroke_clip);
                renderer.draw_surface(flat_surface_instance(
                    stroke_rect,
                    CornerRadii::new(stroke_tl, stroke_tr, 0.0, 0.0),
                    None,
                    Some((border, 1.0)),
                ));
                renderer.pop_clip();
            }
        }

        // 3) Left & right concave outward fillets ("ears") + their 1px concave arc borders
        // rendered via analytic SDF outer-corner spandrel mask (zero CPU polygons/polylines).
        let ear_stroke = (border.a() > 0).then_some((border, 1.0));
        let fill_rgba = color32_to_rgba(fill);
        if has_left_ear {
            let ear_max_x = bounds.min.x + stroke_w;
            let ear_max_y = bounds.max.y;
            let ear_box = Rect::from_min_max(
                Vec2::new(ear_max_x - ear_r * 2.0, ear_max_y - ear_r * 2.0),
                Vec2::new(ear_max_x, ear_max_y),
            );
            let ear_clip = Rect::from_min_max(
                Vec2::new(ear_max_x - ear_r, ear_max_y - ear_r),
                Vec2::new(ear_max_x, ear_max_y),
            );
            let inst = flat_surface_instance(
                ear_box,
                CornerRadii::new(0.0, 0.0, ear_r, 0.0),
                None,
                ear_stroke,
            )
            .with_outer_corner_mask(fill_rgba);
            renderer.push_clip(ear_clip);
            renderer.draw_surface(inst);
            renderer.pop_clip();
        }
        if has_right_ear {
            let ear_min_x = bounds.max.x - stroke_w;
            let ear_max_y = bounds.max.y;
            let ear_box = Rect::from_min_max(
                Vec2::new(ear_min_x, ear_max_y - ear_r * 2.0),
                Vec2::new(ear_min_x + ear_r * 2.0, ear_max_y),
            );
            let ear_clip = Rect::from_min_max(
                Vec2::new(ear_min_x, ear_max_y - ear_r),
                Vec2::new(ear_min_x + ear_r, ear_max_y),
            );
            let inst = flat_surface_instance(
                ear_box,
                CornerRadii::new(0.0, 0.0, 0.0, ear_r),
                None,
                ear_stroke,
            )
            .with_outer_corner_mask(fill_rgba);
            renderer.push_clip(ear_clip);
            renderer.draw_surface(inst);
            renderer.pop_clip();
        }
    }

    fn render_tab_foreground(
        &self,
        renderer: &mut Renderer,
        index: usize,
        page: &TabPage,
        layout: &TabLayout,
        text_color: Color32,
        close_alpha: f32,
    ) {
        if self.focus_visible
            && self.focused
            && self.focused_tab == Some(page.id)
            && page.enabled
        {
            let inset = Rect::from_min_max(
                layout.bounds.min + Vec2::splat(2.0),
                layout.bounds.max - Vec2::splat(2.0),
            );
            if inset.width() > 0.0 && inset.height() > 0.0 {
                renderer.draw_surface(flat_surface_instance(
                    inset,
                    self.style.tab_corner_radii,
                    None,
                    Some((self.style.active_text_color, 1.5)),
                ));
            }
        }

        if self.style.appearance == TabBarAppearance::Classic {
            if page.pinned {
                renderer.draw_rect(
                    Rect::from_min_max(
                        layout.bounds.min,
                        Vec2::new(layout.bounds.min.x + 3.0, layout.bounds.max.y),
                    ),
                    Some(self.style.pinned_indicator_color),
                    None,
                );
            } else if page.preview {
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(layout.bounds.min.x, layout.bounds.max.y - 1.0),
                        layout.bounds.max,
                    ),
                    Some(self.style.preview_indicator_color),
                    None,
                );
            }
        }

        if let (Some(icon), Some(rect)) = (page.icon(), layout.icon_rect)
            && renderer.is_rect_visible(rect)
        {
            renderer.draw_icon(icon, rect, text_color);
        }

        if layout.text_clip.width() > 0.0 {
            // 标题保持单行；裁剪同时处理仅部分滚入可见区的页签。
            renderer.push_clip(layout.text_clip);
            renderer.draw_text(
                layout.text_origin,
                &layout.display_title,
                text_color,
                self.style.font_size,
                None,
            );
            renderer.pop_clip();
        }

        if let Some(close_rect) = layout.close_rect
            && close_alpha > 0.01
        {
            let mut icon_color = self.style.close_icon_color;
            if self.pressed_close == Some(index) {
                icon_color = self.style.close_icon_pressed_color;
                let bg = super::super::visual::multiply_alpha(
                    self.style.close_pressed_background,
                    close_alpha,
                );
                if close_rect.width() > 0.0 && close_rect.height() > 0.0 && bg.a() > 0 {
                    renderer.draw_surface(flat_surface_instance(
                        close_rect,
                        CornerRadii::same(self.style.close_corner_radius.max(0.0)),
                        Some(bg),
                        None,
                    ));
                }
            } else {
                let close_hover_t = if self.hovered_close == Some(index)
                    || (self.hovered_close.is_none() && self.last_hovered_close == Some(index))
                {
                    self.close_hover_motion.hover()
                } else {
                    0.0
                };
                if close_hover_t > 0.0 {
                    icon_color = super::super::visual::lerp_color(
                        self.style.close_icon_color,
                        self.style.close_icon_hover_color,
                        close_hover_t,
                    );
                    let bg = super::super::visual::multiply_alpha(
                        super::super::visual::lerp_color(
                            Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                            self.style.close_hover_background,
                            close_hover_t,
                        ),
                        close_alpha,
                    );
                    if close_rect.width() > 0.0 && close_rect.height() > 0.0 && bg.a() > 0 {
                        renderer.draw_surface(flat_surface_instance(
                            close_rect,
                            CornerRadii::same(self.style.close_corner_radius.max(0.0)),
                            Some(bg),
                            None,
                        ));
                    }
                }
            }
            icon_color = super::super::visual::multiply_alpha(icon_color, close_alpha);
            let stroke = StrokeStyle::new(icon_color, self.style.close_icon_thickness);
            let icon_inset = close_rect.width().min(close_rect.height()) * 0.30;
            let min = close_rect.min + Vec2::splat(icon_inset);
            let max = close_rect.max - Vec2::splat(icon_inset);
            renderer.draw_polyline_aa(&[min, max], stroke);
            renderer.draw_polyline_aa(&[Vec2::new(min.x, max.y), Vec2::new(max.x, min.y)], stroke);
        }
    }
}

#[inline]
fn color32_to_rgba(c: Color32) -> [f32; 4] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}

fn flat_surface_instance(
    rect: Rect,
    radii: CornerRadii,
    fill: Option<Color32>,
    stroke: Option<(Color32, f32)>,
) -> cell_graphics::SurfaceInstance {
    let center = (rect.min + rect.max) * 0.5;
    let half_w = (rect.width() * 0.5).max(0.5);
    let half_h = (rect.height() * 0.5).max(0.5);
    let (stroke_color, stroke_width) = match stroke {
        Some((color, width)) if color.a() > 0 && width > 0.0 => (color32_to_rgba(color), width),
        _ => ([0.0; 4], 0.0),
    };
    cell_graphics::SurfaceInstance {
        rect: [center.x, center.y, half_w, half_h],
        corner_radii: [
            radii.top_left.max(0.0),
            radii.top_right.max(0.0),
            radii.bottom_right.max(0.0),
            radii.bottom_left.max(0.0),
        ],
        shape_cfg: [0.0, stroke_width, 0.0, 0.0],
        fill_color: fill.map(color32_to_rgba).unwrap_or([0.0; 4]),
        stroke_color,
        inner_spec: [0.0, 1.0, 0.0, 0.0],
        outer_glow: [0.0, 0.0, 0.0, 0.0],
        edge_cfg: [1.0, 0.0, 0.0, 0.0],
        shadow_offset: [0.0, 0.0, 1.0, 0.0],
        surface_fx: [0.0, 0.0, 0.0, 0.0],
        bg_ambient: [0.0, 0.0, 0.0, 0.0],
        concentric_cfg: [0.0, 0.0, 1.0, 1.0],
        pointer_cfg: [0.0, 0.0, 0.0, 0.0],
        focus_ring_cfg: [0.0, 0.0, 0.0, 0.0],
        focus_ring_geom: [0.0, 0.0, 0.0, 0.0],
    }
}



