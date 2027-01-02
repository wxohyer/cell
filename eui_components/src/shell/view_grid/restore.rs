use std::collections::{HashMap, HashSet};

use super::*;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ViewGridRestoreError {
    #[error("invalid or duplicate group key: {0}")]
    InvalidGroup(String),
    #[error("layout leaves must contain each declared group exactly once")]
    LayoutGroups,
    #[error("layout nesting exceeds 128 levels")]
    LayoutDepth,
    #[error("split ratio must be finite and between 0.1 and 0.9")]
    InvalidRatio,
    #[error("unknown view: {0}")]
    UnknownView(String),
    #[error("snapshot must assign every current view exactly once")]
    ViewSet,
    #[error("invalid {field} reference in group {group}")]
    GroupReference { group: String, field: &'static str },
    #[error("invalid group emphasis or expanded restore layout")]
    GroupEmphasis,
}

/// Prepared without moving widgets. Construction is the only fallible stage.
pub(super) struct RestorePlan {
    root: Option<ViewLayoutNode>,
    next_split_id: u64,
}

impl RestorePlan {
    pub(super) fn validate(
        grid: &WorkbenchViewGrid,
        state: &WorkbenchViewGridState,
    ) -> Result<Self, ViewGridRestoreError> {
        let mut groups = HashSet::new();
        for group in &state.groups {
            if group.key.is_empty() || !groups.insert(group.key.as_str()) {
                return Err(ViewGridRestoreError::InvalidGroup(group.key.clone()));
            }
        }
        validate_layout(state.layout.as_ref(), &groups)?;
        let current = grid
            .model
            .groups
            .iter()
            .flat_map(|group| group.tabs.pages())
            .map(|page| {
                (
                    page.key().unwrap_or_default(),
                    page.content().as_any().is::<WorkbenchSplitView>(),
                )
            })
            .collect::<HashMap<_, _>>();
        let mut assigned = HashSet::new();
        for group in &state.groups {
            let error = |field| ViewGridRestoreError::GroupReference {
                group: group.key.clone(),
                field,
            };
            for view in &group.view_order {
                if !current.contains_key(view.as_str()) {
                    return Err(ViewGridRestoreError::UnknownView(view.clone()));
                }
                if !assigned.insert(view.as_str()) {
                    return Err(ViewGridRestoreError::ViewSet);
                }
            }
            let owns = |key: &String| group.view_order.contains(key);
            if group.active_view.as_ref().is_some_and(|key| !owns(key))
                || (group.active_view.is_none() && !group.view_order.is_empty())
            {
                return Err(error("active_view"));
            }
            let mut pinned = HashSet::new();
            if group
                .pinned_views
                .iter()
                .any(|key| !owns(key) || !pinned.insert(key))
            {
                return Err(error("pinned_views"));
            }
            if group
                .preview_view
                .as_ref()
                .is_some_and(|key| !owns(key) || pinned.contains(key))
            {
                return Err(error("preview_view"));
            }
            let mut split_views = HashSet::new();
            for split in &group.split_views {
                if !owns(&split.view)
                    || !split_views.insert(&split.view)
                    || current.get(split.view.as_str()) != Some(&true)
                {
                    return Err(error("split_views"));
                }
                validate_ratio(split.ratio)?;
            }
        }
        if assigned.len() != current.len() {
            return Err(ViewGridRestoreError::ViewSet);
        }
        for key in [
            &state.active_group,
            &state.maximized_group,
            &state.expanded_group,
        ]
        .into_iter()
        .flatten()
        {
            if !groups.contains(key.as_str()) {
                return Err(ViewGridRestoreError::GroupEmphasis);
            }
        }
        if state.expanded_group.is_some() != state.expanded_restore.is_some() {
            return Err(ViewGridRestoreError::GroupEmphasis);
        }
        if state.expanded_restore.is_some() {
            validate_layout(state.expanded_restore.as_ref(), &groups)?;
        }
        let mut next_split_id = grid.model.next_split_id;
        let root = state
            .layout
            .as_ref()
            .map(|layout| internal_layout_from_state(layout, &mut next_split_id));
        Ok(Self {
            root,
            next_split_id,
        })
    }

    pub(super) fn apply(self, grid: &mut WorkbenchViewGrid, state: &WorkbenchViewGridState) {
        let mut old_groups = std::mem::take(&mut grid.model.groups)
            .into_iter()
            .map(|group| (group.key.clone(), group))
            .collect::<HashMap<_, _>>();
        let mut pages = HashMap::new();
        for group in old_groups.values_mut() {
            while let Some(id) = group.tabs.pages().first().map(TabPage::id) {
                let page = group.tabs.take_page(id).expect("page was just found");
                pages.insert(page.key().unwrap_or_default().to_owned(), page);
            }
        }
        for group_state in &state.groups {
            let mut group = old_groups
                .remove(&group_state.key)
                .unwrap_or_else(|| ViewGroup::new(group_state.key.clone(), grid.style.tabs));
            for view in &group_state.view_order {
                let mut page = pages
                    .remove(view)
                    .expect("view set was validated before moving pages");
                page.set_pinned(group_state.pinned_views.contains(view));
                page.set_preview(group_state.preview_view.as_ref() == Some(view));
                if let Some(saved) = group_state
                    .split_views
                    .iter()
                    .find(|split| &split.view == view)
                {
                    let split = page
                        .content_mut()
                        .as_any_mut()
                        .downcast_mut::<WorkbenchSplitView>()
                        .expect("split view type was validated");
                    split.set_split_visible(saved.visible);
                    split.set_axis(saved.axis);
                    split.set_ratio(saved.ratio);
                }
                group.tabs.push_page(page);
            }
            if let Some(active) = &group_state.active_view {
                group.tabs.set_active_key(active);
            }
            group.locked = group_state.locked;
            grid.model.groups.push(group);
        }
        grid.model.root = self.root;
        grid.model.next_split_id = self.next_split_id;
        grid.model.active_group.clone_from(&state.active_group);
        grid.model.maximized_group.clone_from(&state.maximized_group);
        grid.model.expanded_group.clone_from(&state.expanded_group);
        grid.model.expanded_restore.clone_from(&state.expanded_restore);
        grid.geometry.splitters.clear();
        grid.hovered_splitter = None;
        grid.gesture = ViewGridGestureState::Idle;
        grid.geometry.drop_target = None;
        grid.model.pending_transfer = None;
        grid.invalidate_layout();
    }
}

fn validate_ratio(ratio: f32) -> Result<(), ViewGridRestoreError> {
    if ratio.is_finite() && (0.1..=0.9).contains(&ratio) {
        Ok(())
    } else {
        Err(ViewGridRestoreError::InvalidRatio)
    }
}

fn validate_layout(
    layout: Option<&ViewLayoutState>,
    groups: &HashSet<&str>,
) -> Result<(), ViewGridRestoreError> {
    fn visit<'a>(
        node: &'a ViewLayoutState,
        seen: &mut HashSet<&'a str>,
        depth: usize,
    ) -> Result<(), ViewGridRestoreError> {
        if depth > 128 {
            return Err(ViewGridRestoreError::LayoutDepth);
        }
        match node {
            ViewLayoutState::Group { group } => {
                if !seen.insert(group) {
                    return Err(ViewGridRestoreError::LayoutGroups);
                }
            }
            ViewLayoutState::Split {
                ratio,
                first,
                second,
                ..
            } => {
                validate_ratio(*ratio)?;
                visit(first, seen, depth + 1)?;
                visit(second, seen, depth + 1)?;
            }
        }
        Ok(())
    }
    let mut seen = HashSet::new();
    if let Some(layout) = layout {
        visit(layout, &mut seen, 0)?;
    }
    if seen != *groups {
        return Err(ViewGridRestoreError::LayoutGroups);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Label, TextInput, UiScene};

    fn populated() -> WorkbenchViewGrid {
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            WorkbenchView::new("a", "A", Box::new(Label::new("A"))),
        );
        grid.split_group("main", "right", ViewDropDirection::Right, 0.6);
        grid.add_view(
            "right",
            WorkbenchView::new("b", "B", Box::new(Label::new("B"))),
        );
        grid
    }

    #[test]
    fn restore_recreates_deleted_group_and_preserves_editor_identity_and_selection() {
        let mut input = TextInput::new();
        input.set_text("unsaved text");
        input.select_all();
        let editor_id = input.id();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("main");
        grid.add_view(
            "main",
            WorkbenchView::new("a", "A", Box::new(Label::new("A"))),
        );
        grid.split_group("main", "right", ViewDropDirection::Right, 0.6);
        grid.add_view("right", WorkbenchView::new("b", "B", Box::new(input)));
        let tab_id = grid.model.groups[1].tabs.pages()[0].id();
        let saved = grid.snapshot();
        assert!(grid.move_view("b", "main", 1));
        assert_eq!(grid.group_count(), 1);
        grid.try_restore(&saved).unwrap();
        assert_eq!(grid.snapshot(), saved);
        assert_eq!(grid.model.groups[1].tabs.pages()[0].id(), tab_id);
        let scene = UiScene::new(grid);
        scene
            .with_widget(editor_id, |w| {
                let input = w.as_any().downcast_ref::<TextInput>().unwrap();
                assert_eq!(input.text(), "unsaved text");
                assert_eq!(input.selection_range(), Some(0..12));
            })
            .unwrap();
    }

    #[test]
    fn prepared_host_can_restore_new_groups_and_empty_layout_is_well_defined() {
        let saved = populated().snapshot();
        let mut host = WorkbenchViewGrid::new();
        host.add_group("prepared");
        for key in ["a", "b"] {
            host.add_view(
                "prepared",
                WorkbenchView::new(key, key, Box::new(Label::new(key))),
            );
        }
        host.try_restore(&saved).unwrap();
        assert_eq!(host.snapshot(), saved);
        let empty = WorkbenchViewGrid::new().snapshot();
        assert_eq!(host.try_restore(&empty), Err(ViewGridRestoreError::ViewSet));
        assert_eq!(host.snapshot(), saved);
        let mut empty_host = WorkbenchViewGrid::new();
        empty_host.add_group("empty");
        empty_host.try_restore(&empty).unwrap();
        assert_eq!(empty_host.snapshot(), empty);
    }

    #[test]
    fn every_invalid_snapshot_is_rejected_before_any_move() {
        let mut grid = populated();
        let saved = grid.snapshot();
        let mutate: &[fn(&mut WorkbenchViewGridState)] = &[
            |s| s.groups.push(s.groups[0].clone()),
            |s| s.groups[1].view_order = vec!["a".into()],
            |s| s.groups[1].view_order.push("missing".into()),
            |s| {
                s.groups[1].view_order.clear();
                s.groups[1].active_view = None;
            },
            |s| s.groups[0].active_view = Some("b".into()),
            |s| s.groups[0].pinned_views = vec!["b".into()],
            |s| {
                s.groups[0].pinned_views = vec!["a".into()];
                s.groups[0].preview_view = Some("a".into());
            },
            |s| s.active_group = Some("missing".into()),
            |s| s.expanded_group = Some("main".into()),
            |s| s.expanded_restore = s.layout.clone(),
            |s| {
                s.layout = Some(ViewLayoutState::Group {
                    group: "main".into(),
                })
            },
            |s| {
                if let Some(ViewLayoutState::Split { ratio, .. }) = &mut s.layout {
                    *ratio = f32::NAN;
                }
            },
        ];
        for mutate in mutate {
            let mut invalid = saved.clone();
            mutate(&mut invalid);
            assert!(grid.try_restore(&invalid).is_err());
            assert_eq!(grid.snapshot(), saved);
            assert_eq!(grid.group_view_keys("main").unwrap(), vec!["a"]);
            assert_eq!(grid.group_view_keys("right").unwrap(), vec!["b"]);
        }
    }
}
