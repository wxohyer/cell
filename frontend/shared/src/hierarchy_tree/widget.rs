//! 层级树控件（Hierarchy）的状态结构、拖拽目标计算、右键菜单重建与指针交互逻辑。

use super::*;

pub(super) fn zero() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
pub(super) fn contains(rect: Rect, p: Vec2) -> bool {
    p.x >= rect.min.x && p.x <= rect.max.x && p.y >= rect.min.y && p.y <= rect.max.y
}
pub(super) fn node_by_key<'a>(roots: &'a [TreeNode], key: &str) -> Option<&'a TreeNode> {
    for node in roots {
        if node.key == key {
            return Some(node);
        }
        if let Some(n) = node_by_key(&node.children, key) {
            return Some(n);
        }
    }
    None
}
pub(super) fn collect_ancestor_keys(roots: &[TreeNode], key: &str, expanded: &mut Vec<String>) -> bool {
    for node in roots {
        if node.key == key {
            return true;
        }
        if collect_ancestor_keys(&node.children, key, expanded) {
            expanded.push(node.key.clone());
            return true;
        }
    }
    false
}
pub(super) fn same_selection(tree: &TreeView, keys: &[String], primary: Option<&str>) -> bool {
    let selected = tree.selected_keys().into_iter().collect::<BTreeSet<_>>();
    let expected = keys
        .iter()
        .filter(|key| node_by_key(tree.roots(), key).is_some_and(|node| node.enabled))
        .cloned()
        .collect::<BTreeSet<_>>();
    selected == expected
        && if expected.is_empty() {
            tree.primary_key().is_none()
        } else {
            primary
                .filter(|key| expected.contains(*key))
                .is_none_or(|primary| tree.primary_key() == Some(primary))
        }
}
pub(super) fn same_icon(a: &Option<TreeNodeIcon>, b: &Option<TreeNodeIcon>) -> bool {
    match (a, b) {
        (None, None) => true,
        (None, Some(_)) | (Some(_), None) => false,
        (Some(TreeNodeIcon::Ref(a)), Some(TreeNodeIcon::Ref(b))) => a == b,
        (Some(TreeNodeIcon::Glyph(a)), Some(TreeNodeIcon::Glyph(b))) => a == b,
        // 保留既有 SVG/Stroke 比较方式，包括浮点 Debug 语义；
        // 其他及未来变体继续使用相同回退逻辑。
        _ => format!("{:?}", a) == format!("{:?}", b),
    }
}
pub(super) fn same_roots(a: &[TreeNode], b: &[TreeNode]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.key == b.key
                && a.label == b.label
                && a.secondary == b.secondary
                && a.badge == b.badge
                && a.tooltip == b.tooltip
                && a.enabled == b.enabled
                && a.icon_color == b.icon_color
                && a.same_row_action(b)
                && same_icon(&a.icon, &b.icon)
                && same_roots(&a.children, &b.children)
        })
}
pub(super) fn filter_tree_nodes(nodes: &[TreeNode], query: &str) -> Vec<TreeNode> {
    fn walk(nodes: &[TreeNode], needle: &str) -> Vec<TreeNode> {
        let mut out = Vec::new();
        for node in nodes {
            let self_match = node.label.to_lowercase().contains(needle)
                || node
                    .secondary
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(needle));
            let children = walk(&node.children, needle);
            if self_match || !children.is_empty() {
                let mut kept = node.clone();
                kept.children = children;
                if !kept.children.is_empty() {
                    kept.expanded = true;
                }
                out.push(kept);
            }
        }
        out
    }
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return nodes.to_vec();
    }
    walk(nodes, &needle)
}
pub(super) fn stable_ids(roots: &mut [TreeNode], ids: &mut BTreeMap<String, WidgetId>) {
    for n in roots {
        n.id = *ids.entry(n.key.clone()).or_insert_with(WidgetId::new_v4);
        stable_ids(&mut n.children, ids);
    }
}
/// 一次层级拖动的临时状态，冻结来源上下文并记录可选跨视图目标。
#[derive(Clone)]
pub(super) struct Drag {
    pub(super) context: HierarchyContext,
    pub(super) key: String,
    pub(super) start: Vec2,
    pub(super) active: bool,
    pub(super) reference_target: Option<HierarchyReferenceTarget>,
}
/// 当前拖放提示的节点、放置位置和命中区域，不代表已接受的移动。
#[derive(Clone)]
pub(super) struct Target {
    pub(super) key: String,
    pub(super) placement: HierarchyPlacement,
    pub(super) bounds: Rect,
}
/// 组合树、滚动、重命名和上下文菜单的保留式层级控件，仅向共享队列报告意图。
pub(super) struct Hierarchy {
    pub(super) id: WidgetId,
    pub(super) kind: HierarchyKind,
    pub(super) scroll: ScrollView,
    pub(super) search_input: TextInput,
    pub(super) search_query: String,
    pub(super) raw_roots: Vec<TreeNode>,
    pub(super) pre_filter_state: Option<eui::TreeViewState>,
    pub(super) bounds: Rect,
    pub(super) context: Option<HierarchyContext>,
    pub(super) event_context: Option<HierarchyContext>,
    pub(super) writable: bool,
    pub(super) ids: BTreeMap<String, WidgetId>,
    pub(super) shared: Rc<RefCell<Shared>>,
    pub(super) context_menu: ContextMenu,
    pub(super) context_menu_items: BTreeMap<MenuItemId, HierarchyCommand>,
    pub(super) control_menu_items: BTreeMap<MenuItemId, UiControlReferenceOperation>,
    pub(super) control_reference_target: Option<HierarchyReferenceTarget>,
    pub(super) control_reference_capabilities: BTreeMap<String, (bool, bool)>,
    pub(super) context_menu_context: Option<HierarchyContext>,
    pub(super) context_key: Option<String>,
    pub(super) context_keys: Vec<String>,
    pub(super) drag: Option<Drag>,
    pub(super) target: Option<Target>,
    pub(super) drop_color: Color32,
    pub(super) release_pending: bool,
    pub(super) pressed: bool,
    pub(super) suppress_pointer: bool,
    pub(super) paste_targets: std::collections::BTreeSet<String>,
    pub(super) copy_disabled_reasons: BTreeMap<String, String>,
    pub(super) duplicate_disabled_reasons: BTreeMap<String, String>,
    pub(super) rename_input: TextInput,
    pub(super) rename_key: Option<String>,
    pub(super) rename_context: Option<HierarchyContext>,
    pub(super) rename_bounds: Rect,
    pub(super) rename_focus_pending: bool,
    pub(super) last_primary_click: Option<(String, Vec2, web_time::Instant)>,
    pub(super) dirty: bool,
}

