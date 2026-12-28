use super::*;

#[derive(Clone, Copy, Debug)]
struct PathSpan {
    start: u32,
    len: u32,
}

impl PathSpan {
    #[inline]
    fn as_range(self) -> std::ops::Range<usize> {
        let start = self.start as usize;
        start..start + self.len as usize
    }
}

/// 某次索引构建时的活动控件路径、继承交互状态与文档顺序快照。
#[derive(Clone, Debug)]
pub(super) struct IndexedWidget {
    path: PathSpan,
    pub(super) state: WidgetState,
    pub(super) document_order: usize,
}

/// Scene 派生的控件路径索引，分开记录活动路径与完整保留路径。
/// 控件树是权威；结构/交互变化使索引失效，重复 ID 始终拒绝查询。
/// 所有路径切片存储在连续的 `path_arena` 中，并在 `rebuild` 时复用底层容量，
/// 避免每次重建为每个控件单独分配堆内存。
#[derive(Clone, Debug, Default)]
pub(super) struct WidgetTreeIndex {
    active: HashMap<WidgetId, IndexedWidget>,
    all_paths: HashMap<WidgetId, PathSpan>,
    pub(super) duplicates: HashSet<WidgetId>,
    pub(super) all_duplicates: HashSet<WidgetId>,
    path_arena: Vec<WidgetId>,
    all_path_arena: Vec<WidgetId>,
    scratch_path: Vec<WidgetId>,
}

impl WidgetTreeIndex {
    #[cfg(test)]
    pub(super) fn build(root: &dyn Widget) -> Self {
        let mut index = Self::default();
        index.rebuild(root);
        index
    }

    pub(super) fn rebuild(&mut self, root: &dyn Widget) {
        self.active.clear();
        self.all_paths.clear();
        self.duplicates.clear();
        self.all_duplicates.clear();
        self.path_arena.clear();
        self.all_path_arena.clear();
        self.scratch_path.clear();

        let mut scratch = std::mem::take(&mut self.scratch_path);
        let mut next_order = 0;
        self.collect_active(root, &mut scratch, &mut next_order, true, true, true);
        scratch.clear();
        self.collect_all(root, &mut scratch);
        self.duplicates.extend(self.all_duplicates.iter().copied());
        scratch.clear();
        self.scratch_path = scratch;
    }

    pub(super) fn rebuild_all_paths(&mut self, root: &dyn Widget) {
        self.all_paths.clear();
        self.all_duplicates.clear();
        self.all_path_arena.clear();
        self.scratch_path.clear();

        let mut scratch = std::mem::take(&mut self.scratch_path);
        self.collect_all(root, &mut scratch);
        scratch.clear();
        self.scratch_path = scratch;
    }

    #[inline]
    fn push_path(&mut self, path: &[WidgetId]) -> PathSpan {
        let start = self.path_arena.len() as u32;
        self.path_arena.extend_from_slice(path);
        PathSpan {
            start,
            len: path.len() as u32,
        }
    }

    #[inline]
    fn push_all_path(&mut self, path: &[WidgetId]) -> PathSpan {
        let start = self.all_path_arena.len() as u32;
        self.all_path_arena.extend_from_slice(path);
        PathSpan {
            start,
            len: path.len() as u32,
        }
    }

    fn collect_active(
        &mut self,
        widget: &dyn Widget,
        path: &mut Vec<WidgetId>,
        next_order: &mut usize,
        ancestors_visible: bool,
        ancestors_enabled: bool,
        ancestors_pointer: bool,
    ) {
        let mut state = widget.widget_state_without_semantics();
        if !state.visibility.participates_in_layout() {
            return;
        }
        let visible = ancestors_visible && state.visibility.is_visible();
        state.enabled &= ancestors_enabled;
        let enabled = state.enabled;
        let children_pointer = ancestors_pointer
            && state.hit_test_visible
            && widget.hit_test_behavior() != crate::HitTestBehavior::None;
        state.hit_test_visible =
            children_pointer && widget.hit_test_behavior() != crate::HitTestBehavior::ChildrenOnly;

        if !visible {
            state.visibility = crate::widgets::widget::WidgetVisibility::Hidden;
        }
        let id = widget.id();
        path.push(id);
        let span = self.push_path(path);
        let entry = IndexedWidget {
            path: span,
            state,
            document_order: *next_order,
        };
        *next_order = next_order.saturating_add(1);
        if self.active.insert(id, entry).is_some() {
            self.duplicates.insert(id);
        }
        widget.visit_children(&mut |child| {
            self.collect_active(child, path, next_order, visible, enabled, children_pointer);
        });
        path.pop();
    }

    fn collect_all(&mut self, widget: &dyn Widget, path: &mut Vec<WidgetId>) {
        let id = widget.id();
        path.push(id);
        let span = self.push_all_path(path);
        if self.all_paths.insert(id, span).is_some() {
            self.all_duplicates.insert(id);
        }
        widget.visit_all_children(&mut |child| self.collect_all(child, path));
        path.pop();
    }

    pub(super) fn active_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        if self.duplicates.contains(&id) {
            return None;
        }
        let span = self.active.get(&id)?.path;
        Some(&self.path_arena[span.as_range()])
    }

    pub(super) fn all_path(&self, id: WidgetId) -> Option<&[WidgetId]> {
        if self.all_duplicates.contains(&id) {
            return None;
        }
        let span = *self.all_paths.get(&id)?;
        Some(&self.all_path_arena[span.as_range()])
    }

    pub(super) fn active_state(&self, id: WidgetId) -> Option<&WidgetState> {
        if self.duplicates.contains(&id) {
            return None;
        }
        self.active.get(&id).map(|entry| &entry.state)
    }

    pub(super) fn focus_order(&self, roots: Option<&[WidgetId]>) -> Vec<WidgetId> {
        let mut entries = self
            .active
            .values()
            .filter(|entry| {
                !self.duplicates.contains(&entry.state.id)
                    && entry.state.accepts_tab_focus()
                    && entry.state.tab_index >= 0
                    && roots.is_none_or(|roots| {
                        let path = &self.path_arena[entry.path.as_range()];
                        roots.iter().any(|root| path.contains(root))
                    })
            })
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| {
            let group = usize::from(entry.state.tab_index == 0);
            (group, entry.state.tab_index, entry.document_order)
        });
        entries.into_iter().map(|entry| entry.state.id).collect()
    }

    /// 不分配内存地判断控件是否位于当前焦点遍历顺序中，等价于 focus_order(roots).contains(&id)。
    pub(super) fn focus_order_contains(&self, roots: Option<&[WidgetId]>, id: WidgetId) -> bool {
        if self.duplicates.contains(&id) {
            return false;
        }
        self.active.get(&id).is_some_and(|entry| {
            !self.duplicates.contains(&entry.state.id)
                && entry.state.accepts_tab_focus()
                && entry.state.tab_index >= 0
                && roots.is_none_or(|roots| {
                    let path = &self.path_arena[entry.path.as_range()];
                    roots.iter().any(|root| path.contains(root))
                })
        })
    }
}
