use super::super::focus::ModalFocusScope;
use super::*;

pub(super) fn commit_event_focus_request(
    root: &mut dyn Widget,
    index: &WidgetTreeIndex,
    focus: &mut FocusManager,
    window_focused: bool,
    announced_focus: &mut Option<WidgetId>,
    frame: &mut UiFrame,
    scratch: &mut FrameRoutingScratch,
) -> bool {
    let changed = scratch.event_focus_request.take().is_some_and(|requested| {
        let accepted = index
            .active_path(requested)
            .is_some_and(|path| focus.accepts_path(path));
        accepted
            && index
                .active_state(requested)
                .is_some_and(WidgetState::accepts_programmatic_focus)
            && focus.set_programmatic_focus(Some(requested))
    });
    let current_focus = focus.current();
    dispatch_focus_transition(
        root,
        index,
        *announced_focus,
        current_focus,
        focus.origin(),
        frame,
        scratch,
    );
    *announced_focus = current_focus;
    scratch.focused_widget = current_focus;
    scratch.focus_visible = window_focused && focus.is_visible();
    changed
}

pub(super) fn navigate_focus(
    index: &WidgetTreeIndex,
    current: Option<WidgetId>,
    direction: i8,
    roots: Option<&[WidgetId]>,
) -> Option<WidgetId> {
    let focusable = index.focus_order(roots);
    navigate_focus_in_order(&focusable, current, direction)
}

/// 在已构建的焦点顺序中按方向移动一步。
pub(super) fn navigate_focus_in_order(
    focusable: &[WidgetId],
    current: Option<WidgetId>,
    direction: i8,
) -> Option<WidgetId> {
    if focusable.is_empty() {
        return None;
    }

    let current_index =
        current.and_then(|id| focusable.iter().position(|candidate| *candidate == id));
    let next_index = match (direction.is_positive(), current_index) {
        (true, Some(index)) => (index + 1) % focusable.len(),
        (false, Some(0)) => focusable.len() - 1,
        (false, Some(index)) => index - 1,
        (true, None) => 0,
        (false, None) => focusable.len() - 1,
    };
    Some(focusable[next_index])
}

pub(super) fn sync_modal_focus(
    focus: &mut FocusManager,
    index: &WidgetTreeIndex,
    scopes: &[ModalFocusScope],
) -> bool {
    focus.sync_modal_scopes(scopes, |current, owner, roots| {
        index
            .active_state(current)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            && index.active_path(current).is_some_and(|path| {
                !path.contains(&owner)
                    && roots
                        .iter()
                        .any(|root| *root != owner && path.contains(root))
            })
    })
}

pub(super) fn settle_focus(focus: &mut FocusManager, index: &WidgetTreeIndex) -> bool {
    let current_is_valid = focus.current().is_none_or(|current| {
        index
            .active_state(current)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            && index
                .active_path(current)
                .is_some_and(|path| focus.accepts_path(path))
    });
    let mut changed = focus.validate_current(current_is_valid);
    if focus.current().is_none()
        && let Some(scope) = focus.active_scope()
    {
        // 从任务自身内部开始，即使更早的外部根具有更低 TabIndex/文档顺序，
        // 例如工具栏 Stop 按钮。
        let initial = navigate_focus(index, None, 1, Some(&[scope]))
            .or_else(|| navigate_focus(index, None, 1, focus.active_roots()));
        changed |= focus.set_programmatic_focus(initial);
    }
    changed
}

impl UiScene {
    /// 显式宿主切换前退役编辑和延后剪贴板租约。
    /// 须在隐藏/移除祖先前调用，使旧路径仍存在；不改逻辑焦点，也不产生用户动作。
    pub fn retire_widget_edit_session(
        &mut self,
        widget: WidgetId,
        suppress_blur_once: bool,
    ) -> bool {
        self.rebuild_widget_index();
        let Some(path) = self.widget_index.all_path(widget).map(<[_]>::to_vec) else {
            return false;
        };
        if visit_widget_mut_on_path(self.root.as_mut(), &path, |widget| {
            widget.retire_text_edit_session(suppress_blur_once);
        })
        .is_none()
        {
            return false;
        }
        if self.focus.current() == Some(widget) {
            self.focus.invalidate_lease();
        }
        self.dirty = true;
        true
    }

    /// 排队已接受的程序化焦点转移，不提交前一字段。
    /// 无效目标和空闲同目标请求不退役任何状态；较新同目标请求取消已排队转移。
    /// 普通 request_focus 仍保留正常用户失焦行为。
    pub fn request_focus_silent(&mut self, widget: WidgetId) -> bool {
        self.rebuild_widget_index();
        if !self
            .widget_index
            .active_state(widget)
            .is_some_and(WidgetState::accepts_programmatic_focus)
            || !self
                .widget_index
                .active_path(widget)
                .is_some_and(|path| self.focus.accepts_path(path))
        {
            return false;
        }
        if self.focus.current() == Some(widget) {
            // 较新的同拥有者请求取消先前排队的转移；
            // 释放其一次性抑制，让下一次真实用户失焦可以提交。
            if self.focus.take_request().is_some() {
                self.retire_widget_edit_session(widget, false);
                self.request_focus(widget);
            }
            return true;
        }
        if let Some(previous) = self.focus.current() {
            self.retire_widget_edit_session(previous, true);
        }
        self.request_focus(widget);
        true
    }
}

