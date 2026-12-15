//! Immutable author-state collections. These are memory representations, not codecs.
//! Cloning a root shares one Arc. Updates copy a balanced search path and share all
//! untouched payloads. Ordered members retain retired identity/ordinal slots until
//! their owning root is dropped; they are not a cross-reopen identity registry.
use std::{cmp::Ordering, sync::Arc};

pub mod stable_order;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectionEditStats {
    pub branch_nodes_created: usize,
    pub payload_entries_replaced: usize,
    pub max_path: usize,
}
impl CollectionEditStats {
    pub fn checked_add(self, other: Self) -> Result<Self, CollectionError> {
        Ok(Self {
            branch_nodes_created: self
                .branch_nodes_created
                .checked_add(other.branch_nodes_created)
                .ok_or(CollectionError::Budget)?,
            payload_entries_replaced: self
                .payload_entries_replaced
                .checked_add(other.payload_entries_replaced)
                .ok_or(CollectionError::Budget)?,
            max_path: self.max_path.max(other.max_path),
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionError {
    Budget,
    Missing,
    AlreadyKnown,
    Retired,
    ExactValue,
    Ordinal,
}

/// Shallow allocation policy for immutable collection updates. This does not
/// include heap owned by K/V, an externally supplied Arc<V>, or caller roots.
/// It is neither allocator usable size nor RSS and grants no author permission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectionAllocationUpper {
    pub branch_allocations: usize,
    pub owned_value_allocations: usize,
    pub staged_shallow_bytes: u64,
    pub retained_shallow_bytes: u64,
}
impl CollectionAllocationUpper {
    pub fn checked_add(self, other: Self) -> Result<Self, CollectionError> {
        Ok(Self {
            branch_allocations: self
                .branch_allocations
                .checked_add(other.branch_allocations)
                .ok_or(CollectionError::Budget)?,
            owned_value_allocations: self
                .owned_value_allocations
                .checked_add(other.owned_value_allocations)
                .ok_or(CollectionError::Budget)?,
            staged_shallow_bytes: self
                .staged_shallow_bytes
                .checked_add(other.staged_shallow_bytes)
                .ok_or(CollectionError::Budget)?,
            retained_shallow_bytes: self
                .retained_shallow_bytes
                .checked_add(other.retained_shallow_bytes)
                .ok_or(CollectionError::Budget)?,
        })
    }
}
fn arc_shallow_upper<T>() -> Result<u64, CollectionError> {
    let bytes = std::mem::size_of::<T>()
        .checked_add(2 * std::mem::size_of::<std::sync::atomic::AtomicUsize>())
        .and_then(|n| n.checked_add(std::mem::align_of::<T>() - 1))
        .and_then(|n| n.checked_add(64))
        .ok_or(CollectionError::Budget)?;
    u64::try_from(bytes).map_err(|_| CollectionError::Budget)
}
fn shallow_upper<K, V>(
    branches: usize,
    owned: usize,
) -> Result<CollectionAllocationUpper, CollectionError> {
    let bytes = (branches as u64)
        .checked_mul(arc_shallow_upper::<Node<K, V>>()?)
        .and_then(|n| n.checked_add((owned as u64).checked_mul(arc_shallow_upper::<V>().ok()?)?))
        .ok_or(CollectionError::Budget)?;
    Ok(CollectionAllocationUpper {
        branch_allocations: branches,
        owned_value_allocations: owned,
        staged_shallow_bytes: bytes,
        retained_shallow_bytes: bytes,
    })
}
fn insertion_branches(height: usize) -> Result<usize, CollectionError> {
    // A valid AVL insertion visits at most h+1 nodes. At most one ancestor
    // rebalances: single rotation adds 3 constructors, double adds 5. For h<2
    // the inserted leaf cannot produce an imbalance. All new allocations are
    // conservatively retained here, including rotation intermediates.
    height
        .checked_add(if height < 2 { 1 } else { 6 })
        .ok_or(CollectionError::Budget)
}

pub struct PersistentAuthorMap<K, V>(Option<Arc<Node<K, V>>>);
struct Node<K, V> {
    key: K,
    value: Arc<V>,
    left: PersistentAuthorMap<K, V>,
    right: PersistentAuthorMap<K, V>,
    height: usize,
    len: usize,
}
impl<K, V> Clone for PersistentAuthorMap<K, V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<K, V> Default for PersistentAuthorMap<K, V> {
    fn default() -> Self {
        Self(None)
    }
}
struct Edit {
    stats: CollectionEditStats,
    limit: usize,
}
impl<K, V> PersistentAuthorMap<K, V> {
    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.len)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn height(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    /// Constant-time identity observation; never counts sharing by traversing roots.
    pub fn shares_root(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    /// Upper for inserted(key,V), including the new shallow Arc<V>.
    pub fn insert_value_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        shallow_upper::<K, V>(insertion_branches(self.height())?, 1)
    }
    /// Upper for inserted_arc; the supplied Arc<V> is caller-owned and excluded.
    pub fn insert_arc_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        shallow_upper::<K, V>(insertion_branches(self.height())?, 0)
    }
    /// Maximum shallow allocation for a sequence of edits on one AVL tree.
    /// Every replacement must address an existing key. Removing an absent key
    /// is allowed. Payload-owned allocations remain the caller's responsibility.
    pub fn operations_upper(
        &self,
        inserts: usize,
        replaces: usize,
        removes: usize,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        Self::operations_at_upper(self.height(), self.len(), inserts, replaces, removes)
    }
    /// Plan edits for a nested map from its cached maximum height and length.
    pub fn operations_at_upper(
        height: usize,
        len: usize,
        inserts: usize,
        replaces: usize,
        removes: usize,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        let max_len = len.checked_add(inserts).ok_or(CollectionError::Budget)?;
        // The minimum population of an AVL tree grows at least twofold
        // every two levels. Insertion can also raise the old height by at most one.
        let bits = (usize::BITS - max_len.max(1).leading_zeros()) as usize;
        let max_height = height
            .checked_add(inserts)
            .ok_or(CollectionError::Budget)?
            .min(2 * bits + 2);
        let before_insert = height
            .checked_add(inserts.saturating_sub(1))
            .ok_or(CollectionError::Budget)?
            .min(max_height);
        let branches = inserts
            .checked_mul(insertion_branches(before_insert)?)
            .and_then(|n| n.checked_add(replaces.checked_mul(max_height)?))
            .and_then(|n| n.checked_add(removes.checked_mul(max_height)?.checked_mul(6)?))
            .ok_or(CollectionError::Budget)?;
        shallow_upper::<K, V>(
            branches,
            inserts
                .checked_add(replaces)
                .ok_or(CollectionError::Budget)?,
        )
    }
    pub fn insert_values_upper(
        &self,
        count: usize,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        self.operations_upper(count, 0, 0)
    }
    /// Borrow a resident key and payload using the key's equivalent borrowed
    /// ordering. In particular a string lookup does not allocate a new String.
    pub fn get_key_value_borrowed<Q: ?Sized + Ord>(&self, key: &Q) -> Option<(&K, &V)>
    where
        K: std::borrow::Borrow<Q>,
    {
        let mut current = self.0.as_deref();
        while let Some(node) = current {
            current = match key.cmp(node.key.borrow()) {
                Ordering::Less => node.left.0.as_deref(),
                Ordering::Greater => node.right.0.as_deref(),
                Ordering::Equal => return Some((&node.key, node.value.as_ref())),
            };
        }
        None
    }
    /// Allocation-free ordered borrowing for source/budget inspection. The
    /// private immutable AVL bounds recursion by its real height; each payload
    /// callback may stop the visit without changing the root or its values.
    pub fn try_visit_borrowed<E>(
        &self,
        mut visit: impl FnMut(&K, &V) -> Result<(), E>,
    ) -> Result<(), E> {
        fn walk<K, V, E>(
            node: Option<&Node<K, V>>,
            visit: &mut impl FnMut(&K, &V) -> Result<(), E>,
        ) -> Result<(), E> {
            let Some(node) = node else {
                return Ok(());
            };
            walk(node.left.0.as_deref(), visit)?;
            visit(&node.key, &node.value)?;
            walk(node.right.0.as_deref(), visit)
        }
        walk(self.0.as_deref(), &mut visit)
    }
    pub fn iter(&self) -> MapIter<'_, K, V> {
        let mut iter = MapIter {
            stack: Vec::with_capacity(self.height()),
            remaining: self.len(),
        };
        iter.descend(self.0.as_deref());
        iter
    }
}
impl<K: Ord, V> PersistentAuthorMap<K, V> {
    /// Visit each key whose payload allocation differs, including removals.
    /// A path copy can rotate a subtree. Look up its root by key before pruning,
    /// so an unchanged subtree is skipped even at a different depth. Replacing a
    /// value with an equal allocation is a candidate; the caller decides equality.
    pub fn visit_changed_keys(&self, next: &Self, mut visit: impl FnMut(&K)) {
        fn walk<K: Ord, V>(
            tree: &PersistentAuthorMap<K, V>,
            other: &PersistentAuthorMap<K, V>,
            include_replacements: bool,
            visit: &mut impl FnMut(&K),
        ) {
            let Some(row) = &tree.0 else { return };
            let mut found = other.0.as_ref();
            while let Some(node) = found {
                if Arc::ptr_eq(row, node) {
                    return;
                }
                found = match row.key.cmp(&node.key) {
                    Ordering::Less => node.left.0.as_ref(),
                    Ordering::Greater => node.right.0.as_ref(),
                    Ordering::Equal => break,
                };
            }
            if found.is_none_or(|old| include_replacements && !Arc::ptr_eq(&old.value, &row.value))
            {
                visit(&row.key);
            }
            walk(&row.left, other, include_replacements, visit);
            walk(&row.right, other, include_replacements, visit);
        }
        walk(self, next, true, &mut visit);
        walk(next, self, false, &mut visit);
    }