pub(super) fn rename_style(theme: &eui::Theme, tree_style: &TreeViewStyle) -> eui::TextInputStyle {
    eui::TextInputStyle {
        font_size: tree_style.font_size,
        min_size: Vec2::new(0., tree_style.row_height - 2.),
        padding: Vec2::new(2., 0.),
        focus_ring_width: 0.,
        ..eui::TextInputStyle::from_theme(theme)
    }
}

pub(super) fn search_style(theme: &eui::Theme) -> eui::TextInputStyle {
    eui::TextInputStyle {
        font_size: 12.,
        min_size: Vec2::new(0., 26.),
        padding: Vec2::new(6., 4.),
        ..eui::TextInputStyle::from_theme(theme)
    }
}

impl Hierarchy {
    pub(super) fn drop_color(theme: &eui::Theme) -> Color32 {
        match theme.mode {
            eui::ThemeMode::Dark => theme.palette.accent,
            eui::ThemeMode::Light => Color32::from_rgb(76, 151, 240),
        }
    }

    pub(super) fn new(kind: HierarchyKind, shared: Rc<RefCell<Shared>>) -> Self {
        let theme = eui::Theme::default();
        let tree_style = TreeViewStyle::compact_from_theme(&theme);
        let mut tree = TreeView::with_style(tree_style);
        tree.set_multi_select(true);
        let id = WidgetId::new_v4();
        let mut context_menu = ContextMenu::themed();
        context_menu.set_visible(false);
        let menu_id = context_menu.id();
        shared
            .borrow_mut()
            .views
            .push((kind, id, tree.id(), menu_id));
        let mut scroll = ScrollView::with_content(Box::new(tree));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        let style = scroll.style_mut();
        style.background = None;
        style.border_color = None;
        style.border_width = 0.;
        style.shadow = None;
        // 滚动条使用行外的右侧留白，行背景保持对称。
        style.scrollbar.overlay = true;
        let mut search_input = TextInput::with_style(search_style(&theme));
        search_input.set_placeholder("搜索节点…");
        search_input.set_prefix_icon(Some(eui::IconRef::from_static("cell/navigation/search")));
        search_input.set_enabled(kind == HierarchyKind::Ui);
        Self {
            id,
            kind,
            scroll,
            search_input,
            search_query: String::new(),
            raw_roots: Vec::new(),
            pre_filter_state: None,
            bounds: zero(),
            context: None,
            event_context: None,
            writable: false,
            ids: BTreeMap::new(),
            shared,
            context_menu,
            context_menu_items: BTreeMap::new(),
            control_menu_items: BTreeMap::new(),
            control_reference_target: None,
            control_reference_capabilities: BTreeMap::new(),
            context_menu_context: None,
            context_key: None,
            context_keys: Vec::new(),
            drag: None,
            target: None,
            drop_color: Self::drop_color(&theme),
            release_pending: false,
            pressed: false,
            suppress_pointer: false,
            paste_targets: std::collections::BTreeSet::new(),
            copy_disabled_reasons: BTreeMap::new(),
            duplicate_disabled_reasons: BTreeMap::new(),
            rename_input: {
                let mut input = TextInput::with_style(rename_style(&theme, &tree_style));
                input.set_enabled(false);
                input
            },
            rename_key: None,
            rename_context: None,
            rename_bounds: zero(),
            rename_focus_pending: false,
            last_primary_click: None,
            dirty: true,
        }
    }
    pub(super) fn has_search_bar(&self) -> bool {
        self.kind == HierarchyKind::Ui
    }
    pub(super) fn is_filtered(&self) -> bool {
        !self.search_query.trim().is_empty()
    }
    pub(super) fn apply_search_filter(&mut self, query: String) -> bool {
        if self.search_query == query {
            return false;
        }
        let was_filtered = self.is_filtered();
        let selected_keys = self.tree().selected_keys();
        let primary_key = self.tree().primary_key().map(str::to_owned);
        self.search_query = query;
        let now_filtered = self.is_filtered();
        if !was_filtered && now_filtered {
            self.pre_filter_state = Some(self.tree().state());
        }
        let displayed = filter_tree_nodes(&self.raw_roots, &self.search_query);
        self.tree_mut().set_roots(displayed);
        if was_filtered && !now_filtered {
            if let Some(saved) = self.pre_filter_state.take() {
                self.tree_mut().restore_state(&saved);
            }
        }
        self.tree_mut()
            .set_selected_keys(&selected_keys, primary_key.as_deref());
        self.scroll.set_scroll_offset(Vec2::ZERO);
        self.scroll.invalidate_content_layout();
        self.cancel_rename();
        self.dirty = true;
        true
    }
    pub(super) fn sync_search_from_input(&mut self) -> bool {
        if !self.has_search_bar() {
            return false;
        }
        let text = self.search_input.text().to_owned();
        self.apply_search_filter(text)
    }
    pub(super) fn tree(&self) -> &TreeView {
        self.scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<TreeView>()
            .unwrap()
    }
    pub(super) fn tree_mut(&mut self) -> &mut TreeView {
        self.scroll
            .content_mut_preserving_layout()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<TreeView>()
            .unwrap()
    }
    pub(super) fn cancel(&mut self) {
        self.suppress_pointer |= self.pressed;
        // TreeView owns the press before the drag crosses its activation threshold.
        self.release_pending |= self.drag.take().is_some_and(|drag| drag.active);
        self.target = None;
        self.last_primary_click = None;
        self.context_key = None;
        self.context_keys.clear();
        self.context_menu_context = None;
        self.context_menu.set_visible(false);
        self.cancel_rename();
        self.tree_mut().cancel_pointer_interaction();
        self.dirty = true;
    }
    pub(super) fn release_cancelled_drag(&mut self, ctx: &mut EventContext<'_>) {
        if std::mem::take(&mut self.release_pending) {
            ctx.release_pointer();
        }
    }
    pub(super) fn cancel_requested(&self, event: &UiEvent) -> bool {
        if self.shared.borrow().cancel_requested {
            return true;
        }
        #[cfg(test)]
        {
            matches!(
                event.kind,
                eui::UiEventKind::Key(eui::UiKeyEvent {
                    key: eui::UiKey::Escape,
                    ..
                })
            )
        }
        #[cfg(not(test))]
        {
            let _ = event;
            false
        }
    }
    #[allow(dead_code)]
    pub(super) fn sync(
        &mut self,
        context: Option<HierarchyContext>,
        roots: &[TreeNode],
        selected: Option<&str>,
        writable: bool,
        paste_targets: std::collections::BTreeSet<String>,
    ) {
        let keys = selected.into_iter().map(str::to_owned).collect::<Vec<_>>();
        self.sync_selection(context, roots, &keys, selected, writable, paste_targets);
    }

