use super::*;

impl Widget for InputNumber {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        let cancelled = matches!(&event.kind,crate::UiEventKind::Pointer(p) if p.kind==crate::PointerEventKind::Cancel)
            || matches!(&event.kind,crate::UiEventKind::Key(k) if k.key==crate::UiKey::Escape)
            || matches!(&event.kind,crate::UiEventKind::Focus(f) if f.kind==crate::UiFocusEventKind::Out&&!ctx.is_window_focused());
        if cancelled {
            let had_edit = self.edit_session;
            if had_edit {
                self.value = self.edit_session_value;
            }
            self.edit_session = false;
            self.cancel_edit();
            ctx.release_pointer();
            ctx.set_cursor_icon(crate::CursorIcon::Default);
            if had_edit || self.focused {
                // 取消回执携带已恢复的规范值，绑定可按相同有序回执回收模型，
                // 避免下一次宿主投影重新安装已丢弃的拖动预览。
                ctx.emit_action_value(
                    crate::UiActionKind::EditCancelled,
                    crate::UiActionValue::Number(self.value),
                );
                ctx.stop_propagation();
            }
            return;
        }
        if let crate::UiEventKind::Pointer(p) = &event.kind {
            self.scrub_fine = p.modifiers.shift;
            if p.kind == crate::PointerEventKind::Leave {
                if !self.dragging {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
                self.hovered = None;
                self.dirty = true;
            }
            if p.kind == crate::PointerEventKind::Enter
                && self.field_drag_enabled()
                && self.hit_test(p.position) == Some(InputRegion::Field)
            {
                ctx.set_cursor_icon(crate::CursorIcon::HorizontalScrub);
            }
            if p.kind == crate::PointerEventKind::Down {
                ctx.capture_pointer();
            } else if p.kind == crate::PointerEventKind::Up {
                ctx.release_pointer();
            }
        }
        if let Some(mut interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            // 取消、失焦或所有者退役后，旧持键产生的 Move 不能开启新编辑；
            // 只有路由后的 Down 才能取得新指针租约。
            if matches!(&event.kind,crate::UiEventKind::Pointer(p) if p.kind==crate::PointerEventKind::Move)
                && self.active.is_none()
                && let Some(pointer) = &mut interaction.pointer
            {
                pointer.pressed = false;
            }
            let was_text_mode = self.field_text_mode;
            let was_dragging = self.dragging;
            let update = self.apply_event_state(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(update);
            if (!was_text_mode && self.field_text_mode)
                || (!was_dragging && self.dragging && self.active == Some(InputRegion::Field))
            {
                ctx.request_focus();
            }
            if self.drag_to_adjust
                && self.enabled
                && (self.active == Some(InputRegion::Field)
                    || (!self.dragging && self.hovered == Some(InputRegion::Field)))
            {
                let adjust = self.field_drag_enabled();
                ctx.set_cursor_icon(if adjust {
                    crate::CursorIcon::HorizontalScrub
                } else {
                    crate::CursorIcon::Text
                });
            } else if self.dragging {
                // Down 立即取得指针所有权，但仍按单击处理，
                // 直到纵向移动达到完整步进的既有阈值。
                ctx.set_cursor_icon(if self.drag_moved {
                    crate::CursorIcon::NsResize
                } else {
                    crate::CursorIcon::Default
                });
            } else if matches!(&event.kind, crate::UiEventKind::Pointer(_)) {
                ctx.set_cursor_icon(crate::CursorIcon::Default);
            }
        }
    }

    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        Some(crate::ClipboardSnapshot {
            edit_revision: self.edit_revision,
            selected_text: self
                .selection_range()
                .map(|range| self.edit_buffer[range].to_owned()),
            can_cut: self.enabled
                && !self.read_only
                && !self.dragging
                && self.selection_range().is_some(),
            can_paste: self.enabled && !self.read_only && !self.dragging,
        })
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id
            || edit.target.edit_revision != self.edit_revision
            || !self.enabled
            || self.read_only
            || self.dragging
        {
            return None;
        }
        let baseline = self.value;
        let before = self.edit_buffer.clone();
        let changed = match edit.operation {
            crate::ClipboardOperation::Paste => self.apply_text_edit(&TextEditState {
                insert: Some(edit.text.clone()?),
                ..Default::default()
            }),
            crate::ClipboardOperation::Cut => {
                self.edit_revision = self.edit_revision.wrapping_add(1);
                self.delete_selection()
            }
            crate::ClipboardOperation::Copy => return None,
        };
        self.dirty |= changed;
        let mut update = WidgetUpdate::default();
        if before != self.edit_buffer || (changed && self.edited_buffer_changes_value()) {
            self.buffer_modified = true;
            if !self.edit_session {
                self.edit_session = true;
                self.edit_session_value = baseline;
                update
                    .actions
                    .push(UiAction::new(self.id, UiActionKind::EditStarted));
            }
        }
        Some(update)
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn activation_focus_policy(&self) -> crate::ActivationFocusPolicy {
        crate::ActivationFocusPolicy::TargetPosition
    }

    fn preserves_pointer_focus_at(&self, position: Vec2) -> bool {
        self.field_drag_enabled() && self.hit_test(position) == Some(InputRegion::Field)
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !self.enabled || self.read_only {
            return None;
        }
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        let value = text.parse::<f64>().ok().filter(|v| v.is_finite())?;
        let mut update = self.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    select_all: true,
                    insert: Some(value.to_string()),
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        update.actions.retain(|a| a.kind != UiActionKind::Submitted);
        Some(update)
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
            role: SemanticsRole::SpinButton,
            label: budget.field_name(self.field_label.as_ref(), None)?,
            actions: if self.read_only {
                vec![]
            } else {
                vec![crate::SemanticsActionKind::SetValue]
            },
            description: budget.copy_optional_text(self.error.as_deref())?,
            value: Some(budget.copy_text(&self.value.to_string())?),
            read_only: self.read_only,
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let mut interaction = interaction;
        let field_drag_begin = interaction
            .pointer
            .is_some_and(|p| self.starts_field_drag(p.position));
        let pointer_begin = field_drag_begin
            || interaction.pointer.is_some_and(|p| {
                p.pressed
                    && self.active.is_none()
                    && matches!(
                        self.hit_test(p.position),
                        Some(InputRegion::Increment | InputRegion::Decrement)
                    )
            });
        let text_begin = interaction.focus
            && interaction.text_edit.as_ref().is_some_and(|e| {
                (!e.paste_requested && e.paste.is_none() && e.insert.is_some())
                    || e.preedit.as_ref().is_some_and(|s| !s.is_empty())
                    || e.backspace > 0
                    || e.delete > 0
                    || e.move_up > 0
                    || e.move_down > 0
            });
        let buffer_before = self.edit_buffer.clone();
        let composition_before = self.composition_pending;
        let value_before = self.value;
        let mut begin =
            !self.edit_session && self.enabled && !self.read_only && (pointer_begin || text_begin);
        if begin {
            self.edit_session = true;
            self.edit_session_value = self.value;
        }
        if self.dragging && self.active == Some(InputRegion::Field) {
            interaction.text_edit = None;
        }
        let confirm = self.edit_session
            && (interaction.pointer.is_some_and(|p| p.released)
                && (self.dragging || field_drag_begin)
                || interaction.text_edit.as_ref().is_some_and(|e| {
                    (e.submit && !self.composition_pending) || e.move_up > 0 || e.move_down > 0
                })
                || (self.focused && !interaction.focus));
        let clipboard = interaction.text_edit.as_mut().map(|edit| {
            let request = (
                edit.copy,
                edit.cut,
                edit.paste_requested || edit.paste.is_some(),
                edit.paste.take(),
            );
            if request.2 {
                edit.insert = None;
            }
            edit.copy = false;
            edit.cut = false;
            edit.paste_requested = false;
            request
        });
        let event = InputNumber::update_interaction(self, interaction);
        if begin
            && !pointer_begin
            && buffer_before == self.edit_buffer
            && composition_before == self.composition_pending
            && value_before == self.value
            && !self.edited_buffer_changes_value()
        {
            // 被拒绝的文本与导航不构成作者事务；接受已舍入显示值属于实际编辑，
            // 即使显示字符没有变化也是如此。
            begin = false;
            self.edit_session = false;
        }
        let mut update = WidgetUpdate::default();
        if begin {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::EditStarted));
        }
        if self.enabled
            && self.focused
            && !self.dragging
            && let Some((copy, cut, paste, text)) = clipboard
        {
            if (copy || cut)
                && let Some(range) = self.selection_range()
            {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: if cut && !self.read_only {
                        crate::ClipboardOperation::Cut
                    } else {
                        crate::ClipboardOperation::Copy
                    },
                    text: Some(self.edit_buffer[range].to_owned()),
                });
            }
            if paste && !self.read_only {
                update.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: crate::ClipboardOperation::Paste,
                    text,
                });
            }
        }
        self.advance_motion(delta_seconds, motion_theme);
        let scalar = match event {
            InputNumberEvent::None => None,
            InputNumberEvent::Changed(v) => Some((UiActionKind::ValueChanged, v)),
            InputNumberEvent::Incremented(v) => Some((UiActionKind::Incremented, v)),
            InputNumberEvent::Decremented(v) => Some((UiActionKind::Decremented, v)),
        };
        if let Some((kind, value)) = scalar {
            update
                .actions
                .push(UiAction::new(self.id, kind).with_value(UiActionValue::Number(value)));
        }
        // Submitted 是向运行行为公开的显式 Enter 事件，
        // 独立于通用编辑回执（后者还覆盖拖动 Up 和普通失焦）。
        if let Some(value) = self.submitted_value.take() {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::Submitted)
                    .with_value(UiActionValue::Number(value)),
            );
        }
        if confirm && self.edit_session {
            self.edit_session = false;
            update.actions.push(
                UiAction::new(self.id, UiActionKind::EditConfirmed)
                    .with_value(UiActionValue::Number(self.value)),
            );
        }
        update
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.style.size.x, self.style.size.y + self.error_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.caret_rect.set(None);
        let preferred = self.preferred_size();
        let width = preferred.x.min(max_size.x).max(0.0);
        let error_height = self.error_height();
        let control_height = (preferred.y - error_height).max(0.0);
        let total_height = (control_height + error_height).min(max_size.y);
        let control_available = (total_height - error_height).max(0.0);
        let control_height = control_available.min(control_height).max(0.0);

        self.arrange_regions(
            Rect::from_min_max(origin, origin + Vec2::new(width, total_height)),
            control_height,
        );
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        let error = if rect.height() >= self.style.size.y + self.error_height() {
            self.error_height()
        } else {
            0.
        };
        self.arrange_regions(rect, (rect.height() - error).max(0.));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let _export_restore = renderer
            .is_recording_widgets()
            .then(|| RestoreNumberExport {
                input: self,
                caret: self.caret_rect.get(),
                caret_stamp: self.caret_stamp.get(),
                query: self.text_geometry.borrow().clone(),
                painted: self.painted_geometry.borrow().clone(),
                scroll: self.text_scroll.get(),
            });
        self.caret_rect.set(None);
        self.painted_geometry.borrow_mut().take();
        let mut painted_candidate = None;
        let mut border_color = if !self.enabled {
            self.style.border_disabled
        } else if self.focus_visible {
            self.style.focused_border_color
        } else {
            self.style.border_color
        };

        let (field_background, text_color) = if !self.enabled {
            (self.style.background_disabled, self.style.text_disabled)
        } else if self.read_only {
            (self.style.background_read_only, self.style.text_read_only)
        } else {
            let background = lerp_color(
                lerp_color(
                    self.style.background_color,
                    self.style.background_hover,
                    self.motion.hover(),
                ),
                self.style.background_focus,
                self.motion.press(),
            );
            let background =
                lerp_color(background, self.style.background_focus, self.motion.focus());
            (background, self.style.text_color)
        };

        if self.has_error() {
            border_color = self.style.border_error;
        };

        if self.motion.focus() > 0.0 {
            let focus_extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.control_bounds, focus_extent),
                expand_radii(self.style.corner_radii, focus_extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.motion.focus()),
                    self.style.focus_ring_width,
                )),
            );
        }

        renderer.draw_rounded_rect_aa(
            self.control_bounds,
            self.style.corner_radii,
            Some(field_background),
            None,
        );
        let visibility = self.spinner_motion.hover();
        if self.style.spinner_width > 0.0 && self.enabled && !self.read_only && visibility > 0.0 {
            let (upper, lower) = self.spinner_rects();
            let mut spinner_style = self.style.clone();
            spinner_style.spinner_background = multiply_alpha(field_background, visibility);
            spinner_style.spinner_hover_background =
                multiply_alpha(self.style.spinner_hover_background, visibility);
            spinner_style.spinner_pressed_background =
                multiply_alpha(self.style.spinner_pressed_background, visibility);
            draw_spinner_button(
                renderer,
                upper,
                true,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Increment),
                    pressed: self.active == Some(InputRegion::Increment),
                    hover_amount: self.upper_motion.hover(),
                    press_amount: self.motion.press(),
                    opacity: visibility,
                },
            );
            draw_spinner_button(
                renderer,
                lower,
                false,
                &spinner_style,
                SpinnerInteraction {
                    hovered: self.hovered == Some(InputRegion::Decrement),
                    pressed: self.active == Some(InputRegion::Decrement),
                    hover_amount: self.lower_motion.hover(),
                    press_amount: self.motion.press(),
                    opacity: visibility,
                },
            );
            let color = multiply_alpha(self.style.spinner_separator_color, visibility);
            let width = self.style.separator_width.max(0.0);
            let inset = self.style.border_width.max(0.0);
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.field_bounds.max.x, self.control_bounds.min.y + inset),
                    Vec2::new(
                        self.field_bounds.max.x + width,
                        self.control_bounds.max.y - inset,
                    ),
                ),
                Some(color),
                None,
            );
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(self.field_bounds.max.x + width, lower.min.y),
                    Vec2::new(self.control_bounds.max.x - inset, lower.min.y + width),
                ),
                Some(color),
                None,
            );
        }

        // 先绘制内部步进按钮表面，最后绘制外描边，
        // 防止不透明的悬停／按压填充覆盖描边。
        if self.style.border_width > 0.0 {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.control_bounds.min + Vec2::splat(half),
                self.control_bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect_aa(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

        let mut text_rect = Rect::from_min_max(
            Vec2::new(
                self.field_bounds.min.x + self.style.padding.x,
                self.field_bounds.min.y + self.style.padding.y,
            ),
            Vec2::new(
                self.field_bounds.max.x - self.style.padding.x,
                self.field_bounds.max.y - self.style.padding.y,
            ),
        );
        let mut prefix_reusable = true;
        if !self.prefix.is_empty() && text_rect.width() > 0.0 && text_rect.height() > 0.0 {
            let Ok(prefix_layout) = renderer.measure_text_with_request(
                &self.prefix,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            };
            prefix_reusable = prefix_layout.is_reusable();
            let prefix_size = prefix_layout.bounds.size();
            let origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - prefix_size.y).max(0.0) * 0.5,
            );
            let column = self.prefix_column_width(prefix_layout.bounds.width());
            let prefix_clip = Rect::from_min_max(
                text_rect.min,
                Vec2::new(
                    (text_rect.min.x + column - 6.0).min(text_rect.max.x),
                    text_rect.max.y,
                ),
            );
            renderer.push_clip(prefix_clip);
            let draw_result = renderer.draw_measured_text(
                &prefix_layout,
                origin,
                if self.enabled {
                    self.prefix_color.unwrap_or(text_color)
                } else {
                    self.style.text_disabled
                },
            );
            renderer.pop_clip();
            if draw_result.is_err() {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            }
            text_rect.min.x = (text_rect.min.x + column).min(text_rect.max.x);
        }
        if text_rect.max.x > text_rect.min.x && text_rect.max.y > text_rect.min.y {
            let display_value = if self.focused {
                self.edit_buffer.clone()
            } else {
                self.format_value()
            };
            let Ok(text_layout) = renderer.measure_text_with_request(
                &display_value,
                self.style.font_size,
                crate::font::TextLayoutOptions::default(),
                &crate::font::FontRequest::default(),
            ) else {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                return;
            };
            let text_size = text_layout.bounds.size();
            let mut text_origin = Vec2::new(
                text_rect.min.x,
                text_rect.min.y + (text_rect.height() - text_size.y).max(0.0) * 0.5,
            );
            let scroll = if self.focused {
                let caret = text_layout
                    .geometry
                    .caret(self.cursor.min(display_value.len()))
                    .min
                    .x;
                let width = (text_rect.width() - self.style.caret_width).max(1.0);
                let previous = self
                    .text_scroll
                    .get()
                    .clamp(0.0, (text_layout.bounds.width() - width).max(0.0));
                if caret < previous {
                    caret.max(0.0)
                } else if caret > previous + width {
                    (caret - width).max(0.0)
                } else {
                    previous.min((text_layout.bounds.width() - width).max(0.0))
                }
            } else {
                0.0
            };
            self.text_scroll.set(scroll);
            if scroll > 0.0 {
                text_origin.x -= scroll;
            }
            self.cache_geometry(&display_value, &text_layout, text_origin, prefix_reusable);
            renderer.push_clip(text_rect);
            if self.focused
                && self.enabled
                && let Some(range) = self.selection_range()
            {
                for rect in text_layout.geometry.selection(range.start, range.end) {
                    renderer.draw_rect(
                        Rect::from_min_max(rect.min + text_origin, rect.max + text_origin),
                        Some(multiply_alpha(self.style.focused_border_color, 0.28)),
                        None,
                    );
                }
            }
            if renderer
                .draw_measured_text(&text_layout, text_origin, text_color)
                .is_err()
            {
                self.text_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                renderer.pop_clip();
                return;
            }

            if !self.is_editing() && !self.suffix.is_empty() {
                let suffix_x =
                    text_origin.x + text_layout.geometry.caret(display_value.len()).min.x;
                renderer.draw_text(
                    Vec2::new(suffix_x, text_origin.y),
                    &self.suffix,
                    text_color,
                    self.style.font_size,
                    None,
                );
            }

            if self.is_editing() {
                let caret_offset = text_layout
                    .geometry
                    .caret(self.cursor.min(self.edit_buffer.len()))
                    .min
                    .x;
                let caret_x = (text_origin.x + caret_offset).min(self.field_bounds.max.x - 1.0);
                let caret_min = Vec2::new(caret_x, self.field_bounds.min.y + self.style.padding.y);
                let caret_max = Vec2::new(
                    caret_x + self.style.caret_width,
                    self.field_bounds.max.y - self.style.padding.y,
                );
                let caret_rect = Rect::from_min_max(caret_min, caret_max);
                renderer.draw_rect(caret_rect, Some(self.style.caret_color), None);
                self.caret_rect.set(Some(caret_rect));
                self.caret_stamp.set(Some(text_layout.stamp));
            }
            renderer.pop_clip();
            painted_candidate = Some(self.make_geometry(&display_value, &text_layout, text_origin));
        }

        if let Some(error) = self
            .error
            .as_deref()
            .filter(|error| !error.trim().is_empty())
        {
            renderer.draw_text(
                Vec2::new(
                    self.control_bounds.min.x,
                    self.control_bounds.max.y + self.style.error_gap,
                ),
                error,
                self.style.error_color,
                self.style.error_font_size,
                None,
            );
        }
        if renderer.formula_font_atlas().last_error().is_none() {
            *self.painted_geometry.borrow_mut() = painted_candidate;
        } else {
            self.caret_rect.set(None);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        let caret = self.is_editing().then(|| self.caret_rect.get()).flatten()?;
        crate::widgets::widget::active_font_measurement_stamp()
            .is_none_or(|stamp| self.caret_stamp.get() == Some(stamp))
            .then_some(caret)
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
            || self.spinner_motion.is_active()
            || self.upper_motion.is_active()
            || self.lower_motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(InputNumberStyle::from_theme(theme));
        }
    }
}

