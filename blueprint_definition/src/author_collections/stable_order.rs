//! Current author order is a chain of stable identities. No ordinal/array index
//! participates in insertion, retirement, replay or canonical reconstruction.
use super::{
    CollectionAllocationUpper, CollectionEditStats, CollectionError, MemberBudget,
    PersistentAuthorMap,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberStatus {
    Missing,
    Live,
    Retired,
}
#[derive(Clone)]
pub struct Slot<K, V> {
    key: K,
    value: Option<Arc<V>>,
    retired_value: Option<Arc<V>>,
    previous: Option<K>,
    next: Option<K>,
}
pub struct OrderedMembers<K, V> {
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
    pub fn len(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    pub fn tail(&self) -> Option<K> {
        self.tail
    }
    pub fn lookup_height(&self) -> usize {
        self.slots.height()
    }
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }
    pub fn next(&self, key: &K) -> Option<&Option<K>> {
        self.slots.get(key).map(|s| &s.next)
    }
    pub fn previous(&self, key: &K) -> Option<&Option<K>> {
        self.slots.get(key).map(|s| &s.previous)
    }
    /// Read both links from one slot. Retired rows retain their links for
    /// replay, but are absent from the current order just like missing rows.
    pub fn live_neighbors(&self, key: &K) -> Option<(Option<K>, Option<K>)> {
        let slot = self.slots.get(key)?;
        slot.value.as_ref()?;
        Some((slot.previous, slot.next))
    }
    pub fn status(&self, key: &K) -> MemberStatus {
        match self.slots.get(key) {
            None => MemberStatus::Missing,
            Some(slot) if slot.value.is_some() => MemberStatus::Live,
            Some(_) => MemberStatus::Retired,
        }
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.slots.get(key)?.value.as_deref()
    }
    pub fn get_retired(&self, key: &K) -> Option<&V> {
        self.slots.get(key)?.retired_value.as_deref()
    }
    /// Current or retired payload, looked up without traversing the order.
    pub fn known(&self, key: &K) -> Option<&Arc<V>> {
        let slot = self.slots.get(key)?;
        slot.value.as_ref().or(slot.retired_value.as_ref())
    }
    /// Borrow the exact live payload allocation; callers can verify that an
    /// unrelated COW edit preserved sharing without cloning or exposing slots.
    pub fn get_arc(&self, key: &K) -> Option<&Arc<V>> {
        self.slots.get(key)?.value.as_ref()
    }
    /// Read-only current root inventory, including exact resident retired payloads.
    pub fn known_iter(&self) -> impl Iterator<Item = (K, bool, &V)> {
        self.slots.iter().filter_map(|(id, slot)| {
            slot.value
                .as_deref()
                .map(|v| (*id, true, v))
                .or_else(|| slot.retired_value.as_deref().map(|v| (*id, false, v)))
        })
    }
    pub fn iter(&self) -> MembersIter<'_, K, V> {
        MembersIter {
            root: self,
            next: self.head,
            remaining: self.live,
        }
    }
    pub fn shares_root(&self, other: &Self) -> bool {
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
    pub fn mutation_upper(
        &self,
        operations: usize,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        let n = operations.checked_mul(3).ok_or(CollectionError::Budget)?;
        PersistentAuthorMap::<K, Slot<K, V>>::operations_at_upper(
            self.slots.height(),
            self.slots.len(),
            n,
            n,
            n,
        )
    }
    pub fn deletion_mutation_upper(
        &self,
        retire: usize,
        restore: usize,
        replace: usize,
    ) -> Result<CollectionAllocationUpper, CollectionError> {
        // Retirement writes the existing slot and at most two live neighbors.
        // Restoration writes those neighbors and one missing/retired slot;
        // slots are retained, so no slot-map removal occurs in either path.
        let replacements = retire
            .checked_add(restore)
            .and_then(|v| v.checked_mul(3))
            .and_then(|v| v.checked_add(replace))
            .ok_or(CollectionError::Budget)?;
        PersistentAuthorMap::<K, Slot<K, V>>::operations_at_upper(
            self.slots.height(),
            self.slots.len(),
            restore,
            replacements,
            0,
        )
    }
    pub fn append_upper(&self) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub fn restore_upper(&self, _: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub fn retire_upper(&self, _: &K) -> Result<CollectionAllocationUpper, CollectionError> {
        self.edit_upper()
    }
    pub fn replace_upper(&self, key: &K) -> Result<CollectionAllocationUpper, CollectionError> {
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
    pub fn insert_between(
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
    pub fn append_new(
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
    pub fn restore_exact(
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
    pub fn replace_exact(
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
    pub fn retire_exact(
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
pub struct MembersIter<'a, K, V> {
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

#[cfg(test)]
mod tests {
    use super::*;
    const B: MemberBudget = MemberBudget::UNRESTRICTED;
    fn rows(root: &OrderedMembers<u64, u64>) -> Vec<(u64, u64)> {
        root.iter().map(|(k, v)| (*k, *v)).collect()
    }
    fn middle() -> OrderedMembers<u64, u64> {
        let root = OrderedMembers::default()
            .append_new(80, Arc::new(800), B)
            .unwrap()
            .0;
        let root = root.append_new(10, Arc::new(100), B).unwrap().0;
        root.insert_between(55, Arc::new(550), Some(80), Some(10), B)
            .unwrap()
            .0
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn direct_stable_order_restores_middle_from_exact_retired_and_fresh_canonical_roots() {
        let root = middle();
        assert_eq!(rows(&root), vec![(80, 800), (55, 550), (10, 100)]);
        assert_eq!(root.len(), 3);
        assert_eq!(root.tail(), Some(10));
        let left = root.get_arc(&80).unwrap().clone();
        let right = root.get_arc(&10).unwrap().clone();
        let retired = root.retire_exact(&55, &550, B).unwrap().0;
        assert_eq!(rows(&retired), vec![(80, 800), (10, 100)]);
        assert_eq!(root.live_neighbors(&55), Some((Some(80), Some(10))));
        assert_eq!(retired.live_neighbors(&55), None);
        assert_eq!(retired.live_neighbors(&99), None);
        assert_eq!(retired.live_neighbors(&80), Some((None, Some(10))));
        assert_eq!(retired.live_neighbors(&10), Some((Some(80), None)));
        assert_eq!(retired.status(&55), MemberStatus::Retired);
        assert_eq!(retired.status(&99), MemberStatus::Missing);
        assert_eq!(retired.get_retired(&55), Some(&550));
        assert_eq!(retired.previous(&55), Some(&Some(80)));
        assert_eq!(retired.next(&55), Some(&Some(10)));
        assert_eq!(retired.slot_count(), 3);
        assert!(
            retired.append_new(55, Arc::new(550), B).is_err(),
            "retired identity is never a new member"
        );
        assert!(
            retired.restore_exact(&55, Arc::new(551), B).is_err(),
            "retained payload must be exact"
        );
        let restored = retired.restore_exact(&55, Arc::new(550), B).unwrap().0;
        assert_eq!(rows(&restored), rows(&root));
        assert_eq!(restored.status(&55), MemberStatus::Live);
        assert!(Arc::ptr_eq(restored.get_arc(&80).unwrap(), &left));
        assert!(Arc::ptr_eq(restored.get_arc(&10).unwrap(), &right));
        // A fresh canonical root knows only live members. The owning domain,
        // not this collection, must authenticate the original replay/birth.
        let mut fresh = OrderedMembers::default();
        for (k, v) in retired.iter() {
            fresh = fresh.append_new(*k, Arc::new(*v), B).unwrap().0;
        }
        assert_eq!(fresh.status(&55), MemberStatus::Missing);
        assert!(fresh.restore_exact(&55, Arc::new(550), B).is_err());
        let rebuilt = fresh
            .insert_between(55, Arc::new(550), Some(80), Some(10), B)
            .unwrap()
            .0;
        assert_eq!(rows(&rebuilt), rows(&root));
        assert_eq!(
            rows(&root),
            vec![(80, 800), (55, 550), (10, 100)],
            "old root remains immutable"
        );
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn direct_stable_order_bad_anchors_and_each_logical_budget_reject_atomically() {
        let root = middle();
        let original = root.clone();
        for (previous, next) in [
            (Some(80), Some(10)),
            (None, Some(10)),
            (Some(999), None),
            (Some(10), Some(80)),
        ] {
            assert!(
                root.insert_between(99, Arc::new(990), previous, next, B)
                    .is_err()
            );
            assert!(root.shares_root(&original));
            assert_eq!(root.status(&99), MemberStatus::Missing);
            assert_eq!(rows(&root), rows(&original));
        }
        for limit in [
            MemberBudget { max_live: 2, ..B },
            MemberBudget {
                max_ordinal: 2,
                ..B
            },
            MemberBudget {
                max_branch_nodes: 0,
                ..B
            },
        ] {
            assert!(matches!(
                root.append_new(99, Arc::new(990), limit),
                Err(CollectionError::Budget)
            ));
            assert!(root.shares_root(&original));
            assert_eq!(rows(&root), rows(&original));
        }
        let retired = root.retire_exact(&55, &550, B).unwrap().0;
        let old = retired.clone();
        assert!(matches!(
            retired.restore_exact(
                &55,
                Arc::new(550),
                MemberBudget {
                    max_retired: 0,
                    ..B
                }
            ),
            Err(CollectionError::Budget)
        ));
        assert!(retired.shares_root(&old));
        assert_eq!(retired.status(&55), MemberStatus::Retired);
        assert!(matches!(
            root.mutation_upper(usize::MAX),
            Err(CollectionError::Budget)
        ));
        assert!(root.shares_root(&original));
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn shared_map_borrowed_str_lookup_preserves_owned_keys_and_old_root() {
        let map = PersistentAuthorMap::default()
            .inserted(String::from("alpha"), 11u64)
            .0;
        let old = map.clone();
        let map = map.inserted(String::from("omega"), 99).0;
        assert_eq!(
            map.get_key_value_borrowed("alpha")
                .map(|(k, v)| (k.as_str(), *v)),
            Some(("alpha", 11))
        );
        assert_eq!(
            map.get_key_value_borrowed("omega")
                .map(|(k, v)| (k.as_str(), *v)),
            Some(("omega", 99))
        );
        assert!(map.get_key_value_borrowed("missing").is_none());
        assert!(old.get_key_value_borrowed("omega").is_none());
        assert_eq!(
            old.get_key_value_borrowed("alpha").map(|(_, v)| *v),
            Some(11)
        );
    }
}