    pub(super) fn has_active_interaction(&self) -> bool {
        self.pressed
            || self.drag.is_some()
            || self.target.is_some()
            || self.rename_key.is_some()
            || self.context_menu.is_visible()
    }

    pub(super) fn sync_context_and_selection(
        &mut self,
        context: Option<HierarchyContext>,
        writable: bool,
        selected: &[String],
        primary: Option<&str>,
    ) {
        let same_document = self.context.is_none() && context.is_none()
            || matches!((self.context, context), (Some(a), Some(b)) if a.project == b.project && a.asset == b.asset);
        if !same_document
            || ((self.context != context || self.writable != writable)
                && self.has_active_interaction())
        {
            self.cancel();
        }
        if !same_document {
            self.copy_disabled_reasons.clear();
            self.duplicate_disabled_reasons.clear();
        }
        if !same_selection(self.tree(), selected, primary) {
            self.tree_mut().set_selected_keys(selected, primary);
            self.dirty = true;
        }
        self.context = context;
        self.writable = writable;
    }

    pub(super) fn sync_selection(
        &mut self,
        context: Option<HierarchyContext>,
        roots: &[TreeNode],
        selected: &[String],
        primary: Option<&str>,
        writable: bool,
        paste_targets: BTreeSet<String>,
    ) {
        let same_document = self.context.is_none() && context.is_none()
            || matches!((self.context,context),(Some(a),Some(b)) if a.project==b.project&&a.asset==b.asset);
        let changed = !same_document || !same_roots(&self.raw_roots, roots);
        if !same_document
            || ((self.context != context || self.writable != writable)
                && self.has_active_interaction())
        {
            self.cancel();
        }
        if self.context != context {
            self.copy_disabled_reasons.clear();
            self.duplicate_disabled_reasons.clear();
        }
        if changed {
            self.cancel();
            let mut state = self.tree().state();
            if self.kind == HierarchyKind::Ui
                && same_document
                && let Some(key) = primary
                && node_by_key(&self.raw_roots, key).is_none()
            {
                collect_ancestor_keys(roots, key, &mut state.expanded_keys);
                if let Some(saved) = &mut self.pre_filter_state {
                    collect_ancestor_keys(roots, key, &mut saved.expanded_keys);
                }
            }
            if !same_document {
                self.ids.clear();
                self.scroll.set_scroll_offset(Vec2::ZERO);
                self.search_query.clear();
                self.pre_filter_state = None;
                self.search_input.set_text_silent("");
                self.search_input.retire_edit_session(true);
            }
            let mut next_raw = roots.to_vec();
            stable_ids(&mut next_raw, &mut self.ids);
            self.raw_roots = next_raw;
            if self.is_filtered() {
                let displayed = filter_tree_nodes(&self.raw_roots, &self.search_query);
                self.tree_mut().set_roots(displayed);
            } else {
                let roots = self.raw_roots.clone();
                self.tree_mut().set_roots(roots);
                if same_document {
                    self.tree_mut().restore_state(&state);
                }
            }
            self.scroll.invalidate_content_layout();
            self.dirty = true;
        }
        if !same_selection(self.tree(), selected, primary) {
            self.tree_mut().set_selected_keys(selected, primary);
            self.dirty = true;
        }
        self.context = context;
        self.writable = writable;
        self.paste_targets = paste_targets;
    }

