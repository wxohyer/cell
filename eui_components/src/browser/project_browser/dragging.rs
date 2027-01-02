use super::*;
use crate::project_drag::{self, DragUpdate};

/// Application-authorized destination in the same logical layout coordinates as `ProjectBrowser::bounds`.
/// These equal UiScene coordinates when no ancestor applies a child translation. Entries retain their
/// complete source identity; this presentation contract never authorizes a project transaction.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectBrowserDropTarget {
    pub id: String,
    pub bounds: Rect,
    pub accepted_entries: Vec<ProjectBrowserEntryRef>,
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProjectBrowserDropTargetError {
    #[error("at most 32 drop targets are supported")]
    TooManyTargets,
    #[error("drop targets accept at most 65536 entries in total")]
    TooManyAcceptedEntries,
    #[error("drop target IDs must contain 1 to 256 bytes of non-blank text")]
    InvalidId,
    #[error("duplicate drop target ID: {0}")]
    DuplicateId(String),
    #[error("drop target requires finite positive bounds: {0}")]
    InvalidBounds(String),
    #[error("drop entry is absent from the current source model: {0:?}")]
    UnknownEntry(ProjectBrowserEntryRef),
}

impl project_drag::DropTarget<ProjectBrowserEntryRef> for ProjectBrowserDropTarget {
    fn id(&self) -> &str {
        &self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn entries(&self) -> &[ProjectBrowserEntryRef] {
        &self.accepted_entries
    }
    fn entries_mut(&mut self) -> &mut Vec<ProjectBrowserEntryRef> {
        &mut self.accepted_entries
    }
}

impl ProjectBrowser {
    /// Atomically replace application authorization. Invalid input preserves the previous set.
    /// Bounds and accepted entries are rechecked at release; changing the target ID set cancels
    /// an unfinished gesture so an editor/project switch cannot retarget an existing drag.
    /// A changed source model clears authorization; identical source data leaves it intact.
    pub fn set_drop_targets(
        &mut self,
        mut targets: Vec<ProjectBrowserDropTarget>,
    ) -> Result<(), ProjectBrowserDropTargetError> {
        project_drag::validate_targets(&mut targets, |entry: &ProjectBrowserEntryRef| {
            self.model.sources
                .get(&entry.source_id)
                .is_some_and(|source| source.items.contains_key(&entry.entry_key))
        })
        .map_err(|error| match error {
            project_drag::DropTargetError::TooManyTargets => {
                ProjectBrowserDropTargetError::TooManyTargets
            }
            project_drag::DropTargetError::TooManyAcceptedEntries => {
                ProjectBrowserDropTargetError::TooManyAcceptedEntries
            }
            project_drag::DropTargetError::InvalidId => ProjectBrowserDropTargetError::InvalidId,
            project_drag::DropTargetError::DuplicateId(id) => {
                ProjectBrowserDropTargetError::DuplicateId(id)
            }
            project_drag::DropTargetError::InvalidBounds(id) => {
                ProjectBrowserDropTargetError::InvalidBounds(id)
            }
            project_drag::DropTargetError::UnknownEntry(entry) => {
                ProjectBrowserDropTargetError::UnknownEntry(entry)
            }
        })?;
        if self.geometry.drop_targets == targets {
            return Ok(());
        }
        let old_ids: BTreeSet<_> = self
            .geometry.drop_targets
            .iter()
            .map(|target| target.id.as_str())
            .collect();
        let new_ids: BTreeSet<_> = targets.iter().map(|target| target.id.as_str()).collect();
        if old_ids != new_ids {
            self.cancel_drag();
        }
        self.geometry.drop_targets = targets;
        if let Some(position) = self
            .drag_state.drag
            .candidate
            .as_ref()
            .filter(|c| c.active)
            .map(|c| c.position)
        {
            self.update_drag_targets(position);
        }
        self.dirty = true;
        Ok(())
    }

    /// Visible entry geometry in the same layout coordinates as `bounds`, after this browser's
    /// internal scroll translation and viewport clipping. Returns None for
    /// hidden entries, a different directory/source, or an unexpanded Tree row.
    pub fn entry_bounds(&self, entry: &ProjectBrowserEntryRef) -> Option<Rect> {
        if !self.valid_entry(entry) || self.body_message().is_some() {
            return None;
        }
        if self.model.state.asset_view_visible
            && self
                .model.state
                .current_location
                .as_ref()
                .is_some_and(|location| location.source_id == entry.source_id)
            && let Some(index) = self
                .asset_view()
                .items
                .iter()
                .position(|item| item.key == entry.entry_key)
        {
            let bounds = self.asset_view().item_bounds(index)?;
            return clipped_entry(
                bounds,
                self.panes.asset_scroll().scroll_offset(),
                self.panes.asset_scroll().viewport_rect(),
            );
        }
        if self.model.state.source_tree_visible {
            let key = tree_ui_key(&entry.source_id, &entry.entry_key);
            let bounds = self.source_tree().row_bounds_for_key(&key)?;
            return clipped_entry(
                bounds,
                self.panes.source_tree_scroll().scroll_offset(),
                self.panes.source_tree_scroll().viewport_rect(),
            );
        }
        None
    }

