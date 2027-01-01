//! Select 控件 Widget / WidgetSurface / OverlayWidget / BoundedSemanticsWidget 实现。

use super::*;

pub(super) fn option_semantic_ids(
    owner: WidgetId,
    options: &[SelectOption],
    previous: Option<(&[SelectOption], &[WidgetId])>,
) -> Vec<WidgetId> {
    if let Some((old, ids)) = previous
        && old == options
    {
        return ids.to_vec();
    }
    let mut old = BTreeMap::<&str, Vec<WidgetId>>::new();
    if let Some((options, ids)) = previous {
        for (o, id) in options.iter().zip(ids) {
            old.entry(&o.value).or_default().push(*id);
        }
    }
    let mut counts = BTreeMap::<&str, usize>::new();
    for o in options {
        *counts.entry(&o.value).or_default() += 1;
    }
    options
        .iter()
        .map(|o| {
            if counts[o.value.as_str()] == 1
                && let Some(ids) = old.get(o.value.as_str()).filter(|ids| ids.len() == 1)
            {
                return ids[0];
            }
            crate::virtual_semantics_id(owner, &format!("option:{}", Uuid::new_v4()))
        })
        .collect()
}


impl Widget for Select {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::super::widget::EventContext<'_>,
        event: &super::super::widget::UiEvent,
    ) {
        if ctx.phase() == super::super::widget::UiEventPhase::Target
            && let super::super::widget::UiEventKind::Wheel(wheel) = &event.kind
            && self.open
        {
            if self.scroll_popup(wheel.position, wheel.delta.y) {
                ctx.request_paint();
            }
            ctx.stop_propagation();
            return;
        }
        if ctx.phase() == super::super::widget::UiEventPhase::Target
            && let Some(interaction) =
                EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let event = Select::update_interaction(self, interaction);
            ctx.apply_widget_update(self.event_update(event));
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.style.size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            self.style.size.x.min(max_size.x.max(0.0)),
            self.style.size.y.min(max_size.y.max(0.0)),
        );
        let bounds = Rect::from_min_max(origin, origin + size);
        if self.field_bounds != bounds {
            self.field_bounds = bounds;
            self.layout_dirty = true;
            self.dirty = true;
        }
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width * 2.0,
                self.field_bounds.min.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width,
                self.field_bounds.max.y,
            ),
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.field_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let background = if self.enabled {
            self.style.background
        } else {
            self.style.disabled_background
        };
        let border = if self.focus_visible && self.enabled {
            self.style.focus_border
        } else {
            self.style.border
        };
        crate::widgets::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.field_bounds,
            self.style.corner_radii,
            Some(background),
            Some(StrokeStyle::new(border, self.style.border_width)),
            None,
        );
        let (text, color) = self.display_text();
        let text_color = if self.enabled {
            color
        } else {
            self.style.disabled_text_color
        };
        let mut content = self.field_bounds;
        let mut origin_x = self.field_bounds.min.x + self.style.padding.x;
        if let (Some(icon), Some(rect)) = (self.selected_group_icon(), self.field_icon_rect()) {
            let color = if self.enabled {
                self.style.icon_color
            } else {
                self.style.disabled_text_color
            };
            renderer.draw_icon(icon, rect, color);
            content.min.x = rect.max.x;
            origin_x = rect.max.x + 5.0;
        }
        if !(self.open
            && self.show_search
            && (!self.search_query.is_empty() || !self.search_preedit.is_empty()))
            && let Some(marker) = self.selected_option().and_then(SelectOption::marker)
        {
            content.max.x -= self.style.padding.x + self.field_action_space();
            origin_x = content.min.x
                + marker.paint(
                    renderer,
                    self.marker_mode,
                    content,
                    origin_x - content.min.x,
                );
        }
        let mut label = renderer.layout_text(
            text.as_ref(),
            self.style.font_size,
            Vec2::new(origin_x, 0.),
            None,
        );
        let center_y = (self.field_bounds.min.y + self.field_bounds.max.y) * 0.5;
        super::super::text_helpers::center_text_layout_vertically(&mut label, center_y);
        // 选中标签占一行；长选项不能覆盖箭头或超出紧凑工具栏字段。
        // 弹层和辅助功能值仍保留完整选项。
        let text_clip = super::super::text_helpers::snap_text_clip_x(
            Rect::from_min_max(
                Vec2::new(origin_x, self.field_bounds.min.y),
                Vec2::new(
                    (self.field_bounds.max.x - self.style.padding.x - self.field_action_space())
                        .max(origin_x),
                    self.field_bounds.max.y,
                ),
            ),
            self.field_bounds,
            renderer.paint_device_scale(),
        );
        renderer.push_clip(text_clip);
        // 宿主拒绝字体准备时，兼容绘制应保持可恢复；居中计算不能把失败变成 panic。
        let _ = renderer.draw_text_layout_with_y_snap(&label, text_color, false);
        renderer.pop_clip();
        if self.allow_clear && self.has_selection() && self.enabled {
            draw_centered(
                renderer,
                self.clear_bounds,
                "×",
                self.style.icon_color,
                self.style.font_size + 2.0,
            );
        }
        let arrow = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width,
                self.field_bounds.min.y,
            ),
            self.field_bounds.max,
        );
        // 几何折线箭头在展开和关闭时保持同一中心，
        // 不受当前字体上升部或箭头字符边距影响。
        let width = (self.style.font_size * 0.6).min(arrow.width() * 0.55);
        if width > 0. {
            let center = (arrow.min + arrow.max) * 0.5;
            let half_height = width * 0.25;
            let direction = if self.open { -1. } else { 1. };
            renderer.draw_polyline(
                &[
                    Vec2::new(center.x - width * 0.5, center.y - direction * half_height),
                    Vec2::new(center.x, center.y + direction * half_height),
                    Vec2::new(center.x + width * 0.5, center.y - direction * half_height),
                ],
                StrokeStyle::new(
                    if self.enabled {
                        self.style.icon_color
                    } else {
                        self.style.disabled_text_color
                    },
                    1.25,
                ),
                false,
            );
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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.marker_mode != theme.mode {
            self.marker_mode = theme.mode;
            self.dirty = true;
        }
        if self.theme_managed {
            self.style = SelectStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut self.style);
            }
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
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Select {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let pref = self.style.size;
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                pref.x.min(input.constraints.max.x.max(0.0))
            } else {
                pref.x
            },
            if input.constraints.max.y.is_finite() {
                pref.y.min(input.constraints.max.y.max(0.0))
            } else {
                pref.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        let field_rect = Rect::from_min_max(
            rect.min,
            Vec2::new(
                rect.max.x,
                rect.min.y + self.style.size.y.min(rect.height().max(0.0)),
            ),
        );
        if self.field_bounds != field_rect {
            self.field_bounds = field_rect;
            self.dirty = true;
        }
        self.clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width * 2.0,
                self.field_bounds.min.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.action_width,
                self.field_bounds.max.y,
            ),
        );
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        if let (Some(icon), Some(rect)) = (self.selected_group_icon(), self.field_icon_rect()) {
            collector.request(icon, rect);
        }
        for &(row, bounds) in &self.row_bounds {
            if let SelectRow::Group(index) = row
                && let Some(icon) = &self.groups[index].icon
            {
                collector.request(icon, group_icon_rect(&self.style, bounds));
            }
        }
    }

    fn accepts_wheel_input_at(&self, position: Vec2) -> bool {
        self.open
            && self.enabled
            && self
                .popup_bounds()
                .is_some_and(|bounds| rect_contains(bounds, position))
    }
}

