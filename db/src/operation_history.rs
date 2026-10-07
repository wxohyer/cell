use std::error::Error;
use std::fmt;

use crate::ChangeSetId;

/// A domain operation that can be applied and reversed without cloning the whole document.
///
/// Implementations must leave `target` unchanged when `apply` or `revert` returns an error.
pub trait ReversibleOperation<T> {
    type Error: Error + Send + Sync + 'static;

    fn apply(&mut self, target: &mut T) -> Result<(), Self::Error>;
    fn revert(&mut self, target: &mut T) -> Result<(), Self::Error>;
    fn estimated_bytes(&self) -> usize;

    fn merge_key(&self) -> Option<&str> {
        None
    }

    fn try_merge(&mut self, _newer: &Self) -> bool
    where
        Self: Sized,
    {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryLimits {
    max_operations: usize,
    max_bytes: usize,
}

impl HistoryLimits {
    pub fn new(max_operations: usize, max_bytes: usize) -> Result<Self, HistoryLimitError> {
        if max_operations == 0 || max_bytes == 0 {
            return Err(HistoryLimitError);
        }
        Ok(Self {
            max_operations,
            max_bytes,
        })
    }

    pub const fn max_operations(self) -> usize {
        self.max_operations
    }

    pub const fn max_bytes(self) -> usize {
        self.max_bytes
    }
}

impl Default for HistoryLimits {
    fn default() -> Self {
        Self {
            max_operations: 1_000,
            max_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("history limits require at least one operation and one byte")]
pub struct HistoryLimitError;

#[derive(Debug, thiserror::Error)]
pub enum OperationHistoryError<E: Error + 'static> {
    #[error("reversible operation failed: {0}")]
    Operation(E),
    #[error("operation requires approximately {estimated} bytes; history budget is {limit}")]
    OperationTooLarge { estimated: usize, limit: usize },
}

/// Operation-based undo/redo storage with bounded memory and merge support.
#[derive(Clone)]
pub struct OperationHistory<O> {
    undo: Vec<O>,
    redo: Vec<O>,
    limits: HistoryLimits,
    undo_bytes: usize,
}

/// An operation already applied to an isolated candidate target. The history itself is
/// unchanged until `OperationHistory::commit_prepared` crosses its declared acceptance barrier.
pub struct PreparedHistoryExecution<O> {
    operation: Option<O>,
    merged: Option<O>,
    estimated_bytes: usize,
}

impl<O> PreparedHistoryExecution<O> {
    /// The operation which will become the latest history entry. Callers that need
    /// an exact per-command recovery delta must prohibit merge keys first.
    pub fn operation_for_acceptance(&self) -> &O {
        self.merged
            .as_ref()
            .or(self.operation.as_ref())
            .expect("prepared execution always retains an operation")
    }
}

impl<O> Default for OperationHistory<O> {
    fn default() -> Self {
        Self::new(HistoryLimits::default())
    }
}

impl<O> OperationHistory<O> {
    pub fn new(limits: HistoryLimits) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            limits,
            undo_bytes: 0,
        }
    }

    pub const fn limits(&self) -> HistoryLimits {
        self.limits
    }

    /// Restore caller-verified history in its original stack order and enforce
    /// the same budget without replaying author commands or allocating new IDs.
    pub fn from_entries<T>(
        undo: Vec<O>,
        redo: Vec<O>,
        limits: HistoryLimits,
    ) -> Result<Self, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        let undo_bytes = undo
            .iter()
            .map(O::estimated_bytes)
            .try_fold(0usize, usize::checked_add)
            .unwrap_or(usize::MAX);
        let redo_bytes = redo
            .iter()
            .map(O::estimated_bytes)
            .try_fold(0usize, usize::checked_add)
            .unwrap_or(usize::MAX);
        let estimated = undo_bytes.checked_add(redo_bytes).unwrap_or(usize::MAX);
        if estimated > limits.max_bytes
            || undo.len().saturating_add(redo.len()) > limits.max_operations
        {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated,
                limit: limits.max_bytes,
            });
        }
        Ok(Self {
            undo,
            redo,
            limits,
            undo_bytes,
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn estimated_undo_bytes(&self) -> usize {
        self.undo_bytes
    }

    pub fn next_undo(&self) -> Option<&O> {
        self.undo.last()
    }

    pub fn next_redo(&self) -> Option<&O> {
        self.redo.last()
    }

    /// Read-only export in stored order for diagnostics and current-format recovery.
    pub fn entries_for_backup(&self) -> (&[O], &[O]) {
        (&self.undo, &self.redo)
    }

    /// Applies an operation to an isolated candidate and records the history mutation as a
    /// plan. This avoids cloning the complete undo/redo vectors during project preparation.
    pub fn prepare_execute<T>(
        &self,
        target: &mut T,
        mut operation: O,
    ) -> Result<PreparedHistoryExecution<O>, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let estimated_bytes = operation.estimated_bytes();
        if estimated_bytes > self.limits.max_bytes {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated: estimated_bytes,
                limit: self.limits.max_bytes,
            });
        }
        operation
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;

        let merged = self.undo.last().and_then(|previous| {
            if previous.merge_key().is_none() || previous.merge_key() != operation.merge_key() {
                return None;
            }
            let mut merged = previous.clone();
            if merged.try_merge(&operation) && merged.estimated_bytes() <= self.limits.max_bytes {
                Some(merged)
            } else {
                None
            }
        });
        Ok(PreparedHistoryExecution {
            operation: merged.is_none().then_some(operation),
            merged,
            estimated_bytes,
        })
    }

    /// Installs a previously prepared history mutation. The caller must invoke this only
    /// after the candidate has crossed its declared acceptance barrier (durable publication
    /// for published commands, or atomic ProjectSession memory installation for session edits).
    pub fn commit_prepared<T>(&mut self, prepared: PreparedHistoryExecution<O>)
    where
        O: ReversibleOperation<T>,
    {
        self.redo.clear();
        if let Some(merged) = prepared.merged {
            if let Some(previous) = self.undo.last_mut() {
                self.undo_bytes = self
                    .undo_bytes
                    .saturating_sub(previous.estimated_bytes())
                    .saturating_add(merged.estimated_bytes());
                *previous = merged;
                self.trim_to_limits::<T>();
                return;
            }
        }
        if let Some(operation) = prepared.operation {
            self.undo_bytes = self.undo_bytes.saturating_add(prepared.estimated_bytes);
            self.undo.push(operation);
            self.trim_to_limits::<T>();
        }
    }

    /// Reverts the next undo operation on an isolated candidate. The history cursor is
    /// unchanged until `commit_undo` is called after persistence succeeds.
    pub fn prepare_undo<T>(&self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(mut operation) = self.undo.last().cloned() else {
            return Ok(false);
        };
        operation
            .revert(target)
            .map_err(OperationHistoryError::Operation)?;
        Ok(true)
    }

    pub fn commit_undo<T>(&mut self) -> bool
    where
        O: ReversibleOperation<T>,
    {
        let Some(operation) = self.undo.pop() else {
            return false;
        };
        self.undo_bytes = self.undo_bytes.saturating_sub(operation.estimated_bytes());
        self.redo.push(operation);
        true
    }

    /// Applies the next redo operation on an isolated candidate. The history cursor is
    /// unchanged until `commit_redo` is called after persistence succeeds.
    pub fn prepare_redo<T>(&self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(mut operation) = self.redo.last().cloned() else {
            return Ok(false);
        };
        operation
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;
        Ok(true)
    }

    pub fn commit_redo<T>(&mut self) -> bool
    where
        O: ReversibleOperation<T>,
    {
        let Some(operation) = self.redo.pop() else {
            return false;
        };
        self.undo_bytes = self.undo_bytes.saturating_add(operation.estimated_bytes());
        self.undo.push(operation);
        self.trim_to_limits::<T>();
        true
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo_bytes = 0;
    }

    pub fn execute<T>(
        &mut self,
        target: &mut T,
        mut operation: O,
    ) -> Result<(), OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let estimated = operation.estimated_bytes();
        if estimated > self.limits.max_bytes {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated,
                limit: self.limits.max_bytes,
            });
        }

        operation
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;
        self.redo.clear();

        let mut merged = false;
        if let Some(previous) = self.undo.last_mut()
            && previous.merge_key().is_some()
            && previous.merge_key() == operation.merge_key()
        {
            let original = previous.clone();
            if previous.try_merge(&operation) {
                let merged_bytes = previous.estimated_bytes();
                if merged_bytes <= self.limits.max_bytes {
                    self.undo_bytes = self
                        .undo_bytes
                        .saturating_sub(original.estimated_bytes())
                        .saturating_add(merged_bytes);
                    merged = true;
                } else {
                    *previous = original;
                }
            }
        }

        if !merged {
            self.undo_bytes = self.undo_bytes.saturating_add(estimated);
            self.undo.push(operation);
        }
        self.trim_to_limits::<T>();
        Ok(())
    }

    pub fn undo<T>(&mut self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        let Some(mut operation) = self.undo.pop() else {
            return Ok(false);
        };
        let bytes = operation.estimated_bytes();
        if let Err(error) = operation.revert(target) {
            self.undo.push(operation);
            return Err(OperationHistoryError::Operation(error));
        }
        self.undo_bytes = self.undo_bytes.saturating_sub(bytes);
        self.redo.push(operation);
        Ok(true)
    }

    pub fn redo<T>(&mut self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        let Some(mut operation) = self.redo.pop() else {
            return Ok(false);
        };
        if let Err(error) = operation.apply(target) {
            self.redo.push(operation);
            return Err(OperationHistoryError::Operation(error));
        }
        self.undo_bytes = self.undo_bytes.saturating_add(operation.estimated_bytes());
        self.undo.push(operation);
        self.trim_to_limits::<T>();
        Ok(true)
    }

    fn trim_to_limits<T>(&mut self)
    where
        O: ReversibleOperation<T>,
    {
        while self.undo.len() > self.limits.max_operations
            || self.undo_bytes > self.limits.max_bytes
        {
            let removed = self.undo.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(removed.estimated_bytes());
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChangeSet<O> {
    pub id: ChangeSetId,
    pub label: String,
    merge_key: Option<String>,
    operations: Vec<O>,
}

impl<O> ChangeSet<O> {
    pub fn new(id: ChangeSetId, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            merge_key: None,
            operations: Vec::new(),
        }
    }

    pub fn with_merge_key(mut self, merge_key: impl Into<String>) -> Self {
        self.merge_key = Some(merge_key.into());
        self
    }

    pub fn push(&mut self, operation: O) {
        self.operations.push(operation);
    }

    pub fn operations(&self) -> &[O] {
        &self.operations
    }
}

#[derive(Debug)]
pub enum ChangeSetError<E: Error + 'static> {
    Apply { error: E, rollback_error: Option<E> },
    Revert { error: E, restore_error: Option<E> },
}