    /// Resolve directory rows/tiles or the current directory on the asset pane background.
    /// The host first checks that the visible Browser owns the hit.
    pub fn file_import_destination_at(&self, position: Vec2) -> Option<ProjectBrowserEntryRef> {
        if self.body_message().is_some() || self.context.menu.is_visible() {
            return None;
        }
        if let Some(entry) = self.entry_at_pointer(position) {
            return self.file_import_destination(&entry);
        }
        if self.model.state.asset_view_visible
            && rect_contains(self.panes.asset_scroll().viewport_rect(), position)
        {
            let location = self.model.state.current_location.as_ref()?;
            return self.file_import_destination(&ProjectBrowserEntryRef {
                source_id: location.source_id.clone(),
                entry_key: location.entry_key.clone(),
            });
        }
        None
    }

    fn entry_at_pointer(&self, position: Vec2) -> Option<ProjectBrowserEntryRef> {
        if !project_drag::finite_point(position) || self.body_message().is_some() {
            return None;
        }
        if self.model.state.asset_view_visible
            && rect_contains(self.panes.asset_scroll().viewport_rect(), position)
        {
            let index = self
                .asset_view()
                .item_at(position + self.panes.asset_scroll().scroll_offset())?;
            return Some(ProjectBrowserEntryRef {
                source_id: self.model.state.current_location.as_ref()?.source_id.clone(),
                entry_key: self.asset_view().items[index].key.clone(),
            })
            .filter(|entry| self.valid_entry(entry));
        }
        if self.model.state.source_tree_visible
            && rect_contains(self.panes.source_tree_scroll().viewport_rect(), position)
        {
            let key = self
                .source_tree()
                .key_at(position + self.panes.source_tree_scroll().scroll_offset())?;
            return self
                .model.tree_entries
                .get(key)
                .cloned()
                .filter(|entry| self.valid_entry(entry));
        }
        None
    }

    pub(super) fn drag_entry_valid(&self, entry: &ProjectBrowserEntryRef) -> bool {
        self.valid_entry(entry)
            && self.model.sources.get(&entry.source_id).is_some_and(|source| {
                source.source.capabilities.mutate || source.source.capabilities.instantiate
            })
    }

    fn drag_payload_valid(&self) -> bool {
        let Some(candidate) = &self.drag_state.drag.candidate else {
            return true;
        };
        self.drag_entry_valid(&candidate.key)
            && self.drag_state.drag.entries.iter().all(|entry| {
                entry.source_id == candidate.key.source_id && self.drag_entry_valid(entry)
            })
    }

    fn entries_for_drag(
        &self,
        candidate: &ProjectBrowserEntryRef,
    ) -> Option<Vec<ProjectBrowserEntryRef>> {
        if !self.drag_entry_valid(candidate) {
            return None;
        }
        // Asset selection is committed on Up. Read the already displayed selection, but use the
        // actual Down candidate when dragging an unselected item; never reuse an unrelated owner.
        let mut entries = if self.model.state.asset_view_visible
            && self
                .model.state
                .current_location
                .as_ref()
                .is_some_and(|location| location.source_id == candidate.source_id)
            && self
                .asset_view()
                .selected_keys
                .contains(&candidate.entry_key)
        {
            if self.asset_view().selected_keys.len() > project_drag::MAX_DRAG_ENTRIES {
                return None;
            }
            self.asset_view()
                .selected_keys
                .iter()
                .map(|key| ProjectBrowserEntryRef {
                    source_id: candidate.source_id.clone(),
                    entry_key: key.clone(),
                })
                .collect::<Vec<_>>()
        } else if self.model.state.selected_entries.contains(candidate) {
            if self.model.state.selected_entries.len() > project_drag::MAX_DRAG_ENTRIES {
                return None;
            }
            self.model.state.selected_entries.clone()
        } else {
            vec![candidate.clone()]
        };
        if entries.len() > project_drag::MAX_DRAG_ENTRIES
            || entries.iter().any(|entry| {
                entry.source_id != candidate.source_id || !self.drag_entry_valid(entry)
            })
        {
            return None;
        }
        entries.sort();
        entries.dedup();
        Some(entries)
    }

    fn internal_target_valid(&self, target: &ProjectBrowserEntryRef) -> bool {
        !self.drag_state.drag.entries.is_empty()
            && self.drag_state.drag.entries.iter().all(|entry| {
                entry.source_id == target.source_id
                    && self.drag_entry_valid(entry)
                    && entry.entry_key != target.entry_key
            })
            && self.model.sources.get(&target.source_id).is_some_and(|source| {
                source.source.capabilities.mutate
                    && source.items.get(&target.entry_key).is_some_and(|item| {
                        matches!(
                            item.kind,
                            ProjectExplorerItemKind::ProjectRoot | ProjectExplorerItemKind::Folder
                        )
                    })
                    && self.drag_state.drag.entries.iter().all(|entry| {
                        !is_descendant_of(&source.items, &target.entry_key, &entry.entry_key)
                    })
            })
    }

