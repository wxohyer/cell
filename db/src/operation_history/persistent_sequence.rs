//! Immutable AVL sequence used only by the history kernel. Leaves and branches
//! are shared; edits copy structural paths and never clone operation payloads.
use std::sync::Arc;

pub(super) struct Entry<O> {
    pub(super) operation: O,
    /// Stable approximate budget charge, not resident or logical-closure bytes.
    pub(super) charge: usize,
}

enum Node<O> {
    Leaf(Arc<Entry<O>>),
    Branch {
        left: Arc<Node<O>>,
        right: Arc<Node<O>>,
        height: u32,
        count: u128,
        charge: u128,
    },
}
impl<O> Node<O> {
    fn height(&self) -> u32 {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch { height, .. } => *height,
        }
    }
    fn count(&self) -> u128 {
        match self {
            Self::Leaf(_) => 1,
            Self::Branch { count, .. } => *count,
        }
    }
    fn charge(&self) -> u128 {
        match self {
            Self::Leaf(entry) => entry.charge as u128,
            Self::Branch { charge, .. } => *charge,
        }
    }
}

pub(super) struct Sequence<O> {
    root: Option<Arc<Node<O>>>,
}
impl<O> Clone for Sequence<O> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
        }
    }
}
impl<O> Default for Sequence<O> {
    fn default() -> Self {
        Self { root: None }
    }
}

