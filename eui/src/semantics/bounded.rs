//! 有界的保留控件观察，以及受保护输入恰好消费一次的回执。
use crate::{SemanticsActionKind, WidgetId, WidgetSemantics};
use std::{cell::RefCell, rc::Rc};

/// 受保护语义动作在消费事务时执行的同步实时授权校验。
pub(crate) type SemanticsValidator = dyn Fn(&crate::UiScene) -> Result<(), SemanticsRejection>;

/// 单次有界观察和受保护分发共享的节点、深度、选项、字符串与扫描预算。
/// 公开边界只允许默认上限以内的请求，拒绝无界回退。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticsLimits {
    pub nodes: usize,
    pub depth: usize,
    pub options: usize,
    pub string_bytes: usize,
    pub total_string_bytes: usize,
    pub scanned_children: usize,
}
impl Default for SemanticsLimits {
    fn default() -> Self {
        Self {
            nodes: 256,
            depth: 32,
            options: 64,
            string_bytes: 4096,
            total_string_bytes: 32768,
            scanned_children: 1024,
        }
    }
}
impl SemanticsLimits {
    pub(crate) fn validate(self) -> Result<(), SemanticsSnapshotError> {
        let max = Self::default();
        if self.nodes > max.nodes
            || self.depth > max.depth
            || self.options > max.options
            || self.string_bytes > max.string_bytes
            || self.total_string_bytes > max.total_string_bytes
            || self.scanned_children > max.scanned_children
        {
            Err(SemanticsSnapshotError::BudgetExceeded)
        } else {
            Ok(())
        }
    }
}
/// 显式保留根的一次完整有界观察，拥有节点、选项与索引路径；不代表作者状态或任意像素可交互。
#[derive(Clone, Debug, PartialEq)]
pub struct BoundedSemanticsSnapshot {
    pub root: WidgetId,
    pub window_focused: bool,
    pub nodes: Vec<BoundedSemanticsNode>,
    pub options: Vec<SemanticsSelectOption>,
    pub(crate) paths: Vec<Vec<usize>>,
}
/// 有界快照中的单节点，保存窗口逻辑空间边界/裁剪及同次读取的交互语义。
#[derive(Clone, Debug, PartialEq)]
pub struct BoundedSemanticsNode {
    pub id: WidgetId,
    pub owner: WidgetId,
    pub parent: Option<WidgetId>,
    pub bounds: math::Rect,
    pub clip: Option<math::Rect>,
    pub enabled: bool,
    pub focused: bool,
    pub semantics: WidgetSemantics,
}
/// 选择控件的稳定 key 选项投影，可关联真实目标或由拥有者处理虚拟项。
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsSelectOption {
    pub owner: WidgetId,
    pub target: Option<WidgetId>,
    pub key: String,
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
}
/// 有界观察无法完整、可靠建立快照时的拒绝原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticsSnapshotError {
    RootUnavailable,
    FocusScopeBlocked,
    UnsupportedWidget,
    BudgetExceeded,
    InvalidGeometry,
}
/// 受保护输入从授权、快照校验到实际路由的拒绝原因。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticsRejection {
    InputConflict,
    GuardExpired,
    GuardChanged,
    PermissionDenied,
    SnapshotChanged,
    TargetUnavailable,
    Disabled,
    UnsupportedAction,
    FocusScopeBlocked,
    BudgetExceeded,
    Unhandled,
}
/// 输入项的单次分发状态；Dispatched 仅证明路由消费，不证明业务或作者提交成功。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SemanticsDispatchStatus {
    Pending,
    Dispatched {
        target: WidgetId,
        owner: WidgetId,
        action: SemanticsActionKind,
    },
    Rejected(SemanticsRejection),
}
/// 共享的单次分发回执句柄；只允许 Pending 终结一次，取消不立即移除运行时排队项。
#[derive(Clone, Debug)]
pub struct SemanticsDispatchTicket(Rc<RefCell<SemanticsDispatchStatus>>);
impl SemanticsDispatchTicket {
    pub(crate) fn new() -> Self {
        Self(Rc::new(RefCell::new(SemanticsDispatchStatus::Pending)))
    }
    pub fn status(&self) -> SemanticsDispatchStatus {
        self.0.borrow().clone()
    }
    pub(crate) fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
    /// 撤销执行资格，但排队项仍占用运行时槽位，
    /// 直到输入更新将其排空或运行时被释放。
    pub fn cancel(&self) {
        self.finish(SemanticsDispatchStatus::Rejected(
            SemanticsRejection::GuardExpired,
        ));
    }
    pub(crate) fn finish(&self, state: SemanticsDispatchStatus) {
        let mut current = self.0.borrow_mut();
        if matches!(*current, SemanticsDispatchStatus::Pending) {
            crate::input_diagnostics::emit(
                "semantics_receipt",
                format_args!("status={state:?} claim=dispatch_not_business_result"),
            );
            *current = state;
        }
    }
}
/// 受保护动作拥有的预期快照、预算与同步实时校验器。
/// Scene 实际消费时重新授权并比较快照，不能把排队时状态视为执行许可。
pub struct GuardedSemanticsAction {
    pub root: WidgetId,
    pub expected_snapshot: BoundedSemanticsSnapshot,
    pub limits: SemanticsLimits,
    /// 实际消费事务时重新验证实时宿主/会话授权。
    /// 不得重入 UI 运行时，也不得执行异步工作。
    pub validate: Box<SemanticsValidator>,
}
/// 动作尚未进入运行时事务流时的排队拒绝原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticsQueueError {
    Busy,
    InvalidPosition,
    UnsupportedAction,
    BudgetExceeded,
}

