use std::error::Error;
use std::fmt;
use std::sync::Arc;

#[path = "operation_history/persistent_sequence.rs"]
mod persistent_sequence;
use persistent_sequence::{Entry, Sequence};
pub use persistent_sequence::{
    HistoryIter, HistoryNodeLease, HistoryNodeParts, HistoryNodeView, HistoryTree,
    HistoryTreeError, WeakHistoryEntry, WeakHistoryNode,
};

use crate::ChangeSetId;

/// A domain operation that can be applied and reversed without cloning the whole document.
///
/// Implementations must leave `target` unchanged when `apply` or `revert` returns an error.
/// History replay uses a clone as scratch: `Clone` must isolate any operation state
/// which affects apply/revert/merge/charge. Shared immutable/COW payloads and
/// nonsemantic diagnostic counters are permitted; shared semantic mutation is not.
/// `estimated_bytes` is a stable conservative approximate budget charge throughout
/// one frozen operation's apply/revert lifetime, not heap/RSS or logical-closure
/// accounting. A successful merge creates a new operation with a fresh charge.
/// Dynamic post-apply estimates are outside this history contract.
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

/// Operation-based undo/redo with immutable shared roots. Clone/capture is O(1)
/// independent of history length; mutations copy O(log H) structural paths per
/// changed endpoint. Final-root destruction can release retired payloads.
pub struct OperationHistory<O> {
    root: Arc<HistoryState<O>>,
}
struct HistoryState<O> {
    undo: Sequence<O>,
    redo: Sequence<O>,
    limits: HistoryLimits,
}
impl<O> Clone for OperationHistory<O> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
        }
    }
}
impl<O> fmt::Debug for OperationHistory<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationHistory")
            .field("undo_len", &self.undo_len())
            .field("redo_len", &self.redo_len())
            .field("limits", &self.limits())
            .finish_non_exhaustive()
    }
}

/// Already-applied isolated candidate and a fully constructed next history root.
/// The source root is an identity, including empty histories (no None/None ABA).
/// Owning access to the actual immutable entry, independent of stack nodes.
pub struct HistoryEntryLease<O>(Arc<Entry<O>>);
impl<O> Clone for HistoryEntryLease<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<O> HistoryEntryLease<O> {
    pub fn operation(&self) -> &O {
        &self.0.operation
    }
}

pub struct PreparedHistoryExecution<O> {
    source: Arc<HistoryState<O>>,
    next: Arc<HistoryState<O>>,
    entry: Arc<Entry<O>>,
}
impl<O> PreparedHistoryExecution<O> {
    pub fn entry_lease(&self) -> HistoryEntryLease<O> {
        HistoryEntryLease(self.entry.clone())
    }

    /// Owning O(1) candidate root for pre-acceptance projection. Committing still
    /// requires the original source root to match.
    pub fn candidate_history(&self) -> OperationHistory<O> {
        OperationHistory {
            root: self.next.clone(),
        }
    }
    /// Additional verified closure accounting may trim an oldest undo prefix
    /// BEFORE acceptance. Keep this plan's original source and accepted EntryArc;
    /// never trim the new entry itself or discard a redo branch implicitly.
    pub fn trim_oldest_undo_for_admission(&mut self) -> bool {
        if self.next.undo.count() <= 1 || self.next.redo.count() != 0 {
            return false;
        }
        let Some((undo, _)) = self.next.undo.pop_front() else {
            return false;
        };
        self.next = Arc::new(HistoryState {
            undo,
            redo: self.next.redo.clone(),
            limits: self.next.limits,
        });
        true
    }
    /// The exact accepted operation; prohibit merging for per-command recovery.
    pub fn operation_for_acceptance(&self) -> &O {
        &self.entry.operation
    }
}