pub(super) fn preserves_pointer_activation_focus(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    path: &[WidgetId],
    position: Option<Vec2>,
) -> bool {
    let Some((target, parents)) = path.split_last() else {
        return false;
    };
    let policy = index
        .active_state(*target)
        .filter(|state| state.visibility.is_visible())
        .map_or(crate::ActivationFocusPolicy::Default, |state| {
            state.activation_focus_policy
        });
    policy == crate::ActivationFocusPolicy::Preserve
        || preserves_activation_focus(index, parents)
        || (policy == crate::ActivationFocusPolicy::TargetPosition
            && position.is_some_and(|position| {
                pointer_target_preserves_focus(root, path, position, Vec2::ZERO)
            }))
}

pub(super) fn preserves_activation_focus(index: &WidgetTreeIndex, path: &[WidgetId]) -> bool {
    path.iter().any(|id| {
        index.active_state(*id).is_some_and(|state| {
            state.visibility.is_visible()
                && state.activation_focus_policy == crate::ActivationFocusPolicy::Preserve
        })
    })
}

impl UiScene {
    /// 拥有键盘上下文的最高优先级交互浮层。捕获型浮层将事件流路由给自身，
    /// 焦点作用域则路由给其正常聚焦后代。宿主可在编辑器意图分发前
    /// 使用同一只读查询选择语义输入上下文。
    pub fn interaction_keyboard_owner(&self) -> Option<WidgetId> {
        if self.overlays.entries().is_empty() {
            return None;
        }
        let scopes = collect_modal_focus_scopes(self.root(), &self.widget_index, &self.overlays);
        let scope = scopes.last();
        let capturing = self.overlays.entries().iter().rev().find(|entry| {
            if entry.focus_scope
                || entry.pointer_policy == super::super::overlay::OverlayPointerPolicy::PassThrough
            {
                return false;
            }
            self.widget_index
                .active_state(entry.owner)
                .is_some_and(|state| state.enabled && state.visibility.is_visible())
                && self
                    .widget_index
                    .active_path(entry.owner)
                    .is_some_and(|path| {
                        scope.is_none_or(|scope| scope.roots.iter().any(|root| path.contains(root)))
                    })
                && self.with_widget(entry.owner, |widget| widget.captures_overlay_keyboard())
                    == Some(true)
        });
        capturing
            .map(|entry| entry.owner)
            .or_else(|| scope.map(|scope| scope.owner))
    }

    pub fn overlay_keyboard_owned(&self) -> bool {
        self.interaction_keyboard_owner().is_some()
    }

    pub(super) fn refresh_overlay_keyboard_owner(&mut self) {
        let owner = self.interaction_keyboard_owner().filter(|owner| {
            !self
                .overlays
                .entries()
                .iter()
                .any(|entry| entry.owner == *owner && entry.focus_scope)
                && self.with_widget(*owner, |widget| widget.captures_overlay_keyboard())
                    == Some(true)
        });
        if owner != self.overlay_keyboard_owner {
            self.overlay_keyboard_owner = owner;
            self.focus.invalidate_lease();
        }
    }
}

/// 为焦点路由和键盘仲裁构造共享的模态根策略。
pub(super) fn collect_modal_focus_scopes(
    root: &dyn Widget,
    index: &WidgetTreeIndex,
    overlays: &OverlayManager,
) -> Vec<ModalFocusScope> {
    if !overlays.entries().iter().any(|entry| entry.focus_scope) {
        return Vec::new();
    }
    let owners = overlays
        .focus_scopes()
        .filter(|owner| {
            index
                .active_state(*owner)
                .is_some_and(|state| state.enabled && state.visibility.is_visible())
        })
        .collect::<Vec<_>>();
    owners
        .iter()
        .copied()
        .filter_map(|owner| {
            let mut roots = vec![owner];
            visit_widget_on_path(root, index.active_path(owner)?, |widget| {
                for extra in widget.overlay_focus_roots() {
                    let allowed = index.active_path(*extra).is_some_and(|path| {
                        // 外部根既不能位于另一模态内，也不能通过共同祖先重新开放它。
                        // 当前拥有者自己的子树仍然允许，以支持嵌套模态。
                        path.contains(&owner)
                            || !owners.iter().any(|other| {
                                *other != owner
                                    && (path.contains(other)
                                        || index
                                            .active_path(*other)
                                            .is_some_and(|other_path| other_path.contains(extra)))
                            })
                    });
                    if allowed && !roots.contains(extra) {
                        roots.push(*extra);
                    }
                }
            });
            Some(ModalFocusScope { owner, roots })
        })
        .collect()
}

impl UiScene {
    pub(super) fn cancel_invalid_pointer_capture(
        &mut self,
        modifiers: UiModifiers,
        frame: &mut UiFrame,
        scratch: &mut FrameRoutingScratch,
    ) {
        if self.pointer_router.capture.as_ref().is_none_or(|path| {
            self.window_focused
                && self.focus.accepts_path(path)
                && path.last().is_some_and(|id| {
                    self.widget_index
                        .active_state(*id)
                        .is_some_and(WidgetState::accepts_pointer)
                        && self.widget_index.active_path(*id) == Some(path.as_slice())
                })
        }) {
            return;
        }
        let path = self
            .pointer_router
            .capture
            .take()
            .expect("capture was checked");
        dispatch_pointer_event_on_path(
            self.root.as_mut(),
            PointerState {
                position: self.pointer_router.last_position.unwrap_or(Vec2::ZERO),
                pressed: false,
                released: false,
            },
            self.pointer_router.capture_button,
            PointerEventKind::Cancel,
            &path,
            modifiers,
            frame,
            scratch,
        );
        scratch.pointer_capture_request = None;
    }
}
