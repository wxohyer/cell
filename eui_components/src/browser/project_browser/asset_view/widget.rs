use super::*;

impl Widget for ProjectAssetView {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::new(720.0, f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let width = if constraints.max.x.is_finite() {
            constraints
                .max
                .x
                .max(self.style.tile_width + self.style.padding * 2.0)
        } else {
            720.0
        };
        let height = match self.mode {
            ProjectBrowserViewMode::List => self.items.len() as f32 * self.style.row_height,
            ProjectBrowserViewMode::Tiles => {
                let available = (width - self.style.padding * 2.0).max(self.style.tile_width);
                let columns = ((available + self.style.gap)
                    / (self.style.tile_width + self.style.gap))
                    .floor()
                    .max(1.0) as usize;
                let rows = self.items.len().div_ceil(columns);
                self.style.padding * 2.0
                    + rows as f32 * self.style.tile_height
                    + rows.saturating_sub(1) as f32 * self.style.gap
            }
        };
        constraints.constrain(Vec2::new(width, height.max(self.style.row_height)))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + max_size);
        self.layout_dirty = false;
        self.dirty = true;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }


    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.button == PointerButton::Primary
                && pointer.kind == PointerEventKind::Down
                && self.item_at(pointer.position).is_some()
            {
                self.toggle_selection = pointer.modifiers.command || pointer.modifiers.control;
                self.range_selection = pointer.modifiers.shift;
                ctx.request_focus();
                ctx.capture_pointer();
            }
            if pointer.button == PointerButton::Primary
                && matches!(
                    pointer.kind,
                    PointerEventKind::Up | PointerEventKind::Cancel
                )
            {
                ctx.release_pointer();
            }
            if pointer.button == PointerButton::Secondary
                && pointer.kind == PointerEventKind::Down
                && let Some(index) = self
                    .item_at(pointer.position)
                    .filter(|index| self.items[*index].capabilities.select)
            {
                let key = self.items[index].key.clone();
                self.selected_key = Some(key.clone());
                if !self.selected_keys.contains(&key) {
                    self.selected_keys.clear();
                    self.selected_keys.insert(key);
                }
                self.focused_index = Some(index);
                ctx.request_focus();
                ctx.emit_action_value(UiActionKind::SelectionChanged, self.selection_value(index));
                ctx.emit_action_value(UiActionKind::ContextRequested, self.selection_value(index));
                ctx.request_paint();
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction);
            ctx.apply_widget_update(update);
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_rect(self.bounds, Some(self.style.background), None);
        if self.items.is_empty() {
            renderer.draw_text(
                self.bounds.min + Vec2::new(14.0, 18.0),
                "当前目录为空",
                self.style.muted,
                11.0,
                Some((self.bounds.width() - 28.0).max(0.0)),
            );
            return;
        }
        let clip = renderer.clip_rect().unwrap_or(self.bounds);
        self.last_clip.set(Some(clip));
        for index in self.visible_range(clip, 0) {
            let item = &self.items[index];
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            if !rect_intersects(bounds, clip) {
                continue;
            }
            let selected = self.selected_keys.contains(&item.key);
            let hovered = self.hovered == Some(index);
            let focused = self.focused_index == Some(index);
            let fill = if selected {
                Some(
                    self.dark_palette
                        .map_or(self.style.field, |p| p.selection_surface()),
                )
            } else if hovered {
                Some(self.style.elevated)
            } else {
                None
            };
            let stroke = selected
                .then_some(StrokeStyle::new(self.style.accent, 1.0))
                .or_else(|| focused.then_some(StrokeStyle::new(self.style.border, 1.0)));
            renderer.draw_rounded_rect(bounds, CornerRadii::same(4.0), fill, stroke);
            match self.mode {
                ProjectBrowserViewMode::List => {
                    if let Some(thumbnail) = self.thumbnail(item) {
                        self.render_thumbnail(renderer, bounds, thumbnail);
                    } else if rect_intersects(self.icon_bounds(bounds), clip) {
                        renderer.draw_icon(
                            &item_kind_icon(&item.kind),
                            self.icon_bounds(bounds),
                            self.asset_ink(&item.kind, selected),
                        );
                    }
                    if self.editing_key.as_deref() != Some(item.key.as_str())
                        && self
                            .label_bounds(index)
                            .is_some_and(|label| rect_intersects(label, clip))
                    {
                        let label = fit_asset_label(
                            renderer,
                            &item.label,
                            11.0,
                            (bounds.width() * 0.62 - 34.0).max(0.0),
                        );
                        renderer.draw_text(
                            bounds.min + Vec2::new(34.0, 7.0),
                            &label,
                            self.style.text,
                            11.0,
                            None,
                        );
                    }
                    if rect_intersects(
                        rect_xywh(
                            bounds.min.x + bounds.width() * 0.65,
                            bounds.min.y + 2.0,
                            bounds.width() * 0.32,
                            bounds.height() - 4.0,
                        ),
                        clip,
                    ) {
                        renderer.draw_text(
                            Vec2::new(bounds.min.x + bounds.width() * 0.65, bounds.min.y + 7.0),
                            item_kind_label(&item.kind),
                            self.style.muted,
                            10.0,
                            Some((bounds.width() * 0.32).max(0.0)),
                        );
                    }
                }
                ProjectBrowserViewMode::Tiles => {
                    let preview = self.preview_bounds(bounds);
                    renderer.draw_rounded_rect(
                        preview,
                        CornerRadii::same(4.0),
                        Some(if let Some(p) = self.dark_palette {
                            eui::ThemePalette::blend(
                                p.surface,
                                self.asset_ink(&item.kind, selected),
                                if hovered { 0.11 } else { 0.045 },
                            )
                        } else if matches!(item.kind, ProjectExplorerItemKind::Folder) {
                            self.style.header_background
                        } else {
                            self.style.elevated
                        }),
                        Some(StrokeStyle::new(self.style.border, 1.0)),
                    );
                    if let Some(thumbnail) = self.thumbnail(item) {
                        self.render_thumbnail(renderer, bounds, thumbnail);
                    } else if rect_intersects(self.icon_bounds(bounds), clip) {
                        renderer.draw_icon(
                            &item_kind_icon(&item.kind),
                            self.icon_bounds(bounds),
                            self.asset_ink(&item.kind, selected),
                        );
                    }
                    if self.editing_key.as_deref() != Some(item.key.as_str())
                        && self
                            .label_bounds(index)
                            .is_some_and(|label| rect_intersects(label, clip))
                    {
                        let label = fit_asset_label(
                            renderer,
                            &item.label,
                            10.5,
                            (bounds.width() - 12.0).max(0.0),
                        );
                        let text_bounds =
                            renderer.layout_text(&label, 10.5, Vec2::ZERO, None).bounds;
                        renderer.draw_text(
                            Vec2::new(
                                bounds.min.x + (bounds.width() - text_bounds.width()) * 0.5
                                    - text_bounds.min.x,
                                bounds.max.y - 19.0,
                            ),
                            &label,
                            self.style.text,
                            10.5,
                            None,
                        );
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
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.dark_palette = (theme.mode == eui::ThemeMode::Dark).then_some(theme.palette);
        self.style = ProjectBrowserStyle::from_theme(theme);
        self.layout_dirty = true;
        self.dirty = true;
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
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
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

impl eui::BoundedSemanticsWidget for ProjectAssetView {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::List).with_label("Asset View")
    }

    fn semantics_children(&self) -> Vec<eui::SemanticsNode> {
        const VIRTUAL_SEMANTICS_THRESHOLD: usize = 128;
        let range = if self.items.len() <= VIRTUAL_SEMANTICS_THRESHOLD {
            0..self.items.len()
        } else if let Some(clip) = self.last_clip.get() {
            self.visible_range(clip, 1)
        } else {
            0..VIRTUAL_SEMANTICS_THRESHOLD
        };
        let mut indices: Vec<usize> = range.collect();
        if let Some(focused) = self.focused_index
            && focused < self.items.len()
            && !indices.contains(&focused)
        {
            indices.push(focused);
            indices.sort_unstable();
        }
        indices
            .into_iter()
            .filter_map(|index| {
                let item = self.items.get(index)?;
                let bounds = self.item_bounds(index)?;
                let mut actions = Vec::new();
                if item.capabilities.select {
                    actions.push(eui::SemanticsActionKind::Focus);
                    if Self::can_activate(item) {
                        actions.push(eui::SemanticsActionKind::Activate);
                    }
                    if item.capabilities.context_menu {
                        actions.push(eui::SemanticsActionKind::ShowContextMenu);
                    }
                }
                Some(eui::SemanticsNode {
                    id: self.semantic_item_id(item),
                    owner: self.id,
                    bounds,
                    enabled: item.capabilities.select,
                    focused: self.focused_index == Some(index),
                    clips_children: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::ListItem,
                        label: Some(item.label.clone()),
                        description: Some(format!(
                            "{:?} · {:?}{}",
                            item.kind,
                            item.state,
                            item.secondary
                                .as_ref()
                                .map(|value| format!(" · {value}"))
                                .unwrap_or_default()
                        )),
                        selected: Some(self.selected_keys.contains(&item.key)),
                        actions,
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
        action: &eui::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let index = self
            .items
            .iter()
            .position(|item| item.capabilities.select && self.semantic_item_id(item) == target)?;
        if !matches!(
            action,
            eui::SemanticsAction::Focus
                | eui::SemanticsAction::Activate
                | eui::SemanticsAction::ShowContextMenu
        ) || (*action == eui::SemanticsAction::Activate
            && !Self::can_activate(&self.items[index]))
            || (*action == eui::SemanticsAction::ShowContextMenu
                && !self.items[index].capabilities.context_menu)
        {
            return None;
        }
        let mut output = WidgetUpdate {
            focus_requested: true,
            ..Default::default()
        };
        self.toggle_selection = false;
        self.range_selection = false;
        self.emit_selection(index, &mut output);
        if *action == eui::SemanticsAction::Activate {
            self.emit_activation(index, &mut output);
        }
        if *action == eui::SemanticsAction::ShowContextMenu {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ContextRequested)
                    .with_value(self.selection_value(index)),
            );
        }
        Some(output)
    }
}

impl eui::WidgetSurface for ProjectAssetView {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.measure(input.constraints);
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for index in self.visible_range(collector.clip(), 0) {
            if self.thumbnail(&self.items[index]).is_some() {
                continue;
            }
            let bounds = self
                .item_bounds(index)
                .expect("visible range only contains existing items");
            if !rect_intersects(bounds, collector.clip()) {
                continue;
            }
            collector.request(
                &item_kind_icon(&self.items[index].kind),
                self.icon_bounds(bounds),
            );
        }
    }
}