macro_rules! diagnostic_error {
    ($($kind:ty),+ $(,)?) => { $(
        impl std::fmt::Display for $kind {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{self:?}") }
        }
        impl std::error::Error for $kind {}
    )+ };
}
diagnostic_error!(
    SemanticsSnapshotError,
    SemanticsRejection,
    SemanticsQueueError
);

/// 共享分配计数。控件复制字符串或生成虚拟记录前必须预留预算；
/// 不允许回退到无界语义遍历。
pub struct SemanticsBudget {
    pub(crate) limits: SemanticsLimits,
    pub(crate) nodes: usize,
    pub(crate) options: usize,
    pub(crate) strings: usize,
    pub(crate) children: usize,
}
impl SemanticsBudget {
    pub(crate) fn unlimited() -> Self {
        Self::new(SemanticsLimits {
            nodes: usize::MAX,
            depth: usize::MAX,
            options: usize::MAX,
            string_bytes: usize::MAX,
            total_string_bytes: usize::MAX,
            scanned_children: usize::MAX,
        })
    }
    pub(crate) fn new(limits: SemanticsLimits) -> Self {
        Self {
            limits,
            nodes: 0,
            options: 0,
            strings: 0,
            children: 0,
        }
    }
    pub fn copy_text(&mut self, text: &str) -> Result<String, SemanticsSnapshotError> {
        if text.len() > self.limits.string_bytes {
            return Err(SemanticsSnapshotError::BudgetExceeded);
        }
        Self::reserve(
            &mut self.strings,
            text.len(),
            self.limits.total_string_bytes,
        )?;
        Ok(text.to_owned())
    }
    /// Copy a composed accessible name only after admitting the complete UTF-8 string.
    pub(crate) fn copy_name(
        &mut self,
        caption: &str,
        component: &str,
    ) -> Result<String, SemanticsSnapshotError> {
        if caption.is_empty() {
            return self.copy_text(component);
        }
        if component.is_empty() {
            return self.copy_text(caption);
        }
        let len = caption
            .len()
            .checked_add(1)
            .and_then(|n| n.checked_add(component.len()))
            .filter(|&n| n <= self.limits.string_bytes)
            .ok_or(SemanticsSnapshotError::BudgetExceeded)?;
        Self::reserve(&mut self.strings, len, self.limits.total_string_bytes)?;
        Ok(format!("{caption} {component}"))
    }
    /// Prefer the live field label; retain each control's original fallback when unbound.
    pub fn field_name(
        &mut self,
        label: Option<&super::FieldLabel>,
        fallback: Option<&str>,
    ) -> Result<Option<String>, SemanticsSnapshotError> {
        if let Some(label) = label
            && let Some(name) = label.name(self)?
        {
            return Ok(Some(name));
        }
        self.copy_optional_text(fallback)
    }
    pub fn copy_optional_text(
        &mut self,
        text: Option<&str>,
    ) -> Result<Option<String>, SemanticsSnapshotError> {
        text.map(|text| self.copy_text(text)).transpose()
    }
    pub(crate) fn reserve(
        used: &mut usize,
        count: usize,
        limit: usize,
    ) -> Result<(), SemanticsSnapshotError> {
        *used = used
            .checked_add(count)
            .filter(|n| *n <= limit)
            .ok_or(SemanticsSnapshotError::BudgetExceeded)?;
        Ok(())
    }
    pub(crate) fn node(&mut self) -> Result<(), SemanticsSnapshotError> {
        Self::reserve(&mut self.nodes, 1, self.limits.nodes)
    }
    pub fn option(&mut self) -> Result<(), SemanticsSnapshotError> {
        Self::reserve(&mut self.options, 1, self.limits.options)
    }
}