    pub(super) fn fragment_disabled_reasons(&self, duplicate: bool) -> &BTreeMap<String, String> {
        if duplicate {
            &self.duplicate_disabled_reasons
        } else {
            &self.copy_disabled_reasons
        }
    }

    pub(super) fn fragment_disabled_reason(
        &self,
        keys: &[String],
        duplicate: bool,
    ) -> Option<&str> {
        let reasons = self.fragment_disabled_reasons(duplicate);
        keys.iter()
            .find_map(|key| reasons.get(key))
            .map(String::as_str)
    }

    pub(super) fn rebuild_context_menu(&mut self, show_paste: bool) {
        self.context_menu.clear_items();
        self.context_menu_items.clear();
        self.control_menu_items.clear();
        if self.kind == HierarchyKind::Scene {
            for group in SceneCreateKind::GROUPS {
                let children = group
                    .kinds
                    .iter()
                    .copied()
                    .map(|kind| {
                        let mut item = MenuItem::new(kind.menu_label())
                            .with_icon_ref(eui::IconRef::from_static(kind.icon()));
                        item.enabled = self.writable;
                        self.context_menu_items
                            .insert(item.id, HierarchyCommand::CreateSceneObject(kind));
                        item
                    })
                    .collect::<Vec<_>>();
                let mut parent = MenuItem::new(group.label)
                    .with_icon_ref(eui::IconRef::from_static(group.icon))
                    .with_children(children);
                parent.enabled = self.writable;
                self.context_menu.add_item(parent);
            }
            let mut camera = MenuItem::new(SceneCreateKind::Camera.menu_label())
                .with_icon_ref(eui::IconRef::from_static(SceneCreateKind::Camera.icon()));
            camera.enabled = self.writable;
            self.context_menu_items.insert(
                camera.id,
                HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
            );
            self.context_menu.add_item(camera);
        }

        if self.kind == HierarchyKind::Ui
            && self.control_reference_target.is_some()
            && self.context_keys.len() == 1
            && let Some((value, text)) = self
                .context_key
                .as_ref()
                .and_then(|key| self.control_reference_capabilities.get(key))
                .copied()
        {
            for (label, operation, enabled) in [
                ("添加到蓝图", UiControlReferenceOperation::Reference, true),
                ("获取值", UiControlReferenceOperation::GetValue, value),
                ("获取文本", UiControlReferenceOperation::GetText, text),
            ] {
                let mut item = MenuItem::new(label);
                item.enabled = self.writable && enabled;
                let id = self.context_menu.add_item(item);
                self.control_menu_items.insert(id, operation);
            }
        }
        for (label, command) in [
            ("剪切", HierarchyCommand::Cut),
            ("复制", HierarchyCommand::Copy),
        ]
        .into_iter()
        .chain(show_paste.then_some(("粘贴", HierarchyCommand::Paste)))
        .chain([
            ("生成副本", HierarchyCommand::Duplicate),
            ("删除", HierarchyCommand::Delete),
            ("重命名", HierarchyCommand::Rename),
        ]) {
            let mut item = MenuItem::new(label);
            item.enabled = self.context.is_some()
                && !self.context_keys.is_empty()
                && (command == HierarchyCommand::Copy || self.writable);
            let reason = match command {
                HierarchyCommand::Cut | HierarchyCommand::Copy => {
                    self.fragment_disabled_reason(&self.context_keys, false)
                }
                HierarchyCommand::Duplicate => {
                    self.fragment_disabled_reason(&self.context_keys, true)
                }
                _ => None,
            };
            if let Some(reason) = reason {
                item.enabled = false;
                item.label = format!("{label}（{reason}）");
            }
            let id = self.context_menu.add_item(item);
            self.context_menu_items.insert(id, command);
        }
    }

