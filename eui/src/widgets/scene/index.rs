use super::*;

/// 某次索引构建时的活动控件路径、继承交互状态与文档顺序快照。
#[derive(Clone, Debug)]
pub(super) struct IndexedWidget {
    pub(super) path: Vec<WidgetId>,
    pub(super) state: WidgetState,
    pub(super) document_order: usize,
}

/// Scene 派生的控件路径索引，分开记录活动路径与完整保留路径。
/// 控件树是权威；结构/交互变化使索引失效，重复 ID 始终拒绝查询。
#[derive(Clone, Debug, Default)]
pub(super) struct WidgetTreeIndex {
    pub(super) active: HashMap<WidgetId, IndexedWidget>,
    pub(super) all_paths: HashMap<WidgetId, Vec<WidgetId>>,
    pub(super) duplicates: HashSet<WidgetId>,
}

impl WidgetTreeIndex {
    pub(super) fn build(root: &dyn Widget) -> Self {
        fn collect_active(
            widget: &dyn Widget,
            path: &mut Vec<WidgetId>,
            next_order: &mut usize,
            index: &mut WidgetTreeIndex,
            ancestors_visible: bool,
            ancestors_enabled: bool,
            ancestors_pointer: bool,
        ) {
            let mut state = widget.widget_state();
            if !state.visibility.participates_in_layout() {
                return;
            }
            let visible = ancestors_visible && state.visibility.is_visible();
            state.enabled &= ancestors_enabled;
            let enabled = state.enabled;
            let children_pointer = ancestors_pointer
                && state.hit_test_visible
                && widget.hit_test_behavior() != crate::HitTestBehavior::None;
            state.hit_test_visible = children_pointer
                && widget.hit_test_behavior() != crate::HitTestBehavior::ChildrenOnly;

            if !visible {
                state.visibility = crate::widgets::widget::WidgetVisibility::Hidden;
            }
            path.push(widget.id());
            let entry = IndexedWidget {
                path: path.clone(),
                state,
                document_order: *next_order,
            };
            *next_order = next_order.saturating_add(1);
            if index.active.insert(widget.id(), entry).is_some() {
                index.duplicates.insert(widget.id());
            }
            widget.visit_children(&mut |child| {
                collect_active(
                    child,
                    path,
                    next_order,
                    index,
                    visible,
                    enabled,
                    children_pointer,
                )
            });
            path.pop();
        }

        fn collect_all(widget: &dyn Widget, path: &mut Vec<WidgetId>, index: &mut WidgetTreeIndex) {
            path.push(widget.id());
            if index.all_paths.insert(widget.id(), path.clone()).is_some() {
                index.duplicates.insert(widget.id());
            }
            widget.visit_all_children(&mut |child| collect_all(child, path, index));
            path.pop();
        }

        let mut index = Self::default();
        collect_active(root, &mut Vec::new(), &mut 0, &mut index, true, true, true);
        collect_all(root, &mut Vec::new(), &mut index);
        index
    }

    pub(super) fn active_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        (!self.duplicates.contains(&id))
            .then(|| self.active.get(&id).map(|entry| entry.path.as_slice()))
            .flatten()
    }

    pub(super) fn all_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        (!self.duplicates.contains(&id))
            .then(|| self.all_paths.get(&id).map(Vec::as_slice))
            .flatten()
    }

    pub(super) fn active_state(&self, id: WidgetId) -> Option<&WidgetState> {
        (!self.duplicates.contains(&id))
            .then(|| self.active.get(&id).map(|entry| &entry.state))
            .flatten()
    }

    pub(super) fn focus_order(&self, roots: Option<&[WidgetId]>) -> Vec<WidgetId> {
        let mut entries = self
            .active
            .values()
            .filter(|entry| {
                !self.duplicates.contains(&entry.state.id)
                    && entry.state.accepts_tab_focus()
                    && entry.state.tab_index >= 0
                    && roots.is_none_or(|roots| roots.iter().any(|root| entry.path.contains(root)))
            })
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| {
            let group = usize::from(entry.state.tab_index == 0);
            (group, entry.state.tab_index, entry.document_order)
        });
        entries.into_iter().map(|entry| entry.state.id).collect()
    }
}
