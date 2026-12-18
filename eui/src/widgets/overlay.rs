//! 绘制、命中测试与焦点服务共享的全局浮层栈元数据。

use math::{Rect, Vec2};

use super::WidgetId;

/// 浮层种类对应的全局层级优先级；数值顺序由背景到前景。
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u32)]
pub enum OverlayLayer {
    Popup = 10,
    Window = 20,
    Transient = 30,
    Modal = 40,
    Message = 50,
    Drag = 60,
}

/// 浮层的语义类别，提供默认层级与策略分类，不持有控件本身。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayKind {
    Dropdown,
    Select,
    AutoComplete,
    ColorPicker,
    TimePicker,
    DatePicker,
    Window,
    Popover,
    Popconfirm,
    ContextMenu,
    Modal,
    Drawer,
    Message,
    CustomPopup,
    CustomWindow,
    CustomTransient,
    CustomModal,
    CustomMessage,
    DragPreview,
}

impl OverlayKind {
    /// 返回该浮层种类的全局优先层级。
    pub fn layer(self) -> OverlayLayer {
        match self {
            Self::Dropdown
            | Self::Select
            | Self::AutoComplete
            | Self::ColorPicker
            | Self::TimePicker
            | Self::DatePicker
            | Self::CustomPopup => OverlayLayer::Popup,
            Self::Window | Self::CustomWindow => OverlayLayer::Window,
            Self::Popover | Self::Popconfirm | Self::ContextMenu | Self::CustomTransient => {
                OverlayLayer::Transient
            }
            Self::Modal | Self::Drawer | Self::CustomModal => OverlayLayer::Modal,
            Self::Message | Self::CustomMessage => OverlayLayer::Message,
            Self::DragPreview => OverlayLayer::Drag,
        }
    }
}

/// 浮层对指针命中的阻断策略：穿透、仅边界内阻断或全局阻断。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayPointerPolicy {
    PassThrough,
    BlockWithin,
    BlockAll,
}

/// 浮层允许的关闭来源集合；仅声明策略，关闭动作仍由所有者落实。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OverlayDismissPolicy {
    pub outside_pointer: bool,
    pub escape: bool,
    pub modal_background: bool,
    pub timeout: bool,
}

impl OverlayDismissPolicy {
    pub const MANUAL: Self = Self {
        outside_pointer: false,
        escape: false,
        modal_background: false,
        timeout: false,
    };

    pub const POPUP: Self = Self {
        outside_pointer: true,
        escape: true,
        modal_background: false,
        timeout: false,
    };

    pub const MODAL: Self = Self {
        outside_pointer: false,
        escape: true,
        modal_background: true,
        timeout: false,
    };

    pub const TIMEOUT: Self = Self {
        outside_pointer: false,
        escape: false,
        modal_background: false,
        timeout: true,
    };

    /// 按当前策略检查指定关闭来源是否允许，不执行实际关闭。
    pub fn dismisses(self, reason: OverlayDismissReason) -> bool {
        match reason {
            OverlayDismissReason::OutsidePointer => self.outside_pointer,
            OverlayDismissReason::Escape => self.escape,
            OverlayDismissReason::ModalBackground => self.modal_background,
            OverlayDismissReason::Timeout => self.timeout,
        }
    }
}

/// Overlay Manager 选定的关闭原因，供所有者执行对应清理。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayDismissReason {
    OutsidePointer,
    Escape,
    ModalBackground,
    Timeout,
}

/// 场景登记的浮层快照，保存所有者、最终边界、策略与层叠路径；不拥有控件内容。
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayEntry {
    pub owner: WidgetId,
    pub kind: OverlayKind,
    pub bounds: Rect,
    /// 经过场景平移与祖先裁剪后的可选行内触发区域。
    pub trigger_bounds: Option<Rect>,
    pub pointer_policy: OverlayPointerPolicy,
    pub dismiss_policy: OverlayDismissPolicy,
    pub focus_scope: bool,
    pub portal: bool,
    pub creates_stacking_context: bool,
    /// 按字典序比较的层叠上下文路径，顺序由后向前。
    pub stacking_path: Vec<u32>,
}

/// 控件发布的浮层描述，由 Scene 补充平移、裁剪、所有者和层叠顺序后入栈。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayDescriptor {
    pub kind: OverlayKind,
    pub bounds: Rect,
    pub pointer_policy: OverlayPointerPolicy,
    pub dismiss_policy: OverlayDismissPolicy,
    pub focus_scope: bool,
    pub portal: bool,
    pub creates_stacking_context: bool,
}