    pub(super) fn begin_rename(&mut self, context: HierarchyContext, key: &str) -> Option<WidgetId> {
        if self.context != Some(context) || !self.writable {
            return None;
        }
        let label = node_by_key(self.tree().roots(), key)?.label.clone();
        let slot = self.tree().label_bounds_for_key(key)?;
        if slot.width() <= 0. {
            return None;
        }
        self.rename_bounds = slot;
        self.tree_mut().set_inline_edit_key(Some(key));
        self.rename_input.set_text(label);
        self.rename_input.select_all();
        self.rename_input.set_enabled(true);
        self.rename_key = Some(key.into());
        self.layout_rename_input();
        self.rename_context = Some(context);
        self.rename_focus_pending = true;
        self.context_menu.set_visible(false);
        self.dirty = true;
        Some(self.rename_input.id())
    }

    pub(super) fn rename_input_slot(&self) -> Rect {
        let offset = self.scroll.scroll_offset();
        Rect::from_min_max(
            self.rename_bounds.min - offset,
            self.rename_bounds.max - offset,
        )
    }

    pub(super) fn rename_slot_changed(&self) -> bool {
        self.rename_key.is_some() && self.rename_input.bounds() != self.rename_input_slot()
    }

    pub(super) fn layout_rename_input(&mut self) {
        let Some(key) = &self.rename_key else {
            return;
        };
        if let Some(bounds) = self.tree().label_bounds_for_key(key) {
            self.rename_bounds = bounds;
            self.rename_input.arrange_in_slot(self.rename_input_slot());
        } else {
            self.cancel_rename();
        }
    }

