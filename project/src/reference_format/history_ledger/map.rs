//! Project-private ledger map. Cached subtree charge/count, no serialized authority.
use super::{Key, Value};
use std::sync::Arc;

#[derive(Clone, Default)]
pub(super) struct Map(Option<Arc<Node>>);
#[derive(Clone)]
struct Node {
    key: Key,
    value: Value,
    left: Map,
    right: Map,
    height: u8,
    charged: u128,
    count: usize,
    retained: u128,
}
impl Node {
    fn refresh(&mut self) {
        self.height = 1 + self.left.height().max(self.right.height());
        self.charged = self.value.charged() + self.left.charged() + self.right.charged();
        self.count = 1 + self.left.len() + self.right.len();
        self.retained = Map::value_retained_upper(&self.value)
            + self.left.retained_upper()
            + self.right.retained_upper();
    }
}
impl Map {
    /// 保活的不可变根身份，不能用相同len或逻辑key集合替代。
    pub(super) fn shares_root(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    /// 排名查找只读每层key、child/count及最终Value；调用前预付整个高度上界。
    pub(super) fn rank_lookup_work_upper(&self) -> u64 {
        (u64::from(self.height()) + 1)
            * (2 * std::mem::size_of::<Key>() + 4 * std::mem::size_of::<usize>()) as u64
            + std::mem::size_of::<Value>() as u64
    }
    /// 返回真实inorder位置及同一次查找的值。唯一排名算法；调用者须先付上界work。
    pub(super) fn get_ranked(&self, key: &Key) -> Option<(usize, &Value)> {
        let mut at = self.0.as_deref();
        let mut offset = 0usize;
        while let Some(node) = at {
            if key == &node.key {
                return Some((offset.checked_add(node.left.len())?, &node.value));
            }
            if key < &node.key {
                at = node.left.0.as_deref();
            } else {
                offset = offset.checked_add(node.left.len())?.checked_add(1)?;
                at = node.right.0.as_deref();
            }
        }
        None
    }
    #[cfg(test)]
    pub(super) fn allocation_bound(&self) -> u64 {
        (u64::from(self.height()) + 3) * 3 * std::mem::size_of::<Node>() as u64
    }
    pub(super) fn put_allocation_upper(&self, key: &Key) -> u64 {
        let mut at = self.0.as_ref();
        let mut shared = false;
        let mut allocations = 0;
        while let Some(node) = at {
            // Once an ancestor is cloned, it gives its child an additional
            // owner, even if that child originally had just one strong Arc.
            // Node is private and the map never creates a Weak.
            shared |= Arc::strong_count(node) != 1;
            allocations += u64::from(shared);
            at = match key.cmp(&node.key) {
                std::cmp::Ordering::Equal => return allocations * Self::allocation_unit(),
                std::cmp::Ordering::Less => node.left.0.as_ref(),
                std::cmp::Ordering::Greater => node.right.0.as_ref(),
            };
        }
        // One new leaf and, on at most one AVL ancestor, up to three
        // constructors for a double rotation. An existing-key update above
        // cannot change a height, so it never pays a rotation allowance.
        allocations += 1 + if self.height() >= 2 { 3 } else { 0 };
        allocations * Self::allocation_unit()
    }
    fn allocation_unit() -> u64 {
        (std::mem::size_of::<Node>()
            + 2 * std::mem::size_of::<usize>()
            + std::mem::align_of::<Node>()
            - 1) as u64
    }
    pub(super) fn charged(&self) -> u128 {
        self.0.as_ref().map_or(0, |n| n.charged)
    }
    pub(super) fn len(&self) -> usize {
        self.0.as_ref().map_or(0, |n| n.count)
    }
    /// 不可变节点自带的受控驻留摘要；只由实际拥有的Fact/edges构造，不信任wire费用。
    pub(super) fn retained_upper(&self) -> u128 {
        self.0.as_ref().map_or(0, |n| n.retained)
    }
    pub(super) fn value_retained_upper(value: &Value) -> u128 {
        Self::fact_retained_upper(&value.fact)
    }
    pub(super) fn fact_retained_upper(fact: &super::Fact) -> u128 {
        (std::mem::size_of::<Node>()
            + std::mem::size_of::<super::Fact>()
            + 8 * std::mem::size_of::<usize>()
            + fact.edges.len() * std::mem::size_of::<super::Edge>()) as u128
    }
    fn height(&self) -> u8 {
        self.0.as_ref().map_or(0, |n| n.height)
    }
    fn node(key: Key, value: Value, left: Self, right: Self) -> Self {
        let height = 1 + left.height().max(right.height());
        let charged = value.charged() + left.charged() + right.charged();
        let count = 1 + left.len() + right.len();
        let retained =
            Self::value_retained_upper(&value) + left.retained_upper() + right.retained_upper();
        Self(Some(Arc::new(Node {
            key,
            value,
            left,
            right,
            height,
            charged,
            count,
            retained,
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
    // Keep a shared predecessor immutable, but reuse the candidate's uniquely
    // owned nodes. Each rotation still uses the same AVL construction.
    pub(super) fn put(&mut self, key: Key, value: Value) {
        let Some(node) = self.0.as_mut() else {
            *self = Self::node(key, value, Self::default(), Self::default());
            return;
        };
        let node = Arc::make_mut(node);
        match key.cmp(&node.key) {
            std::cmp::Ordering::Equal => node.value = value,
            std::cmp::Ordering::Less => node.left.put(key, value),
            std::cmp::Ordering::Greater => node.right.put(key, value),
        }
        if node.left.height().abs_diff(node.right.height()) > 1 {
            *self = Self::balance(
                node.key,
                node.value.clone(),
                node.left.clone(),
                node.right.clone(),
            );
        } else {
            node.refresh();
        }
    }
}
