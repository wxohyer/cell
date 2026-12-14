//! 为视口中的纯数据行暴露虚拟语义和原有树表动作。

use crate::{
    BoundedSemanticsWidget, SemanticsAction, SemanticsActionKind, SemanticsBudget, SemanticsNode,
    SemanticsRole, SemanticsSnapshotError, UiAction, UiActionKind, WidgetId, WidgetSemantics,
    WidgetUpdate,
};

use super::{RowState, TreeGrid, TreeGridRowId};

impl TreeGrid {
    fn row_semantics_id(&self, id: TreeGridRowId) -> WidgetId {
        uuid::Uuid::new_v5(&self.id, id.as_bytes())
    }

    fn row_semantics(&self, row: &RowState) -> WidgetSemantics {
        let expanded = row.is_branch().then_some(row.data.expanded);
        let mut actions = Vec::new();
        if self.enabled && self.inline.is_none() {
            actions.extend([SemanticsActionKind::Focus, SemanticsActionKind::Activate]);
            if let Some(expanded) = expanded {
                actions.push(if expanded {
                    SemanticsActionKind::Collapse
                } else {
                    SemanticsActionKind::Expand
                });
            }
        }
        let mut fields = self.columns.iter().zip(&row.data.cells);
        let (description, label) = fields.next().map_or((None, None), |(column, text)| {
            (Some(column.title.clone()), Some(text.clone()))
        });
        let fields: Vec<_> = fields
            .map(|(column, text)| format!("{}: {}", column.title, text))
            .collect();
        WidgetSemantics {
            role: SemanticsRole::TreeItem,
            label,
            description,
            value: (!fields.is_empty()).then(|| fields.join("\n")),
            read_only: true,
            selected: Some(self.selected == Some(row.data.id)),
            expanded,
            actions,
            ..WidgetSemantics::default()
        }
    }
}

impl BoundedSemanticsWidget for TreeGrid {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Tree)
    }

    fn bounded_semantics(
        &self,
        _budget: &mut SemanticsBudget,
    ) -> Result<WidgetSemantics, SemanticsSnapshotError> {
        Ok(self.semantics())
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.inline.is_some()))
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn crate::Widget> {
        if index != 0 {
            return None;
        }
        Some(self.inline.as_ref()?.root.as_ref())
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn crate::Widget> {
        if index != 0 {
            return None;
        }
        Some(self.inline.as_mut()?.root.as_mut())
    }

    fn semantics_children(&self) -> Vec<SemanticsNode> {
        let mut roots = Vec::new();
        let mut branch: Vec<(usize, SemanticsNode)> = Vec::new();
        let close = |branch: &mut Vec<(usize, SemanticsNode)>, roots: &mut Vec<SemanticsNode>| {
            if let Some((_, node)) = branch.pop() {
                if let Some((_, parent)) = branch.last_mut() {
                    parent.children.push(node);
                } else {
                    roots.push(node);
                }
            }
        };
        // 范围直接从视口求出。屏外祖先的子树从第一个可见层级开始公开。
        let editing = self.inline_position();
        for position in self.visible_range(self.row_viewport()) {
            if editing == Some(position) {
                continue;
            }
            let row = self
                .rows
                .at(position)
                .expect("visible range is bounded by the index");
            let id = row.data.id;
            let Some(bounds) = self.row_bounds(id) else {
                continue;
            };
            while branch.last().is_some_and(|(depth, _)| *depth >= row.depth) {
                close(&mut branch, &mut roots);
            }
            branch.push((
                row.depth,
                SemanticsNode {
                    id: self.row_semantics_id(id),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.enabled,
                    focused: self.focused && self.active == Some(id),
                    semantics: self.row_semantics(row),
                    children: Vec::new(),
                },
            ));
        }
        while !branch.is_empty() {
            close(&mut branch, &mut roots);
        }
        roots
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled || self.inline.is_some() {
            return None;
        }
        let (position, id) = self
            .visible_range(self.row_viewport())
            .filter_map(|position| Some((position, self.rows.at(position)?.data.id)))
            .find(|&(_, id)| self.row_semantics_id(id) == target)?;
        let mut update = WidgetUpdate::default();
        match action {
            SemanticsAction::Focus | SemanticsAction::Activate => {
                if self.set_selected(Some(id)) {
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::SelectionChanged)
                            .with_value(self.row_action_value(id)),
                    );
                }
                if *action == SemanticsAction::Activate {
                    update.actions.push(
                        UiAction::new(self.id, UiActionKind::Activated)
                            .with_value(self.row_action_value(id)),
                    );
                }
            }
            SemanticsAction::Expand | SemanticsAction::Collapse => {
                self.is_expanded(id)?;
                update.actions = self.expansion_actions(id, *action == SemanticsAction::Expand);
            }
            SemanticsAction::ScrollIntoView => self.reveal(position),
            _ => return None,
        }
        Some(update)
    }
}
