//! Current author order is a chain of stable identities. No ordinal/array index
//! participates in insertion, retirement, replay or canonical reconstruction.
use super::*;
use blueprint_definition::author_collections::{CollectionAllocationUpper, CollectionError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MemberStatus {
    Missing,
    Live,
    Retired,
}
#[derive(Clone)]
pub(super) struct Slot<K, V> {
    key: K,
    value: Option<Arc<V>>,
    retired_value: Option<Arc<V>>,
    previous: Option<K>,
    next: Option<K>,
}
pub(super) struct OrderedMembers<K, V> {
    slots: PersistentAuthorMap<K, Slot<K, V>>,
    head: Option<K>,
    tail: Option<K>,
    live: usize,
    retired: usize,
}
impl<K: Copy, V> Clone for OrderedMembers<K, V> {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            head: self.head,
            tail: self.tail,
            live: self.live,
            retired: self.retired,
        }
    }
}
impl<K, V> Default for OrderedMembers<K, V> {
    fn default() -> Self {
        Self {
            slots: Default::default(),
            head: None,
            tail: None,
            live: 0,
            retired: 0,
        }
    }
}
impl<K: Copy + Ord, V: Clone> OrderedMembers<K, V> {
    pub(super) fn len(&self) -> usize {
        self.live
    }
    pub(super) fn is_empty(&self) -> bool {
        self.live == 0
    }
    pub(super) fn tail(&self) -> Option<K> {
        self.tail
    }
    pub(super) fn lookup_height(&self) -> usize {
        self.slots.height()
    }
    pub(super) fn slot_count(&self) -> usize {
        self.slots.len()
    }
    pub(super) fn next(&self, key: &K) -> Option<&Option<K>> {
        self.slots.get(key).map(|s| &s.next)
    }
    pub(super) fn previous(&self, key: &K) -> Option<&Option<K>> {
        self.slots.get(key).map(|s| &s.previous)
    }
    pub(super) fn status(&self, key: &K) -> MemberStatus {
        match self.slots.get(key) {
            None => MemberStatus::Missing,
            Some(slot) if slot.value.is_some() => MemberStatus::Live,
            Some(_) => MemberStatus::Retired,
        }
    }
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.slots.get(key)?.value.as_deref()
    }
    /// Borrow the exact live payload allocation; callers can verify that an
    /// unrelated COW edit preserved sharing without cloning or exposing slots.
    pub(super) fn get_arc(&self, key: &K) -> Option<&Arc<V>> {
        self.slots.get(key)?.value.as_ref()
    }
    /// Read-only current root inventory, including exact resident retired payloads.
    pub(super) fn known_iter(&self) -> impl Iterator<Item = (K, bool, &V)> {
        self.slots.iter().filter_map(|(id, slot)| {
            slot.value
                .as_deref()
                .map(|v| (*id, true, v))
                .or_else(|| slot.retired_value.as_deref().map(|v| (*id, false, v)))
        })
    }
    pub(super) fn iter(&self) -> MembersIter<'_, K, V> {
        MembersIter {
            root: self,
            next: self.head,
            remaining: self.live,
        }
    }
    pub(super) fn shares_root(&self, other: &Self) -> bool {
        self.head == other.head
            && self.tail == other.tail
            && self.live == other.live
            && self.slots.shares_root(&other.slots)
    }
    fn check(&self, b: MemberBudget) -> Result<(), CollectionError> {
        if self.live > b.max_live
            || self.retired > b.max_retired
            || self.slots.len() as u64 > b.max_ordinal
        {
            Err(CollectionError::Budget)
        } else {
            Ok(())
        }
    }
    fn edit_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        // One slot plus its two neighbors; include conservative tree growth
        // between sequential updates rather than reuse an old-height credit.
        self.slots.insert_values_upper(3)
    }
    pub(super) fn mutation_upper(
        &self,
        operations: usize,
    ) -> Result<CollectionAllocationUpper, ProjectCommandError> {
        let n = operations
            .checked_mul(3)
            .ok_or_else(|| invalid("ordered member batch upper overflow"))?;
        wire_state::map_operations_at::<K, Slot<K, V>>(
            self.slots.height(),
            self.slots.len(),
            n,
            n,
            n,
        )
    }
    pub(super) fn deletion_mutation_upper(
        &self,
        retire: usize,
        restore: usize,
        replace: usize,
    ) -> Result<CollectionAllocationUpper, ProjectCommandError> {
        // Retirement writes the existing slot and at most two live neighbors.
        // Restoration writes those neighbors and one missing/retired slot;
        // slots are retained, so no slot-map removal occurs in either path.
        let replacements = retire
            .checked_add(restore)
            .and_then(|v| v.checked_mul(3))
            .and_then(|v| v.checked_add(replace))
            .ok_or_else(|| invalid("delete ordered replacement count overflow"))?;
        wire_state::map_operations_at::<K, Slot<K, V>>(
            self.slots.height(),
            self.slots.len(),
            restore,
            replacements,
            0,
        )
    }
    pub(super) fn append_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub(super) fn restore_upper(
        &self,
        _: &K,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub(super) fn retire_upper(&self, _: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub(super) fn replace_upper(
        &self,
        key: &K,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        if self.get(key).is_none() {
            return Err(CollectionError::Missing);
        }
        self.slots.replace_value_upper(key)
    }
    fn put(
        &mut self,
        key: K,
        slot: Slot<K, V>,
        b: MemberBudget,
        stats: &mut CollectionEditStats,
    ) -> Result<(), CollectionError> {
        let (slots, edit) = self.slots.inserted_arc_checked(
            key,
            Arc::new(slot),
            b.max_branch_nodes
                .saturating_sub(stats.branch_nodes_created),
        )?;
        *stats = stats.checked_add(edit)?;
        self.slots = slots;
        Ok(())
    }
    /// The caller validates the domain replay/known-ID contract. This kernel
    /// checks exact live anchors and a retained value when the key is retired.
    /// A fresh canonical root can restore a middle item using only these IDs.
    pub(super) fn insert_between(
        &self,
        key: K,
        value: Arc<V>,
        previous: Option<K>,
        next: Option<K>,
        b: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(b)?;
        match self.slots.get(&key) {
            Some(slot) if slot.value.is_some() => return Err(CollectionError::AlreadyKnown),
            Some(slot) if slot.retired_value.as_deref() != Some(value.as_ref()) => {
                return Err(CollectionError::ExactValue);
            }
            _ => {}
        }
        let left = match previous {
            Some(id) => {
                let s = self
                    .slots
                    .get(&id)
                    .filter(|s| s.value.is_some())
                    .ok_or(CollectionError::Missing)?;
                if s.next != next {
                    return Err(CollectionError::ExactValue);
                }
                Some(s.clone())
            }
            None => {
                if self.head != next {
                    return Err(CollectionError::ExactValue);
                }
                None
            }
        };
        let right = match next {
            Some(id) => {
                let s = self
                    .slots
                    .get(&id)
                    .filter(|s| s.value.is_some())
                    .ok_or(CollectionError::Missing)?;
                if s.previous != previous {
                    return Err(CollectionError::ExactValue);
                }
                Some(s.clone())
            }
            None => {
                if self.tail != previous {
                    return Err(CollectionError::ExactValue);
                }
                None
            }
        };
        if previous == Some(key) || next == Some(key) || self.live == b.max_live {
            return Err(CollectionError::Budget);
        }
        let mut root = self.clone();
        let mut work = CollectionEditStats::default();
        if let (Some(id), Some(mut slot)) = (previous, left) {
            slot.next = Some(key);
            root.put(id, slot, b, &mut work)?;
        }
        if let (Some(id), Some(mut slot)) = (next, right) {
            slot.previous = Some(key);
            root.put(id, slot, b, &mut work)?;
        }
        let retired = self.status(&key) == MemberStatus::Retired;
        root.put(
            key,
            Slot {
                key,
                value: Some(value),
                retired_value: None,
                previous,
                next,
            },
            b,
            &mut work,
        )?;
        if previous.is_none() {
            root.head = Some(key);
        }
        if next.is_none() {
            root.tail = Some(key);
        }
        root.live = root.live.checked_add(1).ok_or(CollectionError::Budget)?;
        root.retired = root
            .retired
            .checked_sub(usize::from(retired))
            .ok_or(CollectionError::Budget)?;
        root.check(b)?;
        Ok((root, work))
    }
    pub(super) fn append_new(
        &self,
        key: K,
        value: Arc<V>,
        b: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        if self.status(&key) != MemberStatus::Missing {
            return Err(CollectionError::AlreadyKnown);
        }
        self.insert_between(key, value, self.tail, None, b)
    }
    pub(super) fn restore_exact(
        &self,
        key: &K,
        value: Arc<V>,
        b: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        let slot = self.slots.get(key).ok_or(CollectionError::Missing)?;
        if slot.value.is_some() {
            return Err(CollectionError::AlreadyKnown);
        }
        self.insert_between(*key, value, slot.previous, slot.next, b)
    }
    pub(super) fn replace_exact(
        &self,
        key: &K,
        expected: &V,
        value: Arc<V>,
        b: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(b)?;
        let mut slot = self
            .slots
            .get(key)
            .cloned()
            .ok_or(CollectionError::Missing)?;
        if slot.value.as_deref() != Some(expected) {
            return Err(CollectionError::ExactValue);
        }
        slot.value = Some(value);
        let mut root = self.clone();
        let mut stats = CollectionEditStats::default();
        root.put(*key, slot, b, &mut stats)?;
        Ok((root, stats))
    }
    pub(super) fn retire_exact(
        &self,
        key: &K,
        expected: &V,
        b: MemberBudget,
    ) -> Result<(Self, CollectionEditStats), CollectionError>
    where
        V: PartialEq,
    {
        self.check(b)?;
        let mut slot = self
            .slots
            .get(key)
            .cloned()
            .ok_or(CollectionError::Missing)?;
        if slot.value.as_deref() != Some(expected) {
            return Err(CollectionError::ExactValue);
        }
        let mut root = self.clone();
        let mut stats = CollectionEditStats::default();
        if let Some(id) = slot.previous {
            let mut left = self
                .slots
                .get(&id)
                .cloned()
                .ok_or(CollectionError::Missing)?;
            if left.value.is_none() || left.next != Some(*key) {
                return Err(CollectionError::ExactValue);
            }
            left.next = slot.next;
            root.put(id, left, b, &mut stats)?;
        } else {
            root.head = slot.next;
        }
        if let Some(id) = slot.next {
            let mut right = self
                .slots
                .get(&id)
                .cloned()
                .ok_or(CollectionError::Missing)?;
            if right.value.is_none() || right.previous != Some(*key) {
                return Err(CollectionError::ExactValue);
            }
            right.previous = slot.previous;
            root.put(id, right, b, &mut stats)?;
        } else {
            root.tail = slot.previous;
        }
        slot.retired_value = slot.value.take();
        root.put(*key, slot, b, &mut stats)?;
        root.live = root.live.checked_sub(1).ok_or(CollectionError::Budget)?;
        root.retired = root.retired.checked_add(1).ok_or(CollectionError::Budget)?;
        root.check(b)?;
        Ok((root, stats))
    }
}
pub(super) struct MembersIter<'a, K, V> {
    root: &'a OrderedMembers<K, V>,
    next: Option<K>,
    remaining: usize,
}
impl<K: Copy, V> Clone for MembersIter<'_, K, V> {
    fn clone(&self) -> Self {
        Self {
            root: self.root,
            next: self.next,
            remaining: self.remaining,
        }
    }
}
impl<'a, K: Copy + Ord, V: Clone> Iterator for MembersIter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        let id = self.next?;
        let slot = self.root.slots.get(&id)?;
        self.next = slot.next;
        self.remaining -= 1;
        Some((
            &slot.key,
            slot.value
                .as_deref()
                .expect("current order points to a live slot"),
        ))
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}
impl<K: Copy + Ord, V: Clone> ExactSizeIterator for MembersIter<'_, K, V> {}
impl<K: Copy + Ord, V: Clone> std::iter::FusedIterator for MembersIter<'_, K, V> {}