impl<E: Error + 'static> fmt::Display for ChangeSetError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Apply {
                error,
                rollback_error,
            } => write!(
                formatter,
                "change set apply failed: {error}; rollback error: {rollback_error:?}"
            ),
            Self::Revert {
                error,
                restore_error,
            } => write!(
                formatter,
                "change set revert failed: {error}; restore error: {restore_error:?}"
            ),
        }
    }
}

impl<E: Error + 'static> Error for ChangeSetError<E> {}

impl<T, O> ReversibleOperation<T> for ChangeSet<O>
where
    O: ReversibleOperation<T>,
{
    type Error = ChangeSetError<O::Error>;

    fn apply(&mut self, target: &mut T) -> Result<(), Self::Error> {
        for index in 0..self.operations.len() {
            if let Err(error) = self.operations[index].apply(target) {
                let mut rollback_error = None;
                for applied in self.operations[..index].iter_mut().rev() {
                    if let Err(error) = applied.revert(target) {
                        rollback_error.get_or_insert(error);
                    }
                }
                return Err(ChangeSetError::Apply {
                    error,
                    rollback_error,
                });
            }
        }
        Ok(())
    }

    fn revert(&mut self, target: &mut T) -> Result<(), Self::Error> {
        for index in (0..self.operations.len()).rev() {
            if let Err(error) = self.operations[index].revert(target) {
                let mut restore_error = None;
                for reverted in &mut self.operations[index + 1..] {
                    if let Err(error) = reverted.apply(target) {
                        restore_error.get_or_insert(error);
                    }
                }
                return Err(ChangeSetError::Revert {
                    error,
                    restore_error,
                });
            }
        }
        Ok(())
    }

    fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.label.len()
            + self.merge_key.as_ref().map_or(0, String::len)
            + self
                .operations
                .iter()
                .map(ReversibleOperation::estimated_bytes)
                .sum::<usize>()
    }

    fn merge_key(&self) -> Option<&str> {
        self.merge_key.as_deref()
    }

    fn try_merge(&mut self, newer: &Self) -> bool {
        if self.merge_key != newer.merge_key
            || self.merge_key.is_none()
            || self.operations.len() != 1
            || newer.operations.len() != 1
        {
            return false;
        }
        self.operations[0].try_merge(&newer.operations[0])
    }
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    use super::*;

    #[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
    #[error("expected {expected}, found {actual}")]
    struct ValueError {
        expected: i32,
        actual: i32,
    }

    #[derive(Clone, Debug)]
    struct SetValue {
        before: i32,
        after: i32,
        merge_key: Option<String>,
        fail_apply: bool,
    }

    impl SetValue {
        fn new(before: i32, after: i32) -> Self {
            Self {
                before,
                after,
                merge_key: Some("value".to_owned()),
                fail_apply: false,
            }
        }
    }

    impl ReversibleOperation<i32> for SetValue {
        type Error = ValueError;

        fn apply(&mut self, target: &mut i32) -> Result<(), Self::Error> {
            if self.fail_apply || *target != self.before {
                return Err(ValueError {
                    expected: self.before,
                    actual: *target,
                });
            }
            *target = self.after;
            Ok(())
        }

        fn revert(&mut self, target: &mut i32) -> Result<(), Self::Error> {
            if *target != self.after {
                return Err(ValueError {
                    expected: self.after,
                    actual: *target,
                });
            }
            *target = self.before;
            Ok(())
        }

        fn estimated_bytes(&self) -> usize {
            std::mem::size_of::<Self>() + self.merge_key.as_ref().map_or(0, String::len)
        }

        fn merge_key(&self) -> Option<&str> {
            self.merge_key.as_deref()
        }

        fn try_merge(&mut self, newer: &Self) -> bool {
            if self.merge_key == newer.merge_key && self.after == newer.before {
                self.after = newer.after;
                true
            } else {
                false
            }
        }
    }

    #[test]
    fn consecutive_edits_merge_and_undo_without_document_snapshots() {
        let mut target = 1;
        let mut history = OperationHistory::default();

        history.execute(&mut target, SetValue::new(1, 2)).unwrap();
        history.execute(&mut target, SetValue::new(2, 3)).unwrap();
        assert_eq!(target, 3);
        assert_eq!(history.undo_len(), 1);

        assert!(history.undo(&mut target).unwrap());
        assert_eq!(target, 1);
        assert!(history.redo(&mut target).unwrap());
        assert_eq!(target, 3);
    }

    #[test]
    fn new_edit_after_undo_clears_the_redo_branch() {
        let mut target = 1;
        let mut history = OperationHistory::default();
        history.execute(&mut target, SetValue::new(1, 2)).unwrap();
        history.undo(&mut target).unwrap();
        history.execute(&mut target, SetValue::new(1, 4)).unwrap();

        assert!(!history.can_redo());
        assert_eq!(target, 4);
    }

    #[test]
    fn change_set_rolls_back_already_applied_operations_on_failure() {
        let mut ids = SequenceIdGenerator::default();
        let mut changes = ChangeSet::new(ids.generate(), "atomic edit");
        changes.push(SetValue::new(1, 2));
        let mut failing = SetValue::new(2, 3);
        failing.fail_apply = true;
        changes.push(failing);
        let mut target = 1;

        assert!(changes.apply(&mut target).is_err());
        assert_eq!(target, 1);
    }

    #[test]
    fn oversized_operation_is_rejected_before_mutating_target() {
        let limits = HistoryLimits::new(10, 1).unwrap();
        let mut history = OperationHistory::new(limits);
        let mut target = 1;

        assert!(matches!(
            history.execute(&mut target, SetValue::new(1, 2)),
            Err(OperationHistoryError::OperationTooLarge { .. })
        ));
        assert_eq!(target, 1);
    }

    #[test]
    fn prepared_execution_changes_candidate_before_history_commit() {
        let mut target = 1;
        let mut history = OperationHistory::default();
        let prepared = history
            .prepare_execute(&mut target, SetValue::new(1, 2))
            .unwrap();

        assert_eq!(target, 2);
        assert_eq!(history.undo_len(), 0);
        history.commit_prepared::<i32>(prepared);
        assert_eq!(history.undo_len(), 1);
        assert!(history.can_undo());
    }

    #[test]
    fn prepared_merge_trims_total_budget_like_immediate_execution() {
        #[derive(Clone)]
        struct SizedEdit {
            value: SetValue,
            bytes: usize,
        }
        impl ReversibleOperation<i32> for SizedEdit {
            type Error = ValueError;
            fn apply(&mut self, target: &mut i32) -> Result<(), ValueError> {
                self.value.apply(target)
            }
            fn revert(&mut self, target: &mut i32) -> Result<(), ValueError> {
                self.value.revert(target)
            }
            fn estimated_bytes(&self) -> usize {
                self.bytes
            }
            fn merge_key(&self) -> Option<&str> {
                self.value.merge_key()
            }
            fn try_merge(&mut self, newer: &Self) -> bool {
                if self.value.try_merge(&newer.value) {
                    self.bytes = newer.bytes;
                    true
                } else {
                    false
                }
            }
        }
        let limits = HistoryLimits::new(10, 100).unwrap();
        for prepared in [false, true] {
            let mut history = OperationHistory::new(limits);
            let mut target = 0;
            let mut first = SetValue::new(0, 1);
            first.merge_key = None;
            for operation in [
                SizedEdit {
                    value: first,
                    bytes: 60,
                },
                SizedEdit {
                    value: SetValue::new(1, 2),
                    bytes: 20,
                },
                SizedEdit {
                    value: SetValue::new(2, 3),
                    bytes: 60,
                },
            ] {
                if prepared {
                    let plan = history.prepare_execute(&mut target, operation).unwrap();
                    history.commit_prepared::<i32>(plan);
                } else {
                    history.execute(&mut target, operation).unwrap();
                }
            }
            assert_eq!(history.estimated_undo_bytes(), 60);
            assert_eq!(history.undo_len(), 1);
            assert!(history.undo(&mut target).unwrap());
            assert_eq!(target, 1);
        }
    }

    #[test]
    fn prepared_undo_and_redo_leave_cursor_unchanged_until_commit() {
        let mut target = 1;
        let mut history = OperationHistory::default();
        history.execute(&mut target, SetValue::new(1, 2)).unwrap();

        assert!(history.prepare_undo(&mut target).unwrap());
        assert_eq!(target, 1);
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 0);
        assert!(history.commit_undo::<i32>());
        assert_eq!(history.undo_len(), 0);
        assert_eq!(history.redo_len(), 1);

        assert!(history.prepare_redo(&mut target).unwrap());
        assert_eq!(target, 2);
        assert_eq!(history.redo_len(), 1);
        assert!(history.commit_redo::<i32>());
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 0);
    }
}
