use eui::{EventState, PointerEventKind};

use super::*;

impl Workbench {
    pub(super) fn clear_competing_drag_interactions(&mut self) {
        self.cancel_splitter();
        self.title_bar.update_controls(&EventState::default());
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub(super) fn side_bar_host(&self, slot: SideBarSlot) -> Option<&SideBarHost> {
        match slot {
            SideBarSlot::Primary => self.primary_side_bar.as_any().downcast_ref::<SideBarHost>(),
            SideBarSlot::Secondary => self
                .secondary_side_bar
                .as_any()
                .downcast_ref::<SideBarHost>(),
            SideBarSlot::Panel => self.panel.as_any().downcast_ref::<SideBarHost>(),
        }
    }

    pub(super) fn side_bar_host_mut(&mut self, slot: SideBarSlot) -> Option<&mut SideBarHost> {
        match slot {
            SideBarSlot::Primary => self
                .primary_side_bar
                .as_any_mut()
                .downcast_mut::<SideBarHost>(),
            SideBarSlot::Secondary => self
                .secondary_side_bar
                .as_any_mut()
                .downcast_mut::<SideBarHost>(),
            SideBarSlot::Panel => self.panel.as_any_mut().downcast_mut::<SideBarHost>(),
        }
    }

    pub(super) fn side_bar_slot_for_tab_target(&self, target: WidgetId) -> Option<SideBarSlot> {
        [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ]
        .into_iter()
        .find(|slot| {
            self.side_bar_host(*slot)
                .is_some_and(|host| host.tab_id() == target)
        })
    }

    pub(super) fn side_bar_view_header_at(
        &self,
        target: WidgetId,
        position: Vec2,
    ) -> Option<(SideBarSlot, String, String, String, Option<ActivityIcon>)> {
        if self.dragging_splitter.is_some()
            || self
                .splitters
                .iter()
                .any(|splitter| rect_contains(splitter.hit, position))
        {
            return None;
        }
        [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ]
        .into_iter()
        .find_map(|slot| {
            self.side_bar_host(slot)
                .and_then(|host| host.view_header_at_target(target, position))
                .map(|(container, key, title, icon)| {
                    (
                        slot,
                        container.to_owned(),
                        key.to_owned(),
                        title.to_owned(),
                        icon.cloned(),
                    )
                })
        })
    }

    pub(super) fn cancel_side_bar_view_interactions(&mut self) {
        for slot in [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ] {
            if let Some(host) = self.side_bar_host_mut(slot) {
                host.cancel_view_interactions();
            }
        }
    }

    pub(super) fn preserve_empty_drop_host(&mut self, source: SideBarSlot) {
        if !self
            .side_bar_host(source)
            .is_some_and(|host| host.pages().is_empty())
        {
            return;
        }
        if let Some(host) = self.side_bar_host_mut(source) {
            host.set_visible(true);
        }
        match source {
            SideBarSlot::Primary => {
                self.layout_state.primary_side_bar_visible = true;
                if let Some(activity) = self
                    .activity_bar
                    .as_mut()
                    .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
                {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                }
            }
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub(super) fn sync_primary_activity_presentations(&mut self) {
        let presentations = self
            .side_bar_host(SideBarSlot::Primary)
            .map(|host| {
                host.pages()
                    .iter()
                    .map(|page| {
                        let icon = page.icon.clone().unwrap_or_else(|| {
                            ActivityIcon::glyph(
                                page.title.chars().next().unwrap_or('□').to_string(),
                            )
                        });
                        (page.key.clone(), page.title.clone(), icon)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let Some(activity) = self
            .activity_bar
            .as_mut()
            .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            for (key, title, icon) in presentations {
                activity.set_item_presentation(&key, title, icon);
            }
        }
    }

    pub(super) fn clear_side_bar_dragged_tabs(&mut self) {
        for slot in [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ] {
            if let Some(host) = self.side_bar_host_mut(slot) {
                host.tabs_mut().set_dragged_tab(None);
            }
        }
    }

    pub(super) fn cancel_side_bar_drag(&mut self) -> bool {
        let active = self.side_bar_drag.is_some()
            || self.side_bar_drag_candidate.is_some()
            || self.side_bar_drop_target.is_some();
        self.side_bar_drag_candidate = None;
        self.side_bar_drag = None;
        self.side_bar_drop_target = None;
        self.clear_side_bar_dragged_tabs();
        if active {
            self.dirty = true;
            self.layout_dirty = true;
        }
        active
    }

    fn is_noop_side_bar_insert(&self, target: SideBarSlot, index: usize) -> bool {
        let Some(drag) = &self.side_bar_drag else {
            return false;
        };
        if drag.source != target || drag.source_container.is_some() {
            return false;
        }
        self.side_bar_host(target)
            .and_then(|host| host.pages().iter().position(|page| page.key == drag.key))
            .is_some_and(|src| index == src || index == src + 1)
    }

    pub(super) fn side_bar_drop_target_at(&self, position: Vec2) -> Option<SideBarPageDropTarget> {
        if self.layout_state.activity_bar_visible
            && rect_contains(self.geometry.activity_bar, position)
        {
            let host = self.side_bar_host(SideBarSlot::Primary)?;
            let index = host
                .pages()
                .iter()
                .enumerate()
                .find_map(|(index, page)| {
                    let bounds = self
                        .activity_bar
                        .as_ref()?
                        .as_any()
                        .downcast_ref::<ActivityBar>()?
                        .item_bounds_for_key(&page.key)?;
                    if position.y < (bounds.min.y + bounds.max.y) * 0.5 {
                        Some(index)
                    } else if rect_contains(bounds, position) {
                        Some(index + 1)
                    } else {
                        None
                    }
                })
                .unwrap_or(host.pages().len());
            return Some(SideBarPageDropTarget {
                target: SideBarSlot::Primary,
                mode: SideBarPageDropMode::Insert { index },
                bounds: self.geometry.activity_bar,
                caret_x: None,
            });
        }
        for target in [
            SideBarSlot::Primary,
            SideBarSlot::Secondary,
            SideBarSlot::Panel,
        ] {
            let Some(host) = self.side_bar_host(target) else {
                continue;
            };
            if !host.is_visible() || !rect_contains(host.bounds(), position) {
                continue;
            }
            let tab_bar = host.tab_bar_bounds();
            let strip = host.tabs().tab_strip_bounds();
            if tab_bar.height() > 0.0 && rect_contains(tab_bar, position) {
                let (index, caret_x) = if let Some((idx, key)) = host.page_tab_at(position) {
                    if let Some(bounds) = host.page_tab_bounds(key) {
                        let after = position.x >= (bounds.min.x + bounds.max.x) * 0.5;
                        let x = if after { bounds.max.x } else { bounds.min.x };
                        (idx + usize::from(after), x.clamp(strip.min.x, strip.max.x))
                    } else {
                        (idx, strip.min.x)
                    }
                } else {
                    let tail_x = host
                        .pages()
                        .last()
                        .and_then(|page| host.page_tab_bounds(&page.key))
                        .map(|bounds| bounds.max.x)
                        .unwrap_or(strip.min.x + 2.0);
                    (host.pages().len(), tail_x.clamp(strip.min.x, strip.max.x))
                };
                if self.is_noop_side_bar_insert(target, index) {
                    return None;
                }
                return Some(SideBarPageDropTarget {
                    target,
                    mode: SideBarPageDropMode::Insert { index },
                    bounds: strip,
                    caret_x: Some(caret_x),
                });
            }
            let content = host.content_bounds();
            if rect_contains(content, position)
                && let Some(target_key) = host.active_key()
                && host.can_merge_into(target_key)
            {
                let horizontal = target == SideBarSlot::Panel
                    && self.layout_state.panel_position == WorkbenchPanelPosition::Bottom;
                let (placement, bounds) = if horizontal {
                    let midpoint = (content.min.x + content.max.x) * 0.5;
                    if position.x < midpoint {
                        (
                            SideBarViewPlacement::Left,
                            Rect::from_min_max(content.min, Vec2::new(midpoint, content.max.y)),
                        )
                    } else {
                        (
                            SideBarViewPlacement::Right,
                            Rect::from_min_max(Vec2::new(midpoint, content.min.y), content.max),
                        )
                    }
                } else {
                    let midpoint = (content.min.y + content.max.y) * 0.5;
                    if position.y < midpoint {
                        (
                            SideBarViewPlacement::Top,
                            Rect::from_min_max(content.min, Vec2::new(content.max.x, midpoint)),
                        )
                    } else {
                        (
                            SideBarViewPlacement::Bottom,
                            Rect::from_min_max(Vec2::new(content.min.x, midpoint), content.max),
                        )
                    }
                };
                return Some(SideBarPageDropTarget {
                    target,
                    mode: SideBarPageDropMode::Merge {
                        target_key: target_key.to_owned(),
                        placement,
                    },
                    bounds,
                    caret_x: None,
                });
            }
            return Some(SideBarPageDropTarget {
                target,
                mode: SideBarPageDropMode::Insert {
                    index: host.pages().len(),
                },
                bounds: host.bounds(),
                caret_x: None,
            });
        }
        None
    }

    pub(super) fn perform_side_bar_drop(
        &mut self,
        source: SideBarSlot,
        key: &str,
        target: SideBarPageDropTarget,
    ) -> bool {
        match target.mode {
            SideBarPageDropMode::Insert { index } => {
                self.move_side_bar_page(source, target.target, key, index)
            }
            SideBarPageDropMode::Merge {
                target_key,
                placement,
            } => self.merge_side_bar_page(source, target.target, key, &target_key, placement),
        }
    }

    pub(super) fn perform_side_bar_drag_drop(
        &mut self,
        drag: &SideBarPageDrag,
        target: SideBarPageDropTarget,
    ) -> bool {
        if let Some(container) = drag.source_container.as_deref() {
            self.move_side_bar_view(drag.source, container, &drag.key, target)
        } else {
            self.perform_side_bar_drop(drag.source, &drag.key, target)
        }
    }

    pub(super) fn move_side_bar_view(
        &mut self,
        source: SideBarSlot,
        source_container: &str,
        view_key: &str,
        target: SideBarPageDropTarget,
    ) -> bool {
        let Some(_source_index) = self
            .side_bar_host(source)
            .and_then(|host| host.view_keys(source_container))
            .and_then(|keys| keys.iter().position(|key| *key == view_key))
        else {
            return false;
        };
        let target_accepts = match &target.mode {
            SideBarPageDropMode::Insert { .. } => self
                .side_bar_host(target.target)
                .is_some_and(|host| !host.pages().iter().any(|page| page.key == view_key)),
            SideBarPageDropMode::Merge { target_key, .. } => {
                self.side_bar_host(target.target).is_some_and(|host| {
                    host.can_merge_into(target_key)
                        && (source == target.target && source_container == target_key
                            || !host
                                .view_keys(target_key)
                                .is_some_and(|keys| keys.contains(&view_key)))
                })
            }
        };
        if !target_accepts {
            return false;
        }
        let Some(view) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_view(source_container, view_key))
        else {
            return false;
        };
        let view_title = view.title.clone();
        let target_slot = target.target;
        let mut independent_index = None;
        let inserted = match target.mode {
            SideBarPageDropMode::Insert { index } => {
                independent_index = Some(index);
                self.side_bar_host_mut(target_slot)
                    .is_some_and(|host| host.insert_page(index, SideBarPage::from_view(view)))
            }
            SideBarPageDropMode::Merge {
                target_key,
                placement,
            } => {
                let index = match placement {
                    SideBarViewPlacement::Top | SideBarViewPlacement::Left => 0,
                    SideBarViewPlacement::Bottom | SideBarViewPlacement::Right => self
                        .side_bar_host(target_slot)
                        .and_then(|host| host.view_count(&target_key))
                        .unwrap_or(0),
                };
                self.side_bar_host_mut(target_slot)
                    .is_some_and(|host| host.insert_view(&target_key, index, view))
            }
        };
        if !inserted {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target_slot) {
            host.set_visible(true);
            if host.pages().iter().any(|page| page.key == view_key) {
                host.set_active_key(view_key);
            }
        }
        match target_slot {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if target_slot == SideBarSlot::Primary
            && self
                .side_bar_host(SideBarSlot::Primary)
                .is_some_and(|host| host.pages().iter().any(|page| page.key == view_key))
            && let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            if !activity.items().iter().any(|item| item.key == view_key) {
                activity.add_item(ActivityItem::new(
                    view_key,
                    view_title,
                    ActivityIcon::glyph("▤"),
                ));
            }
            activity.set_visible(view_key, true);
            activity.set_pinned(view_key, true);
            activity.set_active_key(Some(view_key));
            activity.set_sidebar_visible(true);
            if let Some(index) = independent_index {
                activity.move_item(view_key, index);
            }
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    pub(super) fn move_side_bar_page(
        &mut self,
        source: SideBarSlot,
        target: SideBarSlot,
        key: &str,
        mut index: usize,
    ) -> bool {
        let Some(source_index) = self
            .side_bar_host(source)
            .and_then(|host| host.pages().iter().position(|page| page.key == key))
        else {
            return false;
        };
        let page_identity = self
            .side_bar_host(source)
            .and_then(|host| host.pages().get(source_index))
            .cloned()
            .expect("source page index was resolved from this host");
        if !page_identity.movable {
            return false;
        }
        if source != target
            && self
                .side_bar_host(target)
                .is_some_and(|host| host.pages().iter().any(|page| page.key == key))
        {
            return false;
        }
        if source == target && source_index < index {
            index = index.saturating_sub(1);
        }
        let Some(page) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_page(key))
        else {
            return false;
        };
        let inserted = self
            .side_bar_host_mut(target)
            .is_some_and(|host| host.insert_page(index, page));
        if !inserted {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target) {
            host.set_visible(true);
            host.set_active_key(key);
        }
        if source != target {
            self.preserve_empty_drop_host(source);
        }
        match target {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if target == SideBarSlot::Primary {
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                if !activity.items().iter().any(|item| item.key == key) {
                    let icon = page_identity.icon.clone().unwrap_or_else(|| {
                        ActivityIcon::glyph(
                            page_identity
                                .title
                                .chars()
                                .next()
                                .unwrap_or('□')
                                .to_string(),
                        )
                    });
                    activity.add_item(ActivityItem::new(key, page_identity.title.clone(), icon));
                }
                activity.set_visible(key, true);
                activity.set_pinned(key, true);
                activity.set_active_key(Some(key));
                activity.set_sidebar_visible(true);
                activity.move_item(key, index);
            }
        } else if source == SideBarSlot::Primary {
            let fallback = self.side_bar_host(SideBarSlot::Primary).and_then(|host| {
                host.active_key()
                    .map(str::to_owned)
                    .or_else(|| host.pages().first().map(|page| page.key.clone()))
            });
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                activity.set_visible(key, false);
                if let Some(fallback) = fallback {
                    activity.set_visible(&fallback, true);
                    activity.set_active_key(Some(&fallback));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                }
            }
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    pub(super) fn merge_side_bar_page(
        &mut self,
        source: SideBarSlot,
        target: SideBarSlot,
        key: &str,
        target_key: &str,
        placement: SideBarViewPlacement,
    ) -> bool {
        if key == target_key
            || !self
                .side_bar_host(source)
                .is_some_and(|host| host.page_is_movable(key))
            || !self
                .side_bar_host(target)
                .is_some_and(|host| host.can_merge_into(target_key))
        {
            return false;
        }
        let Some(_) = self
            .side_bar_host(source)
            .and_then(|host| host.pages().iter().position(|page| page.key == key))
        else {
            return false;
        };
        let Some(page) = self
            .side_bar_host_mut(source)
            .and_then(|host| host.take_page(key))
        else {
            return false;
        };
        let merged = self
            .side_bar_host_mut(target)
            .is_some_and(|host| host.merge_page_into(target_key, page, placement));
        if !merged {
            return false;
        }
        if let Some(host) = self.side_bar_host_mut(target) {
            host.set_visible(true);
            host.set_active_key(target_key);
        }
        match target {
            SideBarSlot::Primary => self.layout_state.primary_side_bar_visible = true,
            SideBarSlot::Secondary => self.layout_state.secondary_side_bar_visible = true,
            SideBarSlot::Panel => self.layout_state.panel_visible = true,
        }
        if source != target {
            self.preserve_empty_drop_host(source);
        }
        if source == SideBarSlot::Primary {
            let fallback = self.side_bar_host(SideBarSlot::Primary).and_then(|host| {
                host.active_key()
                    .map(str::to_owned)
                    .or_else(|| host.pages().first().map(|page| page.key.clone()))
            });
            if let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
            {
                activity.set_visible(key, false);
                if target == SideBarSlot::Primary {
                    activity.set_visible(target_key, true);
                    activity.set_active_key(Some(target_key));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else if let Some(fallback) = fallback {
                    activity.set_visible(&fallback, true);
                    activity.set_active_key(Some(&fallback));
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                } else {
                    activity.set_active_key(None);
                    activity.set_sidebar_visible(true);
                    self.layout_state.primary_side_bar_visible = true;
                }
            }
        } else if target == SideBarSlot::Primary
            && let Some(activity) = self
                .activity_bar
                .as_mut()
                .and_then(|widget| widget.as_any_mut().downcast_mut::<ActivityBar>())
        {
            activity.set_visible(target_key, true);
            activity.set_active_key(Some(target_key));
            activity.set_sidebar_visible(true);
        }
        self.sync_primary_activity_presentations();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    pub(super) fn update_side_bar_page_drag(
        &mut self,
        target: WidgetId,
        kind: PointerEventKind,
        position: Vec2,
    ) -> SideBarPageDragOutcome {
        match kind {
            PointerEventKind::Down => {
                let Some(source) = self.side_bar_slot_for_tab_target(target) else {
                    return SideBarPageDragOutcome::None;
                };
                let Some((_, key)) = self
                    .side_bar_host(source)
                    .and_then(|host| host.page_tab_at(position))
                else {
                    return SideBarPageDragOutcome::None;
                };
                let key = key.to_owned();
                let source_tab_id = self.side_bar_host(source).and_then(|host| {
                    host.tabs()
                        .pages()
                        .iter()
                        .find(|page| page.key() == Some(key.as_str()))
                        .map(eui::TabPage::id)
                });
                let tab_bounds = self
                    .side_bar_host(source)
                    .and_then(|host| host.page_tab_bounds(&key));
                let page = self
                    .side_bar_host(source)
                    .and_then(|host| host.pages().iter().find(|page| page.key == key))
                    .cloned();
                let title = page
                    .as_ref()
                    .map(|page| page.title.clone())
                    .unwrap_or_else(|| key.clone());
                let (grab_offset, ghost_size) = if let Some(bounds) = tab_bounds {
                    let size = Vec2::new(
                        bounds.width().clamp(72.0, 240.0),
                        bounds.height().clamp(26.0, 34.0),
                    );
                    let offset = Vec2::new(
                        (position.x - bounds.min.x).clamp(8.0, size.x - 8.0),
                        (position.y - bounds.min.y).clamp(6.0, size.y - 6.0),
                    );
                    (offset, size)
                } else {
                    let width = (title.chars().count() as f32 * 7.2 + 28.0).clamp(88.0, 240.0);
                    (Vec2::new(width * 0.5, 15.0), Vec2::new(width, 30.0))
                };
                self.side_bar_drag_candidate = Some(SideBarPageDragCandidate {
                    source,
                    source_container: None,
                    source_tab_id,
                    key,
                    title,
                    icon: page.and_then(|page| page.icon),
                    origin: position,
                    grab_offset,
                    ghost_size,
                });
                SideBarPageDragOutcome::None
            }
            PointerEventKind::Move => {
                let mut started = false;
                if self.side_bar_drag.is_none()
                    && let Some(candidate) = &self.side_bar_drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    let source = candidate.source;
                    let source_tab_id = candidate.source_tab_id;
                    self.side_bar_drag = Some(SideBarPageDrag {
                        source,
                        source_container: candidate.source_container.clone(),
                        key: candidate.key.clone(),
                        title: candidate.title.clone(),
                        icon: candidate.icon.clone(),
                        position,
                        grab_offset: candidate.grab_offset,
                        ghost_size: candidate.ghost_size,
                    });
                    if let Some(tab_id) = source_tab_id
                        && let Some(host) = self.side_bar_host_mut(source)
                    {
                        host.tabs_mut().set_dragged_tab(Some(tab_id));
                    }
                    started = true;
                }
                if started {
                    self.cancel_side_bar_view_interactions();
                }
                if let Some(drag) = &mut self.side_bar_drag {
                    drag.position = position;
                    self.side_bar_drop_target = self.side_bar_drop_target_at(position);
                    self.dirty = true;
                    self.layout_dirty = true;
                    SideBarPageDragOutcome::Dragging
                } else {
                    SideBarPageDragOutcome::None
                }
            }
            PointerEventKind::Up => {
                if self.side_bar_drag.is_none()
                    && let Some(candidate) = &self.side_bar_drag_candidate
                    && (position - candidate.origin).length_squared() >= 36.0
                {
                    self.side_bar_drag = Some(SideBarPageDrag {
                        source: candidate.source,
                        source_container: candidate.source_container.clone(),
                        key: candidate.key.clone(),
                        title: candidate.title.clone(),
                        icon: candidate.icon.clone(),
                        position,
                        grab_offset: candidate.grab_offset,
                        ghost_size: candidate.ghost_size,
                    });
                    self.side_bar_drop_target = self.side_bar_drop_target_at(position);
                }
                let drag = self.side_bar_drag.take();
                let drop_target = self.side_bar_drop_target.take();
                self.side_bar_drag_candidate = None;
                self.clear_side_bar_dragged_tabs();
                self.dirty = true;
                self.layout_dirty = true;
                match (drag, drop_target) {
                    (Some(drag), Some(target)) => {
                        if self.perform_side_bar_drag_drop(&drag, target) {
                            SideBarPageDragOutcome::Moved
                        } else {
                            SideBarPageDragOutcome::None
                        }
                    }
                    _ => SideBarPageDragOutcome::None,
                }
            }
            PointerEventKind::Cancel => {
                self.cancel_side_bar_drag();
                SideBarPageDragOutcome::None
            }
            PointerEventKind::Enter | PointerEventKind::Leave => SideBarPageDragOutcome::None,
        }
    }
}