    /// Exact existing-key replacement does not alter heights or rotate. The
    /// presence check is mandatory; missing keys must use insertion's upper.
    pub fn replace_value_upper(
        &self,
        key: &K,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        if self.get(key).is_none() {
            return Err(CollectionError::Missing);
        }
        shallow_upper::<K, V>(self.height(), 1)
    }
    pub fn replace_arc_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        if self.get(key).is_none() {
            return Err(CollectionError::Missing);
        }
        shallow_upper::<K, V>(self.height(), 0)
    }
    /// A removal follows one root-to-target/successor path of at most h levels.
    /// Each level constructs one node and at most five rotation intermediates.
    /// Removed value Arcs are shared/dropped; no replacement V is allocated.
    pub fn remove_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        if self.get(key).is_none() || self.height() < 2 {
            return Ok(CollectionAllocationUpper::default());
        }
        shallow_upper::<K, V>(
            self.height()
                .checked_mul(6)
                .ok_or(CollectionError::Budget)?,
            0,
        )
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.get_arc(key).map(Arc::as_ref)
    }
    pub fn get_arc(&self, key: &K) -> Option<&Arc<V>> {
        let mut current = self.0.as_deref();
        while let Some(node) = current {
            current = match key.cmp(&node.key) {
                Ordering::Less => node.left.0.as_deref(),
                Ordering::Greater => node.right.0.as_deref(),
                Ordering::Equal => return Some(&node.value),
            };
        }
        None
    }
}
impl<K: Ord + Clone, V> PersistentAuthorMap<K, V> {
    pub fn inserted(&self, key: K, value: V) -> (Self, CollectionEditStats) {
        self.inserted_arc(key, Arc::new(value))
    }
    pub fn inserted_arc(&self, key: K, value: Arc<V>) -> (Self, CollectionEditStats) {
        self.inserted_arc_checked(key, value, usize::MAX)
            .expect("unrestricted in-memory map edit")
    }
    pub fn inserted_arc_checked(
        &self,
        key: K,
        value: Arc<V>,
        max_branches: usize,
    ) -> Result<(Self, CollectionEditStats), CollectionError> {
        let mut edit = Edit {
            stats: CollectionEditStats {
                payload_entries_replaced: 1,
                ..Default::default()
            },
            limit: max_branches,
        };
        let root = self.insert(key, value, &mut edit, 1)?;
        Ok((root, edit.stats))
    }
    pub fn removed(&self, key: &K) -> (Self, CollectionEditStats) {
        self.removed_checked(key, usize::MAX)
            .expect("unrestricted in-memory map removal")
    }
    pub fn removed_checked(
        &self,
        key: &K,
        max_branches: usize,
    ) -> Result<(Self, CollectionEditStats), CollectionError> {
        if self.get(key).is_none() {
            return Ok((self.clone(), CollectionEditStats::default()));
        }
        let mut edit = Edit {
            stats: CollectionEditStats {
                payload_entries_replaced: 1,
                ..Default::default()
            },
            limit: max_branches,
        };
        let root = self.remove(key, &mut edit, 1)?;
        Ok((root, edit.stats))
    }
    fn node(
        key: K,
        value: Arc<V>,
        left: Self,
        right: Self,
        edit: &mut Edit,
    ) -> Result<Self, CollectionError> {
        let count = edit
            .stats
            .branch_nodes_created
            .checked_add(1)
            .ok_or(CollectionError::Budget)?;
        if count > edit.limit {
            return Err(CollectionError::Budget);
        }
        let len = left
            .len()
            .checked_add(right.len())
            .and_then(|n| n.checked_add(1))
            .ok_or(CollectionError::Budget)?;
        edit.stats.branch_nodes_created = count;
        Ok(Self(Some(Arc::new(Node {
            key,
            value,
            height: 1 + left.height().max(right.height()),
            len,
            left,
            right,
        }))))
    }
    fn insert(
        &self,
        key: K,
        value: Arc<V>,
        edit: &mut Edit,
        depth: usize,
    ) -> Result<Self, CollectionError> {
        edit.stats.max_path = edit.stats.max_path.max(depth);
        let Some(n) = &self.0 else {
            return Self::node(key, value, Self::default(), Self::default(), edit);
        };
        let (left, right) = match key.cmp(&n.key) {
            Ordering::Less => (n.left.insert(key, value, edit, depth + 1)?, n.right.clone()),
            Ordering::Greater => (n.left.clone(), n.right.insert(key, value, edit, depth + 1)?),
            Ordering::Equal => {
                return Self::node(key, value, n.left.clone(), n.right.clone(), edit);
            }
        };
        Self::node(n.key.clone(), n.value.clone(), left, right, edit)?.balance(edit)
    }
    fn remove(&self, key: &K, edit: &mut Edit, depth: usize) -> Result<Self, CollectionError> {
        edit.stats.max_path = edit.stats.max_path.max(depth);
        let Some(n) = &self.0 else {
            return Ok(self.clone());
        };
        let next = match key.cmp(&n.key) {
            Ordering::Less => Self::node(
                n.key.clone(),
                n.value.clone(),
                n.left.remove(key, edit, depth + 1)?,
                n.right.clone(),
                edit,
            )?,
            Ordering::Greater => Self::node(
                n.key.clone(),
                n.value.clone(),
                n.left.clone(),
                n.right.remove(key, edit, depth + 1)?,
                edit,
            )?,
            Ordering::Equal => {
                if n.left.is_empty() {
                    return Ok(n.right.clone());
                }
                if n.right.is_empty() {
                    return Ok(n.left.clone());
                }
                let mut successor = n.right.0.as_deref().expect("nonempty right");
                while let Some(left) = successor.left.0.as_deref() {
                    successor = left;
                }
                Self::node(
                    successor.key.clone(),
                    successor.value.clone(),
                    n.left.clone(),
                    n.right.remove(&successor.key, edit, depth + 1)?,
                    edit,
                )?
            }
        };
        next.balance(edit)
    }
    fn balance(self, edit: &mut Edit) -> Result<Self, CollectionError> {
        let n = self.0.as_deref().expect("constructed map node");
        if n.left.height() > n.right.height() + 1 {
            let mut left = n.left.clone();
            let l = left.0.as_deref().expect("left heavy");
            if l.right.height() > l.left.height() {
                left = left.rotate_left(edit)?;
            }
            return Self::node(n.key.clone(), n.value.clone(), left, n.right.clone(), edit)?
                .rotate_right(edit);
        }
        if n.right.height() > n.left.height() + 1 {
            let mut right = n.right.clone();
            let r = right.0.as_deref().expect("right heavy");
            if r.left.height() > r.right.height() {
                right = right.rotate_right(edit)?;
            }
            return Self::node(n.key.clone(), n.value.clone(), n.left.clone(), right, edit)?
                .rotate_left(edit);
        }
        Ok(self)
    }
    fn rotate_left(&self, edit: &mut Edit) -> Result<Self, CollectionError> {
        let n = self.0.as_deref().expect("rotation root");
        let r = n.right.0.as_deref().expect("right rotation child");
        let left = Self::node(
            n.key.clone(),
            n.value.clone(),
            n.left.clone(),
            r.left.clone(),
            edit,
        )?;
        Self::node(r.key.clone(), r.value.clone(), left, r.right.clone(), edit)
    }
    fn rotate_right(&self, edit: &mut Edit) -> Result<Self, CollectionError> {
        let n = self.0.as_deref().expect("rotation root");
        let l = n.left.0.as_deref().expect("left rotation child");
        let right = Self::node(
            n.key.clone(),
            n.value.clone(),
            l.right.clone(),
            n.right.clone(),
            edit,
        )?;
        Self::node(l.key.clone(), l.value.clone(), l.left.clone(), right, edit)
    }
}
/// Borrowed iteration uses O(tree height) temporary references, never clones a payload.
pub struct MapIter<'a, K, V> {
    stack: Vec<&'a Node<K, V>>,
    remaining: usize,
}
impl<K, V> Clone for MapIter<'_, K, V> {
    fn clone(&self) -> Self {
        Self {
            stack: self.stack.clone(),
            remaining: self.remaining,
        }
    }
}
impl<'a, K, V> MapIter<'a, K, V> {
    fn descend(&mut self, mut n: Option<&'a Node<K, V>>) {
        while let Some(node) = n {
            self.stack.push(node);
            n = node.left.0.as_deref();
        }
    }
}
impl<'a, K, V> Iterator for MapIter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        let n = self.stack.pop()?;
        self.descend(n.right.0.as_deref());
        self.remaining -= 1;
        Some((&n.key, n.value.as_ref()))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl<K, V> ExactSizeIterator for MapIter<'_, K, V> {}