#[cfg(test)]
std::thread_local! { static ALLOCATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }
fn node<O>(value: Node<O>) -> Arc<Node<O>> {
    #[cfg(test)]
    ALLOCATIONS.with(|count| count.set(count.get() + 1));
    Arc::new(value)
}
fn branch<O>(left: Arc<Node<O>>, right: Arc<Node<O>>) -> Arc<Node<O>> {
    // With usize-sized entry/count admission on supported 32/64-bit platforms,
    // exact total charge fits u128. Saturation is conservative for internal
    // impossible oversized intermediates, never an acceptance-time panic/error.
    let height = left.height().max(right.height()).saturating_add(1);
    let count = left.count().saturating_add(right.count());
    let charge = left.charge().saturating_add(right.charge());
    node(Node::Branch {
        left,
        right,
        height,
        count,
        charge,
    })
}
fn balance<O>(left: Arc<Node<O>>, right: Arc<Node<O>>) -> Arc<Node<O>> {
    if left.height() > right.height().saturating_add(1) {
        if let Node::Branch {
            left: a, right: b, ..
        } = left.as_ref()
        {
            if a.height() >= b.height() {
                return branch(a.clone(), branch(b.clone(), right));
            }
            if let Node::Branch {
                left: b1,
                right: b2,
                ..
            } = b.as_ref()
            {
                return branch(branch(a.clone(), b1.clone()), branch(b2.clone(), right));
            }
        }
    } else if right.height() > left.height().saturating_add(1) {
        if let Node::Branch {
            left: b, right: c, ..
        } = right.as_ref()
        {
            if c.height() >= b.height() {
                return branch(branch(left, b.clone()), c.clone());
            }
            if let Node::Branch {
                left: b1,
                right: b2,
                ..
            } = b.as_ref()
            {
                return branch(branch(left, b1.clone()), branch(b2.clone(), c.clone()));
            }
        }
    }
    branch(left, right)
}
fn join<O>(left: Arc<Node<O>>, right: Arc<Node<O>>) -> Arc<Node<O>> {
    if left.height() > right.height().saturating_add(1) {
        if let Node::Branch {
            left: a, right: b, ..
        } = left.as_ref()
        {
            return balance(a.clone(), join(b.clone(), right));
        }
    } else if right.height() > left.height().saturating_add(1) {
        if let Node::Branch {
            left: b, right: c, ..
        } = right.as_ref()
        {
            return balance(join(left, b.clone()), c.clone());
        }
    }
    branch(left, right)
}
fn pop<O>(root: &Arc<Node<O>>, front: bool) -> (Option<Arc<Node<O>>>, Arc<Entry<O>>) {
    match root.as_ref() {
        Node::Leaf(entry) => (None, entry.clone()),
        Node::Branch { left, right, .. } => {
            if front {
                let (remaining, entry) = pop(left, true);
                (
                    Some(remaining.map_or_else(|| right.clone(), |rest| join(rest, right.clone()))),
                    entry,
                )
            } else {
                let (remaining, entry) = pop(right, false);
                (
                    Some(remaining.map_or_else(|| left.clone(), |rest| join(left.clone(), rest))),
                    entry,
                )
            }
        }
    }
}
impl<O> Sequence<O> {
    pub(super) fn count(&self) -> u128 {
        self.root.as_ref().map_or(0, |root| root.count())
    }
    pub(super) fn charge(&self) -> u128 {
        self.root.as_ref().map_or(0, |root| root.charge())
    }
    pub(super) fn is_empty(&self) -> bool {
        self.root.is_none()
    }
    pub(super) fn last_arc(&self) -> Option<Arc<Entry<O>>> {
        let mut current = self.root.as_ref()?;
        loop {
            match current.as_ref() {
                Node::Leaf(entry) => return Some(entry.clone()),
                Node::Branch { right, .. } => current = right,
            }
        }
    }
    pub(super) fn last(&self) -> Option<&Entry<O>> {
        let mut current = self.root.as_deref()?;
        loop {
            match current {
                Node::Leaf(entry) => return Some(entry),
                Node::Branch { right, .. } => current = right,
            }
        }
    }
    pub(super) fn get(&self, index: usize) -> Option<&O> {
        let mut at = index as u128;
        let mut current = self.root.as_deref()?;
        if at >= current.count() {
            return None;
        }
        loop {
            match current {
                Node::Leaf(entry) => return Some(&entry.operation),
                Node::Branch { left, right, .. } => {
                    if at < left.count() {
                        current = left;
                    } else {
                        at -= left.count();
                        current = right;
                    }
                }
            }
        }
    }
    pub(super) fn push_back(&self, entry: Arc<Entry<O>>) -> Self {
        let leaf = node(Node::Leaf(entry));
        Self {
            root: Some(
                self.root
                    .as_ref()
                    .map_or_else(|| leaf.clone(), |root| join(root.clone(), leaf.clone())),
            ),
        }
    }
    pub(super) fn pop_back(&self) -> Option<(Self, Arc<Entry<O>>)> {
        self.root.as_ref().map(|root| {
            let (root, entry) = pop(root, false);
            (Self { root }, entry)
        })
    }
    pub(super) fn pop_front(&self) -> Option<(Self, Arc<Entry<O>>)> {
        self.root.as_ref().map(|root| {
            let (root, entry) = pop(root, true);
            (Self { root }, entry)
        })
    }
    pub(super) fn from_entries(entries: Vec<Arc<Entry<O>>>) -> Self {
        fn build<O>(entries: &[Arc<Entry<O>>]) -> Option<Arc<Node<O>>> {
            match entries.len() {
                0 => None,
                1 => Some(node(Node::Leaf(entries[0].clone()))),
                length => {
                    let middle = length / 2;
                    // Both halves are nonempty by construction, with no user
                    // arithmetic/validation failure deferred to a later commit.
                    match (build(&entries[..middle]), build(&entries[middle..])) {
                        (Some(left), Some(right)) => Some(branch(left, right)),
                        (left, right) => left.or(right),
                    }
                }
            }
        }
        Self {
            root: build(&entries),
        }
    }
    pub(super) fn iter(&self) -> HistoryIter<'_, O> {
        HistoryIter {
            front: self.root.as_deref().into_iter().collect(),
            back: self.root.as_deref().into_iter().collect(),
            remaining: self.count(),
        }
    }
}

