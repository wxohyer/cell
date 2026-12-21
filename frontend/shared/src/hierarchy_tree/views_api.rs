//! 层级树视图集合（HierarchyViews）的公开注册、选区同步、动作处理与重命名协调方法。

use super::*;

impl HierarchyViews {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn has_pending_control_reference_actions(&self) -> bool {
        self.shared
            .borrow()
            .actions
            .iter()
            .any(|action| matches!(action, HierarchyAction::UiControlReference { .. }))
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("SceneHierarchyTree", HierarchyKind::Scene),
            ("UiHierarchyTree", HierarchyKind::Ui),
            ("BlueprintHierarchyTree", HierarchyKind::Blueprint),
        ] {
            let shared = self.shared.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(Hierarchy::new(kind, shared.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn tree_id(&self, kind: HierarchyKind) -> Option<WidgetId> {
        self.shared
            .borrow()
            .views
            .iter()
            .find(|(k, _, _, _)| *k == kind)
            .map(|(_, _, tree, _)| *tree)
    }
    /// 仅投影作者能力；目标 Command 仍校验同一完整身份。
    pub fn set_control_reference_target(
        &self,
        scene: &mut eui::UiScene,
        source: Option<HierarchyContext>,
        target: Option<HierarchyReferenceTarget>,
        capabilities: BTreeMap<String, (bool, bool)>,
    ) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(kind, ..)| *kind == HierarchyKind::Ui)
            .map(|(_, id, ..)| *id)
            .collect();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>() else {
                    return;
                };
                let target = (view.context == source && view.writable)
                    .then_some(target)
                    .flatten();
                let capabilities = if target.is_some() {
                    capabilities.clone()
                } else {
                    BTreeMap::new()
                };
                if view.control_reference_target != target
                    || view.control_reference_capabilities != capabilities
                {
                    view.cancel();
                    view.control_reference_target = target;
                    view.control_reference_capabilities = capabilities;
                    view.dirty = true;
                }
            });
        }
    }
    /// 外壳为精确文档提供的只读编辑能力提示。
    /// 此信息仅影响菜单，Project Command 仍逐次校验实际执行。
    pub fn set_duplicate_disabled_reasons(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: Option<HierarchyContext>,
        reasons: BTreeMap<String, String>,
    ) {
        self.set_fragment_disabled_reasons(scene, kind, context, reasons, true);
    }

    /// 剪切与复制都需要生成剪贴板片段，独立于生成副本和写权限。
    pub fn set_copy_disabled_reasons(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: Option<HierarchyContext>,
        reasons: BTreeMap<String, String>,
    ) {
        self.set_fragment_disabled_reasons(scene, kind, context, reasons, false);
    }

    /// 查询与右键菜单一致的首个选区限制。duplicate 为真时查询生成副本，
    /// 否则查询剪切和复制。没有投影原因不代表已获得操作权限。
    pub fn fragment_disabled_reason(
        &self,
        scene: &eui::UiScene,
        kind: HierarchyKind,
        context: HierarchyContext,
        keys: &[String],
        duplicate: bool,
    ) -> Option<String> {
        self.shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, ..)| *candidate == kind)
            .find_map(|(_, id, ..)| {
                scene
                    .with_widget(*id, |widget| {
                        let view = widget.as_any().downcast_ref::<Hierarchy>()?;
                        if view.context != Some(context) {
                            return None;
                        }
                        view.fragment_disabled_reason(keys, duplicate)
                            .map(str::to_owned)
                    })
                    .flatten()
            })
    }

    fn set_fragment_disabled_reasons(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: Option<HierarchyContext>,
        reasons: BTreeMap<String, String>,
        duplicate: bool,
    ) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(k, _, _, _)| *k == kind)
            .map(|(_, id, _, _)| *id)
            .collect();
        for id in ids {
            let changed = scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Hierarchy>()
                        .is_some_and(|view| {
                            view.context == context
                                && view.fragment_disabled_reasons(duplicate) != &reasons
                        })
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>()
                    && view.context == context
                    && view.fragment_disabled_reasons(duplicate) != &reasons
                {
                    let slot = if duplicate {
                        &mut view.duplicate_disabled_reasons
                    } else {
                        &mut view.copy_disabled_reasons
                    };
                    slot.clone_from(&reasons);
                    if view.context_menu.is_visible() {
                        view.rebuild_context_menu(
                            view.paste_targets
                                .contains(view.context_key.as_deref().unwrap_or_default()),
                        );
                    }
                    view.dirty = true;
                }
            });
        }
    }
    /// 只有作者树是层级快捷键目标；重命名输入框与上下文菜单保留各自的键盘处理。
    pub fn focused_kind(&self, focused: Option<WidgetId>) -> Option<HierarchyKind> {
        let focused = focused?;
        self.shared
            .borrow()
            .views
            .iter()
            .find(|(_, root, tree, _)| *root == focused || *tree == focused)
            .map(|(kind, _, _, _)| *kind)
    }
        pub fn widget(&self, kind: HierarchyKind) -> eui::WidgetRef {
        Box::new(Hierarchy::new(kind, self.shared.clone()))
    }
        pub fn sync(
        &self,
        scene: &mut eui::UiScene,
        frame: HierarchyFrame,
        selected_key: Option<&str>,
    ) {
        let keys = selected_key
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.sync_selection(scene, frame, &keys, selected_key);
    }

    pub fn sync_selection(
        &self,
        scene: &mut eui::UiScene,
        frame: HierarchyFrame,
        selected_keys: &[String],
        primary: Option<&str>,
    ) {
        let HierarchyFrame {
            kind,
            context,
            roots,
            writable,
            paste_targets,
        } = frame;
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(k, _, _, _)| *k == kind)
            .map(|(_, id, _, _)| *id)
            .collect();
        for id in ids {
            let changed = scene
                .with_widget(id, |w| {
                    w.as_any().downcast_ref::<Hierarchy>().is_some_and(|v| {
                        v.context != context
                            || v.writable != writable
                            || v.paste_targets != paste_targets
                            || !same_roots(&v.raw_roots, &roots)
                            || !same_selection(v.tree(), selected_keys, primary)
                    })
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(view) = w.as_any_mut().downcast_mut::<Hierarchy>() {
                    view.sync_selection(
                        context,
                        &roots,
                        selected_keys,
                        primary,
                        writable,
                        paste_targets.clone(),
                    );
                }
            });
        }
    }

    /// 同步视图选择，不改变拓扑、滚动或展开状态，
    /// 也不为调用方自身的意图重复发出应用动作。
    pub fn set_selection(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        keys: &[String],
        primary: Option<&str>,
    ) {
        let roots = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root)
            .collect::<Vec<_>>();
        for root in roots {
            scene.with_widget_mut_preserving_structure(root, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>()
                    && !same_selection(view.tree(), keys, primary)
                {
                    view.tree_mut().set_selected_keys(keys, primary);
                    view.dirty = true;
                }
            });
        }
    }

    /// 树拓扑未变化时原地刷新上下文、可写状态与选区，避免无意义重建和标脏重绘。
    pub fn sync_context_and_selection(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: Option<HierarchyContext>,
        writable: bool,
        keys: &[String],
        primary: Option<&str>,
    ) {
        let roots = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root)
            .collect::<Vec<_>>();
        for root in roots {
            let needs_update = scene
                .with_widget(root, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Hierarchy>()
                        .is_some_and(|view| {
                            view.context != context
                                || view.writable != writable
                                || !same_selection(view.tree(), keys, primary)
                        })
                })
                .unwrap_or(false);
            if !needs_update {
                continue;
            }
            scene.with_widget_mut_preserving_structure(root, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>() {
                    view.sync_context_and_selection(context, writable, keys, primary);
                }
            });
        }
    }

        pub fn clear_selection(&self, scene: &mut eui::UiScene, kind: HierarchyKind) {
        self.set_selection(scene, kind, &[], None);
    }
    pub fn handle_action(&self, action: &UiAction, scene: &eui::UiScene) -> bool {
        if !matches!(
            action.kind,
            UiActionKind::SelectionChanged
                | UiActionKind::Activated
                | UiActionKind::Dismissed
                | UiActionKind::Submitted
                | UiActionKind::ValueChanged
                | UiActionKind::Custom
        ) {
            return false;
        }
        if matches!(action.kind, UiActionKind::ValueChanged | UiActionKind::Submitted) {
            let is_search = self.shared.borrow().views.iter().any(|(_, root, _, _)| {
                scene
                    .with_widget(*root, |w| {
                        w.as_any()
                            .downcast_ref::<Hierarchy>()
                            .is_some_and(|v| v.has_search_bar() && v.search_input.id() == action.source)
                    })
                    .unwrap_or(false)
            });
            if is_search {
                return true;
            }
        }
        if action.kind == UiActionKind::ValueChanged {
            return false;
        }
        if action.kind == UiActionKind::Submitted {
            let rename = self
                .shared
                .borrow()
                .views
                .iter()
                .find_map(|(kind, root, _, _)| {
                    scene
                        .with_widget(*root, |w| {
                            let view = w.as_any().downcast_ref::<Hierarchy>()?;
                            (view.rename_input.id() == action.source)
                                .then(|| {
                                    Some((*kind, view.rename_context?, view.rename_key.clone()?))
                                })
                                .flatten()
                        })
                        .flatten()
                });
            let Some((kind, context, key)) = rename else {
                return false;
            };
            let UiActionValue::Text(name) = &action.value else {
                return true;
            };
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::Rename {
                    kind,
                    context,
                    key,
                    name: name.trim().into(),
                });
            return true;
        }
        let item = self
            .shared
            .borrow()
            .views
            .iter()
            .find(|(_, _, tree, menu)| *tree == action.source || *menu == action.source)
            .copied();
        let Some((kind, root, tree, menu)) = item else {
            return false;
        };
        if action.source == menu {
            let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::StableId(id)),
                ..
            } = &action.value
            else {
                return true;
            };
            let reference = scene
                .with_widget(root, |w| {
                    let view = w.as_any().downcast_ref::<Hierarchy>()?;
                    let context = view.context_menu_context?;
                    let key = view.context_key.clone()?;
                    let operation = *view.control_menu_items.get(id)?;
                    if !menu_item_enabled(view.context_menu.items(), *id) {
                        return None;
                    }
                    (view.context == Some(context)).then_some((
                        context,
                        key,
                        view.control_reference_target?,
                        operation,
                    ))
                })
                .flatten();
            if let Some((context, key, target, operation)) = reference {
                self.shared
                    .borrow_mut()
                    .actions
                    .push(HierarchyAction::UiControlReference {
                        context,
                        key,
                        target,
                        point: None,
                        operation,
                    });
                return true;
            }
            let Some(menu_context) = scene
                .with_widget(root, |w| {
                    let view = w.as_any().downcast_ref::<Hierarchy>()?;
                    let key = view.context_key.clone()?;
                    let context = view.context_menu_context?;
                    let command = *view.context_menu_items.get(id)?;
                    if !menu_item_enabled(view.context_menu.items(), *id) {
                        return None;
                    }
                    (view.context == Some(context)).then_some((
                        context,
                        key,
                        view.context_keys.clone(),
                        command,
                    ))
                })
                .flatten()
            else {
                return true;
            };
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::ContextCommand {
                    kind,
                    context: menu_context.0,
                    key: menu_context.1,
                    keys: menu_context.2,
                    command: menu_context.3,
                });
            return true;
        }
        if action.source != tree {
            return true;
        }
        if action.kind == UiActionKind::Custom {
            let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return true;
            };
            if let Some(Some(context)) = scene.with_widget(root, |w| {
                w.as_any().downcast_ref::<Hierarchy>().and_then(|v| {
                    v.context.filter(|context| {
                        v.writable
                            && v.event_context.is_none_or(|input| input == *context)
                            && node_by_key(&v.raw_roots, key).is_some()
                    })
                })
            }) {
                self.shared
                    .borrow_mut()
                    .actions
                    .push(HierarchyAction::ToggleVisibility {
                        kind,
                        context,
                        key: key.clone(),
                    });
            }
            return true;
        }
        let (keys, primary) = match &action.value {
            UiActionValue::SelectionSet { keys, primary } => {
                let Some(keys) = keys
                    .iter()
                    .map(|key| match key {
                        eui::UiSelectionKey::Text(key) => Some(key.clone()),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return false;
                };
                let primary = match primary {
                    Some(eui::UiSelectionKey::Text(key)) => Some(key.clone()),
                    None => None,
                    _ => return false,
                };
                (keys, primary)
            }
            UiActionValue::Selection { key, .. } => {
                let primary = match key {
                    Some(eui::UiSelectionKey::Text(key)) => Some(key.clone()),
                    None => None,
                    _ => return false,
                };
                // 激活不能收缩已有多选集合；兼容或辅助功能入口的
                // SelectionChanged 动作仍表示单次替换选择。
                let keys = if action.kind == UiActionKind::Activated {
                    scene
                        .with_widget(tree, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<TreeView>()
                                .map(TreeView::selected_keys)
                        })
                        .flatten()
                        .unwrap_or_else(|| primary.iter().cloned().collect())
                } else {
                    primary.iter().cloned().collect()
                };
                (keys, primary)
            }
            _ => return false,
        };
        if let Some(Some(context)) = scene.with_widget(root, |w| {
            w.as_any().downcast_ref::<Hierarchy>().and_then(|v| {
                v.context.filter(|context| {
                    v.event_context.is_none_or(|input| input == *context)
                        && keys
                            .iter()
                            .all(|key| node_by_key(v.tree().roots(), key).is_some())
                        && primary.as_ref().is_none_or(|key| keys.contains(key))
                })
            })
        }) {
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::SelectMany {
                    kind,
                    context,
                    keys,
                    primary,
                });
        }
        true
    }
    pub fn take_actions(&self) -> Vec<HierarchyAction> {
        std::mem::take(&mut self.shared.borrow_mut().actions)
    }
    pub fn set_cancel_requested(&self, requested: bool) {
        self.shared.borrow_mut().cancel_requested = requested;
    }
    pub fn cancel(&self, scene: &mut eui::UiScene) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .map(|(_, id, _, _)| *id)
            .collect();
        self.shared.borrow_mut().actions.clear();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(v) = w.as_any_mut().downcast_mut::<Hierarchy>() {
                    v.cancel();
                }
            });
        }
    }

    pub fn begin_rename(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: HierarchyContext,
        key: &str,
    ) -> bool {
        let root = self
            .shared
            .borrow()
            .views
            .iter()
            .find(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root);
        let Some(root) = root else {
            return false;
        };
        let input = scene
            .with_widget_mut_preserving_structure(root, |widget| {
                let view = widget.as_any_mut().downcast_mut::<Hierarchy>()?;
                view.begin_rename(context, key)
            })
            .flatten();
        if let Some(input) = input {
            scene.request_focus(input);
            true
        } else {
            false
        }
    }

    pub fn finish_rename(&self, scene: &mut eui::UiScene, kind: HierarchyKind) {
        let roots: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root)
            .collect();
        for root in roots {
            scene.with_widget_mut_preserving_structure(root, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>() {
                    view.cancel_rename();
                    view.dirty = true;
                }
            });
        }
    }
}
