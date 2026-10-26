//! Project-private ledger map. Cached subtree charge/count, no serialized authority.
use super::{Key, Value};
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct Map(Option<Arc<Node>>);
struct Node {
    key: Key,
    value: Value,
    left: Map,
    right: Map,
    height: u8,
    charged: u128,
    count: usize,
}
impl Map {
    pub(super) fn allocation_bound(&self) -> u64 {
        (u64::from(self.height()) + 3) * 3 * std::mem::size_of::<Node>() as u64
    }
    pub(super) fn charged(&self) -> u128 {
        self.0.as_ref().map_or(0, |n| n.charged)
    }
    pub(super) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.count)
    }
    fn height(&self) -> u8 {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    fn node(key: Key, value: Value, left: Self, right: Self) -> Self {
        let height = 1 + left.height().max(right.height());
        let charged = value.charged() + left.charged() + right.charged();
        let count = 1 + left.len() + right.len();
        Self(Some(Arc::new(Node {
            key,
            value,
            left,
            right,
            height,
            charged,
            count,
        })))
    }
    fn balance(key: Key, value: Value, left: Self, right: Self) -> Self {
        if left.height() > right.height() + 1 {
            let l = left.0.as_ref().unwrap();
            if l.left.height() >= l.right.height() {
                return Self::node(
                    l.key.clone(),
                    l.value.clone(),
                    l.left.clone(),
                    Self::node(key, value, l.right.clone(), right),
                );
            }
            let m = l.right.0.as_ref().unwrap();
            return Self::node(
                m.key.clone(),
                m.value.clone(),
                Self::node(
                    l.key.clone(),
                    l.value.clone(),
                    l.left.clone(),
                    m.left.clone(),
                ),
                Self::node(key, value, m.right.clone(), right),
            );
        }
        if right.height() > left.height() + 1 {
            let r = right.0.as_ref().unwrap();
            if r.right.height() >= r.left.height() {
                return Self::node(
                    r.key.clone(),
                    r.value.clone(),
                    Self::node(key, value, left, r.left.clone()),
                    r.right.clone(),
                );
            }
            let m = r.left.0.as_ref().unwrap();
            return Self::node(
                m.key.clone(),
                m.value.clone(),
                Self::node(key, value, left, m.left.clone()),
                Self::node(
                    r.key.clone(),
                    r.value.clone(),
                    m.right.clone(),
                    r.right.clone(),
                ),
            );
        }
        Self::node(key, value, left, right)
    }
    pub(super) fn get(&self, key: &Key) -> Option<&Value> {
        let mut p = self.0.as_deref();
        while let Some(n) = p {
            if key == &n.key {
                return Some(&n.value);
            }
            p = if key < &n.key {
                n.left.0.as_deref()
            } else {
                n.right.0.as_deref()
            };
        }
        None
    }
    // Path-copy updates retain the old ledger root for rejected candidates.
    pub(super) fn put(&self, key: Key, value: Value) -> Self {
        let Some(n) = self.0.as_ref() else {
            return Self::node(key, value, Self::default(), Self::default());
        };
        if key == n.key {
            return Self::node(key, value, n.left.clone(), n.right.clone());
        }
        if key < n.key {
            Self::balance(
                n.key.clone(),
                n.value.clone(),
                n.left.put(key, value),
                n.right.clone(),
            )
        } else {
            Self::balance(
                n.key.clone(),
                n.value.clone(),
                n.left.clone(),
                n.right.put(key, value),
            )
        }
    }
}