/// Explicit ordered traversal; root capture never constructs this iterator.
/// Mixed front/back iteration shares a remaining count and never duplicates an entry.
pub struct HistoryIter<'a, O> {
    front: Vec<&'a Node<O>>,
    back: Vec<&'a Node<O>>,
    remaining: u128,
}
impl<'a, O> Iterator for HistoryIter<'a, O> {
    type Item = &'a O;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        while let Some(node) = self.front.pop() {
            match node {
                Node::Leaf(entry) => {
                    self.remaining -= 1;
                    return Some(&entry.operation);
                }
                Node::Branch { left, right, .. } => {
                    self.front.push(right);
                    self.front.push(left);
                }
            }
        }
        None
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match usize::try_from(self.remaining) {
            Ok(count) => (count, Some(count)),
            Err(_) => (usize::MAX, None),
        }
    }
}
impl<O> DoubleEndedIterator for HistoryIter<'_, O> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        while let Some(node) = self.back.pop() {
            match node {
                Node::Leaf(entry) => {
                    self.remaining -= 1;
                    return Some(&entry.operation);
                }
                Node::Branch { left, right, .. } => {
                    self.back.push(left);
                    self.back.push(right);
                }
            }
        }
        None
    }
}
impl<O> ExactSizeIterator for HistoryIter<'_, O> {}
impl<O> std::iter::FusedIterator for HistoryIter<'_, O> {}

#[cfg(test)]
#[path = "persistent_sequence_tests.rs"]
mod tests;

/// Opaque process-local weak identity. It is neither a persistent entry ID nor
/// a ChangeSetId; keeping this key never keeps an operation payload alive.
pub struct WeakHistoryNode<O>(std::sync::Weak<Node<O>>);
pub struct WeakHistoryEntry<O>(std::sync::Weak<Entry<O>>);
macro_rules! weak_identity {
    ($name:ident) => {
        impl<O> Clone for $name<O> {
            fn clone(&self) -> Self {
                Self(self.0.clone())
            }
        }
        impl<O> PartialEq for $name<O> {
            fn eq(&self, other: &Self) -> bool {
                self.0.ptr_eq(&other.0)
            }
        }
        impl<O> Eq for $name<O> {}
        impl<O> std::hash::Hash for $name<O> {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                std::hash::Hash::hash(&self.0.as_ptr(), state);
            }
        }
        impl<O> $name<O> {
            pub fn is_alive(&self) -> bool {
                self.0.strong_count() != 0
            }
        }
    };
}
weak_identity!(WeakHistoryNode);
weak_identity!(WeakHistoryEntry);