impl OverlayDescriptor {
    /// 构造普通 Popup 默认描述，保留给定种类和边界。
    pub fn popup(kind: OverlayKind, bounds: Rect) -> Self {
        Self {
            kind,
            bounds,
            pointer_policy: OverlayPointerPolicy::BlockAll,
            dismiss_policy: OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        }
    }
}

impl OverlayEntry {
    /// 模态或焦点作用域隔离下层输入，不能因自身拒绝关闭而跳过它。
    fn blocks_dismissal_below(&self) -> bool {
        self.focus_scope
            || matches!(
                self.kind,
                OverlayKind::Modal | OverlayKind::Drawer | OverlayKind::CustomModal
            )
    }

    pub(crate) fn trigger_contains(&self, position: Vec2) -> bool {
        self.trigger_bounds.is_some_and(|bounds| {
            bounds.max.x > bounds.min.x
                && bounds.max.y > bounds.min.y
                && rect_contains(bounds, position)
        })
    }

    /// 根据当前指针策略和浮层边界判断是否阻断，不执行输入路由。
    pub fn blocks_pointer(&self, position: Vec2) -> bool {
        match self.pointer_policy {
            OverlayPointerPolicy::PassThrough => false,
            OverlayPointerPolicy::BlockWithin => rect_contains(self.bounds, position),
            OverlayPointerPolicy::BlockAll => true,
        }
    }
}

/// 维护本次场景收集的浮层栈，统一提供绘制排序、指针阻断与关闭候选查询；不直接修改控件。
#[derive(Clone, Debug, Default)]
pub struct OverlayManager {
    entries: Vec<OverlayEntry>,
    next_order: u32,
}

impl OverlayManager {
    /// 清空本次登记快照并复位顺序计数，不直接关闭实际控件。
    pub fn clear(&mut self) {
        self.entries.clear();
        self.next_order = 0;
    }

    /// 返回当前登记顺序的浮层快照；调用 finish 后才保证层叠排序。
    pub fn entries(&self) -> &[OverlayEntry] {
        &self.entries
    }

    #[allow(clippy::too_many_arguments)]
    /// 按种类补充默认 Portal／层叠上下文属性并登记，返回可供后代继续登记的层叠路径。
    pub fn register(
        &mut self,
        owner: WidgetId,
        kind: OverlayKind,
        bounds: Rect,
        context: &[u32],
        pointer_policy: OverlayPointerPolicy,
        dismiss_policy: OverlayDismissPolicy,
        focus_scope: bool,
    ) -> Vec<u32> {
        self.register_descriptor(
            owner,
            OverlayDescriptor {
                kind,
                bounds,
                pointer_policy,
                dismiss_policy,
                focus_scope,
                portal: matches!(
                    kind,
                    OverlayKind::Window
                        | OverlayKind::Popover
                        | OverlayKind::Popconfirm
                        | OverlayKind::ContextMenu
                        | OverlayKind::Modal
                        | OverlayKind::Drawer
                ),
                creates_stacking_context: matches!(
                    kind,
                    OverlayKind::Window | OverlayKind::Modal | OverlayKind::Drawer
                ),
            },
            context,
        )
    }

    /// 登记控件描述但不附带行内触发区，返回生成的层叠路径。
    pub fn register_descriptor(
        &mut self,
        owner: WidgetId,
        descriptor: OverlayDescriptor,
        context: &[u32],
    ) -> Vec<u32> {
        self.register_descriptor_with_trigger(owner, descriptor, context, None)
    }

    /// 登记最终边界和可选触发区；消息／拖动浮层从全局层级起算，其余继承传入上下文。
    pub(crate) fn register_descriptor_with_trigger(
        &mut self,
        owner: WidgetId,
        descriptor: OverlayDescriptor,
        context: &[u32],
        trigger_bounds: Option<Rect>,
    ) -> Vec<u32> {
        let mut stacking_path = if matches!(
            descriptor.kind.layer(),
            OverlayLayer::Message | OverlayLayer::Drag
        ) {
            Vec::new()
        } else {
            context.to_vec()
        };
        stacking_path.push(descriptor.kind.layer() as u32);
        stacking_path.push(self.next_order);
        self.next_order = self.next_order.saturating_add(1);
        self.entries.push(OverlayEntry {
            owner,
            kind: descriptor.kind,
            bounds: descriptor.bounds,
            trigger_bounds,
            pointer_policy: descriptor.pointer_policy,
            dismiss_policy: descriptor.dismiss_policy,
            focus_scope: descriptor.focus_scope,
            portal: descriptor.portal,
            creates_stacking_context: descriptor.creates_stacking_context,
            stacking_path: stacking_path.clone(),
        });
        stacking_path
    }

