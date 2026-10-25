//! Project-private, present-owner-only path-copy map. No overlays or alias chains.
use super::{AssetId, OwnerContext};
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct OwnerMap(Option<Arc<Node>>);
struct Node {
    key: AssetId,
    value: OwnerContext,
    left: OwnerMap,
    right: OwnerMap,
    height: u8,
}
impl OwnerMap {
    fn height(&self) -> u8 {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    fn node(key: AssetId, value: OwnerContext, left: Self, right: Self) -> Self {
        let height = 1 + left.height().max(right.height());
        Self(Some(Arc::new(Node {
            key,
            value,
            left,
            right,
            height,
        })))
    }
    fn balance(key: AssetId, value: OwnerContext, left: Self, right: Self) -> Self {
        if left.height() > right.height() + 1 {
            let l = left.0.as_ref().unwrap();
            if l.left.height() >= l.right.height() {
                return Self::node(
                    l.key,
                    l.value.clone(),
                    l.left.clone(),
                    Self::node(key, value, l.right.clone(), right),
                );
            }
            let m = l.right.0.as_ref().unwrap();
            return Self::node(
                m.key,
                m.value.clone(),
                Self::node(l.key, l.value.clone(), l.left.clone(), m.left.clone()),
                Self::node(key, value, m.right.clone(), right),
            );
        }
        if right.height() > left.height() + 1 {
            let r = right.0.as_ref().unwrap();
            if r.right.height() >= r.left.height() {
                return Self::node(
                    r.key,
                    r.value.clone(),
                    Self::node(key, value, left, r.left.clone()),
                    r.right.clone(),
                );
            }
            let m = r.left.0.as_ref().unwrap();
            return Self::node(
                m.key,
                m.value.clone(),
                Self::node(key, value, left, m.left.clone()),
                Self::node(r.key, r.value.clone(), m.right.clone(), r.right.clone()),
            );
        }
        Self::node(key, value, left, right)
    }
    pub(super) fn get(&self, key: AssetId) -> Option<&OwnerContext> {
        let mut p = self.0.as_deref();
        while let Some(n) = p {
            if key == n.key {
                return Some(&n.value);
            }
            p = if key < n.key {
                n.left.0.as_deref()
            } else {
                n.right.0.as_deref()
            };
        }
        None
    }
    // Bootstrap inserts at most two owners. Subsequently only existing slots change.
    pub(super) fn put(&self, key: AssetId, value: OwnerContext) -> Self {
        let Some(n) = self.0.as_ref() else {
            return Self::node(key, value, Self::default(), Self::default());
        };
        if key == n.key {
            return Self::node(key, value, n.left.clone(), n.right.clone());
        }
        if key < n.key {
            Self::balance(
                n.key,
                n.value.clone(),
                n.left.put(key, value),
                n.right.clone(),
            )
        } else {
            Self::balance(
                n.key,
                n.value.clone(),
                n.left.clone(),
                n.right.put(key, value),
            )
        }
    }
    pub(super) fn same(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}