/// Borrowed O(1) view in legacy stored order (oldest to newest). This is not a
/// slice or a hidden materialization cache. Index/get cost O(log H); traversal
/// is explicit and linear. `to_vec` is an explicit legacy export boundary.
pub struct HistoryEntries<'a, O> {
    sequence: &'a Sequence<O>,
}
impl<O> Copy for HistoryEntries<'_, O> {}
impl<O> Clone for HistoryEntries<'_, O> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<'a, O> HistoryEntries<'a, O> {
    pub fn len(&self) -> usize {
        usize::try_from(self.sequence.count()).unwrap_or(usize::MAX)
    }
    pub fn is_empty(&self) -> bool {
        self.sequence.is_empty()
    }
    pub fn get(&self, index: usize) -> Option<&'a O> {
        self.sequence.get(index)
    }
    pub fn first(&self) -> Option<&'a O> {
        self.get(0)
    }
    pub fn last(&self) -> Option<&'a O> {
        self.len().checked_sub(1).and_then(|index| self.get(index))
    }
    pub fn iter(&self) -> HistoryIter<'a, O> {
        self.sequence.iter()
    }
    pub fn to_vec(&self) -> Vec<O>
    where
        O: Clone,
    {
        self.iter().cloned().collect()
    }
}
impl<O> std::ops::Index<usize> for HistoryEntries<'_, O> {
    type Output = O;
    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("history index out of bounds")
    }
}
impl<'a, O> IntoIterator for HistoryEntries<'a, O> {
    type Item = &'a O;
    type IntoIter = HistoryIter<'a, O>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, O> IntoIterator for &HistoryEntries<'a, O> {
    type Item = &'a O;
    type IntoIter = HistoryIter<'a, O>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<O> Default for OperationHistory<O> {
    fn default() -> Self {
        Self::new(HistoryLimits::default())
    }
}
impl<O> OperationHistory<O> {
    /// Install already validated exact tree shapes without replay or trimming.
    /// Semantic/source validation remains the importing owner's responsibility.
    pub fn from_trees<T>(
        undo: Option<HistoryTree<O>>,
        redo: Option<HistoryTree<O>>,
        limits: HistoryLimits,
    ) -> Result<Self, HistoryTreeError>
    where
        O: ReversibleOperation<T>,
    {
        let undo = Sequence::from_tree(undo);
        let redo = Sequence::from_tree(redo);
        let count = undo
            .count()
            .checked_add(redo.count())
            .ok_or(HistoryTreeError("count overflow"))?;
        let charge = undo
            .charge()
            .checked_add(redo.charge())
            .ok_or(HistoryTreeError("charge overflow"))?;
        if count > limits.max_operations() as u128 || charge > limits.max_bytes() as u128 {
            return Err(HistoryTreeError("combined root budget"));
        }
        Ok(Self {
            root: Arc::new(HistoryState { undo, redo, limits }),
        })
    }

    pub fn root_views(
        &self,
    ) -> (
        Option<HistoryNodeView<'_, O>>,
        Option<HistoryNodeView<'_, O>>,
    ) {
        (self.root.undo.root_view(), self.root.redo.root_view())
    }