    /// 按层叠路径排序已登记快照，建立后续绘制和逆序命中使用的顺序。
    pub fn finish(&mut self) {
        self.entries
            .sort_by(|left, right| left.stacking_path.cmp(&right.stacking_path));
    }

    /// 逆序返回会阻断指定位置的最顶层浮层；不执行关闭或事件分发。
    pub fn topmost_blocking(&self, position: Vec2) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.blocks_pointer(position))
    }

    /// 逆序查找指定种类且边界包含位置的浮层，不考虑其他种类的阻断。
    pub fn topmost_kind_at(&self, kind: OverlayKind, position: Vec2) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.kind == kind && rect_contains(entry.bounds, position))
    }

    /// 按当前栈顺序迭代声明模态焦点作用域的所有者 ID。
    pub fn focus_scopes(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.entries
            .iter()
            .filter(|entry| entry.focus_scope)
            .map(|entry| entry.owner)
    }

    /// 返回当前作用域允许由 Escape 关闭的最顶层浮层，不越过模态屏障。
    pub fn topmost_escape_dismissible(&self) -> Option<&OverlayEntry> {
        self.topmost_dismissible(OverlayDismissReason::Escape)
    }

    /// 仅当指针位于浮层外时，返回允许外部点击关闭的最顶层浮层。
    /// 点击嵌套浮层或最顶层浮层内部不会关闭下层父浮层。
    pub fn topmost_outside_pointer_dismissible(&self, position: Vec2) -> Option<&OverlayEntry> {
        for entry in self.entries.iter().rev() {
            if entry.dismiss_policy.outside_pointer {
                return (!rect_contains(entry.bounds, position)
                    && !entry.trigger_contains(position))
                .then_some(entry);
            }
            // 不能跳过实际接收本次指针的上层表面，关闭它背后的父层。
            // PassThrough 以及指针范围之外的 BlockWithin 仍沿原路径穿过。
            if entry.blocks_dismissal_below() || entry.blocks_pointer(position) {
                return None;
            }
        }
        None
    }

    fn topmost_dismissible(&self, reason: OverlayDismissReason) -> Option<&OverlayEntry> {
        let mut passthrough_fallback = None;
        for entry in self.entries.iter().rev() {
            if entry.dismiss_policy.dismisses(reason) {
                if reason == OverlayDismissReason::Escape
                    && entry.pointer_policy == OverlayPointerPolicy::PassThrough
                {
                    if passthrough_fallback.is_none() {
                        passthrough_fallback = Some(entry);
                    }
                } else {
                    return Some(entry);
                }
            }
            if entry.blocks_dismissal_below() {
                return passthrough_fallback;
            }
        }
        passthrough_fallback
    }

    /// 在执行前重新核对同一关闭来源与作用域；迟到的候选不能越过新屏障。
    pub(crate) fn allows_dismissal(
        &self,
        owner: WidgetId,
        reason: OverlayDismissReason,
        pointer: Option<Vec2>,
    ) -> bool {
        let candidate = match reason {
            OverlayDismissReason::OutsidePointer => {
                pointer.and_then(|position| self.topmost_outside_pointer_dismissible(position))
            }
            _ => self.topmost_dismissible(reason),
        };
        candidate.is_some_and(|entry| entry.owner == owner)
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn nested_popup_stays_above_its_window_but_below_later_window() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
        let mut overlays = OverlayManager::default();
        let first_window = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Window,
            bounds,
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        let popup = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Dropdown,
            bounds,
            &first_window,
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        let later_window = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Window,
            bounds,
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.finish();

        assert!(first_window < popup);
        assert!(popup < later_window);
        assert_eq!(overlays.entries()[1].kind, OverlayKind::Dropdown);
        assert_eq!(overlays.entries()[2].kind, OverlayKind::Window);
    }

    #[test]
    fn nested_popup_inside_click_does_not_dismiss_its_parent() {
        let parent_bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.0));
        let child_bounds = Rect::from_min_max(Vec2::splat(40.0), Vec2::splat(120.0));
        let mut overlays = OverlayManager::default();
        let context = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Popover,
            parent_bounds,
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::Popconfirm,
            child_bounds,
            &context,
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        overlays.finish();

        assert!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::splat(80.0))
                .is_none()
        );
        assert_eq!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::splat(180.0))
                .map(|entry| entry.kind),
            Some(OverlayKind::Popconfirm)
        );
    }

    #[test]
    fn descriptor_registration_without_trigger_keeps_outside_dismissal() {
        let mut overlays = OverlayManager::default();
        let owner = Uuid::new_v4();
        overlays.register_descriptor(
            owner,
            OverlayDescriptor::popup(
                OverlayKind::CustomPopup,
                Rect::from_min_max(Vec2::new(20.0, 60.0), Vec2::new(120.0, 160.0)),
            ),
            &[],
        );
        assert_eq!(overlays.entries()[0].trigger_bounds, None);
        assert_eq!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::new(30.0, 30.0))
                .map(|e| e.owner),
            Some(owner)
        );
    }

    #[test]
    fn trigger_exception_is_precise_and_keeps_block_all_and_topmost_order() {
        let mut overlays = OverlayManager::default();
        let parent = Uuid::new_v4();
        let child = Uuid::new_v4();
        let popup = Rect::from_min_max(Vec2::new(20.0, 60.0), Vec2::new(120.0, 160.0));
        let trigger = Rect::from_min_max(Vec2::new(20.0, 10.0), Vec2::new(120.0, 40.0));
        let context = overlays.register_descriptor(
            parent,
            OverlayDescriptor::popup(OverlayKind::CustomPopup, popup),
            &[],
        );
        overlays.register_descriptor_with_trigger(
            child,
            OverlayDescriptor::popup(OverlayKind::CustomPopup, popup),
            &context,
            Some(trigger),
        );
        overlays.finish();
        for point in [Vec2::new(30.0, 20.0), Vec2::new(30.0, 80.0)] {
            assert!(
                overlays
                    .topmost_outside_pointer_dismissible(point)
                    .is_none()
            );
            assert_eq!(
                overlays.topmost_blocking(point).map(|e| e.owner),
                Some(child)
            );
        }
        // 输入框与面板之间的间隙仍属于外部，不用包围矩形合并两者。
        for point in [Vec2::new(30.0, 50.0), Vec2::new(200.0, 200.0)] {
            assert_eq!(
                overlays
                    .topmost_outside_pointer_dismissible(point)
                    .map(|e| e.owner),
                Some(child)
            );
            assert_eq!(
                overlays.topmost_blocking(point).map(|e| e.owner),
                Some(child)
            );
        }
    }

    #[test]
    fn fully_clipped_trigger_never_exempts_a_boundary_point() {
        let mut overlays = OverlayManager::default();
        overlays.register_descriptor_with_trigger(
            Uuid::new_v4(),
            OverlayDescriptor::popup(
                OverlayKind::CustomPopup,
                Rect::from_min_max(Vec2::splat(40.0), Vec2::splat(80.0)),
            ),
            &[],
            Some(Rect::from_min_max(Vec2::ZERO, Vec2::new(20.0, 0.0))),
        );
        assert!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::new(10.0, 0.0))
                .is_some()
        );
    }

    #[test]
    fn drag_preview_is_always_above_message_and_modal_layers() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
        let mut overlays = OverlayManager::default();
        let modal = overlays.register(
            Uuid::new_v4(),
            OverlayKind::CustomModal,
            bounds,
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::CustomMessage,
            bounds,
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::DragPreview,
            bounds,
            &modal,
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.finish();
        assert_eq!(
            overlays.entries().last().map(|entry| entry.kind),
            Some(OverlayKind::DragPreview)
        );
    }

    #[test]
    fn manual_popup_pointer_barrier_keeps_parent_open_but_respects_pass_through() {
        for policy in [
            OverlayPointerPolicy::BlockWithin,
            OverlayPointerPolicy::BlockAll,
            OverlayPointerPolicy::PassThrough,
        ] {
            let parent = Uuid::new_v4();
            let child = Uuid::new_v4();
            let mut manager = OverlayManager::default();
            let context = manager.register(
                parent,
                OverlayKind::Select,
                Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.)),
                &[],
                OverlayPointerPolicy::BlockAll,
                OverlayDismissPolicy::POPUP,
                false,
            );
            manager.register(
                child,
                OverlayKind::CustomPopup,
                Rect::from_min_max(Vec2::splat(60.), Vec2::splat(100.)),
                &context,
                policy,
                OverlayDismissPolicy::MANUAL,
                false,
            );
            manager.finish();
            let inside_child = Vec2::splat(80.);
            let expected_inside = (policy == OverlayPointerPolicy::PassThrough).then_some(parent);
            assert_eq!(
                manager
                    .topmost_outside_pointer_dismissible(inside_child)
                    .map(|entry| entry.owner),
                expected_inside,
                "{policy:?}"
            );
            assert_eq!(
                manager.allows_dismissal(
                    parent,
                    OverlayDismissReason::OutsidePointer,
                    Some(inside_child)
                ),
                expected_inside.is_some(),
                "{policy:?}"
            );
            let outside_both = Vec2::splat(200.);
            let expected_outside = (policy != OverlayPointerPolicy::BlockAll).then_some(parent);
            assert_eq!(
                manager
                    .topmost_outside_pointer_dismissible(outside_both)
                    .map(|entry| entry.owner),
                expected_outside,
                "{policy:?}"
            );
        }
    }

    #[test]
    fn new_dismissible_popup_retires_the_old_parent_candidate_for_each_input_source() {
        let parent = Uuid::new_v4();
        let child = Uuid::new_v4();
        let mut manager = OverlayManager::default();
        let context = manager.register(
            parent,
            OverlayKind::Select,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(40.)),
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        manager.finish();
        assert!(manager.allows_dismissal(parent, OverlayDismissReason::Escape, None));
        manager.register(
            child,
            OverlayKind::CustomPopup,
            Rect::from_min_max(Vec2::splat(60.), Vec2::splat(100.)),
            &context,
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        manager.finish();
        assert!(!manager.allows_dismissal(parent, OverlayDismissReason::Escape, None));
        assert!(manager.allows_dismissal(child, OverlayDismissReason::Escape, None));
        assert!(!manager.allows_dismissal(
            parent,
            OverlayDismissReason::OutsidePointer,
            Some(Vec2::splat(200.))
        ));
        assert!(manager.allows_dismissal(
            child,
            OverlayDismissReason::OutsidePointer,
            Some(Vec2::splat(200.))
        ));
        assert!(!manager.allows_dismissal(
            parent,
            OverlayDismissReason::OutsidePointer,
            Some(Vec2::splat(80.))
        ));
    }

    #[test]
    fn escape_prioritizes_interactive_overlay_over_passthrough_transient_tooltip() {
        let dropdown = Uuid::new_v4();
        let tooltip = Uuid::new_v4();
        let mut manager = OverlayManager::default();
        manager.register(
            dropdown,
            OverlayKind::Dropdown,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.)),
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::POPUP,
            false,
        );
        manager.register(
            tooltip,
            OverlayKind::CustomTransient,
            Rect::from_min_max(Vec2::splat(10.), Vec2::splat(80.)),
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy {
                escape: true,
                ..OverlayDismissPolicy::MANUAL
            },
            false,
        );
        manager.finish();

        // Tooltip 渲染在更高层（Transient > Popup），但 Escape 必须先关闭交互式 Dropdown。
        assert_eq!(
            manager
                .topmost_escape_dismissible()
                .map(|entry| entry.owner),
            Some(dropdown)
        );
        assert!(manager.allows_dismissal(dropdown, OverlayDismissReason::Escape, None));
        assert!(!manager.allows_dismissal(tooltip, OverlayDismissReason::Escape, None));

        // 仅剩 Tooltip 时，Escape 仍可关闭它。
        let mut tooltip_only = OverlayManager::default();
        tooltip_only.register(
            tooltip,
            OverlayKind::CustomTransient,
            Rect::from_min_max(Vec2::splat(10.), Vec2::splat(80.)),
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy {
                escape: true,
                ..OverlayDismissPolicy::MANUAL
            },
            false,
        );
        tooltip_only.finish();
        assert_eq!(
            tooltip_only
                .topmost_escape_dismissible()
                .map(|entry| entry.owner),
            Some(tooltip)
        );
    }

    #[test]
    fn escape_passthrough_inside_non_escape_modal_does_not_cross_modal_barrier() {
        let dropdown = Uuid::new_v4();
        let modal = Uuid::new_v4();
        let tooltip = Uuid::new_v4();
        let mut manager = OverlayManager::default();
        manager.register(
            dropdown,
            OverlayKind::Dropdown,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.)),
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::POPUP,
            false,
        );
        let modal_context = manager.register(
            modal,
            OverlayKind::Modal,
            Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.)),
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::MANUAL,
            true,
        );
        manager.register(
            tooltip,
            OverlayKind::CustomTransient,
            Rect::from_min_max(Vec2::splat(20.), Vec2::splat(60.)),
            &modal_context,
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy {
                escape: true,
                ..OverlayDismissPolicy::MANUAL
            },
            false,
        );
        manager.finish();

        // Modal 禁止 Escape，不得穿透到下层 Dropdown；但 Modal 内的 Tooltip 仍可被 Escape 关闭。
        assert_eq!(
            manager
                .topmost_escape_dismissible()
                .map(|entry| entry.owner),
            Some(tooltip)
        );
    }
}