    pub(super) fn cancel_rename(&mut self) {
        if self.rename_key.is_some() {
            self.tree_mut().set_inline_edit_key(None);
        }
        self.rename_key = None;
        self.rename_context = None;
        self.rename_focus_pending = false;
        self.rename_input.set_enabled(false);
        self.rename_input.set_text("");
        self.rename_input.layout(self.bounds.min, Vec2::ZERO);
    }
    pub(super) fn tree_point(&self, point: Vec2) -> Vec2 {
        point + self.scroll.scroll_offset()
    }
    pub(super) fn layout_context_menu(&mut self) {
        if self.context_menu.is_visible() && !self.context_menu.fit_to_viewport(self.bounds) {
            self.context_menu.set_visible(false);
            self.context_menu_context = None;
            self.context_keys.clear();
            self.context_key = None;
        }
    }
    pub(super) fn target_at(&self, point: Vec2, source: &str) -> Option<Target> {
        if !contains(self.scroll.viewport_rect(), point) {
            return None;
        }
        let local = self.tree_point(point);
        let key = self.tree().key_at(local)?;
        // 领域控制器仍会重新校验拓扑；此处先排除明显的自身或循环放置提示。
        let source_node = node_by_key(self.tree().roots(), source)?;
        if key == source || node_by_key(&source_node.children, key).is_some() {
            return None;
        }
        let row = self.tree().row_bounds_for_key(key)?;
        let relative = (local.y - row.min.y) / row.height().max(1.);
        let placement = if relative < 0.25 {
            HierarchyPlacement::Before
        } else if relative > 0.75 {
            HierarchyPlacement::After
        } else {
            HierarchyPlacement::Inside
        };
        Some(Target {
            key: key.to_owned(),
            placement,
            bounds: Rect::from_min_max(
                row.min - self.scroll.scroll_offset(),
                row.max - self.scroll.scroll_offset(),
            ),
        })
    }