/// 汇集单个步进按钮的悬停与按压状态，供绘制和动画采样。
#[derive(Clone, Copy)]
struct SpinnerInteraction {
    hovered: bool,
    pressed: bool,
    hover_amount: f32,
    press_amount: f32,
    opacity: f32,
}

fn draw_spinner_button(
    renderer: &mut Renderer,
    rect: Rect,
    increment: bool,
    style: &InputNumberStyle,
    interaction: SpinnerInteraction,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let background = if interaction.hovered {
        lerp_color(
            style.spinner_background,
            style.spinner_hover_background,
            interaction.hover_amount,
        )
    } else {
        style.spinner_background
    };
    let background = if interaction.pressed {
        lerp_color(
            background,
            style.spinner_pressed_background,
            interaction.press_amount,
        )
    } else {
        background
    };
    let radii = if increment {
        CornerRadii::new(0.0, style.corner_radii.top_right, 0.0, 0.0)
    } else {
        CornerRadii::new(0.0, 0.0, style.corner_radii.bottom_right, 0.0)
    };
    renderer.draw_rounded_rect_aa(rect, radii, Some(background), None);

    let center = Vec2::new(
        (rect.min.x + rect.max.x) * 0.5,
        (rect.min.y + rect.max.y) * 0.5,
    );
    // AntD 使用 7px 图标框；箭头尺寸独立于
    // 动画中 50%／60% 的按钮高度，避免字形自身膨胀。
    let half_width = 3.0_f32.min((rect.width() - 2.0).max(0.0) * 0.5);
    let half_height = 1.5_f32.min((rect.height() - 2.0).max(0.0) * 0.5);
    let direction = if increment { -1.0 } else { 1.0 };
    let points = [
        Vec2::new(center.x - half_width, center.y - direction * half_height),
        Vec2::new(center.x, center.y + direction * half_height),
        Vec2::new(center.x + half_width, center.y - direction * half_height),
    ];
    let icon_color = lerp_color(
        style.spinner_icon_color,
        style.focused_border_color,
        interaction.hover_amount,
    );
    renderer.draw_polyline_aa(
        &points,
        StrokeStyle::new(multiply_alpha(icon_color, interaction.opacity), 0.8),
    );
}