    pub fn new(limits: HistoryLimits) -> Self {
        Self {
            root: Arc::new(HistoryState {
                undo: Sequence::default(),
                redo: Sequence::default(),
                limits,
            }),
        }
    }
    pub fn limits(&self) -> HistoryLimits {
        self.root.limits
    }
    /// Caller-verified legacy import. This is an explicit O(H) materialization
    /// boundary; operation payloads move into immutable leaves without cloning.
    pub fn from_entries<T>(
        undo: Vec<O>,
        redo: Vec<O>,
        limits: HistoryLimits,
    ) -> Result<Self, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        let freeze = |entries: Vec<O>| {
            Sequence::from_entries(
                entries
                    .into_iter()
                    .map(|operation| {
                        let charge = operation.estimated_bytes();
                        Arc::new(Entry { operation, charge })
                    })
                    .collect(),
            )
        };
        let undo = freeze(undo);
        let redo = freeze(redo);
        let charge = undo.charge().saturating_add(redo.charge());
        if charge > limits.max_bytes as u128
            || undo.count().saturating_add(redo.count()) > limits.max_operations as u128
        {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated: usize::try_from(charge).unwrap_or(usize::MAX),
                limit: limits.max_bytes,
            });
        }
        Ok(Self {
            root: Arc::new(HistoryState { undo, redo, limits }),
        })
    }
    pub fn can_undo(&self) -> bool {
        !self.root.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.root.redo.is_empty()
    }
    pub fn undo_len(&self) -> usize {
        usize::try_from(self.root.undo.count()).unwrap_or(usize::MAX)
    }
    pub fn redo_len(&self) -> usize {
        usize::try_from(self.root.redo.count()).unwrap_or(usize::MAX)
    }
    pub fn estimated_undo_bytes(&self) -> usize {
        usize::try_from(self.root.undo.charge()).unwrap_or(usize::MAX)
    }
    pub fn next_undo(&self) -> Option<&O> {
        self.root.undo.last().map(|entry| &entry.operation)
    }
    pub fn next_redo(&self) -> Option<&O> {
        self.root.redo.last().map(|entry| &entry.operation)
    }
    pub fn iter_undo(&self) -> HistoryIter<'_, O> {
        self.root.undo.iter()
    }
    pub fn iter_redo(&self) -> HistoryIter<'_, O> {
        self.root.redo.iter()
    }
    /// Captures borrowed views only. Legacy persistence must explicitly traverse
    /// these views; accepting an edit must instead clone the owning history root.
    pub fn entries_for_backup(&self) -> (HistoryEntries<'_, O>, HistoryEntries<'_, O>) {
        (
            HistoryEntries {
                sequence: &self.root.undo,
            },
            HistoryEntries {
                sequence: &self.root.redo,
            },
        )
    }
    /// O(1) identity of the complete source, including empty-history ABA.
    pub fn shares_root_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.root, &other.root)
    }
    /// O(1) source proof. Check BEFORE the candidate's acceptance barrier and
    /// retain exclusive access from this check through commit. A valid plan must
    /// never replace a history changed since preparation. This is root identity,
    /// not another Project author revision or persistent EntryId.
    pub fn matches_prepared(&self, prepared: &PreparedHistoryExecution<O>) -> bool {
        Arc::ptr_eq(&self.root, &prepared.source)
    }
    fn trim(undo: &mut Sequence<O>, limits: HistoryLimits) {
        while undo.count() > limits.max_operations as u128
            || undo.charge() > limits.max_bytes as u128
        {
            let Some((remaining, _)) = undo.pop_front() else {
                break;
            };
            *undo = remaining;
        }
    }
    pub fn next_undo_entry(&self) -> Option<HistoryEntryLease<O>> {
        self.root.undo.last_arc().map(HistoryEntryLease)
    }
    pub fn next_redo_entry(&self) -> Option<HistoryEntryLease<O>> {
        self.root.redo.last_arc().map(HistoryEntryLease)
    }
    /// Records an effect already applied to an isolated, validated candidate.
    /// This performs no target mutation/reducer call and no merge. The semantic
    /// owner must bind its candidate/source before committing the returned plan.
    pub fn prepare_record<T>(
        &self,
        operation: O,
    ) -> Result<PreparedHistoryExecution<O>, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        let charge = operation.estimated_bytes();
        self.prepare_record_entry::<T>(Arc::new(Entry { operation, charge }))
    }
    /// Reuses the original entry allocation for an already accepted suffix.
    pub fn prepare_record_existing<T>(
        &self,
        entry: &HistoryEntryLease<O>,
    ) -> Result<PreparedHistoryExecution<O>, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        self.prepare_record_entry::<T>(entry.0.clone())
    }
    fn prepare_record_entry<T>(
        &self,
        entry: Arc<Entry<O>>,
    ) -> Result<PreparedHistoryExecution<O>, OperationHistoryError<O::Error>>
    where
        O: ReversibleOperation<T>,
    {
        if entry.charge > self.root.limits.max_bytes {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated: entry.charge,
                limit: self.root.limits.max_bytes,
            });
        }
        let mut undo = self.root.undo.push_back(entry.clone());
        Self::trim(&mut undo, self.root.limits);
        Ok(PreparedHistoryExecution {
            source: self.root.clone(),
            next: Arc::new(HistoryState {
                undo,
                redo: Sequence::default(),
                limits: self.root.limits,
            }),
            entry,
        })
    }
    pub fn prepare_execute<T>(
        &self,
        target: &mut T,
        mut operation: O,
    ) -> Result<PreparedHistoryExecution<O>, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let charge = operation.estimated_bytes();
        if charge > self.root.limits.max_bytes {
            return Err(OperationHistoryError::OperationTooLarge {
                estimated: charge,
                limit: self.root.limits.max_bytes,
            });
        }
        operation
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;
        let mut replace = false;
        let mut accepted_charge = charge;
        if let Some(previous) = self.root.undo.last()
            && previous.operation.merge_key().is_some()
            && previous.operation.merge_key() == operation.merge_key()
        {
            let mut scratch = previous.operation.clone();
            if scratch.try_merge(&operation) {
                let merged_charge = scratch.estimated_bytes();
                if merged_charge <= self.root.limits.max_bytes {
                    operation = scratch;
                    accepted_charge = merged_charge;
                    replace = true;
                }
            }
            // False/rejected merges discard scratch, even if a bad merger wrote it.
        }
        let entry = Arc::new(Entry {
            operation,
            charge: accepted_charge,
        });
        let mut undo = if replace {
            self.root
                .undo
                .pop_back()
                .map_or_else(Sequence::default, |(rest, _)| rest)
        } else {
            self.root.undo.clone()
        };
        undo = undo.push_back(entry.clone());
        Self::trim(&mut undo, self.root.limits);
        let next = Arc::new(HistoryState {
            undo,
            redo: Sequence::default(),
            limits: self.root.limits,
        });
        Ok(PreparedHistoryExecution {
            source: self.root.clone(),
            next,
            entry,
        })
    }
    /// Infallible installation for a VALID source-bound plan. Callers must check
    /// `matches_prepared` before acceptance and hold exclusive history access
    /// until here. No new validation/arithmetic failure occurs after acceptance.
    /// Project's durable path holds &mut Session; deferred review/save paths also
    /// check their existing state-epoch/edit-cursor CAS before accepting a plan.
    pub fn commit_prepared<T>(&mut self, prepared: PreparedHistoryExecution<O>)
    where
        O: ReversibleOperation<T>,
    {
        self.root = prepared.next;
    }
    /// Scratch replay only; commit moves the original immutable leaf, preserving
    /// existing prepared Project semantics. Errors discard operation scratch.
    pub fn prepare_undo<T>(&self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(entry) = self.root.undo.last() else {
            return Ok(false);
        };
        let mut scratch = entry.operation.clone();
        scratch
            .revert(target)
            .map_err(OperationHistoryError::Operation)?;
        Ok(true)
    }
    pub fn commit_undo<T>(&mut self) -> bool
    where
        O: ReversibleOperation<T>,
    {
        let Some((undo, entry)) = self.root.undo.pop_back() else {
            return false;
        };
        let redo = self.root.redo.push_back(entry);
        self.root = Arc::new(HistoryState {
            undo,
            redo,
            limits: self.root.limits,
        });
        true
    }
    pub fn prepare_redo<T>(&self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(entry) = self.root.redo.last() else {
            return Ok(false);
        };
        let mut scratch = entry.operation.clone();
        scratch
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;
        Ok(true)
    }
    pub fn commit_redo<T>(&mut self) -> bool
    where
        O: ReversibleOperation<T>,
    {
        let Some((redo, entry)) = self.root.redo.pop_back() else {
            return false;
        };
        let mut undo = self.root.undo.push_back(entry);
        Self::trim(&mut undo, self.root.limits);
        self.root = Arc::new(HistoryState {
            undo,
            redo,
            limits: self.root.limits,
        });
        true
    }
    pub fn clear(&mut self) {
        *self = Self::new(self.root.limits);
    }
    pub fn execute<T>(
        &mut self,
        target: &mut T,
        operation: O,
    ) -> Result<(), OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let prepared = self.prepare_execute(target, operation)?;
        // Exclusive &mut self is held throughout; no callback can change history.
        self.commit_prepared::<T>(prepared);
        Ok(())
    }
    pub fn undo<T>(&mut self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(entry) = self.root.undo.last() else {
            return Ok(false);
        };
        let mut scratch = entry.operation.clone();
        scratch
            .revert(target)
            .map_err(OperationHistoryError::Operation)?;
        let charge = entry.charge;
        let Some((undo, _)) = self.root.undo.pop_back() else {
            return Ok(false);
        };
        let redo = self.root.redo.push_back(Arc::new(Entry {
            operation: scratch,
            charge,
        }));
        self.root = Arc::new(HistoryState {
            undo,
            redo,
            limits: self.root.limits,
        });
        Ok(true)
    }
    pub fn redo<T>(&mut self, target: &mut T) -> Result<bool, OperationHistoryError<O::Error>>
    where
        O: Clone + ReversibleOperation<T>,
    {
        let Some(entry) = self.root.redo.last() else {
            return Ok(false);
        };
        let mut scratch = entry.operation.clone();
        scratch
            .apply(target)
            .map_err(OperationHistoryError::Operation)?;
        let charge = entry.charge;
        let Some((redo, _)) = self.root.redo.pop_back() else {
            return Ok(false);
        };
        let mut undo = self.root.undo.push_back(Arc::new(Entry {
            operation: scratch,
            charge,
        }));
        Self::trim(&mut undo, self.root.limits);
        self.root = Arc::new(HistoryState {
            undo,
            redo,
            limits: self.root.limits,
        });
        Ok(true)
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

    /// 单操作历史无需为空 Vec 的第一次 push 保留额外槽位。
    pub fn from_operation(id: ChangeSetId, label: impl Into<String>, operation: O) -> Self {
        Self {
            id,
            label: label.into(),
            merge_key: None,
            operations: vec![operation],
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
    fn single_operation_constructor_preserves_charge_and_reversible_history() {
        let mut ids = SequenceIdGenerator::new(0x5c001);
        let id = ids.generate();
        let compact = ChangeSet::from_operation(id, "single", SetValue::new(1, 2));
        let mut legacy = ChangeSet::new(id, "single");
        legacy.push(SetValue::new(1, 2));
        assert_eq!(compact.operations.len(), 1);
        assert_eq!(compact.operations.capacity(), 1);
        assert_eq!(legacy.operations.capacity(), 4);
        assert_eq!(compact.id, legacy.id);
        assert_eq!(compact.label, legacy.label);
        assert_eq!(compact.merge_key, legacy.merge_key);
        let charge = <ChangeSet<SetValue> as ReversibleOperation<i32>>::estimated_bytes(&compact);
        assert_eq!(
            charge,
            <ChangeSet<SetValue> as ReversibleOperation<i32>>::estimated_bytes(&legacy)
        );

        for change in [compact, legacy] {
            let mut rejected = change.clone();
            let mut wrong_source = 9;
            assert!(rejected.apply(&mut wrong_source).is_err());
            assert_eq!(wrong_source, 9);

            let mut target = 1;
            let mut history = OperationHistory::default();
            history.execute(&mut target, change).unwrap();
            assert_eq!(target, 2);
            assert_eq!(history.estimated_undo_bytes(), charge);
            assert!(history.undo(&mut target).unwrap());
            assert_eq!(target, 1);
            assert!(history.redo(&mut target).unwrap());
            assert_eq!(target, 2);
            assert_eq!(history.estimated_undo_bytes(), charge);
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

#[cfg(test)]
#[path = "operation_history/persistent_history_tests.rs"]
mod persistent_history_tests;

#[cfg(test)]
#[test]
fn shared_source_identity_distinguishes_empty_aba() {
    let mut history = OperationHistory::<()>::default();
    let old = history.clone();
    assert!(history.shares_root_with(&old));
    history.clear();
    assert!(!history.shares_root_with(&old));
    assert_eq!(history.undo_len(), 0);
    assert_eq!(history.redo_len(), 0);
}

#[cfg(test)]
mod entry_lease_tests {
    use super::*;
    #[derive(Clone)]
    struct Add(i32);
    impl ReversibleOperation<i32> for Add {
        type Error = std::convert::Infallible;
        fn apply(&mut self, target: &mut i32) -> Result<(), Self::Error> {
            *target += self.0;
            Ok(())
        }
        fn revert(&mut self, target: &mut i32) -> Result<(), Self::Error> {
            *target -= self.0;
            Ok(())
        }
        fn estimated_bytes(&self) -> usize {
            std::mem::size_of::<Self>()
        }
    }
    #[test]
    fn original_entry_lease_survives_prepared_moves_and_suffix_recording() {
        let mut history = OperationHistory::new(HistoryLimits::default());
        let mut target = 0;
        history.execute(&mut target, Add(3)).unwrap();
        let original = history.next_undo_entry().unwrap();
        let retained = history.clone();
        assert!(history.prepare_undo(&mut target).unwrap());
        assert_eq!(target, 0);
        assert!(history.commit_undo::<i32>());
        assert!(Arc::ptr_eq(
            &original.0,
            &history.next_redo_entry().unwrap().0
        ));
        assert!(history.prepare_redo(&mut target).unwrap());
        assert_eq!(target, 3);
        assert!(history.commit_redo::<i32>());
        assert!(Arc::ptr_eq(
            &original.0,
            &history.next_undo_entry().unwrap().0
        ));
        let mut suffix = OperationHistory::new(HistoryLimits::default());
        let prepared = suffix.prepare_record_existing::<i32>(&original).unwrap();
        assert!(suffix.matches_prepared(&prepared));
        suffix.commit_prepared::<i32>(prepared);
        assert!(Arc::ptr_eq(
            &original.0,
            &suffix.next_undo_entry().unwrap().0
        ));
        assert_eq!(retained.undo_len(), 1);
        assert_eq!(retained.redo_len(), 0);
        assert!(Arc::ptr_eq(
            &original.0,
            &retained.next_undo_entry().unwrap().0
        ));
    }
    #[test]
    fn closure_trim_keeps_original_prepare_source_and_new_entry_arc() {
        let mut history = OperationHistory::default();
        let mut target = 0;
        history.execute(&mut target, Add(1)).unwrap();
        history.execute(&mut target, Add(2)).unwrap();
        let retained = history.clone();
        let old_top = history.next_undo_entry().unwrap();
        let mut prepared = history.prepare_execute(&mut target, Add(9)).unwrap();
        let accepted = prepared.entry_lease();
        assert_eq!(target, 12);
        assert!(prepared.trim_oldest_undo_for_admission());
        assert!(history.matches_prepared(&prepared));
        assert_eq!(prepared.candidate_history().undo_len(), 2);
        assert_eq!(target, 12, "accounting trim must not replay the operation");
        assert!(Arc::ptr_eq(
            &accepted.0,
            &prepared.candidate_history().next_undo_entry().unwrap().0
        ));
        history.commit_prepared::<i32>(prepared);
        assert_eq!(history.undo_len(), 2);
        assert!(Arc::ptr_eq(
            &accepted.0,
            &history.next_undo_entry().unwrap().0
        ));
        assert_eq!(retained.undo_len(), 2);
        assert!(Arc::ptr_eq(
            &old_top.0,
            &retained.next_undo_entry().unwrap().0
        ));
        let mut protected = history.prepare_record::<i32>(Add(20)).unwrap();
        while protected.trim_oldest_undo_for_admission() {}
        assert_eq!(protected.candidate_history().undo_len(), 1);
        assert!(!protected.trim_oldest_undo_for_admission());
    }
}