impl crate::widgets::widget::OverlayWidget for Select {
    fn overlay_descriptor(&self) -> Option<super::super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            super::super::overlay::OverlayDescriptor::popup(super::super::overlay::OverlayKind::Select, bounds)
        })
    }

    fn overlay_trigger_bounds(&self) -> Option<Rect> {
        Some(self.field_bounds)
    }

    fn dismiss_overlay(
        &mut self,
        reason: super::super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.open {
            return None;
        }
        // IME 组合输入优先于弹层关闭：首按 Esc 仅取消组合串。
        if reason == super::super::overlay::OverlayDismissReason::Escape
            && !self.search_preedit.is_empty()
        {
            self.search_preedit.clear();
            self.dirty = true;
            return Some(WidgetUpdate::default());
        }
        self.set_open(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed)))
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        // 即使触发器位于折叠面板、紧凑属性行或滚动容器内，
        // Select 下拉弹层仍作为独立浮层相对场景视口排布。
        true
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        render_select_popup(self, renderer);
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Select {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }

    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: budget.field_name(self.field_label.as_ref(), None)?,
            value: self
                .selected_summary_text()
                .map(|text| budget.copy_text(text.as_ref()))
                .transpose()?,
            expanded: Some(self.open),
            actions: if self.enabled {
                vec![
                    crate::SemanticsActionKind::Activate,
                    crate::SemanticsActionKind::Expand,
                    crate::SemanticsActionKind::Collapse,
                    crate::SemanticsActionKind::SetValue,
                ]
            } else {
                Vec::new()
            },
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.open {
            return Vec::new();
        }
        self.row_bounds
            .iter()
            .map(|&(row, bounds)| {
                use crate::SemanticsActionKind as A;
                let enabled = self.enabled && self.row_is_enabled(row);
                let mut actions = if enabled {
                    vec![A::Focus, A::Activate]
                } else {
                    vec![]
                };
                let semantics = match row {
                    SelectRow::Group(index) => {
                        let expanded = self.group_is_expanded(index);
                        if enabled {
                            actions.push(if expanded { A::Collapse } else { A::Expand });
                        }
                        WidgetSemantics {
                            role: if self.is_searching() {
                                SemanticsRole::Group
                            } else {
                                SemanticsRole::Button
                            },
                            label: Some(self.groups[index].label.clone()),
                            expanded: Some(expanded),
                            actions,
                            ..Default::default()
                        }
                    }
                    SelectRow::Option(index) => {
                        let (option, _, selected) = self.semantics_option(index);
                        WidgetSemantics {
                            role: if self.multiple {
                                SemanticsRole::CheckBox
                            } else {
                                SemanticsRole::RadioButton
                            },
                            label: Some(option.label.clone()),
                            checked: Some(if selected {
                                super::super::widget::CheckedState::True
                            } else {
                                super::super::widget::CheckedState::False
                            }),
                            actions,
                            ..Default::default()
                        }
                    }
                };
                crate::SemanticsNode {
                    id: self.row_semantic_id(row),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled,
                    focused: self.focused && self.highlighted == Some(row),
                    semantics,
                    children: Vec::new(),
                }
            })
            .collect()
    }

    fn bounded_select_options(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<Vec<crate::SemanticsSelectOption>, crate::SemanticsSnapshotError> {
        crate::SemanticsBudget::reserve(
            &mut budget.options,
            self.options.len(),
            budget.limits.options,
        )?;
        let mut options = Vec::new();
        for index in 0..self.options.len() {
            let (option, enabled, selected) = self.semantics_option(index);
            let key = budget.copy_text(&option.value)?;
            let label = budget.copy_text(&option.label)?;
            options.push(crate::SemanticsSelectOption {
                owner: self.id,
                target: self
                    .open
                    .then(|| {
                        self.row_bounds
                            .iter()
                            .find(|(row, _)| *row == SelectRow::Option(index))
                            .map(|_| self.option_semantic_ids[index])
                    })
                    .flatten(),
                key,
                label,
                enabled,
                selected,
            });
        }
        Ok(options)
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        use crate::SemanticsAction as A;
        if !self.enabled {
            return Some(WidgetUpdate::default());
        }
        let event = if target == self.id {
            match action {
                A::Activate => {
                    let open = !self.open;
                    self.set_open(open);
                    if open {
                        SelectEvent::Opened
                    } else {
                        SelectEvent::Closed
                    }
                }
                A::Expand if !self.open => {
                    self.set_open(true);
                    SelectEvent::Opened
                }
                A::Collapse if self.open => {
                    self.set_open(false);
                    SelectEvent::Closed
                }
                // 值使用稳定选项 key，不使用翻译后的显示标签。
                A::SetValue(key) => {
                    let mut matching = self
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(_, o)| o.value == *key);
                    let (index, option) = matching.next()?;
                    if option.disabled || matching.next().is_some() {
                        return None;
                    }
                    self.commit(index)
                }
                _ => return None,
            }
        } else {
            let row = self
                .row_bounds
                .iter()
                .map(|(row, _)| *row)
                .find(|&row| self.row_semantic_id(row) == target)?;
            if !self.open || !self.row_is_enabled(row) {
                return Some(WidgetUpdate::default());
            }
            match (row, action) {
                (_, A::Focus) => {
                    self.highlighted = Some(row);
                    self.dirty = true;
                    SelectEvent::None
                }
                (_, A::Activate) => self.activate_row(row),
                (SelectRow::Group(index), A::Expand | A::Collapse) => {
                    self.set_group_expanded(index, matches!(action, A::Expand));
                    SelectEvent::None
                }
                _ => return None,
            }
        };
        let mut update = self.event_update(event);
        update.focus_requested = true;
        Some(update)
    }
}