/// Borrowed immutable view. The owning OperationHistory snapshot keeps every
/// reference valid; callers explicitly budget traversal and cache misses.
pub struct HistoryNodeView<'a, O>(&'a Arc<Node<O>>);
/// 单个不可变历史节点的 owning lease。克隆只增加当前节点的强引用，
/// 不预先遍历子树；异步投影可逐步借用 parts，再显式取得子节点 lease。
pub struct HistoryNodeLease<O>(Arc<Node<O>>);
impl<O> Clone for HistoryNodeLease<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<O> HistoryNodeLease<O> {
    pub fn parts(&self) -> HistoryNodeParts<'_, O> {
        HistoryNodeView(&self.0).parts()
    }
    pub fn weak_key(&self) -> WeakHistoryNode<O> {
        HistoryNodeView(&self.0).weak_key()
    }
    pub fn count(&self) -> u128 {
        self.0.count()
    }
    pub fn charge(&self) -> u128 {
        self.0.charge()
    }
    pub fn height(&self) -> u32 {
        self.0.height()
    }
}
impl<O> Copy for HistoryNodeView<'_, O> {}
impl<O> Clone for HistoryNodeView<'_, O> {
    fn clone(&self) -> Self {
        *self
    }
}
pub enum HistoryNodeParts<'a, O> {
    Leaf {
        operation: &'a O,
        entry: WeakHistoryEntry<O>,
        charge: usize,
    },
    Branch {
        left: HistoryNodeView<'a, O>,
        right: HistoryNodeView<'a, O>,
    },
}
impl<'a, O> HistoryNodeView<'a, O> {
    pub fn lease(self) -> HistoryNodeLease<O> {
        HistoryNodeLease(self.0.clone())
    }
    pub fn weak_key(self) -> WeakHistoryNode<O> {
        WeakHistoryNode(Arc::downgrade(self.0))
    }
    pub fn count(self) -> u128 {
        self.0.count()
    }
    pub fn charge(self) -> u128 {
        self.0.charge()
    }
    pub fn height(self) -> u32 {
        self.0.height()
    }
    pub fn parts(self) -> HistoryNodeParts<'a, O> {
        match self.0.as_ref() {
            Node::Leaf(e) => HistoryNodeParts::Leaf {
                operation: &e.operation,
                entry: WeakHistoryEntry(Arc::downgrade(e)),
                charge: e.charge,
            },
            Node::Branch { left, right, .. } => HistoryNodeParts::Branch {
                left: HistoryNodeView(left),
                right: HistoryNodeView(right),
            },
        }
    }
}
impl<O> Sequence<O> {
    pub(super) fn root_view(&self) -> Option<HistoryNodeView<'_, O>> {
        self.root.as_ref().map(HistoryNodeView)
    }
}

/// Owned validated structural import. This preserves a verified persistent
/// sequence's exact shape; it carries no persistent identity or author proof.
pub struct HistoryTree<O>(Arc<Node<O>>);
impl<O> Clone for HistoryTree<O> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
#[derive(Debug, thiserror::Error)]
#[error("invalid imported history tree: {0}")]
pub struct HistoryTreeError(pub &'static str);
impl<O> HistoryTree<O> {
    /// Conservative actual Arc layouts for constructing an imported tree.
    pub fn leaf_allocation_upper() -> u64 {
        Self::branch_allocation_upper() + arc_layout_upper::<Entry<O>>()
    }
    pub fn branch_allocation_upper() -> u64 {
        arc_layout_upper::<Node<O>>()
    }
    pub fn leaf_matches(&self, check: impl FnOnce(&O) -> bool) -> bool {
        match self.0.as_ref() {
            Node::Leaf(entry) => check(&entry.operation),
            Node::Branch { .. } => false,
        }
    }
    pub fn branch_matches(&self, left: &Self, right: &Self) -> bool {
        match self.0.as_ref() {
            Node::Branch {
                left: a, right: b, ..
            } => Arc::ptr_eq(a, &left.0) && Arc::ptr_eq(b, &right.0),
            Node::Leaf(_) => false,
        }
    }
    pub fn leaf<T>(operation: O) -> Self
    where
        O: super::ReversibleOperation<T>,
    {
        let charge = operation.estimated_bytes();
        Self(node(Node::Leaf(Arc::new(Entry { operation, charge }))))
    }
    pub fn branch(left: Self, right: Self) -> Result<Self, HistoryTreeError> {
        if left.0.height().abs_diff(right.0.height()) > 1 {
            return Err(HistoryTreeError("unbalanced children"));
        }
        if left
            .0
            .count()
            .checked_add(right.0.count())
            .is_none_or(|n| n > usize::MAX as u128)
        {
            return Err(HistoryTreeError("count overflow"));
        }
        Ok(Self(branch(left.0, right.0)))
    }
}
fn arc_layout_upper<T>() -> u64 {
    (std::mem::size_of::<T>() + 2 * std::mem::size_of::<usize>() + std::mem::align_of::<T>() - 1)
        as u64
}

impl<O> Sequence<O> {
    pub(super) fn from_tree(tree: Option<HistoryTree<O>>) -> Self {
        Self {
            root: tree.map(|n| n.0),
        }
    }
}