    fn update_drag_targets(&mut self, position: Vec2) {
        self.drag_state.internal_target = None;
        self.drag_state.external_target = None;
        if self.drag_state.drag.entries.is_empty()
            || !project_drag::finite_point(position)
            || self
                .drag_state.drag
                .entries
                .iter()
                .any(|entry| !self.drag_entry_valid(entry))
        {
            return;
        }
        self.drag_state.internal_target = self
            .entry_at_pointer(position)
            .filter(|entry| self.internal_target_valid(entry));
        if self.drag_state.internal_target.is_none() {
            self.drag_state.external_target = project_drag::external_target(
                &self.geometry.drop_targets,
                &self.drag_state.drag.entries,
                position,
                self.geometry.bounds,
            )
            .map(str::to_owned);
        }
    }

    pub(super) fn handle_drag_event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
    ) -> bool {
        if !project_drag::owns_event(ctx, self.id) {
            return false;
        }
        let mut hit = None;
        let mut start_entries = None;
        if let UiEventKind::Pointer(pointer) = &event.kind {
            // Overlay scrollbars occupy the same viewport as resource rows. Only the
            // row Widget may arm a resource drag; its ScrollView owns scrollbar capture.
            if pointer.kind == PointerEventKind::Down
                && (ctx.target() == self.asset_view_id() || ctx.target() == self.source_tree_id())
                && !self.context.menu.is_visible()
                && self.rename.target.is_none()
            {
                hit = self
                    .entry_at_pointer(pointer.position)
                    .filter(|entry| self.drag_entry_valid(entry));
            }
            if self.drag_state.drag.should_start(pointer)
                && let Some(candidate) = self.drag_state.drag.candidate.as_ref()
            {
                let key = candidate.key.clone();
                start_entries = self.entries_for_drag(&key);
            }
        }
        let valid = self.drag_payload_valid();
        match self.drag_state.drag.event(ctx, event, hit, start_entries, valid) {
            DragUpdate::None => false,
            DragUpdate::Started | DragUpdate::Moved => {
                // The child never receives the eventual Up. Clear its click/double-click draft
                // now, while keeping selection and the captured payload independent.
                self.asset_view_mut().pressed_index = None;
                self.asset_view_mut().last_click = None;
                self.source_tree_mut().cancel_pointer_interaction();
                if let Some(candidate) = self.drag_state.drag.candidate.as_ref() {
                    let position = candidate.position;
                    self.update_drag_targets(position);
                }
                self.dirty = true;
                true
            }
            DragUpdate::Released { position, copy } => {
                self.update_drag_targets(position);
                let entries = std::mem::take(&mut self.drag_state.drag.entries);
                let Some(source_id) = entries.first().map(|entry| entry.source_id.clone()) else {
                    return true;
                };
                let keys = entries.into_iter().map(|entry| entry.entry_key).collect();
                let completed = if let Some(target) = self.drag_state.internal_target.take() {
                    Some((
                        ProjectExplorerAction::DropEntries {
                            keys,
                            destination_key: target.entry_key,
                            copy,
                        },
                        UiActionKind::Moved,
                        "browser_drop",
                    ))
                } else {
                    self.drag_state.external_target.take().map(|target| {
                        (
                            ProjectExplorerAction::DropOnTarget {
                                keys,
                                target,
                                position,
                            },
                            UiActionKind::Custom,
                            "browser_external_drop",
                        )
                    })
                };
                if let Some((action, kind, value)) = completed
                    && self
                        .drag_state.drag
                        .queue(ProjectBrowserAction::Explorer { source_id, action })
                {
                    ctx.emit_action_value(kind, UiActionValue::Text(value.into()));
                }
                self.dirty = true;
                true
            }
            DragUpdate::Cancelled => {
                self.cancel_drag();
                true
            }
        }
    }

    pub(super) fn drag_preview(&self) -> Option<(&ProjectExplorerItem, Rect, bool)> {
        let candidate = self
            .drag_state.drag
            .candidate
            .as_ref()
            .filter(|candidate| candidate.active)?;
        let item = self
            .model.sources
            .get(&candidate.key.source_id)?
            .items
            .get(&candidate.key.entry_key)?;
        Some((
            item,
            project_drag::preview_bounds(
                &item.label,
                self.drag_state.drag.entries.len(),
                candidate.copy,
                candidate.position,
            ),
            candidate.copy,
        ))
    }

    pub(super) fn drag_has_target(&self) -> bool {
        self.drag_state.internal_target.is_some() || self.drag_state.external_target.is_some()
    }
}

fn clipped_entry(bounds: Rect, offset: Vec2, viewport: Rect) -> Option<Rect> {
    let min = Vec2::new(
        (bounds.min.x - offset.x).max(viewport.min.x),
        (bounds.min.y - offset.y).max(viewport.min.y),
    );
    let max = Vec2::new(
        (bounds.max.x - offset.x).min(viewport.max.x),
        (bounds.max.y - offset.y).min(viewport.max.y),
    );
    (project_drag::finite_point(min)
        && project_drag::finite_point(max)
        && max.x > min.x
        && max.y > min.y)
        .then(|| Rect::from_min_max(min, max))
}