    pub(super) fn emit_selection(&self, context: HierarchyContext) {
        self.shared
            .borrow_mut()
            .actions
            .push(HierarchyAction::SelectMany {
                kind: self.kind,
                context,
                keys: self.tree().selected_keys(),
                primary: self.tree().primary_key().map(str::to_owned),
            });
    }

    pub(super) fn select_context_target(&mut self, context: HierarchyContext, key: &str) {
        if !self
            .tree()
            .selected_keys()
            .iter()
            .any(|selected| selected == key)
        {
            self.tree_mut().set_selected_keys(&[key.into()], Some(key));
            self.emit_selection(context);
            self.dirty = true;
        }
    }

    pub(super) fn pointer(&mut self, ctx: &mut EventContext<'_>, pointer: editor_input::PointerIntent) {
        let point = pointer.position;
        use editor_input::PointerPhase;
        if pointer.button != eui::PointerButton::Primary
            || ctx.target() == self.context_menu.id()
            || ctx.target() == self.rename_input.id()
            || (self.has_search_bar() && ctx.target() == self.search_input.id())
            || matches!(pointer.phase, PointerPhase::Enter | PointerPhase::Leave)
        {
            return;
        }
        if pointer.phase == PointerPhase::Begin {
            // A previous release may have been delivered outside this hierarchy.
            self.suppress_pointer = false;
            self.release_pending = false;
            if ctx.target() == self.scroll.id()
                && self.scroll.captures_pointer_before_children(point)
            {
                self.pressed = false;
                return;
            }
        } else if ctx.target() == self.id {
            self.release_cancelled_drag(ctx);
        }
        if self.suppress_pointer {
            if matches!(pointer.phase, PointerPhase::End | PointerPhase::Cancel) || !pointer.pressed
            {
                self.suppress_pointer = false;
                self.pressed = false;
            }
            ctx.stop_propagation();
            return;
        }
        match pointer.phase {
            editor_input::PointerPhase::Begin => self.pressed = true,
            editor_input::PointerPhase::End | editor_input::PointerPhase::Cancel => {
                self.pressed = false
            }
            _ => {}
        }
        match pointer.phase {
            editor_input::PointerPhase::Begin if pointer.button == eui::PointerButton::Primary => {
                let local = self.tree_point(point);
                if contains(self.scroll.viewport_rect(), point)
                    && self.tree().key_at(local).is_none()
                    && let Some(context) = self.context
                {
                    self.last_primary_click = None;
                    if !self.tree().selected_keys().is_empty() {
                        self.tree_mut().clear_selection();
                        self.emit_selection(context);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.request_focus_for(self.tree().id());
                    ctx.stop_propagation();
                    return;
                }
                if let Some(context) = self.context
                    && contains(self.scroll.viewport_rect(), point)
                    && let Some(key) = self.tree().key_at(local).map(str::to_owned)
                {
                    let plain_click = !pointer.modifiers.shift
                        && !pointer.modifiers.control
                        && !pointer.modifiers.command
                        && !pointer.modifiers.alt;
                    if plain_click && !self.tree().is_row_accessory_at(local) {
                        let now = web_time::Instant::now();
                        let is_double = self.last_primary_click.as_ref().is_some_and(
                            |(prev_key, prev_pos, prev_time)| {
                                prev_key == &key
                                    && (point - *prev_pos).length() <= 6.0
                                    && now.saturating_duration_since(*prev_time)
                                        <= std::time::Duration::from_millis(400)
                            },
                        );
                        if is_double {
                            self.last_primary_click = None;
                            self.drag = None;
                            self.tree_mut().set_selected_keys(
                                std::slice::from_ref(&key),
                                Some(&key),
                            );
                            self.emit_selection(context);
                            self.shared
                                .borrow_mut()
                                .actions
                                .push(HierarchyAction::Activate {
                                    kind: self.kind,
                                    context,
                                    key,
                                });
                            self.dirty = true;
                            ctx.request_focus_for(self.tree().id());
                            ctx.request_paint();
                            ctx.stop_propagation();
                            return;
                        }
                        self.last_primary_click = Some((key.clone(), point, now));
                    } else {
                        self.last_primary_click = None;
                    }
                    if !self.is_filtered()
                        && (self.writable || self.kind == HierarchyKind::Blueprint)
                    {
                        let reference_target = self
                            .control_reference_target
                            .filter(|_| self.control_reference_capabilities.contains_key(&key));
                        self.drag = Some(Drag {
                            context,
                            key,
                            start: point,
                            active: false,
                            reference_target,
                        });
                    }
                }
            }
            editor_input::PointerPhase::Update => {
                let Some(mut drag) = self.drag.clone() else {
                    return;
                };
                if self.context != Some(drag.context) {
                    self.cancel();
                    self.release_cancelled_drag(ctx);
                    return;
                }
                if !drag.active && (point - drag.start).length_squared() > 16. {
                    drag.active = true;
                    self.last_primary_click = None;
                    self.tree_mut().cancel_pointer_interaction();
                    ctx.capture_pointer();
                    self.select_context_target(drag.context, &drag.key);
                }
                if drag.active {
                    self.target = if self.kind == HierarchyKind::Blueprint {
                        None
                    } else {
                        self.target_at(point, &drag.key)
                    };
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                self.drag = Some(drag);
            }
            editor_input::PointerPhase::End => {
                let Some(drag) = self.drag.take() else {
                    return;
                };
                if drag.active {
                    if self.context == Some(drag.context) {
                        if self.kind == HierarchyKind::Blueprint {
                            self.shared
                                .borrow_mut()
                                .actions
                                .push(HierarchyAction::LocateCanvas {
                                    context: drag.context,
                                    key: drag.key,
                                    point,
                                });
                        } else if self.kind == HierarchyKind::Ui
                            && self.writable
                            && !contains(self.scroll.viewport_rect(), point)
                            && let Some(target) = drag
                                .reference_target
                                .filter(|target| contains(target.bounds, point))
                        {
                            self.shared.borrow_mut().actions.push(
                                HierarchyAction::UiControlReference {
                                    context: drag.context,
                                    key: drag.key,
                                    target,
                                    point: Some(point),
                                    operation: UiControlReferenceOperation::Reference,
                                },
                            );
                        } else if self.writable
                            && let Some(target) = self.target_at(point, &drag.key)
                        {
                            self.shared
                                .borrow_mut()
                                .actions
                                .push(HierarchyAction::TreeDrop {
                                    kind: self.kind,
                                    context: drag.context,
                                    source: drag.key,
                                    target: target.key,
                                    placement: target.placement,
                                    point,
                                });
                        }
                    }
                    self.tree_mut().cancel_pointer_interaction();
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                self.target = None;
                self.dirty = true;
                ctx.request_paint();
            }
            editor_input::PointerPhase::Cancel => {
                self.cancel();
                self.release_cancelled_drag(ctx);
            }
            _ => {}
        }
    }
}
