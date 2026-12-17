use super::WidgetId;

/// 记录当前键盘焦点变化的来源。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FocusOrigin {
    #[default]
    Programmatic,
    Pointer,
    Keyboard,
    Restore,
}

/// 描述一个可见模态所有者允许聚焦的根节点集合。
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ModalFocusScope {
    pub owner: WidgetId,
    pub roots: Vec<WidgetId>,
}

/// 保留嵌套作用域的所有者、有效根节点及离开作用域后的焦点恢复目标。
#[derive(Clone, Debug, Eq, PartialEq)]
struct FocusScope {
    owner: WidgetId,
    roots: Vec<WidgetId>,
    restore: Option<WidgetId>,
}

/// 管理全局焦点、待处理导航请求、焦点可见性及嵌套模态作用域。
#[derive(Debug, Default)]
pub struct FocusManager {
    current: Option<WidgetId>,
    generation: u64,
    visible: bool,
    origin: FocusOrigin,
    pending_traversal: i8,
    pending_request: Option<WidgetId>,
    scopes: Vec<FocusScope>,
}

impl FocusManager {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// 递增焦点代际，使旧编辑或延迟输入观察租约失效。
    pub(crate) fn invalidate_lease(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn current(&self) -> Option<WidgetId> {
        self.current
    }

    /// 返回控件当前可见状态。
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn origin(&self) -> FocusOrigin {
        self.origin
    }

    pub fn active_scope(&self) -> Option<WidgetId> {
        self.scopes.last().map(|scope| scope.owner)
    }

    pub(crate) fn active_roots(&self) -> Option<&[WidgetId]> {
        self.scopes.last().map(|scope| scope.roots.as_slice())
    }

    /// 累积一次向后焦点遍历请求，使用饱和加法避免溢出。
    pub fn request_next(&mut self) {
        self.pending_traversal = self.pending_traversal.saturating_add(1);
    }

    /// 累积一次向前焦点遍历请求，使用饱和减法避免溢出。
    pub fn request_previous(&mut self) {
        self.pending_traversal = self.pending_traversal.saturating_sub(1);
    }

    /// 记录待消费的程序化焦点目标，实际有效性由场景路由校验。
    pub fn request(&mut self, widget: WidgetId) {
        self.pending_request = Some(widget);
    }

    pub(crate) fn has_pending_request(&self) -> bool {
        self.pending_request.is_some() || self.pending_traversal != 0
    }

    pub(crate) fn take_traversal(&mut self) -> i8 {
        std::mem::take(&mut self.pending_traversal)
    }

    pub(crate) fn take_request(&mut self) -> Option<WidgetId> {
        self.pending_request.take()
    }

    pub(crate) fn set_pointer_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, false, FocusOrigin::Pointer)
    }

    pub(crate) fn set_keyboard_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, widget.is_some(), FocusOrigin::Keyboard)
    }

    pub(crate) fn set_programmatic_focus(&mut self, widget: Option<WidgetId>) -> bool {
        self.set(widget, false, FocusOrigin::Programmatic)
    }

    pub(crate) fn clear(&mut self) -> bool {
        self.set(None, false, FocusOrigin::Programmatic)
    }

    pub(crate) fn accepts_path(&self, path: &[WidgetId]) -> bool {
        self.active_roots()
            .is_none_or(|roots| roots.iter().any(|root| path.contains(root)))
    }

    /// 按可见模态链同步焦点作用域栈。
    pub(crate) fn sync_modal_scopes(
        &mut self,
        scopes: &[ModalFocusScope],
        is_valid_external_focus: impl Fn(WidgetId, WidgetId, &[WidgetId]) -> bool,
    ) -> bool {
        let common = self
            .scopes
            .iter()
            .map(|scope| scope.owner)
            .zip(scopes.iter().map(|scope| scope.owner))
            .take_while(|(current, next)| current == next)
            .count();
        let mut changed = false;

        while self.scopes.len() > common {
            let scope = self.scopes.pop().expect("scope length checked");
            // 多根任务结束时，焦点可能位于持续存在的外部界面，
            // 例如只读 Console。此时保留真实焦点及其剪贴板／IME 租约；
            // 普通单根 Modal 的焦点恢复，
            // 以及焦点仍在消失任务内部的情况，继续使用原有规则。
            let keep_external = scope.roots.len() > 1
                && self.current.is_some_and(|current| {
                    is_valid_external_focus(current, scope.owner, &scope.roots)
                });
            if !keep_external {
                changed |= self.set(scope.restore, false, FocusOrigin::Restore);
            }
        }

        for (current, next) in self.scopes.iter_mut().zip(scopes).take(common) {
            current.roots.clone_from(&next.roots);
        }
        for scope in scopes.iter().skip(common) {
            self.scopes.push(FocusScope {
                owner: scope.owner,
                roots: scope.roots.clone(),
                restore: self.current,
            });
            changed |= self.set(None, false, FocusOrigin::Programmatic);
        }
        changed
    }

    /// 当前焦点失效时清除焦点，否则保留；返回是否发生变化。
    pub(crate) fn validate_current(&mut self, valid: bool) -> bool {
        if self.current.is_none() || valid {
            false
        } else {
            self.clear()
        }
    }

    fn set(&mut self, widget: Option<WidgetId>, visible: bool, origin: FocusOrigin) -> bool {
        if self.current == widget && self.visible == visible && self.origin == origin {
            return false;
        }
        if self.current != widget {
            self.invalidate_lease();
        }
        self.current = widget;
        self.visible = visible && widget.is_some();
        self.origin = origin;
        true
    }
}