impl<K, V> std::iter::FusedIterator for MapIter<'_, K, V> {}

#[derive(Clone, Copy, Debug)]
pub struct MemberBudget {
    pub max_live: usize,
    pub max_retired: usize,
    pub max_ordinal: u64,
    pub max_branch_nodes: usize,
}
impl MemberBudget {
    pub const UNRESTRICTED: Self = Self {
        max_live: usize::MAX,
        max_retired: usize::MAX,
        max_ordinal: u64::MAX,
        max_branch_nodes: usize::MAX,
    };
}
struct Slot<V> {
    ordinal: u64,
    value: Option<Arc<V>>,
    retired_value: Option<Arc<V>>,
}
impl<V> Clone for Slot<V> {
    fn clone(&self) -> Self {
        Self {
            ordinal: self.ordinal,
            value: self.value.clone(),
            retired_value: self.retired_value.clone(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberStatus {
    Missing,
    Live { ordinal: u64 },
    Retired { ordinal: u64 },
}
/// Order is append-only ordinal order, with exact restoration into retired slots.
/// It does not implement arbitrary middle insertion or compact/reuse ordinals.
pub struct OrderedAuthorMembers<K, V> {
    slots: PersistentAuthorMap<K, Slot<V>>,
    order: PersistentAuthorMap<u64, (K, Arc<V>)>,
    next_ordinal: u64,
    retired: usize,
}
impl<K, V> Clone for OrderedAuthorMembers<K, V> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            order: self.order.clone(),
            next_ordinal: self.next_ordinal,
            retired: self.retired,
        }
    }
}
impl<K, V> Default for OrderedAuthorMembers<K, V> {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            order: Default::default(),
            next_ordinal: 0,
            retired: 0,
        }
    }
}
impl<K: Ord + Clone, V> OrderedAuthorMembers<K, V> {
    pub fn append_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        let mut upper = self
            .slots
            .insert_arc_upper()?
            .checked_add(self.order.insert_arc_upper()?)?;
        let owned = arc_shallow_upper::<Slot<V>>()?
            .checked_add(arc_shallow_upper::<(K, Arc<V>)>()?)
            .ok_or(CollectionError::Budget)?;
        upper.owned_value_allocations = upper
            .owned_value_allocations
            .checked_add(2)
            .ok_or(CollectionError::Budget)?;
        upper.staged_shallow_bytes = upper
            .staged_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        upper.retained_shallow_bytes = upper
            .retained_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        Ok(upper)
    }
    pub fn replace_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        if slot.value.is_none() {
            return Err(CollectionError::Retired);
        }
        let mut upper = self
            .slots
            .replace_arc_upper(key)?
            .checked_add(self.order.replace_arc_upper(&slot.ordinal)?)?;
        let owned = arc_shallow_upper::<Slot<V>>()?
            .checked_add(arc_shallow_upper::<(K, Arc<V>)>()?)
            .ok_or(CollectionError::Budget)?;
        upper.owned_value_allocations += 2;
        upper.staged_shallow_bytes = upper
            .staged_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        upper.retained_shallow_bytes = upper
            .retained_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        Ok(upper)
    }
    pub fn retire_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        if slot.value.is_none() {
            return Err(CollectionError::Retired);
        }
        let mut upper = self
            .slots
            .replace_arc_upper(key)?
            .checked_add(self.order.remove_upper(&slot.ordinal)?)?;
        let owned = arc_shallow_upper::<Slot<V>>()?;
        upper.owned_value_allocations += 1;
        upper.staged_shallow_bytes = upper
            .staged_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        upper.retained_shallow_bytes = upper
            .retained_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        Ok(upper)
    }
    pub fn restore_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        if slot.value.is_some() {
            return Err(CollectionError::AlreadyKnown);
        }
        let mut upper = self
            .slots
            .replace_arc_upper(key)?
            .checked_add(self.order.insert_arc_upper()?)?;
        let owned = arc_shallow_upper::<Slot<V>>()?
            .checked_add(arc_shallow_upper::<(K, Arc<V>)>()?)
            .ok_or(CollectionError::Budget)?;
        upper.owned_value_allocations += 2;
        upper.staged_shallow_bytes = upper
            .staged_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        upper.retained_shallow_bytes = upper
            .retained_shallow_bytes
            .checked_add(owned)
            .ok_or(CollectionError::Budget)?;
        Ok(upper)
    }
    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    pub fn retired_len(&self) -> usize {
        self.retired
    }
    pub fn next_ordinal(&self) -> u64 {
        self.next_ordinal
    }
    pub fn status(&self, key: &K) -> MemberStatus {
        match self.slots.get(key) {
            None => MemberStatus::Missing,
            Some(s) => {
                if s.value.is_some() {
                    MemberStatus::Live { ordinal: s.ordinal }
                } else {
                    MemberStatus::Retired { ordinal: s.ordinal }
                }
            }
        }
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.get_arc(key).map(Arc::as_ref)
    }
    pub fn get_arc(&self, key: &K) -> Option<&Arc<V>> {
        self.slots.get(key)?.value.as_ref()
    }
    pub fn iter(&self) -> impl Clone + ExactSizeIterator<Item = (&K, &V)> {
        self.order
            .iter()
            .map(|(_, entry)| (&entry.0, entry.1.as_ref()))
    }
    pub fn shares_root(&self, other: &Self) -> bool {
        self.slots.shares_root(&other.slots) && self.order.shares_root(&other.order)
    }
    fn check(&self, b: MemberBudget) -> Result<(), CollectionError> {
        if self.len() > b.max_live
            || self.retired > b.max_retired
            || self.next_ordinal > b.max_ordinal
        {
            Err(CollectionError::Budget)
        } else {
            Ok(())
        }
    }
    fn join_stats(
        a: CollectionEditStats,
        b: CollectionEditStats,
        limit: usize,
    ) -> Result<CollectionEditStats, CollectionError> {
        let stats = a.checked_add(b)?;
        if stats.branch_nodes_created > limit {
            Err(CollectionError::Budget)
        } else {
            Ok(stats)
        }
    }
    pub fn append_new(
        &self,
        key: K,
        value: Arc<V>,
        budget: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError> {
        self.check(budget)?;
        if self.slots.get(&key).is_some() {
            return Err(CollectionError::AlreadyKnown);
        }
        let next = self
            .next_ordinal
            .checked_add(1)
            .ok_or(CollectionError::Ordinal)?;
        if self.len().checked_add(1).ok_or(CollectionError::Budget)? > budget.max_live
            || next > budget.max_ordinal
        {
            return Err(CollectionError::Budget);
        }
        let (slots, a) = self.slots.inserted_arc_checked(
            key.clone(),
            Arc::new(Slot {
                ordinal: self.next_ordinal,
                value: Some(value.clone()),
                retired_value: None,
            }),
            budget.max_branch_nodes,
        )?;
        let (order, b) = self.order.inserted_arc_checked(
            self.next_ordinal,
            Arc::new((key, value)),
            budget.max_branch_nodes - a.branch_nodes_created,
        )?;
        let stats = Self::join_stats(a, b, budget.max_branch_nodes)?;
        Ok((
            Self {
                slots,
                order,
                next_ordinal: next,
                retired: self.retired,
            },
            stats,
        ))
    }
    pub fn replace_exact(
        &self,
        key: &K,
        expected: &V,
        value: Arc<V>,
        budget: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(budget)?;
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        let old = slot.value.as_ref().ok_or(CollectionError::Retired)?;
        if old.as_ref() != expected {
            return Err(CollectionError::ExactValue);
        }
        let (slots, stats) = self.slots.inserted_arc_checked(
            key.clone(),
            Arc::new(Slot {
                ordinal: slot.ordinal,
                value: Some(value.clone()),
                retired_value: None,
            }),
            budget.max_branch_nodes,
        )?;
        let (order, order_stats) = self.order.inserted_arc_checked(
            slot.ordinal,
            Arc::new((key.clone(), value)),
            budget.max_branch_nodes - stats.branch_nodes_created,
        )?;
        Ok((
            Self {
                slots,
                order,
                ..self.clone()
            },
            Self::join_stats(stats, order_stats, budget.max_branch_nodes)?,
        ))
    }
    pub fn retire_exact(
        &self,
        key: &K,
        expected: &V,
        budget: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(budget)?;
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        let old = slot.value.as_ref().ok_or(CollectionError::Retired)?;
        if old.as_ref() != expected {
            return Err(CollectionError::ExactValue);
        }
        let retired = self.retired.checked_add(1).ok_or(CollectionError::Budget)?;
        if retired > budget.max_retired {
            return Err(CollectionError::Budget);
        }
        let (slots, a) = self.slots.inserted_arc_checked(
            key.clone(),
            Arc::new(Slot {
                ordinal: slot.ordinal,
                value: None,
                retired_value: Some(old.clone()),
            }),
            budget.max_branch_nodes,
        )?;
        let (order, b) = self.order.removed_checked(
            &slot.ordinal,
            budget.max_branch_nodes - a.branch_nodes_created,
        )?;
        Ok((
            Self {
                slots,
                order,
                next_ordinal: self.next_ordinal,
                retired,
            },
            Self::join_stats(a, b, budget.max_branch_nodes)?,
        ))
    }
    /// Caller must authorize the inverse effect; the container checks retired ID
    /// and exact ordinal. Retired payload equality is checked here; complete owner/revision authorization remains the domain's contract.
    pub fn restore_exact(
        &self,
        key: &K,
        ordinal: u64,
        value: Arc<V>,
        budget: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(budget)?;
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        if slot.retired_value.as_deref() != Some(value.as_ref()) {
            return Err(CollectionError::ExactValue);
        }
        if slot.value.is_some() {
            return Err(CollectionError::AlreadyKnown);
        }
        if slot.ordinal != ordinal || self.order.get(&ordinal).is_some() {
            return Err(CollectionError::Ordinal);
        }
        if self.len().checked_add(1).ok_or(CollectionError::Budget)? > budget.max_live {
            return Err(CollectionError::Budget);
        }
        let (slots, a) = self.slots.inserted_arc_checked(
            key.clone(),
            Arc::new(Slot {
                ordinal,
                value: Some(value.clone()),
                retired_value: None,
            }),
            budget.max_branch_nodes,
        )?;
        let (order, b) = self.order.inserted_arc_checked(
            ordinal,
            Arc::new((key.clone(), value)),
            budget.max_branch_nodes - a.branch_nodes_created,
        )?;
        Ok((
            Self {
                slots,
                order,
                next_ordinal: self.next_ordinal,
                retired: self.retired.checked_sub(1).ok_or(CollectionError::Budget)?,
            },
            Self::join_stats(a, b, budget.max_branch_nodes)?,
        ))
    }
}

#[cfg(test)]
mod tests;
