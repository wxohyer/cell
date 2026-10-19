//! Bounded retained-widget observations and once-only guarded input receipts.
use crate::{SemanticsActionKind, WidgetId, WidgetSemantics};
use std::{cell::RefCell, rc::Rc};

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
#[derive(Clone, Debug, PartialEq)]
pub struct BoundedSemanticsSnapshot {
    pub root: WidgetId,
    pub window_focused: bool,
    pub nodes: Vec<BoundedSemanticsNode>,
    pub options: Vec<SemanticsSelectOption>,
    pub(crate) paths: Vec<Vec<usize>>,
}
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
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsSelectOption {
    pub owner: WidgetId,
    pub target: Option<WidgetId>,
    pub key: String,
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SemanticsSnapshotError {
    RootUnavailable,
    FocusScopeBlocked,
    UnsupportedWidget,
    BudgetExceeded,
    InvalidGeometry,
}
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
    /// Revokes execution, but the queued entry still occupies the runtime slot
    /// until an input update drains it or the runtime is dropped.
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
pub struct GuardedSemanticsAction {
    pub root: WidgetId,
    pub expected_snapshot: BoundedSemanticsSnapshot,
    pub limits: SemanticsLimits,
    /// Re-authorize the live host/session at actual transaction consumption.
    /// Must not re-enter the UI runtime or perform asynchronous work.
    pub validate: Box<dyn Fn(&crate::UiScene) -> Result<(), SemanticsRejection>>,
}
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

/// Shared allocation accounting. Widgets must reserve before copying strings
/// or producing virtual records; there is no fallback to unbounded semantics.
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
